#!/usr/bin/env bash
# Tests for scripts/check-release.sh. Runs entirely in temporary directories.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
script="$repo_root/scripts/check-release.sh"
work="$(mktemp -d)"
cleanup() { rm -rf "$work"; }
trap cleanup EXIT

fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }
expect_ok() {
  local desc="$1"; shift
  if ! "$@" >"$work/out.txt" 2>"$work/err.txt"; then
    cat "$work/out.txt" "$work/err.txt" >&2
    fail "$desc"
  fi
  printf 'ok - %s\n' "$desc"
}
expect_fail() {
  local desc="$1"; shift
  if "$@" >"$work/out.txt" 2>"$work/err.txt"; then
    cat "$work/out.txt" "$work/err.txt" >&2
    fail "$desc (expected failure)"
  fi
  printf 'ok - %s\n' "$desc"
}
expect_fail_output() {
  local desc="$1" needle="$2"; shift 2
  if "$@" >"$work/out.txt" 2>"$work/err.txt"; then
    cat "$work/out.txt" "$work/err.txt" >&2
    fail "$desc (expected failure)"
  fi
  if ! grep -q "$needle" "$work/err.txt" "$work/out.txt"; then
    cat "$work/out.txt" "$work/err.txt" >&2
    fail "$desc (missing '$needle')"
  fi
  printf 'ok - %s\n' "$desc"
}

# --- preflight fixture -----------------------------------------------------
fixture="$work/repo"
mkdir -p "$fixture/src" "$fixture/docs/skills" "$fixture/skills/nvim-pilot"
cat >"$fixture/Cargo.toml" <<'EOF'
[package]
name = "nvim-pilot"
version = "0.8.0-rc.1"
license = "Apache-2.0"
EOF
cp "$repo_root/LICENSE" "$fixture/LICENSE"
cp "$repo_root/NOTICE" "$fixture/NOTICE"
cp "$repo_root/src/main.rs" "$fixture/src/main.rs"
cp "$repo_root/docs/tools.md" "$fixture/docs/tools.md"
cp "$repo_root/docs/skills/setup.md" "$fixture/docs/skills/setup.md"
cp "$repo_root/skills/nvim-pilot/SKILL.md" "$fixture/skills/nvim-pilot/SKILL.md"
(
  cd "$fixture"
  git init -q
  git config user.email test@example.com
  git config user.name Test
  git add .
  git commit -qm fixture
  git tag v0.8.0-rc.1
)
sha="$(git -C "$fixture" rev-parse HEAD)"

expect_ok "preflight dry-run on a branch" \
  bash "$script" preflight --dry-run --repo pittcat/nvim-pilot \
  --version 0.8.0-rc.1 --tag main --sha "$sha" --repo-dir "$fixture"
expect_fail_output "version mismatch is rejected" "version mismatch" \
  bash "$script" preflight --dry-run --repo pittcat/nvim-pilot \
  --version 0.9.0 --tag main --sha "$sha" --repo-dir "$fixture"

# License mismatch blocks publishing but only warns on dry-run.
sed -i.bak 's/license = "Apache-2.0"/license = "MIT"/' "$fixture/Cargo.toml"
rm -f "$fixture/Cargo.toml.bak"
git -C "$fixture" commit -qam "license mismatch"
sha_bad_license="$(git -C "$fixture" rev-parse HEAD)"
git -C "$fixture" tag -f v0.8.0-rc.1 "$sha_bad_license" >/dev/null
expect_ok "dry-run surfaces license warning" \
  bash "$script" preflight --dry-run --repo pittcat/nvim-pilot \
  --version 0.8.0-rc.1 --tag main --sha "$sha_bad_license" --repo-dir "$fixture"
grep -q "WARNING license metadata mismatch" "$work/out.txt" || fail "missing license warning"
expect_fail_output "license mismatch blocks publishing" "license mismatch" \
  bash "$script" preflight --repo pittcat/nvim-pilot --version 0.8.0-rc.1 \
  --tag v0.8.0-rc.1 --sha "$sha_bad_license" --repo-dir "$fixture" \
  --core-ci success

