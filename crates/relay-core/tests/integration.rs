use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    sync::{Arc, Barrier, Mutex, Once},
    thread,
    time::Instant,
};

use relay_core::{Error, OutgoingMessage, PodId, Relay};
use relay_schema::{Identifier, InboxEntry, Lease, Message, MessageContent, ThreadMeta};
use relay_storage::{GetResult, LocalDirStorage, PutCondition, Storage, StorageError};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use time::{SignedDuration, UtcDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

const META: &str = "threads/demo/meta.json";
const FIRST: &str = "threads/demo/log/00000000000000000000.json";

#[path = "integration/pods.rs"]
mod pods;

#[path = "integration/pod_joins.rs"]
mod pod_joins;

#[path = "integration/pod_invites.rs"]
mod pod_invites;

// Ticket 12 AC 3 and AC 6, integration
#[test]
fn pod_storage_isolates_scopes() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let storage = LocalDirStorage::new(root.path()).unwrap();
    let owner = id("sender");
    let recipient = id("worker");
    let uuid = Uuid::new_v4();
    let scopes = [
        ("work", "pods/work"),
        ("work/work", "pods/work/subpods/work"),
        ("work/front", "pods/work/subpods/front"),
        ("work/Front", "pods/work/subpods/Front"),
        ("front", "pods/front"),
    ];

    for (name, prefix) in scopes {
        let pod: PodId = name.parse().unwrap();
        relay.create_pod(&pod, &owner, None).unwrap();
        let record_key = format!("{prefix}/pod.json");
        let mut record: Value = read(&storage, &record_key);
        let worker = name.replace('/', "_");
        record["workers"] = json!([
            {"agent":worker,"state":"active"},
            {"agent":"worker","state":"active"}
        ]);
        replace_record(&storage, &record_key, &record);
        let message = relay
            .with_work(Some(&pod), Some(&owner), |scoped| -> Result<_, Error> {
                let lock = fs::File::open(root.path().join(".relay-lock")).unwrap();
                assert!(matches!(
                    lock.try_lock_shared(),
                    Err(fs::TryLockError::WouldBlock)
                ));
                let thread = scoped.work_thread(None)?;
                assert!(scoped.thread(thread, None)?.is_empty());
                assert!(scoped.inbox(&owner)?.is_empty());
                assert!(matches!(
                    scoped.reply(uuid, outgoing(&[], "wrong scope")),
                    Err(Error::ParentNotFound(_))
                ));
                assert!(matches!(
                    scoped.claim(&owner, uuid, &owner, None),
                    Err(Error::InboxEntryNotFound(_))
                ));
                let mut request = outgoing(&["worker"], name);
                request.id = uuid;
                let message = scoped.send(thread, request)?;
                assert_eq!(message.seq, 0);
                assert_eq!(scoped.thread(thread, None)?, vec![message.clone()]);
                assert!(scoped.thread(&id("wrong-thread"), None).is_err());
                Ok(message)
            })
            .unwrap();
        relay
            .with_work(Some(&pod), Some(&recipient), |scoped| -> Result<_, Error> {
                assert_eq!(scoped.inbox(&recipient)?[0].message, message);
                let lease = scoped.claim(&recipient, uuid, &recipient, None)?;
                assert_eq!(lease.epoch.get(), 1);
                scoped.claim_write(&recipient, uuid, &recipient, lease.epoch, name)?;
                Ok(())
            })
            .unwrap();
        let record: Value = read(&storage, &format!("{prefix}/pod.json"));
        assert_eq!(record["id"], name);
        let thread = name.rsplit('/').next().unwrap();
        let committed: Message = read(
            &storage,
            &format!("{prefix}/threads/{thread}/log/{:020}.json", 0),
        );
        assert_eq!(committed, message);
        let meta: ThreadMeta = read(&storage, &format!("{prefix}/threads/{thread}/meta.json"));
        assert_eq!(meta.thread, message.thread);
        let binding: Value = read(&storage, &format!("{prefix}/message-ids/{uuid}.json"));
        assert_eq!(binding["content"]["body"], name);
    }

    for (name, _) in scopes {
        let pod = name.parse().unwrap();
        let view = relay.show_pod(&pod, &owner).unwrap();
        if name == "work" {
            let names: Vec<_> = view.subpods.iter().map(ToString::to_string).collect();
            assert_eq!(names, ["work/Front", "work/front", "work/work"]);
        }
        assert_eq!(view.record.workers.len(), 2);
        let worker = id(&name.replace('/', "_"));
        assert_eq!(view.record.workers[0].agent, worker);
        assert!(matches!(
            relay.with_work(Some(&pod), Some(&worker), |scoped| scoped.inbox(&recipient)),
            Err(Error::PodAccessDenied),
        ));
        relay
            .with_work(Some(&pod), Some(&recipient), |scoped| -> Result<_, Error> {
                assert_eq!(
                    scoped.thread(scoped.work_thread(None)?, None)?[0].content,
                    MessageContent::Send { body: name.into() }
                );
                let inbox = scoped.inbox(&recipient)?;
                assert_eq!(inbox.len(), 1);
                assert_eq!(inbox[0].claim_result.as_ref().unwrap().body, name);
                let reply = OutgoingMessage::new(recipient.clone(), vec![], "reply".into());
                assert_eq!(scoped.reply(uuid, reply)?.seq, 1);
                Ok(())
            })
            .unwrap();
    }
    assert!(relay.thread(&id("work"), None).unwrap().is_empty());
    assert!(relay.thread(&id("front"), None).unwrap().is_empty());
    assert!(relay.inbox(&recipient).unwrap().is_empty());
    assert!(matches!(
        relay.reply(uuid, outgoing(&[], "reply")),
        Err(Error::ParentNotFound(_))
    ));
    assert!(matches!(
        relay.claim(&recipient, uuid, &owner, None),
        Err(Error::InboxEntryNotFound(_))
    ));
    let mut request = outgoing(&["worker"], "ordinary");
    request.id = uuid;
    assert_eq!(relay.send(&id("work"), request).unwrap().seq, 0);
}

