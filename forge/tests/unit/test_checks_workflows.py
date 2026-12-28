from __future__ import annotations

import json
import os
import sys
from pathlib import Path

import pytest

from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.errors import EXIT_ENVIRONMENT, EXIT_ERROR, EnvironmentProblemError
from nvim_forge.workflows.checks import run_check, run_docs, run_fmt


def _write_exec(path: Path, body: str) -> Path:
    path.write_text(f"#!{sys.executable}\n{body}", encoding="utf-8")
    path.chmod(0o755)
    return path


PROBE_JSON = {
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
}


def _fake_nvim(path: Path, *, syntax_fail: bool = False) -> Path:
    return _write_exec(
        path,
        f"""
import json, re, sys
from pathlib import Path
joined = " ".join(sys.argv[1:])
if "--version" in sys.argv:
    print("NVIM v0.11.0")
    print("LuaJIT 2.1.1700000000")
elif "loadfile(f)" in joined:
    if {syntax_fail!r}:
        sys.stderr.write("bad.lua: syntax error")
        sys.exit(1)
    sys.stdout.write("OK")
elif "vim.json.encode(info)" in joined:
    print(json.dumps({PROBE_JSON!r}))
elif "health" in joined and "mod.check" in joined:
    sys.stdout.write("health: ok")
elif "helptags doc" in joined:
    doc = Path("doc")
    doc.mkdir(exist_ok=True)
    lines = []
    for path in sorted(doc.glob("*.txt")):
        for match in re.finditer(r"\\*([^\\s*]+)\\*", path.read_text(encoding="utf-8")):
            lines.append(f"{{match.group(1)}}\\t{{path.name}}\\t/*{{match.group(1)}}*")
    (doc / "tags").write_text("\\n".join(lines) + "\\n", encoding="utf-8")
    sys.stdout.write("OK")
elif "nvim_cmd" in joined and "cmd='help'" in joined:
    match = re.search(r'args=\\{{"([^"]+)"\\}}', joined)
    sys.stdout.write(match.group(1) if match else "")
else:
    print("OK")
""",
    )


def _fake_lx(path: Path) -> Path:
    return _write_exec(path, 'print("lux-cli 0.55.10")\n')


def _fake_stylua(path: Path, *, exit_code: int = 0) -> Path:
    record = path.with_suffix(".args.json")
    return _write_exec(
        path,
        f"""
import json, sys
if "--version" in sys.argv:
    print("stylua 2.7.0")
    sys.exit(0)
open({str(record)!r}, "w", encoding="utf-8").write(json.dumps(sys.argv[1:]))
if {exit_code} != 0:
    sys.stdout.write("Diff in lua/demo/init.lua")
sys.exit({exit_code})
""",
    )


def _make_project(tmp_path: Path) -> Path:
    project = tmp_path / "demo.nvim"
    (project / "lua" / "demo").mkdir(parents=True)
    (project / "plugin").mkdir()
    (project / "tests" / "unit").mkdir(parents=True)
    (project / "scripts").mkdir()
    (project / "lux.toml").write_text(
        'package = "demo"\nversion = "0.1.0"\nlua = ">=5.1"\n\n[build]\ntype = "builtin"\n',
        encoding="utf-8",
    )
    (project / "lux.lock").write_text('{"version": "2.0.0"}\n', encoding="utf-8")
    (project / ".luarc.json").write_text('{"workspace": {"library": []}}\n', encoding="utf-8")
    (project / "stylua.toml").write_text("column_width = 100\n", encoding="utf-8")
    (project / "selene.toml").write_text('std = "lua51"\n', encoding="utf-8")
    (project / ".mcp.json").write_text(
        json.dumps(
            {"mcpServers": {"nvim": {"command": "nvim-pilot", "args": ["--connect", "auto"]}}}
        ),
        encoding="utf-8",
    )
    (project / ".codex").mkdir()
    (project / ".codex" / "config.toml").write_text(
        '[mcp_servers.nvim]\ncommand = "nvim-pilot"\nargs = ["--connect", "auto"]\n',
        encoding="utf-8",
    )
    (project / "lua" / "demo" / "init.lua").write_text("return {}\n", encoding="utf-8")
    (project / "lua" / "demo" / "health.lua").write_text(
        "return { check = function() end }\n", encoding="utf-8"
    )
    (project / "plugin" / "demo.lua").write_text("-- plugin\n", encoding="utf-8")
    (project / "tests" / "minimal_init.lua").write_text("return 1\n", encoding="utf-8")
    (project / "tests" / "smoke.lua").write_text("io.stdout:write('smoke: ok')\n", encoding="utf-8")
    (project / "tests" / "unit" / "test_config.lua").write_text("return {}\n", encoding="utf-8")
    (project / "scripts" / "test.lua").write_text("-- runner\n", encoding="utf-8")
    return project


