use std::{path::Path, str, sync::Barrier, thread};

use assert_cmd::{Command, assert::Assert};
use serde_json::{Value, json};
use tempfile::tempdir;

#[path = "functional/http.rs"]
mod http;
#[path = "functional/join.rs"]
mod join;
#[path = "functional/mcp.rs"]
mod mcp;
#[path = "functional/onboarding.rs"]
mod onboarding;
#[path = "functional/pods.rs"]
mod pods;

const ID: &str = "89f9a840-9ab3-42fd-a6c4-48c82d919977";
const SECOND_ID: &str = "a296d943-bcc5-4410-979c-a9bb9a845df1";
const SEND: &[&str] = &[
    "send",
    "--thread",
    "work",
    "--from",
    "alice",
    "--to",
    "bob",
    "--to",
    "carol",
    "--id",
    ID,
    "--body",
    "First message",
];

fn relay() -> Command {
    let mut command = assert_cmd::cargo::cargo_bin_cmd!("relay");
    command.env_remove("RELAY_ROOT").env_remove("RELAY_AGENT");
    command
}

fn at(root: &Path) -> Command {
    let mut command = relay();
    command.arg("--root").arg(root);
    command
}

fn output(command: &mut Command, args: &[&str]) -> Value {
    let result = command
        .args(args)
        .arg("--json")
        .assert()
        .success()
        .stderr("");
    serde_json::from_slice(&result.get_output().stdout).unwrap()
}

fn fails(command: &mut Command, args: &[&str], code: i32, message: &str) -> Assert {
    let result = command.args(args).assert().code(code).stdout("");
    assert!(
        str::from_utf8(&result.get_output().stderr)
            .unwrap()
            .contains(message),
        "{result}"
    );
    result
}

#[test]
fn workspace_smoke() {
    relay().arg("--help").assert().success();
}

// Ticket 34 AC 1, functional
#[test]
fn fresh_relay_root_has_no_pods_or_messages() {
    let home = tempdir().unwrap();
    let root = home.path().join("new-root");
    let mut client = mcp::Client::start(&root, None, Some("owner"));
    assert_eq!(
        client.call("pod_list", json!({})),
        json!({"actor":"owner", "pods":[]})
    );
    client.finish();
    assert_eq!(
        output(at(&root).env("RELAY_AGENT", "owner"), &["inbox"]),
        json!([])
    );
    assert!(!root.join("pods").exists());
}

// AC 1, functional
#[test]
fn cli_send_inbox_thread_and_reply_round_trip() {
    let root = tempdir().unwrap();
    let root = root.path();
    let sent = output(&mut at(root), SEND);
    assert_eq!(sent["id"], ID);
    assert_eq!(sent["seq"], 0);
    assert_eq!(sent["from"], "alice");
    assert_eq!(sent["to"], json!(["bob", "carol"]));
    assert_eq!(
        sent["content"],
        json!({"type": "send", "body": "First message"})
    );
    assert_eq!(output(&mut at(root), SEND), sent);

    for recipient in ["bob", "carol"] {
        let inbox = output(&mut at(root), &["inbox", "--recipient", recipient]);
        assert_eq!(inbox, json!([{"message": sent}]));
    }
    assert_eq!(
        output(&mut at(root), &["thread", "--thread", "work"]),
        json!([sent])
    );

    let reply = output(
        &mut at(root),
        &[
            "reply", "--parent", ID, "--from", "bob", "--to", "alice", "--body", "Received",
        ],
    );
    assert_eq!(reply["thread"], "work");
    assert_eq!(reply["seq"], 1);
    assert_eq!(reply["content"]["replyTo"], ID);
    assert_eq!(
        output(
            &mut at(root),
            &["thread", "--thread", "work", "--after", "0"]
        ),
        json!([reply])
    );
    assert_eq!(
        output(&mut at(root), &["inbox", "--recipient", "alice"]),
        json!([{"message": reply}])
    );
}

