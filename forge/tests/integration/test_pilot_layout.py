"""Contract tests for nvim-forge embedded in the nvim-pilot repository layout.

These tests freeze the five templates' rendered output, semantics and CLI exit
codes as captured before the repository import (source commit 20aade7) and
verify that project-level skill installation keeps the global-only
``nvim-forge`` skill out of generated projects.
"""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import subprocess
from collections.abc import Sequence
from pathlib import Path
from typing import Any

import pytest

from nvim_forge.adapters import LuxAdapter, NvimPilotAdapter
from nvim_forge.adapters.nvim_pilot import (
    GLOBAL_ONLY_SKILLS,
    KNOWN_SKILLS,
    SkillEntry,
    SkillListingResult,
    SkillsInstallPlan,
)
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.errors import UsageError
from nvim_forge.project import detect_template_id, resolve_project_selection
from nvim_forge.scaffolding.manifest import list_templates, load_template
from nvim_forge.scaffolding.mcp import (
    global_only_skill_names,
    install_project_skills,
    project_skill_names,
    verify_skill_plan,
)
from nvim_forge.scaffolding.naming import normalize_names
from nvim_forge.scaffolding.render import render_project
from nvim_forge.skill_bundle import load_bundle, skill_source_root
from nvim_forge.workflows.scaffold import run_init, run_new

FORGE_ROOT = Path(__file__).resolve().parents[2]
PILOT_ROOT = FORGE_ROOT.parent
BASELINE_PATH = FORGE_ROOT / "tests" / "fixtures" / "template_baseline.json"
FROZEN_TEMPLATE_IDS = ["agent", "basic", "library", "rpc", "tui"]
CURRENT_TEMPLATE_IDS = ["agent", "basic", "cli", "library", "rpc", "tui"]
TEMPLATE_IDS = FROZEN_TEMPLATE_IDS

# Intentional post-baseline template evolution (six-template chaos scenarios
# plus capability composition and selene 0.33 std/lint config). Unchanged
# baseline files keep their original byte hashes; only listed files may drift
# and new assets are listed explicitly so unplanned drift fails this test.
CHAOS_DRIFT: dict[str, dict[str, set[str]]] = {
    "agent": {
        "changed": {
            ".agents/rules/testing.md",
            "AGENTS.md",
            "CLAUDE.md",
            "scripts/mock_agent_cli.lua",
            "selene.toml",
            "tests/integration/test_stream_ui.lua",
            "tests/scenarios/stream.md",
            "tests/unit/test_session.lua",
        },
        "added": {
            ".agents/rules/composition.md",
            "docs/architecture.md",
            "selene-nvim.yml",
            "tests/scenarios/chaos.json",
            "tests/scenarios/chaos.md",
            "tests/support/barrier_transport.lua",
        },
        "rules_added": {".agents/rules/composition.md"},
    },
    "basic": {
        "changed": {
            ".agents/rules/testing.md",
            "AGENTS.md",
            "CLAUDE.md",
            "selene.toml",
            "tests/integration/test_plugin.lua",
        },
        "added": {
            ".agents/rules/composition.md",
            "docs/architecture.md",
            "selene-nvim.yml",
            "tests/scenarios/chaos.json",
            "tests/scenarios/chaos.md",
        },
        "rules_added": {".agents/rules/composition.md"},
    },
    "library": {
        "changed": {
            ".agents/rules/testing.md",
            "AGENTS.md",
            "CLAUDE.md",
            "selene.toml",
            "tests/pure_lua_spec.lua",
            "tests/unit/test_library.lua",
        },
        "added": {
            ".agents/rules/composition.md",
            "docs/architecture.md",
            "selene-nvim.yml",
            "tests/scenarios/chaos.json",
            "tests/scenarios/chaos.md",
        },
        "rules_added": {".agents/rules/composition.md"},
    },
    "rpc": {
        "changed": {
            ".agents/rules/testing.md",
            "AGENTS.md",
            "CLAUDE.md",
            "lua/{{ namespace }}/client.lua",
            "scripts/mock_rpc_server.lua",
            "selene.toml",
            "tests/integration/test_stdio_server.lua",
            "tests/unit/test_client.lua",
        },
        "added": {
            ".agents/rules/composition.md",
            "docs/architecture.md",
            "selene-nvim.yml",
            "tests/scenarios/chaos.json",
            "tests/scenarios/chaos.md",
        },
        "rules_added": {".agents/rules/composition.md"},
    },
    "tui": {
        "changed": {
            ".agents/rules/testing.md",
            "AGENTS.md",
            "CLAUDE.md",
            "lua/{{ namespace }}/panel.lua",
            "selene.toml",
            "tests/integration/test_panel.lua",
            "tests/scenarios/panel.md",
            "tests/ui/test_panel_ui.lua",
        },
        "added": {
            ".agents/rules/composition.md",
            "docs/architecture.md",
            "selene-nvim.yml",
            "tests/scenarios/chaos.json",
            "tests/scenarios/chaos.md",
        },
        "rules_added": {".agents/rules/composition.md"},
    },
}


