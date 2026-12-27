from __future__ import annotations

import os
import re
from pathlib import Path

import pytest

from nvim_forge.adapters.nvim_pilot import CORE_SKILLS, KNOWN_SKILLS, OPTIONAL_SKILLS
from nvim_forge.errors import TemplateError, UsageError
from nvim_forge.scaffolding import manifest as manifest_mod
from nvim_forge.scaffolding import render as render_mod
from nvim_forge.scaffolding.manifest import TemplateFile, list_templates, load_template
from nvim_forge.scaffolding.naming import normalize_names
from nvim_forge.scaffolding.render import render_project
from nvim_forge.skill_bundle import skill_source_root
from tests.support.chaos_matrix import validate_chaos_files


def test_list_templates_has_basic_manifest_contract() -> None:
    templates = list_templates()
    ids = [item.id for item in templates]
    assert "basic" in ids
    basic = load_template("basic")
    public = basic.to_public_dict()
    assert public["schema_version"] == "1"
    assert public["id"] == "basic"
    assert public["min_nvim"] == "0.10.0"
    assert public["lua"] == ">=5.1"
    assert public["entry_module"] == "{{ namespace }}"
    outputs = {item["output"] for item in public["files"]}
    required = {
        "lux.toml",
        ".gitignore",
        ".luarc.json",
        "stylua.toml",
        "selene.toml",
        "README.md",
        "AGENTS.md",
        "CLAUDE.md",
        "lua/{{ namespace }}/init.lua",
        "lua/{{ namespace }}/config.lua",
        "lua/{{ namespace }}/health.lua",
        "plugin/{{ namespace }}.lua",
        "tests/minimal_init.lua",
        "tests/smoke.lua",
        "scripts/dev.lua",
        "doc/{{ namespace }}.txt",
    }
    assert required <= outputs
    rules = {
        ".agents/rules/architecture.md",
        ".agents/rules/lua-style.md",
        ".agents/rules/neovim-api.md",
        ".agents/rules/dependencies.md",
        ".agents/rules/testing.md",
        ".agents/rules/debugging.md",
        ".agents/rules/composition.md",
    }
    assert rules <= outputs
    assert set(public["rules"]) == rules
    assert ".mcp.json" in public["mcp_files"]
    assert ".codex/config.toml" in public["mcp_files"]
    assert ".agents/skills" in public["mcp_skill_dirs"]
    assert ".claude/skills" in public["mcp_skill_dirs"]


def test_load_unknown_template_raises_usage_error() -> None:
    with pytest.raises(UsageError):
        load_template("does-not-exist")


def test_render_basic_project_variables_and_no_residue() -> None:
    manifest = load_template("basic")
    names = normalize_names("My-Plugin.nvim")
    rendered = render_project(manifest, names)
    by_path = {item.path: item.content for item in rendered.files}
    assert "lua/my_plugin/init.lua" in by_path
    assert "plugin/my_plugin.lua" in by_path
    assert "doc/my_plugin.txt" in by_path
    assert "scripts/verify.lua" in by_path
    assert "scripts/verify/managers.lua" in by_path
    assert "scripts/verify/feature.lua" in by_path
    assert by_path["AGENTS.md"] == by_path["CLAUDE.md"]
    for path, content in by_path.items():
        assert content.endswith("\n"), path
        assert "\r" not in content, path
        assert "{{" not in content and "{%" not in content and "{#" not in content, path
        assert str(Path.home()) not in content, path
    assert 'require("my_plugin.config")' in by_path["lua/my_plugin/init.lua"]
    assert 'nvim_create_user_command("MyPluginStatus"' in by_path["plugin/my_plugin.lua"]
    assert "my-plugin" in by_path["lux.toml"]
    assert "MyPluginStatus" in by_path["README.md"]
    assert len(by_path["tests/smoke.lua"]) > 500
    verify = by_path["scripts/verify.lua"]
    assert "nvim-forge.verify/v1" in by_path["scripts/verify/managers.lua"]
    assert 'template = "basic"' in verify
    assert 'namespace = "my_plugin"' in verify
    assert 'command_name = "MyPluginStatus"' in verify
    assert 'project_name = "My-Plugin.nvim"' in verify
    assert 'kind = "plugin"' in verify
    assert 'prefix = "verify-prefix"' in verify
    assert "nvim -l scripts/verify.lua" in verify
    feature = by_path["scripts/verify/feature.lua"]
    assert 'local namespace = "my_plugin"' in feature
    assert 'local command_name = "MyPluginStatus"' in feature
    assert 'name = "first_use"' in feature
    assert 'name = "health"' in feature
    manifest_dict = rendered.to_manifest_dict()
    assert manifest_dict["namespace"] == "my_plugin"
    assert manifest_dict["command_name"] == "MyPluginStatus"


