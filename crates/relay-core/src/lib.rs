//! Append and read Relay messages and manage inbox leases through conditional storage.

mod claims;
mod pods;

pub use claims::{DEFAULT_LEASE_TTL_MINUTES, MAX_LEASE_TTL_MINUTES};
pub use pods::{PodData, PodId, PodPurpose, PodRecord, PodView, PodWorker, WorkerState};

use std::{collections::HashSet, sync::Arc};

use relay_schema::{Identifier, InboxEntry, Message, MessageContent, ThreadMeta, ValidationError};
use relay_storage::{GetResult, PutCondition, Storage, StorageError};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use time::UtcDateTime;
use uuid::Uuid;

const CREATE: PutCondition<'static> = PutCondition::IfNoneMatchStar;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Validation(#[from] ValidationError),
    #[error("parent message {0} is not committed")]
    ParentNotFound(Uuid),
    #[error("message ID {0} is bound to a different request")]
    IdConflict(Uuid),
    #[error("inconsistent stored record at {0}")]
    InconsistentRecord(String),
    #[error("pod already exists")]
    PodAlreadyExists,
    #[error("pod does not exist")]
    PodNotFound,
    #[error("pod access denied")]
    PodAccessDenied,
    #[error("invalid JSON record at {key}: {source}")]
    RecordJson {
        key: String,
        source: serde_json::Error,
    },
    #[error("thread {0} has exhausted its sequence numbers")]
    SequenceExhausted(Identifier),
    #[error("inbox message {0} does not exist for this recipient")]
    InboxEntryNotFound(Uuid),
    #[error("inbox entry is already claimed by {0}")]
    AlreadyClaimed(Identifier),
    #[error("lease fence mismatch: this holder and epoch do not have a live lease")]
    LeaseFenceMismatch,
    #[error("lease epoch exhausted for inbox message {0}")]
    LeaseEpochExhausted(Uuid),
    #[error("lease TTL must be between 1 and {MAX_LEASE_TTL_MINUTES} minutes")]
    InvalidLeaseTtl,
    #[error("lease expiry is outside the representable UTC range")]
    LeaseExpiryOutOfRange,
    #[error("the requested renewal would not extend the lease expiry")]
    RenewalDoesNotExtend,
    #[error("stored lease expiry is too far ahead of the current clock")]
    LeaseClockSkew,
}

/// Common input for send, reply, and handoff. Keep the ID when retrying.
#[derive(Clone, Debug)]
pub struct OutgoingMessage {
    pub id: Uuid,
    pub from: Identifier,
    pub to: Vec<Identifier>,
    pub body: String,
}

