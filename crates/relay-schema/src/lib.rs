//! Pass-one records for the Relay wire and disk formats.

use std::{fmt, num::NonZeroU64, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de, ser};
use time::UtcDateTime;
use uuid::Uuid;

/// A single thread, agent, or stream identifier.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Identifier(String);

impl Identifier {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Identifier {
    type Error = ValidationError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.is_empty()
            || value.len() > 128
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        {
            return Err(ValidationError::InvalidIdentifier);
        }
        Ok(Self(value))
    }
}

impl FromStr for Identifier {
    type Err = ValidationError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::try_from(value.to_owned())
    }
}

impl fmt::Display for Identifier {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValidationError {
    InvalidIdentifier,
    HandoffWithoutRecipient,
}

impl fmt::Display for ValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidIdentifier => {
                formatter.write_str("identifier must match [A-Za-z0-9_-]{1,128}")
            }
            Self::HandoffWithoutRecipient => {
                formatter.write_str("handoff requires at least one recipient")
            }
        }
    }
}

impl std::error::Error for ValidationError {}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum MessageContent {
    Send {
        body: String,
    },
    Reply {
        body: String,
        #[serde(rename = "replyTo")]
        reply_to: Uuid,
    },
    Handoff {
        body: String,
        stream: Identifier,
    },
    Steer {
        body: String,
        stream: Identifier,
    },
    Status {
        body: String,
        stream: Identifier,
    },
    Done {
        body: String,
        stream: Identifier,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Message {
    pub id: Uuid,
    pub thread: Identifier,
    pub seq: u64,
    pub timestamp: UtcDateTime,
    pub from: Identifier,
    pub to: Vec<Identifier>,
    pub content: MessageContent,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Message", deny_unknown_fields)]
struct MessageFields {
    id: Uuid,
    thread: Identifier,
    seq: u64,
    #[serde(with = "utc_timestamp")]
    timestamp: UtcDateTime,
    from: Identifier,
    to: Vec<Identifier>,
    content: MessageContent,
}

impl Message {
    /// Checks the constraint that spans the content and recipient fields.
    pub fn validate(&self) -> Result<(), ValidationError> {
        if matches!(self.content, MessageContent::Handoff { .. }) && self.to.is_empty() {
            return Err(ValidationError::HandoffWithoutRecipient);
        }
        Ok(())
    }
}

impl Serialize for Message {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.validate().map_err(ser::Error::custom)?;
        MessageFields::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Message {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let message = MessageFields::deserialize(deserializer)?;
        message.validate().map_err(de::Error::custom)?;
        Ok(message)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Lease {
    /// A released lease retains its epoch and expiry and has no holder.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub holder: Option<Identifier>,
    #[serde(with = "utc_timestamp")]
    pub expires_at: UtcDateTime,
    pub epoch: NonZeroU64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaimResult {
    pub holder: Identifier,
    pub epoch: NonZeroU64,
    pub body: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InboxEntry {
    pub message: Message,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lease: Option<Lease>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claim_result: Option<ClaimResult>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThreadMeta {
    pub thread: Identifier,
    pub last_seq: u64,
    #[serde(with = "utc_timestamp")]
    pub updated_at: UtcDateTime,
}

/// Serde adapter for Relay's canonical RFC 3339 UTC timestamps.
pub mod utc_timestamp {
    use super::{Deserialize, Deserializer, Serializer, UtcDateTime, de, ser};
    use time::format_description::well_known::Rfc3339;

    pub fn serialize<S: Serializer>(value: &UtcDateTime, serializer: S) -> Result<S::Ok, S::Error> {
        let text = value.format(&Rfc3339).map_err(ser::Error::custom)?;
        serializer.serialize_str(&text)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<UtcDateTime, D::Error> {
        let text = String::deserialize(deserializer)?;
        let value = UtcDateTime::parse(&text, &Rfc3339).map_err(de::Error::custom)?;
        let canonical = value.format(&Rfc3339).map_err(de::Error::custom)?;
        if text != canonical {
            return Err(de::Error::custom(
                "expected a canonical RFC 3339 UTC timestamp",
            ));
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests;
