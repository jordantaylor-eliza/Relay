use relay_schema::{ClaimResult, Identifier, InboxEntry, Lease, Message, MessageContent};
use serde::{Deserialize, Serialize, Serializer};
use time::{UtcDateTime, format_description::well_known::Rfc3339};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(try_from = "String")]
pub struct PodId(String);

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

#[derive(Deserialize, Serialize)]
pub struct Roster {
    pub id: PodId,
    pub owner: Identifier,
    pub workers: Vec<Worker>,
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxItem {
    message: ThreadMessage,
    lease: Option<LeaseView>,
    last_result: Option<ResultView>,
}

impl InboxItem {
    pub(crate) fn new(entry: InboxEntry, now: UtcDateTime) -> Self {
        Self {
            message: entry.message.into(),
            lease: entry.lease.map(|lease| LeaseView::new(lease, now)),
            last_result: entry.claim_result.map(ResultView::from),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LeaseView {
    holder: Option<Identifier>,
    #[serde(serialize_with = "timestamp")]
    expires_at: UtcDateTime,
    state: LeaseState,
}

impl LeaseView {
    fn new(lease: Lease, now: UtcDateTime) -> Self {
        let state = if lease.holder.is_none() {
            LeaseState::Released
        } else if lease.expires_at <= now {
            LeaseState::Expired
        } else {
            LeaseState::Active
        };
        Self {
            holder: lease.holder,
            expires_at: lease.expires_at,
            state,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum LeaseState {
    Active,
    Expired,
    Released,
}

#[derive(Serialize)]
struct ResultView {
    holder: Identifier,
    body: String,
}

impl From<ClaimResult> for ResultView {
    fn from(result: ClaimResult) -> Self {
        Self {
            holder: result.holder,
            body: result.body,
        }
    }
}

fn timestamp<S: Serializer>(value: &UtcDateTime, serializer: S) -> Result<S::Ok, S::Error> {
    let value = value.format(&Rfc3339).map_err(serde::ser::Error::custom)?;
    serializer.serialize_str(&value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // Ticket 16 AC 2, unit
    #[test]
    fn lease_expires_at_its_deadline() {
        let lease: Lease = serde_json::from_value(json!({
            "holder": "worker", "expiresAt": "2026-12-07T00:00:00Z", "epoch": 1
        }))
        .unwrap();
        let deadline = lease.expires_at;
        let view = serde_json::to_value(LeaseView::new(lease, deadline)).unwrap();
        assert_eq!(
            view,
            json!({
                "holder": "worker", "expiresAt": "2026-12-07T00:00:00Z", "state": "expired"
            })
        );
    }
}
