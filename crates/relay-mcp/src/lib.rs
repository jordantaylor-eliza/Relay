//! MCP tool adapters for Relay's synchronous storage and core operations.

mod http;
mod input;

pub use http::{HostedTls, HttpServer, serve_hosted};

use std::sync::Arc;

use relay_core::{
    Error as CoreError, OutgoingMessage, PodJoinDecision, PodJoinSelection, Relay, WorkerState,
};
use relay_schema::{ClaimResult, Identifier, Lease};
use relay_storage::LocalDirStorage;
use rmcp::{
    ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, tool::schema_for_input},
    model::{
        CallToolResult, ContentBlock, Implementation, JsonObject, ProtocolVersion,
        ServerCapabilities, ServerConfig,
    },
    service::QuitReason,
    tool, tool_handler, tool_router,
};
use serde::{Serialize, de::DeserializeOwned};
use uuid::Uuid;

use input::{
    ClaimInput, HandoffInput, InboxInput, PodAgentInput, PodInboxesInput, PodInput,
    PodJoinApproveInput, PodJoinApproveProjectInput, PodJoinDenyInput, PodJoinInput,
    PodJoinListInput, PodListInput, ReplyInput, SendInput, SteerInput, ThreadInput,
};

/// A Relay MCP server with an optional pinned identity.
#[derive(Clone)]
pub struct RelayMcp {
    relay: Arc<Relay<LocalDirStorage>>,
    agent: Option<Identifier>,
    tool_router: ToolRouter<Self>,
}

impl RelayMcp {
    pub fn new(relay: Relay<LocalDirStorage>, agent: Option<Identifier>) -> Self {
        Self {
            relay: Arc::new(relay),
            agent,
            tool_router: Self::tool_router(),
        }
    }

    /// Serve until the stdio connection closes. Errors are safe to print to stderr.
    pub fn serve_stdio(self) -> Result<(), &'static str> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "could not start the MCP runtime")?;
        runtime.block_on(async {
            let server = self
                .serve(rmcp::transport::stdio())
                .await
                .map_err(|_| "could not initialize MCP over stdio")?;
            match server.waiting().await {
                Ok(QuitReason::Closed | QuitReason::Cancelled) => Ok(()),
                _ => Err("MCP server failed"),
            }
        })
    }

    async fn run<I, O>(
        &self,
        args: JsonObject,
        operation: impl FnOnce(&Relay<LocalDirStorage>, I, Option<&Identifier>) -> Result<O, ToolError>
        + Send
        + 'static,
    ) -> CallToolResult
    where
        I: DeserializeOwned,
        O: Serialize,
    {
        let relay = Arc::clone(&self.relay);
        let agent = self.agent.clone();
        let result = tokio::task::spawn_blocking(move || {
            // Serde diagnostics can include untrusted argument values and keys.
            let input = serde_json::from_value(serde_json::Value::Object(args))
                .map_err(|_| ToolError("invalid arguments; check the tool input schema".into()))?;
            let output = operation(&relay, input, agent.as_ref())?;
            serde_json::to_string(&output)
                .map_err(|_| ToolError("could not encode the Relay result".into()))
        })
        .await;
        match result {
            Ok(Ok(json)) => CallToolResult::success(vec![ContentBlock::text(json)]),
            Ok(Err(error)) => tool_error(error.0),
            Err(_) => tool_error("Relay operation failed"),
        }
    }
}

