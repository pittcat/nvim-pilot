#!/usr/bin/env bash
# Isolated end-to-end tests for `nvim-pilot service status` and `service restart`.
# Uses temporary HOME/state, isolated ports and stub systemctl/launchctl on PATH.
# Never operates on real user daemons or real skill directories.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

work="$(mktemp -d /tmp/npsvc.XXXXXX)"
fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }
ok() { printf 'ok - %s\n' "$*"; }

cleanup() {
  if [ -f "$work/SKILL.md.bak" ]; then
    cp "$work/SKILL.md.bak" skills/nvim-context/SKILL.md
  fi
  exec 9>&- 2>/dev/null || true
  if [ -f "$work/tracked.pids" ]; then
    while read -r pid; do
      [ -n "$pid" ] || continue
      kill -TERM "$pid" 2>/dev/null || true
    done <"$work/tracked.pids"
    sleep 0.3
    while read -r pid; do
      [ -n "$pid" ] || continue
      kill -KILL "$pid" 2>/dev/null || true
    done <"$work/tracked.pids"
  fi
  if [ "${KEEP_TMP:-0}" = "1" ]; then
    printf 'kept work dir: %s\n' "$work" >&2
  else
    rm -rf "$work"
  fi
}
trap cleanup EXIT

track_pid() { printf '%s\n' "$1" >>"$work/tracked.pids"; }

mkdir -p "$work/home/.local/bin" "$work/home/.config/systemd/user" \
  "$work/home/Library/LaunchAgents" "$work/stubs" "$work/logs" \
  "$work/skills-a" "$work/skills-b" "$work/other-state" "$work/variant-a" "$work/variant-b"
ORIG_HOME="$HOME"
export HOME="$work/home"
export WORK_DIR="$work"
export NVIM_PILOT_STATE_DIR="$work/state"
export RUST_LOG="warn"

echo "== build two real binaries A and B of same version but different sha/dirty =="
HOME="$ORIG_HOME" cargo build --quiet --bin nvim-pilot
cp target/debug/nvim-pilot "$work/variant-a/nvim-pilot"
chmod +x "$work/variant-a/nvim-pilot"

GIT_COMMIT_SHA="1111111111111111111111111111111111111111" GIT_DIRTY=true \
  HOME="$ORIG_HOME" cargo build --quiet --bin nvim-pilot
cp target/debug/nvim-pilot "$work/variant-b/nvim-pilot"
chmod +x "$work/variant-b/nvim-pilot"
# Build C with an older/different bundled nvim-context skill content.
mkdir -p "$work/variant-c"
cp skills/nvim-context/SKILL.md "$work/SKILL.md.bak"
printf '\n<!-- old catalog revision -->\n' >> skills/nvim-context/SKILL.md
GIT_COMMIT_SHA="2222222222222222222222222222222222222222" HOME="$ORIG_HOME" cargo build --quiet --bin nvim-pilot
cp target/debug/nvim-pilot "$work/variant-c/nvim-pilot"
chmod +x "$work/variant-c/nvim-pilot"
cp "$work/SKILL.md.bak" skills/nvim-context/SKILL.md
HOME="$ORIG_HOME" cargo build --quiet --bin nvim-pilot

bin_a="$work/variant-a/nvim-pilot"
bin_b="$work/variant-b/nvim-pilot"
bin_c="$work/variant-c/nvim-pilot"
inst_bin="$work/home/.local/bin/nvim-pilot"

sha_a="$("$bin_a" --version | sed -n 's/.*sha:"\([0-9a-f]*\)".*/\1/p')"
sha_b="$("$bin_b" --version | sed -n 's/.*sha:"\([0-9a-f]*\)".*/\1/p')"
[ -n "$sha_a" ] && [ -n "$sha_b" ] && [ "$sha_a" != "$sha_b" ] || fail "variant sha not distinct: '$sha_a' vs '$sha_b'"
ok "two builds share version and differ in git_sha ($sha_a vs $sha_b)"

free_port() {
  python3 - <<'PY'
import socket
s = socket.socket()
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])
s.close()
PY
}

wait_tcp() {
  python3 - "$1" "$2" <<'PY'
import socket, sys, time
host, port = sys.argv[1], int(sys.argv[2])
deadline = time.time() + 10
while time.time() < deadline:
    try:
        with socket.create_connection((host, port), timeout=0.3):
            sys.exit(0)
    except OSError:
        time.sleep(0.05)
sys.exit(1)
PY
}

