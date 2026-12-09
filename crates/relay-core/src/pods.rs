mod invite;
mod join;

pub use invite::{IssuedPodInvite, valid_pod_invite_secret};

pub use join::{
    InvalidPodJoinDenialReason, PodJoinCursor, PodJoinDecision, PodJoinDenialReason,
    PodJoinOutcome, PodJoinPage, PodJoinRequest, PodJoinRole, PodJoinSelection, PodJoinState,
    ProjectJoinResult,
};

use std::{collections::BTreeMap, fmt, str::FromStr, sync::Arc};

use relay_schema::{Identifier, InboxEntry, ThreadMeta, ValidationError};
use relay_storage::{
    GetResult, LocalDirStorage, LockedLocalDir, PutCondition, Storage, StorageError,
};
use serde::{Deserialize, Serialize, Serializer};

use crate::{CREATE, Error, Relay, log_directory, sequence_name};

/// A top-level pod name or a two-component parent/child name.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Deserialize)]
#[serde(try_from = "String")]
pub struct PodId {
    parent: Option<Identifier>,
    name: Identifier,
}

impl FromStr for PodId {
    type Err = ValidationError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.split_once('/') {
            Some((parent, name)) => Ok(Self {
                parent: Some(parent.parse()?),
                name: name.parse()?,
            }),
            None => Ok(Self {
                parent: None,
                name: value.parse()?,
            }),
        }
    }
}

impl TryFrom<String> for PodId {
    type Error = ValidationError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl fmt::Display for PodId {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(parent) = &self.parent {
            write!(out, "{parent}/")?;
        }
        self.name.fmt(out)
    }
}

impl Serialize for PodId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl PodId {
    fn project_name(&self) -> &Identifier {
        self.parent.as_ref().unwrap_or(&self.name)
    }

    fn prefix(&self) -> String {
        match &self.parent {
            Some(parent) => format!("pods/{parent}/subpods/{}", self.name),
            None => format!("pods/{}", self.name),
        }
    }

    fn record_key(&self) -> String {
        format!("{}/pod.json", self.prefix())
    }

    fn parent_id(&self) -> Option<Self> {
        self.parent.as_ref().map(|name| Self {
            parent: None,
            name: name.clone(),
        })
    }
}

/// The parent of a read-only `PARENT/*` scope.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
#[serde(try_from = "String")]
pub struct ProjectScope(Identifier);

impl FromStr for ProjectScope {
    type Err = ValidationError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let parent = value
            .strip_suffix("/*")
            .ok_or(ValidationError::InvalidIdentifier)?;
        Ok(Self(parent.parse()?))
    }
}

impl TryFrom<String> for ProjectScope {
    type Error = ValidationError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

#[derive(Eq, PartialEq, Serialize)]
pub struct PodInbox {
    pub pod: PodId,
    pub entries: Vec<InboxEntry>,
}

/// Optional descriptive text with no effect on pod behavior.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct PodPurpose(String);

impl PodPurpose {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, thiserror::Error)]
#[error(
    "purpose must contain 1–256 UTF-8 bytes, include a non-whitespace character, and contain no control characters"
)]
pub struct InvalidPodPurpose;

impl TryFrom<String> for PodPurpose {
    type Error = InvalidPodPurpose;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if !valid_pod_text(&value) {
            return Err(InvalidPodPurpose);
        }
        Ok(Self(value))
    }
}

impl FromStr for PodPurpose {
    type Err = InvalidPodPurpose;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::try_from(value.to_owned())
    }
}

fn valid_pod_text(value: &str) -> bool {
    value.len() <= 256 && !value.trim().is_empty() && !value.chars().any(char::is_control)
}

