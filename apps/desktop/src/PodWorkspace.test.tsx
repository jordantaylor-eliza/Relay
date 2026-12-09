import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { invoke, type InvokeArgs } from "@tauri-apps/api/core";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import App from "./App";
import type { JoinRequest, PodList, ThreadMessage } from "./ipc";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const ipc = vi.mocked(invoke);
const endpoint = "https://relay.test/mcp";
const child = "root/child";
const childButton = "#root/child";
const other = "other";
const purpose = "<iframe src='https://remote.test'>";
const listing: PodList = {
  actor: "worker-1",
  pods: [
    { id: other, role: "worker", purpose: null },
    { id: child, role: "worker", purpose },
  ],
};
const session = { kind: "connected", endpoint, name: "Network A", listing, sessionId: "test-session" };
const networkLabel = `${session.name} · ${endpoint}`;
const second = { ...session, endpoint: "https://second.test/mcp", name: "Network B", sessionId: "second-session" };
const secondLabel = `${second.name} · ${second.endpoint}`;
const message: ThreadMessage = {
  id: "m1",
  seq: "9007199254740993",
  timestamp: "2026-12-07T00:00:00Z",
  from: "owner-1",
  content: { type: "send", body: "<img src='https://remote.test'>" },
};
const event: ThreadMessage = {
  ...message,
  id: "m2",
  seq: "9007199254740994",
  content: { type: "handoff", stream: "build-lane", body: "Build the release" },
};

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  ipc.mockReset();
});

type CommandMocks = Record<string, (args?: InvokeArgs) => unknown>;

function stub(overrides: CommandMocks = {}) {
  const commands: CommandMocks = {
    connection_status: () => session,
    list_pods: () => listing,
    read_pod: (args?: InvokeArgs) => ({
      id: args && "pod" in args ? args.pod : null,
      owner: "owner-1",
      delegated_owners: [],
      workers: [{ agent: "worker-1", state: "active" }, { agent: "former-worker", state: "revoked" }],
    }),
    read_thread: (args?: InvokeArgs) => args && "after" in args && args.after ? [] : [message],
    list_join_requests: () => [],
    owner_pending_counts: () => ({}),
    project_join_targets: () => [],
    ...overrides,
  };
  ipc.mockImplementation(async (command, args) => {
    const handle = commands[command];
    if (!handle) throw new Error(`Unexpected IPC command ${command}`);
    const result = handle(args);
    return command === "connection_status" ? { networks: Array.isArray(result) ? result : [result] } : result;
  });
}

function deferredThread() {
  let resolve: (messages: ThreadMessage[]) => void = () => { throw new Error("Promise executor did not run"); };
  const promise = new Promise<ThreadMessage[]>((done) => { resolve = done; });
  return { promise, resolve };
}

async function showApp() {
  const app = render(<App />);
  await act(async () => {});
  return app.container;
}

async function click(name: string) {
  await act(async () => { fireEvent.click(screen.getByRole("button", { name })); });
}

async function advance(ms: number) {
  await act(async () => { await vi.advanceTimersByTimeAsync(ms); });
}

function calls(command: string) {
  return ipc.mock.calls.filter(([name]) => name === command);
}

function region(name: string) {
  return within(screen.getByRole("region", { name }));
}

const join: JoinRequest = {
  pod: child,
  id: "join-1",
  requester: "visitor",
  created_at: message.timestamp,
  state: { status: "pending" },
};
const delegatedListing: PodList = {
  actor: "delegate",
  pods: [{ id: child, purpose, role: "owner" }],
};
const parentListing: PodList = {
  actor: "owner-1",
  pods: [
    { id: "root", purpose: null, role: "owner" },
    { id: child, purpose, role: "owner" },
  ],
};

function joinScope(args?: InvokeArgs) {
  const request = args && "request" in args ? args.request : null;
  if (!request || typeof request !== "object" || !("input" in request)) throw new Error("Missing join request");
  return request.input;
}

// Ticket 28 AC 1, UI
test("My requests and channel access", async () => {
  let own: JoinRequest[] = [];
  let admitted = false;
  const discover = (): PodList => ({ actor: "visitor", pods: admitted ? listing.pods.slice(1) : [] });
  stub({
    connection_status: () => ({ ...session, listing: discover() }),
    list_pods: discover,
    list_join_requests: (args) => { expect(joinScope(args)).toBeNull(); return own; },
    write_join_request: () => {
      own = own.length === 0 ? [join] : [{ ...join, state: { status: "withdrawn", actor: "visitor" } }];
    },
  });
  await showApp();
  await click("Requests");
  expect(screen.getByText("No requests yet.")).toBeTruthy();
  fireEvent.change(screen.getByLabelText("Full channel ID"), { target: { value: childButton } });
  await click("Request access");
  expect(calls("write_join_request")[0]?.[1]).toEqual({
    request: { sessionId: "test-session", input: { pod: child, id: expect.any(String), action: { kind: "request" } } },
  });
  expect(region(`My requests for ${childButton}`).getByText("Pending")).toBeTruthy();
  expect(screen.queryByRole("button", { name: childButton })).toBeNull();
  await click("Withdraw");
  expect(calls("write_join_request")[1]?.[1]).toEqual({
    request: { sessionId: "test-session", input: { pod: child, id: join.id, action: { kind: "withdraw" } } },
  });
  expect(screen.getByText("Withdrawn")).toBeTruthy();
  own = [...own, { ...join, id: "join-2", state: { status: "approved", actor: "delegate", role: "worker" } }];
  admitted = true;
  await click("Refresh");
  expect(screen.getByText("Approved by delegate as Worker")).toBeTruthy();
  await click(childButton);
  expect(region("Thread").getByText(message.content.body)).toBeTruthy();
});

// Ticket 28 AC 2, UI
test("Private notices and owner queues", async () => {
  let current = parentListing;
  const parentRequest = { ...join, pod: "root", requester: "parent-visitor" };
  stub({
    connection_status: () => ({ ...session, listing: current }),
    list_pods: () => current,
    list_join_requests: (args) => {
      const scope = joinScope(args);
      if (scope === null) return [];
      expect(current.pods.some(({ id, role }) => id === scope && role === "owner")).toBe(true);
      return scope === child ? [join] : [parentRequest];
    },
  });
  await showApp();
  await click(childButton);
  await advance(5_000);
  expect(region("Scrollback").getAllByText("visitor requested access")).toHaveLength(1);
  await click("#root");
  expect(region("Scrollback").getByText("parent-visitor requested access")).toBeTruthy();
  expect(screen.queryByText("visitor requested access")).toBeNull();
  await click("Requests");
  expect(region("Owner queue for #root").getByText("parent-visitor")).toBeTruthy();
  expect(region(`Owner queue for ${childButton}`).getByText("visitor")).toBeTruthy();

  cleanup();
  current = delegatedListing;
  await showApp();
  await click(childButton);
  expect(region("Scrollback").getByText("visitor requested access")).toBeTruthy();
  await click("Requests");
  expect(screen.queryByRole("region", { name: "Owner queue for #root" })).toBeNull();
  expect(region(`Owner queue for ${childButton}`).getByText("visitor")).toBeTruthy();
  current = { ...delegatedListing, pods: [] };
  await click("Refresh");
  expect(screen.queryByText("visitor")).toBeNull();
  expect(screen.queryByText("Owner queues")).toBeNull();

  for (const nonOwner of [listing, { actor: "outsider", pods: [] }]) {
    cleanup();
    current = nonOwner;
    await showApp();
    if (current.pods.length) {
      await click(childButton);
      expect(region("Scrollback").queryByText("visitor requested access")).toBeNull();
    }
    await click("Requests");
    expect(screen.queryByText("visitor")).toBeNull();
    expect(screen.queryByRole("button", { name: `Approve on ${networkLabel}` })).toBeNull();
    expect(screen.queryByRole("button", { name: `Deny on ${networkLabel}` })).toBeNull();
  }
});

