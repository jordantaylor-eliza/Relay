use std::{
    fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{Barrier, mpsc},
    thread,
    time::Duration,
};

use serde_json::{Value, json};
use tempfile::tempdir;

use super::{ID, SECOND_ID, SEND, at, claim_args, fails, http, mcp, output};

const SHOW: &[&str] = &["--pod", "work", "pod", "show"];
const CREATE: &[&str] = &["pod", "create", "work"];

fn create(root: &Path, actor: &str, pod: &str) -> Value {
    output(&mut at(root), &["--agent", actor, "pod", "create", pod])
}

fn pod_output(root: &Path, actor: &str, pod: &str, args: &[&str]) -> Value {
    output(at(root).args(["--agent", actor, "--pod", pod]), args)
}

fn grant(root: &Path, actor: &str, pod: &str, agent: &str) -> Value {
    pod_output(root, actor, pod, &["pod", "grant", agent])
}

fn deny(root: &Path, actor: &str, pod: &str, args: &[&str], message: &str) {
    fails(
        at(root).args(["--agent", actor, "--pod", pod]),
        args,
        1,
        message,
    );
}

#[test]
fn pod_list_parent_scope_filters_to_current_memberships() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    for pod in [
        "work",
        "work/child",
        "work/sibling",
        "work-other",
        "work-other/child",
    ] {
        create(root, "alice", pod);
    }
    for pod in ["work/child", "work-other", "work-other/child"] {
        grant(root, "alice", pod, "bob");
    }
    let child = json!({"id":"work/child","role":"worker"});
    let scoped = json!({"actor":"bob","pods":[child.clone()]});
    let unscoped = json!({"actor":"bob","pods":[
        {"id":"work-other","role":"worker"}, {"id":"work-other/child","role":"worker"}, child
    ]});
    let list = |args: &[&str]| output(at(root).args(["--agent", "bob", "pod", "list"]), args);
    assert_eq!(list(&["work/*"]), scoped);
    assert_eq!(list(&[]), unscoped);
    assert_eq!(
        output(
            at(root).args(["--agent", "alice"]),
            &["pod", "list", "work/*"]
        ),
        json!({"actor":"alice","pods":[
            {"id":"work","role":"owner"},
            {"id":"work/child","role":"owner"},
            {"id":"work/sibling","role":"owner"}
        ]})
    );
    fails(
        &mut at(root),
        &["pod", "list", "work/*"],
        2,
        "pin an identity",
    );

    let mut mcp = mcp::Client::start(root, Some("bob"), None);
    assert_eq!(mcp.call("pod_list", json!({"scope":"work/*"})), scoped);
    assert_eq!(mcp.call("pod_list", json!({})), unscoped);
    for invalid in ["work", "*", "work/**", "work/child/*"] {
        fails(
            at(root).args(["--agent", "bob"]),
            &["pod", "list", invalid],
            2,
            "invalid or missing value",
        );
        mcp.tool_error("pod_list", json!({"scope":invalid}), "invalid arguments");
    }
    mcp.tool_error("pod_list", json!({"scope":null}), "invalid arguments");
    pod_output(root, "alice", "work/child", &["pod", "revoke", "bob"]);
    assert_eq!(list(&["work/*"]), json!({"actor":"bob","pods":[]}));
    assert_eq!(
        mcp.call("pod_list", json!({"scope":"work/*"})),
        json!({"actor":"bob","pods":[]})
    );
    mcp.finish();
}

