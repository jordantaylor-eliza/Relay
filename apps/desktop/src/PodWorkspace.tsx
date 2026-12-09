import { Fragment, useCallback, useEffect, useLayoutEffect, useRef, useState, type FormEvent, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import { activeWorkers, projectOf, type ConnectedNetwork, type ConnectionStatus, type JoinRequest, type PodList, type ThreadMessage } from "./ipc";
import Requests, { JoinWriteFeedback } from "./Requests";
import { commandHelp, parseInput } from "./ircInput";
import { useProjectJoin } from "./projectJoin";
import { useJoinWrites } from "./joinWrites";
import { usePodViews, type PodDetails } from "./usePodViews";
import { messageId, requiresOwner, usePodWrites, type ClaimReceipt, type PodWrite } from "./usePodWrites";

const shortDate = new Intl.DateTimeFormat(undefined, { dateStyle: "medium" });
const clock = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
const expiry = new Intl.DateTimeFormat(undefined, { dateStyle: "short", timeStyle: "medium", hourCycle: "h23" });

function Time({ timestamp }: { timestamp: string }) {
  return <time dateTime={timestamp} title={timestamp}>{clock.format(new Date(timestamp))}</time>;
}

function Avatar({ actor }: { actor: string }) {
  return <span className="avatar" aria-hidden="true">{actor.slice(0, 1).toUpperCase()}</span>;
}

function Message({ message }: { message: ThreadMessage }) {
  const { content } = message;
  return (
    <div className="message">
      <Time timestamp={message.timestamp} />
      <strong className="nick" title={message.from}>{message.from}</strong>
      <p className="message-body">
        {"stream" in content && (
          <span className="event-kind">
            {content.type === "handoff" ? "Handoff" : content.type} · {content.stream}
          </span>
        )}
        {content.body}
      </p>
    </div>
  );
}

type ConnectionLost = (failure: "authentication" | "disconnected") => void;
type View = "thread" | "activity" | "settings" | "requests";
const noJoinRequests: JoinRequest[] = [];

export default function PodWorkspace({ networks, activeEndpoint, chooseNetwork, initialRequests, settings, onConnectionLost }: {
  networks: ConnectionStatus[];
  activeEndpoint: string | null;
  chooseNetwork: (endpoint: string) => void;
  initialRequests: boolean;
  settings: ReactNode;
  onConnectionLost: (sessionId: string, failure: Parameters<ConnectionLost>[0]) => void;
}) {
  const [view, setView] = useState<View>(initialRequests ? "requests" : "thread");
  const [collapsed, setCollapsed] = useState(false);
  const [filter, setFilter] = useState("");
  const [main, setMain] = useState<HTMLElement | null>(null);
  const [overview, setOverview] = useState<HTMLDivElement | null>(null);
  const switcher = useRef<HTMLDialogElement>(null);
  const active = networks.find(({ endpoint }) => endpoint === activeEndpoint);

  function openNetwork(endpoint: string) {
    chooseNetwork(endpoint);
    setView("thread");
  }

  useEffect(() => {
    function shortcut(event: KeyboardEvent) {
      if (!(event.metaKey || event.ctrlKey) || event.key.toLowerCase() !== "k" || event.isComposing) return;
      if (switcher.current) {
        event.preventDefault();
        switcher.current.showModal();
      }
    }
    window.addEventListener("keydown", shortcut);
    return () => window.removeEventListener("keydown", shortcut);
  }, []);

  return (
    <main className="workspace" data-collapsed={collapsed} ref={setMain}>
      <section className="sidebar" aria-labelledby="pods-heading">
        <h2 className="visually-hidden" id="pods-heading">Pods</h2>
        <header className="sidebar-header">
          <div className="brand" hidden={collapsed}>
            <h2>Relay</h2>
            <p className="tagline">AI IRC</p>
          </div>
          <button className="collapse" type="button" aria-controls="sidebar-content"
            aria-expanded={!collapsed} aria-label={collapsed ? "Expand sidebar" : "Collapse sidebar"}
            title={collapsed ? "Expand sidebar" : "Collapse sidebar"}
            onClick={() => setCollapsed(!collapsed)}>{collapsed ? "›" : "‹"}</button>
        </header>
        <div className="sidebar-content" id="sidebar-content" hidden={collapsed}>
          <nav className="workspace-nav" aria-label="Workspace">
            {active?.kind === "connected" && <button type="button" aria-pressed={view === "activity"}
              onClick={() => setView("activity")}>Activity</button>}
            <button type="button" aria-pressed={view === "requests"} onClick={() => setView("requests")}>Requests</button>
          </nav>
          <nav className="channels" aria-label="Channels">
            <h3>Channels</h3>
            {active?.kind === "connected" && <button type="button" aria-keyshortcuts="Meta+K Control+K"
              onClick={() => switcher.current?.showModal()}>Switch channel</button>}
            <input type="search" aria-label="Filter channels" placeholder="Filter channels" spellCheck={false} value={filter}
              onChange={(event) => setFilter(event.currentTarget.value)} />
            {networks.map((network) => <section className="network-group" key={network.endpoint}
              aria-label={`${network.name} · ${network.endpoint}`}>
              <h4><button type="button" title={network.endpoint} aria-pressed={network === active}
                onClick={() => openNetwork(network.endpoint)}>{network.name}</button></h4>
              <p className="muted network" title={network.endpoint}>{network.endpoint}</p>
              {network.kind === "disconnected" ? <p className="muted network">Disconnected</p>
                : main && <NetworkWorkspace key={network.sessionId} network={network} active={network === active}
                  view={view} filter={filter} main={main} overview={overview} switcher={switcher}
                  openNetwork={() => openNetwork(network.endpoint)} onConnectionLost={onConnectionLost} />}
            </section>)}
            <span id="unread-description" hidden>Unread messages</span>
          </nav>
          <footer className="sidebar-footer">
            <button type="button" aria-pressed={view === "settings"} onClick={() => setView("settings")}>Settings</button>
          </footer>
        </div>
      </section>
      {view === "requests" ? <div className="workspace-main">
        <header className="workspace-header">
          <div className="workspace-title"><h1>Requests</h1></div>
        </header>
        <div className="workspace-pane" ref={setOverview}>
          {networks.filter(({ kind }) => kind === "disconnected").map((network) =>
            <section className="view-panel" key={network.endpoint} aria-label={`${network.name} · ${network.endpoint}`}>
              <h2>{network.name}</h2><p>{network.endpoint} · Disconnected</p>
            </section>)}
        </div>
      </div> : (view === "settings" || active?.kind !== "connected") && <div className="workspace-main">
        <header className="workspace-header"><h1>Settings</h1></header>
        <div className="workspace-pane">{settings}</div>
      </div>}
    </main>
  );
}

function NetworkWorkspace({ network, active, view, filter, main, overview, switcher, openNetwork, onConnectionLost }: {
  network: ConnectedNetwork;
  active: boolean;
  view: View;
  filter: string;
  main: HTMLElement;
  overview: HTMLDivElement | null;
  switcher: RefObject<HTMLDialogElement | null>;
  openNetwork: () => void;
  onConnectionLost: (sessionId: string, failure: Parameters<ConnectionLost>[0]) => void;
}) {
  const { endpoint, name, listing: initial, sessionId } = network;
  const connectionLost = useCallback<ConnectionLost>((failure) => onConnectionLost(sessionId, failure), [onConnectionLost, sessionId]);
  const requestIds = useRef(new Map<string, string>()).current;
  const [switchQuery, setSwitchQuery] = useState("");
  const [showRoster, setShowRoster] = useState(window.innerWidth >= 760);
  useEffect(() => {
    const wide = window.matchMedia?.("(min-width: 760px)");
    const resize = (event: MediaQueryListEvent) => setShowRoster(event.matches);
    wide?.addEventListener("change", resize);
    return () => wide?.removeEventListener("change", resize);
  }, []);

  const { listing, selected, details, joinRequests, pendingCounts, issue, fresh, health, actions, unread } =
    usePodViews(initial, sessionId, connectionLost, network.setup?.pod);
  const reviewing = view === "requests";
  useLayoutEffect(() => {
    actions.current?.showRequests(reviewing);
  }, [actions, reviewing]);
  function openChannel(pod: string) {
    openNetwork();
    actions.current?.select(pod);
  }
  const membership = listing?.pods.find((pod) => pod.id === selected);
  function matches(id: string, query: string) {
    return id.toLowerCase().includes(query.trim().toLowerCase().replace(/^#/, ""));
  }
  const switchResults = listing?.pods.filter(({ id }) => matches(id, switchQuery)) ?? [];
  function switchTo(id: string) {
    switcher.current?.close();
    openChannel(id);
  }

  const groups = new Map<string, PodList["pods"]>();
  for (const pod of listing?.pods ?? []) {
    const parent = projectOf(pod.id);
    const group = groups.get(parent) ?? [];
    if (pod.id === parent) group.unshift(pod);
    else group.push(pod);
    groups.set(parent, group);
  }

  return (
    <>
      <div className="identity network">
        <Avatar actor={initial.actor} />
        <div><span className="muted">as </span><strong>{initial.actor}</strong>
          {active && membership && <div className="identity-role">{membership.role}</div>}
        </div>
      </div>
      {!issue && listing?.pods.length === 0 && <p className="muted">This agent has no accessible pods.</p>}
      {Array.from(groups, ([parent, pods]) => {
        const filtered = pods.filter(({ id }) => matches(id, filter));
        if (!filtered.length) return null;
        const unreadCount = pods.filter(({ id }) => unread.has(id)).length;
        const pending = pendingCounts.get(parent);
        return <details key={parent} className="project-group" open>
          <summary><span>{parent}</span>
            <small>{unreadCount} unread{pending !== undefined && ` · ${pending} pending`}</small>
          </summary>
          <ul className="channel-group" role="list" aria-label={parent}>
            {filtered.map((pod) => {
              const lane = pod.id !== parent;
              const isUnread = unread.has(pod.id);
              const description = [isUnread && "Unread messages", `#${pod.id}`, pod.role, pod.purpose]
                .filter(Boolean).join(" · ");
              return (
                <li key={pod.id}>
                  <button type="button" aria-label={`#${pod.id}`} aria-pressed={active && selected === pod.id}
                    aria-describedby={isUnread ? "unread-description" : undefined}
                    className={lane ? "lane" : "parent-pod"}
                    title={description}
                    onClick={() => openChannel(pod.id)}>
                    <span className="channel-name">#{lane ? pod.id.slice(parent.length + 1) : pod.id}</span>
                    {isUnread && <span className="unread" aria-hidden="true">●</span>}</button>
                </li>
              );
            })}
          </ul>
        </details>;
      })}
      {createPortal(<>
        {active && (
          <dialog ref={switcher} aria-labelledby="switch-heading" className="channel-switcher" onClose={() => setSwitchQuery("")}>
            <h2 id="switch-heading">Switch channel</h2>
            <form onSubmit={(event) => {
              event.preventDefault();
              if (switchResults[0]) switchTo(switchResults[0].id);
            }}>
              <label htmlFor="switch-query">Find a channel</label>
              <input id="switch-query" autoFocus spellCheck={false} value={switchQuery}
                onChange={(event) => setSwitchQuery(event.currentTarget.value)} />
            </form>
            {switchResults.length === 0 && <p className="muted">No matching channels.</p>}
            <ul className="switch-results" aria-label="Matching channels">
              {switchResults.map(({ id }) => <li key={id}>
                <button type="button" onClick={() => switchTo(id)}>#{id}</button>
              </li>)}
            </ul>
            <button type="button" onClick={() => switcher.current?.close()}>Cancel</button>
          </dialog>
        )}
          <div className="workspace-main" hidden={!active || view === "requests" || view === "settings"}>
            <header className="workspace-header">
              <div className="workspace-title">
                <h1>{view === "activity" ? "Activity" : selected ? `#${selected}` : "Relay"}</h1>
                <p className="muted" title={endpoint}>{name} · {endpoint}</p>
                {selected && view === "activity" && (
                  <p className="muted">#{selected}</p>
                )}
              </div>
              <div className="workspace-tools">
                {details && view === "thread" && (
                  <button type="button" aria-label="Toggle nick list" aria-expanded={showRoster} aria-controls="roster"
                    onClick={() => setShowRoster(!showRoster)}>Nicks</button>
                )}
                <button type="button" onClick={() => actions.current?.refresh()}>Refresh</button>
                <p className="poll-status" data-health={health} role="status" aria-label="Polling status">
                  <span aria-hidden="true">{health === "live" ? "●" : health === "stale" ? "◐" : "○"}</span> {health}
                </p>
              </div>
            </header>
            <div className="workspace-pane">
              {issue && <p className="error workspace-note" role="alert">{issue}</p>}
              {(view === "thread" || view === "activity") && !selected && !issue && (
                <p className="workspace-note muted">{listing?.pods.length === 0
                  ? <>Create the first parent pod on your host with <code>relay pod create POD_ID</code> using your pinned identity, or ask the owner for the exact pod ID.</>
                  : <>Select a channel to {view === "activity" ? "see recent stream events" : "open its thread"}.</>}</p>
              )}
              {(view === "thread" || view === "activity") && selected && !details && !issue && <p className="workspace-note muted" role="status">Loading {selected}…</p>}
              <SelectedPod key={selected ?? ""} visible={active && view !== "settings" && view !== "requests"} pod={selected} sessionId={sessionId} actor={initial.actor}
                view={view} showRoster={showRoster} purpose={membership?.purpose} details={details} fresh={selected ? fresh : health === "live"}
                joinRequests={joinRequests} listing={listing} requestIds={requestIds} openChannel={openChannel}
                refreshRequests={(scope) => actions.current?.refreshRequests(scope)}
                markSeen={(seq) => { if (selected) actions.current?.markSeen(selected, seq); }}
                onClaim={(id, receipt) => { if (selected) actions.current?.acknowledgeClaim(selected, id, receipt); }}
                refresh={() => actions.current?.refresh()}
                markStale={() => { if (selected) actions.current?.markStale(selected); }}
                denyAccess={() => { if (selected) actions.current?.denyAccess(selected); }}
                onConnectionLost={connectionLost} />
            </div>
          </div>
      </>, main)}
      {overview && createPortal(<Requests network={network} active={active} listing={listing}
        requests={joinRequests} health={health} sessionId={sessionId}
        refresh={(scope) => actions.current?.refreshRequests(scope)} refreshNetwork={() => actions.current?.refresh()}
        connectionLost={connectionLost} requestIds={requestIds} />, overview)}
    </>
  );
}

type Compose = { kind: "send" | "steer" } | { kind: "reply"; parent: ThreadMessage };

function ThreadHistory({ thread, notices, joinRequests, locked, visible, chooseReply, markSeen }: {
  thread: ThreadMessage[];
  notices: PodDetails["notices"];
  joinRequests: JoinRequest[];
  locked: boolean;
  visible: boolean;
  chooseReply: (message: ThreadMessage) => void;
  markSeen: (seq: string) => void;
}) {
  const scrollArea = useRef<HTMLDivElement>(null);
  const follow = useRef(true);
  const last = thread.at(-1)?.seq;
  const today = new Date().toDateString();

  useLayoutEffect(() => {
    const area = scrollArea.current;
    if (!visible || !follow.current || !area) return;
    area.scrollTop = area.scrollHeight;
    if (last !== undefined) markSeen(last);
  });

  const pending = joinRequests.filter(({ state }) => state.status === "pending");

  function membershipRows(after?: string) {
    return notices.get(after)?.map((notice, index) => (
      <li className="membership-notice" key={`notice-${after}-${index}`}>
        <Time timestamp={notice.timestamp} />{" "}
        {notice.kind === "claim"
          ? <span role="status">Claimed {notice.id}. Expires <time dateTime={notice.receipt.expires_at}>
            {expiry.format(new Date(notice.receipt.expires_at))}</time> local time.</span>
          : <span>{notice.nick} {notice.kind}</span>}
      </li>
    ));
  }

  return (
    <div className="thread-history" role="region" aria-label="Scrollback" tabIndex={0} ref={scrollArea} onScroll={(event) => {
      if (!visible) return;
      const area = event.currentTarget;
      follow.current = area.scrollHeight - area.clientHeight - area.scrollTop <= 1;
      if (follow.current && last !== undefined) markSeen(last);
    }}>
      {thread.length === 0 && notices.size === 0 && pending.length === 0 ? <p className="muted">No messages yet.</p> : (
        <ol className="messages" role="list">
          {membershipRows()}
          {thread.map((message, index) => {
            const date = new Date(message.timestamp);
            const day = date.toDateString();
            const previous = thread[index - 1];
            const startsDay = !previous || new Date(previous.timestamp).toDateString() !== day;
            return (
              <Fragment key={message.id}>
                <li className={message.content.type === "handoff" ? "thread-message handoff" : "thread-message"}>
                  {startsDay && <div className="date-divider">{day === today ? "today" : shortDate.format(date)}</div>}
                  <div className="thread-row">
                    <Message message={message} />
                    <button type="button" className="reply-link" disabled={locked}
                      aria-label={`Reply to #${message.seq}`} onClick={() => chooseReply(message)}>Reply</button>
                  </div>
                </li>
                {membershipRows(message.seq)}
              </Fragment>
            );
          })}
          {pending.map(({ id, created_at, requester }) => (
            <li className="membership-notice" key={id}>
              <Time timestamp={created_at} /> <span>{requester} requested access</span>
            </li>
          ))}
        </ol>
      )}
    </div>
  );
}

function SelectedPod({ visible, pod, sessionId, actor, view, showRoster, purpose, details, joinRequests, listing,
  requestIds, openChannel, refreshRequests, fresh, markSeen, refresh, markStale, denyAccess, onConnectionLost, onClaim }: {
  visible: boolean;
  pod: string | null;
  sessionId: string;
  actor: string;
  view: View;
  showRoster: boolean;
  purpose: string | null | undefined;
  details: PodDetails | null;
  joinRequests: Map<string | null, JoinRequest[]>;
  listing: PodList | null;
  requestIds: Map<string, string>;
  openChannel: (pod: string) => void;
  refreshRequests: (deniedScope?: string) => void;
  onClaim: (id: string, receipt: ClaimReceipt) => void;
  fresh: boolean;
  markSeen: (seq: string) => void;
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
  const [feedback, setFeedback] = useState<{ kind: "error" | "notice"; text: string } | null>(null);
  const draft = useRef<HTMLInputElement>(null);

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

  const writes = usePodWrites({ pod, sessionId, fresh, refresh, markStale, denyAccess, onConnectionLost, onFinish: finish, onClaim });
  const joins = useJoinWrites({
    listing, requests: joinRequests, ready: fresh && listing !== null, sessionId, refresh: refreshRequests,
    connectionLost: onConnectionLost, requestIds, onSuccess: ({ action }) => {
      setBody("");
      setFeedback({ kind: "notice", text: action.kind === "request" ? "Join request submitted. See Requests for its status." : "Request updated." });
    },
  });
  const projectJoin = useProjectJoin({
    listing, enabled: visible && view === "thread", ready: fresh && listing !== null, sessionId,
    requestIds, refresh: refreshRequests, connectionLost: onConnectionLost,
  });
  if (!visible || (pod && !details)) return null;

  const roster = details?.roster;
  const owner = roster?.owner === actor || Boolean(roster?.delegated_owners.includes(actor));
  const locked = !fresh || writes.busy || writes.retry !== null || joins.busy || joins.retry !== null || projectJoin.locked;
  const nicks = roster ? [
    { agent: roster.owner, marker: "~", role: "Parent owner" },
    ...roster.delegated_owners.map((agent) => ({ agent, marker: "@", role: "Delegated owner" })),
    ...activeWorkers(roster).map((agent) => ({ agent, marker: "+", role: "Worker" })),
  ] : [];
  const recipients = nicks.map(({ agent }) => agent).filter((member) => member !== actor);
  const selectedRecipients = recipients.filter((member) => to.includes(member));
  const steering = compose.kind === "steer" && owner;
  const canSend = !locked && Boolean(body.trim() && (body.startsWith("/") || (steering ? stream : selectedRecipients.length)));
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
            <button type="button" disabled={!fresh || (!owner && requiresOwner(progress.write))}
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
    const input = parseInput(body);
    const refuse = (text: string) => setFeedback({ kind: "error", text });
    function notice(text: string) {
      setBody("");
      setFeedback({ kind: "notice", text });
    }
    setFeedback(null);
    if (input.kind === "invalid") return refuse("Unknown command or invalid syntax. Enter /help for command syntax.");
    if (input.kind === "help") return notice(commandHelp);
    if (input.kind === "join") {
      if (listing?.pods.some(({ id }) => id === input.pod)) {
        setBody("");
        openChannel(input.pod);
      } else {
        void joins.request(input.pod);
      }
      return;
    }
    if (input.kind === "joinProject") {
      setBody("");
      void projectJoin.preview(input.parent);
      return;
    }
    if (!pod) return refuse("Select a channel or enter /join #POD.");
    switch (input.kind) {
      case "topic":
        return notice(purpose ?? "No purpose is set for this channel.");
      case "decision": {
        const scope = input.action.kind === "withdraw" ? null : pod;
        const write = { pod, id: input.id, action: input.action };
        if (!joins.allowed(write) || !joinRequests.get(scope)?.some(
          ({ id, pod: channel, state }) => id === input.id && channel === pod && state.status === "pending",
        )) {
          return refuse("No pending request is available for this action in this channel. Check Requests.");
        }
        void joins.submit(write);
        break;
      }
      case "claim":
        void writes.submit({ command: "claim", input: { id: input.id } });
        break;
      case "msg":
      case "handoff": {
        const all = input.kind === "handoff" && input.nick === "--all";
        const isRecipient = recipients.includes(input.nick) || (input.kind === "msg" && input.nick === actor);
        if (all ? !owner : !isRecipient) {
          return refuse(all ? "Only channel owners can hand off to all members." : "Choose a current member of this channel.");
        }
        const message = { id: messageId(), body: input.body };
        if (input.kind === "msg") {
          void writes.submit({ command: "send", input: { ...message, to: [input.nick] } });
        } else {
          const address = all ? { all: true } as const : { to: [input.nick] satisfies [string] };
          void writes.submit({ command: "handoff", input: { ...message, stream: input.stream, ...address } });
        }
        break;
      }
      case "steer":
        if (!owner) return refuse("Only channel owners can steer a stream.");
        void writes.submit({ command: "steer", input: { id: messageId(), body: input.body, stream: input.stream } });
        break;
      case "text": {
        const message = { id: messageId(), body: input.body };
        if (steering && /^[A-Za-z0-9_-]{1,128}$/.test(stream)) {
          void writes.submit({ command: "steer", input: { ...message, stream } });
        } else if (compose.kind === "reply" && selectedRecipients.length) {
          void writes.submit({ command: "reply", input: { ...message, to: selectedRecipients, parent: compose.parent.id } });
        } else if (compose.kind === "send" && selectedRecipients.length) {
          void writes.submit({ command: "send", input: { ...message, to: selectedRecipients } });
        } else {
          return refuse(steering ? "Enter a valid stream ID." : "Choose at least one recipient.");
        }
      }
    }
  }

  return (
    <>
      <div className="channel-layout" hidden={view !== "thread"}>
        <section className="thread" aria-labelledby="thread-heading">
          <h2 id="thread-heading" className="visually-hidden">{pod ? "Thread" : "IRC input"}</h2>
          {purpose && <p className="thread-purpose muted">{purpose}</p>}
          {details && <ThreadHistory thread={details.thread} notices={details.notices}
            joinRequests={view === "thread" && listing?.pods.some(({ id, role }) => id === pod && role === "owner")
              ? joinRequests.get(pod) ?? noJoinRequests : noJoinRequests}
            locked={locked} visible={view === "thread"} chooseReply={chooseReply} markSeen={markSeen} />}
          <form className="composer" onSubmit={send} autoComplete="off">
            <fieldset disabled={locked}>
              {pod && <div className="compose-fields">
                {compose.kind === "reply" && (
                  <p>Replying to #{compose.parent.seq} from {compose.parent.from}</p>
                )}
                {steering ? (
                  <>
                    <label htmlFor="message-stream">Stream</label>
                    <input id="message-stream" value={stream} onChange={(event) => setStream(event.currentTarget.value)}
                      required={!body.startsWith("/")} maxLength={128} pattern={body.startsWith("/") ? undefined : "[A-Za-z0-9_\\-]{1,128}"} spellCheck={false} />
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
              </div>}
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
                <p className="field-note" id="composer-hint">Enter to send</p>
              </div>
              <div className="compose-line">
                <label className="visually-hidden" htmlFor="message-draft">Message</label>
                <input id="message-draft" ref={draft} value={body} placeholder={pod ? `Message #${pod}…` : "/join #POD"}
                  aria-describedby="composer-hint"
                  onChange={(event) => { setBody(event.currentTarget.value); setFeedback(null); }} required
                  onKeyDown={(event) => {
                    if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
                    event.preventDefault();
                    if (!event.shiftKey && canSend) event.currentTarget.form?.requestSubmit();
                  }} />
                <button className="primary" type="submit" disabled={!canSend}>
                  {steering ? "Send steer" : compose.kind === "reply" ? "Send reply" : "Send"}
                </button>
              </div>
            </fieldset>
          </form>
          {!rosterWrite && writeFeedback}
          {feedback && <p className={feedback.kind === "error" ? "error" : "command-feedback"}
            role={feedback.kind === "error" ? "alert" : "status"}>{feedback.text}</p>}
          <JoinWriteFeedback ready={fresh} writes={joins} />
          {projectJoin.controls}
        </section>
        {details && <section className="roster" id="roster" aria-labelledby="roster-heading" hidden={!showRoster}>
          <h2 id="roster-heading"><span className="visually-hidden">Roster</span><span aria-hidden="true">Nicks</span></h2>
          <ul className="nick-list" role="list">
            {nicks.map(({ agent, marker, role }) => (
              <li key={agent} className="nick-entry">
                <span className="nick" title={agent}><span className="mode" aria-hidden="true">{marker}</span>{agent}</span>
                <span className="visually-hidden">{role}</span>
                {owner && marker === "+" && (
                  <button type="button" className="revoke-link" disabled={locked || revoke !== null}
                    aria-label={`Revoke ${agent}`} onClick={() => setRevoke(agent)}>Revoke</button>
                )}
              </li>
            ))}
          </ul>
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
        </section>}
      </div>
      {view === "activity" && details && (
        <section className="view-panel" aria-label="Activity">
          <h2>Recent stream events</h2>
          <StreamActivity thread={details.thread} />
        </section>
      )}
    </>
  );
}

function StreamActivity({ thread }: { thread: ThreadMessage[] }) {
  const events = thread.filter(({ content }) => "stream" in content).slice(-20).reverse();
  return events.length === 0 ? <p className="muted">No stream events yet.</p> : (
    <ol className="messages" role="list">
      {events.map((message) => <li key={message.id}><Message message={message} /></li>)}
    </ol>
  );
}