// Ticket 28 AC 3, UI
test("Join approvals show scoped controls and decision actor", async () => {
  let current = parentListing;
  let record = join;
  const reason = "<img src='https://remote.test/private-reason'>";
  stub({
    connection_status: () => ({ ...session, listing: current }),
    list_pods: () => current,
    list_join_requests: (args) => {
      const scope = joinScope(args);
      return scope === "root" ? [{ ...join, pod: "root" }] : scope === child ? [record] : [];
    },
    write_join_request: () => {
      record = { ...join, state: current === parentListing
        ? { status: "approved", actor: "owner-1", role: "subpod_owner" }
        : { status: "denied", actor: "delegate", reason } };
    },
  });
  await showApp();
  await click("Requests");
  const queue = () => region(`Owner queue for ${childButton}`);
  const roles = queue().getByRole("combobox", { name: "Grant role" });
  expect(roles).toHaveProperty("value", "worker");
  expect(region("Owner queue for #root").queryByRole("option", { name: "Subpod owner" })).toBeNull();
  fireEvent.change(roles, { target: { value: "subpod_owner" } });
  await act(async () => { fireEvent.click(queue().getByRole("button", { name: `Approve on ${networkLabel}` })); });
  expect(calls("write_join_request").at(-1)?.[1]).toMatchObject({ request: {
    input: { pod: child, id: join.id, action: { kind: "approve", role: "subpod_owner" } },
  } });
  expect(queue().getByText("Approved by owner-1 as Subpod owner")).toBeTruthy();
  expect(queue().queryByRole("button", { name: `Approve on ${networkLabel}` })).toBeNull();

  cleanup();
  record = join;
  current = delegatedListing;
  const container = await showApp();
  await click(childButton);
  await click("Requests");
  expect(queue().queryByRole("option", { name: "Subpod owner" })).toBeNull();
  fireEvent.change(queue().getByLabelText("Denial reason (optional)"), { target: { value: reason } });
  const rosterReads = calls("read_pod").length;
  await click(`Deny on ${networkLabel}`);
  expect(calls("write_join_request").at(-1)?.[1]).toMatchObject({ request: {
    input: { pod: child, id: join.id, action: { kind: "deny", reason } },
  } });
  expect(calls("read_pod").length).toBeGreaterThan(rosterReads);
  expect(queue().getByText(/Denied by delegate/)).toBeTruthy();
  expect(queue().getByText(reason)).toBeTruthy();
  expect(container.querySelector("img")).toBeNull();
  await click(childButton);
  expect(region("Scrollback").queryByText(reason)).toBeNull();
});

