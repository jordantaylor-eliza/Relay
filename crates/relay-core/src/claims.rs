use std::num::NonZeroU64;

use relay_schema::{ClaimResult, Identifier, InboxEntry, Lease};
use relay_storage::{PutCondition, Storage};
use time::{SignedDuration, UtcDateTime};
use uuid::Uuid;

use crate::{Error, Relay, inbox_key, validate_inbox_entry};

pub const DEFAULT_LEASE_TTL_MINUTES: u32 = 15;
pub const MAX_LEASE_TTL_MINUTES: u32 = 1440;

enum Update<T> {
    Unchanged(T),
    Replace(T),
}

impl<S: Storage> Relay<S> {
    /// Claim an inbox entry or return the caller's existing live lease.
    pub fn claim(
        &self,
        recipient: &Identifier,
        id: Uuid,
        holder: &Identifier,
        ttl_minutes: Option<u32>,
    ) -> Result<Lease, Error> {
        self.check_claim_actor(recipient, holder)?;
        let ttl = lease_ttl(ttl_minutes)?;
        self.update_claim(recipient, id, |entry, now| {
            if let Some(lease) = &entry.lease
                && let Some(current) = live_holder(lease, now)
            {
                if current == holder {
                    return Ok(Update::Unchanged(lease.clone()));
                }
                return Err(Error::AlreadyClaimed(current.clone()));
            }
            let epoch = match &entry.lease {
                Some(previous) => previous
                    .epoch
                    .checked_add(1)
                    .ok_or(Error::LeaseEpochExhausted(id))?,
                None => NonZeroU64::MIN,
            };
            let lease = Lease {
                holder: Some(holder.clone()),
                expires_at: deadline(now, ttl)?,
                epoch,
            };
            entry.lease = Some(lease.clone());
            Ok(Update::Replace(lease))
        })
    }

    /// Extend a live lease to now plus the TTL. The new deadline must be later.
    pub fn renew(
        &self,
        recipient: &Identifier,
        id: Uuid,
        holder: &Identifier,
        epoch: NonZeroU64,
        ttl_minutes: Option<u32>,
    ) -> Result<Lease, Error> {
        self.check_claim_actor(recipient, holder)?;
        let ttl = lease_ttl(ttl_minutes)?;
        self.update_claim(recipient, id, |entry, now| {
            let lease = require_live_lease(entry, holder, epoch, now)?;
            let expires_at = deadline(now, ttl)?;
            if expires_at <= lease.expires_at {
                return Err(Error::RenewalDoesNotExtend);
            }
            lease.expires_at = expires_at;
            Ok(Update::Replace(lease.clone()))
        })
    }

    /// Release a live lease while preserving the entry and its fencing epoch.
    pub fn complete(
        &self,
        recipient: &Identifier,
        id: Uuid,
        holder: &Identifier,
        epoch: NonZeroU64,
    ) -> Result<Lease, Error> {
        self.check_claim_actor(recipient, holder)?;
        self.update_claim(recipient, id, |entry, now| {
            let lease = require_live_lease(entry, holder, epoch, now)?;
            lease.holder = None;
            Ok(Update::Replace(lease.clone()))
        })
    }

    /// Replace this recipient's claim result under the current holder and epoch.
    pub fn claim_write(
        &self,
        recipient: &Identifier,
        id: Uuid,
        holder: &Identifier,
        epoch: NonZeroU64,
        body: &str,
    ) -> Result<ClaimResult, Error> {
        self.check_claim_actor(recipient, holder)?;
        self.update_claim(recipient, id, |entry, now| {
            require_live_lease(entry, holder, epoch, now)?;
            let result = ClaimResult {
                holder: holder.clone(),
                epoch,
                body: body.into(),
            };
            entry.claim_result = Some(result.clone());
            Ok(Update::Replace(result))
        })
    }

    fn check_claim_actor(&self, recipient: &Identifier, holder: &Identifier) -> Result<(), Error> {
        self.check_pod_actor(recipient)?;
        self.check_pod_actor(holder)
    }

    fn update_claim<T>(
        &self,
        recipient: &Identifier,
        id: Uuid,
        update: impl Fn(&mut InboxEntry, UtcDateTime) -> Result<Update<T>, Error>,
    ) -> Result<T, Error> {
        let key = inbox_key(recipient, id);
        loop {
            let (mut entry, etag) = self.read(&key)?.ok_or(Error::InboxEntryNotFound(id))?;
            validate_inbox_entry(&entry, recipient, &key)?;
            self.check_pod_inbox(&entry, &key)?;
            let now = (self.now)();
            if entry.lease.as_ref().is_some_and(|lease| {
                lease.expires_at - now > SignedDuration::minutes(i64::from(MAX_LEASE_TTL_MINUTES))
            }) {
                return Err(Error::LeaseClockSkew);
            }
            match update(&mut entry, now)? {
                Update::Unchanged(value) => return Ok(value),
                Update::Replace(value) => {
                    if self.write(&key, &entry, PutCondition::IfMatch(&etag))? {
                        return Ok(value);
                    }
                }
            }
        }
    }
}

fn live_holder(lease: &Lease, now: UtcDateTime) -> Option<&Identifier> {
    lease.holder.as_ref().filter(|_| now < lease.expires_at)
}

fn require_live_lease<'a>(
    entry: &'a mut InboxEntry,
    holder: &Identifier,
    epoch: NonZeroU64,
    now: UtcDateTime,
) -> Result<&'a mut Lease, Error> {
    entry
        .lease
        .as_mut()
        .filter(|lease| lease.epoch == epoch && live_holder(lease, now) == Some(holder))
        .ok_or(Error::LeaseFenceMismatch)
}

fn lease_ttl(minutes: Option<u32>) -> Result<SignedDuration, Error> {
    let minutes = minutes.unwrap_or(DEFAULT_LEASE_TTL_MINUTES);
    if !(1..=MAX_LEASE_TTL_MINUTES).contains(&minutes) {
        return Err(Error::InvalidLeaseTtl);
    }
    Ok(SignedDuration::minutes(i64::from(minutes)))
}

fn deadline(now: UtcDateTime, ttl: SignedDuration) -> Result<UtcDateTime, Error> {
    now.checked_add(ttl).ok_or(Error::LeaseExpiryOutOfRange)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lease_ttl_accepts_only_the_documented_range() {
        assert_eq!(lease_ttl(None).unwrap(), SignedDuration::minutes(15));
        assert_eq!(lease_ttl(Some(1)).unwrap(), SignedDuration::MINUTE);
        assert_eq!(lease_ttl(Some(1440)).unwrap(), SignedDuration::DAY);
        for value in [0, 1441, u32::MAX] {
            assert!(matches!(
                lease_ttl(Some(value)),
                Err(Error::InvalidLeaseTtl)
            ));
        }
    }

    #[test]
    fn deadline_rejects_timestamp_overflow() {
        assert!(matches!(
            deadline(UtcDateTime::MAX, SignedDuration::MINUTE),
            Err(Error::LeaseExpiryOutOfRange)
        ));
    }
}
