#!/usr/bin/env bash
# Release gates for Nvim Pilot. All subcommands are deterministic and never
# modify the repository (except record-channel writing state under --state-dir).
set -euo pipefail

REPO_IDENTITY="pittcat/nvim-pilot"
PLATFORMS=(linux-x86_64 linux-arm64 macos-x86_64 macos-arm64)

say() { printf '%s\n' "$*"; }
fail() { printf 'ERROR: %s\n' "$*" >&2; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || fail "required command missing: $1"; }

usage() {
  cat <<'USAGE'
Usage: scripts/check-release.sh <command> [options]

Commands:
  preflight         Validate tag/SHA/version/repository/dirty tree/license/core CI
      --repo OWNER/NAME --version VERSION --tag TAG --sha SHA
      --repo-dir DIR [--core-ci STATUS] [--dry-run] [--require-packaged-commit]
  assets            Validate four platform archives and their SHA256 files
      --dir DIR --version VERSION [--digest-out FILE]
  plan-channels     Show channels still pending; stop on version/content mismatch
      --state-dir DIR --version VERSION --digest DIGEST [--done github,cargo]
  record-channel    Record a completed channel; identical retry is idempotent
      --state-dir DIR --channel github|cargo --version VERSION --digest DIGEST
  desktop-status    Classify desktop acceptance JSON (PASS/BLOCKED may release)
      --file FILE [--sha SHA]
  verify-cargo-index  Verify a published crate checksum in the sparse index
      --version VERSION --crate-file PATH [--index-url URL] [--retries N]

Exit codes: 0 success/PASS/BLOCKED, 1 validation failure/FAIL, 2 invalid input
or missing index entry.
USAGE
}

cargo_toml_version() {
  local dir="$1"
  [ -f "$dir/Cargo.toml" ] || fail "Cargo.toml not found in $dir"
  sed -n 's/^version = "\(.*\)"$/\1/p' "$dir/Cargo.toml" | head -n 1
}

cargo_toml_license() {
  local dir="$1"
  sed -n 's/^license = "\(.*\)"$/\1/p' "$dir/Cargo.toml" | head -n 1
}

license_problem() {
  local dir="$1"
  local declared license_line
  declared="$(cargo_toml_license "$dir")"
  license_line="$(head -n 3 "$dir/LICENSE" 2>/dev/null | tr -d '\r' | tr '\n' ' ' || true)"
  if [ -z "$declared" ]; then
    printf '%s\n' "Cargo.toml has no license field"
    return 0
  fi
  case "$declared" in
    MIT)
      case "$license_line" in
        *"MIT License"*) return 1 ;;
        *) printf '%s\n' "license mismatch: Cargo.toml declares MIT but LICENSE is not an MIT license text"; return 0 ;;
      esac
      ;;
    Apache-2.0)
      case "$license_line" in
        *"Apache License"*) return 1 ;;
        *) printf '%s\n' "license mismatch: Cargo.toml declares Apache-2.0 but LICENSE is not Apache-2.0"; return 0 ;;
      esac
      ;;
    *)
      printf '%s\n' "unsupported license declaration '$declared'; record a resolution in docs/release.md"
      return 0
      ;;
  esac
}

check_license_consistency() {
  local dir="$1" problem
  if problem="$(license_problem "$dir")"; then
    fail "$problem"
  fi
}

