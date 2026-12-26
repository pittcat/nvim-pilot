"""Real-tool integration tests for Phase 07 build, packaging and publishing."""

from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import tarfile
import time
import tomllib
from pathlib import Path

import pytest

from nvim_forge.adapters import CommandRunner, LuxAdapter, minimal_env
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.errors import EXIT_BUILD, EXIT_ERROR, EXIT_OK
from nvim_forge.workflows.build import run_build
from nvim_forge.workflows.checks import run_docs
from nvim_forge.workflows.publish import run_publish
from nvim_forge.workflows.scaffold import run_new

pytestmark = pytest.mark.real_tools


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


def _config(project: Path, tools: dict[str, str]) -> AppConfig:
    env = minimal_env(dict(os.environ))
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


def _sandbox_env(root: Path, *, include_proxy: bool = False) -> dict[str, str]:
    root.mkdir(parents=True, exist_ok=True)
    (root / "home").mkdir(exist_ok=True)
    return LuxAdapter.sandbox_env(root, base=dict(os.environ), include_proxy=include_proxy)


def _sync(project: Path, sandbox_root: Path, lx: str, *, timeout: float = 180.0) -> LuxAdapter:
    env = _sandbox_env(sandbox_root)
    env["PATH"] = os.pathsep.join([str(Path(lx).parent), env.get("PATH", "")])
    adapter = LuxAdapter(lx, env=env, timeout=timeout)
    result = adapter.sync(project)
    assert result.ok, result.summary()
    return adapter


def _git(project: Path, git: str, *args: str) -> None:
    result = CommandRunner().run(
        [git, *args],
        cwd=project,
        env=minimal_env(dict(os.environ)),
        timeout=30,
    )
    assert result.ok, result.stderr


def _init_git_and_tag(project: Path, git: str, tag: str = "v0.1.0") -> None:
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
        "test snapshot",
    )
    _git(project, git, "tag", tag)


def _snapshot(root: Path) -> dict[str, bytes | str]:
    snapshot: dict[str, bytes | str] = {}
    for path in sorted(root.rglob("*")):
        if ".git" in path.parts or ".lux" in path.parts:
            continue
        rel = path.relative_to(root).as_posix()
        if path.is_symlink():
            snapshot[rel] = "symlink:" + os.readlink(path)
        elif path.is_dir():
            snapshot[rel] = "dir"
        else:
            snapshot[rel] = path.read_bytes()
    return snapshot


def _localize_rockspec(text: str, source_uri: str) -> str:
    pattern = re.compile(r'(source\s*=\s*\{.*?\burl\s*=\s*")([^"]+)(")', re.S)
    localized, count = pattern.subn(lambda m: m.group(1) + source_uri + m.group(3), text, count=1)
    assert count == 1
    return localized


def _install_rockspec_with_retry(
    adapter: LuxAdapter,
    rockspec: Path,
    *,
    tree: Path,
    cwd: Path,
    env: dict[str, str],
    attempts: int = 2,
) -> None:
    last = None
    for attempt in range(attempts):
        shutil.rmtree(tree, ignore_errors=True)
        result = adapter.install_rockspec(rockspec, lua_version="5.1", tree=tree, cwd=cwd, env=env)
        if result.ok:
            return
        last = result
        if attempt + 1 < attempts:
            time.sleep(2)
    assert last is not None
    assert last.ok, last.summary()


def _run_consumer_nvim(
    nvim: str,
    script: str,
    *,
    cwd: Path,
    env: dict[str, str],
) -> tuple[int, str, str]:
    script_path = cwd / "_consumer_check.lua"
    script_path.write_text(script, encoding="utf-8")
    result = CommandRunner().run(
        [nvim, "--headless", "-u", "NONE", "-i", "NONE", "-l", str(script_path)],
        cwd=cwd,
        env=env,
        timeout=60,
    )
    return result.returncode, result.stdout, result.stderr


