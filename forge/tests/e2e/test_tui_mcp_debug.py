"""End-to-end real nvim-pilot sandbox debugging scenario on a re-checked-out tui project."""

from __future__ import annotations

import contextlib
import json
import os
import shutil
import subprocess
import time
from pathlib import Path

import pytest

from nvim_forge.adapters import CommandRunner, LuxAdapter, minimal_env
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.scaffolding.naming import normalize_names
from nvim_forge.workflows.scaffold import run_new
from tests.support.mcp_stdio import McpStdioClient, ToolResult

pytestmark = [pytest.mark.real_tools, pytest.mark.network]


def _require(name: str) -> str:
    found = shutil.which(name)
    if not found:
        pytest.skip(f"required real tool not available on PATH: {name}")
    return found


def _clean_env() -> dict[str, str]:
    env = minimal_env(dict(os.environ))
    for key in (
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
        "no_proxy",
    ):
        env.pop(key, None)
    return env


def _config(cwd: Path, tools: dict[str, str]) -> AppConfig:
    env = _clean_env()
    lx = tools["lx"]
    env["PATH"] = os.pathsep.join([str(Path(lx).parent), env.get("PATH", "")])
    return AppConfig(
        cwd=cwd,
        env=env,
        tools=ToolPaths(
            nvim=tools["nvim"],
            lx=lx,
            git=tools["git"],
            nvim_pilot=tools["nvim_pilot"],
        ),
    )


def _git(args: list[str], *, cwd: Path, tools: dict[str, str], timeout: float = 60) -> None:
    result = CommandRunner().run(
        [tools["git"], *args],
        cwd=cwd,
        env=_clean_env(),
        timeout=timeout,
    )
    assert result.ok, f"git {args} failed: {result.stderr}"


def _sync(project: Path, tools: dict[str, str], sandbox: Path) -> None:
    sandbox.mkdir(parents=True, exist_ok=True)
    (sandbox / "home").mkdir(exist_ok=True)
    env = LuxAdapter.sandbox_env(sandbox, base=dict(os.environ), include_proxy=False)
    env["PATH"] = os.pathsep.join([str(Path(tools["lx"]).parent), env.get("PATH", "")])
    adapter = LuxAdapter(tools["lx"], env=env, timeout=35)
    last = None
    for _attempt in range(6):
        last = adapter.sync(project)
        if last.ok:
            return
    assert last is not None
    raise AssertionError(f"lx sync failed after retries: {last.summary()}")


def _prepare_mini_locked(checkout: Path, tmp_path: Path) -> Path:
    mini_dirs = list(
        (checkout / ".lux" / "5.1" / "test_dependencies" / "5.1").glob("*-mini-nvim@v0.18.0*/src")
    )
    assert mini_dirs, "mini-nvim v0.18.0 must be present in the checkout .lux tree"
    source = mini_dirs[0]
    assert (source / "mini" / "test.lua").is_file()
    plugin = tmp_path / "sandbox-deps" / "mini-locked"
    target = plugin / "lua"
    target.mkdir(parents=True)
    shutil.copytree(source, target, dirs_exist_ok=True)
    return plugin


def _prepare_morph_dependency(checkout: Path, tmp_path: Path) -> Path:
    morph_dirs = list((checkout / ".lux" / "5.1").glob("*-morph-nvim@*"))
    assert morph_dirs, "morph-nvim must be present in the checkout .lux tree"
    source = morph_dirs[0] / "src"
    assert (source / "morph.lua").is_file()
    plugin = tmp_path / "sandbox-deps" / "morph.nvim"
    shutil.copytree(source, plugin / "lua")
    return plugin


def _working_env(home: Path) -> dict[str, str]:
    for sub in (".config", ".local/share", ".local/state", ".cache"):
        (home / sub).mkdir(parents=True, exist_ok=True)
    env = _clean_env()
    env.update(
        {
            "HOME": str(home),
            "XDG_CONFIG_HOME": str(home / ".config"),
            "XDG_DATA_HOME": str(home / ".local" / "share"),
            "XDG_STATE_HOME": str(home / ".local" / "state"),
            "XDG_CACHE_HOME": str(home / ".cache"),
        }
    )
    return env


