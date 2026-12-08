use std::path::Path;

use serde_json::{Value, json};
use tempfile::tempdir;
use uuid::Uuid;

use super::{ID, SECOND_ID, at, fails, mcp::Client, output, pods::probe_mcp_pod_scope};

const CHILD: &str = "work/child";
const SIBLING: &str = "work/sibling";
const THIRD_ID: &str = "7c74f646-3953-4f9c-9260-51368efa07f8";
const NIL: &str = "00000000-0000-0000-0000-000000000000";

fn cli(root: &Path, actor: &str, pod: Option<&str>, args: &[&str]) -> Value {
    output(&mut pinned(root, actor, pod), args)
}

fn pinned(root: &Path, actor: &str, pod: Option<&str>) -> assert_cmd::Command {
    let mut command = at(root);
    command.args(["--agent", actor]);
    if let Some(pod) = pod {
        command.args(["--pod", pod]);
    }
    command
}

fn project(root: &Path) {
    for pod in ["work", CHILD, SIBLING] {
        cli(root, "lead", None, &["pod", "create", pod]);
    }
}

fn submit(root: &Path, actor: &str, pod: &str, id: &str) -> Value {
    cli(
        root,
        actor,
        Some(pod),
        &["pod", "join", "request", "--id", id],
    )
}

// Ticket 26 AC 1, functional
#[test]
fn pod_join_cli_and_mcp_complete_same_lifecycle() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    project(root);
    let mut lead = Client::start(root, Some("lead"), None);
    let mut delegate = Client::start(root, None, Some("delegate"));
    let mut guest = Client::start(root, Some("guest"), None);
    let args = |id: &str| json!({"pod": CHILD, "id": id});

    let pending = submit(root, "delegate", CHILD, ID);
    assert_eq!(pending["state"]["status"], "pending");
    assert_eq!(delegate.call("pod_join_request", args(ID)), pending);
    let approved = cli(
        root,
        "lead",
        Some(CHILD),
        &["pod", "join", "approve", ID, "--role", "subpod_owner"],
    );
    assert_eq!(approved["state"]["role"], "subpod_owner");
    assert_eq!(
        lead.call(
            "pod_join_approve",
            json!({"pod": CHILD, "id": ID, "role": "subpod_owner"})
        ),
        approved
    );

    let pending = guest.call("pod_join_request", args(SECOND_ID));
    assert_eq!(pending["requester"], "guest");
    assert_eq!(submit(root, "guest", CHILD, SECOND_ID), pending);
    fails(
        &mut pinned(root, "guest", Some(CHILD)),
        &["pod", "join", "request", "--id", THIRD_ID],
        1,
        SECOND_ID,
    );
    let denied = delegate.call(
        "pod_join_deny",
        json!({"pod": CHILD, "id": SECOND_ID, "reason": "Try again later"}),
    );
    assert_eq!(denied["state"]["reason"], "Try again later");
    assert_eq!(
        cli(
            root,
            "delegate",
            Some(CHILD),
            &[
                "pod",
                "join",
                "deny",
                SECOND_ID,
                "--reason",
                "Try again later"
            ]
        ),
        denied
    );

    submit(root, "guest", CHILD, THIRD_ID);
    let withdrawn = cli(
        root,
        "guest",
        Some(CHILD),
        &["pod", "join", "withdraw", THIRD_ID],
    );
    assert_eq!(withdrawn["state"]["status"], "withdrawn");
    assert_eq!(guest.call("pod_join_withdraw", args(THIRD_ID)), withdrawn);

    let worker = Uuid::from_u128(4).to_string();
    submit(root, "guest", CHILD, &worker);
    let approved = delegate.call("pod_join_approve", args(&worker));
    assert_eq!(approved["state"]["role"], "worker");
    assert_eq!(submit(root, "guest", CHILD, &worker), approved);
    lead.finish();
    delegate.finish();
    guest.finish();
}

