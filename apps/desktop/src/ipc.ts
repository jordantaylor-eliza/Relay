export type AgentInstructions = { endpoint: string; spkiSha512: string; pod: string };

export type Profile = { endpoint: string; name: string };
export type ConnectionStatus = Profile & (
  | { kind: "disconnected"; error?: string; workspaceReady?: boolean }
  | { kind: "connected"; listing: PodList; sessionId: string; setup?: AgentInstructions }
);

export type ConnectionOverview = { networks: ConnectionStatus[]; createError?: string };

export type ConnectedNetwork = Extract<ConnectionStatus, { kind: "connected" }>;

export type PodList = {
  actor: string;
  pods: { id: string; role: "owner" | "worker"; purpose: string | null; head?: string }[];
};

export type Roster = {
  id: string;
  owner: string;
  workers: { agent: string; state: "active" | "revoked" }[];
  delegated_owners: string[];
};

export function activeWorkers(roster: Roster) {
  return roster.workers.filter(({ state }) => state === "active").map(({ agent }) => agent);
}

type MessageContent = { body: string } & (
  | { type: "send" }
  | { type: "reply"; replyTo: string }
  | { type: "handoff" | "steer" | "status" | "done"; stream: string }
);

export type ThreadMessage = {
  id: string;
  seq: string;
  timestamp: string;
  from: string;
  content: MessageContent;
};

export function projectOf(pod: string) {
  return pod.split("/")[0];
}

export type JoinSelection = Pick<JoinRequest, "pod" | "id">;
export type ApprovalResult = JoinSelection & { status: "approved" | "stale" | "conflict" | "unauthorized" | "failed" };

export type JoinRole = "worker" | "subpod_owner";

export type JoinRequest = {
  pod: string;
  id: string;
  requester: string;
  created_at: string;
  state:
    | { status: "pending" }
    | { status: "approved"; actor: string; role: JoinRole }
    | { status: "denied"; actor: string; reason: string | null }
    | { status: "withdrawn"; actor: string };
};

export function errorMessage(error: unknown): string {
  switch (error) {
    case "invalidEndpoint": return "Enter a Relay HTTPS URL without credentials, a query, or a fragment.";
    case "invalidProfileName": return "Enter a network name up to 60 UTF-8 bytes without control characters.";
    case "profileExists": return "This endpoint is already saved. Select its network to reconnect.";
    case "tokenRequired": return "Enter a token for this endpoint.";
    case "invalidToken": return "Enter the 64-character lowercase hex token from your Relay operator.";
    case "invalidInvite": return "This pod invite is invalid or unavailable.";
    case "inviteRateLimited": return "Too many invite attempts. Try again in a minute.";
    case "invalidPin": return "Enter the 128-digit SHA-512 SPKI pin from the workspace owner.";
    case "ownerKeychain": return "Could not access the device-only credential in macOS Keychain. Local workspace creation requires an app signed for Keychain access.";
    case "workspace": return "Could not open the local workspace or start its Relay server.";
    case "workspaceSignature": return "Creating a workspace requires a signed Relay app with Data Protection Keychain access.";
    case "invalidWorkspace": return "Check the parent pod name, purpose, or agent ID.";
    case "workspaceExists": return "A workspace or saved connection already exists.";
    case "agentCredentialConflict": return "Use an unused agent ID and bearer.";
    case "keychain": return "Could not access the saved connection in macOS Keychain.";
    case "authentication": return "Relay rejected the token.";
    case "unreachable": return "Could not reach Relay.";
    case "missingTool": return "Upgrade the Relay server to use desktop pod views.";
    case "protocol": return "Relay returned an incompatible MCP response.";
    case "requestTooLarge":
    case "responseTooLarge": return "The Relay request or response exceeded the size limit.";
    case "disconnected": return "Reconnect to Relay to refresh your pods.";
    default: return "The connection could not be updated.";
  }
}
