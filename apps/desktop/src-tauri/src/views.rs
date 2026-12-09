use relay_schema::{Identifier, Message, MessageContent};
use serde::{Deserialize, Serialize, Serializer};
use time::{UtcDateTime, format_description::well_known::Rfc3339};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(try_from = "String")]
pub struct PodId(String);

impl PodId {
    pub(crate) fn is_parent(&self) -> bool {
        !self.0.contains('/')
    }

    pub(crate) fn is_child_of(&self, parent: &Self) -> bool {
        self.0.split_once('/').is_some_and(|(id, _)| id == parent.0)
    }
}

impl TryFrom<String> for PodId {
    type Error = &'static str;

    fn try_from(id: String) -> Result<Self, Self::Error> {
        let (parent, child) = id
            .split_once('/')
            .map_or((id.as_str(), None), |(parent, child)| (parent, Some(child)));
        if parent.parse::<Identifier>().is_err()
            || child.is_some_and(|part| part.parse::<Identifier>().is_err())
        {
            return Err("invalid pod ID");
        }
        Ok(Self(id))
    }
}

/// A decimal string across IPC. JSON numbers in Relay's MCP responses retain u64 precision in Rust.
#[derive(Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
pub struct ThreadCursor(pub(crate) u64);

impl TryFrom<String> for ThreadCursor {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let seq: u64 = value.parse().map_err(|_| "invalid thread cursor")?;
        if value != seq.to_string() {
            return Err("invalid thread cursor");
        }
        Ok(Self(seq))
    }
}

impl Serialize for ThreadCursor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

pub(crate) fn message_head<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<ThreadCursor>, D::Error> {
    Option::<u64>::deserialize(deserializer).map(|head| head.map(ThreadCursor))
}

#[derive(Deserialize, Serialize)]
pub struct Roster {
    pub id: PodId,
    pub owner: Identifier,
    pub workers: Vec<Worker>,
    #[serde(default)]
    pub delegated_owners: Vec<Identifier>,
}

#[derive(Deserialize, Serialize)]
pub struct Worker {
    pub agent: Identifier,
    pub state: WorkerState,
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WorkerState {
    Active,
    Revoked,
}

#[derive(Serialize)]
pub struct ThreadMessage {
    id: String,
    seq: ThreadCursor,
    #[serde(serialize_with = "timestamp")]
    timestamp: UtcDateTime,
    from: Identifier,
    content: MessageContent,
}

impl From<Message> for ThreadMessage {
    fn from(message: Message) -> Self {
        Self {
            id: message.id.to_string(),
            seq: ThreadCursor(message.seq),
            timestamp: message.timestamp,
            from: message.from,
            content: message.content,
        }
    }
}

fn timestamp<S: Serializer>(value: &UtcDateTime, serializer: S) -> Result<S::Ok, S::Error> {
    let value = value.format(&Rfc3339).map_err(serde::ser::Error::custom)?;
    serializer.serialize_str(&value)
}
