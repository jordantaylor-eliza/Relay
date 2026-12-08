import { useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { errorMessage } from "./ipc";

type MessageInput = { id: string; body: string };

export type PodWrite =
  | { command: "send"; input: MessageInput & { to: string[] } }
  | { command: "reply"; input: MessageInput & { to: string[]; parent: string } }
  | { command: "steer"; input: MessageInput & { stream: string } }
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

export function requiresOwner(command: PodWrite["command"]): boolean {
  return command === "steer" || command === "grant_worker" || command === "revoke_worker";
}

export function usePodWrites({ pod, sessionId, fresh, refresh, markStale, denyAccess, onConnectionLost, onFinish }: {
  pod: string;
  sessionId: string;
  fresh: boolean;
  refresh: () => void;
  markStale: () => void;
  denyAccess: () => void;
  onConnectionLost: (failure: "authentication" | "disconnected") => void;
  onFinish: (command: PodWrite["command"]) => void;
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
    if (!active.current || !fresh || writing.current || (retry && retry !== write)) return;
    writing.current = true;
    setProgress({ kind: "busy", command: write.command });
    try {
      await invoke(write.command, { request: { sessionId, input: { pod, ...write.input } } });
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
        if (failure === "accessDenied" && !requiresOwner(write.command)) {
          denyAccess();
        } else if (failure === "accessDenied" || failure === "recipientsChanged") {
          if (failure === "accessDenied") onFinish(write.command);
          markStale();
          refresh();
        }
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
