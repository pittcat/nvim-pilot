from __future__ import annotations

import hashlib
import io
import platform
import sys
import tarfile
from pathlib import Path

import pytest

from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.errors import (
    EXIT_OK,
    EnvironmentProblemError,
    ProjectExistsError,
    UsageError,
)
from nvim_forge.workflows import bootstrap


def _config(tmp_path: Path) -> AppConfig:
    return AppConfig(
        cwd=tmp_path,
        env={"PATH": "", "HOME": str(tmp_path / "home")},
        tools=ToolPaths(),
    )


def _tar_bytes(files: dict[str, bytes]) -> bytes:
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz") as tar:
        for name, data in files.items():
            info = tarfile.TarInfo(name=name)
            info.size = len(data)
            info.mode = 0o755
            tar.addfile(info, io.BytesIO(data))
    return buffer.getvalue()


def test_bootstrap_dry_run_plan_writes_nothing(tmp_path: Path) -> None:
    result = bootstrap.run_bootstrap(_config(tmp_path))
    assert result.exit_code == EXIT_OK
    assert result.data is not None
    assert result.data["dry_run"] is True
    assert result.data["executed"] is False
    tools = {item["name"]: item for item in result.data["tools"]}
    assert tools["lx"]["status"] == "missing"
    assert tools["lx"]["required"] is True
    asset = bootstrap._lx_asset(platform.machine())
    assert asset is not None
    assert tools["lx"]["url"] == f"{bootstrap.LUX_RELEASE_BASE}/{asset[0]}"
    assert tools["lx"]["sha256"] == asset[1]
    assert tools["nvim"]["installable"] is False
    assert tools["stylua"]["required"] is False
    assert tools["nvim-pilot"]["status"] == "missing"
    assert "missing:" in (result.message or "")
    assert list(tmp_path.iterdir()) == []


def test_bootstrap_execute_requires_explicit_tool(tmp_path: Path) -> None:
    with pytest.raises(UsageError):
        bootstrap.run_bootstrap(_config(tmp_path), dry_run=False, execute=True)
    with pytest.raises(UsageError):
        bootstrap.run_bootstrap(_config(tmp_path), dry_run=False, execute=True, tools=["lx"])
    with pytest.raises(UsageError):
        bootstrap.run_bootstrap(
            _config(tmp_path),
            dry_run=False,
            execute=True,
            tools=["unknown"],
            target_dir=tmp_path / "tools",
        )
    with pytest.raises(UsageError):
        bootstrap.run_bootstrap(_config(tmp_path), dry_run=True, execute=True, tools=["lx"])


def test_bootstrap_execute_rejects_unimplemented_tool(tmp_path: Path) -> None:
    with pytest.raises(EnvironmentProblemError):
        bootstrap.run_bootstrap(
            _config(tmp_path),
            dry_run=False,
            execute=True,
            tools=["nvim"],
            target_dir=tmp_path / "tools",
        )


def test_bootstrap_execute_checksum_mismatch_installs_nothing(tmp_path: Path) -> None:
    target = tmp_path / "tools"

    def bad_fetcher(url: str, dest: Path) -> None:
        dest.write_bytes(b"not the real archive")

    with pytest.raises(EnvironmentProblemError) as excinfo:
        bootstrap.run_bootstrap(
            _config(tmp_path),
            dry_run=False,
            execute=True,
            tools=["lx"],
            target_dir=target,
            fetcher=bad_fetcher,
        )
    assert "checksum mismatch" in str(excinfo.value)
    assert not (target / "lx").exists()


def test_bootstrap_execute_offline_gives_manual_hint(tmp_path: Path) -> None:
    target = tmp_path / "tools"

    def offline_fetcher(url: str, dest: Path) -> None:
        raise OSError("network unreachable")

    with pytest.raises(EnvironmentProblemError) as excinfo:
        bootstrap.run_bootstrap(
            _config(tmp_path),
            dry_run=False,
            execute=True,
            tools=["lx"],
            target_dir=target,
            fetcher=offline_fetcher,
        )
    assert excinfo.value.hint and "PATH" in excinfo.value.hint
    assert not (target / "lx").exists()


@pytest.mark.skipif(
    not (sys.platform.startswith("linux") and platform.machine().lower() in {"x86_64", "amd64"}),
    reason="pinned checksum fixture targets linux x86_64 lx asset",
)
def test_bootstrap_execute_verified_archive_installs_lx(tmp_path: Path, monkeypatch) -> None:
    archive_bytes = _tar_bytes({"lx": b"#!/bin/sh\necho lx-ok\n"})
    digest = hashlib.sha256(archive_bytes).hexdigest()
    monkeypatch.setattr(bootstrap, "LUX_ARCHIVE_SHA256", digest)
    target = tmp_path / "tools dir"

    def good_fetcher(url: str, dest: Path) -> None:
        assert url.startswith("https://")
        dest.write_bytes(archive_bytes)

    result = bootstrap.run_bootstrap(
        _config(tmp_path),
        dry_run=False,
        execute=True,
        tools=["lx"],
        target_dir=target,
        fetcher=good_fetcher,
    )
    assert result.exit_code == EXIT_OK
    assert result.data is not None
    assert result.data["executed"] is True
    installed = result.data["installed"][0]
    assert installed["installed"] is True
    assert installed["path_modified"] is False
    binary = target / "lx"
    assert binary.is_file()
    assert binary.read_text(encoding="utf-8") == "#!/bin/sh\necho lx-ok\n"
    assert binary.stat().st_mode & 0o111


@pytest.mark.skipif(
    not (sys.platform.startswith("linux") and platform.machine().lower() in {"x86_64", "amd64"}),
    reason="pinned checksum fixture targets linux x86_64 lx asset",
)
def test_bootstrap_execute_refuses_overwrite(tmp_path: Path, monkeypatch) -> None:
    archive_bytes = _tar_bytes({"lx": b"binary"})
    digest = hashlib.sha256(archive_bytes).hexdigest()
    monkeypatch.setattr(bootstrap, "LUX_ARCHIVE_SHA256", digest)
    target = tmp_path / "tools"
    target.mkdir()
    (target / "lx").write_text("existing", encoding="utf-8")

    def good_fetcher(url: str, dest: Path) -> None:
        dest.write_bytes(archive_bytes)

    with pytest.raises(ProjectExistsError):
        bootstrap.run_bootstrap(
            _config(tmp_path),
            dry_run=False,
            execute=True,
            tools=["lx"],
            target_dir=target,
            fetcher=good_fetcher,
        )
    assert (target / "lx").read_text(encoding="utf-8") == "existing"


def test_bootstrap_rejects_non_https_download(tmp_path: Path) -> None:
    with pytest.raises(ValueError, match="https"):
        bootstrap._download_file("http://example.com/file.tar.gz", tmp_path / "file")


def test_bootstrap_plan_with_present_tools_marks_present(tmp_path: Path) -> None:
    config = AppConfig(
        cwd=tmp_path,
        env={"PATH": "/usr/bin"},
        tools=ToolPaths(nvim=sys.executable, lx=sys.executable, git=sys.executable),
    )
    result = bootstrap.run_bootstrap(config)
    assert result.data is not None
    tools = {item["name"]: item for item in result.data["tools"]}
    assert tools["nvim"]["status"] == "present"
    assert tools["lx"]["status"] == "present"
