from __future__ import annotations

import hashlib
import json
import os
import shutil
from pathlib import Path

import pytest

from nvim_forge.adapters import CommandRunner, minimal_env
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.errors import EXIT_BUILD, EXIT_OK, EXIT_USAGE, UsageError
from nvim_forge.workflows.build import load_artifacts_manifest
from nvim_forge.workflows.publish import run_publish
from nvim_forge.workflows.release_artifacts import (
    ARTIFACT_MANIFEST_SCHEMA,
    normalize_rockspec,
)


def _snapshot(root: Path) -> dict[str, bytes | str]:
    snapshot: dict[str, bytes | str] = {}
    for path in sorted(root.rglob("*")):
        rel = path.relative_to(root).as_posix()
        if path.is_symlink():
            snapshot[rel] = "symlink:" + os.readlink(path)
        elif path.is_dir():
            snapshot[rel] = "dir"
        else:
            snapshot[rel] = path.read_bytes()
    return snapshot


def _config(root: Path) -> AppConfig:
    return AppConfig(cwd=root, env={"PATH": ""}, tools=ToolPaths())


def _make_manifest(root: Path, version: str, *, package: str = "demo") -> dict[str, object]:
    dist = root / "dist"
    dist.mkdir(exist_ok=True)
    rockspec = f"rockspec_format = '3.1'\npackage = '{package}'\nversion = '{version}-1'\n"
    source = b"fake-source-archive"
    artifacts = [
        {
            "name": f"{package}-{version}-1.rockspec",
            "version": version,
            "sha256": hashlib.sha256(rockspec.encode()).hexdigest(),
            "size": len(rockspec),
            "purpose": "luarocks-rockspec",
            "path": f"dist/{package}-{version}-1.rockspec",
            "publishable": True,
        },
        {
            "name": f"{package}-{version}.tar.gz",
            "version": version,
            "sha256": hashlib.sha256(source).hexdigest(),
            "size": len(source),
            "purpose": "source-archive",
            "path": f"dist/{package}-{version}.tar.gz",
            "publishable": True,
        },
    ]
    (dist / f"{package}-{version}-1.rockspec").write_text(rockspec, encoding="utf-8")
    (dist / f"{package}-{version}.tar.gz").write_bytes(source)
    manifest: dict[str, object] = {
        "schema_version": ARTIFACT_MANIFEST_SCHEMA,
        "package": package,
        "version": version,
        "artifacts": artifacts,
        "luarocks_publishable": True,
        "restrictions": [],
    }
    (dist / "manifest.json").write_text(json.dumps(manifest), encoding="utf-8")
    return manifest


def _make_project(
    root: Path,
    *,
    git_only: bool = False,
    with_artifacts: bool = True,
    version: str = "0.1.0",
) -> None:
    root.mkdir(parents=True, exist_ok=True)
    dep = (
        '\n[dependencies.morph-nvim]\ngit = "github:jrop/morph.nvim"\nversion = "v0.2.4"\n'
        if git_only
        else ""
    )
    (root / "lux.toml").write_text(
        f'package = "demo"\nversion = "{version}"\nlua = ">=5.1"\n\n'
        '[source]\nurl = "https://github.com/OWNER/demo/archive/refs/tags/$(REF).tar.gz"\n\n'
        '[build]\ntype = "builtin"\n\n[build.modules]\ndemo = "lua/demo/init.lua"\n'
        f"{dep}",
        encoding="utf-8",
    )
    (root / "lua" / "demo").mkdir(parents=True, exist_ok=True)
    (root / "lua" / "demo" / "init.lua").write_text("return {}\n", encoding="utf-8")
    if with_artifacts:
        _make_manifest(root, version)


def test_normalize_rockspec_sorts_modules_deterministically() -> None:
    text = (
        'rockspec_format = "3.1"\n'
        "build = {\n"
        '\ttype = "builtin",\n'
        "\tmodules = {\n"
        '\t\t["demo.health"] = "lua/demo/health.lua",\n'
        '\t\tdemo = "lua/demo/init.lua",\n'
        '\t\t["demo.config"] = "lua/demo/config.lua",\n'
        "\t},\n"
        "}\n"
    )
    normalized = normalize_rockspec(text)
    lines = normalized.splitlines()
    module_lines = lines[4:7]
    assert module_lines == sorted(module_lines)
    assert normalize_rockspec(normalized) == normalized


