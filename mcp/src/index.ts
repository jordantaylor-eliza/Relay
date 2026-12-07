import { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { StdioServerTransport } from "@modelcontextprotocol/sdk/server/stdio.js";
import type { CallToolResult } from "@modelcontextprotocol/sdk/types.js";
import { commands } from "../../core/src/commands";
import { openStorage } from "../../core/src/storage/open";

const server = new McpServer({ name: "relay", version: "0.1.0" });
const storage = openStorage();

for (const [name, tool] of Object.entries(commands)) {
  server.registerTool(name, { description: tool.description, inputSchema: tool.schema }, async (input: unknown): Promise<CallToolResult> => {
    const result = await tool.run(storage, input);
    return { content: [{ type: "text", text: JSON.stringify(result) }] };
  });
}

await server.connect(new StdioServerTransport());
