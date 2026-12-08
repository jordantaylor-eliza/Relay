mod args;
mod output;

use std::{
    env,
    ffi::OsString,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

use clap::{
    Parser,
    error::{ContextKind, ContextValue, ErrorKind},
};
use relay_core::{Error as CoreError, OutgoingMessage, Relay};
use relay_schema::Identifier;
use relay_storage::{LocalDirStorage, StorageError};
use uuid::Uuid;

use crate::{
    args::{Claim, ClaimAction, ClaimTarget, Cli, Command, McpArgs, MessageArgs, PodAction},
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
    if cli.pod.is_some() && !matches!(&cli.command, Command::Pod(PodAction::Show)) {
        return Err(Failure::usage("--pod is only supported with pod show"));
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
    let result = match cli.command {
        Command::Mcp(args) => return serve_mcp(args, config?),
        Command::External(args) => Err(unavailable(&args)),
        Command::Inbox { watch: true, .. } => {
            Err(Failure::operation("inbox --watch is outside pass one"))
        }
        Command::Send { thread, message } => {
            let config = config?;
            let request = config.message(message)?;
            Ok(Output::Message(config.open()?.send(&thread, request)?))
        }
        Command::Reply { parent, message } => {
            let config = config?;
            let request = config.message(message)?;
            Ok(Output::Message(config.open()?.reply(parent, request)?))
        }
        Command::Handoff {
            thread,
            stream,
            message,
        } => {
            let config = config?;
            let request = config.message(message)?;
            Ok(Output::Message(
                config.open()?.handoff(&thread, &stream, request)?,
            ))
        }
        Command::Inbox { recipient, .. } => {
            let config = config?;
            let recipient = recipient
                .as_ref()
                .or(config.agent.as_ref())
                .ok_or_else(|| Failure::usage("inbox requires --recipient or a pinned identity"))?;
            Ok(Output::Inbox(config.open()?.inbox(recipient)?))
        }
        Command::Thread { thread, after } => {
            Ok(Output::Thread(config?.open()?.thread(&thread, after)?))
        }
        Command::Claim(claim) => claim.execute(&config?),
        Command::Pod(action) => {
            let config = config?;
            let actor = config
                .agent
                .as_ref()
                .ok_or_else(|| Failure::usage("pin an identity with --agent or RELAY_AGENT"))?;
            match action {
                PodAction::Create { id, purpose } => Ok(Output::PodCreated(
                    config.open()?.create_pod(&id, actor, purpose)?,
                )),
                PodAction::Show => {
                    let id = cli
                        .pod
                        .ok_or_else(|| Failure::usage("pod show requires --pod"))?;
                    Ok(Output::Pod(config.open()?.show_pod(&id, actor)?))
                }
            }
        }
    }?;
    let mut stdout = io::stdout().lock();
    result
        .write(cli.json, &mut stdout)
        .and_then(|()| stdout.flush())
        .map_err(|_| Failure::operation("could not write the result to stdout"))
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
    fn execute(self, config: &Config) -> Result<Output, Failure> {
        match self.action {
            None => self.target.apply(config, |relay, recipient, id, holder| {
                relay
                    .claim(recipient, id, holder, self.duration.ttl)
                    .map(Output::Lease)
            }),
            Some(ClaimAction::Renew { fence, duration }) => {
                fence.target.apply(config, |relay, recipient, id, holder| {
                    relay
                        .renew(recipient, id, holder, fence.epoch, duration.ttl)
                        .map(Output::Lease)
                })
            }
            Some(ClaimAction::Complete(fence)) => {
                fence.target.apply(config, |relay, recipient, id, holder| {
                    relay
                        .complete(recipient, id, holder, fence.epoch)
                        .map(Output::Lease)
                })
            }
            Some(ClaimAction::Write { fence, body }) => {
                fence.target.apply(config, |relay, recipient, id, holder| {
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
        config: &Config,
        operation: impl FnOnce(
            &Relay<LocalDirStorage>,
            &Identifier,
            Uuid,
            &Identifier,
        ) -> Result<Output, CoreError>,
    ) -> Result<Output, Failure> {
        let (Some(recipient), Some(id)) = (&self.recipient, self.id) else {
            return Err(Failure::usage("claim requires --recipient and --id"));
        };
        let holder = config.actor(self.claimer.as_ref(), "--claimer")?;
        Ok(operation(&config.open()?, recipient, id, holder)?)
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
            CoreError::Validation(_) | CoreError::InvalidLeaseTtl => Self::usage(error.to_string()),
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
