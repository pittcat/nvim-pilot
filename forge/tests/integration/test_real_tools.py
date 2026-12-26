"""Real-tool integration tests: execute actual nvim, lx and nvim-pilot binaries."""

from __future__ import annotations

import json
import os
import shutil
import time
from pathlib import Path

import pytest

from nvim_forge.adapters import (
    CommandRunner,
    LuxAdapter,
    NeovimAdapter,
    NvimPilotAdapter,
    minimal_env,
)
from nvim_forge.adapters.nvim_pilot import CORE_SKILLS
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.errors import EXIT_OK
from nvim_forge.workflows.doctor import run_doctor

pytestmark = pytest.mark.real_tools


def _tool(name: str, env_var: str | None = None) -> str:
    if env_var and os.environ.get(env_var):
        return os.environ[env_var]
    found = shutil.which(name)
    if not found:
        pytest.skip(f"required real tool not available on PATH: {name}")
    return found


def _snapshot_tree(paths: list[Path]) -> dict[str, object]:
    snapshot: dict[str, object] = {}
    for root in paths:
        if not root.exists():
            snapshot[str(root)] = None
            continue
        entries: list[tuple[str, int, int]] = []
        for item in sorted(root.rglob("*")):
            try:
                stat = item.stat()
            except OSError:
                continue
            entries.append((str(item.relative_to(root)), stat.st_size, stat.st_mtime_ns))
        snapshot[str(root)] = entries
    return snapshot


@pytest.fixture()
def sandbox(tmp_path: Path) -> Path:
    # Lux 0.55.10 fails to install its bundled LuaJIT when HOME/XDG contains
    # spaces (upstream sed quoting bug), so the cache sandbox stays space-free
    # while the project directory itself exercises spaces and Unicode.
    root = tmp_path / "sandbox"
    root.mkdir()
    (root / "home").mkdir()
    return root


@pytest.mark.network
def test_real_lux_sync_and_neovim_luajit_require(tmp_path: Path, sandbox: Path) -> None:
    lx = _tool("lx", "NVIM_FORGE_LX")
    nvim = _tool("nvim", "NVIM_FORGE_NVIM")
    project = tmp_path / "项目 space" / "demo.nvim"
    (project / "lua" / "demo").mkdir(parents=True)
    (project / "lua" / "demo" / "init.lua").write_text(
        'return { hello = function() return "hello-from-demo" end }\n', encoding="utf-8"
    )
    (project / "lux.toml").write_text(
        'package = "demo.nvim"\n'
        'version = "0.1.0"\n'
        'lua = ">=5.1"\n\n'
        "[description]\n"
        'summary = "Demo plugin"\n'
        'license = "MIT"\n\n'
        "[dependencies]\n"
        'dkjson = "~> 2"\n\n'
        "[build]\n"
        'type = "builtin"\n',
        encoding="utf-8",
    )
    env = LuxAdapter.sandbox_env(sandbox, base=dict(os.environ), include_proxy=False)
    # Ensure the selected lx/nvim directories are on the child PATH.
    path_parts = [str(Path(lx).parent), str(Path(nvim).parent), env.get("PATH", "")]
    env["PATH"] = os.pathsep.join(part for part in path_parts if part)

    adapter = LuxAdapter(lx, env=env, timeout=300)
    assert adapter.is_available()
    sync = adapter.sync(project)
    assert sync.ok, sync.summary()
    lock_path = project / "lux.lock"
    assert lock_path.is_file()
    lock = json.loads(lock_path.read_text(encoding="utf-8"))
    assert lock["version"] == "2.0.0"
    rock_versions = [rock["version"] for rock in lock["dependencies"]["rocks"].values()]
    assert any(version.startswith("2.") for version in rock_versions)
    assert (project / ".lux" / "5.1").is_dir()
    lock_before = lock_path.read_bytes()
    second = adapter.sync(project)
    assert second.ok, second.summary()
    assert lock_path.read_bytes() == lock_before

    lua_path = adapter.path_lua(project)
    c_path = adapter.path_c(project)
    assert ".lux" in lua_path

    runner = CommandRunner()
    probe_without = (
        'local ok,m=pcall(require,"dkjson");'
        "io.stdout:write(vim.json.encode({ok=ok,err=(not ok) and tostring(m) or nil}))"
    )
    result_without = runner.run(
        [
            nvim,
            "--headless",
            "-u",
            "NONE",
            "-i",
            "NONE",
            "-c",
            f"lua {probe_without}",
            "-c",
            "qa!",
        ],
        env=env,
        timeout=60,
    )
    assert result_without.ok
    parsed_without = json.loads(result_without.stdout.strip().splitlines()[-1])
    assert parsed_without["ok"] is False
    assert "module 'dkjson' not found" in parsed_without["err"]

    probe_with = (
        'local ok,m=pcall(require,"dkjson");'
        'local pm=require("demo");'
        "io.stdout:write(vim.json.encode({ok=ok,version=m and m.version,"
        'encoded=ok and m.encode({"a",b=1}) or nil,hello=pm.hello()}))'
    )
    env_with = dict(env)
    env_with["LUA_PATH"] = lua_path + ";;"
    env_with["LUA_CPATH"] = c_path + ";;"
    result_with = runner.run(
        [
            nvim,
            "--headless",
            "-u",
            "NONE",
            "-i",
            "NONE",
            "-c",
            f"lua vim.opt.rtp:append({json.dumps(str(project), ensure_ascii=False)})",
            "-c",
            f"lua {probe_with}",
            "-c",
            "qa!",
        ],
        env=env_with,
        timeout=60,
    )
    assert result_with.ok, result_with.stderr
    parsed = json.loads(result_with.stdout.strip().splitlines()[-1])
    assert parsed["ok"] is True
    assert parsed["version"].startswith("dkjson 2.")
    assert parsed["hello"] == "hello-from-demo"
    assert json.loads(parsed["encoded"]) == {"1": "a", "b": 1}


