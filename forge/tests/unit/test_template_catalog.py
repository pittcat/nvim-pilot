from __future__ import annotations

import json

import pytest

from nvim_forge.errors import TemplateError
from nvim_forge.scaffolding.manifest import list_templates, load_template
from nvim_forge.scaffolding.naming import normalize_names
from nvim_forge.scaffolding.render import render_project
from nvim_forge.workflows.scaffold import run_templates
from tests.support.chaos_matrix import validate_chaos_files

TEMPLATE_IDS = ["basic", "library", "tui", "agent", "rpc", "cli"]
SORTED_TEMPLATE_IDS = sorted(TEMPLATE_IDS)


def test_all_six_templates_are_packaged_with_metadata() -> None:
    templates = list_templates()
    assert [item.id for item in templates] == SORTED_TEMPLATE_IDS
    for manifest in templates:
        public = manifest.to_public_dict()
        assert public["schema_version"] == "1"
        assert public["description"]
        assert public["min_nvim"]
        assert public["lua"] == ">=5.1"
        assert public["capabilities"]
        assert isinstance(public["features"], dict) and public["features"]
        assert public["files"]
        assert public["rules"]
        assert ".mcp.json" in public["mcp_files"]
        assert ".codex/config.toml" in public["mcp_files"]
        assert ".agents/skills" in public["mcp_skill_dirs"]
        assert ".claude/skills" in public["mcp_skill_dirs"]


def test_template_feature_support_is_queryable() -> None:
    result = run_templates()
    assert result.data is not None
    templates = {item["id"]: item for item in result.data["templates"]}
    assert set(templates) == set(TEMPLATE_IDS)
    assert templates["basic"]["features"]["command"] is True
    assert templates["basic"]["features"]["runtime_dependencies"] == []

    assert templates["library"]["features"]["plugin_entry"] is False
    assert templates["library"]["features"]["pure_lua"] is True
    assert templates["library"]["requirements"]["runtime_lua_dependencies"] == []

    assert templates["tui"]["features"]["tui"] is True
    assert templates["tui"]["features"]["ui_framework"] == "morph.nvim"
    assert templates["tui"]["features"]["consumer_install"] == ["git-only"]
    assert templates["tui"]["features"]["luarocks_publishable"] is False
    deps = templates["tui"]["requirements"]["runtime_lua_dependencies"]
    assert deps == [
        {
            "name": "morph-nvim",
            "git": "github:jrop/morph.nvim",
            "version": "v0.2.4",
            "license": "MIT",
        }
    ]

    assert templates["agent"]["features"]["streaming"] is True
    assert templates["agent"]["features"]["transports"] == ["fixture", "cli"]
    assert templates["agent"]["features"]["runtime_dependencies"] == []

    assert templates["rpc"]["features"]["jsonrpc"] is True
    assert templates["rpc"]["features"]["transport"] == "stdio"
    assert templates["rpc"]["features"]["network_ports"] is False
    assert templates["rpc"]["features"]["runtime_dependencies"] == []
    assert templates["rpc"]["requirements"]["runtime_lua_dependencies"] == []

    assert templates["cli"]["features"]["oneshot"] is True
    assert templates["cli"]["features"]["process_cleanup"] is True
    assert templates["cli"]["features"]["streaming"] is False
    assert templates["cli"]["features"]["runtime_dependencies"] == []
    assert templates["cli"]["requirements"]["runtime_lua_dependencies"] == []
    assert "managed" not in templates["cli"].get("variants", {})


