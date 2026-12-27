"""Phase 07 release packaging tests: wheel/sdist, clean install, skill export."""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import tarfile
import zipfile
from pathlib import Path
from typing import Any

import pytest

from nvim_forge.adapters import CommandRunner, minimal_env
from nvim_forge.scaffolding.manifest import load_template
from nvim_forge.scaffolding.naming import normalize_names
from nvim_forge.skill_bundle import REQUIRED_REFERENCES, skill_source_root

pytestmark = [pytest.mark.real_tools, pytest.mark.network]

REPO_ROOT = Path(__file__).resolve().parents[2]
TEMPLATES = ("basic", "library", "tui", "agent", "rpc", "cli")


def _require(name: str) -> str:
    found = shutil.which(name)
    if not found:
        pytest.skip(f"required real tool not available on PATH: {name}")
    return found


def _add_no_proxy(env: dict[str, str]) -> None:
    for key in ("NO_PROXY", "no_proxy"):
        parts = [item.strip() for item in env.get(key, "").split(",") if item.strip()]
        for host in ("127.0.0.1", "localhost"):
            if host not in parts:
                parts.append(host)
        env[key] = ",".join(parts)


def _tool_dirs() -> list[str]:
    dirs: list[str] = []
    for name in ("uv", "lx", "nvim", "git", "nvim-pilot"):
        found = shutil.which(name)
        if found:
            dirs.append(str(Path(found).parent))
    return dirs


