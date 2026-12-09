use std::{
    fs,
    io::Write,
    sync::{Barrier, Mutex, mpsc},
    thread,
    time::Duration,
};

use relay_core::{
    Error, PodId,
    PodJoinDecision::{Approve, Deny},
    PodJoinRequest, PodJoinRole, PodJoinSelection, PodJoinState, PodRole, Relay,
    WorkerState::{Active, Revoked},
};
use relay_storage::{LocalDirStorage, StorageError};
use serde_json::json;
use time::{UtcDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

use super::{OutgoingMessage, id, open};

type LocalRelay = Relay<LocalDirStorage>;

fn project(relay: &LocalRelay) -> (PodId, PodId, PodId) {
    let parent = "project".parse().unwrap();
    let child = "project/child".parse().unwrap();
    let sibling = "project/sibling".parse().unwrap();
    for pod in [&parent, &child, &sibling] {
        relay.create_pod(pod, &id("lead"), None).unwrap();
    }
    (parent, child, sibling)
}

fn request(relay: &LocalRelay, pod: &PodId, agent: &str) -> PodJoinRequest {
    relay
        .submit_pod_join(pod, &id(agent), Uuid::new_v4())
        .unwrap()
}

fn delegate(relay: &LocalRelay, child: &PodId, agent: &str) -> PodJoinRequest {
    let join = request(relay, child, agent);
    relay
        .decide_pod_join(
            child,
            &id("lead"),
            join.id,
            Approve(Some(PodJoinRole::SubpodOwner)),
        )
        .unwrap()
}

// Ticket 25 AC 1, integration
#[test]
fn pod_join_pending_confers_no_access() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let (parent, child, _) = project(&relay);
    let applicant = id("applicant");
    for pod in [&parent, &child] {
        assert_eq!(
            request(&relay, pod, "applicant").state,
            PodJoinState::Pending {}
        );
        assert!(matches!(
            relay.show_pod(pod, &applicant),
            Err(Error::PodAccessDenied)
        ));
        assert!(matches!(
            relay.with_work(Some(pod), Some(&applicant), |work| {
                work.thread(work.work_thread(None)?, None)
            }),
            Err(Error::PodAccessDenied)
        ));
        assert!(matches!(
            relay.with_work(Some(pod), Some(&applicant), |work| {
                work.inbox(&applicant)
            }),
            Err(Error::PodAccessDenied)
        ));
        assert!(matches!(
            relay.with_work(Some(pod), Some(&applicant), |work| {
                work.send(
                    work.work_thread(None)?,
                    OutgoingMessage::new(applicant.clone(), vec![], "hello".into()),
                )
            }),
            Err(Error::PodAccessDenied)
        ));
    }
    assert!(relay.list_pods(&applicant).unwrap().pods.is_empty());
    assert!(matches!(
        relay.submit_pod_join(&"missing".parse().unwrap(), &applicant, Uuid::new_v4()),
        Err(Error::PodNotFound)
    ));
    let child_path = root.path().join("pods/project/subpods/child/pod.json");
    let mut record: serde_json::Value =
        serde_json::from_slice(&fs::read(&child_path).unwrap()).unwrap();
    record["owner"] = json!("another_owner");
    fs::write(child_path, record.to_string()).unwrap();
    assert!(matches!(
        relay.submit_pod_join(&child, &id("other"), Uuid::new_v4()),
        Err(Error::InconsistentRecord(_))
    ));
    let revoked = id("revoked");
    for state in [Active, Revoked] {
        relay
            .set_pod_worker(&parent, &id("lead"), &revoked, state)
            .unwrap();
        assert!(matches!(
            relay.submit_pod_join(&parent, &revoked, Uuid::new_v4()),
            Err(Error::PodJoinIneligible)
        ));
    }
}

