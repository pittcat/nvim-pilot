"""Installed three-component (Pilot + Forge + Cockpit) project workflows.

These tests use real Neovim, Lux and the built nvim-pilot CLI in isolated
temporary directories; they never touch the user's working tree or config.
"""

from __future__ import annotations

import json
import os
import shutil
import stat
import subprocess
from pathlib import Path

import pytest

from nvim_forge.adapters import CommandRunner, LuxAdapter, minimal_env
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.workflows.build import run_build
from nvim_forge.workflows.scaffold import run_new
from nvim_forge.workflows.test_runner import run_test

pytestmark = pytest.mark.real_tools

REPO_ROOT = Path(__file__).resolve().parents[3]


def _require(name: str) -> str:
    found = shutil.which(name)
    if not found:
        pytest.skip(f"required real tool not available on PATH: {name}")
    return found


def _pilot_bin() -> str:
    configured = os.environ.get("NVIM_PILOT_BIN")
    if configured and Path(configured).is_file():
        return configured
    built = REPO_ROOT / "target" / "debug" / "nvim-pilot"
    if built.is_file():
        return str(built)
    built_release = REPO_ROOT / "target" / "release" / "nvim-pilot"
    if built_release.is_file():
        return str(built_release)
    found = shutil.which("nvim-pilot")
    if found:
        return found
    pytest.skip("nvim-pilot binary not available (build it or set NVIM_PILOT_BIN)")
    raise AssertionError("unreachable")


@pytest.fixture()
def tool_paths() -> dict[str, str]:
    return {
        "nvim": _require("nvim"),
        "lx": _require("lx"),
        "git": _require("git"),
        "nvim_pilot": _pilot_bin(),
    }


def _config(cwd: Path, tools: dict[str, str], extra_env: dict[str, str] | None = None) -> AppConfig:
    env = minimal_env(dict(os.environ))
    env.setdefault("NVIM_PILOT_FORGE_DIR", str(REPO_ROOT / "forge"))
    if extra_env:
        env.update(extra_env)
    return AppConfig(
        cwd=cwd,
        env=env,
        tools=ToolPaths(
            nvim=tools["nvim"],
            lx=tools["lx"],
            git=tools["git"],
            nvim_pilot=tools["nvim_pilot"],
        ),
    )


def _sync(project: Path, tools: dict[str, str], sandbox_root: Path) -> LuxAdapter:
    sandbox_root.mkdir(parents=True, exist_ok=True)
    (sandbox_root / "home").mkdir(exist_ok=True)
    env = LuxAdapter.sandbox_env(sandbox_root, base=dict(os.environ), include_proxy=False)
    env["PATH"] = os.pathsep.join([str(Path(tools["lx"]).parent), env.get("PATH", "")])
    adapter = LuxAdapter(tools["lx"], env=env, timeout=240)
    result = adapter.sync(project)
    assert result.ok, result.summary()
    return adapter


def _git(project: Path, tools: dict[str, str]) -> None:
    for args in (
        ["init", "-q"],
        ["add", "-A"],
        [
            "-c",
            "user.name=Forge Test",
            "-c",
            "user.email=forge@example.invalid",
            "commit",
            "-qm",
            "test snapshot",
        ],
        ["tag", "v0.1.0"],
    ):
        result = CommandRunner().run(
            [tools["git"], *args],
            cwd=project,
            env=minimal_env(dict(os.environ)),
            timeout=30,
        )
        assert result.ok, result.stderr


def _run_pilot(
    tools: dict[str, str],
    args: list[str],
    cwd: Path,
    home: Path,
    timeout: float = 180.0,
) -> subprocess.CompletedProcess[str]:
    env = minimal_env(dict(os.environ))
    env["HOME"] = str(home)
    env["XDG_CONFIG_HOME"] = str(home / ".config")
    env["XDG_DATA_HOME"] = str(home / ".local" / "share")
    env["XDG_CACHE_HOME"] = str(home / ".cache")
    env["NVIM_PILOT_FORGE_DIR"] = str(REPO_ROOT / "forge")
    env["PATH"] = os.pathsep.join([str(Path(tools["nvim_pilot"]).parent), env.get("PATH", "")])
    return subprocess.run(
        [tools["nvim_pilot"], *args],
        cwd=cwd,
        env=env,
        text=True,
        capture_output=True,
        timeout=timeout,
        check=False,
    )