cmd_preflight() {
  local repo="" version="" tag="" sha="" repo_dir="." core_ci="" dry_run="false"
  local require_packaged="false"
  while [ $# -gt 0 ]; do
    case "$1" in
      --repo) repo="$2"; shift 2 ;;
      --version) version="$2"; shift 2 ;;
      --tag) tag="$2"; shift 2 ;;
      --sha) sha="$2"; shift 2 ;;
      --repo-dir) repo_dir="$2"; shift 2 ;;
      --core-ci) core_ci="$2"; shift 2 ;;
      --dry-run) dry_run="true"; shift ;;
      --require-packaged-commit) require_packaged="true"; shift ;;
      *) fail "unknown preflight option: $1" ;;
    esac
  done
  [ -n "$version" ] || fail "preflight: --version is required"
  [ -n "$repo_dir" ] || fail "preflight: --repo-dir is required"

  local manifest_version
  manifest_version="$(cargo_toml_version "$repo_dir")"
  [ -n "$manifest_version" ] || fail "preflight: cannot read version from $repo_dir/Cargo.toml"
  [ "$manifest_version" = "$version" ] || fail "version mismatch: Cargo.toml=$manifest_version, expected=$version"

  if [ "$dry_run" = "true" ]; then
    if [ -n "$repo" ] && [ "$repo" != "$REPO_IDENTITY" ]; then
      say "preflight: dry-run repository is $repo (publish target $REPO_IDENTITY)"
    else
      say "preflight: repository $REPO_IDENTITY"
    fi
    case "$tag" in
      v*)
        local expected_dry_tag="v$version"
        [ "$tag" = "$expected_dry_tag" ] || fail "tag mismatch: got '$tag', expected '$expected_dry_tag'"
        if git -C "$repo_dir" rev-parse --git-dir >/dev/null 2>&1; then
          local dry_resolved
          dry_resolved="$(git -C "$repo_dir" rev-parse -q --verify "refs/tags/$tag^{commit}" 2>/dev/null || true)"
          [ -n "$dry_resolved" ] || fail "tag '$tag' does not exist in $repo_dir"
          if [ -n "$sha" ] && [ "$dry_resolved" != "$sha" ]; then
            fail "tag '$tag' points to $dry_resolved, not $sha"
          fi
        fi
        ;;
    esac
    say "preflight: dry-run on ref '${tag:-<branch>}' for version $version"
  else
    [ "$repo" = "$REPO_IDENTITY" ] || fail "repository identity mismatch: got '$repo', expected $REPO_IDENTITY"
    [ -n "$tag" ] || fail "publish requires a tag"
    local expected_tag="v$version"
    [ "$tag" = "$expected_tag" ] || fail "tag mismatch: got '$tag', expected '$expected_tag'"
    [ -n "$sha" ] || fail "publish requires --sha"
    if [ -d "$repo_dir/.git" ] || git -C "$repo_dir" rev-parse --git-dir >/dev/null 2>&1; then
      local resolved
      resolved="$(git -C "$repo_dir" rev-parse -q --verify "refs/tags/$tag^{commit}" 2>/dev/null || true)"
      [ -n "$resolved" ] || fail "tag '$tag' does not exist in $repo_dir"
      [ "$resolved" = "$sha" ] || fail "tag '$tag' points to $resolved, not $sha"
    fi
    [ "$core_ci" = "success" ] || fail "core CI on $sha must be successful for publishing (got '${core_ci:-missing}')"
    check_license_consistency "$repo_dir"
  fi

  case "$core_ci" in
    ""|success|dry-run) ;;
    *) fail "core CI status is '$core_ci'; skipped, cancelled or failed runs cannot pass" ;;
  esac

  # Only .packaged-commit may be injected for cargo publishing; any other dirty
  # or untracked file blocks publishing (dry-run builds may use a dirty tree).
  if [ "$dry_run" != "true" ] && git -C "$repo_dir" rev-parse --git-dir >/dev/null 2>&1; then
    local dirty
    dirty="$(git -C "$repo_dir" status --porcelain --untracked-files=all)"
    while IFS= read -r line; do
      [ -n "$line" ] || continue
      local path="${line:3}"
      if [ "$path" = ".packaged-commit" ]; then
        continue
      fi
      fail "dirty worktree is not allowed for release: $line"
    done <<<"$dirty"
  fi

  local packaged="$repo_dir/.packaged-commit"
  if [ -f "$packaged" ]; then
    local baked
    baked="$(tr -d '[:space:]' <"$packaged")"
    [ -n "$sha" ] || fail "--sha is required when .packaged-commit exists"
    [ "$baked" = "$sha" ] || fail ".packaged-commit ($baked) does not match release SHA ($sha)"
  elif [ "$require_packaged" = "true" ]; then
    fail "publish requires .packaged-commit matching $sha"
  fi

  for required in \
    "src/main.rs" \
    "docs/tools.md" \
    "docs/skills/setup.md" \
    "skills/nvim-pilot/SKILL.md" \
    "LICENSE" \
    "NOTICE"; do
    [ -f "$repo_dir/$required" ] || fail "required embedded/packaged file missing: $required"
  done

  if [ "$dry_run" = "true" ] && license_problem "$repo_dir" >/dev/null; then
    say "preflight: WARNING license metadata mismatch (blocks publishing, see docs/release.md)"
  fi
  say "preflight: OK ($version, ${tag:-dry-run})"
}

