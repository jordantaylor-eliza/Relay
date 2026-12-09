mod args;
mod https;
mod output;
mod update;
mod workspace;

use std::{
    env,
    ffi::OsString,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
    thread,
    time::Duration,
};

use clap::{
    Parser,
    error::{ContextKind, ContextValue, ErrorKind},
};
use relay_core::{
    Error as CoreError, OutgoingMessage, PodId, PodJoinDecision, ProjectScope, Relay, WorkerState,
};
use relay_schema::Identifier;
use relay_storage::{LocalDirStorage, Storage, StorageError};
use uuid::Uuid;

use crate::{
    args::{
        Claim, ClaimAction, ClaimTarget, Cli, Command, McpArgs, MessageArgs, PodAction,
        PodInviteAction, PodJoinAction, PodSelector,
    },
    output::Output,
};

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return print_parse_error(error),
    };
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => error.print(),
    }
}

fn run(cli: Cli) -> Result<(), Failure> {
    if matches!(&cli.command, Command::Update) {
        if cli.root.is_some() || cli.agent.is_some() || cli.pod.is_some() || cli.json {
            return Err(Failure::usage(
                "update does not accept Relay storage or output options",
            ));
        }
        return update::run().map_err(Failure::operation);
    }
    if cli.pod.is_some()
        && matches!(
            &cli.command,
            Command::Init
                | Command::Join { .. }
                | Command::Pod(PodAction::Create { .. } | PodAction::List { .. })
                | Command::Mcp(_)
                | Command::External(_)
        )
    {
        return Err(Failure::usage(
            "--pod selects a pod for roster or work operations",
        ));
    }
    if let Command::Mcp(args) = &cli.command {
        if let Some(endpoint) = &args.connect {
            reject_remote_local_options(&cli)?;
            let bearer = args.bearer_file.as_deref().expect("required by clap");
            return https::bridge(endpoint, &args.pin, bearer);
        }
        if args.pin.spki_sha512.is_some() || args.pin.spki_sha512_file.is_some() {
            return Err(Failure::usage(
                "SPKI pin options require --connect in MCP mode",
            ));
        }
        if args.hosted {
            if cli.root.is_some() || cli.agent.is_some() {
                return Err(Failure::usage(
                    "hosted MCP does not accept local storage or identity options",
                ));
            }
            let tls = if let (Some(cert), Some(key)) = (&args.tls_cert, &args.tls_key) {
                relay_mcp::HostedTls::Files(cert, key)
            } else if args.tls_self_signed {
                relay_mcp::HostedTls::SelfSigned
            } else {
                return Err(Failure::usage(
                    "hosted MCP requires TLS via --tls-cert and --tls-key or --tls-self-signed",
                ));
            };
            return relay_mcp::serve_hosted(
                (args.bind, args.port).into(),
                args.hostname.clone().expect("required by clap"),
                tls,
            )
            .map_err(Failure::operation);
        }
    }
    if let Command::Join {
        pod,
        id,
        endpoint,
        invite,
        pin,
    } = &cli.command
    {
        reject_remote_local_options(&cli)?;
        return write_output(
            Output::PodJoin(https::join(endpoint, pin, pod, *id, *invite)?),
            cli.json,
        );
    }
    let config = if matches!(&cli.command, Command::Mcp(args) if args.http) {
        if cli.agent.is_some() {
            return Err(Failure::usage(
                "--agent is for stdio; HTTP uses --token-file",
            ));
        }
        Config::root(cli.root).map(|root| Config { root, agent: None })
    } else {
        Config::resolve(cli.root, cli.agent)
    };
    let pod = match cli.pod {
        Some(PodSelector::Exact(ref pod)) => Some(pod),
        Some(PodSelector::Project(ref scope)) => {
            let Command::Inbox { recipient, watch } = cli.command else {
                return Err(Failure::usage(
                    "a project selector with --pod requires inbox",
                ));
            };
            if recipient.is_some() {
                return Err(Failure::usage("project inboxes do not accept --recipient"));
            }
            return project_inbox(&config?, scope, watch, cli.json);
        }
        None => None,
    };
    let result = match cli.command {
        Command::Init => {
            let Config { root, agent } = config?;
            let agent = agent
                .ok_or_else(|| Failure::usage("pin an identity with --agent or RELAY_AGENT"))?;
            Ok(Output::Initialized {
                root: workspace::init(&root)?,
                agent,
            })
        }
        Command::Mcp(args) => return serve_mcp(args, config?),
        Command::External(args) => Err(unavailable(&args)),
        Command::Inbox { watch: true, .. } => {
            Err(Failure::operation("inbox --watch is outside pass one"))
        }
        Command::Pod(action) => manage_pod(&config?, pod, action),
        command => {
            let config = config?;
            config
                .open()?
                .with_work(pod, config.agent.as_ref(), |relay| {
                    run_work(relay, &config, command)
                })
        }
    }?;
    write_output(result, cli.json)
}

