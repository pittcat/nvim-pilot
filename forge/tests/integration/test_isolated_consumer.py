"""Isolated consumer installation and stage-failure controls for acceptance runs."""

from __future__ import annotations

import contextlib
import json
import os
import shutil
import signal
import subprocess
import sys
import tarfile
import time
from pathlib import Path

import pytest

from nvim_forge.adapters import CommandRunner, LuxAdapter, minimal_env
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.errors import EXIT_ERROR
from nvim_forge.workflows.checks import run_docs
from nvim_forge.workflows.scaffold import run_new

pytestmark = pytest.mark.real_tools


def _require(name: str) -> str:
    found = shutil.which(name)
    if not found:
        pytest.skip(f"required real tool not available on PATH: {name}")
    return found


def _config(cwd: Path, tools: dict[str, str]) -> AppConfig:
    env = minimal_env(dict(os.environ))
    env["PATH"] = os.pathsep.join([str(Path(tools["lx"]).parent), env.get("PATH", "")])
    return AppConfig(
        cwd=cwd,
        env=env,
        tools=ToolPaths(
            nvim=tools["nvim"],
            lx=tools["lx"],
            git=tools["git"],
            nvim_pilot=tools.get("nvim_pilot"),
        ),
    )


def _sync(project: Path, tools: dict[str, str], sandbox: Path) -> None:
    sandbox.mkdir(parents=True, exist_ok=True)
    (sandbox / "home").mkdir(exist_ok=True)
    env = LuxAdapter.sandbox_env(sandbox, base=dict(os.environ), include_proxy=False)
    env["PATH"] = os.pathsep.join([str(Path(tools["lx"]).parent), env.get("PATH", "")])
    adapter = LuxAdapter(tools["lx"], env=env, timeout=180.0)
    result = adapter.sync(project)
    assert result.ok, result.summary()


def _git(project: Path, git: str, *args: str) -> str:
    result = CommandRunner().run(
        [git, *args],
        cwd=project,
        env=minimal_env(dict(os.environ)),
        timeout=60,
    )
    assert result.ok, result.stderr
    return result.stdout.strip()


def _init_commit_tag(project: Path, git: str, tag: str = "v0.1.0") -> None:
    _git(project, git, "init", "-q")
    _git(project, git, "add", "-A")
    _git(
        project,
        git,
        "-c",
        "user.name=Forge Test",
        "-c",
        "user.email=forge@example.invalid",
        "commit",
        "-qm",
        "consumer baseline",
    )
    _git(project, git, "tag", tag)


def _xdg_env(*, home: Path, path_value: str, extra: dict[str, str] | None = None):
    for sub in (".config", ".local/share", ".local/state", ".cache"):
        (home / sub).mkdir(parents=True, exist_ok=True)
    env = minimal_env(dict(os.environ))
    env.update(
        {
            "HOME": str(home),
            "XDG_CONFIG_HOME": str(home / ".config"),
            "XDG_DATA_HOME": str(home / ".local" / "share"),
            "XDG_STATE_HOME": str(home / ".local" / "state"),
            "XDG_CACHE_HOME": str(home / ".cache"),
            "PATH": path_value,
        }
    )
    env.pop("NVIM_APPNAME", None)
    if extra:
        env.update(extra)
    return env


def _consumer_bin_dir(tmp_path: Path, nvim: str) -> Path:
    """Build a PATH directory that exposes only nvim (no Forge, uv, lx)."""
    bin_dir = tmp_path / "consumer-bin"
    bin_dir.mkdir()
    name = Path(nvim).name
    target = bin_dir / name
    try:
        target.symlink_to(nvim)
    except OSError:  # pragma: no cover - Windows fallback
        shutil.copy2(nvim, target)
    return bin_dir


def _run_nvim(
    nvim: str,
    script: str,
    *,
    script_path: Path,
    cwd: Path,
    env: dict[str, str],
) -> subprocess.CompletedProcess[str]:
    script_path.write_text(script, encoding="utf-8")
    return subprocess.run(
        [nvim, "--headless", "-u", "NORC", "-i", "NONE", "-l", str(script_path)],
        cwd=cwd,
        env=env,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )


def _pid_alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def _wait_pid_gone(pid: int, timeout: float = 5.0) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if not _pid_alive(pid):
            return True
        time.sleep(0.05)
    return not _pid_alive(pid)