sed -i.bak 's/license = "MIT"/license = "Apache-2.0"/' "$fixture/Cargo.toml"
rm -f "$fixture/Cargo.toml.bak"
git -C "$fixture" commit -qam "license fixed"
sha="$(git -C "$fixture" rev-parse HEAD)"
git -C "$fixture" tag -f v0.8.0-rc.1 "$sha" >/dev/null

expect_ok "valid publish preflight" \
  bash "$script" preflight --repo pittcat/nvim-pilot --version 0.8.0-rc.1 \
  --tag v0.8.0-rc.1 --sha "$sha" --repo-dir "$fixture" --core-ci success
expect_fail_output "repository identity is checked" "repository identity mismatch" \
  bash "$script" preflight --repo someone/else --version 0.8.0-rc.1 \
  --tag v0.8.0-rc.1 --sha "$sha" --repo-dir "$fixture" --core-ci success
expect_fail_output "tag must match Cargo version" "tag mismatch" \
  bash "$script" preflight --repo pittcat/nvim-pilot --version 0.8.0-rc.1 \
  --tag v0.8.0 --sha "$sha" --repo-dir "$fixture" --core-ci success
expect_fail_output "failed core CI blocks publishing" "core CI" \
  bash "$script" preflight --repo pittcat/nvim-pilot --version 0.8.0-rc.1 \
  --tag v0.8.0-rc.1 --sha "$sha" --repo-dir "$fixture" --core-ci failure
expect_fail_output "skipped core CI blocks publishing" "core CI" \
  bash "$script" preflight --repo pittcat/nvim-pilot --version 0.8.0-rc.1 \
  --tag v0.8.0-rc.1 --sha "$sha" --repo-dir "$fixture" --core-ci skipped

echo "dirty" >"$fixture/untracked.txt"
expect_fail_output "untracked dirty file blocks release" "dirty worktree" \
  bash "$script" preflight --repo pittcat/nvim-pilot --version 0.8.0-rc.1 \
  --tag v0.8.0-rc.1 --sha "$sha" --repo-dir "$fixture" --core-ci success
rm "$fixture/untracked.txt"

printf '%s\n' "$sha" >"$fixture/.packaged-commit"
expect_ok "expected .packaged-commit injection is allowed" \
  bash "$script" preflight --repo pittcat/nvim-pilot --version 0.8.0-rc.1 \
  --tag v0.8.0-rc.1 --sha "$sha" --repo-dir "$fixture" --core-ci success \
  --require-packaged-commit
printf '%s\n' "0000000000000000000000000000000000000000" >"$fixture/.packaged-commit"
expect_fail_output ".packaged-commit must match release SHA" "does not match" \
  bash "$script" preflight --repo pittcat/nvim-pilot --version 0.8.0-rc.1 \
  --tag v0.8.0-rc.1 --sha "$sha" --repo-dir "$fixture" --core-ci success
rm "$fixture/.packaged-commit"

rm "$fixture/docs/tools.md"
git -C "$fixture" add -A
git -C "$fixture" commit -qm "drop embedded doc"
sha_missing="$(git -C "$fixture" rev-parse HEAD)"
git -C "$fixture" tag -f v0.8.0-rc.1 "$sha_missing" >/dev/null
expect_fail_output "missing required embedded file blocks release" "missing" \
  bash "$script" preflight --repo pittcat/nvim-pilot --version 0.8.0-rc.1 \
  --tag v0.8.0-rc.1 --sha "$sha_missing" --repo-dir "$fixture" --core-ci success

cp "$repo_root/docs/tools.md" "$fixture/docs/tools.md"
rm "$fixture/NOTICE"
git -C "$fixture" add -A
git -C "$fixture" commit -qm "drop NOTICE"
sha_missing_notice="$(git -C "$fixture" rev-parse HEAD)"
git -C "$fixture" tag -f v0.8.0-rc.1 "$sha_missing_notice" >/dev/null
expect_fail_output "missing NOTICE blocks release" "NOTICE" \
  bash "$script" preflight --repo pittcat/nvim-pilot --version 0.8.0-rc.1 \
  --tag v0.8.0-rc.1 --sha "$sha_missing_notice" --repo-dir "$fixture" --core-ci success

