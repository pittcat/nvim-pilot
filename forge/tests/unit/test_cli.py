from __future__ import annotations

import json
import sys

import pytest

from nvim_forge import __version__
from nvim_forge.cli import main
from nvim_forge.errors import (
    EXIT_OK,
    EXIT_USAGE,
    ForgeError,
    NotImplementedCommandError,
)


def _capture(capsys: pytest.CaptureFixture[str], argv: list[str]) -> tuple[int, str, str]:
    code = main(argv)
    captured = capsys.readouterr()
    return code, captured.out, captured.err


def test_help_exits_zero_and_documents_exit_codes(capsys) -> None:
    code, out, err = _capture(capsys, ["--help"])
    assert code == EXIT_OK
    assert "Exit codes" in out
    for command in ("new", "init", "doctor", "bootstrap", "templates", "dev", "test", "skill"):
        assert command in out
    assert err == ""


def test_version_exits_zero(capsys) -> None:
    code, out, err = _capture(capsys, ["--version"])
    assert code == EXIT_OK
    assert out.strip() == f"nvim-forge {__version__}"
    assert err == ""


def test_unknown_option_is_usage_error(capsys) -> None:
    code, _out, err = _capture(capsys, ["--definitely-unknown"])
    assert code == EXIT_USAGE
    assert "No such option" in err


def test_unknown_command_is_usage_error(capsys) -> None:
    code, _out, err = _capture(capsys, ["bogus-command"])
    assert code == EXIT_USAGE
    assert "No such command" in err


def test_publish_outside_project_is_usage_error(capsys) -> None:
    code, out, err = _capture(capsys, ["publish"])
    assert code == EXIT_USAGE
    assert out == ""
    assert "not a Neovim plugin project" in err


def test_skill_list_json_works(capsys) -> None:
    code, out, err = _capture(capsys, ["skill", "list", "--json"])
    assert code == EXIT_OK
    payload = json.loads(out)
    assert payload["status"] == "ok"
    assert payload["data"]["skills"][0]["name"] == "nvim-forge"
    assert err == ""


def test_publish_json_error_envelope(capsys) -> None:
    code, out, err = _capture(capsys, ["publish", "--json"])
    assert code == EXIT_USAGE
    payload = json.loads(out)
    assert payload["schema_version"] == "nvim-forge/v1"
    assert payload["command"] == "publish"
    assert payload["status"] == "error"
    assert payload["data"] is None
    assert payload["error"]["code"] == "usage_error"
    assert err.strip() != ""


def test_usage_error_json_envelope(capsys) -> None:
    code, out, err = _capture(capsys, ["new", "--json"])
    assert code == EXIT_USAGE
    payload = json.loads(out)
    assert payload["status"] == "error"
    assert payload["error"]["code"] == "usage_error"
    assert err.strip() != ""


def test_error_does_not_leak_environment_secret(capsys, monkeypatch) -> None:
    secret = "SUPER_SECRET_TOKEN_12345"
    monkeypatch.setenv("SECRET_API_TOKEN", secret)
    code, out, err = _capture(capsys, ["publish", "--json"])
    assert code != 0
    assert secret not in out
    assert secret not in err


def test_module_entry_has_main() -> None:
    import nvim_forge.__main__ as entry

    assert entry.main is main
    assert sys.modules["nvim_forge.cli"] is not None


def test_error_to_dict_includes_hint_and_details() -> None:
    err = ForgeError("boom", code="x", exit_code=9, hint="try again", details={"k": "v"})
    assert err.to_dict() == {
        "code": "x",
        "message": "boom",
        "hint": "try again",
        "details": {"k": "v"},
    }
    assert NotImplementedCommandError("nope").exit_code == 1


