use std::io::{self, Write};

use relay_core::{
    PodJoinPage, PodJoinRequest, PodJoinRole, PodJoinState, PodRecord, PodView, WorkerState,
};
use relay_schema::{ClaimResult, InboxEntry, Lease, Message, MessageContent};
use serde::Serialize;

pub(crate) enum Output {
    Message(Message),
    Thread(Vec<Message>),
    Inbox(Vec<InboxEntry>),
    Lease(Lease),
    ClaimResult(ClaimResult),
    PodCreated(PodRecord),
    PodUpdated(PodRecord),
    PodOwnerRevoked(PodRecord),
    Pod(PodView),
    PodJoin(PodJoinRequest),
    PodJoins(PodJoinPage),
}

impl Output {
    pub fn write(&self, json: bool, out: &mut impl Write) -> io::Result<()> {
        if json {
            return match self {
                Self::Message(message) => write_json(out, message),
                Self::Thread(messages) => write_json(out, messages),
                Self::Inbox(entries) => write_json(out, entries),
                Self::Lease(lease) => write_json(out, lease),
                Self::ClaimResult(result) => write_json(out, result),
                Self::PodCreated(record)
                | Self::PodUpdated(record)
                | Self::PodOwnerRevoked(record) => write_json(out, record),
                Self::Pod(view) => write_json(out, view),
                Self::PodJoin(request) => write_json(out, request),
                Self::PodJoins(page) => write_json(out, page),
            };
        }

        match self {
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
            Self::Inbox(entries) => {
                if entries.is_empty() {
                    writeln!(out, "Inbox is empty.")?;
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
            Self::PodJoin(request) => write_join_request(out, request),
            Self::PodJoins(page) => {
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

fn write_json(out: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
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
