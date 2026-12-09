use std::{
    collections::BTreeMap,
    num::NonZeroU64,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::mpsc,
    time::Duration,
};

use relay_core::WorkerState::{Active, Revoked};
use relay_storage::{PutCondition, Storage, StorageError};
use serde_json::json;

use super::{
    Error, LocalDirStorage, MessageContent, OutgoingMessage, Path, PodId, Relay, fs, id, open,
    read, thread,
};

type LocalRelay = Relay<LocalDirStorage>;
type Work<'a> = Relay<&'a dyn Storage>;

fn work<T>(
    relay: &LocalRelay,
    pod: &PodId,
    actor: &str,
    operation: impl FnOnce(&Work<'_>) -> Result<T, Error>,
) -> Result<T, Error> {
    relay.with_work(Some(pod), Some(&id(actor)), operation)
}

fn setup(root: &Path, workers: &[&str]) -> (LocalRelay, PodId) {
    let relay = open(root);
    let pod = "project".parse().unwrap();
    relay.create_pod(&pod, &id("owner"), None).unwrap();
    for agent in workers {
        relay
            .set_pod_worker(&pod, &id("owner"), &id(agent), Active)
            .unwrap();
    }
    (relay, pod)
}

fn request(actor: &str, to: &[&str]) -> OutgoingMessage {
    OutgoingMessage::new(
        id(actor),
        to.iter().map(|agent| id(agent)).collect(),
        "work".into(),
    )
}

fn history(relay: &Work<'_>) -> Result<Vec<relay_schema::Message>, Error> {
    relay.thread(relay.work_thread(None)?, None)
}

fn snapshot(root: &Path) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(snapshot(&path));
        } else {
            files.insert(path.clone(), fs::read(path).unwrap());
        }
    }
    files
}

// Ticket 14 AC 1, integration
#[test]
fn pod_discovery_lists_current_memberships() {
    let dir = tempfile::tempdir().unwrap();
    let (relay, _) = setup(dir.path(), &[]);
    let owner = id("owner");
    let worker = id("worker");
    let child = "project/Front".parse().unwrap();
    for (pod, actor, purpose) in [
        ("project/sibling", &owner, None),
        ("project/Front", &owner, Some("Lane: frontend")),
        ("project-z", &owner, None),
        ("private", &id("other"), Some("Private purpose")),
    ] {
        relay
            .create_pod(
                &pod.parse().unwrap(),
                actor,
                purpose.map(|p| p.parse().unwrap()),
            )
            .unwrap();
    }

    let list = |actor| serde_json::to_value(relay.list_pods(actor).unwrap()).unwrap();
    assert_eq!(
        list(&owner),
        json!({"actor":"owner", "pods":[
            {"id":"project", "role":"owner"},
            {"id":"project-z", "role":"owner"},
            {"id":"project/Front", "role":"owner", "purpose":"Lane: frontend"},
            {"id":"project/sibling", "role":"owner"}
        ]})
    );
    let empty = json!({"actor":"worker", "pods":[]});
    assert_eq!(list(&worker), empty);
    relay
        .set_pod_worker(&child, &owner, &worker, Active)
        .unwrap();
    assert_eq!(
        list(&worker),
        json!({"actor":"worker", "pods":[
            {"id":"project/Front", "role":"worker", "purpose":"Lane: frontend"}
        ]})
    );
    relay
        .set_pod_worker(&child, &owner, &worker, Revoked)
        .unwrap();
    assert_eq!(list(&worker), empty);
}

