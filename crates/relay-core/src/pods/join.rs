use std::{
    collections::{HashMap, HashSet},
    fmt,
    str::FromStr,
};

use relay_schema::{Identifier, utc_timestamp};
use relay_storage::{LocalDirStorage, PutCondition};
use serde::{Deserialize, Serialize, Serializer};
use time::UtcDateTime;
use uuid::Uuid;

use super::{
    PodId, PodRecord, PodWorker, StoredPod, WorkerState, read_all_pods, require_pod, valid_pod_text,
};
use crate::{Error, Relay};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PodJoinRole {
    #[default]
    Worker,
    SubpodOwner,
}

impl FromStr for PodJoinRole {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "worker" => Ok(Self::Worker),
            "subpod_owner" => Ok(Self::SubpodOwner),
            _ => Err("role must be worker or subpod_owner"),
        }
    }
}

#[derive(Clone, Debug)]
pub enum PodJoinDecision {
    Approve(Option<PodJoinRole>),
    Deny(Option<PodJoinDenialReason>),
}

#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct PodJoinDenialReason(String);

#[derive(Debug, thiserror::Error)]
#[error(
    "denial reason must contain 1–256 UTF-8 bytes, include a non-whitespace character, and contain no control characters"
)]
pub struct InvalidPodJoinDenialReason;

impl PodJoinDenialReason {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for PodJoinDenialReason {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("PodJoinDenialReason")
    }
}

impl TryFrom<String> for PodJoinDenialReason {
    type Error = InvalidPodJoinDenialReason;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if !valid_pod_text(&value) {
            return Err(InvalidPodJoinDenialReason);
        }
        Ok(Self(value))
    }
}

impl FromStr for PodJoinDenialReason {
    type Err = InvalidPodJoinDenialReason;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::try_from(value.to_owned())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PodJoinRequest {
    pub pod: PodId,
    pub id: Uuid,
    pub requester: Identifier,
    #[serde(with = "utc_timestamp")]
    pub created_at: UtcDateTime,
    pub state: PodJoinState,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum PodJoinState {
    Pending {},
    Approved {
        actor: Identifier,
        #[serde(with = "utc_timestamp")]
        at: UtcDateTime,
        role: PodJoinRole,
    },
    Denied {
        actor: Identifier,
        #[serde(with = "utc_timestamp")]
        at: UtcDateTime,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<PodJoinDenialReason>,
    },
    Withdrawn {
        actor: Identifier,
        #[serde(with = "utc_timestamp")]
        at: UtcDateTime,
    },
}

/// A continuation for the same authenticated actor and list scope.
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "String")]
pub struct PodJoinCursor {
    actor: Identifier,
    scope: Option<PodId>,
    after: (String, usize),
}

impl fmt::Display for PodJoinCursor {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}:", self.actor)?;
        if let Some(scope) = &self.scope {
            write!(out, "{scope}")?;
        }
        write!(out, ":{}:{}", self.after.0, self.after.1)
    }
}

impl FromStr for PodJoinCursor {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let mut parts = value.splitn(4, ':');
        let (Some(actor), Some(scope), Some(pod), Some(index)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(Error::PodJoinInvalidCursor);
        };
        let invalid = |_| Error::PodJoinInvalidCursor;
        let scope = if scope.is_empty() {
            None
        } else {
            Some(scope.parse().map_err(invalid)?)
        };
        let pod: PodId = pod.parse().map_err(invalid)?;
        Ok(Self {
            actor: actor.parse().map_err(invalid)?,
            scope,
            after: (
                pod.to_string(),
                index.parse().map_err(|_| Error::PodJoinInvalidCursor)?,
            ),
        })
    }
}

impl TryFrom<String> for PodJoinCursor {
    type Error = Error;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl Serialize for PodJoinCursor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[derive(Debug, Serialize)]
pub struct PodJoinPage {
    pub requests: Vec<PodJoinRequest>,
    pub next: Option<PodJoinCursor>,
}

impl StoredPod {
    fn join_eligible(&self, agent: &Identifier) -> bool {
        agent != &self.owner
            && !self
                .workers
                .iter()
                .chain(&self.delegated_owners)
                .any(|member| &member.agent == agent)
    }

    pub(super) fn pending_join(&self, agent: &Identifier) -> Option<Uuid> {
        self.join_requests
            .iter()
            .find(|request| {
                &request.requester == agent && matches!(request.state, PodJoinState::Pending {})
            })
            .map(|request| request.id)
    }