def test_uv_build_wheel_clean_install_templates_dev_test_skill_and_sdist_rebuild(
    tmp_path: Path, lux_git_mirrors: Any
) -> None:
    uv = _require("uv")
    lx = _require("lx")
    nvim = _require("nvim")
    git = _require("git")
    _ = nvim
    assert lux_git_mirrors is not None, "local git mirror not available"
    mirror = lux_git_mirrors

    base_env = minimal_env(dict(os.environ))
    base_env["PATH"] = os.pathsep.join([*_tool_dirs(), base_env.get("PATH", "")])

    # --- Build wheel and sdist into a temp directory (repo stays clean). ---
    build_dist = tmp_path / "py-dist"
    build = CommandRunner().run(
        [uv, "build", "--out-dir", str(build_dist)],
        cwd=REPO_ROOT,
        env=base_env,
        timeout=240,
    )
    assert build.ok, build.stdout + build.stderr
    wheels = sorted(build_dist.glob("nvim_forge-*.whl"))
    sdists = sorted(build_dist.glob("nvim_forge-*.tar.gz"))
    assert len(wheels) == 1 and len(sdists) == 1
    wheel = wheels[0]
    sdist = sdists[0]
    assert wheel.name == "nvim_forge-0.1.0-py3-none-any.whl"
    assert sdist.name == "nvim_forge-0.1.0.tar.gz"

    with zipfile.ZipFile(wheel) as archive:
        wheel_names = archive.namelist()
        assert "nvim_forge/skills/nvim-forge/SKILL.md" in wheel_names
        for ref in REQUIRED_REFERENCES:
            assert f"nvim_forge/skills/nvim-forge/{ref}" in wheel_names
        assert "nvim_forge/templates/_shared/files/scripts_verify.lua.j2" in wheel_names
        assert "nvim_forge/templates/_shared/files/scripts_verify_managers.lua.j2" in wheel_names
        assert "nvim_forge/templates/_shared/files/rule_composition.md.j2" in wheel_names
        assert "nvim_forge/templates/_shared/files/doc_architecture.md.j2" in wheel_names
        for template in TEMPLATES:
            assert f"nvim_forge/templates/{template}/manifest.json" in wheel_names
            assert f"nvim_forge/templates/{template}/files/lux.toml.j2" in wheel_names
            assert (
                f"nvim_forge/templates/{template}/files/scripts_verify_feature.lua.j2"
                in wheel_names
            )
        for cli_rel in (
            "scripts_mock_cli.lua.j2",
            "lua_runner.lua.j2",
            "tests_unit_runner.lua.j2",
            "tests_integration_cli.lua.j2",
            "doc.txt.j2",
        ):
            assert f"nvim_forge/templates/cli/files/{cli_rel}" in wheel_names
        assert not any(name.startswith("tests/") for name in wheel_names)
        assert not any(
            name.endswith((".env", ".key", ".pem")) or "credential" in name.lower()
            for name in wheel_names
        )
        for name in wheel_names:
            if name.endswith((".py", ".md", ".json", ".j2", ".txt")):
                text = archive.read(name).decode("utf-8", errors="ignore")
                assert "/home/" not in text, f"wheel file leaks a home path: {name}"
                assert "TOP_SECRET" not in text

    with tarfile.open(sdist, "r:gz") as archive:
        sdist_names = sorted(member.name for member in archive.getmembers() if member.isfile())
    assert any(name.endswith("/skills/nvim-forge/SKILL.md") for name in sdist_names)
    assert any(name.endswith("/pyproject.toml") for name in sdist_names)
    assert not any(
        "/.git/" in name or "/.venv/" in name or "/dist/" in name for name in sdist_names
    )
    assert not any("/reports/" in name for name in sdist_names)

    # --- Install the wheel into a clean uv tool environment outside the repo. ---
    tool_dir = tmp_path / "uv-tools"
    bin_dir = tmp_path / "uv-bin"
    install_env = dict(base_env)
    install_env.update(
        {
            "UV_TOOL_DIR": str(tool_dir),
            "UV_TOOL_BIN_DIR": str(bin_dir),
        }
    )
    tool_install = CommandRunner().run(
        [
            uv,
            "tool",
            "install",
            "--from",
            str(wheel),
            "nvim-forge",
            "--force",
        ],
        cwd=tmp_path,
        env=install_env,
        timeout=240,
    )
    assert tool_install.ok, tool_install.stdout + tool_install.stderr
    installed = bin_dir / ("nvim-forge.exe" if os.name == "nt" else "nvim-forge")
    assert installed.exists()

    sandbox_home = tmp_path / "cli-home"
    for relative in (".config", ".local/share", ".local/state", ".cache"):
        (sandbox_home / relative).mkdir(parents=True, exist_ok=True)
    mirror.write_gitconfig(sandbox_home)
    cli_env = dict(base_env)
    cli_env.update(
        {
            "HOME": str(sandbox_home),
            "USERPROFILE": str(sandbox_home),
            "XDG_CONFIG_HOME": str(sandbox_home / ".config"),
            "XDG_DATA_HOME": str(sandbox_home / ".local/share"),
            "XDG_STATE_HOME": str(sandbox_home / ".local/state"),
            "XDG_CACHE_HOME": str(sandbox_home / ".cache"),
        }
    )
    _add_no_proxy(cli_env)

    def run_cli(*args: str, cwd: Path, timeout: float = 180.0):
        return CommandRunner().run(
            [str(installed), *args],
            cwd=cwd,
            env=cli_env,
            timeout=timeout,
        )

    version = run_cli("--version", cwd=tmp_path)
    assert version.ok and version.stdout.strip() == "nvim-forge 0.1.0"
    help_result = run_cli("--help", cwd=tmp_path)
    assert help_result.ok and "Usage" in help_result.stdout

    # --- Generate all six templates from the installed wheel outside the repo. ---
    projects_root = tmp_path / "generated"
    projects_root.mkdir()
    projects: dict[str, Path] = {}
    for template in TEMPLATES:
        name = f"{template}-demo.nvim"
        created = run_cli(
            "new",
            name,
            "--template",
            template,
            "--path",
            str(projects_root),
            "--no-mcp",
            "--json",
            cwd=tmp_path,
        )
        assert created.ok, created.stdout + created.stderr
        payload = json.loads(created.stdout)
        assert payload["status"] == "ok"
        project = projects_root / name
        projects[template] = project
        manifest = load_template(template)
        names = normalize_names(name)
        for entry in manifest.files:
            rel = entry.output.replace("{{ namespace }}", names.namespace)
            path = project / rel
            assert path.is_file(), f"{template}: missing {rel}"
            content = path.read_text(encoding="utf-8")
            assert "{{" not in content and "{%" not in content, f"{template}: {rel}"
        for hidden in (".gitignore", ".luarc.json", ".agents/rules/architecture.md"):
            assert (project / hidden).is_file(), f"{template}: missing {hidden}"
        assert not (project / ".mcp.json").exists()
        assert not (project / ".agents/skills").exists()
        assert not (project / ".claude/skills").exists()

        # Git-track and re-checkout completeness.
        for git_args in (
            ["init", "-q"],
            ["add", "-A"],
            [
                "-c",
                "user.name=Forge Test",
                "-c",
                "user.email=forge@example.invalid",
                "commit",
                "-qm",
                "generated",
            ],
            ["tag", "v0.1.0"],
        ):
            git_result = CommandRunner().run(
                [git, *git_args],
                cwd=project,
                env=base_env,
                timeout=30,
            )
            assert git_result.ok, git_result.stderr
        checkout = tmp_path / "checkouts" / template
        clone = CommandRunner().run(
            [git, "clone", "--quiet", str(project), str(checkout)],
            cwd=tmp_path,
            env=base_env,
            timeout=30,
        )
        assert clone.ok, clone.stderr
        for hidden in (".gitignore", ".luarc.json", ".agents/rules/architecture.md"):
            assert (checkout / hidden).is_file(), f"{template}: untracked hidden file {hidden}"
            assert (checkout / hidden).read_bytes() == (project / hidden).read_bytes()
        tracked = CommandRunner().run(
            [git, "ls-files"],
            cwd=checkout,
            env=base_env,
            timeout=30,
        )
        assert tracked.ok
        tracked_files = tracked.stdout.splitlines()
        assert ".gitignore" in tracked_files
        assert ".agents/rules/architecture.md" in tracked_files
        assert not any(item.startswith((".lux/", "dist/")) for item in tracked_files)

    # Wheel-generated cli project works from outside the source tree without lx sync.
    cli_project = projects["cli"]
    assert (cli_project / "scripts" / "mock_cli.lua").is_file()
    assert (cli_project / "lua" / "cli_demo" / "runner.lua").is_file()
    assert (cli_project / "tests" / "unit" / "test_runner.lua").is_file()
    assert (cli_project / "tests" / "integration" / "test_cli.lua").is_file()
    assert (cli_project / "doc" / "cli_demo.txt").is_file()
    assert (cli_project / "scripts" / "verify" / "feature.lua").is_file()
    nvim_bin = _require("nvim")
    cli_smoke = CommandRunner().run(
        [
            nvim_bin,
            "--headless",
            "--clean",
            "-u",
            "tests/minimal_init.lua",
            "-l",
            "tests/smoke.lua",
        ],
        cwd=cli_project,
        env=cli_env,
        timeout=60,
    )
    assert cli_smoke.ok, cli_smoke.stdout + cli_smoke.stderr
    assert "smoke: ok" in cli_smoke.stdout + cli_smoke.stderr
    cli_docs = run_cli("docs", cwd=cli_project)
    assert cli_docs.ok, cli_docs.stdout + cli_docs.stderr
    cli_docs_check = run_cli("docs", "--check", cwd=cli_project)
    assert cli_docs_check.ok, cli_docs_check.stdout + cli_docs_check.stderr

    # --- dev / test / build from the installed wheel-generated basic project. ---
    basic = projects["basic"]
    synced = CommandRunner().run(
        [lx, "sync", "--lua-version", "5.1", "--no-progress"],
        cwd=basic,
        env=cli_env,
        timeout=180,
    )
    assert synced.ok, synced.stdout + synced.stderr
    assert (basic / "lux.lock").is_file()
    dev = run_cli("dev", "--headless", cwd=basic)
    assert dev.ok, dev.stdout + dev.stderr
    assert "dev: ready" in dev.stdout
    tested = run_cli("test", "--suite", "unit", "--json", cwd=basic)
    assert tested.ok, tested.stdout + tested.stderr
    test_payload = json.loads(tested.stdout)
    assert test_payload["data"]["state"] == "passed"
    assert test_payload["data"]["counts"] == {
        "passed": 7,
        "failed": 0,
        "skipped": 0,
        "total": 7,
    }
    built = run_cli("build", "--json", cwd=basic)
    assert built.ok, built.stdout + built.stderr
    build_payload = json.loads(built.stdout)
    assert len(build_payload["data"]["artifacts"]) == 2
    assert (basic / "dist" / "manifest.json").is_file()

    # --- Global skill commands from the installed wheel. ---
    listed = run_cli("skill", "list", "--json", cwd=tmp_path)
    assert listed.ok, listed.stderr
    list_payload = json.loads(listed.stdout)
    assert list_payload["data"]["skills"][0]["name"] == "nvim-forge"
    assert list_payload["data"]["skills"][0]["files"] == 10
    shown = run_cli("skill", "show", "nvim-forge", "--json", cwd=tmp_path)
    assert shown.ok, shown.stderr
    show_payload = json.loads(shown.stdout)
    source_skill = (skill_source_root() / "SKILL.md").read_text(encoding="utf-8")
    assert show_payload["data"]["skill_md"] == source_skill
    assert "name: nvim-forge" in show_payload["data"]["skill_md"]

    skill_target = tmp_path / "global-skills"
    dry = run_cli(
        "skill", "install", "--target-dir", str(skill_target), "--dry-run", "--json", cwd=tmp_path
    )
    assert dry.ok, dry.stderr
    assert not skill_target.exists()
    installed_skill = run_cli(
        "skill", "install", "--target-dir", str(skill_target), "--json", cwd=tmp_path
    )
    assert installed_skill.ok, installed_skill.stderr
    installed_manifest = json.loads(
        (skill_target / "nvim-forge" / ".nvim-forge-manifest.json").read_text(encoding="utf-8")
    )
    assert len(installed_manifest["files"]) == 10
    exported = run_cli(
        "skill",
        "export",
        "--output",
        str(tmp_path / "nvim-forge-skill-0.1.0.zip"),
        "--json",
        cwd=tmp_path,
    )
    assert exported.ok, exported.stderr
    export_data = json.loads(exported.stdout)["data"]
    exported_zip = Path(export_data["path"])
    assert export_data["sha256"] == hashlib.sha256(exported_zip.read_bytes()).hexdigest()
    extracted = tmp_path / "exported-skill"
    with zipfile.ZipFile(exported_zip) as archive:
        names = archive.namelist()
        assert "nvim-forge/SKILL.md" in names
        assert "nvim-forge/.nvim-forge-manifest.json" in names
        archive.extractall(extracted)  # noqa: S202
    assert (extracted / "nvim-forge" / "SKILL.md").is_file()
    for ref in REQUIRED_REFERENCES:
        assert (extracted / "nvim-forge" / ref).is_file()
    for project in projects.values():
        assert not (project / "nvim-forge-skill-0.1.0.zip").exists()
        assert not (project / ".agents/skills/nvim-forge").exists()
    uninstalled = run_cli(
        "skill", "uninstall", "--target-dir", str(skill_target), "--json", cwd=tmp_path
    )
    assert uninstalled.ok, uninstalled.stderr
    assert not (skill_target / "nvim-forge").exists()

    # --- Rebuild a wheel from the sdist and inspect its resources. ---
    sdist_src = tmp_path / "sdist-src"
    sdist_src.mkdir()
    with tarfile.open(sdist, "r:gz") as archive:
        archive.extractall(sdist_src, filter="data")
    extracted_dirs = [path for path in sdist_src.iterdir() if path.is_dir()]
    assert len(extracted_dirs) == 1
    sdist_root = extracted_dirs[0]
    rebuilt_dir = tmp_path / "rebuilt"
    rebuilt = CommandRunner().run(
        [uv, "build", "--wheel", "--out-dir", str(rebuilt_dir)],
        cwd=sdist_root,
        env=base_env,
        timeout=240,
    )
    assert rebuilt.ok, rebuilt.stdout + rebuilt.stderr
    rebuilt_wheels = sorted(rebuilt_dir.glob("nvim_forge-*.whl"))
    assert len(rebuilt_wheels) == 1
    with zipfile.ZipFile(rebuilt_wheels[0]) as archive:
        rebuilt_names = set(archive.namelist())
    assert "nvim_forge/skills/nvim-forge/SKILL.md" in rebuilt_names
    for template in TEMPLATES:
        assert f"nvim_forge/templates/{template}/manifest.json" in rebuilt_names
    assert set(wheel_names) == rebuilt_names