fn reject_remote_local_options(cli: &Cli) -> Result<(), Failure> {
    if cli.root.is_some() || cli.agent.is_some() {
        return Err(Failure::usage(
            "remote mode uses only the identity bound to the credential",
        ));
    }
    Ok(())
}

fn write_output(result: Output, json: bool) -> Result<(), Failure> {
    let mut stdout = io::stdout().lock();
    result
        .write(json, &mut stdout)
        .and_then(|()| stdout.flush())
        .map_err(|_| Failure::operation("could not write the result to stdout"))
}

fn project_inbox(
    config: &Config,
    scope: &ProjectScope,
    watch: bool,
    json: bool,
) -> Result<(), Failure> {
    let actor = config.agent.as_ref().ok_or(CoreError::PodPinRequired)?;
    let relay = config.open()?;
    let mut stdout = io::stdout().lock();
    let mut previous = None;
    loop {
        let inboxes = relay.project_inboxes(scope, actor)?;
        if previous.as_ref() != Some(&inboxes) {
            output::write_project_inboxes(&mut stdout, json, &inboxes)
                .and_then(|()| stdout.flush())
                .map_err(|_| Failure::operation("could not write the result to stdout"))?;
            previous = Some(inboxes);
        }
        if !watch {
            return Ok(());
        }
        thread::sleep(Duration::from_secs(5));
    }
}

fn manage_pod(config: &Config, pod: Option<&PodId>, action: PodAction) -> Result<Output, Failure> {
    let actor = config
        .agent
        .as_ref()
        .ok_or_else(|| Failure::usage("pin an identity with --agent or RELAY_AGENT"))?;
    let relay = config.open()?;
    match action {
        PodAction::List { scope } => Ok(Output::Pods(
            relay.list_pods_in_scope(actor, scope.as_ref())?,
        )),
        PodAction::Create { id, purpose } => {
            Ok(Output::PodCreated(relay.create_pod(&id, actor, purpose)?))
        }
        PodAction::Show => {
            let pod = pod.ok_or_else(|| Failure::usage("pod show requires --pod"))?;
            Ok(Output::Pod(relay.show_pod(pod, actor)?))
        }
        PodAction::Grant { ref agent } | PodAction::Revoke { ref agent } => {
            let pod =
                pod.ok_or_else(|| Failure::usage("pod grant and pod revoke require --pod"))?;
            let state = match action {
                PodAction::Grant { .. } => WorkerState::Active,
                _ => WorkerState::Revoked,
            };
            Ok(Output::PodUpdated(
                relay.set_pod_worker(pod, actor, agent, state)?,
            ))
        }
        PodAction::RevokeOwner { agent } => Ok(Output::PodOwnerRevoked(relay.revoke_pod_owner(
            pod.ok_or(CoreError::PodRequired)?,
            actor,
            &agent,
        )?)),
        PodAction::Invite(action) => {
            let pod = pod.ok_or(CoreError::PodRequired)?;
            match action {
                PodInviteAction::Issue { agent } => Ok(Output::PodInviteIssued(
                    relay.issue_pod_invite(pod, actor, &agent)?,
                )),
                PodInviteAction::Revoke { id } => {
                    relay.revoke_pod_invite(pod, actor, id)?;
                    Ok(Output::PodInviteRevoked(id))
                }
            }
        }
        PodAction::Join(action) => {
            let selected = || pod.ok_or(CoreError::PodRequired);
            let request = match action {
                PodJoinAction::Request { id } => relay.submit_pod_join(selected()?, actor, id)?,
                PodJoinAction::Withdraw { id } => {
                    relay.withdraw_pod_join(selected()?, actor, id)?
                }
                PodJoinAction::Approve { id, role } => {
                    relay.decide_pod_join(selected()?, actor, id, PodJoinDecision::Approve(role))?
                }
                PodJoinAction::ApproveProject { requests } => {
                    return Ok(Output::ProjectJoinResults(relay.approve_project_joins(
                        selected()?,
                        actor,
                        &requests,
                    )?));
                }
                PodJoinAction::Deny { id, reason } => {
                    relay.decide_pod_join(selected()?, actor, id, PodJoinDecision::Deny(reason))?
                }
                PodJoinAction::List {
                    cursor,
                    owner_pending: true,
                    scope,
                } => {
                    if pod.is_some() {
                        return Err(Failure::usage("use --scope with --owner-pending"));
                    }
                    return Ok(Output::PodJoins(relay.list_owner_pending_joins(
                        actor,
                        scope.as_ref(),
                        cursor.as_ref(),
                    )?));
                }
                PodJoinAction::List { cursor, .. } => {
                    return Ok(Output::PodJoins(relay.list_pod_joins(
                        pod,
                        actor,
                        cursor.as_ref(),
                    )?));
                }
            };
            Ok(Output::PodJoin(request))
        }
    }
}

