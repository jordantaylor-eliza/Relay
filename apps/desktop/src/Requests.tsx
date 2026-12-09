import { useId, useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { projectOf, type ApprovalResult, type JoinRequest, type JoinRole, type PodList, type Profile } from "./ipc";
import { canDelegateJoin, useJoinWrites, type JoinAction } from "./joinWrites";

export default function Requests({ network, active, listing, requests, health, sessionId, refresh, refreshNetwork, connectionLost, requestIds }: {
  network: Profile;
  active: boolean;
  listing: PodList | null;
  requests: Map<string | null, JoinRequest[]>;
  health: "live" | "stale" | "offline";
  sessionId: string;
  requestIds: Map<string, string>;
  refresh: (deniedScope?: string) => void;
  refreshNetwork: () => void;
  connectionLost: (failure: "authentication" | "disconnected") => void;
}) {
  const label = `${network.name} · ${network.endpoint}`;
  const channelId = useId();
  const [channel, setChannel] = useState("");
  const mine = requests.get(null);
  const live = health === "live";
  const ready = live && mine !== undefined;
  const owned = listing?.pods.filter(({ role }) => role === "owner") ?? [];
  const canReview = (pod: string) => owned.some(({ id }) => id === pod) && requests.has(pod);
  const projects = new Map<string, string[]>();
  for (const { id } of owned) {
    if (!canReview(id)) continue;
    const project = projectOf(id);
    projects.set(project, [...(projects.get(project) ?? []), id]);
  }
  const myGroups = new Map<string, JoinRequest[]>();
  for (const request of mine ?? []) {
    const group = myGroups.get(request.pod) ?? [];
    group.push(request);
    myGroups.set(request.pod, group);
  }

  const writes = useJoinWrites({
    listing, requests, ready, sessionId, refresh, connectionLost, requestIds,
    onSuccess: ({ action }) => { if (action.kind === "request") setChannel(""); },
  });
  const { busy, retry, submit, request } = writes;

  const locked = !ready || busy || retry !== null;
  return (
    <section className="view-panel requests" aria-label={label}>
      <h2>{network.name}</h2>
      <p className="muted">{network.endpoint} · {listing?.actor} · {live ? "Connected" : health === "offline" ? "Offline" : "Stale"}</p>
      <button type="button" title={label} onClick={refreshNetwork}>Refresh</button>
      {active && <form onSubmit={(event) => {
        event.preventDefault();
        const pod = channel.trim().replace(/^#/, "");
        if (pod) void request(pod);
      }}>
        <label htmlFor={channelId}>Full channel ID</label>
        <div className="actions">
          <input id={channelId} required maxLength={258} spellCheck={false}
            placeholder="#project/child" value={channel} disabled={locked}
            onChange={(event) => setChannel(event.currentTarget.value)} />
          <button type="submit" disabled={locked}>Request access</button>
        </div>
      </form>}
      <JoinWriteFeedback ready={ready} writes={writes} network={label} />
      {active && <section aria-label="My requests">
        <h3>My requests</h3>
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
      </section>}
      {owned.some(({ id }) => canReview(id)) && (
        <section aria-label="Owner queues">
          <h3>Owner queues</h3>
          {Array.from(projects, ([project, scopes]) => (
            <section key={project} aria-label={`Owner queues for ${project}`}>
              <h4>{project}</h4>
              {scopes.includes(project) && <ProjectApproval key={scopes.join(",")} parent={project} network={label}
                pending={scopes.flatMap((scope) => requests.get(scope) ?? []).filter(({ state }) => state.status === "pending")}
                ready={!locked} sessionId={sessionId} refresh={refresh} connectionLost={connectionLost} />}
              {scopes.map((pod) => {
                const canDelegate = canDelegateJoin(listing, pod);
                const records = requests.get(pod);
                return (
                  <section key={pod} aria-label={`Owner queue for #${pod}`}>
                    <h5>#{pod}</h5>
                    {records?.length === 0 && <p className="muted">No requests.</p>}
                    <ul>{records?.map((request) => (
                      <li key={request.id}>
                        <strong>{request.requester}</strong>
                        <RequestState request={request} />
                        {request.state.status === "pending" && <DecisionControls disabled={locked} network={label}
                          canDelegate={canDelegate} submit={(action) => void submit({ pod, id: request.id, action })} />}
                      </li>
                    ))}</ul>
                  </section>
                );
              })}
            </section>
          ))}
        </section>
      )}
    </section>
  );
}

const approvalLabels = {
  approved: "Approved as Worker",
  stale: "Request no longer exists",
  conflict: "Request already decided or changed",
  unauthorized: "Approval unauthorized",
  failed: "Approval failed",
};

function ProjectApproval({ parent, network, pending, ready, sessionId, refresh, connectionLost }: {
  network: string;
  parent: string;
  pending: JoinRequest[];
  ready: boolean;
  sessionId: string;
  refresh: (deniedScope?: string) => void;
  connectionLost: (failure: "authentication" | "disconnected") => void;
}) {
  const [review, setReview] = useState<JoinRequest[] | null>(null);
  const [results, setResults] = useState<ApprovalResult[] | null>(null);
  const [uncertain, setUncertain] = useState(false);
  const [busy, setBusy] = useState(false);
  const active = useRef(false);
  const submitting = useRef(false);
  useLayoutEffect(() => {
    active.current = true;
    return () => { active.current = false; };
  }, []);

  async function confirm() {
    if (!review || !ready || submitting.current || results) return;
    submitting.current = true;
    setBusy(true);
    setUncertain(false);
    try {
      const outcomes = await invoke<ApprovalResult[]>("approve_project", {
        request: { sessionId, input: { parent, requests: review.map(({ pod, id }) => ({ pod, id })) } },
      });
      if (!active.current) return;
      setResults(outcomes);
      refresh();
    } catch (failure: unknown) {
      if (!active.current) return;
      if (failure === "authentication" || failure === "disconnected") connectionLost(failure);
      else if (failure === "accessDenied") refresh(parent);
      else {
        setUncertain(true);
        refresh();
      }
    } finally {
      submitting.current = false;
      if (active.current) setBusy(false);
    }
  }

  if (!review) return pending.length === 0 ? null : <button type="button" disabled={!ready}
    onClick={() => setReview(pending.slice(0, 100))}>Approve all for this project on {network}</button>;

  return <section className="project-review" aria-label={`Project approval for ${parent}`}>
    <h4>{results ? "Approval outcomes" : `Review ${review.length} worker approvals`}</h4>
    {!results && pending.length > 100 && <p>Review the remaining requests in another batch.</p>}
    <ul>{review.map(({ pod, id, requester }, index) => {
      const result = results?.[index];
      return <li key={`${pod}=${id}`}>{requester} · #{pod}{result && <> · {approvalLabels[result.status]}</>}</li>;
    })}</ul>
    {uncertain && <p role="alert">Relay could not confirm the approvals. Retry the reviewed selection.</p>}
    {busy && <p role="status">Approving requests…</p>}
    <div className="actions">
      {!results && <button type="button" className="primary" disabled={!ready || busy} onClick={() => void confirm()}>
        {uncertain ? "Retry reviewed approvals" : "Confirm approvals"} on {network}
      </button>}
      <button type="button" disabled={busy} onClick={() => { setReview(null); setResults(null); setUncertain(false); }}>
        {results ? "Close outcomes" : "Cancel review"}
      </button>
    </div>
  </section>;
}

export function JoinWriteFeedback({ ready, writes, network }: { network?: string; ready: boolean; writes: ReturnType<typeof useJoinWrites> }) {
  const { busy, error, retry, submit, discard, allowed } = writes;
  return <>
    {busy && <p role="status">Updating request…</p>}
    {error && <p className="error" role="alert">{error}</p>}
    {retry && (
      <div className="actions">
        <button type="button" disabled={!ready || busy || !allowed(retry)} onClick={() => void submit(retry)}>Retry request action{network && ` on ${network}`}</button>
        <button type="button" disabled={busy} onClick={discard}>Discard pending action</button>
      </div>
    )}
  </>;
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

function DecisionControls({ disabled, canDelegate, submit, network }: {
  network: string;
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
          <button type="submit">Approve on {network}</button>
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
          <button type="submit">Deny on {network}</button>
        </fieldset>
      </form>
    </div>
  );
}
