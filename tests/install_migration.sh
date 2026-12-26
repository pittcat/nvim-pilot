#!/usr/bin/env bash
# Isolated HOME tests for install.sh service lifecycle and migration docs.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
installer="$repo_root/install.sh"
work="$(mktemp -d)"
cleanup() { rm -rf "$work"; }
trap cleanup EXIT

fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }
ok() { printf 'ok - %s\n' "$*"; }

stub="$work/stubs"
mkdir -p "$stub"
cat >"$stub/uname" <<'EOF'
#!/bin/sh
if [ "${1:-}" = "-s" ]; then
  printf '%s\n' "${STUB_UNAME:-Linux}"
else
  /usr/bin/uname "$@"
fi
EOF
cat >"$stub/lsof" <<'EOF'
#!/bin/sh
[ -n "${STUB_PIDS_FILE:-}" ] && [ -s "$STUB_PIDS_FILE" ] || exit 1
cat "$STUB_PIDS_FILE"
EOF
cat >"$stub/curl" <<'EOF'
#!/bin/sh
printf '{"name":"stub"}\n'
exit 0
EOF
cat >"$stub/sleep" <<'EOF'
#!/bin/sh
exit 0
EOF
cat >"$stub/systemctl" <<'EOF'
#!/bin/sh
printf 'systemctl %s\n' "$*" >>"${STUB_LOG:?}"
svc=""
for arg in "$@"; do svc="$arg"; done
state="${STUB_STATE:?}"
case "$*" in
  *" is-active "*)
    [ -f "$state/active-${svc:-nvim-pilot.service}" ] && exit 0 || exit 3
    ;;
  *" stop "*)
    rm -f "$state/active-$svc"
    case "$svc" in
      nvim-pilot.service)
        : >"${STUB_PIDS_FILE:?}"
        ;;
      nvim-mcp.service)
        printf 'ERROR: installer stopped the old nvim-mcp service\n' >&2
        exit 99
        ;;
    esac
    ;;
  *" disable "*)
    rm -f "$state/active-$svc"
    ;;
  *" enable "*|*" restart "*)
    touch "$state/active-$svc"
    ;;
esac
exit 0
EOF
cat >"$stub/launchctl" <<'EOF'
#!/bin/sh
printf 'launchctl %s\n' "$*" >>"${STUB_LOG:?}"
state="${STUB_STATE:?}"
case "$1" in
  list)
    if [ -f "$state/launch-active" ]; then
      printf '%s\t0\tcom.github.pittcat.nvim-pilot\n' "$$"
    fi
    ;;
  load)
    touch "$state/launch-active"
    ;;
  unload|bootout|stop)
    rm -f "$state/launch-active"
    if [ "$1" = "stop" ] || [ "$1" = "unload" ]; then
      : >"${STUB_PIDS_FILE:?}"
    fi
    ;;
  start)
    touch "$state/launch-active"
    ;;
esac
exit 0
EOF
chmod +x "$stub"/*

make_fake_binary() {
  local path="$1"
  cat >"$path" <<'EOF'
#!/bin/sh
if [ "${1:-}" = "--version" ]; then
  printf '0.8.0-rc.1 (sha:"stub", build_time:"2026-12-22T00:00:00Z")\n'
  exit 0
fi
exit 0
EOF
  chmod +x "$path"
}

new_home() {
  local home="$1"
  mkdir -p "$home/bin" "$home/state"
  make_fake_binary "$home/bin/nvim-pilot"
}

reset_stubs() {
  local home="$1"
  rm -f "$home/state"/*
  : >"$home/log"
  : >"$home/pids"
}

# --- 1. Fresh systemd install, stop, uninstall -----------------------------
home="$work/home-systemd"
new_home "$home"
reset_stubs "$home"
PATH="$stub:$PATH" HOME="$home" STUB_STATE="$home/state" STUB_LOG="$home/log" \
  STUB_PIDS_FILE="$home/pids" STUB_ACTIVE_SERVICE="" \
  bash "$installer" --binary "$home/bin/nvim-pilot" --port 18080 \
  >"$home/install.out" 2>"$home/install.err" \
  || { cat "$home/install.out" "$home/install.err" >&2; fail "fresh systemd install failed"; }
unit="$home/.config/systemd/user/nvim-pilot.service"
[ -f "$unit" ] || fail "systemd unit not created"
grep -q '^ExecStart=.*/nvim-pilot --http-port 18080' "$unit" || fail "unit ExecStart missing nvim-pilot"
grep -q 'Environment="NVIM_PILOT_HTTP_PORT=18080"' "$unit" || fail "unit lacks NVIM_PILOT_HTTP_PORT"
if grep -q 'nvim-mcp\|NVIM_MCP' "$unit"; then fail "unit contains old identifiers"; fi
[ -d "$home/.local/share/nvim-pilot/logs" ] || fail "new data directory missing"
[ -f "$home/.local/bin/nvim-pilot" ] || fail "new binary not installed"
grep -q "systemctl --user enable nvim-pilot.service" "$home/log" || fail "new service not enabled"
if grep -q 'nvim-mcp' "$home/log"; then fail "fresh install touched nvim-mcp"; fi
grep -q "nvim-pilot service status" "$home/install.out" || fail "print_info lacks service status hint"
grep -q "nvim-pilot service restart" "$home/install.out" || fail "print_info lacks service restart hint"
ok "fresh install creates only new systemd service"