def _canonical_rel(path: str, namespace: str) -> str:
    return path.replace(f"/{namespace}/", "/{{ namespace }}/") if namespace else path


def _baseline() -> dict[str, Any]:
    return json.loads(BASELINE_PATH.read_text(encoding="utf-8"))


def _require(name: str) -> str:
    found = shutil.which(name)
    if not found:
        pytest.skip(f"required real tool not available on PATH: {name}")
    return found


def _file_snapshot(root: Path) -> dict[str, str]:
    snapshot: dict[str, str] = {}
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(name for name in dirnames if name != ".git")
        for filename in sorted(filenames):
            path = Path(dirpath) / filename
            rel = path.relative_to(root).as_posix()
            snapshot[rel] = hashlib.sha256(path.read_bytes()).hexdigest()
    return snapshot


def _sandbox_env(sandbox: Path) -> dict[str, str]:
    home = sandbox / "home"
    for sub in (".config", ".local/share", ".local/state", ".cache"):
        (home / sub).mkdir(parents=True, exist_ok=True)
    env = {
        key: value
        for key, value in os.environ.items()
        if key not in {"NVIM_PILOT_DISABLE", "NVIM_PILOT_HTTP_PORT", "NVIM_PILOT_HTTP_HOST"}
    }
    env.update(
        {
            "HOME": str(home),
            "XDG_CONFIG_HOME": str(home / ".config"),
            "XDG_DATA_HOME": str(home / ".local/share"),
            "XDG_STATE_HOME": str(home / ".local/state"),
            "XDG_CACHE_HOME": str(home / ".cache"),
        }
    )
    return env


def _tool_config(cwd: Path) -> AppConfig:
    env = _sandbox_env(cwd.parent / "config-sandbox")
    return AppConfig(
        cwd=cwd,
        env=env,
        tools=ToolPaths(
            nvim=_require("nvim"),
            lx=shutil.which("lx", path=env.get("PATH", "")),
            git=shutil.which("git", path=env.get("PATH", "")),
            nvim_pilot=None,
        ),
    )


def _run_smoke(nvim: str, project: Path, sandbox: Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [nvim, "--headless", "-u", "tests/minimal_init.lua", "-l", "tests/smoke.lua"],
        cwd=project,
        env=_sandbox_env(sandbox),
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )


def test_embedded_layout_resolves_forge_assets_locally() -> None:
    assert (PILOT_ROOT / "Cargo.toml").is_file(), "nvim-pilot root must contain forge/"
    assert (PILOT_ROOT / "lua" / "nvim-pilot" / "cockpit" / "LICENSE").is_file()
    assert (FORGE_ROOT / "pyproject.toml").is_file()
    assert (FORGE_ROOT / "uv.lock").is_file()
    assert skill_source_root() == PILOT_ROOT / "skills" / "nvim-forge"
    bundle = load_bundle()
    paths = {item.path for item in bundle.files}
    assert "SKILL.md" in paths
    assert any(path.startswith("references/") for path in paths)
    assert [manifest.id for manifest in list_templates()] == CURRENT_TEMPLATE_IDS


def test_rendered_templates_match_frozen_source_baseline() -> None:
    baseline = _baseline()
    assert baseline["source_commit"] == "20aade73a59af5c954611ede7a7c466f31ef8d6e"
    assert sorted(baseline["templates"]) == TEMPLATE_IDS
    for template_id in TEMPLATE_IDS:
        expected = baseline["templates"][template_id]
        manifest = load_template(template_id)
        names = normalize_names(expected["input_name"])
        assert names.to_dict() == expected["names"]
        public = manifest.to_public_dict()
        for key, value in expected["public"].items():
            drift = CHAOS_DRIFT.get(template_id, {})
            if key == "files":
                baseline_outputs = {item["output"] for item in value}
                actual_outputs = {item["output"] for item in public["files"]}
                assert baseline_outputs <= actual_outputs
                assert actual_outputs - baseline_outputs == drift.get("added", set())
                continue
            if key == "rules":
                assert set(value) <= set(public[key])
                assert set(public[key]) - set(value) == drift.get("rules_added", set())
                continue
            assert public[key] == value, (template_id, key)
        assert set(public) - set(expected["public"]) <= {"variants"}
        rendered = render_project(manifest, names)
        actual = {
            item.path: {
                "role": item.role,
                "sha256": hashlib.sha256(item.content.encode("utf-8")).hexdigest(),
                "size": len(item.content.encode("utf-8")),
            }
            for item in rendered.files
        }
        drift = CHAOS_DRIFT.get(template_id, {"changed": set(), "added": set()})
        expected_files = {
            _canonical_rel(rel, names.namespace): value for rel, value in expected["files"].items()
        }
        actual_files = {
            _canonical_rel(rel, names.namespace): value for rel, value in actual.items()
        }
        assert set(actual_files) == set(expected_files) | drift["added"], (
            template_id,
            sorted(set(actual_files) ^ (set(expected_files) | drift["added"])),
        )
        for rel, value in expected_files.items():
            if rel in drift["changed"]:
                assert actual_files[rel]["role"] == value["role"], (template_id, rel)
                continue
            assert actual_files[rel] == value, f"template {template_id} drifted: {rel}"


def test_template_cli_exit_codes_match_frozen_baseline(tmp_path: Path) -> None:
    binary = FORGE_ROOT / ".venv" / "bin" / "nvim-forge"
    if not binary.is_file():
        pytest.skip(f"installed forge CLI not found at {binary}")
    baseline = _baseline()
    for case in baseline["cli_exit_codes"]:
        work = tmp_path / f"case-{abs(hash(tuple(case['argv'])))}"
        work.mkdir()
        result = subprocess.run(
            [str(binary), *case["argv"]],
            cwd=work,
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
        )
        assert result.returncode == case["exit_code"], (case, result.stdout, result.stderr)
        assert list(work.iterdir()) == [], case