// Ticket 28 AC 4, UI
test("Join decisions handle retries and access changes", async () => {
  let current = delegatedListing;
  let writeCount = 0;
  let failDelayed: (failure: string) => void = () => { throw new Error("No delayed decision"); };
  const delayed = new Promise<void>((_, reject) => { failDelayed = reject; });
  stub({
    connection_status: () => ({ ...session, listing: current }),
    list_pods: () => current,
    list_join_requests: (args) => joinScope(args) === child ? [join] : [],
    write_join_request: () => {
      writeCount += 1;
      if (writeCount === 1) throw "Untrusted response containing private data";
      if (writeCount === 2) throw "joinConflict";
      return delayed;
    },
  });
  await showApp();
  await click("Requests");
  fireEvent.change(screen.getByLabelText("Denial reason (optional)"), { target: { value: "First reason" } });
  await click(`Deny on ${networkLabel}`);
  expect(screen.getByRole("alert").textContent).toMatch(/could not confirm/);
  expect(screen.queryByText(/private data/)).toBeNull();
  expect(screen.getByLabelText("Denial reason (optional)").matches(":disabled")).toBe(true);
  await click(`Retry request action on ${networkLabel}`);
  expect(calls("write_join_request")[1]?.[1]).toEqual(calls("write_join_request")[0]?.[1]);
  expect(screen.getByRole("alert").textContent).toMatch(/conflicts/);
  expect(calls("list_join_requests").length).toBeGreaterThanOrEqual(6);
  await click(`Approve on ${networkLabel}`);
  current = { ...delegatedListing, pods: [] };
  await click("Refresh");
  expect(screen.queryByRole("button", { name: `Approve on ${networkLabel}` })).toBeNull();
  expect(screen.getByRole("alert").textContent).toMatch(/no longer have access/);
  await click("Settings");
  await act(async () => { failDelayed("authentication"); });
  expect(screen.getByText("Settings", { selector: "h1" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Disconnect" })).toBeTruthy();
  await click("Requests");
  expect(screen.queryByRole("button", { name: `Retry request action on ${networkLabel}` })).toBeNull();
  expect(screen.queryByText("visitor")).toBeNull();
});

// Ticket 16 AC 1, UI
describe("Pod thread and roster", () => {
  test("renders stream events in sequence order and resumes with the exact decimal cursor", async () => {
    stub({ read_thread: (args) => {
      if (!args || !("after" in args) || !args.after) return [message];
      return args.after === message.seq ? [event] : [];
    } });
    const container = await showApp();
    await click(childButton);
    expect(screen.getByRole("button", { name: childButton, pressed: true })).toBeTruthy();
    expect(region("Roster").getByText("owner-1")).toBeTruthy();
    expect(region("Roster").getByText("worker-1")).toBeTruthy();
    expect(region("Roster").queryByText("former-worker")).toBeNull();
    await click(childButton);
    expect(region("Thread").getByText(message.content.body)).toBeTruthy();
    expect(region("Thread").getByText(purpose)).toBeTruthy();

    await advance(5_000);
    expect(calls("read_thread")).toEqual([
      ["read_thread", { sessionId: session.sessionId, pod: child, after: undefined }],
      ["read_thread", { sessionId: session.sessionId, pod: child, after: message.seq }],
    ]);
    expect(region("Thread").getAllByRole("listitem").map((item) => item.textContent)).toEqual([
      expect.stringContaining(message.content.body),
      expect.stringContaining("Handoff · build-lane"),
    ]);
    expect(container.querySelector("iframe, img")).toBeNull();
    await advance(5_000);
    expect(calls("read_thread").at(-1)).toEqual(["read_thread", { sessionId: session.sessionId, pod: child, after: event.seq }]);
    expect(region("Thread").getAllByRole("listitem")).toHaveLength(2);
  });
});

// Ticket 16 AC 3, UI
describe("Refresh and access changes", () => {
  test("pauses on blur and when hidden, then refreshes immediately in the foreground", async () => {
    const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
    stub();
    await showApp();
    await click(childButton);
    fireEvent(window, new Event("blur"));
    expect(screen.getByLabelText("Message").matches(":disabled")).toBe(true);
    await advance(30_000);
    expect(calls("list_pods")).toHaveLength(1);
    visibility.mockReturnValue("hidden");
    fireEvent(window, new Event("focus"));
    await advance(30_000);
    expect(calls("list_pods")).toHaveLength(1);
    visibility.mockReturnValue("visible");
    await act(async () => { fireEvent(document, new Event("visibilitychange")); });
    expect(calls("read_thread")).toHaveLength(2);
    expect(screen.getByLabelText("Message").matches(":disabled")).toBe(false);
    fireEvent(window, new Event("blur"));
    await act(async () => { fireEvent(window, new Event("focus")); });
    expect(calls("read_thread")).toHaveLength(3);
  });

  test("backs off with stale data, then resets to five seconds after success", async () => {
    let unreachable = false;
    stub({ list_pods: () => {
      if (unreachable) throw "unreachable";
      return listing;
    } });
    await showApp();
    await click(childButton);
    unreachable = true;
    await advance(5_000);
    expect(screen.getByRole("alert").textContent).toContain("last successful refresh");
    expect(region("Thread").getByText(message.content.body)).toBeTruthy();
    await advance(9_999);
    expect(calls("list_pods")).toHaveLength(2);
    await advance(1);
    expect(calls("list_pods")).toHaveLength(3);
    unreachable = false;
    await advance(19_999);
    expect(calls("list_pods")).toHaveLength(3);
    await advance(1);
    expect(screen.queryByRole("alert")).toBeNull();
    await advance(5_000);
    expect(calls("list_pods")).toHaveLength(5);
  });

  // Ticket 27 AC 5, UI
  test("IRC session and access changes", async () => {
    const delayed = deferredThread();
    let revoked = false;
    stub({
      list_pods: () => revoked ? { ...listing, pods: listing.pods.slice(1) } : listing,
      read_thread: (args) => args && "pod" in args && args.pod === child ? delayed.promise : [event],
      send: () => { throw "unreachable"; },
    });
    await showApp();
    await click(childButton);
    await click("#other");
    await click("Refresh");
    await advance(30_000);
    expect(calls("list_pods")).toHaveLength(1);
    await act(async () => { delayed.resolve([message]); });
    expect(region("Thread").getByText(event.content.body)).toBeTruthy();
    expect(screen.queryByText(message.content.body)).toBeNull();
    expect(calls("list_pods")).toHaveLength(2);
    expect(calls("read_thread").at(-1)).toEqual(["read_thread", { sessionId: session.sessionId, pod: other, after: undefined }]);
    fireEvent.click(screen.getByRole("checkbox", { name: "owner-1" }));
    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "Private draft" } });
    await click("Send");
    expect(screen.getByRole("button", { name: "Retry write" })).toBeTruthy();
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Retry write" }).disabled).toBe(true);
    revoked = true;
    await click("Refresh");
    expect(screen.queryByRole("region", { name: "Roster" })).toBeNull();
    expect(screen.queryByRole("region", { name: "Thread" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Retry write" })).toBeNull();
    expect(screen.queryByRole("button", { name: "#other" })).toBeNull();
  });

  test.each(["list", "selected read"])("clears a revoked selection reported by the %s", async (source) => {
    let revoked = false;
    stub({
      list_pods: () => revoked && source === "list" ? { ...listing, pods: listing.pods.slice(0, 1) } : listing,
      read_pod: () => {
        if (revoked && source === "selected read") throw "accessDenied";
        return { id: child, owner: "owner-1", workers: [], delegated_owners: [] };
      },
    });
    await showApp();
    await click(childButton);
    expect(region("Thread").getByText(message.content.body)).toBeTruthy();
    revoked = true;
    await advance(5_000);
    expect(screen.getByRole("alert").textContent).toBe("You no longer have access to this pod.");
    for (const name of ["Thread", "Roster"]) {
      expect(screen.queryByRole("region", { name })).toBeNull();
    }
    expect(screen.queryByRole("button", { name: childButton })).toBeNull();
    expect(screen.getByRole("button", { name: "#other" })).toBeTruthy();
  });

  test("clears all views and stops refreshing when Relay rejects authentication", async () => {
    let unauthorized = false;
    stub({ read_thread: () => {
      if (unauthorized) throw "authentication";
      return [message];
    } });
    await showApp();
    await click(childButton);
    expect(region("Thread").getByText(message.content.body)).toBeTruthy();
    unauthorized = true;
    await advance(5_000);
    expect(screen.getByRole("alert").textContent).toBe("Relay rejected the token.");
    for (const name of ["Thread", "Roster"]) {
      expect(screen.queryByRole("region", { name })).toBeNull();
    }
    await advance(30_000);
    expect(calls("list_pods")).toHaveLength(2);
  });

  test("clears every view on disconnect and ignores an old response after reconnect", async () => {
    const delayed = deferredThread();
    let connectedAgain = false;
    stub({
      list_pods: () => connectedAgain ? replacement.listing : listing,
      read_thread: (args) => {
        if (connectedAgain) return [event];
        return args && "after" in args && args.after ? delayed.promise : [message];
      },
      disconnect: () => undefined,
      connect: () => { connectedAgain = true; return replacement; },
    });
    const replacement = { ...session, sessionId: "replacement", listing: { ...listing, actor: "worker-2" } };
    await showApp();
    await click(childButton);
    expect(region("Thread").getByText(message.content.body)).toBeTruthy();
    await advance(5_000);
    expect(calls("read_thread")).toHaveLength(2);
    await click("Settings");
    await click("Disconnect");
    for (const name of ["Thread", "Roster"]) {
      expect(screen.queryByRole("region", { name })).toBeNull();
    }
    await click("Reconnect");
    await click(childButton);
    expect(calls("read_thread")).toHaveLength(3);
    await act(async () => { delayed.resolve([message]); });
    expect(region("Pods").getByText("worker-2")).toBeTruthy();
    expect(region("Thread").getByText(event.content.body)).toBeTruthy();
    expect(screen.queryByText(message.content.body)).toBeNull();
    expect(calls("read_thread").at(-1)).toEqual(["read_thread", { sessionId: replacement.sessionId, pod: child, after: undefined }]);
  });
});

// Ticket 17 AC 1, UI
describe("Send and reply", () => {
  test("sends to current members, replies with the parent UUID, and refreshes after writes", async () => {
    const write = vi.fn();
    stub({ send: write, reply: write });
    await showApp();
    await click(childButton);

    expect(screen.queryByRole("checkbox", { name: "former-worker" })).toBeNull();
    fireEvent.click(screen.getByRole("checkbox", { name: "owner-1" }));
    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "Hello" } });
    await click("Send");
    expect(calls("send")).toEqual([["send", { request: {
      sessionId: session.sessionId,
      input: { pod: child, id: expect.stringMatching(/^[\da-f-]{36}$/), to: ["owner-1"], body: "Hello" },
    } }]]);
    expect(calls("read_thread")).toHaveLength(2);

    await click(`Reply to #${message.seq}`);
    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "Answer" } });
    await click("Send reply");
    expect(calls("reply")).toEqual([["reply", { request: {
      sessionId: session.sessionId,
      input: { pod: child, id: expect.any(String), parent: message.id, to: ["owner-1"], body: "Answer" },
    } }]]);
    expect(calls("read_thread")).toHaveLength(3);
  });
});

// Ticket 17 AC 2, UI
describe("Steer and worker management", () => {
  test("workers see member actions only", async () => {
    stub();
    await showApp();
    await click(childButton);
    expect(screen.getByRole("button", { name: "Send" })).toBeTruthy();
    expect(screen.getByRole("button", { name: `Reply to #${message.seq}` })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Steer a stream" })).toBeNull();
    expect(screen.queryByLabelText("Worker agent ID")).toBeNull();
    expect(screen.queryByRole("button", { name: "Revoke worker-1" })).toBeNull();
  });

  test("owners steer, grant, confirm revocation, and see Relay refuse a stale action", async () => {
    const owned: PodList = { actor: "owner-1", pods: [{ id: child, role: "owner", purpose }] };
    const grant = vi.fn();
    const steer = vi.fn();
    const revoke = vi.fn(() => { throw "accessDenied"; });
    stub({
      connection_status: () => ({ ...session, listing: owned }),
      list_pods: () => owned,
      steer,
      grant_worker: grant,
      revoke_worker: revoke,
    });
    await showApp();
    await click(childButton);
    await click("Steer a stream");
    fireEvent.change(screen.getByLabelText("Stream"), { target: { value: "build" } });
    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "Wait for tests" } });
    await click("Send steer");
    expect(calls("steer")).toEqual([["steer", { request: {
      sessionId: session.sessionId,
      input: { pod: child, id: expect.any(String), stream: "build", body: "Wait for tests" },
    } }]]);
    fireEvent.change(screen.getByLabelText("Worker agent ID"), { target: { value: "new-worker" } });
    await click("Grant access");
    expect(calls("grant_worker")).toEqual([["grant_worker", { request: {
      sessionId: session.sessionId, input: { pod: child, agent: "new-worker" },
    } }]]);
    await click("Revoke worker-1");
    expect(revoke).not.toHaveBeenCalled();
    await click("Cancel revocation");
    expect(revoke).not.toHaveBeenCalled();
    await click("Revoke worker-1");
    await click("Confirm revocation");
    expect(calls("revoke_worker")).toEqual([["revoke_worker", { request: {
      sessionId: session.sessionId, input: { pod: child, agent: "worker-1" },
    } }]]);
    expect(screen.getByRole("alert").textContent).toBe("Pod access denied.");
  });
});

