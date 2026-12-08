import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { invoke, type InvokeArgs } from "@tauri-apps/api/core";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import App from "./App";
import type { InboxItem, PodList, ThreadMessage } from "./ipc";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const ipc = vi.mocked(invoke);
const endpoint = "https://relay.test/mcp";
const child = "root/child";
const childButton = "#child in root";
const other = "other";
const purpose = "<iframe src='https://remote.test'>";
const listing: PodList = {
  actor: "worker-1",
  pods: [
    { id: other, role: "worker", purpose: null },
    { id: child, role: "worker", purpose },
  ],
};
const session = { kind: "connected", endpoint, listing, sessionId: "test-session" };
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
      workers: [{ agent: "worker-1", state: "active" }, { agent: "former-worker", state: "revoked" }],
    }),
    read_thread: (args?: InvokeArgs) => args && "after" in args && args.after ? [] : [message],
    read_inbox: () => [],
    ...overrides,
  };
  ipc.mockImplementation(async (command, args) => {
    const handle = commands[command];
    if (!handle) throw new Error(`Unexpected IPC command ${command}`);
    return handle(args);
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
    await click("Roster");
    expect(region("Roster").getByText("owner-1")).toBeTruthy();
    expect(region("Roster").getByText("worker-1 · active")).toBeTruthy();
    expect(region("Roster").getByText("former-worker · revoked")).toBeTruthy();
    await click(childButton);
    expect(region("Thread").getByText(message.content.body)).toBeTruthy();
    expect(region("Thread").getByText(purpose)).toBeTruthy();

    await advance(5_000);
    expect(calls("read_thread")).toEqual([
      ["read_thread", { pod: child, after: undefined }],
      ["read_thread", { pod: child, after: message.seq }],
    ]);
    expect(region("Thread").getAllByRole("listitem").map((item) => item.textContent)).toEqual([
      expect.stringContaining(`#${message.seq} · send`),
      expect.stringContaining(`#${event.seq} · handoff · build-lane`),
    ]);
    expect(container.querySelector("iframe, img")).toBeNull();
    await advance(5_000);
    expect(calls("read_thread").at(-1)).toEqual(["read_thread", { pod: child, after: event.seq }]);
    expect(region("Thread").getAllByRole("listitem")).toHaveLength(2);
  });
});

