#!/usr/bin/env bash
# Run the same candidate through generation, managed editing and clean verification.
# The candidate is built once, test binaries are precompiled once, and
# independent jobs run in a bounded concurrency pool with preserved logs/exit codes.
set -euo pipefail
cd "$(dirname "$0")/.."
unset TMUX TMUX_TMPDIR

jobs_arg="${NVIM_PILOT_JOBS:-}"
while [ "$#" -gt 0 ]; do
  case "$1" in
    --jobs)
      [ "$#" -ge 2 ] || { echo "usage: $0 [--jobs N]" >&2; exit 2; }
      jobs_arg="$2"
      shift 2
      ;;
    --jobs=*)
      jobs_arg="${1#--jobs=}"
      shift
      ;;
    -h|--help)
      echo "usage: bash scripts/test-plugin-development.sh [--jobs N]"
      exit 0
      ;;
    *)
      echo "unknown argument: $1" >&2
      exit 2
      ;;
  esac
done

for tool in nvim lx uv python3 cargo git cargo-nextest; do
  command -v "$tool" || { echo "Missing required tool: $tool" >&2; exit 1; }
done
python3 - <<'PY'
import re
import subprocess
import sys

proc = subprocess.run(["cargo", "nextest", "--version"], text=True, capture_output=True)
first = (proc.stdout or "").splitlines()[:1]
if proc.returncode != 0 or not first:
    sys.stderr.write("cargo nextest --version failed\n" + (proc.stderr or ""))
    sys.exit(1)
match = re.search(r"(\d+)\.(\d+)\.(\d+)", first[0])
if not match:
    sys.stderr.write(f"unexpected cargo-nextest version output: {first[0]!r}\n")
    sys.exit(1)
version = tuple(int(part) for part in match.groups())
minimum = (0, 9, 140)
if version < minimum:
    sys.stderr.write(
        "cargo-nextest %s is older than required %s\n"
        % (".".join(map(str, version)), ".".join(map(str, minimum)))
    )
    sys.exit(1)
print("cargo-nextest " + ".".join(map(str, version)))
PY
echo "candidate commit: $(git rev-parse HEAD)"
echo "platform: $(uname -s | tr '[:upper:]' '[:lower:]')"
nvim --version | sed -n '1p'
nvim --clean --headless -i NONE -n -c 'if !has("nvim-0.13") | cquit 1 | endif' -c 'qa!'
lx --version
uv --version

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
mkdir -p "$CARGO_TARGET_DIR"
CARGO_TARGET_DIR="$(cd "$CARGO_TARGET_DIR" && pwd)"
export CARGO_TARGET_DIR
export NVIM_PILOT_BIN="$CARGO_TARGET_DIR/debug/nvim-pilot"
export PATH="$CARGO_TARGET_DIR/debug:$PATH"
export NVIM_PILOT_FORGE_DIR="$PWD/forge"

sha256_file() {
  python3 -c 'import hashlib, sys; print(hashlib.sha256(open(sys.argv[1], "rb").read()).hexdigest())' "$1"
}

# Stage 1: build the candidate and precompile every test binary once.
cargo build --locked --bin nvim-pilot
"$NVIM_PILOT_BIN" --version
cargo nextest list --locked --tests --message-format json >"$work/nextest-list.json"
python3 - "$work/nextest-list.json" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    data = json.load(handle)
if not isinstance(data, dict) or not isinstance(data.get("rust-suites"), dict):
    raise SystemExit("nextest list did not produce rust-suites metadata")
PY
bin_digest_before="$(sha256_file "$NVIM_PILOT_BIN")"

# Stage 2: bounded parallel pool of independent joint verification jobs.
python3 - "$PWD" "$work" "$work/jobs.json" <<'PY'
import json
import os
import shlex
import sys

root = os.path.abspath(sys.argv[1])
work = os.path.abspath(sys.argv[2])
spec_path = sys.argv[3]
forge_root = os.path.join(root, "forge")
junit_xml = os.path.join(work, "forge.xml")
check_junit = os.path.join(root, "forge/.github/scripts/check_junit.py")
q = shlex.quote
jobs = [
    {
        "name": "joint:rust",
        "command": (
            "cargo nextest run --locked --profile joint "
            "--test forge_cli --test forge_mcp --test cockpit_iteration "
            "--test sandbox_lifecycle --test resources_cli --test debug_trace_record"
        ),
    },
    {
        "name": "joint:forge",
        "command": (
            f"(cd {q(forge_root)} && uv lock --check && "
            "uv run --locked pytest -q tests/templates/test_cockpit.py "
            "tests/e2e/test_pilot.py tests/integration/test_scaffold_basic.py "
            f"--junitxml={q(junit_xml)}) && python3 {q(check_junit)} {q(junit_xml)}"
        ),
    },
    {
        "name": "joint:native_all",
        "command": (
            "nvim --headless --clean -u tests/cockpit/minimal_init.lua "
            "-l tests/cockpit/scripts/test.lua --suite all"
        ),
    },
    {
        "name": "joint:native_smoke",
        "command": (
            "nvim --headless --clean -u tests/cockpit/minimal_init.lua "
            "-l tests/cockpit/scripts/test.lua --suite smoke"
        ),
    },
    {
        "name": "joint:evidence_self",
        "command": "python3 tests/accept_cockpit.py --self-test",
    },
    {
        "name": "joint:trace_viewer",
        "command": "python3 tests/accept_trace_viewer.py --all",
    },
]
with open(spec_path, "w", encoding="utf-8") as handle:
    json.dump(jobs, handle)
PY
pool_status=0
if [ -n "$jobs_arg" ]; then
  python3 scripts/run-parallel-jobs.py --jobs "$jobs_arg" \
    --log-dir "$work/logs" --spec "$work/jobs.json" || pool_status=$?
else
  python3 scripts/run-parallel-jobs.py \
    --log-dir "$work/logs" --spec "$work/jobs.json" || pool_status=$?
fi

digest_status=0
bin_digest_after="$(sha256_file "$NVIM_PILOT_BIN")"
if [ "$bin_digest_before" != "$bin_digest_after" ]; then
  echo "ERROR: candidate binary changed during the test stages" >&2
  echo "before=$bin_digest_before" >&2
  echo "after=$bin_digest_after" >&2
  digest_status=1
fi
if [ "$pool_status" -ne 0 ]; then
  exit "$pool_status"
fi
exit "$digest_status"
