from __future__ import annotations

import json
import os
import shutil
import subprocess
import tomllib
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]


def _console_script() -> str:
    exe = shutil.which("nvim-forge")
    if exe:
        return exe
    candidate = REPO_ROOT / ".venv" / "bin" / "nvim-forge"
    if candidate.exists():
        return str(candidate)
    return str(REPO_ROOT / ".venv" / "Scripts" / "nvim-forge.exe")


def _run(
    args: list[str], cwd: Path, env: dict[str, str] | None = None
) -> subprocess.CompletedProcess[str]:
    exe = _console_script()
    assert Path(exe).exists() or shutil.which(exe), f"console script not found: {exe}"
    full_env = os.environ.copy()
    if env:
        full_env.update(env)
    return subprocess.run(
        [exe, *args],
        cwd=cwd,
        env=full_env,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )


def test_cli_runs_from_outside_repo_cwd(tmp_path: Path) -> None:
    result = _run(["--version"], cwd=tmp_path)
    assert result.returncode == 0, result.stderr
    assert result.stdout.strip().startswith("nvim-forge 0.1.0")
    assert result.stderr == ""


def test_help_does_not_require_nvim_or_lux(tmp_path: Path) -> None:
    env = {"PATH": "", "NVIM_FORGE_NVIM": "/nonexistent/nvim", "NVIM_FORGE_LX": "/nonexistent/lx"}
    result = _run(["--help"], cwd=tmp_path, env=env)
    assert result.returncode == 0
    assert "Usage" in result.stdout


def test_unknown_argument_exit_code_and_streams(tmp_path: Path) -> None:
    result = _run(["not-a-command"], cwd=tmp_path)
    assert result.returncode == 2
    assert result.stdout == ""
    assert result.stderr != ""


def test_json_error_envelope_and_secret_isolation(tmp_path: Path) -> None:
    secret = "TOP_SECRET_VALUE_98765"
    result = _run(["publish", "--json"], cwd=tmp_path, env={"SECRET_TOKEN": secret})
    assert result.returncode != 0
    payload = json.loads(result.stdout)
    assert payload["schema_version"] == "nvim-forge/v1"
    assert payload["status"] == "error"
    assert payload["error"]["code"] == "usage_error"
    assert secret not in result.stdout
    assert secret not in result.stderr


def test_no_mise_or_nvelope_in_project_metadata() -> None:
    pyproject = tomllib.loads((REPO_ROOT / "pyproject.toml").read_text(encoding="utf-8"))
    deps = list(pyproject["project"]["dependencies"])
    for group in pyproject.get("dependency-groups", {}).values():
        deps.extend(group)
    requirements = pyproject["build-system"]["requires"]
    text = " ".join(deps + requirements).lower()
    assert "mise" not in text
    assert "nvelope" not in text
    lock = (REPO_ROOT / "uv.lock").read_text(encoding="utf-8").lower()
    assert 'name = "mise"' not in lock
    assert 'name = "nvelope"' not in lock
