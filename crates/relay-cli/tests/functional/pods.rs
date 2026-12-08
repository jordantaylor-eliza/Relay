use std::{fs, path::Path, sync::Barrier, thread};

use relay_core::{OutgoingMessage, Relay};
use relay_storage::LocalDirStorage;
use serde_json::{Value, json};
use tempfile::tempdir;

use super::{ID, SEND, at, claim_args, fails, http, mcp, output};

const SHOW: &[&str] = &["--pod", "work", "pod", "show"];
const CREATE: &[&str] = &["pod", "create", "work"];

fn create(root: &Path, actor: &str, pod: &str) -> Value {
    output(&mut at(root), &["--agent", actor, "pod", "create", pod])
}

// Ticket 12 AC 2, functional
#[test]
fn pod_create_and_show_require_pinned_owner() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fails(&mut at(root), CREATE, 2, "pin an identity");
    fails(
        at(root).args(["--agent", "alice", "--pod", "work"]),
        CREATE,
        2,
        "--pod",
    );
    fails(
        at(root).env("RELAY_AGENT", "alice"),
        &["--agent", "bob", "pod", "create", "work"],
        2,
        "--agent conflicts with RELAY_AGENT",
    );
    assert!(!root.join("pods").exists());

    let created = output(at(root).env("RELAY_AGENT", "alice"), CREATE);
    assert_eq!(created, json!({"id":"work","owner":"alice","workers":[]}));
    fails(&mut at(root), SHOW, 2, "pin an identity");
    fails(at(root).args(["--agent", "bob"]), SHOW, 1, "access denied");
    fails(
        at(root).args(["--agent", "alice"]),
        &["pod", "show"],
        2,
        "requires --pod",
    );
    assert_eq!(
        output(at(root).args(["--agent", "alice"]), SHOW),
        json!({"id":"work","owner":"alice","workers":[],"subpods":[]})
    );
}

// Ticket 12 AC 2, functional
#[test]
fn pod_concurrent_create_preserves_winner() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let barrier = Barrier::new(2);
    let results = thread::scope(|scope| {
        let jobs: Vec<_> = ["alice", "bob"]
            .into_iter()
            .map(|actor| {
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    let result = at(root)
                        .args(["--agent", actor])
                        .args(CREATE)
                        .output()
                        .unwrap();
                    (actor, result)
                })
            })
            .collect();
        jobs.into_iter()
            .map(|job| job.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(
        results
            .iter()
            .filter(|(_, out)| out.status.success())
            .count(),
        1
    );
    for (actor, result) in results {
        if result.status.success() {
            assert_eq!(
                output(at(root).args(["--agent", actor]), SHOW)["owner"],
                actor
            );
            let record = root.join("pods/work/pod.json");
            let before = fs::read(&record).unwrap();
            fails(
                at(root).args(["--agent", actor]),
                CREATE,
                1,
                "already exists",
            );
            assert_eq!(fs::read(record).unwrap(), before);
        } else {
            assert_eq!(result.status.code(), Some(1));
            assert!(
                String::from_utf8(result.stderr)
                    .unwrap()
                    .contains("already exists")
            );
            fails(at(root).args(["--agent", actor]), SHOW, 1, "access denied");
        }
    }
}