// Ticket 39 AC 1, integration
#[test]
fn project_reads_share_root_lock_with_readers() {
    let dir = tempfile::tempdir().unwrap();
    let (relay, pod) = setup(dir.path(), &["worker"]);
    let worker = id("worker");
    let scope = "project/*".parse().unwrap();
    let message = work(&relay, &pod, "owner", |relay| {
        relay.send(relay.work_thread(None)?, request("owner", &["worker"]))
    })
    .unwrap();

    let storage = LocalDirStorage::new(dir.path()).unwrap();
    let reader = storage.lock_shared().unwrap();
    assert!(matches!(
        reader.put("probe.json", b"{}", PutCondition::IfNoneMatchStar),
        Err(StorageError::Io(error)) if error.kind() == std::io::ErrorKind::PermissionDenied
    ));
    let writer = fs::OpenOptions::new()
        .write(true)
        .open(dir.path().join(".relay-lock"))
        .unwrap();
    thread::scope(|threads| {
        let (done, completed) = mpsc::channel();
        let (relay, scope, worker) = (&relay, &scope, &worker);
        threads.spawn(move || {
            let inboxes = relay.project_inboxes(scope, worker).unwrap();
            let discovery = relay.list_pods_in_scope(worker, Some(scope)).unwrap();
            let _ = done.send((inboxes, discovery));
        });
        let snapshot = completed.recv_timeout(Duration::from_secs(5));
        let write_during_read = writer.try_lock();
        drop(reader);
        let (inboxes, discovery) = snapshot.expect("project reads blocked behind a shared reader");
        assert!(matches!(
            write_during_read,
            Err(fs::TryLockError::WouldBlock)
        ));
        assert_eq!(inboxes[0].entries[0].message, message);
        assert_eq!(discovery.pods[0].head, Some(message.seq));
    });
    writer.try_lock().unwrap();
}

// Tickets 30 and 39, integration
#[test]
fn project_inboxes_read_only_current_memberships() {
    let dir = tempfile::tempdir().unwrap();
    let (relay, parent) = setup(dir.path(), &[]);
    let owner = id("owner");
    let worker = id("worker");
    let other = id("other");
    let scope = "project/*".parse().unwrap();
    let child: PodId = "project/child".parse().unwrap();
    let sibling: PodId = "project/sibling".parse().unwrap();
    let unrelated: PodId = "project-z".parse().unwrap();
    for pod in [&child, &sibling, &unrelated] {
        relay.create_pod(pod, &owner, None).unwrap();
    }
    relay
        .set_pod_worker(&child, &owner, &other, Active)
        .unwrap();
    for pod in [&child, &unrelated] {
        relay.set_pod_worker(pod, &owner, &worker, Active).unwrap();
        work(&relay, pod, "owner", |relay| {
            relay.send(relay.work_thread(None)?, request("owner", &["worker"]))
        })
        .unwrap();
    }
    work(&relay, &child, "owner", |relay| {
        relay.send(relay.work_thread(None)?, request("owner", &["other"]))
    })
    .unwrap();

    let before = snapshot(dir.path());
    let inboxes = relay.project_inboxes(&scope, &worker).unwrap();
    assert_eq!(inboxes.len(), 1);
    assert_eq!(inboxes[0].pod, child);
    assert_eq!(inboxes[0].entries.len(), 1);
    assert_eq!(
        inboxes[0].entries[0].message.to,
        std::slice::from_ref(&worker)
    );
    assert!(
        relay
            .list_pods_in_scope(&worker, Some(&scope))
            .unwrap()
            .pods
            .iter()
            .map(|pod| &pod.id)
            .eq([&child])
    );
    assert!(
        relay
            .project_inboxes(&"Project/*".parse().unwrap(), &worker)
            .unwrap()
            .is_empty()
    );
    assert_eq!(snapshot(dir.path()), before);

    let bad_inbox = dir.path().join(format!(
        "pods/project/subpods/child/agents/worker/inbox/{}.json",
        inboxes[0].entries[0].message.id
    ));
    fs::write(bad_inbox, b"invalid record").unwrap();
    assert!(matches!(
        relay.project_inboxes(&scope, &worker),
        Err(Error::RecordJson { .. })
    ));
    relay
        .set_pod_worker(&child, &owner, &worker, Revoked)
        .unwrap();
    relay
        .set_pod_worker(&parent, &owner, &worker, Active)
        .unwrap();
    let inboxes = relay.project_inboxes(&scope, &worker).unwrap();
    assert_eq!(inboxes.len(), 1);
    assert_eq!(inboxes[0].pod, parent);
    assert!(inboxes[0].entries.is_empty());
}

