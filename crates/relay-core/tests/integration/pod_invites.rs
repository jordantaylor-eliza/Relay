use std::{
    fs,
    io::Write,
    net::{IpAddr, Ipv4Addr},
    sync::{
        Arc, Barrier, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use data_encoding::HEXLOWER;
use relay_core::{Error, PodId, PodJoinDecision, PodJoinRole, PodJoinState, Relay};
use relay_storage::{LocalDirStorage, StorageError};
use serde_json::Value;
use sha2::{Digest, Sha512};
use time::{SignedDuration, UtcDateTime};
use uuid::Uuid;

use super::{id, open};

const PEER: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

fn pod(relay: &Relay<LocalDirStorage>, name: &str) -> PodId {
    let pod = name.parse().unwrap();
    relay.create_pod(&pod, &id("owner"), None).unwrap();
    pod
}

#[test]
fn pod_invite_ipv6_prefix_budget_counts_persisted_attempts() {
    let root = tempfile::tempdir().unwrap();
    let now = UtcDateTime::now();
    let relay = Relay::with_clock(LocalDirStorage::new(root.path()).unwrap(), move || now);
    let pod = pod(&relay, "project");
    let invite = relay
        .issue_pod_invite(&pod, &id("owner"), &id("worker"))
        .unwrap();
    let request = Uuid::new_v4();
    let first = "2001:db8:0:1::a";
    let second = "2001:db8:0:1:ffff::b".parse().unwrap();
    let other = "2001:db8:0:2::a".parse().unwrap();
    fs::write(
        root.path().join("pods/project/invite-attempts.json"),
        serde_json::to_vec(&[(now.unix_timestamp_nanos(), first); 9]).unwrap(),
    )
    .unwrap();

    let redeem = |source| relay.redeem_pod_invite(&pod, source, &invite.secret, request);
    let join = redeem(first.parse().unwrap()).unwrap();
    assert!(matches!(redeem(second), Err(Error::PodInviteInvalid)));
    assert_eq!(redeem(other).unwrap(), join);
}

#[test]
fn pod_invites_require_current_owner_and_store_only_digest() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let parent = pod(&relay, "project");
    let child = pod(&relay, "project/child");
    let target = id("target");
    let delegate = id("delegate");
    let delegate_join = relay
        .submit_pod_join(&child, &delegate, Uuid::new_v4())
        .unwrap();
    relay
        .decide_pod_join(
            &child,
            &id("owner"),
            delegate_join.id,
            PodJoinDecision::Approve(Some(PodJoinRole::SubpodOwner)),
        )
        .unwrap();
    assert!(matches!(
        relay.issue_pod_invite(&parent, &delegate, &target),
        Err(Error::PodAccessDenied)
    ));
    let invite = relay.issue_pod_invite(&child, &delegate, &target).unwrap();
    let second = relay
        .issue_pod_invite(&child, &id("owner"), &target)
        .unwrap();
    assert!(invite.secret.as_str() != second.secret.as_str());
    let secret_bytes = HEXLOWER
        .decode(
            invite
                .secret
                .strip_prefix("relay-invite-")
                .unwrap()
                .as_bytes(),
        )
        .unwrap();
    assert_eq!(secret_bytes.len(), 32);
    let bytes = fs::read(root.path().join("pods/project/subpods/child/pod.json")).unwrap();
    assert!(
        !bytes
            .windows(invite.secret.len())
            .any(|part| part == invite.secret.as_bytes())
    );
    let data: Value = serde_json::from_slice(&bytes).unwrap();
    let digest = HEXLOWER.encode(&Sha512::digest(invite.secret.as_bytes()));
    let record = &data["invites"][digest];
    assert_eq!(record["issuer"], "delegate");
    assert_eq!(record["pod"], "project/child");
    assert_eq!(record["agent"], "target");
    assert_eq!(record["id"], invite.id.to_string());
    assert!(record["request"].is_null());
    relay
        .revoke_pod_owner(&child, &id("owner"), &delegate)
        .unwrap();
    assert!(matches!(
        relay.revoke_pod_invite(&child, &delegate, second.id),
        Err(Error::PodAccessDenied)
    ));
    assert!(matches!(
        relay.issue_pod_invite(&child, &delegate, &target),
        Err(Error::PodAccessDenied)
    ));
    assert!(matches!(
        relay.redeem_pod_invite(&child, PEER, &invite.secret, Uuid::new_v4()),
        Err(Error::PodInviteInvalid)
    ));
    relay
        .revoke_pod_invite(&child, &id("owner"), invite.id)
        .unwrap();
}

#[test]
fn pod_invites_expire_and_revoke_before_redemption() {
    let root = tempfile::tempdir().unwrap();
    let now = Arc::new(Mutex::new(UtcDateTime::now()));
    let clock = Arc::clone(&now);
    let relay = Relay::with_clock(LocalDirStorage::new(root.path()).unwrap(), move || {
        *clock.lock().unwrap()
    });
    let pod = pod(&relay, "project");
    let owner = id("owner");
    let agent = id("agent");
    let stale = relay.issue_pod_invite(&pod, &owner, &agent).unwrap();
    let revoked = relay.issue_pod_invite(&pod, &owner, &agent).unwrap();
    assert_eq!(
        stale.expires_at - *now.lock().unwrap(),
        SignedDuration::hours(24)
    );
    relay.revoke_pod_invite(&pod, &owner, revoked.id).unwrap();
    assert!(matches!(
        relay.redeem_pod_invite(&pod, PEER, &revoked.secret, Uuid::new_v4()),
        Err(Error::PodInviteInvalid)
    ));
    *now.lock().unwrap() = stale.expires_at;
    assert!(matches!(
        relay.redeem_pod_invite(&pod, PEER, &stale.secret, Uuid::new_v4()),
        Err(Error::PodInviteInvalid)
    ));
    assert!(
        relay
            .list_pod_joins(None, &agent, None)
            .unwrap()
            .requests
            .is_empty()
    );
}

#[test]
fn pod_invites_refuse_revoked_and_capped_agents() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let pod = pod(&relay, "project");
    let owner = id("owner");
    let revoked = id("revoked");
    let capped = id("capped");
    let revoked_invite = relay.issue_pod_invite(&pod, &owner, &revoked).unwrap();
    let capped_invite = relay.issue_pod_invite(&pod, &owner, &capped).unwrap();
    for state in [
        relay_core::WorkerState::Active,
        relay_core::WorkerState::Revoked,
    ] {
        relay.set_pod_worker(&pod, &owner, &revoked, state).unwrap();
    }
    for _ in 0..10 {
        let request = relay
            .submit_pod_join(&pod, &capped, Uuid::new_v4())
            .unwrap();
        relay.withdraw_pod_join(&pod, &capped, request.id).unwrap();
    }
    assert!(matches!(
        relay.issue_pod_invite(&pod, &owner, &revoked),
        Err(Error::PodJoinIneligible)
    ));
    assert!(matches!(
        relay.issue_pod_invite(&pod, &owner, &capped),
        Err(Error::PodJoinConflict)
    ));
    for invite in [revoked_invite, capped_invite] {
        assert!(matches!(
            relay.redeem_pod_invite(&pod, PEER, &invite.secret, Uuid::new_v4()),
            Err(Error::PodInviteInvalid)
        ));
    }
}

