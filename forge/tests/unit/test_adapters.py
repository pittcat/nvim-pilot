from __future__ import annotations

import json
import os
from collections.abc import Mapping, Sequence
from pathlib import Path
from typing import TextIO

import pytest

from nvim_forge.adapters.base import CommandResult
from nvim_forge.adapters.git import GitAdapter
from nvim_forge.adapters.lux import LuxAdapter
from nvim_forge.adapters.neovim import NeovimAdapter, classify_native_load_error
from nvim_forge.adapters.nvim_pilot import (
    CORE_SKILLS,
    EXPECTED_SKILLS,
    KNOWN_SKILLS,
    OPTIONAL_SKILLS,
    NvimPilotAdapter,
    parse_install_output,
    parse_skills_list,
)
from nvim_forge.adapters.runner import CommandRunner
from nvim_forge.adapters.versions import format_version, parse_version, version_at_least


class RecordingRunner(CommandRunner):
    def __init__(self, results: list[CommandResult] | None = None) -> None:
        super().__init__()
        self.calls: list[tuple[list[str], dict[str, object]]] = []
        self.results = list(results or [])

    def run(
        self,
        argv: Sequence[str],
        *,
        cwd: str | os.PathLike[str] | None = None,
        env: Mapping[str, str] | None = None,
        timeout: float | None = None,
        stream: bool = False,
        stdout_stream: TextIO | None = None,
        stderr_stream: TextIO | None = None,
        stdin_text: str | None = None,
        inherit_stdio: bool = False,
    ) -> CommandResult:
        kwargs: dict[str, object] = {
            "cwd": cwd,
            "env": env,
            "timeout": timeout,
            "stream": stream,
            "stdin_text": stdin_text,
            "inherit_stdio": inherit_stdio,
        }
        self.calls.append(([str(a) for a in argv], kwargs))
        if self.results:
            return self.results.pop(0)
        return CommandResult(argv=tuple(str(a) for a in argv), returncode=0, stdout="ok")

    def resolve(self, executable: str, env: Mapping[str, str] | None = None) -> str | None:
        self.calls.append(([executable], {"resolve": True}))
        return f"/resolved/{executable}"


# --- version helpers ---


def test_version_parsing() -> None:
    assert parse_version("lux-cli 0.55.10") == (0, 55, 10)
    assert parse_version("nvim-pilot 0.8.0 (sha:abc)") == (0, 8, 0)
    assert parse_version("NVIM v0.13.0-dev") == (0, 13, 0)
    assert parse_version("no digits here") is None
    assert version_at_least((0, 55, 10), (0, 55, 10))
    assert not version_at_least((0, 55, 9), (0, 55, 10))
    assert format_version((1, 2, 3)) == "1.2.3"


# --- LuxAdapter ---


def test_lux_adapter_version_and_compat() -> None:
    runner = RecordingRunner(
        [
            CommandResult(argv=("lx", "--version"), returncode=0, stdout="lux-cli 0.55.10\n"),
        ]
    )
    adapter = LuxAdapter("lx", runner=runner)
    assert adapter.version() == "lux-cli 0.55.10"
    assert adapter.compatibility()[0] is False  # no second result available

    runner2 = RecordingRunner(
        [
            CommandResult(argv=("lx", "--version"), returncode=0, stdout="lux-cli 0.55.10\n"),
            CommandResult(argv=("lx", "--version"), returncode=0, stdout="lux-cli 0.55.10\n"),
        ]
    )
    adapter2 = LuxAdapter("lx", runner=runner2)
    ok, reason = adapter2.compatibility()
    assert ok and reason is None

    old = RecordingRunner(
        [
            CommandResult(argv=("lx", "--version"), returncode=0, stdout="lux-cli 0.50.0\n"),
            CommandResult(argv=("lx", "--version"), returncode=0, stdout="lux-cli 0.50.0\n"),
        ]
    )
    ok_old, reason_old = LuxAdapter("lx", runner=old).compatibility()
    assert not ok_old and "older" in (reason_old or "")


