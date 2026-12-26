"""Publish planning: dry-run by default, real uploads intentionally disabled."""

from __future__ import annotations

import hashlib
import tomllib
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from nvim_forge.adapters import GitAdapter, minimal_env
from nvim_forge.config import AppConfig
from nvim_forge.errors import (
    EXIT_BUILD,
    EXIT_OK,
    UsageError,
)
from nvim_forge.paths import safe_join
from nvim_forge.result import DiagnosticLevel, Result
from nvim_forge.workflows.build import (
    PACKAGE_RE,
    VERSION_RE,
    load_artifacts_manifest,
    resolve_existing_release_tag,
)
from nvim_forge.workflows.isolated_env import resolve_project_root
from nvim_forge.workflows.sync import lock_sha256

TARGETS = ("git", "luarocks")


@dataclass
class _PublishContext:
    root: Path
    package: str
    version: str
    publishable: bool
    restrictions: list[str] = field(default_factory=list)
    warnings: list[dict[str, str]] = field(default_factory=list)
    diagnostics: list[tuple[DiagnosticLevel, str, str]] = field(default_factory=list)

    def warn(self, code: str, message: str) -> None:
        self.warnings.append({"code": code, "message": message})
        self.diagnostics.append(("warning", code, message))


def _project_root(config: AppConfig) -> Path:
    return resolve_project_root(config)


