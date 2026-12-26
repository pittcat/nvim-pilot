from __future__ import annotations

import json
import tomllib
from pathlib import Path

from nvim_forge.scaffolding.mcp import (
    plan_claude_config,
    plan_codex_config,
    plan_mcp_configs,
)


def test_claude_config_create_and_parse(tmp_path: Path) -> None:
    plan = plan_claude_config(tmp_path)
    assert plan.status == "create"
    assert plan.content is not None
    data = json.loads(plan.content)
    server = data["mcpServers"]["nvim"]
    assert server["type"] == "stdio"
    assert server["command"] == "nvim-pilot"
    assert server["args"] == ["--connect", "auto"]


def test_claude_config_merge_preserves_other_servers(tmp_path: Path) -> None:
    existing = {
        "mcpServers": {"other": {"command": "other-server", "args": ["--x"]}},
        "extraTopLevel": True,
    }
    (tmp_path / ".mcp.json").write_text(json.dumps(existing), encoding="utf-8")
    plan = plan_claude_config(tmp_path)
    assert plan.status == "update"
    merged = json.loads(plan.content or "{}")
    assert merged["extraTopLevel"] is True
    assert merged["mcpServers"]["other"] == {"command": "other-server", "args": ["--x"]}
    assert merged["mcpServers"]["nvim"]["command"] == "nvim-pilot"


def test_claude_config_unchanged_when_matching(tmp_path: Path) -> None:
    (tmp_path / ".mcp.json").write_text(
        json.dumps(
            {"mcpServers": {"nvim": {"command": "nvim-pilot", "args": ["--connect", "auto"]}}}
        ),
        encoding="utf-8",
    )
    assert plan_claude_config(tmp_path).status == "unchanged"


def test_claude_config_conflicts(tmp_path: Path) -> None:
    path = tmp_path / ".mcp.json"
    path.write_text("{broken", encoding="utf-8")
    plan = plan_claude_config(tmp_path)
    assert plan.status == "conflict"
    assert "cannot parse JSON" in (plan.message or "")

    path.write_text(
        json.dumps({"mcpServers": {"nvim": {"command": "other", "args": []}}}),
        encoding="utf-8",
    )
    plan2 = plan_claude_config(tmp_path)
    assert plan2.status == "conflict"
    assert "different content" in (plan2.message or "")

    path.write_text(json.dumps({"mcpServers": []}), encoding="utf-8")
    plan3 = plan_claude_config(tmp_path)
    assert plan3.status == "conflict"


def test_codex_config_create_and_parse(tmp_path: Path) -> None:
    plan = plan_codex_config(tmp_path)
    assert plan.status == "create"
    data = tomllib.loads(plan.content or "")
    assert data["mcp_servers"]["nvim"]["command"] == "nvim-pilot"
    assert data["mcp_servers"]["nvim"]["args"] == ["--connect", "auto"]


def test_codex_config_merge_preserves_comments_and_other_servers(tmp_path: Path) -> None:
    codex = tmp_path / ".codex"
    codex.mkdir()
    original = (
        "# user comment\n"
        'model = "example"\n\n'
        "[mcp_servers.other]\n"
        'command = "other-server"\n'
        'args = ["--x"]\n'
    )
    (codex / "config.toml").write_text(original, encoding="utf-8")
    plan = plan_codex_config(tmp_path)
    assert plan.status == "update"
    content = plan.content or ""
    assert "# user comment" in content
    assert 'model = "example"' in content
    data = tomllib.loads(content)
    assert data["mcp_servers"]["other"]["command"] == "other-server"
    assert data["mcp_servers"]["nvim"]["args"] == ["--connect", "auto"]


def test_codex_config_unchanged_and_conflicts(tmp_path: Path) -> None:
    codex = tmp_path / ".codex"
    codex.mkdir()
    config = codex / "config.toml"
    config.write_text(
        '[mcp_servers.nvim]\ncommand = "nvim-pilot"\nargs = ["--connect", "auto"]\n',
        encoding="utf-8",
    )
    assert plan_codex_config(tmp_path).status == "unchanged"

    config.write_text('[mcp_servers.nvim]\ncommand = "other"\n', encoding="utf-8")
    plan = plan_codex_config(tmp_path)
    assert plan.status == "conflict"
    assert "different content" in (plan.message or "")

    config.write_text("broken = [\n", encoding="utf-8")
    plan2 = plan_codex_config(tmp_path)
    assert plan2.status == "conflict"

    config.write_text('mcp_servers = "not-a-table"\n', encoding="utf-8")
    plan3 = plan_codex_config(tmp_path)
    assert plan3.status == "conflict"


def test_plan_mcp_configs_returns_both(tmp_path: Path) -> None:
    plans = plan_mcp_configs(tmp_path)
    assert [(p.path, p.status) for p in plans] == [
        (".mcp.json", "create"),
        (".codex/config.toml", "create"),
    ]