// Ticket 12 AC 3, integration
#[test]
#[cfg(unix)]
fn pod_storage_rejects_unsafe_paths() {
    use std::os::unix::fs::symlink;

    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let owner = id("owner");
    let pod = "relay".parse().unwrap();
    relay.create_pod(&pod, &owner, None).unwrap();

    let parent = root.path().join("pods/relay");
    symlink(outside.path(), parent.join("threads")).unwrap();
    assert!(matches!(
        relay.with_work(Some(&pod), Some(&owner), |scoped| scoped
            .thread(scoped.work_thread(None)?, None)),
        Err(Error::Storage(StorageError::UnsafePath(_)))
    ));
    symlink(outside.path(), parent.join("subpods")).unwrap();
    let subpod = "relay/front".parse().unwrap();
    assert!(matches!(
        relay.create_pod(&subpod, &owner, None),
        Err(Error::Storage(StorageError::UnsafePath(_)))
    ));
    assert!(matches!(
        relay.show_pod(&pod, &owner),
        Err(Error::Storage(StorageError::UnsafePath(_)))
    ));
    fs::remove_file(parent.join("subpods")).unwrap();
    fs::create_dir(parent.join("subpods")).unwrap();
    symlink(outside.path(), parent.join("subpods/front")).unwrap();
    assert!(matches!(
        relay.create_pod(&subpod, &owner, None),
        Err(Error::Storage(StorageError::UnsafePath(_)))
    ));
    assert!(matches!(
        relay.show_pod(&pod, &owner),
        Err(Error::Storage(StorageError::UnsafePath(_)))
    ));
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

// Ticket 12 AC 6, integration
#[test]
fn subpod_storage_fails_closed_on_inconsistent_records() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let storage = LocalDirStorage::new(root.path()).unwrap();
    let owner = id("owner");
    let parent = "work".parse().unwrap();
    let child = "work/front".parse().unwrap();
    let child_key = "pods/work/subpods/front/pod.json";

    relay.create_pod(&parent, &owner, None).unwrap();
    relay.create_pod(&child, &owner, None).unwrap();
    let valid: Value = read(&storage, child_key);
    for corrupt in [
        json!({"id":"other/front","parent":"other","owner":"owner","workers":[]}),
        json!({"id":"work/front","parent":"other","owner":"owner","workers":[]}),
        json!({"id":"work/front","parent":"work","owner":"other","workers":[]}),
        json!({"id":"work/front","parent":"work/front","owner":"owner","workers":[]}),
        json!({"id":"work/front","parent":"work","owner":"owner","workers":["unknown"]}),
    ] {
        replace_record(&storage, child_key, &corrupt);
        assert!(relay.show_pod(&parent, &owner).is_err());
        assert!(relay.show_pod(&child, &owner).is_err());
        assert!(
            relay
                .with_work(Some(&child), Some(&owner), |scoped| scoped
                    .thread(scoped.work_thread(None)?, None))
                .is_err()
        );
        assert_eq!(read::<Value>(&storage, child_key), corrupt);
    }
    replace_record(&storage, child_key, &valid);
    replace_record(
        &storage,
        "pods/work/pod.json",
        &json!({"id":"wrong","owner":"owner","workers":[]}),
    );
    assert!(relay.show_pod(&child, &owner).is_err());
    assert!(
        relay
            .create_pod(&"work/back".parse().unwrap(), &owner, None)
            .is_err()
    );
    assert_eq!(read::<Value>(&storage, child_key), valid);
}

