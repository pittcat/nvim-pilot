"""Bootstrap workflow: plan tool installation and optionally install verified tools."""

from __future__ import annotations

import hashlib
import os
import platform
import sys
import tarfile
import tempfile
import urllib.request
from collections.abc import Callable
from pathlib import Path
from typing import Any

from nvim_forge.adapters import LuxAdapter, NvimPilotAdapter, minimal_env
from nvim_forge.config import AppConfig
from nvim_forge.errors import (
    EXIT_ENVIRONMENT,
    EXIT_OK,
    EnvironmentProblemError,
    ProjectExistsError,
    UsageError,
)
from nvim_forge.result import Result

LUX_VERSION = "0.55.10"
LUX_ARCHIVE_SHA256 = "676fb1ea3f7cc533b8e56d69038d8e041125f07e16dffcd48b4e4a641cfbba8c"
LUX_DARWIN_ARM64_ARCHIVE_SHA256 = "6be3e0c050d8531b7122dbf5e098a3c863b73c3570ca884caf6d2269e8d30d0b"
LUX_RELEASE_BASE = f"https://github.com/lumen-oss/lux/releases/download/v{LUX_VERSION}"


def _lx_asset(machine: str) -> tuple[str, str] | None:
    normalized = machine.lower().replace("amd64", "x86_64").replace("aarch64", "arm64")
    if sys.platform.startswith("linux"):
        assets = {
            "x86_64": ("lx-x86_64-unknown-linux-gnu.tar.gz", LUX_ARCHIVE_SHA256),
            "arm64": ("lx-aarch64-unknown-linux-gnu.tar.gz", ""),
        }
        return assets.get(normalized)
    if sys.platform == "darwin":
        assets = {
            "arm64": (
                "lx-aarch64-apple-darwin.tar.gz",
                LUX_DARWIN_ARM64_ARCHIVE_SHA256,
            ),
        }
        return assets.get(normalized)
    return None


def _download_file(url: str, dest: Path) -> None:
    if not url.startswith("https://"):
        raise ValueError("only https downloads are allowed")
    request = urllib.request.Request(  # noqa: S310
        url, headers={"User-Agent": "nvim-forge/0.1"}
    )
    with (
        urllib.request.urlopen(request, timeout=120) as response,  # noqa: S310
        dest.open("wb") as handle,
    ):
        while True:
            chunk = response.read(1024 * 1024)
            if not chunk:
                break
            handle.write(chunk)


def _sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _manual_lx_command() -> str:
    asset = "lx-<platform>.tar.gz"
    return (
        f"Download {LUX_RELEASE_BASE}/{asset}, verify its checksum against the "
        "release, extract the `lx` binary into a trusted tools directory, and add "
        "that directory to PATH yourself (never pipe remote scripts to a shell)."
    )