# --- assets fixture --------------------------------------------------------
assets="$work/assets"
mkdir -p "$assets"
version="0.8.0-rc.1"
for platform in linux-x86_64 linux-arm64 macos-x86_64 macos-arm64; do
  staging="$work/stage-$platform"
  mkdir -p "$staging"
  printf '#!/bin/sh\necho nvim-pilot\n' >"$staging/nvim-pilot"
  chmod +x "$staging/nvim-pilot"
  printf 'license\n' >"$staging/LICENSE"
  tar -czf "$assets/nvim-pilot-v${version}-${platform}.tar.gz" -C "$staging" nvim-pilot LICENSE
  (
    cd "$assets"
    sha256sum "nvim-pilot-v${version}-${platform}.tar.gz" >"nvim-pilot-v${version}-${platform}.tar.gz.sha256"
  )
done
resources_stage="$work/stage-resources"
mkdir -p "$resources_stage/forge/src/nvim_forge" "$resources_stage/lua/nvim-pilot/cockpit" \
  "$resources_stage/skills/nvim-pilot" "$resources_stage/skills/nvim-forge"
printf '{"schema_version":"nvim-pilot-resources/v1"}\n' >"$resources_stage/manifest.json"
printf '[project]\n' >"$resources_stage/forge/pyproject.toml"
printf 'version = 1\n' >"$resources_stage/forge/uv.lock"
printf '' >"$resources_stage/forge/src/nvim_forge/__init__.py"
printf '' >"$resources_stage/lua/nvim-pilot/init.lua"
printf '' >"$resources_stage/lua/nvim-pilot/cockpit/init.lua"
printf 'package = "nvim-pilot"\n' >"$resources_stage/lux.toml"
printf '{}\n' >"$resources_stage/lux.lock"
printf 'license\n' >"$resources_stage/LICENSE"
printf 'notice\n' >"$resources_stage/NOTICE"
printf -- '---\nname: nvim-pilot\n---\n' >"$resources_stage/skills/nvim-pilot/SKILL.md"
printf -- '---\nname: nvim-forge\n---\n' >"$resources_stage/skills/nvim-forge/SKILL.md"
mkdir -p "$resources_stage/plugin" "$resources_stage/.lux/5.1/test-rxlua@0.0.3-1/src"
printf -- '-- plugin entry\n' >"$resources_stage/plugin/nvim_pilot_cockpit.lua"
printf 'return {}\n' >"$resources_stage/.lux/5.1/test-rxlua@0.0.3-1/src/rx.lua"
tar -czf "$assets/nvim-pilot-resources-v${version}.tar.gz" -C "$resources_stage" .
(
  cd "$assets"
  sha256sum "nvim-pilot-resources-v${version}.tar.gz" >"nvim-pilot-resources-v${version}.tar.gz.sha256"
)
expect_ok "four platform archives and resource bundle validate" \
  bash "$script" assets --dir "$assets" --version "$version" --digest-out "$work/digest.txt"
digest="$(tr -d '[:space:]' <"$work/digest.txt")"
[ "${#digest}" -eq 64 ] || fail "digest is not SHA256"
grep -q "^digest=$digest$" "$work/out.txt" || fail "assets did not print digest"

rm "$assets/nvim-pilot-v${version}-macos-arm64.tar.gz"
expect_fail_output "missing platform archive blocks release" "missing platform archive" \
  bash "$script" assets --dir "$assets" --version "$version"
(
  staging="$work/stage-macos-arm64"
  mkdir -p "$staging"
  printf '#!/bin/sh\n' >"$staging/nvim-pilot"
  tar -czf "$assets/nvim-pilot-v${version}-macos-arm64.tar.gz" -C "$staging" nvim-pilot
  cd "$assets"
  sha256sum "nvim-pilot-v${version}-macos-arm64.tar.gz" >"nvim-pilot-v${version}-macos-arm64.tar.gz.sha256"
  printf '0000000000000000000000000000000000000000000000000000000000000000  nvim-pilot-v%s-macos-arm64.tar.gz\n' "$version" >"nvim-pilot-v${version}-macos-arm64.tar.gz.sha256"
)
expect_fail_output "checksum mismatch blocks release" "checksum mismatch" \
  bash "$script" assets --dir "$assets" --version "$version"