fn replace_record(storage: &LocalDirStorage, key: &str, value: &Value) {
    let GetResult::Found(prior) = storage.get(key, None).unwrap() else {
        panic!("missing {key}");
    };
    storage
        .put(
            key,
            &serde_json::to_vec(value).unwrap(),
            PutCondition::IfMatch(&prior.etag),
        )
        .unwrap();
}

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
            claim_result: None,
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
                claim_result: None,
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
fn thread_sequences_are_independent() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let first_thread = id("demo");
    let other_thread = id("other");
    let first = relay.send(&first_thread, outgoing(&[], "first")).unwrap();
    let other = relay.send(&other_thread, outgoing(&[], "other")).unwrap();
    let second = relay.send(&first_thread, outgoing(&[], "second")).unwrap();

    assert_eq!([first.seq, other.seq, second.seq], [0, 0, 1]);
    assert_eq!(relay.thread(&first_thread, None).unwrap(), [first, second]);
    assert_eq!(relay.thread(&other_thread, None).unwrap(), [other]);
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
        claim_result: None,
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
            lease: None,
            claim_result: None,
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
fn thread_and_inbox_read_stream_events() {
    let root = tempfile::tempdir().unwrap();
    let storage = LocalDirStorage::new(root.path()).unwrap();
    let relay = open(root.path());
    let thread = id("demo");
    let recipient = id("alice");
    let stream = id("stream");
    let timestamp = UtcDateTime::now();
    let messages = [
        MessageContent::Steer {
            body: "adjust".into(),
            stream: stream.clone(),
        },
        MessageContent::Status {
            body: "working".into(),
            stream: stream.clone(),
        },
        MessageContent::Done {
            body: "finished".into(),
            stream,
        },
    ]
    .into_iter()
    .enumerate()
    .map(|(seq, content)| Message {
        id: Uuid::new_v4(),
        thread: thread.clone(),
        seq: seq as u64,
        timestamp,
        from: id("sender"),
        to: vec![recipient.clone()],
        content,
    })
    .collect::<Vec<_>>();
    for message in &messages {
        create(
            &storage,
            &format!("threads/{thread}/log/{:020}.json", message.seq),
            message,
        );
        create(
            &storage,
            &format!("agents/{recipient}/inbox/{}.json", message.id),
            &InboxEntry {
                message: message.clone(),
                lease: None,
                claim_result: None,
            },
        );
    }
    assert_eq!(relay.thread(&thread, None).unwrap(), messages);
    assert_eq!(
        relay
            .inbox(&recipient)
            .unwrap()
            .into_iter()
            .map(|entry| entry.message)
            .collect::<Vec<_>>(),
        messages
    );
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

struct ClaimInbox {
    root: tempfile::TempDir,
    clock: Arc<Mutex<UtcDateTime>>,
    message: Message,
    recipient: Identifier,
    holder: Identifier,
}

impl ClaimInbox {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let now = UtcDateTime::parse("2026-12-07T18:00:00Z", &Rfc3339).unwrap();
        let clock = Arc::new(Mutex::new(now));
        let relay = Self::open_at(root.path(), &clock);
        let message = relay
            .send(&id("demo"), outgoing(&["alice", "bob"], "work item"))
            .unwrap();
        Self {
            root,
            clock,
            message,
            recipient: id("alice"),
            holder: id("worker"),
        }
    }

    fn open_at(root: &Path, clock: &Arc<Mutex<UtcDateTime>>) -> Relay<LocalDirStorage> {
        let clock = Arc::clone(clock);
        Relay::with_clock(LocalDirStorage::new(root).unwrap(), move || {
            *clock.lock().unwrap()
        })
    }

    fn relay(&self) -> Relay<LocalDirStorage> {
        Self::open_at(self.root.path(), &self.clock)
    }

    fn claim(&self, ttl: Option<u32>) -> Lease {
        self.relay()
            .claim(&self.recipient, self.message.id, &self.holder, ttl)
            .unwrap()
    }

    fn key(&self) -> String {
        format!("agents/{}/inbox/{}.json", self.recipient, self.message.id)
    }

    fn stored(&self) -> relay_storage::StoredObject {
        let storage = LocalDirStorage::new(self.root.path()).unwrap();
        let GetResult::Found(object) = storage.get(&self.key(), None).unwrap() else {
            panic!("missing inbox entry");
        };
        object
    }
}