// Ticket 12 AC 5, functional
#[test]
fn subpod_create_and_show_require_parent_owner() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let child = ["--agent", "alice", "pod", "create", "relay/frontend"];
    fails(&mut at(root), &child, 1, "does not exist");
    create(root, "alice", "relay");
    create(root, "bob", "other");
    fails(
        &mut at(root),
        &["--agent", "bob", "pod", "create", "relay/frontend"],
        1,
        "access denied",
    );
    for name in [
        "relay/../escape",
        "relay//frontend",
        "relay/frontend/next",
        "/relay",
    ] {
        fails(
            &mut at(root),
            &["--agent", "alice", "pod", "create", name],
            2,
            "invalid",
        );
    }
    assert_eq!(
        output(&mut at(root), &child),
        json!({"id":"relay/frontend","parent":"relay","owner":"alice","workers":[]})
    );
    create(root, "bob", "other/frontend");
    create(root, "alice", "relay/infrastructure");
    create(root, "alice", "relay/backend");
    assert_eq!(
        output(
            &mut at(root),
            &["--agent", "alice", "--pod", "relay", "pod", "show"],
        )["subpods"],
        json!(["relay/backend", "relay/frontend", "relay/infrastructure"])
    );
    let show_child = ["--pod", "relay/frontend", "pod", "show"];
    fails(
        at(root).args(["--agent", "bob"]),
        &show_child,
        1,
        "access denied",
    );
    let shown = output(at(root).args(["--agent", "alice"]), &show_child);
    assert_eq!(shown["parent"], "relay");
    assert_eq!(shown["subpods"], json!([]));
}

// Ticket 12 AC 5, functional
#[test]
fn subpod_concurrent_create_has_one_winner() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    create(root, "alice", "relay");
    let barrier = Barrier::new(2);
    let run = |purpose: &str| {
        barrier.wait();
        at(root)
            .args(["--agent", "alice", "pod", "create", "relay/frontend"])
            .args(["--purpose", purpose, "--json"])
            .output()
            .unwrap()
    };
    let results = thread::scope(|scope| {
        let first = scope.spawn(|| run("First purpose"));
        let second = run("Second purpose");
        [first.join().unwrap(), second]
    });
    let stored: Value = serde_json::from_slice(
        &fs::read(root.join("pods/relay/subpods/frontend/pod.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(results.iter().filter(|out| out.status.success()).count(), 1);
    let failure = results.iter().find(|out| !out.status.success()).unwrap();
    assert_eq!(failure.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&failure.stderr).contains("already exists"));
    let winner = results.iter().find(|out| out.status.success()).unwrap();
    let created: Value = serde_json::from_slice(&winner.stdout).unwrap();
    assert_eq!(stored, created);
    assert_eq!(stored["id"], "relay/frontend");
    assert_eq!(stored["parent"], "relay");
    assert_eq!(stored["owner"], "alice");
    assert_eq!(stored["workers"], json!([]));
}

// Ticket 12 AC 7, functional
#[test]
fn pod_purpose_is_optional_and_validated() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    create(root, "alice", "relay");
    let commands = ["--agent", "alice", "pod", "create", "relay/outcome-a"];
    let too_long = "é".repeat(129);
    for invalid in [" ", "a\nb", &too_long] {
        fails(
            at(root).args(commands),
            &["--purpose", invalid],
            2,
            "invalid",
        );
    }
    let purpose = "Outcome: ship billing";
    assert_eq!(
        output(at(root).args(commands), &["--purpose", purpose])["purpose"],
        purpose
    );
    let no_purpose = create(root, "alice", "relay/outcome-b");
    assert!(no_purpose.get("purpose").is_none());
    assert_eq!(
        output(
            &mut at(root),
            &[
                "--agent",
                "alice",
                "--pod",
                "relay/outcome-a",
                "pod",
                "show"
            ],
        )["purpose"],
        purpose
    );
}