wait_for_record() {
  python3 - "$NVIM_PILOT_STATE_DIR" "$1" <<'PY'
import os, sys, time
state, pid = sys.argv[1], sys.argv[2]
path = f"{state}/services/{pid}.json"
deadline = time.time() + 10
while time.time() < deadline:
    if os.path.isfile(path) and os.path.getsize(path) > 50:
        sys.exit(0)
    time.sleep(0.05)
sys.exit(1)
PY
}

pid_alive() {
  python3 - "$1" <<'PY'
import subprocess, sys
pid = int(sys.argv[1])
out = subprocess.run(["ps", "-o", "stat=", "-p", str(pid)], capture_output=True, text=True).stdout.strip()
sys.exit(0 if out and not out.startswith("Z") else 1)
PY
}

# Stub managers (fixed identifiers only).
cat >"$work/stubs/systemctl" > /dev/null 2>&1 || true
cat >"$work/stubs/systemctl" <<'SYSTEMCTL_EOF'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$WORK_DIR/systemctl.log"
if [ "${1:-}" = "--user" ] && [ "${2:-}" = "restart" ] && [ "${3:-}" = "nvim-pilot.service" ]; then
  unit="$WORK_DIR/home/.config/systemd/user/nvim-pilot.service"
  exec_line="$(grep '^ExecStart=' "$unit" | head -1 | sed 's/^ExecStart=//')"
  old_pid="$(cat "$WORK_DIR/svc.pid" 2>/dev/null || true)"
  if [ -n "$old_pid" ]; then
    kill -TERM "$old_pid" 2>/dev/null || true
    for _ in $(seq 1 80); do
      st="$(ps -o stat= -p "$old_pid" 2>/dev/null | tr -d ' ' || true)"
      case "$st" in ""|Z*) break ;; esac
      sleep 0.05
    done
  fi
  if [ -f "$WORK_DIR/block-restart" ]; then
    exit 0
  fi
  read -r -a exec_parts <<< "$exec_line"
  nohup "${exec_parts[@]}" >>"$WORK_DIR/logs/managed-svc.log" 2>&1 &
  echo $! >"$WORK_DIR/svc.pid"
  printf '%s\n' "$!" >>"$WORK_DIR/tracked.pids"
  exit 0
fi
exit 0
SYSTEMCTL_EOF

cat >"$work/stubs/launchctl" <<'LAUNCHCTL_EOF'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$WORK_DIR/launchctl.log"
cmd="${1:-}"
label="${2:-}"
if [ "$label" != "com.github.pittcat.nvim-pilot" ]; then exit 0; fi
plist="$WORK_DIR/home/Library/LaunchAgents/com.github.pittcat.nvim-pilot.plist"
case "$cmd" in
  stop)
    if [ -f "$WORK_DIR/launch.pid" ]; then
      pid="$(cat "$WORK_DIR/launch.pid")"
      kill -TERM "$pid" 2>/dev/null || true
      for _ in $(seq 1 80); do
        st="$(ps -o stat= -p "$pid" 2>/dev/null | tr -d ' ' || true)"
        case "$st" in ""|Z*) break ;; esac
        sleep 0.05
      done
    fi
    ;;
  start)
    args_file="$WORK_DIR/launch-args"
    python3 - "$plist" "$args_file" <<'PY'
import re, sys
text = open(sys.argv[1], encoding="utf-8").read()
part = text.split("<key>ProgramArguments</key>", 1)[1].split("</array>", 1)[0]
with open(sys.argv[2], "w", encoding="utf-8") as fh:
    for s in re.findall(r"<string>(.*?)</string>", part):
        fh.write(s + "\n")
PY
    mapfile -t exec_parts <"$args_file"
    nohup "${exec_parts[@]}" >>"$WORK_DIR/logs/launch-svc.log" 2>&1 &
    echo $! >"$WORK_DIR/launch.pid"
    printf '%s\n' "$!" >>"$WORK_DIR/tracked.pids"
    ;;
esac
exit 0
LAUNCHCTL_EOF
chmod +x "$work/stubs/systemctl" "$work/stubs/launchctl"
export PATH="$work/stubs:$PATH"

