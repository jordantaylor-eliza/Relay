use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::Duration,
};

use serde_json::{Value, json};
use tempfile::tempdir;

use super::{ID, SEND, at, claim_args, fails, output, relay};

const PROTOCOL: &str = "2025-11-25";
const TIMEOUT: Duration = Duration::from_secs(10);

pub(super) struct Client {
    child: Child,
    replies: Receiver<Value>,
    next_id: u64,
}

impl Client {
    pub(super) fn start(root: &Path, flag_pin: Option<&str>, env_pin: Option<&str>) -> Self {
        let mut command = Command::new(assert_cmd::cargo::cargo_bin!("relay"));
        command.env_remove("RELAY_ROOT").env_remove("RELAY_AGENT");
        if let Some(pin) = flag_pin {
            command.args(["--agent", pin, "--root"]).arg(root);
            command.env("RELAY_ROOT", root.join("ignored"));
        } else {
            command.env("RELAY_ROOT", root);
        }
        if let Some(pin) = env_pin {
            command.env("RELAY_AGENT", pin);
        }
        command.args(["mcp", "--json"]);
        Self::connect(command)
    }

    pub(super) fn connect(mut command: Command) -> Self {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (sender, replies) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let response = serde_json::from_str(&line.unwrap()).expect("MCP-only stdout");
                if sender.send(response).is_err() {
                    break;
                }
            }
        });
        let mut client = Self {
            child,
            replies,
            next_id: 1,
        };
        let info = client.request(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL,
                "capabilities": {},
                "clientInfo": {"name": "relay-stdio-test", "version": "0.1.0"}
            }),
        );
        assert_eq!(info["protocolVersion"], PROTOCOL);
        assert_eq!(info["serverInfo"]["name"], "relay");
        assert!(info["capabilities"]["tools"].is_object());
        client.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        client
    }

    fn send(&mut self, message: Value) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    pub(super) fn finish(mut self) {
        drop(self.child.stdin.take());
        assert_eq!(
            self.replies.recv_timeout(TIMEOUT),
            Err(RecvTimeoutError::Disconnected),
            "stdio server should exit when the client closes stdin"
        );
        assert!(self.child.wait().unwrap().success());
        let mut stderr = String::new();
        self.child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut stderr)
            .unwrap();
        assert!(stderr.is_empty(), "{stderr}");
    }

    pub(super) fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let response = self.replies.recv_timeout(TIMEOUT).expect("MCP response");
        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["id"], id);
        assert!(response.get("error").is_none(), "{response}");
        response["result"].clone()
    }

    pub(super) fn tool(&mut self, name: &str, arguments: Value) -> Value {
        self.request("tools/call", json!({"name": name, "arguments": arguments}))
    }

    pub(super) fn call(&mut self, name: &str, arguments: Value) -> Value {
        let result = self.tool(name, arguments);
        assert_eq!(result["isError"], false, "{result}");
        assert_eq!(result["content"][0]["type"], "text");
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    pub(super) fn tool_error(&mut self, name: &str, arguments: Value, message: &str) {
        let result = self.tool(name, arguments);
        assert_eq!(result["isError"], true, "{result}");
        assert!(
            result["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains(message),
            "{result}"
        );
        assert!(!result.to_string().contains("sensitive-text"));
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn send_args() -> Value {
    json!({"thread": "work", "from": "alice", "to": ["bob"], "id": ID, "body": "First message"})
}

pub(super) fn assert_pod_scope(root: &Path) {
    let mut client = Client::start(root, Some("alice"), None);
    super::pods::probe_mcp_pod_scope(|name, args| client.tool(name, args));
    client.finish();
}

// Ticket 08 AC 1, functional
#[test]
fn stdio_initializes_lists_tools_sends_and_claims() {
    let root = tempdir().unwrap();
    let mut mcp = Client::start(root.path(), None, None);
    let listed = mcp.request("tools/list", json!({}));
    let mut names = Vec::new();
    for tool in listed["tools"].as_array().unwrap() {
        names.push(tool["name"].as_str().unwrap());
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert!(!tool["description"].as_str().unwrap().is_empty());
        if tool["name"] == "pod_inboxes" {
            let schema = &tool["inputSchema"];
            assert_eq!(schema["additionalProperties"], false);
            assert_eq!(schema["required"], json!(["scope"]));
            let reference = schema["properties"]["scope"]["$ref"].as_str().unwrap();
            let scope = schema
                .pointer(reference.strip_prefix('#').unwrap())
                .unwrap();
            assert_eq!(scope["pattern"], r"^[A-Za-z0-9_-]{1,128}/\*$");
        }
    }
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "claim",
            "handoff",
            "inbox",
            "pod_grant",
            "pod_inboxes",
            "pod_invite_issue",
            "pod_invite_revoke",
            "pod_join_approve",
            "pod_join_approve_project",
            "pod_join_deny",
            "pod_join_list",
            "pod_join_request",
            "pod_join_withdraw",
            "pod_list",
            "pod_revoke",
            "pod_revoke_owner",
            "pod_show",
            "reply",
            "send",
            "steer",
            "thread"
        ]
    );
    assert!(listed.get("nextCursor").is_none());

    let sent = mcp.call("send", send_args());
    assert_eq!(sent["id"], ID);
    let lease = mcp.call(
        "claim",
        json!({
            "action": "claim", "id": ID, "recipient": "bob", "claimer": "worker"
        }),
    );
    assert_eq!(lease["holder"], "worker");
    assert_eq!(lease["epoch"], 1);
    assert_eq!(
        output(&mut at(root.path()), &["thread", "--thread", "work"]),
        json!([sent])
    );
    mcp.finish();
}

// Ticket 14 AC 2, functional
#[test]
fn stdio_pod_list_requires_pin_and_empty_arguments() {
    let root = tempdir().unwrap();
    let root = root.path();
    output(
        &mut at(root),
        &["--agent", "alice", "pod", "create", "work"],
    );

    let mut unpinned = Client::start(root, None, None);
    unpinned.tool_error("pod_list", json!({}), "require a pinned identity");
    unpinned.finish();

    let mut owner = Client::start(root, Some("alice"), None);
    assert_eq!(
        owner.call("pod_list", json!({})),
        json!({"actor":"alice", "pods":[{"id":"work", "role":"owner"}]})
    );
    owner.finish();

    let mut outsider = Client::start(root, None, Some("bob"));
    assert_eq!(
        outsider.call("pod_list", json!({})),
        json!({"actor":"bob", "pods":[]})
    );
    for args in [json!({"actor":"alice"}), json!({"pod":"work"})] {
        outsider.tool_error("pod_list", args, "invalid arguments");
    }
    outsider.finish();
}

// Ticket 08 AC 2, functional
#[test]
fn mcp_and_cli_share_message_and_lease_state() {
    let root = tempdir().unwrap();
    let root = root.path();
    let mut mcp = Client::start(root, None, None);
    let sent = mcp.call("send", send_args());
    assert_eq!(
        output(&mut at(root), &["thread", "--thread", "work"]),
        json!([sent])
    );
    assert_eq!(
        output(&mut at(root), &["inbox", "--recipient", "bob"]),
        json!([{"message": sent}])
    );
    let claimed = output(at(root).args(claim_args(None, "worker")), &["--ttl", "1"]);
    let renewed = mcp.call(
        "claim",
        json!({
            "action": "renew", "recipient": "bob", "id": ID, "claimer": "worker",
            "epoch": claimed["epoch"], "ttl": 30
        }),
    );
    assert_eq!(renewed["epoch"], claimed["epoch"]);
    assert!(renewed["expiresAt"].as_str().unwrap() > claimed["expiresAt"].as_str().unwrap());
    let result = mcp.call(
        "claim",
        json!({
            "action": "write", "recipient": "bob", "id": ID, "claimer": "worker",
            "epoch": renewed["epoch"], "body": "Result"
        }),
    );
    assert_eq!(
        result,
        json!({"holder": "worker", "epoch": 1, "body": "Result"})
    );
    let released = mcp.call(
        "claim",
        json!({
            "action": "complete", "recipient": "bob", "id": ID, "claimer": "worker",
            "epoch": renewed["epoch"]
        }),
    );
    assert_eq!(
        released,
        json!({
            "holder": null, "epoch": 1, "expiresAt": renewed["expiresAt"]
        })
    );
    assert_eq!(
        output(&mut at(root), &["inbox", "--recipient", "bob"]),
        json!([{"message": sent, "lease": released, "claimResult": result}])
    );
    assert_eq!(
        output(&mut at(root), &claim_args(None, "other"))["epoch"],
        2
    );
}

// Ticket 08 AC 2, functional
#[test]
fn mcp_fenced_write_returns_tool_error() {
    let root = tempdir().unwrap();
    let root = root.path();
    output(&mut at(root), SEND);
    output(&mut at(root), &claim_args(None, "worker"));
    output(
        at(root).args(claim_args(Some("complete"), "worker")),
        &["--epoch", "1"],
    );
    output(&mut at(root), &claim_args(None, "worker"));
    output(
        at(root).args(claim_args(Some("write"), "worker")),
        &["--epoch", "2", "--body", "Kept"],
    );
    let before = output(&mut at(root), &["inbox", "--recipient", "bob"]);
    let mut mcp = Client::start(root, None, None);
    for (holder, epoch) in [("worker", 1), ("impostor", 2)] {
        mcp.tool_error(
            "claim",
            json!({
                "action": "write", "recipient": "bob", "id": ID, "claimer": holder,
                "epoch": epoch, "body": "sensitive-text"
            }),
            "lease fence mismatch",
        );
    }
    assert_eq!(
        output(&mut at(root), &["inbox", "--recipient", "bob"]),
        before
    );
}

// Ticket 08 AC 3, functional
#[test]
fn stdio_pin_rejects_conflicting_write_identity() {
    fails(
        relay().env("RELAY_AGENT", "other"),
        &["--agent", "worker", "mcp"],
        2,
        "--agent conflicts with RELAY_AGENT",
    );
    for (flag, env) in [(Some("worker"), None), (None, Some("worker"))] {
        let root = tempdir().unwrap();
        let mut mcp = Client::start(root.path(), flag, env);
        mcp.tool_error("send", send_args(), "conflicts with the pinned identity");
        for (name, args) in [
            (
                "reply",
                json!({"parent": ID, "from": "other", "body": "sensitive-text"}),
            ),
            (
                "handoff",
                json!({"thread": "work", "stream": "build", "from": "other", "to": ["bob"], "body": "sensitive-text"}),
            ),
        ] {
            mcp.tool_error(name, args, "conflicts with the pinned identity");
        }
        let mut send = send_args();
        send.as_object_mut().unwrap().remove("from");
        assert_eq!(mcp.call("send", send)["from"], "worker");
        assert!(!root.path().join("ignored").exists());
        for action in ["claim", "renew", "complete", "write"] {
            let mut args =
                json!({"action": action, "recipient": "bob", "id": ID, "claimer": "other"});
            if action != "claim" {
                args["epoch"] = json!(1);
            }
            if action == "write" {
                args["body"] = json!("sensitive-text");
            }
            mcp.tool_error("claim", args, "conflicts with the pinned identity");
        }
        assert_eq!(
            mcp.call(
                "claim",
                json!({
                    "action": "claim", "recipient": "bob", "id": ID
                })
            )["holder"],
            "worker"
        );
        mcp.finish();
    }
}

// Ticket 08 AC 3, functional
#[test]
fn stdio_pin_allows_cross_agent_inbox_read() {
    let root = tempdir().unwrap();
    let sent = output(&mut at(root.path()), SEND);
    let mut mcp = Client::start(root.path(), None, Some("carol"));
    assert_eq!(
        mcp.call("inbox", json!({"recipient": "bob"})),
        json!([{"message": sent}])
    );
    assert_eq!(mcp.call("inbox", json!({})), json!([{"message": sent}]));
}