// Ticket 25 AC 1, integration
#[test]
fn pod_join_withdrawal_is_requester_only() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let (parent, _, _) = project(&relay);
    let join = request(&relay, &parent, "applicant");
    for actor in ["outsider", "lead"] {
        assert!(matches!(
            relay.withdraw_pod_join(&parent, &id(actor), join.id),
            Err(Error::PodAccessDenied)
        ));
    }
    let withdrawn = relay
        .withdraw_pod_join(&parent, &id("applicant"), join.id)
        .unwrap();
    assert!(
        matches!(withdrawn.state, PodJoinState::Withdrawn { actor, .. } if actor == id("applicant"))
    );
    assert!(matches!(
        relay.decide_pod_join(&parent, &id("lead"), join.id, Approve(None)),
        Err(Error::PodJoinConflict)
    ));
    assert!(relay.list_pods(&id("applicant")).unwrap().pods.is_empty());
}

// Ticket 25 AC 2, integration
#[test]
fn pod_join_approval_enforces_owner_scope_and_granted_role() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let (parent, child, sibling) = project(&relay);
    let lead = id("lead");
    let owner = id("delegate");
    let want_owner = Approve(Some(PodJoinRole::SubpodOwner));
    let parent_join = request(&relay, &parent, "parent_worker");
    let sibling_join = request(&relay, &sibling, "sibling_worker");
    assert!(matches!(
        relay.decide_pod_join(&parent, &lead, parent_join.id, want_owner.clone()),
        Err(Error::PodAccessDenied)
    ));
    assert!(matches!(
        delegate(&relay, &child, "delegate").state,
        PodJoinState::Approved {
            role: PodJoinRole::SubpodOwner,
            ..
        }
    ));
    let discovery = relay.list_pods(&owner).unwrap();
    assert_eq!(discovery.pods.len(), 1);
    assert_eq!(discovery.pods[0].id, child);
    assert_eq!(discovery.pods[0].role, PodRole::Owner);
    let roster = relay.show_pod(&child, &owner).unwrap().record;
    assert_eq!(roster.owner, lead);
    assert_eq!(roster.delegated_owners, std::slice::from_ref(&owner));
    for (pod, join) in [(&parent, parent_join), (&sibling, sibling_join)] {
        assert!(matches!(
            relay.decide_pod_join(pod, &owner, join.id, Deny(None)),
            Err(Error::PodAccessDenied)
        ));
        relay
            .decide_pod_join(pod, &lead, join.id, Approve(None))
            .unwrap();
        assert!(matches!(
            relay.show_pod(pod, &owner),
            Err(Error::PodAccessDenied)
        ));
    }
    let join = request(&relay, &child, "child_worker");
    assert!(matches!(
        relay.decide_pod_join(&child, &owner, join.id, want_owner),
        Err(Error::PodAccessDenied)
    ));
    assert!(matches!(
        relay.decide_pod_join(&child, &owner, join.id, Approve(None)).unwrap().state,
        PodJoinState::Approved { role: PodJoinRole::Worker, actor, .. } if actor == owner
    ));
    relay
        .set_pod_worker(&child, &owner, &id("direct_worker"), Active)
        .unwrap();
    let steered = relay
        .with_work(Some(&child), Some(&owner), |work| {
            work.steer(
                &id("stream"),
                OutgoingMessage::new(owner.clone(), vec![], "guide".into()),
            )
        })
        .unwrap();
    assert_eq!(
        steered.to,
        [id("child_worker"), id("direct_worker"), lead.clone()]
    );
    let steered_by_lead = relay
        .with_work(Some(&child), Some(&lead), |work| {
            work.steer(
                &id("stream"),
                OutgoingMessage::new(lead.clone(), vec![], "guide".into()),
            )
        })
        .unwrap();
    assert!(steered_by_lead.to.contains(&owner));
    let denied = request(&relay, &child, "denied_worker");
    assert!(matches!(
        relay
            .decide_pod_join(&child, &owner, denied.id, Deny(None))
            .unwrap()
            .state,
        PodJoinState::Denied { .. }
    ));
    assert!(matches!(
        relay.decide_pod_join(
            &child,
            &lead,
            join.id,
            Approve(Some(PodJoinRole::SubpodOwner))
        ),
        Err(Error::PodJoinConflict)
    ));
}