#[test]
fn first_claim_starts_at_epoch_one() {
    let inbox = ClaimInbox::new();
    let lease = inbox.claim(None);
    assert_eq!(lease.epoch.get(), 1);
    assert_eq!(lease.holder.as_ref(), Some(&inbox.holder));
    assert_eq!(
        lease.expires_at,
        inbox.message.timestamp + SignedDuration::minutes(15)
    );
    assert_eq!(
        inbox.relay().inbox(&inbox.recipient).unwrap()[0].lease,
        Some(lease)
    );
}

#[test]
fn claim_requires_an_entry_in_the_named_inbox() {
    let inbox = ClaimInbox::new();
    let relay = inbox.relay();
    let stored = inbox.stored();
    let unrelated = id("unrelated");
    assert!(matches!(
        relay.claim(&unrelated, inbox.message.id, &inbox.holder, None),
        Err(Error::InboxEntryNotFound(id)) if id == inbox.message.id
    ));
    assert!(relay.inbox(&unrelated).unwrap().is_empty());
    assert_eq!(inbox.stored(), stored);
    assert_eq!(inbox.claim(None).epoch.get(), 1);
}

#[test]
fn live_claim_rejects_foreign_holder_and_repeats_idempotently() {
    let inbox = ClaimInbox::new();
    let relay = inbox.relay();
    let lease = inbox.claim(Some(1));
    let stored = inbox.stored();
    let foreign = relay.claim(&inbox.recipient, inbox.message.id, &id("foreign"), Some(1));
    assert!(matches!(foreign, Err(Error::AlreadyClaimed(holder)) if holder == inbox.holder));
    assert_eq!(inbox.claim(Some(90)), lease);
    assert_eq!(inbox.stored(), stored);
}

#[test]
fn racing_claims_have_one_winner() {
    let inbox = ClaimInbox::new();
    let first_read = Arc::new(Barrier::new(2));
    let outcomes = thread::scope(|scope| {
        let handles = [id("worker-a"), id("worker-b")].map(|holder| {
            let storage = LocalDirStorage::new(inbox.root.path()).unwrap();
            let (first_read, now) = (Arc::clone(&first_read), inbox.message.timestamp);
            let once = Once::new();
            let relay = Relay::with_clock(storage, move || {
                // Both claimers must read the unclaimed entry before attempting their CAS.
                once.call_once(|| {
                    first_read.wait();
                });
                now
            });
            let (recipient, message_id) = (&inbox.recipient, inbox.message.id);
            scope.spawn(move || relay.claim(recipient, message_id, &holder, None))
        });
        handles.map(|handle| handle.join().unwrap())
    });
    let (winner, loser) = match outcomes {
        [Ok(winner), Err(loser)] | [Err(loser), Ok(winner)] => (winner, loser),
        outcomes => panic!("expected one winning claim, got {outcomes:?}"),
    };
    assert_eq!(winner.epoch.get(), 1);
    assert!(
        matches!(loser, Error::AlreadyClaimed(holder) if Some(&holder) == winner.holder.as_ref())
    );
    assert_eq!(
        inbox.relay().inbox(&inbox.recipient).unwrap()[0].lease,
        Some(winner)
    );
}