// Ticket 16 AC 2, UI
describe("Inbox lease changes", () => {
  test("replaces the existing entry with the latest holder, expiry, state and result", async () => {
    let entry: InboxItem = { message: event, lease: null, lastResult: null };
    stub({ read_inbox: () => [entry] });
    const container = await showApp();
    await click(childButton);
    await click("Tasks");
    expect(region("Inbox").getByText("unclaimed")).toBeTruthy();
    const expiresAt = "2026-12-07T00:15:00Z";
    entry = {
      ...entry,
      lease: { state: "active", holder: "worker-1", expiresAt },
      lastResult: { holder: "worker-1", body: "<script>result</script>" },
    };
    await advance(5_000);
    expect(region("Inbox").getByText("active")).toBeTruthy();
    expect(region("Inbox").getByText(expiresAt)).toBeTruthy();
    expect(region("Inbox").getByText("worker-1")).toBeTruthy();
    expect(region("Inbox").getByText("<script>result</script>")).toBeTruthy();
    expect(container.querySelector("script")).toBeNull();
    entry = { ...entry, lease: { state: "expired", holder: "worker-1", expiresAt } };
    await advance(5_000);
    expect(region("Inbox").getByText("expired")).toBeTruthy();
    entry = { ...entry, lease: { state: "released", holder: null, expiresAt } };
    await advance(5_000);
    expect(region("Inbox").getByText("released")).toBeTruthy();
    expect(region("Inbox").getByText("None")).toBeTruthy();
    expect(region("Inbox").getByText("Last result from worker-1")).toBeTruthy();
    expect(region("Inbox").getAllByRole("listitem")).toHaveLength(1);
    expect(calls("read_inbox")).toEqual(Array(4).fill(["read_inbox", { pod: child }]));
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
    await advance(30_000);
    expect(calls("list_pods")).toHaveLength(1);
    visibility.mockReturnValue("hidden");
    fireEvent(window, new Event("focus"));
    await advance(30_000);
    expect(calls("list_pods")).toHaveLength(1);
    visibility.mockReturnValue("visible");
    await act(async () => { fireEvent(document, new Event("visibilitychange")); });
    expect(calls("read_inbox")).toHaveLength(2);
    fireEvent(window, new Event("blur"));
    await act(async () => { fireEvent(window, new Event("focus")); });
    expect(calls("read_inbox")).toHaveLength(3);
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

  test("waits for the old poll, drops its response, and refreshes the latest selection", async () => {
    const delayed = deferredThread();
    stub({ read_thread: (args) => args && "pod" in args && args.pod === child ? delayed.promise : [event] });
    await showApp();
    await click(childButton);
    await click(other);
    await click("Refresh");
    await advance(30_000);
    expect(calls("list_pods")).toHaveLength(1);
    await act(async () => { delayed.resolve([message]); });
    expect(region("Thread").getByText(event.content.body)).toBeTruthy();
    expect(screen.queryByText(message.content.body)).toBeNull();
    expect(calls("list_pods")).toHaveLength(2);
    expect(calls("read_inbox")).toEqual([["read_inbox", { pod: other }]]);
  });

  test.each(["list", "selected read"])("clears a revoked selection reported by the %s", async (source) => {
    let revoked = false;
    stub({
      list_pods: () => revoked && source === "list" ? { ...listing, pods: listing.pods.slice(0, 1) } : listing,
      read_inbox: () => {
        if (revoked && source === "selected read") throw "accessDenied";
        return [];
      },
    });
    await showApp();
    await click(childButton);
    expect(region("Thread").getByText(message.content.body)).toBeTruthy();
    revoked = true;
    await advance(5_000);
    expect(screen.getByRole("alert").textContent).toBe("You no longer have access to this pod.");
    for (const name of ["Thread", "Roster", "Inbox"]) {
      expect(screen.queryByRole("region", { name })).toBeNull();
    }
    expect(screen.queryByRole("button", { name: childButton })).toBeNull();
    expect(screen.getByRole("button", { name: other })).toBeTruthy();
  });

  test("clears all views and stops refreshing when Relay rejects authentication", async () => {
    let unauthorized = false;
    stub({ read_inbox: () => {
      if (unauthorized) throw "authentication";
      return [];
    } });
    await showApp();
    await click(childButton);
    expect(region("Thread").getByText(message.content.body)).toBeTruthy();
    unauthorized = true;
    await advance(5_000);
    expect(screen.getByRole("alert").textContent).toBe("Relay rejected the token.");
    for (const name of ["Pods", "Thread", "Roster", "Inbox"]) {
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
    const replacement = { ...session, listing: { ...listing, actor: "worker-2" } };
    await showApp();
    await click(childButton);
    expect(region("Thread").getByText(message.content.body)).toBeTruthy();
    await advance(5_000);
    expect(calls("read_thread")).toHaveLength(2);
    await click("Settings");
    await click("Disconnect");
    for (const name of ["Pods", "Thread", "Roster", "Inbox"]) {
      expect(screen.queryByRole("region", { name })).toBeNull();
    }
    await click("Reconnect");
    await click(childButton);
    expect(calls("read_thread")).toHaveLength(2);
    await act(async () => { delayed.resolve([message]); });
    expect(region("Pods").getByText("worker-2")).toBeTruthy();
    expect(region("Thread").getByText(event.content.body)).toBeTruthy();
    expect(screen.queryByText(message.content.body)).toBeNull();
    expect(calls("read_thread").at(-1)).toEqual(["read_thread", { pod: child, after: undefined }]);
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
    await click("Roster");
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
    const draft = screen.getByLabelText<HTMLTextAreaElement>("Message");
    expect(draft.value).toBe("Private draft");
    expect(draft.matches(":disabled")).toBe(true);
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Retry write" }).disabled).toBe(true);
    offline = false;
    await click("Refresh");
    await click("Retry write");
    expect(calls("send")).toHaveLength(2);
    expect(calls("send")[1]).toEqual(calls("send")[0]);
    expect(screen.getByLabelText<HTMLTextAreaElement>("Message").value).toBe("");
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
    await click(other);
    await click(childButton);
    expect(screen.queryByRole("button", { name: "Retry write" })).toBeNull();
    expect(screen.getByLabelText<HTMLTextAreaElement>("Message").value).toBe("");

    await sendDraft();
    await click("Settings");
    await click("Reconnect");
    await click(childButton);
    expect(region("Pods").getByText("worker-2")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Retry write" })).toBeNull();
    expect(screen.getByLabelText<HTMLTextAreaElement>("Message").value).toBe("");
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
    expect(screen.getByRole("heading", { name: "relay.test" })).toBeTruthy();
    expect(screen.getByText("relay.test:443")).toBeTruthy();

    const group = within(screen.getByRole("list", { name: "root" }));
    expect(group.getByRole("button", { name: childButton }).textContent).toContain("#child");
    await click("root");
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

  test("opens activity, tasks, roster, and settings without discarding the selected draft", async () => {
    stub({
      read_thread: () => [message, event],
      read_inbox: () => [{ message, lease: null, lastResult: null }],
    });
    await showApp();
    await click(childButton);
    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "draft" } });
    await click("Activity");
    expect(region("Activity").getByText(event.content.body)).toBeTruthy();
    expect(region("Activity").queryByText(message.content.body)).toBeNull();
    await click("Tasks");
    expect(region("Inbox").getByText("unclaimed")).toBeTruthy();
    await click("Roster");
    expect(region("Roster").getByText("owner-1")).toBeTruthy();
    await click("Settings");
    expect(screen.getByLabelText("Appearance")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Forget connection" })).toBeTruthy();
    await click(childButton);
    expect(screen.getByLabelText<HTMLTextAreaElement>("Message").value).toBe("draft");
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
    await click(other);
    expect(health()).toContain("offline");
    unreachable = false;
    await click("Refresh");
    expect(health()).toContain("live");
  });

  test("uses Enter to submit and leaves Shift+Enter and IME composition to the textarea", async () => {
    stub({ send: () => undefined });
    await showApp();
    await click(childButton);
    fireEvent.click(screen.getByRole("checkbox", { name: "owner-1" }));
    const draft = screen.getByLabelText("Message");
    fireEvent.change(draft, { target: { value: "Ready" } });
    expect(fireEvent.keyDown(draft, { key: "Enter", shiftKey: true })).toBe(true);
    expect(fireEvent.keyDown(draft, { key: "Enter", isComposing: true })).toBe(true);
    expect(calls("send")).toHaveLength(0);
    await act(async () => { fireEvent.keyDown(draft, { key: "Enter" }); });
    expect(calls("send")).toHaveLength(1);
  });
});
