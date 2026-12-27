"""nvim-pilot adapter: binary detection and embedded skills management."""

from __future__ import annotations

import os
import shutil
from collections.abc import Mapping, Sequence
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from nvim_forge.adapters.base import Adapter, CommandResult
from nvim_forge.adapters.runner import CommandRunner
from nvim_forge.adapters.versions import format_version, parse_version, version_at_least
from nvim_forge.config import ENV_NVIM_PILOT
from nvim_forge.errors import PathSafetyError
from nvim_forge.paths import validate_relative_path

TESTED_VERSION = (0, 8, 0)
MINIMUM_VERSION = (0, 8, 0)

# Known nvim-pilot skill entries used for task routing. Core entries are required
# for the default connected workflow; optional entries are recommendations that
# may disappear upstream without blocking project creation.
CORE_SKILLS: tuple[str, ...] = (
    "nvim-pilot",
    "nvim-plugin-dev",
    "nvim-debug",
)
OPTIONAL_SKILLS: tuple[str, ...] = (
    "nvim-context",
    "nvim-theme-dev",
    "nvim-config-fix",
    "nvim-lsp-debug",
    "nvim-performance",
    "generate-safe-nvim-lua",
    "rewrite-unsafe-nvim-lua",
    "nvim-chaos-test",
)
KNOWN_SKILLS: tuple[str, ...] = (
    "nvim-pilot",
    "nvim-context",
    "nvim-debug",
    "nvim-plugin-dev",
    "nvim-theme-dev",
    "nvim-config-fix",
    "nvim-lsp-debug",
    "nvim-performance",
    "generate-safe-nvim-lua",
    "rewrite-unsafe-nvim-lua",
    "nvim-chaos-test",
)
# Skills that belong only to the global user-level skill directory and must not
# be copied into generated projects. `nvim-forge` is bundled with nvim-pilot
# after the repositories merge, but its scope stays global-only.
GLOBAL_ONLY_SKILLS: tuple[str, ...] = ("nvim-forge",)
SKILL_PURPOSES: dict[str, str] = {
    "nvim-pilot": "connect to verified Neovim instances and manage authorized interaction",
    "nvim-context": "inspect live cursor, selection, unsaved context and marked locations",
    "nvim-debug": "diagnose editor behavior, commands, keymaps and plugin state read-only",
    "nvim-plugin-dev": "reproduce and verify a plugin fix in an isolated instance",
    "nvim-theme-dev": "inspect theme colors and highlights and check contrast",
    "nvim-config-fix": "diagnose configuration read-only and suggest a sandbox-verified diff",
    "nvim-lsp-debug": "explain LSP attachment, diagnostics and formatter state",
    "nvim-performance": "measure startup, callback and Lua cost and narrow plugin conflicts",
    "generate-safe-nvim-lua": "generate conservative template-first Lua for execution probes",
    "rewrite-unsafe-nvim-lua": "rewrite unsafe or deprecated Neovim Lua into safe templates",
    "nvim-chaos-test": "explore plugin behavior with bounded chaos variants and native regressions",
}
# Backwards-compatible alias: the full routing catalog known to Forge.
EXPECTED_SKILLS = KNOWN_SKILLS


@dataclass(frozen=True)
class SkillEntry:
    name: str
    description: str

    def to_dict(self) -> dict[str, str]:
        return {"name": self.name, "description": self.description}


@dataclass(frozen=True)
class SkillListingResult:
    command_available: bool
    ok: bool
    entries: tuple[SkillEntry, ...] = ()
    error: str | None = None
    returncode: int | None = None

    @property
    def names(self) -> tuple[str, ...]:
        return tuple(entry.name for entry in self.entries)

    @property
    def core_missing(self) -> tuple[str, ...]:
        names = set(self.names)
        return tuple(name for name in CORE_SKILLS if name not in names)

    @property
    def optional_missing(self) -> tuple[str, ...]:
        names = set(self.names)
        return tuple(name for name in OPTIONAL_SKILLS if name not in names)

    @property
    def project_names(self) -> tuple[str, ...]:
        """Listed entries that belong in generated project skill directories."""
        return tuple(name for name in self.names if name not in GLOBAL_ONLY_SKILLS)

    @property
    def global_only_names(self) -> tuple[str, ...]:
        """Listed entries that only apply to the user-level skill directory."""
        return tuple(name for name in self.names if name in GLOBAL_ONLY_SKILLS)

    def to_dict(self) -> dict[str, Any]:
        return {
            "command_available": self.command_available,
            "ok": self.ok,
            "entries": [entry.to_dict() for entry in self.entries],
            "core_missing": list(self.core_missing),
            "optional_missing": list(self.optional_missing),
            "error": self.error,
        }


