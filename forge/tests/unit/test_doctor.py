from __future__ import annotations

import json
import sys
from pathlib import Path

from nvim_forge.adapters.nvim_pilot import EXPECTED_SKILLS, KNOWN_SKILLS
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.errors import EXIT_ENVIRONMENT, EXIT_OK
from nvim_forge.workflows.doctor import run_doctor


def _write_script(path: Path, body: str) -> Path:
    path.write_text(f"#!{sys.executable}\n{body}", encoding="utf-8")
    path.chmod(0o755)
    return path


def _make_fake_tools(base: Path, names: list[str] | None = None) -> dict[str, Path]:
    base.mkdir(parents=True, exist_ok=True)
    nvim = _write_script(
        base / "nvim",
        """
import json, sys
if "--version" in sys.argv:
    print("NVIM v0.11.0")
    print("LuaJIT 2.1.1700000000")
else:
    print(json.dumps({
        "version": {"major": 0, "minor": 11, "patch": 0, "prerelease": "", "build": ""},
        "jit": "LuaJIT 2.1.1700000000",
        "lua_version": "Lua 5.1",
        "api_level": 13,
        "has_uv": True,
        "has_0_10": True,
        "has_0_9": True,
        "has_unix": True,
        "has_win32": False,
        "cpath": "./?.so",
    }))
""",
    )
    lx = _write_script(
        base / "lx",
        """
import sys
if "--version" in sys.argv:
    print("lux-cli 0.55.10")
else:
    print("ok")
""",
    )
    git = _write_script(base / "git", 'print("git version 2.45.0")\n')
    skill_names = list(EXPECTED_SKILLS) if names is None else names
    mcp = _write_script(
        base / "nvim-pilot",
        f"""
import os, sys
names = {skill_names!r}
if "--version" in sys.argv:
    print("nvim-pilot 0.8.0 (sha:test)")
elif sys.argv[1:3] == ["skills", "list"]:
    for n in names:
        print(f"{{n}}\\tdescription")
elif sys.argv[1:3] == ["skills", "install"]:
    d = sys.argv[sys.argv.index("--dir") + 1]
    for n in names:
        p = os.path.join(d, n, "SKILL.md")
        if os.path.isfile(p):
            print(f"skipped  {{p}}")
        else:
            print(f"create    {{p}}")
else:
    sys.exit(2)
""",
    )
    return {"nvim": nvim, "lx": lx, "git": git, "nvim_pilot": mcp}


def _config(tmp_path: Path, tools: dict[str, Path] | None, path_env: str) -> AppConfig:
    tp = (
        ToolPaths(
            nvim=str(tools["nvim"]),
            lx=str(tools["lx"]),
            git=str(tools["git"]),
            nvim_pilot=str(tools["nvim_pilot"]),
        )
        if tools
        else ToolPaths()
    )
    env = {"PATH": path_env, "HOME": str(tmp_path / "home")}
    return AppConfig(cwd=tmp_path / "project", env=env, tools=tp)


def test_doctor_missing_required_tools_exits_environment(tmp_path: Path) -> None:
    project = tmp_path / "project"
    project.mkdir()
    result = run_doctor(_config(tmp_path, None, ""))
    assert result.exit_code == EXIT_ENVIRONMENT
    assert result.data is not None
    assert result.data["required_ok"] is False
    assert result.data["native_tools"]["nvim"]["status"] == "missing"
    assert result.data["native_tools"]["lx"]["status"] == "missing"
    codes = {d.code for d in result.diagnostics}
    assert {"nvim_missing", "lx_missing"} <= codes
    assert result.message and "exit 3" in result.message