def _tool_plans(config: AppConfig) -> list[dict[str, Any]]:
    machine = platform.machine()
    lx_asset = _lx_asset(machine)
    lx_present = LuxAdapter(config.tools.lx, env=minimal_env(config.env)).is_available()
    mcp_present = NvimPilotAdapter(
        config.tools.nvim_pilot, env=minimal_env(config.env)
    ).is_available()
    nvim_present = bool(config.tools.nvim)

    lx_plan: dict[str, Any] = {
        "name": "lx",
        "required": True,
        "status": "present" if lx_present else "missing",
        "source": "https://github.com/lumen-oss/lux releases",
        "version": LUX_VERSION,
        "installable": lx_asset is not None and bool(lx_asset[1]),
        "action": None,
        "manual": _manual_lx_command(),
    }
    if lx_asset:
        asset_name, sha = lx_asset
        lx_plan["url"] = f"{LUX_RELEASE_BASE}/{asset_name}"
        lx_plan["sha256"] = sha or None
        lx_plan["action"] = (
            "download tarball, verify pinned sha256, extract `lx` into --target-dir "
            "(PATH is not modified)"
            if sha
            else "checksum not pinned for this architecture; use manual instructions"
        )

    return [
        lx_plan,
        {
            "name": "nvim",
            "required": True,
            "status": "present" if nvim_present else "missing",
            "source": "https://github.com/neovim/neovim releases or system package manager",
            "version": ">=0.10",
            "installable": False,
            "action": "manual installation only; nvim-forge never installs Neovim automatically",
            "manual": (
                "Install Neovim >= 0.10 from your platform package manager or official "
                "release, and verify with `nvim --version`."
            ),
        },
        {
            "name": "nvim-pilot",
            "required": False,
            "status": "present" if mcp_present else "missing",
            "source": "nvim-pilot 0.8.0+ release/build (https://github.com/pittcat/nvim-pilot)",
            "version": ">=0.8.0",
            "installable": False,
            "action": "manual installation only; required by default new/init unless --no-mcp",
            "manual": (
                "Install a compatible nvim-pilot >= 0.8.0 from a trusted source and verify "
                "`nvim-pilot skills list`; Forge never runs remote install scripts."
            ),
        },
        {
            "name": "stylua",
            "required": False,
            "status": "present"
            if (config.env.get("NVIM_FORGE_STYLUA") or _which("stylua", config))
            else "missing",
            "source": "https://github.com/JohnnyMorganz/StyLua releases",
            "version": "any recent release",
            "installable": False,
            "action": "optional; manual installation only",
            "manual": (
                "Install StyLua from its official release or cargo, then verify `stylua --version`."
            ),
        },
        {
            "name": "selene",
            "required": False,
            "status": "present"
            if (config.env.get("NVIM_FORGE_SELENE") or _which("selene", config))
            else "missing",
            "source": "https://github.com/Kampfkarren/selene releases",
            "version": "any recent release",
            "installable": False,
            "action": "optional; manual installation only",
            "manual": (
                "Install Selene from its official release or cargo, then verify `selene --version`."
            ),
        },
    ]


def _which(name: str, config: AppConfig) -> str | None:
    import shutil

    return shutil.which(name, path=config.env.get("PATH", ""))


def _install_lx(
    plan: dict[str, Any],
    target_dir: Path,
    fetcher: Callable[[str, Path], None],
) -> dict[str, Any]:
    if not plan.get("installable") or not plan.get("sha256"):
        raise EnvironmentProblemError(
            f"automatic lx installation is not verified for this platform ({plan.get('source')})",
            hint=plan["manual"],
        )
    target_binary = target_dir / "lx"
    if os.path.lexists(target_binary):
        raise ProjectExistsError(
            f"refusing to overwrite existing file: {target_binary}",
            hint="Choose a new --target-dir or remove the previous binary deliberately.",
        )
    target_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="nvim-forge-bootstrap-") as temp:
        archive = Path(temp) / "lx.tar.gz"
        try:
            fetcher(str(plan["url"]), archive)
        except Exception as exc:  # normalized into environment error
            raise EnvironmentProblemError(
                f"failed to download lx from {plan['url']}: {type(exc).__name__}",
                hint=plan["manual"],
            ) from exc
        if not archive.is_file():
            raise EnvironmentProblemError(
                "download did not produce an archive", hint=plan["manual"]
            )
        digest = _sha256_file(archive)
        if digest != plan["sha256"]:
            raise EnvironmentProblemError(
                "downloaded lx archive checksum mismatch",
                details={"expected": plan["sha256"], "actual": digest},
                hint="The download may be corrupted or tampered with; nothing was installed.",
            )
        try:
            with tarfile.open(archive, "r:gz") as tar:
                member = None
                for candidate in tar.getmembers():
                    if candidate.name in {"lx", "./lx"} and candidate.isfile():
                        member = candidate
                        break
                if member is None:
                    raise EnvironmentProblemError(
                        "lx archive did not contain a regular `lx` binary",
                        hint=plan["manual"],
                    )
                extracted = tar.extractfile(member)
                if extracted is None:
                    raise EnvironmentProblemError("cannot read lx binary from archive")
                data = extracted.read()
                target_binary.write_bytes(data)
                target_binary.chmod(0o755)
        except tarfile.TarError as exc:
            raise EnvironmentProblemError(
                f"invalid lx archive: {exc}", hint=plan["manual"]
            ) from exc
    return {
        "name": "lx",
        "installed": True,
        "path": str(target_binary),
        "sha256": plan["sha256"],
        "version": plan["version"],
        "path_modified": False,
        "next_step": f'Add "{target_dir}" to PATH in your shell manually or pass NVIM_FORGE_LX.',
    }


