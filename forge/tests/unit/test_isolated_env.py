from __future__ import annotations

import os
import tempfile
from pathlib import Path

from nvim_forge.workflows.isolated_env import create_isolated_env, discover_lux_paths


def _make_project(root: Path) -> Path:
    project = root / "demo.nvim"
    (project / "lua" / "demo").mkdir(parents=True)
    (project / "lux.toml").write_text(
        'package = "demo"\nversion = "0.1.0"\nlua = ">=5.1"\n\n[build]\ntype = "builtin"\n',
        encoding="utf-8",
    )
    lux = project / ".lux" / "5.1"
    # Runtime dependency
    dep = lux / "abc123-dkjson@2.11-1"
    (dep / "src").mkdir(parents=True)
    (dep / "lib").mkdir()
    # Project's own installed snapshot (must be skipped)
    own = lux / "def456-demo@0.1.0-1"
    (own / "src").mkdir(parents=True)
    # Test dependency nested under test_dependencies/5.1
    mini = lux / "test_dependencies" / "5.1" / "f00d-mini-nvim@v0.18.0-1"
    (mini / "src").mkdir(parents=True)
    return project


def test_discover_lux_paths_includes_deps_and_skips_project_copy(tmp_path: Path) -> None:
    project = _make_project(tmp_path)
    lua_patterns, c_patterns = discover_lux_paths(project)
    lua_text = "\n".join(lua_patterns)
    assert "dkjson" in lua_text
    assert "mini-nvim" in lua_text
    assert "def456-demo@" not in lua_text
    assert any(pattern.endswith("/?.lua") for pattern in lua_patterns)
    assert any(pattern.endswith("/?/init.lua") for pattern in lua_patterns)
    assert any("dkjson" in pattern and pattern.endswith("/?.so") for pattern in c_patterns)

    without_test, _ = discover_lux_paths(project, include_test_deps=False)
    assert "mini-nvim" not in "\n".join(without_test)


def test_create_isolated_env_layout_and_allowlist(tmp_path: Path, monkeypatch) -> None:
    project = _make_project(tmp_path)
    temp_root = tmp_path / "tempdir"
    temp_root.mkdir()
    monkeypatch.setattr(tempfile, "tempdir", str(temp_root))
    base_env = {
        "PATH": os.environ.get("PATH", ""),
        "SECRET_API_TOKEN": "must-not-appear",
        "LUA_INIT": "require('evil')",
        "HOME": "/home/someone",
    }
    isolated = create_isolated_env(project, base_env=base_env, keep=False)
    try:
        assert isolated.root.is_relative_to(temp_root)
        assert isolated.home == isolated.root / "home"
        assert isolated.env["HOME"] == str(isolated.home)
        assert isolated.env["XDG_CONFIG_HOME"] == str(isolated.xdg_config_home)
        assert isolated.env["XDG_DATA_HOME"] == str(isolated.xdg_data_home)
        assert isolated.env["XDG_STATE_HOME"] == str(isolated.xdg_state_home)
        assert isolated.env["XDG_CACHE_HOME"] == str(isolated.xdg_cache_home)
        assert isolated.env["TMPDIR"] == str(isolated.tmpdir)
        assert isolated.env["XDG_RUNTIME_DIR"] == str(isolated.runtime_dir)
        assert "SECRET_API_TOKEN" not in isolated.env
        assert "LUA_INIT" not in isolated.env
        assert isolated.env["HOME"] != base_env["HOME"]
        if os.name != "nt":
            assert isolated.rpc_address == str(isolated.runtime_dir / "nvim.sock")
        assert "dkjson" in isolated.env["LUA_PATH"]
        assert "mini-nvim" in isolated.env["LUA_PATH"]
        assert "def456-demo@" not in isolated.env["LUA_PATH"]
        assert isolated.env["LUA_PATH"].endswith(";;")
        assert "dkjson" in isolated.env["LUA_CPATH"]
        assert isolated.home.is_dir()
        assert isolated.runtime_dir.is_dir()
        data = isolated.to_dict()
        assert data["keep"] is False
        assert "SECRET_API_TOKEN" not in str(data)
    finally:
        root = isolated.root
        isolated.cleanup()
    assert not root.exists()


def test_keep_env_prevents_cleanup(tmp_path: Path, monkeypatch) -> None:
    project = _make_project(tmp_path)
    temp_root = tmp_path / "tempdir"
    temp_root.mkdir()
    monkeypatch.setattr(tempfile, "tempdir", str(temp_root))
    isolated = create_isolated_env(
        project, base_env={"PATH": os.environ.get("PATH", "")}, keep=True
    )
    try:
        assert isolated.root.exists()
        assert isolated.to_dict()["keep"] is True
    finally:
        root = isolated.root
        isolated.cleanup()
    assert root.exists()
    import shutil

    shutil.rmtree(root, ignore_errors=True)
