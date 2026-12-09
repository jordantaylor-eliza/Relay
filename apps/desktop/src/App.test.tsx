import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, describe, expect, onTestFinished, test, vi } from "vitest";
import App from "./App";
import type { ConnectedNetwork, PodList } from "./ipc";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const ipc = vi.mocked(invoke);
const endpoint = "https://relay.test/mcp";
const session = {
  sessionId: "test-session",
  name: "Relay test",
  kind: "connected",
  endpoint,
  listing: {
    actor: "worker-1",
    pods: [{ id: "root/child", role: "worker", purpose: "<img src='https://remote.test'>" }],
  },
} satisfies ConnectedNetwork;

afterEach(() => {
  cleanup();
  ipc.mockReset();
});

// Ticket 15 AC 3, UI
describe("Connection and pod list", () => {
  test("clears the masked token at submission and renders a child-only listing as text", async () => {
    ipc.mockResolvedValueOnce({ networks: [] });
    ipc.mockResolvedValueOnce(session);
    const { container } = render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Join an existing workspace" }));
    fireEvent.change(screen.getByLabelText("Relay HTTPS endpoint"), { target: { value: endpoint } });
    const password = screen.getByLabelText<HTMLInputElement>("Bearer token");
    expect(password.type).toBe("password");
    fireEvent.change(password, { target: { value: "setup-token" } });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));
    expect(password.value).toBe("");
    expect(ipc).toHaveBeenCalledWith("connect", { endpoint, token: "setup-token", name: "" });
    expect(await screen.findByText("worker-1")).toBeTruthy();
    expect(screen.getByRole("button", { name: "#root/child" }).title)
      .toBe(`#root/child · worker · ${session.listing.pods[0].purpose}`);
    expect(container.querySelector("img")).toBeNull();
  });

  test.each([
    ["authentication", "Relay rejected the token."],
    ["unreachable", "Could not reach Relay."],
    ["missingTool", "Upgrade the Relay server to use desktop pod views."],
  ])("reports %s on reconnect and clears the pod list", async (error, message) => {
    ipc.mockResolvedValueOnce({ networks: [{ kind: "disconnected", endpoint, name: session.name }] });
    ipc.mockRejectedValueOnce(error);
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Reconnect" }));
    expect(ipc).toHaveBeenCalledWith("connect", { endpoint, token: null, name: null });
    expect((await screen.findByRole("alert")).textContent).toBe(message);
    expect(screen.queryByRole("button", { name: "#root/child" })).toBeNull();
  });

  test("clears a typed token when the destination changes", async () => {
    ipc.mockResolvedValueOnce({ networks: [{ kind: "disconnected", endpoint, name: session.name }] });
    ipc.mockRejectedValueOnce("tokenRequired");
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Add network" }));
    const password = screen.getByLabelText<HTMLInputElement>("Bearer token");
    fireEvent.change(screen.getByLabelText("Relay HTTPS endpoint"), { target: { value: endpoint } });
    fireEvent.change(password, { target: { value: "typed-token" } });
    const replacement = "https://other.test/mcp";
    fireEvent.change(screen.getByLabelText("Relay HTTPS endpoint"), { target: { value: replacement } });
    expect(password.value).toBe("");
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));
    expect(ipc).toHaveBeenCalledWith("connect", { endpoint: replacement, token: null, name: "" });
    expect((await screen.findByRole("alert")).textContent).toBe("Enter a token for this endpoint.");
  });

  test("displays the actor with no memberships and can forget the saved endpoint", async () => {
    ipc.mockResolvedValueOnce({ networks: [{ ...session, listing: { actor: "worker-1", pods: [] } }] });
    ipc.mockResolvedValueOnce(undefined);
    render(<App />);
    expect(await screen.findByText("This agent has no accessible pods.")).toBeTruthy();
    expect(screen.getByText("worker-1")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    fireEvent.click(screen.getByRole("button", { name: "Forget connection" }));
    expect(await screen.findByRole("button", { name: "Join an existing workspace" })).toBeTruthy();
    expect(ipc).toHaveBeenCalledWith("forget_connection", { endpoint });
    expect(screen.queryByText("worker-1")).toBeNull();
  });
});