def _config(
    project: Path,
    nvim: Path | None,
    lx: Path | None,
    *,
    path_env: str = "",
    env_extra: dict[str, str] | None = None,
) -> AppConfig:
    env = {"PATH": path_env, "HOME": str(project / "home")}
    if env_extra:
        env.update(env_extra)
    return AppConfig(
        cwd=project,
        env=env,
        tools=ToolPaths(
            nvim=str(nvim) if nvim else None,
            lx=str(lx) if lx else None,
            git=None,
            nvim_pilot=None,
        ),
    )


def test_check_passes_with_missing_optional_tools_reported(tmp_path: Path) -> None:
    project = _make_project(tmp_path)
    nvim = _fake_nvim(tmp_path / "nvim")
    lx = _fake_lx(tmp_path / "lx")
    result = run_check(_config(project, nvim, lx))
    assert result.exit_code == 0, result.message
    assert result.data is not None
    assert result.data["required_ok"] is True
    assert result.data["counts"]["failed"] == 0
    names = {c["name"]: c["status"] for c in result.data["checks"]}
    assert names["lux.toml"] == "pass"
    assert names["lux.lock"] == "pass"
    assert names["lua syntax (Neovim LuaJIT)"] == "pass"
    assert names["health check"] == "pass"
    assert result.data["optional_tools"]["stylua"]["status"] == "missing"
    assert result.data["optional_tools"]["selene"]["status"] == "missing"
    assert {d.code for d in result.diagnostics} >= {"stylua_missing", "selene_missing"}


def test_check_missing_required_tools_exits_environment(tmp_path: Path) -> None:
    project = _make_project(tmp_path)
    nvim = _fake_nvim(tmp_path / "nvim")
    lx = _fake_lx(tmp_path / "lx")
    result = run_check(_config(project, None, lx))
    assert result.exit_code == EXIT_ENVIRONMENT
    assert result.data is not None
    assert result.data["required_ok"] is False
    assert any(d.code == "nvim_missing" for d in result.diagnostics)

    result2 = run_check(_config(project, nvim, None))
    assert result2.exit_code == EXIT_ENVIRONMENT
    assert any(d.code == "lx_missing" for d in result2.diagnostics)


def test_check_ci_required_optional_tool_missing_is_nonzero(tmp_path: Path) -> None:
    project = _make_project(tmp_path)
    nvim = _fake_nvim(tmp_path / "nvim")
    lx = _fake_lx(tmp_path / "lx")
    result = run_check(
        _config(project, nvim, lx, env_extra={"NVIM_FORGE_REQUIRE_OPTIONAL": "stylua"})
    )
    assert result.exit_code == EXIT_ENVIRONMENT
    assert any(d.code == "stylua_missing" for d in result.diagnostics)


def test_check_runs_optional_tools_when_present_and_fails_on_tool_error(tmp_path: Path) -> None:
    project = _make_project(tmp_path)
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    nvim = _fake_nvim(tmp_path / "nvim")
    lx = _fake_lx(tmp_path / "lx")
    _fake_stylua(bin_dir / "stylua", exit_code=0)
    _write_exec(bin_dir / "selene", 'import sys; print("selene 0.27.0"); sys.exit(0)\n')
    result = run_check(_config(project, nvim, lx, path_env=str(bin_dir)))
    assert result.exit_code == 0, result.message
    assert result.data is not None
    assert result.data["optional_tools"]["stylua"]["status"] == "ok"
    assert result.data["optional_tools"]["selene"]["status"] == "ok"
    names = {c["name"] for c in result.data["checks"]}
    assert {"stylua check", "selene check"} <= names

    _fake_stylua(bin_dir / "stylua", exit_code=1)
    result2 = run_check(_config(project, nvim, lx, path_env=str(bin_dir)))
    assert result2.exit_code == EXIT_ERROR
    assert any(d.code == "check_failed" and "stylua" in d.message for d in result2.diagnostics)


def test_check_lua_syntax_failure_fails_check(tmp_path: Path) -> None:
    project = _make_project(tmp_path)
    nvim = _fake_nvim(tmp_path / "nvim", syntax_fail=True)
    lx = _fake_lx(tmp_path / "lx")
    result = run_check(_config(project, nvim, lx))
    assert result.exit_code == EXIT_ERROR
    assert result.data is not None
    syntax = [c for c in result.data["checks"] if c["name"].startswith("lua syntax")]
    assert syntax and syntax[0]["status"] == "fail"


def test_check_outside_project_is_usage_error(tmp_path: Path) -> None:
    from nvim_forge.errors import UsageError

    nvim = _fake_nvim(tmp_path / "nvim")
    lx = _fake_lx(tmp_path / "lx")
    with pytest.raises(UsageError):
        run_check(_config(tmp_path, nvim, lx))