def test_isolated_tui_consumer_from_local_tag_help_actions_invalid_config_and_uninstall(
    tmp_path: Path,
) -> None:
    nvim = _require("nvim")
    lx = _require("lx")
    git = _require("git")
    tools = {"nvim": nvim, "lx": lx, "git": git}

    parent = tmp_path / "dev-projects"
    parent.mkdir()
    created = run_new(
        _config(tmp_path, tools),
        name="isolated.nvim",
        template="tui",
        path=parent,
        no_mcp=True,
    )
    assert created.ok, created.message
    project = parent / "isolated.nvim"
    _sync(project, tools, tmp_path / "lux-sandbox")
    morph_dirs = list((project / ".lux" / "5.1").glob("*-morph-nvim@v0.2.4-1"))
    assert morph_dirs and (morph_dirs[0] / "src" / "morph.lua").is_file()
    lock_data = json.loads((project / "lux.lock").read_text(encoding="utf-8"))
    runtime_rocks = list(lock_data.get("dependencies", {}).get("rocks", {}).values())
    assert any(
        rock["name"] == "morph-nvim" and rock["version"] == "v0.2.4-1" for rock in runtime_rocks
    )

    config = _config(project, tools)
    missing_tags = run_docs(config, check=True)
    assert missing_tags.exit_code == EXIT_ERROR
    assert any(d.code == "helptags_missing" for d in missing_tags.diagnostics)
    generated_tags = run_docs(config, check=False)
    assert generated_tags.ok, generated_tags.message
    assert (project / "doc" / "tags").is_file()
    assert run_docs(config, check=True).ok
    assert not (project / "isolated-0.1.0-1.rockspec").exists()

    _init_commit_tag(project, git, "v0.1.0")

    consumer_home = tmp_path / "consumer-home"
    bin_dir = _consumer_bin_dir(tmp_path, nvim)
    consumer_path = str(bin_dir)
    assert shutil.which("nvim-forge", path=consumer_path) is None
    assert shutil.which("uv", path=consumer_path) is None
    assert shutil.which("lx", path=consumer_path) is None
    assert shutil.which("stylua", path=consumer_path) is None
    assert shutil.which(Path(nvim).name, path=consumer_path) == str(bin_dir / Path(nvim).name)
    consumer_env = _xdg_env(
        home=consumer_home,
        path_value=consumer_path,
    )

    absent_script = tmp_path / "consumer_absent.lua"
    absent = _run_nvim(
        nvim,
        """
local ok, mod = pcall(require, "isolated")
assert(not ok, "module must not load before installation: " .. tostring(mod))
assert(vim.fn.exists(":IsolatedStatus") == 0, "command must not exist before installation")
assert(#vim.api.nvim_get_runtime_file("lua/isolated/init.lua", false) == 0)
assert(#vim.api.nvim_get_runtime_file("doc/isolated.txt", false) == 0)
io.stdout:write("CONSUMER_ABSENT_OK\\n")
""",
        script_path=absent_script,
        cwd=tmp_path,
        env=consumer_env,
    )
    assert absent.returncode == 0, absent.stdout + absent.stderr
    assert "CONSUMER_ABSENT_OK" in absent.stdout

    # Install from the local tag (runtime paths only) plus morph.nvim v0.2.4.
    pack_root = consumer_home / ".local" / "share" / "nvim" / "site" / "pack" / "vendor" / "start"
    target = pack_root / "isolated.nvim"
    target.mkdir(parents=True)
    archive = tmp_path / "isolated-v0.1.0.tar"
    _git_pack = CommandRunner().run(
        [
            git,
            "-C",
            str(project),
            "archive",
            "--format=tar",
            "--output",
            str(archive),
            "v0.1.0",
            "lua",
            "plugin",
            "doc",
            "README.md",
        ],
        env=minimal_env(dict(os.environ)),
        timeout=60,
    )
    assert _git_pack.ok, _git_pack.stderr
    with tarfile.open(archive) as handle:
        handle.extractall(target, filter="data")
    assert (target / "doc" / "tags").is_file()
    assert not (target / ".lux").exists()
    assert not (target / "tests").exists()
    assert not (target / "scripts").exists()
    morph_target = pack_root / "morph.nvim" / "lua"
    morph_target.mkdir(parents=True)
    shutil.copytree(morph_dirs[0] / "src", morph_target, dirs_exist_ok=True)

    installed_script = tmp_path / "consumer_installed.lua"
    installed = _run_nvim(
        nvim,
        """
local rtp = vim.opt.runtimepath:get()
local files = vim.api.nvim_get_runtime_file("lua/isolated/init.lua", false)
assert(#files == 1, vim.inspect(files))
assert(files[1]:find("pack/vendor/start/isolated.nvim", 1, true) ~= nil, files[1])
assert(#vim.api.nvim_get_runtime_file("doc/isolated.txt", false) == 1)
local ok, plugin = pcall(require, "isolated")
assert(ok, tostring(plugin))
assert(vim.fn.exists(":IsolatedStatus") == 2)

-- Help resolves from the installed pack and tagged doc/tags.
vim.cmd("help isolated.txt")
assert(vim.fn.expand("%:t") == "isolated.txt", "help file not opened")
assert(vim.fn.search("isolated-overview") > 0, "help content not found")
vim.cmd("help isolated-setup")
assert(vim.fn.expand("%:t") == "isolated.txt", "help tag did not resolve")

-- Invalid config must be rejected while preserving the previous valid settings.
plugin.setup({ initial_count = 4, width = 50, title = "Consumer Panel" })
local before = plugin.status()
assert(before.config.width == 50 and before.config.initial_count == 4)
local bad_ok = pcall(plugin.setup, { width = 10 })
assert(not bad_ok, "invalid width must fail")
local after = plugin.status()
assert(after.config.width == 50 and after.config.initial_count == 4)
assert(after.config.title == "Consumer Panel")

-- Real operation from the installed pack: open, count/parity, close, cleanup.
plugin.setup({ initial_count = 2, width = 56 })
local state = plugin.open()
assert(state.open == true and state.count == 2, vim.inspect(state))
vim.wait(1000, function()
  if not state.bufnr or not vim.api.nvim_buf_is_valid(state.bufnr) then return false end
  local lines = vim.api.nvim_buf_get_lines(state.bufnr, 0, -1, false)
  local text = table.concat(lines, "\\n")
  return text:find("Count: 2", 1, true) ~= nil and text:find("Parity: even", 1, true) ~= nil
end, 10)
local panel = require("isolated.panel")
local panel_state = panel.state()
assert(panel_state.open and panel_state.bufnr ~= nil)
local panel_buf = panel_state.bufnr
plugin.close()
assert(not vim.api.nvim_buf_is_valid(panel_buf), "panel buffer not cleaned up")
io.stdout:write("CONSUMER_INSTALL_OK\\n")
""",
        script_path=installed_script,
        cwd=tmp_path,
        env=consumer_env,
    )
    assert installed.returncode == 0, installed.stdout + installed.stderr
    assert "CONSUMER_INSTALL_OK" in installed.stdout

    # Remove only this pack installation; a fresh process has neither command nor module.
    shutil.rmtree(target)
    shutil.rmtree(pack_root / "morph.nvim")
    uninstalled_script = tmp_path / "consumer_uninstalled.lua"
    uninstalled = _run_nvim(
        nvim,
        """
local ok, mod = pcall(require, "isolated")
assert(not ok, "module still loads after uninstall: " .. tostring(mod))
assert(vim.fn.exists(":IsolatedStatus") == 0, "command still exists after uninstall")
assert(#vim.api.nvim_get_runtime_file("lua/isolated/init.lua", false) == 0)
assert(#vim.api.nvim_get_runtime_file("doc/isolated.txt", false) == 0)
io.stdout:write("CONSUMER_UNINSTALL_OK\\n")
""",
        script_path=uninstalled_script,
        cwd=tmp_path,
        env=consumer_env,
    )
    assert uninstalled.returncode == 0, uninstalled.stdout + uninstalled.stderr
    assert "CONSUMER_UNINSTALL_OK" in uninstalled.stdout


