//! Append and read Relay messages and manage inbox leases through conditional storage.

mod claims;
mod pods;

pub use claims::{DEFAULT_LEASE_TTL_MINUTES, MAX_LEASE_TTL_MINUTES};
pub use pods::{
    InvalidPodJoinDenialReason, IssuedPodInvite, PodDiscovery, PodId, PodInbox, PodJoinCursor,
    PodJoinDecision, PodJoinDenialReason, PodJoinOutcome, PodJoinPage, PodJoinRequest, PodJoinRole,
    PodJoinSelection, PodJoinState, PodPurpose, PodRecord, PodRole, PodSummary, PodView, PodWorker,
    ProjectJoinResult, ProjectScope, WorkerState, valid_pod_invite_secret,
};

use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

use relay_schema::{Identifier, InboxEntry, Message, MessageContent, ThreadMeta, ValidationError};
use relay_storage::{GetResult, PutCondition, Storage, StorageError};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use time::UtcDateTime;
use uuid::Uuid;

use pods::PodAccess;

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
    #[error("pod operations require a pinned identity")]
    PodPinRequired,
    #[error("this operation requires a pod selector")]
    PodRequired,
    #[error("thread must match the selected pod")]
    PodThreadMismatch,
    #[error("specify a thread or select a pod")]
    ThreadRequired,
    #[error("the pod owner is fixed")]
    PodOwnerFixed,
    #[error("unknown pod worker")]
    PodWorkerNotFound,
    #[error("revoked worker IDs cannot be granted again")]
    PodWorkerRevoked,
    #[error("unknown delegated pod owner")]
    PodDelegateNotFound,
    #[error("pod invite is invalid or unavailable")]
    PodInviteInvalid,
    #[error("pod invite redemption is rate limited")]
    PodInviteRateLimited,
    #[error("pod invite capacity reached")]
    PodInviteCapacity,
    #[error("could not generate a pod invite")]
    PodInviteRandom,
    #[error("agent is ineligible to request access to this pod")]
    PodJoinIneligible,
    #[error("pod join request ID must be a non-nil UUID")]
    PodJoinInvalidId,
    #[error("pod join request conflicts with the current state")]
    PodJoinConflict,
    #[error("a pod join request is already pending with ID {0}")]
    PodJoinPending(Uuid),
    #[error("pod join request does not exist")]
    PodJoinNotFound,
    #[error("invalid pod join continuation")]
    PodJoinInvalidCursor,
    #[error("invalid project approval selection")]
    InvalidProjectApprovalSelection,
    #[error("pod recipients must be current members")]
    PodRecipientNotMember,
    #[error("a pod handoff requires exactly one other member")]
    PodHandoffRecipient,
    #[error("broadcast cannot include an explicit recipient list")]
    BroadcastWithRecipients,
    #[error("broadcast requires at least one other current member")]
    EmptyBroadcast,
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
    #[serde(default, skip_serializing_if = "Addressing::is_explicit")]
    addressing: Addressing,
}

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Addressing {
    #[default]
    Explicit,
    Broadcast,
}

