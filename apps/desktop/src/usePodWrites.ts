import { useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { errorMessage } from "./ipc";

type MessageInput = { id: string; body: string };

export type PodWrite =
  | { command: "send"; input: MessageInput & { to: string[] } }
  | { command: "reply"; input: MessageInput & { to: string[]; parent: string } }
  | { command: "steer"; input: MessageInput & { stream: string } }
  | { command: "handoff"; input: MessageInput & { stream: string } & ({ all: true } | { to: [string] }) }
  | { command: "claim"; input: { id: string } }
  | { command: "grant_worker" | "revoke_worker"; input: { agent: string } };

function refusal(failure: unknown): string | undefined {
  switch (failure) {
    case "accessDenied": return "Pod access denied.";
    case "invalidWrite": return "Check the message, recipients, and IDs.";
    case "recipientsChanged": return "Recipients must be current pod members.";
    case "emptyBroadcast": return "Steering requires at least one other current pod member.";
    case "ownerFixed": return "The pod owner cannot be changed.";
    case "unknownWorker": return "Relay could not find that worker.";
    case "revokedWorker": return "A revoked worker needs a new agent ID.";
    case "claimUnavailable": return "This assignment is unavailable in your inbox for this channel.";
    case "requestTooLarge": return errorMessage(failure);
  }
}

export function messageId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

type WriteProgress =
  | { kind: "busy"; command: PodWrite["command"] }
  | { kind: "retry"; write: PodWrite }
  | { kind: "refused"; command: PodWrite["command"]; reason: string };

export function requiresOwner({ command, input }: PodWrite): boolean {
  return command === "steer" || command === "grant_worker" || command === "revoke_worker"
    || (command === "handoff" && "all" in input);
}

export type ClaimReceipt = { expires_at: string; epoch: string };

export function usePodWrites({ pod, sessionId, fresh, refresh, markStale, denyAccess, onConnectionLost, onFinish, onClaim }: {
  pod: string | null;
  sessionId: string;
  fresh: boolean;
  refresh: () => void;
  markStale: () => void;
  denyAccess: () => void;
  onConnectionLost: (failure: "authentication" | "disconnected") => void;
  onFinish: (command: PodWrite["command"]) => void;
  onClaim: (id: string, receipt: ClaimReceipt) => void;
}) {
  const [progress, setProgress] = useState<WriteProgress | null>(null);
  const retry = progress?.kind === "retry" ? progress.write : null;
  const busy = progress?.kind === "busy";
  const active = useRef(false);
  const writing = useRef(false);

  useLayoutEffect(() => {
    active.current = true;
    return () => { active.current = false; };
  }, []);

  async function submit(write: PodWrite) {
    if (!pod || !active.current || !fresh || writing.current || (retry && retry !== write)) return;
    writing.current = true;
    setProgress({ kind: "busy", command: write.command });
    try {
      const args = { request: { sessionId, input: { pod, ...write.input } } };
      if (write.command === "claim") {
        const receipt = await invoke<ClaimReceipt>(write.command, args);
        if (active.current) onClaim(write.input.id, receipt);
      } else {
        await invoke(write.command, args);
      }
      if (!active.current) return;
      setProgress(null);
      onFinish(write.command);
      refresh();
    } catch (failure: unknown) {
      if (!active.current) return;
      if (failure === "authentication" || failure === "disconnected") {
        onConnectionLost(failure);
        return;
      }
      const reason = refusal(failure);
      if (reason) {
        setProgress({ kind: "refused", command: write.command, reason });
        if (failure === "accessDenied" && !requiresOwner(write)) {
          denyAccess();
        } else if (failure === "accessDenied" || failure === "recipientsChanged") {
          if (failure === "accessDenied" && (write.command === "grant_worker" || write.command === "revoke_worker")) {
            onFinish(write.command);
          }
          markStale();
          refresh();
        }
      } else if (write.command === "claim") {
        markStale();
        setProgress({ kind: "refused", command: "claim", reason: "Relay could not confirm the claim. Submit /claim again to check or acquire it." });
        refresh();
      } else {
        markStale();
        setProgress({ kind: "retry", write });
      }
    } finally {
      writing.current = false;
    }
  }

  function discard() {
    if (!retry || writing.current) return;
    onFinish(retry.command);
    setProgress(null);
  }

  return { retry, busy, progress, submit, discard };
}