#[test]
fn cli_concurrent_sends_share_one_thread() {
    let root = tempdir().unwrap();
    let root = root.path();
    let start = Barrier::new(2);
    let mut sent = thread::scope(|scope| {
        let writers = [("alice", ID), ("bob", SECOND_ID)].map(|(sender, id)| {
            let start = &start;
            scope.spawn(move || {
                start.wait();
                output(
                    &mut at(root),
                    &[
                        "send",
                        "--thread",
                        "work",
                        "--from",
                        sender,
                        "--to",
                        "carol",
                        "--id",
                        id,
                        "--body",
                        "Concurrent send",
                    ],
                )
            })
        });
        writers.map(|writer| writer.join().unwrap())
    });
    assert_eq!(sent[0]["id"], ID);
    assert_eq!(sent[1]["id"], SECOND_ID);
    sent.sort_unstable_by_key(|message| message["seq"].as_u64().unwrap());
    assert_eq!(sent[0]["seq"], 0);
    assert_eq!(sent[1]["seq"], 1);
    assert_eq!(
        output(&mut at(root), &["thread", "--thread", "work"]),
        json!(sent)
    );
}

// AC 1, functional
#[test]
fn cli_handoff_requires_to_and_stream() {
    let root = tempdir().unwrap();
    let root = root.path();
    let args = [
        "handoff",
        "--thread",
        "work",
        "--from",
        "alice",
        "--body",
        "Continue here",
    ];
    let mut missing_to = at(root);
    missing_to.args(args).args(["--stream", "demo"]);
    fails(&mut missing_to, &[], 2, "--to");
    let mut missing_stream = at(root);
    missing_stream.args(args).args(["--to", "bob"]);
    fails(&mut missing_stream, &[], 2, "--stream");

    let mut command = at(root);
    command.args(args);
    let sent = output(&mut command, &["--stream", "demo", "--to", "bob"]);
    assert_eq!(sent["seq"], 0);
    assert_eq!(
        sent["content"],
        json!({
            "type": "handoff", "body": "Continue here", "stream": "demo"
        })
    );
    assert_eq!(
        output(&mut at(root), &["inbox", "--recipient", "bob"]),
        json!([{"message": sent}])
    );
    assert_eq!(
        output(&mut at(root), &["thread", "--thread", "work"]),
        json!([sent])
    );
}

fn claim_args<'a>(action: Option<&'a str>, claimer: &'a str) -> Vec<&'a str> {
    let mut args = vec!["claim"];
    args.extend(action);
    args.extend(["--recipient", "bob", "--id", ID, "--claimer", claimer]);
    args
}

// AC 2, functional
#[test]
fn cli_claim_renew_write_and_complete() {
    let root = tempdir().unwrap();
    let root = root.path();
    let sent = output(&mut at(root), SEND);

    let claim = claim_args(None, "worker");
    let lease = output(at(root).args(&claim), &["--ttl", "1"]);
    assert_eq!(lease["holder"], "worker");
    assert_eq!(lease["epoch"], 1);
    assert_eq!(output(&mut at(root), &claim), lease);
    fails(
        &mut at(root),
        &claim_args(None, "other"),
        1,
        "already claimed",
    );

    let renew = claim_args(Some("renew"), "worker");
    let extended = output(at(root).args(&renew), &["--epoch", "1", "--ttl", "30"]);
    assert_eq!(extended["epoch"], 1);
    assert!(extended["expiresAt"].as_str().unwrap() > lease["expiresAt"].as_str().unwrap());

    let write = claim_args(Some("write"), "worker");
    let result = output(
        at(root).args(&write),
        &["--epoch", "1", "--body", "Outcome"],
    );
    assert_eq!(
        result,
        json!({"holder": "worker", "epoch": 1, "body": "Outcome"})
    );

    let complete = claim_args(Some("complete"), "worker");
    let released = output(at(root).args(&complete), &["--epoch", "1"]);
    assert_eq!(
        released,
        json!({
            "holder": null, "epoch": 1, "expiresAt": extended["expiresAt"]
        })
    );
    let inbox = output(&mut at(root), &["inbox", "--recipient", "bob"]);
    assert_eq!(
        inbox,
        json!([{"message": sent, "lease": released, "claimResult": result}])
    );
    assert_eq!(
        output(&mut at(root), &claim_args(None, "other"))["epoch"],
        2
    );
}

