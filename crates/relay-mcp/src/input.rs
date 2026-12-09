use std::{borrow::Cow, num::NonZeroU64};

use relay_core::{
    MAX_LEASE_TTL_MINUTES, PodId, PodJoinCursor, PodJoinDenialReason, PodJoinRole, ProjectScope,
};
use relay_schema::Identifier;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer};
use uuid::Uuid;

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct SendInput {
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "PodIdSchema", skip_serializing_if = "Option::is_none")]
    pub pod: Option<PodId>,
    #[schemars(with = "Option<IdentifierSchema>")]
    pub thread: Option<Identifier>,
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
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "PodIdSchema", skip_serializing_if = "Option::is_none")]
    pub pod: Option<PodId>,
    #[schemars(with = "Option<IdentifierSchema>")]
    pub thread: Option<Identifier>,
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
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "PodIdSchema", skip_serializing_if = "Option::is_none")]
    pub pod: Option<PodId>,
    #[schemars(with = "Option<IdentifierSchema>")]
    pub thread: Option<Identifier>,
    #[schemars(with = "IdentifierSchema")]
    pub stream: Identifier,
    /// Sender. Omit when the server has a pinned identity.
    #[schemars(with = "Option<IdentifierSchema>")]
    pub from: Option<Identifier>,
    #[serde(default, deserialize_with = "present")]
    #[schemars(
        with = "Vec<IdentifierSchema>",
        skip_serializing_if = "Option::is_none"
    )]
    pub to: Option<Vec<Identifier>>,
    /// Send to all other members of the selected pod. Owners only.
    #[serde(default)]
    pub all: bool,
    pub id: Option<Uuid>,
    pub body: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct SteerInput {
    #[schemars(with = "PodIdSchema")]
    pub pod: PodId,
    #[schemars(with = "Option<IdentifierSchema>")]
    pub thread: Option<Identifier>,
    #[schemars(with = "IdentifierSchema")]
    pub stream: Identifier,
    #[schemars(with = "Option<IdentifierSchema>")]
    pub from: Option<Identifier>,
    pub id: Option<Uuid>,
    pub body: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct PodInput {
    #[schemars(with = "PodIdSchema")]
    pub pod: PodId,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct PodListInput {
    /// Project selector in PARENT/* form. Omit to list all memberships.
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "ProjectScopeSchema", skip_serializing_if = "Option::is_none")]
    pub scope: Option<ProjectScope>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct PodInboxesInput {
    #[schemars(with = "ProjectScopeSchema")]
    pub scope: ProjectScope,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct PodAgentInput {
    #[schemars(with = "PodIdSchema")]
    pub pod: PodId,
    /// Target agent ID.
    #[schemars(with = "IdentifierSchema")]
    pub agent: Identifier,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct PodJoinInput {
    #[schemars(with = "PodIdSchema")]
    pub pod: PodId,
    /// Client-chosen request UUID. Reuse it when retrying.
    pub id: Uuid,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct PodJoinApproveInput {
    #[schemars(with = "PodIdSchema")]
    pub pod: PodId,
    pub id: Uuid,
    /// Role to grant. Defaults to worker.
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "PodJoinRoleSchema", skip_serializing_if = "Option::is_none")]
    pub role: Option<PodJoinRole>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct PodJoinDenyInput {
    #[schemars(with = "PodIdSchema")]
    pub pod: PodId,
    pub id: Uuid,
    /// Optional explanation for the requester (1–256 UTF-8 bytes, no control characters).
    #[serde(default, deserialize_with = "present")]
    #[schemars(
        with = "String",
        skip_serializing_if = "Option::is_none",
        length(min = 1, max = 256)
    )]
    pub reason: Option<PodJoinDenialReason>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct PodJoinListInput {
    /// Omit to list only your own requests across pods.
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "PodIdSchema", skip_serializing_if = "Option::is_none")]
    pub pod: Option<PodId>,
    /// Pass the previous page's next cursor unchanged.
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "String", skip_serializing_if = "Option::is_none")]
    pub cursor: Option<PodJoinCursor>,
    /// Select owner_pending to list pending requests in pods you own.
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "PodJoinListView", skip_serializing_if = "Option::is_none")]
    pub view: Option<PodJoinListView>,
    /// Narrow owner_pending to one project in PARENT/* form.
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "ProjectScopeSchema", skip_serializing_if = "Option::is_none")]
    pub scope: Option<ProjectScope>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum PodJoinListView {
    OwnerPending,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct PodJoinApproveProjectInput {
    #[schemars(with = "IdentifierSchema")]
    pub parent: PodId,
    /// The exact pod and request UUID pairs reviewed by the parent owner.
    #[schemars(length(min = 1))]
    pub requests: Vec<PodJoinInput>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct InboxInput {
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "PodIdSchema", skip_serializing_if = "Option::is_none")]
    pub pod: Option<PodId>,
    #[schemars(with = "Option<IdentifierSchema>")]
    pub recipient: Option<Identifier>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ThreadInput {
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "PodIdSchema", skip_serializing_if = "Option::is_none")]
    pub pod: Option<PodId>,
    #[schemars(with = "Option<IdentifierSchema>")]
    pub thread: Option<Identifier>,
    pub after: Option<u64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(extend("type" = "object"))]
