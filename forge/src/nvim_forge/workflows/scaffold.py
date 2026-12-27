"""Scaffolding workflows: templates listing, project creation and init."""

from __future__ import annotations

import contextlib
import hashlib
import os
import shutil
import stat
import tempfile
import tomllib
from collections.abc import Sequence
from pathlib import Path
from typing import Any

from nvim_forge import project as project_module
from nvim_forge.adapters import GitAdapter, NeovimAdapter, minimal_env
from nvim_forge.adapters.versions import parse_version, version_at_least
from nvim_forge.config import AppConfig
from nvim_forge.errors import (
    EnvironmentProblemError,
    PathSafetyError,
    ScaffoldConflictError,
    TemplateError,
    UsageError,
)
from nvim_forge.paths import (
    atomic_write_bytes,
    ensure_within_root,
    resolve_target_directory,
    safe_join,
)
from nvim_forge.result import DiagnosticLevel, Result
from nvim_forge.scaffolding import mcp
from nvim_forge.scaffolding.manifest import TemplateManifest, list_templates, load_template
from nvim_forge.scaffolding.naming import ProjectNames, normalize_names
from nvim_forge.scaffolding.render import (
    GENERATOR_VERSION,
    RenderedProject,
    render_project,
)
from nvim_forge.scaffolding.validate import (
    validate_rendered_lua_syntax,
    validate_rendered_structure,
)


def _require_neovim(config: AppConfig, *, minimum_version: str | None = None) -> NeovimAdapter:
    adapter = NeovimAdapter(config.tools.nvim, env=minimal_env(config.env))
    if not adapter.is_available():
        raise EnvironmentProblemError(
            "nvim is required to validate generated Lua templates",
            code="nvim_missing",
            hint="Install Neovim >= 0.10 or set NVIM_FORGE_NVIM, then retry.",
        )
    probe = adapter.probe(env=minimal_env(config.env))
    if not probe.compatible:
        raise EnvironmentProblemError(
            "nvim is incompatible: " + "; ".join(probe.issues),
            code="nvim_incompatible",
            hint="Install Neovim >= 0.10 with LuaJIT, then retry.",
        )
    isolated = adapter.probe_isolated(base_env=config.env)
    if not isolated.ok:
        raise EnvironmentProblemError(
            "nvim failed to start in an isolated HOME/XDG environment: " + isolated.summary(),
            code="nvim_isolated_failed",
            hint=(
                "Set NVIM_FORGE_NVIM to the real Neovim binary instead of a launcher shim, "
                "then retry."
            ),
        )
    if minimum_version is not None:
        minimum = parse_version(minimum_version)
        if minimum is None:
            raise TemplateError(f"invalid template minimum Neovim version: {minimum_version!r}")
        if probe.version_tuple is None or not version_at_least(probe.version_tuple, minimum):
            raise EnvironmentProblemError(
                f"nvim {probe.version or 'unknown'} is older than template minimum "
                f"{minimum_version}",
                code="nvim_incompatible",
                hint=f"Install Neovim >= {minimum_version} or choose a compatible template.",
            )
    return adapter


def _render(
    manifest: TemplateManifest, names: ProjectNames, variant: str | None = None
) -> RenderedProject:
    rendered = render_project(
        manifest,
        names,
        generator_version=GENERATOR_VERSION,
        version="0.1.0",
        variant=variant,
    )
    validate_rendered_structure(rendered)
    return rendered


def _require_variant(manifest: TemplateManifest, variant: str | None) -> str | None:
    if variant is None:
        return None
    if variant in manifest.variants:
        return variant
    if variant == "managed" and manifest.id == "library":
        raise UsageError(
            "template 'library' is pure Lua and has no Neovim plugin target; "
            "managed development requires a plugin template",
            code="managed_unsupported",
            hint="Use `--template basic --managed`; no files were written.",
        )
    if variant == "managed":
        raise UsageError(
            f"template {manifest.id!r} does not provide the managed variant",
            code="managed_unsupported",
            hint="Supported templates for --managed: basic. No files were written.",
        )
    raise UsageError(
        f"template {manifest.id!r} does not support variant {variant!r}",
        code="variant_unsupported",
        hint="No files were written.",
    )