@dataclass(frozen=True)
class SkillsInstallPlan:
    directory: str
    creates: tuple[str, ...] = field(default_factory=tuple)
    skips: tuple[str, ...] = field(default_factory=tuple)
    conflicts: tuple[str, ...] = field(default_factory=tuple)
    replaces: tuple[str, ...] = field(default_factory=tuple)
    managed_files: tuple[str, ...] = field(default_factory=tuple)
    returncode: int = 0
    stderr: str = ""
    raw_output: str = ""
    parse_error: str | None = None

    @property
    def valid(self) -> bool:
        if self.parse_error is not None or not self.managed_files:
            return False
        if self.returncode == 1:
            return bool(self.conflicts)
        return self.returncode == 0 and not self.conflicts

    @property
    def complete(self) -> bool:
        return (
            self.valid
            and self.returncode == 0
            and not self.creates
            and not self.replaces
            and not self.conflicts
            and bool(self.managed_files)
        )

    def to_dict(self) -> dict[str, Any]:
        return {
            "directory": self.directory,
            "creates": list(self.creates),
            "skips": list(self.skips),
            "conflicts": list(self.conflicts),
            "replaces": list(self.replaces),
            "managed_files": list(self.managed_files),
            "complete": self.complete,
            "valid": self.valid,
            "parse_error": self.parse_error,
            "returncode": self.returncode,
        }


def parse_skills_list(output: str) -> list[SkillEntry]:
    entries: list[SkillEntry] = []
    for line in output.splitlines():
        line = line.strip()
        if not line or "\t" not in line:
            continue
        name, description = line.split("\t", 1)
        if name.strip():
            entries.append(SkillEntry(name=name.strip(), description=description.strip()))
    return entries


def _parse_skills_list_strict(output: str) -> tuple[list[SkillEntry], str | None]:
    entries: list[SkillEntry] = []
    for line in output.splitlines():
        stripped = line.strip()
        if not stripped:
            continue
        if "\t" not in stripped:
            return [], f"skills list output line is not tab-separated: {stripped[:80]!r}"
        name, description = stripped.split("\t", 1)
        if not name.strip():
            return [], "skills list output contains an empty skill name"
        entries.append(SkillEntry(name=name.strip(), description=description.strip()))
    return entries, None


_INSTALL_TOKENS = {
    "create": "creates",
    "created": "creates",
    "skip": "skips",
    "skipped": "skips",
    "conflict": "conflicts",
    "replace": "replaces",
    "replaced": "replaces",
}


def parse_install_output(
    directory: str, output: str, returncode: int, stderr: str
) -> SkillsInstallPlan:
    buckets: dict[str, list[str]] = {
        "creates": [],
        "skips": [],
        "conflicts": [],
        "replaces": [],
    }
    errors: list[str] = []
    for line in output.splitlines():
        stripped = line.strip()
        if not stripped:
            continue
        if stripped.startswith(("skills directory:", "summary:", "dry run:")):
            continue
        parts = stripped.split(None, 1)
        token = parts[0]
        bucket = _INSTALL_TOKENS.get(token)
        if bucket is None:
            errors.append(f"unexpected install output line: {stripped[:100]!r}")
            continue
        if len(parts) < 2 or not parts[1].strip():
            errors.append(f"install output line has no path: {stripped[:100]!r}")
            continue
        buckets[bucket].append(parts[1].strip())
    ordered: list[str] = []
    for bucket in ("creates", "skips", "conflicts", "replaces"):
        for path in buckets[bucket]:
            if path not in ordered:
                ordered.append(path)
    parse_error = "; ".join(errors) if errors else None
    return SkillsInstallPlan(
        directory=directory,
        creates=tuple(buckets["creates"]),
        skips=tuple(buckets["skips"]),
        conflicts=tuple(buckets["conflicts"]),
        replaces=tuple(buckets["replaces"]),
        managed_files=tuple(ordered),
        returncode=returncode,
        stderr=stderr,
        raw_output=output,
        parse_error=parse_error,
    )