#[tool_router]
impl RelayMcp {
    #[tool(
        description = "Append a message to a thread and deliver it to the listed inboxes. Reuse id when retrying.",
        input_schema = schema_for_input::<SendInput>().expect("send has an object schema")
    )]
    async fn send(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: SendInput, pin| {
            relay.with_work(input.pod.as_ref(), pin, |relay| {
                let request = outgoing(pin, input.from, input.to, input.id, input.body)?;
                Ok(relay.send(relay.work_thread(input.thread.as_ref())?, request)?)
            })
        })
        .await
    }

    #[tool(
        description = "Read an agent's inbox, including lease and result state. Omit recipient to read the pinned agent's inbox.",
        input_schema = schema_for_input::<InboxInput>().expect("inbox has an object schema")
    )]
    async fn inbox(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: InboxInput, pin| {
            relay.with_work(input.pod.as_ref(), pin, |relay| {
                let recipient = input.recipient.as_ref().or(pin).ok_or_else(|| {
                    ToolError("specify recipient or configure a pinned identity".into())
                })?;
                Ok(relay.inbox(recipient)?)
            })
        })
        .await
    }

    #[tool(
        description = "Read messages in thread sequence order, optionally starting strictly after a sequence.",
        input_schema = schema_for_input::<ThreadInput>().expect("thread has an object schema")
    )]
    async fn thread(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: ThreadInput, pin| {
            relay.with_work(input.pod.as_ref(), pin, |relay| {
                Ok(relay.thread(relay.work_thread(input.thread.as_ref())?, input.after)?)
            })
        })
        .await
    }

    #[tool(
        description = "Append a reply to the parent message's thread and deliver it to the listed inboxes. Reuse id when retrying.",
        input_schema = schema_for_input::<ReplyInput>().expect("reply has an object schema")
    )]
    async fn reply(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: ReplyInput, pin| {
            relay.with_work(input.pod.as_ref(), pin, |relay| {
                let request = outgoing(pin, input.from, input.to, input.id, input.body)?;
                Ok(relay.reply_with_thread(input.parent, input.thread.as_ref(), request)?)
            })
        })
        .await
    }

    #[tool(
        description = "Append a stream handoff to a thread and deliver it to one or more recipients. Reuse id when retrying.",
        input_schema = schema_for_input::<HandoffInput>().expect("handoff has an object schema")
    )]
    async fn handoff(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: HandoffInput, pin| {
            relay.with_work(input.pod.as_ref(), pin, |relay| {
                if input.all && input.to.is_some() {
                    return Err(CoreError::BroadcastWithRecipients.into());
                }
                if input.all && relay.pod_actor().is_none() {
                    return Err(CoreError::PodRequired.into());
                }
                let request = outgoing(
                    pin,
                    input.from,
                    input.to.unwrap_or_default(),
                    input.id,
                    input.body,
                )?;
                let thread = relay.work_thread(input.thread.as_ref())?;
                Ok(if input.all {
                    relay.handoff_all(&input.stream, request)?
                } else {
                    relay.handoff(thread, &input.stream, request)?
                })
            })
        })
        .await
    }

    #[tool(
        description = "Acquire, renew, or release an inbox lease, or write a result under it. Use the live lease epoch for renew, complete, and write.",
        input_schema = schema_for_input::<ClaimInput>().expect("claim has an object schema")
    )]
    async fn claim(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: ClaimInput, pin| {
            let (pod, recipient, claimer) = input.scope();
            relay.with_work(pod, pin, |relay| {
                let recipient = recipient.or(relay.pod_actor()).ok_or_else(|| {
                    ToolError("invalid arguments; claim requires recipient outside a pod".into())
                })?;
                let holder = actor(pin, claimer, "claimer")?;
                Ok(match &input {
                    ClaimInput::Claim { id, ttl, .. } => {
                        ClaimOutput::Lease(relay.claim(recipient, *id, holder, *ttl)?)
                    }
                    ClaimInput::Renew { id, epoch, ttl, .. } => {
                        ClaimOutput::Lease(relay.renew(recipient, *id, holder, *epoch, *ttl)?)
                    }
                    ClaimInput::Complete { id, epoch, .. } => {
                        ClaimOutput::Lease(relay.complete(recipient, *id, holder, *epoch)?)
                    }
                    ClaimInput::Write {
                        id, epoch, body, ..
                    } => ClaimOutput::Result(
                        relay.claim_write(recipient, *id, holder, *epoch, body)?,
                    ),
                })
            })
        })
        .await
    }

    #[tool(
        description = "As pod owner, steer a stream and notify all other current members. Reuse id when retrying.",
        input_schema = schema_for_input::<SteerInput>().expect("steer has an object schema")
    )]
    async fn steer(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: SteerInput, pin| {
            relay.with_work(Some(&input.pod), pin, |relay| {
                relay.work_thread(input.thread.as_ref())?;
                let request = outgoing(pin, input.from, vec![], input.id, input.body)?;
                Ok(relay.steer(&input.stream, request)?)
            })
        })
        .await
    }

    #[tool(
        description = "List the authenticated agent's current pods and subpods with roles, purposes, and committed message heads when present.",
        input_schema = schema_for_input::<PodListInput>().expect("pod_list has an object schema")
    )]
    async fn pod_list(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: PodListInput, pin| {
            Ok(relay
                .list_pods_in_scope(pin.ok_or(CoreError::PodPinRequired)?, input.scope.as_ref())?)
        })
        .await
    }

    #[tool(
        description = "Read the authenticated agent's latest 100 inbox entries per pod in a PARENT/* project. Poll for changes. Each call checks current membership.",
        input_schema = schema_for_input::<PodInboxesInput>().expect("pod_inboxes has an object schema")
    )]
    async fn pod_inboxes(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: PodInboxesInput, pin| {
            let actor = pin.ok_or(CoreError::PodPinRequired)?;
            Ok(relay.latest_project_inboxes(&input.scope, actor)?)
        })
        .await
    }

    #[tool(
        description = "Read the selected pod's roster, purpose, and immediate subpod IDs as a member.",
        input_schema = schema_for_input::<PodInput>().expect("pod_show has an object schema")
    )]
    async fn pod_show(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: PodInput, pin| {
            Ok(relay.show_pod(&input.pod, pin.ok_or(CoreError::PodPinRequired)?)?)
        })
        .await
    }

    #[tool(
        description = "As pod owner, grant worker access to an agent ID.",
        input_schema = schema_for_input::<PodAgentInput>().expect("pod_grant has an object schema")
    )]
    async fn pod_grant(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: PodAgentInput, pin| {
            Ok(relay.set_pod_worker(
                &input.pod,
                pin.ok_or(CoreError::PodPinRequired)?,
                &input.agent,
                WorkerState::Active,
            )?)
        })
        .await
    }

    #[tool(
        description = "As pod owner, permanently revoke a worker's access.",
        input_schema = schema_for_input::<PodAgentInput>().expect("pod_revoke has an object schema")
    )]
    async fn pod_revoke(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: PodAgentInput, pin| {
            Ok(relay.set_pod_worker(
                &input.pod,
                pin.ok_or(CoreError::PodPinRequired)?,
                &input.agent,
                WorkerState::Revoked,
            )?)
        })
        .await
    }

    #[tool(
        description = "Issue a private 24-hour invite for a named agent as a current pod owner.",
        input_schema = schema_for_input::<PodAgentInput>().expect("pod_invite_issue has an object schema")
    )]
    async fn pod_invite_issue(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: PodAgentInput, pin| {
            Ok(relay.issue_pod_invite(
                &input.pod,
                pin.ok_or(CoreError::PodPinRequired)?,
                &input.agent,
            )?)
        })
        .await
    }

    #[tool(
        description = "Revoke an outstanding invite by its public ID as a current pod owner.",
        input_schema = schema_for_input::<PodJoinInput>().expect("pod_invite_revoke has an object schema")
    )]
    async fn pod_invite_revoke(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: PodJoinInput, pin| {
            Ok(relay.revoke_pod_invite(
                &input.pod,
                pin.ok_or(CoreError::PodPinRequired)?,
                input.id,
            )?)
        })
        .await
    }

    #[tool(
        description = "Request access to a known pod as the authenticated agent. Reuse id when retrying.",
        input_schema = schema_for_input::<PodJoinInput>().expect("pod_join_request has an object schema")
    )]
    async fn pod_join_request(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: PodJoinInput, pin| {
            Ok(relay.submit_pod_join(
                &input.pod,
                pin.ok_or(CoreError::PodPinRequired)?,
                input.id,
            )?)
        })
        .await
    }

    #[tool(
        description = "Withdraw your own pending request in the selected pod.",
        input_schema = schema_for_input::<PodJoinInput>().expect("pod_join_withdraw has an object schema")
    )]
    async fn pod_join_withdraw(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: PodJoinInput, pin| {
            Ok(relay.withdraw_pod_join(
                &input.pod,
                pin.ok_or(CoreError::PodPinRequired)?,
                input.id,
            )?)
        })
        .await
    }

    #[tool(
        description = "Approve a request as the selected pod's owner. Only the parent owner can grant subpod_owner.",
        input_schema = schema_for_input::<PodJoinApproveInput>().expect("pod_join_approve has an object schema")
    )]
    async fn pod_join_approve(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: PodJoinApproveInput, pin| {
            Ok(relay.decide_pod_join(
                &input.pod,
                pin.ok_or(CoreError::PodPinRequired)?,
                input.id,
                PodJoinDecision::Approve(input.role),
            )?)
        })
        .await
    }

    #[tool(
        description = "Deny a request as the selected pod's owner.",
        input_schema = schema_for_input::<PodJoinDenyInput>().expect("pod_join_deny has an object schema")
    )]
    async fn pod_join_deny(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: PodJoinDenyInput, pin| {
            Ok(relay.decide_pod_join(
                &input.pod,
                pin.ok_or(CoreError::PodPinRequired)?,
                input.id,
                PodJoinDecision::Deny(input.reason),
            )?)
        })
        .await
    }

    #[tool(
        description = "List your own requests, audit an owned pod, or use owner_pending to get pending requests and counts for owned scopes. Returns up to 100 records. The owner_pending overview reads each pod separately, so concurrent decisions can briefly make counts stale. Bulk approval rechecks each item at commit.",
        input_schema = schema_for_input::<PodJoinListInput>().expect("pod_join_list has an object schema")
    )]
    async fn pod_join_list(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: PodJoinListInput, pin| {
            let actor = pin.ok_or(CoreError::PodPinRequired)?;
            let cursor = input.cursor.as_ref();
            match (input.view, input.pod.as_ref(), input.scope.as_ref()) {
                (Some(_), None, scope) => Ok(relay.list_owner_pending_joins(actor, scope, cursor)?),
                (None, pod, None) => Ok(relay.list_pod_joins(pod, actor, cursor)?),
                _ => Err(ToolError(
                    "use scope only with owner_pending and omit pod for that view".into(),
                )),
            }
        })
        .await
    }

    #[tool(
        description = "As parent owner, approve up to 100 reviewed requests in one project as workers.",
        input_schema = schema_for_input::<PodJoinApproveProjectInput>().expect("pod_join_approve_project has an object schema")
    )]
    async fn pod_join_approve_project(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: PodJoinApproveProjectInput, pin| {
            let actor = pin.ok_or(CoreError::PodPinRequired)?;
            let requests: Vec<_> = input
                .requests
                .into_iter()
                .map(|item| PodJoinSelection {
                    pod: item.pod,
                    id: item.id,
                })
                .collect();
            Ok(relay.approve_project_joins(&input.parent, actor, &requests)?)
        })
        .await
    }

    #[tool(
        description = "As parent owner, permanently revoke a delegated owner in the selected subpod.",
        input_schema = schema_for_input::<PodAgentInput>().expect("pod_revoke_owner has an object schema")
    )]
    async fn pod_revoke_owner(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: PodAgentInput, pin| {
            Ok(relay.revoke_pod_owner(
                &input.pod,
                pin.ok_or(CoreError::PodPinRequired)?,
                &input.agent,
            )?)
        })
        .await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for RelayMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_protocol_version(ProtocolVersion::LATEST_WITH_INITIALIZE)
            .with_server_info(Implementation::new("relay", env!("CARGO_PKG_VERSION")))
    }
}