def test_project_skill_scope_excludes_global_only_skill(tmp_path: Path) -> None:
    assert GLOBAL_ONLY_SKILLS == ("nvim-forge",)
    listed = (*KNOWN_SKILLS, "nvim-forge")
    assert project_skill_names(listed) == KNOWN_SKILLS
    assert global_only_skill_names(listed) == ("nvim-forge",)
    listing = SkillListingResult(
        command_available=True,
        ok=True,
        entries=tuple(SkillEntry(name=name, description=name) for name in listed),
    )
    assert listing.project_names == KNOWN_SKILLS
    assert listing.global_only_names == ("nvim-forge",)

    directory = tmp_path / "skills"
    for name in KNOWN_SKILLS:
        (directory / name).mkdir(parents=True)
        (directory / name / "SKILL.md").write_text("# skill\n", encoding="utf-8")
    plan = SkillsInstallPlan(
        directory=str(directory),
        managed_files=tuple(f"{name}/SKILL.md" for name in KNOWN_SKILLS),
        returncode=0,
    )
    assert verify_skill_plan(directory, plan, listed) == []

    # A plan that wrongly installs nvim-forge into the project is rejected.
    (directory / "nvim-forge").mkdir()
    leaked = SkillsInstallPlan(
        directory=str(directory),
        managed_files=(*plan.managed_files, "nvim-forge/SKILL.md"),
        returncode=0,
    )
    problems = verify_skill_plan(directory, leaked, listed)
    assert any("global-only skill 'nvim-forge'" in item for item in problems)


def test_install_project_skills_requests_only_project_skills(tmp_path: Path) -> None:
    calls: list[tuple[str, Sequence[str] | None]] = []
    project_names = KNOWN_SKILLS

    class FakeAdapter(NvimPilotAdapter):
        def __init__(self) -> None:
            super().__init__("/bin/nvim-pilot")

        def inspect_skills_dir(
            self,
            directory: str | os.PathLike[str],
            *,
            names: Sequence[str] | None = None,
        ) -> SkillsInstallPlan:
            calls.append(("inspect", names))
            if names is None:
                names = (*project_names, "nvim-forge")
            return SkillsInstallPlan(
                directory=str(directory),
                managed_files=tuple(f"{name}/SKILL.md" for name in names),
                returncode=0,
            )

        def install_skills(
            self,
            directory: str | os.PathLike[str],
            *,
            names: Sequence[str] | None = None,
            dry_run: bool = False,
            force: bool = False,
        ) -> Any:
            calls.append(("install" if not dry_run else "preview", names))
            return type(
                "Result",
                (),
                {"ok": True, "stdout": "", "stderr": "", "returncode": 0},
            )()

    listing = SkillListingResult(
        command_available=True,
        ok=True,
        entries=tuple(
            SkillEntry(name=name, description=name) for name in (*project_names, "nvim-forge")
        ),
    )
    adapter = FakeAdapter()
    root = tmp_path / "project"
    for rel in (".agents/skills", ".claude/skills"):
        (root / rel).mkdir(parents=True)
        for name in project_names:
            (root / rel / name).mkdir()
            (root / rel / name / "SKILL.md").write_text("# skill\n", encoding="utf-8")
    result = install_project_skills(
        adapter, root, [".agents/skills", ".claude/skills"], listing=listing
    )
    assert set(result) == {".agents/skills", ".claude/skills"}
    assert calls and all(names == project_names for _, names in calls)