@pytest.mark.parametrize("template_id", TEMPLATE_IDS)
def test_template_exposes_local_rules_and_expected_scenarios(template_id: str) -> None:
    manifest = load_template(template_id)
    assert ".agents/rules/interactive-testing.md" not in manifest.rules
    public = manifest.to_public_dict()
    assert ".agents/rules/interactive-testing.md" not in public["rules"]
    assert ".agents/rules/testing.md" in manifest.rules
    assert ".agents/rules/debugging.md" in manifest.rules
    assert "agent-tty" not in manifest.requirements.get("runtime_lua_dependencies", [])
    assert "agent-tty" not in manifest.requirements.get("test_lua_dependencies", [])
    names = normalize_names(f"scenario-{template_id}.nvim")
    rendered = render_project(manifest, names)
    files = {item.path: item.content for item in rendered.files}
    assert "agent-tty" not in files["lux.toml"]
    assert ".agents/rules/interactive-testing.md" not in files

    scenario_paths = sorted(path for path in files if path.startswith("tests/scenarios/"))
    expected_paths = {
        "basic": ["tests/scenarios/chaos.json", "tests/scenarios/chaos.md"],
        "library": ["tests/scenarios/chaos.json", "tests/scenarios/chaos.md"],
        "cli": ["tests/scenarios/chaos.json", "tests/scenarios/chaos.md"],
        "rpc": ["tests/scenarios/chaos.json", "tests/scenarios/chaos.md"],
        "agent": [
            "tests/scenarios/chaos.json",
            "tests/scenarios/chaos.md",
            "tests/scenarios/stream.md",
        ],
        "tui": [
            "tests/scenarios/chaos.json",
            "tests/scenarios/chaos.md",
            "tests/scenarios/panel.md",
        ],
    }[template_id]
    assert scenario_paths == expected_paths
    assert names.namespace in files["tests/scenarios/chaos.md"]
    if manifest.features.get("plugin_entry", True):
        assert names.command_name in files["tests/scenarios/chaos.md"]
        assert names.command_name in files["AGENTS.md"]
    if template_id == "tui":
        assert names.command_name in files["tests/scenarios/panel.md"]
        assert names.namespace in files["tests/scenarios/panel.md"]
    elif template_id == "agent":
        assert names.command_name in files["tests/scenarios/stream.md"]
        assert names.namespace in files["tests/scenarios/stream.md"]
    assert "tests/scenarios/chaos.md" in files["AGENTS.md"]
    assert validate_chaos_files(template_id, files) == []

    for path in scenario_paths:
        if path.endswith(".md"):
            assert not path.startswith(("tests/unit/", "tests/integration/", "tests/ui/"))
        assert path not in files["scripts/test.lua"]
    assert "tests/scenarios" not in files["scripts/test.lua"]
    assert "interactive-testing.md" not in files["AGENTS.md"]


@pytest.mark.parametrize("template_id", TEMPLATE_IDS)
def test_template_renders_consistent_project_for_each_name(template_id: str) -> None:
    manifest = load_template(template_id)
    for name in ("awesome.nvim", "My-Plugin", "foo_bar"):
        names = normalize_names(name)
        rendered = render_project(manifest, names)
        by_path = {item.path: item.content for item in rendered.files}
        assert f"lua/{names.namespace}/init.lua" in by_path
        assert "AGENTS.md" in by_path and by_path["AGENTS.md"] == by_path["CLAUDE.md"]
        assert f"doc/{names.namespace}.txt" in by_path
        assert "README.md" in by_path
        assert "scripts/test.lua" in by_path
        assert "tests/minimal_init.lua" in by_path
        if manifest.features.get("plugin_entry", True):
            assert names.plugin_file in by_path
            assert names.command_name in by_path[names.plugin_file]
            assert names.command_name in by_path["AGENTS.md"]
        else:
            assert names.plugin_file not in by_path
        for rel in manifest.rules:
            assert rel in by_path, (template_id, name, rel)
            assert rel in by_path["AGENTS.md"], (template_id, name, rel)
        assert names.namespace in by_path["README.md"]
        for path, content in by_path.items():
            assert "{{" not in content and "{%" not in content and "{#" not in content, path
            assert content.endswith("\n"), path
            assert "\r" not in content, path