# Note: macOS bash 3.2 lacks mapfile; replace with portable while-read in launchctl stub.
python3 - <<'PY'
p = __import__("os").environ["WORK_DIR"] + "/stubs/launchctl"
s = open(p).read().replace('    mapfile -t exec_parts <"$args_file"\n', '    exec_parts=()\n    while IFS= read -r line; do exec_parts+=("$line"); done <"$args_file"\n')
open(p, "w").write(s)
PY

cat >"$work/mcp_client.py" <<'PY'
import json, urllib.error, urllib.request

def rpc(port, method, params, sid=None, proto=None, timeout=30):
    payload = {"jsonrpc": "2.0", "method": method, "params": params}
    if method != "notifications/initialized":
        payload["id"] = 1
    body = json.dumps(payload).encode()
    headers = {
        "Content-Type": "application/json",
        "Accept": "application/json, text/event-stream",
    }
    if sid:
        headers["mcp-session-id"] = sid
    if proto:
        headers["mcp-protocol-version"] = proto
    req = urllib.request.Request(f"http://127.0.0.1:{port}/mcp", data=body, headers=headers, method="POST")
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8", errors="replace")
            sid_out = resp.headers.get("mcp-session-id") or sid
    except urllib.error.HTTPError as e:
        raise RuntimeError(f"HTTP {e.code}: {e.read().decode('utf-8', errors='replace')[:400]}")
    if method == "notifications/initialized":
        return None, sid_out
    data_lines = [line[5:].strip() for line in raw.splitlines() if line.startswith("data:")]
    for chunk in data_lines or [raw]:
        try:
            parsed = json.loads(chunk)
            if "result" in parsed or "error" in parsed:
                return parsed, sid_out
        except json.JSONDecodeError:
            continue
    raise RuntimeError(f"no JSON-RPC response in {raw[:300]!r}")

def init_session(port):
    res, sid = rpc(port, "initialize", {
        "protocolVersion": "2025-06-18",
        "capabilities": {},
        "clientInfo": {"name": "u6-test", "version": "1"},
    })
    proto = res.get("result", {}).get("protocolVersion", "2025-06-18")
    rpc(port, "notifications/initialized", {}, sid, proto)
    return sid, proto

def check_ready(port):
    sid, proto = init_session(port)
    res, _ = rpc(port, "tools/list", {}, sid, proto, timeout=10)
    assert "result" in res, res
    return True

def connect_nvim(port, sock):
    sid, proto = init_session(port)
    res, _ = rpc(port, "tools/call", {"name": "connect", "arguments": {"target": sock}}, sid, proto, timeout=15)
    text = res["result"]["content"][0]["text"]
    return json.loads(text)["connection_id"], sid, proto

def call_exec_lua(port, sid, proto, cid, code, timeout=30):
    res, _ = rpc(port, "tools/call", {
        "name": "exec_lua",
        "arguments": {"code": code, "format": "json", "connection_id": cid},
    }, sid, proto, timeout=timeout)
    return res["result"]
PY
# Launch a dedicated Neovim instance for in-flight exec_lua requests.
nvim_bin="${NVIM_BIN:-nvim}"
nvim_sock="$work/test-nvim.sock"
"$nvim_bin" -n -i NONE -u NONE --headless --listen "$nvim_sock" >"$work/logs/nvim.log" 2>&1 &
nvim_pid=$!
track_pid "$nvim_pid"
for _ in $(seq 1 100); do [ -S "$nvim_sock" ] && break; sleep 0.05; done
[ -S "$nvim_sock" ] || fail "test nvim socket missing"

# Skills: root A clean, root B outdated (build B catalog) and one modified file.
"$bin_a" skills install --dir "$work/skills-a" >/dev/null
"$bin_c" skills install --dir "$work/skills-b" >/dev/null
printf 'locally modified\n' >>"$work/skills-b/nvim-debug/SKILL.md"

# Managed HTTP service P1 from install path S (variant A).
cp "$bin_a" "$inst_bin.tmp" && mv -f "$inst_bin.tmp" "$inst_bin"
p1="$(free_port)"
unit="$work/home/.config/systemd/user/nvim-pilot.service"
cat >"$unit" <<UNIT_EOF
[Unit]
Description=Nvim Pilot MCP server

