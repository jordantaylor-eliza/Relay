//! MCP tool adapters for Relay's synchronous storage and core operations.

mod http;
mod input;

pub use http::HttpServer;

use std::sync::Arc;

use relay_core::{Error as CoreError, OutgoingMessage, Relay};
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

use input::{ClaimInput, HandoffInput, InboxInput, ReplyInput, SendInput, ThreadInput};

/// A Relay MCP server with an optional fixed write identity.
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
            let request = outgoing(pin, input.from, input.to, input.id, input.body)?;
            Ok(relay.send(&input.thread, request)?)
        })
        .await
    }

    #[tool(
        description = "Read an agent's inbox, including lease and result state. Omit recipient to read the pinned agent's inbox.",
        input_schema = schema_for_input::<InboxInput>().expect("inbox has an object schema")
    )]
    async fn inbox(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: InboxInput, pin| {
            let recipient = input.recipient.as_ref().or(pin).ok_or_else(|| {
                ToolError("specify recipient or configure a pinned identity".into())
            })?;
            Ok(relay.inbox(recipient)?)
        })
        .await
    }

    #[tool(
        description = "Read messages in thread sequence order, optionally starting strictly after a sequence.",
        input_schema = schema_for_input::<ThreadInput>().expect("thread has an object schema")
    )]
    async fn thread(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: ThreadInput, _pin| {
            Ok(relay.thread(&input.thread, input.after)?)
        })
        .await
    }

    #[tool(
        description = "Append a reply to the parent message's thread and deliver it to the listed inboxes. Reuse id when retrying.",
        input_schema = schema_for_input::<ReplyInput>().expect("reply has an object schema")
    )]
    async fn reply(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: ReplyInput, pin| {
            let request = outgoing(pin, input.from, input.to, input.id, input.body)?;
            Ok(relay.reply(input.parent, request)?)
        })
        .await
    }

    #[tool(
        description = "Append a stream handoff to a thread and deliver it to one or more recipients. Reuse id when retrying.",
        input_schema = schema_for_input::<HandoffInput>().expect("handoff has an object schema")
    )]
    async fn handoff(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: HandoffInput, pin| {
            let request = outgoing(pin, input.from, input.to, input.id, input.body)?;
            Ok(relay.handoff(&input.thread, &input.stream, request)?)
        })
        .await
    }

    #[tool(
        description = "Acquire, renew, or release an inbox lease, or write a result under it. Use the live lease epoch for renew, complete, and write.",
        input_schema = schema_for_input::<ClaimInput>().expect("claim has an object schema")
    )]
    async fn claim(&self, args: JsonObject) -> CallToolResult {
        self.run(args, |relay, input: ClaimInput, pin| {
            let holder = actor(pin, input.claimer(), "claimer")?;
            let output = match &input {
                ClaimInput::Claim {
                    recipient, id, ttl, ..
                } => ClaimOutput::Lease(relay.claim(recipient, *id, holder, *ttl)?),
                ClaimInput::Renew {
                    recipient,
                    id,
                    epoch,
                    ttl,
                    ..
                } => ClaimOutput::Lease(relay.renew(recipient, *id, holder, *epoch, *ttl)?),
                ClaimInput::Complete {
                    recipient,
                    id,
                    epoch,
                    ..
                } => ClaimOutput::Lease(relay.complete(recipient, *id, holder, *epoch)?),
                ClaimInput::Write {
                    recipient,
                    id,
                    epoch,
                    body,
                    ..
                } => ClaimOutput::Result(relay.claim_write(recipient, *id, holder, *epoch, body)?),
            };
            Ok(output)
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
