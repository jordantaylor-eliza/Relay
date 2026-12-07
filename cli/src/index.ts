import { commands, isCommand } from "../../core/src/commands";
import { openStorage } from "../../core/src/storage/open";

const [name, input = "{}", ...extra] = process.argv.slice(2);

if (name === "--help" || !name || !isCommand(name) || extra.length) {
  const help = `Usage: bun cli/src/index.ts <command> '[JSON object]'\n\n${Object.entries(commands)
    .map(([command, tool]) => `  ${command.padEnd(12)} ${tool.description}`)
    .join("\n")}\n`;

  if (name === "--help") process.stdout.write(help);
  else {
    process.stderr.write(help);
    process.exitCode = 1;
  }
} else {
  try {
    const result = await commands[name].run(openStorage(), JSON.parse(input));
    process.stdout.write(`${JSON.stringify(result)}\n`);
  } catch (error) {
    process.stderr.write(`${error instanceof Error ? error.message : String(error)}\n`);
    process.exitCode = 1;
  }
}