pub(super) enum ClaimInput {
    /// Acquire a lease. The result includes the fencing epoch.
    Claim {
        #[serde(default, deserialize_with = "present")]
        #[schemars(with = "PodIdSchema", skip_serializing_if = "Option::is_none")]
        pod: Option<PodId>,
        #[schemars(with = "Option<IdentifierSchema>")]
        recipient: Option<Identifier>,
        id: Uuid,
        #[schemars(with = "Option<IdentifierSchema>")]
        claimer: Option<Identifier>,
        /// Duration in whole minutes. Defaults to 15.
        #[schemars(range(min = 1, max = MAX_LEASE_TTL_MINUTES))]
        ttl: Option<u32>,
    },
    /// Extend a live lease at its current epoch.
    Renew {
        #[serde(default, deserialize_with = "present")]
        #[schemars(with = "PodIdSchema", skip_serializing_if = "Option::is_none")]
        pod: Option<PodId>,
        #[schemars(with = "Option<IdentifierSchema>")]
        recipient: Option<Identifier>,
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
        #[serde(default, deserialize_with = "present")]
        #[schemars(with = "PodIdSchema", skip_serializing_if = "Option::is_none")]
        pod: Option<PodId>,
        #[schemars(with = "Option<IdentifierSchema>")]
        recipient: Option<Identifier>,
        id: Uuid,
        #[schemars(with = "Option<IdentifierSchema>")]
        claimer: Option<Identifier>,
        epoch: NonZeroU64,
    },
    /// Record a result under a live lease at its current epoch.
    Write {
        #[serde(default, deserialize_with = "present")]
        #[schemars(with = "PodIdSchema", skip_serializing_if = "Option::is_none")]
        pod: Option<PodId>,
        #[schemars(with = "Option<IdentifierSchema>")]
        recipient: Option<Identifier>,
        id: Uuid,
        #[schemars(with = "Option<IdentifierSchema>")]
        claimer: Option<Identifier>,
        epoch: NonZeroU64,
        body: String,
    },
}

impl ClaimInput {
    pub fn scope(&self) -> (Option<&PodId>, Option<&Identifier>, Option<&Identifier>) {
        match self {
            Self::Claim {
                pod,
                recipient,
                claimer,
                ..
            }
            | Self::Renew {
                pod,
                recipient,
                claimer,
                ..
            }
            | Self::Complete {
                pod,
                recipient,
                claimer,
                ..
            }
            | Self::Write {
                pod,
                recipient,
                claimer,
                ..
            } => (pod.as_ref(), recipient.as_ref(), claimer.as_ref()),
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

struct PodIdSchema;

impl JsonSchema for PodIdSchema {
    fn schema_name() -> Cow<'static, str> {
        "PodId".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "string", "pattern": "^[A-Za-z0-9_-]{1,128}(/[A-Za-z0-9_-]{1,128})?$"})
    }
}

struct ProjectScopeSchema;

impl JsonSchema for ProjectScopeSchema {
    fn schema_name() -> Cow<'static, str> {
        "ProjectScope".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "string", "pattern": r"^[A-Za-z0-9_-]{1,128}/\*$"})
    }
}

struct PodJoinRoleSchema;

impl JsonSchema for PodJoinRoleSchema {
    fn schema_name() -> Cow<'static, str> {
        "PodJoinRole".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "string", "enum": ["worker", "subpod_owner"]})
    }
}
