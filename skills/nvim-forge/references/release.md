# Build and release preparation

- Help tags: generated projects do not ship `doc/tags`. After editing help,
  run `nvim-forge docs`, review and commit `doc/tags` together with the help
  change, then run `nvim-forge docs --check` (read-only; compares in a
  temporary copy). A clean checkout without tags reports `helptags_missing`;
  stale content reports `helptags_outdated`. Without Forge:
  `nvim --headless -u NONE -c "helptags doc" -c "qa!"`.
- Local project build: `nvim-forge build --json` validates manifest, lockfile,
  modules, Lua syntax and source Git tag, generates a rockspec via
  `lx generate-rockspec`, builds a deterministic runtime-only source tarball
  and writes `dist/` with an artifact manifest (name, version, sha256, size,
  purpose, publishable). Optional explicit stages: `--sync`, `--tests`,
  `--check`, `--verify-install`; `--force` replaces differing existing
  artifacts. No upload occurs. `build --sync` can create a missing lock before
  lock validation; ordinary build never downloads.
- Strict release build: `nvim-forge build --release` requires
  `--lua-version 5.1`, rejects `--sync`, and refuses dirty worktrees,
  untracked/missing `lux.lock`, symlinks/submodules or a tag not at HEAD. It
  snapshots tracked files from the tagged commit, runs internal
  sync/check/smoke/mini.test/rockspec in that snapshot without writing back,
  rechecks the tag before writing `dist/`, and verifies both `lazy.nvim` and
  `vim-plug` from Git (`NVIM_FORGE_LAZY_PATH`, `NVIM_FORGE_PLUG_PATH`, optional
  `NVIM_FORGE_MORPH_PATH`; missing paths exit 3/blocked). The manifest records
  source mode/tag/commit, lock digest and both managers' commit and stage
  conclusions. No upload occurs.
- Root rockspec: the validation step writes
  `<package>-<version>-1.rockspec` in the project root. It appears after a
  successful build when absent, pre-existing custom bytes are preserved
  byte-for-byte (`existing_rockspec_preserved`) while `dist/` gets the fresh
  copy, failures restore the prior state with no new residue, and symlinks are
  refused. For delivery, build in an isolated copy, record pre-build file
  state and collect artifacts only from `dist/`. Do not commit root generated
  files by default; never batch-delete or `.gitignore` all `*.rockspec`.
- Build, install verification and publish eligibility are distinct:
  successful build only means `dist/` artifacts exist. `--verify-install` runs
  for LuaRocks-capable templates; Git-only `tui` reports
  `verify_install: skipped` (`verify_install_skipped`,
  `luarocks_publishable: false`) and must not be counted as passed. Publish is
  dry-run by default:
  `nvim-forge publish --dry-run --json` lists version, targets, planned argv
  commands and verified artifacts without external side effects. It also
  reports `ready` and `blocking_reasons` after rechecking local Tag/HEAD,
  `lux.lock`, artifact hashes and strict-release verification evidence.
  Ordinary/legacy manifests, missing artifacts, `OWNER` placeholders, moved
  tags or lock drift are previewable but never ready. Git-only TUI delivery
  readiness does not require LuaRocks or Lux for consumers.
  `--execute` without `--confirm` fails with `confirmation_required`;
  `--execute --confirm` preflights and stops with `publish_not_performed` in
  this release (real uploads intentionally disabled, no side effects).
  `--target luarocks` fails with `publish_restricted` for Git-only projects
  such as `tui`; `source_owner_placeholder` is a separate warning and
  replacing `OWNER` does not lift the Git-only restriction.
- Python distribution: `uv build` produces wheel/sdist containing templates and
  the global `nvim-forge` skill resources; install into a clean temporary
  environment and run `nvim-forge --help/new/skill install` outside this repo.
- Plugin distribution:
  - Git/pack: commit/push plugin; consumers use runtimepath/pack declarations
    documented in the project README, or install a built rockspec.
  - LuaRocks: replace `OWNER` in `lux.toml` `[source]`, commit/tag, run
    `lx generate-rockspec --lua-version 5.1 --version <v>`, verify modules and
    runtime deps, then build/install locally for consumer verification.
  - `tui` (morph.nvim Git dep) is Git-only; rockspec contains a Git dependency
    and cannot be published to luarocks.org. Do not claim LuaRocks support.
- Global skill standalone zip: `nvim-forge skill export --output dist/nvim-forge-skill-<v>.zip --json`
  writes the skill tree + manifest with version/hashes; it can be extracted
  independently and is never auto-installed into projects. Packaged wheel/sdist
  also include the same skill tree under `nvim_forge/skills/nvim-forge`.
- Never upload packages, push, install into user global dirs or register
  accounts without explicit user authorization.