#[test]
fn project_inbox_cli_and_mcp_reject_overrides_and_wildcard_writes() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    for pod in ["work", "work/child"] {
        create(root, "alice", pod);
    }
    grant(root, "alice", "work/child", "bob");
    let message = pod_output(
        root,
        "alice",
        "work/child",
        &["send", "--to", "bob", "--body", "child inbox"],
    );
    let exact = json!([{"message":message}]);
    let project = json!([{"pod":"work/child","entries":exact.clone()}]);
    assert_eq!(pod_output(root, "bob", "work/child", &["inbox"]), exact);
    assert_eq!(pod_output(root, "bob", "work/*", &["inbox"]), project);
    assert_eq!(
        output(&mut at(root), &["inbox", "--recipient", "bob"]),
        json!([])
    );
    let text = at(root)
        .args(["--agent", "bob", "--pod", "work/*", "inbox"])
        .assert()
        .success();
    assert!(String::from_utf8_lossy(&text.get_output().stdout).contains("Pod work/child\n"));
    fails(
        &mut at(root),
        &["--pod", "work/*", "inbox"],
        2,
        "pin an identity",
    );
    fails(
        at(root).args(["--agent", "bob", "--pod", "work/*"]),
        &["inbox", "--recipient", "bob"],
        2,
        "do not accept --recipient",
    );
    let rejected = fails(
        at(root).args(["--agent", "alice", "--pod", "work/*"]),
        &["send", "--to", "bob", "--body", "sensitive-text"],
        2,
        "requires inbox",
    );
    assert!(!String::from_utf8_lossy(&rejected.get_output().stderr).contains("sensitive-text"));
    fails(
        at(root).args(["--agent", "bob", "--pod", "work/child"]),
        &["inbox", "--watch"],
        1,
        "outside pass one",
    );

    let mut unpinned = mcp::Client::start(root, None, None);
    unpinned.tool_error(
        "pod_inboxes",
        json!({"scope":"work/*"}),
        "require a pinned identity",
    );
    unpinned.finish();
    let mut mcp = mcp::Client::start(root, Some("bob"), None);
    assert_eq!(mcp.call("pod_inboxes", json!({"scope":"work/*"})), project);
    assert_eq!(mcp.call("inbox", json!({"pod":"work/child"})), exact);
    for args in [
        json!({"scope":"work/*", "recipient":"bob"}),
        json!({"scope":"work/*", "actor":"sensitive-text"}),
        json!({"scope":"work/*", "agent":"alice"}),
        json!({"scope":"work"}),
        json!({}),
    ] {
        mcp.tool_error("pod_inboxes", args, "invalid arguments");
    }
    mcp.tool_error(
        "send",
        json!({"pod":"work/*", "to":["alice"], "body":"sensitive-text"}),
        "invalid arguments",
    );
    mcp.finish();
    assert_eq!(
        pod_output(root, "alice", "work/child", &["thread"]),
        json!([message])
    );
}

// Ticket 39 AC 2, functional
#[test]
fn cli_project_inbox_preserves_full_history() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    create(root, "alice", "work");
    grant(root, "alice", "work", "bob");
    for _ in 0..101 {
        pod_output(
            root,
            "alice",
            "work",
            &["send", "--to", "bob", "--body", "work"],
        );
    }

    let inboxes = pod_output(root, "bob", "work/*", &["inbox"]);
    assert_eq!(inboxes.as_array().unwrap().len(), 1);
    assert_eq!(inboxes[0]["pod"], "work");
    let mut sequences: Vec<_> = inboxes[0]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["message"]["seq"].as_u64().unwrap())
        .collect();
    sequences.sort_unstable();
    assert!(sequences.into_iter().eq(0..=100));
}

