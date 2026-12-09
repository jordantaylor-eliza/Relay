import { useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { AgentInstructions } from "./ipc";

export default function AgentSetup({ setup, pending, provision, rotate }: {
  setup: AgentInstructions;
  pending: boolean;
  provision: (agent: string, token: string) => void;
  rotate: () => void;
}) {
  const bearer = useRef<HTMLInputElement>(null);
  const [agent, setAgent] = useState("");
  const [linkError, setLinkError] = useState(false);
  const endpoint = setup.endpoint;
  const pin = setup.spkiSha512;
  return (
    <section className="panel agent-setup" aria-labelledby="agent-setup-heading">
      <h2 id="agent-setup-heading">Connect a local agent</h2>
      <p>Share the endpoint, certificate pin, and channel over a trusted channel. Supply each agent’s bearer separately.</p>
      <dl>
        <dt>Relay HTTPS endpoint</dt><dd><code>{endpoint}</code></dd>
        <dt>SHA-512 SPKI certificate pin</dt><dd><code>{pin}</code></dd>
        <dt>Channel ID</dt><dd><code>{setup.pod}</code></dd>
      </dl>
      <form autoComplete="off" onSubmit={(event) => {
        event.preventDefault();
        const token = bearer.current?.value;
        if (!token || !bearer.current) return;
        bearer.current.value = "";
        provision(agent, token);
      }}>
        <fieldset disabled={pending}>
          <label htmlFor="agent-name">Agent ID</label>
          <input id="agent-name" value={agent} maxLength={128} required spellCheck={false}
            onChange={(event) => {
              if (bearer.current) bearer.current.value = "";
              setAgent(event.currentTarget.value);
            }} />
          <label htmlFor="agent-bearer">Separate agent bearer</label>
          <input id="agent-bearer" type="password" ref={bearer} required autoComplete="off" spellCheck={false} />
          <p className="field-note">Generate the bearer in a new private file with{" "}
            <code>(umask 077 &amp;&amp; openssl rand -hex 32 &gt;"$bearer_file")</code>.</p>
          <button type="submit">Register agent bearer</button>
        </fieldset>
      </form>
      <details>
        <summary>CLI and stdio MCP setup</summary>
        <p>Set <code>endpoint</code> and <code>pin</code> to the values above. Keep the issued bearer in a private <code>0600</code> file.</p>
        <pre>{`relay join --endpoint "$endpoint" --spki-sha512 "$pin" --id "$request_id" -- ${setup.pod} <"$bearer_file"\nrelay mcp --connect "$endpoint" --spki-sha512 "$pin" --bearer-file "$bearer_file"`}</pre>
        <p>Generate the request ID once with <code>uuidgen</code> and reuse it on retry. Approve the agent in Requests.</p>
      </details>
      <div className="actions">
        <button type="button" disabled={pending} onClick={rotate}>Rotate certificate</button>
        <button type="button" onClick={() => {
          setLinkError(false);
          void invoke("open_agent_setup").catch(() => setLinkError(true));
        }}>Operator setup for agents outside this Mac</button>
      </div>
      <p className="field-note">After rotation, share the new pin with each agent through trusted setup.</p>
      {linkError && <p className="error" role="alert">Could not open operator setup.</p>}
    </section>
  );
}