// Ticket 25 AC 3, integration
#[test]
fn pod_join_revoked_owner_cannot_decide_or_replay() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let (_, child, _) = project(&relay);
    let delegated = delegate(&relay, &child, "delegate");
    let owner = id("delegate");
    let lead = id("lead");
    let approved = request(&relay, &child, "approved");
    let pending = request(&relay, &child, "pending");
    let outcome = relay
        .decide_pod_join(&child, &owner, approved.id, Approve(None))
        .unwrap();
    assert!(matches!(
        relay.revoke_pod_owner(&child, &owner, &owner),
        Err(Error::PodAccessDenied)
    ));
    assert!(matches!(
        relay.set_pod_worker(&child, &lead, &owner, Revoked),
        Err(Error::PodOwnerFixed)
    ));
    relay.revoke_pod_owner(&child, &lead, &owner).unwrap();
    assert!(
        relay
            .show_pod(&child, &lead)
            .unwrap()
            .record
            .delegated_owners
            .is_empty()
    );
    assert!(relay.list_pods(&owner).unwrap().pods.is_empty());
    assert!(matches!(
        relay.with_work(Some(&child), Some(&owner), |work| work.inbox(&owner)),
        Err(Error::PodAccessDenied)
    ));
    assert!(matches!(
        relay.list_pod_joins(Some(&child), &owner, None),
        Err(Error::PodAccessDenied)
    ));
    for join in [approved, pending] {
        assert!(matches!(
            relay.decide_pod_join(&child, &owner, join.id, Approve(None)),
            Err(Error::PodAccessDenied)
        ));
    }
    assert_eq!(
        relay
            .submit_pod_join(&child, &id("approved"), outcome.id)
            .unwrap(),
        outcome
    );
    assert!(relay.show_pod(&child, &id("approved")).is_ok());
    assert_eq!(
        relay.submit_pod_join(&child, &owner, delegated.id).unwrap(),
        delegated
    );
    assert!(matches!(
        relay.submit_pod_join(&child, &owner, Uuid::new_v4()),
        Err(Error::PodJoinIneligible)
    ));
    assert!(relay.set_pod_worker(&child, &lead, &owner, Active).is_err());
}

// Ticket 25 AC 3, integration
#[test]
fn pod_direct_grant_conflicts_with_pending_join() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let (parent, _, _) = project(&relay);
    let join = request(&relay, &parent, "applicant");
    let lead = id("lead");
    let worker = id("applicant");
    let path = root.path().join("pods/project/pod.json");
    let before = fs::read(&path).unwrap();
    assert!(matches!(
        relay.set_pod_worker(&parent, &lead, &worker, Active),
        Err(Error::PodJoinConflict)
    ));
    assert_eq!(fs::read(&path).unwrap(), before);
    relay
        .decide_pod_join(&parent, &lead, join.id, Deny(None))
        .unwrap();
    relay
        .set_pod_worker(&parent, &lead, &worker, Active)
        .unwrap();
    relay
        .set_pod_worker(&parent, &lead, &worker, Revoked)
        .unwrap();
    assert!(matches!(
        relay.set_pod_worker(&parent, &lead, &worker, Active),
        Err(Error::PodWorkerRevoked)
    ));
}

