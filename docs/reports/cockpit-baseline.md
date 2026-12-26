# Cockpit integration baseline

Plan 3 U1 baseline record, captured on 2026-12-27 before the Plan 3 acceptance
suite was added.

## Sources and environment

- nvim-pilot base commit: `10f8f9f03dff00dc38d925075194ea16d6ba3ace`
- Embedded cockpit import source commit:
  `a95bbbabdb3724644414c5d92b94bab0d9bf24ad` (`lua/nvim-pilot/cockpit/`,
  see `docs/migration/sources.json`)
- Forge import source commit:
  `20aade73a59af5c954611ede7a7c466f31ef8d6e` (`forge/`)
- Platform: macOS (Darwin 27.3.0), Neovim `NVIM v0.13.0`, lx/lux-cli
  present for rxlua 0.0.3, uv 0.6.9, node present; nix not available in this
  environment (Nix-only release checks are recorded as unverified).
- Managed UI baseline: configured server `ui_backend: "persistent"`, `cols:
  100`, `rows: 30`, network disabled, project fixture copied to a private
  temporary directory, `plugin_source: "copy"` or `"link"` as named per
  scenario.
- Disposable fixture: `tests/fixtures/cockpit/demo_project/` (managed
  `nvim-pilot.toml`, `lua/demo_panel/init.lua`, `lua/demo_panel/ui.lua`). Each
  scenario owns its temporary project copy, `TMPDIR`, `XDG_DATA_HOME` and MCP
  server process.

## Existing native cockpit baseline

Command:

```bash
nvim --headless -u tests/cockpit/minimal_init.lua \
  -l tests/cockpit/scripts/test.lua --suite all
```

Result: all unit, integration and UI suites passed, `Fails (0) and Notes (0)`.
The migrated suites cover unit scheduling/scope/events/ring/runs, integration
hot reload/lifecycle/commands/plugin/blackbox and UI panel/status.

Existing Plan 2 acceptance baseline (all passing before Plan 3):

- `cargo test --test cockpit_iteration -- --test-threads=1`
- `cargo test --test debug_trace_record -- --test-threads=1`
- `python3 tests/accept_trace_viewer.py --all` (52 checks)
- `cargo test --test sandbox_lifecycle -- --test-threads=1`

## Plan 3 baseline gap

Before this plan there was no scenario-level record tying a normalized input,
expected state change, observed state and cleanup result for the CP01-CP24
matrix, no shared Cockpit MCP test harness, and no failure/stress/benchmark
gates. U1 adds the reusable harness (`tests/common/cockpit.rs`) and fixture; U2
and U3 add the CP scenarios, U4 covers generated projects and the real plugin
fixture, U5 records developer benchmark evidence, and U6 wires the gates into
CI/nightly/release checks.
