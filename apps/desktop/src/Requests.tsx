import { useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { errorMessage, type JoinRequest, type JoinRole, type PodList } from "./ipc";
import { invoke } from "@tauri-apps/api/core";
import { messageId } from "./usePodWrites";

type JoinAction =
  | { kind: "request" | "withdraw" }
  | { kind: "approve"; role: JoinRole }
  | { kind: "deny"; reason?: string };
type JoinWrite = { pod: string; id: string; action: JoinAction };

function decision(write: JoinWrite) {
  return write.action.kind === "approve" || write.action.kind === "deny";
}

function refusal(failure: unknown) {
  switch (failure) {
    case "accessDenied": return "You no longer have access to this action, or the channel is unavailable.";
    case "invalidWrite": return "Check the full channel ID and any denial reason (1–256 UTF-8 bytes without control characters).";
    case "joinConflict": return "This join request conflicts with the current state.";
    case "joinPending": return "You already have a pending request for this channel.";
    case "joinIneligible": return "You are ineligible to request access to this channel.";
    case "requestTooLarge": return errorMessage(failure);
  }
}

export default function Requests({ listing, requests, live, sessionId, refresh, connectionLost }: {
  listing: PodList | null;
  requests: Map<string | null, JoinRequest[]>;
  live: boolean;
  sessionId: string;
  refresh: (deniedScope?: string) => void;
  connectionLost: (failure: "authentication" | "disconnected") => void;
}) {
  const [channel, setChannel] = useState("");
  const [busy, setBusy] = useState(false);
  const [retry, setRetry] = useState<JoinWrite | null>(null);
  const [error, setError] = useState<string | null>(null);
  const active = useRef<JoinWrite | null>(null);
  const mine = requests.get(null);
  const ready = live && mine !== undefined;
  const owned = listing?.pods.filter(({ role }) => role === "owner") ?? [];
  const canReview = (pod: string) => owned.some(({ id }) => id === pod) && requests.has(pod);
  const myGroups = new Map<string, JoinRequest[]>();
  for (const request of mine ?? []) {
    const group = myGroups.get(request.pod) ?? [];
    group.push(request);
    myGroups.set(request.pod, group);
  }

  useLayoutEffect(() => () => { active.current = null; }, []);
  useLayoutEffect(() => {
    const write = active.current ?? retry;
    if (write && decision(write)
      && ((listing && !listing.pods.some(({ id, role }) => id === write.pod && role === "owner"))
        || (mine && !requests.has(write.pod)))) {
      active.current = null;
      setBusy(false);
      setRetry(null);
      setError("You no longer have access to review this channel.");
    }
  }, [listing, mine, requests, retry]);

  async function submit(write: JoinWrite) {
    if (!ready || active.current || (retry && retry !== write) || (decision(write) && !canReview(write.pod))) return;
    active.current = write;
    setBusy(true);
    setError(null);
    try {
      await invoke("write_join_request", { request: { sessionId, input: write } });
      if (active.current !== write) return;
      if (write.action.kind === "request") setChannel("");
      setRetry(null);
      refresh();
    } catch (failure: unknown) {
      if (active.current !== write) return;
      if (failure === "authentication" || failure === "disconnected") {
        connectionLost(failure);
        return;
      }
      const reason = refusal(failure);
      setRetry(reason ? null : write);
      setError(reason ?? "Relay could not confirm the action. Retry to resend the same request.");
      refresh(failure === "accessDenied" && decision(write) ? write.pod : undefined);
    } finally {
      if (active.current === write) {
        active.current = null;
        setBusy(false);
      }
    }
  }

  const locked = !ready || busy || retry !== null;
  return (
    <section className="view-panel requests" aria-label="Requests">
      <form onSubmit={(event) => {
        event.preventDefault();
        const pod = channel.trim().replace(/^#/, "");
        if (pod) void submit({ pod, id: messageId(), action: { kind: "request" } });
      }}>
        <label htmlFor="request-channel">Full channel ID</label>
        <div className="actions">
          <input id="request-channel" required maxLength={258} spellCheck={false}
            placeholder="#project/child" value={channel} disabled={locked}
            onChange={(event) => setChannel(event.currentTarget.value)} />
          <button type="submit" disabled={locked}>Request access</button>
        </div>
      </form>
      {busy && <p role="status">Updating request…</p>}
      {error && <p className="error" role="alert">{error}</p>}
      {retry && (
        <div className="actions">
          <button type="button" disabled={!ready || busy} onClick={() => void submit(retry)}>Retry request action</button>
          <button type="button" disabled={busy} onClick={() => { setRetry(null); setError(null); }}>Discard pending action</button>
        </div>
      )}
      <section aria-labelledby="my-requests">
        <h2 id="my-requests">My requests</h2>
        {mine?.length === 0 && <p className="muted">No requests yet.</p>}
        {mine === undefined && live && <p className="muted" role="status">Loading requests…</p>}
        {Array.from(myGroups, ([pod, records]) => (
          <section key={pod} aria-label={`My requests for #${pod}`}>
            <h3>#{pod}</h3>
            <ul>{records.map((request) => (
              <li key={request.id}>
                <RequestState request={request} />
                {request.state.status === "pending" && <button type="button" disabled={locked}
                  onClick={() => void submit({ pod, id: request.id, action: { kind: "withdraw" } })}>Withdraw</button>}
              </li>
            ))}</ul>
          </section>
        ))}
      </section>
      {owned.some(({ id }) => canReview(id)) && (
        <section aria-labelledby="owner-queues">
          <h2 id="owner-queues">Owner queues</h2>
          {owned.filter(({ id }) => canReview(id)).map(({ id: pod }) => {
            const parent = pod.split("/")[0];
            const canDelegate = parent !== pod && owned.some(({ id }) => id === parent);
            const records = requests.get(pod);
            return (
              <section key={pod} aria-label={`Owner queue for #${pod}`}>
                <h3>#{pod}</h3>
                {records?.length === 0 && <p className="muted">No requests.</p>}
                <ul>{records?.map((request) => (
                  <li key={request.id}>
                    <strong>{request.requester}</strong>
                    <RequestState request={request} />
                    {request.state.status === "pending" && <DecisionControls disabled={locked}
                      canDelegate={canDelegate} submit={(action) => void submit({ pod, id: request.id, action })} />}
                  </li>
                ))}</ul>
              </section>
            );
          })}
        </section>
      )}
    </section>
  );
}

function RequestState({ request }: { request: JoinRequest }) {
  const { state } = request;
  switch (state.status) {
    case "pending": return <p>Pending</p>;
    case "withdrawn": return <p>Withdrawn</p>;
    case "approved": return <p>Approved by {state.actor} as {state.role === "worker" ? "Worker" : "Subpod owner"}</p>;
    case "denied": return <p>Denied by {state.actor}{state.reason && <> · <span>{state.reason}</span></>}</p>;
  }
}

function DecisionControls({ disabled, canDelegate, submit }: {
  disabled: boolean;
  canDelegate: boolean;
  submit: (action: JoinAction) => void;
}) {
  const [role, setRole] = useState<JoinRole>("worker");
  const [reason, setReason] = useState("");
  function approve(event: FormEvent) {
    event.preventDefault();
    submit({ kind: "approve", role: canDelegate ? role : "worker" });
  }
  return (
    <div className="request-decisions">
      <form onSubmit={approve}>
        <fieldset className="actions" disabled={disabled}>
          <label>Grant role
            <select value={canDelegate ? role : "worker"}
              onChange={(event) => setRole(event.currentTarget.value === "subpod_owner" ? "subpod_owner" : "worker")}>
              <option value="worker">Worker</option>
              {canDelegate && <option value="subpod_owner">Subpod owner</option>}
            </select>
          </label>
          <button type="submit">Approve</button>
        </fieldset>
      </form>
      <form onSubmit={(event) => {
        event.preventDefault();
        submit({ kind: "deny", ...(reason && { reason }) });
      }}>
        <fieldset className="actions" disabled={disabled}>
          <label>Denial reason (optional)
            <input value={reason} maxLength={256} onChange={(event) => setReason(event.currentTarget.value)} />
          </label>
          <button type="submit">Deny</button>
        </fieldset>
      </form>
    </div>
  );
}