# Restore the valid platform archive, then exercise resource bundle failures.
rm -f "$assets/nvim-pilot-v${version}-macos-arm64.tar.gz"
tar -czf "$assets/nvim-pilot-v${version}-macos-arm64.tar.gz" -C "$work/stage-macos-arm64" nvim-pilot LICENSE
(
  cd "$assets"
  sha256sum "nvim-pilot-v${version}-macos-arm64.tar.gz" >"nvim-pilot-v${version}-macos-arm64.tar.gz.sha256"
)
mv "$assets/nvim-pilot-resources-v${version}.tar.gz" "$work/resources-good.tar.gz"
mv "$assets/nvim-pilot-resources-v${version}.tar.gz.sha256" "$work/resources-good.sha256"
expect_fail_output "missing resource archive blocks release" "missing resource archive" \
  bash "$script" assets --dir "$assets" --version "$version"
tar -czf "$assets/nvim-pilot-resources-v${version}.tar.gz" -C "$work/stage-macos-arm64" nvim-pilot LICENSE
(
  cd "$assets"
  sha256sum "nvim-pilot-resources-v${version}.tar.gz" >"nvim-pilot-resources-v${version}.tar.gz.sha256"
)
expect_fail_output "incomplete resource archive blocks release" "lacks manifest.json" \
  bash "$script" assets --dir "$assets" --version "$version"
cp -R "$resources_stage" "$work/stage-resources-no-rx"
rm -rf "$work/stage-resources-no-rx/.lux"
tar -czf "$assets/nvim-pilot-resources-v${version}.tar.gz" -C "$work/stage-resources-no-rx" .
(
  cd "$assets"
  sha256sum "nvim-pilot-resources-v${version}.tar.gz" >"nvim-pilot-resources-v${version}.tar.gz.sha256"
)
expect_fail_output "resource archive without bundled rxlua blocks release" "lacks bundled rxlua" \
  bash "$script" assets --dir "$assets" --version "$version"
mv "$work/resources-good.tar.gz" "$assets/nvim-pilot-resources-v${version}.tar.gz"
cp "$work/resources-good.sha256" "$assets/nvim-pilot-resources-v${version}.tar.gz.sha256"
printf '0000000000000000000000000000000000000000000000000000000000000000  nvim-pilot-resources-v%s.tar.gz\n' "$version" \
  >"$assets/nvim-pilot-resources-v${version}.tar.gz.sha256"
expect_fail_output "corrupt resource checksum blocks release" "checksum mismatch for nvim-pilot-resources" \
  bash "$script" assets --dir "$assets" --version "$version"
mv "$work/resources-good.sha256" "$assets/nvim-pilot-resources-v${version}.tar.gz.sha256"

# --- channel resume/conflict fixtures -------------------------------------
state="$work/state"
printf 'bad\n' >"$work/not-a-tar"
expect_ok "record github channel" \
  bash "$script" record-channel --state-dir "$state" --channel github \
  --version "$version" --digest "$digest"
expect_ok "idempotent retry with same version and digest" \
  bash "$script" record-channel --state-dir "$state" --channel github \
  --version "$version" --digest "$digest"
expect_fail_output "same version different digest stops immediately" "already published content differs" \
  bash "$script" record-channel --state-dir "$state" --channel github \
  --version "$version" --digest "1111111111111111111111111111111111111111111111111111111111111111"
expect_ok "plan retries only missing cargo channel" \
  bash "$script" plan-channels --state-dir "$state" --version "$version" \
  --digest "$digest" --done github
grep -q "remaining: cargo$" "$work/out.txt" || fail "cargo should be the only remaining channel"
if grep -q "remaining: github" "$work/out.txt"; then fail "github was already done"; fi
expect_fail_output "done channel without state file fails" "missing" \
  bash "$script" plan-channels --state-dir "$state" --version "$version" \
  --digest "$digest" --done cargo
expect_fail_output "plan detects state digest mismatch" "already published content differs" \
  bash "$script" plan-channels --state-dir "$state" --version "$version" \
  --digest "2222222222222222222222222222222222222222222222222222222222222222" --done github
expect_ok "record cargo channel" \
  bash "$script" record-channel --state-dir "$state" --channel cargo \
  --version "$version" --digest "$digest"
expect_ok "both channels complete -> none remaining" \
  bash "$script" plan-channels --state-dir "$state" --version "$version" \
  --digest "$digest" --done github,cargo
grep -q "remaining: none" "$work/out.txt" || fail "no channels should remain"