// Ticket 17 AC 3, UI
describe("Draft recovery and scope changes", () => {
  async function sendDraft() {
    fireEvent.click(screen.getByRole("checkbox", { name: "owner-1" }));
    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "Private draft" } });
    await click("Send");
  }

  test("waits for Relay to recover, then retries exactly the original request", async () => {
    let offline = false;
    const send = vi.fn(() => {
      if (!offline && send.mock.calls.length === 1) {
        offline = true;
        throw "unreachable";
      }
    });
    stub({
      list_pods: () => { if (offline) throw "unreachable"; return listing; },
      send,
    });
    await showApp();
    await click(childButton);
    await sendDraft();

    expect(screen.getByRole("alert", { name: "" }).textContent).not.toContain("Private draft");
    const draft = screen.getByLabelText<HTMLInputElement>("Message");
    expect(draft.value).toBe("Private draft");
    expect(draft.matches(":disabled")).toBe(true);
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Retry write" }).disabled).toBe(true);
    offline = false;
    await click("Refresh");
    await click("Retry write");
    expect(calls("send")).toHaveLength(2);
    expect(calls("send")[1]).toEqual(calls("send")[0]);
    expect(screen.getByLabelText<HTMLInputElement>("Message").value).toBe("");
  });

  test("discards a pending draft when switching pods and when replacing credentials", async () => {
    stub({
      send: () => { throw { message: "Private draft and bearer token" }; },
      connect: () => ({ ...session, sessionId: "replacement-session", listing: { ...listing, actor: "worker-2" } }),
    });
    await showApp();
    await click(childButton);
    await sendDraft();
    expect(screen.getByRole("alert").textContent).not.toMatch(/Private draft|bearer token/);
    expect(screen.getByRole("button", { name: "Retry write" })).toBeTruthy();
    await click("#other");
    await click(childButton);
    expect(screen.queryByRole("button", { name: "Retry write" })).toBeNull();
    expect(screen.getByLabelText<HTMLInputElement>("Message").value).toBe("");

    await sendDraft();
    await click("Settings");
    await click("Reconnect");
    await click(childButton);
    expect(region("Pods").getByText("worker-2")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Retry write" })).toBeNull();
    expect(screen.getByLabelText<HTMLInputElement>("Message").value).toBe("");
    expect(calls("send")).toHaveLength(2);
  });
  test("clears a revoked member's view immediately when Relay refuses a write", async () => {
    stub({ send: () => { throw "accessDenied"; } });
    await showApp();
    await click(childButton);
    await sendDraft();

    expect(screen.getByRole("alert").textContent).toBe("Pod access denied.");
    expect(screen.queryByRole("region", { name: "Thread" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Retry write" })).toBeNull();
    expect(screen.queryByRole("button", { name: childButton })).toBeNull();
  });

});

// Ticket 19 AC 2 and 3, UI
describe("Desktop workspace navigation", () => {
  test("groups authorized lanes, keeps parent threads selectable, and displays the selected role", async () => {
    const pods: PodList = {
      ...listing,
      pods: [...listing.pods, { id: "root", role: "owner", purpose: null }],
    };
    stub({
      connection_status: () => ({ ...session, listing: pods }),
      list_pods: () => pods,
    });
    await showApp();
    expect(screen.getByText(networkLabel)).toBeTruthy();

    const group = within(screen.getByRole("list", { name: "root" }));
    expect(group.getByRole("button", { name: childButton }).textContent).toContain("#child");
    await click("#root");
    expect(screen.getByRole("heading", { name: "#root" })).toBeTruthy();
    expect(screen.getByText("owner", { selector: ".identity-role" })).toBeTruthy();
    await click(childButton);
    expect(screen.getByRole("heading", { name: "#root/child" })).toBeTruthy();
    expect(screen.getByText("worker", { selector: ".identity-role" })).toBeTruthy();

    await click("Collapse sidebar");
    expect(screen.queryByRole("button", { name: childButton })).toBeNull();
    await click("Expand sidebar");
    expect(screen.getByRole("button", { name: childButton, pressed: true })).toBeTruthy();
  });

  test("opens activity, roster, and settings without discarding the selected draft", async () => {
    stub({
      read_thread: () => [message, event],
    });
    await showApp();
    await click(childButton);
    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "draft" } });
    await click("Activity");
    expect(region("Activity").getByText(event.content.body)).toBeTruthy();
    expect(region("Activity").queryByText(message.content.body)).toBeNull();
    expect(screen.queryByRole("button", { name: "Tasks" })).toBeNull();
    expect(calls("read_inbox")).toHaveLength(0);
    await click(childButton);
    expect(region("Roster").getByText("owner-1")).toBeTruthy();
    await click("Settings");
    expect(screen.getByLabelText("Appearance")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Forget connection" })).toBeTruthy();
    await click(childButton);
    expect(screen.getByLabelText<HTMLInputElement>("Message").value).toBe("draft");
  });

  test("reports live polling, stale cached views, and an offline pod until refresh succeeds", async () => {
    let unreachable = false;
    stub({ list_pods: () => {
      if (unreachable) throw "unreachable";
      return listing;
    } });
    await showApp();
    await click(childButton);
    const health = () => screen.getByRole("status", { name: "Polling status" }).textContent;
    expect(health()).toContain("live");
    fireEvent(window, new Event("blur"));
    expect(health()).toContain("stale");
    await act(async () => { fireEvent(window, new Event("focus")); });
    unreachable = true;
    await click("Refresh");
    expect(health()).toContain("stale");
    expect(region("Thread").getByText(message.content.body)).toBeTruthy();
    await click("#other");
    expect(health()).toContain("offline");
    unreachable = false;
    await click("Refresh");
    expect(health()).toContain("live");
  });

  // Ticket 27 AC 1, UI
  test("Relay AI IRC shell and appearance", async () => {
    stub({ send: () => undefined, open_update_page: () => undefined });
    await showApp();
    await click(childButton);
    expect(screen.getByRole("heading", { name: "Relay" })).toBeTruthy();
    expect(screen.getByText("AI IRC")).toBeTruthy();
    await click("Toggle nick list");
    expect(screen.queryByRole("region", { name: "Roster" })).toBeNull();
    await click("Toggle nick list");
    expect(region("Roster")).toBeTruthy();
    fireEvent.click(screen.getByRole("checkbox", { name: "owner-1" }));
    const draft = screen.getByLabelText("Message");
    expect(draft.tagName).toBe("INPUT");
    fireEvent.change(draft, { target: { value: "Ready" } });
    expect(fireEvent.keyDown(draft, { key: "Enter", shiftKey: true })).toBe(false);
    expect(fireEvent.keyDown(draft, { key: "Enter", isComposing: true })).toBe(true);
    expect(calls("send")).toHaveLength(0);
    await act(async () => { fireEvent.keyDown(draft, { key: "Enter" }); });
    expect(calls("send")).toHaveLength(1);
    await click("Settings");
    expect(screen.getByRole("option", { name: "System" })).toBeTruthy();
    for (const value of ["light", "dark"]) {
      fireEvent.change(screen.getByLabelText("Appearance"), { target: { value } });
      expect(document.documentElement.dataset.theme).toBe(value);
    }
    await click("Download update");
    expect(calls("open_update_page")).toHaveLength(1);
  });
});

