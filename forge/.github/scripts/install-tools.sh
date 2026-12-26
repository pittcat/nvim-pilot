#!/usr/bin/env bash
# Install pinned CI tools into $RUNNER_TEMP/tools without touching global config.
set -euo pipefail

NVIM_VERSION="${NVIM_VERSION:?NVIM_VERSION is required}"
LUX_VERSION="${LUX_VERSION:-0.55.10}"
STYLUA_VERSION="${STYLUA_VERSION:-2.7.0}"
NVIM_PILOT_REV="${NVIM_PILOT_REV:-1442a7b50cafbdbaa0bb31f07238ffdfba1756a8}"
WITH_MCP="${WITH_MCP:-false}"
RUNNER_TEMP="${RUNNER_TEMP:-$(mktemp -d)}"
TOOLS_DIR="$RUNNER_TEMP/tools"
TOOLS_BIN="$TOOLS_DIR/bin"
DOWNLOADS="$TOOLS_DIR/downloads"
mkdir -p "$TOOLS_BIN" "$DOWNLOADS"

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}

fetch() {
  local url="$1" dest="$2" expected="$3" label="$4"
  if [ -f "$dest" ] && [ "$(sha256_of "$dest")" = "$expected" ]; then
    return 0
  fi
  rm -f "$dest"
  curl --fail --location --silent --show-error --retry 3 --retry-delay 2 \
    --output "$dest" "$url"
  local actual
  actual="$(sha256_of "$dest")"
  if [ "$actual" != "$expected" ]; then
    echo "checksum mismatch for $label: expected $expected got $actual" >&2
    exit 1
  fi
}

OS="$(uname -s)"
ARCH="$(uname -m)"

# --- Neovim (pinned release + pinned SHA-256) ---
if [ ! -x "$TOOLS_BIN/nvim" ]; then
  case "$OS-$ARCH" in
    Linux-x86_64) nvim_asset="nvim-linux-x86_64.tar.gz" ;;
    Darwin-arm64) nvim_asset="nvim-macos-arm64.tar.gz" ;;
    Darwin-x86_64) nvim_asset="nvim-macos-x86_64.tar.gz" ;;
    *) echo "unsupported Neovim CI platform: $OS-$ARCH" >&2; exit 1 ;;
  esac
  case "$NVIM_VERSION:$nvim_asset" in
    0.10.4:nvim-linux-x86_64.tar.gz) nvim_sha="95aaa8e89473f5421114f2787c13ae0ec6e11ebbd1a13a1bd6fcf63420f8073f" ;;
    0.12.7:nvim-linux-x86_64.tar.gz) nvim_sha="bb488a65a18b75c4bf35f128ac91b962eab845ba0e89685f33609b70f6090a12" ;;
    0.13.0:nvim-linux-x86_64.tar.gz) nvim_sha="c5729f72f4e1928b5a986237f6b9e0751471724734389c3d6110dab857a805a0" ;;
    0.10.4:nvim-macos-arm64.tar.gz) nvim_sha="3d7b07ec9b491d2a3d55167bc1db1cfa96773a1a37e74ea384cb15ab0189223b" ;;
    0.12.7:nvim-macos-arm64.tar.gz) nvim_sha="465d836c7a5bf950f026c4f2debc4764f5699a26e56f431da098bcbbfeab2c70" ;;
    0.13.0:nvim-macos-arm64.tar.gz) nvim_sha="e7370c530d093f0e3091fb49a0251f541bfa2dcadc09f39acc78521e0f011c47" ;;
    0.10.4:nvim-macos-x86_64.tar.gz) nvim_sha="c1405071127b59dbdefc31d9c52e9a5c36db67dcef6dcf83e898aada1f3f778e" ;;
    0.12.7:nvim-macos-x86_64.tar.gz) nvim_sha="1a50e1483158dd5a12e7ebdbdef194848950e25589e948ddfa00ec02fd49c7b5" ;;
    0.13.0:nvim-macos-x86_64.tar.gz) nvim_sha="3762e9267659514fd361f3bed754be47ac28b416c4fa83098c88ff2a286eee79" ;;
    *) echo "no pinned checksum for Neovim $NVIM_VERSION / $nvim_asset" >&2; exit 1 ;;
  esac
  nvim_archive="$DOWNLOADS/$nvim_asset"
  fetch "https://github.com/neovim/neovim/releases/download/v${NVIM_VERSION}/${nvim_asset}" \
    "$nvim_archive" "$nvim_sha" "neovim $NVIM_VERSION"
  rm -rf "$TOOLS_DIR/nvim-$NVIM_VERSION"
  mkdir -p "$TOOLS_DIR/nvim-$NVIM_VERSION"
  tar -xzf "$nvim_archive" -C "$TOOLS_DIR/nvim-$NVIM_VERSION"
  nvim_bin="$(find "$TOOLS_DIR/nvim-$NVIM_VERSION" -type f -path '*/bin/nvim' | head -n 1)"
  if [ -z "$nvim_bin" ]; then
    echo "neovim binary not found in archive" >&2
    exit 1
  fi
  ln -sf "$nvim_bin" "$TOOLS_BIN/nvim"
fi