#[test]
fn pod_invite_consumption_and_request_commit_together() {
    let root = tempfile::tempdir().unwrap();
    let relay = open(root.path());
    let pod = pod(&relay, "project");
    let worker = id("worker");
    let invite = relay.issue_pod_invite(&pod, &id("owner"), &worker).unwrap();
    let path = root.path().join("pods/project/pod.json");
    let before = fs::read(&path).unwrap();
    let fault_path = path.clone();
    let calls = AtomicUsize::new(0);
    let raced = Relay::with_clock(LocalDirStorage::new(root.path()).unwrap(), move || {
        if calls.fetch_add(1, Ordering::Relaxed) == 1 {
            fs::OpenOptions::new()
                .append(true)
                .open(&fault_path)
                .unwrap()
                .write_all(b"\n")
                .unwrap();
        }
        UtcDateTime::now()
    });
    let request_id = Uuid::new_v4();
    assert!(matches!(
        raced.redeem_pod_invite(&pod, PEER, &invite.secret, request_id),
        Err(Error::Storage(StorageError::PreconditionFailed(_)))
    ));
    assert_eq!(fs::read(path).unwrap(), [before, b"\n".to_vec()].concat());
    assert!(
        relay
            .list_pod_joins(None, &worker, None)
            .unwrap()
            .requests
            .is_empty()
    );
    assert!(matches!(
        relay.redeem_pod_invite(&pod, PEER, &invite.secret, Uuid::nil()),
        Err(Error::PodInviteInvalid)
    ));
    let barrier = Barrier::new(2);
    thread::scope(|scope| {
        let redeem = |id| {
            barrier.wait();
            relay.redeem_pod_invite(&pod, PEER, &invite.secret, id)
        };
        let a = scope.spawn(move || redeem(request_id));
        let b = scope.spawn(move || redeem(Uuid::new_v4()));
        let results = [a.join().unwrap(), b.join().unwrap()];
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        let join = results.into_iter().find_map(Result::ok).unwrap();
        assert_eq!(join.state, PodJoinState::Pending {});
        assert_eq!(
            relay
                .redeem_pod_invite(&pod, PEER, &invite.secret, join.id)
                .unwrap(),
            join
        );
        assert_eq!(
            relay.list_pod_joins(None, &worker, None).unwrap().requests,
            [join]
        );
        assert!(matches!(
            relay.show_pod(&pod, &worker),
            Err(Error::PodAccessDenied)
        ));
    });
}

