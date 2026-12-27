#!/usr/bin/env bash
# Static invariants for CI, desktop acceptance, nightly and release workflows.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
python3 -I - "$repo_root" <<'PY'
import pathlib, re, subprocess, sys

root = pathlib.Path(sys.argv[1])
wf_dir = root / ".github" / "workflows"
failures = []

def check(condition, message):
    if not condition:
        failures.append(message)

# Check the working tree too, so local deletions and new nested files count
# before staging. Ignore build trees and generated template fragments.
entries = {"AGENTS.md", "CLAUDE.md"}
paths = subprocess.check_output(
    ["git", "ls-files", "-co", "--exclude-standard", "-z"], cwd=root
).decode("utf-8", "surrogateescape").split("\0")
found = {name for name in paths if pathlib.Path(name).name.lower() in {"agents.md", "claude.md"}
         and (root / name).is_file()}
check(found == entries, f"expected only root agent entry files, found {sorted(found)}")
if entries <= found:
    agents = (root / "AGENTS.md").read_bytes()
    check(agents == (root / "CLAUDE.md").read_bytes(), "root agent entry files differ")
    # Plain links let agents select a topic. An @ import expands it on startup.
    index = agents.decode("utf-8")
    topics = re.findall(r"\]\((docs/[\w./-]+\.md)\)", index)
    required = {"docs/development.md", "docs/agent-tty.md", "docs/migration.md", "docs/release.md"}
    required.update(f"docs/development/{name}.md" for name in
                    ("integration", "forge", "mcp", "cockpit", "managed", "acceptance", "skills", "install"))
    check(required <= set(topics), f"missing agent topics: {sorted(required - set(topics))}")
    for name in ["AGENTS.md", *topics]:
        path = root / name
        if not path.is_file():
            failures.append(f"missing agent topic: {name}")
            continue
        body = path.read_text(encoding="utf-8")
        check(body.strip(), f"empty agent topic: {name}")
        check(not re.search(r"(?<!\S)@\S+", body), f"eager agent import in {name}")

def read(name):
    path = wf_dir / name
    if not path.is_file():
        failures.append(f"missing workflow: {name}")
        return ""
    return path.read_text(encoding="utf-8")

def split_jobs(text):
    lines = text.splitlines()
    jobs = {}
    in_jobs = False
    current = None
    for line in lines:
        if line == "jobs:":
            in_jobs = True
            continue
        if in_jobs:
            if line and not line.startswith(" "):
                in_jobs = False
                current = None
                continue
            m = re.match(r"^  ([A-Za-z0-9_-]+):\s*$", line)
            if m:
                current = m.group(1)
                jobs[current] = []
                continue
            if current is not None:
                jobs[current].append(line)
    return {name: "\n".join(lines) for name, lines in jobs.items()}

def trigger_block(text):
    lines = text.splitlines()
    out = []
    inside = False
    for line in lines:
        if line == "on:":
            inside = True
            continue
        if inside:
            if line and not line.startswith(" "):
                break
            out.append(line)
    return "\n".join(out)

check((wf_dir / "CD.yaml").exists() is False, "legacy CD.yaml must be removed")

# --- CI --------------------------------------------------------------------
ci = read("CI.yaml")
ci_jobs = split_jobs(ci)
ci_on = trigger_block(ci)
for trigger in ["pull_request:", "workflow_dispatch:", "workflow_call:", "branches: [\"main\"]", "schedule:", "cron:"]:
    check(trigger in ci_on, f"CI.yaml trigger missing: {trigger}")
check("permissions:\n  contents: read" in ci, "CI.yaml must default to contents: read")
check("self-hosted" not in ci, "CI.yaml must not use self-hosted runners")
for job in ["lint", "nix-build-check", "skills-package", "test", "compat-matrix",
            "cockpit-acceptance", "native-ui", "external-agent-tty",
            "trace-viewer-browser", "core-summary"]:
    check(job in ci_jobs, f"CI.yaml missing job: {job}")