// Ticket 26 AC 1, functional
#[test]
fn pod_join_tools_are_advertised_with_strict_schemas() {
    let dir = tempdir().unwrap();
    let mut client = Client::start(dir.path(), Some("lead"), None);
    let tools = client.request("tools/list", json!({}));
    for (name, fields, required) in [
        ("pod_join_request", &["id", "pod"][..], &["id", "pod"][..]),
        ("pod_join_withdraw", &["id", "pod"], &["id", "pod"]),
        ("pod_join_approve", &["id", "pod", "role"], &["id", "pod"]),
        ("pod_join_deny", &["id", "pod", "reason"], &["id", "pod"]),
        ("pod_join_list", &["cursor", "pod"], &[]),
        ("pod_revoke_owner", &["agent", "pod"], &["agent", "pod"]),
    ] {
        let tool = tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap();
        let schema = &tool["inputSchema"];
        assert_eq!(schema["type"], "object");
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(
            schema["properties"]
                .as_object()
                .unwrap()
                .keys()
                .collect::<Vec<_>>(),
            fields
        );
        let mut actual_required: Vec<_> = schema["required"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|field| field.as_str().unwrap())
            .collect();
        actual_required.sort_unstable();
        assert_eq!(actual_required, required);
        let props = &schema["properties"];
        for field in fields {
            let field_schema = &props[*field];
            let field_schema = match field_schema["$ref"].as_str() {
                Some(reference) => schema
                    .pointer(reference.strip_prefix('#').unwrap())
                    .unwrap(),
                None => field_schema,
            };
            assert_eq!(field_schema["type"], "string", "{schema}");
        }
        if fields.contains(&"id") {
            assert_eq!(props["id"]["format"], "uuid");
        }
        if name == "pod_join_approve" {
            assert_eq!(
                schema["$defs"]["PodJoinRole"]["enum"],
                json!(["worker", "subpod_owner"])
            );
        }
        if name == "pod_join_deny" {
            assert_eq!(props["reason"]["maxLength"], 256);
        }
    }
    client.finish();
}