// Tickets 27 and 39, integration
#[test]
fn pod_discovery_exposes_only_authorized_committed_heads() {
    let dir = tempfile::tempdir().unwrap();
    let (relay, parent) = setup(dir.path(), &["worker"]);
    let owner = id("owner");
    let worker = id("worker");
    let child = "project/frontend".parse().unwrap();
    relay.create_pod(&child, &owner, None).unwrap();
    let list = || serde_json::to_value(relay.list_pods(&worker).unwrap()).unwrap();
    assert_eq!(
        list(),
        json!({"actor":"worker", "pods":[{"id":"project", "role":"worker"}]})
    );

    let meta_path = dir.path().join("pods/project/threads/project/meta.json");
    let send = || {
        work(&relay, &parent, "owner", |relay| {
            relay.send(relay.work_thread(None)?, request("owner", &["worker"]))
        })
        .unwrap()
    };
    send();
    assert_eq!(list()["pods"][0]["head"], 0);
    let stale_meta = fs::read(&meta_path).unwrap();
    send();
    assert_eq!(list()["pods"][0]["head"], 1);

    let mut wrong_meta: serde_json::Value = serde_json::from_slice(&stale_meta).unwrap();
    wrong_meta["lastSeq"] = json!(7);
    for unusable_meta in [
        stale_meta,
        wrong_meta.to_string().into_bytes(),
        b"{".to_vec(),
    ] {
        fs::write(&meta_path, unusable_meta).unwrap();
        assert_eq!(list()["pods"][0]["head"], 1);
    }
    fs::remove_file(&meta_path).unwrap();
    assert_eq!(list()["pods"][0]["head"], 1);

    // An inaccessible log must not even be listed.
    let private_thread = dir
        .path()
        .join("pods/project/subpods/frontend/threads/frontend");
    fs::create_dir_all(&private_thread).unwrap();
    fs::write(private_thread.join("log"), b"not a directory").unwrap();
    assert_eq!(list()["pods"].as_array().unwrap().len(), 1);
    fs::remove_file(private_thread.join("log")).unwrap();

    relay
        .set_pod_worker(&child, &owner, &worker, Active)
        .unwrap();
    // The head comes from the slot name. No other message data is loaded.
    let log = private_thread.join("log");
    fs::create_dir_all(&log).unwrap();
    fs::write(log.join("18446744073709551615.json"), b"unread body").unwrap();
    assert_eq!(
        list()["pods"][1],
        json!({"id":"project/frontend", "role":"worker", "head": u64::MAX})
    );
    relay
        .set_pod_worker(&child, &owner, &worker, Revoked)
        .unwrap();
    assert_eq!(list()["pods"].as_array().unwrap().len(), 1);
}

// Ticket 14 AC 3, integration
#[test]
fn pod_discovery_handles_unpublished_and_invalid_records() {
    let dir = tempfile::tempdir().unwrap();
    let (relay, _) = setup(dir.path(), &[]);
    let owner = id("owner");
    let pods = dir.path().join("pods");
    for path in [
        "unpublished/subpods/also-unpublished",
        "project/subpods/unfinished",
    ] {
        fs::create_dir_all(pods.join(path)).unwrap();
    }
    assert_eq!(
        serde_json::to_value(relay.list_pods(&owner).unwrap()).unwrap(),
        json!({"actor":"owner", "pods":[{"id":"project", "role":"owner"}]})
    );

    let child = pods.join("project/subpods/unfinished/pod.json");
    for record in [
        json!({"id":"project/wrong", "parent":"project", "owner":"owner", "workers":[]}),
        json!({"id":"project/unfinished", "parent":"wrong", "owner":"owner", "workers":[]}),
        json!({"id":"project/unfinished", "parent":"project", "owner":"other", "workers":[]}),
    ] {
        fs::write(&child, record.to_string()).unwrap();
        assert!(matches!(
            relay.list_pods(&owner),
            Err(Error::InconsistentRecord(_))
        ));
    }
    fs::remove_file(&child).unwrap();

    let orphan = pods.join("unpublished/subpods/also-unpublished/pod.json");
    let record = json!({
        "id":"unpublished/also-unpublished", "parent":"unpublished", "owner":"other", "workers":[]
    });
    fs::write(orphan, record.to_string()).unwrap();
    assert!(matches!(
        relay.list_pods(&owner),
        Err(Error::InconsistentRecord(_))
    ));
}

