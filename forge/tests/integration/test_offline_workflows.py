"""Phase 07 offline scenarios: pre-synced tree and local mirror fixture."""

from __future__ import annotations

import os
import shutil
from pathlib import Path
from typing import Any

import pytest

from nvim_forge.adapters import CommandRunner, LuxAdapter, minimal_env
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.workflows.build import run_build
from nvim_forge.workflows.checks import run_check
from nvim_forge.workflows.dev import run_dev
from nvim_forge.workflows.scaffold import run_new
from nvim_forge.workflows.test_runner import run_test

pytestmark = pytest.mark.real_tools

DEAD_PROXY = "http://127.0.0.1:9"


def _require(name: str) -> str:
    found = shutil.which(name)
    if not found:
        pytest.skip(f"required real tool not available on PATH: {name}")
    return found


@pytest.fixture()
def tool_paths() -> dict[str, str]:
    return {
        "nvim": _require("nvim"),
        "lx": _require("lx"),
        "git": _require("git"),
        "nvim_pilot": shutil.which("nvim-pilot") or "",
    }


def _config(project: Path, tools: dict[str, str], *, env: dict[str, str]) -> AppConfig:
    return AppConfig(
        cwd=project,
        env=env,
        tools=ToolPaths(
            nvim=tools["nvim"],
            lx=tools["lx"],
            git=tools["git"],
            nvim_pilot=tools["nvim_pilot"],
        ),
    )


def _dead_proxy_env(base: dict[str, str]) -> dict[str, str]:
    env = dict(base)
    for key in ("HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"):
        env[key] = DEAD_PROXY
    env["NO_PROXY"] = ""
    env["no_proxy"] = ""
    return env


def _sync_via_mirror(project: Path, tools: dict[str, str], sandbox: Path) -> None:
    sandbox.mkdir(parents=True, exist_ok=True)
    (sandbox / "home").mkdir(exist_ok=True)
    env = LuxAdapter.sandbox_env(sandbox, base=dict(os.environ), include_proxy=False)
    env["PATH"] = os.pathsep.join([str(Path(tools["lx"]).parent), env.get("PATH", "")])
    result = LuxAdapter(tools["lx"], env=env, timeout=180.0).sync(project)
    assert result.ok, result.summary()


def _init_git_tag(project: Path, git: str) -> None:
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
            "offline snapshot",
        ],
        ["tag", "v0.1.0"],
    ):
        result = CommandRunner().run(
            [git, *args],
            cwd=project,
            env=minimal_env(dict(os.environ)),
            timeout=30,
        )
        assert result.ok, result.stderr


def test_precached_project_workflows_run_without_network(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    tools = tool_paths
    config = _config(tmp_path, tools, env=minimal_env(dict(os.environ)))
    created = run_new(config, name="offline.nvim", template="basic", path=tmp_path, no_mcp=True)
    assert created.ok, created.message
    project = tmp_path / "offline.nvim"
    _sync_via_mirror(project, tools, tmp_path / "lux-sandbox")
    assert (project / ".lux" / "5.1").is_dir()
    _init_git_tag(project, tools["git"])

    offline_env = _dead_proxy_env(minimal_env(dict(os.environ)))
    offline_config = _config(project, tools, env=offline_env)

    tested = run_test(offline_config, suite="all")
    assert tested.ok, tested.message
    assert tested.data is not None
    assert tested.data["state"] == "passed"
    assert tested.data["counts"] == {"passed": 11, "failed": 0, "skipped": 0, "total": 11}

    dev = run_dev(offline_config, headless=True)
    assert dev.ok, dev.message
    assert "dev: ready" in (dev.message or "")

    check = run_check(offline_config)
    assert check.exit_code == 0, check.message

    build = run_build(
        offline_config,
        run_tests=True,
        run_check=True,
        verify_install=True,
    )
    assert build.ok, build.message
    assert build.data is not None
    stages = {item["name"]: item for item in build.data["stages"]}
    assert stages["tests"]["status"] == "passed"
    assert stages["check"]["status"] == "passed"
    assert stages["verify_install"]["status"] == "passed"
    assert (project / "dist" / "manifest.json").is_file()


def test_local_fixture_mirror_sync_and_unresolvable_offline_limitation(
    tmp_path: Path, tool_paths: dict[str, str], lux_git_mirrors: Any
) -> None:
    tools = tool_paths
    assert lux_git_mirrors is not None
    mirror = lux_git_mirrors
    base = minimal_env(dict(os.environ))
    base["PATH"] = os.pathsep.join([str(Path(tools["lx"]).parent), base.get("PATH", "")])

    created = run_new(
        _config(tmp_path, tools, env=base),
        name="fixture.nvim",
        template="basic",
        path=tmp_path,
        no_mcp=True,
    )
    assert created.ok, created.message
    project = tmp_path / "fixture.nvim"

    home = tmp_path / "fixture-home"
    for sub in (".config", ".local/share", ".cache"):
        (home / sub).mkdir(parents=True, exist_ok=True)
    mirror.write_gitconfig(home)
    fixture_env = _dead_proxy_env(base)
    fixture_env.update(
        {
            "HOME": str(home),
            "XDG_CONFIG_HOME": str(home / ".config"),
            "XDG_DATA_HOME": str(home / ".local" / "share"),
            "XDG_CACHE_HOME": str(home / ".cache"),
            "NO_PROXY": "127.0.0.1,localhost",
            "no_proxy": "127.0.0.1,localhost",
        }
    )
    synced = CommandRunner().run(
        [tools["lx"], "sync", "--lua-version", "5.1", "--no-progress"],
        cwd=project,
        env=fixture_env,
        timeout=120,
    )
    assert synced.ok, synced.stdout + synced.stderr
    assert (project / "lux.lock").is_file()
    assert list((project / ".lux" / "5.1").glob("test_dependencies"))

    # Limitation: without the local mirror or pre-existing tree, Lux cannot resolve offline.
    other = tmp_path / "blocked.nvim"
    created_other = run_new(
        _config(tmp_path, tools, env=base),
        name="blocked.nvim",
        template="basic",
        path=tmp_path,
        no_mcp=True,
    )
    assert created_other.ok, created_other.message
    blocked_home = tmp_path / "blocked-home"
    for sub in (".config", ".local/share", ".cache"):
        (blocked_home / sub).mkdir(parents=True, exist_ok=True)
    # Point the pinned upstream at an unreachable local endpoint to prove no
    # offline cache fallback exists when the remote source is unavailable.
    (blocked_home / ".gitconfig").write_text(
        '[url "http://127.0.0.1:9/unreachable"]\n'
        "    insteadOf = https://github.com/echasnovski/mini.nvim.git\n",
        encoding="utf-8",
    )
    blocked_env = _dead_proxy_env(base)
    blocked_env.update(
        {
            "HOME": str(blocked_home),
            "XDG_CONFIG_HOME": str(blocked_home / ".config"),
            "XDG_DATA_HOME": str(blocked_home / ".local" / "share"),
            "XDG_CACHE_HOME": str(blocked_home / ".cache"),
        }
    )
    blocked = CommandRunner().run(
        [tools["lx"], "sync", "--lua-version", "5.1", "--no-progress"],
        cwd=other,
        env=blocked_env,
        timeout=60,
    )
    assert not blocked.ok
    installed = [path for path in other.rglob("*") if path.is_dir() and "mini-nvim" in path.name]
    assert not installed, "no dependency tree should be installed from an unreachable remote"
