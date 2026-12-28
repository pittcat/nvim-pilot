"""Real-tool integration tests for library/tui/agent/rpc templates and contracts."""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import subprocess
from pathlib import Path

import pytest

from nvim_forge.adapters import CommandRunner, LuxAdapter, minimal_env
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.errors import EXIT_OK
from nvim_forge.scaffolding.manifest import load_template
from nvim_forge.scaffolding.mcp import expected_skill_hashes
from nvim_forge.scaffolding.naming import normalize_names
from nvim_forge.workflows.checks import run_check
from nvim_forge.workflows.scaffold import run_init, run_new
from nvim_forge.workflows.test_runner import run_test
from tests.support.chaos_matrix import validate_chaos_files

pytestmark = pytest.mark.real_tools

REPO_ROOT = Path(__file__).resolve().parents[2]


def valid_chaos_project(template_id: str, project: Path) -> list[str]:
    scenario_dir = project / "tests" / "scenarios"
    files: dict[str, str] = {}
    for path in scenario_dir.glob("*"):
        if path.is_file():
            files[path.relative_to(project).as_posix()] = path.read_text(encoding="utf-8")
    for directory in ("tests/unit", "tests/integration", "tests/ui"):
        base = project / directory
        if base.is_dir():
            for path in base.glob("test_*.lua"):
                files[path.relative_to(project).as_posix()] = path.read_text(encoding="utf-8")
    return validate_chaos_files(template_id, files)


def assert_chaos_cases_collected(template_id: str, project: Path, data: dict) -> None:
    criteria = json.loads(
        (project / "tests" / "scenarios" / "chaos.json").read_text(encoding="utf-8")
    )
    required: list[tuple[str, str]] = [
        (case["file"], case["name"]) for case in criteria["baseline"]["cases"]
    ]
    for cell in criteria["layers"].values():
        if cell["status"] == "applicable":
            required.extend((case["file"], case["name"]) for case in cell["cases"])
    # Report names are "file / case name".
    for file, name in required:
        full = f"{file} / {name}"
        matching = [
            case
            for case in data.get("cases", [])
            if case.get("name") == full or case.get("name") == name
        ]
        assert matching, f"{template_id}: chaos case not collected: {full}"
        assert matching[0]["state"] == "passed", f"{template_id}: chaos case not passed: {full}"


def _require(name: str) -> str:
    found = shutil.which(name)
    if not found:
        pytest.skip(f"required real tool not available on PATH: {name}")
    return found


def _optional_stylua() -> str | None:
    if os.environ.get("NVIM_FORGE_STYLUA"):
        return os.environ["NVIM_FORGE_STYLUA"]
    return shutil.which("stylua")


@pytest.fixture()
def tool_paths() -> dict[str, str]:
    return {
        "nvim": _require("nvim"),
        "lx": _require("lx"),
        "git": _require("git"),
        "nvim_pilot": _require("nvim-pilot"),
    }


def _config(
    cwd: Path,
    tools: dict[str, str],
    *,
    extra_env: dict[str, str] | None = None,
    with_mcp: bool = True,
) -> AppConfig:
    env = minimal_env(dict(os.environ))
    if extra_env:
        env.update(extra_env)
    return AppConfig(
        cwd=cwd,
        env=env,
        tools=ToolPaths(
            nvim=tools["nvim"],
            lx=tools["lx"],
            git=tools["git"],
            nvim_pilot=tools["nvim_pilot"] if with_mcp else None,
        ),
    )


def _sync(
    project: Path,
    tools: dict[str, str],
    sandbox_root: Path,
    *,
    timeout: float = 120.0,
) -> LuxAdapter:
    sandbox_root.mkdir(parents=True, exist_ok=True)
    (sandbox_root / "home").mkdir(exist_ok=True)
    env = LuxAdapter.sandbox_env(sandbox_root, base=dict(os.environ), include_proxy=False)
    env["PATH"] = os.pathsep.join([str(Path(tools["lx"]).parent), env.get("PATH", "")])
    adapter = LuxAdapter(tools["lx"], env=env, timeout=timeout)
    result = adapter.sync(project)
    assert result.ok, result.summary()
    return adapter


def _run_smoke(nvim: str, project: Path, cwd: Path) -> None:
    runner = CommandRunner()
    result = runner.run(
        [
            nvim,
            "--headless",
            "-u",
            str(project / "tests" / "minimal_init.lua"),
            "-c",
            f"lua dofile({json.dumps(str(project / 'tests' / 'smoke.lua'), ensure_ascii=False)})",
            "-c",
            "qa!",
        ],
        cwd=cwd,
        env=minimal_env(dict(os.environ)),
        timeout=60,
    )
    assert result.ok, result.stdout + result.stderr
    assert "smoke: ok" in result.stdout + result.stderr


