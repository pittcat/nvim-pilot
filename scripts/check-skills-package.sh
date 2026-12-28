#!/usr/bin/env bash
# Verify that the published crate contains every skill resource and that the
# built binary can list and install them with networking unavailable in a clean
# directory. The same artifact checks run for the Cargo and Nix binaries.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

say() { printf '%s\n' "$*"; }

expected=(
  "skills/shared/connection-safety.md"
  "skills/shared/live-debug.md"
  "skills/shared/lua-runtime-debug.md"
  "skills/nvim-pilot/SKILL.md"
  "skills/nvim-context/SKILL.md"
  "skills/nvim-debug/SKILL.md"
  "skills/nvim-debug/references/symptoms.md"
  "skills/nvim-debug/references/treesitter-probes.md"
  "skills/nvim-plugin-dev/SKILL.md"
  "skills/nvim-theme-dev/SKILL.md"
  "skills/nvim-plugin-dev/references/exploration.md"
  "skills/nvim-plugin-dev/references/ui-testing.md"
  "skills/nvim-plugin-dev/references/mini-test.md"
  "skills/nvim-plugin-dev/references/regression.md"
  "skills/nvim-plugin-dev/templates/minimal_init.lua"
  "skills/nvim-plugin-dev/templates/test_plugin.lua"
  "skills/nvim-plugin-dev/templates/test_ui.lua"
  "skills/nvim-config-fix/SKILL.md"
  "skills/nvim-lsp-debug/SKILL.md"
  "skills/nvim-performance/SKILL.md"
  "skills/nvim-chaos-test/SKILL.md"
  "skills/nvim-chaos-test/references/capabilities.md"
  "skills/nvim-chaos-test/references/seven-layers.md"
  "skills/nvim-chaos-test/references/templates.md"
  "skills/nvim-chaos-test/references/evidence.md"
  "skills/nvim-chaos-test/references/regression.md"
  "skills/nvim-forge/SKILL.md"
  "skills/nvim-forge/references/cli.md"
  "skills/nvim-forge/references/composition.md"
  "skills/nvim-forge/references/mcp-integration.md"
  "skills/nvim-forge/references/templates.md"
  "skills/generate-safe-nvim-lua/SKILL.md"
  "skills/generate-safe-nvim-lua/templates.json"
  "skills/generate-safe-nvim-lua/lint_rules.py"
  "skills/rewrite-unsafe-nvim-lua/SKILL.md"
  "skills/rewrite-unsafe-nvim-lua/lint_rules.py"
  "docs/skills/setup.md"
  "docs/skills/scenarios.md"
  "docs/tools.md"
  "docs/instructions.md"
  "docs/migration.md"
  "LICENSE"
  "NOTICE"
  "docs/agent-tty.md"
  "viewer/index.html"
  "viewer/dist/main.js"
  "viewer/src/main.ts"
)

names=(
  nvim-pilot
  nvim-context
  nvim-debug
  nvim-plugin-dev
  nvim-theme-dev
  nvim-config-fix
  nvim-lsp-debug
  nvim-performance
  generate-safe-nvim-lua
  rewrite-unsafe-nvim-lua
  nvim-chaos-test
  nvim-forge
)

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
test -n "$version"
commit="$(git rev-parse HEAD)"
test -n "$commit"

work="$(mktemp -d)"
cleanup() { rm -rf "$work"; }
trap cleanup EXIT

