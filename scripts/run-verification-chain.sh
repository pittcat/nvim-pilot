#!/usr/bin/env bash
# Full local verification chain with bounded concurrency.
# Mirrors the manual long chain: tool checks, fmt/clippy, joint verification,
# skills targets, static/packaging checks, Cockpit CP matrix and validation.
set -euo pipefail
cd "$(dirname "$0")/.."
unset TMUX TMUX_TMPDIR

jobs_arg="${NVIM_PILOT_JOBS:-}"
platform=""
mode="pr"
out_dir="cockpit-evidence"
candidate_commit=""
neovim_version=""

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
    --platform)
      [ "$#" -ge 2 ] || { echo "--platform requires macos or linux" >&2; exit 2; }
      platform="$2"
      shift 2
      ;;
    --platform=*)
      platform="${1#--platform=}"
      shift
      ;;
    --mode)
      [ "$#" -ge 2 ] || { echo "--mode requires pr, nightly or release" >&2; exit 2; }
      mode="$2"
      shift 2
      ;;
    --mode=*)
      mode="${1#--mode=}"
      shift
      ;;
    --out-dir)
      [ "$#" -ge 2 ] || { echo "--out-dir requires a path" >&2; exit 2; }
      out_dir="$2"
      shift 2
      ;;
    --out-dir=*)
      out_dir="${1#--out-dir=}"
      shift
      ;;
    --candidate-commit)
      [ "$#" -ge 2 ] || { echo "--candidate-commit requires a commit" >&2; exit 2; }
      candidate_commit="$2"
      shift 2
      ;;
    --candidate-commit=*)
      candidate_commit="${1#--candidate-commit=}"
      shift
      ;;
    --neovim-version)
      [ "$#" -ge 2 ] || { echo "--neovim-version requires a version" >&2; exit 2; }
      neovim_version="$2"
      shift 2
      ;;
    --neovim-version=*)
      neovim_version="${1#--neovim-version=}"
      shift
      ;;
    -h|--help)
      echo "usage: bash scripts/run-verification-chain.sh [--jobs N] [--platform macos|linux] [--mode pr|nightly|release] [--out-dir DIR] [--candidate-commit SHA] [--neovim-version V]"
      exit 0
      ;;
    *)
      echo "unknown argument: $1" >&2
      exit 2
      ;;
  esac
done

if [ -z "$platform" ]; then
  case "$(uname -s)" in
    Darwin) platform="macos" ;;
    Linux) platform="linux" ;;
    *) echo "unsupported platform: $(uname -s)" >&2; exit 2 ;;
  esac
fi
case "$platform" in
  macos|linux) ;;
  *) echo "--platform must be macos or linux: $platform" >&2; exit 2 ;;
esac
case "$mode" in
  pr|nightly|release) ;;
  *) echo "--mode must be pr, nightly or release: $mode" >&2; exit 2 ;;
esac

for tool in nvim lx uv python3 cargo git cargo-nextest; do
  command -v "$tool" || { echo "Missing required tool: $tool" >&2; exit 1; }
done

pool_jobs="$(python3 - "$jobs_arg" <<'PY'
import os
import sys

raw = sys.argv[1] if len(sys.argv) > 1 else ""
if not raw.strip():
    raw = os.environ.get("NVIM_PILOT_JOBS", "")
if raw.strip():
    try:
        value = int(raw)
    except ValueError:
        raise SystemExit(f"NVIM_PILOT_JOBS/--jobs must be a positive integer: {raw!r}")
    if value < 1:
        raise SystemExit(f"NVIM_PILOT_JOBS/--jobs must be >= 1: {value}")
    print(value)