def _normalize_plan_path(directory: Path, raw: str) -> str:
    """Validate a preview-reported path and return a safe relative POSIX path."""
    if not raw or "\x00" in raw:
        raise PathSafetyError("install preview reported an empty or invalid path")
    root = Path(os.path.abspath(directory))
    raw_path = Path(raw)
    if raw_path.is_absolute():
        normalized = Path(os.path.normpath(raw))
        try:
            relative = normalized.relative_to(root)
        except ValueError as exc:
            raise PathSafetyError(
                f"install preview path escapes the target directory: {raw!r}"
            ) from exc
    else:
        candidate = Path(os.path.normpath(raw))
        if candidate.is_absolute() or ".." in candidate.parts:
            raise PathSafetyError(f"install preview path escapes the target directory: {raw!r}")
        relative = candidate
    rel_path = validate_relative_path(relative.as_posix())
    if directory.is_symlink():
        raise PathSafetyError(f"skills target directory is a symbolic link: {directory}")
    current = directory
    for part in rel_path.parts:
        current = current / part
        if current.is_symlink():
            raise PathSafetyError(f"install preview path goes through a symbolic link: {raw!r}")
    return rel_path.as_posix()


def _normalize_install_plan(directory: Path, plan: SkillsInstallPlan) -> SkillsInstallPlan:
    errors: list[str] = []
    if plan.parse_error:
        errors.append(plan.parse_error)
    try:
        if directory.is_symlink():
            raise PathSafetyError(f"skills target directory is a symbolic link: {directory}")
    except OSError as exc:
        errors.append(str(exc))
    normalized: dict[str, list[str]] = {
        "creates": [],
        "skips": [],
        "conflicts": [],
        "replaces": [],
    }
    for attr, bucket in (
        ("creates", normalized["creates"]),
        ("skips", normalized["skips"]),
        ("conflicts", normalized["conflicts"]),
        ("replaces", normalized["replaces"]),
    ):
        for raw in getattr(plan, attr):
            try:
                rel = _normalize_plan_path(directory, raw)
            except PathSafetyError as exc:
                errors.append(str(exc))
                continue
            if rel not in bucket:
                bucket.append(rel)
    managed: list[str] = []
    for key in ("creates", "skips", "conflicts", "replaces"):
        for rel in normalized[key]:
            if rel not in managed:
                managed.append(rel)
    if not errors and not managed:
        errors.append("nvim-pilot install preview listed no managed files")
    parse_error = "; ".join(errors) if errors else None
    if parse_error:
        return SkillsInstallPlan(
            directory=str(directory),
            returncode=plan.returncode,
            stderr=plan.stderr,
            raw_output=plan.raw_output,
            parse_error=parse_error,
        )
    return SkillsInstallPlan(
        directory=str(directory),
        creates=tuple(normalized["creates"]),
        skips=tuple(normalized["skips"]),
        conflicts=tuple(normalized["conflicts"]),
        replaces=tuple(normalized["replaces"]),
        managed_files=tuple(managed),
        returncode=plan.returncode,
        stderr=plan.stderr,
        raw_output=plan.raw_output,
        parse_error=None,
    )