#[test]
fn project_inbox_watch_drops_revoked_scopes() {
    struct Watch(Child);
    impl Drop for Watch {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let dir = tempdir().unwrap();
    let root = dir.path();
    for pod in ["work", "work/child"] {
        create(root, "alice", pod);
        grant(root, "alice", pod, "bob");
    }
    let message = pod_output(
        root,
        "alice",
        "work/child",
        &["send", "--to", "bob", "--body", "child inbox"],
    );
    let mut watch = Watch(
        Command::new(assert_cmd::cargo::cargo_bin!("relay"))
            .env_remove("RELAY_AGENT")
            .env_remove("RELAY_ROOT")
            .arg("--root")
            .arg(root)
            .args([
                "--agent", "bob", "--pod", "work/*", "inbox", "--watch", "--json",
            ])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let stdout = watch.0.stdout.take().unwrap();
    let (sender, snapshots) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            if sender.send(line.unwrap()).is_err() {
                break;
            }
        }
    });
    let next = || {
        let line = snapshots.recv_timeout(Duration::from_secs(20)).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()
    };
    let parent = json!({"pod":"work","entries":[]});
    assert_eq!(
        next(),
        json!([parent.clone(), {"pod":"work/child","entries":[{"message":message}]}])
    );
    pod_output(root, "alice", "work/child", &["pod", "revoke", "bob"]);
    assert_eq!(next(), json!([parent]));
    let message = pod_output(
        root,
        "alice",
        "work",
        &["send", "--to", "bob", "--body", "new inbox entry"],
    );
    assert_eq!(
        next(),
        json!([{"pod":"work","entries":[{"message":message}]}])
    );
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
    let write_pod = |pod: &str| {
        pod_output(
            root,
            "alice",
            pod,
            &[
                "send",
                "--id",
                ID,
                "--to",
                "bob",
                "--body",
                &format!("private {pod} message"),
            ],
        )
    };
    for pod in ["work", "work/work"] {
        grant(root, "alice", pod, "bob");
    }
    let pod_message = write_pod("work");
    let subpod_message = write_pod("work/work");

    let inbox = ["inbox", "--recipient", "bob"];
    let history = ["thread", "--thread", "work"];
    let reply = ["reply", "--parent", ID, "--body", "reply"];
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

pub(super) fn pod_mcp_output(result: Value) -> Value {
    assert_eq!(result["isError"], false, "{result}");
    serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
}

