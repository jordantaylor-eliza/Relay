use super::{InboxEntry, Lease, Message, ThreadMeta};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

fn handoff() -> Value {
    json!({
        "id": "81f7d156-4839-4437-9c4a-cf87b2a77ca2",
        "thread": "relay-rust",
        "seq": 0,
        "timestamp": "2026-12-07T18:00:00.123456789Z",
        "from": "coordinator",
        "to": ["reviewer"],
        "content": {
            "type": "handoff",
            "body": "Review the schema.",
            "stream": "schema-review"
        }
    })
}

fn lease() -> Value {
    json!({
        "holder": "reviewer",
        "expiresAt": "2026-12-07T18:30:00Z",
        "epoch": 1
    })
}

fn assert_round_trip<T: DeserializeOwned + Serialize>(json: Value) {
    let record = serde_json::from_value::<T>(json.clone()).unwrap();
    assert_eq!(serde_json::to_value(record).unwrap(), json);
}

#[test]
fn handoff_requires_stream_and_recipient() {
    let mut no_stream = handoff();
    no_stream["content"]
        .as_object_mut()
        .unwrap()
        .remove("stream");
    assert!(serde_json::from_value::<Message>(no_stream).is_err());

    let mut no_recipients = handoff();
    no_recipients.as_object_mut().unwrap().remove("to");
    assert!(serde_json::from_value::<Message>(no_recipients).is_err());

    let mut empty_recipients = handoff();
    empty_recipients["to"] = json!([]);
    assert!(serde_json::from_value::<Message>(empty_recipients).is_err());

    let mut message: Message = serde_json::from_value(handoff()).unwrap();
    message.to.clear();
    assert!(message.validate().is_err());
    assert!(serde_json::to_value(message).is_err());
}

#[test]
fn stream_events_require_stream() {
    for kind in ["steer", "status", "done"] {
        let mut message = handoff();
        message["content"] = json!({ "type": kind, "body": "Update" });
        assert!(
            serde_json::from_value::<Message>(message).is_err(),
            "{kind}"
        );
    }
}

#[test]
fn inbox_claim_state_is_lease_only() {
    let unclaimed = json!({ "message": handoff() });
    assert_round_trip::<InboxEntry>(unclaimed.clone());
    let explicit_null = json!({ "message": handoff(), "lease": null });
    let entry = serde_json::from_value::<InboxEntry>(explicit_null).unwrap();
    assert_eq!(serde_json::to_value(entry).unwrap(), unclaimed);

    let mut claimed = unclaimed;
    claimed["lease"] = lease();
    assert_round_trip::<InboxEntry>(claimed.clone());

    claimed["lease"]["holder"] = Value::Null;
    assert_round_trip::<InboxEntry>(claimed.clone());

    for legacy_field in ["claimedBy", "claimedAt"] {
        let mut invalid = claimed.clone();
        invalid[legacy_field] = json!("legacy");
        assert!(serde_json::from_value::<InboxEntry>(invalid).is_err());
    }
}

#[test]
fn unknown_fields_are_rejected() {
    let mut message = handoff();
    message["unknown"] = json!(true);
    assert!(serde_json::from_value::<Message>(message).is_err());

    let mut message = handoff();
    message["content"]["unknown"] = json!(true);
    assert!(serde_json::from_value::<Message>(message).is_err());

    let mut lease = lease();
    lease["unknown"] = json!(true);
    assert!(serde_json::from_value::<Lease>(lease.clone()).is_err());

    let inbox = json!({ "message": handoff(), "lease": lease });
    assert!(serde_json::from_value::<InboxEntry>(inbox).is_err());

    let inbox = json!({ "message": handoff(), "unknown": true });
    assert!(serde_json::from_value::<InboxEntry>(inbox).is_err());

    let inbox = json!({
        "message": handoff(),
        "lease": { "holder": "reviewer", "expiresAt": "2026-12-07T18:30:00Z", "epoch": 1 },
        "claimResult": { "body": "Checked", "holder": "reviewer", "epoch": 1 }
    });
    assert_round_trip::<InboxEntry>(inbox.clone());
    let mut invalid_result = inbox.clone();
    invalid_result["claimResult"]["unknown"] = json!(true);
    assert!(serde_json::from_value::<InboxEntry>(invalid_result).is_err());
    let mut invalid_result = inbox;
    invalid_result["claimResult"]["epoch"] = json!(0);
    assert!(serde_json::from_value::<InboxEntry>(invalid_result).is_err());

    let meta = json!({
        "thread": "relay-rust",
        "lastSeq": 0,
        "updatedAt": "2026-12-07T18:00:00Z",
        "unknown": true
    });
    assert!(serde_json::from_value::<ThreadMeta>(meta).is_err());
}

#[test]
fn invalid_message_values_are_rejected() {
    for (field, invalid) in [
        ("id", json!("../message")),
        ("seq", json!(-1)),
        ("thread", json!("..")),
        ("thread", json!("nested/thread")),
        ("from", json!("")),
        ("to", json!(["bad\\recipient"])),
        ("timestamp", json!("2026-12-07T12:00:00-06:00")),
        ("timestamp", json!("2026-02-30T18:00:00Z")),
    ] {
        let mut message = handoff();
        message[field] = invalid;
        assert!(
            serde_json::from_value::<Message>(message).is_err(),
            "{field}"
        );
    }

    let mut invalid_stream = handoff();
    invalid_stream["content"]["stream"] = json!("");
    assert!(serde_json::from_value::<Message>(invalid_stream).is_err());

    let mut invalid_kind = handoff();
    invalid_kind["content"]["type"] = json!("checkpoint");
    assert!(serde_json::from_value::<Message>(invalid_kind).is_err());

    let mut no_parent = handoff();
    no_parent["content"] = json!({ "type": "reply", "body": "Reply" });
    assert!(serde_json::from_value::<Message>(no_parent).is_err());
}

#[test]
fn lease_requires_holder_field_and_positive_epoch() {
    let mut no_holder = lease();
    no_holder.as_object_mut().unwrap().remove("holder");
    assert!(serde_json::from_value::<Lease>(no_holder).is_err());

    let mut zero_epoch = lease();
    zero_epoch["epoch"] = json!(0);
    assert!(serde_json::from_value::<Lease>(zero_epoch).is_err());
}
