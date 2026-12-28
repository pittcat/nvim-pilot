"""Real CLI integration tests for the global nvim-forge skill and guided workflow."""

from __future__ import annotations

import json
import os
import shutil
import subprocess
from pathlib import Path

import pytest

from nvim_forge.adapters import LuxAdapter, minimal_env
from nvim_forge.scaffolding.naming import normalize_names
from nvim_forge.skill_bundle import MANIFEST_NAME, REQUIRED_REFERENCES, SKILL_NAME

pytestmark = pytest.mark.real_tools

REPO_ROOT = Path(__file__).resolve().parents[2]


def _pilot_binary() -> str:
    configured = os.environ.get("NVIM_PILOT_BIN")
    if configured and Path(configured).is_file():
        return configured
    built = REPO_ROOT.parent / "target" / "debug" / "nvim-pilot"
    if built.is_file():
        return str(built)
    found = shutil.which("nvim-pilot")
    if found:
        return found
    pytest.skip("required real tool not available on PATH: nvim-pilot")
    raise AssertionError("unreachable")


def _require(name: str) -> str:
    if name == "nvim-pilot":
        return _pilot_binary()
    found = shutil.which(name)
    if not found:
        pytest.skip(f"required real tool not available on PATH: {name}")
    return found


def _console_script() -> Path:
    candidate = REPO_ROOT / ".venv" / "bin" / "nvim-forge"
    if candidate.exists():
        return candidate
    found = shutil.which("nvim-forge")
    if found:
        return Path(found)
    raise AssertionError("nvim-forge console script not found")


def _snapshot(root: Path) -> dict[str, tuple[int, int]]:
    result: dict[str, tuple[int, int]] = {}
    if not root.exists():
        return result
    for path in sorted(root.rglob("*")):
        try:
            stat = path.stat()
        except OSError:
            continue
        result[str(path.relative_to(root))] = (stat.st_size, stat.st_mtime_ns)
    return result


def _run_cli(
    args: list[str],
    *,
    cwd: Path,
    env_extra: dict[str, str] | None = None,
    timeout: float = 180.0,
) -> subprocess.CompletedProcess[str]:
    env = minimal_env(dict(os.environ))
    env.pop("HTTP_PROXY", None)
    env.pop("HTTPS_PROXY", None)
    env.pop("http_proxy", None)
    env.pop("https_proxy", None)
    pilot = REPO_ROOT.parent / "target" / "debug" / "nvim-pilot"
    prefix = []
    if pilot.is_file():
        prefix.append(str(pilot.parent))
    lx = shutil.which("lx")
    if lx:
        prefix.append(str(Path(lx).parent))
    if prefix:
        env["PATH"] = os.pathsep.join([*prefix, env.get("PATH", "")])
    if env_extra:
        env.update(env_extra)
    return subprocess.run(
        [str(_console_script()), *args],
        cwd=cwd,
        env=env,
        capture_output=True,
        text=True,
        timeout=timeout,
        check=False,
    )


