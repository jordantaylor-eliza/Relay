import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { errorMessage, type PodList } from "./ipc";
import PodWorkspace from "./PodWorkspace";

type ConnectionStatus =
  | { kind: "disconnected"; endpoint: string | null }
  | { kind: "connected"; endpoint: string; listing: PodList; sessionId: string };

const emptyStatus: ConnectionStatus = { kind: "disconnected", endpoint: null };

export default function App() {
  const [status, setStatus] = useState<ConnectionStatus>(emptyStatus);
  const [endpoint, setEndpoint] = useState("");
  const [pending, setPending] = useState<string | null>("Loading connection…");
  const [error, setError] = useState<string | null>(null);
  const password = useRef<HTMLInputElement>(null);
  const inFlight = useRef<Promise<void> | null>(null);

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

  return (
    <main>
      <header className="app-header">
        <h1>Relay</h1>
        <p className="connection-state" role="status">
          {pending ?? (connected ? "Connected" : "Disconnected")}
        </p>
      </header>
      <section className="panel" aria-labelledby="connection-heading">
        <h2 id="connection-heading">Connection</h2>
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
      {connected && (
        <PodWorkspace key={status.sessionId} sessionId={status.sessionId} initial={status.listing}
          inFlight={inFlight} onConnectionLost={onConnectionLost} />
      )}
    </main>
  );
}
