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

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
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
            check_owner(&require_pod(&locked, &parent)?, actor)?;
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

    /// Read the roster and immediate subpod names for the pinned owner.
    pub fn show_pod(&self, id: &PodId, actor: &Identifier) -> Result<PodView, Error> {
        let locked = self.storage.lock_exclusive()?;
        let record = require_pod(&locked, id)?;
        check_owner(&record, actor)?;
        let mut subpods = Vec::new();
        if id.parent.is_none() {
            let directory = format!("{}/subpods", id.prefix());
            let mut names = locked.list_directories(&directory)?;
            names.sort_unstable();
            for name in names {
                let child = PodId {
                    parent: Some(id.name.clone()),
                    name: name
                        .parse()
                        .map_err(|_| Error::InconsistentRecord(format!("{directory}/{name}")))?,
                };
                // An interrupted create can leave a directory without a published record.
                if let Some(child_record) = read_pod(&locked, &child)? {
                    check_parent_owner(&child_record, &record)?;
                    subpods.push(child);
                }
            }
        }
        Ok(PodView { record, subpods })
    }

    /// Run a storage operation in one pod for a trusted caller. Ticket 12
    /// leaves this seam unwired from CLI and MCP work operations.
    ///
    /// Use only the supplied Relay while the closure holds the root lock.
    pub fn with_pod_data<T>(
        &self,
        id: &PodId,
        actor: &Identifier,
        operation: impl FnOnce(&Relay<PodData<'_>>, &Identifier) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let locked = self.storage.lock_exclusive()?;
        check_owner(&require_pod(&locked, id)?, actor)?;
        let scoped = Relay {
            storage: PodData {
                locked: &locked,
                prefix: id.prefix(),
                thread: &id.name,
            },
            now: Arc::clone(&self.now),
        };
        operation(&scoped, &id.name)
    }
}

fn read_pod(storage: &LockedLocalDir<'_>, id: &PodId) -> Result<Option<PodRecord>, Error> {
    let key = id.record_key();
    match storage.get(&key, None)? {
        GetResult::Found(object) => Ok(Some(PodRecord::decode(&object.body, id)?)),
        GetResult::Missing => Ok(None),
        GetResult::NotModified => Err(Error::InconsistentRecord(key)),
    }
}

fn require_pod(storage: &LockedLocalDir<'_>, id: &PodId) -> Result<PodRecord, Error> {
    let record = read_pod(storage, id)?.ok_or(Error::PodNotFound)?;
    if let Some(parent) = id.parent_id() {
        let parent = read_pod(storage, &parent)?
            .ok_or_else(|| Error::InconsistentRecord(id.record_key()))?;
        check_parent_owner(&record, &parent)?;
    }
    Ok(record)
}

fn check_owner(record: &PodRecord, actor: &Identifier) -> Result<(), Error> {
    if &record.owner != actor {
        return Err(Error::PodAccessDenied);
    }
    Ok(())
}

fn check_parent_owner(child: &PodRecord, parent: &PodRecord) -> Result<(), Error> {
    // Bootstrap pins the creator as owner, and only the parent owner can create a child.
    if child.owner != parent.owner {
        return Err(Error::InconsistentRecord(child.id.record_key()));
    }
    Ok(())
}

/// A view of one pod's message, inbox and UUID storage under the held root lock.
pub struct PodData<'a> {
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