[Service]
Type=simple
ExecStart=$inst_bin --http-port $p1 --http-host 127.0.0.1 --connect manual
UNIT_EOF

"$work/stubs/systemctl" --user restart nvim-pilot.service
svc_pid1="$(cat "$work/svc.pid")"
track_pid "$svc_pid1"
wait_tcp 127.0.0.1 "$p1"
wait_for_record "$svc_pid1"
python3 - "$work" "$p1" <<'PY'
import sys
sys.path.insert(0, sys.argv[1])
import mcp_client
mcp_client.check_ready(int(sys.argv[2]))
PY
ok "managed HTTP service P1 started from unit on $p1"

# Coexisting HTTP service P2 from variant-b path, and a legacy process without startup record in main state dir.
p2="$(free_port)"
"$bin_b" --http-port "$p2" --http-host 127.0.0.1 --connect manual >"$work/logs/p2.log" 2>&1 &
p2_pid=$!
track_pid "$p2_pid"
wait_tcp 127.0.0.1 "$p2"
wait_for_record "$p2_pid"

pl="$(free_port)"
NVIM_PILOT_STATE_DIR="$work/other-state" "$bin_a" --http-port "$pl" --http-host 127.0.0.1 --connect manual >"$work/logs/legacy.log" 2>&1 &
legacy_pid=$!
track_pid "$legacy_pid"
wait_tcp 127.0.0.1 "$pl"

# Stdio process held open via FIFO fd.
stdio_fifo="$work/stdio.fifo"
mkfifo "$stdio_fifo"
exec 9<>"$stdio_fifo"
"$bin_a" --connect manual <"$stdio_fifo" >"$work/logs/stdio.log" 2>&1 &
stdio_pid=$!
track_pid "$stdio_pid"
wait_for_record "$stdio_pid"

# Replace S on disk with variant B via atomic rename (running P1 still has old image).
cp "$bin_b" "$inst_bin.tmp" && mv -f "$inst_bin.tmp" "$inst_bin"

status1="$("$bin_a" service status --json --state-dir "$work/state" --skills-dir "$work/skills-a" --skills-dir "$work/skills-b")"
printf '%s' "$status1" >"$work/status1.json"
python3 - "$work/status1.json" "$svc_pid1" "$p2_pid" "$legacy_pid" "$stdio_pid" "$p1" "$p2" <<'PY'
import json, sys
doc = json.load(open(sys.argv[1]))
p1_pid, p2_pid, legacy_pid, stdio_pid = map(int, sys.argv[2:6])
by_pid = {p["pid"]: p for p in doc["processes"]}
assert p1_pid in by_pid and p2_pid in by_pid and legacy_pid in by_pid, by_pid.keys()
assert stdio_pid in by_pid and by_pid[stdio_pid]["mode"] == "stdio", by_pid.get(stdio_pid)
assert by_pid[p1_pid]["mode"] == "http" and by_pid[p1_pid]["listen"] == f"127.0.0.1:{sys.argv[6]}"
assert by_pid[p1_pid]["stale_binary"] is True, by_pid[p1_pid]
assert by_pid[p2_pid]["stale_binary"] is False, by_pid[p2_pid]
assert by_pid[legacy_pid]["startup_record_verified"] is False, by_pid[legacy_pid]
assert by_pid[legacy_pid]["stale_binary"] is None, by_pid[legacy_pid]

roots = {r["root_dir"]: r for r in doc["skills"]}
ra = roots[[k for k in roots if k.endswith("skills-a")][0]]
rb = roots[[k for k in roots if k.endswith("skills-b")][0]]
sa = {s["skill"]: s for s in ra["skills"]}
sb = {s["skill"]: s for s in rb["skills"]}
assert all(v == "up_to_date" for v in {s["status"] for s in sa.values()}), sa
assert sb["nvim-context"]["status"] == "outdated", sb["nvim-context"]
assert sb["nvim-context"]["content_digest"] != sb["nvim-context"]["current_content_digest"], sb["nvim-context"]
assert sb["nvim-debug"]["status"] == "modified", sb["nvim-debug"]

raw = json.dumps(doc)
assert "control_token" not in raw and "--http-port" not in raw and "process_start_marker" in raw
for p in doc["processes"]:
    assert "command" not in p and "env" not in p and "args" not in p
PY
ok "service status merges verified processes, stale digests, legacy unknown and per-skill root statuses privately"