# Run the list/install/conflict checks for one binary. Proxy variables point at
# a closed port and Cargo is forced offline, so a check that secretly needs the
# network fails instead of passing through the environment's proxy.
check_binary() {
  local source_bin="$1"
  local label="$2"
  local run_dir="$work/run-$label"

  mkdir -p "$run_dir/bin" "$run_dir/home" "$run_dir/skills" "$run_dir/no-nvim"
  cp "$source_bin" "$run_dir/bin/nvim-pilot"
  # Make sure the install path never launches an editor: any accidental nvim
  # invocation fails fast.
  printf '#!/bin/sh\nexit 99\n' >"$run_dir/no-nvim/nvim"
  chmod +x "$run_dir/no-nvim/nvim"

  (
    cd "$run_dir"
    saved_path="$PATH"
    export PATH="$run_dir/no-nvim:$PATH"
    export HOME="$run_dir/home"
    export XDG_CONFIG_HOME="$run_dir/home/config"
    export XDG_DATA_HOME="$run_dir/home/data"
    export CARGO_NET_OFFLINE=true
    export HTTP_PROXY=http://127.0.0.1:9
    export HTTPS_PROXY=http://127.0.0.1:9
    export ALL_PROXY=http://127.0.0.1:9
    export NO_PROXY=
    unset http_proxy https_proxy all_proxy no_proxy
    bin="$run_dir/bin/nvim-pilot"

    version_output="$("$bin" --version)"
    case "$version_output" in
      *"$version"*) ;;
      *) say "version output lacks $version: $version_output" >&2; exit 1 ;;
    esac
    case "$version_output" in
      *"$commit"*) ;;
      *) say "version source mismatch: built from unexpected commit: $version_output" >&2; exit 1 ;;
    esac

    "$bin" skills list >list.txt
    test "$(wc -l <list.txt)" -eq 12
    for name in "${names[@]}"; do
      grep -q "^${name}	" list.txt
    done

    mkdir -p "$run_dir/skills/nvim-mcp"
    printf 'legacy main skill\n' >"$run_dir/skills/nvim-mcp/SKILL.md"
    "$bin" skills install --dir "$run_dir/skills" >install.txt
    # 12 bundled skills plus the pre-existing legacy nvim-mcp directory (verified below).
    test "$(find "$run_dir/skills" -mindepth 1 -maxdepth 1 -type d | wc -l | tr -d ' ')" -eq 13
    test "$(cat "$run_dir/skills/nvim-mcp/SKILL.md")" = "legacy main skill"
    for name in "${names[@]}"; do
      test -s "$run_dir/skills/$name/SKILL.md"
    done
    python3 - "$run_dir/skills" "${names[@]}" <<'PYEOF'
import json
import sys

root = sys.argv[1]
for name in sys.argv[2:]:
    with open(f"{root}/{name}/.nvim-pilot-skill.json", encoding="utf-8") as fh:
        manifest = json.load(fh)
    assert manifest["skill"] == name
    assert manifest["format"] == "nvim-pilot-skill-manifest/v1"
    assert isinstance(manifest["git_sha"], str) and manifest["git_sha"]
    assert len(manifest["content_digest"]) == 64
    assert manifest["files_complete"] is True
    assert len(manifest["files"]["SKILL.md"]) == 64