def _remote_expr(nvim: str, socket: str, expression: str, env: dict[str, str]) -> str:
    result = subprocess.run(
        [nvim, "--headless", "--server", socket, "--remote-expr", expression],
        env=env,
        capture_output=True,
        text=True,
        timeout=15,
        check=False,
    )
    if result.returncode != 0:
        raise AssertionError(f"remote-expr failed: {result.stderr}")
    return result.stdout.strip()


def _start_working_instance(
    nvim: str, checkout: Path, ns: str, command: str, tmp_path: Path
) -> tuple[subprocess.Popen[str], str, dict[str, str]]:
    home = tmp_path / "working-home"
    env = _working_env(home)
    socket = str(tmp_path / "working-nvim.sock")
    minimal_init = checkout / "tests" / "minimal_init.lua"
    lua_setup = (
        "lua vim.g.working_marker='before'; vim.cmd('enew'); "
        "vim.api.nvim_buf_set_lines(0, 0, -1, false, {'working-line-1', 'working-line-2'}); "
        "vim.bo.modified = false"
    )
    proc = subprocess.Popen(
        [
            nvim,
            "--headless",
            "-u",
            str(minimal_init),
            "-i",
            "NONE",
            "--listen",
            socket,
            "-c",
            lua_setup,
        ],
        cwd=checkout,
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        text=True,
    )
    deadline = time.monotonic() + 10
    last_error: Exception | None = None
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            raise AssertionError(f"working Neovim exited early with {proc.returncode}")
        if Path(socket).exists():
            try:
                marker = _remote_expr(nvim, socket, "luaeval('vim.g.working_marker')", env)
                if marker == "before":
                    break
            except Exception as exc:
                last_error = exc
        time.sleep(0.1)
    else:
        proc.kill()
        raise AssertionError(f"working Neovim did not become ready: {last_error}")
    return proc, socket, env


def _panel_text_condition(ns: str, needle: str) -> str:
    return (
        "(function() "
        f"local p = require('{ns}.panel').state(); "
        "if not p.bufnr or not vim.api.nvim_buf_is_valid(p.bufnr) then return false end; "
        "local t = table.concat(vim.api.nvim_buf_get_lines(p.bufnr, 0, -1, false), '\\n'); "
        f"return t:find('{needle}', 1, true) ~= nil "
        "end)()"
    )


def _open_panel_lua(ns: str) -> str:
    return (
        "_G.__before = { wins = #vim.api.nvim_list_wins(), "
        "bufs = #vim.api.nvim_list_bufs(), "
        "maps = #vim.api.nvim_get_keymap('n') }; "
        f"require('{ns}').setup({{ initial_count = 0 }}); "
        f"local s = require('{ns}').open(); "
        "vim.wait(1000, function() "
        "if not s.bufnr or not vim.api.nvim_buf_is_valid(s.bufnr) then return false end; "
        "local t = table.concat(vim.api.nvim_buf_get_lines(s.bufnr, 0, -1, false), '\\n'); "
        "return t:find('Count: 0', 1, true) ~= nil end, 10); "
        f"return require('{ns}').status().count"
    )


def _assert_tool_error(response: dict, expected_type: str) -> dict:
    assert "error" in response, f"expected error, got {json.dumps(response)[:500]}"
    error = response["error"]
    data = error.get("data") or {}
    assert data.get("error_type") == expected_type, json.dumps(error)[:800]
    return error