impl OutgoingMessage {
    /// Start a new request with a random ID.
    pub fn new(from: Identifier, to: Vec<Identifier>, body: String) -> Self {
        Self {
            id: Uuid::new_v4(),
            from,
            to,
            body,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AppendIntent {
    thread: Identifier,
    from: Identifier,
    to: Vec<Identifier>,
    content: MessageContent,
}

impl AppendIntent {
    fn matches(&self, message: &Message) -> bool {
        self.thread == message.thread
            && self.from == message.from
            && self.to == message.to
            && self.content == message.content
    }

    fn message(&self, id: Uuid, seq: u64, timestamp: UtcDateTime) -> Message {
        Message {
            id,
            thread: self.thread.clone(),
            seq,
            timestamp,
            from: self.from.clone(),
            to: self.to.clone(),
            content: self.content.clone(),
        }
    }
}

pub struct Relay<S> {
    storage: S,
    now: Arc<dyn Fn() -> UtcDateTime + Send + Sync>,
}

impl<S: Storage> Relay<S> {
    pub fn new(storage: S) -> Self {
        Self::with_clock(storage, UtcDateTime::now)
    }

    /// Use a caller-provided UTC clock for message timestamps and lease decisions.
    pub fn with_clock(storage: S, now: impl Fn() -> UtcDateTime + Send + Sync + 'static) -> Self {
        Self {
            storage,
            now: Arc::new(now),
        }
    }

    pub fn send(&self, thread: &Identifier, request: OutgoingMessage) -> Result<Message, Error> {
        let intent = AppendIntent {
            thread: thread.clone(),
            from: request.from,
            to: request.to,
            content: MessageContent::Send { body: request.body },
        };
        let log = self.read_log(thread)?;
        self.append(request.id, intent, log)
    }

    /// Reply to a committed message in the parent's thread.
    pub fn reply(&self, parent: Uuid, request: OutgoingMessage) -> Result<Message, Error> {
        let key = intent_key(parent);
        let Some((intent, _)) = self.read::<AppendIntent>(&key)? else {
            return Err(Error::ParentNotFound(parent));
        };
        let log = self.read_log(&intent.thread)?;
        let original = log
            .iter()
            .find(|message| message.id == parent)
            .ok_or(Error::ParentNotFound(parent))?;
        if !intent.matches(original) {
            return Err(Error::InconsistentRecord(key));
        }
        let intent = AppendIntent {
            thread: intent.thread,
            from: request.from,
            to: request.to,
            content: MessageContent::Reply {
                body: request.body,
                reply_to: parent,
            },
        };
        self.append(request.id, intent, log)
    }

    pub fn handoff(
        &self,
        thread: &Identifier,
        stream: &Identifier,
        request: OutgoingMessage,
    ) -> Result<Message, Error> {
        if request.to.is_empty() {
            return Err(ValidationError::HandoffWithoutRecipient.into());
        }
        let intent = AppendIntent {
            thread: thread.clone(),
            from: request.from,
            to: request.to,
            content: MessageContent::Handoff {
                body: request.body,
                stream: stream.clone(),
            },
        };
        let log = self.read_log(thread)?;
        self.append(request.id, intent, log)
    }

    /// Read from the beginning with None, or strictly after the supplied sequence.
    pub fn thread(&self, thread: &Identifier, after: Option<u64>) -> Result<Vec<Message>, Error> {
        let mut log = self.read_log(thread)?;
        if let Some(after) = after {
            let start = log.partition_point(|message| message.seq <= after);
            log.drain(..start);
        }
        Ok(log)
    }

    /// Read all visible entries for one recipient in timestamp, sequence, and UUID order.
    pub fn inbox(&self, agent: &Identifier) -> Result<Vec<InboxEntry>, Error> {
        let directory = inbox_directory(agent);
        let mut entries = Vec::new();
        for name in self.storage.list(&directory)? {
            let key = format!("{directory}/{name}");
            let entry: InboxEntry = self.require(&key)?;
            validate_inbox_entry(&entry, agent, &key)?;
            entries.push(entry);
        }
        entries.sort_unstable_by_key(|entry| {
            let message = &entry.message;
            (message.timestamp, message.seq, message.id)
        });
        Ok(entries)
    }

    fn append(
        &self,
        id: Uuid,
        intent: AppendIntent,
        mut log: Vec<Message>,
    ) -> Result<Message, Error> {
        let key = intent_key(id);
        if !self.write(&key, &intent, CREATE)? && self.require::<AppendIntent>(&key)? != intent {
            return Err(Error::IdConflict(id));
        }

        let directory = log_directory(&intent.thread);
        loop {
            if let Some(original) = log.iter().find(|message| message.id == id) {
                if !intent.matches(original) {
                    return Err(Error::InconsistentRecord(key));
                }
                let latest = log.last().expect("found a message in the log");
                self.fanout(original)?;
                self.update_meta(latest)?;
                return Ok(original.clone());
            }

            let seq = match log.last() {
                Some(latest) => latest
                    .seq
                    .checked_add(1)
                    .ok_or_else(|| Error::SequenceExhausted(intent.thread.clone()))?,
                None => 0,
            };
            let message = intent.message(id, seq, (self.now)());
            let slot = format!("{directory}/{}", sequence_name(seq));
            if self.write(&slot, &message, CREATE)? {
                self.fanout(&message)?;
                self.update_meta(&message)?;
                return Ok(message);
            }

            // A racing writer may have committed this request at the contested slot.
            let winner = self.read_message(&intent.thread, seq, &slot)?;
            if log.iter().any(|message| message.id == winner.id) {
                return Err(Error::InconsistentRecord(slot));
            }
            log.push(winner);
        }
    }

    fn read_log(&self, thread: &Identifier) -> Result<Vec<Message>, Error> {
        let directory = log_directory(thread);
        let mut names = self.storage.list(&directory)?;
        names.sort_unstable();
        let mut log = Vec::with_capacity(names.len());
        let mut ids = HashSet::with_capacity(names.len());
        for (seq, name) in names.into_iter().enumerate() {
            let seq = seq as u64;
            let key = format!("{directory}/{name}");
            if name != sequence_name(seq) {
                return Err(Error::InconsistentRecord(key));
            }
            let message = self.read_message(thread, seq, &key)?;
            if !ids.insert(message.id) {
                return Err(Error::InconsistentRecord(key));
            }
            log.push(message);
        }
        Ok(log)
    }

    fn read_message(&self, thread: &Identifier, seq: u64, key: &str) -> Result<Message, Error> {
        let message: Message = self.require(key)?;
        if &message.thread != thread || message.seq != seq {
            return Err(Error::InconsistentRecord(key.into()));
        }
        Ok(message)
    }

    fn fanout(&self, message: &Message) -> Result<(), Error> {
        let entry = InboxEntry {
            message: message.clone(),
            lease: None,
            claim_result: None,
        };
        let mut recipients = HashSet::new();
        for agent in message.to.iter().filter(|agent| recipients.insert(*agent)) {
            let key = inbox_key(agent, message.id);
            if !self.write(&key, &entry, CREATE)?
                && self.require::<InboxEntry>(&key)?.message != *message
            {
                return Err(Error::InconsistentRecord(key));
            }
        }
        Ok(())
    }

    fn update_meta(&self, latest: &Message) -> Result<(), Error> {
        let key = format!("threads/{}/meta.json", latest.thread);
        let target = ThreadMeta {
            thread: latest.thread.clone(),
            last_seq: latest.seq,
            updated_at: latest.timestamp,
        };
        loop {
            let prior = self.read::<ThreadMeta>(&key)?;
            let condition = if let Some((current, etag)) = &prior {
                if current.thread != target.thread {
                    return Err(Error::InconsistentRecord(key));
                }
                if current.last_seq >= target.last_seq {
                    let seq = current.last_seq;
                    let slot = format!("{}/{}", log_directory(&current.thread), sequence_name(seq));
                    let committed = self.read_message(&current.thread, seq, &slot)?;
                    if current.updated_at != committed.timestamp {
                        return Err(Error::InconsistentRecord(key));
                    }
                    return Ok(());
                }
                PutCondition::IfMatch(etag)
            } else {
                CREATE
            };
            if self.write(&key, &target, condition)? {
                return Ok(());
            }
        }
    }

    fn read<T: DeserializeOwned>(&self, key: &str) -> Result<Option<(T, String)>, Error> {
        match self.storage.get(key, None)? {
            GetResult::Missing => Ok(None),
            GetResult::Found(object) => {
                let record =
                    serde_json::from_slice(&object.body).map_err(|source| Error::RecordJson {
                        key: key.into(),
                        source,
                    })?;
                Ok(Some((record, object.etag)))
            }
            GetResult::NotModified => Err(Error::InconsistentRecord(key.into())),
        }
    }

    fn require<T: DeserializeOwned>(&self, key: &str) -> Result<T, Error> {
        self.read(key)?
            .map(|(record, _)| record)
            .ok_or_else(|| Error::InconsistentRecord(key.into()))
    }

    /// Return whether the condition held, leaving other storage errors intact.
    fn write(
        &self,
        key: &str,
        value: &impl Serialize,
        condition: PutCondition<'_>,
    ) -> Result<bool, Error> {
        let bytes = serde_json::to_vec(value).map_err(|source| Error::RecordJson {
            key: key.into(),
            source,
        })?;
        match self.storage.put(key, &bytes, condition) {
            Ok(_) => Ok(true),
            Err(StorageError::PreconditionFailed(_)) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
}

fn intent_key(id: Uuid) -> String {
    format!("message-ids/{id}.json")
}

fn log_directory(thread: &Identifier) -> String {
    format!("threads/{thread}/log")
}

fn sequence_name(seq: u64) -> String {
    format!("{seq:020}.json")
}

fn inbox_directory(agent: &Identifier) -> String {
    format!("agents/{agent}/inbox")
}

fn inbox_key(agent: &Identifier, id: Uuid) -> String {
    format!("{}/{id}.json", inbox_directory(agent))
}

fn validate_inbox_entry(entry: &InboxEntry, agent: &Identifier, key: &str) -> Result<(), Error> {
    if !entry.message.to.contains(agent) || inbox_key(agent, entry.message.id) != key {
        return Err(Error::InconsistentRecord(key.into()));
    }
    if let Some(result) = &entry.claim_result {
        let consistent = entry.lease.as_ref().is_some_and(|lease| {
            result.epoch < lease.epoch
                || (result.epoch == lease.epoch
                    && lease
                        .holder
                        .as_ref()
                        .is_none_or(|holder| holder == &result.holder))
        });
        if !consistent {
            return Err(Error::InconsistentRecord(key.into()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::sequence_name;

    #[test]
    fn padded_sequence_names_keep_full_u64_order() {
        assert_eq!(sequence_name(0), "00000000000000000000.json");
        assert!(sequence_name(9) < sequence_name(10));
        assert!(sequence_name(u64::MAX - 1) < sequence_name(u64::MAX));
    }
}