printf 'n\n' | PATH="$stub:$PATH" HOME="$home" STUB_STATE="$home/state" \
  STUB_LOG="$home/log" STUB_PIDS_FILE="$home/pids" STUB_ACTIVE_SERVICE="" \
  bash "$installer" --uninstall >"$home/uninstall.out" 2>"$home/uninstall.err" \
  || { cat "$home/uninstall.out" "$home/uninstall.err" >&2; fail "uninstall failed"; }
[ ! -f "$unit" ] || fail "uninstall did not remove new unit"
[ ! -f "$home/.local/bin/nvim-pilot" ] || fail "uninstall did not remove new binary"
[ -d "$home/.local/share/nvim-pilot" ] || fail "declining data deletion removed data"
ok "uninstall removes only the selected new artifacts"

# --- 2. Own service occupying the port is stopped and restarted ------------
home="$work/home-own-port"
new_home "$home"
reset_stubs "$home"
printf '4242\n' >"$home/pids"
touch "$home/state/active-nvim-pilot.service"
PATH="$stub:$PATH" HOME="$home" STUB_STATE="$home/state" STUB_LOG="$home/log" \
  STUB_PIDS_FILE="$home/pids" STUB_ACTIVE_SERVICE="nvim-pilot.service" \
  bash "$installer" --binary "$home/bin/nvim-pilot" --port 18081 \
  >"$home/install.out" 2>"$home/install.err" \
  || { cat "$home/install.out" "$home/install.err" >&2; fail "own-service port release failed"; }
grep -q "systemctl --user stop nvim-pilot.service" "$home/log" || fail "own service was not stopped"
grep -q "Port 18081 released after stopping nvim-pilot service" "$home/install.out" \
  || fail "own-service release was not reported"
ok "own service on the port is stopped before restart"

# --- 3. Unknown process on port is reported, never killed ------------------
home="$work/home-unknown-port"
new_home "$home"
reset_stubs "$home"
printf '9999\n' >"$home/pids"
touch "$home/state/active-nvim-mcp.service"
cat >"$stub/kill" <<'EOF'
#!/bin/sh
printf 'kill %s\n' "$*" >>"${STUB_LOG:?}"
exit 0
EOF
chmod +x "$stub/kill"
set +e
PATH="$stub:$PATH" HOME="$home" STUB_STATE="$home/state" STUB_LOG="$home/log" \
  STUB_PIDS_FILE="$home/pids" STUB_ACTIVE_SERVICE="" \
  bash "$installer" --binary "$home/bin/nvim-pilot" --port 18082 \
  >"$home/install.out" 2>"$home/install.err"
rc=$?
set -e
[ "$rc" -ne 0 ] || fail "install succeeded despite unknown port owner"
grep -q "does not stop unknown processes" "$home/install.out" "$home/install.err" \
  || fail "missing unknown-process guidance"
grep -q "docs/migration.md" "$home/install.out" "$home/install.err" \
  || fail "missing old-service migration guidance"
[ ! -f "$home/.config/systemd/user/nvim-pilot.service" ] \
  || fail "unit created despite port conflict"
if grep -q "kill " "$home/log"; then fail "installer invoked kill on the unknown process"; fi
if grep -q "systemctl.*nvim-mcp" "$home/log"; then fail "installer touched old nvim-mcp service"; fi
grep -q '^9999$' "$home/pids" || fail "unknown process marker was modified"
ok "unknown/old port owner is reported without being stopped"
rm -f "$stub/kill"

# --- 4. Old service, data, skill and plugin files survive migration -------
home="$work/home-survival"
new_home "$home"
reset_stubs "$home"
mkdir -p "$home/.config/systemd/user" "$home/.local/share/nvim-mcp/logs" \
  "$home/.agents/skills/nvim-mcp" "$home/.config/nvim"