def test_fmt_check_and_write_mode_with_fake_stylua(tmp_path: Path) -> None:
    project = _make_project(tmp_path)
    stylua = _fake_stylua(tmp_path / "stylua", exit_code=0)
    config = _config(
        project,
        None,
        None,
        env_extra={"NVIM_FORGE_STYLUA": str(stylua)},
    )
    check_result = run_fmt(config, check=True)
    assert check_result.exit_code == 0
    record = json.loads(stylua.with_suffix(".args.json").read_text(encoding="utf-8"))
    assert record[0] == "--check"
    assert "lua/demo/init.lua" in record
    assert all(not item.startswith("/") for item in record[1:])
    assert all("demo.nvim" not in item for item in record)

    write_result = run_fmt(config, check=False)
    assert write_result.exit_code == 0
    record2 = json.loads(stylua.with_suffix(".args.json").read_text(encoding="utf-8"))
    assert "--check" not in record2
    assert "plugin/demo.lua" in record2
    assert "tests/unit/test_config.lua" in record2
    assert "scripts/test.lua" in record2


def test_fmt_failure_and_missing_tool(tmp_path: Path) -> None:
    project = _make_project(tmp_path)
    failing = _fake_stylua(tmp_path / "stylua", exit_code=1)
    config = _config(project, None, None, env_extra={"NVIM_FORGE_STYLUA": str(failing)})
    result = run_fmt(config, check=True)
    assert result.exit_code == EXIT_ERROR
    assert any(d.code == "fmt_failed" for d in result.diagnostics)
    assert result.data is not None
    assert result.data["returncode"] == 1

    missing = _config(project, None, None)
    with pytest.raises(EnvironmentProblemError) as excinfo:
        run_fmt(missing, check=True)
    assert excinfo.value.code == "stylua_missing"
    assert excinfo.value.exit_code == EXIT_ENVIRONMENT


def _snapshot_tree(root: Path) -> dict[str, str]:
    result: dict[str, str] = {}
    for path in sorted(root.rglob("*")):
        rel = path.relative_to(root).as_posix()
        if path.is_symlink():
            result[rel] = "symlink:" + os.readlink(path)
        elif path.is_dir():
            result[rel] = "dir"
        else:
            result[rel] = path.read_text(encoding="utf-8", errors="replace")
    return result


def test_fmt_rejects_symlinked_lua_directory_and_dangling_links(tmp_path: Path) -> None:
    project = _make_project(tmp_path)
    outside = tmp_path / "outside-lua"
    outside.mkdir()
    (outside / "evil.lua").write_text("local x=1\n", encoding="utf-8")
    before_outside = _snapshot_tree(outside)
    stylua = _fake_stylua(tmp_path / "stylua", exit_code=0)
    config = _config(project, None, None, env_extra={"NVIM_FORGE_STYLUA": str(stylua)})

    lua_dir = project / "lua"
    for child in sorted(lua_dir.rglob("*"), reverse=True):
        if child.is_file():
            child.unlink()
        elif child.is_dir():
            child.rmdir()
    lua_dir.rmdir()
    try:
        lua_dir.symlink_to(outside, target_is_directory=True)
    except OSError:
        pytest.skip("symlinks unavailable on this platform")
    result = run_fmt(config, check=False)
    assert result.exit_code == EXIT_ERROR
    assert any(d.code == "fmt_path_unsafe" for d in result.diagnostics)
    assert _snapshot_tree(outside) == before_outside
    assert not stylua.with_suffix(".args.json").exists()

    # Dangling and multi-level symlinks are also rejected before invoking stylua.
    project2 = _make_project(tmp_path / "second")
    outside_file = tmp_path / "outside-target.lua"
    outside_file.write_text("return 1\n", encoding="utf-8")
    dangling = project2 / "lua" / "demo" / "dangling.lua"
    dangling.symlink_to(tmp_path / "does-not-exist.lua")
    result2 = run_fmt(
        _config(project2, None, None, env_extra={"NVIM_FORGE_STYLUA": str(stylua)}),
        check=False,
    )
    assert result2.exit_code == EXIT_ERROR
    assert any(d.code == "fmt_path_unsafe" for d in result2.diagnostics)
    assert not outside_file.exists() or outside_file.read_text(encoding="utf-8") == "return 1\n"

    project3 = _make_project(tmp_path / "third")
    nested_outside = tmp_path / "nested-outside"
    nested_outside.mkdir()
    (nested_outside / "evil.lua").write_text("return 2\n", encoding="utf-8")
    (project3 / "lua" / "demo" / "linked").symlink_to(nested_outside, target_is_directory=True)
    before_nested = _snapshot_tree(nested_outside)
    result3 = run_fmt(
        _config(project3, None, None, env_extra={"NVIM_FORGE_STYLUA": str(stylua)}),
        check=False,
    )
    assert result3.exit_code == EXIT_ERROR
    assert any(d.code == "fmt_path_unsafe" for d in result3.diagnostics)
    assert _snapshot_tree(nested_outside) == before_nested