// Ticket 27 AC 2, UI
test("Channel groups and unread cursors", async () => {
  const high = { ...event, id: "m3", seq: "18446744073709551613" };
  const newer = { ...event, id: "m4", seq: "18446744073709551614" };
  const parent = { id: "root", role: "owner", purpose: null } satisfies PodList["pods"][number];
  let head = message.seq;
  let showParent = false;
  let allowed = true;
  const discover = (): PodList => ({
    ...listing,
    pods: [listing.pods[0], ...(allowed ? [{ ...listing.pods[1], head }] : []), ...(showParent ? [parent] : [])],
  });
  stub({
    connection_status: () => ({ ...session, listing: discover() }),
    list_pods: discover,
    read_thread: (args) => args && "after" in args && args.after ? [newer] : [message, high],
  });
  await showApp();
  const channel = () => screen.getByRole("button", { name: childButton });
  const marker = () => channel().getAttribute("aria-describedby");
  expect(screen.getByRole("list", { name: "root" }).closest("details")?.querySelector("summary")?.textContent).toMatch(/^root/);
  expect(marker()).toBeNull();
  head = high.seq;
  showParent = true;
  await advance(5_000);
  expect(screen.getByRole("button", { name: "#root" })).toBeTruthy();
  expect(marker()).toBe("unread-description");
  expect(calls("read_pod")).toHaveLength(0);
  expect(calls("read_thread")).toHaveLength(0);
  await click(childButton);
  expect(marker()).toBeNull();
  const area = region("Thread").getByRole("region", { name: "Scrollback" });
  Object.defineProperties(area, { scrollHeight: { value: 300 }, clientHeight: { value: 100 } });
  area.scrollTop = 10;
  fireEvent.scroll(area);
  head = newer.seq;
  await advance(5_000);
  expect(marker()).toBe("unread-description");
  expect(area.scrollTop).toBe(10);
  area.scrollTop = 200;
  fireEvent.scroll(area);
  expect(marker()).toBeNull();
  await click("#other");
  head = "18446744073709551615";
  await click("Refresh");
  expect(marker()).toBe("unread-description");
  allowed = false;
  await click("Refresh");
  expect(screen.queryByRole("button", { name: childButton })).toBeNull();
  allowed = true;
  await click("Refresh");
  expect(marker()).toBeNull();
});

// Ticket 27 AC 3, UI
test("IRC scrollback and membership notices", async () => {
  let workers = [{ agent: "worker-1", state: "active" }, { agent: "departing", state: "active" }];
  let failed = false;
  stub({
    read_pod: () => {
      if (failed) throw "unreachable";
      return { id: child, owner: "owner-1", delegated_owners: [], workers };
    },
    read_thread: () => [message, event],
  });
  await showApp();
  await click(childButton);
  const history = screen.getByRole("region", { name: "Scrollback" });
  const scrollback = within(history);
  expect(scrollback.getByText(message.content.body)).toBeTruthy();
  expect(scrollback.getAllByText("owner-1")).toHaveLength(2);
  const time = history.querySelector("time");
  expect(time?.getAttribute("datetime")).toBe(message.timestamp);
  const local = new Date(message.timestamp);
  expect(time?.textContent).toBe([local.getHours(), local.getMinutes()].map((part) => String(part).padStart(2, "0")).join(":"));
  expect(scrollback.queryByText("departing joined")).toBeNull();
  Object.defineProperties(history, { scrollHeight: { value: 300 }, clientHeight: { value: 100 } });
  history.scrollTop = 30;
  fireEvent.scroll(history);
  workers = [workers[0], { agent: "arriving", state: "active" }];
  failed = true;
  await click("Refresh");
  expect(scrollback.queryByText("departing parted")).toBeNull();
  failed = false;
  await click("Refresh");
  await click("Refresh");
  expect(history.scrollTop).toBe(30);
  expect(scrollback.getAllByRole("listitem").map((item) => item.textContent)).toEqual([
    expect.stringContaining(message.content.body),
    expect.stringContaining("Handoff · build-lane"),
    expect.stringContaining("arriving joined"),
    expect.stringContaining("departing parted"),
  ]);
});

// Ticket 27 AC 4, UI
test("IRC nick modes and pod actions", async () => {
  const send = vi.fn();
  stub({
    send,
    read_pod: () => ({
      id: child, owner: "owner-1", delegated_owners: ["delegate"],
      workers: [{ agent: "worker-1", state: "active" }, { agent: "revoked", state: "revoked" }],
    }),
  });
  await showApp();
  await click(childButton);
  expect(region("Roster").getAllByRole("listitem").map((item) => item.textContent)).toEqual([
    "~owner-1Parent owner", "@delegateDelegated owner", "+worker-1Worker",
  ]);
  fireEvent.click(screen.getByRole("checkbox", { name: "delegate" }));
  fireEvent.change(screen.getByLabelText("Message"), { target: { value: "Ready" } });
  await click("Send");
  expect(send).toHaveBeenCalledWith({ request: {
    sessionId: session.sessionId, input: { pod: child, id: expect.any(String), to: ["delegate"], body: "Ready" },
  } });
  expect(screen.getByRole("button", { name: `Reply to #${message.seq}` })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Steer a stream" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Tasks" })).toBeNull();
  expect(calls("read_inbox")).toHaveLength(0);
});

const assignment = "c9559ce0-7824-4b3e-8c55-0f602904eb14";
const approveId = "c9559ce0-7824-4b3e-8c55-0f602904eb15";
const denyId = "c9559ce0-7824-4b3e-8c55-0f602904eb16";
const withdrawId = "c9559ce0-7824-4b3e-8c55-0f602904eb17";

async function irc(line: string) {
  const draft = screen.getByLabelText("Message");
  fireEvent.change(draft, { target: { value: line } });
  await act(async () => { fireEvent.keyDown(draft, { key: "Enter" }); });
}

// Ticket 29 AC 1, UI
test("IRC input parses and routes Relay commands", async () => {
  stub({
    connection_status: () => ({ ...session, listing: parentListing }), list_pods: () => parentListing,
    send: () => {}, reply: () => {}, handoff: () => {}, steer: () => {},
  });
  await showApp();
  await click(childButton);
  await irc("/help");
  expect(screen.getByText(/\/handoff STREAM NICK\|--all TEXT/).textContent).toContain("//TEXT");
  await irc("/topic");
  expect(screen.getAllByText(purpose)).toHaveLength(2);
  expect(document.querySelector("iframe")).toBeNull();
  for (const invalid of ["/run <sensitive>", "/topic extra", "/msg worker-1", "/handoff a worker-1", "/steer bad/stream text"]) {
    await irc(invalid);
    expect(screen.getByRole("alert").textContent).toBe("Unknown command or invalid syntax. Enter /help for command syntax.");
    expect(screen.getByLabelText<HTMLInputElement>("Message").value).toBe(invalid);
  }
  await irc("/msg former-worker no");
  expect(screen.getByRole("alert").textContent).toBe("Choose a current member of this channel.");
  expect(calls("send")).toHaveLength(0);
  expect(calls("handoff")).toHaveLength(0);
  expect(calls("steer")).toHaveLength(0);

  await irc("/msg worker-1 Hello  there");
  expect(joinScope(calls("send")[0]?.[1])).toEqual({ pod: child, id: expect.any(String), to: ["worker-1"], body: "Hello  there" });
  fireEvent.click(screen.getByRole("checkbox", { name: "worker-1" }));
  await irc("Plain input");
  expect(joinScope(calls("send")[1]?.[1])).toMatchObject({ to: ["worker-1"], body: "Plain input" });
  await click(`Reply to #${message.seq}`);
  fireEvent.click(screen.getByRole("checkbox", { name: "worker-1" }));
  await irc("//literal");
  expect(joinScope(calls("reply")[0]?.[1])).toMatchObject({ to: ["worker-1"], parent: message.id, body: "/literal" });
  await irc("/handoff build worker-1 Run the build");
  await irc("/handoff build --all New build");
  expect(calls("handoff").map(([, args]) => joinScope(args))).toEqual([
    { pod: child, id: expect.any(String), stream: "build", to: ["worker-1"], body: "Run the build" },
    { pod: child, id: expect.any(String), stream: "build", all: true, body: "New build" },
  ]);
  await irc("/steer build Hold");
  expect(joinScope(calls("steer")[0]?.[1])).toMatchObject({ pod: child, stream: "build", body: "Hold" });
});