#[test]
fn renew_extends_expiry_at_same_epoch() {
    let inbox = ClaimInbox::new();
    let relay = inbox.relay();
    let lease = inbox.claim(Some(2));
    *inbox.clock.lock().unwrap() += SignedDuration::minutes(1);
    let stored = inbox.stored();
    assert!(matches!(
        relay.renew(
            &inbox.recipient,
            inbox.message.id,
            &inbox.holder,
            lease.epoch,
            Some(1)
        ),
        Err(Error::RenewalDoesNotExtend)
    ));
    assert_eq!(inbox.stored(), stored);
    let renewed = relay
        .renew(
            &inbox.recipient,
            inbox.message.id,
            &inbox.holder,
            lease.epoch,
            Some(5),
        )
        .unwrap();
    assert_eq!(renewed.epoch, lease.epoch);
    assert_eq!(renewed.holder, lease.holder);
    assert!(renewed.expires_at > lease.expires_at);
    assert_eq!(
        renewed.expires_at,
        inbox.message.timestamp + SignedDuration::minutes(6)
    );
    assert_eq!(
        relay.inbox(&inbox.recipient).unwrap()[0].lease,
        Some(renewed)
    );
}

#[test]
fn expiry_allows_higher_epoch_takeover() {
    let inbox = ClaimInbox::new();
    let relay = inbox.relay();
    let original = inbox.claim(Some(1));
    *inbox.clock.lock().unwrap() = original.expires_at;
    let foreign = id("foreign");
    let replacement = relay
        .claim(&inbox.recipient, inbox.message.id, &foreign, Some(1))
        .unwrap();
    assert_eq!(replacement.epoch.get(), 2);
    assert_eq!(replacement.holder, Some(foreign));
}

#[test]
fn complete_releases_for_higher_epoch_takeover() {
    let inbox = ClaimInbox::new();
    let relay = inbox.relay();
    let original = inbox.claim(None);
    let released = relay
        .complete(
            &inbox.recipient,
            inbox.message.id,
            &inbox.holder,
            original.epoch,
        )
        .unwrap();
    assert_eq!(released.holder, None);
    assert_eq!(released.epoch, original.epoch);
    assert_eq!(released.expires_at, original.expires_at);
    let visible = relay.inbox(&inbox.recipient).unwrap();
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].message, inbox.message);
    assert_eq!(visible[0].lease.as_ref(), Some(&released));
    assert_eq!(inbox.claim(None).epoch.get(), 2);
}

#[test]
fn current_holder_can_write() {
    let inbox = ClaimInbox::new();
    let relay = inbox.relay();
    let lease = inbox.claim(None);
    let result = relay
        .claim_write(
            &inbox.recipient,
            inbox.message.id,
            &inbox.holder,
            lease.epoch,
            "work done",
        )
        .unwrap();
    assert_eq!(result.body, "work done");
    assert_eq!(result.holder, inbox.holder);
    assert_eq!(result.epoch, lease.epoch);
    let entry = relay.inbox(&inbox.recipient).unwrap().remove(0);
    assert_eq!(entry.claim_result.as_ref(), Some(&result));
    assert_eq!(entry.lease.as_ref(), Some(&lease));
    assert_eq!(
        relay.thread(&inbox.message.thread, None).unwrap(),
        vec![inbox.message.clone()]
    );
    assert_eq!(relay.inbox(&id("bob")).unwrap()[0].claim_result, None);

    let mut retry = outgoing(&["alice", "bob"], "work item");
    retry.id = inbox.message.id;
    assert_eq!(
        relay.send(&inbox.message.thread, retry).unwrap(),
        inbox.message
    );
    assert_eq!(relay.inbox(&inbox.recipient).unwrap(), vec![entry]);
    relay
        .complete(
            &inbox.recipient,
            inbox.message.id,
            &inbox.holder,
            lease.epoch,
        )
        .unwrap();
    assert_eq!(
        relay.inbox(&inbox.recipient).unwrap()[0].claim_result,
        Some(result)
    );
}