# --- desktop status fixtures ---------------------------------------------
desktop="$work/desktop"
mkdir -p "$desktop"
cat >"$desktop/pass.json" <<EOF
{"sha":"$sha","platform":"macos","status":"PASS","cases":4,"passed":4,"failed":0,"skipped":0,"blocked_reasons":[]}
EOF
cat >"$desktop/blocked.json" <<EOF
{"sha":"$sha","platform":"linux-wayland","status":"BLOCKED","cases":0,"passed":0,"failed":0,"skipped":0,"blocked_reasons":["portal permission not granted"]}
EOF
cat >"$desktop/fail.json" <<EOF
{"sha":"$sha","platform":"macos","status":"FAIL","cases":4,"passed":3,"failed":1,"skipped":0,"blocked_reasons":[]}
EOF
cat >"$desktop/zero.json" <<EOF
{"sha":"$sha","platform":"macos","status":"PASS","cases":0,"passed":0,"failed":0,"skipped":0,"blocked_reasons":[]}
EOF
cat >"$desktop/blocked_with_failure.json" <<EOF
{"sha":"$sha","platform":"macos","status":"BLOCKED","cases":2,"passed":1,"failed":1,"skipped":0,"blocked_reasons":[]}
EOF
expect_ok "desktop PASS releases" \
  bash "$script" desktop-status --file "$desktop/pass.json" --sha "$sha"
grep -q "release_allowed=true" "$work/out.txt" || fail "PASS should allow release"
expect_ok "desktop BLOCKED allows release with disclosure" \
  bash "$script" desktop-status --file "$desktop/blocked.json" --sha "$sha"
grep -q "^BLOCKED:" "$work/out.txt" || fail "BLOCKED status not reported"
grep -q "unverified scope" "$work/out.txt" || fail "BLOCKED disclosure missing"
expect_fail_output "desktop FAIL blocks release" "FAIL:" \
  bash "$script" desktop-status --file "$desktop/fail.json" --sha "$sha"
expect_ok "zero target cases classify as BLOCKED" \
  bash "$script" desktop-status --file "$desktop/zero.json" --sha "$sha"
grep -q "^BLOCKED:" "$work/out.txt" || fail "zero cases should be BLOCKED"
expect_fail_output "any failure dominates BLOCKED" "FAIL:" \
  bash "$script" desktop-status --file "$desktop/blocked_with_failure.json" --sha "$sha"
expect_fail "SHA mismatch is rejected" \
  bash "$script" desktop-status --file "$desktop/pass.json" --sha "deadbeef"

# --- cargo index fixture ---------------------------------------------------
cargo_work="$work/cargo"
mkdir -p "$cargo_work"
crate="$cargo_work/nvim-pilot-0.8.0-rc.1.crate"
printf 'crate-bytes' >"$crate"
crate_sha="$(sha256sum "$crate" | awk '{print $1}')"
index="$cargo_work/index"
[ "$crate_sha" = "" ] && fail "unexpected empty crate sha"
printf '{"name":"nvim-pilot","vers":"0.8.0-rc.1","deps":[],"cksum":"%s","features":{},"yanked":false}\n' "$crate_sha" >"$index"
expect_ok "cargo index checksum verified via file URL" \
  bash "$script" verify-cargo-index --version "$version" --crate-file "$crate" \
  --index-url "file://$index" --retries 1
printf '{"name":"nvim-pilot","vers":"0.8.0-rc.1","deps":[],"cksum":"%s","features":{},"yanked":false}\n' "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" >"$index"
expect_fail_output "cargo same version different content differs" "same version content differs" \
  bash "$script" verify-cargo-index --version "$version" --crate-file "$crate" \
  --index-url "file://$index" --retries 1
printf '{"name":"nvim-pilot","vers":"0.1.0","deps":[],"cksum":"%s","features":{},"yanked":false}\n' "$crate_sha" >"$index"
set +e
bash "$script" verify-cargo-index --version "$version" --crate-file "$crate" \
  --index-url "file://$index" --retries 1 >"$work/out.txt" 2>"$work/err.txt"
rc=$?
set -e
[ "$rc" -eq 2 ] || fail "missing cargo version should exit 2, got $rc"
printf 'ok - %s\n' "missing cargo version is reported as pending"

printf '\nrelease_checks: all checks passed\n'