// Ticket 29 AC 2, UI
test("IRC join and approval commands use Requests actions", async () => {
  const records = [{ ...join, id: approveId }, { ...join, id: denyId }];
  const mine = [{ ...join, id: withdrawId, requester: parentListing.actor }];
  stub({
    connection_status: () => ({ ...session, listing: parentListing }), list_pods: () => parentListing,
    list_join_requests: (args) => joinScope(args) === child ? records : joinScope(args) === null ? mine : [],
    write_join_request: () => {},
  });
  await showApp();
  await irc("/join #remote/exact");
  expect(joinScope(calls("write_join_request")[0]?.[1])).toEqual({ pod: "remote/exact", id: expect.any(String), action: { kind: "request" } });
  await irc("/join #root/*");
  expect(calls("write_join_request")).toHaveLength(1);
  await click("Close outcomes");
  await irc("/join #root");
  expect(screen.getByRole("heading", { name: "#root" })).toBeTruthy();
  await irc(`/approve ${approveId}`);
  expect(calls("write_join_request")).toHaveLength(1);
  await irc("/join #root/child");
  await irc("/approve c9559ce0");
  await irc(`/deny ${withdrawId}`);
  await irc(`/withdraw ${approveId}`);
  expect(calls("write_join_request")).toHaveLength(1);
  await irc(`/approve ${approveId.toUpperCase()}`);
  await irc(`/approve ${approveId} subpod_owner`);
  await irc(`/deny ${denyId} Review <reason>`);
  await irc(`/withdraw ${withdrawId}`);
  expect(calls("write_join_request").slice(1).map(([, args]) => joinScope(args))).toEqual([
    { pod: child, id: approveId, action: { kind: "approve", role: "worker" } },
    { pod: child, id: approveId, action: { kind: "approve", role: "subpod_owner" } },
    { pod: child, id: denyId, action: { kind: "deny", reason: "Review <reason>" } },
    { pod: child, id: withdrawId, action: { kind: "withdraw" } },
  ]);
  expect(screen.queryByText("Review <reason>")).toBeNull();

  cleanup();
  ipc.mockClear();
  stub({
    connection_status: () => ({ ...session, listing: delegatedListing }), list_pods: () => delegatedListing,
    list_join_requests: () => records, write_join_request: () => {},
  });
  await showApp();
  await click(childButton);
  await irc(`/approve ${approveId} subpod_owner`);
  expect(screen.getByRole("alert")).toBeTruthy();
  expect(calls("write_join_request")).toHaveLength(0);
  await irc(`/approve ${approveId} worker`);
  expect(calls("write_join_request")).toHaveLength(1);
});

// Ticket 29 AC 3, UI
test("IRC claim notices are local and acknowledge once", async () => {
  const expires = "2026-12-08T12:30:00Z";
  let claim = () => ({ expires_at: expires, epoch: "1" });
  stub({
    claim: () => claim(),
    connect: () => ({ ...session, sessionId: "replacement-session" }),
  });
  await showApp();
  await click(childButton);
  await irc(`/claim ${assignment}`);
  await irc(`/claim ${assignment}`);
  expect(calls("claim")).toEqual(Array.from({ length: 2 }, () => ["claim", {
    request: { sessionId: session.sessionId, input: { pod: child, id: assignment } },
  }]));
  const notice = region("Scrollback").getByText(new RegExp(`Claimed ${assignment}`));
  expect(notice.querySelector("time")?.dateTime).toBe(expires);
  expect(calls("send")).toHaveLength(0);
  await click("#other");
  expect(screen.queryByText(/Claimed /)).toBeNull();
  await click(childButton);
  expect(region("Scrollback").getAllByText(/Claimed /)).toHaveLength(1);

  claim = () => { throw { message: "Private claim response" }; };
  await irc(`/claim ${assignment}`);
  expect(screen.getByRole("alert").textContent).toMatch(/Submit \/claim again/);
  expect(screen.queryByRole("button", { name: "Retry write" })).toBeNull();
  await advance(5_000);
  expect(calls("claim")).toHaveLength(3);
  expect(screen.getByLabelText<HTMLInputElement>("Message").value).toBe(`/claim ${assignment}`);

  await click("Settings");
  await click("Reconnect");
  await click(childButton);
  expect(screen.queryByText(/Claimed /)).toBeNull();
});

// Ticket 29 AC 4, UI
test("IRC command drafts and retries stay in their session", async () => {
  let fail = true;
  let acknowledge: () => void = () => {};
  const late = new Promise<void>((resolve) => { acknowledge = resolve; });
  stub({
    handoff: () => {
      if (fail) throw { message: "Private handoff" };
      if (calls("handoff").length === 3) return late;
    },
    connect: () => ({ ...session, sessionId: "replacement-session" }),
  });
  await showApp();
  await click(childButton);
  const command = "/handoff build owner-1 Private handoff";
  await irc(command);
  expect(screen.getByRole("alert").textContent).not.toContain("Private handoff");
  expect(screen.getByLabelText<HTMLInputElement>("Message").value).toBe(command);
  expect(calls("handoff")).toHaveLength(1);
  fail = false;
  await click("Refresh");
  await click("Retry write");
  expect(calls("handoff")[1]).toEqual(calls("handoff")[0]);
  await irc(command);
  await click("#other");
  await irc("/unknown private text");
  await act(async () => { acknowledge(); });
  expect(screen.getByRole("alert").textContent).toBe("Unknown command or invalid syntax. Enter /help for command syntax.");
  expect(screen.getByLabelText<HTMLInputElement>("Message").value).toBe("/unknown private text");
  await click("Settings");
  await click("Reconnect");
  await click(childButton);
  expect(screen.getByLabelText<HTMLInputElement>("Message").value).toBe("");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(calls("handoff")).toHaveLength(3);
});

test("An uncertain join reuses its UUID across Requests and IRC input", async () => {
  stub({
    write_join_request: () => {
      if (calls("write_join_request").length < 3) throw "unreachable";
    },
  });
  await showApp();
  await click("Requests");
  fireEvent.change(screen.getByLabelText("Full channel ID"), { target: { value: "#remote/exact" } });
  await click("Request access");
  await click("Discard pending action");
  await click("#other");
  await irc("/join #remote/exact");
  expect(calls("write_join_request")[1]).toEqual(calls("write_join_request")[0]);
  await click("Requests");
  fireEvent.change(screen.getByLabelText("Full channel ID"), { target: { value: "remote/exact" } });
  await click("Request access");
  expect(calls("write_join_request")[2]).toEqual(calls("write_join_request")[0]);
  fireEvent.change(screen.getByLabelText("Full channel ID"), { target: { value: "remote/exact" } });
  await click("Request access");
  expect(calls("write_join_request")[3]).not.toEqual(calls("write_join_request")[0]);
});