def test_render_uses_strict_undefined(monkeypatch) -> None:
    manifest = load_template("basic")
    names = normalize_names("strict.nvim")
    original = manifest_mod.read_template_source
    calls = {"count": 0}

    def fake_reader(template_id: str, source: str) -> str:
        calls["count"] += 1
        if source == manifest.files[0].source:
            return "broken {{ missing_variable }}"
        return original(template_id, source)

    monkeypatch.setattr(render_mod, "read_template_source", fake_reader)
    with pytest.raises(TemplateError, match="missing_variable"):
        render_project(manifest, names)


def test_render_rejects_duplicate_outputs(monkeypatch) -> None:
    manifest = load_template("basic")
    names = normalize_names("dup.nvim")
    duplicate = TemplateFile(
        source=manifest.files[0].source,
        output=manifest.files[0].output,
        role="config",
    )
    mutated = manifest.__class__(
        schema_version=manifest.schema_version,
        id=manifest.id,
        description=manifest.description,
        min_nvim=manifest.min_nvim,
        lua_constraint=manifest.lua_constraint,
        entry_module=manifest.entry_module,
        capabilities=manifest.capabilities,
        requirements=manifest.requirements,
        files=(*manifest.files, duplicate),
        mcp_files=manifest.mcp_files,
        mcp_skill_dirs=manifest.mcp_skill_dirs,
        rules=manifest.rules,
        features=manifest.features,
        template_vars=manifest.template_vars,
    )
    with pytest.raises(TemplateError, match="duplicate"):
        render_project(mutated, names)


@pytest.mark.parametrize("template_id", ["basic", "library", "tui", "rpc", "agent", "cli"])
def test_debugging_rules_delegate_upstream_details_and_keep_project_constraints(
    template_id: str,
) -> None:
    manifest = load_template(template_id)
    rendered = render_project(manifest, normalize_names("debug-safety.nvim"))
    rules = {item.path: item.content for item in rendered.files}[".agents/rules/debugging.md"]
    compact = " ".join(rules.split())

    for needle in (
        "--no-mcp",
        "native workflow",
        "not performed",
        "unverified",
        "nvim-pilot",
        "nvim-plugin-dev",
        "nvim-debug",
        "nvim-performance",
        "project-locked",
        "mini.nvim` v0.18.0",
        ".lux/5.1",
        "lua/",
        "keep its bytes unchanged",
        "cquit 1",
    ):
        assert needle in compact, (template_id, needle)
    for forbidden in (
        "agent-tty",
        "AGENT_TTY",
        "startup_timeout_ms",
        "ttl_ms",
        "trust_digest",
        "confirmation_required",
        "runner_invalid",
        "cleanup.process_reaped",
        "cleanup.directory_removed",
        "unknown experiment",
        "40384662369322a4f7dfa9323f91e8b0b17b33f0",
        "blake3",
    ):
        assert forbidden not in compact, (template_id, forbidden)
    assert "{{" not in rules and "{%" not in rules


def test_bundled_skill_docs_cover_mcp_fallback_and_routing() -> None:
    skill_root = skill_source_root()
    skill_md = (skill_root / "SKILL.md").read_text(encoding="utf-8")
    mcp = (skill_root / "references" / "mcp-integration.md").read_text(encoding="utf-8")
    compact_skill = " ".join(skill_md.split())
    compact_mcp = " ".join(mcp.split())

    assert "--no-mcp" in compact_skill
    assert "nvim-plugin-dev" in compact_skill
    assert "nvim-debug" in compact_skill
    assert "nvim-pilot" in compact_skill
    assert "authorization" in compact_skill
    assert "unverified" in compact_skill
    assert "agent-tty" not in compact_skill.lower()
    assert "40384662369322a4f7dfa9323f91e8b0b17b33f0" not in compact_mcp
    assert "startup_timeout_ms" not in compact_mcp
    assert "cleanup.process_reaped" not in compact_mcp
    assert "authorization" in compact_mcp
    assert "native" in compact_mcp
    assert "install --dry-run" in compact_mcp or "install`" in compact_mcp
    assert "skills" in compact_mcp and "list" in compact_mcp

    rows = re.findall(r"^\|\s*`([^`]+)`\s*\|\s*(core|optional)\s*\|", mcp, re.M)
    assert {name for name, role in rows if role == "core"} == set(CORE_SKILLS)
    assert {name for name, role in rows} == set(KNOWN_SKILLS)
    assert {name for name, role in rows if role == "optional"} == set(OPTIONAL_SKILLS)