def _verify_contract(
    project: Path,
    template_id: str,
    project_name: str,
    *,
    mcp_enabled: bool,
) -> None:
    manifest = load_template(template_id)
    names = normalize_names(project_name)
    for entry in manifest.files:
        rel = entry.output.replace("{{ namespace }}", names.namespace)
        path = project / rel
        assert path.is_file(), rel
        content = path.read_text(encoding="utf-8")
        assert content.endswith("\n"), rel
        assert "\r" not in content, rel
        assert "{{" not in content and "{%" not in content and "{#" not in content, rel
        assert str(Path.home()) not in content, rel
    agents = (project / "AGENTS.md").read_text(encoding="utf-8")
    claude = (project / "CLAUDE.md").read_text(encoding="utf-8")
    assert agents == claude
    for rule in manifest.rules:
        assert (project / rule).is_file()
        assert rule in agents
        assert (project / rule).stat().st_size > 100
    assert ".agents/rules/interactive-testing.md" not in manifest.rules
    assert ".agents/rules/interactive-testing.md" not in agents
    assert ".agents/rules/testing.md" in agents
    assert ".agents/rules/debugging.md" in agents
    assert ".agents/rules/composition.md" in manifest.rules
    assert ".agents/rules/composition.md" in agents
    assert "docs/architecture.md" in agents
    composition = (project / ".agents/rules/composition.md").read_text(encoding="utf-8")
    architecture = (project / "docs/architecture.md").read_text(encoding="utf-8")
    assert "`docs/architecture.md`" in composition
    assert "agent-tty" not in composition.lower() and "agent-tty" not in architecture.lower()
    if template_id == "library":
        assert names.plugin_file and not (project / names.plugin_file).exists()
        assert ".agents/rules/neovim-api.md" not in composition
    if template_id != "tui":
        assert "For LuaRocks distribution" not in composition
        assert "For LuaRocks distribution" not in architecture
    for entry in manifest.files:
        rendered_rel = entry.output.replace("{{ namespace }}", names.namespace)
        owned = (project / rendered_rel).read_text(encoding="utf-8").lower()
        assert "agent-tty" not in owned, rendered_rel
        assert "agent_tty" not in owned, rendered_rel
        assert "interactive-testing.md" not in owned, rendered_rel
    assert "tests/scenarios/" not in (project / "scripts" / "test.lua").read_text(encoding="utf-8")
    scenario_dir = project / "tests" / "scenarios"
    expected_scenarios: dict[str, list[str]] = {
        "basic": ["chaos.json", "chaos.md"],
        "library": ["chaos.json", "chaos.md"],
        "cli": ["chaos.json", "chaos.md"],
        "rpc": ["chaos.json", "chaos.md"],
        "tui": ["chaos.json", "chaos.md", "panel.md"],
        "agent": ["chaos.json", "chaos.md", "stream.md"],
    }
    expected_names = expected_scenarios[template_id]
    assert sorted(path.name for path in scenario_dir.iterdir()) == expected_names
    assert "tests/scenarios/chaos.md" in agents
    chaos_md = (scenario_dir / "chaos.md").read_text(encoding="utf-8")
    assert names.namespace in chaos_md
    if manifest.features.get("plugin_entry", True):
        assert names.command_name in chaos_md
    criteria = json.loads((scenario_dir / "chaos.json").read_text(encoding="utf-8"))
    assert criteria["template"] == template_id
    assert set(criteria["layers"]) == {
        "UI",
        "交互",
        "状态",
        "协议",
        "生命周期",
        "资源",
        "环境",
    }
    if template_id == "tui":
        normal_file = scenario_dir / "panel.md"
        scenario_text = normal_file.read_text(encoding="utf-8")
        assert names.command_name in scenario_text
        assert names.namespace in scenario_text
        assert "tests/scenarios/panel.md" in agents
        assert criteria["layers"]["协议"]["status"] == "not_applicable"
    elif template_id == "agent":
        normal_file = scenario_dir / "stream.md"
        scenario_text = normal_file.read_text(encoding="utf-8")
        assert names.command_name in scenario_text
        assert names.namespace in scenario_text
        assert "tests/scenarios/stream.md" in agents
    assert valid_chaos_project(template_id, project) == []
    assert "agent-tty" not in (project / "lux.toml").read_text(encoding="utf-8")
    assert names.namespace in (project / "README.md").read_text(encoding="utf-8")
    doc_file = project / "doc" / f"{names.namespace}.txt"
    assert doc_file.is_file()
    plugin_file = project / names.plugin_file
    if manifest.features.get("plugin_entry", True):
        assert plugin_file.is_file()
        assert names.command_name in plugin_file.read_text(encoding="utf-8")
    else:
        assert not plugin_file.exists()
    assert "mini.test" in (project / "scripts" / "test.lua").read_text(encoding="utf-8")
    verify_entry = (project / "scripts" / "verify.lua").read_text(encoding="utf-8")
    assert f'template = "{template_id}"' in verify_entry
    assert f'namespace = "{names.namespace}"' in verify_entry
    assert (project / "scripts" / "verify" / "managers.lua").is_file()
    assert (project / "scripts" / "verify" / "feature.lua").is_file()
    readme = (project / "README.md").read_text(encoding="utf-8")
    for marker in ("lazy-remote", "lazy-local", "vim-plug-remote", "vim-plug-local"):
        assert f"<!-- install-config:{marker} -->" in readme
    assert "scripts/verify/feature.lua" in readme
    assert "Release checklist (no nvim-forge required)" in readme
    doc_text = doc_file.read_text(encoding="utf-8")
    assert f"{names.namespace}-install" in doc_text
    assert "scripts/verify.lua --manager all --source local" in doc_text

    if mcp_enabled:
        claude_cfg = json.loads((project / ".mcp.json").read_text(encoding="utf-8"))
        assert claude_cfg["mcpServers"]["nvim"]["command"] == "nvim-pilot"
        codex_cfg = (project / ".codex" / "config.toml").read_text(encoding="utf-8")
        assert 'command = "nvim-pilot"' in codex_cfg
        assert expected_skill_hashes(project / ".agents/skills")
        assert expected_skill_hashes(project / ".claude/skills")
        assert expected_skill_hashes(project / ".agents/skills") == expected_skill_hashes(
            project / ".claude/skills"
        )
        assert not (project / ".agents" / "skills" / "nvim-forge").exists()
        assert not (project / ".claude" / "skills" / "nvim-forge").exists()
    else:
        for path in (
            project / ".mcp.json",
            project / ".codex",
            project / ".agents" / "skills",
            project / ".claude" / "skills",
        ):
            assert not path.exists(), path


def _pack_home(tmp_path: Path, name: str = "home") -> Path:
    home = tmp_path / name
    (home / ".config").mkdir(parents=True, exist_ok=True)
    return home


def _consumer_env(home: Path, tools: dict[str, str]) -> dict[str, str]:
    env = minimal_env(dict(os.environ))
    env.update(
        {
            "HOME": str(home),
            "XDG_CONFIG_HOME": str(home / ".config"),
            "XDG_DATA_HOME": str(home / ".local" / "share"),
            "XDG_STATE_HOME": str(home / ".local" / "state"),
            "XDG_CACHE_HOME": str(home / ".cache"),
            "PATH": os.pathsep.join([str(Path(tools["nvim"]).parent), env.get("PATH", "")]),
        }
    )
    return env


def _install_into_pack(home: Path, package_name: str, project: Path) -> Path:
    target = (
        home / ".local" / "share" / "nvim" / "site" / "pack" / "vendor" / "start" / package_name
    )
    target.mkdir(parents=True, exist_ok=True)
    for rel in ("lua", "plugin", "doc"):
        source = project / rel
        if source.is_dir():
            shutil.copytree(source, target / rel)
    return target


def _run_consumer_script(
    tools: dict[str, str],
    home: Path,
    tmp_path: Path,
    script: str,
    *,
    cwd: Path | None = None,
) -> subprocess.CompletedProcess[str]:
    script_path = tmp_path / f"consumer_{hashlib.sha256(script.encode()).hexdigest()[:8]}.lua"
    script_path.write_text(script, encoding="utf-8")
    return subprocess.run(
        [tools["nvim"], "--headless", "-u", "NORC", "-i", "NONE", "-l", str(script_path)],
        cwd=cwd or tmp_path,
        env=_consumer_env(home, tools),
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )


def _git(project: Path, tools: dict[str, str], *args: str) -> None:
    result = CommandRunner().run(
        [tools["git"], "-C", str(project), *args],
        env=minimal_env(dict(os.environ)),
        timeout=30,
    )
    assert result.ok, result.stderr


