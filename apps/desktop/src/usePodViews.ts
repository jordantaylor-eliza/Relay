import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { invoke } from "@tauri-apps/api/core";
import { activeWorkers, errorMessage, projectOf, type JoinRequest, type PodList, type Roster, type ThreadMessage } from "./ipc";
import type { ClaimReceipt } from "./usePodWrites";

const pollInterval = 5_000;
const maxInterval = 60_000;

type Notice = { timestamp: string } & (
  | { nick: string; kind: "joined" | "parted" }
  | { kind: "claim"; id: string; receipt: ClaimReceipt }
);
type Membership = { nicks: Set<string>; notices: Map<string | undefined, Notice[]> };
export type PodDetails = { thread: ThreadMessage[]; roster: Roster; notices: Membership["notices"] };

function advanced(head: string | undefined, seen: string | undefined) {
  return head !== undefined && (seen === undefined || BigInt(head) > BigInt(seen));
}

export function usePodViews(
  initial: PodList,
  sessionId: string,
  inFlight: RefObject<Promise<void> | null>,
  onConnectionLost: (failure: "authentication" | "disconnected") => void,
  initialRequests: boolean,
  initialChannel?: string,
) {
  const [listing, setListing] = useState<PodList | null>(initial);
  const [selected, setSelected] = useState<string | null>(initialChannel ?? null);
  const [details, setDetails] = useState<PodDetails | null>(null);
  const [pendingCounts, setPendingCounts] = useState(new Map<string, number>());
  const [joinRequests, setJoinRequests] = useState(new Map<string | null, JoinRequest[]>());
  const [seen, setSeen] = useState(() => new Map(initial.pods.map(({ id, head }) => [id, head])));
  const [fresh, setFresh] = useState(false);
  const [health, setHealth] = useState<"live" | "stale" | "offline">(
    () => document.hasFocus() && document.visibilityState === "visible" ? "live" : "stale",
  );
  const [issue, setIssue] = useState<string | null>(null);
  const actions = useRef<{
    select: (pod: string) => void;
    showRequests: (show: boolean) => void;
    refreshRequests: (deniedScope?: string) => void;
    refresh: () => void;
    denyAccess: (pod: string) => void;
    markStale: (pod: string) => void;
    markSeen: (pod: string, seq: string) => void;
    acknowledgeClaim: (pod: string, id: string, receipt: ClaimReceipt) => void;
  }>(null);

  useLayoutEffect(() => {
    let active = true;
    let focused = document.hasFocus();
    let timer: ReturnType<typeof setTimeout> | undefined;
    let interval = pollInterval;
    let waiting = false;
    let requested = false;
    let pod = initialChannel ?? null;
    let reviewing = initialRequests;
    let previousOwned = new Set(initial.pods.filter(({ role }) => role === "owner").map(({ id }) => id));
    let selection = 0;
    let thread: ThreadMessage[] = [];
    let hasDetails = false;
    const memberships = new Map<string, Membership>();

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
      memberships.delete(deniedPod);
      clearProjectCount(deniedPod);
      setJoinRequests((previous) => {
        const next = new Map(previous);
        next.delete(deniedPod);
        return next;
      });
      setSeen((previous) => {
        const next = new Map(previous);
        next.delete(deniedPod);
        return next;
      });
      changeSelection(null);
      setIssue(message);
      interval = pollInterval;
    }

    function clearProjectCount(scope: string) {
      setPendingCounts((counts) => new Map([...counts].filter(([project]) => project !== projectOf(scope))));
    }

    async function poll() {
      const target = pod;
      const version = selection;
      const current = () => active && version === selection;
      let latest: PodList | undefined;
      try {
        latest = await invoke<PodList>("list_pods");
        if (!current()) return;
        const pods = latest.pods;
        const allowed = new Set(pods.map(({ id }) => id));
        const owned = new Set(pods.filter(({ role }) => role === "owner").map(({ id }) => id));
        setJoinRequests((previous) => new Map([...previous].filter(([scope]) => scope === null || owned.has(scope))));
        for (const id of previousOwned) {
          if (!owned.has(id)) clearProjectCount(id);
        }
        previousOwned = owned;
        for (const id of memberships.keys()) {
          if (!allowed.has(id)) memberships.delete(id);
        }
        setSeen((previous) => new Map(pods.map(({ id, head }) => [id, previous.has(id) ? previous.get(id) : head])));
        if (target && !allowed.has(target)) {
          dropAccess(target, "You no longer have access to this pod.", latest);
          setHealth(foreground() ? "live" : "stale");
          return;
        }
        setListing(latest);
        if (!foreground()) return;
        if (target) {
          const roster = await invoke<Roster>("read_pod", { pod: target });
          if (!current() || !foreground()) return;
          const after = thread.at(-1)?.seq;
          const added = await invoke<ThreadMessage[]>("read_thread", { pod: target, after });
          if (!current() || !foreground()) return;
          const delta = added.filter(({ seq }) => advanced(seq, after));
          if (delta.length) thread = [...thread, ...delta];
          const nicks = new Set([roster.owner, ...roster.delegated_owners, ...activeWorkers(roster)]);
          const previous = memberships.get(target);
          let notices = previous?.notices ?? new Map<string | undefined, Notice[]>();
          if (previous) {
            const timestamp = new Date().toISOString();
            const changes: Notice[] = [];
            for (const nick of nicks) {
              if (!previous.nicks.has(nick)) changes.push({ nick, kind: "joined", timestamp });
            }
            for (const nick of previous.nicks) {
              if (!nicks.has(nick)) changes.push({ nick, kind: "parted", timestamp });
            }
            if (changes.length) {
              const anchor = thread.at(-1)?.seq;
              notices = new Map(notices).set(anchor, [...(notices.get(anchor) ?? []), ...changes]);
            }
          }
          memberships.set(target, { nicks, notices });
          hasDetails = true;
          setDetails({ roster, thread, notices });
          setFresh(true);
        }
        const scopes = reviewing ? [null, ...owned] : target ? (owned.has(target) ? [null, target] : [null]) : [];
        const requests = new Map<string | null, JoinRequest[]>();
        const deniedProjects = new Set<string>();
        for (const scope of scopes) {
          try {
            const records = await invoke<JoinRequest[]>("list_join_requests", { request: { sessionId, input: scope } });
            if (!current() || !foreground()) return;
            requests.set(scope, records);
          } catch (failure: unknown) {
            if (failure !== "accessDenied" || scope === null) throw failure;
            if (!current() || !foreground()) return;
            clearProjectCount(scope);
            deniedProjects.add(projectOf(scope));
            setJoinRequests((previous) => new Map([...previous].filter(([id]) => id !== scope)));
          }
        }
        if (owned.size) {
          const counts = await invoke<Record<string, number>>("owner_pending_counts", { request: { sessionId, input: null } });
          if (!current() || !foreground()) return;
          const projects = new Set([...owned].map(projectOf));
          setPendingCounts(new Map(Object.entries(counts).filter(([project]) => projects.has(project) && !deniedProjects.has(project))));
        } else {
          setPendingCounts(new Map());
        }
        setJoinRequests(requests);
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
        setJoinRequests(new Map());
        setPendingCounts(new Map());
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
      setFresh(false);
      setHealth((current) => current === "offline" ? current : "stale");
    }

    function visibilityChanged() {
      if (foreground()) void refresh();
      else {
        clearTimeout(timer);
        setFresh(false);
        setHealth((current) => current === "offline" ? current : "stale");
      }
    }

    actions.current = {
      select(next) {
        if (pod === next) return;
        changeSelection(next);
        void refresh();
      },
      showRequests(show) {
        if (reviewing === show) return;
        reviewing = show;
        selection += 1;
        setJoinRequests(new Map());
        void refresh();
      },
      refreshRequests(deniedScope) {
        selection += 1;
        if (deniedScope) {
          clearProjectCount(deniedScope);
          setJoinRequests((previous) => new Map([...previous].filter(([id]) => id !== deniedScope)));
        }
        setHealth("stale");
        setFresh(false);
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
      markSeen(target, seq) {
        if (pod !== target || !foreground()) return;
        setSeen((previous) => previous.has(target) && advanced(seq, previous.get(target))
          ? new Map(previous).set(target, seq) : previous);
      },
      acknowledgeClaim(target, id, receipt) {
        const membership = memberships.get(target);
        if (pod !== target || !membership) return;
        for (const notices of membership.notices.values()) {
          if (notices.some((notice) => notice.kind === "claim" && notice.id === id && notice.receipt.epoch === receipt.epoch)) return;
        }
        const anchor = thread.at(-1)?.seq;
        const notices = new Map(membership.notices).set(anchor, [
          ...(membership.notices.get(anchor) ?? []),
          { kind: "claim", id, receipt, timestamp: new Date().toISOString() },
        ]);
        membership.notices = notices;
        setDetails((current) => current && { ...current, notices });
      },
    };
    window.addEventListener("focus", focus);
    window.addEventListener("blur", blur);
    document.addEventListener("visibilitychange", visibilityChanged);
    if (initialRequests || initialChannel) void refresh();
    else schedule();
    return () => {
      active = false;
      actions.current = null;
      clearTimeout(timer);
      window.removeEventListener("focus", focus);
      window.removeEventListener("blur", blur);
      document.removeEventListener("visibilitychange", visibilityChanged);
    };
  }, [initial, sessionId, inFlight, onConnectionLost, initialRequests, initialChannel]);

  const unread = new Set(listing?.pods.filter(({ id, head }) => advanced(head, seen.get(id))).map(({ id }) => id));
  return { listing, selected, details, joinRequests, pendingCounts, issue, fresh, health, actions, unread };
}