def test_publish_defaults_to_dry_run_without_side_effects(tmp_path: Path) -> None:
    _make_project(tmp_path)
    before = _snapshot(tmp_path)
    result = run_publish(_config(tmp_path))
    assert result.ok, result.message
    assert _snapshot(tmp_path) == before
    data = result.data or {}
    assert data["mode"] == "dry-run"
    assert data["executed"] is False
    assert data["publish_performed"] is False
    assert data["side_effects"] == []
    assert data["targets"] == [
        {"name": "git", "status": "planned"},
        {"name": "luarocks", "status": "planned"},
    ]
    argvs = [command["argv"] for command in data["commands"]]
    assert ["git", "tag", "v0.1.0"] in argvs
    assert ["git", "push", "origin", "v0.1.0"] in argvs
    assert any(argv[:3] == ["luarocks", "upload", "dist/demo-0.1.0-1.rockspec"] for argv in argvs)
    assert [artifact["name"] for artifact in data["artifacts"]] == [
        "demo-0.1.0-1.rockspec",
        "demo-0.1.0.tar.gz",
    ]
    assert data["artifact_manifest_path"] == "dist/manifest.json"


def test_publish_execute_requires_explicit_confirmation(tmp_path: Path) -> None:
    _make_project(tmp_path)
    before = _snapshot(tmp_path)
    with pytest.raises(UsageError) as excinfo:
        run_publish(_config(tmp_path), execute=True)
    assert excinfo.value.code == "confirmation_required"
    assert excinfo.value.exit_code == EXIT_USAGE
    assert _snapshot(tmp_path) == before

    result = run_publish(_config(tmp_path), execute=True, confirm=True)
    assert result.exit_code == EXIT_BUILD
    assert result.data is not None
    assert result.data["executed"] is False
    assert result.data["publish_performed"] is False
    assert result.data["mode"] == "execute"
    assert any(d.code == "publish_not_performed" for d in result.diagnostics)
    assert _snapshot(tmp_path) == before


def test_publish_git_only_project_blocks_luarocks_target(tmp_path: Path) -> None:
    _make_project(tmp_path, git_only=True)
    before = _snapshot(tmp_path)
    dry = run_publish(_config(tmp_path))
    assert dry.ok, dry.message
    assert dry.data is not None
    assert dry.data["luarocks_publishable"] is False
    assert dry.data["targets"] == [
        {"name": "git", "status": "planned"},
        {"name": "luarocks", "status": "blocked", "reason": dry.data["restrictions"][0]},
    ]
    assert all(command["target"] != "luarocks" for command in dry.data["commands"])
    assert any("Git/local-only" in item for item in dry.data["restrictions"])
    assert any(d.code == "source_owner_placeholder" for d in dry.diagnostics)

    # Replacing the OWNER placeholder removes only that warning; Git-only block remains.
    lux_path = tmp_path / "lux.toml"
    lux_text = lux_path.read_text(encoding="utf-8")
    assert "OWNER" in lux_text
    lux_path.write_text(lux_text.replace("OWNER", "acme"), encoding="utf-8")
    replaced = run_publish(_config(tmp_path))
    assert replaced.ok, replaced.message
    assert replaced.data is not None
    assert replaced.data["luarocks_publishable"] is False
    replaced_targets = {item["name"]: item for item in replaced.data["targets"]}
    assert replaced_targets["luarocks"]["status"] == "blocked"
    assert not any(d.code == "source_owner_placeholder" for d in replaced.diagnostics)
    before = _snapshot(tmp_path)

    restricted = run_publish(_config(tmp_path), target="luarocks")
    assert restricted.exit_code == EXIT_BUILD
    assert any(d.code == "publish_restricted" for d in restricted.diagnostics)
    assert restricted.data is not None
    assert restricted.data["executed"] is False
    assert any(d.code == "publish_restricted" for d in restricted.diagnostics)

    git_only = run_publish(_config(tmp_path), target="git")
    assert git_only.ok
    assert git_only.data is not None
    assert git_only.data["credentials_required"] == []
    assert _snapshot(tmp_path) == before


def test_publish_missing_artifacts_plans_build_and_blocks_execute(tmp_path: Path) -> None:
    _make_project(tmp_path, with_artifacts=False)
    before = _snapshot(tmp_path)
    dry = run_publish(_config(tmp_path))
    assert dry.ok, dry.message
    assert dry.data is not None
    assert dry.data["artifacts"] == []
    assert dry.data["commands"][0]["target"] == "git"
    assert dry.data["commands"][0]["argv"] == ["git", "tag", "v0.1.0"]
    assert dry.data["commands"][1]["target"] == "build"
    assert any(d.code == "artifacts_missing" for d in dry.diagnostics)
    assert _snapshot(tmp_path) == before

    attempted = run_publish(_config(tmp_path), execute=True, confirm=True)
    assert attempted.exit_code == EXIT_BUILD
    assert any(d.code == "artifacts_invalid" for d in attempted.diagnostics)
    assert _snapshot(tmp_path) == before


