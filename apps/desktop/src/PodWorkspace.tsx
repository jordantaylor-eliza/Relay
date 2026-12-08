import { useState, type FormEvent, type RefObject } from "react";
import type { InboxItem, PodList, ThreadMessage } from "./ipc";
import { usePodViews, type PodDetails } from "./usePodViews";
import { messageId, requiresOwner, usePodWrites, type PodWrite } from "./usePodWrites";

function Message({ message }: { message: ThreadMessage }) {
  const { content } = message;
  return (
    <>
      <div className="message-meta">
        <strong>{message.from}</strong>
        <span>#{message.seq} · {content.type}{"stream" in content && ` · ${content.stream}`}</span>
        <time dateTime={message.timestamp}>{message.timestamp}</time>
      </div>
      <p className="message-body">{content.body}</p>
    </>
  );
}

function InboxEntry({ item }: { item: InboxItem }) {
  const { lease, lastResult } = item;
  return (
    <li>
      <Message message={item.message} />
      <dl className="lease">
        <dt>Lease state</dt><dd>{lease?.state ?? "unclaimed"}</dd>
        <dt>Holder</dt><dd>{lease?.holder ?? "None"}</dd>
        <dt>Expiry</dt>
        <dd>{lease ? <time dateTime={lease.expiresAt}>{lease.expiresAt}</time> : "None"}</dd>
      </dl>
      {lastResult && (
        <div className="last-result">
          <strong>Last result from {lastResult.holder}</strong>
          <p className="message-body">{lastResult.body}</p>
        </div>
      )}
    </li>
  );
}

type ConnectionLost = (failure: "authentication" | "disconnected") => void;

export default function PodWorkspace({ initial, sessionId, inFlight, onConnectionLost }: {
  initial: PodList;
  sessionId: string;
  inFlight: RefObject<Promise<void> | null>;
  onConnectionLost: ConnectionLost;
}) {
  const { listing, selected, details, issue, fresh, actions } =
    usePodViews(initial, inFlight, onConnectionLost);
  const role = listing?.pods.find((pod) => pod.id === selected)?.role;
  return (
    <>
      <section className="panel" aria-labelledby="pods-heading">
        <div className="panel-heading">
          <div>
            <h2 id="pods-heading">Pods</h2>
            <p className="agent">Signed in as <strong>{initial.actor}</strong></p>
          </div>
          <button type="button" onClick={() => actions.current?.refresh()}>Refresh</button>
        </div>
        {issue && <p className="error" role="alert">{issue}</p>}
        {listing && (listing.pods.length === 0 ? <p>This agent has no accessible pods.</p> : (
          <ul className="pods">
            {listing.pods.map((pod) => (
              <li key={pod.id}>
                <div className="pod-heading">
                  <button type="button" aria-pressed={selected === pod.id}
                    onClick={() => actions.current?.select(pod.id)}>{pod.id}</button>
                  <span>{pod.role}</span>
                </div>
                {pod.purpose && <p className="purpose">{pod.purpose}</p>}
              </li>
            ))}
          </ul>
        ))}
      </section>
      {selected && !details && !issue && <p role="status">Loading {selected}…</p>}
      {selected && (
        <SelectedPod key={selected} pod={selected} sessionId={sessionId} actor={initial.actor}
          role={role} details={details} fresh={fresh}
          refresh={() => actions.current?.refresh()}
          markStale={() => actions.current?.markStale(selected)}
          denyAccess={() => actions.current?.denyAccess(selected)}
          onConnectionLost={onConnectionLost} />
      )}
    </>
  );
}

type Compose = { kind: "send" | "steer" } | { kind: "reply"; parent: ThreadMessage };

