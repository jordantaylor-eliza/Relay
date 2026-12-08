import { useLayoutEffect, useRef, useState, type FormEvent, type ReactNode, type RefObject } from "react";
import type { InboxItem, PodList, ThreadMessage } from "./ipc";
import { usePodViews, type PodDetails } from "./usePodViews";
import { messageId, requiresOwner, usePodWrites, type PodWrite } from "./usePodWrites";

const shortDate = new Intl.DateTimeFormat(undefined, { dateStyle: "medium" });
const relativeTime = new Intl.RelativeTimeFormat(undefined, { numeric: "auto", style: "short" });

function messageTime(timestamp: string, now: number) {
  const date = new Date(timestamp);
  const minutes = Math.floor((now - date.getTime()) / 60_000);
  if (!Number.isFinite(minutes)) return timestamp;
  if (minutes < 0 || minutes >= 1_440) return shortDate.format(date);
  if (minutes === 0) return "now";
  if (minutes < 60) return relativeTime.format(-minutes, "minute");
  return relativeTime.format(-Math.floor(minutes / 60), "hour");
}

function Avatar({ actor }: { actor: string }) {
  return <span className="avatar" aria-hidden="true">{actor.slice(0, 1).toUpperCase()}</span>;
}

function Message({ message, now }: { message: ThreadMessage; now: number }) {
  const { content } = message;
  return (
    <div className="message">
      <Avatar actor={message.from} />
      <div className="message-content">
        <div className="message-meta">
          <strong>{message.from}</strong>
          <time dateTime={message.timestamp} title={message.timestamp}>{messageTime(message.timestamp, now)}</time>
          <span>#{message.seq} · {content.type}{"stream" in content && ` · ${content.stream}`}</span>
        </div>
        <p className="message-body">{content.body}</p>
      </div>
    </div>
  );
}

