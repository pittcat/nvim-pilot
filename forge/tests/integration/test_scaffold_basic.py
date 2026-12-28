"""Real-tool integration tests for basic template generation and init."""

from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import subprocess
import tomllib
from collections.abc import Sequence
from pathlib import Path

import pytest

from nvim_forge.adapters import (
    CommandResult,
    CommandRunner,
    LuxAdapter,
    NvimPilotAdapter,
    minimal_env,
)
from nvim_forge.adapters.nvim_pilot import CORE_SKILLS
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.errors import (
    EnvironmentProblemError,
    PathSafetyError,
    ProjectExistsError,
    ScaffoldConflictError,
)
from nvim_forge.scaffolding.manifest import load_template
from nvim_forge.scaffolding.mcp import expected_skill_hashes
from nvim_forge.scaffolding.naming import normalize_names
from nvim_forge.workflows.scaffold import (
    PROJECT_METADATA,
    run_init,
    run_new,
)

pytestmark = pytest.mark.real_tools


@pytest.fixture()
def tool_paths() -> dict[str, str]:
    paths: dict[str, str] = {}
    for key, name in (("nvim", "nvim"), ("lx", "lx"), ("git", "git"), ("nvim_pilot", "nvim-pilot")):
        found = shutil.which(name)
        if not found:
            pytest.skip(f"required real tool not available on PATH: {name}")
        paths[key] = found
    return paths


def _config(
    tmp_path: Path,
    tool_paths: dict[str, str],
    *,
    path_env: str | None = None,
    with_mcp: bool = True,
) -> AppConfig:
    env = minimal_env(dict(os.environ))
    if path_env is not None:
        env["PATH"] = path_env
    return AppConfig(
        cwd=tmp_path,
        env=env,
        tools=ToolPaths(
            nvim=tool_paths["nvim"],
            lx=tool_paths["lx"],
            git=tool_paths["git"],
            nvim_pilot=tool_paths["nvim_pilot"] if with_mcp else None,
        ),
    )


def _snapshot(root: Path) -> dict[str, str]:
    result: dict[str, str] = {}
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames.sort()
        filenames.sort()
        for dirname in dirnames:
            rel = os.path.relpath(Path(dirpath) / dirname, root)
            result[rel] = "dir"
        for filename in filenames:
            path = Path(dirpath) / filename
            rel = os.path.relpath(path, root)
            if path.is_symlink():
                result[rel] = "symlink:" + os.readlink(path)
            else:
                result[rel] = "file:" + hashlib.sha256(path.read_bytes()).hexdigest()
    return result


def _sandbox_env(root: Path) -> dict[str, str]:
    home = root / "home"
    for sub in (".config", ".local/share", ".local/state", ".cache"):
        (home / sub).mkdir(parents=True, exist_ok=True)
    env = minimal_env(dict(os.environ))
    env.update(
        {
            "HOME": str(home),
            "XDG_CONFIG_HOME": str(home / ".config"),
            "XDG_DATA_HOME": str(home / ".local/share"),
            "XDG_STATE_HOME": str(home / ".local/state"),
            "XDG_CACHE_HOME": str(home / ".cache"),
        }
    )
    return env


def _run_smoke(nvim: str, project: Path, cwd: Path, sandbox: Path) -> CommandResult:
    script = json.dumps(str(project / "tests" / "smoke.lua"), ensure_ascii=False)
    init = str(project / "tests" / "minimal_init.lua")
    return CommandRunner().run(
        [
            nvim,
            "--headless",
            "-u",
            init,
            "-c",
            f"lua dofile({script})",
            "-c",
            "qa!",
        ],
        cwd=cwd,
        env=_sandbox_env(sandbox),
        timeout=60,
    )


