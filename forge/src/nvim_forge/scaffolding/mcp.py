"""Project MCP configuration merging and nvim-pilot skill installation helpers."""

from __future__ import annotations

import hashlib
import json
import stat
import tomllib
from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import tomlkit

from nvim_forge.adapters import NvimPilotAdapter, minimal_env
from nvim_forge.adapters.nvim_pilot import (
    CORE_SKILLS,
    GLOBAL_ONLY_SKILLS,
    KNOWN_SKILLS,
    SKILL_PURPOSES,
    SkillEntry,
    SkillListingResult,
    SkillsInstallPlan,
)
from nvim_forge.config import AppConfig
from nvim_forge.errors import (
    EnvironmentProblemError,
    PathSafetyError,
    ScaffoldConflictError,
)
from nvim_forge.paths import safe_join

CLAUDE_SERVER: dict[str, Any] = {
    "type": "stdio",
    "command": "nvim-pilot",
    "args": ["--connect", "auto"],
}
CODEX_COMMAND = "nvim-pilot"
CODEX_ARGS = ["--connect", "auto"]
PENDING_CLIENT_CONFIRMATION = (
    "Client trust/approval is still required in Claude Code and Codex; "
    "static file checks cannot prove the MCP server is connected or tools callable."
)


@dataclass(frozen=True)
class PilotPrecheck:
    adapter: NvimPilotAdapter
    listing: SkillListingResult

    @property
    def optional_missing(self) -> tuple[str, ...]:
        return self.listing.optional_missing

    def optional_missing_message(self) -> str | None:
        missing = self.optional_missing
        if not missing:
            return None
        details = "; ".join(
            f"{name} ({SKILL_PURPOSES.get(name, 'known skill')})" for name in missing
        )
        return (
            "optional nvim-pilot skill entry not provided: "
            + details
            + ". The related task entry is unavailable; native commands remain usable."
        )


@dataclass(frozen=True)
class ConfigPlan:
    path: str
    status: str  # create | update | unchanged | conflict
    content: str | None = None
    message: str | None = None

    def to_dict(self) -> dict[str, Any]:
        return {
            "path": self.path,
            "status": self.status,
            "message": self.message,
        }


def precheck_nvim_pilot(config: AppConfig) -> PilotPrecheck:
    """Verify nvim-pilot binary, version, skills command and core skills before writing."""
    adapter = NvimPilotAdapter(config.tools.nvim_pilot, env=minimal_env(config.env))
    hint = (
        "Install a compatible nvim-pilot >= 0.8.0 that provides the core skills "
        "(nvim-pilot, nvim-plugin-dev, nvim-debug), then retry; or pass --no-mcp "
        "to skip MCP configs/skills and run `nvim-forge init` later without "
        "--no-mcp to add them."
    )
    if not adapter.is_available():
        raise EnvironmentProblemError(
            "nvim-pilot is required for default new/init",
            code="nvim_pilot_unavailable",
            hint=hint,
        )
    compatible, reason = adapter.compatibility()
    if not compatible:
        raise EnvironmentProblemError(
            f"nvim-pilot is incompatible: {reason or 'unknown version'}",
            code="nvim_pilot_incompatible",
            hint=hint,
        )
    listing = adapter.inspect_skills_list()
    if not listing.command_available:
        raise EnvironmentProblemError(
            f"nvim-pilot skills subcommand is unavailable: {listing.error or 'unknown error'}",
            code="nvim_pilot_skills_unavailable",
            hint=hint,
        )
    if not listing.ok:
        raise EnvironmentProblemError(
            f"nvim-pilot skills list could not be confirmed: {listing.error or 'unknown output'}",
            code="nvim_pilot_skills_unconfirmed",
            hint=hint,
        )
    if listing.core_missing:
        raise EnvironmentProblemError(
            "nvim-pilot is missing required core skills: " + ", ".join(listing.core_missing),
            code="nvim_pilot_core_skills_missing",
            hint=hint,
            details={"missing_core_skills": list(listing.core_missing)},
        )
    return PilotPrecheck(adapter=adapter, listing=listing)


def project_skill_names(names: Sequence[str]) -> tuple[str, ...]:
    """Filter listed skill names down to project-level skills."""
    return tuple(name for name in names if name not in GLOBAL_ONLY_SKILLS)


def global_only_skill_names(names: Sequence[str]) -> tuple[str, ...]:
    """Listed skill names that stay global-only and never enter projects."""
    return tuple(name for name in names if name in GLOBAL_ONLY_SKILLS)


def skills_entries(adapter: NvimPilotAdapter) -> list[SkillEntry]:
    listing = adapter.inspect_skills_list()
    return list(listing.entries) if listing.ok else []


