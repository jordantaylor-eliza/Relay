use std::{ffi::OsString, net::IpAddr, num::NonZeroU64, path::PathBuf, str::FromStr};

use clap::{Args, Parser, Subcommand, value_parser};
use relay_core::{
    DEFAULT_LEASE_TTL_MINUTES, MAX_LEASE_TTL_MINUTES, PodId, PodJoinCursor, PodJoinDenialReason,
    PodJoinRole, PodJoinSelection, PodPurpose, ProjectScope,
};
use relay_schema::{Identifier, ValidationError};
use uuid::Uuid;

#[derive(Parser)]
#[command(
    name = "relay",
    version,
    about = "Share messages and coordinate inbox work"
)]
pub(crate) struct Cli {
    /// Local storage directory. Defaults to RELAY_ROOT.
    #[arg(long, global = true, value_name = "DIR")]
    pub root: Option<PathBuf>,

    /// Pin the agent identity. Must agree with RELAY_AGENT if both are set.
    #[arg(long, value_name = "AGENT")]
    pub agent: Option<Identifier>,

    /// Select NAME or PARENT/CHILD. For inbox only, use 'PARENT/*' for a project.
    #[arg(long, value_name = "POD")]
    pub pod: Option<PodSelector>,

    /// Write a JSON result to stdout.
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Clone)]
pub(crate) enum PodSelector {
    Exact(PodId),
    Project(ProjectScope),
}

impl FromStr for PodSelector {
    type Err = ValidationError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value
            .parse()
            .map(Self::Exact)
            .or_else(|_| value.parse().map(Self::Project))
    }
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Prepare an empty private workspace for the pinned local identity.
    Init,
    /// Request access to a pod over HTTPS. Supply the bearer or invite on stdin.
    Join {
        /// Exact pod ID.
        pod: PodId,
        /// Reuse this request UUID to retrieve its current state.
        #[arg(long, value_name = "UUID")]
        id: Uuid,
        /// Relay Streamable HTTP endpoint.
        #[arg(long, value_name = "HTTPS_URL")]
        endpoint: String,
        /// Redeem an invite on stdin instead of using a regular bearer.
        #[arg(long)]
        invite: bool,
        #[command(flatten)]
        pin: SpkiPin,
    },
    /// Update a managed macOS preview installation.
    Update,
    /// Append a message to a thread.
    Send {
        /// Thread to append to. Defaults to the selected pod's thread.
        #[arg(long)]
        thread: Option<Identifier>,
        #[command(flatten)]
        message: MessageArgs,
    },
    /// Read an agent's current inbox.
    Inbox {
        /// Inbox owner. Defaults to the pinned identity.
        #[arg(long)]
        recipient: Option<Identifier>,
        /// Poll the selected project's inboxes for changes.
        #[arg(long)]
        watch: bool,
    },
    /// Read a thread in sequence order.
    Thread {
        /// Thread to read.
        #[arg(long)]
        thread: Option<Identifier>,
        /// Return messages strictly after this sequence number.
        #[arg(long, value_name = "SEQ")]
        after: Option<u64>,
    },
    /// Append a reply to the parent message's thread.
    Reply {
        /// UUID of the message to reply to.
        #[arg(long, value_name = "UUID")]
        parent: Uuid,
        /// Optional check against the selected pod's thread.
        #[arg(long)]
        thread: Option<Identifier>,
        #[command(flatten)]
        message: MessageArgs,
    },
    /// Append a stream handoff to a thread.
    Handoff {
        /// Thread to append to. Defaults to the selected pod's thread.
        #[arg(long)]
        thread: Option<Identifier>,
        /// Stream to hand off.
        #[arg(long)]
        stream: Identifier,
        /// Deliver to all other members of the selected pod. Owners only.
        #[arg(long, conflicts_with = "to")]
        all: bool,
        #[command(flatten)]
        message: MessageArgs,
    },
    /// Steer a pod stream as its owner and notify all other members.
    Steer {
        /// Optional check against the selected pod's thread.
        #[arg(long)]
        thread: Option<Identifier>,
        #[arg(long)]
        stream: Identifier,
        #[command(flatten)]
        message: MessageArgs,
    },
    /// Acquire a lease on an inbox entry, or act on a lease you hold.
    Claim(Claim),
    /// Create a pod, inspect its roster, or manage access.
    #[command(subcommand)]
    Pod(PodAction),
    /// Serve Relay tools over MCP (stdio by default).
    Mcp(McpArgs),
    #[command(external_subcommand)]
    External(Vec<OsString>),
}