cmd_assets() {
  local dir="" version="" digest_out=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --dir) dir="$2"; shift 2 ;;
      --version) version="$2"; shift 2 ;;
      --digest-out) digest_out="$2"; shift 2 ;;
      *) fail "unknown assets option: $1" ;;
    esac
  done
  [ -n "$dir" ] || fail "assets: --dir is required"
  [ -n "$version" ] || fail "assets: --version is required"
  [ -d "$dir" ] || fail "assets: directory not found: $dir"
  need sha256sum
  need tar

  local combined=""
  local platform archive checksum expected actual name
  for platform in "${PLATFORMS[@]}"; do
    name="nvim-pilot-v${version}-${platform}.tar.gz"
    archive="$dir/$name"
    checksum="$archive.sha256"
    [ -f "$archive" ] || fail "missing platform archive: $name"
    [ -s "$archive" ] || fail "empty platform archive: $name"
    [ -f "$checksum" ] || fail "missing checksum file: $name.sha256"
    expected="$(awk '{print $1; exit}' "$checksum")"
    case "$expected" in
      [0-9a-f][0-9a-f][0-9a-f][0-9a-f]*) ;;
      *) fail "invalid checksum in $name.sha256" ;;
    esac
    [ "${#expected}" -eq 64 ] || fail "checksum length is not SHA256 in $name.sha256"
    actual="$(sha256sum "$archive" | awk '{print $1}')"
    [ "$expected" = "$actual" ] || fail "checksum mismatch for $name: expected $expected, got $actual"
    tar -tzf "$archive" | sed 's#^\./##' | grep -qx "nvim-pilot" \
      || fail "archive $name does not contain the nvim-pilot binary"
    combined+="${platform}:${actual}"$'\n'
  done
  local resources_name="nvim-pilot-resources-v${version}.tar.gz"
  local resources_archive="$dir/$resources_name"
  [ -f "$resources_archive" ] || fail "missing resource archive: $resources_name"
  [ -s "$resources_archive" ] || fail "empty resource archive: $resources_name"
  local resources_checksum="$resources_archive.sha256"
  [ -f "$resources_checksum" ] || fail "missing checksum file: $resources_name.sha256"
  expected="$(awk '{print $1; exit}' "$resources_checksum")"
  case "$expected" in
    [0-9a-f][0-9a-f][0-9a-f][0-9a-f]*) ;;
    *) fail "invalid checksum in $resources_name.sha256" ;;
  esac
  [ "${#expected}" -eq 64 ] || fail "checksum length is not SHA256 in $resources_name.sha256"
  actual="$(sha256sum "$resources_archive" | awk '{print $1}')"
  [ "$expected" = "$actual" ] || fail "checksum mismatch for $resources_name: expected $expected, got $actual"
  tar -tzf "$resources_archive" | sed 's#^\./##' >"$dir/.resources-list.$$" || fail "cannot list $resources_name"
  for required in manifest.json forge/pyproject.toml forge/uv.lock forge/src/nvim_forge/__init__.py \
      lua/nvim-pilot/init.lua lua/nvim-pilot/cockpit/init.lua lux.toml lux.lock LICENSE NOTICE \
      skills/nvim-pilot/SKILL.md skills/nvim-forge/SKILL.md plugin/nvim_pilot_cockpit.lua; do
    grep -qx "$required" "$dir/.resources-list.$$" \
      || { rm -f "$dir/.resources-list.$$"; fail "resource archive $resources_name lacks $required"; }
  done
  grep -Eq '^\.lux/5\.1/[^/]*rxlua@[^/]*/src/rx\.lua$' "$dir/.resources-list.$$" \
    || { rm -f "$dir/.resources-list.$$"; fail "resource archive $resources_name lacks bundled rxlua src/rx.lua"; }
  rm -f "$dir/.resources-list.$$"
  combined+="resources:${actual}"$'\n'
  local digest
  digest="$(printf '%s' "$combined" | sha256sum | awk '{print $1}')"
  if [ -n "$digest_out" ]; then
    printf '%s\n' "$digest" >"$digest_out"
  fi
  say "assets: OK (${#PLATFORMS[@]} platforms + resources)"
  say "digest=$digest"
}

channel_state_file() {
  local state_dir="$1" channel="$2"
  printf '%s/%s.json\n' "$state_dir" "$channel"
}

