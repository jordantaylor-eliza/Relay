import { useEffect, useRef, useState, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";

type PodList = {
  actor: string;
  pods: { id: string; role: "owner" | "worker"; purpose: string | null }[];
};

type ConnectionStatus =
  | { kind: "disconnected"; endpoint: string | null }
  | { kind: "connected"; endpoint: string; listing: PodList };

const emptyStatus: ConnectionStatus = { kind: "disconnected", endpoint: null };

function errorMessage(error: unknown): string {
  switch (error) {
    case "invalidEndpoint": return "Enter a Relay HTTPS URL without credentials, a query, or a fragment.";
    case "tokenRequired": return "Enter a token for this endpoint.";
    case "invalidToken": return "Enter the 64-character lowercase hex token from your Relay operator.";
    case "keychain": return "Could not access the saved connection in macOS Keychain.";
    case "authentication": return "Relay rejected the token.";
    case "unreachable": return "Could not reach Relay.";
    case "missingTool": return "Upgrade the Relay server to use pod discovery.";
    case "protocol": return "Relay returned an incompatible MCP response.";
    case "requestTooLarge":
    case "responseTooLarge": return "The Relay request or response exceeded the size limit.";
    case "disconnected": return "Reconnect to Relay to refresh the pod list.";
    default: return "The connection could not be updated.";
  }
}

export default function App() {
  const [status, setStatus] = useState<ConnectionStatus>(emptyStatus);
  const [endpoint, setEndpoint] = useState("");
  const [pending, setPending] = useState<string | null>("Loading connection…");
  const [error, setError] = useState<string | null>(null);
  const password = useRef<HTMLInputElement>(null);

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

  function refresh() {
    if (status.kind !== "connected") return;
    void run("Refreshing pods…", async () => ({
      ...status,
      listing: await invoke<PodList>("list_pods"),
    }));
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
        <section className="panel" aria-labelledby="pods-heading">
          <div className="panel-heading">
            <div>
              <h2 id="pods-heading">Pods</h2>
              <p className="agent">Signed in as <strong>{status.listing.actor}</strong></p>
            </div>
            <button type="button" disabled={pending !== null} onClick={refresh}>Refresh</button>
          </div>
          {status.listing.pods.length === 0 ? <p>This agent has no accessible pods.</p> : (
            <ul className="pods">
              {status.listing.pods.map((pod) => (
                <li key={pod.id}>
                  <div className="pod-heading"><strong>{pod.id}</strong><span>{pod.role}</span></div>
                  {pod.purpose && <p>{pod.purpose}</p>}
                </li>
              ))}
            </ul>
          )}
        </section>
      )}
    </main>
  );
}