#[test]
fn fenced_write_rejects_stale_epoch_and_wrong_holder() {
    let inbox = ClaimInbox::new();
    let relay = inbox.relay();
    let original = inbox.claim(Some(1));
    relay
        .claim_write(
            &inbox.recipient,
            inbox.message.id,
            &inbox.holder,
            original.epoch,
            "original",
        )
        .unwrap();
    let stored = inbox.stored();
    *inbox.clock.lock().unwrap() = original.expires_at;
    assert!(matches!(
        relay.claim_write(
            &inbox.recipient,
            inbox.message.id,
            &inbox.holder,
            original.epoch,
            "expired"
        ),
        Err(Error::LeaseFenceMismatch)
    ));
    assert_eq!(inbox.stored(), stored);

    let current = inbox.claim(None);
    let stored = inbox.stored();
    for (holder, epoch) in [
        (&inbox.holder, original.epoch),
        (&id("foreign"), current.epoch),
    ] {
        assert!(matches!(
            relay.claim_write(
                &inbox.recipient,
                inbox.message.id,
                holder,
                epoch,
                "bad write"
            ),
            Err(Error::LeaseFenceMismatch)
        ));
        assert!(matches!(
            relay.renew(&inbox.recipient, inbox.message.id, holder, epoch, None),
            Err(Error::LeaseFenceMismatch)
        ));
        assert!(matches!(
            relay.complete(&inbox.recipient, inbox.message.id, holder, epoch),
            Err(Error::LeaseFenceMismatch)
        ));
        assert_eq!(inbox.stored(), stored);
    }
    assert_eq!(
        relay.inbox(&inbox.recipient).unwrap()[0]
            .claim_result
            .as_ref()
            .unwrap()
            .epoch,
        original.epoch
    );
}

#[test]
fn fenced_write_loses_race_with_takeover() {
    let inbox = ClaimInbox::new();
    let original = inbox.claim(Some(1));
    let (read, resume) = (Arc::new(Barrier::new(2)), Arc::new(Barrier::new(2)));
    let storage = LocalDirStorage::new(inbox.root.path()).unwrap();
    let (clock, read_by_writer, resume_writer) = (
        Arc::clone(&inbox.clock),
        Arc::clone(&read),
        Arc::clone(&resume),
    );
    let once = Once::new();
    let writer = Relay::with_clock(storage, move || {
        let now = *clock.lock().unwrap();
        once.call_once(|| {
            read_by_writer.wait();
            resume_writer.wait();
        });
        now
    });
    let (replacement, attempted) = thread::scope(|scope| {
        let write = scope.spawn(|| {
            writer.claim_write(
                &inbox.recipient,
                inbox.message.id,
                &inbox.holder,
                original.epoch,
                "stale result",
            )
        });
        read.wait();
        *inbox.clock.lock().unwrap() = original.expires_at;
        let replacement =
            inbox
                .relay()
                .claim(&inbox.recipient, inbox.message.id, &id("new-holder"), None);
        resume.wait();
        (replacement.unwrap(), write.join().unwrap())
    });
    assert_eq!(replacement.epoch.get(), 2);
    assert!(matches!(attempted, Err(Error::LeaseFenceMismatch)));
    let entry = inbox.relay().inbox(&inbox.recipient).unwrap().remove(0);
    assert_eq!(entry.lease, Some(replacement));
    assert_eq!(entry.claim_result, None);
}

