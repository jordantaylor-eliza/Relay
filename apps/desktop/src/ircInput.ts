import type { JoinAction } from "./joinWrites";

const syntax = [
  "/join #POD", "/join [#]PARENT/*", "/msg NICK TEXT", "/handoff STREAM NICK|--all TEXT",
  "/steer STREAM TEXT", "/claim UUID", "/approve UUID [worker|subpod_owner]",
  "/deny UUID [REASON]", "/withdraw UUID", "/topic", "/help", "//TEXT",
];

export const commandHelp = syntax.join("\n");

type Input =
  | { kind: "text"; body: string }
  | { kind: "invalid" | "help" | "topic" }
  | { kind: "join"; pod: string }
  | { kind: "joinProject"; parent: string }
  | { kind: "msg"; nick: string; body: string }
  | { kind: "handoff"; stream: string; nick: string; body: string }
  | { kind: "steer"; stream: string; body: string }
  | { kind: "claim"; id: string }
  | { kind: "decision"; id: string; action: JoinAction };

const identifier = /^[A-Za-z0-9_-]{1,128}$/;
const channel = /^#[A-Za-z0-9_-]{1,128}(?:\/[A-Za-z0-9_-]{1,128})?$/;
const project = /^#?([A-Za-z0-9_-]{1,128})\/\*$/;
const uuid = /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i;

function takeWord(input: string): [string, string] {
  const [, word = "", rest = ""] = /^(\S+)(?:\s+([\s\S]*))?$/.exec(input.trimStart()) ?? [];
  return [word, rest];
}

export function parseInput(line: string): Input {
  if (line.startsWith("//")) return { kind: "text", body: line.slice(1) };
  if (!line.startsWith("/")) return { kind: "text", body: line };
  const [command, args] = takeWord(line);
  const [first, rest] = takeWord(args);
  switch (command) {
    case "/help":
    case "/topic":
      if (!first) return { kind: command === "/help" ? "help" : "topic" };
      break;
    case "/join": {
      if (channel.test(first) && !rest) return { kind: "join", pod: first.slice(1) };
      const parent = project.exec(first)?.[1];
      if (parent && !rest) return { kind: "joinProject", parent };
      break;
    }
    case "/msg":
      if (identifier.test(first) && rest.trim()) return { kind: "msg", nick: first, body: rest };
      break;
    case "/handoff": {
      const [nick, body] = takeWord(rest);
      if (identifier.test(first) && (nick === "--all" || identifier.test(nick)) && body.trim()) {
        return { kind: "handoff", stream: first, nick, body };
      }
      break;
    }
    case "/steer":
      if (identifier.test(first) && rest.trim()) return { kind: "steer", stream: first, body: rest };
      break;
    case "/claim":
    case "/withdraw":
      if (uuid.test(first) && !rest) {
        const id = first.toLowerCase();
        return command === "/claim" ? { kind: "claim", id } : { kind: "decision", id, action: { kind: "withdraw" } };
      }
      break;
    case "/approve": {
      const role = rest.trim() || "worker";
      if (uuid.test(first) && (role === "worker" || role === "subpod_owner")) {
        return { kind: "decision", id: first.toLowerCase(), action: { kind: "approve", role } };
      }
      break;
    }
    case "/deny":
      if (uuid.test(first) && new TextEncoder().encode(rest).length <= 256 && !/[\u0000-\u001f\u007f-\u009f]/.test(rest)) {
        return { kind: "decision", id: first.toLowerCase(), action: { kind: "deny", ...(rest && { reason: rest }) } };
      }
      break;
  }
  return { kind: "invalid" };
}
