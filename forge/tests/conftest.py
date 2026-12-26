"""Shared test fixtures: local smart-HTTP git mirrors for reliable Lux sync."""

from __future__ import annotations

import contextlib
import tempfile
from collections.abc import Generator, Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import Any, cast

import pytest

from nvim_forge.adapters import LuxAdapter
from tests.support.git_http import GitHttpServer, ensure_bare_repo

MIRROR_TAGS = {
    "mini.nvim": ("https://github.com/echasnovski/mini.nvim.git", ["v0.18.0"]),
    "morph.nvim": ("https://github.com/jrop/morph.nvim.git", ["v0.2.4"]),
}


@contextlib.contextmanager
def _mirror_lock(root: Path) -> Generator[None, None, None]:
    lock_path = root / ".mirror.lock"
    try:
        import fcntl
    except ImportError:  # pragma: no cover - non-POSIX fallback
        yield
        return
    with open(lock_path, "a+", encoding="utf-8") as handle:
        fcntl.flock(handle.fileno(), fcntl.LOCK_EX)
        try:
            yield
        finally:
            fcntl.flock(handle.fileno(), fcntl.LOCK_UN)


def _mirror_repo_ready(repo: Path, tags: list[str]) -> bool:
    if not (repo / "HEAD").is_file() or (repo / "shallow").exists():
        return False
    packed = repo / "packed-refs"
    packed_text = packed.read_text(encoding="utf-8") if packed.is_file() else ""
    return all(
        (repo / "refs" / "tags" / tag).is_file() or f"refs/tags/{tag}" in packed_text
        for tag in tags
    )


def _prepare_mirror_root() -> Path:
    root = Path(tempfile.gettempdir()) / "nvim-forge-test-git-mirrors-v2"
    root.mkdir(parents=True, exist_ok=True)
    with _mirror_lock(root):
        for name, (url, tags) in MIRROR_TAGS.items():
            repo = root / name
            if _mirror_repo_ready(repo, tags):
                continue
            ensure_bare_repo(root, name, url, tags)
    return root


@dataclass(frozen=True)
class MirrorInfo:
    root: Path
    base_url: str

    def gitconfig_text(self) -> str:
        lines = ["# nvim-forge-test-mirror"]
        for name, (url, _tags) in MIRROR_TAGS.items():
            lines.append(f'[url "{self.base_url}/{name}"]')
            lines.append(f"    insteadOf = {url}")
        return "\n".join(lines) + "\n"

    def write_gitconfig(self, home: Path) -> None:
        home.mkdir(parents=True, exist_ok=True)
        gitconfig = home / ".gitconfig"
        marker = "# nvim-forge-test-mirror"
        existing = gitconfig.read_text(encoding="utf-8") if gitconfig.is_file() else ""
        if marker in existing:
            return
        lines = [existing.rstrip("\n")] if existing.strip() else []
        lines.append(self.gitconfig_text().rstrip("\n"))
        gitconfig.write_text("\n".join(lines) + "\n", encoding="utf-8")


@pytest.fixture(scope="session")
def _lux_git_mirrors_session() -> object:
    """Redirect Lux git fetches for pinned upstream deps to a local full mirror.

    The mirror is populated once via the git CLI from the real upstream tags and
    served over local smart HTTP, avoiding flaky libgit2 network behavior while
    exercising real `lx sync` resolution, lockfile and tree installation.
    """
    try:
        root = _prepare_mirror_root()
        server = GitHttpServer(root).start()
    except Exception as exc:  # pragma: no cover - fallback to direct network
        print(f"warning: local git mirror unavailable: {exc}")
        yield None
        return
    info = MirrorInfo(root=root, base_url=server.base_url)

    original = LuxAdapter.sandbox_env

    def patched_sandbox_env(
        sandbox_root: Path,
        *,
        base: Mapping[str, str] | None = None,
        include_proxy: bool = True,
    ) -> dict[str, str]:
        env = original(sandbox_root, base=base, include_proxy=include_proxy)
        home = Path(env.get("HOME") or (Path(sandbox_root) / "home"))
        info.write_gitconfig(home)
        for key in ("NO_PROXY", "no_proxy"):
            if env.get(key) is not None:
                parts = [item.strip() for item in env[key].split(",") if item.strip()]
                for host in ("127.0.0.1", "localhost"):
                    if host not in parts:
                        parts.append(host)
                env[key] = ",".join(parts)
        return env

    cast(Any, LuxAdapter).sandbox_env = staticmethod(patched_sandbox_env)
    try:
        yield info
    finally:
        cast(Any, LuxAdapter).sandbox_env = original
        server.stop()


@pytest.fixture(scope="session")
def lux_git_mirrors(_lux_git_mirrors_session: object) -> object:
    return _lux_git_mirrors_session


@pytest.fixture(scope="session")
def verify_assets() -> dict[str, Path]:
    from tests.support.verify_assets import ensure_verify_assets

    return ensure_verify_assets()


@pytest.fixture(autouse=True)
def _enable_lux_mirror_for_real_tools(
    request: pytest.FixtureRequest,
) -> Generator[None, None, None]:
    """Only initialize the network-backed mirror for real-tool/network tests."""
    if request.node.get_closest_marker("real_tools") or request.node.get_closest_marker("network"):
        request.getfixturevalue("_lux_git_mirrors_session")
    yield
