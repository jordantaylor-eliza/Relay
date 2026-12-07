use std::{fs, path::Path};

use relay_schema::{InboxEntry, Lease, Message, ThreadMeta};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

fn read_fixture(path: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(path);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn round_trip<T: DeserializeOwned + Serialize>(fixture: &str) {
    let json = read_fixture(fixture);
    let record: T =
        serde_json::from_str(&json).unwrap_or_else(|error| panic!("{fixture}: {error}"));
    let encoded = serde_json::to_value(record).unwrap();
    let expected: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(encoded, expected, "{fixture}");
}

#[test]
fn valid_examples_round_trip() {
    for fixture in ["send", "reply", "handoff", "steer", "status", "done"] {
        round_trip::<Message>(&format!("valid/{fixture}.json"));
    }
    round_trip::<InboxEntry>("valid/inbox-entry.json");
    round_trip::<Lease>("valid/lease.json");
    round_trip::<ThreadMeta>("valid/thread-meta.json");
}

#[test]
fn invalid_handoff_fixtures_are_rejected() {
    for fixture in ["handoff-no-stream", "handoff-no-recipient"] {
        let json = read_fixture(&format!("invalid/{fixture}.json"));
        assert!(serde_json::from_str::<Message>(&json).is_err(), "{fixture}");
    }
}
