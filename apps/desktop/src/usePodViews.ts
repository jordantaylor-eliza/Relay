import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { invoke } from "@tauri-apps/api/core";
import { errorMessage, type InboxItem, type PodList, type Roster, type ThreadMessage } from "./ipc";

const pollInterval = 5_000;
const maxInterval = 60_000;

export type PodDetails = { thread: ThreadMessage[]; inbox: InboxItem[]; roster: Roster };

export function usePodViews(
  initial: PodList,
  inFlight: RefObject<Promise<void> | null>,
  onConnectionLost: (failure: "authentication" | "disconnected") => void,
) {
  const [listing, setListing] = useState<PodList | null>(initial);
  const [selected, setSelected] = useState<string | null>(null);
  const [details, setDetails] = useState<PodDetails | null>(null);
  const [fresh, setFresh] = useState(false);
  const [health, setHealth] = useState<"live" | "stale" | "offline">(
    () => document.hasFocus() && document.visibilityState === "visible" ? "live" : "stale",
  );
  const [issue, setIssue] = useState<string | null>(null);
  const actions = useRef<{
    select: (pod: string) => void;
    refresh: () => void;
    denyAccess: (pod: string) => void;
    markStale: (pod: string) => void;
  }>(null);

  useLayoutEffect(() => {
    let active = true;
    let focused = document.hasFocus();
    let timer: ReturnType<typeof setTimeout> | undefined;
    let interval = pollInterval;
    let waiting = false;
    let requested = false;
    let pod: string | null = null;
    let selection = 0;
    let thread: ThreadMessage[] = [];
    let hasDetails = false;

    function foreground() {
      return focused && document.visibilityState === "visible";
    }

    function changeSelection(next: string | null) {
      pod = next;
      selection += 1;
      thread = [];
      hasDetails = false;
      setSelected(next);
      setDetails(null);
      setFresh(false);
    }

    function dropAccess(deniedPod: string, message: string, latest?: PodList) {
      setListing((previous) => {
        const current = latest ?? previous;
        return current && { ...current, pods: current.pods.filter(({ id }) => id !== deniedPod) };
      });
      changeSelection(null);
      setIssue(message);
      interval = pollInterval;
    }

    async function poll() {
      const target = pod;
      const version = selection;
      const current = () => active && version === selection;
      let latest: PodList | undefined;
      try {
        latest = await invoke<PodList>("list_pods");
        if (!current()) return;
        if (target && !latest.pods.some(({ id }) => id === target)) {
          dropAccess(target, "You no longer have access to this pod.", latest);
          setHealth(foreground() ? "live" : "stale");
          return;
        }
        setListing(latest);
        if (target) {
          if (!foreground()) return;
          const roster = await invoke<Roster>("read_pod", { pod: target });
          if (!current() || !foreground()) return;
          const after = thread.at(-1)?.seq;
          const added = await invoke<ThreadMessage[]>("read_thread", { pod: target, after });
          if (!current() || !foreground()) return;
          const inbox = await invoke<InboxItem[]>("read_inbox", { pod: target });
          if (!current() || !foreground()) return;
          if (added.length) thread = [...thread, ...added];
          hasDetails = true;
          setDetails({ roster, thread, inbox });
          setFresh(true);
        }
        interval = pollInterval;
        setIssue(null);
        setHealth(foreground() ? "live" : "stale");
      } catch (failure: unknown) {
        if (!active) return;
        if (failure === "authentication" || failure === "disconnected") {
          onConnectionLost(failure);
          return;
        }
        if (!current()) return;
        setFresh(false);
        if (failure === "accessDenied" && target && latest) {
          dropAccess(target, "You no longer have access to this pod.", latest);
          setHealth(foreground() ? "live" : "stale");
          return;
        }
        interval = Math.min(interval * 2, maxInterval);
        if (failure === "unreachable") {
          setHealth(hasDetails ? "stale" : "offline");
          setIssue("Could not reach Relay. Showing the last successful refresh.");
          return;
        }
        if (!latest) setListing(null);
        thread = [];
        hasDetails = false;
        setHealth("stale");
        setDetails(null);
        setIssue(errorMessage(failure));
      }
    }

    function schedule() {
      if (active && foreground()) timer = setTimeout(() => void refresh(), interval);
    }

    async function refresh() {
      clearTimeout(timer);
      if (!active || !foreground()) return;
      if (waiting) {
        requested = true;
        return;
      }
      waiting = true;
      // A disconnected workspace can still have an IPC call finishing.
      await inFlight.current;
      if (active && foreground()) {
        requested = false;
        const work = poll();
        inFlight.current = work;
        await work;
        if (inFlight.current === work) inFlight.current = null;
      }
      waiting = false;
      if (requested && active && foreground()) void refresh();
      else schedule();
    }

    function focus() {
      focused = true;
      void refresh();
    }

    function blur() {
      focused = false;
      clearTimeout(timer);
      setHealth((current) => current === "offline" ? current : "stale");
    }

    function visibilityChanged() {
      if (foreground()) void refresh();
      else {
        clearTimeout(timer);
        setHealth((current) => current === "offline" ? current : "stale");
      }
    }

    actions.current = {
      select(next) {
        if (pod === next) return;
        changeSelection(next);
        void refresh();
      },
      refresh() { void refresh(); },
      denyAccess(target) {
        if (pod === target) dropAccess(target, "Pod access denied.");
      },
      markStale(target) {
        if (pod === target) {
          setFresh(false);
          setHealth("stale");
        }
      },
    };
    window.addEventListener("focus", focus);
    window.addEventListener("blur", blur);
    document.addEventListener("visibilitychange", visibilityChanged);
    schedule();
    return () => {
      active = false;
      actions.current = null;
      clearTimeout(timer);
      window.removeEventListener("focus", focus);
      window.removeEventListener("blur", blur);
      document.removeEventListener("visibilitychange", visibilityChanged);
    };
  }, [initial, inFlight, onConnectionLost]);

  return { listing, selected, details, issue, fresh, health, actions };
}