fn run_work(
    relay: &Relay<&dyn Storage>,
    config: &Config,
    command: Command,
) -> Result<Output, Failure> {
    match command {
        Command::Send { thread, message } => {
            let request = config.message(message)?;
            Ok(Output::Message(
                relay.send(relay.work_thread(thread.as_ref())?, request)?,
            ))
        }
        Command::Reply {
            parent,
            thread,
            message,
        } => {
            let request = config.message(message)?;
            Ok(Output::Message(relay.reply_with_thread(
                parent,
                thread.as_ref(),
                request,
            )?))
        }
        Command::Handoff {
            thread,
            stream,
            message,
            all,
        } => {
            if !all && message.to.is_empty() {
                return Err(Failure::usage("handoff requires --to or --all"));
            }
            let request = config.message(message)?;
            if all && relay.pod_actor().is_none() {
                return Err(CoreError::PodRequired.into());
            }
            let thread = relay.work_thread(thread.as_ref())?;
            let committed = if all {
                relay.handoff_all(&stream, request)?
            } else {
                relay.handoff(thread, &stream, request)?
            };
            Ok(Output::Message(committed))
        }
        Command::Steer {
            thread,
            stream,
            message,
        } => {
            if let Some(thread) = &thread {
                relay.work_thread(Some(thread))?;
            }
            let request = config.message(message)?;
            Ok(Output::Message(relay.steer(&stream, request)?))
        }
        Command::Inbox { recipient, .. } => {
            let recipient = recipient
                .as_ref()
                .or(config.agent.as_ref())
                .ok_or_else(|| Failure::usage("inbox requires --recipient or a pinned identity"))?;
            Ok(Output::Inbox(relay.inbox(recipient)?))
        }
        Command::Thread { thread, after } => Ok(Output::Thread(
            relay.thread(relay.work_thread(thread.as_ref())?, after)?,
        )),
        Command::Claim(claim) => claim.execute(relay, config),
        Command::Init
        | Command::Join { .. }
        | Command::Mcp(_)
        | Command::External(_)
        | Command::Pod(_)
        | Command::Update => {
            unreachable!()
        }
    }
}