def test_real_skill_cli_list_show_install_dry_run_conflict_uninstall(
    tmp_path: Path,
) -> None:
    home = Path.home()
    watched = [
        home / ".claude" / "skills" / SKILL_NAME,
        home / ".agents" / "skills" / SKILL_NAME,
    ]
    before = _snapshot_tree(watched)

    listed = _run_cli(["skill", "list", "--json"], cwd=tmp_path)
    assert listed.returncode == 0, listed.stderr
    payload = json.loads(listed.stdout)
    assert payload["status"] == "ok"
    skills = payload["data"]["skills"]
    assert any(item["name"] == SKILL_NAME for item in skills)

    shown = _run_cli(["skill", "show", SKILL_NAME, "--json"], cwd=tmp_path)
    assert shown.returncode == 0, shown.stderr
    shown_data = json.loads(shown.stdout)["data"]
    assert shown_data["name"] == SKILL_NAME
    assert shown_data["skill_md"].startswith("---\n")
    assert len(shown_data["files"]) == 10
    unknown = _run_cli(["skill", "show", "not-a-skill", "--json"], cwd=tmp_path)
    assert unknown.returncode == 2
    assert json.loads(unknown.stdout)["status"] == "error"

    target = tmp_path / "user skills space" / "skills"
    dry = _run_cli(
        ["skill", "install", "--target-dir", str(target), "--dry-run", "--json"],
        cwd=tmp_path,
    )
    assert dry.returncode == 0, dry.stderr
    dry_data = json.loads(dry.stdout)["data"]
    assert dry_data["dry_run"] is True
    assert dry_data["installed"] is False
    assert dry_data["plan"]["counts"]["create"] == 10
    assert not target.exists()

    installed = _run_cli(["skill", "install", "--target-dir", str(target), "--json"], cwd=tmp_path)
    assert installed.returncode == 0, installed.stderr
    installed_data = json.loads(installed.stdout)["data"]
    assert installed_data["status"] == "installed"
    skill_dir = target / SKILL_NAME
    assert (skill_dir / "SKILL.md").is_file()
    assert (skill_dir / MANIFEST_NAME).is_file()
    assert json.loads((skill_dir / MANIFEST_NAME).read_text(encoding="utf-8"))["version"]
    for ref in REQUIRED_REFERENCES:
        assert (skill_dir / ref).is_file(), ref

    installed_skill_md = (skill_dir / "SKILL.md").read_text(encoding="utf-8")
    installed_mcp = (skill_dir / "references" / "mcp-integration.md").read_text(encoding="utf-8")
    compact_skill_md = " ".join(installed_skill_md.split())
    compact_mcp = " ".join(installed_mcp.split())
    assert "--no-mcp" in compact_skill_md
    assert "nvim-plugin-dev" in compact_skill_md
    assert "nvim-debug" in compact_skill_md
    assert "nvim-pilot" in compact_skill_md
    assert "authorization" in compact_skill_md or "authorized" in compact_skill_md
    assert "unverified" in compact_skill_md
    assert "never auto-install" in compact_skill_md
    assert "agent-tty" not in compact_skill_md.lower()
    assert "40384662369322a4f7dfa9323f91e8b0b17b33f0" not in compact_mcp
    assert "startup_timeout_ms" not in compact_mcp
    assert "cleanup.process_reaped" not in compact_mcp
    assert "nvim-performance" in compact_mcp
    assert "core" in compact_mcp and "optional" in compact_mcp
    assert "install --dry-run" in compact_mcp
    assert "does not prove they are installed" in compact_mcp
    assert "authorization" in compact_mcp
    installed_release = (skill_dir / "references" / "release.md").read_text(encoding="utf-8")
    installed_templates_ref = (skill_dir / "references" / "templates.md").read_text(
        encoding="utf-8"
    )
    assert "doc/tags" in installed_release and "helptags_missing" in installed_release
    assert "existing_rockspec_preserved" in installed_release
    assert "source_owner_placeholder" in installed_templates_ref
    assert "verify_install_skipped" in installed_templates_ref
    installed_testing = (skill_dir / "references" / "testing.md").read_text(encoding="utf-8")
    compact_testing = " ".join(installed_testing.split())
    assert "cquit 1" in compact_testing
    assert "own process group" in compact_testing
    assert ".agents/rules/testing.md" in compact_testing
    assert "tests/scenarios/panel.md" in compact_testing
    assert "tests/scenarios/stream.md" in compact_testing
    assert "nvim-plugin-dev" in compact_testing
    assert "unverified" in compact_testing
    assert "never require an optional terminal automation tool" in compact_testing
    for forbidden in ("agent-tty", "AGENT_TTY_HOME", "result.ok", "Chromium"):
        assert forbidden not in compact_testing, forbidden
    installed_layout = (skill_dir / "references" / "project-layout.md").read_text(encoding="utf-8")
    assert "tests/scenarios/*.md" in installed_layout
    assert ".agents/rules/testing.md" in installed_layout
    assert "interactive-testing.md" in installed_layout
    assert "historical" in installed_layout
    assert "agent-tty" not in installed_layout.lower()
    # Scenario and rule paths named by the guidance resolve in a generated project.
    assert "tests/scenarios/panel.md" in installed_testing
    assert "tests/scenarios/stream.md" in installed_testing
    assert ".agents/rules/testing.md" in installed_skill_md
    assert "tests/scenarios/panel.md" in installed_skill_md
    assert "tests/scenarios/stream.md" in installed_skill_md
    assert "agent-tty" not in installed_skill_md.lower()

    unchanged = _run_cli(["skill", "install", "--target-dir", str(target), "--json"], cwd=tmp_path)
    assert unchanged.returncode == 0, unchanged.stderr
    assert json.loads(unchanged.stdout)["data"]["status"] == "unchanged"

    skill_md = skill_dir / "SKILL.md"
    original = skill_md.read_text(encoding="utf-8")
    skill_md.write_text("# locally modified\n", encoding="utf-8")
    conflict = _run_cli(["skill", "install", "--target-dir", str(target), "--json"], cwd=tmp_path)
    assert conflict.returncode == 1
    conflict_payload = json.loads(conflict.stdout)
    assert conflict_payload["error"]["code"] == "skill_conflict"
    conflicts = conflict_payload["error"]["details"]["plan"]["conflicts"]
    assert any(item["path"] == "SKILL.md" for item in conflicts)
    assert skill_md.read_text(encoding="utf-8") == "# locally modified\n"
    skill_md.write_text(original, encoding="utf-8")

    uninstalled = _run_cli(
        ["skill", "uninstall", "--target-dir", str(target), "--json"], cwd=tmp_path
    )
    assert uninstalled.returncode == 0, uninstalled.stderr
    uninstall_data = json.loads(uninstalled.stdout)["data"]
    assert uninstall_data["status"] == "removed"
    assert not skill_dir.exists()

    after = _snapshot_tree(watched)
    assert after == before