for removed in ["desktop-macos", "desktop-linux-wayland"]:
    check(removed not in ci_jobs, f"real desktop job {removed} must live in desktop-acceptance.yaml")
for removed in ["terminal-macos", "terminal-linux-pty", "desktop-linux-x11"]:
    check(removed not in ci_jobs, f"CI.yaml must retire {removed}")
check("xvfb-run" not in ci and "kitty" not in ci and "terminal_pty" not in ci,
      "CI.yaml must not keep retired terminal or X11 jobs")
check("NVIM_PILOT_AGENT_TTY_BIN" in ci_jobs.get("native-ui", "") and
      "u1_native_backend" in ci_jobs.get("native-ui", ""),
      "native-ui job must prove native paths with the external CLI hidden")
check("agent-tty@0.5.0" in ci_jobs.get("external-agent-tty", "") and
      "u1_real_agent_tty" in ci_jobs.get("external-agent-tty", "") and
      "playwright" in ci_jobs.get("external-agent-tty", "") and
      "NVIM_PILOT_AGENT_TTY_STRICT=1" in ci_jobs.get("external-agent-tty", ""),
      "external-agent-tty job must install the released CLI and verify real media in strict mode")
check("accept_trace_viewer_browser.cjs" in ci_jobs.get("trace-viewer-browser", ""),
      "trace-viewer-browser job must run the offline browser acceptance")
check("scripts/check-skills-package.sh" in ci_jobs.get("skills-package", ""),
      "CI.yaml must validate the skills package")
check("scripts/check-skills-package.sh" in ci, "CI.yaml must reference package check")
check("0.11.3" in ci_jobs.get("compat-matrix", ""), "CI.yaml compat matrix must include minimum 0.11.3")
check("stable" in ci_jobs.get("compat-matrix", ""), "CI.yaml compat matrix must include stable Neovim")
check("ubuntu-latest" in ci_jobs.get("compat-matrix", "") and "macos-latest" in ci_jobs.get("compat-matrix", ""),
      "CI.yaml compat matrix must cover Linux and macOS")
check("command -v nvim" in ci_jobs.get("compat-matrix", ""),
      "CI.yaml compat matrix must report the actual nvim path")
check("Nix environment overrode" in ci_jobs.get("compat-matrix", ""),
      "CI.yaml compat matrix must verify Nix does not override selected nvim")
test_job = ci_jobs.get("test", "")
coverage_pos = test_job.find("run-cov")
codecov_pos = test_job.find("codecov/codecov-action")
status_pos = test_job.find("steps.codecov.outcome")
check(0 <= coverage_pos < codecov_pos < status_pos,
      "CI.yaml must run tests, then upload Codecov, then report upload status independently")
check("continue-on-error: true" in test_job, "Codecov upload must not control product test result")
check("upload-artifact" in test_job, "CI.yaml test job must upload evidence artifacts")
check("accept_trace_viewer.py" in test_job, "CI.yaml test job must run offline trace viewer acceptance")
check("tests/release_checks.sh" in ci_jobs.get("lint", ""), "CI lint must run release checks")
check("tests/workflow_checks.sh" in ci_jobs.get("lint", ""), "CI lint must run workflow checks")
check("tests/install_migration.sh" in ci_jobs.get("lint", ""), "CI lint must run install migration tests")
cockpit_job = ci_jobs.get("cockpit-acceptance", "")
check("accept_cockpit.py --run --mode pr" in cockpit_job,
      "CI cockpit-acceptance job must run PR-mode CP matrix")
check("--validate-dir ci-artifacts/cockpit-evidence" in cockpit_job,
      "CI cockpit-acceptance job must validate its evidence shards")
check("ubuntu-latest" in cockpit_job and "0.13.0" in cockpit_job,
      "CI cockpit-acceptance must run on Linux with Neovim 0.13.0")
check("upload-artifact" in cockpit_job and "cockpit-evidence" in cockpit_job,
      "CI cockpit-acceptance must upload evidence artifacts")