// AC 2, functional
#[test]
fn cli_write_rejects_missing_and_stale_epochs() {
    let root = tempdir().unwrap();
    let root = root.path();
    output(&mut at(root), SEND);
    output(&mut at(root), &claim_args(None, "worker"));
    output(
        at(root).args(claim_args(Some("complete"), "worker")),
        &["--epoch", "1"],
    );
    output(&mut at(root), &claim_args(None, "worker"));
    let write = claim_args(Some("write"), "worker");
    output(at(root).args(&write), &["--epoch", "2", "--body", "Kept"]);

    fails(at(root).args(&write), &["--body", "Other"], 2, "--epoch");
    fails(
        at(root).args(&write),
        &["--epoch", "1", "--body", "Other"],
        1,
        "lease fence mismatch",
    );
    fails(
        at(root).args(claim_args(Some("write"), "impostor")),
        &["--epoch", "2", "--body", "Other"],
        1,
        "lease fence mismatch",
    );
    let inbox = output(&mut at(root), &["inbox", "--recipient", "bob"]);
    assert_eq!(
        inbox[0]["claimResult"],
        json!({"holder": "worker", "epoch": 2, "body": "Kept"})
    );
}

// AC 3, functional
#[test]
fn cli_uses_flag_and_environment_roots() {
    let root = tempdir().unwrap();
    let flag = root.path().join("flag");
    let env = root.path().join("env");
    let sent = output(at(&flag).env("RELAY_ROOT", &env), SEND);
    assert!(!env.exists());
    let args = ["thread", "--thread", "work"];
    assert_eq!(output(relay().env("RELAY_ROOT", &env), &args), json!([]));
    assert_eq!(
        output(relay().env("RELAY_ROOT", &flag), &args),
        json!([sent])
    );
    fails(&mut relay(), &args, 2, "RELAY_ROOT");
    fails(relay().env("RELAY_ROOT", ""), &args, 2, "empty");
}

// AC 3, functional
#[test]
fn cli_rejects_out_of_scope_commands_and_flags() {
    for args in [
        &["sync"][..],
        &["inbox", "--watch"],
        &["inbox", "--recipient", "bob", "--watch", "--json"],
        &["viewer"],
        &["digests"],
        &["context-pack"],
        &["context", "pack"],
        &["--backend", "s3", "inbox"],
        &["inbox", "--backend=s3"],
        &["pods"],
        &["lessons"],
        &["focus"],
        &["summary"],
        &["pin"],
        &["exclude"],
        &["session", "end"],
    ] {
        fails(&mut relay(), args, 1, "outside pass one");
    }
}

