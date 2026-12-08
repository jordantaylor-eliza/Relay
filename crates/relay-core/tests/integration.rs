use std::{collections::HashSet, fs, path::Path, sync::Barrier, thread};

use relay_core::{Error, OutgoingMessage, Relay};
use relay_schema::{Identifier, InboxEntry, Lease, Message, MessageContent, ThreadMeta};
use relay_storage::{GetResult, LocalDirStorage, PutCondition, Storage};
use serde::de::DeserializeOwned;
use time::{UtcDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

const META: &str = "threads/demo/meta.json";
const FIRST: &str = "threads/demo/log/00000000000000000000.json";

fn id(value: &str) -> Identifier {
    value.parse().unwrap()
}

fn outgoing(to: &[&str], body: &str) -> OutgoingMessage {
    OutgoingMessage::new(
        id("sender"),
        to.iter().map(|name| id(name)).collect(),
        body.into(),
    )
}

fn open(root: &Path) -> Relay<LocalDirStorage> {
    Relay::new(LocalDirStorage::new(root).unwrap())
}

fn read<T: DeserializeOwned>(storage: &LocalDirStorage, key: &str) -> T {
    let GetResult::Found(object) = storage.get(key, None).unwrap() else {
        panic!("missing {key}");
    };
    serde_json::from_slice(&object.body).unwrap()
}

fn create(storage: &LocalDirStorage, key: &str, record: &impl serde::Serialize) {
    storage
        .put(
            key,
            &serde_json::to_vec(record).unwrap(),
            PutCondition::IfNoneMatchStar,
        )
        .unwrap();
}

#[test]
fn send_creates_log_inboxes_and_meta() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let storage = LocalDirStorage::new(root.path()).unwrap();
    let request = outgoing(&["alice", "Bob", "alice"], "hello");
    let message = relay.send(&id("demo"), request.clone()).unwrap();

    assert_eq!(message.id, request.id);
    assert_eq!(message.seq, 0);
    assert_eq!(read::<Message>(&storage, FIRST), message);
    assert_eq!(
        read::<ThreadMeta>(&storage, META),
        ThreadMeta {
            thread: message.thread.clone(),
            last_seq: 0,
            updated_at: message.timestamp,
        }
    );
    for recipient in ["alice", "Bob"] {
        let entry = InboxEntry {
            message: message.clone(),
            lease: None,
        };
        let key = format!("agents/{recipient}/inbox/{}.json", message.id);
        assert_eq!(read::<InboxEntry>(&storage, &key), entry);
        assert_eq!(relay.inbox(&id(recipient)).unwrap(), vec![entry]);
    }
    assert!(relay.inbox(&id("bob")).unwrap().is_empty());
}

#[test]
fn thread_and_inbox_reads_follow_documented_order() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let storage = LocalDirStorage::new(root.path()).unwrap();
    let recipient = id("alice");
    let thread = id("demo");
    // Seed out of creation order, with decisions that differ from lexical timestamp
    // order and from sorting only by sequence.
    let messages: Vec<_> = [
        ("demo", 2, 2, "2026-12-07T18:00:00Z"),
        ("demo", 0, 4, "2026-12-07T18:00:00.1Z"),
        ("other", 0, 1, "2026-12-07T18:00:00Z"),
        ("demo", 1, 3, "2026-12-07T18:00:00Z"),
        ("third", 0, 5, "2026-12-07T18:00:00Z"),
    ]
    .into_iter()
    .map(|(thread, seq, message_id, time)| {
        let message = Message {
            id: Uuid::from_u128(message_id),
            thread: id(thread),
            seq,
            timestamp: UtcDateTime::parse(time, &Rfc3339).unwrap(),
            from: id("sender"),
            to: vec![recipient.clone()],
            content: MessageContent::Send {
                body: String::new(),
            },
        };
        create(
            &storage,
            &format!("threads/{thread}/log/{seq:020}.json"),
            &message,
        );
        create(
            &storage,
            &format!("agents/{recipient}/inbox/{}.json", message.id),
            &InboxEntry {
                message: message.clone(),
                lease: None,
            },
        );
        message
    })
    .collect();

    let thread_messages = relay.thread(&thread, None).unwrap();
    assert_eq!(
        thread_messages,
        vec![
            messages[1].clone(),
            messages[3].clone(),
            messages[0].clone()
        ]
    );
    assert_eq!(
        relay.thread(&thread, Some(0)).unwrap(),
        thread_messages[1..]
    );
    assert!(relay.thread(&thread, Some(u64::MAX)).unwrap().is_empty());
    assert!(relay.thread(&id("missing"), None).unwrap().is_empty());
    let inbox = relay.inbox(&recipient).unwrap();
    assert_eq!(
        inbox
            .iter()
            .map(|entry| entry.message.id.as_u128())
            .collect::<Vec<_>>(),
        vec![1, 5, 3, 2, 4]
    );
}

