# Repository Guidelines

Nvim Pilot (`nvim-pilot`) is an independent project originally derived from
`linw1995/nvim-mcp`. The live project identity is `nvim-pilot`; the old name
appears only in migration notes, historical documents, negative tests, and
provenance/acknowledgement notices (`NOTICE` and README credits).

## Feature Scope

Before designing or implementing a feature, check what `agent-tty` already
provides. Do not design or implement overlapping capabilities in `nvim-pilot`.

## Project Structure & Module Organization
`src/` contains the Rust code. `src/server/` implements the MCP server, tool routing, resources, and transport logic; `src/neovim/` contains the Neovim client, connection handling, embedded Lua helpers, and integration tests. `src/testdata/` holds Go, Lua, Zig, and TypeScript fixtures used by LSP-heavy tests. The Neovim plugin entrypoint lives in `lua/nvim-pilot/init.lua`. User and developer documentation is under `docs/`, and helper scripts live in `scripts/`.

## Build, Test, and Development Commands
Use `nix develop .` for the pinned toolchain and test dependencies.

- `cargo build` builds the binary locally.
- `cargo run -- --connect auto` runs the server against the current project’s Neovim socket.
- `./scripts/run-test.sh -- --show-output` builds `nvim-pilot` and runs the full Rust test suite.
- `./scripts/run-test.sh -- --skip=integration_tests --show-output` runs fast checks when Neovim is unavailable.
- `./scripts/run-cov.sh -- --show-output` generates LLVM coverage output in `target/coverage/result/`.
- `pre-commit run --all-files` runs the same formatting, lint, and Markdown checks enforced in CI.
- `bash scripts/check-skills-package.sh` verifies the packaged crate and both Cargo/Nix binaries offline.
- `bash tests/install_migration.sh` verifies the install script's service isolation and port-conflict handling.
- `bash tests/release_checks.sh` and `bash tests/workflow_checks.sh` verify release gates and workflow invariants.

## Coding Style & Naming Conventions
Follow Rust 2024 idioms and keep `cargo fmt`/`rustfmt` output authoritative. The repo enforces `clippy --all-targets --all-features -D warnings`, so treat warnings as failures. Use `snake_case` for functions, modules, and test names; `CamelCase` for types; and keep tool parameter structs descriptive, for example `ReadDocumentRequest`. Lua files are formatted with StyLua using 4-space indentation and a 120-column width.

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