// Ticket 11 AC 2, integration
#[test]
fn pod_roster_enforces_owner_and_membership_lifecycle() {
    let dir = tempfile::tempdir().unwrap();
    let (relay, pod) = setup(dir.path(), &[]);
    let child = "project/frontend".parse().unwrap();
    let sibling = "project/backend".parse().unwrap();
    for subpod in [&child, &sibling] {
        relay.create_pod(subpod, &id("owner"), None).unwrap();
    }

    let initial = work(&relay, &child, "owner", |relay| {
        relay.send(relay.work_thread(None)?, request("owner", &[]))
    })
    .unwrap();
    relay
        .set_pod_worker(&pod, &id("owner"), &id("parent_worker"), Active)
        .unwrap();
    assert!(matches!(
        work(&relay, &child, "parent_worker", history),
        Err(Error::PodAccessDenied)
    ));
    assert!(matches!(
        relay.set_pod_worker(&pod, &id("parent_worker"), &id("outsider"), Active),
        Err(Error::PodAccessDenied)
    ));
    assert!(matches!(
        relay.set_pod_worker(&child, &id("owner"), &id("owner"), Revoked),
        Err(Error::PodOwnerFixed)
    ));
    assert!(matches!(
        relay.set_pod_worker(&child, &id("owner"), &id("outsider"), Revoked),
        Err(Error::PodWorkerNotFound)
    ));
    relay
        .set_pod_worker(&child, &id("owner"), &id("child_worker"), Active)
        .unwrap();
    let roster_before =
        fs::read(dir.path().join("pods/project/subpods/frontend/pod.json")).unwrap();
    relay
        .set_pod_worker(&child, &id("owner"), &id("child_worker"), Active)
        .unwrap();
    assert_eq!(
        fs::read(dir.path().join("pods/project/subpods/frontend/pod.json")).unwrap(),
        roster_before
    );
    let shown = relay.show_pod(&child, &id("child_worker")).unwrap();
    assert_eq!(shown.record.workers[0].agent, id("child_worker"));
    assert!(shown.subpods.is_empty());
    assert_eq!(
        work(&relay, &child, "child_worker", history).unwrap(),
        [initial]
    );
    for denied in [&pod, &sibling] {
        assert!(matches!(
            relay.show_pod(denied, &id("child_worker")),
            Err(Error::PodAccessDenied)
        ));
        assert!(matches!(
            work(&relay, denied, "child_worker", history),
            Err(Error::PodAccessDenied)
        ));
    }
    let later = work(&relay, &child, "owner", |relay| {
        relay.send(
            relay.work_thread(None)?,
            request("owner", &["child_worker"]),
        )
    })
    .unwrap();
    assert_eq!(
        work(&relay, &child, "child_worker", |relay| relay
            .inbox(&id("child_worker")))
        .unwrap()[0]
            .message,
        later
    );
    relay
        .set_pod_worker(&child, &id("owner"), &id("child_worker"), Revoked)
        .unwrap();
    let revoked = snapshot(dir.path());
    relay
        .set_pod_worker(&child, &id("owner"), &id("child_worker"), Revoked)
        .unwrap();
    assert!(matches!(
        relay.set_pod_worker(&child, &id("owner"), &id("child_worker"), Active),
        Err(Error::PodWorkerRevoked)
    ));
    assert!(matches!(
        work(&relay, &child, "child_worker", history),
        Err(Error::PodAccessDenied)
    ));
    assert_eq!(snapshot(dir.path()), revoked);
}