// Ticket 26 AC 2, functional
#[test]
fn pod_join_list_and_owner_revocation_enforce_scope() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    project(root);
    let mut lead = Client::start(root, Some("lead"), None);
    let mut delegate = Client::start(root, Some("delegate"), None);
    let mut guest = Client::start(root, Some("guest"), None);
    let delegation = submit(root, "delegate", CHILD, ID);
    lead.call(
        "pod_join_approve",
        json!({"pod": CHILD, "id": ID, "role": "subpod_owner"}),
    );
    let mut own = vec![submit(root, "guest", CHILD, SECOND_ID)];
    for i in 0..100 {
        let id = Uuid::from_u128(i + 1).to_string();
        submit(root, &format!("agent-{i}"), CHILD, &id);
        let pod = format!("z{i:02}");
        cli(root, "lead", None, &["pod", "create", &pod]);
        own.push(submit(root, "guest", &pod, &id));
    }

    let first = cli(root, "lead", Some(CHILD), &["pod", "join", "list"]);
    let audit = first["requests"].as_array().unwrap();
    assert_eq!(audit.len(), 100);
    assert_eq!(audit[0]["id"], delegation["id"]);
    assert_eq!(audit[1], own[0]);
    let cursor = &first["next"];
    let next = lead.call("pod_join_list", json!({"pod": CHILD, "cursor": cursor}));
    assert_eq!(next["requests"].as_array().unwrap().len(), 2);
    assert_eq!(next["requests"][0]["requester"], "agent-98");
    assert_eq!(next["requests"][1]["requester"], "agent-99");
    assert!(next["next"].is_null());
    delegate.tool_error(
        "pod_join_list",
        json!({"pod": CHILD, "cursor": cursor}),
        "invalid pod join continuation",
    );
    lead.tool_error(
        "pod_join_list",
        json!({"pod": SIBLING, "cursor": cursor}),
        "invalid pod join continuation",
    );
    lead.tool_error(
        "pod_join_list",
        json!({"cursor": cursor}),
        "invalid pod join continuation",
    );
    delegate.tool_error(
        "pod_join_list",
        json!({"pod": SIBLING}),
        "pod access denied",
    );
    guest.tool_error("pod_join_list", json!({"pod": CHILD}), "pod access denied");
    delegate.tool_error(
        "pod_join_approve",
        json!({"pod": SIBLING, "id": SECOND_ID}),
        "pod access denied",
    );
    delegate.tool_error(
        "pod_join_approve",
        json!({"pod": CHILD, "id": SECOND_ID, "role": "subpod_owner"}),
        "pod access denied",
    );
    delegate.tool_error(
        "pod_join_withdraw",
        json!({"pod": CHILD, "id": SECOND_ID}),
        "pod access denied",
    );
    delegate.tool_error(
        "pod_revoke_owner",
        json!({"pod": CHILD, "agent": "delegate"}),
        "pod access denied",
    );
    let delegate_page = delegate.call("pod_join_list", json!({"pod": CHILD}));
    assert_eq!(delegate_page["requests"], first["requests"]);

    let first = guest.call("pod_join_list", json!({}));
    assert_eq!(first["requests"], json!(own[..100]));
    let next = cli(
        root,
        "guest",
        None,
        &[
            "pod",
            "join",
            "list",
            "--cursor",
            first["next"].as_str().unwrap(),
        ],
    );
    assert_eq!(next, json!({"requests": &own[100..], "next": null}));
    lead.tool_error(
        "pod_join_list",
        json!({"cursor": first["next"]}),
        "invalid pod join continuation",
    );

    let roster = cli(
        root,
        "lead",
        Some(CHILD),
        &["pod", "revoke-owner", "delegate"],
    );
    assert_eq!(
        lead.call(
            "pod_revoke_owner",
            json!({"pod": CHILD, "agent": "delegate"})
        ),
        roster
    );
    assert_eq!(roster["owner"], "lead");
    assert!(roster.get("delegated_owners").is_none());
    delegate.tool_error(
        "pod_join_list",
        json!({"pod": CHILD, "cursor": delegate_page["next"]}),
        "pod access denied",
    );
    delegate.tool_error(
        "pod_join_deny",
        json!({"pod": CHILD, "id": SECOND_ID}),
        "pod access denied",
    );
    lead.finish();
    delegate.finish();
    guest.finish();
}

// Ticket 26 AC 3, functional
#[test]
fn pod_join_cli_and_stdio_reject_actor_overrides() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    project(root);
    let request = ["--pod", CHILD, "pod", "join", "request", "--id", ID];
    fails(&mut at(root), &request, 2, "pin an identity");
    for flag in ["--actor", "--requester", "--agent"] {
        let result = fails(
            &mut pinned(root, "guest", Some(CHILD)),
            &["pod", "join", "request", "--id", ID, flag, "sensitive-text"],
            2,
            "unknown argument",
        );
        assert!(!String::from_utf8_lossy(&result.get_output().stderr).contains("sensitive-text"));
    }
    let result = fails(
        &mut pinned(root, "lead", Some(CHILD)),
        &["pod", "join", "deny", ID, "--reason", "sensitive-text\n"],
        2,
        "invalid or missing value",
    );
    assert!(!String::from_utf8_lossy(&result.get_output().stderr).contains("sensitive-text"));
    fails(
        &mut at(root)
            .env("RELAY_AGENT", "guest")
            .args(["--agent", "lead"]),
        &request,
        2,
        "conflicts with RELAY_AGENT",
    );
    fails(
        &mut pinned(root, "guest", Some(CHILD)),
        &["pod", "join", "request", "--id", NIL],
        2,
        "non-nil UUID",
    );

    let mut unpinned = Client::start(root, None, None);
    let mut guest = Client::start(root, Some("guest"), None);
    for (tool, args) in [
        ("pod_join_request", json!({"pod": CHILD, "id": ID})),
        ("pod_join_withdraw", json!({"pod": CHILD, "id": ID})),
        ("pod_join_approve", json!({"pod": CHILD, "id": ID})),
        ("pod_join_deny", json!({"pod": CHILD, "id": ID})),
        ("pod_join_list", json!({})),
        (
            "pod_revoke_owner",
            json!({"pod": CHILD, "agent": "delegate"}),
        ),
    ] {
        unpinned.tool_error(tool, args.clone(), "require a pinned identity");
        for key in ["actor", "requester", "sensitive-text"] {
            let mut spoof = args.clone();
            spoof[key] = json!("sensitive-text");
            guest.tool_error(tool, spoof, "invalid arguments");
        }
    }
    for (tool, args) in [
        ("pod_join_request", json!({"pod": CHILD, "id": NIL})),
        ("pod_join_withdraw", json!({"pod": CHILD, "id": NIL})),
        ("pod_join_approve", json!({"pod": CHILD, "id": NIL})),
        ("pod_join_deny", json!({"pod": CHILD, "id": NIL})),
    ] {
        guest.tool_error(tool, args, "non-nil UUID");
    }
    guest.tool_error("pod_join_list", json!({"pod": null}), "invalid arguments");
    guest.tool_error(
        "pod_join_list",
        json!({"cursor": "sensitive-text"}),
        "invalid arguments",
    );
    assert_eq!(
        guest.call("pod_join_request", json!({"pod": CHILD, "id": ID}))["requester"],
        "guest"
    );
    unpinned.finish();
    guest.finish();
}