@pytest.mark.real_tools
def test_five_templates_generate_in_embedded_layout_and_smoke_natively(tmp_path: Path) -> None:
    baseline = _baseline()
    nvim = _require("nvim")
    for template_id in TEMPLATE_IDS:
        name = baseline["templates"][template_id]["input_name"]
        config = _tool_config(tmp_path)
        result = run_new(config, name=name, template=template_id, path=tmp_path, no_mcp=True)
        assert result.ok, result.message
        assert result.data is not None
        target = Path(result.data["target"])
        assert target.is_dir()
        manifest = baseline["templates"][template_id]["public"]
        expected_files = baseline["templates"][template_id]["files"]
        names = normalize_names(name)
        drift = CHAOS_DRIFT.get(template_id, {"changed": set(), "added": set()})
        for rel, expected in expected_files.items():
            path = target / rel
            assert path.is_file(), f"{template_id}: missing {rel}"
            canonical = _canonical_rel(rel, names.namespace)
            if canonical in drift["changed"]:
                continue
            digest = hashlib.sha256(path.read_bytes()).hexdigest()
            assert digest == expected["sha256"], f"{template_id}: {rel} differs from baseline"
        for rel in drift["added"]:
            assert (target / rel).is_file(), f"{template_id}: missing added asset {rel}"
        assert (target / ".nvim-forge.json").is_file()
        assert not (target / ".mcp.json").exists()
        assert not (target / ".codex" / "config.toml").exists()
        assert not (target / ".agents" / "skills").exists()
        assert not (target / ".claude" / "skills").exists()

        runtime_deps = manifest["requirements"].get("runtime_lua_dependencies", [])
        if runtime_deps:
            lx = _require("lx")
            sandbox_root = tmp_path / f"lux-{template_id}"
            sandbox_root.mkdir(parents=True, exist_ok=True)
            (sandbox_root / "home").mkdir(exist_ok=True)
            env = LuxAdapter.sandbox_env(sandbox_root, base=dict(os.environ), include_proxy=False)
            env["PATH"] = os.pathsep.join([str(Path(lx).parent), env.get("PATH", "")])
            sync = LuxAdapter(lx, env=env, timeout=180).sync(target)
            assert sync.ok, sync.summary()
        smoke = _run_smoke(nvim, target, tmp_path / f"smoke-{template_id}")
        assert smoke.returncode == 0, (template_id, smoke.stdout, smoke.stderr)
        assert "smoke: ok" in smoke.stdout + smoke.stderr


@pytest.mark.real_tools
def test_init_twice_preserves_user_files_and_dry_run_writes_nothing(tmp_path: Path) -> None:
    _require("nvim")
    config = _tool_config(tmp_path)
    generated = run_new(
        config, name="layout-init.nvim", template="basic", path=tmp_path, no_mcp=True
    )
    assert generated.ok, generated.message
    project = tmp_path / "layout-init.nvim"

    readme = project / "README.md"
    readme.write_text(readme.read_text(encoding="utf-8") + "\nUSER_MARKER\n", encoding="utf-8")
    user_file = project / "docs" / "keep.md"
    user_file.parent.mkdir(parents=True, exist_ok=True)
    user_file.write_text("user content\n", encoding="utf-8")
    before = _file_snapshot(project)

    dry = run_init(config, path=project, template="basic", no_mcp=True, dry_run=True)
    assert dry.ok, dry.message
    assert dry.data is not None and dry.data["dry_run"] is True
    assert _file_snapshot(project) == before
    assert "USER_MARKER" in readme.read_text(encoding="utf-8")

    first = run_init(config, path=project, template="basic", no_mcp=True)
    assert first.ok, first.message
    assert _file_snapshot(project) == before

    second = run_init(config, path=project, template="basic", no_mcp=True)
    assert second.ok, second.message
    assert _file_snapshot(project) == before
    assert "USER_MARKER" in readme.read_text(encoding="utf-8")
    assert user_file.read_text(encoding="utf-8") == "user content\n"


@pytest.mark.real_tools
def test_cli_template_generate_and_smoke_natively(tmp_path: Path) -> None:
    nvim = _require("nvim")
    config = _tool_config(tmp_path)
    result = run_new(config, name="finder-cli.nvim", template="cli", path=tmp_path, no_mcp=True)
    assert result.ok, result.message
    assert result.data is not None
    assert result.data["template"] == "cli"
    target = Path(result.data["target"])
    names = normalize_names("finder-cli.nvim")
    assert result.data["names"] == names.to_dict()
    assert names.namespace == "finder_cli"
    assert (target / ".nvim-forge.json").is_file()
    metadata = json.loads((target / ".nvim-forge.json").read_text(encoding="utf-8"))
    assert metadata["template"] == "cli"
    assert metadata["names"]["namespace"] == "finder_cli"
    assert (target / "lua" / "finder_cli" / "runner.lua").is_file()
    assert (target / "scripts" / "mock_cli.lua").is_file()
    assert (target / "doc" / "finder_cli.txt").is_file()
    assert (target / names.plugin_file).is_file()
    plugin_text = (target / names.plugin_file).read_text(encoding="utf-8")
    assert names.command_name in plugin_text
    assert not (target / ".mcp.json").exists()

    smoke = _run_smoke(nvim, target, tmp_path / "smoke-cli")
    assert smoke.returncode == 0, (smoke.stdout, smoke.stderr)
    assert "smoke: ok" in smoke.stdout + smoke.stderr