def _claude_server_matches(existing: Any) -> bool:
    if not isinstance(existing, dict):
        return False
    if existing.get("command") != "nvim-pilot":
        return False
    args = existing.get("args")
    if not isinstance(args, list) or list(args) != CLAUDE_SERVER["args"]:
        return False
    server_type = existing.get("type")
    return server_type in (None, "stdio")


def plan_claude_config(root: Path) -> ConfigPlan:
    rel = ".mcp.json"
    path = root / rel
    if not path.exists():
        content = json.dumps({"mcpServers": {"nvim": CLAUDE_SERVER}}, indent=2, ensure_ascii=False)
        return ConfigPlan(path=rel, status="create", content=content + "\n")
    if path.is_symlink() or not path.is_file():
        return ConfigPlan(path=rel, status="conflict", message="path is not a regular file")
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        return ConfigPlan(path=rel, status="conflict", message=f"cannot parse JSON: {exc}")
    if not isinstance(data, dict):
        return ConfigPlan(path=rel, status="conflict", message="top-level JSON must be an object")
    servers = data.get("mcpServers")
    if servers is None:
        servers = {}
        data["mcpServers"] = servers
    if not isinstance(servers, dict):
        return ConfigPlan(path=rel, status="conflict", message="mcpServers must be an object")
    existing = servers.get("nvim")
    if existing is not None:
        if _claude_server_matches(existing):
            return ConfigPlan(path=rel, status="unchanged")
        return ConfigPlan(
            path=rel,
            status="conflict",
            message="mcpServers.nvim exists with different content",
        )
    servers["nvim"] = dict(CLAUDE_SERVER)
    content = json.dumps(data, indent=2, ensure_ascii=False)
    return ConfigPlan(path=rel, status="update", content=content + "\n")


def _codex_server_matches(existing: Any) -> bool:
    if not isinstance(existing, dict):
        return False
    if existing.get("command") != CODEX_COMMAND:
        return False
    args = existing.get("args")
    return isinstance(args, list) and list(args) == CODEX_ARGS


def plan_codex_config(root: Path) -> ConfigPlan:
    rel = ".codex/config.toml"
    path = root / rel
    if not path.exists():
        content = f'[mcp_servers.nvim]\ncommand = "{CODEX_COMMAND}"\nargs = ["--connect", "auto"]\n'
        return ConfigPlan(path=rel, status="create", content=content)
    if path.is_symlink() or not path.is_file():
        return ConfigPlan(path=rel, status="conflict", message="path is not a regular file")
    try:
        text = path.read_text(encoding="utf-8")
        data = tomllib.loads(text)
    except (OSError, tomllib.TOMLDecodeError) as exc:
        return ConfigPlan(path=rel, status="conflict", message=f"cannot parse TOML: {exc}")
    servers = data.get("mcp_servers")
    if servers is not None and not isinstance(servers, dict):
        return ConfigPlan(path=rel, status="conflict", message="mcp_servers must be a table")
    existing = servers.get("nvim") if isinstance(servers, dict) else None
    if existing is not None:
        if _codex_server_matches(existing):
            return ConfigPlan(path=rel, status="unchanged")
        return ConfigPlan(
            path=rel,
            status="conflict",
            message="mcp_servers.nvim exists with different content",
        )
    try:
        doc = tomlkit.parse(text)
        mcp = doc.get("mcp_servers")
        if mcp is None:
            mcp = tomlkit.table()
            doc["mcp_servers"] = mcp
        server = tomlkit.table()
        server["command"] = CODEX_COMMAND
        args_array = tomlkit.array()
        for arg in CODEX_ARGS:
            args_array.append(arg)
        server["args"] = args_array
        mcp["nvim"] = server
        new_text = tomlkit.dumps(doc)
        tomllib.loads(new_text)
    except Exception as exc:  # normalize parse errors into conflicts
        return ConfigPlan(path=rel, status="conflict", message=f"cannot merge TOML: {exc}")
    if not new_text.endswith("\n"):
        new_text += "\n"
    return ConfigPlan(path=rel, status="update", content=new_text)


def plan_mcp_configs(root: Path) -> list[ConfigPlan]:
    return [plan_claude_config(root), plan_codex_config(root)]


def snapshot_files(directory: Path) -> set[str]:
    if not directory.is_dir() or directory.is_symlink():
        return set()
    return {
        path.relative_to(directory).as_posix()
        for path in directory.rglob("*")
        if path.is_file() or path.is_symlink()
    }


def snapshot_dirs(directory: Path) -> set[str]:
    if not directory.is_dir() or directory.is_symlink():
        return set()
    return {
        path.relative_to(directory).as_posix()
        for path in directory.rglob("*")
        if path.is_dir() and not path.is_symlink()
    }


