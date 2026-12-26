"""Shared helpers for native and Forge plugin-manager verification tests."""

from __future__ import annotations

import json
import os
import shutil
import subprocess
from pathlib import Path
from typing import Any

import pytest

from nvim_forge.adapters import CommandRunner, minimal_env
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.workflows.scaffold import run_new


def require_tool(name: str) -> str:
    found = shutil.which(name)
    if not found:
        pytest.skip(f"required real tool not available on PATH: {name}")
    return found


def resolve_real_nvim(nvim: str | None = None) -> str:
    """Resolve wrapper shims (for example bob) to the real Neovim binary.

    Tests run with an isolated HOME; a version-manager shim can otherwise fail
    before Neovim starts because its state file lives under the real HOME.
    """
    executable = nvim or require_tool("nvim")
    probe = subprocess.run(
        [
            executable,
            "--headless",
            "-u",
            "NONE",
            "-i",
            "NONE",
            "-c",
            "lua io.stdout:write(vim.v.progpath)",
            "-c",
            "qa!",
        ],
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    candidate = Path(probe.stdout.strip())
    if probe.returncode == 0 and candidate.is_file():
        return str(candidate)
    return executable


def make_config(
    cwd: Path,
    *,
    nvim: str,
    git: str | None = None,
    env: dict[str, str] | None = None,
) -> AppConfig:
    base_env = minimal_env(dict(os.environ))
    if env:
        base_env.update(env)
    return AppConfig(
        cwd=cwd,
        env=base_env,
        tools=ToolPaths(nvim=nvim, git=git or shutil.which("git"), lx=None, nvim_pilot=None),
    )


def generate_project(
    base: Path,
    template: str,
    name: str,
    *,
    nvim: str,
    git: str | None = None,
    commit: bool = False,
    env: dict[str, str] | None = None,
) -> Path:
    base.mkdir(parents=True, exist_ok=True)
    created = run_new(
        make_config(base, nvim=nvim, git=git, env=env),
        name=name,
        template=template,
        path=base,
        no_mcp=True,
    )
    assert created.ok, created.message
    project = base / name
    if commit:
        return_sha = commit_all(project, git or require_tool("git"))
        assert return_sha
    return project


def commit_all(project: Path, git: str, message: str = "verify candidate") -> str:
    for args in (
        ["init", "-q"],
        ["add", "-A"],
        [
            "-c",
            "user.name=Forge Verify",
            "-c",
            "user.email=verify@example.invalid",
            "commit",
            "-qm",
            message,
        ],
        ["rev-parse", "HEAD"],
    ):
        result = CommandRunner().run(
            [git, *args],
            cwd=project,
            env=minimal_env(dict(os.environ)),
            timeout=60,
        )
        assert result.ok, result.stderr
    return (
        CommandRunner()
        .run(
            [git, "rev-parse", "HEAD"],
            cwd=project,
            env=minimal_env(dict(os.environ)),
            timeout=30,
        )
        .stdout.strip()
    )


def git_head(project: Path, git: str) -> str:
    result = CommandRunner().run(
        [git, "rev-parse", "HEAD"],
        cwd=project,
        env=minimal_env(dict(os.environ)),
        timeout=30,
    )
    assert result.ok, result.stderr
    return result.stdout.strip()


def make_consumer_bin(tmp_path: Path, nvim: str, git: str) -> Path:
    """Build a PATH that exposes only Neovim, Git and basic system utilities.

    No Python, uv, nvim-forge, Lux or nvim-pilot are exposed. Basic POSIX tools
    (sed, rm, basename, ...) are included because git submodule and vim-plug
    invoke them through the shell during clone/cleanup.
    """
    bin_dir = tmp_path / "consumer-bin"
    bin_dir.mkdir(parents=True, exist_ok=True)
    extras = (
        "rm",
        "sh",
        "basename",
        "sed",
        "uname",
        "dirname",
        "expr",
        "tr",
        "cat",
        "chmod",
        "mkdir",
        "cp",
        "mv",
        "ls",
    )
    sources = [nvim, git]
    for name in extras:
        found = shutil.which(name)
        if found:
            sources.append(found)
    forbidden = {"python", "python3", "uv", "nvim-forge", "lx", "nvim-pilot"}
    for tool in sources:
        name = Path(tool).name
        if name in forbidden:
            continue
        target = bin_dir / name
        if not target.exists():
            target.symlink_to(tool)
    return bin_dir


def make_user_home(tmp_path: Path, name: str = "user-home") -> Path:
    home = tmp_path / name
    for sub in (".config/nvim", ".local/share/nvim/site", ".cache", ".local/state"):
        (home / sub).mkdir(parents=True, exist_ok=True)
    return home


def native_env(*, bin_dir: Path, home: Path, tmpdir: Path, extra: dict[str, str] | None = None):
    tmpdir.mkdir(parents=True, exist_ok=True)
    env = {
        "PATH": str(bin_dir),
        "HOME": str(home),
        "TMPDIR": str(tmpdir),
        "LANG": "C.UTF-8",
        "LC_ALL": "C.UTF-8",
        "TERM": "dumb",
        "NO_COLOR": "1",
    }
    if extra:
        env.update(extra)
    return env


def run_native(
    project: Path,
    args: list[str],
    *,
    nvim: str,
    bin_dir: Path,
    home: Path,
    tmpdir: Path,
    extra_env: dict[str, str] | None = None,
    timeout: float = 240.0,
) -> subprocess.CompletedProcess[str]:
    env = native_env(bin_dir=bin_dir, home=home, tmpdir=tmpdir, extra=extra_env)
    return subprocess.run(
        [nvim, "-l", "scripts/verify.lua", *args],
        cwd=project,
        env=env,
        capture_output=True,
        text=True,
        timeout=timeout,
        check=False,
    )


def parse_single_json(stdout: str) -> dict[str, Any]:
    stripped = stdout.strip()
    assert stripped, "expected one JSON object on stdout"
    payload = json.loads(stripped)
    assert isinstance(payload, dict)
    return payload


def manager_map(report: dict[str, Any]) -> dict[str, dict[str, Any]]:
    return {item["manager"]: item for item in report["managers"]}


def stage_map(manager_result: dict[str, Any]) -> dict[str, dict[str, Any]]:
    return {item["name"]: item for item in manager_result["stages"]}


def manager_args(assets: dict[str, Path], *, manager: str = "all") -> list[str]:
    args = ["--manager", manager]
    if manager in {"lazy", "all"}:
        args += ["--lazy-path", str(assets["lazy_path"])]
    if manager in {"vim-plug", "all"}:
        args += ["--plug-path", str(assets["plug_path"])]
    return args


def tree_hashes(root: Path, *, skip_dirs: set[str] | None = None) -> dict[str, str]:
    import hashlib

    skip = skip_dirs or {".git", ".lux"}
    result: dict[str, str] = {}
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(name for name in dirnames if name not in skip)
        for name in sorted(filenames):
            path = Path(dirpath) / name
            if path.is_symlink():
                result[path.relative_to(root).as_posix()] = "symlink:" + os.readlink(path)
                continue
            result[path.relative_to(root).as_posix()] = hashlib.sha256(
                path.read_bytes()
            ).hexdigest()
    return result


def verify_temp_roots(tmpdir: Path) -> list[Path]:
    if not tmpdir.is_dir():
        return []
    return sorted(tmpdir.glob("nvim-forge-verify-*"))


def make_tls_cert(tmp_path: Path) -> tuple[Path, Path]:
    openssl = shutil.which("openssl")
    if not openssl:
        pytest.skip("openssl is required for the local trusted HTTPS fixture")
    cert = tmp_path / "tls-cert.pem"
    key = tmp_path / "tls-key.pem"
    result = CommandRunner().run(
        [
            openssl,
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-keyout",
            str(key),
            "-out",
            str(cert),
            "-days",
            "1",
            "-subj",
            "/CN=127.0.0.1",
            "-addext",
            "subjectAltName=IP:127.0.0.1",
        ],
        env=minimal_env(dict(os.environ)),
        timeout=60,
    )
    if not result.ok or not cert.is_file() or not key.is_file():
        raise RuntimeError(f"failed to generate local TLS certificate: {result.summary()}")
    return cert, key


def bare_repo_from_project(project: Path, git: str, mirror_root: Path) -> Path:
    mirror_root.mkdir(parents=True, exist_ok=True)
    repo = mirror_root / "project.git"
    result = CommandRunner().run(
        [git, "clone", "--bare", "--quiet", str(project), str(repo)],
        env=minimal_env(dict(os.environ)),
        timeout=60,
    )
    assert result.ok, result.stderr
    return repo