state_matches() {
  local file="$1" channel="$2" version="$3" digest="$4"
  python3 -I - "$file" "$channel" "$version" "$digest" <<'PY'
import json, sys
path, channel, version, digest = sys.argv[1:5]
try:
    with open(path, encoding="utf-8") as fh:
        data = json.load(fh)
except Exception as exc:
    print(f"ERROR: cannot read channel state {path}: {exc}", file=sys.stderr)
    sys.exit(1)
if data.get("channel") != channel or data.get("version") != version or data.get("digest") != digest:
    print(
        "ERROR: already published content differs: "
        f"recorded={data} expected=channel:{channel} version:{version} digest:{digest}",
        file=sys.stderr,
    )
    sys.exit(1)
PY
}

cmd_record_channel() {
  local state_dir="" channel="" version="" digest=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --state-dir) state_dir="$2"; shift 2 ;;
      --channel) channel="$2"; shift 2 ;;
      --version) version="$2"; shift 2 ;;
      --digest) digest="$2"; shift 2 ;;
      *) fail "unknown record-channel option: $1" ;;
    esac
  done
  [ -n "$state_dir" ] || fail "record-channel: --state-dir is required"
  [ -n "$channel" ] || fail "record-channel: --channel is required"
  [ -n "$version" ] || fail "record-channel: --version is required"
  [ -n "$digest" ] || fail "record-channel: --digest is required"
  case "$channel" in github|cargo) ;; *) fail "unknown channel: $channel" ;; esac
  mkdir -p "$state_dir"
  local file
  file="$(channel_state_file "$state_dir" "$channel")"
  if [ -f "$file" ]; then
    state_matches "$file" "$channel" "$version" "$digest"
    say "channel $channel: unchanged ($version)"
    return
  fi
  python3 -I - "$file" "$channel" "$version" "$digest" <<'PY'
import json, os, sys, tempfile
path, channel, version, digest = sys.argv[1:5]
directory = os.path.dirname(path) or "."
fd, tmp = tempfile.mkstemp(prefix=".channel-", dir=directory)
with os.fdopen(fd, "w", encoding="utf-8") as fh:
    json.dump({"channel": channel, "version": version, "digest": digest}, fh, sort_keys=True)
    fh.write("\n")
os.replace(tmp, path)
PY
  say "channel $channel: recorded ($version)"
}

cmd_plan_channels() {
  local state_dir="" version="" digest="" done_list=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --state-dir) state_dir="$2"; shift 2 ;;
      --version) version="$2"; shift 2 ;;
      --digest) digest="$2"; shift 2 ;;
      --done) done_list="$2"; shift 2 ;;
      *) fail "unknown plan-channels option: $1" ;;
    esac
  done
  [ -n "$state_dir" ] || fail "plan-channels: --state-dir is required"
  [ -n "$version" ] || fail "plan-channels: --version is required"
  [ -n "$digest" ] || fail "plan-channels: --digest is required"
  local remaining=()
  local channel
  for channel in github cargo; do
    case ",$done_list," in
      *",$channel,"*)
        local file
        file="$(channel_state_file "$state_dir" "$channel")"
        [ -f "$file" ] || fail "channel $channel is marked done but $file is missing"
        state_matches "$file" "$channel" "$version" "$digest"
        say "skip $channel (already done, state matches)"
        ;;
      *)
        remaining+=("$channel")
        ;;
    esac
  done
  if [ "${#remaining[@]}" -eq 0 ]; then
    say "remaining: none"
  else
    for channel in "${remaining[@]}"; do
      say "remaining: $channel"
    done
  fi
}

cmd_desktop_status() {
  local file="" sha=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --file) file="$2"; shift 2 ;;
      --sha) sha="$2"; shift 2 ;;
      *) fail "unknown desktop-status option: $1" ;;
    esac
  done
  [ -n "$file" ] || fail "desktop-status: --file is required"
  [ -f "$file" ] || fail "desktop-status: file not found: $file"
  python3 -I - "$file" "$sha" <<'PY'
import json, sys
path, expected_sha = sys.argv[1], sys.argv[2]
try:
    with open(path, encoding="utf-8") as fh:
        data = json.load(fh)
except Exception as exc:
    print(f"ERROR: invalid JSON: {exc}", file=sys.stderr)
    sys.exit(2)
required = ["sha", "platform", "status", "cases", "passed", "failed", "skipped", "blocked_reasons"]
missing = [key for key in required if key not in data]
if missing:
    print(f"ERROR: missing fields: {missing}", file=sys.stderr)
    sys.exit(2)
if expected_sha and data["sha"] != expected_sha:
    print(f"ERROR: result SHA {data['sha']} does not match expected {expected_sha}", file=sys.stderr)
    sys.exit(2)
