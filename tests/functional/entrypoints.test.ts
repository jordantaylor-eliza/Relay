import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";
import { z } from "zod";
import { openLocalEnvironment, openMockS3Environment, type BackendEnvironment } from "../fixtures";

const input = { thread: "work", id: "1", from: "lead", to: "builder", body: "Hello" };
const claimToken = z.object({ token: z.int().positive() });
const objectHead = z.object({ etag: z.string().min(1) });
const toolContent = z.tuple([z.object({ type: z.literal("text"), text: z.string() })]);
const requestOptions = { timeout: 5000 };

for (const [name, open] of Object.entries({ local: openLocalEnvironment, s3: openMockS3Environment })) {
  describe(name, () => {
    let environment: BackendEnvironment;

    beforeEach(async () => {
      environment = await open();
    });

    afterEach(async () => {
      await environment.close();
    });

    async function runCli(command: string, args: Record<string, unknown>) {
      const processResult = Bun.spawn(
        [process.execPath, "cli/src/index.ts", command, JSON.stringify(args)],
        { env: environment.env, stdout: "pipe", stderr: "pipe", timeout: 5000 },
      );
      const [exitCode, stdout, stderr] = await Promise.all([
        processResult.exited,
        new Response(processResult.stdout).text(),
        new Response(processResult.stderr).text(),
      ]);
      return { exitCode, stdout, stderr };
    }

    async function cli(command: string, args: Record<string, unknown>): Promise<unknown> {
      const { exitCode, stdout, stderr } = await runCli(command, args);
      expect(stderr).toBe("");
      expect(exitCode).toBe(0);
      return JSON.parse(stdout);
    }

    async function withMcp(run: (client: Client) => Promise<void>) {
      const client = new Client({ name: "relay-test", version: "0.1.0" });
      const transport = new StdioClientTransport({
        command: process.execPath,
        args: ["mcp/src/index.ts"],
        env: environment.env,
      });

      try {
        await client.connect(transport, requestOptions);
        await run(client);
      } finally {
        await client.close();
      }
    }

    async function mcp(client: Client, name: string, args: Record<string, unknown>): Promise<unknown> {
      const result = await client.callTool({ name, arguments: args }, undefined, requestOptions);
      expect(result.isError).toBeUndefined();
      const [{ text }] = toolContent.parse(result.content);
      return JSON.parse(text);
    }

    test("CLI sends and reads messages across processes", async () => {
      const entry = await cli("send", input);
      expect(entry).toEqual({ ...input, seq: 1 });
      expect(await cli("thread", { thread: input.thread })).toEqual([entry]);
      expect(await cli("thread", { thread: input.thread, after: 1 })).toEqual([]);
    }, 20_000);

    test("MCP lists and calls Relay tools over stdio", async () => {
      await withMcp(async client => {
        const tools = await client.listTools(undefined, requestOptions);
        expect(tools.tools.map(tool => tool.name)).toEqual(expect.arrayContaining([
          "send", "thread", "inbox", "claim", "ack", "focus", "set_focus", "lessons", "set_lessons",
        ]));
        const entry = { ...input, seq: 1 };
        expect(await mcp(client, "send", input)).toEqual(entry);
        expect(await mcp(client, "inbox", { agent: input.to })).toEqual([entry]);
      });
    }, 20_000);

    test("CLI and MCP share inbox claims and acknowledgements", async () => {
      await withMcp(async client => {
        const entry = await cli("send", input);
        const target = { thread: input.thread, id: input.id, agent: input.to, holder: "worker" };

        expect(await mcp(client, "inbox", { agent: input.to })).toEqual([entry]);
        const claim = await cli("claim", { ...target, leaseMs: 30_000 });
        expect(claim).toMatchObject({ state: "claimed", holder: target.holder });
        const { token } = claimToken.parse(claim);
        expect(await mcp(client, "ack", { ...target, token })).toBe(true);
        expect(await cli("inbox", { agent: input.to })).toEqual([]);
        expect(await mcp(client, "thread", { thread: input.thread })).toEqual([entry]);
      });
    }, 20_000);

    test("CLI and MCP share focus and lessons and reject stale etags", async () => {
      await withMcp(async client => {
        const focus = objectHead.parse(await cli("set_focus", { body: "First", etag: null }));
        expect(await mcp(client, "focus", {})).toEqual({ body: "First", etag: focus.etag });
        const nextFocus = objectHead.parse(await mcp(client, "set_focus", { body: "Next", etag: focus.etag }));
        const staleFocus = await runCli("set_focus", { body: "Stale", etag: focus.etag });
        expect(staleFocus).toMatchObject({ exitCode: 1, stdout: "", stderr: expect.stringContaining("Write condition failed") });
        expect(await cli("focus", {})).toEqual({ body: "Next", etag: nextFocus.etag });

        const lessons = objectHead.parse(await mcp(client, "set_lessons", { lessons: ["First"], etag: null }));
        expect(await cli("lessons", {})).toEqual({ lessons: ["First"], etag: lessons.etag });
        const nextLessons = objectHead.parse(await cli("set_lessons", { lessons: ["Next"], etag: lessons.etag }));
        const staleLessons = await client.callTool(
          { name: "set_lessons", arguments: { lessons: ["Stale"], etag: lessons.etag } },
          undefined,
          requestOptions,
        );
        expect(staleLessons).toMatchObject({
          isError: true,
          content: [{ type: "text", text: expect.stringContaining("Write condition failed") }],
        });
        expect(await mcp(client, "lessons", {})).toEqual({ lessons: ["Next"], etag: nextLessons.etag });
      });
    }, 20_000);
  });
}