// Ticket 25 AC 4, integration
#[test]
fn pod_join_request_and_decision_retries_are_idempotent() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let (_, child, sibling) = project(&relay);
    delegate(&relay, &child, "delegate");
    let applicant = id("applicant");
    let lead = id("lead");
    let join = request(&relay, &child, "applicant");
    assert_eq!(
        relay.submit_pod_join(&child, &applicant, join.id).unwrap(),
        join
    );
    assert!(matches!(
        relay.submit_pod_join(&child, &applicant, Uuid::new_v4()),
        Err(Error::PodJoinPending(existing)) if existing == join.id
    ));
    assert!(matches!(
        relay.submit_pod_join(&child, &id("other"), join.id),
        Err(Error::PodJoinConflict)
    ));
    let denial = Deny(Some("Try again later".parse().unwrap()));
    let denied = relay
        .decide_pod_join(&child, &lead, join.id, denial.clone())
        .unwrap();
    let path = root.path().join("pods/project/subpods/child/pod.json");
    let decided = fs::read(&path).unwrap();
    assert_eq!(
        relay
            .decide_pod_join(&child, &lead, join.id, denial.clone())
            .unwrap(),
        denied
    );
    assert_eq!(
        relay.submit_pod_join(&child, &applicant, join.id).unwrap(),
        denied
    );
    for (actor, decision) in [
        (lead.clone(), Deny(None)),
        (lead.clone(), Approve(None)),
        (id("delegate"), denial),
    ] {
        assert!(matches!(
            relay.decide_pod_join(&child, &actor, join.id, decision),
            Err(Error::PodJoinConflict)
        ));
    }
    assert_eq!(fs::read(&path).unwrap(), decided);
    assert!(matches!(
        relay.decide_pod_join(&sibling, &lead, join.id, Approve(None)),
        Err(Error::PodJoinNotFound)
    ));
    let next = request(&relay, &child, "applicant");
    let withdrawn = relay
        .withdraw_pod_join(&child, &applicant, next.id)
        .unwrap();
    assert_eq!(
        relay.submit_pod_join(&child, &applicant, next.id).unwrap(),
        withdrawn
    );
    let third = request(&relay, &child, "applicant");
    assert!(matches!(
        relay.decide_pod_join(&child, &lead, next.id, Approve(None)),
        Err(Error::PodJoinConflict)
    ));
    let approved = relay
        .decide_pod_join(&child, &lead, third.id, Approve(None))
        .unwrap();
    assert_eq!(
        relay
            .decide_pod_join(&child, &lead, third.id, Approve(Some(PodJoinRole::Worker)))
            .unwrap(),
        approved
    );
    assert_eq!(
        relay.submit_pod_join(&child, &applicant, third.id).unwrap(),
        approved
    );
}

// Ticket 25 AC 4, integration
#[test]
fn pod_join_limits_submissions_without_changing_record() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let (parent, child, _) = project(&relay);
    let applicant = id("applicant");
    let first = request(&relay, &parent, "applicant");
    let denied = relay
        .decide_pod_join(&parent, &id("lead"), first.id, Deny(None))
        .unwrap();
    for _ in 1..10 {
        let join = request(&relay, &parent, "applicant");
        relay
            .withdraw_pod_join(&parent, &applicant, join.id)
            .unwrap();
    }

    let path = root.path().join("pods/project/pod.json");
    let before = fs::read(&path).unwrap();
    assert!(matches!(
        relay.submit_pod_join(&parent, &applicant, Uuid::new_v4()),
        Err(Error::PodJoinConflict)
    ));
    assert!(matches!(
        relay.submit_pod_join(&parent, &id("other"), Uuid::nil()),
        Err(Error::PodJoinInvalidId)
    ));
    assert_eq!(
        relay
            .submit_pod_join(&parent, &applicant, first.id)
            .unwrap(),
        denied
    );
    assert_eq!(fs::read(path).unwrap(), before);

    request(&relay, &parent, "other");
    request(&relay, &child, "applicant");
}

