import { useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { PodList } from "./ipc";
import { joinRefusal, requestId, settleRequestId } from "./joinWrites";

type JoinTarget = {
  pod: string;
  outcome: { kind: "member" | "review" | "retry" } | { kind: "finished"; label: string };
};

type Review = { parent: string; targets: JoinTarget[] };

export function useProjectJoin({ listing, enabled, ready, sessionId, requestIds, refresh, connectionLost }: {
  listing: PodList | null;
  enabled: boolean;
  ready: boolean;
  sessionId: string;
  requestIds: Map<string, string>;
  refresh: () => void;
  connectionLost: (failure: "authentication" | "disconnected") => void;
}) {
  const [review, setReview] = useState<Review | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const running = useRef<{ parent: string } | null>(null);
  const members = new Set(listing?.pods.map(({ id }) => id));

  useLayoutEffect(() => () => { running.current = null; }, []);
  useLayoutEffect(() => {
    const parent = running.current?.parent ?? review?.parent;
    if (!enabled || (parent && !listing?.pods.some(({ id }) => id === parent))) {
      running.current = null;
      setReview(null);
      setBusy(false);
      setError(null);
    }
  }, [listing, enabled, review]);

  function deny(parent: string) {
    setReview(null);
    setError(`Current membership in #${parent} is required. Use /join #${parent} first.`);
  }

  async function preview(parent: string) {
    if (!enabled || !ready || running.current) return;
    if (!members.has(parent)) return deny(parent);
    const operation = { parent };
    running.current = operation;
    setBusy(true);
    setError(null);
    try {
      const children = await invoke<string[]>("project_join_targets", { request: { sessionId, input: parent } });
      if (running.current !== operation) return;
      setReview({
        parent,
        targets: [parent, ...children].map((pod) => ({ pod, outcome: { kind: members.has(pod) ? "member" : "review" } })),
      });
    } catch (failure: unknown) {
      if (running.current !== operation) return;
      if (failure === "authentication" || failure === "disconnected") connectionLost(failure);
      else if (failure === "accessDenied") {
        deny(parent);
        refresh();
      } else setError("Relay could not load the project channels.");
    } finally {
      if (running.current === operation) {
        running.current = null;
        setBusy(false);
      }
    }
  }

  async function confirm() {
    if (!enabled || !ready || running.current || !review || !members.has(review.parent)) return;
    const { parent } = review;
    const operation = { parent };
    running.current = operation;
    setBusy(true);
    const targets = [...review.targets];
    for (const [index, target] of targets.entries()) {
      const { pod, outcome } = target;
      if (outcome.kind !== "review" && outcome.kind !== "retry") continue;
      if (outcome.kind === "review" && members.has(pod)) {
        targets[index] = { pod, outcome: { kind: "member" } };
        continue;
      }
      const id = requestId(requestIds, pod);
      try {
        await invoke("request_project_join", { request: { sessionId, input: { parent, request: { pod, id } } } });
        settleRequestId(requestIds, pod, id);
        targets[index] = { pod, outcome: { kind: "finished", label: "Request acknowledged" } };
      } catch (failure: unknown) {
        const reason = joinRefusal(failure);
        if (reason) settleRequestId(requestIds, pod, id);
        if (running.current !== operation) return;
        if (failure === "authentication" || failure === "disconnected") {
          connectionLost(failure);
          return;
        }
        if (failure === "projectAccessDenied") {
          running.current = null;
          setBusy(false);
          deny(parent);
          refresh();
          return;
        }
        const label = reason ?? (failure === "projectChildUnavailable" ? "Channel no longer available in this project" : null);
        targets[index] = { pod, outcome: label ? { kind: "finished", label } : { kind: "retry" } };
      }
      if (running.current !== operation) return;
    }
    running.current = null;
    setReview({ parent, targets });
    setBusy(false);
    refresh();
  }

  const canConfirm = review?.targets.some(({ outcome }) => outcome.kind === "review");
  const retry = review?.targets.some(({ outcome }) => outcome.kind === "retry");
  const controls = <>
    {error && <p className="error" role="alert">{error}</p>}
    {busy && <p role="status">{review ? "Requesting project access…" : "Loading project channels…"}</p>}
    {review && members.has(review.parent) && <section className="project-review" aria-label={`Join project ${review.parent}`}>
      <h3>{canConfirm ? "Review project channels" : "Project join outcomes"}</h3>
      <ul>{review.targets.map(({ pod, outcome }) => <li key={pod}>
        #{pod} · {outcome.kind === "finished" ? outcome.label
          : outcome.kind === "retry" ? "Request unconfirmed"
          : members.has(pod) ? "Already a member"
          : outcome.kind === "member" ? "Membership ended" : "Request access"}
      </li>)}</ul>
      <div className="actions">
        {(canConfirm || retry) && <button type="button" disabled={busy || !ready}
          onClick={() => void confirm()}>{retry ? "Retry unconfirmed joins" : "Confirm project joins"}</button>}
        <button type="button" disabled={busy} onClick={() => setReview(null)}>{canConfirm ? "Cancel review" : "Close outcomes"}</button>
      </div>
    </section>}
  </>;
  return { locked: busy || review !== null, preview, controls };
}
