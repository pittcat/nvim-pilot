# Development Guide

This project is Nvim Pilot (`nvim-pilot`), an independent project originally
derived from [linw1995/nvim-mcp](https://github.com/linw1995/nvim-mcp). It uses
Nix flakes for reproducible development environments.

## 按任务查阅

- [跨模块适配](development/integration.md) · [联合使用](development/managed.md) · [联合验收](development/acceptance.md)
- [Forge](development/forge.md) · [MCP](development/mcp.md) · [Cockpit](development/cockpit.md)
- [Skill 适配](development/skills.md) · [安装与服务更新](development/install.md)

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

### Parallel verification (cargo-nextest)

The local verification chain requires `cargo-nextest` **0.9.140 or newer**
(provided by `nix develop .`; the same minimum is checked at script startup).
Scheduling profiles live in `.config/nextest.toml`: `joint` runs independent
Rust integration targets concurrently while each target's test group stays
internal serial (`max-threads = 1`), and `accept` runs one exact variant test
per sample for `tests/accept_cockpit.py`.

```bash
# Full chain: fmt/clippy, joint verification, skills targets, static checks,
# CP matrix and validation (defaults: --platform from uname, --mode pr)
bash scripts/run-verification-chain.sh --platform macos --jobs 4

# Joint verification only (bounded concurrency, per-job logs, preserved exit codes)
bash scripts/test-plugin-development.sh --jobs 4

# Serial reproduction of a failure
NVIM_PILOT_JOBS=1 bash scripts/test-plugin-development.sh
python3 tests/accept_cockpit.py --run --mode pr --platform macos --jobs 1

# Diagnostic rollback runner for the CP evidence chain
python3 tests/accept_cockpit.py --run --mode pr --platform macos --runner cargo-test --jobs 1

# Scheduler self-test
python3 scripts/run-parallel-jobs.py --self-test
```

`NVIM_PILOT_JOBS` / `--jobs` defaults to `min(4, max(1, cpu_count / 2))`.
`scripts/test-plugin-development.sh` builds and precompiles test binaries once
with `cargo nextest list --locked --tests --message-format json`, records the
candidate binary digest before and after the parallel pool, and never overlaps
build, precompile, lint or format stages with tests. `tests/accept_cockpit.py`
records the actual `cargo-nextest` version and each sample's stdout/stderr log
under `<out-dir>/logs/`; repeated `(scenario, variant)` samples are serialized.
See [联合验收](development/acceptance.md) for the evidence gate, test counts
and measured timings.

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
- `cargo-nextest` 0.9.140+ for bounded parallel verification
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

## Feature scope

Nvim Pilot (`nvim-pilot`) is an independent project originally derived from
`linw1995/nvim-mcp`. The live project identity is `nvim-pilot`; the old name
appears only in migration notes, historical documents, negative tests, and
provenance/acknowledgement notices (`NOTICE` and README credits).

Before designing or implementing a feature, check what `agent-tty` already
provides. Do not design or implement overlapping capabilities in `nvim-pilot`.

## Coding Style & Naming Conventions

Follow Rust 2024 idioms and keep `cargo fmt`/`rustfmt` output authoritative. The repo enforces `clippy --all-targets --all-features -D warnings`, so treat warnings as failures. Use `snake_case` for functions, modules, and test names; `CamelCase` for types; and keep tool parameter structs descriptive, for example `ReadDocumentRequest`. Lua files are formatted with StyLua using 4-space indentation and a 120-column width.

## Testing Guidelines

Integration coverage lives mainly in `src/server/integration_tests.rs` and `src/neovim/integration_tests.rs`. Prefer focused unit tests beside the code for pure logic, and add integration tests when changing MCP tools, Neovim RPC behavior, or connection management. Name tests after the observed behavior, such as `test_tcp_connection_lifecycle`.

## Release and Migration Constraints

- `docs/migration.md` defines the manual move from `nvim-mcp`; do not add old
  command, Lua module, environment variable, socket, service or skill aliases.
- `docs/release.md` records the licence decision (Apache-2.0, aligned with
  `Cargo.toml` and `NOTICE`) and the release procedure. Follow its release gates
  and do not publish without explicit maintainer authorization.
- MCP tool names, parameters, permissions and resource semantics stay
  unchanged across the rename.
- The minimum supported Neovim version is 0.11.3; see `docs/development.md`.

## Commit & Pull Request Guidelines

Recent history favors short, imperative subjects; dependency updates use `Bump <crate> from <old> to <new> (#123)`. Keep commits scoped and descriptive. PRs should explain the user-visible change, mention any affected tools/resources/docs, and note verification commands run. Include screenshots only when changing rendered documentation or UI-facing Neovim behavior.