def run_templates() -> Result[dict[str, Any]]:
    templates = [manifest.to_public_dict() for manifest in list_templates()]
    lines = [
        f"{item['id']}: {item['description']} (nvim >= {item['min_nvim']}, "
        f"capabilities: {', '.join(item['capabilities'])})"
        for item in templates
    ]
    return Result(data={"templates": templates}, message="\n".join(lines))


def _write_rendered_files(root: Path, rendered: RenderedProject) -> list[str]:
    paths: list[str] = []
    for item in rendered.files:
        dest = safe_join(root, item.path)
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(item.content, encoding="utf-8", newline="\n")
        paths.append(item.path)
    return paths


def _mcp_result_data(
    *,
    enabled: bool,
    installed: bool,
    config_files: list[str],
    skill_dirs: list[str],
    skill_counts: dict[str, Any] | None = None,
    pilot: mcp.PilotPrecheck | None = None,
) -> dict[str, Any]:
    listing = pilot.listing if enabled and pilot is not None else None
    data: dict[str, Any] = {
        "enabled": enabled,
        "installed": installed,
        "configs": list(config_files) if enabled else [],
        "skill_dirs": list(skill_dirs) if enabled else [],
        "skills": skill_counts or {},
        "listed_skills": [entry.name for entry in listing.entries] if listing else [],
        "project_skills": list(listing.project_names) if listing else [],
        "global_only_skills": list(listing.global_only_names) if listing else [],
        "optional_skills_missing": list(listing.optional_missing) if listing else [],
        "pending_client_confirmation": mcp.PENDING_CLIENT_CONFIRMATION if enabled else None,
    }
    if not enabled:
        data["note"] = (
            "--no-mcp skipped MCP configs and project skills; run "
            "`nvim-forge init` without --no-mcp later to add them."
        )
    return data


def _add_optional_skill_diagnostic(result: Result[Any], pilot: mcp.PilotPrecheck | None) -> None:
    if pilot is None:
        return
    message = pilot.optional_missing_message()
    if message:
        result.add_diagnostic("warning", "optional_skill_missing", message)


PROJECT_METADATA = project_module.PROJECT_METADATA


def _metadata_content(
    manifest: TemplateManifest, names: ProjectNames, variant: str | None = None
) -> str:
    return project_module.metadata_content(
        manifest.id, names, generator_version=GENERATOR_VERSION, variant=variant
    )


def _read_project_metadata(root: Path) -> tuple[dict[str, Any] | None, list[dict[str, str]]]:
    return project_module.read_project_metadata(root)


def _detect_template_id(root: Path, names: ProjectNames) -> str:
    return project_module.detect_template_id(root, names)


def _next_step_hint(*, dry_run: bool) -> str:
    prefix = "Next (dry run, nothing was written): " if dry_run else "Next: "
    return (
        f"\n{prefix}run `lx sync --lua-version 5.1` to create lux.lock and the .lux tree, "
        "then `nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua "
        "--suite smoke`."
    )


def _new_summary(
    names: ProjectNames, target: Path, files: list[dict[str, str]], dry_run: bool
) -> str:
    verb = "Would create" if dry_run else "Created"
    lines = [
        f"{verb} project {names.project_name} at {target}",
        f"namespace: {names.namespace} | command: :{names.command_name} | "
        f"rock: {names.rock_package} | entry: {names.entry_module}",
        f"files: {len(files)}",
    ]
    return "\n".join(lines)


