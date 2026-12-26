"""Pinned plugin-manager and morph.nvim fixtures for real verification tests."""

from __future__ import annotations

import hashlib
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

LAZY_REPO = "https://github.com/folke/lazy.nvim.git"
LAZY_REV = "306a05526ada86a7b30af95c5cc81ffba93fef97"
PLUG_REPO = "https://github.com/junegunn/vim-plug.git"
PLUG_REV = "4c4e56b5f7384369927a075804b6a17de7644edd"
PLUG_SHA256 = "f2e856512c982063d0f4353744a29208e98fc622a474209e3a022969c974654a"
MORPH_REPO = "https://github.com/jrop/morph.nvim.git"
MORPH_REV = "3d3d5ca1dfa52f3bad8cb90c18eb1c2c6baca6ba"
MORPH_TAG = "v0.2.4"

CACHE_ROOT = Path(tempfile.gettempdir()) / "nvim-forge-test-verify-assets-v1"


def _git_env() -> dict[str, str]:
    env = dict(os.environ)
    env["GIT_TERMINAL_PROMPT"] = "0"
    return env


def _git(
    *args: str, cwd: Path | None = None, timeout: float = 120.0
) -> subprocess.CompletedProcess[str]:
    git = shutil.which("git")
    if not git:
        raise RuntimeError("required real tool not available on PATH: git")
    return subprocess.run(
        [git, *args],
        cwd=cwd,
        env=_git_env(),
        capture_output=True,
        text=True,
        timeout=timeout,
        check=False,
    )


def _repo_rev(repo: Path) -> str | None:
    if not (repo / ".git").exists():
        return None
    result = _git("-C", str(repo), "rev-parse", "HEAD")
    if result.returncode != 0:
        return None
    return result.stdout.strip()


def _ensure_repo(name: str, url: str, rev: str, cache_root: Path) -> Path:
    repo = cache_root / name
    if _repo_rev(repo) == rev:
        return repo
    if repo.exists():
        shutil.rmtree(repo)
    repo.mkdir(parents=True)
    fetch = _git("-C", str(repo), "init", "-q")
    if fetch.returncode != 0:
        raise RuntimeError(f"git init failed for {name}: {fetch.stderr}")
    add_remote = _git("-C", str(repo), "remote", "add", "origin", url)
    if add_remote.returncode != 0:
        raise RuntimeError(f"git remote add failed for {name}: {add_remote.stderr}")
    fetched = _git("-C", str(repo), "fetch", "-q", "--depth", "1", "origin", rev)
    if fetched.returncode != 0:
        shutil.rmtree(repo, ignore_errors=True)
        raise RuntimeError(f"failed to fetch {url} @ {rev}: {fetched.stderr[-500:]}")
    checkout = _git("-C", str(repo), "checkout", "-q", "FETCH_HEAD")
    if checkout.returncode != 0:
        shutil.rmtree(repo, ignore_errors=True)
        raise RuntimeError(f"failed to checkout {url} @ {rev}: {checkout.stderr[-500:]}")
    if _repo_rev(repo) != rev:
        raise RuntimeError(f"unexpected revision after checkout for {name}")
    return repo


def ensure_verify_assets(cache_root: Path | None = None) -> dict[str, Path]:
    """Return explicit paths to pinned manager/dependency assets.

    Environment overrides (NVIM_FORGE_TEST_LAZY_PATH, _PLUG_PATH, _MORPH_PATH)
    let CI provide preinstalled fixtures; otherwise pinned repositories are
    fetched into a shared temporary cache and verified by commit (and the
    plug.vim SHA-256 recorded in docs/compatibility/tools.md).
    """
    root = cache_root or CACHE_ROOT
    root.mkdir(parents=True, exist_ok=True)

    lazy_override = os.environ.get("NVIM_FORGE_TEST_LAZY_PATH")
    if lazy_override:
        lazy_path = Path(lazy_override).resolve()
        if not (lazy_path / "lua" / "lazy" / "init.lua").is_file():
            raise RuntimeError(f"NVIM_FORGE_TEST_LAZY_PATH is invalid: {lazy_path}")
    else:
        lazy_path = _ensure_repo("lazy.nvim", LAZY_REPO, LAZY_REV, root)

    plug_override = os.environ.get("NVIM_FORGE_TEST_PLUG_PATH")
    if plug_override:
        plug_path = Path(plug_override).resolve()
        if plug_path.name != "plug.vim" or not plug_path.is_file():
            raise RuntimeError(f"NVIM_FORGE_TEST_PLUG_PATH is invalid: {plug_path}")
    else:
        plug_repo = _ensure_repo("vim-plug", PLUG_REPO, PLUG_REV, root)
        plug_path = plug_repo / "plug.vim"
        digest = hashlib.sha256(plug_path.read_bytes()).hexdigest()
        if digest != PLUG_SHA256:
            raise RuntimeError(f"plug.vim checksum mismatch: expected {PLUG_SHA256}, got {digest}")

    morph_override = os.environ.get("NVIM_FORGE_TEST_MORPH_PATH")
    if morph_override:
        morph_path = Path(morph_override).resolve()
        if not (morph_path / "lua" / "morph.lua").is_file():
            raise RuntimeError(f"NVIM_FORGE_TEST_MORPH_PATH is invalid: {morph_path}")
    else:
        morph_path = _ensure_repo("morph.nvim", MORPH_REPO, MORPH_REV, root)
        if not (morph_path / "lua" / "morph.lua").is_file():
            raise RuntimeError("morph.nvim fixture is missing lua/morph.lua")

    return {
        "lazy_path": lazy_path,
        "plug_path": plug_path,
        "morph_path": morph_path,
    }