@pytest.mark.parametrize("template_id", TEMPLATE_IDS)
def test_composition_rules_and_architecture_doc_render_per_template(template_id: str) -> None:
    manifest = load_template(template_id)
    names = normalize_names("compose-demo.nvim")
    rendered = render_project(manifest, names)
    files = {item.path: item.content for item in rendered.files}

    assert ".agents/rules/composition.md" in manifest.rules
    rule = files[".agents/rules/composition.md"]
    arch = files["docs/architecture.md"]
    assert len(rule.encode("utf-8")) > 1000
    assert len(arch.encode("utf-8")) > 1000
    assert ".agents/rules/composition.md" in files["AGENTS.md"]
    assert "docs/architecture.md" in files["AGENTS.md"]
    assert "docs/architecture.md" in rule
    assert "`docs/architecture.md`" in rule
    for text in (rule, arch):
        assert "agent-tty" not in text.lower()
        assert "interactive-testing.md" not in text
        assert "tests/scenarios/" not in text or template_id in {"tui", "agent"}
        assert "`tests/scenarios/" not in text

    if template_id == "library":
        assert "no plugin entry under `plugin/`" in rule
        assert ".agents/rules/neovim-api.md" not in rule
        assert names.plugin_file not in files
    else:
        assert f"lua/{names.namespace}/init.lua" in rule
    if template_id == "cli":
        assert "`scripts/mock_cli.lua`" in rule and "spawn_error" in rule
    elif template_id == "tui":
        assert "morph.nvim" in rule and "Git-only" in rule
        assert "For LuaRocks distribution" not in rule and "For LuaRocks distribution" not in arch
    elif template_id == "rpc":
        assert "non-JSON-RPC" in rule or "does not speak" in rule
    elif template_id == "agent":
        assert "session B" in rule and "late chunks" in rule
    elif template_id == "basic":
        assert "nvim-pilot.toml" in rule


def test_library_template_has_no_plugin_entry_or_vim_dependency() -> None:
    manifest = load_template("library")
    names = normalize_names("calc.nvim")
    rendered = render_project(manifest, names)
    paths = {item.path for item in rendered.files}
    assert "plugin/calc.lua" not in paths
    init_lua = {item.path: item.content for item in rendered.files}["lua/calc/init.lua"]
    code = "\n".join(line for line in init_lua.splitlines() if not line.strip().startswith("--"))
    assert "vim." not in code
    assert 'require("vim' not in code


def test_manifest_sources_all_exist_and_invalid_render_fails(monkeypatch) -> None:
    for template_id in TEMPLATE_IDS:
        manifest = load_template(template_id)
        rendered = render_project(manifest, normalize_names("check.nvim"))
        assert rendered.files
    from nvim_forge.scaffolding import render as render_mod

    original = render_mod.read_template_source

    def broken(template_id: str, source: str) -> str:
        if template_id == "rpc" and source.endswith("lua_init.lua.j2"):
            return "return {{ missing_in_rpc }}"
        return original(template_id, source)

    manifest = load_template("rpc")
    monkeypatch.setattr(render_mod, "read_template_source", broken)
    with pytest.raises(TemplateError, match="missing_in_rpc"):
        render_project(manifest, normalize_names("check.nvim"))


def test_manifest_public_json_serializable() -> None:
    result = run_templates()
    payload = json.dumps(result.data, ensure_ascii=False)
    assert len(payload) > 100


def test_readmes_document_native_release_steps_without_forge() -> None:
    for template_id in TEMPLATE_IDS:
        manifest = load_template(template_id)
        rendered = render_project(manifest, normalize_names(f"demo-{template_id}.nvim"))
        text = {item.path: item.content for item in rendered.files}["README.md"]
        assert "generate-rockspec" in text
        assert "lsx " not in text
        assert "git tag" in text
        if template_id == "tui":
            assert "Git-only" in text
            assert "LuaRocks" in text
            assert "lx install-rockspec" not in text
        else:
            assert "lx install-rockspec" in text


@pytest.mark.parametrize("template_id", TEMPLATE_IDS)
def test_generated_docs_cover_help_tags_root_rockspec_and_delivery_eligibility(
    template_id: str,
) -> None:
    manifest = load_template(template_id)
    rendered = render_project(manifest, normalize_names(f"delivery-{template_id}.nvim"))
    files = {item.path: item.content for item in rendered.files}
    readme = " ".join(files["README.md"].split())
    agents = " ".join(files["AGENTS.md"].split())

    for text in (readme, agents):
        assert "doc/tags" in text
        assert "helptags_missing" in text and "helptags_outdated" in text
        assert "nvim-forge docs" in text and "docs --check" in text
        assert "existing_rockspec_preserved" in text
        assert "dist/" in text
        assert "isolated copy" in text
        assert "batch-delete" in text or "batch delete" in text
        assert "*.rockspec" in text
        assert "verify_install_skipped" in text
        assert "luarocks_publishable: false" in text
        assert "source_owner_placeholder" in text
        assert "OWNER" in text
        assert "does not lift" in text
    if template_id == "tui":
        assert "morph.nvim" in readme and "v0.2.4" in readme
        assert "publish_restricted" in readme
        assert "not a passed installation check" in readme
    else:
        assert "LuaRocks-capable" in readme
        assert "executes a real local rockspec install check" in readme