def test_bundled_skill_plan_driven_non_interactive_contract() -> None:
    skill_root = skill_source_root()
    skill_md = (skill_root / "SKILL.md").read_text(encoding="utf-8")
    compact = " ".join(skill_md.split())

    assert "## Plan-driven initialization (non-interactive)" in skill_md
    for needle in (
        'init --path "$target" --template basic --dry-run --json',
        'init --path "$target" --template basic --json',
        "sync --lua-version 5.1 --json",
        "test --suite smoke --json",
        "test --suite all --json",
        "without asking the user",
        "never delete, move or empty an existing directory",
        "data.conflicts",
        "migration_differences",
        "nvim_pilot_*",
        "--no-mcp",
        "client trust",
        'forge="$(command -v nvim-forge 2>/dev/null || true)"',
        '"$target/../nvim-forge/.venv/bin/nvim-forge"',
        "never search the filesystem",
    ):
        assert needle in compact, needle
    assert "differing engineering files, unparseable configs" not in compact


def test_bundled_skill_release_docs_cover_delivery_conventions() -> None:
    skill_root = skill_source_root()
    development = (skill_root / "references" / "development.md").read_text(encoding="utf-8")
    templates = (skill_root / "references" / "templates.md").read_text(encoding="utf-8")
    release = (skill_root / "references" / "release.md").read_text(encoding="utf-8")
    release_doc = (skill_root.parents[1] / "docs" / "release.md").read_text(encoding="utf-8")
    compact_release_docs = " ".join(
        " ".join(text for text in (development, templates, release, release_doc)).split()
    )

    for needle in (
        "doc/tags",
        "helptags_missing",
        "helptags_outdated",
        "existing_rockspec_preserved",
        "verify_install_skipped",
        "publish_restricted",
        "source_owner_placeholder",
        "does not lift",
        "isolated copy",
        "batch-delete",
        "*.rockspec",
    ):
        assert needle in compact_release_docs, needle


@pytest.mark.parametrize("template_id", ["basic", "library", "tui", "rpc", "agent", "cli"])
def test_debugging_rules_keep_safe_headless_validation_entry(template_id: str) -> None:
    manifest = load_template(template_id)
    rendered = render_project(manifest, normalize_names("debug-safety.nvim"))
    rules = {item.path: item.content for item in rendered.files}[".agents/rules/debugging.md"]
    compact = " ".join(rules.split())

    assert "cquit 1" in compact and "qa!" in compact
    assert "own process group" in compact
    assert "force-kill it after a bounded grace period" in compact
    assert "temp directory from this run remains" in compact
    assert "{{" not in rules and "{%" not in rules


def test_bundled_skill_testing_doc_covers_safe_headless_wrapper() -> None:
    skill_root = skill_source_root()
    testing = (skill_root / "references" / "testing.md").read_text(encoding="utf-8")
    compact_testing = " ".join(testing.split())

    assert "cquit 1" in compact_testing
    assert "own process group" in compact_testing
    assert "force-kill" in compact_testing
    assert "temporary directory" in compact_testing


TEMPLATE_IDS = ["basic", "library", "tui", "agent", "rpc", "cli"]
SCENARIO_PATHS = {
    "tui": "tests/scenarios/panel.md",
    "agent": "tests/scenarios/stream.md",
}
CHAOS_TEMPLATES = {"tui"}


@pytest.mark.parametrize("template_id", TEMPLATE_IDS)
def test_managed_lua_dependency_guidance(template_id: str) -> None:
    rendered = render_project(load_template(template_id), normalize_names("My-Plugin.nvim"))
    files = {item.path: item.content for item in rendered.files}
    for path in ("AGENTS.md", "CLAUDE.md", "README.md", ".agents/rules/dependencies.md"):
        guide = " ".join(files[path].split())
        assert "Prefer a maintained Lua" in guide
        assert "Prefer rocks available on LuaRocks" in guide
        assert "Use Lux (`lx`)" in guide
        assert "`[dependencies]`" in guide and "`[test_dependencies]`" in guide
        assert "`lua/my_plugin/`" in guide
        assert "Do not copy third-party source" in guide
        assert "For Git/pack installs" in guide
        assert ("For LuaRocks distribution" in guide) == (template_id != "tui")