#[test]
fn cli_pins_all_write_identities_and_allows_cross_agent_reads() {
    let root = tempdir().unwrap();
    let root = root.path();
    let pinned = [
        "send", "--thread", "work", "--to", "bob", "--id", ID, "--body", "Pinned",
    ];
    let sent = output(at(root).args(["--agent", "alice"]), &pinned);
    assert_eq!(sent["from"], "alice");

    let mut conflict = at(root);
    conflict
        .env("RELAY_AGENT", "alice")
        .args(["--agent", "bob"]);
    fails(&mut conflict, &pinned, 2, "conflicts with RELAY_AGENT");
    let mut conflict = at(root);
    conflict.args(["--agent", "alice"]).args(pinned);
    fails(&mut conflict, &["--agent", "bob"], 2, "unknown argument");
    let mut conflict = at(root);
    conflict.args(["--agent", "alice"]).args(pinned);
    fails(
        &mut conflict,
        &["--from", "bob"],
        2,
        "conflicts with the pinned identity",
    );

    let append_args = [
        &["reply", "--parent", ID, "--body", "Reply"][..],
        &[
            "handoff", "--thread", "work", "--stream", "demo", "--to", "bob", "--body", "Handoff",
        ],
    ];
    for args in append_args {
        let mut wrong_sender = at(root);
        wrong_sender.env("RELAY_AGENT", "alice").args(args);
        fails(
            &mut wrong_sender,
            &["--from", "bob"],
            2,
            "conflicts with the pinned identity",
        );
        let mut command = at(root);
        command
            .env("RELAY_AGENT", "alice")
            .args(["--agent", "alice"]);
        assert_eq!(output(&mut command, args)["from"], "alice");
    }
    let inbox = output(
        at(root).env("RELAY_AGENT", "alice"),
        &["inbox", "--recipient", "bob"],
    );
    assert_eq!(inbox[0]["message"], sent);
    assert_eq!(
        output(at(root).env("RELAY_AGENT", "bob"), &["inbox"]),
        inbox
    );

    for (action, options) in [
        (None, &["--ttl", "1"][..]),
        (Some("renew"), &["--epoch", "1", "--ttl", "30"]),
        (Some("write"), &["--epoch", "1", "--body", "Outcome"]),
        (Some("complete"), &["--epoch", "1"]),
    ] {
        let mut wrong_claimer = at(root);
        wrong_claimer.args(claim_args(action, "alice"));
        fails(
            wrong_claimer.env("RELAY_AGENT", "worker"),
            options,
            2,
            "conflicts with the pinned identity",
        );
        let mut args = claim_args(action, "unused");
        args.truncate(args.len() - 2);
        let mut command = at(root);
        command.args(args).env("RELAY_AGENT", "worker");
        let result = output(&mut command, options);
        assert_eq!(result["epoch"], 1);
        if action == Some("complete") {
            assert!(result["holder"].is_null());
        } else {
            assert_eq!(result["holder"], "worker");
        }
    }
}

#[test]
fn cli_reports_usage_and_runtime_errors_without_echoing_input() {
    let root = tempdir().unwrap();
    let root = root.path();
    let private_value = "secret/invalid";
    let result = fails(
        &mut at(root),
        &[
            "send",
            "--thread",
            private_value,
            "--from",
            "alice",
            "--body",
            "Hello",
        ],
        2,
        "--thread",
    );
    assert!(
        !str::from_utf8(&result.get_output().stderr)
            .unwrap()
            .contains(private_value)
    );
    fails(
        &mut at(root),
        &["send", "--thread", "work", "--body", "Missing sender"],
        2,
        "--from",
    );
    fails(
        &mut at(root),
        &[
            "reply",
            "--parent",
            ID,
            "--from",
            "alice",
            "--body",
            "No parent",
        ],
        1,
        "is not committed",
    );
    output(&mut at(root), SEND);
    fails(at(root).args(SEND), &["--id", SECOND_ID], 2, "conflict");
    fails(
        at(root).args(claim_args(None, "bob")),
        &["--ttl", "1441"],
        2,
        "--ttl",
    );
    for action in ["renew", "complete"] {
        fails(
            &mut at(root),
            &claim_args(Some(action), "bob"),
            2,
            "--epoch",
        );
        fails(
            at(root).args(claim_args(Some(action), "bob")),
            &["--epoch", "0"],
            2,
            "--epoch",
        );
    }
    fails(
        at(root).args(claim_args(None, "bob")),
        &["complete", "--epoch", "1"],
        2,
        "conflict",
    );
}

#[test]
fn cli_renders_readable_text_with_escaped_controls() {
    let root = tempdir().unwrap();
    let root = root.path();
    at(root)
        .args(["send", "--thread", "work", "--from", "alice", "--to", "bob"])
        .args(["--body", "hello\u{1b}[2J\nworld"])
        .assert()
        .success();
    for args in [
        &["thread", "--thread", "work"][..],
        &["inbox", "--recipient", "bob"],
    ] {
        let result = at(root).args(args).assert().success();
        let stdout = str::from_utf8(&result.get_output().stdout).unwrap();
        assert!(stdout.contains("alice"));
        assert!(stdout.contains("hello\\u{1b}[2J\\nworld"));
        assert!(!stdout.contains('\u{1b}'));
    }
}

#[test]
fn update_refuses_unmanaged_binary_without_storage() {
    let message = if cfg!(target_os = "macos") {
        "managed preview"
    } else {
        "requires macOS"
    };
    fails(&mut relay(), &["update"], 1, message);
}
