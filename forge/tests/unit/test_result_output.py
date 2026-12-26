from __future__ import annotations

import io
import json

from nvim_forge.errors import EnvironmentProblemError, UsageError
from nvim_forge.output import Output
from nvim_forge.result import SCHEMA_VERSION, Diagnostic, Result


def test_result_payload_and_diagnostics() -> None:
    result = Result(data={"ok": True}, message="done")
    result.add_diagnostic("warning", "opt_missing", "stylua not found")
    payload = result.to_payload()
    assert payload["status"] == "ok"
    assert payload["data"] == {"ok": True}
    assert payload["diagnostics"] == [
        {"level": "warning", "code": "opt_missing", "message": "stylua not found"}
    ]


def test_json_success_goes_to_stdout_only() -> None:
    stdout, stderr = io.StringIO(), io.StringIO()
    output = Output(json_mode=True, stdout=stdout, stderr=stderr)
    result = Result(data={"files": ["a", "b"]}, message="created")
    result.add_diagnostic("info", "note", "detail")
    output.emit_success("new", result)
    parsed = json.loads(stdout.getvalue())
    assert parsed["schema_version"] == SCHEMA_VERSION
    assert parsed["command"] == "new"
    assert parsed["status"] == "ok"
    assert parsed["error"] is None
    assert parsed["data"] == {"files": ["a", "b"]}
    assert parsed["diagnostics"][0]["code"] == "note"
    assert stderr.getvalue() == ""


def test_json_error_goes_to_stdout_plus_stderr_summary() -> None:
    stdout, stderr = io.StringIO(), io.StringIO()
    output = Output(json_mode=True, stdout=stdout, stderr=stderr)
    error = EnvironmentProblemError(
        "nvim not found", hint="install Neovim", details={"tool": "nvim"}
    )
    output.emit_error("doctor", error)
    parsed = json.loads(stdout.getvalue())
    assert parsed["schema_version"] == SCHEMA_VERSION
    assert parsed["status"] == "error"
    assert parsed["error"]["code"] == "environment_error"
    assert parsed["error"]["hint"] == "install Neovim"
    assert "environment_error" in stderr.getvalue()
    assert "install Neovim" in stderr.getvalue()


def test_human_success_diagnostics_to_stderr() -> None:
    stdout, stderr = io.StringIO(), io.StringIO()
    output = Output(json_mode=False, stdout=stdout, stderr=stderr)
    result = Result(message="hello", diagnostics=[Diagnostic("info", "x", "detail")])
    output.emit_success("cmd", result)
    assert "hello" in stdout.getvalue()
    assert "detail" in stderr.getvalue()


def test_human_error_to_stderr_only() -> None:
    stdout, stderr = io.StringIO(), io.StringIO()
    output = Output(json_mode=False, stdout=stdout, stderr=stderr)
    output.emit_error("cmd", UsageError("bad input"))
    assert stdout.getvalue() == ""
    assert "usage_error" in stderr.getvalue()
