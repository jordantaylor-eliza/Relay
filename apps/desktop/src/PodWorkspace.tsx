import type { RefObject } from "react";
import type { InboxItem, PodList, ThreadMessage } from "./ipc";
import { usePodViews } from "./usePodViews";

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

export default function PodWorkspace({ initial, inFlight, onConnectionLost }: {
  initial: PodList;
  inFlight: RefObject<Promise<void> | null>;
  onConnectionLost: (failure: "authentication" | "disconnected") => void;
}) {
  const { listing, selected, details, issue, actions } = usePodViews(initial, inFlight, onConnectionLost);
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
      {details && (
        <div className="pod-views">
          <section className="panel roster" aria-labelledby="roster-heading">
            <h2 id="roster-heading">Roster</h2>
            <dl>
              <dt>Owner</dt><dd>{details.roster.owner}</dd>
              <dt>Workers</dt>
              <dd>{details.roster.workers.length === 0 ? "None" : (
                <ul>
                  {details.roster.workers.map((worker) => (
                    <li key={worker.agent}>{worker.agent} · {worker.state}</li>
                  ))}
                </ul>
              )}</dd>
            </dl>
          </section>
          <section className="panel" aria-labelledby="thread-heading">
            <h2 id="thread-heading">Thread</h2>
            {details.thread.length === 0 ? <p>No messages yet.</p> : (
              <ol className="messages">
                {details.thread.map((message) => <li key={message.id}><Message message={message} /></li>)}
              </ol>
            )}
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
      )}
    </>
  );
}