#[test]
fn corrupt_or_implausible_leases_refuse_changes() {
    let inbox = ClaimInbox::new();
    let relay = inbox.relay();
    let lease = inbox.claim(Some(1440));
    let stored = inbox.stored();
    *inbox.clock.lock().unwrap() -= SignedDuration::SECOND;
    assert!(matches!(
        relay.claim(&inbox.recipient, inbox.message.id, &inbox.holder, None),
        Err(Error::LeaseClockSkew)
    ));
    assert_eq!(inbox.stored(), stored);

    *inbox.clock.lock().unwrap() = lease.expires_at;
    let storage = LocalDirStorage::new(inbox.root.path()).unwrap();
    for (epoch, exhausted) in [(0, false), (u64::MAX, true)] {
        let prior = inbox.stored();
        let mut record: serde_json::Value = serde_json::from_slice(&prior.body).unwrap();
        record["lease"]["epoch"] = epoch.into();
        storage
            .put(
                &inbox.key(),
                &serde_json::to_vec(&record).unwrap(),
                PutCondition::IfMatch(&prior.etag),
            )
            .unwrap();
        let stored = inbox.stored();
        let claim = relay.claim(&inbox.recipient, inbox.message.id, &inbox.holder, None);
        assert!(match claim {
            Err(Error::LeaseEpochExhausted(id)) => exhausted && id == inbox.message.id,
            Err(Error::RecordJson { .. }) => !exhausted,
            _ => false,
        });
        assert_eq!(inbox.stored(), stored);
    }
}

fn run_concurrently<T: Send>(count: usize, run: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let start = Barrier::new(count);
    thread::scope(|scope| {
        let tasks: Vec<_> = (0..count)
            .map(|index| {
                let (start, run) = (&start, &run);
                scope.spawn(move || {
                    start.wait();
                    run(index)
                })
            })
            .collect();
        tasks.into_iter().map(|task| task.join().unwrap()).collect()
    })
}

#[test]
fn twenty_agent_soak_delivers_all_messages_and_fences_claims() {
    const AGENTS: usize = 20;
    let started = Instant::now();
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let agents: Vec<_> = (0..AGENTS)
        .map(|index| id(&format!("agent-{index}")))
        .collect();
    let thread = id("soak");
    let stream = id("soak-stream");
    let request = |sender: usize, recipients: [usize; 2], body: String| {
        OutgoingMessage::new(
            agents[sender].clone(),
            recipients
                .into_iter()
                .map(|index| agents[index % AGENTS].clone())
                .collect(),
            body,
        )
    };
    let check = |committed: Message, request: OutgoingMessage, content| {
        assert_eq!(committed.thread, thread);
        assert_eq!(committed.id, request.id);
        assert_eq!(committed.from, request.from);
        assert_eq!(committed.to, request.to);
        assert_eq!(committed.content, content);
        committed
    };
    let send_wave = |wave| {
        run_concurrently(AGENTS, |index| {
            let body = format!("send {wave} from {index}");
            let request = request(index, [index + 1, index + 2], body.clone());
            let sent = open(root).send(&thread, request.clone()).unwrap();
            check(sent, request, MessageContent::Send { body })
        })
    };
    let first_sends = send_wave(1);
    let second_sends = send_wave(2);
    let replies = run_concurrently(AGENTS, |index| {
        let reply_to = first_sends[index].id;
        let body = format!("reply to {index}");
        let request = request((index + 1) % AGENTS, [index, index + 2], body.clone());
        let sent = open(root).reply(reply_to, request.clone()).unwrap();
        check(sent, request, MessageContent::Reply { body, reply_to })
    });
    let handoffs = run_concurrently(AGENTS / 2, |index| {
        let sender = 2 * index;
        let body = format!("handoff from {sender}");
        let request = request(sender, [sender + 1, sender + 2], body.clone());
        let sent = open(root)
            .handoff(&thread, &stream, request.clone())
            .unwrap();
        check(
            sent,
            request,
            MessageContent::Handoff {
                body,
                stream: stream.clone(),
            },
        )
    });

    let relay = open(root);
    let storage = LocalDirStorage::new(root).unwrap();
    let expected: HashMap<_, _> = first_sends
        .iter()
        .chain(&second_sends)
        .chain(&replies)
        .chain(&handoffs)
        .map(|message| (message.id, message))
        .collect();
    assert_eq!(expected.len(), 70);
    let log = relay.thread(&thread, None).unwrap();
    assert_eq!(log.len(), 70);
    let mut committed = HashSet::new();
    for (seq, message) in log.iter().enumerate() {
        assert_eq!(message.seq, seq as u64);
        assert!(committed.insert(message.id), "duplicate {}", message.id);
        assert_eq!(message, expected[&message.id]);
    }
    let latest = log.last().unwrap();
    assert_eq!(
        read::<ThreadMeta>(&storage, "threads/soak/meta.json"),
        ThreadMeta {
            thread: thread.clone(),
            last_seq: latest.seq,
            updated_at: latest.timestamp
        }
    );

    for agent in &agents {
        let mut delivered: Vec<_> = expected
            .values()
            .filter(|message| message.to.contains(agent))
            .copied()
            .collect();
        delivered.sort_unstable_by_key(|message| (message.timestamp, message.seq, message.id));
        let inbox = relay.inbox(agent).unwrap();
        assert_eq!(inbox.len(), 7, "{agent}");
        assert_eq!(
            inbox.iter().map(|entry| &entry.message).collect::<Vec<_>>(),
            delivered,
            "{agent}"
        );
        assert!(
            inbox
                .iter()
                .all(|entry| entry.lease.is_none() && entry.claim_result.is_none())
        );
    }

    assert_soak_claim_fences(root, &agents, &first_sends[0]);
    assert_eq!(relay.thread(&thread, None).unwrap(), log);
    println!("20-agent soak elapsed: {:.3?}", started.elapsed());
}