#[derive(Subcommand)]
pub(crate) enum PodAction {
    /// List the pinned agent's pods. Use 'PARENT/*' to select a project.
    List { scope: Option<ProjectScope> },
    /// Create NAME or PARENT/CHILD as the pinned owner.
    Create {
        /// Top-level name or subpod path (e.g. relay/frontend or relay/outcome-a).
        #[arg(value_name = "POD")]
        id: PodId,

        /// Optional descriptive text (1–256 UTF-8 bytes, no control characters).
        #[arg(long, value_name = "TEXT")]
        purpose: Option<PodPurpose>,
    },
    /// Show the roster, purpose, and subpods of the pod selected by --pod.
    Show,
    /// Grant worker access to the selected pod. Owners only.
    Grant { agent: Identifier },
    /// Permanently revoke worker access to the selected pod. Owners only.
    Revoke { agent: Identifier },
    /// Permanently revoke a delegated owner. Parent owner only.
    RevokeOwner { agent: Identifier },
    /// Request, review, or withdraw requests for pod access.
    #[command(subcommand)]
    Join(PodJoinAction),
    /// Issue or revoke a private invitation to the selected pod.
    #[command(subcommand)]
    Invite(PodInviteAction),
}

#[derive(Subcommand)]
pub(crate) enum PodInviteAction {
    /// Issue an invite for one agent. Treat stdout as a secret.
    Issue { agent: Identifier },
    /// Revoke an outstanding invite by its public UUID.
    Revoke { id: Uuid },
}

#[derive(Subcommand)]
pub(crate) enum PodJoinAction {
    /// Request access to the selected pod.
    Request {
        /// Client-chosen request UUID. Reuse it when retrying.
        #[arg(long, value_name = "UUID")]
        id: Uuid,
    },
    /// Withdraw your own pending request.
    Withdraw { id: Uuid },
    /// Approve a request in the selected pod. Owners only.
    Approve {
        id: Uuid,
        /// Role to grant. Defaults to worker.
        #[arg(long, value_name = "worker|subpod_owner")]
        role: Option<PodJoinRole>,
    },
    /// Approve reviewed requests as workers in the selected project. Parent owner only.
    ApproveProject {
        /// Reviewed pod and request UUID. Repeat for each approval.
        #[arg(long = "request", required = true, value_name = "POD=UUID")]
        requests: Vec<PodJoinSelection>,
    },
    /// Deny a request in the selected pod. Owners only.
    Deny {
        id: Uuid,
        /// Optional explanation for the requester (1–256 UTF-8 bytes).
        #[arg(long, value_name = "TEXT")]
        reason: Option<PodJoinDenialReason>,
    },
    /// List your requests, a pod's audit, or pending requests you can review.
    List {
        /// Continue from the previous page's next cursor.
        #[arg(long)]
        cursor: Option<PodJoinCursor>,
        /// List pending requests in all pods you currently own.
        #[arg(long)]
        owner_pending: bool,
        /// Limit the owner queue to one project.
        #[arg(long, requires = "owner_pending", value_name = "PARENT/*")]
        scope: Option<ProjectScope>,
    },
}

