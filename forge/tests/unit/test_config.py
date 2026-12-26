from __future__ import annotations

from pathlib import Path

from nvim_forge.config import AppConfig, ToolPaths, resolve_executable


def test_resolve_executable_precedence(tmp_path: Path, monkeypatch) -> None:
    fake = tmp_path / "fake-tool"
    fake.write_text("#!/bin/sh\n", encoding="utf-8")
    fake.chmod(0o755)
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    other = bin_dir / "other-tool"
    other.write_text("#!/bin/sh\n", encoding="utf-8")
    other.chmod(0o755)

    env = {"PATH": str(bin_dir), "NVIM_FORGE_LX": str(fake)}
    assert (
        resolve_executable(
            explicit="/custom/lx", env_var="NVIM_FORGE_LX", default="other-tool", env=env
        )
        == "/custom/lx"
    )
    assert resolve_executable(env_var="NVIM_FORGE_LX", default="other-tool", env=env) == str(fake)
    assert resolve_executable(env_var="NVIM_FORGE_MISSING", default="other-tool", env=env) == str(
        other
    )
    assert resolve_executable(env_var="NVIM_FORGE_MISSING", default="absent", env=env) is None


def test_app_config_from_environment_keeps_env_untouched(tmp_path: Path, monkeypatch) -> None:
    monkeypatch.setenv("PATH", "")
    monkeypatch.setenv("NVIM_FORGE_NVIM", str(tmp_path / "nvim"))
    monkeypatch.setenv("NVIM_FORGE_LX", str(tmp_path / "lx"))
    config = AppConfig.from_environment(cwd=tmp_path)
    assert config.cwd == tmp_path.resolve()
    assert config.tools == ToolPaths(
        nvim=str(tmp_path / "nvim"),
        lx=str(tmp_path / "lx"),
        git=None,
        nvim_pilot=None,
    )
    assert config.env["NVIM_FORGE_NVIM"] == str(tmp_path / "nvim")