// Ticket 32 AC 1, UI
test("IRC project groups counts and quick switcher", async () => {
  let current = { ...delegatedListing, pods: [...delegatedListing.pods, listing.pods[0]] };
  stub({
    connection_status: () => ({ ...session, listing: current }),
    list_pods: () => current,
    owner_pending_counts: () => ({ root: 2, other: 5, hidden: 99 }),
  });
  const container = await showApp();
  const dialog = container.querySelector("dialog");
  if (!dialog) throw new Error("Missing channel switcher");
  dialog.showModal = () => { dialog.open = true; };
  dialog.close = () => { dialog.open = false; };

  current = { ...current, pods: current.pods.map((pod) => pod.id === child ? { ...pod, head: "12" } : pod) };
  await click("Refresh");
  const group = screen.getByRole("list", { name: "root" }).closest("details");
  expect(group?.querySelector("summary")?.textContent).toMatch(/root.*1 unread.*2 pending/);
  expect(container.textContent).not.toMatch(/5 pending|99 pending/);
  expect(screen.queryByRole("button", { name: "#root" })).toBeNull();
  const summary = group?.querySelector("summary");
  if (!summary) throw new Error("Missing project disclosure");
  fireEvent.click(summary);
  expect(group?.hasAttribute("open")).toBe(false);
  fireEvent.click(summary);
  expect(group?.hasAttribute("open")).toBe(true);

  const filter = screen.getByRole("searchbox", { name: "Filter channels" });
  fireEvent.change(filter, { target: { value: "CHILD" } });
  expect(screen.queryByRole("button", { name: "#other" })).toBeNull();
  expect(screen.getByRole("button", { name: childButton })).toBeTruthy();

  fireEvent.keyDown(window, { key: "k", metaKey: true });
  const switcher = within(screen.getByRole("dialog", { name: "Switch channel" }));
  const query = switcher.getByLabelText("Find a channel");
  fireEvent.change(query, { target: { value: "#ROOT/CHILD" } });
  const results = switcher.getByRole("list", { name: "Matching channels" });
  expect(within(results).getAllByRole("button").map((result) => result.textContent)).toEqual([childButton]);
  fireEvent.change(query, { target: { value: "hidden" } });
  expect(switcher.getByText("No matching channels.")).toBeTruthy();
  fireEvent.change(query, { target: { value: "child" } });
  expect(query.closest("form")).toBeTruthy();
  await act(async () => { query.closest("form")?.requestSubmit(); });
  expect(screen.getByRole("heading", { name: childButton })).toBeTruthy();
  expect(screen.queryByRole("dialog")).toBeNull();
});