// Ticket 26 AC 4, functional
#[test]
fn pod_join_preserves_discovery_roster_and_unscoped_tools() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    project(root);
    let mut lead = Client::start(root, Some("lead"), None);
    let mut delegate = Client::start(root, Some("delegate"), None);
    let mut guest = Client::start(root, Some("guest"), None);
    let scope = || json!({"pod": CHILD});
    submit(root, "delegate", CHILD, ID);
    assert_eq!(
        delegate.call("pod_list", json!({})),
        json!({"actor": "delegate", "pods": []})
    );
    delegate.tool_error("pod_show", scope(), "pod access denied");
    delegate.tool_error("thread", scope(), "pod access denied");
    assert_eq!(
        lead.call("pod_show", scope()),
        json!({"id": CHILD, "parent": "work", "owner": "lead", "workers": [], "subpods": []})
    );

    lead.call(
        "pod_join_approve",
        json!({"pod": CHILD, "id": ID, "role": "subpod_owner"}),
    );
    submit(root, "guest", CHILD, SECOND_ID);
    delegate.call(
        "pod_join_deny",
        json!({"pod": CHILD, "id": SECOND_ID, "reason": "sensitive-text"}),
    );
    assert_eq!(
        guest.call("pod_list", json!({})),
        json!({"actor": "guest", "pods": []})
    );
    submit(root, "guest", CHILD, THIRD_ID);
    delegate.call("pod_join_approve", json!({"pod": CHILD, "id": THIRD_ID}));
    assert_eq!(
        delegate.call("pod_list", json!({})),
        json!({"actor": "delegate", "pods": [{"id": CHILD, "role": "owner"}]})
    );
    assert_eq!(
        guest.call("pod_list", json!({})),
        json!({"actor": "guest", "pods": [{"id": CHILD, "role": "worker"}]})
    );
    let roster = guest.call("pod_show", scope());
    assert_eq!(
        roster,
        json!({
            "id": CHILD, "parent": "work", "owner": "lead", "delegated_owners": ["delegate"],
            "workers": [{"agent": "guest", "state": "active"}], "subpods": []
        })
    );
    assert_eq!(cli(root, "guest", Some(CHILD), &["pod", "show"]), roster);
    let shown = pinned(root, "guest", Some(CHILD))
        .args(["pod", "show"])
        .assert()
        .success();
    assert!(
        String::from_utf8_lossy(&shown.get_output().stdout)
            .contains("Delegated owners:\n  delegate")
    );
    delegate.call("pod_grant", json!({"pod": CHILD, "agent": "other"}));
    delegate.call("pod_revoke", json!({"pod": CHILD, "agent": "other"}));
    probe_mcp_pod_scope(|tool, args| guest.tool(tool, args));
    lead.finish();
    delegate.finish();
    guest.finish();
}