// Ticket 11 AC 4, integration
#[test]
fn pod_broadcast_commits_once_to_current_members() {
    let dir = tempfile::tempdir().unwrap();
    let (relay, pod) = setup(dir.path(), &[]);
    let stream = id("build");
    let broadcast = request("owner", &[]);
    let before = snapshot(dir.path());
    assert!(matches!(
        work(&relay, &pod, "owner", |relay| relay
            .handoff_all(&stream, broadcast.clone())),
        Err(Error::EmptyBroadcast)
    ));
    assert_eq!(snapshot(dir.path()), before);
    for agent in ["zoe", "ada", "retired"] {
        relay
            .set_pod_worker(&pod, &id("owner"), &id(agent), Active)
            .unwrap();
    }
    relay
        .set_pod_worker(&pod, &id("owner"), &id("retired"), Revoked)
        .unwrap();
    let before = snapshot(dir.path());
    assert!(matches!(
        work(&relay, &pod, "owner", |relay| relay
            .handoff_all(&stream, request("owner", &["ada"]))),
        Err(Error::BroadcastWithRecipients)
    ));
    assert_eq!(snapshot(dir.path()), before);
    let message = work(&relay, &pod, "owner", |relay| {
        relay.handoff_all(&stream, broadcast.clone())
    })
    .unwrap();
    assert_eq!(message.to, [id("ada"), id("zoe")]);
    assert_eq!(
        message.content,
        MessageContent::Handoff {
            stream: stream.clone(),
            body: "work".into()
        }
    );
    assert_eq!(
        work(&relay, &pod, "owner", |relay| relay
            .handoff_all(&stream, broadcast))
        .unwrap(),
        message
    );
    assert_eq!(
        work(&relay, &pod, "owner", history).unwrap(),
        std::slice::from_ref(&message)
    );
    assert!(
        work(&relay, &pod, "owner", |relay| relay.inbox(&id("owner")))
            .unwrap()
            .is_empty()
    );
    for agent in ["ada", "zoe"] {
        let inbox = work(&relay, &pod, agent, |relay| relay.inbox(&id(agent))).unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].message, message);
    }
    assert!(!dir.path().join("pods/project/agents/retired").exists());
}

// Ticket 11 AC 5, integration
#[test]
fn pod_broadcast_retry_repairs_original_active_recipients() {
    let dir = tempfile::tempdir().unwrap();
    let (relay, pod) = setup(dir.path(), &["ada", "bob", "zoe"]);
    let stream = id("build");
    let broadcast = request("owner", &[]);
    let path = |agent: &str| {
        dir.path().join(format!(
            "pods/project/agents/{agent}/inbox/{}.json",
            broadcast.id
        ))
    };
    let blocked = path("bob");
    fs::create_dir_all(&blocked).unwrap();
    assert!(matches!(
        work(&relay, &pod, "owner", |relay| relay
            .handoff_all(&stream, broadcast.clone())),
        Err(Error::Storage(_))
    ));
    let original = work(&relay, &pod, "owner", history).unwrap().remove(0);
    assert!(path("ada").is_file());
    assert!(!path("zoe").exists());
    fs::remove_dir(&blocked).unwrap();
    relay
        .set_pod_worker(&pod, &id("owner"), &id("bob"), Revoked)
        .unwrap();
    relay
        .set_pod_worker(&pod, &id("owner"), &id("new"), Active)
        .unwrap();
    let before = snapshot(dir.path());
    for (change, stream, steer) in [
        (
            OutgoingMessage {
                body: "changed".into(),
                ..broadcast.clone()
            },
            id("build"),
            false,
        ),
        (broadcast.clone(), id("other"), false),
        (broadcast.clone(), id("build"), true),
    ] {
        assert!(matches!(
            work(&relay, &pod, "owner", |relay| if steer {
                relay.steer(&stream, change)
            } else {
                relay.handoff_all(&stream, change)
            }),
            Err(Error::IdConflict(_))
        ));
    }
    let direct = OutgoingMessage {
        to: vec![id("ada")],
        ..broadcast.clone()
    };
    assert!(matches!(
        work(&relay, &pod, "owner", |relay| relay.handoff(
            relay.work_thread(None)?,
            &stream,
            direct
        )),
        Err(Error::IdConflict(_))
    ));
    assert_eq!(snapshot(dir.path()), before);
    let retried = work(&relay, &pod, "owner", |relay| {
        relay.handoff_all(&stream, broadcast.clone())
    })
    .unwrap();
    assert_eq!(retried, original);
    assert_eq!(retried.to, [id("ada"), id("bob"), id("zoe")]);
    assert_eq!(
        work(&relay, &pod, "owner", history).unwrap(),
        std::slice::from_ref(&original)
    );
    assert_eq!(fs::read(path("ada")).unwrap(), before[&path("ada")]);
    assert_eq!(
        work(&relay, &pod, "zoe", |relay| relay.inbox(&id("zoe"))).unwrap()[0].message,
        original
    );
    assert!(!path("bob").exists());
    assert!(!path("new").exists());
    assert!(
        dir.path()
            .join("pods/project/threads/project/meta.json")
            .is_file()
    );
}