function SelectedPod({ pod, sessionId, actor, role, details, fresh, refresh, markStale, denyAccess, onConnectionLost }: {
  pod: string;
  sessionId: string;
  actor: string;
  role: PodList["pods"][number]["role"] | undefined;
  details: PodDetails | null;
  fresh: boolean;
  refresh: () => void;
  markStale: () => void;
  denyAccess: () => void;
  onConnectionLost: ConnectionLost;
}) {
  const [compose, setCompose] = useState<Compose>({ kind: "send" });
  const [body, setBody] = useState("");
  const [to, setTo] = useState<string[]>([]);
  const [stream, setStream] = useState("");
  const [agent, setAgent] = useState("");
  const [revoke, setRevoke] = useState<string | null>(null);

  function finish(command: PodWrite["command"]) {
    switch (command) {
      case "grant_worker": setAgent(""); break;
      case "revoke_worker": setRevoke(null); break;
      default:
        setCompose({ kind: "send" });
        setBody("");
        setStream("");
        setTo([]);
    }
  }

  const writes = usePodWrites({ pod, sessionId, fresh, refresh, markStale, denyAccess, onConnectionLost, onFinish: finish });
  if (!details || !role) return null;

  const owner = role === "owner";
  const locked = !fresh || writes.busy || writes.retry !== null;
  const activeWorkers = details.roster.workers.filter((worker) => worker.state === "active");
  const recipients = [details.roster.owner, ...activeWorkers.map((worker) => worker.agent)]
    .filter((member) => member !== actor);
  const selectedRecipients = recipients.filter((member) => to.includes(member));
  const steering = compose.kind === "steer" && owner;
  const progress = writes.progress;
  const command = progress?.kind === "retry" ? progress.write.command : progress?.command;
  const rosterWrite = command === "grant_worker" || command === "revoke_worker";
  const writeFeedback = progress && (
    <>
      {progress.kind === "busy" && <p className="action-button" role="status">Writing to Relay…</p>}
      {progress.kind === "refused" && <p className="error" role="alert">{progress.reason}</p>}
      {progress.kind === "retry" && (
        <>
          <p className="error" role="alert">
            Relay could not confirm the write. {fresh ? "Retry to resend the same request." : "Refresh before retrying."}
          </p>
          <div className="actions">
            <button type="button" disabled={!fresh || (!owner && requiresOwner(progress.write.command))}
              onClick={() => void writes.submit(progress.write)}>Retry write</button>
            <button type="button" onClick={writes.discard}>Discard pending write</button>
          </div>
        </>
      )}
    </>
  );

  function chooseReply(parent: ThreadMessage) {
    setCompose({ kind: "reply", parent });
    setTo(recipients.includes(parent.from) ? [parent.from] : []);
    document.getElementById("message-draft")?.focus();
  }

  function send(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (locked || !body.trim()) return;
    const message = { id: messageId(), body };
    if (steering && stream) {
      void writes.submit({ command: "steer", input: { ...message, stream } });
    } else if (compose.kind === "reply" && selectedRecipients.length) {
      void writes.submit({ command: "reply", input: { ...message, to: selectedRecipients, parent: compose.parent.id } });
    } else if (compose.kind === "send" && selectedRecipients.length) {
      void writes.submit({ command: "send", input: { ...message, to: selectedRecipients } });
    }
  }

  return (
    <div className="pod-views">
      <section className="panel roster" aria-labelledby="roster-heading">
        <h2 id="roster-heading">Roster</h2>
        <dl>
          <dt>Owner</dt><dd>{details.roster.owner}</dd>
          <dt>Workers</dt>
          <dd>{details.roster.workers.length === 0 ? "None" : (
            <ul>
              {details.roster.workers.map((worker) => (
                <li key={worker.agent} className="worker">
                  <span>{worker.agent} · {worker.state}</span>
                  {owner && worker.state === "active" && (
                    <button type="button" disabled={locked || revoke !== null}
                      onClick={() => setRevoke(worker.agent)}>Revoke {worker.agent}</button>
                  )}
                </li>
              ))}
            </ul>
          )}</dd>
        </dl>
        {owner && (
          <form onSubmit={(event) => {
            event.preventDefault();
            if (!locked && agent) void writes.submit({ command: "grant_worker", input: { agent } });
          }}>
            <fieldset disabled={locked}>
              <label htmlFor="worker-agent">Worker agent ID</label>
              <input id="worker-agent" value={agent} onChange={(event) => setAgent(event.currentTarget.value)}
                required maxLength={128} pattern="[A-Za-z0-9_\-]{1,128}" spellCheck={false} />
              <button type="submit" className="action-button">Grant access</button>
            </fieldset>
          </form>
        )}
        {owner && revoke && (
          <div className="revoke-confirm" role="group" aria-label="Revoke worker access">
            <p>Permanently revoke access for <strong>{revoke}</strong>?</p>
            <div className="actions">
              <button type="button" disabled={locked}
                onClick={() => void writes.submit({ command: "revoke_worker", input: { agent: revoke } })}>
                Confirm revocation
              </button>
              <button type="button" disabled={writes.busy || writes.retry !== null}
                onClick={() => setRevoke(null)}>Cancel revocation</button>
            </div>
          </div>
        )}
        {rosterWrite && writeFeedback}
      </section>
      <section className="panel" aria-labelledby="thread-heading">
        <h2 id="thread-heading">Thread</h2>
        {details.thread.length === 0 ? <p>No messages yet.</p> : (
          <ol className="messages">
            {details.thread.map((message) => (
              <li key={message.id}>
                <Message message={message} />
                <button type="button" className="action-button" disabled={locked}
                  onClick={() => chooseReply(message)}>Reply to #{message.seq}</button>
              </li>
            ))}
          </ol>
        )}
        <form className="composer" onSubmit={send} autoComplete="off">
          <fieldset disabled={locked}>
            {compose.kind === "reply" && (
              <p>Replying to #{compose.parent.seq} from {compose.parent.from}</p>
            )}
            <div className="actions">
              {owner && !steering && (
                <button type="button" onClick={() => setCompose({ kind: "steer" })}>Steer a stream</button>
              )}
              {compose.kind !== "send" && (
                <button type="button" onClick={() => {
                  setCompose({ kind: "send" });
                  setTo([]);
                }}>New message</button>
              )}
            </div>
            {steering ? (
              <>
                <label htmlFor="message-stream">Stream</label>
                <input id="message-stream" value={stream} onChange={(event) => setStream(event.currentTarget.value)}
                  required maxLength={128} pattern="[A-Za-z0-9_\-]{1,128}" spellCheck={false} />
                <p className="field-note">Relay delivers steers to every other current pod member.</p>
              </>
            ) : (
              <fieldset className="recipients">
                <legend>Recipients</legend>
                {recipients.length === 0 && <p>No other current pod members.</p>}
                {recipients.map((member) => (
                  <label key={member}>
                    <input type="checkbox" checked={to.includes(member)}
                      onChange={(event) => setTo(event.currentTarget.checked
                        ? [...to, member] : to.filter((name) => name !== member))} />
                    {member}
                  </label>
                ))}
              </fieldset>
            )}
            <label htmlFor="message-draft">Message</label>
            <textarea id="message-draft" rows={4} value={body}
              onChange={(event) => setBody(event.currentTarget.value)} required />
            <button className="primary action-button" type="submit"
              disabled={!body.trim() || (steering ? !stream : !selectedRecipients.length)}>
              {steering ? "Send steer" : compose.kind === "reply" ? "Send reply" : "Send"}
            </button>
          </fieldset>
        </form>
        {!rosterWrite && writeFeedback}
      </section>
      <section className="panel" aria-labelledby="inbox-heading">
        <h2 id="inbox-heading">Inbox</h2>
        {details.inbox.length === 0 ? <p>Your inbox is empty.</p> : (
          <ul className="messages">
            {details.inbox.map((item) => <InboxEntry key={item.message.id} item={item} />)}
          </ul>
        )}
      </section>
    </div>
  );
}
