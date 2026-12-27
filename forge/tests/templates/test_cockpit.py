"""Template tests for the explicit managed development variant (Plan 2 U1)."""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import tomllib
from collections.abc import Mapping
from pathlib import Path

import pytest

from nvim_forge.adapters import minimal_env
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.errors import UsageError
from nvim_forge.scaffolding.manifest import list_templates, load_template
from nvim_forge.scaffolding.naming import normalize_names
from nvim_forge.scaffolding.render import render_project
from nvim_forge.workflows.scaffold import run_init, run_new

TEMPLATE_IDS = ["basic", "library", "tui", "agent", "rpc", "cli"]


def _require(name: str) -> str:
    found = shutil.which(name)
    if not found:
        pytest.skip(f"required real tool not available on PATH: {name}")
    return found


def _config(cwd: Path) -> AppConfig:
    env = minimal_env(dict(os.environ))
    return AppConfig(
        cwd=cwd,
        env=env,
        tools=ToolPaths(
            nvim=_require("nvim"),
            lx=shutil.which("lx"),
            git=shutil.which("git"),
            nvim_pilot=None,
        ),
    )


def _snapshot(root: Path) -> dict[str, bytes]:
    return {
        path.relative_to(root).as_posix(): path.read_bytes()
        for path in sorted(root.rglob("*"))
        if path.is_file() and ".git" not in path.parts
    }


def test_only_basic_declares_managed_variant_and_default_render_is_unchanged() -> None:
    templates = {manifest.id: manifest for manifest in list_templates()}
    assert sorted(templates) == sorted(TEMPLATE_IDS)
    assert "managed" in templates["basic"].variants
    for template_id in ("library", "tui", "agent", "rpc", "cli"):
        assert templates[template_id].variants == {}
        assert "variants" not in templates[template_id].to_public_dict()
    assert "variants" in templates["basic"].to_public_dict()

    manifest = load_template("basic")
    names = normalize_names("managed-demo.nvim")
    default_paths = {item.path for item in render_project(manifest, names).files}
    managed = render_project(manifest, names, variant="managed")
    managed_paths = {item.path for item in managed.files}
    added = managed_paths - default_paths
    assert added == {
        "nvim-pilot.toml",
        "lua/managed_demo/managed.lua",
        "tests/unit/test_managed.lua",
        "docs/managed-development.md",
    }
    assert default_paths < managed_paths
    by_path = {item.path: item.content for item in managed.files}
    config = tomllib.loads(by_path["nvim-pilot.toml"])
    assert config["schema_version"] == 1
    assert config["dev"]["trigger"] == "agent"
    target = config["targets"]["managed_demo"]
    assert target["root"] == "."
    assert target["entry"] == "managed_demo.managed"
    assert target["modules"] == ["managed_demo", "managed_demo.managed"]
    assert target["tests"] == ["smoke", "all"]
    managed_lua = by_path["lua/managed_demo/managed.lua"]
    for needle in ["function M.setup", "function M.snapshot", "function M.teardown", "M.scope"]:
        assert needle in managed_lua, needle
    with pytest.raises(UsageError) as error:
        render_project(manifest, names, variant="unknown")
    assert error.value.code == "variant_unsupported"
    with pytest.raises(UsageError) as error:
        render_project(templates["library"], normalize_names("pure-lib"), variant="managed")
    assert error.value.code == "variant_unsupported"


@pytest.mark.parametrize("template_id", ["library", "tui", "agent", "rpc", "cli"])
def test_managed_request_rejected_for_unsupported_templates_without_writes(
    tmp_path: Path, template_id: str
) -> None:
    manifest = load_template(template_id)
    assert manifest.variants == {}
    config = AppConfig(cwd=tmp_path, tools=ToolPaths())
    target = tmp_path / f"{template_id}-managed.nvim"
    with pytest.raises(UsageError) as error:
        run_new(config, name=target.name, template=template_id, path=tmp_path, managed=True)
    assert error.value.code == "managed_unsupported"
    assert error.value.exit_code == 2
    if template_id == "library":
        assert "pure Lua" in error.value.message
    assert "no files were written" in (error.value.hint or "").lower()
    assert not target.exists()