core_summary = ci_jobs.get("core-summary", "")
for needed in ["lint", "nix-build-check", "skills-package", "test", "compat-matrix",
               "cockpit-acceptance", "native-ui", "external-agent-tty", "trace-viewer-browser"]:
    check(f"- {needed}" in core_summary, f"core-summary must need {needed}")
check("if: always()" in core_summary, "core-summary must run even when dependencies fail")
check('!= "success"' in core_summary or "!= 'success'" in core_summary,
      "core-summary must fail on skipped/cancelled dependencies")

# --- desktop acceptance ----------------------------------------------------
desktop = read("desktop-acceptance.yaml")
desktop_on = trigger_block(desktop)
check("workflow_dispatch:" in desktop_on, "desktop-acceptance must be manual workflow_dispatch")
for forbidden in ["pull_request:", "push:", "schedule:"]:
    check(forbidden not in desktop_on, f"desktop-acceptance must not trigger on {forbidden}")
check("runs-on: [self-hosted" not in desktop and "runs-on: \"self-hosted" not in desktop and "runs-on: self-hosted" not in desktop, "desktop-acceptance must not register a self-hosted runner")
check("permissions:\n  contents: read" in desktop, "desktop-acceptance must be read-only")
check("secrets." not in desktop, "desktop-acceptance must not consume secrets")
check("git merge-base --is-ancestor" in desktop and "origin/main" in desktop,
      "desktop-acceptance must verify submitted SHA belongs to main")
check("scripts/check-release.sh desktop-status" in desktop,
      "desktop-acceptance must classify result with check-release desktop-status")
check("environment: desktop-acceptance" in desktop,
      "desktop-acceptance must use the protected environment")
check("blocked_reasons" in desktop, "desktop-acceptance must require blocked_reasons")
check("git cat-file -e" in desktop, "desktop-acceptance must verify commit existence")

# --- nightly ---------------------------------------------------------------
nightly = read("nightly.yaml")
nightly_on = trigger_block(nightly)
check("schedule:" in nightly_on and "workflow_dispatch:" in nightly_on,
      "nightly must have schedule and manual trigger")
check("permissions:\n  contents: read" in nightly, "nightly must be read-only")
check("runs-on: [self-hosted" not in nightly and "runs-on: \"self-hosted" not in nightly and "runs-on: self-hosted" not in nightly, "nightly must not use self-hosted runners")
nightly_jobs = split_jobs(nightly)
nightly_body = nightly_jobs.get("nightly", "")
check("command -v nvim" in nightly_body and "nvim --version" in nightly_body,
      "nightly must report the actual nvim path and version")
check("nightly-environment.txt" in nightly_body, "nightly must save environment evidence")
check("scripts/run-test.sh" in nightly_body, "nightly must run the pinned Nix full suite")
check("ui_stress" in nightly_body and "resource_subscriptions" in nightly_body,
      "nightly must run isolated stress tests")
check("upload-artifact" in nightly_body and "retention-days" in nightly_body,
      "nightly must upload evidence with retention")
nightly_cockpit = nightly_jobs.get("cockpit-matrix", "")
check("ubuntu-latest" in nightly_cockpit and "macos-latest" in nightly_cockpit,
      "nightly cockpit-matrix must cover Linux and macOS")
check("accept_cockpit.py --run --mode nightly" in nightly_cockpit and
      "--platform" in nightly_cockpit and "0.13.0" in nightly_cockpit,
      "nightly cockpit-matrix must run the full CP matrix per platform on Neovim 0.13+")
check("NVIM_PILOT_CP24_AUTHORIZED" in nightly_cockpit,
      "nightly cockpit-matrix must run CP24 in the authorized fixed environment")
check("upload-artifact" in nightly_cockpit and "nightly-cockpit" in nightly_cockpit,
      "nightly cockpit-matrix must upload per-platform evidence")
nightly_compat = nightly_jobs.get("compat-core", "")
check("0.11.3" in nightly_compat and "stable" in nightly_compat,
      "nightly compat-core must cover minimum 0.11.3 and stable")