// Ticket 34 AC 3, UI
test("Setup and empty membership show the next action", async () => {
  ipc.mockResolvedValueOnce({ networks: [] });
  ipc.mockResolvedValueOnce({ ...session, listing: { actor: "worker-1", pods: [] } });
  ipc.mockImplementation(async (command) => {
    if (command === "list_pods") return { actor: "worker-1", pods: [] };
    return [];
  });
  render(<App />);

  fireEvent.click(await screen.findByRole("button", { name: "Join an existing workspace" }));
  expect(screen.getByText(/enter the HTTPS endpoint and bearer token from your Relay host operator/i)).toBeTruthy();
  fireEvent.change(screen.getByLabelText("Relay HTTPS endpoint"), { target: { value: endpoint } });
  fireEvent.click(screen.getByRole("button", { name: "Connect" }));
  expect(await screen.findByText("This agent has no accessible pods.")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: session.name }));
  expect(screen.getByText("relay pod create POD_ID").parentElement?.textContent)
    .toMatch(/Create the first parent pod on your host.*ask the owner for the exact pod ID/);
  expect(screen.queryByRole("list", { name: "root" })).toBeNull();

  ipc.mockRejectedValue("unreachable");
  fireEvent.focus(window);
  expect((await screen.findByRole("alert")).textContent).toContain("Could not reach Relay.");
  expect(screen.queryByText("This agent has no accessible pods.")).toBeNull();
  expect(screen.queryByText("relay pod create POD_ID")).toBeNull();
});

// Ticket 19 AC 1, UI
describe("Desktop appearance", () => {
  test("follows system changes, applies overrides, and restores the saved mode on reload", async () => {
    const system = Object.assign(new EventTarget(), { matches: true });
    vi.stubGlobal("matchMedia", () => system);
    ipc.mockResolvedValue({ networks: [] });

    try {
      const app = render(<App />);
      await screen.findByText("Disconnected");
      const appearance = screen.getByLabelText("Appearance");
      expect(document.documentElement.dataset.theme).toBe("dark");

      system.matches = false;
      act(() => { system.dispatchEvent(new Event("change")); });
      expect(document.documentElement.dataset.theme).toBe("light");

      fireEvent.change(appearance, { target: { value: "dark" } });
      expect(document.documentElement.dataset.theme).toBe("dark");
      app.unmount();
      render(<App />);
      await screen.findByText("Disconnected");
      expect(screen.getByLabelText<HTMLSelectElement>("Appearance").value).toBe("dark");

      fireEvent.change(screen.getByLabelText("Appearance"), { target: { value: "light" } });
      system.matches = true;
      act(() => { system.dispatchEvent(new Event("change")); });
      expect(document.documentElement.dataset.theme).toBe("light");
      fireEvent.change(screen.getByLabelText("Appearance"), { target: { value: "system" } });
      expect(document.documentElement.dataset.theme).toBe("dark");
    } finally {
      cleanup();
      localStorage.clear();
      vi.unstubAllGlobals();
    }
  });
});

test("opens the update download page while disconnected and reports failures", async () => {
  ipc.mockResolvedValueOnce({ networks: [] });
  ipc.mockRejectedValueOnce("failed");
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Download update" }));
  expect(ipc).toHaveBeenCalledWith("open_update_page");
  expect((await screen.findByRole("alert")).textContent).toContain("Could not open");
});


test("opens the download page from connected Settings", async () => {
  ipc.mockResolvedValueOnce({ networks: [session] });
  ipc.mockResolvedValueOnce(undefined);
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Settings" }));
  fireEvent.click(screen.getByRole("button", { name: "Download update" }));
  await waitFor(() => expect(ipc).toHaveBeenCalledWith("open_update_page"));
  expect(screen.getByText("worker-1")).toBeTruthy();
});