# --- Lux (pinned release archive when available, pinned cargo fallback) ---
if [ ! -x "$TOOLS_BIN/lx" ]; then
  lux_ok=false
  case "$OS-$ARCH" in
    Linux-x86_64) lux_asset="lx-x86_64-unknown-linux-gnu.tar.gz"; lux_sha="676fb1ea3f7cc533b8e56d69038d8e041125f07e16dffcd48b4e4a641cfbba8c"; lux_ok=true ;;
    Linux-aarch64) lux_asset="lx-aarch64-unknown-linux-gnu.tar.gz"; lux_sha="30e974b48fc98cb719c1b700b6af6c9ffef63e2a86303001d3a6d83ec7dcdc4d"; lux_ok=true ;;
    Darwin-arm64) lux_asset="lx-aarch64-apple-darwin.tar.gz"; lux_sha="6be3e0c050d8531b7122dbf5e098a3c863b73c3570ca884caf6d2269e8d30d0b"; lux_ok=true ;;
  esac
  if [ "$lux_ok" = true ]; then
    lux_archive="$DOWNLOADS/$lux_asset"
    fetch "https://github.com/lumen-oss/lux/releases/download/v${LUX_VERSION}/${lux_asset}" \
      "$lux_archive" "$lux_sha" "lux $LUX_VERSION"
    rm -rf "$TOOLS_DIR/lux-$LUX_VERSION"
    mkdir -p "$TOOLS_DIR/lux-$LUX_VERSION"
    tar -xzf "$lux_archive" -C "$TOOLS_DIR/lux-$LUX_VERSION"
    lux_bin="$(find "$TOOLS_DIR/lux-$LUX_VERSION" -type f -name lx | head -n 1)"
    chmod +x "$lux_bin"
    ln -sf "$lux_bin" "$TOOLS_BIN/lx"
  else
    # No pinned portable archive for this platform (e.g. macOS x86_64):
    # compile the pinned crates.io release instead.
    cargo install lux-cli --version "$LUX_VERSION" --locked --root "$TOOLS_DIR/lux-cargo"
    ln -sf "$TOOLS_DIR/lux-cargo/bin/lx" "$TOOLS_BIN/lx"
  fi
fi

# --- StyLua (pinned release zip + pinned SHA-256) ---
if [ ! -x "$TOOLS_BIN/stylua" ]; then
  case "$OS-$ARCH" in
    Linux-x86_64) stylua_asset="stylua-linux-x86_64.zip"; stylua_sha="0614b17b21f02f8ac6f39723c5a2f1920c3421ecefa4e5a79e0e7a871d821849" ;;
    Linux-aarch64) stylua_asset="stylua-linux-aarch64.zip"; stylua_sha="c5e4b625c4b2c64ba12b43e3ad762c379c8d61610e144500c29a35547eb83c32" ;;
    Darwin-arm64) stylua_asset="stylua-macos-aarch64.zip"; stylua_sha="34490cc709eecb943296cd4604580a723d875d456a61cf7403875bfd49e486dc" ;;
    Darwin-x86_64) stylua_asset="stylua-macos-x86_64.zip"; stylua_sha="c09647cf6c73b12f943b9423503663e5dc993ba9962fb844e515616aaa595e6d" ;;
    *) echo "unsupported StyLua CI platform: $OS-$ARCH" >&2; exit 1 ;;
  esac
  stylua_archive="$DOWNLOADS/$stylua_asset"
  fetch "https://github.com/JohnnyMorganz/StyLua/releases/download/v${STYLUA_VERSION}/${stylua_asset}" \
    "$stylua_archive" "$stylua_sha" "stylua $STYLUA_VERSION"
  rm -rf "$TOOLS_DIR/stylua-$STYLUA_VERSION"
  mkdir -p "$TOOLS_DIR/stylua-$STYLUA_VERSION"
  unzip -q -o "$stylua_archive" -d "$TOOLS_DIR/stylua-$STYLUA_VERSION"
  stylua_bin="$(find "$TOOLS_DIR/stylua-$STYLUA_VERSION" -type f -name stylua | head -n 1)"
  chmod +x "$stylua_bin"
  ln -sf "$stylua_bin" "$TOOLS_BIN/stylua"
fi

# --- nvim-pilot (optional; pinned git revision build) ---
if [ "$WITH_MCP" = "true" ] && [ ! -x "$TOOLS_BIN/nvim-pilot" ]; then
  if [ -x "$TOOLS_DIR/nvim-pilot/bin/nvim-pilot" ]; then
    ln -sf "$TOOLS_DIR/nvim-pilot/bin/nvim-pilot" "$TOOLS_BIN/nvim-pilot"
  else
    cargo install --git https://github.com/pittcat/nvim-pilot \
      --rev "$NVIM_PILOT_REV" --locked --root "$TOOLS_DIR/nvim-pilot" nvim-pilot
    ln -sf "$TOOLS_DIR/nvim-pilot/bin/nvim-pilot" "$TOOLS_BIN/nvim-pilot"
  fi
fi

if [ -n "${GITHUB_PATH:-}" ]; then
  echo "$TOOLS_BIN" >> "$GITHUB_PATH"
fi
if [ -n "${GITHUB_ENV:-}" ]; then
  echo "NVIM_FORGE_STYLUA=$TOOLS_BIN/stylua" >> "$GITHUB_ENV"
fi
echo "installed tools into $TOOLS_BIN:"
ls -l "$TOOLS_BIN"
