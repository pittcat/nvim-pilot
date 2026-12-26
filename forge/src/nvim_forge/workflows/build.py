"""Build workflow: validate a plugin project and emit dist/ release artifacts."""

from __future__ import annotations

import gzip
import hashlib
import io
import json
import os
import re
import shutil
import tarfile
import tempfile
import tomllib
from dataclasses import dataclass, field, replace
from pathlib import Path
from typing import Any, NoReturn

from nvim_forge.adapters import (
    CommandRunner,
    GitAdapter,
    LuxAdapter,
    NeovimAdapter,
    minimal_env,
)
from nvim_forge.config import AppConfig
from nvim_forge.errors import (
    EXIT_BUILD,
    EXIT_ENVIRONMENT,
    EXIT_OK,
    EXIT_TEST,
    EnvironmentProblemError,
    UsageError,
)
from nvim_forge.paths import safe_join
from nvim_forge.result import DiagnosticLevel, Result
from nvim_forge.workflows.checks import run_check
from nvim_forge.workflows.isolated_env import create_isolated_env, resolve_project_root
from nvim_forge.workflows.release_artifacts import (
    ARTIFACT_MANIFEST_SCHEMA,
    DistTransactionError,
    normalize_rockspec,
    validate_rockspec_text,
    write_dist_artifacts,
)
from nvim_forge.workflows.release_source import (
    ReleaseSource,
    ReleaseSourceError,
    build_commit_source_archive,
    materialize_snapshot,
    resolve_release_source,
    revalidate_release_source,
)
from nvim_forge.workflows.sync import (
    SUPPORTED_LUA_VERSIONS,
    load_lock_json,
    lock_sha256,
    sync_project,
    validate_lux_paths,
)
from nvim_forge.workflows.test_runner import run_test
from nvim_forge.workflows.verify import run_verify

DEFAULT_SOURCE_MTIME = 1704067200
VERSION_RE = re.compile(r"^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z][0-9A-Za-z.-]*)?$")
PACKAGE_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]*$")
LUA_VERSIONS = SUPPORTED_LUA_VERSIONS


class _BuildStop(Exception):
    """Internal control flow carrying a documented build failure."""

    def __init__(self, code: str, message: str, *, exit_code: int = EXIT_BUILD) -> None:
        super().__init__(message)
        self.code = code
        self.message = message
        self.exit_code = exit_code


def release_tag_candidates(version: str) -> list[str]:
    return [f"v{version}", str(version)]


def resolve_existing_release_tag(adapter: Any, root: Path, version: str) -> tuple[str, bool]:
    """Return (tag_name, exists), preferring vX.Y.Z then X.Y.Z."""
    candidates = release_tag_candidates(version)
    for candidate in candidates:
        if adapter.tag_exists(root, candidate):
            return candidate, True
    return candidates[0], False


