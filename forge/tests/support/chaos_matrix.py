"""Validation helpers for shipped chaos seven-layer criteria."""

from __future__ import annotations

import json
import re
from collections.abc import Mapping
from typing import Any

LAYERS = ("UI", "交互", "状态", "协议", "生命周期", "资源", "环境")
_CASE_RE = re.compile(r"""T\[\s*(?:"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)')\s*\]""")


def case_names(content: str) -> set[str]:
    names: set[str] = set()
    for match in _CASE_RE.finditer(content):
        raw = match.group(1) if match.group(1) is not None else match.group(2)
        names.add(raw.replace('\\"', '"').replace("\\'", "'").replace("\\\\", "\\"))
    return names


def _is_text(value: Any) -> bool:
    return isinstance(value, str) and bool(value.strip())


def _validate_case_entries(
    entries: Any,
    files: Mapping[str, str],
    collected: dict[str, set[str]],
    label: str,
) -> list[str]:
    problems: list[str] = []
    if not isinstance(entries, list) or not entries:
        return [f"{label}: cases must be a non-empty list"]
    for entry in entries:
        if not isinstance(entry, dict):
            problems.append(f"{label}: case entry must be an object")
            continue
        file = entry.get("file")
        name = entry.get("name")
        if not _is_text(file) or not _is_text(name):
            problems.append(f"{label}: case entry needs file and name")
            continue
        if file not in files:
            problems.append(f"{label}: case file missing from project: {file}")
            continue
        if file not in collected:
            collected[file] = case_names(files[file])
        if name not in collected[file]:
            problems.append(f"{label}: case not collected in {file}: {name}")
    return problems


def validate_chaos_files(
    template_id: str,
    files: Mapping[str, str],
    *,
    required_status: Mapping[str, str] | None = None,
) -> list[str]:
    """Return problems for a rendered project's chaos scenario and criteria.

    ``required_status`` optionally maps layer -> expected status so
    not_applicable cells cannot silently replace applicable coverage.
    """
    problems: list[str] = []
    scenario_path = "tests/scenarios/chaos.md"
    criteria_path = "tests/scenarios/chaos.json"
    if scenario_path not in files:
        problems.append(f"{template_id}: missing {scenario_path}")
    if criteria_path not in files:
        return [*problems, f"{template_id}: missing {criteria_path}"]
    try:
        data = json.loads(files[criteria_path])
    except json.JSONDecodeError as exc:
        return [*problems, f"{template_id}: invalid chaos.json: {exc}"]
    if not isinstance(data, dict):
        return [*problems, f"{template_id}: chaos.json must be an object"]
    if data.get("schema_version") != "1":
        problems.append(f"{template_id}: unsupported chaos schema_version")
    if data.get("template") != template_id:
        problems.append(f"{template_id}: chaos template id mismatch")
    if data.get("scenario") != scenario_path:
        problems.append(f"{template_id}: chaos scenario path mismatch")

    collected: dict[str, set[str]] = {}
    seen_ids: set[str] = set()

    def validate_id(value: Any, label: str) -> None:
        if not _is_text(value):
            problems.append(f"{label}: missing scenario_id")
        elif value in seen_ids:
            problems.append(f"{label}: duplicate scenario_id {value}")
        else:
            seen_ids.add(value)

    baseline = data.get("baseline")
    if not isinstance(baseline, dict):
        problems.append(f"{template_id}: missing baseline entry")
    else:
        validate_id(baseline.get("scenario_id"), f"{template_id} baseline")
        if not _is_text(baseline.get("description")):
            problems.append(f"{template_id} baseline: missing description")
        if not _is_text(baseline.get("evidence")):
            problems.append(f"{template_id} baseline: missing evidence")
        problems.extend(
            _validate_case_entries(
                baseline.get("cases"), files, collected, f"{template_id} baseline"
            )
        )

    layers = data.get("layers")
    if not isinstance(layers, dict):
        return [*problems, f"{template_id}: missing layers object"]
    if set(layers) != set(LAYERS):
        missing = sorted(set(LAYERS) - set(layers))
        extra = sorted(set(layers) - set(LAYERS))
        if missing:
            problems.append(f"{template_id}: missing layers: {', '.join(missing)}")
        if extra:
            problems.append(f"{template_id}: unexpected layers: {', '.join(extra)}")
    for layer in LAYERS:
        cell = layers.get(layer)
        label = f"{template_id}/{layer}"
        if not isinstance(cell, dict):
            problems.append(f"{label}: layer entry must be an object")
            continue
        status = cell.get("status")
        if status not in {"applicable", "not_applicable"}:
            problems.append(f"{label}: invalid status {status!r}")
            continue
        if required_status and required_status.get(layer) not in (None, status):
            problems.append(
                f"{label}: status mismatch, expected {required_status[layer]}, got {status}"
            )
        if status == "not_applicable":
            if not _is_text(cell.get("basis")):
                problems.append(f"{label}: not_applicable requires a non-empty basis")
            continue
        validate_id(cell.get("scenario_id"), label)
        if not _is_text(cell.get("criteria")):
            problems.append(f"{label}: missing criteria")
        assertions = cell.get("assertions")
        if (
            not isinstance(assertions, list)
            or not assertions
            or not all(_is_text(item) for item in assertions)
        ):
            problems.append(f"{label}: applicable layer needs non-empty assertions")
        if not _is_text(cell.get("evidence")):
            problems.append(f"{label}: applicable layer needs evidence")
        problems.extend(_validate_case_entries(cell.get("cases"), files, collected, label))
    return problems


def audit_template_set(
    template_ids: list[str] | tuple[str, ...],
    criteria_template_ids: list[str] | tuple[str, ...],
    skill_templates_doc: str,
    skill_seven_layers_doc: str,
) -> list[str]:
    """Compare manifest template IDs, criteria IDs and Skill documentation.

    A new template without criteria or Skill coverage fails; a criteria entry
    for a removed template also fails.
    """
    problems: list[str] = []
    actual = set(template_ids)
    criteria = set(criteria_template_ids)
    if not actual:
        problems.append("no templates discovered")
    missing_criteria = sorted(actual - criteria)
    if missing_criteria:
        problems.append("templates without chaos criteria: " + ", ".join(missing_criteria))
    extra_criteria = sorted(criteria - actual)
    if extra_criteria:
        problems.append("chaos criteria without template: " + ", ".join(extra_criteria))
    for template in sorted(actual):
        if template not in skill_templates_doc:
            problems.append(f"Skill templates criteria lack {template}")
        if template not in skill_seven_layers_doc:
            problems.append(f"Skill seven-layer matrix lacks {template}")
    for layer in LAYERS:
        if layer not in skill_seven_layers_doc:
            problems.append(f"Skill seven-layer matrix lacks layer {layer}")
    return problems