test("First-run choices preserve saved connections", async () => {
  ipc.mockResolvedValueOnce({ networks: [{ kind: "disconnected", endpoint, name: session.name }] });
  ipc.mockResolvedValueOnce(session);
  const saved = render(<App />);
  expect(screen.queryByRole("button", { name: "Create a new workspace" })).toBeNull();
  fireEvent.click(await screen.findByRole("button", { name: "Reconnect" }));
  expect(ipc).toHaveBeenCalledWith("connect", { endpoint, token: null, name: null });
  expect(await screen.findByRole("button", { name: "#root/child" })).toBeTruthy();
  saved.unmount();

  ipc.mockReset().mockResolvedValueOnce({ networks: [] });
  ipc.mockResolvedValueOnce({ ...session, listing: {
    actor: "relay-desktop-owner",
    pods: [{ id: "project", role: "owner", purpose: "Ship safely" }],
  } });
  render(<App />);
  expect(await screen.findByRole("button", { name: "Join an existing workspace" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Create a new workspace" }));
  fireEvent.change(screen.getByLabelText("Parent pod name"), { target: { value: "project" } });
  fireEvent.change(screen.getByLabelText("Purpose"), { target: { value: "Ship safely" } });
  fireEvent.click(screen.getByRole("button", { name: "Create workspace" }));
  expect(ipc).toHaveBeenCalledWith("create_workspace", { name: "project", purpose: "Ship safely" });
  expect(await screen.findByRole("button", { name: "#project" })).toBeTruthy();
});

// Ticket 35 AC 8, UI
test("Unsigned build can create with its owner credential in the login Keychain", async () => {
  ipc.mockResolvedValueOnce({ networks: [], ownerStore: "login" });
  ipc.mockResolvedValueOnce(session);
  render(<App />);
  const create = await screen.findByRole<HTMLButtonElement>("button", { name: "Create a new workspace" });
  expect(create.disabled).toBe(false);
  fireEvent.click(create);
  expect(screen.getByText("This unsigned build keeps the owner credential in the login Keychain on this Mac.")).toBeTruthy();
  fireEvent.change(screen.getByLabelText("Parent pod name"), { target: { value: "project" } });
  fireEvent.change(screen.getByLabelText("Purpose"), { target: { value: "First channel" } });
  fireEvent.click(screen.getByRole("button", { name: "Create workspace" }));
  expect(ipc).toHaveBeenCalledWith("create_workspace", { name: "project", purpose: "First channel" });
  expect(await screen.findByRole("button", { name: "#root/child" })).toBeTruthy();
});

// Ticket 35 AC 1 and 5, UI
test.each(["first run", "abandoned setup", "failed owner save"])("Create stays disabled and Join works after %s when the owner Keychain is unavailable", async (scenario) => {
  const fresh = { networks: [], createError: "ownerKeychain" };
  if (scenario === "abandoned setup") {
    ipc.mockResolvedValueOnce({ networks: [{ kind: "disconnected", name: "Local workspace", endpoint: "https://127.0.0.1:50443/mcp", workspaceReady: false }] });
    ipc.mockResolvedValueOnce(undefined).mockResolvedValueOnce(fresh);
  } else if (scenario === "failed owner save") {
    ipc.mockResolvedValueOnce({ networks: [] });
    ipc.mockRejectedValueOnce("ownerKeychain").mockResolvedValueOnce(fresh);
  } else {
    ipc.mockResolvedValueOnce(fresh);
    ipc.mockRejectedValueOnce("authentication");
  }
  ipc.mockResolvedValueOnce(session);
  render(<App />);
  if (scenario === "abandoned setup") {
    fireEvent.click(await screen.findByRole("button", { name: "Abandon setup" }));
    fireEvent.click(screen.getByRole("button", { name: "Delete workspace" }));
    expect(ipc).toHaveBeenCalledWith("remove_workspace");
  } else if (scenario === "failed owner save") {
    fireEvent.click(await screen.findByRole("button", { name: "Create a new workspace" }));
    fireEvent.change(screen.getByLabelText("Parent pod name"), { target: { value: "project" } });
    fireEvent.change(screen.getByLabelText("Purpose"), { target: { value: "First channel" } });
    fireEvent.click(screen.getByRole("button", { name: "Create workspace" }));
  }
  const create = await screen.findByRole<HTMLButtonElement>("button", { name: "Create a new workspace" });
  expect(create.disabled).toBe(true);
  expect(screen.getByText(/Could not access the owner credential in macOS Keychain/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Join an existing workspace" }));
  fireEvent.change(screen.getByLabelText("Relay HTTPS endpoint"), { target: { value: endpoint } });
  fireEvent.click(screen.getByRole("button", { name: "Connect" }));
  if (scenario === "first run") {
    expect(await screen.findByText("Relay rejected the token.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Create a new workspace" }).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Join an existing workspace" }));
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));
  }
  expect(await screen.findByRole("button", { name: "#root/child" })).toBeTruthy();
});

// Ticket 35 AC 6, UI
test("Agent setup omits the root path and owner pin", async () => {
  const setup = { endpoint: "https://127.0.0.1:51230/mcp", spkiSha512: "a9".repeat(64), pod: "project" };
  const managed = {
    ...session, endpoint: setup.endpoint, sessionId: "workspace",
    listing: { actor: "relay-desktop-owner", pods: [{ id: "project", role: "owner", purpose: null }] },
    setup: { ...setup, root: "/hidden/root", ownerPin: "private-owner-pin", ownerBearer: "private-owner-bearer" },
  };
  ipc.mockImplementation(async (command) => {
    switch (command) {
      case "connection_status": return { networks: [managed] };
      case "provision_workspace_agent": return managed;
      case "list_pods": return managed.listing;
      case "read_pod": return { id: "project", owner: "relay-desktop-owner", workers: [], delegated_owners: [] };
      case "read_thread":
      case "list_join_requests": return [];
      case "owner_pending_counts": return {};
      default: throw new Error(`Unexpected command ${command}`);
    }
  });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Settings" }));
  const instructions = within(screen.getByRole("region", { name: "Connect a local agent" }));
  expect(instructions.getByText(setup.endpoint)).toBeTruthy();
  expect(instructions.getByText(setup.spkiSha512)).toBeTruthy();
  expect(instructions.getByText(/--spki-sha512/).textContent).toContain("relay mcp --connect");
  expect(instructions.queryByText(/\/hidden\/root|private-owner-pin|private-owner-bearer/)).toBeNull();

  const bearer = instructions.getByLabelText<HTMLInputElement>("Separate agent bearer");
  expect(bearer.type).toBe("password");
  fireEvent.change(instructions.getByLabelText("Agent ID"), { target: { value: "visitor" } });
  fireEvent.change(bearer, { target: { value: "test-agent-bearer" } });
  fireEvent.click(instructions.getByRole("button", { name: "Register agent bearer" }));
  expect(bearer.value).toBe("");
  expect(ipc).toHaveBeenCalledWith("provision_workspace_agent", {
    sessionId: "workspace", agent: "visitor", token: "test-agent-bearer",
  });
  expect(await screen.findByText("Agent bearer registered.")).toBeTruthy();
});

// Ticket 35 AC 7, UI
test("Join setup opens accessible channels or requests the supplied ID", async () => {
  const visible = { ...session, sessionId: "join" };
  const hidden = { ...visible, listing: { actor: "worker-1", pods: [] } };
  let listing: PodList = hidden.listing;
  let requests: unknown[] = [];
  const connect = vi.fn().mockRejectedValueOnce("authentication")
    .mockResolvedValueOnce(hidden).mockResolvedValueOnce(visible);
  const submit = vi.fn((_args: unknown) => {
    requests = [{
      pod: "root/child", id: "server-request", requester: "worker-1",
      created_at: "2026-12-07T00:00:00Z", state: { status: "pending" },
    }];
  });
  const focus = vi.spyOn(document, "hasFocus").mockReturnValue(true);
  ipc.mockImplementation(async (command, args) => {
    switch (command) {
      case "connection_status": return { networks: [] };
      case "connect": return connect(args);
      case "list_pods": return listing;
      case "list_join_requests": return requests;
      case "write_join_request": return submit(args);
      case "read_pod": return { id: "root/child", owner: "owner", workers: [], delegated_owners: [] };
      case "read_thread": return [];
      default: throw new Error(`Unexpected command ${command}`);
    }
  });
  try {
    const firstRun = render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Join an existing workspace" }));
    fireEvent.change(screen.getByLabelText("Relay HTTPS endpoint"), { target: { value: endpoint } });
    const masked = screen.getByLabelText("Bearer token");
    fireEvent.change(masked, { target: { value: "wrong" } });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));
    expect(await screen.findByText("Relay rejected the token.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "#root/child" })).toBeNull();
    fireEvent.change(masked, { target: { value: "issued-bearer" } });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));
    expect(await screen.findByRole("heading", { name: "Requests" })).toBeTruthy();
    const request = await screen.findByText("No requests yet.");
    expect(request).toBeTruthy();
    fireEvent.change(screen.getByLabelText("Full channel ID"), { target: { value: "root/child" } });
    fireEvent.click(screen.getByRole("button", { name: "Request access" }));
    expect(submit).toHaveBeenCalledWith({ request: { sessionId: "join", input: {
      pod: "root/child", id: expect.any(String), action: { kind: "request" },
    } } });
    expect(await screen.findByText("Pending")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "#root/child" })).toBeNull();

    listing = visible.listing;
    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
    expect(await screen.findByRole("button", { name: "#root/child" })).toBeTruthy();

    firstRun.unmount();
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Join an existing workspace" }));
    fireEvent.change(screen.getByLabelText("Relay HTTPS endpoint"), { target: { value: endpoint } });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));
    fireEvent.click(await screen.findByRole("button", { name: "#root/child" }));
    expect(await screen.findByRole("heading", { name: "#root/child" })).toBeTruthy();
  } finally {
    focus.mockRestore();
  }
});

