# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with
code in this repository.

## Project Overview

Nvim Pilot (package, binary, CLI and Lua module `nvim-pilot`) is an independent
project originally derived from `linw1995/nvim-mcp`, now maintained with its own
Git history. Live interfaces must use the new name only; old names remain in
migration/historical records, negative tests and provenance notices.

This is a Rust-based MCP (Model Context Protocol) server that provides
seamless integration with Neovim instances. The server acts as a bridge between
AI assistants and Neovim editors, enabling operations like LSP integration,
diagnostic analysis, and file manipulation through structured MCP tools and
resources.

## Feature Scope

Before designing or implementing a feature, check what `agent-tty` already
provides. Do not design or implement overlapping capabilities in `nvim-pilot`.

## Git Rules

- **Never create a new branch without explicit user permission.** Stay on the
  current branch and do the work there unless the user asks for a new branch.

## Post-Update Build, Install and Skill Sync

After completing any feature update, always rebuild and reinstall the binary,
and overwrite the previously installed skills with the updated bundled copies:

```bash
cargo install --path . --force --locked
nvim-pilot skills install --dir "$HOME/.agents/skills" --force
```

Reinstall skills to every directory the user has them installed in (for example
`~/.agents/skills` or `~/.claude/skills`) using `--force` so existing files are
replaced with the new versions.

Restarting the running service after a code update is mandatory: replacing the
binary on disk does not update a process that is already in memory. Never finish
an update while a user-facing `nvim-pilot` HTTP service is still serving the old
build.

1. Inspect `nvim-pilot service status --json` first.
2. Restart through the service's actual supervisor:
   - If `startup_record_verified` and `control_reachable` are true, run
     `nvim-pilot service restart --json` (controlled drain + manager restart).
   - If the service predates startup records (for example a launchd job without
     a verified record), restart it through that supervisor, such as
     `launchctl kickstart -k gui/$(id -u)/com.github.pittcat.nvim-pilot`.
     Never leave the legacy process running on the old image just because
     `service restart` refuses unverified records.
3. Verify after restart: confirm a new PID/start time, `stale_binary == false`,
   `accepting == true`, and that the configured listener (for example
   `127.0.0.1:8080`) answers requests. Report the new PID and verification
   evidence in the handoff or final reply. Never kill processes by broad
   command-line patterns or touch other sessions' stdio servers.

## Skill compatibility

- **Planning** — Assess every change against the bundled Skills in `skills/`.
  Record affected workflows, files, and acceptance scenarios in the plan.
  If no Skill is affected, give a brief reason.
- **Development** — Recheck that assessment against the actual changes in
  each iteration. Update affected `SKILL.md` files, shared references, and
  examples alongside changes to tools, resources, CLI behavior, permissions,
  defaults, or error handling. Preserve each Skill's scope and safety rules.
  Include new assets in `src/skills/catalog.rs` and installation tests.
- **Verification** — Check affected Skills after isolated CLI installation
  and upgrade. Verify references and examples against the shipped interface.
  For workflow changes, exercise both success and failure with the installed
  Skill. Report evidence and blocked checks in the handoff or PR, or explain
  why the change has no Skill impact.

## Development Commands

More details in @./docs/development.md .

### Building and Running

```bash
# Development build and run
cargo build
cargo run -- --connect auto

# Connect to specific targets
cargo run -- --connect 127.0.0.1:6666
cargo run -- --connect /tmp/nvim.sock

# HTTP server mode with auto-connection
cargo run -- --http-port 8080 --connect auto

# Production build
cargo build --release
```

### Testing

```bash
# Run all tests with output
./scripts/run-test.sh -- --show-output

# Run specific test modules
./scripts/run-test.sh -- --show-output neovim::integration_tests

# Run single specific test
./scripts/run-test.sh -- --show-output neovim::integration_tests::test_tcp_connection_lifecycle

# Skip integration tests (which require Neovim)
./scripts/run-test.sh -- --skip=integration_tests --show-output

# Run tests with coverage
./scripts/run-cov.sh -- --show-output

# Packaging and release gate checks
bash scripts/check-skills-package.sh
bash tests/install_migration.sh
bash tests/release_checks.sh
bash tests/workflow_checks.sh
```