def _load_context(
    root: Path, *, version_override: str | None
) -> tuple[_PublishContext | None, Result[dict[str, Any]] | None]:
    lux_path = root / "lux.toml"
    if not lux_path.is_file() or lux_path.is_symlink():
        return None, _error_result(root, "publish_validation", "lux.toml is missing")
    try:
        manifest = tomllib.loads(lux_path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as exc:
        return None, _error_result(root, "publish_validation", f"lux.toml is invalid: {exc}")
    package = manifest.get("package")
    if not isinstance(package, str) or not PACKAGE_RE.match(package):
        return None, _error_result(
            root, "publish_validation", "lux.toml has an invalid package name"
        )
    manifest_version = manifest.get("version")
    if not isinstance(manifest_version, str):
        return None, _error_result(root, "publish_validation", "lux.toml version is missing")
    version = version_override or manifest_version
    if not VERSION_RE.fullmatch(version):
        raise UsageError(
            f"invalid release version: {version!r}",
            hint="Use a concrete release version such as 0.1.0.",
        )
    context = _PublishContext(root=root, package=package, version=version, publishable=True)
    dependencies = manifest.get("dependencies") or {}
    if not isinstance(dependencies, dict):
        return None, _error_result(
            root, "publish_validation", "lux.toml [dependencies] must be a table"
        )
    for name, spec in sorted(dependencies.items()):
        if isinstance(spec, str):
            continue
        if isinstance(spec, dict) and ("git" in spec or "path" in spec):
            context.publishable = False
            source = str(spec.get("git") or spec.get("path"))
            version_spec = str(spec.get("version") or "")
            context.restrictions.append(
                f"runtime dependency {name!r} is Git/local-only ({source}"
                f"{' @ ' + version_spec if version_spec else ''}); "
                "cannot be published to LuaRocks"
            )
        else:
            context.publishable = False
            context.restrictions.append(
                f"runtime dependency {name!r} has an unsupported source specification"
            )
    source = manifest.get("source")
    if isinstance(source, dict) and isinstance(source.get("url"), str) and "OWNER" in source["url"]:
        context.warn(
            "source_owner_placeholder",
            "lux.toml source URL still contains the OWNER placeholder; replace it "
            "before publishing",
        )
    return context, None


def _error_result(
    root: Path,
    code: str,
    message: str,
    *,
    exit_code: int = EXIT_BUILD,
    context: _PublishContext | None = None,
    extra: dict[str, Any] | None = None,
) -> Result[dict[str, Any]]:
    data: dict[str, Any] = {
        "mode": "dry-run",
        "project_root": str(root),
        "package": context.package if context else None,
        "version": context.version if context else None,
        "targets": [],
        "commands": [],
        "artifacts": [],
        "executed": False,
        "side_effects": [],
        "publish_performed": False,
        "ready": False,
        "blocking_reasons": [message],
    }
    if extra:
        data.update(extra)
    result = Result(data=data, exit_code=exit_code, message=f"publish: {message}")
    result.add_diagnostic("error", code, message)
    if context is not None:
        for level, diag_code, text in context.diagnostics:
            result.add_diagnostic(level, diag_code, text)
    return result


def _verify_artifacts(
    root: Path, context: _PublishContext
) -> tuple[list[dict[str, Any]] | None, dict[str, Any] | None, str | None]:
    manifest = load_artifacts_manifest(root)
    if manifest is None:
        manifest_path = root / "dist" / "manifest.json"
        if manifest_path.exists():
            return None, None, "dist/manifest.json exists but is not a valid nvim-forge manifest"
        context.warn(
            "artifacts_missing",
            "dist/manifest.json is missing; run `nvim-forge build` before publishing",
        )
        return [], None, None
    if manifest.get("version") != context.version:
        return (
            None,
            None,
            f"artifact manifest version {manifest.get('version')!r} does not match "
            f"publish version {context.version!r}",
        )
    if manifest.get("package") != context.package:
        return (
            None,
            None,
            f"artifact manifest package {manifest.get('package')!r} does not match "
            f"lux.toml package {context.package!r}",
        )
    artifacts = manifest.get("artifacts")
    if not isinstance(artifacts, list) or not artifacts:
        return None, None, "artifact manifest does not list any artifacts"
    dist = root / "dist"
    verified: list[dict[str, Any]] = []
    for artifact in artifacts:
        if not isinstance(artifact, dict):
            return None, None, "artifact manifest contains an invalid entry"
        name = artifact.get("name")
        if not isinstance(name, str) or not name:
            return None, None, "artifact manifest entry is missing a name"
        try:
            path = safe_join(dist, name)
        except Exception as exc:
            return None, None, f"unsafe artifact path {name!r}: {exc}"
        if not path.is_file() or path.is_symlink():
            return None, None, f"artifact is missing: dist/{name}"
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        if digest != artifact.get("sha256"):
            return None, None, f"artifact hash mismatch: dist/{name}"
        verified.append(dict(artifact))
    return verified, manifest, None


def _resolve_publish_tag(config: AppConfig, root: Path, version: str) -> tuple[str, bool]:
    git = config.tools.git
    if git:
        adapter = GitAdapter(git, env=minimal_env(config.env))
        if adapter.is_available() and adapter.is_repo(root):
            return resolve_existing_release_tag(adapter, root, version)
    return f"v{version}", False


def _planned_commands(
    context: _PublishContext,
    selected_targets: list[str],
    artifacts: list[dict[str, Any]],
    manifest: dict[str, Any] | None,
    *,
    tag: str,
    tag_exists: bool,
) -> list[dict[str, Any]]:
    commands: list[dict[str, Any]] = []
    if not artifacts and not tag_exists:
        commands.append(
            {
                "target": "git",
                "argv": ["git", "tag", tag],
                "description": "create the release tag at HEAD before building",
            }
        )
    if not artifacts:
        commands.append(
            {
                "target": "build",
                "argv": ["nvim-forge", "build", "--version", context.version],
                "description": "produce dist/ artifacts and artifact manifest",
            }
        )
    if "git" in selected_targets:
        if artifacts and not tag_exists:
            commands.append(
                {
                    "target": "git",
                    "argv": ["git", "tag", tag],
                    "description": "create the release tag at HEAD",
                }
            )
        commands.append(
            {
                "target": "git",
                "argv": ["git", "push", "origin", tag],
                "description": "push the release tag (manual step; never run by dry-run)",
            }
        )
    if "luarocks" in selected_targets:
        rockspec = f"dist/{context.package}-{context.version}-1.rockspec"
        commands.append(
            {
                "target": "luarocks",
                "argv": [
                    "luarocks",
                    "upload",
                    rockspec,
                    "--api-key",
                    "$LUAROCKS_API_KEY",
                ],
                "description": "upload the rockspec to luarocks.org (requires LUAROCKS_API_KEY)",
                "requires_env": ["LUAROCKS_API_KEY"],
            }
        )
        _ = manifest
    return commands


def _targets(
    context: _PublishContext, requested: str
) -> tuple[list[dict[str, Any]], list[str], str | None]:
    desired = ["git", "luarocks"] if requested == "all" else [requested]
    targets: list[dict[str, Any]] = []
    selected: list[str] = []
    blocked_error: str | None = None
    for name in desired:
        if name == "luarocks" and not context.publishable:
            reason = "; ".join(context.restrictions) or "project is not LuaRocks publishable"
            targets.append({"name": "luarocks", "status": "blocked", "reason": reason})
            if requested == "luarocks":
                blocked_error = reason
            continue
        targets.append({"name": name, "status": "planned"})
        selected.append(name)
    return targets, selected, blocked_error


def _validated_verification(manifest: dict[str, Any], source_commit: str) -> tuple[bool, list[str]]:
    problems: list[str] = []
    verification = manifest.get("verification")
    if not isinstance(verification, dict):
        return False, ["release manifest is missing verification evidence"]
    if verification.get("status") != "passed":
        problems.append(
            f"verification evidence status is {verification.get('status')!r}, expected 'passed'"
        )
    if verification.get("source") != "git":
        problems.append("verification evidence source is not 'git'")
    if verification.get("manager") != "all":
        problems.append("verification evidence did not run both managers (manager != 'all')")
    if not isinstance(verification.get("commit"), str) or (
        verification.get("commit", "").lower() != source_commit.lower()
    ):
        problems.append(
            f"verification evidence commit {verification.get('commit')!r} does not match "
            f"source commit {source_commit}"
        )
    managers = verification.get("managers")
    if not isinstance(managers, list):
        return False, [*problems, "verification evidence is missing manager results"]
    by_name: dict[str, dict[str, Any]] = {}
    for item in managers:
        if isinstance(item, dict) and isinstance(item.get("manager"), str):
            by_name[item["manager"]] = item
    for name in ("lazy", "vim-plug"):
        item = by_name.get(name)
        if item is None:
            problems.append(f"verification evidence is missing manager {name}")
            continue
        if item.get("status") != "passed":
            problems.append(f"manager {name} verification status is {item.get('status')!r}")
        if item.get("source") != "git":
            problems.append(f"manager {name} verification source is not 'git'")
        commit = item.get("commit")
        if not isinstance(commit, str) or commit.lower() != source_commit.lower():
            problems.append(
                f"manager {name} verification commit {commit!r} does not match "
                f"source commit {source_commit}"
            )
        cleanup = item.get("cleanup")
        if not isinstance(cleanup, dict) or cleanup.get("status") != "passed":
            problems.append(f"manager {name} verification cleanup did not pass")
        stages = item.get("stages")
        if isinstance(stages, list):
            for stage in stages:
                if not isinstance(stage, dict) or stage.get("status") != "passed":
                    stage_name = stage.get("name") if isinstance(stage, dict) else "unknown"
                    problems.append(
                        f"manager {name} verification stage {stage_name!r} is not passed"
                    )
    return not problems, problems


def _assess_readiness(
    config: AppConfig,
    root: Path,
    context: _PublishContext,
    manifest: dict[str, Any] | None,
    artifacts: list[dict[str, Any]],
    *,
    tag: str,
    tag_exists: bool,
) -> tuple[bool, list[str], dict[str, Any]]:
    blockers: list[str] = []
    checks: dict[str, Any] = {
        "manifest": manifest is not None,
        "strict_release": False,
        "source_tag": False,
        "head": False,
        "lock": False,
        "artifacts": bool(artifacts),
        "verification": False,
        "owner_placeholder": False,
    }
    if manifest is None:
        blockers.append("dist/manifest.json is missing; run `nvim-forge build --release`")
        return False, blockers, checks
    if manifest.get("version") != context.version:
        blockers.append(
            f"artifact manifest version {manifest.get('version')!r} does not match "
            f"publish version {context.version!r}"
        )
    strict = bool(manifest.get("strict_release")) and manifest.get("source_mode") == "git"
    checks["strict_release"] = strict
    if not strict:
        blockers.append("build manifest was not produced by a strict `nvim-forge build --release`")
    owner_placeholder = any(
        warning.get("code") == "source_owner_placeholder" for warning in context.warnings
    )
    checks["owner_placeholder"] = owner_placeholder
    if owner_placeholder:
        blockers.append("lux.toml source URL still contains the OWNER placeholder")
    if context.package and manifest.get("package") != context.package:
        blockers.append(
            f"artifact manifest package {manifest.get('package')!r} does not match "
            f"lux.toml package {context.package!r}"
        )

    source_tag = manifest.get("source_tag")
    source_commit = manifest.get("source_commit")
    if strict and (not isinstance(source_tag, str) or not isinstance(source_commit, str)):
        blockers.append("strict release manifest is missing source_tag/source_commit")
    if isinstance(source_tag, str) and isinstance(source_commit, str) and source_commit:
        git = config.tools.git
        adapter = GitAdapter(git, env=minimal_env(config.env)) if git else None
        if adapter is None or not adapter.is_available():
            blockers.append("git is required to verify the local release tag and HEAD commit")
        elif not adapter.is_repo(root):
            blockers.append("project is not a Git repository; cannot verify release tag/HEAD")
        else:
            actual_tag_commit = adapter.tag_commit(root, source_tag)
            head = adapter.rev_parse(root)
            tag_matches = bool(
                actual_tag_commit and actual_tag_commit.lower() == source_commit.lower()
            )
            head_matches = bool(head and head.lower() == source_commit.lower())
            checks["source_tag"] = {
                "expected": source_commit,
                "tag": source_tag,
                "actual_commit": actual_tag_commit,
                "matches": tag_matches,
                "publish_tag": tag,
                "publish_tag_exists": tag_exists,
            }
            checks["head"] = {
                "expected": source_commit,
                "actual_commit": head,
                "matches": head_matches,
            }
            if not tag_matches:
                blockers.append(
                    f"release tag {source_tag} does not match source commit {source_commit} "
                    f"(actual {actual_tag_commit or 'missing'})"
                )
            if not head_matches:
                blockers.append(
                    f"current HEAD {head or 'unknown'} does not match release commit "
                    f"{source_commit}"
                )
    lock = manifest.get("lock")
    expected_lock_sha = None
    if isinstance(lock, dict):
        expected_lock_sha = lock.get("sha256") if isinstance(lock.get("sha256"), str) else None
    if expected_lock_sha is None:
        blockers.append("release manifest is missing lock evidence")
    else:
        actual_lock_sha = lock_sha256(root)
        lock_matches = actual_lock_sha == expected_lock_sha
        checks["lock"] = {
            "expected": expected_lock_sha,
            "actual": actual_lock_sha,
            "matches": lock_matches,
            "path": "lux.lock",
        }
        if not lock_matches:
            blockers.append(
                f"lux.lock sha256 mismatch: manifest {expected_lock_sha}, current "
                f"{actual_lock_sha or 'missing'}"
            )
    if not artifacts:
        blockers.append("verified dist/ artifacts are missing")
    verification_ok, verification_problems = (
        _validated_verification(manifest, source_commit)
        if isinstance(source_commit, str)
        else (False, ["release manifest is missing source_commit"])
    )
    checks["verification"] = verification_ok
    if not verification_ok:
        blockers.extend(verification_problems or ["verification evidence is invalid"])
    stages = manifest.get("stages")
    if isinstance(stages, dict):
        for name, status in sorted(stages.items()):
            if status != "passed":
                blockers.append(f"release stage {name!r} is {status!r}, not 'passed'")
    elif strict:
        blockers.append("release manifest is missing required stage evidence")
    return not blockers, blockers, checks


def run_publish(
    config: AppConfig,
    *,
    dry_run: bool = False,
    execute: bool = False,
    confirm: bool = False,
    target: str = "all",
    version: str | None = None,
) -> Result[dict[str, Any]]:
    """Plan publishing; dry-run never executes commands or contacts the network."""
    if target not in (*TARGETS, "all"):
        raise UsageError(
            f"unknown publish target: {target!r}",
            hint=f"Supported targets: {', '.join((*TARGETS, 'all'))}",
        )
    if dry_run and execute:
        raise UsageError("--dry-run and --execute are mutually exclusive")
    if version is not None and not VERSION_RE.fullmatch(version):
        raise UsageError(
            f"invalid release version: {version!r}",
            hint="Use a concrete release version such as 0.1.0.",
        )
    root = _project_root(config)
    context, failure = _load_context(root, version_override=version)
    if failure is not None or context is None:
        assert failure is not None
        return failure
    mode = "execute" if execute else "dry-run"
    targets, selected, blocked_error = _targets(context, target)
    if blocked_error:
        return _error_result(
            root,
            "publish_restricted",
            f"LuaRocks target is blocked: {blocked_error}",
            context=context,
            extra={"mode": mode, "targets": targets, "restrictions": context.restrictions},
        )
    artifacts, manifest, artifact_error = _verify_artifacts(root, context)
    if artifact_error or artifacts is None or (execute and not artifacts):
        message = (
            artifact_error
            or "dist/manifest.json is missing; run `nvim-forge build` before publishing"
        )
        return _error_result(
            root,
            "artifacts_invalid",
            message,
            context=context,
            extra={
                "mode": mode,
                "targets": targets,
                "restrictions": context.restrictions,
            },
        )
    tag, tag_exists = _resolve_publish_tag(config, root, context.version)
    commands = _planned_commands(
        context, selected, artifacts, manifest, tag=tag, tag_exists=tag_exists
    )
    ready, blocking_reasons, checks = _assess_readiness(
        config,
        root,
        context,
        manifest,
        artifacts,
        tag=tag,
        tag_exists=tag_exists,
    )
    release_evidence = {
        "source_mode": manifest.get("source_mode") if manifest else None,
        "source_tag": manifest.get("source_tag") if manifest else None,
        "source_commit": manifest.get("source_commit") if manifest else None,
        "strict_release": bool(manifest.get("strict_release")) if manifest else False,
        "lock": manifest.get("lock") if manifest else None,
        "verification": manifest.get("verification") if manifest else None,
    }
    data: dict[str, Any] = {
        "mode": mode,
        "project_root": str(root),
        "package": context.package,
        "version": context.version,
        "release_tag": tag,
        "release_tag_exists": tag_exists,
        "targets": targets,
        "commands": commands,
        "artifacts": artifacts,
        "artifact_manifest_path": "dist/manifest.json" if manifest else None,
        "artifact_manifest_schema": manifest.get("schema_version") if manifest else None,
        "restrictions": context.restrictions,
        "luarocks_publishable": context.publishable,
        "executed": False,
        "side_effects": [],
        "publish_performed": False,
        "requires_confirmation": True,
        "credentials_required": ["LUAROCKS_API_KEY"] if "luarocks" in selected else [],
        "warnings": context.warnings,
        "ready": ready,
        "blocking_reasons": blocking_reasons,
        "checks": checks,
        "source_mode": release_evidence["source_mode"],
        "source_tag": release_evidence["source_tag"],
        "source_commit": release_evidence["source_commit"],
        "lock": release_evidence["lock"],
        "verification": release_evidence["verification"],
        "evidence": release_evidence,
    }
    if execute:
        if not confirm:
            raise UsageError(
                "publish --execute requires explicit confirmation with --confirm",
                code="confirmation_required",
                hint=(
                    "Review the dry-run plan first, then re-run with --execute --confirm. "
                    "No external action was performed."
                ),
            )
        result = Result(
            data=data,
            exit_code=EXIT_BUILD,
            message=(
                "publish: real uploads are intentionally disabled in this release; "
                "no network request, tag or upload was performed. Follow the publish "
                "runbook manually with the planned commands."
            ),
        )
        result.add_diagnostic(
            "error",
            "publish_not_performed",
            "real publishing is disabled in this build; no side effects occurred",
        )
        for level, code, message in context.diagnostics:
            result.add_diagnostic(level, code, message)
        return result

    result = Result(
        data=data,
        exit_code=EXIT_OK,
        message=(
            f"publish dry-run for {context.package} {context.version}: "
            f"{len(commands)} planned command(s), {len(artifacts)} artifact(s); "
            f"ready={'yes' if ready else 'no'}; no commands executed"
        ),
    )
    if not ready:
        result.add_diagnostic(
            "warning",
            "publish_not_ready",
            "; ".join(blocking_reasons[:5]) + (" ..." if len(blocking_reasons) > 5 else ""),
        )
    for level, code, message in context.diagnostics:
        result.add_diagnostic(level, code, message)
    return result
