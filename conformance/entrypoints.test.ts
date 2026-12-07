import { afterEach, beforeEach, expect, test } from "bun:test";
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

let directory: string;
let env: Record<string, string>;
const input = { thread: "work", id: "1", from: "lead", to: "builder", body: "Hello" };

beforeEach(async () => {
  directory = await mkdtemp(join(tmpdir(), "relay-entrypoint-"));
  env = { RELAY_BACKEND: "local", RELAY_DIR: directory };
});

afterEach(async () => {
  await rm(directory, { recursive: true, force: true });
});

test("CLI sends and reads messages across processes", async () => {
  const cli = async (command: string, args: object) => {
    const result = Bun.spawnSync([process.execPath, "cli/src/index.ts", command, JSON.stringify(args)], { env });
    expect(result.stderr.toString()).toBe("");
    expect(result.exitCode).toBe(0);
    return JSON.parse(result.stdout.toString());
  };

  const entry = await cli("send", input);
  expect(entry).toEqual({ ...input, seq: 1 });
  expect(await cli("thread", { thread: input.thread })).toEqual([entry]);
});

test("MCP lists and calls Relay tools over stdio", async () => {
  const client = new Client({ name: "relay-test", version: "0.1.0" });
  const transport = new StdioClientTransport({
    command: process.execPath,
    args: ["mcp/src/index.ts"],
    env,
  });

  try {
    await client.connect(transport);
    const tools = await client.listTools();
    expect(tools.tools.map(tool => tool.name)).toContain("send");
    const sent = await client.callTool({ name: "send", arguments: input });
    expect(sent.isError).toBeUndefined();
    expect(sent.content).toEqual([{ type: "text", text: JSON.stringify({ ...input, seq: 1 }) }]);
    const inbox = await client.callTool({ name: "inbox", arguments: { agent: input.to } });
    expect(inbox.content).toEqual([{ type: "text", text: JSON.stringify([{ ...input, seq: 1 }]) }]);
  } finally {
    await client.close();
  }
});