pub(super) fn pod_mcp_denied(result: Value, expected: &str) {
    assert_eq!(result["isError"], true, "{result}");
    assert!(
        result["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains(expected),
        "{result}"
    );
}

pub(super) fn seed_pod_scope(root: &Path) {
    create(root, "alice", "work");
    create(root, "alice", "work/work");
    create(root, "alice", "work/sibling");
    create(root, "alice", "other");
    for pod in ["work/work", "other"] {
        // Bob has independently granted access to two scopes, both with their own UUID lookup.
        grant(root, "alice", pod, "bob");
    }
    pod_output(
        root,
        "alice",
        "work/work",
        &[
            "handoff",
            "--id",
            ID,
            "--to",
            "bob",
            "--stream",
            "build",
            "--body",
            "Child only",
        ],
    );
}

pub(super) fn exercise_mcp_pod_access(mut call: impl FnMut(&str, &str, Value) -> Value) {
    let selected = "work/work";
    for (tool, args, expected) in [
        (
            "send",
            json!({"pod":selected, "from":"alice", "body":"forged"}),
            "conflicts with the pinned identity",
        ),
        (
            "reply",
            json!({"pod":selected, "parent":ID, "from":"alice", "body":"forged"}),
            "conflicts with the pinned identity",
        ),
        (
            "thread",
            json!({"pod":selected,"thread":"other"}),
            "thread must match",
        ),
        (
            "reply",
            json!({"pod":selected,"parent":ID,"thread":"other","body":"wrong thread"}),
            "thread must match",
        ),
        (
            "inbox",
            json!({"pod":selected,"recipient":"alice"}),
            "access denied",
        ),
        (
            "claim",
            json!({"pod":selected,"action":"claim","id":ID,"recipient":"alice"}),
            "access denied",
        ),
        (
            "claim",
            json!({"pod":selected,"action":"claim","id":ID,"claimer":"alice"}),
            "conflicts with the pinned identity",
        ),
        ("thread", json!({"pod":"work"}), "access denied"),
        ("thread", json!({"pod":"work/sibling"}), "access denied"),
        (
            "thread",
            json!({"pod":null,"thread":"work"}),
            "invalid arguments",
        ),
        (
            "send",
            json!({"pod":"work/../other","body":"bad scope"}),
            "invalid arguments",
        ),
        (
            "reply",
            json!({"pod":"other","parent":ID,"body":"wrong pod"}),
            "not committed",
        ),
        (
            "claim",
            json!({"pod":"other","action":"claim","id":ID}),
            "does not exist",
        ),
    ] {
        pod_mcp_denied(call("bob", tool, args), expected);
    }
    for (tool, args) in [
        ("pod_show", json!({"pod":selected})),
        ("thread", json!({"pod":selected})),
        ("send", json!({"pod":selected,"body":"outsider"})),
    ] {
        pod_mcp_denied(call("carol", tool, args), "access denied");
    }
    let history = pod_mcp_output(call("bob", "thread", json!({"pod":selected})));
    assert_eq!(history[0]["id"], ID);
    assert_eq!(history[0]["thread"], "work");
    let lease = pod_mcp_output(call(
        "bob",
        "claim",
        json!({"pod":selected,"action":"claim","id":ID}),
    ));
    assert_eq!(lease["holder"], "bob");
    let sent = pod_mcp_output(call(
        "bob",
        "send",
        json!({"pod":selected,"id":SECOND_ID,"body":"ready","to":["alice"]}),
    ));
    assert_eq!(sent["from"], "bob");
    assert_eq!(sent["seq"], 1);
    probe_mcp_pod_scope(|tool, args| call("bob", tool, args));

    pod_mcp_denied(
        call("bob", "pod_revoke", json!({"pod":selected,"agent":"alice"})),
        "access denied",
    );
    for tool in ["steer", "handoff"] {
        let mut args = json!({"pod":selected,"stream":"build","body":"forged direction"});
        if tool == "handoff" {
            args["all"] = json!(true);
        }
        pod_mcp_denied(call("bob", tool, args), "access denied");
    }
    pod_mcp_output(call(
        "alice",
        "pod_revoke",
        json!({"pod":selected,"agent":"bob"}),
    ));
    for (tool, args) in [
        ("pod_show", json!({"pod":selected})),
        ("thread", json!({"pod":selected})),
        ("inbox", json!({"pod":selected})),
        (
            "send",
            json!({"pod":selected,"id":SECOND_ID,"body":"ready","to":["alice"]}),
        ),
        (
            "claim",
            json!({"pod":selected,"action":"write","id":ID,"epoch":lease["epoch"],"body":"late"}),
        ),
        (
            "claim",
            json!({"pod":selected,"action":"renew","id":ID,"epoch":lease["epoch"],"ttl":30}),
        ),
        (
            "claim",
            json!({"pod":selected,"action":"complete","id":ID,"epoch":lease["epoch"]}),
        ),
    ] {
        pod_mcp_denied(call("bob", tool, args), "access denied");
    }
    assert_eq!(
        pod_mcp_output(call("bob", "thread", json!({"pod":"other"}))),
        json!([])
    );
    assert_eq!(
        pod_mcp_output(call("alice", "thread", json!({"pod":selected})))
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

// Ticket 11 AC 1, functional
#[test]
fn pod_cli_and_stdio_require_pins() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    seed_pod_scope(root);
    let pod = "work/work";
    for args in [
        &["thread"][..],
        &["inbox"],
        &["send", "--from", "alice", "--body", "forged"],
        &[
            "reply", "--parent", ID, "--from", "alice", "--body", "forged",
        ],
        &[
            "claim",
            "--id",
            ID,
            "--recipient",
            "bob",
            "--claimer",
            "bob",
        ],
        &["steer", "--stream", "build", "--body", "forged"],
        &["handoff", "--all", "--stream", "build", "--body", "forged"],
        &["pod", "show"],
        &["pod", "grant", "carol"],
        &["pod", "revoke", "bob"],
    ] {
        fails(at(root).args(["--pod", pod]), args, 2, "pin an identity");
    }
    fails(
        at(root).args(["--agent", "bob", "--pod", pod]),
        &["send", "--from", "alice", "--body", "forged"],
        2,
        "conflicts with the pinned identity",
    );
    fails(
        at(root).args(["--agent", "bob", "--pod", pod]),
        &["claim", "--id", ID, "--claimer", "alice"],
        2,
        "conflicts with the pinned identity",
    );
    deny(
        root,
        "bob",
        pod,
        &["thread", "--thread", "other"],
        "thread must match",
    );
    deny(
        root,
        "bob",
        pod,
        &["inbox", "--recipient", "alice"],
        "access denied",
    );
    deny(
        root,
        "bob",
        pod,
        &["claim", "--id", ID, "--recipient", "alice"],
        "access denied",
    );
    deny(
        root,
        "bob",
        "other",
        &["reply", "--parent", ID, "--body", "wrong pod"],
        "not committed",
    );
    for (actor, scope) in [("bob", "work"), ("bob", "work/sibling"), ("carol", pod)] {
        deny(root, actor, scope, &["thread"], "access denied");
    }
    assert_eq!(
        output(&mut at(root), &["thread", "--thread", "work"]),
        json!([])
    );
    assert_eq!(
        output(&mut at(root), &["inbox", "--recipient", "bob"]),
        json!([])
    );
    fails(
        at(root).args(["--agent", "bob"]),
        &["reply", "--parent", ID, "--body", "wrong namespace"],
        1,
        "not committed",
    );
    let mut unpinned = mcp::Client::start(root, None, None);
    for (tool, args) in [
        ("thread", json!({"pod":pod})),
        ("inbox", json!({"pod":pod,"recipient":"bob"})),
        ("send", json!({"pod":pod,"from":"alice","body":"forged"})),
        (
            "claim",
            json!({"pod":pod,"action":"claim","recipient":"bob","claimer":"bob","id":ID}),
        ),
        ("steer", json!({"pod":pod,"stream":"build","body":"forged"})),
        ("pod_show", json!({"pod":pod})),
        ("pod_grant", json!({"pod":pod,"agent":"carol"})),
        ("pod_revoke", json!({"pod":pod,"agent":"bob"})),
    ] {
        unpinned.tool_error(tool, args, "require a pinned identity");
    }
    unpinned.finish();
    let mut clients =
        ["alice", "bob", "carol"].map(|actor| mcp::Client::start(root, Some(actor), None));
    exercise_mcp_pod_access(|actor, tool, args| {
        clients[match actor {
            "alice" => 0,
            "bob" => 1,
            _ => 2,
        }]
        .tool(tool, args)
    });
    for client in clients {
        client.finish();
    }
    deny(root, "bob", pod, &["thread"], "access denied");
    deny(
        root,
        "bob",
        pod,
        &[
            "claim", "write", "--id", ID, "--epoch", "1", "--body", "late",
        ],
        "access denied",
    );
}

// Ticket 11 AC 2, functional
#[test]
fn pod_owner_manages_workers_over_mcp() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    create(root, "alice", "project");
    create(root, "alice", "project/frontend");
    let pod = "project/frontend";
    let mut owner = mcp::Client::start(root, None, Some("alice"));
    let mut worker = mcp::Client::start(root, Some("bob"), None);
    let first = owner.call("send", json!({"pod":pod,"id":ID,"body":"Earlier"}));
    worker.tool_error("thread", json!({"pod":pod}), "access denied");
    owner.tool_error(
        "pod_grant",
        json!({"pod":pod,"agent":"bob","actor":"bob"}),
        "invalid arguments",
    );
    let roster = owner.call("pod_grant", json!({"pod":pod,"agent":"bob"}));
    assert_eq!(roster["workers"], json!([{"agent":"bob","state":"active"}]));
    assert_eq!(
        owner.call("pod_grant", json!({"pod":pod,"agent":"bob"})),
        roster
    );
    assert_eq!(worker.call("thread", json!({"pod":pod})), json!([first]));
    assert_eq!(
        worker.call("pod_show", json!({"pod":pod}))["workers"],
        roster["workers"]
    );
    worker.tool_error(
        "pod_grant",
        json!({"pod":pod,"agent":"carol"}),
        "access denied",
    );
    let future = owner.call("send", json!({"pod":pod,"to":["bob"],"body":"Later"}));
    assert_eq!(
        worker.call("inbox", json!({"pod":pod})),
        json!([{"message":future}])
    );
    let revoked = owner.call("pod_revoke", json!({"pod":pod,"agent":"bob"}));
    assert_eq!(
        revoked["workers"],
        json!([{"agent":"bob","state":"revoked"}])
    );
    assert_eq!(
        owner.call("pod_revoke", json!({"pod":pod,"agent":"bob"})),
        revoked
    );
    owner.tool_error(
        "pod_grant",
        json!({"pod":pod,"agent":"bob"}),
        "cannot be granted again",
    );
    worker.tool_error("pod_show", json!({"pod":pod}), "access denied");
    owner.finish();
    worker.finish();
}

// Ticket 11 AC 3, functional
#[test]
fn pod_members_reply_handoff_and_fence_own_claims() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let pod = "work";
    create(root, "alice", pod);
    grant(root, "alice", pod, "bob");
    deny(
        root,
        "bob",
        pod,
        &["send", "--to", "carol", "--body", "wrong target"],
        "current members",
    );
    deny(
        root,
        "bob",
        pod,
        &[
            "handoff", "--stream", "build", "--to", "bob", "--body", "to self",
        ],
        "one other member",
    );
    deny(
        root,
        "bob",
        pod,
        &[
            "handoff", "--stream", "build", "--to", "alice", "--to", "bob", "--body", "two",
        ],
        "one other member",
    );
    for (sender, recipient) in [("alice", "bob"), ("bob", "alice")] {
        let message = pod_output(
            root,
            sender,
            pod,
            &[
                "handoff", "--stream", "build", "--to", recipient, "--body", "Work",
            ],
        );
        let uuid = message["id"].as_str().unwrap();
        deny(
            root,
            sender,
            pod,
            &["claim", "--id", uuid, "--recipient", recipient],
            "access denied",
        );
        let lease = pod_output(root, recipient, pod, &["claim", "--id", uuid, "--ttl", "1"]);
        assert_eq!(lease["epoch"], 1);
        assert_eq!(lease["holder"], recipient);
        let renewed = pod_output(
            root,
            recipient,
            pod,
            &[
                "claim", "renew", "--id", uuid, "--epoch", "1", "--ttl", "30",
            ],
        );
        assert!(renewed["expiresAt"].as_str().unwrap() > lease["expiresAt"].as_str().unwrap());
        let reply = pod_output(
            root,
            recipient,
            pod,
            &[
                "reply", "--parent", uuid, "--thread", pod, "--to", sender, "--body", "Received",
            ],
        );
        assert_eq!(reply["content"]["replyTo"], uuid);
        let written = pod_output(
            root,
            recipient,
            pod,
            &[
                "claim", "write", "--id", uuid, "--epoch", "1", "--body", "Ready",
            ],
        );
        assert_eq!(written["holder"], recipient);
        assert_eq!(
            pod_output(
                root,
                recipient,
                pod,
                &["claim", "complete", "--id", uuid, "--epoch", "1"]
            )["holder"],
            Value::Null
        );
        assert_eq!(
            pod_output(root, recipient, pod, &["claim", "--id", uuid])["epoch"],
            2
        );
        deny(
            root,
            recipient,
            pod,
            &[
                "claim", "write", "--id", uuid, "--epoch", "1", "--body", "stale",
            ],
            "lease fence mismatch",
        );
        let inbox = pod_output(root, recipient, pod, &["inbox"]);
        let entry = inbox
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["message"]["id"] == uuid)
            .unwrap();
        assert_eq!(entry["claimResult"], written);
        assert_eq!(entry["lease"]["epoch"], 2);
    }
}