printf '[Unit]\nDescription=old\n' >"$home/.config/systemd/user/nvim-mcp.service"
printf 'old log\n' >"$home/.local/share/nvim-mcp/logs/server.log"
printf 'old skill\n' >"$home/.agents/skills/nvim-mcp/SKILL.md"
printf 'old plugin\n' >"$home/.config/nvim/init.lua"
PATH="$stub:$PATH" HOME="$home" STUB_STATE="$home/state" STUB_LOG="$home/log" \
  STUB_PIDS_FILE="$home/pids" STUB_ACTIVE_SERVICE="" \
  bash "$installer" --binary "$home/bin/nvim-pilot" --port 18083 \
  >"$home/install.out" 2>"$home/install.err" \
  || { cat "$home/install.out" "$home/install.err" >&2; fail "install alongside old files failed"; }
[ -f "$home/.config/systemd/user/nvim-mcp.service" ] || fail "old unit removed"
[ -f "$home/.local/share/nvim-mcp/logs/server.log" ] || fail "old data removed"
[ -f "$home/.agents/skills/nvim-mcp/SKILL.md" ] || fail "old main skill removed"
grep -q 'old plugin' "$home/.config/nvim/init.lua" || fail "old plugin config changed"
printf 'n\n' | PATH="$stub:$PATH" HOME="$home" STUB_STATE="$home/state" \
  STUB_LOG="$home/log" STUB_PIDS_FILE="$home/pids" STUB_ACTIVE_SERVICE="" \
  bash "$installer" --uninstall >"$home/uninstall.out" 2>"$home/uninstall.err"
[ -f "$home/.config/systemd/user/nvim-mcp.service" ] || fail "uninstall removed old unit"
[ -f "$home/.local/share/nvim-mcp/logs/server.log" ] || fail "uninstall removed old data"
[ -f "$home/.agents/skills/nvim-mcp/SKILL.md" ] || fail "uninstall removed old skill"
ok "old service, data, skill and config survive new install and uninstall"

# --- 5. macOS launchd unit uses the new label and env vars only -----------
home="$work/home-launchd"
new_home "$home"
reset_stubs "$home"
PATH="$stub:$PATH" HOME="$home" STUB_UNAME="Darwin" STUB_STATE="$home/state" \
  STUB_LOG="$home/log" STUB_PIDS_FILE="$home/pids" STUB_ACTIVE_SERVICE="" \
  bash "$installer" --binary "$home/bin/nvim-pilot" --port 18084 \
  >"$home/install.out" 2>"$home/install.err" \
  || { cat "$home/install.out" "$home/install.err" >&2; fail "launchd install failed"; }
plist="$home/Library/LaunchAgents/com.github.pittcat.nvim-pilot.plist"
[ -f "$plist" ] || fail "launchd plist not created"
grep -q '<string>com.github.pittcat.nvim-pilot</string>' "$plist" || fail "plist label mismatch"
grep -q '<key>NVIM_PILOT_HTTP_PORT</key>' "$plist" || fail "plist missing NVIM_PILOT_HTTP_PORT"
grep -q 'nvim-pilot</string>' "$plist" || fail "plist binary path missing"
if grep -q 'nvim-mcp\|NVIM_MCP\|linw1995' "$plist"; then fail "plist contains old identifiers"; fi
ok "launchd plist uses new label and environment"

# --- 6. Migration guide covers required workflow and identifiers ----------
migration="$repo_root/docs/migration.md"
[ -f "$migration" ] || fail "docs/migration.md missing"
for needle in \
  "linw1995/nvim-mcp" \
  "pittcat/nvim-pilot" \
  "com.github.linw1995.nvim-mcp" \
  "com.github.pittcat.nvim-pilot" \
  "nvim-mcp.service" \
  "nvim-pilot.service" \
  "NVIM_MCP_DISABLE" \
  "NVIM_PILOT_DISABLE" \
  "require(\"nvim-pilot\")" \
  "恢复旧环境" \
  "备份" \
  "旧主 Skill"; do
  grep -qF -- "$needle" "$migration" || fail "migration guide lacks: $needle"
done
for needle in "migration" "release" "0.8.0-rc.1"; do
  grep -qF -- "$needle" "$repo_root/README.md" || fail "README lacks: $needle"
done
ok "migration guide and README document backup, switch and rollback"

# --- 7. Component source preservation (Plan 1 U1) ---------------------------
manifest="$repo_root/docs/migration/sources.json"
[ -f "$manifest" ] || fail "docs/migration/sources.json missing"
python3 -I - "$manifest" <<'PY' || fail "component manifest incomplete"
import json
import sys

data = json.load(open(sys.argv[1]))
assert data["schema_version"] == 1
components = {item["name"]: item for item in data["components"]}
for name, commit in {
    "forge": "20aade73a59af5c954611ede7a7c466f31ef8d6e",
    "cockpit": "a95bbbabdb3724644414c5d92b94bab0d9bf24ad",
}.items():
    entry = components[name]
    assert entry["source_commit"] == commit, (name, entry["source_commit"])
    assert entry["license"] == "MIT"
    assert entry["files"] and all(len(item["sha256"]) == 64 for item in entry["files"])
    paths = {item["path"] for item in entry["files"]}
    assert entry["license_source"] in paths, (name, "license missing from files")