// Ticket 11 AC 5, integration
#[test]
fn pod_uncommitted_retry_conflicts_after_recipient_change() {
    let dir = tempfile::tempdir().unwrap();
    let (relay, pod) = setup(dir.path(), &["ada"]);
    let stream = id("build");
    let broadcast = request("owner", &[]);
    let interrupted = Relay::with_clock(LocalDirStorage::new(dir.path()).unwrap(), || {
        panic!("interrupted after UUID reservation")
    });
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            let _ = work(&interrupted, &pod, "owner", |relay| {
                relay.handoff_all(&stream, broadcast.clone())
            });
        }))
        .is_err()
    );
    let binding = format!("pods/project/message-ids/{}.json", broadcast.id);
    let reserved: serde_json::Value = read(&LocalDirStorage::new(dir.path()).unwrap(), &binding);
    assert_eq!(reserved["to"], serde_json::json!(["ada"]));
    assert!(work(&relay, &pod, "owner", history).unwrap().is_empty());
    let direct = OutgoingMessage {
        to: vec![id("ada")],
        ..broadcast.clone()
    };
    assert!(matches!(
        work(&relay, &pod, "owner", |relay| relay.handoff(
            relay.work_thread(None)?,
            &stream,
            direct
        )),
        Err(Error::IdConflict(_))
    ));
    relay
        .set_pod_worker(&pod, &id("owner"), &id("bob"), Active)
        .unwrap();
    let before = snapshot(dir.path());
    assert!(matches!(
        work(&relay, &pod, "owner", |relay| relay
            .handoff_all(&stream, broadcast)),
        Err(Error::IdConflict(_))
    ));
    assert_eq!(snapshot(dir.path()), before);
    let fresh = work(&relay, &pod, "owner", |relay| {
        relay.handoff_all(&stream, request("owner", &[]))
    })
    .unwrap();
    assert_eq!(fresh.seq, 0);
    assert_eq!(fresh.to, [id("ada"), id("bob")]);
}

// Ticket 11 AC 6, integration
#[test]
fn pod_revoke_orders_with_reads_and_message_commit() {
    let dir = tempfile::tempdir().unwrap();
    let (relay, pod) = setup(dir.path(), &["ada", "zoe"]);
    let first = request("ada", &["owner"]);
    let second = request("zoe", &["owner"]);
    let (reading, begun) = mpsc::sync_channel(0);
    let (revoking, pending) = mpsc::sync_channel(0);
    thread::scope(|threads| {
        let (relay, pod, first) = (&relay, &pod, &first);
        let writer = threads.spawn(move || {
            work(relay, pod, "ada", |relay| {
                assert!(history(relay)?.is_empty());
                reading.send(()).unwrap();
                pending.recv_timeout(Duration::from_secs(5)).unwrap();
                let message = relay.send(relay.work_thread(None)?, first.clone())?;
                assert_eq!(
                    relay.send(relay.work_thread(None)?, first.clone())?,
                    message
                );
                history(relay)
            })
        });
        begun.recv_timeout(Duration::from_secs(5)).unwrap();
        let revoker = threads.spawn(|| {
            revoking.send(()).unwrap();
            relay.set_pod_worker(pod, &id("owner"), &id("ada"), Revoked)
        });
        assert_eq!(writer.join().unwrap().unwrap()[0].id, first.id);
        revoker.join().unwrap().unwrap();
    });
    let (ready, waiting) = mpsc::sync_channel(0);
    let (revoked, can_proceed) = mpsc::sync_channel(0);
    thread::scope(|threads| {
        let (relay, pod, second) = (&relay, &pod, &second);
        let waiting_worker = threads.spawn(move || {
            ready.send(()).unwrap();
            can_proceed.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(matches!(
                work(relay, pod, "zoe", history),
                Err(Error::PodAccessDenied)
            ));
            assert!(matches!(
                work(relay, pod, "zoe", |relay| relay
                    .send(relay.work_thread(None)?, second.clone())),
                Err(Error::PodAccessDenied)
            ));
        });
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        relay
            .set_pod_worker(pod, &id("owner"), &id("zoe"), Revoked)
            .unwrap();
        let before = snapshot(dir.path());
        revoked.send(()).unwrap();
        waiting_worker.join().unwrap();
        assert_eq!(snapshot(dir.path()), before);
    });
    assert_eq!(
        work(&relay, &pod, "owner", history).unwrap()[0].id,
        first.id
    );
    assert!(
        !dir.path()
            .join(format!("pods/project/message-ids/{}.json", second.id))
            .exists()
    );
}