@dataclass
class _BuildRun:
    config: AppConfig
    root: Path
    requested_version: str | None
    lua_version: str
    run_sync: bool
    run_tests: bool
    run_check: bool
    verify_install: bool
    force: bool
    release: bool = False
    release_source: ReleaseSource | None = None
    source_mode: str = "worktree"
    verification: dict[str, Any] | None = None
    state: dict[str, Any] = field(default_factory=dict)
    stages: list[dict[str, Any]] = field(default_factory=list)
    problems: list[str] = field(default_factory=list)
    warnings: list[dict[str, str]] = field(default_factory=list)
    restrictions: list[str] = field(default_factory=list)
    diagnostics: list[tuple[DiagnosticLevel, str, str]] = field(default_factory=list)
    manifest: dict[str, Any] = field(default_factory=dict)
    package: str | None = None
    version: str | None = None
    rock_version: str | None = None
    modules: dict[str, str] = field(default_factory=dict)
    tag: str | None = None
    commit_sha: str | None = None
    publishable: bool = True
    artifacts: list[dict[str, Any]] = field(default_factory=list)
    isolated: Any = None
    lux_env: dict[str, str] = field(default_factory=dict)
    preexisting_rockspec: bytes | None = None
    preexisting_rockspec_existed: bool = False
    rockspec_touched: bool = False

    # -- helpers ---------------------------------------------------------

    def add_warning(self, code: str, message: str) -> None:
        self.warnings.append({"code": code, "message": message})
        self.diagnostics.append(("warning", code, message))

    def fail(self, code: str, message: str, *, exit_code: int = EXIT_BUILD) -> NoReturn:
        self.problems.append(message)
        self.diagnostics.append(("error", code, message))
        raise _BuildStop(code, message, exit_code=exit_code)

    def stage(self, stage_name: str, status: str, **extra: Any) -> None:
        entry: dict[str, Any] = {"name": stage_name, "status": status}
        entry.update(extra)
        self.stages.append(entry)

    def base_data(self) -> dict[str, Any]:
        return {
            "stage": "build",
            "project_root": str(self.root),
            "project_name": self.root.name,
            "package": self.package,
            "version": self.version,
            "rock_version": self.rock_version,
            "lua_version": self.lua_version,
            "lux_manifest": {
                "package": self.manifest.get("package"),
                "version": self.manifest.get("version"),
                "lua": self.manifest.get("lua"),
                "license": (self.manifest.get("description") or {}).get("license"),
            },
            "stages": self.stages,
            "problems": self.problems,
            "warnings": self.warnings,
            "artifacts": self.artifacts,
            "restrictions": self.restrictions,
            "luarocks_publishable": self.publishable,
            "source_tag": self.tag,
            "source_mode": self.source_mode,
            "source_commit": self.commit_sha,
            "commit_sha": self.commit_sha,
            "lock_sha256": self.state.get("lock_sha256"),
            "verification": self.verification,
            "release": self.release,
            "manifest_path": self.state.get("manifest_path"),
            "manifest_sha256": self.state.get("manifest_sha256"),
        }

    def finish(
        self, exit_code: int = EXIT_OK, message: str | None = None
    ) -> Result[dict[str, Any]]:
        result = Result(data=self.base_data(), exit_code=exit_code, message=message)
        for level, code, text in self.diagnostics:
            result.add_diagnostic(level, code, text)
        return result

    # -- stages ----------------------------------------------------------

    def load_manifest(self) -> None:
        lux_path = self.root / "lux.toml"
        if not lux_path.is_file() or lux_path.is_symlink():
            self.stage("validate", "failed", detail="lux.toml is missing")
            self.fail("build_validation", "lux.toml is missing")
        try:
            self.manifest = tomllib.loads(lux_path.read_text(encoding="utf-8"))
        except (OSError, tomllib.TOMLDecodeError) as exc:
            self.stage("validate", "failed", detail=f"lux.toml invalid: {exc}")
            self.fail("build_validation", f"lux.toml is invalid: {exc}")

        package = self.manifest.get("package")
        if not isinstance(package, str) or not PACKAGE_RE.match(package):
            self.stage("validate", "failed", detail="invalid or missing package name")
            self.fail(
                "build_validation",
                "lux.toml package must match [A-Za-z0-9][A-Za-z0-9._-]*",
            )
        self.package = package

        manifest_version = self.manifest.get("version")
        if not isinstance(manifest_version, str) or not manifest_version:
            self.stage("validate", "failed", detail="missing version in lux.toml")
            self.fail("build_validation", "lux.toml version is missing")
        release_version: str = self.requested_version or str(manifest_version)
        if not VERSION_RE.fullmatch(release_version):
            self.stage("validate", "failed", detail=f"invalid release version {release_version!r}")
            self.fail(
                "build_validation",
                f"release version {release_version!r} must be a concrete "
                "release version like 0.1.0",
            )
        self.version = release_version
        self.rock_version = f"{release_version}-1"

        lua_constraint = self.manifest.get("lua")
        if not isinstance(lua_constraint, str) or not lua_constraint.strip():
            self.stage("validate", "failed", detail="missing lua constraint in lux.toml")
            self.fail("build_validation", "lux.toml lua constraint is missing")

        source = self.manifest.get("source")
        if not isinstance(source, dict) or not isinstance(source.get("url"), str):
            self.stage("validate", "failed", detail="missing [source].url in lux.toml")
            self.fail("build_validation", "lux.toml [source].url is required for rockspec builds")

        build = self.manifest.get("build")
        if not isinstance(build, dict) or not isinstance(build.get("type"), str):
            self.stage("validate", "failed", detail="missing [build] in lux.toml")
            self.fail("build_validation", "lux.toml [build] table with a type is required")
        assert isinstance(build, dict)
        if build.get("type") != "builtin":
            self.fail(
                "build_validation",
                f"unsupported Lux build type {build.get('type')!r}; expected 'builtin'",
            )
        modules = build.get("modules")
        if not isinstance(modules, dict) or not modules:
            self.stage("validate", "failed", detail="[build.modules] is missing or empty")
            self.fail("build_validation", "lux.toml [build.modules] must list runtime modules")

        for module_name, rel_path in sorted(modules.items()):
            if not isinstance(module_name, str) or not isinstance(rel_path, str):
                self.fail("build_validation", "lux.toml [build.modules] entries must be strings")
            if not rel_path.endswith(".lua") or not rel_path.startswith("lua/"):
                self.fail(
                    "build_module_invalid",
                    f"module {module_name!r} must map to a lua/**.lua path (got {rel_path!r})",
                )
            try:
                module_file = safe_join(self.root, rel_path)
            except Exception as exc:
                self.fail("build_module_invalid", f"module {module_name!r}: {exc}")
            if not module_file.is_file():
                self.fail(
                    "build_module_missing",
                    f"module {module_name!r} points to missing file {rel_path}",
                )
            self.modules[str(module_name)] = rel_path

        if self.requested_version and self.requested_version != manifest_version:
            self.add_warning(
                "version_override",
                f"building release version {self.version} while lux.toml version is "
                f"{manifest_version}",
            )
        # Lock validation is deferred until after the optional sync stage so
        # `build --sync` can create lux.lock from a fresh project.
        self._analyze_dependencies()
        self._validate_runtime_tree()
        self._validate_lua_syntax()
        self.stage(
            "validate",
            "passed",
            modules=len(self.modules),
            publishable=self.publishable,
        )

    def load_lock(self) -> None:
        try:
            validate_lux_paths(self.root)
        except Exception as exc:
            self.stage("validate", "failed", detail=str(exc))
            self.fail("build_path_unsafe", str(exc))
        _lock, error = load_lock_json(self.root)
        if error is not None:
            self.stage("validate", "failed", detail=error)
            self.fail("build_validation", error)

    def _analyze_dependencies(self) -> None:
        dependencies = self.manifest.get("dependencies")
        if dependencies is None:
            dependencies = {}
        if not isinstance(dependencies, dict):
            self.fail("build_validation", "lux.toml [dependencies] must be a table")
        self.runtime_rocks: list[str] = []
        self.runtime_git: list[dict[str, str]] = []
        for name, spec in sorted(dependencies.items()):
            if isinstance(spec, str):
                self.runtime_rocks.append(str(name))
            elif isinstance(spec, dict) and ("git" in spec or "path" in spec):
                source = str(spec.get("git") or spec.get("path"))
                version_spec = str(spec.get("version") or "")
                self.runtime_git.append(
                    {"name": str(name), "source": source, "version": version_spec}
                )
                self.publishable = False
                self.restrictions.append(
                    f"runtime dependency {name!r} is Git/local-only ({source}"
                    f"{' @ ' + version_spec if version_spec else ''}); "
                    "cannot be published to LuaRocks"
                )
            else:
                self.publishable = False
                self.restrictions.append(
                    f"runtime dependency {name!r} has an unsupported source specification"
                )
        test_dependencies = self.manifest.get("test_dependencies")
        if test_dependencies is None:
            test_dependencies = {}
        if not isinstance(test_dependencies, dict):
            self.fail("build_validation", "lux.toml [test_dependencies] must be a table")
        self.test_dependency_names = sorted(str(name) for name in test_dependencies)
        for item in self.runtime_git:
            self.add_warning(
                "luarocks_restricted",
                f"project depends on Git-only package {item['name']!r}; "
                "it is Git-only distribution and not LuaRocks publishable",
            )

    def _runtime_files(self) -> list[tuple[str, Path]]:
        files: list[tuple[str, Path]] = []
        for base_name in ("lua", "plugin"):
            base = self.root / base_name
            if not base.exists() and not base.is_symlink():
                continue
            if base.is_symlink():
                self.fail(
                    "build_path_unsafe", f"runtime directory must not be a symlink: {base_name}"
                )
            if not base.is_dir():
                continue
            for path in sorted(base.rglob("*")):
                rel = path.relative_to(self.root).as_posix()
                if path.is_symlink():
                    self.fail("build_path_unsafe", f"refusing to package symlink: {rel}")
                if path.is_file():
                    try:
                        safe_join(self.root, rel)
                    except Exception as exc:
                        self.fail("build_path_unsafe", f"unsafe runtime path {rel}: {exc}")
                    files.append((rel, path))
        doc_dir = self.root / "doc"
        if doc_dir.is_dir() and not doc_dir.is_symlink():
            for path in sorted(doc_dir.glob("*.txt")):
                rel = path.relative_to(self.root).as_posix()
                if path.is_symlink():
                    self.fail("build_path_unsafe", f"refusing to package symlink: {rel}")
                if path.is_file():
                    files.append((rel, path))
        for name in ("README.md", "LICENSE", "LICENSE.md", "LICENSE.txt"):
            path = self.root / name
            if path.is_symlink():
                self.fail("build_path_unsafe", f"refusing to package symlink: {name}")
            if path.is_file():
                files.append((name, path))
        unique: dict[str, Path] = {}
        for rel, path in files:
            unique.setdefault(rel, path)
        return sorted(unique.items())

    def _validate_runtime_tree(self) -> None:
        files = self._runtime_files()
        lua_files = [rel for rel, _ in files if rel.startswith("lua/")]
        if not lua_files:
            self.fail("build_validation", "no lua/**/*.lua files found")
        listed = set(self.modules.values())
        unlisted = sorted(set(lua_files) - listed)
        if unlisted:
            self.add_warning(
                "unlisted_lua_module",
                "Lua files not listed in [build.modules] will not be installed by the "
                "rockspec: " + ", ".join(unlisted),
            )
        self.runtime_files = files

    def _validate_lua_syntax(self) -> None:
        if not self.config.tools.nvim:
            raise EnvironmentProblemError(
                "nvim is required for build syntax validation",
                code="nvim_missing",
                hint="Install Neovim >= 0.10 or set NVIM_FORGE_NVIM.",
            )
        probe_env = minimal_env(self.config.env)
        adapter = NeovimAdapter(self.config.tools.nvim, env=probe_env)
        if not adapter.is_available():
            raise EnvironmentProblemError("nvim executable not found", code="nvim_missing")
        lua_files = sorted(p for p in (self.root / "lua").rglob("*.lua") if p.is_file())
        syntax = adapter.check_lua_syntax(lua_files, env=probe_env)
        if not syntax.ok:
            self.stage("validate", "failed", detail="Lua syntax validation failed")
            self.fail("build_validation", f"Lua syntax validation failed: {syntax.summary()}")

    def _sandbox(self) -> None:
        if self.isolated is None:
            self.isolated = create_isolated_env(self.root, base_env=self.config.env, keep=False)
            self.lux_env = LuxAdapter.sandbox_env(self.isolated.root, base=self.config.env)

    def run_sync_stage(self) -> None:
        if not self.run_sync:
            self.stage("sync", "skipped", reason="not requested (use --sync)")
            return
        if not self.config.tools.lx:
            raise EnvironmentProblemError(
                "lx is required for --sync",
                code="lx_missing",
                hint="Install Lux or set NVIM_FORGE_LX.",
            )
        self._sandbox()
        result = sync_project(
            self.config,
            root=self.root,
            lua_version=self.lua_version,
            sandbox_root=self.isolated.root,
        )
        if not result.ok:
            detail = result.message or "lx sync failed"
            self.stage("sync", "failed", detail=detail)
            self.problems.append(detail)
            for diagnostic in result.diagnostics:
                self.diagnostics.append((diagnostic.level, diagnostic.code, diagnostic.message))
            raise _BuildStop(
                "lux_sync_failed",
                detail,
                exit_code=result.exit_code or EXIT_BUILD,
            )
        self.stage("sync", "passed", lua_version=self.lua_version)

    def run_tests_stage(self) -> None:
        if not self.run_tests:
            self.stage("tests", "skipped", reason="not requested (use --tests)")
            return
        result = run_test(self.config, suite="all")
        data = result.data or {}
        summary = {
            "state": data.get("state"),
            "counts": data.get("counts"),
        }
        if not result.ok:
            self.stage("tests", "failed", detail=result.message, **summary)
            self.problems.append(result.message or "tests failed")
            for diagnostic in result.diagnostics:
                self.diagnostics.append((diagnostic.level, diagnostic.code, diagnostic.message))
            raise _BuildStop(
                "tests_failed",
                result.message or "project tests failed",
                exit_code=result.exit_code,
            )
        self.stage("tests", "passed", **summary)

    def run_check_stage(self) -> None:
        if not self.run_check:
            self.stage("check", "skipped", reason="not requested (use --check)")
            return
        result = run_check(self.config)
        data = result.data or {}
        summary = {"counts": data.get("counts")}
        if not result.ok:
            self.stage("check", "failed", detail=result.message, **summary)
            self.problems.append(result.message or "check failed")
            for diagnostic in result.diagnostics:
                self.diagnostics.append((diagnostic.level, diagnostic.code, diagnostic.message))
            raise _BuildStop(
                "check_failed",
                result.message or "project check failed",
                exit_code=result.exit_code or EXIT_BUILD,
            )
        self.stage("check", "passed", **summary)

    def _resolve_tag(self) -> None:
        assert self.version is not None
        if self.release_source is not None:
            self.tag = self.release_source.tag
            self.commit_sha = self.release_source.commit
            self.stage(
                "source_tag",
                "passed",
                tag=self.tag,
                commit=self.commit_sha,
            )
            return
        git = self.config.tools.git
        if not git:
            raise EnvironmentProblemError(
                "git is required to generate a rockspec with a source tag",
                code="git_missing",
                hint="Install Git or set NVIM_FORGE_GIT.",
            )
        probe_env = minimal_env(self.config.env)
        adapter = GitAdapter(git, env=probe_env)
        if not adapter.is_available():
            raise EnvironmentProblemError("git executable not found", code="git_missing")
        if not adapter.is_repo(self.root):
            self.stage("source_tag", "failed", detail="not a git repository")
            self.fail(
                "source_tag_missing",
                "project is not a git repository; initialize Git and tag a release first",
            )
        if adapter.is_work_tree_dirty(self.root):
            self.add_warning(
                "git_work_tree_dirty",
                "git work tree has uncommitted changes; the release artifact is built from "
                "the current working tree, not exactly the tagged commit",
            )
        candidates = release_tag_candidates(self.version)
        for candidate in candidates:
            if adapter.tag_exists(self.root, candidate):
                tag_commit = adapter.tag_commit(self.root, candidate, env=probe_env)
                head = adapter.rev_parse(self.root, env=probe_env)
                if tag_commit is None or head is None:
                    self.stage(
                        "source_tag",
                        "failed",
                        detail=f"cannot resolve commit for tag {candidate}",
                    )
                    self.fail(
                        "source_tag_unresolved",
                        f"cannot resolve the commit for git tag {candidate}",
                    )
                if tag_commit != head:
                    self.stage(
                        "source_tag",
                        "failed",
                        detail=f"{candidate} points at {tag_commit[:12]}, HEAD is {head[:12]}",
                    )
                    self.fail(
                        "source_tag_mismatch",
                        f"git tag {candidate} points at {tag_commit[:12]} but HEAD is "
                        f"{head[:12]}; check out the tagged commit or create a tag at HEAD",
                    )
                self.tag = candidate
                self.commit_sha = tag_commit
                self.stage("source_tag", "passed", tag=candidate, commit=tag_commit)
                return
        self.stage("source_tag", "failed", detail=f"no v{self.version} or {self.version} tag")
        self.fail(
            "source_tag_missing",
            f"git tag for release {self.version} not found "
            f"(expected v{self.version} or {self.version}); create it with "
            f"`git tag v{self.version}`",
        )

    def generate_rockspec(self) -> bytes:
        self._resolve_tag()
        if not self.config.tools.lx:
            raise EnvironmentProblemError(
                "lx is required to generate a rockspec",
                code="lx_missing",
                hint="Install Lux or set NVIM_FORGE_LX.",
            )
        self._sandbox()
        adapter = LuxAdapter(self.config.tools.lx, env=self.lux_env, timeout=120.0)
        if not adapter.is_available():
            raise EnvironmentProblemError("lx executable not found", code="lx_missing")
        assert self.package is not None
        assert self.version is not None
        rockspec_name = f"{self.package}-{self.version}-1.rockspec"
        root_rockspec = self.root / rockspec_name
        if root_rockspec.is_symlink():
            self.fail("build_path_unsafe", f"refusing to overwrite symlink: {rockspec_name}")
        if root_rockspec.exists():
            self.preexisting_rockspec_existed = True
            self.preexisting_rockspec = root_rockspec.read_bytes()

        self.rockspec_touched = True
        generated = adapter.generate_rockspec(
            self.root, version=self.version, lua_version=self.lua_version
        )
        if not generated.ok:
            self.stage("rockspec", "failed", detail=generated.summary())
            self.fail(
                "rockspec_generation_failed",
                f"lx generate-rockspec failed: {generated.summary()}",
            )
        if not root_rockspec.is_file() or root_rockspec.is_symlink():
            self.stage("rockspec", "failed", detail=f"{rockspec_name} was not created")
            self.fail(
                "rockspec_generation_failed",
                f"lx did not produce the expected rockspec {rockspec_name}",
            )
        raw_text = root_rockspec.read_text(encoding="utf-8")
        normalized = normalize_rockspec(raw_text)
        data = normalized.encode("utf-8")
        if self.preexisting_rockspec_existed:
            if self.preexisting_rockspec == data:
                if raw_text != normalized:
                    root_rockspec.write_bytes(data)
            else:
                root_rockspec.write_bytes(self.preexisting_rockspec or b"")
                self.add_warning(
                    "existing_rockspec_preserved",
                    f"kept existing {rockspec_name} in the project root; dist/ will "
                    "contain the freshly generated rockspec",
                )
        else:
            root_rockspec.write_bytes(data)
        self._validate_rockspec(normalized)
        self.stage("rockspec", "passed", file=rockspec_name)
        return data

    def _restore_preexisting_rockspec(self) -> None:
        assert self.package is not None and self.version is not None
        root_rockspec = self.root / f"{self.package}-{self.version}-1.rockspec"
        if self.preexisting_rockspec_existed and self.preexisting_rockspec is not None:
            if root_rockspec.exists() and root_rockspec.read_bytes() != self.preexisting_rockspec:
                root_rockspec.write_bytes(self.preexisting_rockspec)
        elif root_rockspec.exists() and not self.preexisting_rockspec_existed:
            root_rockspec.unlink()

    def _validate_rockspec(self, text: str) -> None:
        assert self.package is not None and self.version is not None and self.tag is not None
        problems, owner_placeholder = validate_rockspec_text(
            text,
            package=self.package,
            version=self.version,
            tag=self.tag,
            modules=self.modules,
            runtime_rocks=self.runtime_rocks,
            test_dependency_names=self.test_dependency_names,
        )
        if owner_placeholder:
            self.add_warning(
                "source_owner_placeholder",
                "rockspec source URL still contains the OWNER placeholder; replace it before "
                "publishing to LuaRocks",
            )
        if problems:
            self.stage("rockspec", "failed", detail="; ".join(problems))
            self.fail("rockspec_validation_failed", "; ".join(problems))

    @staticmethod
    def _source_epoch() -> int:
        raw = os.environ.get("SOURCE_DATE_EPOCH", "")
        if raw.isdigit():
            return int(raw)
        return DEFAULT_SOURCE_MTIME

    def build_source_archive(self) -> bytes:
        if not hasattr(self, "runtime_files"):
            self._validate_runtime_tree()
        epoch = self._source_epoch()
        raw = io.BytesIO()
        with (
            gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as gz,
            tarfile.open(fileobj=gz, mode="w", format=tarfile.PAX_FORMAT) as archive,
        ):
            for rel, path in self.runtime_files:
                payload = path.read_bytes()
                info = tarfile.TarInfo(rel)
                info.size = len(payload)
                info.mtime = epoch
                info.mode = 0o644
                info.uid = 0
                info.gid = 0
                info.uname = ""
                info.gname = ""
                archive.addfile(info, io.BytesIO(payload))
        data = raw.getvalue()
        self.stage(
            "source_archive",
            "passed",
            files=len(self.runtime_files),
        )
        return data

    def verify_local_install(self, rockspec_bytes: bytes, source_bytes: bytes) -> None:
        if not self.verify_install:
            self.stage("verify_install", "skipped", reason="not requested (use --verify-install)")
            return
        if not self.publishable:
            self.stage(
                "verify_install",
                "skipped",
                reason="project has non-LuaRocks runtime dependencies",
            )
            self.add_warning(
                "verify_install_skipped",
                "rockspec install verification skipped for a Git-only project; "
                "use Git/pack installation instead",
            )
            return
        if not self.config.tools.lx:
            raise EnvironmentProblemError(
                "lx is required for --verify-install",
                code="lx_missing",
                hint="Install Lux or set NVIM_FORGE_LX.",
            )
        self._sandbox()
        assert self.package is not None and self.version is not None
        verify_dir = self.isolated.root / "verify-install"
        verify_dir.mkdir(parents=True, exist_ok=True)
        source_path = verify_dir / f"{self.package}-{self.version}.tar.gz"
        source_path.write_bytes(source_bytes)
        text = rockspec_bytes.decode("utf-8")
        uri = source_path.resolve().as_uri()
        pattern = re.compile(r'(source\s*=\s*\{.*?\burl\s*=\s*")([^"]+)(")', re.S)
        localized, count = pattern.subn(lambda m: m.group(1) + uri + m.group(3), text, count=1)
        if count != 1:
            self.stage("verify_install", "failed", detail="could not localize source URL")
            self.fail(
                "rockspec_validation_failed",
                "could not locate source.url in the rockspec for local installation",
            )
        local_rockspec = verify_dir / f"{self.package}-{self.version}-1.rockspec"
        local_rockspec.write_text(localized, encoding="utf-8")
        tree = verify_dir / "tree"
        adapter = LuxAdapter(self.config.tools.lx, env=self.lux_env, timeout=240.0)
        if not adapter.is_available():
            raise EnvironmentProblemError("lx executable not found", code="lx_missing")
        install = adapter.install_rockspec(
            local_rockspec,
            lua_version=self.lua_version,
            tree=tree,
            cwd=verify_dir,
        )
        if not install.ok:
            self.stage("verify_install", "failed", detail=install.summary())
            self.fail(
                "rockspec_install_failed",
                f"local rockspec installation failed: {install.summary()}",
            )
        lua_path = adapter.path_lua(
            self.root,
            lua_version=self.lua_version,
            tree=tree,
            env=self.lux_env,
        )
        if not lua_path:
            self.stage("verify_install", "failed", detail="lx path lua returned empty")
            self.fail("rockspec_install_failed", "could not resolve installed rock Lua path")
        module = self._entry_module()
        if not self.config.tools.nvim:
            raise EnvironmentProblemError("nvim executable not found", code="nvim_missing")
        script = verify_dir / "consumer.lua"
        script.write_text(
            "-- Consumer check in an independent Neovim process using only the Lux tree.\n"
            f"package.path = {json.dumps(lua_path)} .. ';' .. package.path\n"
            f"local ok, mod = pcall(require, {json.dumps(module)})\n"
            "if not ok then\n"
            '  io.stderr:write("require failed: " .. tostring(mod) .. "\\n")\n'
            "  os.exit(1)\n"
            "end\n"
            f'io.stdout:write("rockspec-consumer: ok ({module} = " .. type(mod) .. ")\\n")\n',
            encoding="utf-8",
        )
        consumer = CommandRunner().run(
            [
                self.config.tools.nvim,
                "--headless",
                "-u",
                "NONE",
                "-i",
                "NONE",
                "-l",
                str(script),
            ],
            cwd=verify_dir,
            env=minimal_env(self.config.env),
            timeout=60,
        )
        if not consumer.ok or "rockspec-consumer: ok" not in consumer.stdout:
            self.stage("verify_install", "failed", detail=consumer.summary())
            self.fail(
                "rockspec_consumer_failed",
                f"independent Neovim consumer failed to require {module!r}: {consumer.summary()}",
            )
        self.stage("verify_install", "passed", module=module)

    def _entry_module(self) -> str:
        for name, rel_path in self.modules.items():
            if rel_path.endswith("/init.lua"):
                return name
        return sorted(self.modules)[0]

    def write_dist(
        self,
        rockspec_bytes: bytes,
        source_bytes: bytes,
        *,
        extra_manifest: dict[str, Any] | None = None,
    ) -> None:
        assert self.package is not None and self.version is not None
        manifest_extra: dict[str, Any] = {
            "source_mode": self.source_mode,
            "source_tag": self.tag,
            "source_commit": self.commit_sha,
            "strict_release": self.release,
        }
        local_lock_sha = lock_sha256(self.root)
        if local_lock_sha is not None:
            manifest_extra["lock_sha256"] = local_lock_sha
        if extra_manifest:
            manifest_extra.update(extra_manifest)
        try:
            artifact_entries, manifest_bytes = write_dist_artifacts(
                self.root,
                package=self.package,
                version=self.version,
                rock_version=self.rock_version or f"{self.version}-1",
                lua_version=self.lua_version,
                publishable=self.publishable,
                restrictions=list(self.restrictions),
                rockspec_bytes=rockspec_bytes,
                source_bytes=source_bytes,
                force=self.force,
                extra_manifest=manifest_extra,
            )
        except DistTransactionError as exc:
            if exc.stage_detail is not None:
                self.stage("artifacts", "failed", detail=exc.stage_detail)
            self.fail(exc.code, exc.message)
        self.artifacts = artifact_entries
        self.state["manifest_path"] = "dist/manifest.json"
        self.state["manifest_sha256"] = hashlib.sha256(manifest_bytes).hexdigest()
        self.stage("artifacts", "passed", count=len(artifact_entries))

    # -- orchestration ---------------------------------------------------

    def _release_manifest_version(self) -> str:
        lux_path = self.root / "lux.toml"
        if not lux_path.is_file() or lux_path.is_symlink():
            self.stage("validate", "failed", detail="lux.toml is missing")
            self.fail("build_validation", "lux.toml is missing")
        try:
            manifest = tomllib.loads(lux_path.read_text(encoding="utf-8"))
        except (OSError, tomllib.TOMLDecodeError) as exc:
            self.stage("validate", "failed", detail=f"lux.toml invalid: {exc}")
            self.fail("build_validation", f"lux.toml is invalid: {exc}")
        manifest_version = manifest.get("version")
        if not isinstance(manifest_version, str) or not manifest_version:
            self.stage("validate", "failed", detail="missing version in lux.toml")
            self.fail("build_validation", "lux.toml version is missing")
        version = self.requested_version or manifest_version
        if not VERSION_RE.fullmatch(version):
            self.stage("validate", "failed", detail=f"invalid release version {version!r}")
            self.fail(
                "build_validation",
                f"release version {version!r} must be a concrete release version like 0.1.0",
            )
        return version

    def _release_verify(self, source: ReleaseSource) -> dict[str, Any]:
        verify_config = replace(self.config, cwd=self.root)
        result = run_verify(verify_config, manager="all", source="git")
        if result.exit_code == EXIT_ENVIRONMENT:
            env = self.config.env
            missing_vars: list[str] = []
            if not env.get("NVIM_FORGE_LAZY_PATH"):
                missing_vars.append("NVIM_FORGE_LAZY_PATH")
            if not env.get("NVIM_FORGE_PLUG_PATH"):
                missing_vars.append("NVIM_FORGE_PLUG_PATH")
            dependencies = self.manifest.get("dependencies")
            if (
                isinstance(dependencies, dict)
                and "morph-nvim" in dependencies
                and not env.get("NVIM_FORGE_MORPH_PATH")
            ):
                missing_vars.append("NVIM_FORGE_MORPH_PATH")
            detail = result.message or "plugin-manager verification is blocked"
            if missing_vars:
                detail += "; set " + ", ".join(missing_vars) + " to explicit manager paths"
            self.stage("verify", "blocked", detail=detail)
            raise _BuildStop(
                "release_verify_blocked",
                detail,
                exit_code=EXIT_ENVIRONMENT,
            )
        if not result.ok:
            detail = result.message or "plugin-manager verification failed"
            self.stage("verify", "failed", detail=detail)
            raise _BuildStop(
                "release_verify_failed",
                detail,
                exit_code=result.exit_code or EXIT_BUILD,
            )
        data = result.data or {}
        managers = data.get("managers")
        if not isinstance(managers, list):
            self.stage("verify", "failed", detail="verification report has no managers")
            raise _BuildStop(
                "release_verify_report_invalid",
                "verification report has no managers list",
            )
        summaries: list[dict[str, Any]] = []
        seen: set[str] = set()
        for item in managers:
            if not isinstance(item, dict):
                self.stage("verify", "failed", detail="invalid manager report entry")
                raise _BuildStop(
                    "release_verify_report_invalid",
                    "verification report contains an invalid manager entry",
                )
            name = str(item.get("manager") or "")
            status = item.get("status")
            commit = item.get("commit")
            source_name = item.get("source")
            cleanup = item.get("cleanup")
            stages = item.get("stages")
            if (
                name not in {"lazy", "vim-plug"}
                or status != "passed"
                or source_name != "git"
                or not isinstance(commit, str)
                or commit.lower() != source.commit.lower()
                or not isinstance(cleanup, dict)
                or cleanup.get("status") != "passed"
                or not isinstance(stages, list)
                or any(
                    not isinstance(stage, dict) or stage.get("status") != "passed"
                    for stage in stages
                )
            ):
                self.stage(
                    "verify",
                    "failed",
                    detail=f"manager {name or 'unknown'} did not pass at commit {source.commit}",
                )
                raise _BuildStop(
                    "release_verify_report_invalid",
                    f"verification evidence for manager {name or 'unknown'} is not a passed "
                    f"Git verification at commit {source.commit}",
                )
            seen.add(name)
            summaries.append(
                {
                    "manager": name,
                    "status": status,
                    "source": source_name,
                    "commit": commit,
                    "manager_version": item.get("manager_version"),
                    "stages": [
                        {"name": stage.get("name"), "status": stage.get("status")}
                        for stage in stages
                    ],
                    "cleanup": {
                        "status": cleanup.get("status"),
                        "reason": cleanup.get("reason"),
                    },
                }
            )
        if seen != {"lazy", "vim-plug"}:
            missing = sorted({"lazy", "vim-plug"} - seen)
            self.stage("verify", "failed", detail=f"missing managers: {', '.join(missing)}")
            raise _BuildStop(
                "release_verify_report_invalid",
                "verification report is missing required managers: " + ", ".join(missing),
            )
        self.stage(
            "verify",
            "passed",
            source="git",
            manager="all",
            commit=source.commit,
            managers=sorted(seen),
        )
        return {
            "source": "git",
            "manager": "all",
            "commit": source.commit,
            "status": "passed",
            "managers": summaries,
        }

    def _merge_child_stages(self, child: _BuildRun) -> None:
        known = {stage.get("name") for stage in self.stages}
        for stage in child.stages:
            name = stage.get("name")
            if name not in known:
                self.stages.append(dict(stage))
                known.add(name)

    def _prepare_snapshot_git(self, snapshot: Path, source: ReleaseSource, version: str) -> None:
        """Best-effort Git context for `lx generate-rockspec` in the snapshot."""
        git = self.config.tools.git
        if not git:
            return
        env = minimal_env(self.config.env)
        runner = CommandRunner()
        commands = [
            [git, "init", "-q"],
            [git, "add", "-A"],
            [
                git,
                "-c",
                "user.name=nvim-forge",
                "-c",
                "user.email=forge@example.invalid",
                "commit",
                "-qm",
                "release snapshot",
            ],
        ]
        for tag in dict.fromkeys([*release_tag_candidates(version), source.tag]):
            commands.append(
                [
                    git,
                    "-c",
                    "user.name=nvim-forge",
                    "-c",
                    "user.email=forge@example.invalid",
                    "tag",
                    "-f",
                    tag,
                ]
            )
        for argv in commands:
            result = runner.run(argv, cwd=snapshot, env=env, timeout=60)
            if not result.ok:
                return

    def execute_release(self) -> Result[dict[str, Any]]:
        temp_root: Path | None = None
        child: _BuildRun | None = None
        try:
            if self.lua_version != "5.1":
                raise UsageError(
                    "--release requires --lua-version 5.1 to match generated project runtime",
                    code="release_lua_version",
                )
            if self.run_sync:
                raise UsageError(
                    "--release cannot be combined with --sync; the committed lock is used "
                    "in an isolated snapshot",
                    code="release_sync_conflict",
                )
            version = self._release_manifest_version()
            try:
                source = resolve_release_source(
                    self.config.env,
                    self.config.tools.git,
                    self.root,
                    version,
                )
            except ReleaseSourceError as exc:
                if exc.code == "git_missing":
                    raise EnvironmentProblemError(
                        exc.message,
                        code="git_missing",
                        hint="Install Git or set NVIM_FORGE_GIT.",
                    ) from exc
                self.stage("source_tag", "failed", detail=exc.message)
                self.fail(exc.code, exc.message)
            self.source_mode = "git"
            self.release_source = source
            temp_root = Path(tempfile.mkdtemp(prefix="nvim-forge-release-")).resolve()
            snapshot = temp_root / "project"
            materialize_snapshot(source.files, snapshot)
            self._prepare_snapshot_git(snapshot, source, version)
            child_config = replace(self.config, cwd=snapshot)
            child = _BuildRun(
                config=child_config,
                root=snapshot,
                requested_version=self.requested_version,
                lua_version="5.1",
                run_sync=False,
                run_tests=False,
                run_check=False,
                verify_install=self.verify_install,
                force=False,
                release_source=source,
            )
            child.load_manifest()
            child.load_lock()
            self.package = child.package
            self.version = child.version
            self.rock_version = child.rock_version
            self.manifest = child.manifest
            self.modules = child.modules
            self.runtime_rocks = child.runtime_rocks
            self.test_dependency_names = child.test_dependency_names
            self.publishable = child.publishable
            self.restrictions = child.restrictions
            self.warnings = child.warnings
            self.stages = list(child.stages)
            self.diagnostics = list(child.diagnostics)
            child_source = sync_project(
                child_config,
                root=snapshot,
                lua_version="5.1",
            )
            if not child_source.ok:
                detail = child_source.message or "Lux sync failed in release snapshot"
                self.stage("sync", "failed", detail=detail)
                self.problems.append(detail)
                for diagnostic in child_source.diagnostics:
                    self.diagnostics.append((diagnostic.level, diagnostic.code, diagnostic.message))
                raise _BuildStop(
                    "lux_sync_failed",
                    detail,
                    exit_code=child_source.exit_code or EXIT_BUILD,
                )
            if (snapshot / "lux.lock").read_bytes() != source.files["lux.lock"]:
                self.stage("sync", "failed", detail="internal sync changed lux.lock")
                self.fail(
                    "release_lock_changed",
                    "preparing release dependencies changed lux.lock; commit the lock change "
                    "and tag again before releasing",
                )
            self.stage("sync", "passed", lua_version="5.1", lock_unchanged=True)
            check_result = run_check(child_config)
            if not check_result.ok:
                detail = check_result.message or "project check failed in release snapshot"
                self.stage("check", "failed", detail=detail)
                self.problems.append(detail)
                for diagnostic in check_result.diagnostics:
                    self.diagnostics.append((diagnostic.level, diagnostic.code, diagnostic.message))
                raise _BuildStop(
                    "release_check_failed",
                    detail,
                    exit_code=check_result.exit_code or EXIT_BUILD,
                )
            self.stage(
                "check",
                "passed",
                counts=(check_result.data or {}).get("counts"),
            )
            smoke_result = run_test(child_config, suite="smoke")
            if not smoke_result.ok:
                detail = smoke_result.message or "smoke failed in release snapshot"
                self.stage("smoke", "failed", detail=detail)
                self.problems.append(detail)
                for diagnostic in smoke_result.diagnostics:
                    self.diagnostics.append((diagnostic.level, diagnostic.code, diagnostic.message))
                raise _BuildStop(
                    "release_smoke_failed",
                    detail,
                    exit_code=smoke_result.exit_code or EXIT_TEST,
                )
            self.stage("smoke", "passed")
            tests_result = run_test(child_config, suite="all")
            if not tests_result.ok:
                detail = tests_result.message or "tests failed in release snapshot"
                self.stage("tests", "failed", detail=detail)
                self.problems.append(detail)
                for diagnostic in tests_result.diagnostics:
                    self.diagnostics.append((diagnostic.level, diagnostic.code, diagnostic.message))
                raise _BuildStop(
                    "release_tests_failed",
                    detail,
                    exit_code=tests_result.exit_code or EXIT_TEST,
                )
            self.stage(
                "tests",
                "passed",
                counts=(tests_result.data or {}).get("counts"),
            )
            rockspec_bytes = child.generate_rockspec()
            self._merge_child_stages(child)
            source_bytes = build_commit_source_archive(source, epoch=self._source_epoch())
            self.stage(
                "source_archive",
                "passed",
                files=sum(
                    1
                    for rel in source.files
                    if rel.startswith(("lua/", "plugin/"))
                    or (rel.startswith("doc/") and rel.endswith(".txt") and rel.count("/") == 1)
                    or rel in {"README.md", "LICENSE", "LICENSE.md", "LICENSE.txt"}
                ),
            )
            child.verify_local_install(rockspec_bytes, source_bytes)
            self.warnings = child.warnings
            self.diagnostics = child.diagnostics
            self._merge_child_stages(child)
            verification = self._release_verify(source)
            self.verification = verification
            try:
                revalidate_release_source(
                    self.config.env,
                    self.config.tools.git,
                    self.root,
                    source,
                    version,
                )
            except ReleaseSourceError as exc:
                self.stage("source_tag", "failed", detail=exc.message)
                self.fail(exc.code, exc.message)
            lock_sha = source.lock_sha256
            self.state["lock_sha256"] = lock_sha
            extra_manifest = {
                "source_mode": "git",
                "source_tag": source.tag,
                "source_commit": source.commit,
                "lock": {
                    "path": "lux.lock",
                    "sha256": lock_sha,
                    "unchanged": True,
                },
                "verification": verification,
                "strict_release": True,
                "lua_profile": "5.1",
                "stages": {
                    "validate": "passed",
                    "sync": "passed",
                    "check": "passed",
                    "smoke": "passed",
                    "tests": "passed",
                    "rockspec": "passed",
                    "verify": "passed",
                },
            }
            self.write_dist(rockspec_bytes, source_bytes, extra_manifest=extra_manifest)
            manifest_sha = str(self.state.get("manifest_sha256") or "")
            return self.finish(
                EXIT_OK,
                (
                    f"release build: produced {len(self.artifacts)} artifact(s) for "
                    f"{self.package} {self.version} from {source.tag}@{source.commit[:12]} "
                    f"in dist/ (manifest sha256 {manifest_sha[:12]}…)"
                ),
            )
        except _BuildStop as exc:
            return self.finish(exc.exit_code, f"build: {exc.message}")
        finally:
            if child is not None and child.isolated is not None:
                child.isolated.cleanup()
            if temp_root is not None:
                shutil.rmtree(temp_root, ignore_errors=True)

    def execute(self) -> Result[dict[str, Any]]:
        if self.release:
            return self.execute_release()
        try:
            self.load_manifest()
            self.run_sync_stage()
            self.load_lock()
            self.run_tests_stage()
            self.run_check_stage()
            try:
                rockspec_bytes = self.generate_rockspec()
                source_bytes = self.build_source_archive()
                self.verify_local_install(rockspec_bytes, source_bytes)
                self.write_dist(rockspec_bytes, source_bytes)
            except Exception:
                if self.rockspec_touched:
                    self._restore_preexisting_rockspec()
                raise
            manifest_sha = str(self.state.get("manifest_sha256") or "")
            message = (
                f"build: produced {len(self.artifacts)} artifact(s) for "
                f"{self.package} {self.version} in dist/ "
                f"(manifest sha256 {manifest_sha[:12]}…)"
            )
            if not self.publishable:
                message += " — Git-only distribution (not LuaRocks publishable)"
            return self.finish(EXIT_OK, message)
        except _BuildStop as exc:
            return self.finish(exc.exit_code, f"build: {exc.message}")
        finally:
            if self.isolated is not None:
                self.isolated.cleanup()