// Ticket 11 AC 4, functional
#[test]
fn pod_worker_cannot_broadcast_or_steer() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let pod = "work/frontend";
    create(root, "alice", "work");
    create(root, "alice", pod);
    let steer = ["steer", "--stream", "build", "--body", "Direction"];
    deny(root, "alice", pod, &steer, "at least one other");
    grant(root, "alice", pod, "bob");
    for args in [
        &steer[..],
        &[
            "handoff",
            "--all",
            "--stream",
            "build",
            "--body",
            "Direction",
        ],
    ] {
        deny(root, "bob", pod, args, "access denied");
    }
    fails(
        at(root).args(["--agent", "alice", "--pod", pod]),
        &[
            "handoff",
            "--all",
            "--to",
            "bob",
            "--stream",
            "build",
            "--body",
            "ambiguous",
        ],
        2,
        "conflicting arguments",
    );
    let mut owner = mcp::Client::start(root, Some("alice"), None);
    let mut worker = mcp::Client::start(root, Some("bob"), None);
    worker.tool_error(
        "steer",
        json!({"pod":pod,"stream":"build","body":"forged"}),
        "access denied",
    );
    worker.tool_error(
        "handoff",
        json!({"pod":pod,"stream":"build","all":true,"body":"forged"}),
        "access denied",
    );
    for to in [json!([]), json!(["bob"])] {
        owner.tool_error(
            "handoff",
            json!({"pod":pod,"stream":"build","all":true,"to":to,"body":"ambiguous"}),
            "explicit recipient",
        );
    }
    assert_eq!(owner.call("thread", json!({"pod":pod})), json!([]));
    let direction = pod_output(root, "alice", pod, &steer);
    assert_eq!(direction["content"]["type"], "steer");
    assert_eq!(direction["to"], json!(["bob"]));
    let handoff = owner.call(
        "handoff",
        json!({"pod":pod,"stream":"build","all":true,"body":"Work"}),
    );
    assert_eq!(handoff["content"]["type"], "handoff");
    assert_eq!(
        worker.call("inbox", json!({"pod":pod})),
        json!([{"message":direction},{"message":handoff}])
    );
    owner.finish();
    worker.finish();
}