impl Addressing {
    fn is_explicit(&self) -> bool {
        *self == Self::Explicit
    }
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
    pod: Option<PodAccess>,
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
            pod: None,
        }
    }

    /// Resolve an explicit thread or use the selected pod's thread.
    pub fn work_thread<'a>(
        &'a self,
        thread: Option<&'a Identifier>,
    ) -> Result<&'a Identifier, Error> {
        match (&self.pod, thread) {
            (Some(pod), Some(thread)) if pod.thread() != thread => Err(Error::PodThreadMismatch),
            (Some(pod), _) => Ok(pod.thread()),
            (None, Some(thread)) => Ok(thread),
            (None, None) => Err(Error::ThreadRequired),
        }
    }

    /// Default a pod inbox or claim target to its authenticated actor.
    pub fn pod_actor(&self) -> Option<&Identifier> {
        self.pod.as_ref().map(|pod| &pod.actor)
    }

    pub fn send(&self, thread: &Identifier, request: OutgoingMessage) -> Result<Message, Error> {
        self.check_pod_actor(&request.from)?;
        let intent = AppendIntent {
            thread: thread.clone(),
            from: request.from,
            to: request.to,
            content: MessageContent::Send { body: request.body },
            addressing: Addressing::Explicit,
        };
        let log = self.read_log(thread)?;
        self.append(request.id, intent, log)
    }

    /// Reply to a committed message in the parent's thread.
    pub fn reply(&self, parent: Uuid, request: OutgoingMessage) -> Result<Message, Error> {
        self.reply_with_thread(parent, None, request)
    }

    /// Reply with an optional check against the selected pod's thread.
    pub fn reply_with_thread(
        &self,
        parent: Uuid,
        thread: Option<&Identifier>,
        request: OutgoingMessage,
    ) -> Result<Message, Error> {
        self.check_pod_actor(&request.from)?;
        if let Some(thread) = thread {
            self.pod.as_ref().ok_or(Error::PodRequired)?;
            self.work_thread(Some(thread))?;
        }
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
            addressing: Addressing::Explicit,
        };
        self.append(request.id, intent, log)
    }

    pub fn handoff(
        &self,
        thread: &Identifier,
        stream: &Identifier,
        request: OutgoingMessage,
    ) -> Result<Message, Error> {
        self.check_pod_actor(&request.from)?;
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
            addressing: Addressing::Explicit,
        };
        let log = self.read_log(thread)?;
        self.append(request.id, intent, log)
    }

    /// Append one owner-only handoff for all other current members.
    pub fn handoff_all(
        &self,
        stream: &Identifier,
        request: OutgoingMessage,
    ) -> Result<Message, Error> {
        let content = MessageContent::Handoff {
            body: request.body,
            stream: stream.clone(),
        };
        self.broadcast(request.id, request.from, request.to, content)
    }

    /// Append one owner-only steer message for all other current members.
    pub fn steer(&self, stream: &Identifier, request: OutgoingMessage) -> Result<Message, Error> {
        let content = MessageContent::Steer {
            body: request.body,
            stream: stream.clone(),
        };
        self.broadcast(request.id, request.from, request.to, content)
    }

    fn broadcast(
        &self,
        id: Uuid,
        from: Identifier,
        to: Vec<Identifier>,
        content: MessageContent,
    ) -> Result<Message, Error> {
        let pod = self.pod.as_ref().ok_or(Error::PodRequired)?;
        self.check_pod_actor(&from)?;
        pod.record.require_owner(&pod.actor)?;
        if !to.is_empty() {
            return Err(Error::BroadcastWithRecipients);
        }
        let intent = AppendIntent {
            thread: pod.thread().clone(),
            from,
            to,
            content,
            addressing: Addressing::Broadcast,
        };
        let log = self.read_log(pod.thread())?;
        self.append(id, intent, log)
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
        self.read_inbox(agent, None)
    }

    fn read_inbox(
        &self,
        agent: &Identifier,
        limit: Option<usize>,
    ) -> Result<Vec<InboxEntry>, Error> {
        self.check_pod_actor(agent)?;
        let directory = inbox_directory(agent);
        let order = |entry: &InboxEntry| {
            let message = &entry.message;
            (message.timestamp, message.seq, message.id)
        };
        let mut entries = Vec::new();
        let mut tail = BTreeMap::new();
        for name in self.storage.list(&directory)? {
            let key = format!("{directory}/{name}");
            let entry: InboxEntry = self.require(&key)?;
            validate_inbox_entry(&entry, agent, &key)?;
            self.check_pod_inbox(&entry, &key)?;
            if let Some(limit) = limit {
                tail.insert(order(&entry), entry);
                if tail.len() > limit {
                    tail.pop_first();
                }
            } else {
                entries.push(entry);
            }
        }
        if limit.is_some() {
            return Ok(tail.into_values().collect());
        }
        entries.sort_unstable_by_key(order);
        Ok(entries)
    }

    fn prepare_pod_append(
        &self,
        pod: &PodAccess,
        id: Uuid,
        intent: &mut AppendIntent,
        log: &[Message],
    ) -> Result<(), Error> {
        let key = intent_key(id);
        let reserved = self.read::<AppendIntent>(&key)?.map(|(record, _)| record);
        if log.iter().any(|message| message.id == id) {
            let saved = reserved.ok_or(Error::InconsistentRecord(key))?;
            if !intent.addressing.is_explicit() {
                intent.to.clone_from(&saved.to);
            }
            return if saved == *intent {
                Ok(())
            } else {
                Err(Error::IdConflict(id))
            };
        }
        if !intent.addressing.is_explicit() {
            intent.to = pod.record.recipients_except(&pod.actor);
        }
        if reserved.is_some_and(|saved| saved != *intent) {
            return Err(Error::IdConflict(id));
        }
        if !intent.addressing.is_explicit() && intent.to.is_empty() {
            return Err(Error::EmptyBroadcast);
        }
        if intent.addressing.is_explicit()
            && matches!(&intent.content, MessageContent::Handoff { .. })
            && (intent.to.len() != 1 || intent.to[0] == pod.actor)
        {
            return Err(Error::PodHandoffRecipient);
        }
        if !intent.to.iter().all(|agent| pod.record.is_member(agent)) {
            return Err(Error::PodRecipientNotMember);
        }
        Ok(())
    }

    fn append(
        &self,
        id: Uuid,
        mut intent: AppendIntent,
        mut log: Vec<Message>,
    ) -> Result<Message, Error> {
        if let Some(pod) = &self.pod {
            self.prepare_pod_append(pod, id, &mut intent, &log)?;
        }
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
        self.work_thread(Some(thread))?;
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
            if self
                .pod
                .as_ref()
                .is_some_and(|pod| !pod.record.is_member(agent))
            {
                continue;
            }
            let key = inbox_key(agent, message.id);
            if !self.write(&key, &entry, CREATE)?
                && self.require::<InboxEntry>(&key)?.message != *message
            {
                return Err(Error::InconsistentRecord(key));
            }
        }
        Ok(())
    }

    fn check_pod_inbox(&self, entry: &InboxEntry, key: &str) -> Result<(), Error> {
        if let Some(pod) = &self.pod
            && (&entry.message.thread != pod.thread()
                || entry
                    .lease
                    .as_ref()
                    .and_then(|lease| lease.holder.as_ref())
                    .is_some_and(|holder| holder != &pod.actor)
                || entry
                    .claim_result
                    .as_ref()
                    .is_some_and(|result| result.holder != pod.actor))
        {
            return Err(Error::InconsistentRecord(key.into()));
        }
        Ok(())
    }

    fn check_pod_actor(&self, agent: &Identifier) -> Result<(), Error> {
        if self.pod_actor().is_some_and(|actor| actor != agent) {
            return Err(Error::PodAccessDenied);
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