def _project_root(config: AppConfig) -> Path:
    return resolve_project_root(config)


def run_build(
    config: AppConfig,
    *,
    version: str | None = None,
    lua_version: str = "5.1",
    run_sync: bool = False,
    run_tests: bool = False,
    run_check: bool = False,
    verify_install: bool = False,
    force: bool = False,
    release: bool = False,
) -> Result[dict[str, Any]]:
    """Validate project readiness and produce release artifacts in dist/.

    Optional stages (`--sync`, `--tests`, `--check`, `--verify-install`) are
    explicit; the default path performs static validation, rockspec generation
    and a deterministic source archive without touching the network.
    Strict `--release` builds from a clean tagged commit snapshot and verifies
    Git installation evidence with both plugin managers.
    """
    if lua_version not in LUA_VERSIONS:
        raise UsageError(
            f"unsupported Lua version: {lua_version!r}",
            hint=f"Supported Lua versions: {', '.join(sorted(LUA_VERSIONS))}",
        )
    if version is not None and not VERSION_RE.fullmatch(version):
        raise UsageError(
            f"invalid release version: {version!r}",
            hint="Use a concrete release version such as 0.1.0.",
        )
    if release:
        if lua_version != "5.1":
            raise UsageError(
                "--release requires --lua-version 5.1 to match generated project runtime",
                code="release_lua_version",
            )
        if run_sync:
            raise UsageError(
                "--release cannot be combined with --sync; the committed lock is used "
                "in an isolated snapshot",
                code="release_sync_conflict",
            )
    root = _project_root(config)
    run = _BuildRun(
        config=config,
        root=root,
        requested_version=version,
        lua_version=lua_version,
        run_sync=run_sync,
        run_tests=run_tests,
        run_check=run_check,
        verify_install=verify_install,
        force=force,
        release=release,
    )
    return run.execute()


def load_artifacts_manifest(project_root: Path) -> dict[str, Any] | None:
    """Load dist/manifest.json when valid, returning None when missing/invalid."""
    path = project_root / "dist" / "manifest.json"
    if not path.is_file() or path.is_symlink():
        return None
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return None
    if not isinstance(data, dict):
        return None
    if data.get("schema_version") != ARTIFACT_MANIFEST_SCHEMA:
        return None
    return data