class NvimPilotAdapter(Adapter):
    name = "nvim-pilot"
    binary_name = "nvim-pilot"

    def __init__(
        self,
        executable: str | None = None,
        *,
        env: Mapping[str, str] | None = None,
        runner: CommandRunner | None = None,
        timeout: float = 120.0,
    ) -> None:
        self._explicit = executable
        self._env = dict(env) if env is not None else dict(os.environ)
        self.runner = runner or CommandRunner()
        self.timeout = timeout

    def resolved_executable(self) -> str | None:
        if self._explicit:
            return self._explicit
        override = self._env.get(ENV_NVIM_PILOT)
        if override:
            return override
        return shutil.which(self.binary_name, path=self._env.get("PATH", ""))

    def is_available(self) -> bool:
        executable = self.resolved_executable()
        if not executable:
            return False
        return self.runner.resolve(executable, env=self._env) is not None

    def executable_path(self) -> str | None:
        executable = self.resolved_executable()
        if not executable:
            return None
        return self.runner.resolve(executable, env=self._env)

    def _run(self, args: list[str], *, timeout: float | None = None) -> CommandResult:
        executable = self.resolved_executable()
        if not executable:
            return CommandResult(
                argv=(self.binary_name, *args),
                returncode=127,
                stderr="nvim-pilot executable not found in PATH",
                failure_kind="missing_executable",
            )
        return self.runner.run(
            [executable, *args],
            env=self._env,
            timeout=timeout if timeout is not None else self.timeout,
        )

    def version(self) -> str | None:
        result = self._run(["--version"], timeout=20)
        if not result.ok:
            return None
        text = (result.stdout or result.stderr).strip()
        return text.splitlines()[0].strip() if text else None

    def version_tuple(self) -> tuple[int, int, int] | None:
        raw = self.version()
        return parse_version(raw) if raw else None

    def compatibility(self) -> tuple[bool, str | None]:
        raw = self.version()
        if raw is None:
            return False, None
        parsed = parse_version(raw)
        if parsed is None:
            return False, "unparseable version"
        if not version_at_least(parsed, MINIMUM_VERSION):
            return (
                False,
                f"nvim-pilot {format_version(parsed)} is older than tested minimum "
                f"{format_version(MINIMUM_VERSION)}",
            )
        return True, None

    def inspect_skills_list(self) -> SkillListingResult:
        """Run ``skills list`` once; callers derive command/core/optional state."""
        result = self._run(["skills", "list"], timeout=30)
        if not result.ok:
            return SkillListingResult(
                command_available=False,
                ok=False,
                error=result.summary(),
                returncode=result.returncode,
            )
        entries, parse_error = _parse_skills_list_strict(result.stdout)
        if parse_error:
            return SkillListingResult(
                command_available=True,
                ok=False,
                error=parse_error,
                returncode=result.returncode,
            )
        return SkillListingResult(
            command_available=True,
            ok=True,
            entries=tuple(entries),
            returncode=result.returncode,
        )

    def skills_list(self) -> tuple[bool, list[SkillEntry], str]:
        listing = self.inspect_skills_list()
        return listing.ok, list(listing.entries), listing.error or ""

    def skills_supported(self) -> tuple[bool, str | None]:
        listing = self.inspect_skills_list()
        if not listing.ok:
            return False, listing.error
        if listing.core_missing:
            return False, f"skills list missing core entries: {', '.join(listing.core_missing)}"
        return True, None

    def install_skills(
        self,
        directory: str | os.PathLike[str],
        *,
        names: Sequence[str] | None = None,
        dry_run: bool = False,
        force: bool = False,
    ) -> CommandResult:
        args = ["skills", "install"]
        if names:
            args.extend(names)
        args.extend(["--dir", str(directory)])
        if dry_run:
            args.append("--dry-run")
        if force:
            args.append("--force")
        return self._run(args, timeout=120)

    def inspect_skills_dir(
        self,
        directory: str | os.PathLike[str],
        *,
        names: Sequence[str] | None = None,
    ) -> SkillsInstallPlan:
        """Preview installing skills into ``directory`` without writing.

        When ``names`` is given, only those skill entries are previewed (used to
        restrict generated projects to project-level skills).
        """
        dir_path = Path(directory)
        if dir_path.is_symlink():
            return SkillsInstallPlan(
                directory=str(directory),
                parse_error="skills target directory is a symbolic link",
            )
        result = self.install_skills(directory, names=names, dry_run=True)
        raw_plan = parse_install_output(
            str(directory), result.stdout, result.returncode, result.stderr
        )
        errors: list[str] = []
        if raw_plan.parse_error:
            errors.append(raw_plan.parse_error)
        if result.failure_kind == "missing_executable":
            errors.append("nvim-pilot executable not found")
        elif result.returncode not in (0, 1):
            detail = result.stderr.strip() or result.stdout.strip() or result.summary()
            errors.append(f"install preview failed (exit {result.returncode}): {detail[:300]}")
        if result.returncode == 1 and not raw_plan.conflicts and not raw_plan.parse_error:
            detail = result.stderr.strip() or result.stdout.strip() or "no conflicts reported"
            errors.append(f"install preview failed without reporting conflicts: {detail[:300]}")
        if result.returncode == 0 and raw_plan.conflicts:
            errors.append("install preview reported conflicts with a success exit code")
        if errors:
            plan = SkillsInstallPlan(
                directory=str(directory),
                returncode=result.returncode,
                stderr=result.stderr,
                raw_output=result.stdout,
                parse_error="; ".join(dict.fromkeys(errors)),
            )
            return plan
        plan = parse_install_output(str(directory), result.stdout, result.returncode, result.stderr)
        return _normalize_install_plan(dir_path, plan)

    @staticmethod
    def static_check_skills_dir(directory: Path) -> dict[str, Any]:
        """Static view used when nvim-pilot cannot confirm the install plan."""
        visible: list[str] = []
        exists = directory.is_dir() and not directory.is_symlink()
        if exists:
            try:
                children = sorted(directory.iterdir(), key=lambda item: item.name)
            except OSError:
                children = []
            for child in children:
                if child.is_symlink() or not child.is_dir():
                    continue
                skill_md = child / "SKILL.md"
                if skill_md.is_file() and not skill_md.is_symlink():
                    visible.append(child.name)
        core_missing = [name for name in CORE_SKILLS if name not in visible]
        return {
            "directory": str(directory),
            "exists": exists,
            "visible_skills": visible,
            "core_skills_missing": core_missing,
            "complete": False,
            "limitations": (
                "static check only lists visible skill directories with a regular SKILL.md; "
                "it cannot confirm managed files, installation completeness or matching "
                "copies without nvim-pilot"
            ),
        }