#[derive(Args)]
#[command(group(clap::ArgGroup::new("http_listener").args(["http", "hosted"])))]
pub(crate) struct McpArgs {
    /// Bridge stdio to a verified Relay Streamable HTTP endpoint.
    #[arg(
        long,
        conflicts_with = "http_listener",
        requires = "bearer_file",
        value_name = "HTTPS_URL"
    )]
    pub connect: Option<String>,

    /// Read the bearer from this user-owned 0600 file.
    #[arg(long, requires = "connect", value_name = "FILE")]
    pub bearer_file: Option<PathBuf>,

    #[command(flatten)]
    pub pin: SpkiPin,

    /// Use Streamable HTTP at /mcp.
    #[arg(long, requires = "token_file")]
    pub http: bool,

    /// Serve the hosted MCP endpoint over TLS. Requires hosted authentication to serve tools.
    #[arg(long, requires = "hostname", conflicts_with = "token_file")]
    pub hosted: bool,

    /// Public DNS name used for the hosted Host and Origin checks.
    #[arg(long, requires = "hosted", value_name = "HOST")]
    pub hostname: Option<String>,

    /// Generate an in-memory certificate for HTTPS behind the hosted load balancer.
    #[arg(long, requires = "hosted", conflicts_with_all = ["tls_cert", "tls_key"])]
    pub tls_self_signed: bool,

    /// IP address to listen on. Non-loopback addresses require TLS.
    #[arg(long, requires = "http_listener", default_value = "127.0.0.1")]
    pub bind: IpAddr,

    /// TCP port. Use 0 to let the OS assign one.
    #[arg(long, requires = "http_listener", default_value_t = 3000)]
    pub port: u16,

    /// Private file containing SHA-512 token digests and their agent IDs.
    #[arg(long, requires = "http", value_name = "FILE")]
    pub token_file: Option<PathBuf>,

    /// PEM certificate chain for native TLS.
    #[arg(long, requires_all = ["http_listener", "tls_key"], value_name = "FILE")]
    pub tls_cert: Option<PathBuf>,

    /// PEM private key for native TLS.
    #[arg(long, requires_all = ["http_listener", "tls_cert"], value_name = "FILE")]
    pub tls_key: Option<PathBuf>,

    /// Additional HTTP Host name or authority to accept. Repeat as needed.
    #[arg(long, requires = "http", value_name = "HOST[:PORT]")]
    pub allow_host: Vec<String>,

    /// Trust this TLS proxy peer to overwrite X-Forwarded-For with a single client IP.
    #[arg(long, requires_all = ["http", "tls_cert"], value_name = "IP")]
    pub invite_trusted_proxy: Option<IpAddr>,

    #[arg(long, hide = true, requires_all = ["http", "tls_cert"], conflicts_with_all = ["allow_host", "invite_trusted_proxy"])]
    pub app_managed: bool,
}

#[derive(Args)]
pub(crate) struct SpkiPin {
    /// SHA-512 digest of the endpoint certificate's DER-encoded SPKI.
    #[arg(long, conflicts_with = "spki_sha512_file", value_name = "HEX")]
    pub spki_sha512: Option<String>,

    /// Read the SHA-512 SPKI digest from a trusted file.
    #[arg(long, value_name = "FILE")]
    pub spki_sha512_file: Option<PathBuf>,
}

#[derive(Args)]
pub(crate) struct MessageArgs {
    /// Sender. Defaults to the pinned identity.
    #[arg(long)]
    pub from: Option<Identifier>,

    /// Recipient. Repeat for each additional recipient.
    #[arg(long, value_name = "AGENT")]
    pub to: Vec<Identifier>,

    /// Message UUID. Supply the same UUID when retrying a write.
    #[arg(long, value_name = "UUID")]
    pub id: Option<Uuid>,

    /// Message text.
    #[arg(long)]
    pub body: String,
}

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
pub(crate) struct Claim {
    #[command(flatten)]
    pub target: ClaimTarget,
    #[command(flatten)]
    pub duration: LeaseDuration,
    #[command(subcommand)]
    pub action: Option<ClaimAction>,
}

#[derive(Subcommand)]
pub(crate) enum ClaimAction {
    /// Extend a live lease.
    Renew {
        #[command(flatten)]
        fence: LeaseFence,
        #[command(flatten)]
        duration: LeaseDuration,
    },
    /// Release a live lease.
    Complete(LeaseFence),
    /// Record a result under a live lease.
    Write {
        #[command(flatten)]
        fence: LeaseFence,
        /// Result text.
        #[arg(long)]
        body: String,
    },
}

#[derive(Args)]
pub(crate) struct ClaimTarget {
    /// Inbox owner. Defaults to the pinned identity in a pod.
    #[arg(long)]
    pub recipient: Option<Identifier>,
    /// UUID of the message in the inbox.
    #[arg(long, required = true, value_name = "UUID")]
    pub id: Option<Uuid>,
    /// Lease holder. Defaults to the pinned identity.
    #[arg(long)]
    pub claimer: Option<Identifier>,
}

#[derive(Args)]
pub(crate) struct LeaseFence {
    #[command(flatten)]
    pub target: ClaimTarget,
    /// Epoch returned by claim.
    #[arg(long)]
    pub epoch: NonZeroU64,
}

#[derive(Args)]
pub(crate) struct LeaseDuration {
    /// Lease duration in whole minutes.
    #[arg(
        long,
        value_name = "MINUTES",
        value_parser = value_parser!(u32).range(1..=i64::from(MAX_LEASE_TTL_MINUTES)),
        long_help = format!(
            "Lease duration in whole minutes (1–{MAX_LEASE_TTL_MINUTES}, default {DEFAULT_LEASE_TTL_MINUTES})."
        )
    )]
    pub ttl: Option<u32>,
}
