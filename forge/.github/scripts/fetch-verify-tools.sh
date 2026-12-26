#!/usr/bin/env bash
# Fetch pinned plugin-manager and morph.nvim fixtures for verification tests.
set -euo pipefail

LAZY_NVIM_REPO="${LAZY_NVIM_REPO:-https://github.com/folke/lazy.nvim.git}"
LAZY_NVIM_REV="${LAZY_NVIM_REV:-306a05526ada86a7b30af95c5cc81ffba93fef97}"
PLUG_VIM_REPO="${PLUG_VIM_REPO:-https://github.com/junegunn/vim-plug.git}"
PLUG_VIM_REV="${PLUG_VIM_REV:-4c4e56b5f7384369927a075804b6a17de7644edd}"
PLUG_VIM_SHA256="${PLUG_VIM_SHA256:-f2e856512c982063d0f4353744a29208e98fc622a474209e3a022969c974654a}"
MORPH_NVIM_REPO="${MORPH_NVIM_REPO:-https://github.com/jrop/morph.nvim.git}"
MORPH_NVIM_REV="${MORPH_NVIM_REV:-3d3d5ca1dfa52f3bad8cb90c18eb1c2c6baca6ba}"
RUNNER_TEMP="${RUNNER_TEMP:-$(mktemp -d)}"
ROOT="$RUNNER_TEMP/verify-tools"

mkdir -p "$ROOT"

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}

fetch_repo() {
  local name="$1" url="$2" rev="$3"
  local dest="$ROOT/$name"
  if [ -d "$dest/.git" ] && [ "$(git -C "$dest" rev-parse HEAD 2>/dev/null || true)" = "$rev" ]; then
    return 0
  fi
  local tmp="$ROOT/.$name.tmp-$$"
  rm -rf "$tmp"
  mkdir -p "$tmp"
  git -C "$tmp" init -q
  git -C "$tmp" remote add origin "$url"
  git -C "$tmp" fetch -q --depth 1 origin "$rev"
  git -C "$tmp" checkout -q FETCH_HEAD
  local actual
  actual="$(git -C "$tmp" rev-parse HEAD)"
  if [ "$actual" != "$rev" ]; then
    echo "revision mismatch for $name: expected $rev got $actual" >&2
    exit 1
  fi
  rm -rf "$dest"
  mv "$tmp" "$dest"
}

fetch_repo "lazy.nvim" "$LAZY_NVIM_REPO" "$LAZY_NVIM_REV"
fetch_repo "vim-plug" "$PLUG_VIM_REPO" "$PLUG_VIM_REV"
fetch_repo "morph.nvim" "$MORPH_NVIM_REPO" "$MORPH_NVIM_REV"

[ -f "$ROOT/lazy.nvim/lua/lazy/init.lua" ] || {
  echo "lazy.nvim fixture missing lua/lazy/init.lua" >&2
  exit 1
}
[ -f "$ROOT/morph.nvim/lua/morph.lua" ] || {
  echo "morph.nvim fixture missing lua/morph.lua" >&2
  exit 1
}
plug_sha="$(sha256_of "$ROOT/vim-plug/plug.vim")"
if [ "$plug_sha" != "$PLUG_VIM_SHA256" ]; then
  echo "plug.vim checksum mismatch: expected $PLUG_VIM_SHA256 got $plug_sha" >&2
  exit 1
fi

if [ -n "${GITHUB_ENV:-}" ]; then
  {
    echo "NVIM_FORGE_TEST_LAZY_PATH=$ROOT/lazy.nvim"
    echo "NVIM_FORGE_TEST_PLUG_PATH=$ROOT/vim-plug/plug.vim"
    echo "NVIM_FORGE_TEST_MORPH_PATH=$ROOT/morph.nvim"
  } >> "$GITHUB_ENV"
fi
echo "verification tools:"
echo "  lazy.nvim  $ROOT/lazy.nvim ($LAZY_NVIM_REV)"
echo "  vim-plug   $ROOT/vim-plug/plug.vim ($PLUG_VIM_REV, sha256 $plug_sha)"
echo "  morph.nvim $ROOT/morph.nvim ($MORPH_NVIM_REV)"