def test_build_artifacts_manifest_determinism_conflict_and_consumers(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    tools = tool_paths
    if not tools["nvim_pilot"]:
        pytest.skip("nvim-pilot is required for the MCP-enabled build project")
    parent = tmp_path / "projects"
    parent.mkdir()
    config = _config(tmp_path, tools)
    created = run_new(config, name="release.nvim", template="basic", path=parent)
    assert created.ok, created.message
    project = parent / "release.nvim"
    _sync(project, tmp_path / "lux-sandbox", tools["lx"])
    assert (project / "lux.lock").is_file()

    # doc/tags lifecycle: missing/stale checks are read-only and generated tags pass
    # in a fresh checkout after being committed.
    docs_txt = project / "doc" / "release.txt"
    tags_path = project / "doc" / "tags"
    assert docs_txt.is_file()
    assert not tags_path.exists()
    docs_before = _snapshot(project)
    docs_missing = run_docs(_config(project, tools), check=True)
    assert docs_missing.exit_code == EXIT_ERROR
    assert docs_missing.data is not None
    assert docs_missing.data["status"] == "failed"
    assert any(d.code == "helptags_missing" for d in docs_missing.diagnostics)
    assert _snapshot(project) == docs_before
    docs_generated = run_docs(_config(project, tools), check=False)
    assert docs_generated.ok, docs_generated.message
    assert tags_path.is_file()
    initial_tags = tags_path.read_bytes()
    original_doc = docs_txt.read_text(encoding="utf-8")
    docs_txt.write_text(original_doc + "\n*release-extra* extra\n", encoding="utf-8")
    stale_before = _snapshot(project)
    docs_stale = run_docs(_config(project, tools), check=True)
    assert docs_stale.exit_code == EXIT_ERROR
    assert docs_stale.data is not None
    assert docs_stale.data["status"] == "out_of_date"
    assert any(d.code == "helptags_outdated" for d in docs_stale.diagnostics)
    assert _snapshot(project) == stale_before
    assert tags_path.read_bytes() == initial_tags
    docs_txt.write_text(original_doc, encoding="utf-8")

    _init_git_and_tag(project, tools["git"])
    fresh = tmp_path / "fresh-checkout"
    _git(
        tmp_path,
        tools["git"],
        "clone",
        "-q",
        "--branch",
        "v0.1.0",
        str(project),
        str(fresh),
    )
    fresh_docs = run_docs(_config(fresh, tools), check=True)
    assert fresh_docs.ok, fresh_docs.message
    assert not (project / "release-0.1.0-1.rockspec").exists()

    # Build with every optional stage explicitly requested.
    config = _config(project, tools)
    build = run_build(
        config,
        run_sync=True,
        run_tests=True,
        run_check=True,
        verify_install=True,
    )
    assert build.ok, build.message
    assert build.data is not None
    data = build.data
    assert data["stage"] == "build"
    assert data["package"] == "release"
    assert data["version"] == "0.1.0"
    assert data["luarocks_publishable"] is True
    stages = {item["name"]: item for item in data["stages"]}
    for name in ("validate", "sync", "tests", "check", "source_tag", "rockspec"):
        assert stages[name]["status"] == "passed", (name, stages[name])
    assert stages["tests"]["counts"]["total"] == 11
    assert stages["tests"]["counts"]["failed"] == 0
    assert stages["verify_install"] == {
        "name": "verify_install",
        "status": "passed",
        "module": "release",
    }
    assert stages["source_tag"]["tag"] == "v0.1.0"

    dist = project / "dist"
    rockspec_path = dist / "release-0.1.0-1.rockspec"
    archive_path = dist / "release-0.1.0.tar.gz"
    manifest_path = dist / "manifest.json"
    assert rockspec_path.is_file()
    assert archive_path.is_file()
    assert manifest_path.is_file()
    assert (project / "release-0.1.0-1.rockspec").read_bytes() == rockspec_path.read_bytes()

    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    assert manifest["schema_version"] == "nvim-forge-artifacts/v1"
    assert manifest["package"] == "release"
    assert manifest["version"] == "0.1.0"
    assert manifest["luarocks_publishable"] is True
    artifacts = {item["name"]: item for item in manifest["artifacts"]}
    assert set(artifacts) == {"release-0.1.0-1.rockspec", "release-0.1.0.tar.gz"}
    for name, artifact in artifacts.items():
        assert artifact["version"] == "0.1.0"
        assert artifact["sha256"] == hashlib.sha256((dist / name).read_bytes()).hexdigest()
        assert artifact["size"] == (dist / name).stat().st_size
        assert artifact["path"] == f"dist/{name}"
    assert artifacts["release-0.1.0-1.rockspec"]["purpose"] == "luarocks-rockspec"
    assert artifacts["release-0.1.0.tar.gz"]["purpose"] == "source-archive"

    rockspec_text = rockspec_path.read_text(encoding="utf-8")
    assert 'rockspec_format = "3.1"' in rockspec_text
    assert 'package = "release"' in rockspec_text
    assert 'version = "0.1.0-1"' in rockspec_text
    assert "git_work_tree_dirty" not in rockspec_text
    assert "/tags/v0.1.0.tar.gz" in rockspec_text
    assert (
        '["release"] = "lua/release/init.lua"' in rockspec_text
        or 'release = "lua/release/init.lua"' in rockspec_text
    )
    assert "lua/release/config.lua" in rockspec_text
    assert "lua/release/health.lua" in rockspec_text
    assert "mini-nvim" not in rockspec_text
    assert "inspect" not in rockspec_text

    with tarfile.open(archive_path, "r:gz") as archive:
        members = archive.getmembers()
        names = sorted(member.name for member in members)
        assert names == [
            "README.md",
            "doc/release.txt",
            "lua/release/config.lua",
            "lua/release/health.lua",
            "lua/release/init.lua",
            "plugin/release.lua",
        ]
        for member in members:
            assert member.uid == 0 and member.gid == 0
            assert member.mtime == 1704067200
            assert member.mode == 0o644
        assert not any(
            name.startswith((".agents/", ".claude/", ".codex/", ".lux/", ".git/", "tests/"))
            or name in {".mcp.json", "AGENTS.md", "CLAUDE.md", "lux.toml", "lux.lock"}
            or name.startswith("scripts/")
            for name in names
        )

    # Rebuild must be byte-identical and overwrite nothing changed.
    first_artifacts = {path.name: path.read_bytes() for path in dist.iterdir()}
    repeat = run_build(config)
    assert repeat.ok, repeat.message
    assert {path.name: path.read_bytes() for path in dist.iterdir()} == first_artifacts
    assert repeat.data is not None
    assert repeat.data["manifest_sha256"] == data["manifest_sha256"]

    # Changed source without --force fails and preserves existing dist artifacts;
    # when the root rockspec was absent before, the failed build leaves no residue.
    root_rockspec = project / "release-0.1.0-1.rockspec"
    root_rockspec.unlink()
    assert not root_rockspec.exists()
    config_lua = project / "lua" / "release" / "config.lua"
    config_lua.write_text(config_lua.read_text(encoding="utf-8") + "-- local change\n")
    conflict = run_build(config)
    assert conflict.exit_code == EXIT_BUILD
    assert any(d.code == "artifact_conflict" for d in conflict.diagnostics)
    assert {path.name: path.read_bytes() for path in dist.iterdir()} == first_artifacts
    assert not root_rockspec.exists(), "failed build must not leave a new root rockspec"

    forced = run_build(config, force=True)
    assert forced.ok, forced.message
    assert forced.data is not None
    assert root_rockspec.is_file(), "successful build creates the missing root rockspec"
    assert root_rockspec.read_bytes() == rockspec_path.read_bytes()
    changed = {item["name"]: item["sha256"] for item in forced.data["artifacts"]}
    assert changed["release-0.1.0.tar.gz"] != artifacts["release-0.1.0.tar.gz"]["sha256"]

    _git(project, tools["git"], "checkout", "--", "lua/release/config.lua")
    restored = run_build(config, force=True)
    assert restored.ok, restored.message
    assert {path.name: path.read_bytes() for path in dist.iterdir()} == first_artifacts
    assert root_rockspec.read_bytes() == rockspec_path.read_bytes()

    # A user-edited root rockspec is preserved on success and failure; dist gets
    # the fresh generated one.
    root_rockspec.write_text("-- user note\n" + root_rockspec.read_text(encoding="utf-8"))
    shutil.rmtree(dist)
    preserved = run_build(config)
    assert preserved.ok, preserved.message
    assert root_rockspec.read_text(encoding="utf-8").startswith("-- user note\n")
    assert not rockspec_path.read_text(encoding="utf-8").startswith("-- user note")
    assert any(d.code == "existing_rockspec_preserved" for d in preserved.diagnostics)
    assert {path.name: path.read_bytes() for path in dist.iterdir()} == first_artifacts
    custom_bytes = root_rockspec.read_bytes()
    config_lua.write_text(config_lua.read_text(encoding="utf-8") + "-- local change\n")
    custom_failure = run_build(config)
    assert custom_failure.exit_code == EXIT_BUILD
    assert any(d.code == "artifact_conflict" for d in custom_failure.diagnostics)
    assert root_rockspec.read_bytes() == custom_bytes
    assert {path.name: path.read_bytes() for path in dist.iterdir()} == first_artifacts
    _git(project, tools["git"], "checkout", "--", "lua/release/config.lua")

    # A symlinked root rockspec is refused and its target is untouched.
    outside_target = tmp_path / "outside-rockspec-target"
    outside_target.write_text("untouched\n", encoding="utf-8")
    root_rockspec.unlink()
    try:
        root_rockspec.symlink_to(outside_target)
    except OSError:
        pytest.skip("symlinks unavailable on this platform")
    symlink_build = run_build(config)
    assert symlink_build.exit_code == EXIT_BUILD
    assert any(d.code == "build_path_unsafe" for d in symlink_build.diagnostics)
    assert outside_target.read_text(encoding="utf-8") == "untouched\n"
    assert root_rockspec.is_symlink()
    root_rockspec.unlink()

    # Independent LuaRocks-style consumer using only the install tree.
    consumer = tmp_path / "consumer-rockspec"
    consumer.mkdir()
    consumer_env = _sandbox_env(tmp_path / "consumer-sandbox")
    consumer_adapter = LuxAdapter(tools["lx"], env=consumer_env, timeout=240.0)
    localized = consumer / "release-0.1.0-1.rockspec"
    localized.write_text(
        _localize_rockspec(
            rockspec_path.read_text(encoding="utf-8"),
            archive_path.resolve().as_uri(),
        ),
        encoding="utf-8",
    )
    tree = consumer / "tree"
    _install_rockspec_with_retry(
        consumer_adapter, localized, tree=tree, cwd=consumer, env=consumer_env
    )
    lua_path = consumer_adapter.path_lua(consumer, tree=tree, env=consumer_env)
    assert str(tree) in lua_path
    assert str(project) not in lua_path
    script = (
        f"package.path = {json.dumps(lua_path)} .. ';' .. package.path\n"
        "local ok, mod = pcall(require, 'release')\n"
        "if not ok then io.stderr:write(tostring(mod)) os.exit(1) end\n"
        "local info = mod.status()\n"
        "assert(type(info) == 'table')\n"
        "io.stdout:write('rockspec-consumer-ok\\n')\n"
    )
    nvim_env = minimal_env(dict(os.environ))
    code, out, err = _run_consumer_nvim(tools["nvim"], script, cwd=consumer, env=nvim_env)
    assert code == 0, err
    assert "rockspec-consumer-ok" in out

    # Rollback: delete the installed tree, consumer can no longer require it.
    shutil.rmtree(tree)
    code, out, err = _run_consumer_nvim(tools["nvim"], script, cwd=consumer, env=nvim_env)
    assert code != 0
    assert "rockspec-consumer-ok" not in out

    # Local Git consumption via native pack/start, then rollback by removal.
    pack_home = tmp_path / "pack-home"
    for sub in (
        ".config",
        ".local/share",
        ".local/state",
        ".local/share/nvim/site/pack/vendor/start",
    ):
        (pack_home / sub).mkdir(parents=True, exist_ok=True)
    clone = pack_home / ".local/share/nvim/site/pack/vendor/start/release.nvim"
    clone_result = CommandRunner().run(
        [tools["git"], "clone", "--quiet", str(project), str(clone)],
        cwd=consumer,
        env=minimal_env(dict(os.environ)),
        timeout=60,
    )
    assert clone_result.ok, clone_result.stderr
    pack_env = minimal_env(dict(os.environ))
    pack_env.update(
        {
            "HOME": str(pack_home),
            "XDG_CONFIG_HOME": str(pack_home / ".config"),
            "XDG_DATA_HOME": str(pack_home / ".local/share"),
            "XDG_STATE_HOME": str(pack_home / ".local/state"),
            "XDG_CACHE_HOME": str(pack_home / ".cache"),
        }
    )
    pack_script = consumer / "_pack_check.lua"
    pack_script.write_text(
        "local ok, mod = pcall(require, 'release')\n"
        "if not ok then io.stderr:write(tostring(mod)) os.exit(1) end\n"
        "assert(type(mod.status) == 'function')\n"
        "assert(vim.fn.exists(':ReleaseStatus') == 2)\n"
        "io.stdout:write('pack-consumer-ok\\n')\n",
        encoding="utf-8",
    )
    pack_run = CommandRunner().run(
        [tools["nvim"], "--headless", "-u", "NORC", "-i", "NONE", "-l", str(pack_script)],
        cwd=consumer,
        env=pack_env,
        timeout=60,
    )
    assert pack_run.ok, pack_run.stdout + pack_run.stderr
    assert "pack-consumer-ok" in pack_run.stdout
    shutil.rmtree(clone)
    pack_removed = CommandRunner().run(
        [tools["nvim"], "--headless", "-u", "NORC", "-i", "NONE", "-l", str(pack_script)],
        cwd=consumer,
        env=pack_env,
        timeout=60,
    )
    assert not pack_removed.ok

    # No global Forge skill is injected into the plugin project.
    assert not (project / ".agents" / "skills" / "nvim-forge").exists()
    assert not (project / ".claude" / "skills" / "nvim-forge").exists()


@pytest.mark.network
def test_luarocks_dependency_real_consumer_and_git_pack_limitation(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    tools = tool_paths
    config = _config(tmp_path, tools)
    created = run_new(
        config,
        name="depdemo.nvim",
        template="basic",
        path=tmp_path,
        no_mcp=True,
    )
    assert created.ok, created.message
    project = tmp_path / "depdemo.nvim"
    sandbox = tmp_path / "lux-sandbox"
    env = _sandbox_env(sandbox, include_proxy=True)
    env["PATH"] = os.pathsep.join([str(Path(tools["lx"]).parent), env.get("PATH", "")])
    adapter = LuxAdapter(tools["lx"], env=env, timeout=240.0)
    added = adapter.add(project, "inspect@3.1.3", lua_version="5.1", env=env)
    assert added.ok, added.summary()
    synced = adapter.sync(project, lua_version="5.1", env=env)
    assert synced.ok, synced.summary()
    inspect_files = list((project / ".lux" / "5.1").glob("*-inspect@3.1.3-0/src/inspect.lua"))
    assert inspect_files, "LuaRocks dependency inspect must be installed by Lux"
    lock_data = json.loads((project / "lux.lock").read_text(encoding="utf-8"))
    deps = lock_data.get("dependencies", {}).get("rocks", {})
    assert any(rock["name"] == "inspect" for rock in deps.values())
    _init_git_and_tag(project, tools["git"])

    build = run_build(_config(project, tools), verify_install=True)
    assert build.ok, build.message
    assert build.data is not None
    assert build.data["luarocks_publishable"] is True
    stages = {item["name"]: item for item in build.data["stages"]}
    assert stages["verify_install"]["status"] == "passed"
    rockspec = project / "dist" / "depdemo-0.1.0-1.rockspec"
    archive = project / "dist" / "depdemo-0.1.0.tar.gz"
    text = rockspec.read_text(encoding="utf-8")
    assert '"inspect==3.1.3"' in text
    assert (
        "inspect"
        in tomllib.loads((project / "lux.toml").read_text(encoding="utf-8"))["dependencies"]
    )

    # Independent host: install into a clean Lux tree and require both modules.
    consumer = tmp_path / "consumer-luarocks"
    consumer.mkdir()
    consumer_env = _sandbox_env(tmp_path / "consumer-luarocks-sandbox", include_proxy=True)
    consumer_adapter = LuxAdapter(tools["lx"], env=consumer_env, timeout=240.0)
    localized = consumer / "depdemo-0.1.0-1.rockspec"
    localized.write_text(
        _localize_rockspec(text, archive.resolve().as_uri()),
        encoding="utf-8",
    )
    tree = consumer / "tree"
    _install_rockspec_with_retry(
        consumer_adapter, localized, tree=tree, cwd=consumer, env=consumer_env
    )
    lua_path = consumer_adapter.path_lua(consumer, tree=tree, env=consumer_env)
    assert str(project) not in lua_path
    assert "inspect" in lua_path
    script = (
        f"package.path = {json.dumps(lua_path)} .. ';' .. package.path\n"
        "local ok, mod = pcall(require, 'depdemo')\n"
        "if not ok then io.stderr:write('plugin: '..tostring(mod)) os.exit(1) end\n"
        "local ok2, inspect = pcall(require, 'inspect')\n"
        "if not ok2 then io.stderr:write('inspect: '..tostring(inspect)) os.exit(1) end\n"
        "assert(type(mod.status) == 'function')\n"
        "local rendered = inspect({ a = 1 })\n"
        "assert(rendered:find('a = 1', 1, true) ~= nil)\n"
        "io.stdout:write('luarocks-consumer-ok\\n')\n"
    )
    nvim_env = minimal_env(dict(os.environ))
    code, out, err = _run_consumer_nvim(tools["nvim"], script, cwd=consumer, env=nvim_env)
    assert code == 0, err
    assert "luarocks-consumer-ok" in out

    # Git/pack deployment limitation: plugin loads, but LuaRocks dependency is not bundled.
    pack_home = tmp_path / "pack-dep-home"
    pack_plugin = pack_home / ".local/share/nvim/site/pack/vendor/start/depdemo.nvim"
    pack_plugin.mkdir(parents=True)
    for rel in ("lua", "plugin", "doc"):
        source = project / rel
        if source.is_dir():
            shutil.copytree(source, pack_plugin / rel)
    pack_env = minimal_env(dict(os.environ))
    pack_env.update(
        {
            "HOME": str(pack_home),
            "XDG_CONFIG_HOME": str(pack_home / ".config"),
            "XDG_DATA_HOME": str(pack_home / ".local/share"),
            "XDG_STATE_HOME": str(pack_home / ".local/state"),
            "XDG_CACHE_HOME": str(pack_home / ".cache"),
        }
    )
    pack_script = consumer / "_pack_dep_check.lua"
    pack_script.write_text(
        "local mod = require('depdemo')\n"
        "assert(type(mod.status) == 'function')\n"
        "local ok, inspect = pcall(require, 'inspect')\n"
        "io.stdout:write(ok and 'inspect-present\\n' or 'pack-dep-missing\\n')\n",
        encoding="utf-8",
    )
    pack_run = CommandRunner().run(
        [tools["nvim"], "--headless", "-u", "NORC", "-i", "NONE", "-l", str(pack_script)],
        cwd=consumer,
        env=pack_env,
        timeout=60,
    )
    assert pack_run.ok, pack_run.stdout + pack_run.stderr
    assert "pack-dep-missing" in pack_run.stdout


def test_tui_build_git_only_restriction_and_publish_plan(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    tools = tool_paths
    config = _config(tmp_path, tools)
    created = run_new(
        config,
        name="tuipanel.nvim",
        template="tui",
        path=tmp_path,
        no_mcp=True,
    )
    assert created.ok, created.message
    project = tmp_path / "tuipanel.nvim"
    _sync(project, tmp_path / "lux-sandbox-tui", tools["lx"])
    _init_git_and_tag(project, tools["git"])
    config = _config(project, tools)
    build = run_build(config, verify_install=True)
    assert build.ok, build.message
    assert build.data is not None
    data = build.data
    assert data["luarocks_publishable"] is False
    assert any("morph-nvim" in item for item in data["restrictions"])
    stages = {item["name"]: item for item in data["stages"]}
    assert stages["verify_install"]["status"] == "skipped"
    assert any(d.code == "verify_install_skipped" for d in build.diagnostics)
    manifest = json.loads((project / "dist" / "manifest.json").read_text(encoding="utf-8"))
    assert manifest["luarocks_publishable"] is False
    rockspec_artifact = next(
        item for item in manifest["artifacts"] if item["purpose"] == "luarocks-rockspec"
    )
    assert rockspec_artifact["publishable"] is False
    rockspec_text = (project / "dist" / "tuipanel-0.1.0-1.rockspec").read_text(encoding="utf-8")
    assert "morph-nvim" in rockspec_text

    before = _snapshot(project)
    dry = run_publish(config)
    assert dry.exit_code == EXIT_OK, dry.message
    assert dry.data is not None
    assert dry.data["luarocks_publishable"] is False
    targets = {item["name"]: item for item in dry.data["targets"]}
    assert targets["git"]["status"] == "planned"
    assert targets["luarocks"]["status"] == "blocked"
    assert all(command["target"] != "luarocks" for command in dry.data["commands"])
    assert any(d.code == "source_owner_placeholder" for d in dry.diagnostics)
    assert _snapshot(project) == before

    restricted = run_publish(config, target="luarocks")
    assert restricted.exit_code == EXIT_BUILD
    assert any(d.code == "publish_restricted" for d in restricted.diagnostics)
    assert _snapshot(project) == before

    # Replacing the OWNER placeholder removes that warning only; Git-only stays blocked.
    lux_path = project / "lux.toml"
    lux_text = lux_path.read_text(encoding="utf-8")
    assert "OWNER" in lux_text
    lux_path.write_text(lux_text.replace("OWNER", "acme"), encoding="utf-8")
    after_owner = _snapshot(project)
    dry_owner = run_publish(config)
    assert dry_owner.ok, dry_owner.message
    assert dry_owner.data is not None
    assert dry_owner.data["luarocks_publishable"] is False
    owner_targets = {item["name"]: item for item in dry_owner.data["targets"]}
    assert owner_targets["luarocks"]["status"] == "blocked"
    assert not any(d.code == "source_owner_placeholder" for d in dry_owner.diagnostics)
    restricted_owner = run_publish(config, target="luarocks")
    assert restricted_owner.exit_code == EXIT_BUILD
    assert any(d.code == "publish_restricted" for d in restricted_owner.diagnostics)
    assert _snapshot(project) == after_owner

    attempted = run_publish(config, execute=True, confirm=True)
    assert attempted.exit_code == EXIT_BUILD
    assert any(d.code == "publish_not_performed" for d in attempted.diagnostics)
    assert _snapshot(project) == after_owner
    assert not (project / ".agents" / "skills" / "nvim-forge").exists()
    assert not (project / ".claude" / "skills" / "nvim-forge").exists()