def test_real_lux_sync_dependency_free_project_offline(tmp_path: Path, sandbox: Path) -> None:
    lx = _tool("lx", "NVIM_FORGE_LX")
    project = tmp_path / "offline space" / "plain.nvim"
    (project / "lua" / "plain").mkdir(parents=True)
    (project / "lua" / "plain" / "init.lua").write_text("return {}\n", encoding="utf-8")
    (project / "lux.toml").write_text(
        'package = "plain.nvim"\nversion = "0.1.0"\nlua = ">=5.1"\n\n[build]\ntype = "builtin"\n',
        encoding="utf-8",
    )
    env = LuxAdapter.sandbox_env(sandbox, base=dict(os.environ), include_proxy=False)
    env["PATH"] = os.pathsep.join([str(Path(lx).parent), env.get("PATH", "")])
    # Force any accidental network attempt to fail fast.
    env["HTTP_PROXY"] = "http://127.0.0.1:9"
    env["HTTPS_PROXY"] = "http://127.0.0.1:9"
    result = LuxAdapter(lx, env=env, timeout=60).sync(project)
    assert result.ok, result.summary()
    assert (project / "lux.lock").is_file()
    assert (project / ".lux" / "5.1").is_dir()


def test_real_doctor_with_real_tools_and_user_config_unchanged(tmp_path: Path) -> None:
    nvim = _tool("nvim", "NVIM_FORGE_NVIM")
    lx = _tool("lx", "NVIM_FORGE_LX")
    mcp = _tool("nvim-pilot", "NVIM_FORGE_NVIM_PILOT")
    project = tmp_path / "doctor project"
    project.mkdir()

    home = Path.home()
    watched = [
        home / ".config" / "nvim",
        home / ".config" / "lux",
        home / ".local" / "share" / "lux",
        home / ".cache" / "lux",
        home / ".agents" / "skills",
    ]
    before = _snapshot_tree(watched)

    env = minimal_env(dict(os.environ))
    path_parts = [str(Path(nvim).parent), str(Path(lx).parent), str(Path(mcp).parent)]
    env["PATH"] = os.pathsep.join([*path_parts, env.get("PATH", "")])
    config = AppConfig(
        cwd=project,
        env=env,
        tools=ToolPaths(nvim=nvim, lx=lx, git=shutil.which("git"), nvim_pilot=mcp),
    )
    result = run_doctor(config)
    assert result.exit_code == EXIT_OK, result.message
    assert result.data is not None
    assert result.data["required_ok"] is True
    assert result.data["native_tools"]["nvim"]["status"] == "ok"
    assert result.data["native_tools"]["nvim"]["lua_implementation"] == "luajit"
    assert result.data["native_tools"]["lx"]["status"] == "ok"
    assert result.data["nvim_pilot"]["status"] == "ok"
    assert result.data["nvim_pilot"]["skills_subcommand"] is True
    assert result.data["nvim_pilot"]["skills_list_ok"] is True
    listed = {item["name"] for item in result.data["nvim_pilot"]["skills"]}
    assert set(CORE_SKILLS) <= listed
    assert result.data["nvim_pilot"]["core_skills_missing"] == []
    assert result.data["project"]["detected"] is False

    time.sleep(0.05)
    after = _snapshot_tree(watched)
    assert after == before, "doctor modified user configuration directories"