def run_new(
    config: AppConfig,
    *,
    name: str,
    template: str = "basic",
    path: Path | None = None,
    no_mcp: bool = False,
    dry_run: bool = False,
    managed: bool = False,
) -> Result[dict[str, Any]]:
    names = normalize_names(name)
    manifest = load_template(template)
    variant = _require_variant(manifest, "managed" if managed else None)
    base = path if path is not None else config.cwd
    target = resolve_target_directory(base, name)
    nvim_adapter = _require_neovim(config, minimum_version=manifest.min_nvim)
    pilot = None if no_mcp else mcp.precheck_nvim_pilot(config)
    rendered = _render(manifest, names, variant)
    validate_rendered_lua_syntax(nvim_adapter, rendered, env=minimal_env(config.env))

    file_entries = [
        {"path": item.path, "role": item.role, "status": "would_create"} for item in rendered.files
    ]
    file_entries.append({"path": PROJECT_METADATA, "role": "config", "status": "would_create"})
    if dry_run:
        mcp_data = _mcp_result_data(
            enabled=not no_mcp,
            installed=False,
            config_files=list(manifest.mcp_files),
            skill_dirs=list(manifest.mcp_skill_dirs),
            pilot=pilot,
        )
        mcp_data["planned"] = True
        result = Result(
            data={
                "dry_run": True,
                "template": manifest.id,
                "variant": variant,
                "target": str(target),
                "names": names.to_dict(),
                "files": file_entries,
                "mcp": mcp_data,
                "git": {"initialized": False, "dry_run": True},
                "manifest": rendered.to_manifest_dict(),
                "next_steps": ["lx sync --lua-version 5.1"],
            },
            message=_new_summary(names, target, file_entries, True) + _next_step_hint(dry_run=True),
        )
        _add_optional_skill_diagnostic(result, pilot)
        return result

    try:
        staging = Path(tempfile.mkdtemp(prefix=".nvim-forge-", dir=target.parent))
    except PermissionError as exc:
        raise PathSafetyError(
            f"target parent directory is not writable: {target.parent}",
            code="target_not_writable",
            hint="Check directory permissions or choose another --path directory.",
        ) from exc
    except OSError as exc:
        raise PathSafetyError(
            f"cannot prepare a staging directory in {target.parent}: {exc.strerror or exc}",
            code="target_not_writable",
            hint="Check directory permissions and free space, or choose another --path.",
        ) from exc
    moved = False
    try:
        _write_rendered_files(staging, rendered)
        metadata_path = safe_join(staging, PROJECT_METADATA)
        metadata_path.write_text(
            _metadata_content(manifest, names, variant), encoding="utf-8", newline="\n"
        )
        mcp_data = _mcp_result_data(
            enabled=not no_mcp,
            installed=False,
            config_files=list(manifest.mcp_files),
            skill_dirs=list(manifest.mcp_skill_dirs),
            pilot=pilot,
        )
        if not no_mcp and pilot is not None:
            for plan in mcp.plan_mcp_configs(staging):
                if plan.status not in {"create", "update"} or plan.content is None:
                    raise TemplateError(
                        f"unexpected MCP config plan in empty staging: {plan.status}"
                    )
                dest = safe_join(staging, plan.path)
                dest.parent.mkdir(parents=True, exist_ok=True)
                dest.write_text(plan.content, encoding="utf-8", newline="\n")
            skill_counts = mcp.install_project_skills(
                pilot.adapter,
                staging,
                list(manifest.mcp_skill_dirs),
                listing=pilot.listing,
            )
            mcp_data = _mcp_result_data(
                enabled=True,
                installed=True,
                config_files=list(manifest.mcp_files),
                skill_dirs=list(manifest.mcp_skill_dirs),
                skill_counts={key: int(value["files"]) for key, value in skill_counts.items()},
                pilot=pilot,
            )
        # Validate syntax from the actual staged tree as a final gate.
        lua_paths = [
            safe_join(staging, item.path) for item in rendered.files if item.path.endswith(".lua")
        ]
        syntax_result = nvim_adapter.check_lua_syntax(lua_paths, env=minimal_env(config.env))
        if not syntax_result.ok:
            raise TemplateError(
                "staged Lua failed Neovim syntax validation: " + syntax_result.summary()
            )
        os.rename(staging, target)
        moved = True
    finally:
        if not moved:
            shutil.rmtree(staging, ignore_errors=True)

    diagnostics: list[tuple[DiagnosticLevel, str, str]] = []
    git_info: dict[str, Any] = {"initialized": False, "available": False}
    git_adapter = GitAdapter(config.tools.git, env=minimal_env(config.env))
    if git_adapter.is_available():
        git_info["available"] = True
        init_result = git_adapter.init(target, env=minimal_env(config.env))
        if init_result.ok:
            git_info["initialized"] = True
        else:
            git_info["error"] = init_result.summary()
            diagnostics.append(("warning", "git_init_failed", init_result.summary()))
    else:
        diagnostics.append(
            ("warning", "git_missing", "git not found; project was not git-initialized")
        )

    result = Result(
        data={
            "dry_run": False,
            "template": manifest.id,
            "variant": variant,
            "target": str(target),
            "names": names.to_dict(),
            "files": [{**entry, "status": "created"} for entry in file_entries],
            "mcp": mcp_data,
            "git": git_info,
            "manifest": rendered.to_manifest_dict(),
            "next_steps": ["lx sync --lua-version 5.1"],
        },
        message=_new_summary(names, target, file_entries, False)
        + (
            "\nMCP configs/skills installed; client trust confirmation is still required."
            if not no_mcp
            else "\nMCP configs/skills skipped (--no-mcp)."
        )
        + _next_step_hint(dry_run=False),
    )
    for level, code, message in diagnostics:
        result.add_diagnostic(level, code, message)
    _add_optional_skill_diagnostic(result, pilot)
    return result


