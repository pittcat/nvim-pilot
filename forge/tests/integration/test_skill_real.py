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


def _require(name: str) -> str:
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
    lx = shutil.which("lx")
    if lx:
        env["PATH"] = os.pathsep.join([str(Path(lx).parent), env.get("PATH", "")])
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
    assert len(shown_data["files"]) == 9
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
    assert dry_data["plan"]["counts"]["create"] == 9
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
    assert {"basic", "library", "tui", "agent", "rpc"} <= ids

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
    assert len(list((existing / ".agents" / "skills").glob("*/SKILL.md"))) == 10
    assert not list(existing.rglob(f"{SKILL_NAME}/SKILL.md"))
    # Isolated HOME never receives a global Forge skill installation.
    assert not (home / ".claude" / "skills" / SKILL_NAME).exists()
    assert not (home / ".agents" / "skills" / SKILL_NAME).exists()