else:
    cpu = os.cpu_count() or 2
    print(min(4, max(1, cpu // 2)))
PY
)"

if [ -z "$candidate_commit" ]; then
  candidate_commit="$(git rev-parse HEAD)"
fi
if [ -z "$candidate_commit" ] || [ "$candidate_commit" = "unknown" ]; then
  echo "cannot determine candidate commit" >&2
  exit 1
fi
if [ -z "$neovim_version" ]; then
  neovim_version="$(nvim --version | sed -n '1p' | sed -n 's/.*\([0-9][0-9]*\.[0-9][0-9]*\.[0-9][0-9]*\).*/\1/p')"
fi
out_dir="$(python3 -c 'import os, sys; print(os.path.abspath(sys.argv[1]))' "$out_dir")"

nvim_version_line="$(nvim --version | sed -n '1p')"
nextest_version_line="$(cargo nextest --version | sed -n '1p')"
python_version_line="$(python3 --version 2>&1 | sed -n '1p')"
uv_version_line="$(uv --version 2>&1 | sed -n '1p')"
cargo_version_line="$(cargo --version)"
rustc_version_line="$(rustc --version)"
git_version_line="$(git --version)"
lx_version_line="$(lx --version 2>&1 | sed -n '1p')"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
mkdir -p "$CARGO_TARGET_DIR"
CARGO_TARGET_DIR="$(cd "$CARGO_TARGET_DIR" && pwd)"
export CARGO_TARGET_DIR
export NVIM_PILOT_BIN="$CARGO_TARGET_DIR/debug/nvim-pilot"
export PATH="$CARGO_TARGET_DIR/debug:$PATH"
export NVIM_PILOT_FORGE_DIR="$PWD/forge"

python3 - "$work/pre-state.json" "$PWD" "$out_dir" <<'PY'
import json
import os
import subprocess
import sys

state_path, _repo_root, _out_dir = sys.argv[1], sys.argv[2], sys.argv[3]
tmp_entries = sorted(
    name for name in os.listdir("/tmp") if name.startswith(("cp-", "cpxdg-"))
)
procs = []
proc = subprocess.run(["ps", "-axo", "pid=,args="], text=True, capture_output=True)
own = {os.getpid(), os.getppid()}
for line in (proc.stdout or "").splitlines():
    stripped = line.strip()
    if not stripped:
        continue
    parts = stripped.split(None, 1)
    if len(parts) < 2 or not parts[0].isdigit():
        continue
    pid = int(parts[0])
    args = parts[1]
    if pid in own or "ps -axo" in args or "run-verification-chain.sh" in args:
        continue
    if "nvim" in args or "cargo" in args:
        procs.append({"pid": pid, "args": args})
with open(state_path, "w", encoding="utf-8") as handle:
    json.dump({"tmp": tmp_entries, "procs": procs}, handle)
PY

stage0_duration=0
stage0_status=0
stage12_duration=0
joint_status=0
stage3_cp_duration=0
stage3_cp_status=0
stage3_checks_duration=0
stage3_checks_status=0
validate_status=0
residual_status=0
digest_status=0
bin_digest_stage2=""
bin_digest_final=""
stage3_skipped=0
stage4_skipped=0

sha256_file() {
  python3 -c 'import hashlib, sys; print(hashlib.sha256(open(sys.argv[1], "rb").read()).hexdigest())' "$1"
}

print_summary() {
  local overall="$1"
  echo "===== verification chain summary ====="
  echo "candidate_commit=$candidate_commit"
  echo "platform=$platform"
  echo "mode=$mode"
  echo "jobs=$pool_jobs"
  echo "out_dir=$out_dir"
  echo "nvim=$nvim_version_line"
  echo "cargo-nextest=$nextest_version_line"
  echo "python=$python_version_line"
  echo "uv=$uv_version_line"
  echo "cargo=$cargo_version_line"
  echo "rustc=$rustc_version_line"
  echo "git=$git_version_line"
  echo "lx=$lx_version_line"
  echo "stage0_fmt_clippy: status=$stage0_status duration_s=$stage0_duration"
  echo "stage12_joint: status=$joint_status duration_s=$stage12_duration"
  echo "binary_digest_stage2=$bin_digest_stage2"
  echo "binary_digest_final=$bin_digest_final"
  if [ "$stage3_skipped" -eq 1 ]; then
    echo "stage3_cp_matrix: SKIPPED"
    echo "stage3_checks: SKIPPED"
  else
    echo "stage3_cp_matrix: status=$stage3_cp_status duration_s=$stage3_cp_duration"
    echo "stage3_checks: status=$stage3_checks_status duration_s=$stage3_checks_duration"
  fi
  if [ "$stage4_skipped" -eq 1 ]; then
    echo "stage4_validate_residual: SKIPPED"
  else
    echo "stage4_validate: status=$validate_status"
    echo "stage4_residual: status=$residual_status"
    echo "stage4_binary_digest: status=$digest_status"
  fi
  echo "overall_status=$overall"
}

# Stage 0: serial tool/format/lint checks before any build or test stage.
stage0_start=$SECONDS
cargo fmt --check || stage0_status=$?
if [ "$stage0_status" -eq 0 ]; then
  cargo clippy --locked --all-targets --all-features -- -D warnings || stage0_status=$?
fi
stage0_duration=$((SECONDS - stage0_start))
if [ "$stage0_status" -ne 0 ]; then
  stage3_skipped=1
  stage4_skipped=1
  print_summary "$stage0_status"
  exit "$stage0_status"
fi

# Stage 1+2: single build/precompile, then bounded parallel joint verification.
stage12_start=$SECONDS
bash scripts/test-plugin-development.sh --jobs "$pool_jobs" || joint_status=$?
stage12_duration=$((SECONDS - stage12_start))
if [ "$joint_status" -ne 0 ]; then
  stage3_skipped=1
  stage4_skipped=1
  print_summary "$joint_status"
  exit "$joint_status"
fi
bin_digest_stage2="$(sha256_file "$NVIM_PILOT_BIN")"

# Stage 3a: isolated CP matrix (timing-sensitive) before heavy packaging builds.
stage3_cp_start=$SECONDS
python3 - "$PWD" "$work" "$out_dir" "$candidate_commit" "$mode" "$platform" "$neovim_version" "$pool_jobs" <<'PY'
import json
import os
import shlex
import sys

root, work, out_dir, candidate, mode, platform, nvim_version, jobs = (
    os.path.abspath(sys.argv[1]),
    os.path.abspath(sys.argv[2]),
    os.path.abspath(sys.argv[3]),
    sys.argv[4],
    sys.argv[5],
    sys.argv[6],
    sys.argv[7],
    sys.argv[8],
)
q = shlex.quote
cp_parts = [
    "python3",
    "tests/accept_cockpit.py",
    "--run",
    "--mode",
    q(mode),
    "--platform",
    q(platform),
    "--candidate-commit",
    q(candidate),
    "--out-dir",
    q(out_dir),
    "--jobs",
    q(jobs),
]
if nvim_version:
    cp_parts += ["--neovim-version", q(nvim_version)]
with open(os.path.join(work, "stage3-cp-jobs.json"), "w", encoding="utf-8") as handle:
    json.dump(
        [{"name": "accept:cockpit", "command": " ".join(cp_parts)}],
        handle,
    )
PY
python3 scripts/run-parallel-jobs.py --jobs "$pool_jobs" \
  --log-dir "$work/logs-cp" --spec "$work/stage3-cp-jobs.json" || stage3_cp_status=$?
stage3_cp_duration=$((SECONDS - stage3_cp_start))

# Stage 3b: skills targets plus static/packaging checks (package build is heavy).
stage3_checks_start=$SECONDS
python3 - "$work" <<'PY'
import json
import os
import shlex
import sys

work = os.path.abspath(sys.argv[1])
q = shlex.quote
plugin_dev_wrapper = (
    "import os, subprocess, sys; "
    "env = {k: v for k, v in os.environ.items() if not k.startswith('NVIM_PILOT')}; "
    "sys.exit(subprocess.call([sys.executable, 'tests/plugin_dev_eval.py'], env=env))"
)
jobs_spec = [
    {
        "name": "skills:nextest",
        "command": (
            "cargo nextest run --locked --profile joint "
            "--test skills_catalog --test skills_cli --test skills_install"
        ),
    },
    {"name": "checks:workflow", "command": "bash tests/workflow_checks.sh"},
    {"name": "checks:release", "command": "bash tests/release_checks.sh"},
    # G23 expects a clean environment without the chain's NVIM_PILOT_* exports.
    {"name": "checks:plugin_dev", "command": f"python3 -c {q(plugin_dev_wrapper)}"},
    {
        "name": "checks:skills_package",
        "command": (
            f"CARGO_TARGET_DIR={q(os.path.join(work, 'skills-package-target'))} "
            "bash scripts/check-skills-package.sh"
        ),
    },
]
with open(os.path.join(work, "stage3-check-jobs.json"), "w", encoding="utf-8") as handle:
    json.dump(jobs_spec, handle)
PY
python3 scripts/run-parallel-jobs.py --jobs "$pool_jobs" \
  --log-dir "$work/logs-checks" --spec "$work/stage3-check-jobs.json" || stage3_checks_status=$?
stage3_checks_duration=$((SECONDS - stage3_checks_start))

# Stage 4: serial report validation and residual process/temp-dir observation.
validate_out="$work/validate.json"
validate_err="$work/validate.err"
run_validate() {
  if [ -n "$neovim_version" ]; then
    python3 tests/accept_cockpit.py --validate-dir "$out_dir" --mode "$mode" \
      --platform "$platform" --candidate-commit "$candidate_commit" \
      --neovim-version "$neovim_version" --json
  else
    python3 tests/accept_cockpit.py --validate-dir "$out_dir" --mode "$mode" \
      --platform "$platform" --candidate-commit "$candidate_commit" --json
  fi
}
run_validate >"$validate_out" 2>"$validate_err" || validate_status=$?
if [ -s "$validate_out" ]; then
  cat "$validate_out"
fi
if [ -s "$validate_err" ]; then
  cat "$validate_err" >&2
fi

python3 - "$work/pre-state.json" "$PWD" "$out_dir" <<'PY' || residual_status=$?
import json
import os
import subprocess
import sys

pre_path, repo_root, out_dir = sys.argv[1], sys.argv[2], sys.argv[3]
with open(pre_path, encoding="utf-8") as handle:
    pre = json.load(handle)
pre_tmp = set(pre.get("tmp", []))
pre_procs = {(item["pid"], item["args"]) for item in pre.get("procs", [])}
current_tmp = {
    name for name in os.listdir("/tmp") if name.startswith(("cp-", "cpxdg-"))
}
new_tmp = sorted(current_tmp - pre_tmp)
proc = subprocess.run(["ps", "-axo", "pid=,args="], text=True, capture_output=True)
own = {os.getpid(), os.getppid()}
leftover_procs = []
for line in (proc.stdout or "").splitlines():
    stripped = line.strip()
    if not stripped:
        continue
    parts = stripped.split(None, 1)
    if len(parts) < 2 or not parts[0].isdigit():
        continue
    pid = int(parts[0])
    args = parts[1]
    if pid in own or "ps -axo" in args or "run-verification-chain.sh" in args:
        continue
    if (pid, args) in pre_procs:
        continue
    if ("nvim" in args or "cargo" in args) and (
        repo_root in args or out_dir in args or "/tmp/cp-" in args
    ):
        leftover_procs.append({"pid": pid, "command": args[:300]})
if new_tmp or leftover_procs:
    print("residual check failed", file=sys.stderr)
    if new_tmp:
        print("new temporary entries: " + ", ".join(new_tmp), file=sys.stderr)
    for item in leftover_procs:
        print(f"leftover process {item['pid']}: {item['command']}", file=sys.stderr)
    sys.exit(1)
print("residual check: no new cp-*/cpxdg-* temp entries and no leftover nvim/cargo processes")
PY

bin_digest_final="$(sha256_file "$NVIM_PILOT_BIN")"
if [ "$bin_digest_final" != "$bin_digest_stage2" ]; then
  echo "ERROR: candidate binary changed during stage 3-4" >&2
  echo "stage2=$bin_digest_stage2" >&2
  echo "final=$bin_digest_final" >&2
  digest_status=1
fi

overall_status=0
if [ "$stage0_status" -ne 0 ]; then
  overall_status="$stage0_status"
elif [ "$joint_status" -ne 0 ]; then
  overall_status="$joint_status"
elif [ "$stage3_cp_status" -ne 0 ]; then
  overall_status="$stage3_cp_status"
elif [ "$stage3_checks_status" -ne 0 ]; then
  overall_status="$stage3_checks_status"
elif [ "$validate_status" -ne 0 ]; then
  overall_status="$validate_status"
elif [ "$residual_status" -ne 0 ]; then
  overall_status="$residual_status"
elif [ "$digest_status" -ne 0 ]; then
  overall_status="$digest_status"
fi
print_summary "$overall_status"
exit "$overall_status"