// Ticket 25 AC 5, integration
#[test]
fn pod_join_audit_projects_only_authorized_records() {
    let root = tempfile::tempdir().unwrap();
    let at = |time| UtcDateTime::parse(time, &Rfc3339).unwrap();
    let started = at("2026-12-07T18:00:00Z");
    let finished = at("2026-12-07T18:01:00Z");
    let creator = Relay::with_clock(LocalDirStorage::new(root.path()).unwrap(), move || started);
    let relay = Relay::with_clock(LocalDirStorage::new(root.path()).unwrap(), move || finished);
    let (parent, child, sibling) = project(&relay);
    delegate(&relay, &child, "delegate");
    let lead = id("lead");
    let delegate = id("delegate");
    let applicant = id("applicant");
    relay
        .set_pod_worker(&child, &lead, &id("worker"), Active)
        .unwrap();
    let first = request(&creator, &child, "applicant");
    request(&creator, &parent, "applicant");
    let reason = "Private reason";
    let denied = relay
        .decide_pod_join(
            &child,
            &delegate,
            first.id,
            Deny(Some(reason.parse().unwrap())),
        )
        .unwrap();
    assert_eq!(
        serde_json::to_value(&denied).unwrap(),
        json!({
            "pod": "project/child", "id": first.id, "requester": "applicant",
            "created_at": "2026-12-07T18:00:00Z",
            "state": {"status":"denied", "actor":"delegate", "at":"2026-12-07T18:01:00Z", "reason":reason}
        })
    );
    assert!(!format!("{denied:?}").contains(reason));
    for index in 0..101 {
        request(&creator, &child, &format!("guest_{index}"));
    }
    for index in 0..10 {
        let pod = format!("scope_{index}").parse().unwrap();
        relay.create_pod(&pod, &lead, None).unwrap();
        for _ in 0..10 {
            let join = request(&creator, &pod, "applicant");
            relay.withdraw_pod_join(&pod, &applicant, join.id).unwrap();
        }
    }
    let list = |scope: Option<&PodId>, actor, cursor| relay.list_pod_joins(scope, &actor, cursor);
    for actor in ["worker", "outsider", "applicant"] {
        assert!(matches!(
            list(Some(&child), id(actor), None),
            Err(Error::PodAccessDenied)
        ));
    }
    assert!(list(None, id("worker"), None).unwrap().requests.is_empty());
    assert!(matches!(
        list(Some(&sibling), delegate.clone(), None),
        Err(Error::PodAccessDenied)
    ));
    let first_page = list(Some(&child), lead.clone(), None).unwrap();
    let cursor = first_page.next.as_ref().unwrap();
    assert_eq!(first_page.requests.len(), 100);
    assert_eq!(first_page.requests[1], denied);
    assert!(list(Some(&child), delegate.clone(), Some(cursor)).is_err());
    assert!(list(Some(&sibling), lead.clone(), Some(cursor)).is_err());
    assert!(list(None, lead.clone(), Some(cursor)).is_err());
    let scoped_next = list(Some(&child), lead.clone(), Some(cursor)).unwrap();
    assert_eq!(scoped_next.requests.len(), 3);
    assert!(scoped_next.next.is_none());
    let delegate_page = list(Some(&child), delegate.clone(), None).unwrap();
    let new = request(&creator, &child, "applicant");
    let page = list(Some(&child), lead.clone(), Some(cursor)).unwrap();
    assert_eq!(page.requests, [scoped_next.requests, vec![new]].concat());
    let own = list(None, applicant.clone(), None).unwrap();
    assert_eq!(own.requests.len(), 100);
    assert_eq!(own.requests[0].pod, parent);
    assert_eq!(own.requests[1], denied);
    assert_eq!(
        list(None, applicant, own.next.as_ref())
            .unwrap()
            .requests
            .len(),
        3
    );
    let shown = serde_json::to_value(relay.show_pod(&child, &id("worker")).unwrap()).unwrap();
    let discovery = serde_json::to_value(relay.list_pods(&delegate).unwrap()).unwrap();
    assert_eq!(
        shown,
        json!({
            "id":"project/child", "parent":"project", "owner":"lead",
            "workers":[{"agent":"worker","state":"active"}], "delegated_owners":["delegate"], "subpods":[]
        })
    );
    assert_eq!(
        discovery,
        json!({"actor":"delegate","pods":[{"id":"project/child","role":"owner"}]})
    );
    relay.revoke_pod_owner(&child, &lead, &delegate).unwrap();
    assert!(matches!(
        list(Some(&child), delegate, delegate_page.next.as_ref()),
        Err(Error::PodAccessDenied)
    ));
}