check("cargo test --lib" in nightly_compat and "managed claims require 0.13+" in nightly_compat,
      "nightly compat-core must run core regression and not claim managed matrix on old Neovim")
check("accept_cockpit.py" not in nightly_compat,
      "nightly compat-core must not substitute for the 0.13+ managed matrix")

# --- release ---------------------------------------------------------------
release = read("release.yaml")
release_on = trigger_block(release)
check("push:" in release_on and "tags:" in release_on and '"v*"' in release_on,
      "release must trigger on v* tags")
check("workflow_dispatch:" in release_on, "release must support manual dry-run")
check("permissions:\n  contents: read" in release, "release must default to read-only permissions")
release_jobs = split_jobs(release)
for job in ["validate", "core-ci", "release-preflight", "evidence-gate", "build", "resources", "release-github", "release-cargo", "release-summary"]:
    check(job in release_jobs, f"release.yaml missing job: {job}")
gate = release_jobs.get("evidence-gate", "")
check("accept_cockpit.py --self-test" in gate,
      "release evidence-gate must validate aggregator self-tests")
check("--workflow nightly.yaml --commit \"$SHA\" --status success" in gate,
      "release evidence-gate must require same-commit successful nightly evidence")
check("accept_cockpit.py --run --mode release" in gate and "--validate-dir release-evidence" in gate,
      "release evidence-gate must run and validate release-mode CP evidence including CP24")
joint = (root / "scripts/test-plugin-development.sh").read_text(encoding="utf-8")
for name, job in [("CI", cockpit_job), ("nightly", nightly_cockpit), ("release", gate)]:
    setup = job.find("uses: ./.github/actions/setup-plugin-development")
    run = job.find("bash scripts/test-plugin-development.sh")
    matrix = job.find("accept_cockpit.py --run")
    check(0 <= setup < run < matrix, f"{name} must run joint checks before CP acceptance")
for required in ("tests/e2e/test_pilot.py", "check_junit.py", "tests/cockpit/scripts/test.lua",
                 "--test cockpit_iteration", "--test forge_mcp", "accept_trace_viewer.py"):
    check(required in joint, f"missing joint check: {required}")
check("cargo nextest list --locked --tests --message-format json" in joint and
      "cargo nextest run --locked --profile joint" in joint and
      "scripts/run-parallel-jobs.py" in joint and "NVIM_PILOT_JOBS" in joint,
      "joint script must precompile with nextest and schedule jobs concurrently")
nextest_config = root / ".config" / "nextest.toml"
check(nextest_config.is_file(), "missing .config/nextest.toml")
if nextest_config.is_file():
    nextest_text = nextest_config.read_text(encoding="utf-8")
    check("[profile.joint]" in nextest_text and "[profile.accept]" in nextest_text,
          "nextest.toml must define joint and accept profiles")
    check("fail-fast = false" in nextest_text and "retries = 0" in nextest_text,
          "nextest profiles must disable fail-fast and retries")
    for target in ("forge_cli", "forge_mcp", "cockpit_iteration", "sandbox_lifecycle",
                   "resources_cli", "debug_trace_record", "cockpit_e2e", "cockpit_faults",
                   "cockpit_stress", "cockpit_real_plugin", "skills_catalog",
                   "skills_cli", "skills_install"):
        check(f"binary({target})" in nextest_text,
              f"nextest.toml missing serial test group binding for {target}")
check("pilot-development-benchmark.md" in gate, "release must check benchmark evidence")
accept_src = (root / "tests/accept_cockpit.py").read_text(encoding="utf-8")
check("VARIANT_TESTS" in accept_src and "test(=" in accept_src and "libtest-json" in accept_src and
      "external_observation" in accept_src and "--jobs" in accept_src and "--runner" in accept_src,
      "accept_cockpit.py must bind exact nextest filtersets, variant tests and external cleanup observation")