#[test]
fn pod_invites_cap_and_prune_retained_records() {
    let root = tempfile::tempdir().unwrap();
    let now = Arc::new(Mutex::new(UtcDateTime::now()));
    let clock = Arc::clone(&now);
    let relay = Relay::with_clock(LocalDirStorage::new(root.path()).unwrap(), move || {
        *clock.lock().unwrap()
    });
    let pod_id = pod(&relay, "project");
    let other = pod(&relay, "other");
    let lead = id("owner");
    let worker = id("worker");
    let consumed = relay.issue_pod_invite(&pod_id, &lead, &worker).unwrap();
    let request = relay
        .redeem_pod_invite(&pod_id, PEER, &consumed.secret, Uuid::new_v4())
        .unwrap();
    for _ in 0..9 {
        relay.issue_pod_invite(&pod_id, &lead, &id("next")).unwrap();
    }
    assert!(matches!(
        relay.issue_pod_invite(&pod_id, &lead, &id("next")),
        Err(Error::PodInviteCapacity)
    ));
    assert!(relay.issue_pod_invite(&other, &lead, &id("next")).is_ok());
    assert_eq!(
        relay
            .redeem_pod_invite(&pod_id, PEER, &consumed.secret, request.id)
            .unwrap(),
        request
    );
    *now.lock().unwrap() = consumed.expires_at;
    relay.issue_pod_invite(&pod_id, &lead, &id("next")).unwrap();
    let record: Value =
        serde_json::from_slice(&fs::read(root.path().join("pods/project/pod.json")).unwrap())
            .unwrap();
    assert_eq!(record["invites"].as_object().unwrap().len(), 1);
    assert!(matches!(
        relay.redeem_pod_invite(&pod_id, PEER, &consumed.secret, request.id),
        Err(Error::PodInviteInvalid)
    ));
    assert_eq!(
        relay.list_pod_joins(None, &worker, None).unwrap().requests,
        [request]
    );
}