PY
for needle in "forge" "cockpit" "sources.json" "restore" "回退路径"; do
  grep -qF -- "$needle" "$repo_root/docs/migration.md" || fail "migration guide lacks component mapping: $needle"
done
for needle in "nvim-forge" "nvim-cockpit" "MIT" "forge/LICENSE" "lua/nvim-pilot/cockpit/LICENSE"; do
  grep -qF -- "$needle" "$repo_root/NOTICE" || fail "NOTICE lacks component notice: $needle"
done
[ -f "$repo_root/forge/LICENSE" ] || fail "forge/LICENSE missing"
[ -f "$repo_root/lua/nvim-pilot/cockpit/LICENSE" ] || fail "cockpit LICENSE missing"

restore_dir="$work/restore"
bash "$repo_root/scripts/preserve-sources.sh" restore --component forge --dest "$restore_dir/forge" >"$work/restore-forge.out" \
  || fail "forge snapshot restore failed"
bash "$repo_root/scripts/preserve-sources.sh" restore --component cockpit --dest "$restore_dir/cockpit" >"$work/restore-cockpit.out" \
  || fail "cockpit snapshot restore failed"
grep -q "match manifest" "$work/restore-forge.out" || fail "forge restore did not report manifest match"
grep -q "match manifest" "$work/restore-cockpit.out" || fail "cockpit restore did not report manifest match"
ok "recorded component snapshots restore from history and match digests"

# Dirty source fixture: an untracked file that is not recorded must block the
# switch without deleting anything from the source checkout.
dirty_src="$work/dirty-source"
mkdir -p "$dirty_src"
printf 'keep me\n' >"$dirty_src/source.lua"
(
  cd "$dirty_src"
  git init -q
  git config user.email test@example.com
  git config user.name Test
  git add source.lua
  git commit -qm "fixture"
)
dirty_commit="$(git -C "$dirty_src" rev-parse HEAD)"
dirty_sha="$(python3 -I -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' "$dirty_src/source.lua")"
cat >"$work/dirty-manifest.json" <<EOF
{"schema_version":1,"components":[{"name":"fixture","source_commit":"$dirty_commit","import_prefix":"fixture/","dirty_tracked":[],"untracked":[],"files":[{"path":"source.lua","sha256":"$dirty_sha"}]}]}
EOF
printf 'unaccounted\n' >"$dirty_src/stray.txt"
if bash "$repo_root/scripts/preserve-sources.sh" check --manifest "$work/dirty-manifest.json" \
  --component fixture --source "$dirty_src" >"$work/dirty.out" 2>"$work/dirty.err"; then
  fail "unaccounted untracked file did not block the switch"
fi
grep -q "unaccounted untracked file stray.txt" "$work/dirty.err" || fail "missing unaccounted-file diagnosis"
[ -f "$dirty_src/source.lua" ] || fail "blocked check deleted a source file"
[ -f "$dirty_src/stray.txt" ] || fail "blocked check deleted the unaccounted file"
ok "unaccounted dirty files block import without deleting source files"

stray_sha="$(printf 'unaccounted\n' | python3 -I -c 'import hashlib,sys; print(hashlib.sha256(sys.stdin.buffer.read()).hexdigest())')"
cat >"$work/accounted-manifest.json" <<EOF
{"schema_version":1,"components":[{"name":"fixture","source_commit":"$dirty_commit","import_prefix":"fixture/","dirty_tracked":[],"untracked":[{"path":"stray.txt","sha256":"$stray_sha","classification":"excluded_session_state"}],"files":[{"path":"source.lua","sha256":"$dirty_sha"}]}]}
EOF
bash "$repo_root/scripts/preserve-sources.sh" check --manifest "$work/accounted-manifest.json" \
  --component fixture --source "$dirty_src" >"$work/accounted.out" || fail "classified untracked file still blocked"
grep -q "accounted: fixture untracked stray.txt" "$work/accounted.out" || fail "classified file not reported"
printf 'changed\n' >>"$dirty_src/source.lua"
if bash "$repo_root/scripts/preserve-sources.sh" check --manifest "$work/accounted-manifest.json" \
  --component fixture --source "$dirty_src" >"$work/modify.out" 2>"$work/modify.err"; then
  fail "modified tracked file did not block the switch"
fi
grep -q "differs from manifest" "$work/modify.err" || fail "missing modified-file diagnosis"
ok "classified untracked files are accounted and tracked drift is blocked"

printf '\ninstall_migration: all checks passed\n'
