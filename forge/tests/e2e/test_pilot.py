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


def test_basic_managed_project_full_chain(tmp_path: Path, tool_paths: dict[str, str]) -> None:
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
    assert "mock_agent_cli" in (agent / "tests" / "integration" / "test_stream_ui.lua").read_text(
        encoding="utf-8"
    )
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
    rpc_test = (rpc / "tests" / "integration" / "test_stdio_server.lua").read_text(encoding="utf-8")
    rpc_client = (rpc / "lua" / "local_rpc" / "client.lua").read_text(encoding="utf-8")
    assert "cancel" in rpc_test.lower() and "cancel" in rpc_client.lower()

    cli = generate("local_cli.nvim", "cli")
    assert (cli / "scripts" / "mock_cli.lua").is_file()
    assert (cli / "lua" / "local_cli" / "runner.lua").is_file()
    cli_runner = (cli / "lua" / "local_cli" / "runner.lua").read_text(encoding="utf-8")
    assert "vim.system" in cli_runner and "teardown" in cli_runner
    cli_test = (cli / "tests" / "integration" / "test_cli.lua").read_text(encoding="utf-8")
    assert "cancel" in cli_test and "mock:" in cli_test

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


def test_cli_template_pilot_routes_and_mcp_diagnostics(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    import time

    from tests.support.mcp_stdio import McpStdioClient
    from tests.support.verify_assets import ensure_verify_assets

    pilot = tool_paths["nvim_pilot"]
    nvim = tool_paths["nvim"]
    parent = tmp_path / "pilot cli 目录"
    parent.mkdir()
    home = tmp_path / "pilot-home"
    home.mkdir()

    created = _run_pilot(
        tool_paths,
        [
            "new",
            "finder-e2e.nvim",
            "--template",
            "cli",
            "--no-mcp",
            "--path",
            str(parent),
            "--json",
        ],
        parent,
        home,
    )
    assert created.returncode == 0, created.stdout + created.stderr
    created_payload = json.loads(created.stdout)
    assert created_payload["status"] == "ok"
    assert created_payload["data"]["template"] == "cli"
    project = parent / "finder-e2e.nvim"
    assert (project / "scripts" / "mock_cli.lua").is_file()
    assert (project / "tests" / "unit" / "test_runner.lua").is_file()
    assert (project / "tests" / "integration" / "test_cli.lua").is_file()
    assert (project / "doc" / "finder_e2e.txt").is_file()
    assert (project / "scripts" / "verify.lua").is_file()

    smoke = _run_pilot(
        tool_paths,
        ["test", "--suite", "smoke", "--json"],
        project,
        home,
    )
    assert smoke.returncode == 0, smoke.stdout + smoke.stderr
    smoke_payload = json.loads(smoke.stdout)
    assert smoke_payload["status"] == "ok"

    _sync(project, tool_paths, tmp_path / "lux-sandbox-pilot-cli")
    full = _run_pilot(
        tool_paths,
        ["test", "--suite", "all", "--json"],
        project,
        home,
    )
    assert full.returncode == 0, full.stdout + full.stderr
    full_payload = json.loads(full.stdout)
    assert full_payload["status"] == "ok"
    assert full_payload["data"]["counts"]["failed"] == 0

    assets = ensure_verify_assets()
    verify = _run_pilot(
        tool_paths,
        [
            "verify",
            "--manager",
            "all",
            "--source",
            "local",
            "--lazy-path",
            str(assets["lazy_path"]),
            "--plug-path",
            str(assets["plug_path"]),
            "--json",
        ],
        project,
        home,
        timeout=240.0,
    )
    assert verify.returncode == 0, verify.stdout + verify.stderr
    verify_payload = json.loads(verify.stdout)
    assert verify_payload["status"] == "ok"
    assert verify_payload["data"]["status"] == "passed"
    assert verify_payload["data"]["template"] == "cli"
    assert verify_payload["data"]["cleanup"]["status"] == "passed"

    # Isolated Neovim instance reached through authorized MCP exec_lua.
    import tempfile

    sock_dir = Path(tempfile.mkdtemp(prefix="np-s-", dir="/tmp"))
    sock = sock_dir / "t.sock"
    nvim_env = minimal_env(dict(os.environ))
    for key in ("NVIM", "NVIM_LISTEN_ADDRESS"):
        nvim_env.pop(key, None)
    nvim_env["HOME"] = str(home)
    target_proc = subprocess.Popen(
        [
            nvim,
            "--headless",
            "--clean",
            "-u",
            "NONE",
            "-i",
            "NONE",
            "--listen",
            str(sock),
        ],
        cwd=tmp_path,
        env=nvim_env,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
        text=True,
    )
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline and not sock.exists():
        time.sleep(0.05)
    assert sock.exists(), "isolated Neovim socket did not appear"

    mcp_env = dict(nvim_env)
    mcp_env["XDG_CONFIG_HOME"] = str(home / ".config")
    mcp_env["XDG_DATA_HOME"] = str(home / ".local" / "share")
    mcp_env["XDG_STATE_HOME"] = str(home / ".local" / "state")
    mcp_env["XDG_CACHE_HOME"] = str(home / ".cache")
    mcp_env["NVIM_PILOT_FORGE_DIR"] = str(REPO_ROOT / "forge")
    client = McpStdioClient([pilot, "--connect", "manual"], cwd=tmp_path, env=mcp_env)
    cid = None
    try:
        conn = client.call_tool("connect", {"target": str(sock.resolve())}, timeout=30)
        cid = conn.data.get("connection_id") or conn.structured.get("connection_id")
        assert cid, f"no connection_id in connect response: {conn.structured}"

        def run_lua(code: str) -> dict:
            prelude = (
                f"local root = {json.dumps(str(project), ensure_ascii=False)}\n"
                "vim.opt.runtimepath:prepend(root)\n"
                'package.path = root .. "/lua/?.lua;" .. root .. "/lua/?/init.lua;"\n'
                "  .. package.path\n"
            )
            res = client.call_tool(
                "exec_lua",
                {"connection_id": cid, "code": prelude + code, "format": "json"},
                timeout=40,
            )
            payload = res.structured
            if isinstance(payload.get("result"), dict):
                return payload["result"]
            if isinstance(payload.get("data"), dict):
                return payload["data"]
            return payload

        ok_out = run_lua(
            """
            local p = require("finder_e2e")
            p.setup({ present = false, timeout_ms = 4000 })
            local done, res, err = false, nil, nil
            p.run("MCP 中文 space 'q'", {
              notify = false,
              on_done = function(r, e) done = true; res = r; err = e end,
            })
            vim.wait(5000, function() return done end, 10)
            local st = p.status()
            vim.cmd("checkhealth finder_e2e")
            local hbuf = vim.api.nvim_get_current_buf()
            vim.wait(3000, function()
              local lines = vim.api.nvim_buf_get_lines(hbuf, 0, -1, false)
              return table.concat(lines, "\\n"):find("Lua runtime:", 1, true) ~= nil
            end, 20)
            local htext = table.concat(vim.api.nvim_buf_get_lines(hbuf, 0, -1, false), "\\n")
            return {
              state = st.state,
              stage = st.stage,
              exit_code = st.exit_code,
              err = err and err.state or nil,
              text = res and res.text or nil,
              health_text = htext,
            }
            """
        )
        assert ok_out.get("state") == "success", ok_out
        assert ok_out.get("text") == "MCP 中文 space 'q'", ok_out
        assert ok_out.get("exit_code") == 0
        assert "module 'finder_e2e' loads" in ok_out.get("health_text", "")
        assert "executable available" in ok_out.get("health_text", "")
        assert "ERROR" not in ok_out.get("health_text", "")

        miss_out = run_lua(
            """
            local p = require("finder_e2e")
            p.setup({
              executable = "/nonexistent/cli-bin-mcp-check",
              args = { "x" },
              present = false,
              timeout_ms = 1000,
            })
            local done, err = false, nil
            p.run("SECRET-MCP-QUERY", {
              notify = false,
              on_done = function(_, e) done = true; err = e end,
            })
            vim.wait(4000, function() return done end, 10)
            local st = p.status()
            vim.cmd("checkhealth finder_e2e")
            local hbuf = vim.api.nvim_get_current_buf()
            vim.wait(3000, function()
              local lines = vim.api.nvim_buf_get_lines(hbuf, 0, -1, false)
              return table.concat(lines, "\\n"):find("Lua runtime:", 1, true) ~= nil
            end, 20)
            local htext = table.concat(vim.api.nvim_buf_get_lines(hbuf, 0, -1, false), "\\n")
            return {
              state = st.state,
              stage = st.stage,
              err_state = err and err.state or nil,
              result_is_nil = p.result() == nil,
              health_has_error = htext:find("ERROR", 1, true) ~= nil,
              health_has_missing = htext:find("not available", 1, true) ~= nil,
              status_dump = vim.inspect(st),
            }
            """
        )
        assert miss_out.get("state") == "spawn_error", miss_out
        assert miss_out.get("stage") == "start"
        assert miss_out.get("err_state") == "spawn_error"
        assert miss_out.get("result_is_nil") is True
        assert miss_out.get("health_has_error") is True
        assert miss_out.get("health_has_missing") is True
        assert "SECRET-MCP-QUERY" not in miss_out.get("status_dump", "")
    finally:
        if cid is not None:
            client.call_tool("disconnect", {"connection_id": cid}, timeout=10, raise_on_error=False)
        client.close()
        target_proc.terminate()
        try:
            target_proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            target_proc.kill()
            target_proc.wait(timeout=5)
        shutil.rmtree(sock_dir, ignore_errors=True)


def test_cli_from_installed_pilot_resource_bundle_outside_source_tree(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    pilot = tool_paths["nvim_pilot"]
    nvim = tool_paths["nvim"]
    home = tmp_path / "bundle-home"
    data_home = home / "data"
    (data_home / "nvim-pilot").mkdir(parents=True)
    home.mkdir(exist_ok=True)

    bundle_dir = tmp_path / "packed-resource-bundle"
    pack_env = minimal_env(dict(os.environ))
    pack_env["HOME"] = str(home)
    pack_env["XDG_DATA_HOME"] = str(data_home)
    pack_env.pop("NVIM_PILOT_FORGE_DIR", None)
    pack = subprocess.run(
        [
            pilot,
            "resources",
            "pack",
            "--from",
            str(REPO_ROOT),
            "--output",
            str(bundle_dir),
            "--json",
        ],
        cwd=tmp_path,
        env=pack_env,
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    assert pack.returncode == 0, pack.stdout + pack.stderr
    assert (
        bundle_dir / "forge" / "src" / "nvim_forge" / "templates" / "cli" / "manifest.json"
    ).is_file()
    assert (bundle_dir / "skills" / "nvim-forge" / "references" / "cli.md").is_file()

    install = subprocess.run(
        [pilot, "resources", "install", "--from", str(bundle_dir), "--json"],
        cwd=tmp_path,
        env=pack_env,
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    assert install.returncode == 0, install.stdout + install.stderr
    install_payload = json.loads(install.stdout)
    version = install_payload["version"]

    isolated_env = dict(pack_env)
    isolated_env["NVIM_PILOT_FORGE_DIR"] = ""
    isolated_env.pop("NVIM_PILOT_FORGE_DIR", None)
    # Ensure the active installed bundle exists in the isolated data home.
    installed_forge = data_home / "nvim-pilot" / "resources" / str(version) / "forge"
    assert (
        installed_forge / "src" / "nvim_forge" / "templates" / "cli" / "manifest.json"
    ).is_file()
    bundled_skill = (
        data_home
        / "nvim-pilot"
        / "resources"
        / str(version)
        / "skills"
        / "nvim-forge"
        / "references"
        / "cli.md"
    )
    assert "One-shot CLI template" in bundled_skill.read_text(encoding="utf-8")

    outside_cwd = tmp_path / "outside-any-checkout"
    outside_cwd.mkdir()
    create = subprocess.run(
        [
            pilot,
            "new",
            "bundle-cli.nvim",
            "--template",
            "cli",
            "--no-mcp",
            "--path",
            str(outside_cwd),
            "--json",
        ],
        cwd=outside_cwd,
        env=isolated_env,
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    assert create.returncode == 0, create.stdout + create.stderr
    project = outside_cwd / "bundle-cli.nvim"
    for rel in (
        "scripts/mock_cli.lua",
        "lua/bundle_cli/runner.lua",
        "tests/unit/test_runner.lua",
        "tests/integration/test_cli.lua",
        "tests/smoke.lua",
        "doc/bundle_cli.txt",
        "scripts/verify.lua",
        "scripts/verify/feature.lua",
    ):
        assert (project / rel).is_file(), rel

    smoke = subprocess.run(
        [pilot, "test", "--suite", "smoke", "--json"],
        cwd=project,
        env=isolated_env,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    assert smoke.returncode == 0, smoke.stdout + smoke.stderr
    assert json.loads(smoke.stdout)["status"] == "ok"

    # Run self-check from the bundled skill reference without any global PATH mutation.
    import re

    cli_md = bundled_skill.read_text(encoding="utf-8")
    block = re.search(
        r"<!-- skill-cli-check:start -->\s*```bash\n(.*?)```",
        cli_md,
        re.DOTALL,
    )
    assert block is not None
    script = block.group(1).replace("<namespace>", "bundle_cli")
    check_env = minimal_env(dict(os.environ))
    check_env["PATH"] = os.pathsep.join(
        [str(Path(nvim).parent), os.environ.get("PATH", "/usr/bin:/bin")]
    )
    proc = subprocess.run(
        ["/bin/bash", "-c", script],
        cwd=project,
        env=check_env,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr
    assert "SKILL_CLI_CHECK_OK" in proc.stdout