def test_managed_request_for_unknown_variant_fails_before_writes() -> None:
    manifest = load_template("basic")
    with pytest.raises(UsageError):
        manifest.variant("missing")
    config = AppConfig(cwd=Path("/tmp"), tools=ToolPaths())
    with pytest.raises(UsageError) as error:
        run_init(config, path=Path("/nonexistent"), template="basic", managed=True)
    assert error.value.code == "usage_error"


@pytest.mark.real_tools
def test_new_managed_basic_runs_standalone_and_preserves_selection(tmp_path: Path) -> None:
    _require("nvim")
    config = _config(tmp_path)
    result = run_new(
        config,
        name="managed-demo.nvim",
        template="basic",
        path=tmp_path,
        no_mcp=True,
        managed=True,
    )
    assert result.ok, result.message
    assert result.data is not None
    assert result.data["variant"] == "managed"
    project = tmp_path / "managed-demo.nvim"
    assert (project / "nvim-pilot.toml").is_file()
    assert (project / "lua" / "managed_demo" / "managed.lua").is_file()
    assert (project / "tests" / "unit" / "test_managed.lua").is_file()
    assert (project / "docs" / "managed-development.md").is_file()
    metadata = json.loads((project / ".nvim-forge.json").read_text(encoding="utf-8"))
    assert metadata["variant"] == "managed"
    assert metadata["template"] == "basic"

    # Normal plugin setup and managed lifecycle hooks work without nvim-pilot.
    script = (
        "local plugin = require('managed_demo')\n"
        "assert(plugin.setup({ enabled = false }).enabled == false)\n"
        "local managed = require('managed_demo.managed')\n"
        "local snapshot = managed.setup({ selected = 2 })\n"
        "assert(snapshot.ready == true and snapshot.selected == 2)\n"
        "assert(snapshot.resources == 3)\n"
        "local ok = managed.teardown()\n"
        "assert(ok and managed.snapshot().resources == 0)\n"
        "io.stdout:write('MANAGED_OK\\n')\nio.stdout:flush()\n"
    )
    run_script = project / "managed_check.lua"
    run_script.write_text(script, encoding="utf-8")
    smoke = subprocess.run(
        [
            _require("nvim"),
            "--headless",
            "-u",
            "tests/minimal_init.lua",
            "-c",
            "luafile tests/smoke.lua",
            "-c",
            f"luafile {run_script.name}",
            "-c",
            "qa!",
        ],
        cwd=project,
        env=config.env,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    assert smoke.returncode == 0, smoke.stdout + smoke.stderr
    assert "smoke: ok" in smoke.stdout + smoke.stderr
    assert "MANAGED_OK" in smoke.stdout
    run_script.unlink()

    # init without --managed keeps the recorded managed selection and changes nothing.
    before = _snapshot(project)
    again = run_init(config, path=project, no_mcp=True)
    assert again.ok, again.message
    assert again.data is not None
    assert again.data["variant"] == "managed"
    assert _snapshot(project) == before


@pytest.mark.real_tools
def test_init_previews_missing_managed_files_and_never_overwrites_conflicts(tmp_path: Path) -> None:
    _require("nvim")
    config = _config(tmp_path)
    created = run_new(
        config, name="legacy-basic.nvim", template="basic", path=tmp_path, no_mcp=True
    )
    assert created.ok, created.message
    project = tmp_path / "legacy-basic.nvim"
    custom = project / "nvim-pilot.toml"
    custom.write_text("# user managed configuration\nschema_version = 1\n", encoding="utf-8")
    before = _snapshot(project)

    preview = run_init(config, path=project, no_mcp=True, dry_run=True, managed=True)
    assert preview.ok, preview.message
    assert preview.data is not None
    assert preview.data["dry_run"] is True
    assert preview.data["variant"] == "managed"
    statuses = {entry["path"]: entry["status"] for entry in preview.data["files"]}
    assert statuses["lua/legacy_basic/managed.lua"] == "would_create"
    assert statuses["tests/unit/test_managed.lua"] == "would_create"
    assert statuses["docs/managed-development.md"] == "would_create"
    assert statuses["nvim-pilot.toml"] == "preserved"
    assert statuses[".nvim-forge.json"] == "would_update"
    assert _snapshot(project) == before
    assert not (project / "lua" / "legacy_basic" / "managed.lua").exists()

    applied = run_init(config, path=project, no_mcp=True, managed=True)
    assert applied.ok, applied.message
    assert (project / "lua" / "legacy_basic" / "managed.lua").is_file()
    assert (project / "tests" / "unit" / "test_managed.lua").is_file()
    assert (project / "docs" / "managed-development.md").is_file()
    assert (
        custom.read_text(encoding="utf-8") == "# user managed configuration\nschema_version = 1\n"
    )
    metadata = json.loads((project / ".nvim-forge.json").read_text(encoding="utf-8"))
    assert metadata["variant"] == "managed"
    assert metadata["template"] == "basic"
    assert (project / "lua" / "legacy_basic" / "init.lua").is_file()

    # A second init keeps the managed selection without touching user files.
    after = _snapshot(project)
    second = run_init(config, path=project, no_mcp=True)
    assert second.ok, second.message
    assert second.data is not None and second.data["variant"] == "managed"
    assert _snapshot(project) == after


def _run_nvim_smoke(
    project: Path, env: Mapping[str, str], rtp_extra: Path | None = None
) -> subprocess.CompletedProcess[str]:
    command = [
        _require("nvim"),
        "--headless",
        "-u",
        str(project / "tests" / "minimal_init.lua"),
    ]
    if rtp_extra is not None:
        command += [
            "-c",
            f"lua vim.opt.runtimepath:prepend({str(rtp_extra)!r})",
        ]
    command += ["-l", str(project / "tests" / "smoke.lua")]
    return subprocess.run(
        command,
        cwd=project,
        env=env,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )


def test_six_templates_reject_or_accept_managed_then_normal_capability_workflow(
    tmp_path: Path,
) -> None:
    config = _config(tmp_path)
    parent = tmp_path / "中文 父目录 space"
    parent.mkdir()
    capability_rows: list[dict[str, object]] = []

    for template_id in ("library", "tui", "agent", "rpc", "cli"):
        work = parent / template_id
        work.mkdir()
        before = _snapshot(work)
        with pytest.raises(UsageError) as error:
            run_new(
                config,
                name=f"{template_id}-demo.nvim",
                template=template_id,
                path=work,
                no_mcp=True,
                managed=True,
            )
        assert error.value.code == "managed_unsupported"
        assert _snapshot(work) == before and not list(work.iterdir())

        # Immediately reuse the same parent for a normal non-managed project.
        name = f"{template_id}-demo.nvim"
        created = run_new(config, name=name, template=template_id, path=work, no_mcp=True)
        assert created.ok, created.message
        project = work / name
        assert json.loads((project / ".nvim-forge.json").read_text())["template"] == (template_id)
        if template_id == "tui":
            morph = work / "morph.nvim-v0.2.4"
            clone = subprocess.run(
                [
                    "git",
                    "clone",
                    "--depth",
                    "1",
                    "--branch",
                    "v0.2.4",
                    "https://github.com/jrop/morph.nvim.git",
                    str(morph),
                ],
                env=config.env,
                capture_output=True,
                text=True,
                timeout=60,
                check=False,
            )
            assert clone.returncode == 0, clone.stderr
            sha = subprocess.run(
                ["git", "rev-parse", "HEAD"],
                cwd=morph,
                env=config.env,
                capture_output=True,
                text=True,
                timeout=15,
                check=True,
            ).stdout.strip()
            smoke = _run_nvim_smoke(project, config.env, rtp_extra=morph)
            shutil.rmtree(morph)
            assert smoke.returncode == 0, smoke.stdout + smoke.stderr
            assert "smoke: ok" in smoke.stdout + smoke.stderr
            agents_text = (project / "AGENTS.md").read_text(encoding="utf-8")
            assert "verify_install: skipped" in agents_text
            assert "luarocks_publishable: false" in agents_text
            lux_text = (project / "lux.toml").read_text(encoding="utf-8")
            assert 'git = "github:jrop/morph.nvim"' in lux_text
            detail = (
                f"native smoke with morph.nvim v0.2.4@{sha[:12]}; "
                "Git-only boundary: verify_install skipped, luarocks_publishable false"
            )
        else:
            smoke = _run_nvim_smoke(project, dict(config.env))
            assert smoke.returncode == 0, smoke.stdout + smoke.stderr
            assert "smoke: ok" in smoke.stdout + smoke.stderr
            detail = "native smoke: ok"
        if template_id == "library":
            assert (project / "tests/pure_lua_spec.lua").is_file()
            pure = subprocess.run(
                [_require("nvim"), "--headless", "-u", "NONE", "-l", "tests/pure_lua_spec.lua"],
                cwd=project,
                env=config.env,
                capture_output=True,
                text=True,
                timeout=30,
                check=False,
            )
            assert pure.returncode == 0, pure.stderr
            detail += " + pure_lua_spec"
        elif template_id == "agent":
            mock = subprocess.run(
                [_require("nvim"), "--headless", "-u", "NONE", "-l", "scripts/mock_agent_cli.lua"],
                cwd=project,
                env=config.env,
                input='{"type":"prompt","text":"hi"}\n',
                capture_output=True,
                text=True,
                timeout=30,
                check=False,
            )
            assert mock.returncode == 0, mock.stderr
            assert '"type":"chunk"' in mock.stdout and '"type":"done"' in mock.stdout
            detail += " + mock agent stream"
        elif template_id == "rpc":
            ns = f"{template_id}_demo"
            cancel_script = f"""local client_mod = require('{ns}.client')
local client = client_mod.new({{
  argv = {{ vim.v.progpath, '--headless', '-u', 'NONE', '-l', 'scripts/mock_rpc_server.lua' }},
  timeout_ms = 2000,
}})
local done, cerr = false, nil
local id = client:request('slow', {{ ms = 400 }}, {{
  timeout_ms = 2000,
  callback = function(e)
    cerr = e
    done = true
  end,
}})
vim.wait(25, function() return false end)
assert(client:cancel(id, 'test cancel') == true)
assert(vim.wait(800, function() return done end, 10) == true)
assert(cerr ~= nil and cerr.code == client_mod.ERRORS.CANCELLED, vim.inspect(cerr))
client:shutdown()
vim.wait(1500, function() return client:is_exited() end, 10)
io.stdout:write('RPC_CANCEL_OK\\n')
"""
            cancel_file = project / "rpc_cancel_check.lua"
            cancel_file.write_text(cancel_script, encoding="utf-8")
            rc = subprocess.run(
                [
                    _require("nvim"),
                    "--headless",
                    "-u",
                    str(project / "tests" / "minimal_init.lua"),
                    "-l",
                    str(cancel_file),
                ],
                cwd=project,
                env=config.env,
                capture_output=True,
                text=True,
                timeout=30,
                check=False,
            )
            cancel_file.unlink()
            assert rc.returncode == 0 and "RPC_CANCEL_OK" in rc.stdout, rc.stdout + rc.stderr
            detail += " + rpc slow request cancel callback CANCELLED"
        elif template_id == "cli":
            assert (project / "scripts" / "mock_cli.lua").is_file()
            runner_text = (project / "lua" / "cli_demo" / "runner.lua").read_text()
            assert "teardown" in runner_text and "cancel" in runner_text
            detail += " + cli runner cleanup surface"

        capability_rows.append(
            {
                "template": template_id,
                "managed_accepted": False,
                "managed_error": error.value.code,
                "normal_smoke": "passed",
                "extra": detail,
            }
        )

    basic_name = "joint-hyphen.nvim"
    basic_created = run_new(
        config, name=basic_name, template="basic", path=parent, no_mcp=True, managed=True
    )
    assert basic_created.ok, basic_created.message
    basic = parent / basic_name
    names = basic_created.data["names"] if basic_created.data else {}
    assert names["namespace"] == "joint_hyphen"
    assert names["rock_package"] == "joint-hyphen"
    assert names["entry_module"] == "joint_hyphen"
    assert names["rock_package"] == "joint-hyphen"
    toml_data = tomllib.loads((basic / "nvim-pilot.toml").read_text(encoding="utf-8"))
    target_cfg = toml_data["targets"]["joint_hyphen"]
    assert target_cfg["entry"] == "joint_hyphen.managed"
    assert target_cfg["modules"] == ["joint_hyphen", "joint_hyphen.managed"]
    assert (basic / "lua/joint_hyphen/managed.lua").is_file()

    custom_toml = (basic / "nvim-pilot.toml").read_text(encoding="utf-8").replace(
        'trigger = "agent"', 'trigger = "editor"'
    ).replace('tests = ["smoke", "all"]', 'tests = ["smoke"]') + "\n# user-owned comment\n"
    (basic / "nvim-pilot.toml").write_text(custom_toml, encoding="utf-8")
    before_init = _snapshot(basic)
    preview = run_init(config, path=basic, no_mcp=True, dry_run=True, managed=True)
    assert preview.ok and _snapshot(basic) == before_init
    applied = run_init(config, path=basic, no_mcp=True, managed=True)
    assert applied.ok
    assert (basic / "nvim-pilot.toml").read_text(encoding="utf-8") == custom_toml
    after_first = _snapshot(basic)
    second = run_init(config, path=basic, no_mcp=True, managed=True)
    assert second.ok and _snapshot(basic) == after_first

    lua_script = (
        "package.path = './lua/?.lua;./lua/?/init.lua;' .. package.path\n"
        "local m = require('joint_hyphen.managed')\n"
        "local first = m.setup({ selected = 2 })\n"
        "assert(first.selected == 2 and first.ready == true and first.resources == 3)\n"
        "assert(table.concat(first.items, ',') == 'One,Two,Three')\n"
        "local ok = m.teardown()\n"
        "assert(ok and m.snapshot().resources == 0 and m.snapshot().ready == false)\n"
        "local after_teardown = m.snapshot()\n"
        "local again = m.setup({})\n"
        "io.stdout:write(vim.json.encode({\n"
        "  first = first, after_teardown = after_teardown, again = again\n"
        "}))\n"
        "os.exit(0)\n"
    )
    lifecycle = subprocess.run(
        [
            _require("nvim"),
            "--headless",
            "-u",
            "NONE",
            "-i",
            "NONE",
            "-c",
            f"lua {lua_script}",
            "-c",
            "qa!",
        ],
        cwd=basic,
        env=config.env,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert lifecycle.returncode == 0, lifecycle.stderr
    payload = json.loads(lifecycle.stdout.strip().splitlines()[-1])
    assert payload["first"]["items"] == ["One", "Two", "Three"]
    assert payload["first"]["selected"] == 2
    assert payload["after_teardown"]["ready"] is False
    assert payload["after_teardown"]["resources"] == 0
    # Template state semantics: standalone teardown release callbacks clear items
    # and reset selected to 1; setup() restores selected from opts/previous and
    # rebuilds items from the module's source default list for its new scope.
    assert payload["after_teardown"]["items"] == []
    assert payload["again"]["selected"] == 1
    assert payload["again"]["items"] == ["One", "Two", "Three"]
    capability_rows.append(
        {
            "template": "basic",
            "managed_accepted": True,
            "normal_smoke": "passed",
            "lifecycle_items_after_reinit": payload["again"]["items"],
        }
    )
    assert len(capability_rows) == 6