#[test]
fn racing_appends_are_contiguous() {
    const SENDERS: usize = 12;
    let root = tempfile::tempdir().unwrap();
    let start = Barrier::new(SENDERS);
    let thread_id = id("Demo");
    let recipient = id("Recipient");
    let writes: HashSet<_> = thread::scope(|scope| {
        let mut writers = Vec::new();
        for sender in 0..SENDERS {
            let relay = open(root.path());
            let (start, thread, recipient) = (&start, &thread_id, &recipient);
            writers.push(scope.spawn(move || {
                let request = OutgoingMessage::new(
                    id(&format!("sender-{sender}")),
                    vec![recipient.clone()],
                    sender.to_string(),
                );
                start.wait();
                relay.send(thread, request).unwrap().id
            }));
        }
        writers
            .into_iter()
            .map(|writer| writer.join().unwrap())
            .collect()
    });

    let relay = open(root.path());
    let messages = relay.thread(&thread_id, None).unwrap();
    assert_eq!(writes.len(), SENDERS);
    assert_eq!(
        messages
            .iter()
            .map(|message| message.id)
            .collect::<HashSet<_>>(),
        writes
    );
    assert_eq!(
        messages
            .iter()
            .map(|message| message.seq)
            .collect::<Vec<_>>(),
        (0..SENDERS as u64).collect::<Vec<_>>()
    );
    assert_eq!(
        relay
            .inbox(&recipient)
            .unwrap()
            .into_iter()
            .map(|entry| entry.message.id)
            .collect::<HashSet<_>>(),
        writes
    );
    let storage = LocalDirStorage::new(root.path()).unwrap();
    let meta = read::<ThreadMeta>(&storage, "threads/Demo/meta.json");
    let latest = messages.last().unwrap();
    assert_eq!(
        (meta.last_seq, meta.updated_at),
        (latest.seq, latest.timestamp)
    );
}

#[test]
fn retry_repairs_derived_records_without_duplicate_append() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let storage = LocalDirStorage::new(root.path()).unwrap();
    let thread = id("demo");
    let request = outgoing(&["alice", "bob"], "retry me");
    let blocked = root
        .path()
        .join("agents/bob/inbox")
        .join(format!("{}.json", request.id));
    fs::create_dir_all(&blocked).unwrap();
    assert!(matches!(
        relay.send(&thread, request.clone()),
        Err(Error::Storage(_))
    ));
    let original = read::<Message>(&storage, FIRST);
    assert_eq!(storage.get(META, None).unwrap(), GetResult::Missing);
    fs::remove_dir(blocked).unwrap();

    let alice_key = format!("agents/alice/inbox/{}.json", original.id);
    let GetResult::Found(alice) = storage.get(&alice_key, None).unwrap() else {
        panic!("alice's fanout should have survived");
    };
    let lease = Lease {
        holder: Some(id("alice")),
        epoch: 1.try_into().unwrap(),
        expires_at: original.timestamp,
    };
    let claimed = InboxEntry {
        message: original.clone(),
        lease: Some(lease),
    };
    storage
        .put(
            &alice_key,
            &serde_json::to_vec(&claimed).unwrap(),
            PutCondition::IfMatch(&alice.etag),
        )
        .unwrap();
    let later = relay.send(&thread, outgoing(&[], "later")).unwrap();
    fs::remove_file(root.path().join(META)).unwrap();

    assert_eq!(relay.send(&thread, request).unwrap(), original);
    assert_eq!(
        relay.thread(&thread, None).unwrap(),
        vec![original.clone(), later.clone()]
    );
    assert_eq!(relay.inbox(&id("alice")).unwrap(), vec![claimed]);
    assert_eq!(
        relay.inbox(&id("bob")).unwrap(),
        vec![InboxEntry {
            message: original,
            lease: None
        }]
    );
    assert_eq!(
        read::<ThreadMeta>(&storage, META),
        ThreadMeta {
            thread,
            last_seq: later.seq,
            updated_at: later.timestamp
        }
    );
}

#[test]
fn reply_appends_to_parent_thread() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let request = outgoing(&["alice"], "reply");
    let unknown = Uuid::from_u128(1);
    assert!(
        matches!(relay.reply(unknown, request.clone()), Err(Error::ParentNotFound(id)) if id == unknown)
    );
    let thread = id("demo");
    let parent = relay.send(&thread, outgoing(&[], "parent")).unwrap();
    let reply = relay.reply(parent.id, request.clone()).unwrap();

    assert_eq!(
        reply.content,
        MessageContent::Reply {
            body: "reply".into(),
            reply_to: parent.id
        }
    );
    assert_eq!(reply.thread, thread);
    assert_eq!(reply.seq, 1);
    assert_eq!(relay.reply(parent.id, request).unwrap(), reply);
    assert_eq!(
        relay.thread(&thread, None).unwrap(),
        vec![parent, reply.clone()]
    );
    assert_eq!(relay.inbox(&id("alice")).unwrap()[0].message, reply);
}