def test_lux_adapter_commands_build_expected_argv(tmp_path: Path) -> None:
    runner = RecordingRunner()
    adapter = LuxAdapter("/tools/lx", runner=runner)
    adapter.sync(tmp_path)
    adapter.build(tmp_path)
    adapter.generate_lockfile(tmp_path)
    adapter.add(tmp_path, "dkjson@2.11-1", test=True)
    adapter.generate_rockspec(tmp_path, version="0.1.0", output_format="json")
    adapter.path_lua(tmp_path)
    adapter.path_c(tmp_path)
    commands = [call[0] for call in runner.calls]
    assert commands[0] == ["/tools/lx", "sync", "--lua-version", "5.1", "--no-progress"]
    assert commands[1] == ["/tools/lx", "build", "--lua-version", "5.1", "--no-progress"]
    assert commands[2] == [
        "/tools/lx",
        "generate-lockfile",
        "--lua-version",
        "5.1",
        "--no-progress",
    ]
    assert commands[3] == [
        "/tools/lx",
        "add",
        "dkjson@2.11-1",
        "--lua-version",
        "5.1",
        "--no-progress",
        "--test",
    ]
    assert commands[4] == [
        "/tools/lx",
        "generate-rockspec",
        "--lua-version",
        "5.1",
        "--version",
        "0.1.0",
        "--output-format",
        "json",
    ]
    assert commands[5] == ["/tools/lx", "path", "lua", "--lua-version", "5.1"]
    assert commands[6] == ["/tools/lx", "path", "c", "--lua-version", "5.1"]
    assert runner.calls[0][1]["cwd"] == tmp_path
    assert runner.calls[0][1]["timeout"] == 600.0


def test_lux_adapter_missing_executable_returns_failure() -> None:
    adapter = LuxAdapter(None)
    assert not adapter.is_available()
    result = adapter.sync(Path("."))
    assert result.failure_kind == "missing_executable"


# --- NeovimAdapter ---


def _probe_json(**overrides: object) -> str:
    payload = {
        "version": {"major": 0, "minor": 13, "patch": 0, "prerelease": "dev", "build": "abc"},
        "jit": "LuaJIT 2.1.1700000000",
        "lua_version": "Lua 5.1",
        "api_level": 14,
        "has_uv": True,
        "has_0_10": True,
        "has_0_9": True,
        "has_unix": True,
        "has_win32": False,
        "cpath": "./?.so",
    }
    payload.update(overrides)
    return json.dumps(payload) + "\n"


def test_neovim_adapter_probe_success() -> None:
    runner = RecordingRunner(
        [
            CommandResult(
                argv=("nvim", "--version"), returncode=0, stdout="NVIM v0.13.0-dev\nLuaJIT\n"
            ),
            CommandResult(argv=("nvim",), returncode=0, stdout=_probe_json()),
        ]
    )
    adapter = NeovimAdapter("/bin/nvim", runner=runner)
    assert adapter.version() == "0.13.0-dev"
    probe = adapter.probe()
    assert probe.compatible
    assert probe.version == "0.13.0-dev"
    assert probe.lua_implementation == "luajit"
    assert probe.lua_abi == "5.1"
    assert probe.api_level == 14
    assert probe.features["uv"] is True
    assert probe.to_dict()["lua_abi"] == "5.1"
    # probe argv uses clean headless invocation
    probe_argv = runner.calls[1][0]
    assert "--headless" in probe_argv and "-u" in probe_argv and "NONE" in probe_argv


def test_neovim_adapter_probe_old_version_incompatible() -> None:
    runner = RecordingRunner(
        [
            CommandResult(argv=("nvim", "--version"), returncode=0, stdout="NVIM v0.9.5\nLuaJIT\n"),
            CommandResult(
                argv=("nvim",),
                returncode=0,
                stdout=_probe_json(
                    version={"major": 0, "minor": 9, "patch": 5, "prerelease": "", "build": ""},
                    has_0_10=False,
                ),
            ),
            CommandResult(argv=("nvim", "--version"), returncode=0, stdout="NVIM v0.9.5\nLuaJIT\n"),
        ]
    )
    adapter = NeovimAdapter("/bin/nvim", runner=runner)
    assert adapter.version() == "0.9.5"
    probe = adapter.probe()
    assert not probe.compatible
    assert any("older than minimum" in issue for issue in probe.issues)
    ok, reason = adapter.compatibility()
    assert not ok and "older than minimum" in (reason or "")