def _commit_and_tag(project: Path, tools: dict[str, str], tag: str = "v0.1.0") -> None:
    _git(project, tools, "add", "-A")
    _git(
        project,
        tools,
        "-c",
        "user.name=Forge Test",
        "-c",
        "user.email=forge@example.invalid",
        "commit",
        "-qm",
        "test snapshot",
    )
    _git(project, tools, "tag", tag)


def test_library_template_real_sync_tests_rockspec_and_consumer(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    parent = tmp_path / "库 space" / "projects"
    parent.mkdir(parents=True)
    config = _config(tmp_path, tool_paths)
    created = run_new(config, name="mathlib.nvim", template="library", path=parent)
    assert created.ok, created.message
    project = parent / "mathlib.nvim"
    _verify_contract(project, "library", "mathlib.nvim", mcp_enabled=True)

    adapter = _sync(project, tool_paths, tmp_path / "lux-sandbox-library")
    lock_path = project / "lux.lock"
    assert lock_path.is_file()
    lock_bytes = lock_path.read_bytes()
    second = adapter.sync(project)
    assert second.ok, second.summary()
    assert lock_path.read_bytes() == lock_bytes
    lock_data = json.loads(lock_path.read_text(encoding="utf-8"))
    assert "test_dependencies" in lock_data
    assert "dependencies" not in lock_data or not lock_data["dependencies"].get("rocks")

    lua_interpreter = shutil.which("lua")
    if lua_interpreter:
        pure = CommandRunner().run(
            [lua_interpreter, "tests/pure_lua_spec.lua"],
            cwd=project,
            env=minimal_env(dict(os.environ)),
            timeout=30,
        )
        assert pure.ok, pure.stderr
        assert "pure lua spec: ok" in pure.stdout
    nvim_pure = CommandRunner().run(
        [tool_paths["nvim"], "--headless", "-u", "NONE", "-l", "tests/pure_lua_spec.lua"],
        cwd=project,
        env=minimal_env(dict(os.environ)),
        timeout=30,
    )
    assert nvim_pure.ok, nvim_pure.stderr
    assert "pure lua spec: ok" in nvim_pure.stdout
    _run_smoke(tool_paths["nvim"], project, tmp_path)

    test_config = _config(project, tool_paths)
    tested = run_test(test_config, suite="all")
    assert tested.ok, tested.message
    assert tested.data is not None
    assert tested.data["state"] == "passed"
    assert tested.data["counts"]["passed"] == 9
    assert tested.data["counts"]["total"] == 9
    assert_chaos_cases_collected("library", project, tested.data)

    check = run_check(test_config)
    assert check.exit_code == EXIT_OK, check.message
    check_data = check.data or {}
    assert check_data["counts"]["failed"] == 0
    required = {tool["status"] for tool in check_data["required_tools"].values()}
    assert required == {"ok"}

    # Rockspec generation after commit/tag.
    _commit_and_tag(project, tool_paths)
    rockspec = adapter.generate_rockspec(project, version="0.1.0", lua_version="5.1")
    assert rockspec.ok, rockspec.summary()
    rockspec_files = sorted(project.glob("*.rockspec"))
    assert len(rockspec_files) == 1
    rockspec_text = rockspec_files[0].read_text(encoding="utf-8")
    assert 'rockspec_format = "3.1"' in rockspec_text
    assert 'package = "mathlib"' in rockspec_text
    assert 'version = "0.1.0-1"' in rockspec_text
    assert "https://github.com/OWNER/mathlib/archive/refs/tags/v0.1.0.tar.gz" in rockspec_text
    assert (
        'mathlib = "lua/mathlib/init.lua"' in rockspec_text
        or '["mathlib"] = "lua/mathlib/init.lua"' in rockspec_text
    )
    assert "lua>=5.1" in rockspec_text
    assert "mini-nvim" not in rockspec_text
    syntax = CommandRunner().run(
        [
            tool_paths["nvim"],
            "--headless",
            "-u",
            "NONE",
            "-i",
            "NONE",
            "-c",
            "lua local f,e=loadfile("
            f"{json.dumps(str(rockspec_files[0]), ensure_ascii=False)}); "
            "if not f then io.stderr:write(e); os.exit(1) end",
            "-c",
            "qa!",
        ],
        env=minimal_env(dict(os.environ)),
        timeout=30,
    )
    assert syntax.ok, syntax.stderr

    # Consumer path: pure Lua library copied into a clean tree, no Forge/.lux.
    consumer = tmp_path / "consumer-library"
    (consumer / "lua").mkdir(parents=True)
    shutil.copytree(project / "lua" / "mathlib", consumer / "lua" / "mathlib")
    if lua_interpreter:
        lua_env = minimal_env(dict(os.environ))
        lua_env["PATH"] = os.pathsep.join(
            [str(Path(lua_interpreter).parent), lua_env.get("PATH", "")]
        )
        pure_consumer = CommandRunner().run(
            [
                lua_interpreter,
                "-e",
                (
                    f"package.path='{consumer}/lua/?.lua;"
                    f"{consumer}/lua/?/init.lua;'..package.path; "
                    "local l=require('mathlib'); assert(l.clamp(9,0,5)==5); "
                    "io.stdout:write('lua-consumer-ok')"
                ),
            ],
            cwd=consumer,
            env=lua_env,
            timeout=30,
        )
        assert pure_consumer.ok, pure_consumer.stderr
        assert "lua-consumer-ok" in pure_consumer.stdout
    nvim_consumer = CommandRunner().run(
        [
            tool_paths["nvim"],
            "--headless",
            "-u",
            "NONE",
            "-i",
            "NONE",
            "--cmd",
            f"set rtp+={consumer}",
            "-c",
            "lua local l=require('mathlib'); "
            "io.stdout:write('nvim-consumer-'..tostring(l.clamp(99,0,5)))",
            "-c",
            "qa!",
        ],
        cwd=tmp_path,
        env=minimal_env(dict(os.environ)),
        timeout=30,
    )
    assert nvim_consumer.ok, nvim_consumer.stderr
    assert "nvim-consumer-5" in nvim_consumer.stdout


def test_tui_template_real_sync_tests_and_git_consumer_pack(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    config = _config(tmp_path, tool_paths)
    created = run_new(config, name="tuipanel.nvim", template="tui", path=tmp_path)
    assert created.ok, created.message
    project = tmp_path / "tuipanel.nvim"
    _verify_contract(project, "tui", "tuipanel.nvim", mcp_enabled=True)
    lux_toml = (project / "lux.toml").read_text(encoding="utf-8")
    assert "github:jrop/morph.nvim" in lux_toml
    assert 'version = "v0.2.4"' in lux_toml
    readme = (project / "README.md").read_text(encoding="utf-8")
    assert "not on LuaRocks" in readme or "Not on LuaRocks" in readme
    assert "v0.2.4" in readme
    assert "nvelope" in readme

    adapter = _sync(project, tool_paths, tmp_path / "lux-sandbox-tui")
    morph_dirs = list((project / ".lux" / "5.1").glob("*-morph-nvim@v0.2.4-1"))
    assert morph_dirs, "morph-nvim pinned dependency must be installed by lx sync"
    assert (morph_dirs[0] / "src" / "morph.lua").is_file()
    lock_data = json.loads((project / "lux.lock").read_text(encoding="utf-8"))
    runtime_rocks = list(lock_data.get("dependencies", {}).get("rocks", {}).values())
    assert any(
        rock["name"] == "morph-nvim" and rock["version"] == "v0.2.4-1" for rock in runtime_rocks
    )
    test_rocks = list(lock_data.get("test_dependencies", {}).get("rocks", {}).values())
    assert any(rock["name"] == "mini-nvim" for rock in test_rocks)
    lock_bytes = (project / "lux.lock").read_bytes()
    assert adapter.sync(project).ok
    assert (project / "lux.lock").read_bytes() == lock_bytes

    test_config = _config(project, tool_paths)
    baseline = project / "tests" / "screenshots" / "panel_ui.txt"
    baseline_before = baseline.read_bytes()
    tested = run_test(test_config, suite="all")
    assert tested.ok, tested.message
    assert tested.data is not None
    assert tested.data["counts"] == {"passed": 14, "failed": 0, "skipped": 0, "total": 14}
    assert_chaos_cases_collected("tui", project, tested.data)
    assert baseline.read_bytes() == baseline_before

    check = run_check(test_config)
    assert check.exit_code == EXIT_OK, check.message

    # rockspec generation exposes the Git-only morph dependency limitation.
    _commit_and_tag(project, tool_paths)
    rockspec = adapter.generate_rockspec(project, version="0.1.0", lua_version="5.1")
    assert rockspec.ok, rockspec.summary()
    rockspec_text = sorted(project.glob("*.rockspec"))[0].read_text(encoding="utf-8")
    assert "morph-nvim==v0.2.4" in rockspec_text
    assert "tuipanel.panel" in rockspec_text
    assert "mini-nvim" not in rockspec_text

    # Consumer install: pack/start with plugin + pinned morph.nvim (no .lux/lx/Forge).
    home = _pack_home(tmp_path, "tui-consumer-home")
    _install_into_pack(home, "tuipanel", project)
    morph_target = (
        home
        / ".local"
        / "share"
        / "nvim"
        / "site"
        / "pack"
        / "vendor"
        / "start"
        / "morph.nvim"
        / "lua"
    )
    morph_target.mkdir(parents=True)
    shutil.copytree(morph_dirs[0] / "src", morph_target, dirs_exist_ok=True)
    script = """
local plugin = require("tuipanel")
assert(vim.api.nvim_get_commands({})["TuipanelStatus"] ~= nil, "command missing")
plugin.setup({ initial_count = 2, width = 56 })
local state = plugin.open()
vim.wait(500, function()
  if not state.bufnr or not vim.api.nvim_buf_is_valid(state.bufnr) then return false end
  local text = table.concat(vim.api.nvim_buf_get_lines(state.bufnr, 0, -1, false), "\\n")
  return text:find("Count: 2", 1, true) ~= nil
end, 10)
local text = table.concat(vim.api.nvim_buf_get_lines(state.bufnr, 0, -1, false), "\\n")
assert(text:find("Count: 2", 1, true) ~= nil, "panel did not render from consumer pack")
plugin.close()
assert(not vim.api.nvim_buf_is_valid(state.bufnr), "buffer not cleaned")
io.stdout:write("CONSUMER_OK")
io.stdout:flush()
"""
    consumer = _run_consumer_script(tool_paths, home, tmp_path, script)
    assert consumer.returncode == 0, consumer.stdout + consumer.stderr
    assert "CONSUMER_OK" in consumer.stdout


def test_agent_template_real_sync_tests_and_consumer(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    config = _config(tmp_path, tool_paths)
    created = run_new(config, name="agentbox.nvim", template="agent", path=tmp_path)
    assert created.ok, created.message
    project = tmp_path / "agentbox.nvim"
    _verify_contract(project, "agent", "agentbox.nvim", mcp_enabled=True)

    adapter = _sync(project, tool_paths, tmp_path / "lux-sandbox-agent")
    lock_data = json.loads((project / "lux.lock").read_text(encoding="utf-8"))
    assert not lock_data.get("dependencies", {}).get("rocks")
    assert any(
        rock["name"] == "mini-nvim"
        for rock in lock_data.get("test_dependencies", {}).get("rocks", {}).values()
    )
    assert (project / "lux.lock").is_file()
    lock_bytes = (project / "lux.lock").read_bytes()
    assert adapter.sync(project).ok
    assert (project / "lux.lock").read_bytes() == lock_bytes

    test_config = _config(project, tool_paths)
    tested = run_test(test_config, suite="all")
    assert tested.ok, tested.message
    assert tested.data is not None
    assert tested.data["counts"]["total"] == 19
    assert tested.data["counts"]["failed"] == 0
    assert_chaos_cases_collected("agent", project, tested.data)
    smoke = CommandRunner().run(
        [
            tool_paths["nvim"],
            "--headless",
            "-u",
            "tests/minimal_init.lua",
            "-l",
            "tests/smoke.lua",
        ],
        cwd=project,
        env=minimal_env(dict(os.environ)),
        timeout=60,
    )
    assert smoke.ok, smoke.stdout + smoke.stderr
    assert "smoke: ok" in smoke.stdout + smoke.stderr
    check = run_check(test_config)
    assert check.exit_code == EXIT_OK, check.message

    _commit_and_tag(project, tool_paths)
    rockspec = adapter.generate_rockspec(project, version="0.1.0", lua_version="5.1")
    assert rockspec.ok, rockspec.summary()
    rockspec_text = sorted(project.glob("*.rockspec"))[0].read_text(encoding="utf-8")
    assert "agentbox.transport" in rockspec_text
    assert "mini-nvim" not in rockspec_text

    home = _pack_home(tmp_path, "agent-consumer-home")
    _install_into_pack(home, "agentbox", project)
    script = """
local agent = require("agentbox")
local session = agent.new_session({
  transport = "fixture",
  chunks = { "ok", "!" },
  delay_ms = 0,
  timeout_ms = 500,
})
session:start("consumer prompt")
vim.wait(500, function()
  return session:state() == "completed" or session:state() == "failed"
end, 10)
assert(session:state() == "completed", "consumer session state: " .. session:state())
assert(session:response() == "ok!", "consumer response mismatch")
assert(session:close() == true)
assert(#agent.transports() >= 2)
io.stdout:write("CONSUMER_OK")
io.stdout:flush()
"""
    consumer = _run_consumer_script(tool_paths, home, tmp_path, script)
    assert consumer.returncode == 0, consumer.stdout + consumer.stderr
    assert "CONSUMER_OK" in consumer.stdout


def test_rpc_template_real_sync_tests_and_consumer(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    config = _config(tmp_path, tool_paths)
    created = run_new(config, name="rpcbox.nvim", template="rpc", path=tmp_path)
    assert created.ok, created.message
    project = tmp_path / "rpcbox.nvim"
    _verify_contract(project, "rpc", "rpcbox.nvim", mcp_enabled=True)
    readme = (project / "README.md").read_text(encoding="utf-8").replace("**", "")
    assert "not an MCP implementation" in readme
    assert "No TCP/UDP" in readme or "network port" in readme

    adapter = _sync(project, tool_paths, tmp_path / "lux-sandbox-rpc")
    lock_data = json.loads((project / "lux.lock").read_text(encoding="utf-8"))
    assert not lock_data.get("dependencies", {}).get("rocks")
    assert any(
        rock["name"] == "mini-nvim"
        for rock in lock_data.get("test_dependencies", {}).get("rocks", {}).values()
    )
    assert adapter.sync(project).ok

    test_config = _config(project, tool_paths)
    tested = run_test(test_config, suite="all")
    assert tested.ok, tested.message
    assert tested.data is not None
    assert tested.data["counts"]["total"] == 24
    assert tested.data["counts"]["failed"] == 0
    assert_chaos_cases_collected("rpc", project, tested.data)
    smoke = CommandRunner().run(
        [
            tool_paths["nvim"],
            "--headless",
            "-u",
            "tests/minimal_init.lua",
            "-c",
            "luafile tests/smoke.lua",
            "-c",
            "qa!",
        ],
        cwd=project,
        env=minimal_env(dict(os.environ)),
        timeout=60,
    )
    assert smoke.ok, smoke.stdout + smoke.stderr
    assert "smoke: ok" in smoke.stdout + smoke.stderr
    check = run_check(test_config)
    assert check.exit_code == EXIT_OK, check.message

    _commit_and_tag(project, tool_paths)
    rockspec = adapter.generate_rockspec(project, version="0.1.0", lua_version="5.1")
    assert rockspec.ok, rockspec.summary()
    rockspec_text = sorted(project.glob("*.rockspec"))[0].read_text(encoding="utf-8")
    assert "rpcbox.framing" in rockspec_text
    assert "rpcbox.client" in rockspec_text
    assert "mini-nvim" not in rockspec_text

    home = _pack_home(tmp_path, "rpc-consumer-home")
    pack_plugin = _install_into_pack(home, "rpcbox", project)
    mock_script = pack_plugin / "scripts" / "mock_rpc_server.lua"
    mock_script.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(project / "scripts" / "mock_rpc_server.lua", mock_script)
    script = f"""
local rpc = require("rpcbox")
local framing = require("rpcbox.framing")
local encoded = framing.encode({{ jsonrpc = "2.0", id = 1, method = "ping" }})
local messages = framing.new_decoder():feed(encoded)
assert(#messages == 1 and messages[1].method == "ping")
local client = rpc.new_client({{
  argv = {{
    vim.v.progpath, "--headless", "-u", "NONE", "-l",
    {json.dumps(str(mock_script), ensure_ascii=False)},
  }},
  timeout_ms = 1000,
}})
local echoed, err = client:request_sync("echo", {{ value = 42 }}, 1000)
assert(err == nil, "echo error: " .. vim.inspect(err))
assert(echoed.value == 42)
local _, shutdown_err = client:shutdown()
assert(shutdown_err == nil, "shutdown error: " .. vim.inspect(shutdown_err))
vim.wait(1000, function() return client:is_exited() end, 10)
io.stdout:write("CONSUMER_OK")
io.stdout:flush()
"""
    consumer = _run_consumer_script(tool_paths, home, tmp_path, script)
    assert consumer.returncode == 0, consumer.stdout + consumer.stderr
    assert "CONSUMER_OK" in consumer.stdout


def test_basic_template_real_sync_tests_and_chaos_cases(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    config = _config(tmp_path, tool_paths)
    created = run_new(config, name="basic-chaos.nvim", template="basic", path=tmp_path)
    assert created.ok, created.message
    project = tmp_path / "basic-chaos.nvim"
    _verify_contract(project, "basic", "basic-chaos.nvim", mcp_enabled=True)
    _sync(project, tool_paths, tmp_path / "lux-sandbox-basic")
    test_config = _config(project, tool_paths)
    tested = run_test(test_config, suite="all")
    assert tested.ok, tested.message
    assert tested.data is not None
    assert tested.data["counts"] == {"passed": 14, "failed": 0, "skipped": 0, "total": 14}
    assert_chaos_cases_collected("basic", project, tested.data)


def test_old_project_without_scenarios_compatibility_and_init_adds_chaos_assets(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    config = _config(tmp_path, tool_paths)
    created = run_new(config, name="old-project.nvim", template="basic", path=tmp_path, no_mcp=True)
    assert created.ok, created.message
    project = tmp_path / "old-project.nvim"
    (project / "tests" / "scenarios" / "chaos.md").unlink()
    (project / "tests" / "scenarios" / "chaos.json").unlink()
    (project / "tests" / "scenarios").rmdir()
    rule_path = project / ".agents" / "rules" / "testing.md"
    rule_path.write_text(
        rule_path.read_text(encoding="utf-8") + "\nOLD_PROJECT_CUSTOM_RULE\n", encoding="utf-8"
    )
    _sync(project, tool_paths, tmp_path / "lux-sandbox-old")
    test_config = _config(project, tool_paths)
    old_tests = run_test(test_config, suite="all")
    assert old_tests.ok, old_tests.message
    assert old_tests.data is not None
    assert old_tests.data["counts"]["total"] == 14
    before = {
        path.relative_to(project).as_posix(): hashlib.sha256(path.read_bytes()).hexdigest()
        for path in project.rglob("*")
        if path.is_file() and ".git" not in path.parts
    }

    migrated = run_init(config, path=project, no_mcp=True)
    assert migrated.ok, migrated.message
    assert migrated.data is not None
    statuses = {item["path"]: item["status"] for item in migrated.data["files"]}
    assert statuses["tests/scenarios/chaos.md"] == "create"
    assert statuses["tests/scenarios/chaos.json"] == "create"
    assert "OLD_PROJECT_CUSTOM_RULE" in rule_path.read_text(encoding="utf-8")
    for rel, digest in before.items():
        if rel in {"tests/scenarios/chaos.md", "tests/scenarios/chaos.json"}:
            continue
        assert hashlib.sha256((project / rel).read_bytes()).hexdigest() == digest, rel
    assert (project / "tests" / "scenarios" / "chaos.md").is_file()
    assert (project / "tests" / "scenarios" / "chaos.json").is_file()
    after_tests = run_test(test_config, suite="all")
    assert after_tests.ok, after_tests.message
    assert after_tests.data is not None
    assert after_tests.data["counts"]["total"] == 14


def test_all_templates_default_and_no_mcp_generation_contracts(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    parent = tmp_path / "matrix space"
    parent.mkdir()
    config = _config(tmp_path, tool_paths)
    stylua = _optional_stylua()
    for template_id in ("basic", "library", "tui", "agent", "rpc", "cli"):
        name = f"{template_id}-default.nvim"
        created = run_new(config, name=name, template=template_id, path=parent)
        assert created.ok, (template_id, created.message)
        project = parent / name
        _verify_contract(project, template_id, name, mcp_enabled=True)
        if stylua:
            lua_files = sorted(
                str(path.relative_to(project))
                for base in ("lua", "plugin", "tests", "scripts")
                if (project / base).is_dir()
                for path in (project / base).rglob("*.lua")
            )
            fmt = CommandRunner().run(
                [stylua, "--check", *lua_files],
                cwd=project,
                env=minimal_env(dict(os.environ)),
                timeout=60,
            )
            assert fmt.ok, (template_id, fmt.stdout, fmt.stderr)

        skipped_name = f"{template_id}-nomcp.nvim"
        skipped = run_new(config, name=skipped_name, template=template_id, path=parent, no_mcp=True)
        assert skipped.ok, (template_id, skipped.message)
        assert skipped.data is not None
        assert skipped.data["mcp"]["enabled"] is False
        assert "--no-mcp" in skipped.data["mcp"]["note"]
        skipped_project = parent / skipped_name
        _verify_contract(skipped_project, template_id, skipped_name, mcp_enabled=False)

    from nvim_forge.workflows.scaffold import run_templates

    catalog = run_templates()
    assert catalog.data is not None
    assert sorted(item["id"] for item in catalog.data["templates"]) == [
        "agent",
        "basic",
        "cli",
        "library",
        "rpc",
        "tui",
    ]
    # Templates do not leak each other's namespaces or generated files.
    for template_id in ("basic", "library", "tui", "agent", "rpc", "cli"):
        project = parent / f"{template_id}-default.nvim"
        lua_dirs = [p.name for p in (project / "lua").iterdir() if p.is_dir()]
        assert len(lua_dirs) == 1
        names = normalize_names(f"{template_id}-default.nvim")
        assert lua_dirs == [names.namespace]
        assert not (project / ".lux").exists()


def _tree_hashes(root: Path) -> dict[str, str]:
    return {
        path.relative_to(root).as_posix(): hashlib.sha256(path.read_bytes()).hexdigest()
        for path in sorted(root.rglob("*"))
        if path.is_file() and not path.is_symlink()
    }


def test_all_templates_init_twice_fills_missing_and_is_idempotent(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    parent = tmp_path / "init matrix"
    parent.mkdir()
    config = _config(tmp_path, tool_paths)
    for template_id in ("basic", "library", "tui", "agent", "rpc", "cli"):
        name = f"{template_id}-init.nvim"
        created = run_new(config, name=name, template=template_id, path=parent, no_mcp=True)
        assert created.ok, (template_id, created.message)
        project = parent / name
        names = normalize_names(name)
        manifest = load_template(template_id)
        business = {
            entry.output.replace("{{ namespace }}", names.namespace): hashlib.sha256(
                (project / entry.output.replace("{{ namespace }}", names.namespace)).read_bytes()
            ).hexdigest()
            for entry in manifest.files
            if entry.role in {"implementation", "config"}
        }
        before = _tree_hashes(project)

        first = run_init(config, path=project)
        assert first.ok, (template_id, first.message)
        assert first.data is not None
        assert first.data["template"] == template_id
        for rel, digest in business.items():
            assert hashlib.sha256((project / rel).read_bytes()).hexdigest() == digest, (
                template_id,
                rel,
            )
        _verify_contract(project, template_id, name, mcp_enabled=True)
        assert _tree_hashes(project) != before
        for entry in manifest.files:
            rel = entry.output.replace("{{ namespace }}", names.namespace)
            if rel in business:
                assert hashlib.sha256((project / rel).read_bytes()).hexdigest() == business[rel]

        after_first = _tree_hashes(project)
        second = run_init(config, path=project)
        assert second.ok, (template_id, second.message)
        assert second.data is not None
        assert all(item["status"] in {"unchanged", "preserved"} for item in second.data["files"])
        assert _tree_hashes(project) == after_first

        # Simulate an older project without metadata: detection must still pick the template.
        metadata = project / ".nvim-forge.json"
        assert metadata.is_file()
        metadata.unlink()
        expected_without_metadata = {
            key: value for key, value in after_first.items() if key != ".nvim-forge.json"
        }
        legacy = run_init(config, path=project)
        assert legacy.ok, (template_id, legacy.message)
        assert legacy.data is not None
        assert legacy.data["template"] == template_id
        assert _tree_hashes(project) == expected_without_metadata


def _stage_env(base: Path, tools: dict[str, str]) -> dict[str, str]:
    home = base / "home"
    tmpdir = base / "tmp"
    for sub in (
        ".config",
        ".local/share",
        ".local/state",
        ".cache",
    ):
        (home / sub).mkdir(parents=True, exist_ok=True)
    tmpdir.mkdir(parents=True, exist_ok=True)
    env = minimal_env(dict(os.environ))
    env.update(
        {
            "HOME": str(home),
            "XDG_CONFIG_HOME": str(home / ".config"),
            "XDG_DATA_HOME": str(home / ".local" / "share"),
            "XDG_STATE_HOME": str(home / ".local" / "state"),
            "XDG_CACHE_HOME": str(home / ".cache"),
            "TMPDIR": str(tmpdir),
            "TEMP": str(tmpdir),
            "TMP": str(tmpdir),
            "PATH": os.pathsep.join([str(Path(tools["lx"]).parent), env.get("PATH", "")]),
        }
    )
    return env


def test_baseline_snapshot_raw_stages_use_isolated_subprocess_envs(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    parent = tmp_path / "baseline-projects"
    parent.mkdir()
    config = _config(tmp_path, tool_paths)
    created = run_new(
        config,
        name="baseline.nvim",
        template="basic",
        path=parent,
        no_mcp=True,
    )
    assert created.ok, created.message
    project = parent / "baseline.nvim"
    _sync(project, tool_paths, tmp_path / "baseline-sync")
    lock_digest = hashlib.sha256((project / "lux.lock").read_bytes()).hexdigest()
    tree_before = {
        rel: digest
        for rel, digest in _tree_hashes(project).items()
        if not rel.startswith((".lux/", ".git/"))
    }
    assert "lux.lock" in tree_before

    stage_environments: list[dict[str, str]] = []
    smoke_env = _stage_env(tmp_path / "stage-smoke", tool_paths)
    stage_environments.append(smoke_env)
    smoke = CommandRunner().run(
        [
            tool_paths["nvim"],
            "--headless",
            "-u",
            "tests/minimal_init.lua",
            "-c",
            "luafile tests/smoke.lua",
            "-c",
            "qa!",
        ],
        cwd=project,
        env=smoke_env,
        timeout=60,
    )
    assert smoke.ok, smoke.stdout + smoke.stderr
    assert "smoke: ok" in smoke.stdout + smoke.stderr

    dev_env = _stage_env(tmp_path / "stage-dev", tool_paths)
    stage_environments.append(dev_env)
    dev = CommandRunner().run(
        [tool_paths["nvim"], "-l", "scripts/dev.lua", "--headless"],
        cwd=project,
        env=dev_env,
        timeout=60,
    )
    assert dev.ok, dev.stdout + dev.stderr
    assert "dev: ready" in dev.stdout

    tests_env = _stage_env(tmp_path / "stage-tests", tool_paths)
    stage_environments.append(tests_env)
    report = tmp_path / "baseline-native-report.json"
    tests = CommandRunner().run(
        [
            tool_paths["nvim"],
            "--headless",
            "-u",
            "tests/minimal_init.lua",
            "-l",
            "scripts/test.lua",
            "--suite",
            "all",
            "--report",
            str(report),
        ],
        cwd=project,
        env=tests_env,
        timeout=120,
    )
    assert tests.ok, tests.stdout + tests.stderr
    assert report.is_file()
    report_data = json.loads(report.read_text(encoding="utf-8"))
    assert report_data["counts"]["total"] == 14
    assert report_data["counts"]["failed"] == 0
    assert report_data["exit_code"] == 0

    homes = {env["HOME"] for env in stage_environments}
    assert len(homes) == 3 and str(Path.home()) not in homes
    assert all(Path(home).is_dir() for home in homes)
    tool_lx = shutil.which("lx", path=tests_env["PATH"])
    assert tool_lx == tool_paths["lx"]
    # Read-only baseline commands must not modify the project tree or lockfile.
    after = _tree_hashes(project)
    for rel, digest in tree_before.items():
        assert after.get(rel) == digest, rel
    assert hashlib.sha256((project / "lux.lock").read_bytes()).hexdigest() == lock_digest


def test_init_restores_missing_verify_scripts_and_never_overwrites_readme(
    tmp_path: Path,
) -> None:
    nvim = _require("nvim")
    git = _require("git")
    env = minimal_env(dict(os.environ))
    config = AppConfig(
        cwd=tmp_path,
        env=env,
        tools=ToolPaths(nvim=nvim, lx=None, git=git, nvim_pilot=None),
    )
    created = run_new(
        config,
        name="legacy-verify.nvim",
        template="basic",
        path=tmp_path,
        no_mcp=True,
    )
    assert created.ok, created.message
    project = tmp_path / "legacy-verify.nvim"
    (project / "scripts" / "verify.lua").unlink()
    (project / "scripts" / "verify" / "feature.lua").unlink()
    readme_before = (project / "README.md").read_bytes()

    restored = run_init(config, path=project, no_mcp=True)
    assert restored.ok, restored.message
    assert restored.data is not None
    statuses = {item["path"]: item["status"] for item in restored.data["files"]}
    assert statuses["scripts/verify.lua"] == "create"
    assert statuses["scripts/verify/feature.lua"] == "create"
    assert (project / "scripts" / "verify.lua").is_file()
    assert (project / "scripts" / "verify" / "feature.lua").is_file()
    assert (project / "README.md").read_bytes() == readme_before

    # A modified README is preserved and reported; missing files are still filled.
    (project / "README.md").write_text("# custom local readme\n", encoding="utf-8")
    (project / "scripts" / "verify" / "managers.lua").unlink()
    preserved = run_init(config, path=project, no_mcp=True)
    assert preserved.ok, preserved.message
    assert preserved.data is not None
    assert (project / "scripts" / "verify" / "managers.lua").is_file()
    assert (project / "README.md").read_text(encoding="utf-8") == "# custom local readme\n"
    assert any(item["path"] == "README.md" for item in preserved.data["migration_differences"])
    after = _tree_hashes(project)
    repeated = run_init(config, path=project, no_mcp=True)
    assert repeated.ok, repeated.message
    assert _tree_hashes(project) == after


def test_cli_template_real_sync_tests_and_consumer(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    config = _config(tmp_path, tool_paths)
    created = run_new(config, name="cli-runner.nvim", template="cli", path=tmp_path)
    assert created.ok, created.message
    project = tmp_path / "cli-runner.nvim"
    _verify_contract(project, "cli", "cli-runner.nvim", mcp_enabled=True)

    adapter = _sync(project, tool_paths, tmp_path / "lux-sandbox-cli")
    lock_data = json.loads((project / "lux.lock").read_text(encoding="utf-8"))
    assert not lock_data.get("dependencies", {}).get("rocks")
    assert any(
        rock["name"] == "mini-nvim"
        for rock in lock_data.get("test_dependencies", {}).get("rocks", {}).values()
    )

    test_config = _config(project, tool_paths)
    smoke_test = run_test(test_config, suite="smoke")
    assert smoke_test.ok, smoke_test.message
    tested = run_test(test_config, suite="all")
    assert tested.ok, tested.message
    assert tested.data is not None
    assert tested.data["counts"]["failed"] == 0
    assert tested.data["counts"]["passed"] == 21
    assert_chaos_cases_collected("cli", project, tested.data)
    check = run_check(test_config)
    assert check.exit_code == EXIT_OK, check.message

    _commit_and_tag(project, tool_paths)
    rockspec = adapter.generate_rockspec(project, version="0.1.0", lua_version="5.1")
    assert rockspec.ok, rockspec.summary()
    rockspec_text = sorted(project.glob("*.rockspec"))[0].read_text(encoding="utf-8")
    assert "cli_runner.runner" in rockspec_text
    assert "mini-nvim" not in rockspec_text

    # Install a consumer copy with only runtime files + demo script in native pack layout.
    home = _pack_home(tmp_path, "cli-consumer-home")
    pack_plugin = _install_into_pack(home, "cli-runner", project)
    scripts_dir = pack_plugin / "scripts"
    scripts_dir.mkdir(parents=True, exist_ok=True)
    shutil.copy2(project / "scripts" / "mock_cli.lua", scripts_dir / "mock_cli.lua")

    unrelated_cwd = tmp_path / "consumer-cwd-1"
    unrelated_cwd.mkdir()
    script = f"""
local plugin = require("cli_runner")
local src = debug.getinfo(plugin.setup, 'S').source or ''
if src:sub(1, 1) == '@' then src = src:sub(2) end
local real = vim.uv.fs_realpath(src) or vim.fs.normalize(src)
local expected_root = vim.uv.fs_realpath({json.dumps(str(pack_plugin))})
assert(real:find(expected_root, 1, true) == 1, 'consumer loaded module from source tree: ' .. real)
plugin.setup({{ present = false }})
local done, got, run_err = false, nil, nil
plugin.run("consumer 中文 pack", {{
  on_done = function(res, err)
    done = true
    got = res
    run_err = err
  end,
}})
assert(vim.wait(5000, function() return done end, 10), "consumer run timeout")
assert(run_err == nil, vim.inspect(run_err))
assert(got and got.text == "consumer 中文 pack", vim.inspect(got))
assert(plugin.teardown({{ wait_ms = 1000 }}) == true)
io.stdout:write("CONSUMER_OK")
io.stdout:flush()
"""
    consumer = _run_consumer_script(tool_paths, home, tmp_path, script, cwd=unrelated_cwd)
    assert consumer.returncode == 0, consumer.stdout + consumer.stderr
    assert "CONSUMER_OK" in consumer.stdout

    # Delete demo script from installed pack copy only: must fail without reading source tree.
    (pack_plugin / "scripts" / "mock_cli.lua").unlink()
    assert (project / "scripts" / "mock_cli.lua").is_file()
    unrelated_cwd2 = tmp_path / "consumer-cwd-2"
    unrelated_cwd2.mkdir()
    fail_script = """
local plugin = require("cli_runner")
plugin.setup({ present = false })
local done, got, run_err = false, nil, nil
plugin.run("must-not-fallback", {
  on_done = function(res, err)
    done = true
    got = res
    run_err = err
  end,
})
assert(vim.wait(5000, function() return done end, 10), "missing script run did not finish")
assert(got == nil, "missing script unexpectedly returned result")
assert(run_err and run_err.state == "exit_error", vim.inspect(run_err))
assert(plugin.result() == nil, "result retained after failure")
io.stdout:write("PACK_MISSING_OK")
io.stdout:flush()
"""
    failed_consumer = _run_consumer_script(
        tool_paths, home, tmp_path, fail_script, cwd=unrelated_cwd2
    )
    assert failed_consumer.returncode == 0, failed_consumer.stdout + failed_consumer.stderr
    assert "PACK_MISSING_OK" in failed_consumer.stdout


def test_cli_git_rev_parse_ktd5_independent_tool_acceptance(tmp_path: Path) -> None:
    git_bin = shutil.which("git")
    if not git_bin:
        pytest.skip("blocked: git executable not available for KTD5 independent tool acceptance")
    nvim = _require("nvim")

    repo = tmp_path / "独立 git repo space"
    repo.mkdir()
    init_git = subprocess.run(
        [git_bin, "init", "-q"],
        cwd=repo,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert init_git.returncode == 0, init_git.stderr
    nested = repo / "sub dir"
    nested.mkdir()
    rev_parse = subprocess.run(
        [git_bin, "rev-parse", "--show-toplevel"],
        cwd=nested,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert rev_parse.returncode == 0, rev_parse.stderr
    expected_root = Path(rev_parse.stdout.strip()).resolve()

    config = AppConfig(
        cwd=tmp_path,
        env=minimal_env(dict(os.environ)),
        tools=ToolPaths(nvim=nvim, lx=shutil.which("lx"), git=git_bin, nvim_pilot=None),
    )
    created = run_new(config, name="git-adapter.nvim", template="cli", path=tmp_path, no_mcp=True)
    assert created.ok, created.message
    project = tmp_path / "git-adapter.nvim"
    lux_text = (project / "lux.toml").read_text(encoding="utf-8")
    assert "[dependencies]" not in lux_text
    assert load_template("cli").requirements["runtime_lua_dependencies"] == []

    script_path = tmp_path / "ktd5_check.lua"
    script_path.write_text(
        f"""
local plugin = require("git_adapter")
plugin.setup({{
  executable = {json.dumps(git_bin)},
  args = {{ "rev-parse", "--show-toplevel" }},
  timeout_ms = 5000,
  present = false,
  parse = function(stdout)
    if type(stdout) ~= "string" then return nil, "not string" end
    local line = vim.trim(stdout)
    if line == "" then return nil, "empty" end
    local real = vim.uv.fs_realpath(line) or line
    return {{ text = line, root = vim.fs.normalize(real) }}
  end,
}})
local done, got, run_err = false, nil, nil
plugin.run(nil, {{
  on_done = function(res, err)
    done = true
    got = res
    run_err = err
  end,
}})
assert(vim.wait(6000, function() return done end, 10), "git run timed out")
assert(run_err == nil, vim.inspect(run_err))
local st = plugin.status()
assert(st.state == "success" and st.tool == "git", vim.inspect(st))
assert(vim.uv.kill(st.pid, 0) == nil, "git subprocess still running")
assert(plugin.teardown({{ wait_ms = 500 }}) == true)
io.stdout:write(vim.json.encode({{ root = got.root, text = got.text, state = st.state }}))
io.stdout:flush()
os.exit(0)
""",
        encoding="utf-8",
    )
    env = minimal_env(dict(os.environ))
    proc = subprocess.run(
        [
            nvim,
            "--headless",
            "--clean",
            "-u",
            str(project / "tests" / "minimal_init.lua"),
            "-l",
            str(script_path),
        ],
        cwd=nested,
        env=env,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr
    payload = json.loads(proc.stdout.strip().splitlines()[-1])
    assert Path(payload["root"]).resolve() == expected_root
    assert Path(payload["text"]).resolve() == expected_root
    assert payload["state"] == "success"