def _snapshot_tree(paths: list[Path]) -> dict[str, object]:
    result: dict[str, object] = {}
    for path in paths:
        if not path.exists():
            result[str(path)] = None
            continue
        result[str(path)] = sorted(
            (str(item.relative_to(path)), item.stat().st_size) for item in path.rglob("*")
        )
    return result


def test_real_skill_guided_demo_templates_new_doctor_test_and_init_preview(
    tmp_path: Path,
) -> None:
    lx = _require("lx")
    _require("nvim")
    _require("nvim-pilot")
    home = tmp_path / "home"
    (home / ".config").mkdir(parents=True)
    env = {
        "HOME": str(home),
        "XDG_CONFIG_HOME": str(home / ".config"),
        "XDG_DATA_HOME": str(home / ".local" / "share"),
        "XDG_STATE_HOME": str(home / ".local" / "state"),
        "XDG_CACHE_HOME": str(home / ".cache"),
    }

    templates = _run_cli(["templates", "--json"], cwd=tmp_path, env_extra=env)
    assert templates.returncode == 0, templates.stderr
    ids = {item["id"] for item in json.loads(templates.stdout)["data"]["templates"]}
    assert {"basic", "library", "tui", "agent", "rpc", "cli"} <= ids

    created = _run_cli(
        ["new", "skill-demo.nvim", "--template", "basic", "--json"],
        cwd=tmp_path,
        env_extra=env,
    )
    assert created.returncode == 0, created.stderr
    project = tmp_path / "skill-demo.nvim"
    assert (project / ".mcp.json").is_file()
    assert (project / ".agents" / "skills").is_dir()
    assert not list(project.rglob(f"{SKILL_NAME}/SKILL.md"))
    project_agents = (project / "AGENTS.md").read_text(encoding="utf-8")
    assert ".agents/rules/testing.md" in project_agents
    assert ".agents/rules/debugging.md" in project_agents
    assert ".agents/rules/interactive-testing.md" not in project_agents
    assert not (project / ".agents" / "rules" / "interactive-testing.md").exists()
    for path in (project / ".agents" / "rules").glob("*.md"):
        owned = path.read_text(encoding="utf-8").lower()
        assert "agent-tty" not in owned and "agent_tty" not in owned, path
    # Upstream skills may mention optional tooling in their own text; Forge does
    # not scan or rewrite that content and still reports the install complete.
    upstream_texts = " ".join(
        path.read_text(encoding="utf-8", errors="replace")
        for path in (project / ".agents" / "skills").rglob("*.md")
    )
    assert upstream_texts
    for template_id, scenario_name in (("tui", "panel.md"), ("agent", "stream.md")):
        guide_name = f"guide-{template_id}.nvim"
        guided = _run_cli(
            ["new", guide_name, "--template", template_id, "--no-mcp", "--json"],
            cwd=tmp_path,
            env_extra=env,
        )
        assert guided.returncode == 0, guided.stderr
        guided_project = tmp_path / guide_name
        names = normalize_names(guide_name)
        scenario_file = guided_project / "tests" / "scenarios" / scenario_name
        assert scenario_file.is_file()
        scenario_text = scenario_file.read_text(encoding="utf-8")
        assert names.command_name in scenario_text
        assert names.namespace in scenario_text
        assert f"tests/scenarios/{scenario_name}" in (guided_project / "AGENTS.md").read_text(
            encoding="utf-8"
        )
        assert "agent-tty" not in (guided_project / "lux.toml").read_text(encoding="utf-8")
        assert "agent-tty" not in scenario_text.lower()
        assert not (guided_project / ".mcp.json").exists()

    doctor = _run_cli(["doctor", "--json"], cwd=project, env_extra=env)
    assert doctor.returncode == 0, doctor.stderr
    doctor_data = json.loads(doctor.stdout)["data"]
    assert doctor_data["required_ok"] is True
    assert doctor_data["project"]["detected"] is True

    # Real lx sync (direct without flaky proxy) then Forge test as in the skill workflow.
    sync_sandbox = tmp_path / "sync-sandbox"
    (sync_sandbox / "home").mkdir(parents=True)
    sync_env = LuxAdapter.sandbox_env(sync_sandbox, base=dict(os.environ), include_proxy=False)
    sync_env["PATH"] = os.pathsep.join([str(Path(lx).parent), sync_env.get("PATH", "")])
    sync = LuxAdapter(lx, env=sync_env, timeout=120).sync(project)
    assert sync.ok, sync.summary()
    tested = _run_cli(["test", "--suite", "unit", "--json"], cwd=project, env_extra=env)
    assert tested.returncode == 0, tested.stderr
    test_data = json.loads(tested.stdout)["data"]
    assert test_data["state"] == "passed"
    assert test_data["counts"]["passed"] == 7

    # Existing project: preview init first (no write), then fill missing files/MCP.
    existing = tmp_path / "existing.nvim"
    (existing / "lua" / "existing").mkdir(parents=True)
    custom_init = existing / "lua" / "existing" / "init.lua"
    custom_init.write_text("return { custom = true }\n", encoding="utf-8")
    plugin_dir = existing / "plugin"
    plugin_dir.mkdir()
    (plugin_dir / "existing.lua").write_text("-- manual entry\n", encoding="utf-8")
    before = {
        str(path.relative_to(existing)): path.read_text(encoding="utf-8", errors="replace")
        for path in sorted(existing.rglob("*"))
        if path.is_file()
    }
    preview = _run_cli(
        ["init", "--path", str(existing), "--dry-run", "--json"],
        cwd=tmp_path,
        env_extra=env,
    )
    assert preview.returncode == 0, preview.stderr
    preview_data = json.loads(preview.stdout)["data"]
    assert preview_data["dry_run"] is True
    assert any(item["status"] == "preserved" for item in preview_data["files"])
    after_preview = {
        str(path.relative_to(existing)): path.read_text(encoding="utf-8", errors="replace")
        for path in sorted(existing.rglob("*"))
        if path.is_file()
    }
    assert after_preview == before

    filled = _run_cli(["init", "--path", str(existing), "--json"], cwd=tmp_path, env_extra=env)
    assert filled.returncode == 0, filled.stderr
    assert custom_init.read_text(encoding="utf-8") == "return { custom = true }\n"
    assert (existing / ".mcp.json").is_file()
    assert (existing / ".codex" / "config.toml").is_file()
    assert len(list((existing / ".agents" / "skills").glob("*/SKILL.md"))) == 11
    assert not list(existing.rglob(f"{SKILL_NAME}/SKILL.md"))
    # Isolated HOME never receives a global Forge skill installation.
    assert not (home / ".claude" / "skills" / SKILL_NAME).exists()
    assert not (home / ".agents" / "skills" / SKILL_NAME).exists()