def test_cli_init_idempotency_dry_run_and_managed_rejection(tmp_path: Path) -> None:
    _require("nvim")
    config = _tool_config(tmp_path)
    dry = run_new(
        config, name="cli-dry.nvim", template="cli", path=tmp_path, no_mcp=True, dry_run=True
    )
    assert dry.ok
    assert not (tmp_path / "cli-dry.nvim").exists()

    managed = tmp_path / "managed-target"
    managed.mkdir()
    with pytest.raises(UsageError) as err:
        run_new(config, name="cli-managed.nvim", template="cli", path=managed, managed=True)
    assert err.value.code == "managed_unsupported"
    assert list(managed.iterdir()) == []

    created = run_new(
        config, name="cli-init-check.nvim", template="cli", path=tmp_path, no_mcp=True
    )
    assert created.ok, created.message
    project = tmp_path / "cli-init-check.nvim"
    readme = project / "README.md"
    readme.write_text(readme.read_text(encoding="utf-8") + "\nCLI_USER_MARKER\n", encoding="utf-8")
    before = _file_snapshot(project)

    preview = run_init(config, path=project, template="cli", no_mcp=True, dry_run=True)
    assert preview.ok
    assert _file_snapshot(project) == before

    for _ in range(2):
        applied = run_init(config, path=project, no_mcp=True)
        assert applied.ok, applied.message
        assert applied.data is not None and applied.data["template"] == "cli"
        assert _file_snapshot(project) == before
    assert "CLI_USER_MARKER" in readme.read_text(encoding="utf-8")


def test_cli_marker_detection_and_ambiguity_without_overwrite(tmp_path: Path) -> None:
    _require("nvim")
    config = _tool_config(tmp_path)
    created = run_new(config, name="cli-marker.nvim", template="cli", path=tmp_path, no_mcp=True)
    assert created.ok
    project = tmp_path / "cli-marker.nvim"
    names = normalize_names("cli-marker.nvim")

    (project / PROJECT_METADATA_NAME).unlink()
    assert detect_template_id(project, names) == "cli"
    selection = resolve_project_selection(project)
    assert selection.template == "cli"
    before = _file_snapshot(project)
    init_no_meta = run_init(config, path=project, no_mcp=True, dry_run=True)
    assert init_no_meta.ok
    assert init_no_meta.data is not None and init_no_meta.data["template"] == "cli"
    assert _file_snapshot(project) == before

    # An ordinary cli.lua file alone must not trigger cli template detection.
    plain = tmp_path / "plain-project"
    (plain / "lua" / "plain_project").mkdir(parents=True)
    (plain / "lua" / "plain_project" / "cli.lua").write_text("return {}\n", encoding="utf-8")
    plain_names = normalize_names("plain-project")
    assert detect_template_id(plain, plain_names) == "basic"

    # Multiple non-basic markers remain ambiguous and write nothing.
    framing = project / "lua" / names.namespace / "framing.lua"
    framing.write_text("return {}\n", encoding="utf-8")
    ambiguous_before = _file_snapshot(project)
    with pytest.raises(UsageError) as err:
        run_init(config, path=project, no_mcp=True)
    assert err.value.code == "template_ambiguous"
    assert _file_snapshot(project) == ambiguous_before


PROJECT_METADATA_NAME = ".nvim-forge.json"
