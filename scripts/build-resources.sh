#!/usr/bin/env bash
# Build the matching runtime resource bundle archive for a release.
# Usage: scripts/build-resources.sh [--binary PATH] [--output DIR] [--version VERSION]
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
binary="${NVIM_PILOT_BIN:-$repo_root/target/release/nvim-pilot}"
output="$repo_root/dist"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$repo_root/Cargo.toml" | head -n 1)"

while [ "$#" -gt 0 ]; do
  case "$1" in
    --binary) binary="$2"; shift 2 ;;
    --output) output="$2"; shift 2 ;;
    --version) version="$2"; shift 2 ;;
    *) printf 'usage: %s [--binary PATH] [--output DIR] [--version VERSION]\n' "$0" >&2; exit 2 ;;
  esac
done
[ -x "$binary" ] || { printf 'nvim-pilot binary not found or not executable: %s\n' "$binary" >&2; exit 1; }
[ -n "$version" ] || { printf 'cannot read version from Cargo.toml\n' >&2; exit 1; }

work="$(mktemp -d)"
cleanup() { rm -rf "$work"; }
trap cleanup EXIT

if ! find "$repo_root/.lux/5.1" -path '*rxlua@*/src/rx.lua' -print -quit 2>/dev/null | grep -q .; then
  if command -v lx >/dev/null 2>&1; then
    (cd "$repo_root" && lx sync --lua-version 5.1)
  elif command -v nix >/dev/null 2>&1; then
    (cd "$repo_root" && nix develop . --command lx sync --lua-version 5.1)
  else
    printf 'lx is required to sync rxlua into the release resource bundle\n' >&2
    exit 1
  fi
fi
if ! find "$repo_root/.lux/5.1" -path '*rxlua@*/src/rx.lua' -print -quit 2>/dev/null | grep -q .; then
  printf 'rxlua runtime is missing after lx sync; cannot build managed-capable resource bundle\n' >&2
  exit 1
fi

"$binary" resources pack --from "$repo_root" --output "$work/bundle" --json >/dev/null
if ! find "$work/bundle/.lux/5.1" -path '*rxlua@*/src/rx.lua' -print -quit 2>/dev/null | grep -q .; then
  printf 'packed resource bundle is missing bundled rxlua src/rx.lua\n' >&2
  exit 1
fi
mkdir -p "$output"
name="nvim-pilot-resources-v${version}.tar.gz"
COPYFILE_DISABLE=1 tar -czf "$output/$name" -C "$work/bundle" .
(
  cd "$output"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$name" >"$name.sha256"
  else
    shasum -a 256 "$name" >"$name.sha256"
  fi
)
printf '%s\n' "$output/$name"
