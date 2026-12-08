use std::{num::NonZeroU64, time::Duration};

use relay_core::Relay;
use relay_mcp::RelayMcp;
use relay_storage::LocalDirStorage;
use rmcp::{
    RoleClient, ServiceExt,
    model::{CallToolRequestParams, CallToolResult},
    service::RunningService,
};
use serde_json::{Value, json};
use tempfile::tempdir;
use uuid::Uuid;

const ID: &str = "89f9a840-9ab3-42fd-a6c4-48c82d919977";
const TIMEOUT: Duration = Duration::from_secs(10);

async fn connect(server: RelayMcp) -> RunningService<RoleClient, ()> {
    let (server_io, client_io) = tokio::io::duplex(16_384);
    tokio::spawn(async move {
        server
            .serve(server_io)
            .await
            .unwrap()
            .waiting()
            .await
            .unwrap();
    });
    tokio::time::timeout(TIMEOUT, ().serve(client_io))
        .await
        .unwrap()
        .unwrap()
}

async fn call(
    client: &RunningService<RoleClient, ()>,
    name: &'static str,
    args: Value,
) -> CallToolResult {
    let request =
        CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone());
    tokio::time::timeout(TIMEOUT, client.call_tool(request))
        .await
        .unwrap()
        .unwrap()
}

fn text(result: &CallToolResult) -> &str {
    &result.content[0].as_text().unwrap().text
}

fn success(result: CallToolResult) -> Value {
    assert_eq!(result.is_error, Some(false), "{result:?}");
    serde_json::from_str(text(&result)).unwrap()
}

fn error(result: CallToolResult, message: &str) {
    assert_eq!(result.is_error, Some(true), "{result:?}");
    assert!(text(&result).contains(message), "{result:?}");
    assert!(!text(&result).contains("sensitive-text"), "{result:?}");
}

// Ticket 08 AC 2, integration
#[tokio::test]
async fn mcp_messages_round_trip_through_shared_storage() {
    let root = tempdir().unwrap();
    let relay = Relay::new(LocalDirStorage::new(root.path()).unwrap());
    let server = RelayMcp::new(
        Relay::new(LocalDirStorage::new(root.path()).unwrap()),
        Some("alice".parse().unwrap()),
    );
    let mcp = connect(server).await;

    let send = json!({
        "thread": "work", "to": ["bob"], "id": ID, "body": "Review the notes\nwhen ready"
    });
    let sent = success(call(&mcp, "send", send.clone()).await);
    assert_eq!(success(call(&mcp, "send", send).await), sent);
    assert_eq!(sent["seq"], 0);

    let reply = success(
        call(
            &mcp,
            "reply",
            json!({
                "parent": ID, "to": ["bob"], "body": "Notes attached"
            }),
        )
        .await,
    );
    assert_eq!(reply["from"], "alice");
    assert_eq!(reply["content"]["replyTo"], ID);
    let handoff = success(
        call(
            &mcp,
            "handoff",
            json!({
                "thread": "work", "stream": "review", "to": ["bob"], "body": "Take over"
            }),
        )
        .await,
    );
    assert_eq!(handoff["from"], "alice");
    assert_eq!(handoff["content"]["stream"], "review");

    let log = relay.thread(&"work".parse().unwrap(), None).unwrap();
    assert_eq!(
        serde_json::to_value(log).unwrap(),
        json!([sent, reply, handoff])
    );
    assert_eq!(
        success(call(&mcp, "thread", json!({"thread": "work", "after": 0})).await),
        json!([reply, handoff])
    );
    let inbox = relay.inbox(&"bob".parse().unwrap()).unwrap();
    assert_eq!(
        serde_json::to_value(inbox).unwrap(),
        json!([{"message": sent}, {"message": reply}, {"message": handoff}])
    );
    assert_eq!(
        success(call(&mcp, "inbox", json!({"recipient": "bob"})).await),
        json!([{"message": sent}, {"message": reply}, {"message": handoff}])
    );
    mcp.cancel().await.unwrap();
}