PYEOF
    test -s "$run_dir/skills/nvim-debug/references/symptoms.md"
    test -s "$run_dir/skills/nvim-debug/references/treesitter-probes.md"
    test -s "$run_dir/skills/nvim-debug/references/live-debug.md"
    test -s "$run_dir/skills/nvim-debug/references/lua-runtime-debug.md"
    test -s "$run_dir/skills/nvim-plugin-dev/references/live-debug.md"
    test -s "$run_dir/skills/nvim-plugin-dev/references/lua-runtime-debug.md"
    test -s "$run_dir/skills/nvim-config-fix/references/lua-runtime-debug.md"
    test -s "$run_dir/skills/nvim-performance/references/lua-runtime-debug.md"
    test -s "$run_dir/skills/nvim-lsp-debug/references/lua-runtime-debug.md"
    test -s "$run_dir/skills/nvim-pilot/references/connection-safety.md"
    test -s "$run_dir/skills/nvim-theme-dev/references/ui-automation.md"
    test -s "$run_dir/skills/nvim-theme-dev/references/connection-operations.md"
    test -s "$run_dir/skills/nvim-forge/references/cli.md"
    test -s "$run_dir/skills/nvim-forge/references/composition.md"
    test -s "$run_dir/skills/nvim-forge/references/mcp-integration.md"
    test -s "$run_dir/skills/nvim-chaos-test/references/capabilities.md"
    test -s "$run_dir/skills/nvim-chaos-test/references/seven-layers.md"
    test -s "$run_dir/skills/nvim-chaos-test/references/templates.md"
    test -s "$run_dir/skills/nvim-chaos-test/references/evidence.md"
    test -s "$run_dir/skills/nvim-chaos-test/references/regression.md"
    for rel in \
      nvim-plugin-dev/references/exploration.md \
      nvim-plugin-dev/references/ui-testing.md \
      nvim-plugin-dev/references/mini-test.md \
      nvim-plugin-dev/references/regression.md \
      nvim-plugin-dev/templates/minimal_init.lua \
      nvim-plugin-dev/templates/test_plugin.lua \
      nvim-plugin-dev/templates/test_ui.lua; do
      test -s "$run_dir/skills/$rel"
      cmp -s "$repo_root/skills/$rel" "$run_dir/skills/$rel"
    done

    "$bin" skills install --dir "$run_dir/skills" --dry-run >reinstall.txt
    grep -q "0 create" reinstall.txt
    if "$bin" skills install nvim-mcp --dir "$run_dir/skills" >oldname.txt 2>&1; then
      say "expected legacy skill name query to fail" >&2
      exit 1
    fi

    printf 'changed\n' >"$run_dir/skills/nvim-pilot/SKILL.md"
    if "$bin" skills install --dir "$run_dir/skills" >conflict.txt 2>&1; then
      say "expected the conflicting install to fail" >&2
      exit 1
    fi
    test "$(cat "$run_dir/skills/nvim-pilot/SKILL.md")" = "changed"

    "$bin" skills install --dir "$run_dir/skills" --force >force.txt
    grep -q "^name: nvim-pilot$" "$run_dir/skills/nvim-pilot/SKILL.md"

    # The Lua skill checks legitimately run Neovim; restore the real PATH.
    export PATH="$saved_path"
    python3 "$repo_root/tests/skills_lua.py" "$run_dir/skills"

    say "offline list/install checks verified for $label"
  )
}

say "== cargo package --list =="
cargo package --list --allow-dirty >"$work/package-list.txt"
for file in "${expected[@]}"; do
  if ! grep -qxF "$file" "$work/package-list.txt"; then
    say "missing from package: $file" >&2
    exit 1
  fi
done
say "package list contains ${#expected[@]} required files"
if grep -q '^vendor/' "$work/package-list.txt"; then
  say "unexpected vendor path in package list" >&2
  exit 1
fi
if grep -q 'nvim-mcp/' "$work/package-list.txt"; then
  say "unexpected legacy skill path in package list" >&2
  exit 1
fi

say "== build from the package with --offline =="
cargo package --allow-dirty --no-verify --target-dir "$work/package-target" >/dev/null
tar -xzf "$work/package-target/package/nvim-pilot-$version.crate" -C "$work"
export CARGO_TARGET_DIR="$work/target"
export GIT_COMMIT_SHA="$commit"
export GIT_DIRTY=false
(
  cd "$work/nvim-pilot-$version"
  cargo build --release --locked --offline
)
say "== unpacked crate tests outside the source tree =="
(
  cd "$work/nvim-pilot-$version"
  cargo test --release --locked --lib -- --show-output server::debug::artifacts server::debug::agent_tty neovim::ui
)

say "== cargo binary =="
check_binary "$CARGO_TARGET_DIR/release/nvim-pilot" cargo

if command -v nix >/dev/null 2>&1; then
  say "== nix build =="
  nix_bin="$(nix build --no-link --print-out-paths .#nvim-pilot)/bin/nvim-pilot"
  test -x "$nix_bin"
  check_binary "$nix_bin" nix
  say "nix binary verified"
else
  say "nix not found; Nix binary skipped (record as unverified)"
fi

say "check-skills-package: OK"