def test_docs_rejects_symlinked_doc_dir_and_existing_tags_link(tmp_path: Path) -> None:
    project = _make_project(tmp_path)
    outside = tmp_path / "outside-doc"
    outside.mkdir()
    (outside / "demo.txt").write_text("*demo.txt* help\n", encoding="utf-8")
    before_outside = _snapshot_tree(outside)
    nvim = _fake_nvim(tmp_path / "nvim")
    config = _config(project, nvim, None)

    (project / "doc").symlink_to(outside, target_is_directory=True)
    result = run_docs(config, check=False)
    assert result.exit_code == EXIT_ERROR
    assert any(d.code == "docs_path_unsafe" for d in result.diagnostics)
    assert _snapshot_tree(outside) == before_outside

    project2 = _make_project(tmp_path / "second")
    doc_dir = project2 / "doc"
    doc_dir.mkdir()
    (doc_dir / "demo.txt").write_text("*demo.txt* help\n", encoding="utf-8")
    outside_tags = tmp_path / "outside-tags"
    outside_tags.write_text("untouched\n", encoding="utf-8")
    (doc_dir / "tags").symlink_to(outside_tags)
    result2 = run_docs(_config(project2, nvim, None), check=True)
    assert result2.exit_code == EXIT_ERROR
    assert any(d.code == "docs_path_unsafe" for d in result2.diagnostics)
    assert outside_tags.read_text(encoding="utf-8") == "untouched\n"


def test_docs_check_reports_missing_and_outdated_tags_without_writing(
    tmp_path: Path,
) -> None:
    project = _make_project(tmp_path)
    doc_dir = project / "doc"
    doc_dir.mkdir()
    doc_file = doc_dir / "demo.txt"
    doc_file.write_text("*demo.txt* help\n", encoding="utf-8")
    nvim = _fake_nvim(tmp_path / "nvim")
    config = _config(project, nvim, None)

    before_missing = _snapshot_tree(project)
    missing = run_docs(config, check=True)
    assert missing.exit_code == EXIT_ERROR
    assert missing.data is not None
    assert missing.data["status"] == "failed"
    assert any(d.code == "helptags_missing" for d in missing.diagnostics)
    assert _snapshot_tree(project) == before_missing
    assert not (doc_dir / "tags").exists()

    generated = run_docs(config, check=False)
    assert generated.ok, generated.message
    tags_path = doc_dir / "tags"
    assert tags_path.is_file()
    tags_bytes = tags_path.read_bytes()
    assert b"demo.txt" in tags_bytes

    doc_file.write_text("*demo.txt* help\n*extra-topic* extra\n", encoding="utf-8")
    before_outdated = _snapshot_tree(project)
    outdated = run_docs(config, check=True)
    assert outdated.exit_code == EXIT_ERROR
    assert outdated.data is not None
    assert outdated.data["status"] == "out_of_date"
    assert any(d.code == "helptags_outdated" for d in outdated.diagnostics)
    assert _snapshot_tree(project) == before_outdated
    assert tags_path.read_bytes() == tags_bytes

    regenerated = run_docs(config, check=False)
    assert regenerated.ok, regenerated.message
    ok = run_docs(config, check=True)
    assert ok.ok, ok.message
    assert ok.data is not None
    assert ok.data["status"] == "ok"
    assert b"extra-topic" in tags_path.read_bytes()


def test_real_nvim_check_lua_syntax_detects_bad_file(tmp_path: Path) -> None:
    import shutil

    nvim_path = shutil.which("nvim")
    if not nvim_path:
        pytest.skip("real nvim not available")
    from nvim_forge.adapters import CommandRunner
    from nvim_forge.adapters.neovim import NeovimAdapter

    adapter = NeovimAdapter(nvim_path, runner=CommandRunner(), env=dict(os.environ))
    good = tmp_path / "good.lua"
    good.write_text("local function f(x)\n  return x + 1\nend\nreturn f(1)\n", encoding="utf-8")
    bad = tmp_path / "bad.lua"
    bad.write_text('T["broken"] = function()\n  return 1\nend)\n', encoding="utf-8")

    ok_result = adapter.check_lua_syntax([good])
    assert ok_result.ok and ok_result.returncode == 0, ok_result.stderr
    bad_result = adapter.check_lua_syntax([bad])
    assert not bad_result.ok and bad_result.returncode != 0
    assert "bad.lua" in bad_result.stderr