test("Invite redemption enters the pending join flow", async () => {
  const focus = vi.spyOn(document, "hasFocus").mockReturnValue(true);
  onTestFinished(() => { focus.mockRestore(); });
  const secret = `relay-invite-${"a".repeat(64)}`;
  const pin = "b".repeat(128);
  const pending = {
    pod: "root/child", id: "request-id", requester: "worker-1",
    created_at: "2026-12-07T00:00:00Z", state: { status: "pending" },
  };
  const redeem = vi.fn().mockRejectedValueOnce("unreachable").mockResolvedValueOnce(pending);
  const listing = { actor: "worker-1", pods: [] };
  ipc.mockImplementation(async (command, args) => {
    switch (command) {
      case "connection_status": return { networks: [] };
      case "redeem_invite": return redeem(args);
      case "connect": return { kind: "connected", endpoint, name: session.name, listing, sessionId: "join" };
      case "list_pods": return listing;
      case "list_join_requests": return [pending];
      default: throw new Error(`Unexpected command ${command}`);
    }
  });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Join an existing workspace" }));
  fireEvent.click(screen.getByRole("button", { name: "Use an invite" }));
  fireEvent.change(screen.getByLabelText("Relay HTTPS endpoint"), { target: { value: endpoint } });
  fireEvent.change(screen.getByLabelText("SHA-512 SPKI pin (if issued)"), { target: { value: pin } });
  fireEvent.change(screen.getByLabelText("Full pod ID"), { target: { value: pending.pod } });
  const masked = screen.getByLabelText<HTMLInputElement>("Invite secret");
  expect(masked.type).toBe("password");
  fireEvent.change(masked, { target: { value: secret } });
  fireEvent.click(screen.getByRole("button", { name: "Redeem invite" }));
  expect(masked.value).toBe("");
  expect((await screen.findByRole("alert")).textContent).toContain("Could not reach Relay.");
  fireEvent.change(masked, { target: { value: secret } });
  fireEvent.click(screen.getByRole("button", { name: "Redeem invite" }));
  expect(redeem).toHaveBeenCalledTimes(2);
  expect(redeem).toHaveBeenCalledWith({ input: {
    endpoint, pod: pending.pod, id: expect.any(String), spkiSha512: pin, secret,
  } });
  expect(redeem.mock.calls[0]).toEqual(redeem.mock.calls[1]);
  expect(await screen.findByText(/Request for root\/child is pending/)).toBeTruthy();
  expect(screen.queryByText(secret)).toBeNull();
  expect(ipc.mock.calls.some(([command]) => command === "connect")).toBe(false);
  fireEvent.change(screen.getByLabelText("Bearer token"), { target: { value: "operator-bearer" } });
  fireEvent.click(screen.getByRole("button", { name: "Connect" }));
  expect(await screen.findByRole("heading", { name: "Requests" })).toBeTruthy();
  expect(await screen.findByText("Pending")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "#root/child" })).toBeNull();
});
