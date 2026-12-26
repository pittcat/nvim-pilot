# Development Guide

This project is Nvim Pilot (`nvim-pilot`), an independent project originally
derived from [linw1995/nvim-mcp](https://github.com/linw1995/nvim-mcp). It uses
Nix flakes for reproducible development environments.

## Setup

```bash
# Enter development shell
nix develop .

# Auto-activate with direnv (optional)
echo 'use flake' >.envrc
```

## Development Commands

### Building and Running

```bash
# Development build and run
cargo build
cargo run

# Auto-connect to current project Neovim instances
cargo run -- --connect auto

# Connect to specific target
cargo run -- --connect 127.0.0.1:6666
cargo run -- --connect /tmp/nvim.sock

# With custom logging options
cargo run -- --log-file ./nvim-pilot.log --log-level debug

# HTTP server mode with auto-connection
cargo run -- --http-port 8080 --connect auto

# HTTP server mode with custom bind address
cargo run -- --http-port 8080 --http-host 0.0.0.0

# Production build and run
cargo build --release
nix run .

# Enter Nix development environment (skip if IN_NIX_SHELL is set)
nix develop .
```

### Testing

```bash
# Run all tests
./scripts/run-test.sh -- --show-output

# Run single specific module test
./scripts/run-test.sh -- --show-output neovim::integration_tests

# Run single specific test
./scripts/run-test.sh -- --show-output neovim::integration_tests::test_tcp_connection_lifecycle

# Skip integration tests (which require Neovim)
./scripts/run-test.sh -- --skip=integration_tests --show-output

# Run tests with coverage using grcov
nix run .#cov -- --show-output

# Run specific tests with coverage
nix run .#cov -- --show-output neovim::integration_tests

# Run tests in Nix environment (requires IN_NIX_SHELL not set)
nix develop . --command ./scripts/run-test.sh -- --show-output

# Alternative: Use nix test app
nix run .#test -- --show-output
```

**Note**: The `nix develop . --command` syntax only works when the
`IN_NIX_SHELL` environment variable is not set. If you're already in a Nix
shell, use the commands directly without the `nix develop . --command` prefix.

### Optional agent-tty and offline trace checks

The default suite needs no external terminal CLI or browser. Fake-CLI tests
cover the optional backend failure modes; real integration tests run only
when `agent-tty` 0.5.x is explicitly available:

```bash
# Offline trace archive/viewer/CLI acceptance
NVIM_PILOT_BIN="$PWD/target/debug/nvim-pilot" python3 tests/accept_trace_viewer.py --all --json
# Optional external backend tests (real cases skip only when the CLI is absent)
NVIM_PILOT_AGENT_TTY_BIN="$(command -v agent-tty)" cargo test --test agent_tty_backend -- --show-output --test-threads=1
```

## Plugin Development

For local development with `lazy.nvim`, create `.lazy.lua` in the project root:

```lua
return {
    {
        "pittcat/nvim-pilot",
        dir = ".",
        opts = {},
    },
}
```

## Development Environment

This project uses Nix flakes for reproducible development environments.
The flake provides:

- Rust toolchain (stable) with clippy, rustfmt, rust-analyzer, and LLVM tools
- grcov for code coverage analysis
- Neovim 0.11.3+ for integration testing
  - Minimum supported version: **0.11.3**. The support declaration in this
    guide and the feature probe in `src/server/lua/debug/environment.lua`
    (`vim.fn.has("nvim-0.11")`) set the 0.11 baseline; 0.11.3 is the first
    patch release used by the CI compatibility matrix and integration tests.
    The plugin and server use 0.11 APIs such as `vim.version`,
    `vim.fs`/runtime loading and `vim.api.nvim_create_autocmd`; newer stable
    releases are tested alongside the minimum in CI.
- Pre-commit hooks for code quality

Use `nix develop .` to enter the development shell (only if `IN_NIX_SHELL` is
not already set) or set up direnv with `echo 'use flake' > .envrc` for
automatic environment activation.

## Error Handling

- **Layered errors**: `ServerError` (top-level) and `NeovimError` (Neovim-specific)
- **MCP compliance**: Errors are properly formatted for MCP protocol responses
- **Comprehensive propagation**: I/O and nvim-rs errors are properly converted

## Adding New MCP Tools

To add a new connection-aware tool to the server:

1. **Add parameter struct** in `src/server/tools.rs` with `serde::Deserialize` and
   `schemars::JsonSchema` derives
   - **For connection-aware tools**: Include `connection_id: String` parameter
   - **For connection management**: Use existing parameter types or create new ones

2. **Add tool method** to `NvimPilotServer` impl in `src/server/tools.rs`
   - Use the `#[tool(description = "...")]` attribute with `#[instrument(skip(self))]`
   - Return `Result<CallToolResult, McpError>`
   - Import `NvimPilotServer` from `super::core`

3. **Connection validation**: Use `self.get_connection(&connection_id)?` to validate
   and retrieve the specific Neovim connection (method available from core)

4. **Tool implementation**: Use the retrieved client reference for Neovim operations

5. **Testing**: Update integration tests in `src/server/integration_tests.rs`

6. **Registration**: The tool is automatically registered by the
   `#[tool_router]` macro and handled through `HybridToolRouter` ⚠️ **(Experimental)**

**Example connection-aware tool pattern:**

```rust
// In src/server/tools.rs

/// Your parameter struct
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct YourConnectionRequest {
    /// Unique identifier for the target Neovim instance
    pub connection_id: String,
    // Add other parameters as needed
}

// In the NvimPilotServer impl block
#[tool(description = "Your tool description")]
#[instrument(skip(self))]
pub async fn your_tool(
    &self,
    Parameters(YourConnectionRequest { connection_id, /* other_params */ }): Parameters<YourConnectionRequest>,
) -> Result<CallToolResult, McpError> {
    let client = self.get_connection(&connection_id)?;
    // Use client for Neovim operations...
    Ok(CallToolResult::success(vec![Content::json(result)?]))
}
```


## Forge and embedded Cockpit development

Forge lives under `forge/` as an independent uv project (Python 3.12+). Its
commands are also routed through the Pilot CLI:

```bash
cd forge
uv lock --check
uv run ruff check . && uv run ruff format --check .
uv run ty check src tests
uv run pytest

# From the repository root, run the same commands through Pilot:
cargo run -- templates --json
cargo run -- new demo.nvim --template basic --no-mcp --dry-run --json
```

The embedded Cockpit lives at `lua/nvim-pilot/cockpit/` (namespace
`nvim-pilot.cockpit`). Sync the locked Lua 5.1 dependencies in the repository
root first (`lx sync --lua-version 5.1`), then run the migrated native suites:

```bash
nvim --headless -u tests/cockpit/minimal_init.lua -l tests/cockpit/scripts/test.lua --suite unit
nvim --headless -u tests/cockpit/minimal_init.lua -l tests/cockpit/scripts/test.lua --suite all
nvim --headless -u tests/cockpit/minimal_init.lua -l tests/cockpit/scripts/test.lua --suite smoke
```

Runtime resource bundles can be built, installed and inspected offline:

```bash
nvim-pilot resources pack --from . --output /tmp/nvim-pilot-bundle --json
nvim-pilot resources install --from /tmp/nvim-pilot-bundle --json
nvim-pilot resources status --json
```


## Managed plugin development loop

Projects using the `--managed` basic variant generate `nvim-pilot.toml`,
`lua/<namespace>/managed.lua`, unit tests and `docs/managed-development.md`.
The shared skill reference `skills/shared/managed-development.md` documents the
workflow and is installed as `references/managed-development.md` in
`nvim-plugin-dev`, `nvim-pilot` and `nvim-debug`.

MCP flow (session-owned): `project` plan/apply prepares the project;
`debug_sandbox` plan/create with `mode: "custom"` and
`managed: { target, config?, name?, trigger?, modules? }` starts the embedded
Cockpit runtime (Neovim >= 0.13 and rxlua required); `cockpit` `status`,
`run`, `events`, `resources` inspect state, and `iterate` submits exactly one
reload with `request_id`, `marker`, optional `visible_marker`/`base_run_id`
and a bounded timeout, returning verdict, resource diff and evidence. With an
authorized `debug_trace_record` active, iterate writes a versioned correlation
record visible in the offline trace Viewer.

CLI-owned flow: `nvim-pilot dev --managed --project <dir> --source link
--ui-backend persistent` holds its own experiment and accepts newline JSON
commands (`iterate`, `status`, `run`, `events`, `resources`, `destroy`). EOF or
`destroy` cleans only the CLI session; default `nvim-pilot dev` without
`--managed` remains the Forge terminal route.

```bash
python3 tests/plugin_dev_eval.py --json
cargo test --test cockpit_iteration -- --test-threads=1
cargo test --test debug_trace_record -- --test-threads=1
```