// Ticket 08 AC 2, integration
#[tokio::test]
async fn mcp_claim_write_rejects_stale_epoch_from_core_takeover() {
    let root = tempdir().unwrap();
    let relay = Relay::new(LocalDirStorage::new(root.path()).unwrap());
    let mcp = connect(RelayMcp::new(
        Relay::new(LocalDirStorage::new(root.path()).unwrap()),
        None,
    ))
    .await;
    success(
        call(
            &mcp,
            "send",
            json!({
                "thread": "work", "from": "alice", "to": ["bob"], "id": ID, "body": "Start"
            }),
        )
        .await,
    );
    let lease = success(
        call(
            &mcp,
            "claim",
            json!({
                "action": "claim", "recipient": "bob", "id": ID, "claimer": "worker"
            }),
        )
        .await,
    );
    assert_eq!(lease["epoch"], 1);

    let id = Uuid::parse_str(ID).unwrap();
    let recipient = "bob".parse().unwrap();
    let holder = "worker".parse().unwrap();
    relay
        .complete(&recipient, id, &holder, NonZeroU64::MIN)
        .unwrap();
    let current = relay.claim(&recipient, id, &holder, None).unwrap();
    assert_eq!(current.epoch.get(), 2);
    relay
        .claim_write(&recipient, id, &holder, current.epoch, "Kept")
        .unwrap();
    let before = relay.inbox(&recipient).unwrap();

    error(
        call(
            &mcp,
            "claim",
            json!({
                "action": "write", "recipient": "bob", "id": ID, "claimer": "worker",
                "epoch": lease["epoch"], "body": "sensitive-text"
            }),
        )
        .await,
        "lease fence mismatch",
    );
    assert_eq!(relay.inbox(&recipient).unwrap(), before);
    mcp.cancel().await.unwrap();
}

// Ticket 08 AC 2 and 3, integration
#[tokio::test]
async fn mcp_validates_arguments_before_writes() {
    let root = tempdir().unwrap();
    let relay = Relay::new(LocalDirStorage::new(root.path()).unwrap());
    let mcp = connect(RelayMcp::new(
        Relay::new(LocalDirStorage::new(root.path()).unwrap()),
        Some("worker".parse().unwrap()),
    ))
    .await;

    for (name, args, message) in [
        (
            "send",
            json!({"thread": "../work", "body": "sensitive-text"}),
            "invalid arguments",
        ),
        (
            "send",
            json!({"thread": "work", "id": "sensitive-text", "body": "text"}),
            "invalid arguments",
        ),
        (
            "send",
            json!({"thread": "work", "body": "text", "sensitive-text": "other"}),
            "invalid arguments",
        ),
        (
            "handoff",
            json!({"thread": "work", "stream": "build", "to": [], "body": "text"}),
            "requires at least one recipient",
        ),
    ] {
        error(call(&mcp, name, args).await, message);
    }
    assert!(
        relay
            .thread(&"work".parse().unwrap(), None)
            .unwrap()
            .is_empty()
    );
    success(
        call(
            &mcp,
            "send",
            json!({
                "thread": "work", "to": ["bob"], "id": ID, "body": "Start"
            }),
        )
        .await,
    );
    let before = relay.inbox(&"bob".parse().unwrap()).unwrap();

    let invalid_ttl = json!({"action": "claim", "recipient": "bob", "id": ID, "ttl": 1441});
    error(
        call(&mcp, "claim", invalid_ttl).await,
        "TTL must be between",
    );
    let unknown_field = json!({"action": "claim", "recipient": "bob", "id": ID, "holder": "other"});
    error(
        call(&mcp, "claim", unknown_field).await,
        "invalid arguments",
    );
    for action in ["renew", "complete", "write"] {
        let mut args = json!({"action": action, "recipient": "bob", "id": ID});
        if action == "write" {
            args["body"] = json!("sensitive-text");
        }
        error(call(&mcp, "claim", args.clone()).await, "invalid arguments");
        args["epoch"] = json!(0);
        error(call(&mcp, "claim", args).await, "invalid arguments");
    }
    assert_eq!(relay.inbox(&"bob".parse().unwrap()).unwrap(), before);
    mcp.cancel().await.unwrap();
}