// Ticket 11 AC 6, integration
#[test]
fn pod_revoke_fences_claims_and_retries() {
    let dir = tempfile::tempdir().unwrap();
    let (relay, pod) = setup(dir.path(), &["ada"]);
    let owner_work = request("owner", &["ada"]);
    let worker_write = request("ada", &["owner"]);
    let pending = request("ada", &["owner"]);
    work(&relay, &pod, "owner", |relay| {
        relay.send(relay.work_thread(None)?, owner_work.clone())
    })
    .unwrap();
    let lease = work(&relay, &pod, "ada", |relay| {
        relay.claim(&id("ada"), owner_work.id, &id("ada"), None)
    })
    .unwrap();
    work(&relay, &pod, "ada", |relay| {
        relay.claim_write(&id("ada"), owner_work.id, &id("ada"), lease.epoch, "kept")?;
        relay.send(relay.work_thread(None)?, worker_write.clone())
    })
    .unwrap();
    let interrupted = Relay::with_clock(LocalDirStorage::new(dir.path()).unwrap(), || {
        panic!("interrupted after UUID reservation")
    });
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            let _ = work(&interrupted, &pod, "ada", |relay| {
                relay.send(relay.work_thread(None)?, pending.clone())
            });
        }))
        .is_err()
    );
    let missing_fanout = dir.path().join(format!(
        "pods/project/agents/owner/inbox/{}.json",
        worker_write.id
    ));
    fs::remove_file(&missing_fanout).unwrap();
    relay
        .set_pod_worker(&pod, &id("owner"), &id("ada"), Revoked)
        .unwrap();
    let before = snapshot(dir.path());
    let denied = |result: Result<(), Error>| assert!(matches!(result, Err(Error::PodAccessDenied)));
    let worker = id("ada");
    let epoch = NonZeroU64::MIN;
    let uuid = owner_work.id;
    denied(work(&relay, &pod, "ada", |_| {
        panic!("revoked closure must not run")
    }));
    denied(work(&relay, &pod, "ada", |relay| {
        relay.claim(&worker, uuid, &worker, None).map(drop)
    }));
    denied(work(&relay, &pod, "ada", |relay| {
        relay
            .renew(&worker, uuid, &worker, epoch, Some(30))
            .map(drop)
    }));
    denied(work(&relay, &pod, "ada", |relay| {
        relay
            .claim_write(&worker, uuid, &worker, epoch, "rejected")
            .map(drop)
    }));
    denied(work(&relay, &pod, "ada", |relay| {
        relay.complete(&worker, uuid, &worker, epoch).map(drop)
    }));
    for request in [worker_write, pending] {
        denied(work(&relay, &pod, "ada", |relay| {
            relay.send(relay.work_thread(None)?, request).map(drop)
        }));
    }
    denied(work(&relay, &pod, "owner", |relay| {
        relay.claim(&worker, uuid, &worker, None).map(drop)
    }));
    assert!(!missing_fanout.exists());
    assert_eq!(snapshot(dir.path()), before);
    assert_eq!(work(&relay, &pod, "owner", history).unwrap().len(), 2);
}