/// The public roster. Join requests and delegate revocation history stay in storage.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PodRecord {
    pub id: PodId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<Identifier>,
    pub owner: Identifier,
    pub workers: Vec<PodWorker>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub delegated_owners: Vec<Identifier>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purpose: Option<PodPurpose>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredPod {
    id: PodId,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<Identifier>,
    owner: Identifier,
    workers: Vec<PodWorker>,
    #[serde(skip_serializing_if = "Option::is_none")]
    purpose: Option<PodPurpose>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    delegated_owners: Vec<PodWorker>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    join_requests: Vec<PodJoinRequest>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    invites: BTreeMap<String, invite::StoredInvite>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PodWorker {
    pub agent: Identifier,
    pub state: WorkerState,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerState {
    Active,
    Revoked,
}

#[derive(Debug, Serialize)]
pub struct PodView {
    #[serde(flatten)]
    pub record: PodRecord,
    pub subpods: Vec<PodId>,
}

#[derive(Debug, Serialize)]
pub struct PodDiscovery {
    pub actor: Identifier,
    pub pods: Vec<PodSummary>,
}

#[derive(Debug, Serialize)]
pub struct PodSummary {
    pub id: PodId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purpose: Option<PodPurpose>,
    pub role: PodRole,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PodRole {
    Owner,
    Worker,
}

impl StoredPod {
    fn decode(bytes: &[u8], expected: &PodId) -> Result<Self, Error> {
        let invalid = || Error::InconsistentRecord(expected.record_key());
        let record: Self = serde_json::from_slice(bytes).map_err(|_| invalid())?;
        if &record.id != expected
            || record.parent != expected.parent
            || (record.parent.is_none() && !record.delegated_owners.is_empty())
            || !record.valid_membership()
            || !record.valid_invites()
        {
            return Err(invalid());
        }
        Ok(record)
    }

    fn put(&self, storage: &LockedLocalDir<'_>, condition: PutCondition<'_>) -> Result<(), Error> {
        let key = self.id.record_key();
        let bytes = serde_json::to_vec(self).map_err(|_| Error::InconsistentRecord(key.clone()))?;
        storage.put(&key, &bytes, condition)?;
        Ok(())
    }

    fn into_roster(self) -> PodRecord {
        PodRecord {
            id: self.id,
            parent: self.parent,
            owner: self.owner,
            workers: self.workers,
            delegated_owners: self
                .delegated_owners
                .into_iter()
                .filter_map(|owner| (owner.state == WorkerState::Active).then_some(owner.agent))
                .collect(),
            purpose: self.purpose,
        }
    }

    pub(crate) fn is_member(&self, agent: &Identifier) -> bool {
        self.role(agent).is_some()
    }

    fn role(&self, agent: &Identifier) -> Option<PodRole> {
        if &self.owner == agent
            || self
                .delegated_owners
                .iter()
                .any(|owner| &owner.agent == agent && owner.state == WorkerState::Active)
        {
            return Some(PodRole::Owner);
        }
        self.workers
            .iter()
            .any(|worker| &worker.agent == agent && worker.state == WorkerState::Active)
            .then_some(PodRole::Worker)
    }

    fn into_summary(self, actor: &Identifier) -> Option<PodSummary> {
        let role = self.role(actor)?;
        Some(PodSummary {
            id: self.id,
            purpose: self.purpose,
            role,
            head: None,
        })
    }

    pub(crate) fn require_owner(&self, actor: &Identifier) -> Result<(), Error> {
        if self.role(actor) != Some(PodRole::Owner) {
            return Err(Error::PodAccessDenied);
        }
        Ok(())
    }

    pub(crate) fn recipients_except(&self, actor: &Identifier) -> Vec<Identifier> {
        let mut recipients: Vec<_> = std::iter::once(&self.owner)
            .chain(
                self.workers
                    .iter()
                    .chain(&self.delegated_owners)
                    .filter_map(|member| {
                        (member.state == WorkerState::Active).then_some(&member.agent)
                    }),
            )
            .filter(|agent| *agent != actor)
            .cloned()
            .collect();
        recipients.sort_unstable_by(|a, b| a.as_str().cmp(b.as_str()));
        recipients
    }
}

pub(crate) struct PodAccess {
    pub(crate) record: StoredPod,
    pub(crate) actor: Identifier,
}

impl PodAccess {
    pub(crate) fn thread(&self) -> &Identifier {
        &self.record.id.name
    }
}

impl Relay<LocalDirStorage> {
    /// Bootstrap a pod for a trusted local identity.
    pub fn create_pod(
        &self,
        id: &PodId,
        actor: &Identifier,
        purpose: Option<PodPurpose>,
    ) -> Result<PodRecord, Error> {
        let locked = self.storage.lock_exclusive()?;
        if let Some(parent) = id.parent_id() {
            require_pod(&locked, &parent)?.0.require_owner(actor)?;
        }
        let record = StoredPod {
            id: id.clone(),
            parent: id.parent.clone(),
            owner: actor.clone(),
            workers: Vec::new(),
            purpose,
            delegated_owners: Vec::new(),
            join_requests: Vec::new(),
            invites: BTreeMap::new(),
        };
        match record.put(&locked, CREATE) {
            Ok(()) => Ok(record.into_roster()),
            Err(Error::Storage(StorageError::PreconditionFailed(_))) => {
                Err(Error::PodAlreadyExists)
            }
            Err(error) => Err(error),
        }
    }

    /// Read the roster and immediate subpod names for a current member.
    pub fn show_pod(&self, id: &PodId, actor: &Identifier) -> Result<PodView, Error> {
        let locked = self.storage.lock_exclusive()?;
        let (record, _) = require_pod(&locked, id)?;
        if !record.is_member(actor) {
            return Err(Error::PodAccessDenied);
        }
        let mut subpods = Vec::new();
        if id.parent.is_none() {
            let directory = format!("{}/subpods", id.prefix());
            for child in list_pod_ids(&locked, &directory, Some(&id.name))? {
                // An interrupted create can leave a directory without a published record.
                if let Some((child_record, _)) = read_pod(&locked, &child)? {
                    check_parent_owner(&child_record, &record)?;
                    subpods.push(child);
                }
            }
            subpods.sort_unstable_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
        }
        Ok(PodView {
            record: record.into_roster(),
            subpods,
        })
    }

    /// List an authenticated actor's current memberships in a single storage snapshot.
    pub fn list_pods(&self, actor: &Identifier) -> Result<PodDiscovery, Error> {
        self.list_pods_in_scope(actor, None)
    }

    /// List current memberships, optionally limited to one project.
    pub fn list_pods_in_scope(
        &self,
        actor: &Identifier,
        scope: Option<&ProjectScope>,
    ) -> Result<PodDiscovery, Error> {
        let locked = self.storage.lock_shared()?;
        let mut pods = match scope {
            Some(scope) => read_project_pods(&locked, &scope.0)?
                .into_iter()
                .filter_map(|pod| pod.into_summary(actor))
                .collect(),
            None => read_all_pods(&locked, |pod| pod.into_summary(actor))?,
        };
        for summary in &mut pods {
            let id = &summary.id;
            summary.head = PodData {
                locked: &locked,
                prefix: id.prefix(),
                thread: &id.name,
            }
            .committed_head()?;
        }
        pods.sort_by_cached_key(|pod| pod.id.to_string());
        Ok(PodDiscovery {
            actor: actor.clone(),
            pods,
        })
    }

    /// Read only the authenticated actor's inboxes and recheck membership on every call.
    pub fn project_inboxes(
        &self,
        scope: &ProjectScope,
        actor: &Identifier,
    ) -> Result<Vec<PodInbox>, Error> {
        self.read_project_inboxes(scope, actor, None)
    }

    /// Read each current membership's latest 100 entries in inbox order.
    pub fn latest_project_inboxes(
        &self,
        scope: &ProjectScope,
        actor: &Identifier,
    ) -> Result<Vec<PodInbox>, Error> {
        self.read_project_inboxes(scope, actor, Some(100))
    }

    fn read_project_inboxes(
        &self,
        scope: &ProjectScope,
        actor: &Identifier,
        limit: Option<usize>,
    ) -> Result<Vec<PodInbox>, Error> {
        let locked = self.storage.lock_shared()?;
        let mut inboxes = Vec::new();
        for record in read_project_pods(&locked, &scope.0)? {
            if record.is_member(actor) {
                let pod = record.id.clone();
                let entries = self.with_locked_pod(&locked, &pod, record, actor, |relay| {
                    relay.read_inbox(actor, limit)
                })?;
                inboxes.push(PodInbox { pod, entries });
            }
        }
        inboxes.sort_by_cached_key(|inbox| inbox.pod.to_string());
        Ok(inboxes)
    }

    /// Grant or revoke a worker under the same lock used for pod work.
    pub fn set_pod_worker(
        &self,
        id: &PodId,
        actor: &Identifier,
        agent: &Identifier,
        state: WorkerState,
    ) -> Result<PodRecord, Error> {
        let locked = self.storage.lock_exclusive()?;
        let (mut record, etag) = require_pod(&locked, id)?;
        record.require_owner(actor)?;
        if agent == &record.owner
            || record
                .delegated_owners
                .iter()
                .any(|owner| &owner.agent == agent)
        {
            return Err(Error::PodOwnerFixed);
        }
        if state == WorkerState::Active && record.pending_join(agent).is_some() {
            return Err(Error::PodJoinConflict);
        }
        match record
            .workers
            .iter_mut()
            .find(|worker| &worker.agent == agent)
        {
            Some(worker) if worker.state == state => return Ok(record.into_roster()),
            Some(worker) if worker.state == WorkerState::Revoked => {
                return Err(Error::PodWorkerRevoked);
            }
            Some(worker) => worker.state = state,
            None if state == WorkerState::Revoked => return Err(Error::PodWorkerNotFound),
            None => record.workers.push(PodWorker {
                agent: agent.clone(),
                state,
            }),
        }
        record.put(&locked, PutCondition::IfMatch(&etag))?;
        Ok(record.into_roster())
    }

    /// Use pass-one storage or run authorized work in a pod while holding the root lock.
    pub fn with_work<T, E: From<Error>>(
        &self,
        pod: Option<&PodId>,
        pin: Option<&Identifier>,
        operation: impl FnOnce(&Relay<&dyn Storage>) -> Result<T, E>,
    ) -> Result<T, E> {
        let Some(id) = pod else {
            return operation(&Relay {
                storage: &self.storage as &dyn Storage,
                now: Arc::clone(&self.now),
                pod: None,
            });
        };
        let actor = pin.ok_or(Error::PodPinRequired)?;
        let locked = self.storage.lock_exclusive().map_err(Error::from)?;
        let (record, _) = require_pod(&locked, id)?;
        if !record.is_member(actor) {
            return Err(Error::PodAccessDenied.into());
        }
        self.with_locked_pod(&locked, id, record, actor, operation)
    }

    fn with_locked_pod<T, E>(
        &self,
        locked: &LockedLocalDir<'_>,
        id: &PodId,
        record: StoredPod,
        actor: &Identifier,
        operation: impl FnOnce(&Relay<&dyn Storage>) -> Result<T, E>,
    ) -> Result<T, E> {
        let storage = PodData {
            locked,
            prefix: id.prefix(),
            thread: &id.name,
        };
        operation(&Relay {
            storage: &storage as &dyn Storage,
            now: Arc::clone(&self.now),
            pod: Some(PodAccess {
                record,
                actor: actor.clone(),
            }),
        })
    }
}

fn read_all_pods<T>(
    storage: &LockedLocalDir<'_>,
    mut project: impl FnMut(StoredPod) -> Option<T>,
) -> Result<Vec<T>, Error> {
    let mut pods = Vec::new();
    for id in list_pod_ids(storage, "pods", None)? {
        pods.extend(
            read_project_pods(storage, &id.name)?
                .into_iter()
                .filter_map(&mut project),
        );
    }
    Ok(pods)
}

fn read_project_pods(
    storage: &LockedLocalDir<'_>,
    parent: &Identifier,
) -> Result<Vec<StoredPod>, Error> {
    let id = PodId {
        parent: None,
        name: parent.clone(),
    };
    let parent_record = read_pod(storage, &id)?;
    let directory = format!("{}/subpods", id.prefix());
    let mut pods = Vec::new();
    for child in list_pod_ids(storage, &directory, Some(parent))? {
        let Some((record, _)) = read_pod(storage, &child)? else {
            continue;
        };
        let (parent_record, _) = parent_record
            .as_ref()
            .ok_or_else(|| Error::InconsistentRecord(child.record_key()))?;
        check_parent_owner(&record, parent_record)?;
        pods.push(record);
    }
    pods.extend(parent_record.map(|(record, _)| record));
    Ok(pods)
}

fn list_pod_ids(
    storage: &LockedLocalDir<'_>,
    directory: &str,
    parent: Option<&Identifier>,
) -> Result<Vec<PodId>, Error> {
    storage
        .list_directories(directory)?
        .into_iter()
        .map(|name| {
            Ok(PodId {
                parent: parent.cloned(),
                name: name
                    .parse()
                    .map_err(|_| Error::InconsistentRecord(format!("{directory}/{name}")))?,
            })
        })
        .collect()
}

fn read_pod(storage: &impl Storage, id: &PodId) -> Result<Option<(StoredPod, String)>, Error> {
    let key = id.record_key();
    match storage.get(&key, None)? {
        GetResult::Found(object) => Ok(Some((StoredPod::decode(&object.body, id)?, object.etag))),
        GetResult::Missing => Ok(None),
        GetResult::NotModified => Err(Error::InconsistentRecord(key)),
    }
}

fn require_pod(storage: &LockedLocalDir<'_>, id: &PodId) -> Result<(StoredPod, String), Error> {
    let (record, etag) = read_pod(storage, id)?.ok_or(Error::PodNotFound)?;
    if let Some(parent) = id.parent_id() {
        let (parent, _) = read_pod(storage, &parent)?
            .ok_or_else(|| Error::InconsistentRecord(id.record_key()))?;
        check_parent_owner(&record, &parent)?;
    }
    Ok((record, etag))
}

fn check_parent_owner(child: &StoredPod, parent: &StoredPod) -> Result<(), Error> {
    // Bootstrap pins the creator as owner, and only the parent owner can create a child.
    if child.owner != parent.owner {
        return Err(Error::InconsistentRecord(child.id.record_key()));
    }
    Ok(())
}

/// A view of one pod's message, inbox and UUID storage under the held root lock.
struct PodData<'a> {
    locked: &'a LockedLocalDir<'a>,
    prefix: String,
    thread: &'a Identifier,
}

impl PodData<'_> {
    fn committed_head(&self) -> Result<Option<u64>, Error> {
        let directory = log_directory(self.thread);
        let slot_exists = |seq| {
            let key = self.key(&format!("{directory}/{}", sequence_name(seq)))?;
            self.locked.exists(&key)
        };
        let meta_key = format!("threads/{}/meta.json", self.thread);
        if let GetResult::Found(object) = self.get(&meta_key, None)?
            && let Ok(meta) = serde_json::from_slice::<ThreadMeta>(&object.body)
            && &meta.thread == self.thread
            && slot_exists(meta.last_seq)?
        {
            // The next slot may have committed before the metadata update.
            match meta.last_seq.checked_add(1) {
                Some(next) if slot_exists(next)? => {}
                _ => return Ok(Some(meta.last_seq)),
            }
        }

        self.list(&directory)?
            .into_iter()
            .max()
            .map(|slot| {
                slot.strip_suffix(".json")
                    .and_then(|name| name.parse().ok())
                    .filter(|&seq| sequence_name(seq) == slot)
                    .ok_or_else(|| Error::InconsistentRecord(format!("{directory}/{slot}")))
            })
            .transpose()
    }

    fn key(&self, key: &str) -> Result<String, StorageError> {
        match key.split_once('/') {
            Some(("agents" | "message-ids", _)) => {}
            Some(("threads", rest))
                if rest
                    .split_once('/')
                    .is_some_and(|(thread, _)| thread == self.thread.as_str()) => {}
            _ => return Err(StorageError::InvalidKey(key.into())),
        }
        Ok(format!("{}/{key}", self.prefix))
    }
}

impl Storage for PodData<'_> {
    fn get(&self, key: &str, if_none_match: Option<&str>) -> Result<GetResult, StorageError> {
        self.locked.get(&self.key(key)?, if_none_match)
    }

    fn list(&self, directory: &str) -> Result<Vec<String>, StorageError> {
        self.locked.list(&self.key(directory)?)
    }

    fn put(
        &self,
        key: &str,
        body: &[u8],
        condition: PutCondition<'_>,
    ) -> Result<String, StorageError> {
        self.locked.put(&self.key(key)?, body, condition)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn project_scope_accepts_only_parent_star() {
        for parent in ["Project_1", "a-b", &"x".repeat(128)] {
            assert_eq!(
                format!("{parent}/*").parse::<ProjectScope>().unwrap().0,
                parent.parse().unwrap()
            );
        }
        for invalid in [
            "project",
            "project/child",
            "*",
            "/*",
            "**/*",
            "project*",
            "project/**",
            "project/*/child",
            "project/child/*",
            "project//*",
            "../*",
            "project /*",
            "project/*\n",
            &format!("{}/*", "x".repeat(129)),
        ] {
            assert!(invalid.parse::<ProjectScope>().is_err(), "{invalid:?}");
        }
        assert!("project/*".parse::<PodId>().is_err());
    }

    #[test]
    fn pod_record_validates_roster_and_identifiers() {
        let pod = "alpha".parse().unwrap();
        let valid = json!({
            "id": "alpha",
            "owner": "lead",
            "workers": [
                {"agent": "worker-one", "state": "active"},
                {"agent": "worker_TWO", "state": "revoked"}
            ]
        });
        assert!(StoredPod::decode(&serde_json::to_vec(&valid).unwrap(), &pod).is_ok());
        for (pointer, invalid) in [
            ("/id", json!("../alpha")),
            ("/owner", json!("../lead")),
            ("/workers/0/agent", json!("../worker")),
            ("/workers/0/agent", json!("lead")),
            ("/workers/1/agent", json!("worker-one")),
            ("/workers/0/state", json!("owner")),
        ] {
            let mut record = valid.clone();
            *record.pointer_mut(pointer).unwrap() = invalid;
            assert!(StoredPod::decode(&serde_json::to_vec(&record).unwrap(), &pod).is_err());
        }
        let mut unknown = valid.clone();
        unknown["token"] = json!("unexpected");
        assert!(StoredPod::decode(&serde_json::to_vec(&unknown).unwrap(), &pod).is_err());
        let mut unknown_worker_field = valid;
        unknown_worker_field["workers"][0]["owner"] = json!(true);
        assert!(
            StoredPod::decode(&serde_json::to_vec(&unknown_worker_field).unwrap(), &pod).is_err()
        );
        assert!(StoredPod::decode(b"{", &pod).is_err());
    }

    // Ticket 25 AC 6, unit
    #[test]
    fn pod_record_accepts_legacy_and_rejects_invalid_join_state() {
        let child: PodId = "project/child".parse().unwrap();
        let mut record =
            json!({"id":"project/child", "parent":"project", "owner":"lead", "workers":[]});
        let decode = |record: &serde_json::Value| {
            StoredPod::decode(&serde_json::to_vec(record).unwrap(), &child)
        };
        let legacy = decode(&record).unwrap();
        assert!(legacy.delegated_owners.is_empty());
        assert!(legacy.join_requests.is_empty());

        record["delegated_owners"] = json!([{"agent":"delegate", "state":"active"}]);
        record["join_requests"] = json!([
            {
                "pod":"project/child", "id":"b6752897-5efd-41dc-9f7a-59685e601217",
                "requester":"delegate", "created_at":"2026-12-07T18:00:00Z",
                "state":{"status":"approved","actor":"lead","at":"2026-12-07T18:01:00Z","role":"subpod_owner"}
            },
            {
                "pod":"project/child", "id":"19bcd8a0-cd50-4a32-bf33-69079165d84a",
                "requester":"applicant", "created_at":"2026-12-07T18:01:00Z",
                "state":{"status":"pending"}
            }
        ]);
        assert!(decode(&record).is_ok());
        for (pointer, invalid) in [
            ("/parent", json!("other")),
            ("/delegated_owners", json!([])),
            ("/workers", json!([{"agent":"delegate", "state":"revoked"}])),
            (
                "/workers",
                json!([{"agent":"applicant", "state":"revoked"}]),
            ),
            ("/join_requests/0/pod", json!("project/sibling")),
            ("/join_requests/0/requester", json!("lead")),
            ("/join_requests/0/state/actor", json!("worker")),
            ("/join_requests/0/state/role", json!("worker")),
            ("/join_requests/0/state/at", json!("2026-12-07T17:59:00Z")),
            (
                "/join_requests/1/id",
                record["join_requests"][0]["id"].clone(),
            ),
            (
                "/join_requests/1/state",
                json!({"status":"pending","reason":"unexpected"}),
            ),
            (
                "/join_requests/1/state",
                json!({"status":"withdrawn","actor":"lead","at":"2026-12-07T18:01:00Z"}),
            ),
            (
                "/join_requests/1/state",
                json!({"status":"denied","actor":"applicant","at":"2026-12-07T18:01:00Z"}),
            ),
        ] {
            let mut broken = record.clone();
            *broken.pointer_mut(pointer).unwrap() = invalid;
            assert!(decode(&broken).is_err(), "accepted bad field {pointer}");
        }
        let mut duplicate = record["join_requests"][1].clone();
        duplicate["id"] = json!("f4aa3b30-2cc6-4407-8bd7-df85758599da");
        record["join_requests"]
            .as_array_mut()
            .unwrap()
            .push(duplicate);
        assert!(decode(&record).is_err());

        let top_level = br#"{"id":"project","owner":"lead","workers":[],"delegated_owners":[{"agent":"delegate","state":"active"}]}"#;
        assert!(StoredPod::decode(top_level, &"project".parse().unwrap()).is_err());
    }

    #[test]
    fn pod_record_must_match_key() {
        let record = br#"{"id":"alpha","owner":"lead","workers":[]}"#;
        assert!(StoredPod::decode(record, &"alpha".parse().unwrap()).is_ok());
        for wrong_id in ["ALPHA", "beta", "beta/alpha"] {
            assert!(matches!(
                StoredPod::decode(record, &wrong_id.parse().unwrap()),
                Err(Error::InconsistentRecord(_))
            ));
        }
    }

    #[test]
    fn pod_record_validates_purpose_on_read() {
        let pod = "alpha".parse().unwrap();
        let mut record = json!({"id": "alpha", "owner": "lead", "workers": []});
        for allowed in ["Lane: frontend".into(), "é".repeat(128)] {
            record["purpose"] = json!(allowed);
            let decoded = StoredPod::decode(&serde_json::to_vec(&record).unwrap(), &pod).unwrap();
            assert_eq!(decoded.purpose.unwrap().as_str(), allowed);
        }
        for invalid in [
            json!(""),
            json!("   "),
            json!("a\r"),
            json!("é".repeat(129)),
            json!(true),
        ] {
            record["purpose"] = invalid;
            assert!(StoredPod::decode(&serde_json::to_vec(&record).unwrap(), &pod).is_err());
        }
    }
}