@pytest.mark.parametrize("template_id", TEMPLATE_IDS)
def test_template_rules_and_scenarios_have_no_dangling_references(template_id: str) -> None:
    manifest = load_template(template_id)
    declared_rules = {
        item.output for item in manifest.files if item.output.startswith(".agents/rules/")
    }
    assert declared_rules == set(manifest.rules)
    assert ".agents/rules/interactive-testing.md" not in manifest.rules

    for name in (f"Guide {template_id}.nvim".replace(" ", "-"), f"other_{template_id}_space"):
        names = normalize_names(name)
        rendered = render_project(manifest, names)
        files = {item.path: item.content for item in rendered.files}
        agents = files["AGENTS.md"]
        testing = files[".agents/rules/testing.md"]
        debugging = files[".agents/rules/debugging.md"]

        assert ".agents/rules/interactive-testing.md" not in files
        for text in (agents, testing, debugging):
            assert "interactive-testing.md" not in text
        assert "agent-tty" not in files["lux.toml"]
        assert agents == files["CLAUDE.md"]

        references = set(
            re.findall(
                r"`((?:\.agents/rules|tests/scenarios)/[^`]+\.md)`",
                "\n".join((agents, testing, debugging)),
            )
        )
        for ref in references:
            assert ref in files, (template_id, ref)

        scenario_paths = {path for path in files if path.startswith("tests/scenarios/")}
        expected_scenario = SCENARIO_PATHS.get(template_id)
        chaos_template = template_id in CHAOS_TEMPLATES
        if expected_scenario is None and not chaos_template:
            assert not scenario_paths
            for text in (agents, testing, debugging):
                assert "tests/scenarios/" not in text
            continue

        expected_paths = set()
        if expected_scenario is not None:
            expected_paths.add(expected_scenario)
        if chaos_template:
            expected_paths |= {"tests/scenarios/chaos.md", "tests/scenarios/chaos.json"}
        assert scenario_paths == expected_paths
        for forbidden in (
            "agent-tty",
            "AGENT_TTY",
            "SID=",
            "--cols",
            "snapshot ",
            "destroy ",
            "screenshot",
        ):
            for path in scenario_paths:
                if path.endswith(".md"):
                    assert forbidden not in files[path], (template_id, path, forbidden)
        if expected_scenario is not None:
            scenario = files[expected_scenario]
            compact = " ".join(scenario.split())
            assert names.command_name in scenario
            assert names.namespace in scenario
            assert set(re.findall(r":[A-Z][A-Za-z0-9_]*", scenario)) <= {":" + names.command_name}
            assert expected_scenario in agents
            for needle in (
                "Preconditions",
                "scripts/dev.lua",
                "real terminal",
                "hit-enter",
                "unverified",
                "failure",
                "cleanup",
                ".agents/rules/testing.md",
                "nvim-plugin-dev",
                "authorized",
            ):
                assert needle in compact, (template_id, needle)
            if template_id == "tui":
                for needle in (
                    "Count: 0",
                    "Count: 1",
                    "Count: 2",
                    "Parity: odd",
                    "Parity: even",
                    "focus-restored",
                    "90x26",
                    "<CR>",
                ):
                    assert needle in compact, needle
                assert "reopen" in compact.lower()
            else:
                for needle in (
                    "state: completed",
                    "Deterministic fixture response",
                    "state: streaming",
                    "state: cancelled",
                    "cancelled from UI",
                    "delay_ms = 1500",
                    "timeout_ms = 20000",
                    "1500 ms",
                    "state: failed",
                    "missed cancellation window",
                ):
                    assert needle in compact, needle
        if chaos_template:
            chaos = files["tests/scenarios/chaos.md"]
            assert names.namespace in chaos
            if manifest.features.get("plugin_entry", True):
                assert names.command_name in chaos
            assert set(re.findall(r":[A-Z][A-Za-z0-9_]*", chaos)) <= {":" + names.command_name}
            chaos_compact = " ".join(chaos.split())
            for needle in (
                "Preconditions",
                "scripts/dev.lua",
                "real terminal",
                "hit-enter",
                "unverified",
                "failure",
                "cleanup",
                ".agents/rules/testing.md",
                "nvim-plugin-dev",
                "authorized",
            ):
                assert needle in chaos_compact, (template_id, "chaos scenario", needle)
            assert validate_chaos_files(template_id, files) == []