def test_basic_managed_project_full_chain(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    parent = tmp_path / "projects"
    parent.mkdir()
    config = _config(tmp_path / "work", tool_paths)
    (tmp_path / "work").mkdir()
    created = run_new(
        config,
        name="managed_demo.nvim",
        template="basic",
        managed=True,
        no_mcp=True,
        path=parent,
    )
    assert created.ok, created.message
    project = parent / "managed_demo.nvim"
    for relative in (
        "nvim-pilot.toml",
        "lua/managed_demo/managed.lua",
        "tests/unit/test_managed.lua",
        "docs/managed-development.md",
    ):
        assert (project / relative).is_file(), relative
    manifest = json.loads((project / ".nvim-forge.json").read_text(encoding="utf-8"))
    assert manifest["template"] == "basic"
    assert "managed" in json.dumps(manifest) or "managed.lua" in json.dumps(manifest)

    _sync(project, tool_paths, tmp_path / "lux-sandbox")

    project_config = _config(project, tool_paths)
    initial = run_test(project_config, suite="all")
    assert initial.ok, initial.message
    assert initial.data is not None and initial.data["state"] == "passed"

    # External source change keeps tests green.
    entry = project / "lua" / "managed_demo" / "init.lua"
    original = entry.read_text(encoding="utf-8")
    entry.write_text(original + "\n-- external change\n", encoding="utf-8")
    changed = run_test(project_config, suite="unit")
    assert changed.ok, changed.message

    # Fault injection fails clearly, then restoring the source passes.
    managed = project / "lua" / "managed_demo" / "managed.lua"
    managed_original = managed.read_text(encoding="utf-8")
    managed.write_text(managed_original + "\nlocal broken = (\n", encoding="utf-8")
    broken = run_test(project_config, suite="unit")
    assert not broken.ok, broken.message
    managed.write_text(managed_original, encoding="utf-8")

    # Clean verification with a fresh sandbox/tree and same source passes.
    cold = run_test(project_config, suite="all")
    assert cold.ok, cold.message
    assert cold.data is not None and cold.data["state"] == "passed"

    # Build and install verification use the committed project snapshot.
    _git(project, tool_paths)
    built = run_build(
        project_config,
        run_sync=True,
        run_tests=True,
        run_check=True,
        verify_install=True,
    )
    assert built.ok, built.message
    assert built.data is not None
    stages = {item["name"]: item for item in built.data["stages"]}
    assert stages["tests"]["status"] == "passed"
    assert stages["verify_install"]["status"] == "passed"
    assert (project / "dist" / "manifest.json").is_file()


def test_other_templates_keep_their_capability_contracts(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    work = tmp_path / "work"
    work.mkdir()
    config = _config(work, tool_paths)
    parent = tmp_path / "projects"
    parent.mkdir()

    def generate(name: str, template: str) -> Path:
        result = run_new(config, name=name, template=template, no_mcp=True, path=parent)
        assert result.ok, result.message
        return parent / name

    library = generate("pure_lib.nvim", "library")
    import re

    vim_api = re.compile(r"\bvim\.(api|fn|o|bo|wo|opt|cmd|keymap|notify|schedule|loop|uv|g)\b")
    for path in (library / "lua").rglob("*.lua"):
        text = path.read_text(encoding="utf-8")
        assert not vim_api.search(text), f"library source depends on vim: {path}"
    assert (library / "tests" / "pure_lua_spec.lua").is_file()
    pure = CommandRunner().run(
        [
            tool_paths["nvim"],
            "--headless",
            "-u",
            "NONE",
            "-l",
            "tests/pure_lua_spec.lua",
        ],
        cwd=library,
        env=minimal_env(dict(os.environ)),
        timeout=30,
    )
    assert pure.ok, pure.stderr

    agent = generate("local_agent.nvim", "agent")
    mock_agent = agent / "scripts" / "mock_agent_cli.lua"
    assert mock_agent.is_file()
    assert "mock_agent_cli" in (
        agent / "tests" / "integration" / "test_stream_ui.lua"
    ).read_text(encoding="utf-8")
    assert (agent / "tests" / "scenarios" / "stream.md").is_file()
    mock_run = subprocess.run(
        [
            tool_paths["nvim"],
            "--headless",
            "-u",
            "NONE",
            "-l",
            "scripts/mock_agent_cli.lua",
        ],
        cwd=agent,
        env=minimal_env(dict(os.environ)),
        input='{"type":"prompt","text":"hi"}\n',
        text=True,
        capture_output=True,
        timeout=30,
        check=False,
    )
    assert mock_run.returncode == 0, mock_run.stderr
    assert '"type":"chunk"' in mock_run.stdout and '"type":"done"' in mock_run.stdout

    rpc = generate("local_rpc.nvim", "rpc")
    assert (rpc / "scripts" / "mock_rpc_server.lua").is_file()
    rpc_test = (rpc / "tests" / "integration" / "test_stdio_server.lua").read_text(
        encoding="utf-8"
    )
    rpc_client = (rpc / "lua" / "local_rpc" / "client.lua").read_text(encoding="utf-8")
    assert "cancel" in rpc_test.lower() and "cancel" in rpc_client.lower()

    tui = generate("git_tui.nvim", "tui")
    tui_manifest = json.loads((tui / ".nvim-forge.json").read_text(encoding="utf-8"))
    assert tui_manifest["template"] == "tui"
    agents_text = (tui / "AGENTS.md").read_text(encoding="utf-8")
    assert "verify_install: skipped" in agents_text
    assert "luarocks_publishable: false" in agents_text
    assert "blocked" in agents_text
    assert (tui / "tests" / "scenarios" / "panel.md").is_file()


def test_upgraded_skills_complete_task_and_refuse_permission(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    home = tmp_path / "home"
    home.mkdir()
    skill_dir = tmp_path / "installed-skills"
    first = _run_pilot(
        tool_paths,
        ["skills", "install", "--dir", str(skill_dir)],
        tmp_path,
        home,
    )
    assert first.returncode == 0, first.stderr
    assert (skill_dir / "nvim-plugin-dev" / "references" / "managed-development.md").is_file()
    # Upgrade over the existing installation with --force.
    second = _run_pilot(
        tool_paths,
        ["skills", "install", "--dir", str(skill_dir), "--force"],
        tmp_path,
        home,
    )
    assert second.returncode == 0, second.stderr
    assert (skill_dir / "nvim-plugin-dev" / "references" / "managed-development.md").is_file()

    # Successful task using the upgraded, isolated installation: generate a
    # managed project through the Pilot CLI route.
    generated = _run_pilot(
        tool_paths,
        [
            "new",
            "skill_demo.nvim",
            "--template",
            "basic",
            "--managed",
            "--no-mcp",
            "--json",
        ],
        tmp_path,
        home,
    )
    assert generated.returncode == 0, generated.stdout + generated.stderr
    payload = json.loads(generated.stdout)
    assert payload["status"] == "ok", payload
    assert payload["error"] is None, payload
    assert (tmp_path / "skill_demo.nvim" / "nvim-pilot.toml").is_file()

    # Permission refusal: installing into a read-only directory fails and
    # changes nothing in the existing installation.
    readonly = tmp_path / "readonly-skills"
    readonly.mkdir()
    readonly.chmod(0o555)
    try:
        refused = _run_pilot(
            tool_paths,
            ["skills", "install", "--dir", str(readonly), "--force"],
            tmp_path,
            home,
        )
        assert refused.returncode != 0, refused.stdout + refused.stderr
        assert list(readonly.iterdir()) == []
    finally:
        readonly.chmod(stat.S_IRWXU)
