# Working on Relay

Relay is a Rust CLI and MCP server for agent messaging, handoffs, and leased
work. Read the [specification](docs/SPEC.md) and [ticket board](tickets/README.md)
for scope, dependencies, and acceptance criteria.

Put pure logic tests in crate libraries, integration tests in library crates for
real storage and cross-crate calls, and functional tests in `relay-cli` for the
CLI and MCP entry points. The full Rust CI matrix runs on Ubuntu and macOS. See
the [test conventions](tickets/README.md#verification) for paths and commands.

## Definition of done

- Name the exact tests or manual checks for each acceptance criterion in the
  ticket's Verification table. Include that table in the PR.
- Keep the README's [Where we are](README.md#where-we-are) section and the
  [ticket board](tickets/README.md#board) current in the same PR as the change.
  Use the [update-readme-status skill](.agents/skills/update-readme-status/SKILL.md)
  to check the summary and sync ticket statuses.