fn serve_mcp(args: McpArgs, config: Config) -> Result<(), Failure> {
    if !args.http {
        return relay_mcp::RelayMcp::new(config.open()?, config.agent)
            .serve_stdio()
            .map_err(Failure::operation);
    }
    let token_file = args
        .token_file
        .as_deref()
        .ok_or_else(|| Failure::usage("--http requires --token-file"))?;
    let http = relay_mcp::HttpServer::load(
        (args.bind, args.port).into(),
        token_file,
        args.tls_cert.as_deref().zip(args.tls_key.as_deref()),
        args.allow_host,
    )
    .map_err(Failure::usage)?;
    let http = if let Some(proxy) = args.invite_trusted_proxy {
        http.invite_trusted_proxy(proxy)
    } else if args.app_managed {
        http.app_managed().map_err(Failure::usage)?
    } else {
        http
    };
    http.serve(config.open()?).map_err(Failure::operation)
}

struct Config {
    root: PathBuf,
    agent: Option<Identifier>,
}

impl Config {
    fn resolve(root: Option<PathBuf>, agent: Option<Identifier>) -> Result<Self, Failure> {
        let env_agent = env::var_os("RELAY_AGENT")
            .map(|value| {
                value
                    .to_str()
                    .and_then(|value| value.parse::<Identifier>().ok())
                    .ok_or_else(|| Failure::usage("RELAY_AGENT must be a valid agent identifier"))
            })
            .transpose()?;
        if let (Some(flag), Some(environment)) = (&agent, &env_agent)
            && flag != environment
        {
            return Err(Failure::usage("--agent conflicts with RELAY_AGENT"));
        }
        Ok(Self {
            root: Self::root(root)?,
            agent: agent.or(env_agent),
        })
    }

    fn root(root: Option<PathBuf>) -> Result<PathBuf, Failure> {
        let root = root
            .or_else(|| env::var_os("RELAY_ROOT").map(PathBuf::from))
            .ok_or_else(|| {
                Failure::usage("specify a storage directory with --root or RELAY_ROOT")
            })?;
        if root.as_os_str().is_empty() {
            return Err(Failure::usage("--root or RELAY_ROOT cannot be empty"));
        }
        Ok(root)
    }

    fn open(&self) -> Result<Relay<LocalDirStorage>, Failure> {
        LocalDirStorage::new(&self.root)
            .map(Relay::new)
            .map_err(|_| Failure::operation("could not open the Relay storage directory"))
    }

    fn actor<'a>(
        &'a self,
        supplied: Option<&'a Identifier>,
        flag: &str,
    ) -> Result<&'a Identifier, Failure> {
        match (&self.agent, supplied) {
            (Some(pin), Some(value)) if pin != value => Err(Failure::usage(format!(
                "{flag} conflicts with the pinned identity"
            ))),
            (Some(pin), _) => Ok(pin),
            (None, Some(value)) => Ok(value),
            (None, None) => Err(Failure::usage(format!(
                "specify {flag} or pin an identity with --agent or RELAY_AGENT"
            ))),
        }
    }

    fn message(&self, args: MessageArgs) -> Result<OutgoingMessage, Failure> {
        let from = self.actor(args.from.as_ref(), "--from")?.clone();
        Ok(match args.id {
            Some(id) => OutgoingMessage {
                id,
                from,
                to: args.to,
                body: args.body,
            },
            None => OutgoingMessage::new(from, args.to, args.body),
        })
    }
}

impl Claim {
    fn execute(self, relay: &Relay<&dyn Storage>, config: &Config) -> Result<Output, Failure> {
        match self.action {
            None => self.target.apply(relay, config, |recipient, id, holder| {
                relay
                    .claim(recipient, id, holder, self.duration.ttl)
                    .map(Output::Lease)
            }),
            Some(ClaimAction::Renew { fence, duration }) => {
                fence.target.apply(relay, config, |recipient, id, holder| {
                    relay
                        .renew(recipient, id, holder, fence.epoch, duration.ttl)
                        .map(Output::Lease)
                })
            }
            Some(ClaimAction::Complete(fence)) => {
                fence.target.apply(relay, config, |recipient, id, holder| {
                    relay
                        .complete(recipient, id, holder, fence.epoch)
                        .map(Output::Lease)
                })
            }
            Some(ClaimAction::Write { fence, body }) => {
                fence.target.apply(relay, config, |recipient, id, holder| {
                    relay
                        .claim_write(recipient, id, holder, fence.epoch, &body)
                        .map(Output::ClaimResult)
                })
            }
        }
    }
}

