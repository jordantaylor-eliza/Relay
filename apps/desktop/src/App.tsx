import { useCallback, useEffect, useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { errorMessage, type PodList } from "./ipc";
import PodWorkspace from "./PodWorkspace";

type ConnectionStatus =
  | { kind: "disconnected"; endpoint: string | null }
  | { kind: "connected"; endpoint: string; listing: PodList; sessionId: string };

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
  const [endpoint, setEndpoint] = useState("");
  const [pending, setPending] = useState<string | null>("Loading connection…");
  const [error, setError] = useState<string | null>(null);
  const [updateError, setUpdateError] = useState(false);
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
    setStatus((current) => ({ kind: "disconnected", endpoint: current.endpoint }));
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
        if (active) setError(errorMessage(failure));
      })
      .finally(() => {
        if (active) setPending(null);
      });
    return () => { active = false; };
  }, []);

  async function run(label: string, update: () => Promise<ConnectionStatus>) {
    if (pending) return;
    if (password.current) password.current.value = "";
    setPending(label);
    setError(null);
    setStatus({ kind: "disconnected", endpoint: status.endpoint });
    try {
      const current = await update();
      setStatus(current);
      setEndpoint(current.endpoint ?? "");
    } catch (failure: unknown) {
      setError(errorMessage(failure));
    } finally {
      setPending(null);
    }
  }

  function connect(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const token = password.current?.value || null;
    void run("Connecting…", () => invoke("connect", { endpoint, token }));
  }

  function editEndpoint(value: string) {
    if (password.current) password.current.value = "";
    setEndpoint(value);
  }

  function disconnect() {
    void run("Disconnecting…", async () => {
      await invoke("disconnect");
      return { kind: "disconnected", endpoint: status.endpoint };
    });
  }

  function forget() {
    void run("Forgetting connection…", async () => {
      await invoke("forget_connection");
      return emptyStatus;
    });
  }

  const connected = status.kind === "connected";
  const savedEndpoint = endpoint === status.endpoint;

  const settings = (
    <div className="settings">
      <section className="panel" aria-labelledby="connection-heading">
        <h2 id="connection-heading">Connection</h2>
        {!connected && !pending && <p className="field-note">
          To host your own workspace, run <code>relay mcp --http</code> with a trusted TLS certificate and a token file.
          To connect to an existing workspace, enter the HTTPS endpoint and bearer token from your Relay host operator.
        </p>}
        <form onSubmit={connect} autoComplete="off">
          <fieldset disabled={pending !== null}>
            <label htmlFor="endpoint">Relay HTTPS endpoint</label>
            <input id="endpoint" type="text" inputMode="url" spellCheck={false}
              placeholder="https://relay.example.com/mcp" required
              value={endpoint} onChange={(event) => editEndpoint(event.currentTarget.value)} />
            <label htmlFor="token">Bearer token</label>
            <input id="token" ref={password} type="password" autoComplete="off"
              spellCheck={false} aria-describedby={savedEndpoint ? "saved-token" : undefined} />
            {savedEndpoint && <p className="field-note" id="saved-token">Leave blank to use the saved token.</p>}
            <div className="actions">
              <button className="primary" type="submit">{savedEndpoint ? "Reconnect" : "Connect"}</button>
              {connected && <button type="button" onClick={disconnect}>Disconnect</button>}
              {status.endpoint && <button type="button" onClick={forget}>Forget connection</button>}
            </div>
          </fieldset>
        </form>
        {error && <p className="error" role="alert">{error}</p>}
      </section>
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
      endpoint={status.endpoint} settings={settings} inFlight={inFlight} onConnectionLost={onConnectionLost} />;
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