# Ambiguous restart without --pid refuses; legacy and stdio targets refused and survive.
if "$bin_a" service restart --manager systemd --state-dir "$work/state" --json >/dev/null 2>"$work/err.json"; then
  fail "ambiguous restart without --pid should fail"
fi
grep -q "ambiguous_target" "$work/err.json" || fail "expected ambiguous_target error: $(cat "$work/err.json")"

for target_pid in "$legacy_pid" "$stdio_pid"; do
  if "$bin_a" service restart --pid "$target_pid" --manager systemd --state-dir "$work/state" --json >/dev/null 2>"$work/err.json"; then
    fail "restart on non-target PID $target_pid should fail"
  fi
  pid_alive "$target_pid" || fail "refused process $target_pid was harmed"
done
pid_alive "$svc_pid1" || fail "P1 died during refusal tests"
ok "ambiguous, legacy unverified and stdio restart requests refused without touching processes"

# Controlled drain restart with an in-flight HTTP exec_lua call: call must finish before old process stops.
cat >"$work/slow_call.py" <<'PY'
import json, sys
sys.path.insert(0, sys.argv[1])
import mcp_client
port = int(sys.argv[2])
cid, sid, proto = mcp_client.connect_nvim(port, sys.argv[3])
res = mcp_client.call_exec_lua(port, sid, proto, cid, "vim.wait(800, function() return false end); return 77", timeout=15)
open(sys.argv[1] + "/slow_result.json", "w").write(json.dumps(res))
PY
python3 "$work/slow_call.py" "$work" "$p1" "$nvim_sock" >"$work/slow_call.out" 2>&1 &
slow_bg=$!
sleep 0.25
restarts_before=$(wc -l <"$work/systemctl.log" | tr -d ' ')

if ! restart_out="$("$bin_a" service restart --pid "$svc_pid1" --manager systemd --drain-timeout-ms 5000 --state-dir "$work/state" --json 2>"$work/restart_stderr.txt")"; then
  tail -20 "$work/logs/managed-svc.log" >&2 || true
  fail "restart_service returned nonzero"
fi
printf '%s' "$restart_out" >"$work/restart1.json"
wait "$slow_bg" || { cat "$work/slow_call.out" >&2; fail "slow_call.py failed"; }
[ -f "$work/slow_result.json" ] || { cat "$work/slow_call.out" >&2; fail "slow_result.json missing"; }
python3 - "$work/restart1.json" "$work/slow_result.json" "$svc_pid1" "$sha_b" <<'PY'
import json, sys
r = json.load(open(sys.argv[1]))
slow = json.load(open(sys.argv[2]))
assert r["status"] == "restarted" and r["ok"] is True, r
assert r["old_pid"] == int(sys.argv[3]) and r["new_pid"] != int(sys.argv[3]), r
assert r["new_build"]["git_sha"] == sys.argv[4], r
assert r["new_build"]["stale_binary"] is False, r
assert r["old_build"]["git_sha"] != r["new_build"]["git_sha"], r
assert "re-initialize" in r["client_note"], r
assert slow.get("isError") is False and slow.get("structuredContent", {}).get("result") == 77, f"slow in-flight call did not complete cleanly: {slow}"
PY
pid_alive "$stdio_pid" || fail "stdio process was killed by HTTP service restart"
pid_alive "$p2_pid" || fail "other HTTP service P2 was touched by targeted restart"
pid_alive "$legacy_pid" || fail "legacy process was touched by targeted restart"
new_svc_pid="$(cat "$work/svc.pid")"
track_pid "$new_svc_pid"
wait_tcp 127.0.0.1 "$p1"
python3 - "$work" "$p1" <<'PY'
import sys
sys.path.insert(0, sys.argv[1])
import mcp_client
mcp_client.check_ready(int(sys.argv[2]))
PY
ok "drain waited for in-flight request, manager restarted verified service, new build verified and stdio/others alive"