    pub(super) fn valid_membership(&self) -> bool {
        let workers = self
            .workers
            .iter()
            .map(|member| (&member.agent, PodJoinRole::Worker));
        let delegates = self
            .delegated_owners
            .iter()
            .map(|member| (&member.agent, PodJoinRole::SubpodOwner));
        let mut roster = HashMap::new();
        for (agent, role) in workers.chain(delegates) {
            if agent == &self.owner || roster.insert(agent, role).is_some() {
                return false;
            }
        }
        let mut ids = HashSet::new();
        let mut pending = HashSet::new();
        let mut approved = HashSet::new();
        let mut delegates = 0;
        for request in &self.join_requests {
            let requester = &request.requester;
            if request.pod != self.id
                || requester == &self.owner
                || approved.contains(requester)
                || !ids.insert(request.id)
            {
                return false;
            }
            let was_owner = |actor: &Identifier| {
                actor != requester
                    && (actor == &self.owner
                        || roster.get(actor) == Some(&PodJoinRole::SubpodOwner))
            };
            let valid = match &request.state {
                PodJoinState::Pending {} => {
                    !roster.contains_key(requester) && pending.insert(requester)
                }
                PodJoinState::Withdrawn { actor, at } => {
                    actor == requester && *at >= request.created_at
                }
                PodJoinState::Denied { actor, at, .. } => {
                    was_owner(actor) && *at >= request.created_at
                }
                PodJoinState::Approved { actor, at, role } => {
                    if *role == PodJoinRole::SubpodOwner {
                        if actor != &self.owner {
                            return false;
                        }
                        delegates += 1;
                    }
                    was_owner(actor)
                        && *at >= request.created_at
                        && roster.get(requester) == Some(role)
                        && approved.insert(requester)
                }
            };
            if !valid {
                return false;
            }
        }
        delegates == self.delegated_owners.len()
    }
}

impl Relay<LocalDirStorage> {
    /// Submit a request for the server-authenticated actor. Keep the UUID on retries.
    pub fn submit_pod_join(
        &self,
        pod: &PodId,
        actor: &Identifier,
        id: Uuid,
    ) -> Result<PodJoinRequest, Error> {
        const MAX_REQUESTS_PER_AGENT: usize = 10;
        if id.is_nil() {
            return Err(Error::PodJoinInvalidId);
        }
        let locked = self.storage.lock_exclusive()?;
        let (mut record, etag) = require_pod(&locked, pod)?;
        if let Some(request) = record.join_requests.iter().find(|request| request.id == id) {
            return if &request.requester == actor {
                Ok(request.clone())
            } else {
                Err(Error::PodJoinConflict)
            };
        }
        if !record.join_eligible(actor) {
            return Err(Error::PodJoinIneligible);
        }
        if let Some(existing) = record.pending_join(actor) {
            return Err(Error::PodJoinPending(existing));
        }
        if record
            .join_requests
            .iter()
            .filter(|request| &request.requester == actor)
            .nth(MAX_REQUESTS_PER_AGENT - 1)
            .is_some()
        {
            return Err(Error::PodJoinConflict);
        }
        let request = PodJoinRequest {
            pod: pod.clone(),
            id,
            requester: actor.clone(),
            created_at: (self.now)(),
            state: PodJoinState::Pending {},
        };
        record.join_requests.push(request.clone());
        record.put(&locked, PutCondition::IfMatch(&etag))?;
        Ok(request)
    }

    /// Approve or deny a request as the server-authenticated current owner in scope.
    pub fn decide_pod_join(
        &self,
        pod: &PodId,
        actor: &Identifier,
        id: Uuid,
        decision: PodJoinDecision,
    ) -> Result<PodJoinRequest, Error> {
        if id.is_nil() {
            return Err(Error::PodJoinInvalidId);
        }
        let locked = self.storage.lock_exclusive()?;
        let (mut record, etag) = require_pod(&locked, pod)?;
        record.require_owner(actor)?;
        if matches!(
            decision,
            PodJoinDecision::Approve(Some(PodJoinRole::SubpodOwner))
        ) && (actor != &record.owner || record.parent.is_none())
        {
            return Err(Error::PodAccessDenied);
        }
        let request = record
            .join_requests
            .iter_mut()
            .find(|request| request.id == id)
            .ok_or(Error::PodJoinNotFound)?;
        match (&request.state, &decision) {
            (
                PodJoinState::Approved {
                    actor: previous,
                    role: granted,
                    ..
                },
                PodJoinDecision::Approve(role),
            ) if previous == actor && *granted == role.unwrap_or_default() => {
                return Ok(request.clone());
            }
            (
                PodJoinState::Denied {
                    actor: previous,
                    reason: original,
                    ..
                },
                PodJoinDecision::Deny(reason),
            ) if previous == actor && original == reason => {
                return Ok(request.clone());
            }
            (PodJoinState::Pending {}, _) => {}
            _ => return Err(Error::PodJoinConflict),
        }
        let at = (self.now)().max(request.created_at);
        request.state = match decision {
            PodJoinDecision::Approve(role) => {
                let role = role.unwrap_or_default();
                let member = PodWorker {
                    agent: request.requester.clone(),
                    state: WorkerState::Active,
                };
                match role {
                    PodJoinRole::Worker => record.workers.push(member),
                    PodJoinRole::SubpodOwner => record.delegated_owners.push(member),
                }
                PodJoinState::Approved {
                    actor: actor.clone(),
                    at,
                    role,
                }
            }
            PodJoinDecision::Deny(reason) => PodJoinState::Denied {
                actor: actor.clone(),
                at,
                reason,
            },
        };
        let outcome = request.clone();
        record.put(&locked, PutCondition::IfMatch(&etag))?;
        Ok(outcome)
    }

