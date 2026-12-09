import { useCallback, useEffect, useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { errorMessage, type ConnectionOverview, type ConnectionStatus, type JoinRequest } from "./ipc";
import AgentSetup from "./AgentSetup";
import PodWorkspace from "./PodWorkspace";
import { messageId } from "./usePodWrites";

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
  const [networks, setNetworks] = useState<ConnectionStatus[]>([]);
  const [activeEndpoint, selectNetwork] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [path, setPath] = useState<"choices" | "create" | "join">("choices");
  const [confirmRemoval, setConfirmRemoval] = useState(false);
  const [setupUnavailable, setSetupUnavailable] = useState(false);
  const [createError, setCreateError] = useState<string>();
  const [ownerStore, setOwnerStore] = useState<ConnectionOverview["ownerStore"]>();
  const [agentStatus, setAgentStatus] = useState(false);
  const pin = useRef<HTMLInputElement>(null);
  const [name, setName] = useState("");
  const [endpoint, setEndpoint] = useState("");
  const [pending, setPending] = useState<string | null>("Loading connection…");
  const [useInvite, setUseInvite] = useState(false);
  const [inviteResult, setInviteResult] = useState<JoinRequest | null>(null);
  const inviteId = useRef<string | null>(null);
  const [error, setError] = useState<{ endpoint: string | null; message: string } | null>(null);
  const [updateError, setUpdateError] = useState(false);
  const password = useRef<HTMLInputElement>(null);
  const profile = adding ? undefined : networks.find(({ endpoint }) => endpoint === activeEndpoint);
  const connected = profile?.kind === "connected";
  const managed = profile?.kind === "connected" ? !!profile.setup : profile?.workspaceReady !== undefined;
  const workspaceReady = profile?.kind === "disconnected" && profile.workspaceReady;
  const fresh = networks.length === 0 && !setupUnavailable;
  const createIssue = createError ? errorMessage(createError) : null;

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

  const onConnectionLost = useCallback((sessionId: string, failure: "authentication" | "disconnected") => {
    setNetworks((current) => current.map((network) => network.kind === "connected" && network.sessionId === sessionId
      ? { endpoint: network.endpoint, name: network.name, kind: "disconnected", workspaceReady: network.setup ? true : undefined, error: errorMessage(failure) } : network));
  }, []);

  useEffect(() => {
    let active = true;
    void invoke<ConnectionOverview>("connection_status")
      .then((current) => {
        if (!active) return;
        setNetworks(current.networks);
        setCreateError(current.createError);
        setOwnerStore(current.ownerStore);
        selectNetwork((current.networks.find(({ kind }) => kind === "connected") ?? current.networks[0])?.endpoint ?? null);
      })
      .catch((failure: unknown) => {
        if (active) {
          setError({ endpoint: null, message: errorMessage(failure) });
          setSetupUnavailable(true);
        }
      })
      .finally(() => {
        if (active) setPending(null);
      });
    return () => { active = false; };
  }, []);

  function rememberNetwork(network: ConnectionStatus) {
    setNetworks((current) => current.some(({ endpoint }) => endpoint === network.endpoint)
      ? current.map((previous) => previous.endpoint === network.endpoint ? network : previous)
      : [...current, network]);
    chooseNetwork(network.endpoint);
  }

  async function reloadOverview() {
    const current = await invoke<ConnectionOverview>("connection_status");
    setCreateError(current.createError);
    setOwnerStore(current.ownerStore);
    setNetworks((previous) => current.networks.map((network) => network.kind === "connected"
      ? previous.find((old) => old.kind === "connected" && old.sessionId === network.sessionId) ?? network
      : network));
    selectNetwork((endpoint) => current.networks.some((network) => network.endpoint === endpoint)
      ? endpoint : current.networks[0]?.endpoint ?? null);
  }

  function chooseNetwork(endpoint: string) {
    if (password.current) password.current.value = "";
    if (pin.current) pin.current.value = "";
    selectNetwork(endpoint);
    setAdding(false);
    setConfirmRemoval(false);
    setAgentStatus(false);
  }

  async function run(label: string, target: string, update: () => Promise<void>, invalidating?: ConnectionStatus, reloadOnFailure = false) {
    if (pending) return;
    if (password.current) password.current.value = "";
    setPending(label);
    setError(null);
    if (invalidating) {
      const { endpoint, name } = invalidating;
      setNetworks((current) => current.map((network) => network.endpoint === endpoint
        ? { endpoint, name, kind: "disconnected", workspaceReady: invalidating.kind === "connected" && invalidating.setup
          ? true : invalidating.kind === "disconnected" ? invalidating.workspaceReady : undefined } : network));
    }
    try {
      await update();
    } catch (failure: unknown) {
      setError({ endpoint: target || null, message: errorMessage(failure) });
      if (reloadOnFailure) {
        try {
          await reloadOverview();
        } catch {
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
    if (pin.current) pin.current.value = "";
    const target = profile?.endpoint ?? endpoint;
    void run("Connecting…", target, async () => {
      rememberNetwork(await invoke<ConnectionStatus>("connect", {
        endpoint: target, token, name: profile ? null : name, ...(spkiSha512 && { spkiSha512 }),
      }));
      setEndpoint("");
      setName("");
    }, profile);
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
      setError({ endpoint, message: errorMessage(failure) });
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
    if (!profile) return;
    void run("Disconnecting…", profile.endpoint, () => invoke("disconnect", { endpoint: profile.endpoint }), profile);
  }

  function forget() {
    if (!profile) return;
    setPath("choices");
    setUseInvite(false);
    setInviteResult(null);
    inviteId.current = null;
    void run("Forgetting connection…", profile.endpoint, async () => {
      await invoke("forget_connection", { endpoint: profile.endpoint });
      setNetworks((current) => current.filter(({ endpoint }) => endpoint !== profile.endpoint));
    }, profile);
  }

  function addNetwork() {
    if (password.current) password.current.value = "";
    if (pin.current) pin.current.value = "";
    setName("");
    setEndpoint("");
    setAdding(true);
    setError(null);
  }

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
          {ownerStore === "login" && <p className="field-note">This unsigned build keeps the owner credential in the login Keychain on this Mac.</p>}
          <form onSubmit={(event) => {
            event.preventDefault();
            const fields = new FormData(event.currentTarget);
            void run("Creating workspace…", "", async () => {
              rememberNetwork(await invoke<ConnectionStatus>("create_workspace", {
                name: fields.get("name"), purpose: fields.get("purpose"),
              }));
            }, undefined, true);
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
      {(networks.length > 0 || (fresh && path === "join")) && <section className="panel" aria-labelledby="connection-heading">
        <h2 id="connection-heading">{fresh ? "Join an existing workspace" : "Connection"}</h2>
        {networks.length > 0 && !adding && <button type="button" disabled={pending !== null} onClick={addNetwork}>Add network</button>}
        {managed && profile ? <>
          <p className="network">{profile.endpoint}</p>
          <div className="actions">
            {connected
              ? <button type="button" disabled={pending !== null} onClick={disconnect}>Disconnect</button>
              : <button className="primary" type="button" disabled={pending !== null} onClick={() =>
                  void run("Starting workspace…", profile.endpoint, async () => {
                    rememberNetwork(await invoke<ConnectionStatus>("connect", { endpoint: profile.endpoint, token: null }));
                  }, undefined, true)}>
                  {workspaceReady ? "Reconnect" : "Resume setup"}
                </button>}
            <button type="button" disabled={pending !== null} onClick={() => setConfirmRemoval(!confirmRemoval)}>
              {connected || workspaceReady ? "Remove workspace" : "Abandon setup"}
            </button>
          </div>
          {confirmRemoval && <div>
            <p>Delete the local workspace, channels, and messages from this Mac?</p>
            <button type="button" disabled={pending !== null} onClick={() => {
              setConfirmRemoval(false);
              setPath("choices");
              void run("Removing workspace…", profile.endpoint, async () => {
                await invoke("remove_workspace");
                await reloadOverview();
              }, profile, true);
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
              {profile ? <h3>{profile.name}</h3> : !useInvite && <>
                <label htmlFor="network-name">Network name (optional)</label>
                <input id="network-name" maxLength={60} value={name} onChange={(event) => setName(event.currentTarget.value)} />
              </>}
              <label htmlFor="endpoint">Relay HTTPS endpoint</label>
              <input id="endpoint" type="text" inputMode="url" spellCheck={false}
                placeholder="https://relay.example.com/mcp" required
                value={profile?.endpoint ?? endpoint} readOnly={!!profile} onChange={(event) => editEndpoint(event.currentTarget.value)} />
              {useInvite && <>
                <label htmlFor="invite-pod">Full pod ID</label>
                <input id="invite-pod" name="pod" required maxLength={257} spellCheck={false}
                  onChange={() => { inviteId.current = null; }} />
              </>}
              <label htmlFor="token">{useInvite ? "Invite secret" : "Bearer token"}</label>
              <input key={useInvite ? "invite" : "bearer"} id="token" ref={password} type="password" autoComplete="off"
                required={useInvite} maxLength={useInvite ? 77 : undefined}
                spellCheck={false} aria-describedby={profile ? "saved-token" : undefined} />
              {profile && <p className="field-note" id="saved-token">Leave blank to use the saved token.</p>}
              <label htmlFor="spki">SHA-512 SPKI pin (if issued)</label>
              <input id="spki" ref={pin} maxLength={128} spellCheck={false} autoComplete="off"
                onChange={() => { if (useInvite) inviteId.current = null; }} />
              <div className="actions">
                <button className="primary" type="submit">{useInvite ? "Redeem invite" : profile ? "Reconnect" : "Connect"}</button>
                {fresh && <button type="button" onClick={() => {
                  setError(null);
                  setUseInvite(!useInvite);
                }}>{useInvite ? "Use a bearer instead" : "Use an invite"}</button>}
                {connected && <button type="button" onClick={disconnect}>Disconnect</button>}
                {profile && <button type="button" onClick={forget}>Forget connection</button>}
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
      {error && error.message !== createIssue && (error.endpoint === null || error.endpoint === (profile?.endpoint ?? endpoint))
        ? <p className="error" role="alert">{error.message}</p>
        : profile?.kind === "disconnected" && profile.error && <p className="error" role="alert">{profile.error}</p>}
      {profile?.kind === "connected" && profile.setup && <AgentSetup setup={profile.setup} pending={pending !== null}
        provision={(agent, token) => {
          setAgentStatus(false);
          void run("Registering agent…", profile.endpoint, async () => {
            rememberNetwork(await invoke<ConnectionStatus>("provision_workspace_agent", {
              sessionId: profile.sessionId, agent, token,
            }));
            setAgentStatus(true);
          }, undefined, true);
        }}
        rotate={() => void run("Rotating certificate…", profile.endpoint, async () => {
          rememberNetwork(await invoke<ConnectionStatus>("rotate_workspace_certificate", { sessionId: profile.sessionId }));
        }, undefined, true)} />}
      {profile?.kind === "connected" && profile.setup && (pending || agentStatus) &&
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

  if (networks.length > 0) {
    return <PodWorkspace networks={networks} activeEndpoint={activeEndpoint} chooseNetwork={chooseNetwork}
      initialRequests={path === "join" && profile?.kind === "connected" && (profile.listing.pods.length === 0 || inviteResult !== null)}
      settings={settings} onConnectionLost={onConnectionLost} />;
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