def test_doctor_success_with_fake_native_tools_and_missing_optional(tmp_path: Path) -> None:
    project = tmp_path / "project"
    project.mkdir()
    tools = _make_fake_tools(tmp_path / "bin")
    result = run_doctor(_config(tmp_path, tools, str(tmp_path / "bin")))
    assert result.exit_code == EXIT_OK, result.message
    assert result.data is not None
    assert result.data["required_ok"] is True
    assert result.data["native_tools"]["nvim"]["status"] == "ok"
    assert result.data["native_tools"]["nvim"]["lua_implementation"] == "luajit"
    assert result.data["native_tools"]["nvim"]["lua_abi"] == "5.1"
    assert result.data["native_tools"]["lx"]["status"] == "ok"
    assert result.data["native_tools"]["git"]["status"] == "ok"
    # optional tools are not on PATH -> missing but do not fail the command
    assert result.data["optional_tools"]["stylua"]["status"] == "missing"
    assert result.data["nvim_pilot"]["status"] == "ok"
    assert len(result.data["nvim_pilot"]["skills"]) == 10
    assert result.data["project"]["detected"] is False
    assert result.exit_code == 0


def test_doctor_missing_optional_and_mcp_do_not_fail(tmp_path: Path) -> None:
    project = tmp_path / "project"
    project.mkdir()
    tools = _make_fake_tools(tmp_path / "bin")
    config = _config(tmp_path, tools, "")
    config = AppConfig(
        cwd=config.cwd,
        env=config.env,
        tools=ToolPaths(nvim=str(tools["nvim"]), lx=str(tools["lx"]), git=None, nvim_pilot=None),
    )
    result = run_doctor(config)
    assert result.exit_code == EXIT_OK
    assert result.data is not None
    assert result.data["nvim_pilot"]["status"] == "missing"
    assert result.data["native_tools"]["git"]["status"] == "missing"
    codes = {d.code for d in result.diagnostics}
    assert "nvim_pilot_missing" in codes
    assert "stylua_missing" in codes


def test_doctor_reports_incompatible_old_lx(tmp_path: Path) -> None:
    project = tmp_path / "project"
    project.mkdir()
    tools = _make_fake_tools(tmp_path / "bin")
    old_lx = _write_script(tmp_path / "bin" / "old-lx", 'print("lux-cli 0.50.0")\n')
    config = _config(tmp_path, tools, str(tmp_path / "bin"))
    config = AppConfig(
        cwd=config.cwd,
        env=config.env,
        tools=ToolPaths(
            nvim=str(tools["nvim"]),
            lx=str(old_lx),
            git=str(tools["git"]),
            nvim_pilot=str(tools["nvim_pilot"]),
        ),
    )
    result = run_doctor(config)
    assert result.exit_code == EXIT_ENVIRONMENT
    assert result.data is not None
    assert result.data["native_tools"]["lx"]["status"] == "incompatible"
    assert any(d.code == "lx_incompatible" for d in result.diagnostics)


def test_doctor_project_section_valid_and_invalid_configs(tmp_path: Path) -> None:
    project = tmp_path / "project"
    project.mkdir()
    (project / "lux.toml").write_text('package = "x"\nversion = "0.1.0"\n', encoding="utf-8")
    (project / ".mcp.json").write_text(
        json.dumps(
            {
                "mcpServers": {
                    "nvim": {
                        "type": "stdio",
                        "command": "nvim-pilot",
                        "args": ["--connect", "auto"],
                    }
                }
            }
        ),
        encoding="utf-8",
    )
    (project / ".codex").mkdir()
    (project / ".codex" / "config.toml").write_text(
        '[mcp_servers.nvim]\ncommand = "nvim-pilot"\nargs = ["--connect", "auto"]\n',
        encoding="utf-8",
    )
    for rel in (".agents/skills", ".claude/skills"):
        for name in EXPECTED_SKILLS:
            d = project / rel / name
            d.mkdir(parents=True)
            d.joinpath("SKILL.md").write_text("# skill\n", encoding="utf-8")
    tools = _make_fake_tools(tmp_path / "bin")
    result = run_doctor(_config(tmp_path, tools, str(tmp_path / "bin")))
    assert result.exit_code == EXIT_OK
    assert result.data is not None
    project_info = result.data["project"]
    assert project_info["detected"] is True
    assert project_info["client_configs"]["claude_code"]["status"] == "ok"
    assert project_info["client_configs"]["codex"]["status"] == "ok"
    assert project_info["skills"]["agents"]["status"] == "complete"
    assert project_info["skills"]["claude_code"]["status"] == "complete"
    assert "trust" in project_info

    # Now corrupt configs and mark one skill incomplete.
    (project / ".mcp.json").write_text("{not json", encoding="utf-8")
    (project / ".codex" / "config.toml").write_text("option = [\n", encoding="utf-8")
    (project / ".agents/skills/nvim-pilot/SKILL.md").unlink()
    result2 = run_doctor(_config(tmp_path, tools, str(tmp_path / "bin")))
    assert result2.data is not None
    project2 = result2.data["project"]
    assert project2["client_configs"]["claude_code"]["status"] == "invalid"
    assert project2["client_configs"]["codex"]["status"] == "invalid"
    missing_dirs = {d["status"] for d in [project2["skills"]["agents"]]}
    assert missing_dirs == {"incomplete"}