def _infer_existing_name(root: Path) -> str:
    try:
        normalize_names(root.name)
        return root.name
    except PathSafetyError:
        pass
    lux_toml = root / "lux.toml"
    if lux_toml.is_file():
        try:
            data = tomllib.loads(lux_toml.read_text(encoding="utf-8"))
            package = data.get("package")
            if isinstance(package, str) and package.strip():
                return package.strip()
        except (OSError, tomllib.TOMLDecodeError):
            pass
    return root.name


class _Transaction:
    """Tracks created/updated paths so a failed init can roll back its own changes."""

    def __init__(self, root: Path) -> None:
        self.root = root
        self.created_files: dict[Path, tuple[str, int, int]] = {}
        self.created_dirs: list[Path] = []
        self.backups: dict[Path, tuple[bytes, str]] = {}
        self.skill_dirs: list[dict[str, Any]] = []

    def _ensure_dir(self, directory: Path) -> None:
        missing: list[Path] = []
        current = directory
        while not os.path.lexists(current):
            missing.append(current)
            if current.parent == current:
                break
            current = current.parent
        for item in reversed(missing):
            try:
                item.mkdir()
            except FileExistsError:
                if item.is_symlink() or not item.is_dir():
                    raise
                continue
            self.created_dirs.append(item)

    @staticmethod
    def _same_regular(path: Path, dev: int, ino: int, sha: str) -> bool:
        try:
            info = path.lstat()
        except OSError:
            return False
        if not stat.S_ISREG(info.st_mode) or (info.st_dev, info.st_ino) != (dev, ino):
            return False
        try:
            return hashlib.sha256(path.read_bytes()).hexdigest() == sha
        except OSError:
            return False

    @staticmethod
    def _regular_sha(path: Path) -> str | None:
        try:
            info = path.lstat()
        except OSError:
            return None
        if not stat.S_ISREG(info.st_mode):
            return None
        try:
            return hashlib.sha256(path.read_bytes()).hexdigest()
        except OSError:
            return None

    def write_new(self, path: Path, content: str) -> None:
        self._ensure_dir(path.parent)
        data = content.encode("utf-8")
        try:
            handle = path.open("x", encoding="utf-8", newline="\n")
        except Exception:
            # Never unlink here: exclusive open failed before this transaction
            # created anything (for example FileExistsError from a concurrent writer).
            raise
        try:
            with handle:
                info = os.fstat(handle.fileno())
                handle.write(content)
                handle.flush()
                os.fsync(handle.fileno())
        except Exception:
            with contextlib.suppress(OSError):
                current = path.lstat()
                if stat.S_ISREG(current.st_mode) and (
                    current.st_dev,
                    current.st_ino,
                ) == (info.st_dev, info.st_ino):
                    path.unlink()
            raise
        self.created_files[path] = (
            hashlib.sha256(data).hexdigest(),
            info.st_dev,
            info.st_ino,
        )

    def write_replace(self, path: Path, content: str) -> None:
        self._ensure_dir(path.parent)
        data = content.encode("utf-8")
        existed = os.path.lexists(path)
        if existed:
            self.backups[path] = (path.read_bytes(), hashlib.sha256(data).hexdigest())
        atomic_write_bytes(path, data, overwrite=True)
        if not existed:
            info = path.lstat()
            self.created_files[path] = (
                hashlib.sha256(data).hexdigest(),
                info.st_dev,
                info.st_ino,
            )

    @staticmethod
    def _no_symlink_components(root: Path, path: Path) -> bool:
        try:
            relative = path.relative_to(root)
        except ValueError:
            return False
        if root.is_symlink():
            return False
        current = root
        for part in relative.parts:
            current = current / part
            if current.is_symlink():
                return False
        return True

    def record_skill_dir(
        self,
        directory: Path,
        before: set[str],
        existed: bool,
        *,
        managed_files: Sequence[str] = (),
        before_dirs: set[str] | None = None,
    ) -> None:
        missing_ancestors: list[Path] = []
        current = directory.parent
        while current != self.root and current.is_relative_to(self.root):
            if not os.path.lexists(current):
                missing_ancestors.append(current)
            if current == current.parent:
                break
            current = current.parent
        self.skill_dirs.append(
            {
                "directory": directory,
                "before": before,
                "before_dirs": before_dirs or set(),
                "existed": existed,
                "managed_files": tuple(managed_files),
                "created": {},
                "created_dirs": set(),
                "ancestors": missing_ancestors,
            }
        )

    def finish_skill_dir(self, directory: Path) -> None:
        record = next(
            (item for item in reversed(self.skill_dirs) if item["directory"] == directory),
            None,
        )
        if record is None or directory.is_symlink() or not directory.is_dir():
            return
        before: set[str] = record["before"]
        before_dirs: set[str] = record["before_dirs"]
        created: dict[Path, tuple[str, int, int]] = record["created"]
        # Prefer paths reported by the preview plan, but also record every new
        # regular file that appeared during install (for example the per-skill
        # `.nvim-pilot-skill.json` provenance manifest) so rollback is complete.
        candidates = list(record["managed_files"])
        try:
            for item in directory.rglob("*"):
                if item.is_file() and not item.is_symlink():
                    rel = item.relative_to(directory).as_posix()
                    if rel not in candidates:
                        candidates.append(rel)
        except OSError:
            pass
        for rel in candidates:
            if rel in before:
                continue
            try:
                path = safe_join(directory, rel)
                info = path.lstat()
            except (OSError, PathSafetyError):
                continue
            if not stat.S_ISREG(info.st_mode) or path.is_symlink():
                continue
            if not self._no_symlink_components(directory, path):
                continue
            try:
                digest = hashlib.sha256(path.read_bytes()).hexdigest()
            except OSError:
                continue
            created[path] = (digest, info.st_dev, info.st_ino)
            parent = Path(rel).parent
            while parent != Path("."):
                rel_dir = parent.as_posix()
                if rel_dir not in before_dirs:
                    record["created_dirs"].add(rel_dir)
                parent = parent.parent

    def commit(self) -> None:
        self.created_files.clear()
        self.created_dirs.clear()
        self.backups.clear()
        self.skill_dirs.clear()

    def rollback(self) -> None:
        for record in reversed(self.skill_dirs):
            directory: Path = record["directory"]
            if directory.is_symlink() or not directory.is_dir():
                continue
            for path, (digest, dev, ino) in reversed(list(record["created"].items())):
                if not self._no_symlink_components(directory, path):
                    continue
                if self._same_regular(path, dev, ino, digest):
                    with contextlib.suppress(OSError):
                        path.unlink(missing_ok=True)
            created_dirs = sorted(
                record["created_dirs"], key=lambda item: item.count("/"), reverse=True
            )
            for rel_dir in created_dirs:
                candidate = directory / rel_dir
                if not self._no_symlink_components(directory, candidate):
                    continue
                if candidate.is_symlink() or not candidate.is_dir():
                    continue
                with contextlib.suppress(OSError):
                    candidate.rmdir()
            if not record["existed"]:
                with contextlib.suppress(OSError):
                    directory.rmdir()
        for path, (data, written_sha) in self.backups.items():
            if not self._no_symlink_components(self.root, path):
                continue
            if self._regular_sha(path) == written_sha:
                with contextlib.suppress(OSError):
                    path.parent.mkdir(parents=True, exist_ok=True)
                    atomic_write_bytes(path, data, overwrite=True)
        for path, (digest, dev, ino) in reversed(list(self.created_files.items())):
            if not self._no_symlink_components(self.root, path):
                continue
            if self._same_regular(path, dev, ino, digest):
                with contextlib.suppress(OSError):
                    path.unlink(missing_ok=True)
        for directory in sorted(set(self.created_dirs), key=lambda p: len(p.parts), reverse=True):
            if directory.is_symlink():
                continue
            if not self._no_symlink_components(self.root, directory):
                continue
            with contextlib.suppress(OSError):
                directory.rmdir()
        for record in reversed(self.skill_dirs):
            ancestors = sorted(record["ancestors"], key=lambda p: len(p.parts), reverse=True)
            for ancestor in ancestors:
                if ancestor.is_symlink():
                    continue
                if not self._no_symlink_components(self.root, ancestor):
                    continue
                with contextlib.suppress(OSError):
                    ancestor.rmdir()
        self.commit()