// Ticket 32 AC 2, UI
test("Owner overview and project approval preview", async () => {
  const parent = { ...join, pod: "root", requester: "parent-visitor" };
  const childRequests = Array.from({ length: 101 }, (_, i) => ({ ...join, id: `request-${i}`, requester: `visitor-${i}` }));
  const otherRequest = { ...join, pod: "other", requester: "other-visitor" };
  const current: PodList = { ...parentListing, pods: [...parentListing.pods, { id: "other", role: "owner", purpose: null }] };
  let childQueue = childRequests;
  let attempts = 0;
  let remaining = 102;
  const expected = [parent, ...childRequests.slice(0, 99)];
  stub({
    connection_status: () => ({ ...session, listing: current }),
    list_pods: () => current,
    owner_pending_counts: () => ({ root: remaining, other: 1 }),
    list_join_requests: (args) => {
      const scope = joinScope(args);
      return scope === child ? childQueue : scope === "root" ? [parent] : scope === "other" ? [otherRequest] : [];
    },
    approve_project: () => {
      attempts += 1;
      if (attempts === 1) throw "unreachable";
      remaining = 4;
      childQueue = [...childRequests.slice(98), { ...join, id: "newcomer", requester: "newcomer" }];
      return expected.map(({ pod, id }, i) => ({ pod, id, status: i === 99 ? "conflict" : "approved" }));
    },
  });
  await showApp();
  await click(childButton);
  await click("Requests");
  const rootQueue = region("Owner queues for root");
  expect(region("Owner queues for other").getByText("other-visitor")).toBeTruthy();
  expect(region("Owner queue for #root").getByText("parent-visitor")).toBeTruthy();
  await act(async () => { fireEvent.click(rootQueue.getByRole("button", { name: `Approve all for this project on ${networkLabel}` })); });
  const preview = region("Project approval for root");
  expect(preview.getAllByRole("listitem")).toHaveLength(100);
  expect(preview.getByText(/parent-visitor · #root$/)).toBeTruthy();
  expect(preview.queryByText(/visitor-99/)).toBeNull();
  expect(calls("approve_project")).toHaveLength(0);
  const rosterReads = calls("read_pod").length;
  await act(async () => { fireEvent.click(preview.getByRole("button", { name: `Confirm approvals on ${networkLabel}` })); });
  expect(preview.getByRole("alert").textContent).toMatch(/could not confirm/);
  await act(async () => { fireEvent.click(preview.getByRole("button", { name: `Retry reviewed approvals on ${networkLabel}` })); });
  const payload = { parent: "root", requests: expected.map(({ pod, id }) => ({ pod, id })) };
  expect(calls("approve_project").map(([, args]) => joinScope(args))).toEqual([payload, payload]);
  expect(preview.getAllByText(/Approved as Worker/)).toHaveLength(99);
  expect(preview.getByText(/visitor-98.*already decided or changed/)).toBeTruthy();
  expect(preview.queryByText(/newcomer/)).toBeNull();
  expect(screen.getByText("0 unread · 4 pending")).toBeTruthy();
  expect(calls("read_pod").length).toBeGreaterThan(rosterReads);
});

// Ticket 32 AC 3, UI
test("IRC wildcard join previews and requests authorized project targets", async () => {
  let current = listing;
  let targets = [child, "root/new-team", "root/ineligible", "root/uncertain"];
  let retry = false;
  stub({
    connection_status: () => ({ ...session, listing: current }),
    list_pods: () => current,
    project_join_targets: () => targets,
    request_project_join: (args) => {
      const input = joinScope(args);
      if (!input || typeof input !== "object" || !("request" in input)
        || !input.request || typeof input.request !== "object" || !("pod" in input.request)) throw "invalidWrite";
      if (input.request.pod === "root/ineligible") throw "joinIneligible";
      if (input.request.pod === "root/uncertain" && !retry) throw "unreachable";
    },
    write_join_request: () => {},
  });
  await showApp();
  await irc("/join root/*");
  expect(screen.getByRole("alert").textContent).toMatch(/Use \/join #root first/);
  expect(calls("project_join_targets")).toHaveLength(0);
  await irc("/join #root");
  expect(joinScope(calls("write_join_request")[0]?.[1])).toMatchObject({ pod: "root" });
  current = { ...current, pods: [...current.pods, { id: "root", purpose: null, role: "worker" }] };
  await click("Refresh");
  await irc("/join #root/*");
  const preview = region("Join project root");
  expect(preview.getByText("#root · Already a member")).toBeTruthy();
  expect(preview.getByText("#root/child · Already a member")).toBeTruthy();
  expect(preview.getByText("#root/new-team · Request access")).toBeTruthy();
  expect(calls("request_project_join")).toHaveLength(0);
  targets = [...targets, "root/later"];
  await click("Confirm project joins");
  const writes = calls("request_project_join");
  expect(writes.map(([, args]) => joinScope(args))).toEqual(["new-team", "ineligible", "uncertain"].map((name) => ({
    parent: "root", request: { pod: `root/${name}`, id: expect.any(String) },
  })));
  expect(preview.getByText(/new-team.*acknowledged/)).toBeTruthy();
  expect(preview.getByText(/ineligible.*ineligible/)).toBeTruthy();
  expect(preview.getByText(/uncertain.*unconfirmed/)).toBeTruthy();
  retry = true;
  await click("Retry unconfirmed joins");
  expect(calls("request_project_join").slice(3)).toEqual([writes[2]]);
  expect(preview.getByText(/uncertain.*acknowledged/)).toBeTruthy();
  expect(preview.queryByText(/root\/later/)).toBeNull();
  expect(calls("project_join_targets")).toHaveLength(1);
});

// Ticket 32 AC 4, UI
test("IRC project data clears on role or session changes", async () => {
  let current = parentListing;
  let finish: () => void = () => { throw new Error("Missing in-flight approval"); };
  const deferred = new Promise<unknown>((resolve) => {
    finish = () => resolve([{ pod: child, id: join.id, status: "approved" }]);
  });
  stub({
    connection_status: () => ({ ...session, listing: current }),
    connect: () => ({ ...session, sessionId: "replacement", listing: current }),
    list_pods: () => current,
    owner_pending_counts: () => ({ root: 1 }),
    list_join_requests: (args) => joinScope(args) === child ? [join] : [],
    approve_project: () => deferred,
    project_join_targets: () => [child, "root/private-child"],
  });
  await showApp();
  await click("Requests");
  await click(`Approve all for this project on ${networkLabel}`);
  await click(`Confirm approvals on ${networkLabel}`);
  current = { ...parentListing, pods: [{ ...parentListing.pods[0], role: "worker" }] };
  await click("Refresh");
  expect(screen.queryByText(/1 pending|visitor/)).toBeNull();
  expect(screen.queryByRole("button", { name: childButton })).toBeNull();
  expect(screen.queryByRole("region", { name: "Project approval for root" })).toBeNull();

  await click("#root");
  await irc("/join root/*");
  expect(region("Join project root").getByText(/private-child/)).toBeTruthy();
  current = { ...listing, pods: [] };
  await click("Refresh");
  expect(screen.queryByText(/private-child/)).toBeNull();
  await click("Settings");
  await click("Reconnect");
  expect(calls("connect")).toHaveLength(1);
  await act(async () => { finish(); });
  expect(screen.queryByText(/Approved as Worker|1 pending|private-child|visitor/)).toBeNull();
});


// Ticket 33 AC 2, UI.
test("IRC networks keep channel drafts and actors separate", async () => {
  const secondListing = { ...listing, actor: "worker-2" };
  stub({
    connection_status: () => [session, { ...second, listing: secondListing }],
    list_pods: (args) => (args && "sessionId" in args ? args.sessionId : undefined) === second.sessionId ? secondListing : listing,
    read_thread: (args) => (args && "sessionId" in args ? args.sessionId : undefined) === second.sessionId ? [event] : [message],
    send: () => undefined,
  });
  await showApp();
  const channels = within(screen.getByRole("navigation", { name: "Channels" }));
  const a = within(channels.getByRole("region", { name: networkLabel }));
  const b = within(channels.getByRole("region", { name: secondLabel }));
  const composer = () => screen.getByLabelText<HTMLInputElement>("Message");
  const open = async (network: typeof a) => {
    await act(async () => { fireEvent.click(network.getByRole("button", { name: childButton })); });
  };

  expect(a.getByText("worker-1")).toBeTruthy();
  expect(b.getByText("worker-2")).toBeTruthy();
  await open(a);
  fireEvent.change(composer(), { target: { value: "Customer A draft" } });
  expect(region("Thread").getByText(message.content.body)).toBeTruthy();

  await open(b);
  expect(composer().value).toBe("");
  expect(screen.getAllByLabelText("Message")).toHaveLength(1);
  expect(region("Thread").getByText(event.content.body)).toBeTruthy();
  expect(screen.queryByText(message.content.body)).toBeNull();
  fireEvent.change(composer(), { target: { value: "Customer B draft" } });

  await open(a);
  expect(composer().value).toBe("Customer A draft");
  await open(b);
  expect(composer().value).toBe("Customer B draft");
  await irc("/msg owner-1 send to B");
  expect(calls("send")).toEqual([["send", {
    request: { sessionId: second.sessionId, input: { pod: child, body: "send to B", to: ["owner-1"], id: expect.any(String) } },
  }]]);
  expect(a.getByRole("button", { name: childButton, pressed: false })).toBeTruthy();
});

// Ticket 33 AC 3, UI.
test("Owner overview routes decisions to the displayed network", async () => {
  stub({
    connection_status: () => [
      { ...session, listing: parentListing }, { ...second, listing: parentListing },
      { kind: "disconnected", endpoint: "https://offline.test/mcp", name: "Offline" },
    ],
    list_pods: () => parentListing,
    list_join_requests: (args) => joinScope(args) === child ? [join] : [],
    write_join_request: () => undefined,
    approve_project: () => [{ pod: child, id: join.id, status: "approved" }],
  });
  await showApp();
  await click("Requests");
  const overview = within(screen.getByRole("heading", { name: "Requests" }).closest(".workspace-main")!);
  const a = within(overview.getByRole("region", { name: networkLabel }));
  const b = within(overview.getByRole("region", { name: secondLabel }));
  const offline = within(overview.getByRole("region", { name: "Offline · https://offline.test/mcp" }));
  expect(offline.getByText(/Disconnected/)).toBeTruthy();
  expect(offline.queryByText(join.requester)).toBeNull();
  expect(a.getByText(join.requester)).toBeTruthy();
  expect(b.getByText(join.requester)).toBeTruthy();

  await act(async () => { fireEvent.click(b.getByRole("button", { name: `Approve on ${secondLabel}` })); });
  expect(calls("write_join_request")[0]?.[1]).toEqual({
    request: { sessionId: second.sessionId, input: { pod: child, id: join.id, action: { kind: "approve", role: "worker" } } },
  });
  await act(async () => { fireEvent.click(a.getByRole("button", { name: `Approve all for this project on ${networkLabel}` })); });
  await act(async () => { fireEvent.click(a.getByRole("button", { name: `Confirm approvals on ${networkLabel}` })); });
  expect(calls("approve_project")[0]?.[1]).toEqual({
    request: { sessionId: session.sessionId, input: { parent: "root", requests: [{ pod: child, id: join.id }] } },
  });
});

// Ticket 33 AC 4, UI.
test("Relay network failure clears only its own views", async () => {
  const delayed = deferredThread();
  const secondJoin = { ...join, requester: "second-network-visitor" };
  stub({
    connection_status: () => [{ ...session, listing: parentListing }, { ...second, listing: parentListing }],
    list_pods: () => parentListing,
    read_thread: (args) => (args && "sessionId" in args ? args.sessionId : undefined) === session.sessionId ? delayed.promise : [event],
    write_join_request: () => { throw "authentication"; },
    list_join_requests: (args) => {
      const request = args && "request" in args ? args.request : null;
      const onSecond = request && typeof request === "object" && "sessionId" in request && request.sessionId === second.sessionId;
      return joinScope(args) === child ? [onSecond ? secondJoin : join] : [];
    },
  });
  await showApp();
  const channels = within(screen.getByRole("navigation", { name: "Channels" }));
  const network = (label: string) => within(channels.getByRole("region", { name: label }));
  // An A channel refresh waits for a deferred response. B can still read and compose.
  await act(async () => { fireEvent.click(network(networkLabel).getByRole("button", { name: childButton })); });
  await act(async () => { fireEvent.click(network(secondLabel).getByRole("button", { name: childButton })); });
  expect(region("Thread").getByText(event.content.body)).toBeTruthy();
  const draft = "B remains connected";
  fireEvent.change(screen.getByLabelText("Message"), { target: { value: draft } });

  await act(async () => { delayed.resolve([message]); });
  await click("Requests");
  await click(`Approve on ${networkLabel}`);
  expect(network(networkLabel).queryByRole("button", { name: childButton })).toBeNull();
  expect(network(networkLabel).getByText("Disconnected")).toBeTruthy();
  expect(screen.queryByText(join.requester)).toBeNull();
  expect(screen.getByText(secondJoin.requester)).toBeTruthy();

  await act(async () => { fireEvent.click(network(secondLabel).getByRole("button", { name: childButton })); });
  expect(screen.getByLabelText<HTMLInputElement>("Message").value).toBe(draft);
  expect(region("Thread").getByText(event.content.body)).toBeTruthy();
  expect(screen.queryByText(message.content.body)).toBeNull();
});