def test_verify_help_and_invalid_arguments(capsys) -> None:
    code, out, err = _capture(capsys, ["verify", "--help"])
    assert code == EXIT_OK
    assert err == ""
    for option in (
        "--manager",
        "--source",
        "--lazy-path",
        "--plug-path",
        "--morph-path",
        "--repo",
        "--commit",
        "--json",
    ):
        assert option in out

    code, out, err = _capture(capsys, ["verify", "--manager", "bogus", "--json"])
    assert code == EXIT_USAGE
    payload = json.loads(out)
    assert payload["schema_version"] == "nvim-forge/v1"
    assert payload["command"] == "verify"
    assert payload["status"] == "error"
    assert payload["data"] is None
    assert payload["error"]["code"] == "usage_error"
    assert "unsupported manager" in payload["error"]["message"]
    assert err.strip() != ""

    code, out, _err = _capture(capsys, ["verify", "--source", "remote", "--json"])
    assert code == EXIT_USAGE
    payload = json.loads(out)
    assert payload["error"]["code"] == "verify_missing_remote_inputs"

    code, out, err = _capture(capsys, ["verify", "--json"])
    assert code == EXIT_USAGE
    payload = json.loads(out)
    assert payload["error"]["code"] == "usage_error"
    assert "not a Neovim plugin project" in payload["error"]["message"]
    assert err.strip() != ""

    code, _out, err = _capture(capsys, ["verify"])
    assert code == EXIT_USAGE
    assert "not a Neovim plugin project" in err


def _fake_verify_result(exit_code: int, status: str):
    from nvim_forge.result import Result

    result = Result(
        data={
            "schema": "nvim-forge.verify/v1",
            "schema_version": "nvim-forge.verify/v1",
            "status": status,
            "state": "passed"
            if exit_code == EXIT_OK
            else ("blocked" if exit_code == 3 else "failed"),
            "managers": [],
            "report_valid": True,
        },
        exit_code=exit_code,
        message=f"verify: {status}",
    )
    if exit_code != EXIT_OK:
        result.add_diagnostic("error", "verify_failed", f"verify {status}")
    return result


def test_verify_cli_json_and_exit_codes(monkeypatch, capsys, tmp_path) -> None:
    import nvim_forge.workflows.verify as verify_module

    recorded: list[dict[str, object]] = []

    def fake_run_verify(config, **kwargs):
        recorded.append(kwargs)
        return _fake_verify_result(EXIT_OK, "passed")

    monkeypatch.setattr(verify_module, "run_verify", fake_run_verify)
    lazy_path = tmp_path / "lazy.nvim"
    plug_path = tmp_path / "plug.vim"
    code, out, err = _capture(
        capsys,
        [
            "verify",
            "--manager",
            "lazy",
            "--source",
            "git",
            "--lazy-path",
            str(lazy_path),
            "--plug-path",
            str(plug_path),
            "--timeout",
            "12.5",
            "--json",
        ],
    )
    assert code == EXIT_OK
    assert err == ""
    payload = json.loads(out)
    assert payload["schema_version"] == "nvim-forge/v1"
    assert payload["command"] == "verify"
    assert payload["status"] == "ok"
    assert payload["data"]["status"] == "passed"
    assert recorded[0]["manager"] == "lazy"
    assert recorded[0]["source"] == "git"
    assert recorded[0]["lazy_path"] == lazy_path
    assert recorded[0]["plug_path"] == plug_path
    assert recorded[0]["timeout"] == 12.5

    for exit_code, status in ((4, "failed"), (3, "blocked")):
        monkeypatch.setattr(
            verify_module,
            "run_verify",
            lambda config, _code=exit_code, _status=status, **kwargs: _fake_verify_result(
                _code, _status
            ),
        )
        code, out, err = _capture(capsys, ["verify", "--json"])
        assert code == exit_code
        payload = json.loads(out)
        assert payload["command"] == "verify"
        assert payload["status"] == "error"
        assert payload["data"]["status"] == status
        assert payload["error"] is None
        assert payload["message"] == f"verify: {status}"
        assert payload["diagnostics"][0]["code"] == "verify_failed"
        assert err == ""


def test_verify_cli_human_output(monkeypatch, capsys) -> None:
    import nvim_forge.workflows.verify as verify_module

    monkeypatch.setattr(
        verify_module,
        "run_verify",
        lambda config, **kwargs: _fake_verify_result(EXIT_OK, "passed"),
    )
    code, out, err = _capture(capsys, ["verify"])
    assert code == EXIT_OK
    assert "verify: passed" in out
    assert err == ""
