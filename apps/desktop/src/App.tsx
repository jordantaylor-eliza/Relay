import { useCallback, useEffect, useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { errorMessage, type AgentInstructions, type JoinRequest, type PodList } from "./ipc";
import AgentSetup from "./AgentSetup";
import PodWorkspace from "./PodWorkspace";
import { messageId } from "./usePodWrites";

type ConnectionStatus =
  | { kind: "disconnected"; endpoint: string | null; workspaceReady?: boolean; createError?: string }
  | { kind: "connected"; endpoint: string; listing: PodList; sessionId: string; setup?: AgentInstructions };

const emptyStatus: ConnectionStatus = { kind: "disconnected", endpoint: null };
const appearanceKey = "relay.appearance";
type Appearance = "system" | "dark" | "light";

function readAppearance(): Appearance {
  try {
    const stored = localStorage.getItem(appearanceKey);
    if (stored === "light" || stored === "dark") return stored;
  } catch {
    // The app can follow system appearance with WebView storage disabled.
  }
  return "system";
}

export default function App() {
  const [appearance, setAppearance] = useState(readAppearance);
  const [status, setStatus] = useState<ConnectionStatus>(emptyStatus);
  const [path, setPath] = useState<"choices" | "create" | "join">("choices");
  const [confirmRemoval, setConfirmRemoval] = useState(false);
  const [setupUnavailable, setSetupUnavailable] = useState(false);
  const [agentStatus, setAgentStatus] = useState(false);
  const [endpoint, setEndpoint] = useState("");
  const [pending, setPending] = useState<string | null>("Loading connection…");
  const [useInvite, setUseInvite] = useState(false);
  const [inviteResult, setInviteResult] = useState<JoinRequest | null>(null);
  const inviteId = useRef<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [updateError, setUpdateError] = useState(false);
  const pin = useRef<HTMLInputElement>(null);
  const password = useRef<HTMLInputElement>(null);
  const inFlight = useRef<Promise<void> | null>(null);

  useLayoutEffect(() => {
    const preference = window.matchMedia?.("(prefers-color-scheme: dark)");
    function applyAppearance() {
      document.documentElement.dataset.theme = appearance === "system"
        ? preference?.matches === false ? "light" : "dark"
        : appearance;
    }
    applyAppearance();
    if (appearance === "system") preference?.addEventListener("change", applyAppearance);
    return () => preference?.removeEventListener("change", applyAppearance);
  }, [appearance]);

  function changeAppearance(value: string) {
    if (value !== "system" && value !== "dark" && value !== "light") return;
    setAppearance(value);
    try {
      localStorage.setItem(appearanceKey, value);
    } catch {
      // Keep the selected appearance for this session if storage is unavailable.
    }
  }

  const onConnectionLost = useCallback((failure: "authentication" | "disconnected") => {
    setStatus((current) => current.kind === "connected"
      ? { kind: "disconnected", endpoint: current.endpoint, workspaceReady: current.setup ? true : undefined }
      : current);
    setError(errorMessage(failure));
  }, []);

  useEffect(() => {
    let active = true;
    void invoke<ConnectionStatus>("connection_status")
      .then((current) => {
        if (!active) return;
        setStatus(current);
        setEndpoint(current.endpoint ?? "");
      })
      .catch((failure: unknown) => {
        if (active) {
          setError(errorMessage(failure));
          setSetupUnavailable(true);
        }
      })
      .finally(() => {
        if (active) setPending(null);
      });
    return () => { active = false; };
  }, []);

  async function run(label: string, update: () => Promise<ConnectionStatus>, managed = false) {
    if (pending) return;
    if (password.current) password.current.value = "";
    setPending(label);
    setError(null);
    if (!managed && status.kind === "connected") setStatus({ kind: "disconnected", endpoint: status.endpoint });
    try {
      const current = await update();
      setStatus(current);
      setEndpoint(current.endpoint ?? "");
    } catch (failure: unknown) {
      setError(errorMessage(failure));
      if (managed) {
        try {
          const current = await invoke<ConnectionStatus>("connection_status");
          setStatus(current);
          setEndpoint(current.endpoint ?? "");
        } catch {
          setStatus(emptyStatus);
          setSetupUnavailable(true);
        }
      }
    } finally {
      setPending(null);
    }
  }

  function connect(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const token = password.current?.value || null;
    const spkiSha512 = pin.current?.value.trim();
    void run("Connecting…", () => invoke("connect", { endpoint, token, ...(spkiSha512 && { spkiSha512 }) }));
  }

  async function redeem(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (pending) return;
    const pod = new FormData(event.currentTarget).get("pod");
    const secret = password.current?.value;
    if (typeof pod !== "string" || !secret) return;
    if (password.current) password.current.value = "";
    const id = inviteId.current ??= messageId();
    const spkiSha512 = pin.current?.value.trim() || null;
    setPending("Redeeming invite…");
    setError(null);
    try {
      setInviteResult(await invoke<JoinRequest>("redeem_invite", {
        input: { endpoint, spkiSha512, pod: pod.trim(), id, secret },
      }));
      inviteId.current = null;
      setUseInvite(false);
    } catch (failure: unknown) {
      setError(errorMessage(failure));
    } finally {
      setPending(null);
    }
  }

  function editEndpoint(value: string) {
    inviteId.current = null;
    setInviteResult(null);
    if (password.current) password.current.value = "";
    if (pin.current) pin.current.value = "";
    setEndpoint(value);
  }

  function disconnect() {
    void run("Disconnecting…", async () => {
      await invoke("disconnect");
      return { kind: "disconnected", endpoint: status.endpoint, workspaceReady: managed ? true : undefined };
    });
  }

  function forget() {
    setPath("choices");
    setUseInvite(false);
    setInviteResult(null);
    inviteId.current = null;
    void run("Forgetting connection…", async () => {
      await invoke("forget_connection");
      return invoke<ConnectionStatus>("connection_status");
    });
  }

  const connected = status.kind === "connected";
  const savedEndpoint = endpoint === status.endpoint;
  const managed = status.kind === "connected" ? status.setup !== undefined : status.workspaceReady !== undefined;
  const fresh = status.kind === "disconnected" && !status.endpoint && !setupUnavailable;
  const createIssue = status.kind === "disconnected" && status.createError ? errorMessage(status.createError) : null;
  const showConnection = connected || managed || status.endpoint || (fresh && path === "join");

  const settings = (
    <div className="settings">
      {fresh && (path === "choices" || (path === "create" && createIssue)) && !pending && (
        <section className="panel" aria-labelledby="setup-heading">
          <h2 id="setup-heading">Set up Relay</h2>
          <div className="setup-choices">
            <div>
              <button type="button" disabled={createIssue !== null} aria-describedby="create-description"
                onClick={() => setPath("create")}>Create a new workspace</button>
              <p id="create-description">{createIssue ?? "Host a private workspace on this Mac and open your first channel."}</p>
            </div>
            <div>
              <button type="button" onClick={() => setPath("join")}>Join an existing workspace</button>
              <p>Sign in to a Relay server to open channels or request access.</p>
            </div>
          </div>
        </section>
      )}
      {fresh && path === "create" && !createIssue && (
        <section className="panel" aria-labelledby="create-heading">
          <h2 id="create-heading">Create a new workspace</h2>
          <form onSubmit={(event) => {
            event.preventDefault();
            const fields = new FormData(event.currentTarget);
            void run("Creating workspace…", () => invoke("create_workspace", {
              name: fields.get("name"), purpose: fields.get("purpose"),
            }), true);
          }}>
            <fieldset disabled={pending !== null}>
              <label htmlFor="pod-name">Parent pod name</label>
              <input id="pod-name" name="name" placeholder="project" required maxLength={128} spellCheck={false} />
              <label htmlFor="pod-purpose">Purpose</label>
              <input id="pod-purpose" name="purpose" required maxLength={256} />
              <div className="actions">
                <button className="primary" type="submit">Create workspace</button>
                <button type="button" onClick={() => setPath("choices")}>Back</button>
              </div>
            </fieldset>
          </form>
        </section>
      )}
      {showConnection && <section className="panel" aria-labelledby="connection-heading">
        <h2 id="connection-heading">{fresh ? "Join an existing workspace" : "Connection"}</h2>
        {managed ? <>
          <p className="network">{status.endpoint}</p>
          <div className="actions">
            {connected
              ? <button type="button" disabled={pending !== null} onClick={disconnect}>Disconnect</button>
              : <button className="primary" type="button" disabled={pending !== null} onClick={() =>
                  void run("Starting workspace…", () => invoke("connect", { endpoint: status.endpoint, token: null }), true)}>
                  {status.workspaceReady ? "Reconnect" : "Resume setup"}
                </button>}
            <button type="button" disabled={pending !== null} onClick={() => setConfirmRemoval(!confirmRemoval)}>
              {connected || status.workspaceReady ? "Remove workspace" : "Abandon setup"}
            </button>
          </div>
          {confirmRemoval && <div>
            <p>Delete the local workspace, channels, and messages from this Mac?</p>
            <button type="button" disabled={pending !== null} onClick={() => {
              setConfirmRemoval(false);
              setPath("choices");
              void run("Removing workspace…", async () => {
                await invoke("remove_workspace");
                return invoke<ConnectionStatus>("connection_status");
              }, true);
            }}>Delete workspace</button>
          </div>}
        </> : <>
          {fresh && !useInvite && !inviteResult && <p className="field-note">Enter the HTTPS endpoint and bearer token from your Relay host operator.</p>}
          {fresh && inviteResult && <p role="status">
            Request for {inviteResult.pod} is {inviteResult.state.status}. {inviteResult.state.status === "pending"
              ? "The pod owner reviews it in Requests. Connect when your Relay operator provides a bearer."
              : "Connect with the bearer from your Relay operator to see your channels and requests."}
          </p>}
          <form onSubmit={useInvite ? redeem : connect} autoComplete="off">
            <fieldset disabled={pending !== null}>
              <label htmlFor="endpoint">Relay HTTPS endpoint</label>
              <input id="endpoint" type="text" inputMode="url" spellCheck={false}
                placeholder="https://relay.example.com/mcp" required
                value={endpoint} onChange={(event) => editEndpoint(event.currentTarget.value)} />
              {useInvite && <>
                <label htmlFor="invite-pod">Full pod ID</label>
                <input id="invite-pod" name="pod" required maxLength={257} spellCheck={false}
                  onChange={() => { inviteId.current = null; }} />
              </>}
              <label htmlFor="token">{useInvite ? "Invite secret" : "Bearer token"}</label>
              <input key={useInvite ? "invite" : "bearer"} id="token" ref={password} type="password" autoComplete="off"
                required={useInvite} maxLength={useInvite ? 77 : undefined}
                spellCheck={false} aria-describedby={savedEndpoint ? "saved-token" : undefined} />
              {savedEndpoint && <p className="field-note" id="saved-token">Leave blank to use the saved token.</p>}
              <label htmlFor="spki">SHA-512 SPKI pin (if issued)</label>
              <input id="spki" ref={pin} maxLength={128} spellCheck={false} autoComplete="off"
                onChange={() => { if (useInvite) inviteId.current = null; }} />
              <div className="actions">
                <button className="primary" type="submit">{useInvite ? "Redeem invite" : savedEndpoint ? "Reconnect" : "Connect"}</button>
                {fresh && <button type="button" onClick={() => {
                  setError(null);
                  setUseInvite(!useInvite);
                }}>{useInvite ? "Use a bearer instead" : "Use an invite"}</button>}
                {connected && <button type="button" onClick={disconnect}>Disconnect</button>}
                {status.endpoint && <button type="button" onClick={forget}>Forget connection</button>}
                {fresh && <button type="button" onClick={() => {
                  setPath("choices");
                  setUseInvite(false);
                  setInviteResult(null);
                  inviteId.current = null;
                }}>Back</button>}
              </div>
            </fieldset>
          </form>
        </>}
      </section>}
      {error && error !== createIssue && <p className="error" role="alert">{error}</p>}
      {connected && status.setup && <AgentSetup setup={status.setup} pending={pending !== null}
        provision={(agent, token) => {
          setAgentStatus(false);
          void run("Registering agent…", async () => {
            const current = await invoke<ConnectionStatus>("provision_workspace_agent", {
              sessionId: status.sessionId, agent, token,
            });
            setAgentStatus(true);
            return current;
          }, true);
        }}
        rotate={() => void run("Rotating certificate…", () =>
          invoke("rotate_workspace_certificate", { sessionId: status.sessionId }), true)} />}
      {connected && status.setup && (pending || agentStatus) &&
        <p role="status">{pending ?? "Agent bearer registered."}</p>}
      <section className="panel" aria-labelledby="update-heading">
        <h2 id="update-heading">Updates</h2>
        <p>Download the latest preview and install it manually.</p>
        <button type="button" onClick={() => {
          setUpdateError(false);
          void invoke("open_update_page").catch(() => setUpdateError(true));
        }}>Download update</button>
        {updateError && <p className="error" role="alert">Could not open the release page.</p>}
      </section>
      <section className="panel" aria-labelledby="appearance-heading">
        <h2 id="appearance-heading">Display</h2>
        <label htmlFor="appearance">Appearance</label>
        <select id="appearance" value={appearance} onChange={(event) => changeAppearance(event.currentTarget.value)}>
          <option value="system">System</option>
          <option value="dark">Dark</option>
          <option value="light">Light</option>
        </select>
      </section>
    </div>
  );

  if (connected) {
    return <PodWorkspace key={status.sessionId} sessionId={status.sessionId} initial={status.listing}
      endpoint={status.endpoint} initialRequests={path === "join" && (status.listing.pods.length === 0 || inviteResult !== null)}
      initialChannel={status.setup?.pod} settings={settings} inFlight={inFlight} onConnectionLost={onConnectionLost} />;
  }

  return (
    <main className="setup">
      <header className="app-header">
        <div className="brand"><h1>Relay</h1><p className="tagline">AI IRC</p></div>
        <p className="connection-state" role="status">{pending ?? "Disconnected"}</p>
      </header>
      {settings}
    </main>
  );
}
