import { useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { errorMessage, type JoinRequest, type JoinRole, type PodList } from "./ipc";
import { messageId } from "./usePodWrites";

export type JoinAction =
  | { kind: "request" | "withdraw" }
  | { kind: "approve"; role: JoinRole }
  | { kind: "deny"; reason?: string };
export type JoinWrite = { pod: string; id: string; action: JoinAction };

function decision(write: JoinWrite) {
  return write.action.kind === "approve" || write.action.kind === "deny";
}

export function joinRefusal(failure: unknown) {
  switch (failure) {
    case "accessDenied": return "You no longer have access to this action, or the channel is unavailable.";
    case "invalidWrite": return "Check the full channel ID and any denial reason (1–256 UTF-8 bytes without control characters).";
    case "joinConflict": return "This join request conflicts with the current state.";
    case "joinPending": return "You already have a pending request for this channel.";
    case "joinIneligible": return "You are ineligible to request access to this channel.";
    case "requestTooLarge": return errorMessage(failure);
  }
}

export function canDelegateJoin(listing: PodList | null, pod: string) {
  const [parent, child] = pod.split("/");
  return Boolean(child && listing?.pods.some(({ id, role }) => id === parent && role === "owner"));
}

export function requestId(requestIds: Map<string, string>, pod: string) {
  let id = requestIds.get(pod);
  if (!id) {
    id = messageId();
    requestIds.set(pod, id);
  }
  return id;
}

export function settleRequestId(requestIds: Map<string, string>, pod: string, id: string) {
  if (requestIds.get(pod) === id) requestIds.delete(pod);
}

export function useJoinWrites({ listing, requests, ready, sessionId, refresh, connectionLost, onSuccess, requestIds }: {
  listing: PodList | null;
  requests: Map<string | null, JoinRequest[]>;
  ready: boolean;
  sessionId: string;
  refresh: (deniedScope?: string) => void;
  connectionLost: (failure: "authentication" | "disconnected") => void;
  onSuccess: (write: JoinWrite) => void;
  requestIds: Map<string, string>;
}) {
  const [busy, setBusy] = useState(false);
  const [retry, setRetry] = useState<JoinWrite | null>(null);
  const [error, setError] = useState<string | null>(null);
  const active = useRef<JoinWrite | null>(null);
  const mine = requests.get(null);
  useLayoutEffect(() => () => { active.current = null; }, []);
  useLayoutEffect(() => {
    const write = active.current ?? retry;
    if (write && decision(write)
      && ((listing && !listing.pods.some(({ id, role }) => id === write.pod && role === "owner"))
        || (mine && !requests.has(write.pod))
        || (write.action.kind === "approve" && write.action.role === "subpod_owner" && !canDelegateJoin(listing, write.pod)))) {
      active.current = null;
      setBusy(false);
      setRetry(null);
      setError("You no longer have access to review this channel.");
    }
  }, [listing, mine, requests, retry]);

  function allowed(write: JoinWrite) {
    const { pod, action } = write;
    return !decision(write) || (
      listing?.pods.some(({ id, role }) => id === pod && role === "owner") && requests.has(pod)
      && (action.kind !== "approve" || action.role !== "subpod_owner" || canDelegateJoin(listing, pod))
    );
  }

  async function submit(write: JoinWrite) {
    if (!ready || active.current || (retry && retry !== write) || !allowed(write)) return;
    active.current = write;
    setBusy(true);
    setError(null);
    try {
      await invoke("write_join_request", { request: { sessionId, input: write } });
      settleRequest(write);
      if (active.current !== write) return;
      onSuccess(write);
      setRetry(null);
      refresh();
    } catch (failure: unknown) {
      const reason = joinRefusal(failure);
      if (reason) settleRequest(write);
      if (active.current !== write) return;
      if (failure === "authentication" || failure === "disconnected") {
        connectionLost(failure);
        return;
      }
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

  function settleRequest({ pod, id, action }: JoinWrite) {
    if (action.kind === "request") settleRequestId(requestIds, pod, id);
  }

  function request(pod: string) {
    return submit({ pod, id: requestId(requestIds, pod), action: { kind: "request" } });
  }

  return {
    submit, request, busy, error, retry, allowed,
    discard: () => { setRetry(null); setError(null); },
  };
}