fn assert_soak_claim_fences(root: &Path, agents: &[Identifier], message: &Message) {
    let clock = Arc::new(Mutex::new(UtcDateTime::now()));
    let expiring = &message.to[0];
    let releasing = &message.to[1];
    let claims = run_concurrently(agents.len(), |index| {
        ClaimInbox::open_at(root, &clock).claim(expiring, message.id, &agents[index], Some(1))
    });
    let mut winners = claims.iter().filter_map(|result| result.as_ref().ok());
    let first = winners.next().expect("one agent should win the claim");
    assert!(
        winners.next().is_none(),
        "only one agent should win the claim"
    );
    let holder = first.holder.as_ref().unwrap();
    assert_eq!(first.epoch.get(), 1);
    for rejected in claims.iter().filter_map(|result| result.as_ref().err()) {
        assert!(
            matches!(rejected, Error::AlreadyClaimed(winner) if winner == holder),
            "{rejected:?}"
        );
    }

    let relay = ClaimInbox::open_at(root, &clock);
    assert_eq!(
        relay.claim(expiring, message.id, holder, Some(5)).unwrap(),
        *first
    );
    let renewed = relay
        .renew(expiring, message.id, holder, first.epoch, Some(2))
        .unwrap();
    assert_eq!(renewed.epoch, first.epoch);
    assert_eq!(renewed.holder, first.holder);
    assert!(renewed.expires_at > first.expires_at);
    let next_holder = agents.iter().find(|agent| *agent != holder).unwrap();
    *clock.lock().unwrap() = renewed.expires_at;
    let takeover = relay
        .claim(expiring, message.id, next_holder, Some(1))
        .unwrap();
    assert_eq!(takeover.epoch.get(), 2);
    assert_eq!(takeover.holder.as_ref(), Some(next_holder));
    let result = relay
        .claim_write(expiring, message.id, next_holder, takeover.epoch, "kept")
        .unwrap();
    for (writer, epoch) in [(next_holder, first.epoch), (holder, takeover.epoch)] {
        assert!(matches!(
            relay.claim_write(expiring, message.id, writer, epoch, "rejected"),
            Err(Error::LeaseFenceMismatch)
        ));
    }
    let storage = LocalDirStorage::new(root).unwrap();
    assert_eq!(
        read::<InboxEntry>(
            &storage,
            &format!("agents/{expiring}/inbox/{}.json", message.id)
        ),
        InboxEntry {
            message: message.clone(),
            lease: Some(takeover),
            claim_result: Some(result)
        }
    );

    // A second recipient has a separate lease, so release can also lead from epoch 1 to 2.
    let first = relay.claim(releasing, message.id, holder, Some(1)).unwrap();
    assert_eq!(first.epoch.get(), 1);
    let released = relay
        .complete(releasing, message.id, holder, first.epoch)
        .unwrap();
    assert_eq!(released.holder, None);
    assert_eq!(released.epoch, first.epoch);
    assert_eq!(released.expires_at, first.expires_at);
    let takeover = relay
        .claim(releasing, message.id, next_holder, Some(1))
        .unwrap();
    assert_eq!(takeover.epoch.get(), 2);
    assert_eq!(takeover.holder.as_ref(), Some(next_holder));
}