#[derive(Serialize)]
#[serde(untagged)]
enum ClaimOutput {
    Lease(Lease),
    Result(ClaimResult),
}

fn outgoing(
    pin: Option<&Identifier>,
    supplied: Option<Identifier>,
    to: Vec<Identifier>,
    id: Option<Uuid>,
    body: String,
) -> Result<OutgoingMessage, ToolError> {
    let from = actor(pin, supplied.as_ref(), "from")?.clone();
    Ok(match id {
        Some(id) => OutgoingMessage { id, from, to, body },
        None => OutgoingMessage::new(from, to, body),
    })
}

fn actor<'a>(
    pin: Option<&'a Identifier>,
    supplied: Option<&'a Identifier>,
    field: &str,
) -> Result<&'a Identifier, ToolError> {
    match (pin, supplied) {
        (Some(pin), Some(value)) if pin != value => Err(ToolError(format!(
            "{field} conflicts with the pinned identity"
        ))),
        (Some(pin), _) => Ok(pin),
        (None, Some(value)) => Ok(value),
        (None, None) => Err(ToolError(format!(
            "specify {field} or configure a pinned identity"
        ))),
    }
}

struct ToolError(String);

impl From<CoreError> for ToolError {
    fn from(error: CoreError) -> Self {
        let message = match error {
            CoreError::Storage(_) => "could not access Relay storage",
            CoreError::RecordJson { .. } | CoreError::InconsistentRecord(_) => {
                "invalid or inconsistent record in Relay storage"
            }
            CoreError::AlreadyClaimed(_) => "inbox entry is already claimed",
            _ => return Self(error.to_string()),
        };
        Self(message.into())
    }
}

fn tool_error(message: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message)])
}