for candidate_job in ["release-github", "release-cargo"]:
    check("evidence-gate" in release_jobs.get(candidate_job, ""),
          f"{candidate_job} must depend on evidence-gate")
check("evidence-gate" in release_jobs.get("release-summary", "") and
      "needs.evidence-gate.result" in release_jobs.get("release-summary", ""),
      "release-summary must report the evidence gate result")
core_ci = release_jobs.get("core-ci", "")
check("uses: ./.github/workflows/CI.yaml" in core_ci, "release must reuse CI.yaml on the tag SHA")
validate = release_jobs.get("validate", "")
check("scripts/check-release.sh preflight --dry-run" in validate, "release validate must run preflight")
build = release_jobs.get("build", "")
check("self-hosted" not in build, "release build must use hosted runners")
for platform in ["linux-x86_64", "linux-arm64", "macos-x86_64", "macos-arm64"]:
    check(platform in build, f"release build missing platform: {platform}")
check("cargo build --release --locked" in build, "release build must compile locked release binary")
check("GIT_COMMIT_SHA" in build and "SOURCE_DATE_EPOCH" in build,
      "release build must bake commit SHA and reproducible timestamp")
check("skills list | wc -l" in build and "-eq 11" in build,
      "release build must smoke test eleven embedded skills")
check("sha256sum" in build, "release build must generate SHA256 files")
check("tar -czf" in build, "release build must produce archives")
check("secrets." not in build, "release build job must not hold or use publishing secrets")
check("contents: write" not in build, "release build job must not have write permission")
check("gh release create" in release_jobs.get("release-github", ""),
      "release-github must create a draft release")
check("--draft" in release_jobs.get("release-github", "") and
      "--draft=false" in release_jobs.get("release-github", ""),
      "release-github must validate draft assets before publishing")
check("environment: release" in release_jobs.get("release-github", ""),
      "release-github must require the protected release environment")
check("contents: write" in release_jobs.get("release-github", ""),
      "release-github is the only job granted contents: write")
check("already published content differs" in release_jobs.get("release-github", ""),
      "release-github retry must stop when existing content differs")
check("scripts/check-release.sh assets" in release_jobs.get("release-github", ""),
      "release-github must validate assets with check-release.sh")
resources_job = release_jobs.get("resources", "")
check("scripts/build-resources.sh" in resources_job,
      "release resources job must build the matching resource bundle")
check("release-resources" in resources_job,
      "release resources job must upload the resource bundle artifact")
cargo = release_jobs.get("release-cargo", "")
check("environment: release" in cargo, "release-cargo must require the protected release environment")
check("CARGO_REGISTRY_TOKEN" in cargo, "release-cargo must use Cargo token secret")
check("contents: write" not in cargo, "release-cargo does not need repository write")
check("cargo publish" in cargo and "--locked" in cargo,
      "release-cargo must publish the locked crate")
check("verify-cargo-index" in cargo, "release-cargo must verify the sparse index after publishing")
check("already published with matching checksum" in cargo,
      "release-cargo retry must skip matching existing content")
check(".packaged-commit" in cargo, "release-cargo must inject only the expected packaged commit")
summary = release_jobs.get("release-summary", "")
check("if: always()" in summary, "release summary must always run")
check("dry_run" in summary, "release summary must report dry-run mode")

# --- referenced scripts exist ---------------------------------------------
for rel in [
    ".github/actions/setup-plugin-development/action.yaml",
    "scripts/check-release.sh",
    "scripts/check-skills-package.sh",
    "tests/release_checks.sh",
    "tests/install_migration.sh",
    "tests/workflow_checks.sh",
    "tests/accept_cockpit.py",
    "tests/bench_cockpit.py",
    "docs/reports/cockpit-baseline.md",
    "docs/reports/pilot-development-benchmark.md",
]:
    check((root / rel).is_file(), f"referenced script missing: {rel}")

if failures:
    for item in failures:
        print(f"FAIL: {item}", file=sys.stderr)
    sys.exit(1)
print("workflow_checks: all invariants passed")
PY