// Ticket 11 AC 7, functional
#[test]
fn pod_three_local_agents_share_one_root() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let pod = "relay/frontend";
    create(root, "lead", "relay");
    create(root, "lead", pod);
    grant(root, "lead", "relay", "ada");
    deny(root, "ada", pod, &["thread"], "access denied");
    for worker in ["zoe", "ada"] {
        grant(root, "lead", pod, worker);
    }
    let update = pod_output(
        root,
        "ada",
        pod,
        &["send", "--to", "lead", "--body", "Ready"],
    );
    assert_eq!(update["from"], "ada");
    deny(
        root,
        "ada",
        pod,
        &["steer", "--stream", "review", "--body", "Direction"],
        "access denied",
    );
    let direction = pod_output(
        root,
        "lead",
        pod,
        &[
            "steer",
            "--stream",
            "review",
            "--body",
            "Review the checkout flow",
        ],
    );
    assert_eq!(direction["to"], json!(["ada", "zoe"]));
    let job = pod_output(
        root,
        "lead",
        pod,
        &[
            "handoff",
            "--stream",
            "review",
            "--to",
            "zoe",
            "--body",
            "Take the review",
        ],
    );
    let uuid = job["id"].as_str().unwrap();
    assert_eq!(
        pod_output(root, "zoe", pod, &["claim", "--id", uuid])["epoch"],
        1
    );
    pod_output(root, "lead", pod, &["pod", "revoke", "zoe"]);
    deny(root, "zoe", pod, &["thread"], "access denied");
    deny(
        root,
        "zoe",
        pod,
        &[
            "claim", "write", "--id", uuid, "--epoch", "1", "--body", "Late",
        ],
        "access denied",
    );
    assert_eq!(
        pod_output(root, "ada", pod, &["thread"]),
        json!([update, direction, job])
    );
}