// Ticket 25 AC 6, integration
#[test]
fn pod_join_decisions_and_revocation_share_commit_order() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let (_, child, _) = project(&relay);
    delegate(&relay, &child, "delegate");
    let applicant = id("applicant");
    let lead = id("lead");
    let delegate = id("delegate");

    let barrier = Barrier::new(2);
    let attempts = thread::scope(|threads| {
        [Uuid::new_v4(), Uuid::new_v4()]
            .map(|uuid| {
                let (relay, child, applicant, barrier) = (&relay, &child, &applicant, &barrier);
                threads.spawn(move || {
                    barrier.wait();
                    relay.submit_pod_join(child, applicant, uuid)
                })
            })
            .map(|join| join.join().unwrap())
    });
    let (winner, loser) = match &attempts {
        [Ok(winner), Err(loser)] | [Err(loser), Ok(winner)] => (winner, loser),
        other => panic!("expected one submission, got {other:?}"),
    };
    assert!(matches!(loser, Error::PodJoinPending(existing) if *existing == winner.id));

    let (entered, deciding) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let resume = Mutex::new(resume);
    let first = Relay::with_clock(LocalDirStorage::new(root.path()).unwrap(), move || {
        entered.send(()).unwrap();
        resume
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        UtcDateTime::now()
    });
    let decided = thread::scope(|threads| {
        let approval =
            threads.spawn(|| first.decide_pod_join(&child, &delegate, winner.id, Approve(None)));
        deciding.recv_timeout(Duration::from_secs(5)).unwrap();
        let revoke = threads.spawn(|| relay.revoke_pod_owner(&child, &lead, &delegate));
        let denial = threads.spawn(|| relay.decide_pod_join(&child, &lead, winner.id, Deny(None)));
        release.send(()).unwrap();
        let decided = approval.join().unwrap().unwrap();
        revoke.join().unwrap().unwrap();
        assert!(matches!(
            denial.join().unwrap(),
            Err(Error::PodJoinConflict)
        ));
        decided
    });
    assert!(matches!(
        decided.state,
        PodJoinState::Approved {
            role: PodJoinRole::Worker,
            ..
        }
    ));
    let audit = relay.list_pod_joins(None, &applicant, None).unwrap();
    assert_eq!(audit.requests, [decided]);
    assert!(relay.show_pod(&child, &applicant).is_ok());
    let late = request(&relay, &child, "late");
    assert!(matches!(
        relay.decide_pod_join(&child, &delegate, late.id, Deny(None)),
        Err(Error::PodAccessDenied)
    ));
}

// Ticket 25 AC 6, integration
#[test]
fn pod_join_conditional_write_cannot_publish_partial_approval() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let (parent, _, _) = project(&relay);
    let join = request(&relay, &parent, "applicant");
    let path = root.path().join("pods/project/pod.json");
    let before = fs::read(&path).unwrap();
    let fault_path = path.clone();
    let raced = Relay::with_clock(LocalDirStorage::new(root.path()).unwrap(), move || {
        // A writer outside Relay changes the bytes after the etag was read.
        fs::OpenOptions::new()
            .append(true)
            .open(&fault_path)
            .unwrap()
            .write_all(b"\n")
            .unwrap();
        UtcDateTime::now()
    });
    let lead = id("lead");
    let applicant = id("applicant");
    assert!(matches!(
        raced.decide_pod_join(&parent, &lead, join.id, Approve(None)),
        Err(Error::Storage(StorageError::PreconditionFailed(_)))
    ));
    assert_eq!(fs::read(path).unwrap(), [before, b"\n".to_vec()].concat());
    assert!(matches!(
        relay.show_pod(&parent, &applicant),
        Err(Error::PodAccessDenied)
    ));
    assert_eq!(
        relay
            .list_pod_joins(None, &applicant, None)
            .unwrap()
            .requests,
        std::slice::from_ref(&join)
    );
    assert!(matches!(
        relay
            .decide_pod_join(&parent, &lead, join.id, Approve(None))
            .unwrap()
            .state,
        PodJoinState::Approved { .. }
    ));
    assert!(relay.show_pod(&parent, &applicant).is_ok());
}