def skill_tree_hashes(directory: Path) -> dict[str, str]:
    hashes: dict[str, str] = {}
    if not directory.is_dir() or directory.is_symlink():
        return hashes
    for path in sorted(directory.rglob("*")):
        if path.is_file() and not path.is_symlink():
            rel = path.relative_to(directory).as_posix()
            hashes[rel] = hashlib.sha256(path.read_bytes()).hexdigest()
    return hashes


def expected_skill_hashes(directory: Path) -> dict[str, str]:
    """Compatibility helper: hashes of files under known nvim-pilot skill dirs."""
    hashes: dict[str, str] = {}
    if not directory.is_dir() or directory.is_symlink():
        return hashes
    for path in sorted(directory.rglob("*")):
        if not path.is_file() or path.is_symlink():
            continue
        rel = path.relative_to(directory).as_posix()
        top = rel.split("/", 1)[0]
        if top in KNOWN_SKILLS and "/" in rel:
            hashes[rel] = hashlib.sha256(path.read_bytes()).hexdigest()
    return hashes


def managed_skill_hashes(directory: Path, managed_files: Sequence[str]) -> dict[str, str]:
    """Hash only preview-validated managed files under ``directory``."""
    hashes: dict[str, str] = {}
    for rel in managed_files:
        try:
            target = safe_join(directory, rel)
        except PathSafetyError:
            continue
        try:
            info = target.lstat()
        except OSError:
            continue
        if not stat.S_ISREG(info.st_mode) or target.is_symlink():
            continue
        hashes[rel] = hashlib.sha256(target.read_bytes()).hexdigest()
    return hashes


def _installed_skill_hashes(
    directory: Path, managed_files: Sequence[str]
) -> tuple[dict[str, str], list[str]]:
    problems: list[str] = []
    hashes: dict[str, str] = {}
    if directory.is_symlink() or not directory.is_dir():
        return {}, ["directory is missing or a symbolic link"]
    for rel in managed_files:
        try:
            target = safe_join(directory, rel)
        except PathSafetyError as exc:
            problems.append(str(exc))
            continue
        try:
            info = target.lstat()
        except OSError:
            problems.append(f"{rel}: missing managed file")
            continue
        if not stat.S_ISREG(info.st_mode) or target.is_symlink():
            problems.append(f"{rel}: managed path is not a regular file")
            continue
        try:
            hashes[rel] = hashlib.sha256(target.read_bytes()).hexdigest()
        except OSError as exc:
            problems.append(f"{rel}: cannot read managed file ({exc})")
    return hashes, problems


def verify_skill_plan(
    directory: Path, plan: SkillsInstallPlan, listed_names: Sequence[str]
) -> list[str]:
    """Check one directory against its post-install preview and listed entries."""
    problems: list[str] = []
    if not plan.valid:
        problems.append(plan.parse_error or f"install preview failed (exit {plan.returncode})")
        return problems
    if not plan.complete:
        if plan.creates:
            problems.append(f"preview still reports {len(plan.creates)} file(s) to create")
        if plan.replaces:
            problems.append(f"preview still reports {len(plan.replaces)} file(s) to replace")
        if plan.conflicts:
            problems.append(f"preview reports {len(plan.conflicts)} conflict(s)")
        if plan.returncode != 0:
            problems.append(f"preview exited with {plan.returncode}")
        if not problems:
            problems.append("install preview is not complete")
    installed_tops = {rel.split("/", 1)[0] for rel in plan.managed_files}
    for name in project_skill_names(listed_names):
        if name not in installed_tops:
            problems.append(f"listed skill {name!r} is not present in installed managed files")
    for name in global_only_skill_names(listed_names):
        if name in installed_tops:
            problems.append(f"global-only skill {name!r} must not be installed in projects")
    for name in CORE_SKILLS:
        if name not in installed_tops:
            problems.append(f"core skill {name!r} is not present in installed managed files")
    _, file_problems = _installed_skill_hashes(directory, plan.managed_files)
    problems.extend(file_problems)
    return problems