# Drain timeout aborts and resumes accepting; never restarts on timeout.
svc_pid2="$new_svc_pid"
slow_timeout_py="$work/slow_timeout.py"
cat >"$slow_timeout_py" <<'PY'
import sys
sys.path.insert(0, sys.argv[1])
import mcp_client
port = int(sys.argv[2])
cid, sid, proto = mcp_client.connect_nvim(port, sys.argv[3])
mcp_client.call_exec_lua(port, sid, proto, cid, "vim.wait(1800, function() return false end); return 5", timeout=15)
PY
python3 "$slow_timeout_py" "$work" "$p1" "$nvim_sock" >"$work/slow_timeout.out" 2>&1 &
to_bg=$!
sleep 0.25
restarts_log_before=$(grep -c "restart nvim-pilot.service" "$work/systemctl.log" || true)
set +e
"$bin_a" service restart --pid "$svc_pid2" --manager systemd --drain-timeout-ms 200 --state-dir "$work/state" --json >/dev/null 2>"$work/timeout_err.json"
to_rc=$?
set -e
[ "$to_rc" -ne 0 ] || fail "drain timeout restart must fail"
python3 - "$work/timeout_err.json" <<'PY'
import json, sys
text = open(sys.argv[1]).read()
start = text.index("{")
err = json.loads(text[start:])
assert err["error_type"] == "drain_timeout", err
assert err["signal_sent"] is False, err
PY
restarts_log_after=$(grep -c "restart nvim-pilot.service" "$work/systemctl.log" || true)
[ "$restarts_log_before" = "$restarts_log_after" ] || fail "manager restart invoked despite drain timeout"
wait "$to_bg" || fail "original in-flight request failed during drain timeout"
pid_alive "$svc_pid2" || fail "old service process killed on drain timeout"
python3 - "$work" "$p1" <<'PY'
import sys
sys.path.insert(0, sys.argv[1])
import mcp_client
mcp_client.check_ready(int(sys.argv[2]))
PY
ok "drain timeout resumed accepting, preserved process and skipped manager restart"

# Legacy verified record without control socket -> manual upgrade guidance, no signal, no restart.
rec_file="$work/state/services/$svc_pid2.json"
cp "$rec_file" "$rec_file.bak"
python3 - "$rec_file" <<'PY'
import json, sys
p = sys.argv[1]
d = json.load(open(p))
d["control_socket"] = None
d["control_token"] = None
open(p, "w").write(json.dumps(d))
PY
set +e
"$bin_a" service restart --pid "$svc_pid2" --manager systemd --state-dir "$work/state" --json >/dev/null 2>"$work/legacy_drain_err.json"
ld_rc=$?
set -e
[ "$ld_rc" -ne 0 ] || fail "restart without drain support must fail"
python3 - "$work/legacy_drain_err.json" <<'PY'
import json, sys
text = open(sys.argv[1]).read()
err = json.loads(text[text.index("{"):])
assert err["error_type"] == "drain_unsupported", err
assert err["manual_upgrade_required"] is True and err["signal_sent"] is False, err
PY
pid_alive "$svc_pid2" || fail "service without drain support was harmed"
cp "$rec_file.bak" "$rec_file"
ok "service without drain support returns manual upgrade guidance without signals"

# Service definition mismatch and PID/start-marker mismatch never kill target.
printf '#!/bin/sh\nexit 0\n' >"$work/other-bin"
chmod +x "$work/other-bin"
cp "$unit" "$unit.bak"
python3 - "$unit" <<'PY'
import sys
p = sys.argv[1]
s = open(p).read().replace("ExecStart=" + p.split("nvim-pilot")[0] + "", "ExecStart=")
s = open(p).read()
lines = s.splitlines()
for i, l in enumerate(lines):
    if l.startswith("ExecStart="):
        parts = l.split()
        parts[0] = "ExecStart=" + __import__("os").environ["WORK_DIR"] + "/other-bin"
        lines[i] = " ".join(parts)
open(p, "w").write("\n".join(lines) + "\n")
PY
set +e
"$bin_a" service restart --pid "$svc_pid2" --manager systemd --state-dir "$work/state" --json >/dev/null 2>"$work/def_err.json"
def_rc=$?
set -e
[ "$def_rc" -ne 0 ] || fail "definition mismatch restart must fail"
grep -q "service_definition" "$work/def_err.json" || fail "expected definition mismatch error: $(cat "$work/def_err.json")"
pid_alive "$svc_pid2" || fail "definition mismatch harmed target"
cp "$unit.bak" "$unit"