def test_new_default_generates_verified_basic_project(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    parent = tmp_path / "工作 space" / "projects"
    parent.mkdir(parents=True)
    config = _config(tmp_path, tool_paths)
    result = run_new(config, name="awesome.nvim", path=parent)
    assert result.ok, result.message
    assert result.data is not None
    target = parent / "awesome.nvim"
    assert result.data["names"] == {
        "project_name": "awesome.nvim",
        "repo_name": "awesome.nvim",
        "namespace": "awesome",
        "module": "awesome",
        "plugin_file": "plugin/awesome.lua",
        "command_name": "AwesomeStatus",
        "rock_package": "awesome",
        "entry_module": "awesome",
    }
    assert Path(result.data["target"]) == target
    assert result.data["mcp"]["enabled"] is True
    assert result.data["mcp"]["installed"] is True
    assert set(result.data["mcp"]["skills"]) == {".agents/skills", ".claude/skills"}
    assert all(count > 0 for count in result.data["mcp"]["skills"].values())
    assert "trust" in (result.data["mcp"]["pending_client_confirmation"] or "")
    assert result.data["git"]["initialized"] is True
    assert (target / ".git").is_dir()

    manifest = load_template("basic")
    expected_paths = [item.output.replace("{{ namespace }}", "awesome") for item in manifest.files]
    for rel in expected_paths:
        path = target / rel
        assert path.is_file(), rel
        content = path.read_text(encoding="utf-8")
        assert content.endswith("\n"), rel
        assert "\r" not in content, rel
        assert "{{" not in content and "{%" not in content and "{#" not in content, rel
        assert str(Path.home()) not in content, rel
        assert "nvim-forge" not in rel
    assert (target / "AGENTS.md").read_text(encoding="utf-8") == (target / "CLAUDE.md").read_text(
        encoding="utf-8"
    )
    agent_text = (target / "AGENTS.md").read_text(encoding="utf-8")
    for rule in manifest.rules:
        assert rule in agent_text
        assert (target / rule).is_file()
    assert not (target / ".agents/skills/nvim-forge").exists()
    assert not (target / ".claude/skills/nvim-forge").exists()

    claude_config = json.loads((target / ".mcp.json").read_text(encoding="utf-8"))
    server = claude_config["mcpServers"]["nvim"]
    assert server == {"type": "stdio", "command": "nvim-pilot", "args": ["--connect", "auto"]}
    codex_config = tomllib.loads((target / ".codex/config.toml").read_text(encoding="utf-8"))
    assert codex_config["mcp_servers"]["nvim"]["command"] == "nvim-pilot"
    assert codex_config["mcp_servers"]["nvim"]["args"] == ["--connect", "auto"]
    agents_hashes = expected_skill_hashes(target / ".agents/skills")
    claude_hashes = expected_skill_hashes(target / ".claude/skills")
    assert agents_hashes
    assert agents_hashes == claude_hashes
    for name in CORE_SKILLS:
        assert f"{name}/SKILL.md" in agents_hashes
    assert any(path.endswith("/SKILL.md") for path in agents_hashes)
    # Forge-owned rendered rules never mention optional terminal tools even
    # though upstream skill texts may.
    for rule in manifest.rules:
        owned = (target / rule).read_text(encoding="utf-8").lower()
        assert "agent-tty" not in owned and "agent_tty" not in owned, rule

    # Real smoke test from an outside cwd with isolated HOME (no user config).
    smoke = _run_smoke(tool_paths["nvim"], target, tmp_path, tmp_path / "smoke-sandbox")
    assert smoke.ok, smoke.stderr
    assert "smoke: ok" in smoke.stdout

    # Real Lux sync with isolated cache/tree; lockfile is reproducible.
    sync_env = LuxAdapter.sandbox_env(
        tmp_path / "lux-sandbox", base=dict(os.environ), include_proxy=False
    )
    sync_env["PATH"] = os.pathsep.join(
        [str(Path(tool_paths["lx"]).parent), sync_env.get("PATH", "")]
    )
    lx_adapter = LuxAdapter(tool_paths["lx"], env=sync_env)
    sync_result = lx_adapter.sync(target)
    assert sync_result.ok, sync_result.summary()
    lock_path = target / "lux.lock"
    assert lock_path.is_file()
    lock_data = json.loads(lock_path.read_text(encoding="utf-8"))
    assert lock_data["version"] == "2.0.0"
    assert (target / ".lux" / "5.1").is_dir()
    lock_before = lock_path.read_bytes()
    second_sync = lx_adapter.sync(target)
    assert second_sync.ok, second_sync.summary()
    assert lock_path.read_bytes() == lock_before

    # Help tags and the isolated dev script work natively.
    help_result = CommandRunner().run(
        [tool_paths["nvim"], "--headless", "-u", "NONE", "-c", "helptags doc", "-c", "qa!"],
        cwd=target,
        env=_sandbox_env(tmp_path / "help-sandbox"),
        timeout=60,
    )
    assert help_result.ok, help_result.stderr
    assert (target / "doc" / "tags").is_file()

    dev_result = CommandRunner().run(
        [tool_paths["nvim"], "-l", "scripts/dev.lua", "--headless"],
        cwd=target,
        env=_sandbox_env(tmp_path / "dev-sandbox"),
        timeout=60,
    )
    assert dev_result.ok, dev_result.stderr
    assert "dev: ready" in dev_result.stdout
    dev_extra = CommandRunner().run(
        [
            tool_paths["nvim"],
            "-l",
            "scripts/dev.lua",
            "--headless",
            "--",
            "-c",
            "lua io.stdout:write('DEV_EXTRA\\n');io.stdout:flush()",
            "-c",
            "qa!",
        ],
        cwd=target,
        env=_sandbox_env(tmp_path / "dev-sandbox2"),
        timeout=60,
    )
    assert dev_extra.ok, dev_extra.stderr
    assert "DEV_EXTRA" in dev_extra.stdout
    dev_keep = CommandRunner().run(
        [tool_paths["nvim"], "-l", "scripts/dev.lua", "--headless", "--keep-env"],
        cwd=target,
        env=_sandbox_env(tmp_path / "dev-sandbox3"),
        timeout=60,
    )
    assert dev_keep.ok, dev_keep.stderr
    match = re.search(r"dev env kept: (.+)", dev_keep.stdout)
    assert match and Path(match.group(1).strip()).is_dir()
    shutil.rmtree(Path(match.group(1).strip()), ignore_errors=True)

    # Smoke still passes after Lux generated its lock/tree.
    smoke2 = _run_smoke(tool_paths["nvim"], target, tmp_path, tmp_path / "smoke-sandbox2")
    assert smoke2.ok, smoke2.stderr
    assert "smoke: ok" in smoke2.stdout


def test_new_dry_run_writes_nothing(tmp_path: Path, tool_paths: dict[str, str]) -> None:
    config = _config(tmp_path, tool_paths)
    before = _snapshot(tmp_path)
    result = run_new(config, name="dryrun.nvim", path=tmp_path, dry_run=True)
    assert result.ok
    assert result.data is not None
    assert result.data["dry_run"] is True
    assert result.data["mcp"]["planned"] is True
    assert result.data["mcp"]["installed"] is False
    assert all(item["status"] == "would_create" for item in result.data["files"])
    assert not (tmp_path / "dryrun.nvim").exists()
    assert _snapshot(tmp_path) == before


def test_new_rejects_existing_target_and_malicious_names(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    config = _config(tmp_path, tool_paths)
    (tmp_path / "taken.nvim").mkdir()
    with pytest.raises(ProjectExistsError):
        run_new(config, name="taken.nvim", path=tmp_path)
    assert list((tmp_path / "taken.nvim").iterdir()) == []

    for bad in ("../escape", "nested/evil", "a\\b", "CON", "bad$name", "插件.nvim"):
        with pytest.raises(PathSafetyError):
            run_new(config, name=bad, path=tmp_path)
    assert not (tmp_path.parent / "escape").exists()


def test_no_mcp_generation_then_init_fills_mcp(tmp_path: Path, tool_paths: dict[str, str]) -> None:
    config = _config(tmp_path, tool_paths)
    created = run_new(config, name="nomcp.nvim", path=tmp_path, no_mcp=True)
    assert created.ok, created.message
    assert created.data is not None
    target = tmp_path / "nomcp.nvim"
    assert created.data["mcp"]["enabled"] is False
    assert "--no-mcp" in created.data["mcp"]["note"]
    for forbidden in (
        target / ".mcp.json",
        target / ".codex",
        target / ".agents" / "skills",
        target / ".claude" / "skills",
    ):
        assert not forbidden.exists(), forbidden
    assert (target / "AGENTS.md").is_file()
    assert (target / ".agents" / "rules" / "architecture.md").is_file()
    smoke = _run_smoke(tool_paths["nvim"], target, tmp_path, tmp_path / "nomcp-sandbox")
    assert smoke.ok, smoke.stderr

    template_hashes_before = {
        item.output.replace("{{ namespace }}", "nomcp"): hashlib.sha256(
            (target / item.output.replace("{{ namespace }}", "nomcp")).read_bytes()
        ).hexdigest()
        for item in load_template("basic").files
    }
    filled = run_init(config, path=target)
    assert filled.ok, filled.message
    assert filled.data is not None
    assert filled.data["mcp"]["installed"] is True
    assert set(filled.data["mcp"]["skills"]) == {".agents/skills", ".claude/skills"}
    assert all(count > 0 for count in filled.data["mcp"]["skills"].values())
    assert (target / ".mcp.json").is_file()
    assert (target / ".codex" / "config.toml").is_file()
    assert expected_skill_hashes(target / ".agents/skills")
    assert expected_skill_hashes(target / ".claude/skills")
    for rel, digest in template_hashes_before.items():
        assert hashlib.sha256((target / rel).read_bytes()).hexdigest() == digest, rel
    statuses = {item["path"]: item["status"] for item in filled.data["files"]}
    assert all(
        statuses[item.output.replace("{{ namespace }}", "nomcp")] == "unchanged"
        for item in load_template("basic").files
    )

    before = _snapshot(target)
    again = run_init(config, path=target)
    assert again.ok, again.message
    assert again.data is not None
    assert _snapshot(target) == before
    assert all(item["status"] in {"unchanged", "preserved"} for item in again.data["files"])


def test_missing_nvim_pilot_precheck_blocks_default_new(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    empty_bin = tmp_path / "empty-bin"
    empty_bin.mkdir()
    config = _config(tmp_path, tool_paths, path_env=str(empty_bin), with_mcp=False)
    with pytest.raises(EnvironmentProblemError) as excinfo:
        run_new(config, name="needsmcp.nvim", path=tmp_path)
    assert excinfo.value.code == "nvim_pilot_unavailable"
    assert "--no-mcp" in (excinfo.value.hint or "")
    assert not (tmp_path / "needsmcp.nvim").exists()

    with pytest.raises(EnvironmentProblemError):
        run_new(config, name="needsmcp.nvim", path=tmp_path, dry_run=True)
    assert not (tmp_path / "needsmcp.nvim").exists()

    result = run_new(config, name="needsmcp.nvim", path=tmp_path, no_mcp=True)
    assert result.ok, result.message
    assert not (tmp_path / "needsmcp.nvim" / ".mcp.json").exists()


@pytest.mark.parametrize(
    ("template_id", "scenario"),
    [
        ("basic", None),
        ("library", None),
        ("tui", "tests/scenarios/panel.md"),
        ("agent", "tests/scenarios/stream.md"),
        ("rpc", None),
        ("cli", None),
    ],
)
def test_generated_guidance_needs_no_optional_tools(
    tmp_path: Path,
    tool_paths: dict[str, str],
    template_id: str,
    scenario: str | None,
) -> None:
    empty_bin = tmp_path / f"no-optional-tools-{template_id}"
    empty_bin.mkdir()
    config = _config(tmp_path, tool_paths, path_env=str(empty_bin), with_mcp=False)
    name = f"guide-{template_id}.nvim"
    result = run_new(config, name=name, template=template_id, path=tmp_path, no_mcp=True)
    assert result.ok, result.message
    project = tmp_path / name
    names = normalize_names(name)
    agents = (project / "AGENTS.md").read_text(encoding="utf-8")
    testing = (project / ".agents" / "rules" / "testing.md").read_text(encoding="utf-8")
    debugging = (project / ".agents" / "rules" / "debugging.md").read_text(encoding="utf-8")
    assert ".agents/rules/testing.md" in agents
    assert ".agents/rules/debugging.md" in agents
    assert ".agents/rules/interactive-testing.md" not in agents
    assert not (project / ".agents" / "rules" / "interactive-testing.md").exists()
    for text in (agents, testing, debugging):
        assert "agent-tty" not in text.lower()
        assert "interactive-testing.md" not in text
    assert "unverified" in debugging
    assert "scripts/test.lua" in agents
    assert "scripts/dev.lua" in agents
    assert "agent-tty" not in (project / "lux.toml").read_text(encoding="utf-8")
    assert not (project / ".mcp.json").exists()
    scenario_dir = project / "tests" / "scenarios"
    expected_scenarios = ["chaos.json", "chaos.md"]
    if scenario is not None:
        expected_scenarios.append(Path(scenario).name)
    assert sorted(path.name for path in scenario_dir.iterdir()) == sorted(expected_scenarios)
    assert "tests/scenarios/chaos.md" in agents
    assert "tests/scenarios/chaos.json" in testing
    chaos_md = (scenario_dir / "chaos.md").read_text(encoding="utf-8")
    chaos_json = (scenario_dir / "chaos.json").read_text(encoding="utf-8")
    assert names.namespace in chaos_md
    if template_id != "library":
        assert names.command_name in chaos_md
    assert '"template": "' + template_id + '"' in chaos_json
    assert "agent-tty" not in chaos_md.lower()
    assert "scripts/dev.lua" in chaos_md
    assert "unverified" in chaos_md
    if scenario is not None:
        scenario_file = project / scenario
        assert scenario_file.is_file()
        scenario_text = scenario_file.read_text(encoding="utf-8")
        assert names.command_name in scenario_text
        assert names.namespace in scenario_text
        assert scenario in agents
        assert "agent-tty" not in scenario_text.lower()
        assert "scripts/dev.lua" in scenario_text
        assert "unverified" in scenario_text
    if template_id != "tui":
        smoke = _run_smoke(
            tool_paths["nvim"], project, tmp_path, tmp_path / f"guide-smoke-{template_id}"
        )
        assert smoke.ok, smoke.stderr
        assert "smoke: ok" in smoke.stdout


def test_init_existing_project_preserves_business_and_merges_configs(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    project = tmp_path / "existing.nvim"
    (project / "lua" / "existing").mkdir(parents=True)
    (project / "plugin").mkdir()
    custom_init = project / "lua" / "existing" / "init.lua"
    custom_init.write_text("return { custom = true }\n", encoding="utf-8")
    custom_plugin = project / "plugin" / "existing.lua"
    custom_plugin.write_text("-- user plugin entry\n", encoding="utf-8")
    (project / ".mcp.json").write_text(
        json.dumps(
            {"mcpServers": {"other": {"type": "stdio", "command": "other-server", "args": ["--x"]}}}
        ),
        encoding="utf-8",
    )
    (project / ".codex").mkdir()
    (project / ".codex" / "config.toml").write_text(
        '# keep this comment\n[mcp_servers.other]\ncommand = "other-server"\nargs = ["--x"]\n',
        encoding="utf-8",
    )
    third_party = project / ".agents" / "skills" / "third-party" / "SKILL.md"
    third_party.parent.mkdir(parents=True)
    third_party.write_text("# third party skill\n", encoding="utf-8")

    config = _config(tmp_path, tool_paths)
    result = run_init(config, path=project)
    assert result.ok, result.message
    assert result.data is not None
    assert custom_init.read_text(encoding="utf-8") == "return { custom = true }\n"
    assert custom_plugin.read_text(encoding="utf-8") == "-- user plugin entry\n"
    assert third_party.read_text(encoding="utf-8") == "# third party skill\n"
    assert (project / "lua" / "existing" / "config.lua").is_file()
    assert (project / "lua" / "existing" / "health.lua").is_file()
    assert (project / "tests" / "smoke.lua").is_file()
    assert (project / "AGENTS.md").is_file()
    assert (project / "CLAUDE.md").is_file()

    statuses = {item["path"]: item["status"] for item in result.data["files"]}
    assert statuses["lua/existing/init.lua"] == "preserved"
    assert statuses["plugin/existing.lua"] == "preserved"
    assert statuses[".mcp.json"] == "update"
    assert statuses[".codex/config.toml"] == "update"
    assert statuses["lua/existing/config.lua"] == "create"

    claude_config = json.loads((project / ".mcp.json").read_text(encoding="utf-8"))
    assert claude_config["mcpServers"]["other"]["command"] == "other-server"
    assert claude_config["mcpServers"]["nvim"]["command"] == "nvim-pilot"
    codex_text = (project / ".codex" / "config.toml").read_text(encoding="utf-8")
    assert "# keep this comment" in codex_text
    codex_data = tomllib.loads(codex_text)
    assert codex_data["mcp_servers"]["other"]["command"] == "other-server"
    assert codex_data["mcp_servers"]["nvim"]["command"] == "nvim-pilot"
    assert expected_skill_hashes(project / ".agents/skills")
    assert expected_skill_hashes(project / ".claude/skills")
    assert third_party.is_file()

    before = _snapshot(project)
    second = run_init(config, path=project)
    assert second.ok, second.message
    assert second.data is not None
    assert _snapshot(project) == before
    assert all(item["status"] in {"unchanged", "preserved"} for item in second.data["files"])


def test_init_conflicts_stop_without_writing(tmp_path: Path, tool_paths: dict[str, str]) -> None:
    config = _config(tmp_path, tool_paths)

    project = tmp_path / "conflict.nvim"
    project.mkdir()
    (project / "AGENTS.md").write_text("# custom agents\n", encoding="utf-8")
    preserved = run_init(config, path=project)
    assert preserved.ok, preserved.message
    assert preserved.data is not None
    assert (project / "AGENTS.md").read_text(encoding="utf-8") == "# custom agents\n"
    assert any(item["path"] == "AGENTS.md" for item in preserved.data["migration_differences"])
    assert (project / "CLAUDE.md").is_file()
    assert run_init(config, path=project, dry_run=True).ok

    config_project = tmp_path / "cfgconflict.nvim"
    config_project.mkdir()
    (config_project / ".mcp.json").write_text(
        json.dumps({"mcpServers": {"nvim": {"command": "other-mcp", "args": []}}}),
        encoding="utf-8",
    )
    before_cfg = _snapshot(config_project)
    with pytest.raises(ScaffoldConflictError) as excinfo2:
        run_init(config, path=config_project)
    conflicts2 = excinfo2.value.details["conflicts"]
    assert any(c["path"] == ".mcp.json" and c["kind"] == "config_conflict" for c in conflicts2)
    assert _snapshot(config_project) == before_cfg

    bad_toml = tmp_path / "badtoml.nvim"
    (bad_toml / ".codex").mkdir(parents=True)
    (bad_toml / ".codex" / "config.toml").write_text("broken = [\n", encoding="utf-8")
    before_toml = _snapshot(bad_toml)
    with pytest.raises(ScaffoldConflictError) as excinfo3:
        run_init(config, path=bad_toml)
    assert any(
        c["path"] == ".codex/config.toml" and c["kind"] == "config_conflict"
        for c in excinfo3.value.details["conflicts"]
    )
    assert _snapshot(bad_toml) == before_toml

    skill_conflict = tmp_path / "skillconflict.nvim"
    skill_file = skill_conflict / ".agents" / "skills" / "nvim-pilot" / "SKILL.md"
    skill_file.parent.mkdir(parents=True)
    skill_file.write_text("# locally changed skill\n", encoding="utf-8")
    before_skill = _snapshot(skill_conflict)
    with pytest.raises(ScaffoldConflictError) as excinfo4:
        run_init(config, path=skill_conflict)
    conflicts4 = excinfo4.value.details["conflicts"]
    assert any(
        c["kind"] == "skill_conflict" and c["path"].endswith("nvim-pilot/SKILL.md")
        for c in conflicts4
    )
    assert _snapshot(skill_conflict) == before_skill

    scenario_project = tmp_path / "scenario_conflict.nvim"
    created_scenario = run_new(
        config,
        name="scenario_conflict.nvim",
        template="tui",
        path=tmp_path,
        no_mcp=True,
    )
    assert created_scenario.ok, created_scenario.message
    scenario_file = scenario_project / "tests" / "scenarios" / "panel.md"
    legacy_rule_file = scenario_project / ".agents" / "rules" / "interactive-testing.md"
    scenario_file.write_text("# custom scenario\n", encoding="utf-8")
    legacy_rule_file.write_text("# legacy interactive rule\n", encoding="utf-8")
    preserved_scenario = run_init(config, path=scenario_project)
    assert preserved_scenario.ok, preserved_scenario.message
    assert preserved_scenario.data is not None
    diff_paths = {item["path"] for item in preserved_scenario.data["migration_differences"]}
    assert "tests/scenarios/panel.md" in diff_paths
    assert ".agents/rules/interactive-testing.md" not in diff_paths
    assert scenario_file.read_text(encoding="utf-8") == "# custom scenario\n"
    assert legacy_rule_file.read_text(encoding="utf-8") == "# legacy interactive rule\n"
    after_scenario = _snapshot(scenario_project)
    again_scenario = run_init(config, path=scenario_project)
    assert again_scenario.ok, again_scenario.message
    assert _snapshot(scenario_project) == after_scenario


def test_init_rolls_back_when_second_skill_dir_install_fails(
    tmp_path: Path, tool_paths: dict[str, str], monkeypatch: pytest.MonkeyPatch
) -> None:
    project = tmp_path / "rollback.nvim"
    (project / "lua" / "rollback").mkdir(parents=True)
    custom = project / "lua" / "rollback" / "init.lua"
    custom.write_text("return {}\n", encoding="utf-8")
    before = _snapshot(project)
    original = NvimPilotAdapter.install_skills

    def failing_install(
        self: NvimPilotAdapter,
        directory: str | os.PathLike[str],
        *,
        names: Sequence[str] | None = None,
        dry_run: bool = False,
        force: bool = False,
    ) -> CommandResult:
        if str(directory).endswith(".claude/skills") and not dry_run:
            return CommandResult(
                argv=("nvim-pilot",),
                returncode=1,
                stderr="simulated second directory failure",
            )
        return original(self, directory, names=names, dry_run=dry_run, force=force)

    monkeypatch.setattr(NvimPilotAdapter, "install_skills", failing_install)
    config = _config(tmp_path, tool_paths)
    with pytest.raises(EnvironmentProblemError):
        run_init(config, path=project)
    assert _snapshot(project) == before
    assert not (project / ".mcp.json").exists()
    assert not (project / ".codex").exists()
    assert not (project / ".agents").exists()
    assert not (project / ".claude").exists()
    assert custom.read_text(encoding="utf-8") == "return {}\n"


@pytest.mark.parametrize(
    ("name", "namespace", "command", "rock"),
    [
        ("My-Plugin.nvim", "my_plugin", "MyPluginStatus", "my-plugin"),
        ("foo_bar", "foo_bar", "FooBarStatus", "foo-bar"),
    ],
)
def test_generated_name_variations_are_consistent(
    tmp_path: Path,
    tool_paths: dict[str, str],
    name: str,
    namespace: str,
    command: str,
    rock: str,
) -> None:
    config = _config(tmp_path, tool_paths)
    result = run_new(config, name=name, path=tmp_path)
    assert result.ok, result.message
    assert result.data is not None
    names = result.data["names"]
    assert names["namespace"] == namespace
    assert names["command_name"] == command
    assert names["rock_package"] == rock
    target = tmp_path / name
    assert (target / "lua" / namespace / "init.lua").is_file()
    assert (target / "plugin" / f"{namespace}.lua").is_file()
    assert (target / "doc" / f"{namespace}.txt").is_file()
    assert f'package = "{rock}"' in (target / "lux.toml").read_text(encoding="utf-8")
    assert command in (target / "README.md").read_text(encoding="utf-8")
    assert command in (target / "plugin" / f"{namespace}.lua").read_text(encoding="utf-8")
    smoke = _run_smoke(tool_paths["nvim"], target, tmp_path, tmp_path / f"sandbox-{namespace}")
    assert smoke.ok, smoke.stderr
    assert "smoke: ok" in smoke.stdout


def test_user_config_dirs_unchanged_by_generation(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    home = Path.home()
    watched = [
        home / ".config" / "nvim",
        home / ".config" / "lux",
        home / ".local" / "share" / "lux",
        home / ".cache" / "lux",
        home / ".agents" / "skills",
    ]
    before = {str(path): _snapshot(path) if path.exists() else None for path in watched}
    config = _config(tmp_path, tool_paths)
    assert run_new(config, name="homecheck.nvim", path=tmp_path).ok
    assert run_init(config, path=tmp_path / "homecheck.nvim").ok
    after = {str(path): _snapshot(path) if path.exists() else None for path in watched}
    assert after == before


def test_new_permission_denied_parent_reports_clean_error(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    import os

    if os.name == "nt" or (hasattr(os, "geteuid") and os.geteuid() == 0):
        pytest.skip("POSIX non-root permission test")
    parent = tmp_path / "readonly"
    parent.mkdir()
    parent.chmod(0o500)
    before = _snapshot(parent)
    try:
        config = _config(tmp_path, tool_paths)
        with pytest.raises(PathSafetyError) as excinfo:
            run_new(config, name="blocked.nvim", path=parent, no_mcp=True)
        assert excinfo.value.code == "target_not_writable"
        assert _snapshot(parent) == before
        assert list(parent.iterdir()) == []
    finally:
        parent.chmod(0o700)


def _inode(path: Path) -> int:
    return path.lstat().st_ino


def _replace_via_new_inode(path: Path, content: bytes) -> None:
    temp = path.parent / f".user-replace-{path.name}.tmp"
    temp.write_bytes(content)
    os.replace(temp, path)


def test_new_staging_rename_failure_cleans_staging_and_sigkill_residue_is_observed(
    tmp_path: Path, tool_paths: dict[str, str], monkeypatch: pytest.MonkeyPatch
) -> None:
    from nvim_forge.workflows import scaffold as scaffold_module

    parent = tmp_path / "父 目录 staging"
    parent.mkdir()
    config = _config(tmp_path, tool_paths, with_mcp=False)
    target = parent / "stage-check.nvim"

    def fail_rename(_src: str | os.PathLike[str], _dst: str | os.PathLike[str]) -> None:
        staged_files = list(Path(_src).rglob("*.lua"))
        assert staged_files, "rename failed before staging was populated"
        raise OSError("injected rename failure before publish")

    monkeypatch.setattr(scaffold_module.os, "rename", fail_rename)
    with pytest.raises(OSError, match="injected rename failure"):
        run_new(config, name=target.name, template="basic", path=parent, no_mcp=True, managed=True)
    monkeypatch.undo()
    assert not target.exists()
    assert list(parent.iterdir()) == [], "staging directory must be cleaned after caught error"

    retry = run_new(
        config, name=target.name, template="basic", path=parent, no_mcp=True, managed=True
    )
    assert retry.ok, retry.message
    shutil.rmtree(target)

    # Deterministic kill point: inside os.rename after staging is complete.
    # SIGKILL bypasses Python finally blocks; observe without assuming rollback.
    child_code = f"""
import os, signal, sys
sys.path.insert(0, {str(Path(scaffold_module.__file__).resolve().parents[3])!r})
from pathlib import Path
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.workflows import scaffold

def killed_rename(src, dst):
    assert list(Path(src).rglob("*.lua"))
    Path({str(parent / "kill-ready")!r}).write_text("ready", encoding="utf-8")
    os.kill(os.getpid(), signal.SIGKILL)

scaffold.os.rename = killed_rename
config = AppConfig(cwd=Path({str(tmp_path)!r}), tools=ToolPaths(nvim={tool_paths["nvim"]!r}))
scaffold.run_new(
    config, name={target.name!r}, template="basic",
    path=Path({str(parent)!r}), no_mcp=True, managed=True,
)
"""
    import subprocess
    import sys

    proc = subprocess.run(
        [sys.executable, "-c", child_code],
        cwd=tmp_path,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    assert proc.returncode == -9, f"expected SIGKILL, got {proc.returncode}: {proc.stderr}"
    assert (parent / "kill-ready").is_file()
    assert not target.exists(), "SIGKILL before rename must not publish target"
    leftovers = [p for p in parent.iterdir() if p.name.startswith(".nvim-forge-")]
    assert len(leftovers) == 1, f"expected one staged residue after SIGKILL: {leftovers}"
    assert (leftovers[0] / "lua").is_dir()
    shutil.rmtree(leftovers[0])
    (parent / "kill-ready").unlink()
    assert list(parent.iterdir()) == []

    after_cleanup = run_new(
        config, name=target.name, template="basic", path=parent, no_mcp=True, managed=True
    )
    assert after_cleanup.ok, after_cleanup.message
    assert (target / "nvim-pilot.toml").is_file()


@pytest.mark.parametrize("position", ["after_creates", "after_metadata_replace"])
@pytest.mark.parametrize("mutation", ["untouched", "in_place_edit", "file_replace"])
def test_run_init_rollback_preserves_user_changes_with_remaining_diff_before_retry(
    tmp_path: Path,
    tool_paths: dict[str, str],
    monkeypatch: pytest.MonkeyPatch,
    position: str,
    mutation: str,
) -> None:
    from nvim_forge.workflows import scaffold as scaffold_module
    from nvim_forge.workflows.scaffold import _Transaction

    parent = tmp_path / f"{position}-{mutation}"
    parent.mkdir()
    config = _config(tmp_path, tool_paths, with_mcp=False)
    created = run_new(
        config, name="rollback-basic.nvim", template="basic", path=parent, no_mcp=True
    )
    assert created.ok, created.message
    project = parent / "rollback-basic.nvim"
    metadata_path = project / PROJECT_METADATA
    original_meta = metadata_path.read_bytes()
    original_meta_ino = _inode(metadata_path)
    meta_rel = PROJECT_METADATA
    created_rel = "lua/rollback_basic/managed.lua"
    created_path = project / created_rel
    before = _snapshot(project)

    user_created_bytes = b"-- user adopted managed.lua after forge write\n"
    user_meta_bytes = b'{"schema_version":"1","user_edited":true}\n'
    forge_inodes: dict[str, int] = {}

    orig_write_new = scaffold_module._Transaction.write_new
    orig_write_replace = scaffold_module._Transaction.write_replace
    orig_rollback = scaffold_module._Transaction.rollback

    def recording_write_new(self: _Transaction, path: Path, content: str) -> None:
        orig_write_new(self, path, content)
        if path == created_path:
            forge_inodes["created"] = _inode(path)

    def failing_write_replace(self: _Transaction, path: Path, content: str) -> None:
        if position == "after_creates":
            raise RuntimeError(f"injected failure {position}")
        orig_write_replace(self, path, content)
        if path == metadata_path:
            forge_inodes["metadata"] = _inode(path)
            raise RuntimeError(f"injected failure {position}")

    def hooked_rollback(self: _Transaction) -> None:
        if mutation != "untouched":
            assert created_path.exists(), "created file must exist before rollback"
            if mutation == "in_place_edit":
                with created_path.open("r+b") as handle:
                    handle.truncate(0)
                    handle.write(user_created_bytes)
                    handle.flush()
                with metadata_path.open("r+b") as handle:
                    handle.truncate(0)
                    handle.write(user_meta_bytes)
                    handle.flush()
            else:
                _replace_via_new_inode(created_path, user_created_bytes)
                _replace_via_new_inode(metadata_path, user_meta_bytes)
        orig_rollback(self)

    monkeypatch.setattr(scaffold_module._Transaction, "write_new", recording_write_new)
    monkeypatch.setattr(scaffold_module._Transaction, "write_replace", failing_write_replace)
    monkeypatch.setattr(scaffold_module._Transaction, "rollback", hooked_rollback)

    with pytest.raises(RuntimeError, match="injected failure"):
        run_init(config, path=project, no_mcp=True, managed=True)

    after = _snapshot(project)
    remaining_diff = sorted(
        key for key in set(before) | set(after) if before.get(key) != after.get(key)
    )

    if mutation == "untouched":
        assert remaining_diff == []
        assert not created_path.exists()
        assert metadata_path.read_bytes() == original_meta
        # atomic_write_bytes restores bytes by replacing directory entry (new inode).
        if position == "after_metadata_replace":
            assert _inode(metadata_path) != original_meta_ino
    else:
        assert remaining_diff == sorted([created_rel, meta_rel])
        assert created_path.read_bytes() == user_created_bytes
        assert metadata_path.read_bytes() == user_meta_bytes
        if mutation == "in_place_edit":
            assert forge_inodes.get("created") == created_path.lstat().st_ino
        elif "created" in forge_inodes:
            assert forge_inodes["created"] != created_path.lstat().st_ino
        if position == "after_metadata_replace":
            if mutation == "in_place_edit":
                # Rollback skipped the user-modified file: Forge's inode is untouched.
                assert forge_inodes["metadata"] == metadata_path.lstat().st_ino
            else:
                assert forge_inodes["metadata"] != metadata_path.lstat().st_ino

    # Retry behavior before resolving residual differences is explicit and zero-write.
    monkeypatch.undo()
    retry_input = _snapshot(project)
    if mutation == "untouched":
        retried = run_init(config, path=project, no_mcp=True, managed=True)
        assert retried.ok, retried.message
        assert (project / created_rel).is_file()
    else:
        with pytest.raises(ScaffoldConflictError) as conflict:
            run_init(config, path=project, no_mcp=True, managed=True)
        assert conflict.value.details.get("conflicts"), conflict.value.details
        assert _snapshot(project) == retry_input
        # User resolves metadata conflict while keeping adopted file -> retry succeeds.
        metadata_path.write_bytes(original_meta)
        retried = run_init(config, path=project, no_mcp=True, managed=True)
        assert retried.ok, retried.message
        assert created_path.read_bytes() == user_created_bytes


def test_init_internal_symlink_module_classification_and_target_bytes(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    config = _config(tmp_path, tool_paths, with_mcp=False)
    created = run_new(
        config,
        name="link-basic.nvim",
        template="basic",
        path=tmp_path,
        no_mcp=True,
        managed=True,
    )
    assert created.ok, created.message
    project = tmp_path / "link-basic.nvim"
    managed_rel = "lua/link_basic/managed.lua"
    managed_path = project / managed_rel
    original = managed_path.read_bytes()

    # Point a symlink inside the project at a sibling file with identical bytes.
    sibling = project / "lua" / "link_basic" / "identical_copy.lua"
    sibling.write_bytes(original)
    managed_path.unlink()
    managed_path.symlink_to("identical_copy.lua")
    before = _snapshot(project)
    with pytest.raises(ScaffoldConflictError) as internal_exc:
        run_init(config, path=project, no_mcp=True, managed=True)
    assert internal_exc.value.details is not None
    conflicts = internal_exc.value.details["conflicts"]
    assert any(
        entry["path"] == managed_rel and entry["kind"] == "path_type_conflict"
        for entry in conflicts
    ), conflicts
    assert _snapshot(project) == before
    assert managed_path.is_symlink()
    assert os.readlink(managed_path) == "identical_copy.lua"
    assert sibling.read_bytes() == original

    # A symlink escaping the project root stays a path_escape conflict with no writes.
    outside_copy = tmp_path / "outside_copy.lua"
    outside_copy.write_bytes(original)
    managed_path.unlink()
    managed_path.symlink_to(outside_copy)
    with pytest.raises(ScaffoldConflictError) as escape_exc:
        run_init(config, path=project, no_mcp=True, managed=True)
    escape_conflicts = escape_exc.value.details["conflicts"]
    assert any(
        entry["path"] == managed_rel and entry["kind"] == "path_escape"
        for entry in escape_conflicts
    ), escape_conflicts
    assert managed_path.is_symlink()
    assert outside_copy.read_bytes() == original

    # Restoring a regular file at the same path lets init succeed normally.
    managed_path.unlink()
    managed_path.write_bytes(original)
    recovered = run_init(config, path=project, no_mcp=True, managed=True)
    assert recovered.ok, recovered.message


def test_composition_files_preserve_user_agents_and_reruns_are_idempotent(
    tmp_path: Path,
    tool_paths: dict[str, str],
) -> None:
    config = _config(tmp_path, tool_paths, with_mcp=False)
    created = run_new(
        config, name="compose-base.nvim", template="basic", path=tmp_path, no_mcp=True
    )
    assert created.ok, created.message
    project = tmp_path / "compose-base.nvim"
    rule_path = project / ".agents/rules/composition.md"
    arch_path = project / "docs/architecture.md"
    assert rule_path.is_file() and arch_path.is_file()
    agents_path = project / "AGENTS.md"
    agents = agents_path.read_text(encoding="utf-8")
    assert ".agents/rules/composition.md" in agents and "docs/architecture.md" in agents
    assert (project / "CLAUDE.md").read_text(encoding="utf-8") == agents

    # Simulate an older/customized project: user-edited AGENTS.md, custom README,
    # and a missing composition rule filled by init.
    custom_agents = "# User custom guide\n\nKeep my project notes.\n"
    agents_path.write_text(custom_agents, encoding="utf-8")
    (project / "CLAUDE.md").write_text(custom_agents, encoding="utf-8")
    readme_path = project / "README.md"
    custom_readme = readme_path.read_text(encoding="utf-8") + "\nUSER_COMPOSITION_NOTE\n"
    readme_path.write_text(custom_readme, encoding="utf-8")
    rule_path.unlink()

    before_dry = _snapshot(project)
    dry = run_init(config, path=project, template="basic", no_mcp=True, dry_run=True)
    assert dry.ok and dry.data is not None
    assert _snapshot(project) == before_dry

    applied = run_init(config, path=project, template="basic", no_mcp=True)
    assert applied.ok, applied.message
    assert applied.data is not None
    assert rule_path.is_file() and arch_path.is_file()
    assert agents_path.read_text(encoding="utf-8") == custom_agents
    assert readme_path.read_text(encoding="utf-8") == custom_readme
    assert "AGENTS.md" in {item["path"] for item in applied.data["migration_differences"]}
    after_first = _snapshot(project)
    second = run_init(config, path=project, template="basic", no_mcp=True)
    assert second.ok and second.data is not None
    assert _snapshot(project) == after_first


def test_plugin_subdirectory_init_avoids_nested_git_and_outer_root_files(
    tmp_path: Path,
    tool_paths: dict[str, str],
) -> None:
    outer = tmp_path / "mono-repo"
    outer.mkdir()
    assert subprocess.run(["git", "init", "-q"], cwd=outer, check=False).returncode == 0
    (outer / "README.md").write_text("# Outer monorepo\n", encoding="utf-8")
    (outer / "Makefile").write_text("all:\n\ttrue\n", encoding="utf-8")
    cli_dir = outer / "cli"
    cli_dir.mkdir()
    (cli_dir / "Cargo.toml").write_text(
        '[package]\nname = "demo"\nversion = "0.1.0"\n', encoding="utf-8"
    )
    plugin_dir = outer / "plugin"
    plugin_dir.mkdir()

    config = _config(outer, tool_paths, with_mcp=False)
    preview = run_init(config, path=plugin_dir, template="cli", no_mcp=True, dry_run=True)
    assert preview.ok and preview.data is not None
    assert preview.data["conflicts"] == []
    assert not (plugin_dir / "lua").exists()

    result = run_init(config, path=plugin_dir, template="cli", no_mcp=True)
    assert result.ok, result.message
    assert (plugin_dir / "lua").is_dir()
    assert (plugin_dir / ".agents/rules/composition.md").is_file()
    assert (plugin_dir / "docs/architecture.md").is_file()
    assert not (plugin_dir / ".git").exists(), "init must not create nested .git"
    assert (outer / "README.md").read_text(encoding="utf-8") == "# Outer monorepo\n"
    assert (outer / "Makefile").is_file()
    assert not (outer / "lux.toml").exists()
    assert not (outer / "plugin.lua").exists()
    assert not list(outer.glob("plugin/*.lua")), "no stray plugin entry at repo root"


def test_multiple_legacy_markers_block_init_until_template_confirmed(
    tmp_path: Path,
    tool_paths: dict[str, str],
) -> None:
    from nvim_forge.errors import UsageError

    legacy = tmp_path / "ambiguous-legacy"
    ns = normalize_names(legacy.name).namespace
    (legacy / "scripts").mkdir(parents=True)
    (legacy / f"lua/{ns}").mkdir(parents=True)
    (legacy / "scripts/mock_cli.lua").write_text("-- legacy mock marker\n", encoding="utf-8")
    (legacy / f"lua/{ns}/panel.lua").write_text("-- user panel module\n", encoding="utf-8")
    (legacy / "README.md").write_text("# User legacy project\n", encoding="utf-8")

    config = _config(legacy, tool_paths, with_mcp=False)
    before = _snapshot(legacy)
    with pytest.raises(UsageError) as exc_info:
        run_init(config, path=legacy, no_mcp=True, dry_run=True)
    assert "template_ambiguous" in str(exc_info.value) or (
        getattr(exc_info.value, "code", "") == "template_ambiguous"
    )
    assert _snapshot(legacy) == before

    # Once ambiguity is resolved by confirmed explicit template, init writes
    # only missing files and preserves user modules/README without metadata rewrite.
    confirmed = run_init(config, path=legacy, template="cli", no_mcp=True)
    assert confirmed.ok, confirmed.message
    assert _snapshot(legacy)["README.md"] == before["README.md"]
    assert _snapshot(legacy)[f"lua/{ns}/panel.lua"] == before[f"lua/{ns}/panel.lua"]
    assert (legacy / ".agents/rules/composition.md").is_file()