@pytest.mark.parametrize("mode", ["fresh", "upgrade"])
def test_installed_forge_skill_guides_cli_success_and_missing_tool(
    tmp_path: Path, mode: str
) -> None:
    import hashlib
    import re

    nvim = _require("nvim")
    pilot = shutil.which("nvim-pilot")
    repo_pilot = REPO_ROOT.parent / "target" / "debug" / "nvim-pilot"
    if repo_pilot.is_file():
        pilot = str(repo_pilot)
    if not pilot:
        pytest.skip("nvim-pilot binary not available for default project skill install")

    home = tmp_path / "skill-home"
    (home / ".config").mkdir(parents=True)
    (home / ".local" / "share").mkdir(parents=True)
    env = {
        "HOME": str(home),
        "XDG_CONFIG_HOME": str(home / ".config"),
        "XDG_DATA_HOME": str(home / ".local" / "share"),
        "NVIM_FORGE_NVIM": nvim,
        "NVIM_FORGE_NVIM_PILOT": pilot,
        "PATH": os.pathsep.join([str(Path(nvim).parent), str(Path(pilot).parent)]),
    }
    skill_dir = tmp_path / f"installed-skill-{mode}"

    if mode == "upgrade":
        first = _run_cli(
            ["skill", "install", "--target-dir", str(skill_dir), "--json"],
            cwd=tmp_path,
            env_extra=env,
        )
        assert first.returncode == 0, first.stderr
        stale_ref = skill_dir / SKILL_NAME / "references" / "cli.md"
        stale_text = "stale pre-upgrade cli reference\n"
        stale_ref.write_text(stale_text, encoding="utf-8")
        manifest_file = skill_dir / SKILL_NAME / MANIFEST_NAME
        manifest_data = json.loads(manifest_file.read_text(encoding="utf-8"))
        for entry in manifest_data["files"]:
            if entry["path"] == "references/cli.md":
                entry["sha256"] = hashlib.sha256(stale_text.encode("utf-8")).hexdigest()
        manifest_file.write_text(json.dumps(manifest_data, indent=2) + "\n", encoding="utf-8")

    preview = _run_cli(
        ["skill", "install", "--target-dir", str(skill_dir), "--dry-run", "--json"],
        cwd=tmp_path,
        env_extra=env,
    )
    assert preview.returncode == 0, preview.stderr
    if mode == "fresh":
        assert not skill_dir.exists()
    else:
        preview_payload = json.loads(preview.stdout)
        assert preview_payload["data"]["plan"]["counts"]["update"] >= 1
        assert "stale pre-upgrade" in (skill_dir / SKILL_NAME / "references" / "cli.md").read_text(
            encoding="utf-8"
        )

    installed = _run_cli(
        ["skill", "install", "--target-dir", str(skill_dir), "--json"],
        cwd=tmp_path,
        env_extra=env,
    )
    assert installed.returncode == 0, installed.stderr

    skill_root = skill_dir / SKILL_NAME
    skill_md = (skill_root / "SKILL.md").read_text(encoding="utf-8")
    cli_ref = (skill_root / "references" / "cli.md").read_text(encoding="utf-8")
    templates_ref = (skill_root / "references" / "templates.md").read_text(encoding="utf-8")
    assert "cli" in skill_md
    assert "One-shot CLI template" in cli_ref
    assert "`cli`" in templates_ref
    for needle in ("spawn_error", "exit_error", "invalid_output", "timeout", "cancelled", "parse"):
        assert needle in cli_ref, needle
    assert "stale pre-upgrade" not in cli_ref

    # Follow the installed skill: preview dry-run, then create with default MCP skills.
    name = f"skill-cli-{mode}.nvim"
    names = normalize_names(name)
    project = tmp_path / name
    dry = _run_cli(
        ["new", name, "--template", "cli", "--path", str(tmp_path), "--dry-run", "--json"],
        cwd=tmp_path,
        env_extra=env,
    )
    assert dry.returncode == 0, dry.stderr
    assert not project.exists()

    created = _run_cli(
        ["new", name, "--template", "cli", "--path", str(tmp_path), "--json"],
        cwd=tmp_path,
        env_extra=env,
    )
    assert created.returncode == 0, created.stdout + created.stderr
    assert (project / ".mcp.json").is_file()
    assert not list(project.rglob(f"{SKILL_NAME}/SKILL.md")), (
        "global nvim-forge skill was written into generated project"
    )
    assert (project / "scripts" / "mock_cli.lua").is_file()

    # Run smoke via skill-documented command without lx sync or global PATH mutation.
    smoke = _run_cli(["test", "--suite", "smoke", "--json"], cwd=project, env_extra=env)
    assert smoke.returncode == 0, smoke.stdout + smoke.stderr

    # Extract and run the installed skill's self-check block verbatim (substituting namespace).
    match = re.search(
        r"<!-- skill-cli-check:start -->\s*```bash\n(.*?)```",
        cli_ref,
        re.DOTALL,
    )
    assert match is not None, "installed cli.md lacks self-check block"
    script = match.group(1).replace("<namespace>", names.namespace)
    run_env = minimal_env(dict(os.environ))
    run_env["PATH"] = os.pathsep.join(
        [str(Path(nvim).parent), os.environ.get("PATH", "/usr/bin:/bin")]
    )
    proc = subprocess.run(
        ["/bin/bash", "-c", script],
        cwd=project,
        env=run_env,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr
    assert "SKILL_CLI_CHECK_OK" in proc.stdout

    # Skill stays outside the generated project and outside HOME skill roots.
    assert not (home / ".claude" / "skills" / SKILL_NAME).exists()
    assert not (home / ".agents" / "skills" / SKILL_NAME).exists()


def test_isolated_skill_composition_upgrade_user_edits_and_removal(tmp_path: Path) -> None:
    import re

    outside = tmp_path / "outside source 中文"
    outside.mkdir()
    skill_target = outside / "user-skills"
    installed = _run_cli(
        ["skill", "install", "--target-dir", str(skill_target), "--json"],
        cwd=outside,
    )
    assert installed.returncode == 0, installed.stderr
    skill_dir = skill_target / SKILL_NAME
    comp = skill_dir / "references" / "composition.md"
    assert comp.is_file()
    comp_text = comp.read_text(encoding="utf-8")
    for needle in (
        "Composing",
        "template_ambiguous",
        "basic` + `library",
        "cli` + `tui",
        "agent` + `rpc",
        "mock_cli.lua",
    ):
        assert (
            needle in comp_text or needle.replace("Composing", "composition") in comp_text.lower()
        ), needle

    # All references/*.md links in installed SKILL.md resolve inside the installed skill.
    skill_md = (skill_dir / "SKILL.md").read_text(encoding="utf-8")
    refs = set(re.findall(r"references/[A-Za-z0-9_.-]+\.md", skill_md))
    assert "references/composition.md" in refs
    # managed-development.md belongs to the upstream nvim-plugin-dev skill.
    for ref in refs - {"references/managed-development.md"}:
        assert (skill_dir / ref).is_file(), ref

    # Simulate upgrade from a previous version lacking composition.md: restore
    # unmodified managed files, create new composition.md, preserve user extra note.
    comp.unlink()
    manifest_path = skill_dir / MANIFEST_NAME
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    manifest["files"] = [
        entry for entry in manifest["files"] if entry["path"] != "references/composition.md"
    ]
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    user_note = skill_dir / "my-team-notes.md"
    user_note.write_text("USER KEPT NOTE\n", encoding="utf-8")

    upgraded = _run_cli(
        ["skill", "install", "--target-dir", str(skill_target), "--json"],
        cwd=outside,
    )
    assert upgraded.returncode == 0, upgraded.stderr
    assert comp.is_file()
    assert user_note.read_text(encoding="utf-8") == "USER KEPT NOTE\n"

    # User-edited managed reference conflicts without force and is not overwritten.
    comp.write_text(comp_text + "\nUSER_EDITED_COMPOSITION\n", encoding="utf-8")
    conflicted = _run_cli(
        ["skill", "install", "--target-dir", str(skill_target), "--json"],
        cwd=outside,
    )
    assert conflicted.returncode != 0
    assert "USER_EDITED_COMPOSITION" in comp.read_text(encoding="utf-8")
    assert user_note.read_text(encoding="utf-8") == "USER KEPT NOTE\n"

    # Generate a cli plugin while global skill exists, then remove global skill
    # and confirm the project still runs native smoke and default CLI commands.
    project = outside / "standalone-plugin.nvim"
    nvim = _require("nvim")
    generated = _run_cli(
        [
            "new",
            str(project.name),
            "--template",
            "cli",
            "--path",
            str(outside),
            "--no-mcp",
            "--json",
        ],
        cwd=outside,
        env_extra={"NVIM_FORGE_NVIM": nvim},
    )
    assert generated.returncode == 0, generated.stderr
    # Uninstall preserves user-modified managed files in kept_modified.
    kept = _run_cli(
        ["skill", "uninstall", "--target-dir", str(skill_target), "--json"],
        cwd=outside,
    )
    assert kept.returncode == 0, kept.stderr
    assert "references/composition.md" in json.loads(kept.stdout)["data"]["kept_modified"]
    assert "USER_EDITED_COMPOSITION" in comp.read_text(encoding="utf-8")

    # A separate clean install uninstalls cleanly; extra user notes survive uninstall.
    clean_target = outside / "clean-user-skills"
    clean_install = _run_cli(
        ["skill", "install", "--target-dir", str(clean_target), "--json"],
        cwd=outside,
    )
    assert clean_install.returncode == 0, clean_install.stderr
    clean_skill = clean_target / SKILL_NAME
    clean_comp = clean_skill / "references" / "composition.md"
    (clean_skill / "user-note.md").write_text("KEEP EXTRA\n", encoding="utf-8")
    removed = _run_cli(
        ["skill", "uninstall", "--target-dir", str(clean_target), "--json"],
        cwd=outside,
    )
    assert removed.returncode == 0, removed.stderr
    assert not clean_comp.exists()
    assert not (clean_skill / MANIFEST_NAME).exists()
    assert (clean_skill / "user-note.md").read_text(encoding="utf-8") == "KEEP EXTRA\n"

    smoke = subprocess.run(
        [nvim, "--headless", "--clean", "-u", "tests/minimal_init.lua", "-l", "tests/smoke.lua"],
        cwd=project,
        env=minimal_env(dict(os.environ)),
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    assert smoke.returncode == 0, smoke.stdout + smoke.stderr
    assert "smoke: ok" in smoke.stdout + smoke.stderr
    # Global-only boundary: never copied into generated project even before removal.
    assert not (project / ".agents/skills/nvim-forge").exists()
    assert not (project / ".claude/skills/nvim-forge").exists()