def _owned_guidance_texts() -> dict[str, str]:
    repo_root = Path(__file__).resolve().parents[2]
    texts: dict[str, str] = {}
    for path in sorted((repo_root / "src/nvim_forge").rglob("*")):
        if not path.is_file() or "__pycache__" in path.parts or path.suffix == ".pyc":
            continue
        texts[path.relative_to(repo_root).as_posix()] = path.read_text(encoding="utf-8")
    skill_root = skill_source_root()
    for path in sorted(skill_root.rglob("*")):
        if not path.is_file() or "__pycache__" in path.parts or path.suffix == ".pyc":
            continue
        texts[f"skills/{path.relative_to(skill_root).as_posix()}"] = path.read_text(
            encoding="utf-8"
        )
    for rel in (
        "README.md",
        "docs/templates.md",
        "docs/install.md",
        "docs/testing.md",
        "docs/release.md",
        "docs/compatibility/nvim-pilot.md",
        "docs/compatibility/tools.md",
        "docs/development/scaffolding.md",
        "docs/development/dependencies.md",
    ):
        path = repo_root / rel
        if path.is_file():
            texts[rel] = path.read_text(encoding="utf-8")
    return texts


def test_forge_owned_content_has_no_direct_optional_tool_reference() -> None:
    for rel, text in _owned_guidance_texts().items():
        assert "agent-tty" not in text.lower(), rel
        assert "agent_tty" not in text.lower(), rel
        assert "AGENT_TTY" not in text, rel


def test_bundled_skill_docs_cover_interactive_guidance() -> None:
    repo_root = Path(__file__).resolve().parents[2]
    skill_root = skill_source_root()
    skill_md = " ".join((skill_root / "SKILL.md").read_text(encoding="utf-8").split())
    testing = " ".join(
        (skill_root / "references" / "testing.md").read_text(encoding="utf-8").split()
    )
    layout = " ".join(
        (skill_root / "references" / "project-layout.md").read_text(encoding="utf-8").split()
    )
    templates_doc = " ".join(
        (repo_root / "docs" / "templates.md").read_text(encoding="utf-8").split()
    )

    for needle in (
        ".agents/rules/testing.md",
        "tests/scenarios/panel.md",
        "tests/scenarios/stream.md",
        "nvim-plugin-dev",
        "nvim-debug",
        "nvim-pilot",
        "never auto-install",
        "automatic upgrade",
        "included in generated projects",
    ):
        assert needle in skill_md, needle
    assert "agent-tty" not in skill_md.lower()

    for needle in (
        ".agents/rules/testing.md",
        "tests/scenarios/panel.md",
        "tests/scenarios/stream.md",
        "nvim-plugin-dev",
        "authorized",
        "unverified",
        "separately",
        "cquit 1",
    ):
        assert needle in testing, needle
    for forbidden in ("agent-tty", "AGENT_TTY_HOME", "result.ok", "result.timedOut", "Chromium"):
        assert forbidden not in testing, forbidden

    for needle in (
        "tests/scenarios/*.md",
        "nvim-pilot",
        "tests/scenarios/",
        "automatic upgrade",
        "historical `.agents/rules/interactive-testing.md`",
    ):
        assert needle in layout, needle
    assert "agent-tty" not in layout.lower()

    for needle in (
        "interactive-testing.md",
        "tests/scenarios/panel.md",
        "tests/scenarios/stream.md",
        "nvim-plugin-dev",
        "nvim-pilot",
        "nvim-debug",
        "core",
        "optional",
        "`--no-mcp`",
        "unverified",
        "tests/scenarios/*.md",
        "automatic upgrade",
        "install --dry-run",
    ):
        assert needle in templates_doc, needle
    for forbidden in ("agent-tty", "AGENT_TTY_HOME", "result.ok", "result.timedOut", "Chromium"):
        assert forbidden not in templates_doc, forbidden


@pytest.mark.parametrize("template_id", TEMPLATE_IDS)
def test_all_rendered_lua_files_pass_real_nvim_syntax_check(template_id: str) -> None:
    import shutil
    import tempfile

    nvim_path = shutil.which("nvim")
    if not nvim_path:
        pytest.skip("real nvim not available")
    from pathlib import Path

    from nvim_forge.adapters import CommandRunner
    from nvim_forge.adapters.neovim import NeovimAdapter

    adapter = NeovimAdapter(nvim_path, runner=CommandRunner(), env=dict(os.environ))
    variants = [None, "managed"] if template_id == "basic" else [None]
    for variant in variants:
        rendered = render_project(
            load_template(template_id), normalize_names("syntax-gate.nvim"), variant=variant
        )
        with tempfile.TemporaryDirectory() as td:
            paths = []
            for item in rendered.files:
                if item.path.endswith(".lua"):
                    dest = Path(td) / item.path
                    dest.parent.mkdir(parents=True, exist_ok=True)
                    dest.write_text(item.content, encoding="utf-8")
                    paths.append(dest)
            result = adapter.check_lua_syntax(paths)
            assert result.ok, (template_id, variant, result.stderr)