def test_doctor_reports_core_skill_missing_without_denying_skills_command(
    tmp_path: Path,
) -> None:
    project = tmp_path / "project"
    project.mkdir()
    names = [name for name in KNOWN_SKILLS if name != "nvim-debug"]
    tools = _make_fake_tools(tmp_path / "bin", names)
    result = run_doctor(_config(tmp_path, tools, str(tmp_path / "bin")))
    assert result.exit_code == EXIT_OK, result.message
    assert result.data is not None
    info = result.data["nvim_pilot"]
    assert info["status"] == "incomplete"
    assert info["skills_subcommand"] is True
    assert info["skills_list_ok"] is True
    assert info["core_skills_missing"] == ["nvim-debug"]
    codes = {d.code for d in result.diagnostics}
    assert "nvim_pilot_core_skills_missing" in codes
    assert "nvim_pilot_incompatible" not in codes


def test_doctor_warns_optional_skill_missing_without_blocking(tmp_path: Path) -> None:
    project = tmp_path / "project"
    project.mkdir()
    names = [name for name in KNOWN_SKILLS if name != "nvim-performance"]
    tools = _make_fake_tools(tmp_path / "bin", names)
    result = run_doctor(_config(tmp_path, tools, str(tmp_path / "bin")))
    assert result.exit_code == EXIT_OK, result.message
    assert result.data is not None
    info = result.data["nvim_pilot"]
    assert info["status"] == "ok"
    assert info["skills_subcommand"] is True
    assert "nvim-performance" in info["optional_skills_missing"]
    codes = {d.code for d in result.diagnostics}
    assert "nvim_pilot_optional_skills_missing" in codes
    assert "nvim_pilot_incompatible" not in codes


def test_doctor_static_project_skill_check_states_limitations(tmp_path: Path) -> None:
    project = tmp_path / "project"
    project.mkdir()
    (project / "lux.toml").write_text('package = "x"\n', encoding="utf-8")
    for rel in (".agents/skills", ".claude/skills"):
        for name in ("nvim-pilot", "nvim-debug", "nvim-plugin-dev"):
            directory = project / rel / name
            directory.mkdir(parents=True)
            (directory / "SKILL.md").write_text("# skill\n", encoding="utf-8")
    tools = _make_fake_tools(tmp_path / "bin")
    config = _config(tmp_path, tools, "")
    config = AppConfig(
        cwd=config.cwd,
        env=config.env,
        tools=ToolPaths(
            nvim=str(tools["nvim"]),
            lx=str(tools["lx"]),
            git=str(tools["git"]),
            nvim_pilot=None,
        ),
    )
    result = run_doctor(config)
    assert result.data is not None
    skills = result.data["project"]["skills"]
    for key in ("agents", "claude_code"):
        info = skills[key]
        assert info["status"] == "unverified"
        assert info["complete"] is False
        assert info["method"] == "static"
        assert set(info["visible_skills"]) == {"nvim-pilot", "nvim-debug", "nvim-plugin-dev"}
        assert "limitations" in info
