#!/usr/bin/env bash
# Run the same candidate through generation, managed editing and clean verification.
set -euo pipefail
cd "$(dirname "$0")/.."
unset TMUX TMUX_TMPDIR
for tool in nvim lx uv python3 cargo git; do
  command -v "$tool" || { echo "Missing required tool: $tool" >&2; exit 1; }
done
nvim --version | sed -n '1p'
nvim --clean --headless -i NONE -n -c 'if !has("nvim-0.13") | cquit 1 | endif' -c 'qa!'
lx --version
uv --version
work="$(mktemp -d)"
trap 'rm -r "$work"' EXIT
CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
mkdir -p "$CARGO_TARGET_DIR"
CARGO_TARGET_DIR="$(cd "$CARGO_TARGET_DIR" && pwd)"
export CARGO_TARGET_DIR
export NVIM_PILOT_BIN="$CARGO_TARGET_DIR/debug/nvim-pilot"
export PATH="$CARGO_TARGET_DIR/debug:$PATH"
export NVIM_PILOT_FORGE_DIR="$PWD/forge"
cargo build --locked --bin nvim-pilot
"$NVIM_PILOT_BIN" --version
(
  cd forge
  uv lock --check
  uv run --locked pytest -q tests/templates/test_cockpit.py tests/e2e/test_pilot.py \
    tests/integration/test_scaffold_basic.py --junitxml="$work/forge.xml"
)
python3 forge/.github/scripts/check_junit.py "$work/forge.xml"
for suite in all smoke; do
  nvim --headless --clean -u tests/cockpit/minimal_init.lua \
    -l tests/cockpit/scripts/test.lua --suite "$suite"
done
cargo test --locked --test forge_cli --test forge_mcp --test cockpit_iteration \
  --test sandbox_lifecycle --test resources_cli --test debug_trace_record -- --test-threads=1
python3 tests/accept_cockpit.py --self-test
python3 tests/accept_trace_viewer.py --all