def test_neovim_adapter_probe_failure_not_compatible() -> None:
    runner = RecordingRunner(
        [CommandResult(argv=("nvim",), returncode=1, stderr="boom", failure_kind="exec_failed")]
    )
    probe = NeovimAdapter("/bin/nvim", runner=runner).probe()
    assert not probe.compatible
    assert "probe failed" in probe.issues[0]


def test_neovim_adapter_native_module_probe_success_and_error() -> None:
    runner = RecordingRunner(
        [
            CommandResult(argv=("nvim",), returncode=0, stdout='{"ok":true}\n'),
            CommandResult(
                argv=("nvim",),
                returncode=0,
                stdout='{"ok":false,"error":"undefined symbol: luaL_newstate"}\n',
            ),
        ]
    )
    adapter = NeovimAdapter("/bin/nvim", runner=runner)
    good = adapter.probe_native_module("/tmp/mod.so", "luaopen_mod")
    assert good.ok and good.category == "ok"
    bad = adapter.probe_native_module("/tmp/mod.so", "luaopen_mod")
    assert not bad.ok and bad.category == "abi_mismatch"


@pytest.mark.parametrize(
    ("error", "expected"),
    [
        (None, "ok"),
        ("", "ok"),
        ("/x.so: cannot open shared object file: No such file or directory", "missing_file"),
        (
            "error loading module 'x' from file './x.so':\n\t"
            "The specified module could not be found.",
            "missing_file",
        ),
        ("/x.so: undefined symbol: luaL_newstate", "abi_mismatch"),
        ("wrong ELF class: ELFCLASS64", "abi_mismatch"),
        ("module was compiled for Lua 5.4", "abi_mismatch"),
        ("something strange happened", "other"),
    ],
)
def test_classify_native_load_error(error: str | None, expected: str) -> None:
    assert classify_native_load_error(error) == expected


# --- GitAdapter ---


def test_git_adapter_init_uses_explicit_argv(tmp_path: Path) -> None:
    runner = RecordingRunner()
    adapter = GitAdapter("/usr/bin/git", runner=runner)
    adapter.init(tmp_path)
    argv, kwargs = runner.calls[0]
    assert argv == ["/usr/bin/git", "init", "-q"]
    assert kwargs["cwd"] == tmp_path
    env_arg = kwargs["env"]
    assert isinstance(env_arg, Mapping)
    assert env_arg["GIT_TERMINAL_PROMPT"] == "0"


def test_git_adapter_missing_executable() -> None:
    adapter = GitAdapter(None)
    assert not adapter.is_available()
    result = adapter.status_porcelain(Path("."))
    assert result.failure_kind == "missing_executable"


# --- NvimPilotAdapter ---


SKILLS_LIST_OUTPUT = "\n".join(f"{name}\tsome description" for name in EXPECTED_SKILLS) + "\n"


def test_known_skill_catalog_splits_core_and_optional() -> None:
    assert set(CORE_SKILLS) | set(OPTIONAL_SKILLS) == set(KNOWN_SKILLS)
    assert not set(CORE_SKILLS) & set(OPTIONAL_SKILLS)
    assert EXPECTED_SKILLS == KNOWN_SKILLS


def test_parse_skills_list() -> None:
    entries = parse_skills_list(SKILLS_LIST_OUTPUT)
    assert [entry.name for entry in entries] == list(EXPECTED_SKILLS)
    assert entries[0].description == "some description"
    assert parse_skills_list("garbage line\nalso garbage") == []