def run_init(
    config: AppConfig,
    *,
    path: Path | None = None,
    template: str | None = None,
    no_mcp: bool = False,
    dry_run: bool = False,
    managed: bool = False,
) -> Result[dict[str, Any]]:
    root_raw = path if path is not None else config.cwd
    root_path = Path(root_raw).expanduser()
    if not root_path.exists() or not root_path.is_dir():
        raise UsageError(f"project directory does not exist or is not a directory: {root_path}")
    root = root_path.resolve()
    selection = project_module.resolve_project_selection(
        root,
        explicit_template=template,
        existing_name=_infer_existing_name(root),
    )
    template_id = selection.template
    names = selection.names
    metadata_conflicts = list(selection.conflicts)
    manifest = load_template(template_id)
    variant = _require_variant(manifest, "managed" if managed else selection.variant)
    nvim_adapter = _require_neovim(config, minimum_version=manifest.min_nvim)
    pilot = None if no_mcp else mcp.precheck_nvim_pilot(config)
    rendered = _render(manifest, names, variant)
    validate_rendered_lua_syntax(nvim_adapter, rendered, env=minimal_env(config.env))

    conflicts: list[dict[str, str]] = list(metadata_conflicts)
    file_entries: list[dict[str, str]] = []
    creates: list[tuple[str, str, str]] = []  # path, content, role
    config_updates: list[tuple[str, str]] = []
    migration_differences: list[dict[str, str]] = []
    if selection.metadata is not None and variant != selection.variant:
        updated_metadata = project_module.metadata_content(
            template_id, names, generator_version=GENERATOR_VERSION, variant=variant
        )
        file_entries.append(
            {
                "path": PROJECT_METADATA,
                "role": "config",
                "status": "would_update" if dry_run else "update",
            }
        )
        if not dry_run:
            config_updates.append((PROJECT_METADATA, updated_metadata))

    for item in rendered.files:
        lexical_dest = root / item.path
        try:
            ensure_within_root(root, lexical_dest)
        except PathSafetyError:
            conflicts.append(
                {"path": item.path, "kind": "path_escape", "message": "path escapes project root"}
            )
            continue
        dest = lexical_dest
        if not os.path.lexists(dest):
            creates.append((item.path, item.content, item.role))
            file_entries.append({"path": item.path, "role": item.role, "status": "create"})
            continue
        if dest.is_symlink() or not dest.is_file():
            conflicts.append(
                {
                    "path": item.path,
                    "kind": "path_type_conflict",
                    "message": "existing path is a symlink or directory where a file is expected",
                }
            )
            continue
        existing = dest.read_bytes()
        if existing == item.content.encode("utf-8"):
            file_entries.append({"path": item.path, "role": item.role, "status": "unchanged"})
        elif item.role in {"implementation", "config"}:
            file_entries.append({"path": item.path, "role": item.role, "status": "preserved"})
        else:
            # Existing engineering files (README, rules, scripts, scenarios) are
            # user-owned. Preserve them and list them as migration differences
            # so init can still add genuinely missing files.
            migration_differences.append(
                {
                    "path": item.path,
                    "role": item.role,
                    "status": "preserved",
                    "reason": "existing engineering file differs from current template",
                }
            )
            file_entries.append({"path": item.path, "role": item.role, "status": "preserved"})

    mcp_data = _mcp_result_data(
        enabled=not no_mcp,
        installed=False,
        config_files=list(manifest.mcp_files),
        skill_dirs=list(manifest.mcp_skill_dirs),
        pilot=pilot,
    )
    skill_creates: dict[str, list[str]] = {}
    pre_skill_plans: dict[str, Any] = {}
    if not no_mcp and pilot is not None:
        config_plans = mcp.plan_mcp_configs(root)
        for plan in config_plans:
            if plan.status == "conflict":
                conflicts.append(
                    {
                        "path": plan.path,
                        "kind": "config_conflict",
                        "message": plan.message or "cannot merge configuration",
                    }
                )
            elif plan.status in {"create", "update"} and plan.content is not None:
                config_updates.append((plan.path, plan.content))
                file_entries.append({"path": plan.path, "role": "config", "status": plan.status})
            else:
                file_entries.append({"path": plan.path, "role": "config", "status": "unchanged"})
        for rel in manifest.mcp_skill_dirs:
            try:
                directory = safe_join(root, rel)
            except PathSafetyError as exc:
                conflicts.append(
                    {
                        "path": rel,
                        "kind": "path_escape",
                        "message": str(exc),
                    }
                )
                continue
            if directory.is_symlink():
                conflicts.append(
                    {
                        "path": rel,
                        "kind": "path_escape",
                        "message": "skills directory is a symbolic link",
                    }
                )
                continue
            project_names = pilot.listing.project_names
            plan = pilot.adapter.inspect_skills_dir(directory, names=project_names or None)
            if not plan.valid:
                raise EnvironmentProblemError(
                    f"failed to confirm existing skills in {rel}: "
                    f"{plan.parse_error or plan.stderr.strip() or 'unknown error'}",
                    code="skill_inspect_failed",
                    details={"directory": rel, "detail": plan.parse_error},
                )
            if plan.conflicts:
                for conflict_path in plan.conflicts:
                    conflicts.append(
                        {
                            "path": f"{rel}/{conflict_path}",
                            "kind": "skill_conflict",
                            "message": "existing skill file differs from nvim-pilot embedded copy",
                        }
                    )
            pre_skill_plans[rel] = plan
            skill_creates[rel] = list(plan.creates)
            skill_info = {
                "path": rel,
                "status": "conflict"
                if plan.conflicts
                else ("complete" if plan.complete else "pending_install"),
                "missing_files": len(plan.creates),
                "managed_files": len(plan.managed_files),
                "listed_skills": len(pilot.listing.entries),
                "project_skills": len(project_names),
                "optional_skills_missing": list(pilot.listing.optional_missing),
            }
            mcp_data["skills"][rel] = skill_info

    if conflicts:
        raise ScaffoldConflictError(
            f"init stopped: {len(conflicts)} conflict(s); no files were written",
            hint=(
                "Resolve or remove the conflicting entries, or inspect with --dry-run, then retry."
            ),
            details={"conflicts": conflicts, "project_root": str(root), "dry_run": dry_run},
        )

    migration_notes: list[str] = []
    if migration_differences and not (root / "scripts" / "lib" / "dependencies.lua").is_file():
        migration_notes.append(
            "existing scripts predate scripts/lib/dependencies.lua; kept unchanged; "
            "compare with a temporary fresh template and merge the --clean, profile "
            "restriction and smoke/test changes manually"
        )
    if migration_differences:
        migration_notes.append(
            "preserved "
            + ", ".join(item["path"] for item in migration_differences[:10])
            + (" ..." if len(migration_differences) > 10 else "")
        )

    if dry_run:
        dry_result = Result(
            data={
                "dry_run": True,
                "project_root": str(root),
                "template": manifest.id,
                "variant": variant,
                "names": names.to_dict(),
                "next_steps": ["lx sync --lua-version 5.1"],
                "migration_differences": migration_differences,
                "migration_notes": migration_notes,
                "files": [
                    {
                        **entry,
                        "status": "would_create"
                        if entry["status"] == "create"
                        else entry["status"],
                    }
                    for entry in file_entries
                ],
                "mcp": {**mcp_data, "planned": True},
                "conflicts": [],
            },
            message=(
                f"Dry run for existing project {root}: "
                f"{sum(1 for e in file_entries if e['status'] == 'create')} file(s) created, "
                f"{sum(1 for e in file_entries if e['status'] == 'preserved')} preserved, "
                f"{sum(1 for e in file_entries if e['status'] == 'unchanged')} unchanged, "
                f"{len(migration_differences)} migration difference(s)."
            )
            + _next_step_hint(dry_run=True),
        )
        _add_optional_skill_diagnostic(dry_result, pilot)
        return dry_result

    # Validate syntax again from a temp tree of rendered files (already done at render time).
    tx = _Transaction(root)
    try:
        for rel, content, _role in creates:
            tx.write_new(safe_join(root, rel), content)
        for rel, content in config_updates:
            tx.write_replace(safe_join(root, rel), content)
        if not no_mcp and pilot is not None:
            installed_counts: dict[str, int] = {}
            post_skill_plans: dict[str, Any] = {}
            for rel in manifest.mcp_skill_dirs:
                directory = safe_join(root, rel)
                pre_plan = pre_skill_plans[rel]
                existed = directory.is_dir()
                before = mcp.snapshot_files(directory)
                before_dirs = mcp.snapshot_dirs(directory)
                tx.record_skill_dir(
                    directory,
                    before,
                    existed,
                    managed_files=pre_plan.managed_files,
                    before_dirs=before_dirs,
                )
                project_names = pilot.listing.project_names
                try:
                    if skill_creates.get(rel):
                        result = pilot.adapter.install_skills(
                            directory, names=project_names or None
                        )
                        if not result.ok:
                            combined = f"{result.stdout}\n{result.stderr}".lower()
                            if result.returncode == 1 and "conflict" in combined:
                                raise ScaffoldConflictError(
                                    f"nvim-pilot reported conflicting files under {rel}",
                                    details={
                                        "conflicts": [{"path": rel, "kind": "skill_conflict"}]
                                    },
                                )
                            raise EnvironmentProblemError(
                                f"failed to install skills into {rel}: {result.summary()}",
                                code="skill_install_failed",
                            )
                finally:
                    tx.finish_skill_dir(directory)
                post_plan = pilot.adapter.inspect_skills_dir(directory, names=project_names or None)
                if not post_plan.valid:
                    raise EnvironmentProblemError(
                        f"skills directory {rel} could not be verified after install: "
                        f"{post_plan.parse_error or post_plan.stderr.strip() or 'unknown error'}",
                        code="skill_install_incomplete",
                    )
                post_skill_plans[rel] = post_plan
                installed_counts[rel] = len(post_plan.managed_files)
            problems = mcp.verify_skill_dirs(
                root,
                manifest.mcp_skill_dirs,
                post_skill_plans,
                pilot.listing.project_names,
                expected_plans=pre_skill_plans,
            )
            if problems:
                raise EnvironmentProblemError(
                    "skill verification failed: " + "; ".join(problems),
                    code="skill_install_incomplete",
                    details={"problems": problems},
                )
            mcp_data = _mcp_result_data(
                enabled=True,
                installed=True,
                config_files=list(manifest.mcp_files),
                skill_dirs=list(manifest.mcp_skill_dirs),
                skill_counts=installed_counts,
                pilot=pilot,
            )
        tx.commit()
    except Exception:
        tx.rollback()
        raise

    statuses = [entry["status"] for entry in file_entries]
    summary = (
        f"Initialized {root}: {statuses.count('create')} created, "
        f"{statuses.count('unchanged')} unchanged, {statuses.count('preserved')} preserved"
    )
    data = {
        "dry_run": False,
        "project_root": str(root),
        "template": manifest.id,
        "variant": variant,
        "names": names.to_dict(),
        "next_steps": ["lx sync --lua-version 5.1"],
        "migration_differences": migration_differences,
        "migration_notes": migration_notes,
        "files": file_entries,
        "mcp": mcp_data,
        "conflicts": [],
    }
    result = Result(
        data=data,
        message=summary
        + (
            f", {len(migration_differences)} migration difference(s) preserved"
            if migration_differences
            else ""
        )
        + (
            "\nMCP configs/skills installed; client trust confirmation is still required."
            if not no_mcp
            else "\nMCP configs/skills skipped (--no-mcp)."
        )
        + _next_step_hint(dry_run=False),
    )
    if migration_differences:
        result.add_diagnostic(
            "warning",
            "migration_differences",
            "; ".join(migration_notes)
            or "existing engineering files differ from the current template and were preserved",
        )
    _add_optional_skill_diagnostic(result, pilot)
    return result


__all__ = ["run_init", "run_new", "run_templates"]