@pytest.mark.parametrize("template_id", TEMPLATE_IDS)
def test_templates_package_verify_scripts_and_manager_guides(template_id: str) -> None:
    manifest = load_template(template_id)
    outputs = {item.output for item in manifest.files}
    assert {
        "scripts/verify.lua",
        "scripts/verify/managers.lua",
        "scripts/verify/feature.lua",
    } <= outputs

    names = normalize_names(f"guide-{template_id}.nvim")
    rendered = render_project(manifest, names)
    files = {item.path: item.content for item in rendered.files}
    readme = files["README.md"]
    doc = files[f"doc/{names.namespace}.txt"]
    feature = files["scripts/verify/feature.lua"]
    verify = files["scripts/verify.lua"]

    for marker in ("lazy-remote", "lazy-local", "vim-plug-remote", "vim-plug-local"):
        assert f"<!-- install-config:{marker} -->" in readme
    assert "replace `OWNER`" in readme
    assert "lazy.nvim" in readme and "vim-plug" in readme
    for needle in (
        "--lazy-path",
        "--plug-path",
        "--source local",
        "--source git",
        "--source remote",
        "--repo",
        "--commit",
        "--gate",
        "--expected-commit",
        "Safe uninstall",
        "Release checklist",
        "scripts/verify/feature.lua",
        "passed",
        "failed",
        "blocked",
        "skipped",
        "Exit codes",
        "manager_version",
    ):
        assert needle in readme, (template_id, needle)
    assert "Installation with lazy.nvim and vim-plug" in readme
    if template_id == "tui":
        assert "v0.2.4" in readme and "morph.nvim" in readme
        assert "--morph-path" in readme
    else:
        assert (
            "--morph-path"
            not in readme.split("## Release checklist", 1)[0].split("## Author verification", 1)[-1]
            or template_id != "tui"
        )
    assert f"{names.namespace}-install" in doc
    assert "scripts/verify.lua --manager all --source local" in doc
    assert "scripts/verify.lua --manager all --source git" in doc
    assert "--source remote" in doc
    assert "nvim-forge.verify/v1" in files["scripts/verify/managers.lua"]
    assert f'template = "{template_id}"' in verify
    assert f'namespace = "{names.namespace}"' in verify
    if template_id == "library":
        assert 'name = "feature"' in feature
        assert 'name = "health"' not in feature
        assert 'kind = "library"' in verify
        assert "lazy = false" in readme
    else:
        assert 'name = "first_use"' in feature
        assert 'name = "config"' in feature
        assert 'name = "feature"' in feature
        assert 'name = "health"' in feature
        assert 'cmd = "' in readme
        assert 'main = "' in readme


@pytest.mark.parametrize("template_id", TEMPLATE_IDS)
def test_chaos_criteria_report_deleted_assertion_as_coverage_gap(template_id: str) -> None:
    manifest = load_template(template_id)
    rendered = render_project(manifest, normalize_names("coverage-gap.nvim"))
    files = {item.path: item.content for item in rendered.files}
    assert validate_chaos_files(template_id, files) == []
    criteria = json.loads(files["tests/scenarios/chaos.json"])
    target_layer = "UI" if criteria["layers"]["UI"]["status"] == "applicable" else "状态"
    target_case = criteria["layers"][target_layer]["cases"][0]
    file = target_case["file"]
    name = target_case["name"]
    opened = dict(files)
    original = files[file]
    assert f'T["{name}"]' in original
    opened[file] = original.replace(f'T["{name}"]', f'T["removed-{name}"]')
    problems = validate_chaos_files(template_id, opened)
    assert any(name in problem for problem in problems), problems
