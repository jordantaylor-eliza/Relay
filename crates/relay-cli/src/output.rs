use std::{
    io::{self, Write},
    path::PathBuf,
};

use relay_core::{
    IssuedPodInvite, PodDiscovery, PodInbox, PodJoinOutcome, PodJoinPage, PodJoinRequest,
    PodJoinRole, PodJoinState, PodRecord, PodRole, PodView, ProjectJoinResult, WorkerState,
};
use relay_schema::{ClaimResult, Identifier, InboxEntry, Lease, Message, MessageContent};
use serde::Serialize;
use serde_json::json;

pub(crate) enum Output {
    Initialized { root: PathBuf, agent: Identifier },
    Message(Message),
    Thread(Vec<Message>),
    Inbox(Vec<InboxEntry>),
    Lease(Lease),
    ClaimResult(ClaimResult),
    PodCreated(PodRecord),
    PodUpdated(PodRecord),
    PodOwnerRevoked(PodRecord),
    Pod(PodView),
    Pods(PodDiscovery),
    PodJoin(PodJoinRequest),
    PodInviteIssued(IssuedPodInvite),
    PodInviteRevoked(uuid::Uuid),
    PodJoins(PodJoinPage),
    ProjectJoinResults(Vec<ProjectJoinResult>),
}

impl Output {
    pub fn write(&self, json: bool, out: &mut impl Write) -> io::Result<()> {
        if json {
            return match self {
                Self::Initialized { root, agent } => write_json(
                    out,
                    &json!({"root": root.to_string_lossy(), "agent": agent}),
                ),
                Self::Message(message) => write_json(out, message),
                Self::Thread(messages) => write_json(out, messages),
                Self::Inbox(entries) => write_json(out, entries),
                Self::Lease(lease) => write_json(out, lease),
                Self::ClaimResult(result) => write_json(out, result),
                Self::PodCreated(record)
                | Self::PodUpdated(record)
                | Self::PodOwnerRevoked(record) => write_json(out, record),
                Self::Pod(view) => write_json(out, view),
                Self::Pods(discovery) => write_json(out, discovery),
                Self::PodInviteIssued(invite) => write_json(out, invite),
                Self::PodInviteRevoked(id) => write_json(out, &json!({"id": id})),
                Self::PodJoin(request) => write_json(out, request),
                Self::PodJoins(page) => write_json(out, page),
                Self::ProjectJoinResults(results) => write_json(out, results),
            };
        }

        match self {
            Self::Initialized { root, agent } => {
                writeln!(out, "Initialized workspace at {:?} for {agent}.", root)
            }
            Self::Message(message) => writeln!(
                out,
                "Committed message {} in {} at sequence {}.",
                message.id, message.thread, message.seq
            ),
            Self::Thread(messages) => {
                if messages.is_empty() {
                    writeln!(out, "No messages.")?;
                }
                for message in messages {
                    write_message(out, message)?;
                }
                Ok(())
            }
            Self::Inbox(entries) => write_inbox(out, entries),
            Self::Pods(discovery) => {
                if discovery.pods.is_empty() {
                    return writeln!(out, "No pods for {}.", discovery.actor);
                }
                for pod in &discovery.pods {
                    let role = match pod.role {
                        PodRole::Owner => "owner",
                        PodRole::Worker => "worker",
                    };
                    write!(out, "{} ({role})", pod.id)?;
                    if let Some(purpose) = &pod.purpose {
                        write!(out, "  {}", purpose.as_str().escape_debug())?;
                    }
                    writeln!(out)?;
                }
                Ok(())
            }
            Self::Lease(lease) => write_lease(out, lease),
            Self::ClaimResult(result) => {
                writeln!(
                    out,
                    "Recorded result for {} at epoch {}.",
                    result.holder, result.epoch
                )
            }
            Self::PodCreated(record) => {
                writeln!(
                    out,
                    "Created pod {} with owner {}.",
                    record.id, record.owner
                )
            }
            Self::PodUpdated(record) => writeln!(out, "Updated worker roster for {}.", record.id),
            Self::PodOwnerRevoked(record) => {
                writeln!(out, "Revoked a delegated owner in {}.", record.id)
            }
            Self::Pod(view) => {
                let record = &view.record;
                writeln!(out, "Pod {}\nOwner: {}", record.id, record.owner)?;
                if let Some(parent) = &record.parent {
                    writeln!(out, "Parent: {parent}")?;
                }
                if let Some(purpose) = &record.purpose {
                    writeln!(out, "Purpose: {}", purpose.as_str().escape_debug())?;
                }
                if !record.delegated_owners.is_empty() {
                    writeln!(out, "Delegated owners:")?;
                    for owner in &record.delegated_owners {
                        writeln!(out, "  {owner}")?;
                    }
                }
                if record.workers.is_empty() {
                    writeln!(out, "Workers: none")?;
                } else {
                    writeln!(out, "Workers:")?;
                    for worker in &record.workers {
                        let state = match worker.state {
                            WorkerState::Active => "active",
                            WorkerState::Revoked => "revoked",
                        };
                        writeln!(out, "  {} ({state})", worker.agent)?;
                    }
                }
                if !view.subpods.is_empty() {
                    writeln!(out, "Subpods:")?;
                    for child in &view.subpods {
                        writeln!(out, "  {child}")?;
                    }
                }
                Ok(())
            }
            Self::PodInviteIssued(invite) => writeln!(
                out,
                "Invite {} for {} in {} expires at {}. Share the secret privately.\n{}",
                invite.id,
                invite.agent,
                invite.pod,
                invite.expires_at,
                invite.secret.as_str()
            ),
            Self::PodInviteRevoked(id) => writeln!(out, "Revoked invite {id}."),
            Self::PodJoin(request) => write_join_request(out, request),
            Self::PodJoins(page) => {
                if let Some(counts) = &page.project_counts {
                    for (project, count) in counts {
                        writeln!(out, "{project}: {count} pending")?;
                    }
                }
                if page.requests.is_empty() {
                    writeln!(out, "No pod join requests.")?;
                }
                for request in &page.requests {
                    write_join_request(out, request)?;
                }
                if let Some(next) = &page.next {
                    writeln!(out, "Next cursor: {next}")?;
                }
                Ok(())
            }
            Self::ProjectJoinResults(results) => {
                for result in results {
                    let status = match &result.outcome {
                        PodJoinOutcome::Approved { request } => {
                            write_join_request(out, request)?;
                            continue;
                        }
                        PodJoinOutcome::Stale => "stale",
                        PodJoinOutcome::Conflict => "conflict",
                        PodJoinOutcome::Unauthorized => "unauthorized",
                        PodJoinOutcome::Failed => "failed",
                    };
                    writeln!(out, "{} {}: {status}", result.pod, result.id)?;
                }
                Ok(())
            }
        }
    }
}