// Ticket 31 AC 1, integration
#[test]
fn owner_pending_projects_filter_counts_and_pages() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let (parent, child, sibling) = project(&relay);
    let lead = id("lead");
    let owner = id("delegate");
    delegate(&relay, &child, "delegate");
    relay
        .set_pod_worker(&sibling, &lead, &owner, Active)
        .unwrap();
    request(&relay, &parent, "parent-applicant");
    let sibling_request = request(&relay, &sibling, "sibling-applicant");
    let other = "project-extra".parse().unwrap();
    relay.create_pod(&other, &lead, None).unwrap();
    let other_request = request(&relay, &other, "other-applicant");

    let mut pending = Vec::new();
    for i in 0..101 {
        let join = request(&relay, &child, &format!("applicant-{i}"));
        if i == 50 {
            relay
                .decide_pod_join(&child, &lead, join.id, Deny(None))
                .unwrap();
        } else {
            pending.push(join);
        }
    }
    pending.push(request(&relay, &child, "last-applicant"));

    let scope = "project/*".parse().unwrap();
    let first = relay
        .list_owner_pending_joins(&owner, Some(&scope), None)
        .unwrap();
    assert_eq!(first.requests, pending[..100]);
    assert_eq!(
        serde_json::to_value(&first).unwrap()["project_counts"],
        json!({"project": 101})
    );
    let cursor = first.next.unwrap().to_string().parse().unwrap();
    let cursor = Some(&cursor);
    let next = relay
        .list_owner_pending_joins(&owner, Some(&scope), cursor)
        .unwrap();
    assert_eq!(next.requests, pending[100..]);
    assert!(next.next.is_none());
    assert!(matches!(
        relay.list_owner_pending_joins(&owner, None, cursor),
        Err(Error::PodJoinInvalidCursor)
    ));
    assert!(matches!(
        relay.list_owner_pending_joins(&lead, Some(&scope), cursor),
        Err(Error::PodJoinInvalidCursor)
    ));
    assert!(matches!(
        relay.list_pod_joins(None, &owner, cursor),
        Err(Error::PodJoinInvalidCursor)
    ));

    for (scope, counts) in [
        (None, json!({"project": 103, "project-extra": 1})),
        (Some(&scope), json!({"project": 103})),
    ] {
        let page = relay.list_owner_pending_joins(&lead, scope, None).unwrap();
        assert_eq!(
            serde_json::to_value(page).unwrap()["project_counts"],
            counts
        );
    }
    let first = relay.list_owner_pending_joins(&lead, None, None).unwrap();
    let next = relay
        .list_owner_pending_joins(&lead, None, first.next.as_ref())
        .unwrap();
    assert_eq!(&next.requests[..2], &pending[99..]);
    assert_eq!(&next.requests[2..], &[sibling_request, other_request]);
    assert!(next.next.is_none());
    relay.revoke_pod_owner(&child, &lead, &owner).unwrap();
    let revoked = relay
        .list_owner_pending_joins(&owner, Some(&scope), cursor)
        .unwrap();
    assert_eq!(
        serde_json::to_value(revoked).unwrap(),
        json!({
            "requests": [], "next": null, "project_counts": {}
        })
    );
}

// Ticket 31 AC 2, integration
#[test]
fn project_bulk_approve_limits_batch_to_one_page() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let lead = id("lead");
    let parent = "project".parse().unwrap();
    relay.create_pod(&parent, &lead, None).unwrap();
    let reviewed: Vec<_> = (0..101)
        .map(|i| PodJoinSelection {
            pod: parent.clone(),
            id: request(&relay, &parent, &format!("applicant-{i}")).id,
        })
        .collect();
    let pending = || relay.list_owner_pending_joins(&lead, None, None).unwrap();

    assert!(matches!(
        relay.approve_project_joins(&parent, &lead, &reviewed),
        Err(Error::InvalidProjectApprovalSelection)
    ));
    assert_eq!(pending().project_counts.unwrap()[&id("project")], 101);

    let approved = relay
        .approve_project_joins(&parent, &lead, &reviewed[..100])
        .unwrap();
    assert_eq!(approved.len(), 100);
    let remaining = pending().requests;
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, reviewed[100].id);
}