# Tamper record start marker -> PID reuse suspicion, restart refused, process unharmed.
cp "$rec_file" "$rec_file.bak2"
python3 - "$rec_file" <<'PY'
import json, sys
p = sys.argv[1]
d = json.load(open(p))
d["process_start_marker"] = "tampered-marker"
open(p, "w").write(json.dumps(d))
PY
set +e
"$bin_a" service restart --pid "$svc_pid2" --manager systemd --state-dir "$work/state" --json >/dev/null 2>"$work/reuse_err.json"
reuse_rc=$?
set -e
[ "$reuse_rc" -ne 0 ] || fail "mismatched process_start_marker restart must fail"
pid_alive "$svc_pid2" || fail "PID/start-marker mismatch harmed target"
cp "$rec_file.bak2" "$rec_file"
ok "definition mismatch and start-marker mismatch refuse without harming target"

# Manager restart returns but replacement never starts -> actionable error, no collateral kill.
touch "$work/block-restart"
set +e
"$bin_a" service restart --pid "$svc_pid2" --manager systemd --drain-timeout-ms 2000 --verify-timeout-ms 1500 --state-dir "$work/state" --json >/dev/null 2>"$work/vfail_err.json"
vf_rc=$?
set -e
rm -f "$work/block-restart"
[ "$vf_rc" -ne 0 ] || fail "failed replacement start must return error"
python3 - "$work/vfail_err.json" <<'PY'
import json, sys
text = open(sys.argv[1]).read()
err = json.loads(text[text.index("{"):])
assert err["error_type"] == "restart_verify_failed", err
assert err.get("actionable_guidance"), err
PY
pid_alive "$stdio_pid" || fail "stdio process harmed by failed replacement start"
pid_alive "$p2_pid" || fail "other HTTP process harmed by failed replacement start"
ok "replacement start failure returns actionable error and leaves unrelated processes alive"

# launchd manager path on a fresh unit/plist service.
cp "$bin_a" "$inst_bin.tmp" && mv -f "$inst_bin.tmp" "$inst_bin"
pl_port="$(free_port)"
plist="$work/home/Library/LaunchAgents/com.github.pittcat.nvim-pilot.plist"
cat >"$plist" <<PLIST_EOF
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.github.pittcat.nvim-pilot</string>
    <key>ProgramArguments</key>
    <array>
        <string>$inst_bin</string>
        <string>--http-port</string>
        <string>$pl_port</string>
        <string>--http-host</string>
        <string>127.0.0.1</string>
        <string>--connect</string>
        <string>manual</string>
    </array>
</dict>
</plist>
PLIST_EOF

# Start initial launchd service process manually (records PID in launch.pid for stub).
"$inst_bin" --http-port "$pl_port" --http-host 127.0.0.1 --connect manual >>"$work/logs/launch-initial.log" 2>&1 &
lpid_init=$!
echo "$lpid_init" >"$work/launch.pid"
track_pid "$lpid_init"
wait_tcp 127.0.0.1 "$pl_port"
wait_for_record "$lpid_init"

# Replace installed binary with variant B so restart must land on new build.
cp "$bin_b" "$inst_bin.tmp" && mv -f "$inst_bin.tmp" "$inst_bin"

launch_out="$("$bin_a" service restart --pid "$lpid_init" --manager launchd --state-dir "$work/state" --json)"
printf '%s' "$launch_out" >"$work/launch_restart.json"
python3 - "$work/launch_restart.json" "$lpid_init" "$sha_b" "$pl_port" <<'PY'
import json, sys
r = json.load(open(sys.argv[1]))
assert r["status"] == "restarted" and r["manager"] == "launchd", r
assert r["new_pid"] != int(sys.argv[2]), r
assert r["new_build"]["git_sha"] == sys.argv[3], r
assert r["listen"] == f"127.0.0.1:{sys.argv[4]}", r
PY
grep -q "stop com.github.pittcat.nvim-pilot" "$work/launchctl.log" || fail "launchctl stop label missing"
grep -q "start com.github.pittcat.nvim-pilot" "$work/launchctl.log" || fail "launchctl start label missing"
python3 - "$work" "$pl_port" <<'PY'
import sys
sys.path.insert(0, sys.argv[1])
import mcp_client
mcp_client.check_ready(int(sys.argv[2]))
PY
ok "launchd controlled drain restart verified new PID, build and listen address"

printf '\nservice_status: all checks passed\n'