def run_bootstrap(
    config: AppConfig,
    *,
    dry_run: bool = True,
    execute: bool = False,
    tools: list[str] | None = None,
    target_dir: Path | None = None,
    fetcher: Callable[[str, Path], None] | None = None,
) -> Result[dict[str, Any]]:
    """Report installation plans; execute only explicitly selected, verified tools."""
    if execute and dry_run:
        raise UsageError("--execute and --dry-run cannot be combined")
    if execute and dry_run is False and not tools:
        raise UsageError(
            "--execute requires at least one explicit --tool selection",
            hint="bootstrap never installs tools implicitly; select --tool lx.",
        )
    plans = _tool_plans(config)
    by_name = {plan["name"]: plan for plan in plans}
    if tools:
        unknown = [tool for tool in tools if tool not in by_name]
        if unknown:
            raise UsageError(
                f"unknown bootstrap tool(s): {', '.join(unknown)}",
                hint=f"Known tools: {', '.join(sorted(by_name))}",
            )

    effective_execute = execute and not dry_run
    installed: list[dict[str, Any]] = []
    if effective_execute:
        if target_dir is None:
            raise UsageError(
                "--execute requires --target-dir for the selected tool",
                hint="Choosing an explicit directory keeps user PATH untouched.",
            )
        selected = tools or []
        unsupported = [tool for tool in selected if tool != "lx"]
        if unsupported:
            raise EnvironmentProblemError(
                f"automatic installation is not implemented for: {', '.join(unsupported)}",
                hint="Use the manual instructions in the bootstrap plan.",
            )
        install_fetcher = fetcher if fetcher is not None else _download_file
        for tool in selected:
            installed.append(_install_lx(by_name[tool], target_dir, install_fetcher))
        plans = [
            {**plan, "status": "installed", "installed_path": installed[0]["path"]}
            if plan["name"] == "lx"
            else plan
            for plan in plans
        ]

    missing = [plan["name"] for plan in plans if plan["status"] == "missing"]
    report = {
        "dry_run": not effective_execute,
        "executed": bool(installed),
        "target_dir": str(target_dir) if target_dir else None,
        "tools": plans,
        "missing": missing,
        "installed": installed,
        "notes": [
            "bootstrap defaults to a dry-run plan and never modifies PATH or user config",
            "only explicitly selected tools with pinned checksums are installed",
        ],
    }
    lines = ["bootstrap plan (no changes made)" if not effective_execute else "bootstrap executed"]
    for plan in plans:
        mark = plan["status"]
        line = f"- {plan['name']}: {mark}"
        if plan.get("url"):
            line += f" | {plan['url']}"
        if plan["status"] == "missing":
            line += f" | action: {plan['action']}"
        lines.append(line)
    if missing:
        lines.append(f"missing: {', '.join(missing)}")
    if installed:
        lines.append(f"installed: {', '.join(item['path'] for item in installed)}")
        lines.append("PATH was not modified; add the target directory manually.")
    result = Result(data=report, exit_code=EXIT_OK, message="\n".join(lines))
    if effective_execute and not installed:
        result.exit_code = EXIT_ENVIRONMENT
    return result
