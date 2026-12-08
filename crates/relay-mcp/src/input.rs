use std::{borrow::Cow, num::NonZeroU64};

use relay_core::MAX_LEASE_TTL_MINUTES;
use relay_schema::Identifier;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::Deserialize;
use uuid::Uuid;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct SendInput {
    #[schemars(with = "IdentifierSchema")]
    pub thread: Identifier,
    /// Sender. Omit when the server has a pinned identity.
    #[schemars(with = "Option<IdentifierSchema>")]
    pub from: Option<Identifier>,
    #[serde(default)]
    #[schemars(with = "Vec<IdentifierSchema>")]
    pub to: Vec<Identifier>,
    pub id: Option<Uuid>,
    pub body: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ReplyInput {
    /// UUID of the committed parent message.
    pub parent: Uuid,
    /// Sender. Omit when the server has a pinned identity.
    #[schemars(with = "Option<IdentifierSchema>")]
    pub from: Option<Identifier>,
    #[serde(default)]
    #[schemars(with = "Vec<IdentifierSchema>")]
    pub to: Vec<Identifier>,
    pub id: Option<Uuid>,
    pub body: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct HandoffInput {
    #[schemars(with = "IdentifierSchema")]
    pub thread: Identifier,
    #[schemars(with = "IdentifierSchema")]
    pub stream: Identifier,
    /// Sender. Omit when the server has a pinned identity.
    #[schemars(with = "Option<IdentifierSchema>")]
    pub from: Option<Identifier>,
    #[schemars(with = "Vec<IdentifierSchema>", length(min = 1))]
    pub to: Vec<Identifier>,
    pub id: Option<Uuid>,
    pub body: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct InboxInput {
    #[schemars(with = "Option<IdentifierSchema>")]
    pub recipient: Option<Identifier>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ThreadInput {
    #[schemars(with = "IdentifierSchema")]
    pub thread: Identifier,
    pub after: Option<u64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(extend("type" = "object"))]
pub(super) enum ClaimInput {
    /// Acquire a lease. The result includes the fencing epoch.
    Claim {
        #[schemars(with = "IdentifierSchema")]
        recipient: Identifier,
        id: Uuid,
        #[schemars(with = "Option<IdentifierSchema>")]
        claimer: Option<Identifier>,
        /// Duration in whole minutes. Defaults to 15.
        #[schemars(range(min = 1, max = MAX_LEASE_TTL_MINUTES))]
        ttl: Option<u32>,
    },
    /// Extend a live lease at its current epoch.
    Renew {
        #[schemars(with = "IdentifierSchema")]
        recipient: Identifier,
        id: Uuid,
        #[schemars(with = "Option<IdentifierSchema>")]
        claimer: Option<Identifier>,
        epoch: NonZeroU64,
        /// Duration in whole minutes. Defaults to 15.
        #[schemars(range(min = 1, max = MAX_LEASE_TTL_MINUTES))]
        ttl: Option<u32>,
    },
    /// Release a live lease at its current epoch.
    Complete {
        #[schemars(with = "IdentifierSchema")]
        recipient: Identifier,
        id: Uuid,
        #[schemars(with = "Option<IdentifierSchema>")]
        claimer: Option<Identifier>,
        epoch: NonZeroU64,
    },
    /// Record a result under a live lease at its current epoch.
    Write {
        #[schemars(with = "IdentifierSchema")]
        recipient: Identifier,
        id: Uuid,
        #[schemars(with = "Option<IdentifierSchema>")]
        claimer: Option<Identifier>,
        epoch: NonZeroU64,
        body: String,
    },
}

impl ClaimInput {
    pub fn claimer(&self) -> Option<&Identifier> {
        match self {
            Self::Claim { claimer, .. }
            | Self::Renew { claimer, .. }
            | Self::Complete { claimer, .. }
            | Self::Write { claimer, .. } => claimer.as_ref(),
        }
    }
}

// The public schema mirrors relay_schema::Identifier, which validates deserialization.
struct IdentifierSchema;

impl JsonSchema for IdentifierSchema {
    fn schema_name() -> Cow<'static, str> {
        "Identifier".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "string", "pattern": "^[A-Za-z0-9_-]{1,128}$"})
    }
}