// Ticket 12 AC 4, functional
#[test]
fn unscoped_operations_cannot_reach_pod_data() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    create(root, "alice", "work");
    create(root, "alice", "work/work");
    let relay = Relay::new(LocalDirStorage::new(root).unwrap());
    let write_pod = |id: &str| {
        relay
            .with_pod_data(
                &id.parse().unwrap(),
                &"alice".parse().unwrap(),
                |scoped, thread| {
                    scoped.send(
                        thread,
                        OutgoingMessage {
                            id: ID.parse().unwrap(),
                            from: "alice".parse().unwrap(),
                            to: vec!["bob".parse().unwrap()],
                            body: format!("private {id} message"),
                        },
                    )
                },
            )
            .unwrap()
    };
    let pod_message = write_pod("work");
    let subpod_message = write_pod("work/work");

    let inbox = ["inbox", "--recipient", "bob"];
    let history = ["thread", "--thread", "work"];
    let reply = ["reply", "--parent", ID, "--body", "reply"];
    let handoff = [
        "handoff", "--thread", "work", "--stream", "build", "--to", "bob", "--body", "handoff",
    ];
    for args in [SEND, &inbox, &history, &reply, &handoff] {
        fails(
            at(root).args(["--agent", "alice", "--pod", "work"]),
            args,
            2,
            "--pod",
        );
    }
    fails(
        at(root).args(["--agent", "alice", "--pod", "work/work"]),
        &history,
        2,
        "--pod",
    );
    for action in [None, Some("renew"), Some("complete"), Some("write")] {
        let mut args = claim_args(action, "alice");
        if action.is_some() {
            args.extend(["--epoch", "1"]);
        }
        if action == Some("write") {
            args.extend(["--body", "result"]);
        }
        fails(
            at(root).args(["--agent", "alice", "--pod", "work"]),
            &args,
            2,
            "--pod",
        );
    }
    let args = claim_args(None, "alice");
    fails(&mut at(root), &args, 1, "does not exist");
    fails(
        at(root).args(["--agent", "alice"]),
        &reply,
        1,
        "not committed",
    );
    assert_eq!(output(&mut at(root), &history), json!([]));
    assert_eq!(output(&mut at(root), &inbox), json!([]));

    mcp::assert_pod_scope(root);
    http::assert_pod_scope(root);

    let ordinary = output(&mut at(root), SEND);
    assert_eq!(ordinary["id"], ID);
    assert_eq!(ordinary["seq"], 0);
    assert_eq!(output(&mut at(root), &history), json!([ordinary]));
    assert_eq!(output(&mut at(root), &args)["epoch"], 1);
    assert_eq!(write_pod("work"), pod_message);
    assert_eq!(write_pod("work/work"), subpod_message);
}

pub(super) fn probe_mcp_pod_scope(mut call: impl FnMut(&str, Value) -> Value) {
    let mut requests = vec![
        ("thread", json!({"thread":"work"})),
        ("inbox", json!({"recipient":"bob"})),
        ("reply", json!({"parent":ID,"body":"reply"})),
        (
            "send",
            json!({"thread":"work","id":ID,"to":["bob"],"body":"send"}),
        ),
        (
            "handoff",
            json!({"thread":"work","stream":"build","to":["bob"],"body":"handoff"}),
        ),
    ];
    for action in ["claim", "renew", "complete", "write"] {
        let mut args = json!({"action":action,"recipient":"bob","id":ID});
        if action != "claim" {
            args["epoch"] = json!(1);
        }
        if action == "write" {
            args["body"] = json!("result");
        }
        requests.push(("claim", args));
    }
    for pod in ["work", "work/work"] {
        for (tool, args) in &requests {
            let mut args = args.clone();
            args["pod"] = json!(pod);
            let result = call(tool, args);
            assert_eq!(result["isError"], true, "{tool}: {result}");
            assert!(
                result["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("invalid arguments")
            );
        }
    }
    for (tool, args) in [
        ("thread", json!({"thread":"work"})),
        ("inbox", json!({"recipient":"bob"})),
    ] {
        let result = call(tool, args);
        assert_eq!(result["isError"], false, "{result}");
        assert_eq!(result["content"][0]["text"], "[]");
    }
    for (tool, args) in [
        ("reply", json!({"parent":ID,"body":"reply"})),
        ("claim", json!({"action":"claim","recipient":"bob","id":ID})),
    ] {
        let result = call(tool, args);
        assert_eq!(result["isError"], true, "{result}");
    }
}