fn write_join_request(out: &mut impl Write, request: &PodJoinRequest) -> io::Result<()> {
    write!(
        out,
        "{} {} requested by {} at {}: ",
        request.pod, request.id, request.requester, request.created_at
    )?;
    match &request.state {
        PodJoinState::Pending {} => writeln!(out, "pending"),
        PodJoinState::Approved { actor, at, role } => {
            let role = match role {
                PodJoinRole::Worker => "worker",
                PodJoinRole::SubpodOwner => "subpod_owner",
            };
            writeln!(out, "approved as {role} by {actor} at {at}")
        }
        PodJoinState::Denied { actor, at, reason } => {
            write!(out, "denied by {actor} at {at}")?;
            if let Some(reason) = reason {
                write!(out, " ({})", reason.as_str().escape_debug())?;
            }
            writeln!(out)
        }
        PodJoinState::Withdrawn { actor, at } => writeln!(out, "withdrawn by {actor} at {at}"),
    }
}

pub(crate) fn write_project_inboxes(
    out: &mut impl Write,
    json: bool,
    inboxes: &[PodInbox],
) -> io::Result<()> {
    if json {
        return write_json(out, inboxes);
    }
    if inboxes.is_empty() {
        return writeln!(out, "No current memberships in this project.");
    }
    for inbox in inboxes {
        writeln!(out, "Pod {}", inbox.pod)?;
        write_inbox(out, &inbox.entries)?;
    }
    Ok(())
}

fn write_inbox(out: &mut impl Write, entries: &[InboxEntry]) -> io::Result<()> {
    if entries.is_empty() {
        return writeln!(out, "Inbox is empty.");
    }
    for entry in entries {
        write_message(out, &entry.message)?;
        if let Some(lease) = &entry.lease {
            write_lease(out, lease)?;
        }
        if let Some(result) = &entry.claim_result {
            writeln!(
                out,
                "  Result by {} at epoch {}: {}",
                result.holder,
                result.epoch,
                result.body.escape_debug()
            )?;
        }
    }
    Ok(())
}

fn write_json(out: &mut impl Write, value: &(impl Serialize + ?Sized)) -> io::Result<()> {
    serde_json::to_writer(&mut *out, value).map_err(io::Error::other)?;
    writeln!(out)
}

fn write_message(out: &mut impl Write, message: &Message) -> io::Result<()> {
    let recipients = message
        .to
        .iter()
        .map(|agent| agent.as_str())
        .collect::<Vec<_>>();
    let recipients = if recipients.is_empty() {
        String::from("(none)")
    } else {
        recipients.join(", ")
    };
    writeln!(
        out,
        "{} #{} {}  {} → {}  {}",
        message.thread, message.seq, message.id, message.from, recipients, message.timestamp
    )?;
    let (kind, body) = match &message.content {
        MessageContent::Send { body } => (String::from("Send"), body),
        MessageContent::Reply { body, reply_to } => (format!("Reply to {reply_to}"), body),
        MessageContent::Handoff { body, stream } => (format!("Handoff to {stream}"), body),
        MessageContent::Steer { body, stream } => (format!("Steer {stream}"), body),
        MessageContent::Status { body, stream } => (format!("Status for {stream}"), body),
        MessageContent::Done { body, stream } => (format!("Done with {stream}"), body),
    };
    writeln!(out, "  {kind}: {}", body.escape_debug())
}

fn write_lease(out: &mut impl Write, lease: &Lease) -> io::Result<()> {
    match &lease.holder {
        Some(holder) => writeln!(
            out,
            "  Lease epoch {} held by {} until {}.",
            lease.epoch, holder, lease.expires_at
        ),
        None => writeln!(out, "  Released lease at epoch {}.", lease.epoch),
    }
}