def verify_skill_dirs(
    root: Path,
    dirs: Sequence[str],
    plans: dict[str, SkillsInstallPlan],
    listed_names: Sequence[str] = (),
    expected_plans: dict[str, SkillsInstallPlan] | None = None,
) -> list[str]:
    """Verify post-install previews, managed files and matching copies."""
    problems: list[str] = []
    reference_hashes: dict[str, str] | None = None
    reference_dir: str | None = None
    for rel in dirs:
        try:
            directory = safe_join(root, rel)
        except PathSafetyError as exc:
            problems.append(f"{rel}: {exc}")
            continue
        plan = plans.get(rel)
        if plan is None:
            problems.append(f"{rel}: install preview missing")
            continue
        expected = expected_plans.get(rel) if expected_plans else None
        if (
            expected is not None
            and expected.valid
            and plan.valid
            and set(expected.managed_files) != set(plan.managed_files)
        ):
            problems.append(f"{rel}: managed file list differs from the install preview")
        dir_problems = verify_skill_plan(directory, plan, listed_names)
        problems.extend(f"{rel}: {item}" for item in dir_problems)
        if dir_problems:
            continue
        hashes, hash_problems = _installed_skill_hashes(directory, plan.managed_files)
        problems.extend(f"{rel}: {item}" for item in hash_problems)
        if hash_problems:
            continue
        if reference_hashes is None:
            reference_hashes = hashes
            reference_dir = rel
        elif hashes != reference_hashes:
            only_here = sorted(set(hashes) - set(reference_hashes))
            only_ref = sorted(set(reference_hashes) - set(hashes))
            changed = sorted(
                key
                for key in set(hashes) & set(reference_hashes)
                if hashes[key] != reference_hashes[key]
            )
            problems.append(
                f"{rel} differs from {reference_dir} "
                f"(only here: {only_here[:3]}, only ref: {only_ref[:3]}, changed: {changed[:3]})"
            )
    return problems


def install_project_skills(
    adapter: NvimPilotAdapter,
    root: Path,
    dirs: list[str] | tuple[str, ...],
    *,
    listing: SkillListingResult | None = None,
    verify: bool = True,
) -> dict[str, Any]:
    """Install all project-level nvim-pilot skills into each directory and verify it."""
    listed_names = project_skill_names(listing.names) if listing is not None else ()
    results: dict[str, Any] = {}
    pre_plans: dict[str, SkillsInstallPlan] = {}
    post_plans: dict[str, SkillsInstallPlan] = {}
    for rel in dirs:
        directory = safe_join(root, rel)
        pre_plan = adapter.inspect_skills_dir(directory, names=listed_names or None)
        if not pre_plan.valid:
            detail = pre_plan.parse_error or pre_plan.stderr.strip() or "unknown error"
            raise EnvironmentProblemError(
                f"could not confirm nvim-pilot skill install plan for {rel}: {detail}",
                code="skill_preview_failed",
                details={"directory": rel, "detail": detail},
            )
        if pre_plan.conflicts:
            raise ScaffoldConflictError(
                f"nvim-pilot reported conflicting files under {rel}",
                details={
                    "conflicts": [
                        {"path": f"{rel}/{item}", "kind": "skill_conflict"}
                        for item in pre_plan.conflicts
                    ]
                },
            )
        result = adapter.install_skills(directory, names=listed_names or None)
        if not result.ok:
            combined = f"{result.stdout}\n{result.stderr}".lower()
            if result.returncode == 1 and "conflict" in combined:
                raise ScaffoldConflictError(
                    f"nvim-pilot reported conflicting files under {rel}",
                    details={"conflicts": [{"path": rel, "kind": "skill_conflict"}]},
                )
            raise EnvironmentProblemError(
                f"failed to install nvim-pilot skills into {rel}: {result.summary()}",
                code="skill_install_failed",
            )
        post_plan = adapter.inspect_skills_dir(directory, names=listed_names or None)
        pre_plans[rel] = pre_plan
        post_plans[rel] = post_plan
        results[rel] = {
            "status": "installed",
            "files": len(post_plan.managed_files),
            "listed_skills": len(listed_names),
        }
    if verify:
        problems = verify_skill_dirs(
            root,
            list(dirs),
            post_plans,
            listed_names,
            expected_plans=pre_plans,
        )
        if problems:
            raise EnvironmentProblemError(
                "installed skills verification failed: " + "; ".join(problems),
                code="skill_install_incomplete",
                details={"problems": problems},
            )
    return results


__all__ = [
    "CLAUDE_SERVER",
    "CODEX_ARGS",
    "CODEX_COMMAND",
    "PENDING_CLIENT_CONFIRMATION",
    "ConfigPlan",
    "PilotPrecheck",
    "expected_skill_hashes",
    "global_only_skill_names",
    "install_project_skills",
    "managed_skill_hashes",
    "plan_claude_config",
    "plan_codex_config",
    "plan_mcp_configs",
    "precheck_nvim_pilot",
    "project_skill_names",
    "skill_tree_hashes",
    "skills_entries",
    "snapshot_dirs",
    "snapshot_files",
    "verify_skill_dirs",
    "verify_skill_plan",
]