impl ClaimTarget {
    fn apply(
        &self,
        relay: &Relay<&dyn Storage>,
        config: &Config,
        operation: impl FnOnce(&Identifier, Uuid, &Identifier) -> Result<Output, CoreError>,
    ) -> Result<Output, Failure> {
        let (Some(recipient), Some(id)) = (self.recipient.as_ref().or(relay.pod_actor()), self.id)
        else {
            return Err(Failure::usage("claim requires --recipient and --id"));
        };
        let holder = config.actor(self.claimer.as_ref(), "--claimer")?;
        Ok(operation(recipient, id, holder)?)
    }
}

fn unavailable(args: &[OsString]) -> Failure {
    match args.first().and_then(|arg| arg.to_str()) {
        Some(
            verb @ ("sync" | "viewer" | "digest" | "digests" | "context" | "context-pack" | "pods"
            | "lessons" | "focus" | "summary" | "pin" | "exclude" | "session"),
        ) => Failure::operation(format!("{verb} is outside pass one")),
        _ => Failure::usage("unknown command. Run 'relay --help' for available commands"),
    }
}

fn print_parse_error(error: clap::Error) -> ExitCode {
    match error.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion | ErrorKind::MissingRequiredArgument => {
            let status = error.exit_code();
            if error.print().is_err() {
                return ExitCode::FAILURE;
            }
            ExitCode::from(if status == 0 { 0 } else { 2 })
        }
        // Render option names, but do not echo rejected argument values or arbitrary input.
        ErrorKind::ValueValidation | ErrorKind::InvalidValue | ErrorKind::TooFewValues => {
            let message = match error.get(ContextKind::InvalidArg) {
                Some(arg) => format!("invalid or missing value for {arg}"),
                None => String::from("invalid argument value"),
            };
            Failure::usage(message).print()
        }
        ErrorKind::UnknownArgument => match error.get(ContextKind::InvalidArg) {
            Some(ContextValue::String(arg)) if arg == "--backend" => {
                Failure::operation("--backend is outside pass one").print()
            }
            _ => Failure::usage("unknown argument. Run 'relay --help' for usage").print(),
        },
        ErrorKind::ArgumentConflict => {
            Failure::usage("conflicting arguments. Run 'relay --help' for usage").print()
        }
        _ => Failure::usage("invalid arguments. Run 'relay --help' for usage").print(),
    }
}

struct Failure {
    code: u8,
    message: String,
}

impl Failure {
    fn operation(message: impl Into<String>) -> Self {
        Self {
            code: 1,
            message: message.into(),
        }
    }

    fn usage(message: impl Into<String>) -> Self {
        Self {
            code: 2,
            message: message.into(),
        }
    }

    fn print(&self) -> ExitCode {
        let _ = writeln!(io::stderr().lock(), "error: {}", self.message);
        ExitCode::from(self.code)
    }
}

impl From<CoreError> for Failure {
    fn from(error: CoreError) -> Self {
        match error {
            CoreError::Validation(_)
            | CoreError::InvalidLeaseTtl
            | CoreError::PodJoinInvalidId
            | CoreError::InvalidProjectApprovalSelection
            | CoreError::PodJoinInvalidCursor => Self::usage(error.to_string()),
            CoreError::PodPinRequired => Self::usage("pin an identity with --agent or RELAY_AGENT"),
            CoreError::PodRequired => Self::usage("this operation requires --pod"),
            CoreError::ThreadRequired => Self::usage("specify --thread or select a pod with --pod"),
            CoreError::Storage(StorageError::UnsafePath(_)) => {
                Self::operation("unsafe path in the Relay storage directory")
            }
            CoreError::Storage(_) => Self::operation("could not access Relay storage"),
            CoreError::RecordJson { .. } | CoreError::InconsistentRecord(_) => {
                Self::operation("invalid or inconsistent record in Relay storage")
            }
            CoreError::AlreadyClaimed(_) => Self::operation("inbox entry is already claimed"),
            _ => Self::operation(error.to_string()),
        }
    }
}