function InboxEntry({ item, now }: { item: InboxItem; now: number }) {
  const { lease, lastResult } = item;
  return (
    <li>
      <Message message={item.message} now={now} />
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
type View = "thread" | "activity" | "tasks" | "roster" | "settings";

export default function PodWorkspace({ endpoint, settings, initial, sessionId, inFlight, onConnectionLost }: {
  endpoint: string;
  settings: ReactNode;
  initial: PodList;
  sessionId: string;
  inFlight: RefObject<Promise<void> | null>;
  onConnectionLost: ConnectionLost;
}) {
  const [view, setView] = useState<View>("thread");
  const [collapsed, setCollapsed] = useState(false);
  const { listing, selected, details, issue, fresh, health, actions } =
    usePodViews(initial, inFlight, onConnectionLost);
  const membership = listing?.pods.find((pod) => pod.id === selected);
  const { hostname, port } = new URL(endpoint);
  const groups = new Map<string, PodList["pods"]>();
  for (const pod of listing?.pods ?? []) {
    const parent = pod.id.split("/")[0];
    const group = groups.get(parent) ?? [];
    if (pod.id === parent) group.unshift(pod);
    else group.push(pod);
    groups.set(parent, group);
  }
  const heading = view === "settings" ? "Settings" : view === "activity" ? "Activity"
    : view === "tasks" ? "Tasks" : view === "roster" && selected ? `#${selected} / roster`
    : selected ? `#${selected}` : "Relay";
  return (
    <main className="workspace" data-collapsed={collapsed}>
      <section className="sidebar" aria-labelledby="pods-heading">
        <h2 className="visually-hidden" id="pods-heading">Pods</h2>
        <header className="sidebar-header">
          <div className="endpoint-name" hidden={collapsed}>
            <h2 title={hostname}>{hostname}</h2>
            <p className="muted" title={`${hostname}:${port || "443"}`}>{hostname}:{port || "443"}</p>
          </div>
          <button className="collapse" type="button" aria-controls="sidebar-content"
            aria-expanded={!collapsed} aria-label={collapsed ? "Expand sidebar" : "Collapse sidebar"}
            title={collapsed ? "Expand sidebar" : "Collapse sidebar"}
            onClick={() => setCollapsed(!collapsed)}>{collapsed ? "›" : "‹"}</button>
        </header>
        <div className="sidebar-content" id="sidebar-content" hidden={collapsed}>
          <nav className="workspace-nav" aria-label="Workspace">
            <button type="button" aria-pressed={view === "activity"} onClick={() => setView("activity")}>Activity</button>
            <button type="button" aria-pressed={view === "tasks"} onClick={() => setView("tasks")}>Tasks</button>
          </nav>
          <nav className="channels" aria-label="Channels">
            <h3>Channels</h3>
            {listing?.pods.length === 0 && <p className="muted">This agent has no accessible pods.</p>}
            {Array.from(groups, ([parent, pods]) => (
              <ul className="channel-group" key={parent} role="list" aria-label={parent}>
                {pods[0]?.id !== parent && <li className="group-label">{parent}</li>}
                {pods.map((pod) => {
                  const lane = pod.id.split("/")[1];
                  return (
                    <li key={pod.id}>
                      <button type="button" aria-label={lane ? `#${lane} in ${parent}` : undefined} aria-pressed={selected === pod.id}
                        className={lane ? "lane" : "parent-pod"}
                        title={pod.purpose ? `${pod.role} · ${pod.purpose}` : pod.role}
                        onClick={() => {
                          setView("thread");
                          actions.current?.select(pod.id);
                        }}>{lane ? `#${lane}` : parent}</button>
                    </li>
                  );
                })}
              </ul>
            ))}
          </nav>
          <footer className="sidebar-footer">
            <button type="button" aria-pressed={view === "settings"} onClick={() => setView("settings")}>Settings</button>
            <div className="identity">
              <Avatar actor={initial.actor} />
              <div><span className="muted">as </span><strong>{initial.actor}</strong>
                {membership && <div className="identity-role">{membership.role}</div>}
              </div>
            </div>
          </footer>
        </div>
      </section>
      <div className="workspace-main">
        <header className="workspace-header">
          <div className="workspace-title">
            <h1>{heading}</h1>
            {selected && view !== "thread" && view !== "settings" && view !== "roster" && (
              <p className="muted">#{selected}</p>
            )}
          </div>
          <div className="workspace-tools">
            {details && view !== "settings" && (
              <button type="button" aria-pressed={view === "roster"}
                onClick={() => setView(view === "roster" ? "thread" : "roster")}>Roster</button>
            )}
            {view !== "settings" && <button type="button" onClick={() => actions.current?.refresh()}>Refresh</button>}
            <p className="poll-status" data-health={health} role="status" aria-label="Polling status">
              <span aria-hidden="true">{health === "live" ? "●" : health === "stale" ? "◐" : "○"}</span> {health}
            </p>
          </div>
        </header>
        <div className="workspace-pane">
          {issue && <p className="error workspace-note" role="alert">{issue}</p>}
          {view === "settings" && settings}
          {view !== "settings" && !selected && (
            <p className="workspace-note muted">Select a channel to {view === "tasks" ? "read your inbox" : view === "activity" ? "see recent stream events" : "open its thread"}.</p>
          )}
          {view !== "settings" && selected && !details && !issue && <p className="workspace-note muted" role="status">Loading {selected}…</p>}
          {selected && (
            <SelectedPod key={selected} pod={selected} sessionId={sessionId} actor={initial.actor}
              view={view} role={membership?.role} purpose={membership?.purpose} details={details} fresh={fresh}
              refresh={() => actions.current?.refresh()}
              markStale={() => actions.current?.markStale(selected)}
              denyAccess={() => actions.current?.denyAccess(selected)}
              onConnectionLost={onConnectionLost} />
          )}
        </div>
      </div>
    </main>
  );
}

type Compose = { kind: "send" | "steer" } | { kind: "reply"; parent: ThreadMessage };

function ThreadHistory({ thread, locked, now, visible, chooseReply }: {
  thread: ThreadMessage[];
  locked: boolean;
  now: number;
  visible: boolean;
  chooseReply: (message: ThreadMessage) => void;
}) {
  const scrollArea = useRef<HTMLDivElement>(null);
  const follow = useRef(true);
  const last = thread.at(-1)?.id;
  const today = new Date(now).toDateString();

  useLayoutEffect(() => {
    const area = scrollArea.current;
    if (visible && follow.current && area) area.scrollTop = area.scrollHeight;
  }, [last, visible]);

  return (
    <div className="thread-history" ref={scrollArea} onScroll={(event) => {
      const area = event.currentTarget;
      follow.current = area.scrollHeight - area.clientHeight - area.scrollTop < 24;
    }}>
      {thread.length === 0 ? <p className="muted">No messages yet.</p> : (
        <ol className="messages" role="list">
          {thread.map((message, index) => {
            const date = new Date(message.timestamp);
            const day = date.toDateString();
            const previous = thread[index - 1];
            const startsDay = !previous || new Date(previous.timestamp).toDateString() !== day;
            return (
              <li className="thread-message" key={message.id}>
                {startsDay && Number.isFinite(date.getTime()) && (
                  <div className="date-divider">{day === today ? "today" : shortDate.format(date)}</div>
                )}
                <Message message={message} now={now} />
                <button type="button" className="reply-link" disabled={locked}
                  aria-label={`Reply to #${message.seq}`} onClick={() => chooseReply(message)}>Reply</button>
              </li>
            );
          })}
        </ol>
      )}
    </div>
  );
}

function SelectedPod({ pod, sessionId, actor, view, role, purpose, details, fresh, refresh, markStale, denyAccess, onConnectionLost }: {
  pod: string;
  sessionId: string;
  actor: string;
  view: View;
  role: PodList["pods"][number]["role"] | undefined;
  purpose: string | null | undefined;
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
  const draft = useRef<HTMLTextAreaElement>(null);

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
  const canSend = !locked && Boolean(body.trim() && (steering ? stream : selectedRecipients.length));
  const now = Date.now();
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
    draft.current?.focus();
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
    <>
      <section className="view-panel roster" aria-labelledby="roster-heading" hidden={view !== "roster"}>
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
      <section className="thread" aria-labelledby="thread-heading" hidden={view !== "thread"}>
        <h2 id="thread-heading" className="visually-hidden">Thread</h2>
        {purpose && <p className="thread-purpose muted">{purpose}</p>}
        <ThreadHistory thread={details.thread} locked={locked} now={now} visible={view === "thread"} chooseReply={chooseReply} />
        <form className="composer" onSubmit={send} autoComplete="off">
          <fieldset disabled={locked}>
            <label className="visually-hidden" htmlFor="message-draft">Message</label>
            <textarea id="message-draft" ref={draft} rows={2} value={body} placeholder={`Message #${pod}…`}
              aria-describedby="composer-hint"
              onChange={(event) => setBody(event.currentTarget.value)} required
              onKeyDown={(event) => {
                if (event.key !== "Enter" || event.shiftKey || event.nativeEvent.isComposing) return;
                event.preventDefault();
                if (canSend) event.currentTarget.form?.requestSubmit();
              }} />
            <div className="compose-fields">
              {compose.kind === "reply" && (
                <p>Replying to #{compose.parent.seq} from {compose.parent.from}</p>
              )}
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
            </div>
            <div className="compose-toolbar">
              {owner && !steering && (
                <button type="button" onClick={() => setCompose({ kind: "steer" })}>Steer a stream</button>
              )}
              {compose.kind !== "send" && (
                <button type="button" onClick={() => {
                  setCompose({ kind: "send" });
                  setTo([]);
                }}>New message</button>
              )}
              <p className="field-note" id="composer-hint">Enter to send · Shift+Enter for a new line</p>
              <button className="primary" type="submit" disabled={!canSend}>
                {steering ? "Send steer" : compose.kind === "reply" ? "Send reply" : "Send"}
              </button>
            </div>
          </fieldset>
        </form>
        {!rosterWrite && writeFeedback}
      </section>
      <section className="view-panel" aria-labelledby="inbox-heading" hidden={view !== "tasks"}>
        <h2 id="inbox-heading">Inbox</h2>
        {details.inbox.length === 0 ? <p>Your inbox is empty.</p> : (
          <ul className="messages" role="list">
            {details.inbox.map((item) => <InboxEntry key={item.message.id} item={item} now={now} />)}
          </ul>
        )}
      </section>
      {view === "activity" && (
        <section className="view-panel" aria-label="Activity">
          <h2>Recent stream events</h2>
          <StreamActivity thread={details.thread} now={now} />
        </section>
      )}
    </>
  );
}

function StreamActivity({ thread, now }: { thread: ThreadMessage[]; now: number }) {
  const events = thread.filter(({ content }) => "stream" in content).slice(-20).reverse();
  return events.length === 0 ? <p className="muted">No stream events yet.</p> : (
    <ol className="messages" role="list">
      {events.map((message) => <li key={message.id}><Message message={message} now={now} /></li>)}
    </ol>
  );
}
