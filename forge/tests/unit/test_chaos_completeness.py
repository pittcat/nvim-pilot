"""Completeness gate for six-template chaos scenarios, criteria and Skill docs."""

from __future__ import annotations

import json
from pathlib import Path

import pytest

from nvim_forge.scaffolding.manifest import list_templates, load_template
from nvim_forge.scaffolding.naming import normalize_names
from nvim_forge.scaffolding.render import render_project
from tests.support.chaos_matrix import (
    LAYERS,
    audit_template_set,
    validate_chaos_files,
)

EXPECTED_TEMPLATES = {"basic", "library", "cli", "tui", "agent", "rpc"}
EXPECTED_NOT_APPLICABLE = {
    ("basic", "协议"): "basic template has no transport channel",
    ("library", "UI"): "pure Lua library has no UI",
    ("library", "交互"): "library has no editor entry",
    ("library", "协议"): "library has no transport channel",
    ("tui", "协议"): "TUI panel updates locally without protocol",
}
REPO_ROOT = Path(__file__).resolve().parents[3]


def _skill_doc(name: str) -> str:
    return (REPO_ROOT / "skills" / "nvim-chaos-test" / "references" / name).read_text(
        encoding="utf-8"
    )


def _required_status(template_id: str) -> dict[str, str]:
    return {
        layer: (
            "not_applicable" if (template_id, layer) in EXPECTED_NOT_APPLICABLE else "applicable"
        )
        for layer in LAYERS
    }


def _rendered_files(template_id: str, name: str) -> dict[str, str]:
    rendered = render_project(load_template(template_id), normalize_names(name))
    return {item.path: item.content for item in rendered.files}


def test_six_template_ids_scenarios_and_skill_criteria_are_complete() -> None:
    templates = list_templates()
    ids = [item.id for item in templates]
    assert set(ids) == EXPECTED_TEMPLATES
    templates_doc = _skill_doc("templates.md")
    seven_doc = _skill_doc("seven-layers.md")
    criteria_ids = []
    for template_id in ids:
        files = _rendered_files(template_id, f"complete-{template_id}.nvim")
        assert "tests/scenarios/chaos.md" in files
        assert "tests/scenarios/chaos.json" in files
        criteria_ids.append(json.loads(files["tests/scenarios/chaos.json"])["template"])
        problems = validate_chaos_files(
            template_id, files, required_status=_required_status(template_id)
        )
        assert problems == [], (template_id, problems)
    assert audit_template_set(ids, criteria_ids, templates_doc, seven_doc) == []
    for path in (
        "tests/scenarios/chaos.md",
        "tests/scenarios/chaos.json",
        "tests/scenarios/panel.md",
        "tests/scenarios/stream.md",
    ):
        assert path in templates_doc, path


def test_all_42_cells_have_evidence_or_not_applicable_basis() -> None:
    applicable = 0
    not_applicable = 0
    for manifest in list_templates():
        files = _rendered_files(manifest.id, f"cells-{manifest.id}.nvim")
        criteria = json.loads(files["tests/scenarios/chaos.json"])
        assert set(criteria["layers"]) == set(LAYERS)
        for layer in LAYERS:
            cell = criteria["layers"][layer]
            if cell["status"] == "applicable":
                applicable += 1
                assert cell["scenario_id"]
                assert cell["assertions"]
                assert cell["evidence"]
                assert cell["cases"]
            else:
                not_applicable += 1
                assert cell["basis"].strip()
    assert applicable + not_applicable == 42
    assert not_applicable == len(EXPECTED_NOT_APPLICABLE)
    assert applicable == 37


def test_completeness_gate_rejects_missing_evidence_mislabel_and_new_template() -> None:
    # 1. Missing evidence on an applicable cell.
    files = _rendered_files("tui", "fault-evidence.nvim")
    criteria = json.loads(files["tests/scenarios/chaos.json"])
    del criteria["layers"]["UI"]["evidence"]
    broken = dict(files)
    broken["tests/scenarios/chaos.json"] = json.dumps(criteria)
    problems = validate_chaos_files("tui", broken, required_status=_required_status("tui"))
    assert any("evidence" in problem for problem in problems), problems

    # 2. Applicable cell mislabeled not_applicable with a basis.
    files = _rendered_files("basic", "fault-mislabel.nvim")
    criteria = json.loads(files["tests/scenarios/chaos.json"])
    criteria["layers"]["UI"] = {
        "status": "not_applicable",
        "basis": "pretend there is no UI",
    }
    mislabeled = dict(files)
    mislabeled["tests/scenarios/chaos.json"] = json.dumps(criteria)
    problems = validate_chaos_files("basic", mislabeled, required_status=_required_status("basic"))
    assert any("status mismatch" in problem for problem in problems), problems

    # 3. New template without criteria or Skill adaptation.
    ids = [item.id for item in list_templates()]
    templates_doc = _skill_doc("templates.md")
    seven_doc = _skill_doc("seven-layers.md")
    problems = audit_template_set([*ids, "future"], [*ids, "future"], templates_doc, seven_doc)
    assert any("future" in problem for problem in problems), problems
    problems = audit_template_set(ids, ids[:-1], templates_doc, seven_doc)
    assert any("without chaos criteria" in problem for problem in problems), problems


@pytest.mark.parametrize("template_id", sorted(EXPECTED_TEMPLATES))
def test_control_baseline_scenario_is_present_and_owned(template_id: str) -> None:
    files = _rendered_files(template_id, f"baseline-{template_id}.nvim")
    criteria = json.loads(files["tests/scenarios/chaos.json"])
    baseline = criteria["baseline"]
    prefix = {
        "library": "LIB",
        "basic": "BASIC",
        "cli": "CLI",
        "tui": "TUI",
        "agent": "AGENT",
        "rpc": "RPC",
    }[template_id]
    assert baseline["scenario_id"] == f"{prefix}-BASE-1"
    assert baseline["description"].strip()
    assert baseline["evidence"].strip()
    assert baseline["cases"]
    for case in baseline["cases"]:
        assert case["file"] in files
        assert f'T["{case["name"]}"]' in files[case["file"]]