def test_tui_mcp_sandbox_reproduce_fix_and_cleanup(tmp_path: Path) -> None:
    nvim = _require("nvim")
    lx = _require("lx")
    git = _require("git")
    nvim_pilot = _require("nvim-pilot")
    tools = {"nvim": nvim, "lx": lx, "git": git, "nvim_pilot": nvim_pilot}

    # 1. Generate a tui project, sync, commit, and re-checkout it (no global Forge skill).
    config = _config(tmp_path, tools)
    created = run_new(config, name="tuipanel.nvim", template="tui", path=tmp_path)
    assert created.ok, created.message
    source_project = tmp_path / "tuipanel.nvim"
    assert not list(source_project.rglob("nvim-forge/SKILL.md"))
    _sync(source_project, tools, tmp_path / "sync-sandbox-source")
    _git(
        ["-c", "user.name=Forge Test", "-c", "user.email=forge@example.invalid", "add", "-A"],
        cwd=source_project,
        tools=tools,
    )
    _git(
        [
            "-c",
            "user.name=Forge Test",
            "-c",
            "user.email=forge@example.invalid",
            "commit",
            "-qm",
            "tui scenario baseline",
        ],
        cwd=source_project,
        tools=tools,
    )
    checkout = tmp_path / "recheckout" / "tuipanel.nvim"
    checkout.parent.mkdir()
    _git(["clone", "-q", str(source_project), str(checkout)], cwd=tmp_path, tools=tools)
    _sync(checkout, tools, tmp_path / "sync-sandbox-checkout")
    assert (checkout / ".mcp.json").is_file()
    assert (checkout / ".codex" / "config.toml").is_file()
    assert not list(checkout.rglob("nvim-forge/SKILL.md"))

    names = normalize_names("tuipanel.nvim")
    ns = names.namespace
    command = names.command_name
    morph_plugin = _prepare_morph_dependency(checkout, tmp_path)
    mini_plugin = _prepare_mini_locked(checkout, tmp_path)
    plugin_dirs = [str(checkout), str(morph_plugin), str(mini_plugin)]

    # 2. Start a separate working Neovim instance and snapshot its observable state.
    working_proc, working_socket, working_env = _start_working_instance(
        nvim, checkout, ns, command, tmp_path
    )
    working_before = {
        "pid": _remote_expr(nvim, working_socket, "luaeval('vim.fn.getpid()')", working_env),
        "marker": _remote_expr(
            nvim, working_socket, "luaeval('vim.g.working_marker')", working_env
        ),
        "line1": _remote_expr(nvim, working_socket, "luaeval('vim.fn.getline(1)')", working_env),
        "line2": _remote_expr(nvim, working_socket, "luaeval('vim.fn.getline(2)')", working_env),
        "command": _remote_expr(
            nvim, working_socket, f"luaeval(\"vim.fn.exists(':{command}')\")", working_env
        ),
    }
    assert working_before["marker"] == "before"
    assert working_before["line1"] == "working-line-1"
    assert working_before["line2"] == "working-line-2"
    assert working_before["command"] == "2"
    assert int(working_before["pid"]) == working_proc.pid

    # 3. Inject a key regression: '-' increments instead of decrementing.
    panel_path = checkout / "lua" / ns / "panel.lua"
    panel_original = panel_path.read_bytes()
    panel_text = panel_original.decode("utf-8")
    assert "set_count(count - 1)" in panel_text
    panel_path.write_text(
        panel_text.replace("set_count(count - 1)", "set_count(count + 1)", 1),
        encoding="utf-8",
    )

    mcp_home = tmp_path / "mcp-home"
    mcp_home.mkdir()
    mcp_env = _clean_env()
    mcp_env.update(
        {
            "HOME": str(mcp_home),
            "XDG_CONFIG_HOME": str(mcp_home / ".config"),
            "XDG_DATA_HOME": str(mcp_home / ".local" / "share"),
            "XDG_STATE_HOME": str(mcp_home / ".local" / "state"),
            "XDG_CACHE_HOME": str(mcp_home / ".cache"),
            "PATH": os.pathsep.join([str(Path(nvim_pilot).parent), mcp_env.get("PATH", "")]),
        }
    )
    mcp_env.pop("NVIM", None)
    mcp_config = json.loads((checkout / ".mcp.json").read_text(encoding="utf-8"))
    server = mcp_config["mcpServers"]["nvim"]
    argv = [server["command"], *server.get("args", [])]
    client = McpStdioClient(argv, cwd=checkout, env=mcp_env)
    experiments: list[str] = []
    try:
        tools_list = {tool["name"] for tool in client.tools_list()}
        assert {"debug_sandbox", "debug_run_tests"} <= tools_list

        def plan_and_create(dirs: list[str]) -> dict:
            plan_args = {
                "action": "plan",
                "mode": "custom",
                "plugin_dirs": dirs,
                "plugin_source": "copy",
                "allow_network": False,
            }
            plan_result = client.call_tool("debug_sandbox", plan_args, timeout=60)
            assert isinstance(plan_result, ToolResult)
            plan = plan_result.data["plan"]
            assert plan["requires_confirmation"] is True
            assert plan["trust_digest"]
            assert plan["plugin_source"] == "copy"
            assert plan["isolation_not_guaranteed"] is False
            assert plan["network_allowed"] is False
            assert plan["risks"]
            assert plan["plugins"]["detected"] == len(dirs)

            # Missing authorization must require confirmation and not create an experiment.
            missing = client.call_tool(
                "debug_sandbox",
                {
                    "action": "create",
                    "mode": "custom",
                    "plugin_dirs": dirs,
                    "plugin_source": "copy",
                    "allow_network": False,
                },
                timeout=60,
                raise_on_error=False,
            )
            _assert_tool_error(missing, "confirmation_required")
            wrong = client.call_tool(
                "debug_sandbox",
                {
                    "action": "create",
                    "mode": "custom",
                    "plugin_dirs": dirs,
                    "plugin_source": "copy",
                    "allow_network": False,
                    "confirm_trusted": True,
                    "trust_digest": "0" * 64,
                },
                timeout=60,
                raise_on_error=False,
            )
            _assert_tool_error(wrong, "confirmation_required")

            create_result = client.call_tool(
                "debug_sandbox",
                {
                    "action": "create",
                    "mode": "custom",
                    "plugin_dirs": dirs,
                    "plugin_source": "copy",
                    "allow_network": False,
                    "confirm_trusted": True,
                    "trust_digest": plan["trust_digest"],
                },
                timeout=120,
            )
            created_data = create_result.data
            assert created_data["status"] == "ready"
            assert created_data["network_allowed"] is False
            assert created_data["isolation_not_guaranteed"] is False
            experiments.append(created_data["experiment_id"])
            return created_data

        # 4. Broken copy: baseline mini.test suite fails, and a real key replay reproduces it.
        broken_experiment = plan_and_create(plugin_dirs)
        broken_tests = client.call_tool(
            "debug_run_tests",
            {
                "experiment_id": broken_experiment["experiment_id"],
                "runner": "mini",
                "scope": "suite",
                "project_dir": str(checkout),
                "timeout_ms": 120000,
            },
            timeout=150,
        )
        broken_data = broken_tests.data
        assert broken_data["complete"] is True
        assert broken_data["status"] == "failed"
        assert broken_data["runner"] == "mini"
        assert broken_data["counts"]["fail"] >= 1
        assert broken_data["counts"]["total"] == 14
        assert broken_data["failure_names"]
        assert broken_data["exit_code"] != 0
        assert broken_data["timed_out"] is False

        broken_steps = [
            {"type": "lua", "code": _open_panel_lua(ns)},
            {"type": "keys", "keys": "+", "mode": "input"},
            {
                "type": "assert",
                "lua": f"require('{ns}').status().count",
                "op": "eq",
                "value": 1,
                "message": "+ should increment",
            },
            {
                "type": "wait",
                "condition": _panel_text_condition(ns, "Count: 1"),
                "timeout_ms": 1000,
            },
            {"type": "keys", "keys": "-", "mode": "input"},
            {
                "type": "assert",
                "lua": f"require('{ns}').status().count",
                "op": "eq",
                "value": 0,
                "message": "- should decrement",
            },
        ]
        broken_run = client.call_tool(
            "debug_sandbox",
            {
                "action": "run",
                "experiment_id": broken_experiment["experiment_id"],
                "steps": broken_steps,
                "timeout_ms": 10000,
            },
            timeout=60,
        )
        broken_run_data = broken_run.data
        assert broken_run_data["verdict"] != "pass"
        assert broken_run_data["run"]["completed"] is False
        assert broken_run_data["run"]["failed_index"] == 5
        failed_step = broken_run_data["run"]["steps"][5]
        assert failed_step["status"] != "ok"
        assert failed_step["result"]["actual"] == 2
        assert failed_step["result"]["expected"] == 0

        # Timeout branch: a bounded wait step that times out is not a pass.
        timeout_run = client.call_tool(
            "debug_sandbox",
            {
                "action": "run",
                "experiment_id": broken_experiment["experiment_id"],
                "steps": [{"type": "wait", "condition": "false", "timeout_ms": 150}],
                "timeout_ms": 500,
            },
            timeout=30,
        )
        timeout_data = timeout_run.data
        assert timeout_data["verdict"] != "pass"
        assert timeout_data["run"]["completed"] is False
        assert timeout_data["run"]["steps"][0]["status"] == "timeout"

        destroy_broken = client.call_tool(
            "debug_sandbox",
            {"action": "destroy", "experiment_id": broken_experiment["experiment_id"]},
            timeout=30,
        )
        cleanup = destroy_broken.data["cleanup"]
        assert cleanup["process_reaped"] is True
        assert cleanup["directory_removed"] is True
        experiments.remove(broken_experiment["experiment_id"])

        # 5. Runner-missing branch: no mini.test plugin dir on the sandbox runtimepath.
        no_runner_experiment = plan_and_create([str(checkout), str(morph_plugin)])
        missing_runner = client.call_tool(
            "debug_run_tests",
            {
                "experiment_id": no_runner_experiment["experiment_id"],
                "runner": "mini",
                "scope": "suite",
                "project_dir": str(checkout),
                "timeout_ms": 30000,
            },
            timeout=60,
            raise_on_error=False,
        )
        error = _assert_tool_error(missing_runner, "runner_missing")
        assert (
            "mini" in str(error.get("message", "")).lower()
            or "runner" in str(error.get("message", "")).lower()
        )
        destroy_missing = client.call_tool(
            "debug_sandbox",
            {"action": "destroy", "experiment_id": no_runner_experiment["experiment_id"]},
            timeout=30,
        )
        assert destroy_missing.data["cleanup"]["process_reaped"] is True
        assert destroy_missing.data["cleanup"]["directory_removed"] is True
        experiments.remove(no_runner_experiment["experiment_id"])

        # 6. Fix the source; create a fresh experiment copy (old copy is stale).
        panel_path.write_bytes(panel_original)
        fixed_experiment = plan_and_create(plugin_dirs)
        fixed_tests = client.call_tool(
            "debug_run_tests",
            {
                "experiment_id": fixed_experiment["experiment_id"],
                "runner": "mini",
                "scope": "suite",
                "project_dir": str(checkout),
                "timeout_ms": 120000,
            },
            timeout=150,
        )
        fixed_data = fixed_tests.data
        assert fixed_data["status"] == "passed"
        assert fixed_data["complete"] is True
        assert fixed_data["counts"]["pass"] == 14
        assert fixed_data["counts"]["fail"] == 0
        assert fixed_data["failures"] == []
        assert fixed_data["exit_code"] == 0
        assert fixed_data["timed_out"] is False
        assert fixed_data["parsed"] is True

        fixed_steps = [
            {"type": "lua", "code": _open_panel_lua(ns)},
            {"type": "keys", "keys": "+", "mode": "input"},
            {
                "type": "assert",
                "lua": f"require('{ns}').status().count",
                "op": "eq",
                "value": 1,
                "message": "+ should increment",
            },
            {
                "type": "wait",
                "condition": _panel_text_condition(ns, "Count: 1"),
                "timeout_ms": 1000,
            },
            {"type": "keys", "keys": "-", "mode": "input"},
            {
                "type": "assert",
                "lua": f"require('{ns}').status().count",
                "op": "eq",
                "value": 0,
                "message": "- should decrement",
            },
            {
                "type": "wait",
                "condition": _panel_text_condition(ns, "Count: 0"),
                "timeout_ms": 1000,
            },
            {"type": "keys", "keys": "q", "mode": "input"},
            {
                "type": "wait",
                "condition": (
                    "(function() "
                    f"if require('{ns}').is_open() ~= false then return false end; "
                    "if #vim.api.nvim_list_wins() ~= _G.__before.wins then return false end; "
                    "if #vim.api.nvim_get_keymap('n') ~= _G.__before.maps then return false end; "
                    f"if require('{ns}.panel').state().bufnr ~= nil then return false end; "
                    "for _, b in ipairs(vim.api.nvim_list_bufs()) do "
                    "if vim.api.nvim_buf_is_valid(b) and "
                    "vim.api.nvim_get_option_value('filetype', "
                    f"{{ buf = b }}) == '{ns}_panel' then "
                    "return false end end; return true "
                    "end)()"
                ),
                "timeout_ms": 2000,
            },
            {
                "type": "assert",
                "lua": (
                    f"require('{ns}').is_open() == false "
                    "and #vim.api.nvim_list_wins() == _G.__before.wins "
                    "and #vim.api.nvim_get_keymap('n') == _G.__before.maps "
                    f"and require('{ns}.panel').state().bufnr == nil"
                ),
                "op": "eq",
                "value": True,
                "message": "closing panel releases window, panel buffer, extmarks/keymaps",
            },
        ]
        fixed_run = client.call_tool(
            "debug_sandbox",
            {
                "action": "run",
                "experiment_id": fixed_experiment["experiment_id"],
                "steps": fixed_steps,
                "timeout_ms": 10000,
            },
            timeout=60,
        )
        fixed_run_data = fixed_run.data
        assert fixed_run_data["verdict"] == "pass", json.dumps(fixed_run_data)[:2500]
        assert fixed_run_data["run"]["completed"] is True
        assert fixed_run_data["run"]["failed_index"] is None
        assert all(step["status"] == "ok" for step in fixed_run_data["run"]["steps"])
        step_result = fixed_run_data["run"]["steps"][5]["result"]
        assert step_result["actual"] == 0 and step_result["expected"] == 0

        destroy_fixed = client.call_tool(
            "debug_sandbox",
            {"action": "destroy", "experiment_id": fixed_experiment["experiment_id"]},
            timeout=30,
        )
        assert destroy_fixed.data["cleanup"]["process_reaped"] is True
        assert destroy_fixed.data["cleanup"]["directory_removed"] is True
        experiments.remove(fixed_experiment["experiment_id"])
        listed = client.call_tool("debug_sandbox", {"action": "list"}, timeout=30)
        assert isinstance(listed, ToolResult)
        assert listed.data["experiments"] == []

        # 7. Working instance unchanged throughout; no global Forge skill was installed.
        assert working_proc.poll() is None
        assert working_before["pid"] == _remote_expr(
            nvim, working_socket, "luaeval('vim.fn.getpid()')", working_env
        )
        assert working_before["marker"] == _remote_expr(
            nvim, working_socket, "luaeval('vim.g.working_marker')", working_env
        )
        assert working_before["line1"] == _remote_expr(
            nvim, working_socket, "luaeval('vim.fn.getline(1)')", working_env
        )
        assert working_before["line2"] == _remote_expr(
            nvim, working_socket, "luaeval('vim.fn.getline(2)')", working_env
        )
        assert working_before["command"] == _remote_expr(
            nvim, working_socket, f"luaeval(\"vim.fn.exists(':{command}')\")", working_env
        )
        assert not (mcp_home / ".claude" / "skills" / "nvim-forge").exists()
        assert not (mcp_home / ".agents" / "skills" / "nvim-forge").exists()
        assert not list(checkout.rglob("nvim-forge/SKILL.md"))
    finally:
        for experiment_id in list(experiments):
            with contextlib.suppress(Exception):
                client.call_tool(
                    "debug_sandbox",
                    {"action": "destroy", "experiment_id": experiment_id},
                    timeout=30,
                    raise_on_error=False,
                )
        client.close()
        # Restore panel file if the test failed before fixing it.
        panel_path.write_bytes(panel_original)
        working_proc.terminate()
        try:
            working_proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            working_proc.kill()
            working_proc.wait(timeout=5)