def test_parse_install_output_counts_and_conflict() -> None:
    output = (
        "skills directory: /tmp/dir\n"
        "create    /tmp/dir/nvim-pilot/SKILL.md\n"
        "skip      /tmp/dir/nvim-debug/SKILL.md\n"
        "conflict  /tmp/dir/nvim-context/SKILL.md\n"
        "summary: 1 create, 0 replace, 1 skip, 1 conflict\n"
    )
    plan = parse_install_output("/tmp/dir", output, 1, "boom")
    assert plan.creates == ("/tmp/dir/nvim-pilot/SKILL.md",)
    assert plan.skips == ("/tmp/dir/nvim-debug/SKILL.md",)
    assert plan.conflicts == ("/tmp/dir/nvim-context/SKILL.md",)
    assert not plan.complete


def test_nvim_pilot_adapter_commands_and_compat() -> None:
    runner = RecordingRunner(
        [
            CommandResult(
                argv=("nvim-pilot", "--version"),
                returncode=0,
                stdout="nvim-pilot 0.8.0 (sha:abc)\n",
            ),
            CommandResult(argv=("nvim-pilot",), returncode=0, stdout=SKILLS_LIST_OUTPUT),
            CommandResult(argv=("nvim-pilot",), returncode=0, stdout="create /x\n"),
        ]
    )
    adapter = NvimPilotAdapter("/bin/nvim-pilot", runner=runner)
    assert adapter.version() == "nvim-pilot 0.8.0 (sha:abc)"
    ok, entries, err = adapter.skills_list()
    assert ok and len(entries) == len(EXPECTED_SKILLS) and err == ""
    result = adapter.install_skills("/tmp/dir with space", dry_run=True)
    assert result.ok
    argv = runner.calls[2][0]
    assert argv == [
        "/bin/nvim-pilot",
        "skills",
        "install",
        "--dir",
        "/tmp/dir with space",
        "--dry-run",
    ]


def test_nvim_pilot_adapter_old_version_incompatible() -> None:
    runner = RecordingRunner(
        [
            CommandResult(
                argv=("nvim-pilot", "--version"), returncode=0, stdout="nvim-pilot 0.6.0\n"
            ),
            CommandResult(
                argv=("nvim-pilot", "--version"), returncode=0, stdout="nvim-pilot 0.6.0\n"
            ),
        ]
    )
    adapter = NvimPilotAdapter("/bin/nvim-pilot", runner=runner)
    ok, reason = adapter.compatibility()
    assert not ok and "older" in (reason or "")


def test_nvim_pilot_adapter_missing_and_unsupported_skills() -> None:
    adapter = NvimPilotAdapter(None, env={"PATH": ""})
    assert not adapter.is_available()
    result = adapter.install_skills("/tmp/x")
    assert result.failure_kind == "missing_executable"

    unsupported = CommandResult(
        argv=("nvim-pilot",), returncode=1, stderr="unknown subcommand: skills"
    )
    runner = RecordingRunner([unsupported])
    listing = NvimPilotAdapter("/bin/nvim-pilot", runner=runner).inspect_skills_list()
    assert not listing.command_available and not listing.ok
    assert "unknown subcommand" in (listing.error or "")
    supported, err = NvimPilotAdapter(
        "/bin/nvim-pilot", runner=RecordingRunner([unsupported])
    ).skills_supported()
    assert not supported and "unknown subcommand" in (err or "")

    partial = CommandResult(argv=("nvim-pilot",), returncode=0, stdout="nvim-pilot\tdesc\n")
    runner2 = RecordingRunner([partial])
    listing2 = NvimPilotAdapter("/bin/nvim-pilot", runner=runner2).inspect_skills_list()
    assert listing2.command_available and listing2.ok
    assert listing2.core_missing == tuple(name for name in CORE_SKILLS if name != "nvim-pilot")
    supported2, err2 = NvimPilotAdapter(
        "/bin/nvim-pilot", runner=RecordingRunner([partial])
    ).skills_supported()
    assert not supported2 and "missing core skills" not in (err2 or "")
    assert "missing core entries" in (err2 or "")

    # Optional-only differences never make the skills command unavailable.
    all_names = ["nvim-pilot", "nvim-debug", "nvim-plugin-dev", "nvim-performance"]
    runner3 = RecordingRunner(
        [
            CommandResult(
                argv=("nvim-pilot",),
                returncode=0,
                stdout="\n".join(f"{name}\tdesc" for name in all_names) + "\n",
            )
        ]
    )
    listing3 = NvimPilotAdapter("/bin/nvim-pilot", runner=runner3).inspect_skills_list()
    assert listing3.ok and not listing3.core_missing
    assert "nvim-performance" not in listing3.optional_missing
    assert set(listing3.optional_missing) == set(OPTIONAL_SKILLS) - {"nvim-performance"}


