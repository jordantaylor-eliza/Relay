use std::{
    collections::HashSet,
    net::{IpAddr, Ipv6Addr},
};

use data_encoding::HEXLOWER;
use relay_schema::Identifier;
use relay_storage::{GetResult, LocalDirStorage, LockedLocalDir, PutCondition, Storage};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha512};
use time::{SignedDuration, UtcDateTime};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{PodId, PodJoinRequest, StoredPod, require_pod};
use crate::{CREATE, Error, Relay};

const PREFIX: &str = "relay-invite-";
const MAX_INVITES: usize = 10;
const MAX_POD_ATTEMPTS: usize = 60;
const MAX_SOURCE_ATTEMPTS: usize = 10;
const WINDOW_NS: i128 = 60_000_000_000;

#[derive(Serialize)]
pub struct IssuedPodInvite {
    pub id: Uuid,
    pub pod: PodId,
    pub agent: Identifier,
    #[serde(with = "relay_schema::utc_timestamp")]
    pub expires_at: UtcDateTime,
    pub secret: Zeroizing<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StoredInvite {
    id: Uuid,
    issuer: Identifier,
    pod: PodId,
    agent: Identifier,
    #[serde(with = "relay_schema::utc_timestamp")]
    expires_at: UtcDateTime,
    request: Option<Uuid>,
}

fn is_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn valid_pod_invite_secret(secret: &str) -> bool {
    secret
        .strip_prefix(PREFIX)
        .is_some_and(|value| is_hex(value, 64))
}

fn digest(secret: &str) -> String {
    HEXLOWER.encode(&Sha512::digest(secret.as_bytes()))
}

impl StoredPod {
    pub(super) fn valid_invites(&self) -> bool {
        let mut ids = HashSet::new();
        self.invites.len() <= MAX_INVITES
            && self.invites.iter().all(|(digest, invite)| {
                is_hex(digest, 128)
                    && !invite.id.is_nil()
                    && ids.insert(invite.id)
                    && invite.pod == self.id
                    && (invite.issuer == self.owner
                        || self
                            .delegated_owners
                            .iter()
                            .any(|owner| owner.agent == invite.issuer))
                    && invite.request.is_none_or(|id| {
                        self.join_requests
                            .iter()
                            .any(|request| request.id == id && request.requester == invite.agent)
                    })
            })
    }

    fn prune_invites(&mut self, now: UtcDateTime) {
        self.invites.retain(|_, invite| invite.expires_at > now);
    }
}

impl Relay<LocalDirStorage> {
    /// Issue one secret for an eligible agent as a current owner in this pod.
    pub fn issue_pod_invite(
        &self,
        pod: &PodId,
        issuer: &Identifier,
        agent: &Identifier,
    ) -> Result<IssuedPodInvite, Error> {
        let locked = self.storage.lock_exclusive()?;
        let (mut record, etag) = require_pod(&locked, pod)?;
        record.require_owner(issuer)?;
        record.require_new_join(agent)?;
        let now = (self.now)();
        record.prune_invites(now);
        if record.invites.len() >= MAX_INVITES {
            return Err(Error::PodInviteCapacity);
        }
        let mut bytes = Zeroizing::new([0; 32]);
        getrandom::fill(bytes.as_mut()).map_err(|_| Error::PodInviteRandom)?;
        let mut secret = Zeroizing::new(String::with_capacity(PREFIX.len() + 64));
        secret.push_str(PREFIX);
        let mut encoded = Zeroizing::new([0; 64]);
        HEXLOWER.encode_mut(bytes.as_ref(), encoded.as_mut());
        secret.push_str(std::str::from_utf8(encoded.as_ref()).map_err(|_| Error::PodInviteRandom)?);
        let id = Uuid::new_v4();
        let expires_at = now
            .checked_add(SignedDuration::hours(24))
            .ok_or(Error::PodInviteRandom)?;
        let hash = digest(&secret);
        if record.invites.contains_key(&hash)
            || record.invites.values().any(|invite| invite.id == id)
        {
            return Err(Error::PodInviteRandom);
        }
        record.invites.insert(
            hash,
            StoredInvite {
                id,
                issuer: issuer.clone(),
                pod: pod.clone(),
                agent: agent.clone(),
                expires_at,
                request: None,
            },
        );
        record.put(&locked, PutCondition::IfMatch(&etag))?;
        Ok(IssuedPodInvite {
            id,
            pod: pod.clone(),
            agent: agent.clone(),
            expires_at,
            secret,
        })
    }

    /// Remove an outstanding invite by its public ID.
    pub fn revoke_pod_invite(
        &self,
        pod: &PodId,
        actor: &Identifier,
        id: Uuid,
    ) -> Result<(), Error> {
        let locked = self.storage.lock_exclusive()?;
        let (mut record, etag) = require_pod(&locked, pod)?;
        record.require_owner(actor)?;
        record.prune_invites((self.now)());
        let before = record.invites.len();
        record
            .invites
            .retain(|_, invite| invite.id != id || invite.request.is_some());
        if record.invites.len() == before {
            return Err(Error::PodInviteInvalid);
        }
        record.put(&locked, PutCondition::IfMatch(&etag))
    }