### Linting and Formatting

```bash
pre-commit run --all-files
```

## Architecture Overview

### Core Components

- **MCP Server Core** (`src/server/core.rs`): Main server implementation with
  connection management using DashMap for thread-safe concurrent access
- **Neovim Client** (`src/neovim/client.rs`): Handles communication with
  Neovim instances via nvim-rs msgpack-rpc
- **Tool System** (`src/server/tools.rs`, `src/server/diagnosis.rs`,
  `src/server/reduction.rs`, `src/server/debug/tools.rs`): MCP tools for file
  operations, navigation, diagnostics, UI automation, live debugging and theme
  inspection
- **Hybrid Tool Router** (`src/server/hybrid_router.rs`): Combines static tools
  (compiled Rust) with dynamic tools (Lua-discovered from Neovim)
- **Resource System** (`src/server/resources.rs`): Connection-scoped
  resources with URI schemes like `nvim-connections://` and `nvim-tools://`
- **Transport Layer**: Supports both stdio and HTTP server transports via rmcp

### Key Architectural Patterns

**Connection Management:**
- Connection IDs are 7-character BLAKE3 hashes with collision detection
- Auto-discovery finds Neovim sockets matching `/tmp/nvim-pilot.{escaped_project}.*.sock`
- Multiple concurrent connections supported via `DashMap<String, Box<dyn NeovimClientTrait>>`

**Tool Routing:**
- Static tools defined in Rust with `#[tool]` macro attributes
- Dynamic tools discovered from Lua functions registered in Neovim
- All connection-aware tools automatically inject `connection_id` parameter

**Error Handling:**
- **Layered Errors**: `ServerError` (top-level) and `NeovimError` (Neovim-specific)
- **MCP Compliance**: Errors properly formatted for MCP protocol responses
- **Comprehensive Propagation**: I/O and nvim-rs errors properly converted and handled

## Testing Architecture

- **Integration Tests**: Full MCP client-server communication tests in
  `src/server/integration_tests.rs` and `src/neovim/integration_tests.rs`
- **LSP Testing**: Comprehensive Go/gopls integration with test data in `src/testdata/`
- **Global Test Mutex**: Prevents port conflicts during concurrent execution
- **Automated Setup**: Tests spawn and manage Neovim instances automatically
- **Code Coverage**: LLVM-based coverage using grcov with
  HTML/Cobertura/Markdown reports

## Key Dependencies

Read @./Cargo.toml

- **Rust Edition 2024** with MSRV 1.88.0
- **rmcp**: MCP protocol implementation with transport abstraction
- **nvim-rs**: Neovim msgpack-rpc client
- **dashmap**: Concurrent hashmap for multi-connection support
- **blake3**: Cryptographic hashing for connection ID generation

## Development Environment

Uses Nix flakes for reproducible development environments. Read @./flake.nix

Enter development shell: `nix develop .` (if not already in Nix shell)

## Adding New Tools

When adding connection-aware MCP tools:

1. Add parameter struct in `src/server/tools.rs` with `connection_id: String`
2. Implement tool method with `#[tool(description = "...")]` attribute
3. Use `self.get_connection(&connection_id)?` for connection validation
4. Return `Result<CallToolResult, McpError>`
5. Update integration tests
6. Tool is automatically registered via `#[tool_router]` macro

## Dynamic Lua Tool Discovery

The server can discover and register tools defined in Neovim Lua:

- Lua functions exposed via `vim.g.mcp_tools` are automatically discovered
- Dynamic tools are scoped per-connection and prefixed with connection ID
- See `src/server/lua_tools.rs` for the discovery protocol