def test_consumer_stage_exception_and_timeout_preserve_dev_tools_and_cleanup(
    tmp_path: Path,
) -> None:
    lx = _require("lx")
    stylua = _require("stylua")
    _require("nvim")
    dev_env = minimal_env(dict(os.environ))
    dev_env["PATH"] = os.pathsep.join(
        [str(Path(lx).parent), str(Path(stylua).parent), dev_env.get("PATH", "")]
    )
    lx_path = shutil.which("lx", path=dev_env["PATH"])
    stylua_path = shutil.which("stylua", path=dev_env["PATH"])
    assert lx_path and Path(lx_path).is_file()
    assert stylua_path and Path(stylua_path).is_file()

    def assert_dev_tools_resolvable() -> None:
        assert shutil.which("lx", path=dev_env["PATH"]) == lx_path
        assert shutil.which("stylua", path=dev_env["PATH"]) == stylua_path
        lx_version = CommandRunner().run([lx_path, "--version"], env=dev_env, timeout=15)
        assert lx_version.ok, lx_version.summary()
        stylua_version = CommandRunner().run([stylua_path, "--version"], env=dev_env, timeout=15)
        assert stylua_version.ok, stylua_version.summary()

    assert_dev_tools_resolvable()

    # A consumer stage runs with isolated HOME/XDG and a PATH without lx/StyLua.
    consumer_bin = tmp_path / "consumer-bin"
    consumer_bin.mkdir()
    consumer_home = tmp_path / "consumer-home"
    stage_env = _xdg_env(
        home=consumer_home,
        path_value=str(consumer_bin),
    )
    failing_stage = subprocess.run(
        [sys.executable, "-c", "import sys; sys.exit(7)"],
        cwd=tmp_path,
        env=stage_env,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert failing_stage.returncode == 7
    assert shutil.which("lx", path=stage_env["PATH"]) is None
    assert shutil.which("stylua", path=stage_env["PATH"]) is None
    assert_dev_tools_resolvable()

    # Simulated timeout: wrapper spawns a child process; kill the group, reap, clean temp.
    stage_root = tmp_path / "timeout-stage"
    work_dir = stage_root / "work"
    work_dir.mkdir(parents=True)
    sentinel = tmp_path / "unrelated-sentinel"
    sentinel.mkdir()
    (sentinel / "keep.txt").write_text("keep\n", encoding="utf-8")
    child_pid_file = tmp_path / "stage-child.pid"
    wrapper = tmp_path / "stage-wrapper.py"
    wrapper.write_text(
        "import os, subprocess, sys, time\n"
        "from pathlib import Path\n"
        "if len(sys.argv) > 1:\n"
        "    Path(sys.argv[1]).mkdir(parents=True, exist_ok=True)\n"
        "    (Path(sys.argv[1]) / 'stage.tmp').write_text('temp', encoding='utf-8')\n"
        "child = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(30)'])\n"
        "Path(os.environ['STAGE_CHILD_PID']).write_text(str(child.pid), encoding='utf-8')\n"
        "time.sleep(30)\n",
        encoding="utf-8",
    )
    wrapper_env = {
        **stage_env,
        "STAGE_CHILD_PID": str(child_pid_file),
    }
    proc = subprocess.Popen(
        [sys.executable, str(wrapper), str(work_dir)],
        cwd=stage_root,
        env=wrapper_env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        text=True,
        start_new_session=True,
    )
    timed_out = False
    try:
        deadline = time.monotonic() + 3.0
        while not child_pid_file.is_file() and time.monotonic() < deadline:
            if proc.poll() is not None:
                break
            time.sleep(0.05)
        assert child_pid_file.is_file(), "stage child did not start"
        child_pid = int(child_pid_file.read_text(encoding="utf-8").strip())
        try:
            proc.wait(timeout=1.5)
        except subprocess.TimeoutExpired:
            timed_out = True
            with contextlib.suppress(ProcessLookupError):
                os.killpg(proc.pid, signal.SIGTERM)
            try:
                proc.wait(timeout=2.0)
            except subprocess.TimeoutExpired:
                with contextlib.suppress(ProcessLookupError):
                    os.killpg(proc.pid, signal.SIGKILL)
                proc.wait(timeout=5)
        assert timed_out is True
        assert _wait_pid_gone(child_pid), f"stage child {child_pid} survived timeout cleanup"
        assert not _pid_alive(proc.pid)
        # Only this stage's temp directory is cleaned; unrelated data stays intact.
        shutil.rmtree(work_dir, ignore_errors=True)
        assert not work_dir.exists()
        assert sentinel.is_dir() and (sentinel / "keep.txt").read_text(encoding="utf-8") == "keep\n"
        assert_dev_tools_resolvable()
    finally:
        if proc.poll() is None:
            with contextlib.suppress(ProcessLookupError):
                os.killpg(proc.pid, signal.SIGKILL)
            proc.wait(timeout=5)
        shutil.rmtree(work_dir, ignore_errors=True)