    /// Authenticate only this redemption and commit its pending join with the invite.
    pub fn redeem_pod_invite(
        &self,
        pod: &PodId,
        source: IpAddr,
        secret: &str,
        id: Uuid,
    ) -> Result<PodJoinRequest, Error> {
        let locked = self.storage.lock_exclusive()?;
        if !locked.exists(&pod.record_key())? {
            return Err(Error::PodInviteInvalid);
        }
        admit_attempt(&locked, pod, source, (self.now)().unix_timestamp_nanos())?;
        if id.is_nil() || !valid_pod_invite_secret(secret) {
            return Err(Error::PodInviteInvalid);
        }
        let (mut record, etag) = require_pod(&locked, pod)?;
        let now = (self.now)();
        record.prune_invites(now);
        let hash = digest(secret);
        let invite = record.invites.get(&hash).ok_or(Error::PodInviteInvalid)?;
        if let Some(request_id) = invite.request {
            return record
                .join_requests
                .iter()
                .find(|request| request.id == id && request.id == request_id)
                .cloned()
                .ok_or(Error::PodInviteInvalid);
        }
        record
            .require_owner(&invite.issuer)
            .map_err(|_| Error::PodInviteInvalid)?;
        record
            .require_new_join(&invite.agent)
            .map_err(|_| Error::PodInviteInvalid)?;
        if record.join_requests.iter().any(|request| request.id == id) {
            return Err(Error::PodInviteInvalid);
        }
        let request = record.new_join(&invite.agent.clone(), id, now);
        record
            .invites
            .get_mut(&hash)
            .expect("invite under pod lock")
            .request = Some(id);
        record.put(&locked, PutCondition::IfMatch(&etag))?;
        Ok(request)
    }
}

#[derive(Default, Serialize, Deserialize)]
struct InviteLimiter(Vec<(i128, IpAddr)>);

impl InviteLimiter {
    fn admit(&mut self, source: IpAddr, now: i128) -> bool {
        let source_key = |source: IpAddr| match source.to_canonical() {
            IpAddr::V6(ip) => IpAddr::V6(Ipv6Addr::from_bits(ip.to_bits() & (u128::MAX << 64))),
            ipv4 => ipv4,
        };
        let source = source_key(source);
        self.0.retain(|(at, _)| *at > now - WINDOW_NS);
        let from_source = self.0.iter().filter(|(_, ip)| source_key(*ip) == source);
        if self.0.len() >= MAX_POD_ATTEMPTS || from_source.count() >= MAX_SOURCE_ATTEMPTS {
            return false;
        }
        self.0.push((now, source));
        true
    }
}

fn admit_attempt(
    storage: &LockedLocalDir<'_>,
    pod: &PodId,
    source: IpAddr,
    now: i128,
) -> Result<(), Error> {
    // One small record per existing pod keeps saturation local and survives listener restarts.
    let key = format!("{}/invite-attempts.json", pod.prefix());
    let invalid = || Error::InconsistentRecord(key.clone());
    let (mut limiter, etag) = match storage.get(&key, None)? {
        GetResult::Missing => (InviteLimiter::default(), None),
        GetResult::Found(object) if object.body.len() <= 8192 => {
            let limiter: InviteLimiter =
                serde_json::from_slice(&object.body).map_err(|_| invalid())?;
            if limiter.0.len() > MAX_POD_ATTEMPTS {
                return Err(invalid());
            }
            (limiter, Some(object.etag))
        }
        _ => return Err(invalid()),
    };
    if !limiter.admit(source, now) {
        return Err(Error::PodInviteInvalid);
    }
    let bytes = serde_json::to_vec(&limiter).map_err(|_| invalid())?;
    storage.put(
        &key,
        &bytes,
        etag.as_deref().map_or(CREATE, PutCondition::IfMatch),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_limiter_bounds_state_and_attempts() {
        let mut pod = InviteLimiter::default();
        let mut other = InviteLimiter::default();
        let source = |last| IpAddr::from([192, 0, 2, last]);
        for last in 1..=6 {
            for _ in 0..10 {
                assert!(pod.admit(source(last), 0));
            }
            assert!(!pod.admit(source(last), WINDOW_NS - 1));
        }
        assert_eq!(pod.0.len(), 60);
        assert!(!pod.admit(source(7), WINDOW_NS - 1));
        assert!(other.admit(source(1), WINDOW_NS - 1));
        assert!(pod.admit(source(1), WINDOW_NS));
        assert_eq!(pod.0.len(), 1);
    }
}