@pytest.mark.parametrize(
    "case", ["tampered", "version_mismatch", "invalid_json", "package_mismatch"]
)
def test_publish_rejects_invalid_artifacts_without_side_effects(tmp_path: Path, case: str) -> None:
    _make_project(tmp_path)
    if case == "tampered":
        (tmp_path / "dist" / "demo-0.1.0.tar.gz").write_bytes(b"tampered")
    elif case == "version_mismatch":
        result = run_publish(_config(tmp_path), version="0.2.0")
        assert result.exit_code == EXIT_BUILD
        assert any(d.code == "artifacts_invalid" for d in result.diagnostics)
        return
    elif case == "invalid_json":
        (tmp_path / "dist" / "manifest.json").write_text("{not json", encoding="utf-8")
    elif case == "package_mismatch":
        manifest = json.loads((tmp_path / "dist" / "manifest.json").read_text(encoding="utf-8"))
        manifest["package"] = "other"
        (tmp_path / "dist" / "manifest.json").write_text(json.dumps(manifest), encoding="utf-8")
    before = _snapshot(tmp_path)
    result = run_publish(_config(tmp_path))
    assert result.exit_code == EXIT_BUILD
    assert any(d.code == "artifacts_invalid" for d in result.diagnostics)
    assert _snapshot(tmp_path) == before


def test_publish_rejects_conflicting_flags_and_unknown_target(tmp_path: Path) -> None:
    _make_project(tmp_path)
    with pytest.raises(UsageError):
        run_publish(_config(tmp_path), dry_run=True, execute=True)
    with pytest.raises(UsageError):
        run_publish(_config(tmp_path), target="bogus")
    with pytest.raises(UsageError):
        run_publish(_config(tmp_path), version="not-a-version")
    with pytest.raises(UsageError):
        run_publish(_config(tmp_path / "missing"))


def test_publish_reuses_existing_unprefixed_tag_and_orders_tag_before_build(
    tmp_path: Path,
) -> None:
    git = shutil.which("git")
    if not git:
        pytest.skip("git executable not available")
    _make_project(tmp_path, with_artifacts=False)
    runner = CommandRunner()
    env = minimal_env(dict(os.environ))
    for args in (
        ["init", "-q"],
        ["add", "-A"],
        [
            "-c",
            "user.name=Forge Test",
            "-c",
            "user.email=forge@example.invalid",
            "commit",
            "-qm",
            "snapshot",
        ],
        ["tag", "0.1.0"],
    ):
        result = runner.run([git, *args], cwd=tmp_path, env=env, timeout=30)
        assert result.ok, result.stderr
    config = AppConfig(
        cwd=tmp_path,
        env=env,
        tools=ToolPaths(git=git),
    )
    result = run_publish(config, target="git")
    assert result.ok, result.message
    assert result.data is not None
    assert result.data["release_tag"] == "0.1.0"
    assert result.data["release_tag_exists"] is True
    commands = result.data["commands"]
    assert commands[0]["target"] == "build"
    assert ["git", "push", "origin", "0.1.0"] in [item["argv"] for item in commands]
    assert not any(item["argv"] == ["git", "tag", "0.1.0"] for item in commands)

    _make_manifest(tmp_path, "0.1.0")
    result2 = run_publish(config, target="git")
    assert result2.ok, result2.message
    assert result2.data is not None
    assert result2.data["release_tag"] == "0.1.0"
    assert [item["argv"] for item in result2.data["commands"]] == [
        ["git", "push", "origin", "0.1.0"]
    ]


def test_load_artifacts_manifest_handles_bad_schema(tmp_path: Path) -> None:
    assert load_artifacts_manifest(tmp_path) is None
    dist = tmp_path / "dist"
    dist.mkdir()
    (dist / "manifest.json").write_text("[]", encoding="utf-8")
    assert load_artifacts_manifest(tmp_path) is None
    (dist / "manifest.json").write_text(
        json.dumps({"schema_version": "other/v9"}), encoding="utf-8"
    )
    assert load_artifacts_manifest(tmp_path) is None
    _make_manifest(tmp_path, "0.1.0")
    loaded = load_artifacts_manifest(tmp_path)
    assert loaded is not None
    assert loaded["schema_version"] == ARTIFACT_MANIFEST_SCHEMA
    assert EXIT_OK == 0


def test_publish_dry_run_and_disabled_execute_never_run_commands(
    tmp_path: Path, monkeypatch
) -> None:
    _make_project(tmp_path)
    before = _snapshot(tmp_path)
    calls: list[tuple[object, object]] = []

    def fail_run(self, *args, **kwargs):
        calls.append((args, kwargs))
        raise AssertionError("publish must not execute external commands")

    monkeypatch.setattr(CommandRunner, "run", fail_run)
    dry = run_publish(_config(tmp_path))
    assert dry.ok, dry.message
    assert calls == []
    assert _snapshot(tmp_path) == before

    attempted = run_publish(_config(tmp_path), execute=True, confirm=True)
    assert attempted.exit_code == EXIT_BUILD
    assert any(d.code == "publish_not_performed" for d in attempted.diagnostics)
    assert calls == []
    assert _snapshot(tmp_path) == before