#[test]
fn retry_finishes_reserved_request_after_precommit_failure() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let thread = id("demo");
    let request = outgoing(&[], "reserved");
    let blocked = root.path().join(FIRST);
    fs::create_dir_all(&blocked).unwrap();
    assert!(matches!(
        relay.send(&thread, request.clone()),
        Err(Error::Storage(_))
    ));
    fs::remove_dir(blocked).unwrap();

    assert!(matches!(
        relay.reply(request.id, outgoing(&[], "too early")),
        Err(Error::ParentNotFound(id)) if id == request.id
    ));
    assert!(relay.thread(&thread, None).unwrap().is_empty());
    let mut changed = request.clone();
    changed.body.push('!');
    assert!(matches!(
        relay.send(&thread, changed),
        Err(Error::IdConflict(id)) if id == request.id
    ));
    let message = relay.send(&thread, request).unwrap();
    assert_eq!(message.seq, 0);
    assert_eq!(relay.thread(&thread, None).unwrap(), vec![message]);
}

#[test]
fn handoff_requires_and_persists_stream_and_recipient() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let thread = id("demo");
    let stream = id("Work-Stream");
    let mut request = outgoing(&[], "hand it off");
    assert!(matches!(
        relay.handoff(&thread, &stream, request.clone()),
        Err(Error::Validation(_))
    ));
    assert!("".parse::<Identifier>().is_err());
    assert!("../stream".parse::<Identifier>().is_err());
    assert!(relay.thread(&thread, None).unwrap().is_empty());
    request.to.push(id("alice"));

    let handoff = relay.handoff(&thread, &stream, request.clone()).unwrap();
    assert_eq!(
        handoff.content,
        MessageContent::Handoff {
            body: request.body.clone(),
            stream
        }
    );
    assert_eq!(handoff.seq, 0);
    assert_eq!(handoff.to, request.to);
    assert_eq!(relay.thread(&thread, None).unwrap(), vec![handoff.clone()]);
    assert_eq!(relay.inbox(&id("alice")).unwrap()[0].message, handoff);
}

#[test]
fn racing_replays_share_one_append_and_reject_changed_input() {
    let root = tempfile::tempdir().unwrap();
    let thread = id("demo");
    let request = outgoing(&["alice"], "same");
    let start = Barrier::new(2);
    let results = thread::scope(|scope| {
        let handles = [open(root.path()), open(root.path())].map(|relay| {
            let (start, thread, request) = (&start, &thread, request.clone());
            scope.spawn(move || {
                start.wait();
                relay.send(thread, request).unwrap()
            })
        });
        handles.map(|handle| handle.join().unwrap())
    });
    assert_eq!(results[0], results[1]);
    let relay = open(root.path());
    assert_eq!(
        relay.thread(&thread, None).unwrap(),
        vec![results[0].clone()]
    );
    assert!(
        matches!(relay.send(&id("other"), request.clone()), Err(Error::IdConflict(id)) if id == request.id)
    );
    let mut changed = request.clone();
    changed.body.push('!');
    assert!(matches!(relay.send(&thread, changed), Err(Error::IdConflict(id)) if id == request.id));
    assert!(relay.thread(&id("other"), None).unwrap().is_empty());
}

#[test]
fn thread_rejects_gaps_and_duplicate_ids_before_appending() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let storage = LocalDirStorage::new(root.path()).unwrap();
    let thread = id("demo");
    let mut duplicate = relay.send(&thread, outgoing(&[], "original")).unwrap();

    duplicate.seq = 2;
    create(
        &storage,
        "threads/demo/log/00000000000000000002.json",
        &duplicate,
    );
    assert!(matches!(
        relay.thread(&thread, None),
        Err(Error::InconsistentRecord(_))
    ));
    assert!(matches!(
        relay.send(&thread, outgoing(&[], "gap")),
        Err(Error::InconsistentRecord(_))
    ));
    fs::remove_file(
        root.path()
            .join("threads/demo/log/00000000000000000002.json"),
    )
    .unwrap();

    duplicate.seq = 1;
    create(
        &storage,
        "threads/demo/log/00000000000000000001.json",
        &duplicate,
    );
    assert!(matches!(
        relay.thread(&thread, None),
        Err(Error::InconsistentRecord(_))
    ));
    assert!(matches!(
        relay.send(&thread, outgoing(&[], "duplicate")),
        Err(Error::InconsistentRecord(_))
    ));
}
