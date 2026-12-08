use std::{collections::HashSet, fmt, str::FromStr, sync::Arc};

use relay_schema::{Identifier, ValidationError};
use relay_storage::{
    GetResult, LocalDirStorage, LockedLocalDir, PutCondition, Storage, StorageError,
};
use serde::{Deserialize, Serialize, Serializer};

use crate::{CREATE, Error, Relay};

/// A top-level pod name or a two-component parent/child name.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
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
        if value.len() > 256 || value.trim().is_empty() || value.chars().any(char::is_control) {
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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PodRecord {
    pub id: PodId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<Identifier>,
    pub owner: Identifier,
    pub workers: Vec<PodWorker>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purpose: Option<PodPurpose>,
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
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PodRole {
    Owner,
    Worker,
}

impl PodRecord {
    fn decode(bytes: &[u8], expected: &PodId) -> Result<Self, Error> {
        let key = expected.record_key();
        let record: Self = serde_json::from_slice(bytes).map_err(|source| Error::RecordJson {
            key: key.clone(),
            source,
        })?;
        let mut seen = HashSet::with_capacity(record.workers.len());
        if &record.id != expected
            || record.parent != expected.parent
            || record
                .workers
                .iter()
                .any(|worker| worker.agent == record.owner || !seen.insert(&worker.agent))
        {
            return Err(Error::InconsistentRecord(key));
        }
        Ok(record)
    }

    pub(crate) fn is_member(&self, agent: &Identifier) -> bool {
        self.role(agent).is_some()
    }

    fn role(&self, agent: &Identifier) -> Option<PodRole> {
        if &self.owner == agent {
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
        })
    }

    pub(crate) fn require_owner(&self, actor: &Identifier) -> Result<(), Error> {
        if &self.owner != actor {
            return Err(Error::PodAccessDenied);
        }
        Ok(())
    }

    pub(crate) fn recipients_except(&self, actor: &Identifier) -> Vec<Identifier> {
        let mut recipients: Vec<_> = std::iter::once(&self.owner)
            .chain(self.workers.iter().filter_map(|worker| {
                (worker.state == WorkerState::Active).then_some(&worker.agent)
            }))
            .filter(|agent| *agent != actor)
            .cloned()
            .collect();
        recipients.sort_unstable_by(|a, b| a.as_str().cmp(b.as_str()));
        recipients
    }
}

pub(crate) struct PodAccess {
    pub(crate) record: PodRecord,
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
        let record = PodRecord {
            id: id.clone(),
            parent: id.parent.clone(),
            owner: actor.clone(),
            workers: Vec::new(),
            purpose,
        };
        let key = id.record_key();
        let bytes = serde_json::to_vec(&record).map_err(|source| Error::RecordJson {
            key: key.clone(),
            source,
        })?;
        match locked.put(&key, &bytes, CREATE) {
            Ok(_) => Ok(record),
            Err(StorageError::PreconditionFailed(_)) => Err(Error::PodAlreadyExists),
            Err(error) => Err(error.into()),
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
        Ok(PodView { record, subpods })
    }

    /// List an authenticated actor's current memberships in a single storage snapshot.
    pub fn list_pods(&self, actor: &Identifier) -> Result<PodDiscovery, Error> {
        let locked = self.storage.lock_exclusive()?;
        let mut pods = Vec::new();
        for id in list_pod_ids(&locked, "pods", None)? {
            let parent = read_pod(&locked, &id)?;
            let directory = format!("{}/subpods", id.prefix());
            for child in list_pod_ids(&locked, &directory, Some(&id.name))? {
                let Some((record, _)) = read_pod(&locked, &child)? else {
                    continue;
                };
                let (parent_record, _) = parent
                    .as_ref()
                    .ok_or_else(|| Error::InconsistentRecord(child.record_key()))?;
                check_parent_owner(&record, parent_record)?;
                pods.extend(record.into_summary(actor));
            }
            if let Some((record, _)) = parent {
                pods.extend(record.into_summary(actor));
            }
        }
        pods.sort_by_cached_key(|pod| pod.id.to_string());
        Ok(PodDiscovery {
            actor: actor.clone(),
            pods,
        })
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
        if agent == &record.owner {
            return Err(Error::PodOwnerFixed);
        }
        match record
            .workers
            .iter_mut()
            .find(|worker| &worker.agent == agent)
        {
            Some(worker) if worker.state == state => return Ok(record),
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
        let key = id.record_key();
        let bytes = serde_json::to_vec(&record).map_err(|source| Error::RecordJson {
            key: key.clone(),
            source,
        })?;
        locked.put(&key, &bytes, PutCondition::IfMatch(&etag))?;
        Ok(record)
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
        let storage = PodData {
            locked: &locked,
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

fn read_pod(
    storage: &LockedLocalDir<'_>,
    id: &PodId,
) -> Result<Option<(PodRecord, String)>, Error> {
    let key = id.record_key();
    match storage.get(&key, None)? {
        GetResult::Found(object) => Ok(Some((PodRecord::decode(&object.body, id)?, object.etag))),
        GetResult::Missing => Ok(None),
        GetResult::NotModified => Err(Error::InconsistentRecord(key)),
    }
}

fn require_pod(storage: &LockedLocalDir<'_>, id: &PodId) -> Result<(PodRecord, String), Error> {
    let (record, etag) = read_pod(storage, id)?.ok_or(Error::PodNotFound)?;
    if let Some(parent) = id.parent_id() {
        let (parent, _) = read_pod(storage, &parent)?
            .ok_or_else(|| Error::InconsistentRecord(id.record_key()))?;
        check_parent_owner(&record, &parent)?;
    }
    Ok((record, etag))
}

fn check_parent_owner(child: &PodRecord, parent: &PodRecord) -> Result<(), Error> {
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
        assert!(PodRecord::decode(&serde_json::to_vec(&valid).unwrap(), &pod).is_ok());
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
            assert!(PodRecord::decode(&serde_json::to_vec(&record).unwrap(), &pod).is_err());
        }
        let mut unknown = valid.clone();
        unknown["token"] = json!("unexpected");
        assert!(PodRecord::decode(&serde_json::to_vec(&unknown).unwrap(), &pod).is_err());
        let mut unknown_worker_field = valid;
        unknown_worker_field["workers"][0]["owner"] = json!(true);
        assert!(
            PodRecord::decode(&serde_json::to_vec(&unknown_worker_field).unwrap(), &pod).is_err()
        );
        assert!(PodRecord::decode(b"{", &pod).is_err());
    }

    #[test]
    fn pod_record_must_match_key() {
        let record = br#"{"id":"alpha","owner":"lead","workers":[]}"#;
        assert!(PodRecord::decode(record, &"alpha".parse().unwrap()).is_ok());
        for wrong_id in ["ALPHA", "beta", "beta/alpha"] {
            assert!(matches!(
                PodRecord::decode(record, &wrong_id.parse().unwrap()),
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
            let decoded = PodRecord::decode(&serde_json::to_vec(&record).unwrap(), &pod).unwrap();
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
            assert!(PodRecord::decode(&serde_json::to_vec(&record).unwrap(), &pod).is_err());
        }
    }
}