// Ticket 31 AC 3, integration
#[test]
fn project_bulk_approve_retries_only_reviewed_requests() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let (parent, child, sibling) = project(&relay);
    let lead = id("lead");
    let withdrawn = request(&relay, &child, "withdrawn");
    let reviewed = request(&relay, &parent, "reviewed");
    let page = relay.list_owner_pending_joins(&lead, None, None).unwrap();
    let selection: Vec<_> = page
        .requests
        .iter()
        .map(|item| format!("{}={}", item.pod, item.id).parse().unwrap())
        .collect();
    relay
        .withdraw_pod_join(&child, &withdrawn.requester, withdrawn.id)
        .unwrap();
    let late = request(&relay, &sibling, "late");

    let approve = || {
        serde_json::to_value(
            relay
                .approve_project_joins(&parent, &lead, &selection)
                .unwrap(),
        )
        .unwrap()
    };
    let first = approve();
    assert_eq!(first[0]["status"], "approved");
    assert_eq!(first[0]["request"]["state"]["role"], "worker");
    assert_eq!(first[0]["id"], json!(reviewed.id));
    assert_eq!(
        first[1],
        json!({"pod": child, "id": withdrawn.id, "status": "conflict"})
    );
    assert_eq!(approve(), first);
    assert_eq!(
        relay
            .list_owner_pending_joins(&lead, None, None)
            .unwrap()
            .requests,
        [late]
    );
}

// Ticket 31 AC 3, integration
#[test]
fn project_bulk_approve_reports_partial_commit_without_duplicate_audit() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let (parent, child, sibling) = project(&relay);
    let lead = id("lead");
    let first = request(&relay, &parent, "first");
    let second = request(&relay, &child, "second");
    let third = request(&relay, &sibling, "third");
    let damaged = "project/damaged".parse().unwrap();
    relay.create_pod(&damaged, &lead, None).unwrap();
    let damaged_request = request(&relay, &damaged, "damaged");
    fs::write(
        root.path().join("pods/project/subpods/damaged/pod.json"),
        b"{}",
    )
    .unwrap();
    let missing = Uuid::new_v4();
    let selection = [
        format!("{parent}={}", first.id).parse().unwrap(),
        format!("{child}={}", second.id).parse().unwrap(),
        format!("{child}={missing}").parse().unwrap(),
        format!("{sibling}={}", third.id).parse().unwrap(),
        format!("{damaged}={}", damaged_request.id).parse().unwrap(),
    ];
    let path = root.path().join("pods/project/subpods/child/pod.json");
    let attempts = std::sync::atomic::AtomicUsize::new(0);
    let raced = Relay::with_clock(LocalDirStorage::new(root.path()).unwrap(), move || {
        if attempts.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 1 {
            fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap()
                .write_all(b"\n")
                .unwrap();
        }
        UtcDateTime::now()
    });

    let initial = serde_json::to_value(
        raced
            .approve_project_joins(&parent, &lead, &selection)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(initial[0]["status"], "approved");
    assert_eq!(
        initial[1],
        json!({"pod": child, "id": second.id, "status": "conflict"})
    );
    assert_eq!(
        initial[2],
        json!({"pod": child, "id": missing, "status": "stale"})
    );
    assert_eq!(initial[3]["status"], "approved");
    assert_eq!(
        initial[4],
        json!({"pod": damaged, "id": damaged_request.id, "status": "failed"})
    );
    assert_eq!(
        relay
            .list_pod_joins(Some(&child), &lead, None)
            .unwrap()
            .requests,
        [second]
    );

    let retried = serde_json::to_value(
        relay
            .approve_project_joins(&parent, &lead, &selection)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(retried[0], initial[0]);
    assert_eq!(retried[1]["status"], "approved");
    assert_eq!(retried[2], initial[2]);
    assert_eq!(retried[3], initial[3]);
    assert_eq!(retried[4], initial[4]);
    for (pod, outcome) in [
        (&parent, &retried[0]),
        (&child, &retried[1]),
        (&sibling, &retried[3]),
    ] {
        let audit = relay.list_pod_joins(Some(pod), &lead, None).unwrap();
        assert_eq!(
            serde_json::to_value(audit.requests).unwrap(),
            json!([outcome["request"]])
        );
    }
}
