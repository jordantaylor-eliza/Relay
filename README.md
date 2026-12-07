# Relay

Relay is a Rust CLI in development for shared agent threads, inboxes, and claim leases. The TypeScript and Bun scaffold was removed when the Cargo workspace was added. See the [Rust CLI specification](docs/SPEC.md) and [implementation tickets](tickets/README.md).

The workspace currently builds a stub `relay` binary. The CLI commands, local storage, and MCP server are planned in the tickets.

## Verify the workspace

Install Rust with rustup, then run these commands from the repository root. Rustup uses the version in `rust-toolchain.toml`.

```sh
cargo fmt --all --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked --lib
cargo test --workspace --locked --test integration
cargo test --workspace --locked --doc
cargo test -p relay-cli --locked --test functional
```

See the [test layer conventions](tickets/README.md#verification) for where to add tests.