def test_real_nvim_pilot_skills_list_matches_install_preview_and_install(
    tmp_path: Path,
) -> None:
    mcp = _tool("nvim-pilot", "NVIM_FORGE_NVIM_PILOT")
    adapter = NvimPilotAdapter(mcp, env=minimal_env(dict(os.environ)))
    assert adapter.is_available()
    listing = adapter.inspect_skills_list()
    assert listing.ok and listing.command_available
    assert not listing.core_missing
    listed_names = set(listing.names)
    assert set(CORE_SKILLS) <= listed_names

    base = tmp_path / "nvim mcp space 空 格"
    target = base / "agents skills"
    dry_dir = base / "dry run dir"
    plan = adapter.inspect_skills_dir(dry_dir)
    assert plan.valid
    assert plan.creates
    assert plan.managed_files
    assert not dry_dir.exists(), "dry-run must not create directories"
    preview_tops = {rel.split("/", 1)[0] for rel in plan.managed_files}
    assert listed_names <= preview_tops, "every listed skill must appear in install preview"

    result = adapter.install_skills(target)
    assert result.ok, result.summary()
    for rel in plan.managed_files:
        path = target / rel
        assert path.is_file() and not path.is_symlink(), rel
    for name in listed_names:
        assert any(rel.startswith(name + "/") for rel in plan.managed_files), name

    complete_plan = adapter.inspect_skills_dir(target)
    assert complete_plan.valid and complete_plan.complete
    assert not complete_plan.creates and not complete_plan.conflicts
    assert set(complete_plan.managed_files) == set(plan.managed_files)

    repeat = adapter.install_skills(target)
    assert repeat.ok
    assert "0 created" in repeat.stdout
    assert "0 replaced" in repeat.stdout

    tampered = target / "nvim-pilot" / "SKILL.md"
    original_content = tampered.read_text(encoding="utf-8")
    tampered.write_text("# locally changed\n", encoding="utf-8")
    extra = target / "nvim-pilot" / "notes.txt"
    extra.write_text("keep me\n", encoding="utf-8")
    conflict = adapter.install_skills(target)
    assert not conflict.ok
    assert conflict.returncode == 1
    assert "conflict" in conflict.stderr.lower()
    assert tampered.read_text(encoding="utf-8") == "# locally changed\n"

    forced = adapter.install_skills(target, force=True)
    assert forced.ok, forced.summary()
    assert tampered.read_text(encoding="utf-8") == original_content
    assert extra.read_text(encoding="utf-8") == "keep me\n"


def test_real_nvim_pilot_missing_executable_diagnostics() -> None:
    adapter = NvimPilotAdapter(None, env={"PATH": ""})
    assert not adapter.is_available()
    supported, error = adapter.skills_supported()
    assert not supported
    assert "not found" in (error or "")


def test_real_neovim_probe_native_missing_file(tmp_path: Path) -> None:
    nvim = _tool("nvim", "NVIM_FORGE_NVIM")
    adapter = NeovimAdapter(nvim, env=minimal_env(dict(os.environ)))
    probe = adapter.probe()
    assert probe.compatible
    assert probe.lua_implementation == "luajit"
    native = adapter.probe_native_module(str(tmp_path / "missing.so"), "luaopen_missing")
    assert not native.ok
    assert native.category in {"missing_file", "other"}
    assert native.error
