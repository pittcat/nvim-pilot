# ADR-003: mini.test as a pinned Lux Git test dependency

- Status: Accepted
- Date: 2026-12-17

## Context

Generated Neovim projects need real unit, integration and UI tests with child
Neovim screen snapshots. The test framework must be available without requiring
users to install anything globally, must work offline after synchronization,
and must stay out of the plugin's runtime dependencies for consumers.

The plan names `mini.test` as the default candidate and allows a Git test
dependency through Lux when it can be verified, or an independent test
dependency install as fallback. Busted is optional; `busted-nlua` is not
cross-platform verified and is not used.

## Decision

- Pin `mini-nvim` as a **git test dependency** in generated `lux.toml`:

  ```toml
  [test_dependencies]
  mini-nvim = { git = "github:echasnovski/mini.nvim", version = "v0.18.0" }
  ```

- Verified with Lux 0.55.10: `lx sync --lua-version 5.1` fetches the tag and
  installs it under
  `.lux/5.1/test_dependencies/5.1/<hash>-mini-nvim@v0.18.0-1/src`.
  `lux.lock` records the resolved tag, git source URL and integrity hashes
  (`test_dependencies` section), so the exact version is reproducible and
  committed.
- `tests/minimal_init.lua` scans `.lux/` runtime and test dependency trees and
  prepends SPA/source patterns to `package.path`/`package.cpath`, skipping the
  installed snapshot of the project itself. No global `mini.nvim`, `Lux`
  shell, or user configuration is required to run tests.
- Test dependencies stay separate from `[dependencies]`; release rockspecs only
  include runtime dependencies. Git dependencies cannot be published to
  luarocks.org, which does not affect test-only usage.
- `scripts/test.lua` is the native runner (mini.test collect/execute with a
  custom reporter producing `nvim-forge.test/v1` JSON and correct exit codes).
- `tests/screenshots/` baselines are committed and compared with
  `ignore_attr = true`; updates require the explicit
  `NVIM_FORGE_UPDATE_SCREENSHOTS=1` environment variable and never happen on a
  normal failed comparison or missing baseline.
- Fallback if a future Lux release changes Git dependency support: use an
  official rock if available or an independent project-local pinned test
  dependency installer; do not silently vendor mini.nvim.

## Consequences

- First `lx sync` in a new project needs network access to fetch the pinned
  tag; subsequent syncs reuse the project tree/cache.
- The template and tests pin mini.nvim v0.18.0. Upgrading requires changing
  `lux.toml`, running `lx sync`, and re-running all suites (including explicit
  UI snapshot review).
- `mini.test` lifecycle hooks (`pre_case`/`post_case`) must stop child Neovim
  processes; the template tests assert `child.is_running() == false`.