for key in ("cases", "passed", "failed", "skipped"):
    if not isinstance(data[key], int) or data[key] < 0:
        print(f"ERROR: {key} must be a non-negative integer", file=sys.stderr)
        sys.exit(2)
status = str(data["status"]).upper()
status_value = data["status"]
if status_value not in ("PASS", "FAIL", "BLOCKED"):
    print(f"ERROR: unknown status {status_value!r}", file=sys.stderr)
    sys.exit(2)
reasons = data["blocked_reasons"]
if not isinstance(reasons, list):
    print("ERROR: blocked_reasons must be a list", file=sys.stderr)
    sys.exit(2)
if data["failed"] > 0 or status == "FAIL":
    print(
        f"FAIL: platform={data['platform']} sha={data['sha']} cases={data['cases']} "
        f"passed={data['passed']} failed={data['failed']} - release blocked"
    )
    print("release_allowed=false")
    sys.exit(1)
if status == "BLOCKED" or data["cases"] == 0 or data["passed"] == 0:
    detail = "; ".join(str(item) for item in reasons) or "no executed target cases"
    print(f"BLOCKED: platform={data['platform']} sha={data['sha']} reason={detail}")
    print("release_allowed=true (disclose unverified scope in the release notes)")
    sys.exit(0)
print(
    f"PASS: platform={data['platform']} sha={data['sha']} cases={data['cases']} "
    f"passed={data['passed']} skipped={data['skipped']}"
)
print("release_allowed=true")
PY
}

cmd_verify_cargo_index() {
  local version="" crate_file="" index_url="" retries="10"
  while [ $# -gt 0 ]; do
    case "$1" in
      --version) version="$2"; shift 2 ;;
      --crate-file) crate_file="$2"; shift 2 ;;
      --index-url) index_url="$2"; shift 2 ;;
      --retries) retries="$2"; shift 2 ;;
      *) fail "unknown verify-cargo-index option: $1" ;;
    esac
  done
  [ -n "$version" ] || fail "verify-cargo-index: --version is required"
  [ -n "$crate_file" ] || fail "verify-cargo-index: --crate-file is required"
  [ -f "$crate_file" ] || fail "verify-cargo-index: crate file not found: $crate_file"
  if [ -z "$index_url" ]; then
    local name="nvim-pilot" prefix="nv" mid="im"
    index_url="https://index.crates.io/${prefix}/${mid}/${name}"
  fi
  need curl
  need sha256sum
  local expected actual attempt body
  expected="$(sha256sum "$crate_file" | awk '{print $1}')"
  local tmpfile
  tmpfile="$(mktemp)"
  attempt=0
  while :; do
    attempt=$((attempt + 1))
    if body="$(curl -fsSL "$index_url" 2>/dev/null)"; then
      if printf '%s\n' "$body" | python3 -I -c '
import json, sys
version = sys.argv[1]
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    try:
        entry = json.loads(line)
    except Exception:
        continue
    if entry.get("vers") == version:
        print(entry.get("cksum", ""))
        sys.exit(0)
sys.exit(2)
' "$version" >"$tmpfile" 2>/dev/null; then
        actual="$(cat "$tmpfile")"
        rm -f "$tmpfile"
        [ "$actual" = "$expected" ] || fail "same version content differs: index cksum=$actual local=$expected"
        say "cargo index: $version verified ($expected)"
        return 0
      else
        local rc=$?
        rm -f "$tmpfile"
        if [ "$rc" -ne 2 ]; then
          fail "cargo index parse failed"
        fi
      fi
    fi
    if [ "$attempt" -ge "$retries" ]; then
      rm -f "$tmpfile"
      say "cargo index: version $version not found after $retries attempts"
      exit 2
    fi
    sleep "${NVIM_PILOT_RELEASE_RETRY_DELAY:-2}"
  done
}

cmd="${1:-}"
[ -n "$cmd" ] || { usage >&2; exit 2; }
shift
case "$cmd" in
  -h|--help|help) usage ;;
  preflight) cmd_preflight "$@" ;;
  assets) cmd_assets "$@" ;;
  record-channel) cmd_record_channel "$@" ;;
  plan-channels) cmd_plan_channels "$@" ;;
  desktop-status) cmd_desktop_status "$@" ;;
  verify-cargo-index) cmd_verify_cargo_index "$@" ;;
  *) usage >&2; exit 2 ;;
esac