    /// Withdraw the authenticated actor's own pending request.
    pub fn withdraw_pod_join(
        &self,
        pod: &PodId,
        actor: &Identifier,
        id: Uuid,
    ) -> Result<PodJoinRequest, Error> {
        if id.is_nil() {
            return Err(Error::PodJoinInvalidId);
        }
        let locked = self.storage.lock_exclusive()?;
        let (mut record, etag) = require_pod(&locked, pod)?;
        let request = record
            .join_requests
            .iter_mut()
            .find(|request| request.id == id && &request.requester == actor)
            .ok_or(Error::PodAccessDenied)?;
        match &request.state {
            PodJoinState::Withdrawn { .. } => return Ok(request.clone()),
            PodJoinState::Pending {} => {}
            _ => return Err(Error::PodJoinConflict),
        }
        request.state = PodJoinState::Withdrawn {
            actor: actor.clone(),
            at: (self.now)().max(request.created_at),
        };
        let outcome = request.clone();
        record.put(&locked, PutCondition::IfMatch(&etag))?;
        Ok(outcome)
    }

    /// Permanently revoke a delegate in a child as its authenticated parent owner.
    pub fn revoke_pod_owner(
        &self,
        pod: &PodId,
        actor: &Identifier,
        agent: &Identifier,
    ) -> Result<PodRecord, Error> {
        let locked = self.storage.lock_exclusive()?;
        let (mut record, etag) = require_pod(&locked, pod)?;
        if actor != &record.owner {
            return Err(Error::PodAccessDenied);
        }
        if agent == &record.owner {
            return Err(Error::PodOwnerFixed);
        }
        let delegate = record
            .delegated_owners
            .iter_mut()
            .find(|owner| &owner.agent == agent)
            .ok_or(Error::PodDelegateNotFound)?;
        if delegate.state == WorkerState::Active {
            delegate.state = WorkerState::Revoked;
            record.put(&locked, PutCondition::IfMatch(&etag))?;
        }
        Ok(record.into_roster())
    }

    /// List the authenticated actor's own requests, or an owned pod's full audit.
    pub fn list_pod_joins(
        &self,
        scope: Option<&PodId>,
        actor: &Identifier,
        cursor: Option<&PodJoinCursor>,
    ) -> Result<PodJoinPage, Error> {
        const PAGE_SIZE: usize = 100;
        if cursor.is_some_and(|cursor| &cursor.actor != actor || cursor.scope.as_ref() != scope) {
            return Err(Error::PodJoinInvalidCursor);
        }
        let locked = self.storage.lock_exclusive()?;
        let pods = if let Some(pod) = scope {
            let (record, _) = require_pod(&locked, pod)?;
            record.require_owner(actor)?;
            vec![record]
        } else {
            let mut pods = read_all_pods(&locked, |mut record| {
                record
                    .join_requests
                    .retain(|request| &request.requester == actor);
                (!record.join_requests.is_empty()).then_some(record)
            })?;
            pods.sort_by_cached_key(|pod| pod.id.to_string());
            pods
        };
        let mut page = PodJoinPage {
            requests: Vec::new(),
            next: None,
        };
        let mut last = None;
        for record in pods {
            let pod = record.id.to_string();
            for (index, request) in record.join_requests.into_iter().enumerate() {
                if cursor.is_some_and(|cursor| (&pod, index) <= (&cursor.after.0, cursor.after.1)) {
                    continue;
                }
                if page.requests.len() == PAGE_SIZE {
                    page.next = last.map(|after| PodJoinCursor {
                        actor: actor.clone(),
                        scope: scope.cloned(),
                        after,
                    });
                    return Ok(page);
                }
                page.requests.push(request);
                last = Some((pod.clone(), index));
            }
        }
        Ok(page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ticket 25 AC 5, unit
    #[test]
    fn pod_join_denial_reason_validates_text() {
        for allowed in ["é".repeat(128), " Try again later ".into()] {
            let reason: PodJoinDenialReason = allowed.parse().unwrap();
            assert_eq!(reason.as_str(), allowed);
            assert_eq!(
                serde_json::from_value::<PodJoinDenialReason>(serde_json::json!(allowed)).unwrap(),
                reason
            );
        }
        for invalid in [
            String::new(),
            " \u{2003} ".into(),
            "é".repeat(129),
            "a\n".into(),
            "a\u{0085}b".into(),
        ] {
            assert!(invalid.parse::<PodJoinDenialReason>().is_err());
            assert!(
                serde_json::from_value::<PodJoinDenialReason>(serde_json::json!(invalid)).is_err()
            );
        }
    }
}
