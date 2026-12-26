# nvim-forge CLI reference

```text
nvim-forge new NAME [--template basic|library|tui|agent|rpc] [--path DIR] [--no-mcp] [--dry-run] [--json]
nvim-forge init [--path DIR] [--template basic|library|tui|agent|rpc] [--no-mcp] [--dry-run] [--json]
nvim-forge templates [--json]
nvim-forge doctor [--json]
nvim-forge bootstrap [--dry-run] [--execute --tool lx --target-dir DIR] [--json]
nvim-forge dev [--headless] [--keep-env]
nvim-forge sync [--lua-version 5.1] [--json]
nvim-forge test [--suite smoke|unit|integration|ui|all] [--json] [--keep-artifacts]
nvim-forge check [--json]
nvim-forge fmt [--check]
nvim-forge docs [--check]
nvim-forge build [--version V] [--lua-version 5.1] [--sync] [--tests] [--check] [--verify-install] [--force] [--release] [--json]
nvim-forge publish [--dry-run] [--execute --confirm] [--target git|luarocks|all] [--version V] [--json]
nvim-forge skill list|show NAME|install --target-dir DIR [--dry-run]|uninstall --target-dir DIR|export --output FILE [--force]
```

Global flags: `--version`, `--verbose` (tracebacks for unexpected errors).

## Output and exit codes

- `--json` writes `schema_version: "nvim-forge/v1"` envelope to stdout:
  `command`, `status`, `data`, `diagnostics`, `error`, `message`. Diagnostics
  and human error summaries go to stderr.
- Exit codes: `0` success; `1` general failure (not implemented, conflict,
  check/fmt/docs failure, sync failure); `2` usage/safety error; `3`
  environment/tool error or missing required tool; `4` generated project test
  failure/timeout; `5` build/publish failure.

## Path and name rules

- `new --path DIR` is the parent directory (target `DIR/NAME`); `init --path
  DIR` is the existing project directory. Generated projects store their
  template and names in `.nvim-forge.json`; `init` reuses that metadata,
  detects older templates safely, requires `--template` when legacy markers
  are ambiguous, and rejects explicit template/metadata mismatches.
- Native generated commands use `--clean` (`nvim --headless --clean -u
  tests/minimal_init.lua ...`); `tests/minimal_init.lua` disables user plugin
  loading, restricts runtimepath/packpath/Lua paths and loads only the target
  `.lux/5.1` profile (runtime group for dev/smoke, plus test group for
  mini.test). It prints the target-profile sync hint when only other profiles
  exist. Old projects keep differing scripts/README/rules and report migration
  differences from `init` for manual merge instead of overwriting them.
- Names are one safe path component; traversal, separators, Windows reserved
  names, trailing dot/space, control chars and non-ASCII names (for generated
  Lua identifiers) are rejected. `new` refuses existing targets; `--dry-run`
  writes nothing.
- Environment overrides (never PATH mutation): `NVIM_FORGE_NVIM`,
  `NVIM_FORGE_LX`, `NVIM_FORGE_GIT`, `NVIM_FORGE_NVIM_PILOT`, optional
  `NVIM_FORGE_STYLUA`/`SELENE`/`LUALS`/`EMMYLUA`,
  `NVIM_FORGE_REQUIRE_OPTIONAL`, `NVIM_FORGE_TEST_TIMEOUT`,
  `NVIM_FORGE_UPDATE_SCREENSHOTS=1`, `NVIM_FORGE_LAZY_PATH`,
  `NVIM_FORGE_PLUG_PATH`, `NVIM_FORGE_MORPH_PATH`.
- `sync` is the explicit dependency step (`lx sync --lua-version 5.1` by
  default). `new`/`init` print the hint but never download. `build --sync`
  defers lock checks until after sync; strict `build --release` rejects
  `--sync`, requires `--lua-version 5.1`, a clean tagged commit and tracked
  lock, runs checks/smoke/all/rockspec in a commit snapshot and verifies both
  plugin managers from Git before writing artifacts.
- `test --suite smoke` runs `tests/smoke.lua` in runtime-only isolation and
  requires the explicit `smoke: ok` marker (`nvim-forge.smoke/v1`); exit 3
  means a missing runtime dependency/profile, exit 4 means test failure,
  abnormal termination or missing marker. `all` is the full mini.test suite
  only.
- `publish --dry-run` reports `ready` and `blocking_reasons` after checking
  local Tag/HEAD, `lux.lock`, artifacts and strict-release verification.
  Ordinary/legacy manifests, missing artifacts, `OWNER` placeholders, moved
  tags or lock drift are previewable but never ready. TUI remains Git-only
  (LuaRocks blocked) without requiring Lux for a Git consumer.
- `doctor` distinguishes whether nvim is discoverable, version-compatible and
  able to start in an isolated HOME/XDG sandbox; a launcher that fails isolated
  startup returns exit 3 with an `NVIM_FORGE_NVIM` hint.

## Skill management

`nvim-forge skill ...` manages only the optional global `nvim-forge` skill into
an explicit `--target-dir`. It is distinct from `nvim-pilot skills ...` (upstream
project skills). `new`/`init` never install the global Forge skill.
For a client to auto-discover and trigger it from any project directory, install
it once into that client's user skills root (for example
`--target-dir ~/.agents/skills` or `--target-dir ~/.claude/skills`), and re-run
`skill install --target-dir ...` after Forge upgrades to refresh stale copies.
`skill export --output FILE` writes a standalone deterministic zip (fixed
timestamps, `nvim-forge/` tree plus `.nvim-forge-manifest.json` with version,
file hashes); it refuses to overwrite unless `--force`.