def test_parse_install_output_rejects_unparseable_preview() -> None:
    plan = parse_install_output("/tmp/dir", "garbage line\n", 0, "")
    assert not plan.valid
    assert plan.parse_error and "unexpected install output line" in plan.parse_error
    empty = parse_install_output("/tmp/dir", "", 0, "")
    assert empty.parse_error is None
    # inspect_skills_dir treats an empty preview as an error, not a complete plan.
    runner = RecordingRunner([CommandResult(argv=("nvim-pilot",), returncode=0, stdout="")])
    inspected = NvimPilotAdapter("/bin/nvim-pilot", runner=runner).inspect_skills_dir(
        Path("/tmp/dir")
    )
    assert not inspected.valid
    assert inspected.parse_error and "no managed files" in inspected.parse_error


def test_inspect_skills_dir_validates_managed_paths(tmp_path: Path) -> None:
    skills = tmp_path / "skills"
    runner = RecordingRunner(
        [
            CommandResult(
                argv=("nvim-pilot",),
                returncode=0,
                stdout=(
                    f"create    {skills / 'nvim-pilot' / 'SKILL.md'}\n"
                    f"create    {skills / 'nvim-new-skill' / 'SKILL.md'}\n"
                    "summary: 2 create, 0 replace, 0 skip, 0 conflict\n"
                ),
            )
        ]
    )
    plan = NvimPilotAdapter("/bin/nvim-pilot", runner=runner).inspect_skills_dir(skills)
    assert plan.valid and not plan.complete
    assert plan.managed_files == ("nvim-pilot/SKILL.md", "nvim-new-skill/SKILL.md")

    escape_runner = RecordingRunner(
        [
            CommandResult(
                argv=("nvim-pilot",),
                returncode=0,
                stdout=f"create    {tmp_path / 'outside' / 'SKILL.md'}\n",
            )
        ]
    )
    escaped = NvimPilotAdapter("/bin/nvim-pilot", runner=escape_runner).inspect_skills_dir(skills)
    assert not escaped.valid
    assert escaped.parse_error and "escapes" in escaped.parse_error

    link_runner = RecordingRunner(
        [
            CommandResult(
                argv=("nvim-pilot",),
                returncode=0,
                stdout=f"create    {skills / 'nvim-pilot' / 'SKILL.md'}\n",
            )
        ]
    )
    skills.mkdir(parents=True)
    outside = tmp_path / "outside"
    outside.mkdir()
    (skills / "nvim-pilot").symlink_to(outside, target_is_directory=True)
    linked = NvimPilotAdapter("/bin/nvim-pilot", runner=link_runner).inspect_skills_dir(skills)
    assert not linked.valid
    assert linked.parse_error and "symbolic link" in linked.parse_error


def test_static_check_skills_dir_reports_visible_entries_and_limits(tmp_path: Path) -> None:
    result = NvimPilotAdapter.static_check_skills_dir(tmp_path / "skills")
    assert result["complete"] is False
    assert result["exists"] is False
    assert result["visible_skills"] == []
    assert "limitations" in result
    skills_dir = tmp_path / "skills"
    for name in KNOWN_SKILLS:
        (skills_dir / name).mkdir(parents=True)
        (skills_dir / name / "SKILL.md").write_text("# skill\n", encoding="utf-8")
    result2 = NvimPilotAdapter.static_check_skills_dir(skills_dir)
    # Static inspection lists visible entries but cannot prove install completeness.
    assert result2["complete"] is False
    assert result2["visible_skills"] == sorted(KNOWN_SKILLS)
    assert result2["core_skills_missing"] == []
    assert "cannot confirm managed files" in result2["limitations"]
