"""Command-line interface. Parsing, rendering and exit codes live here only."""

from __future__ import annotations

import sys
import traceback
from collections.abc import Callable, Sequence
from pathlib import Path
from typing import Annotated, Any

import typer

from nvim_forge import __version__
from nvim_forge.config import AppConfig
from nvim_forge.errors import (
    EXIT_ERROR,
    EXIT_OK,
    EXIT_USAGE,
    ForgeError,
    UsageError,
)
from nvim_forge.output import Output
from nvim_forge.result import Result

EXIT_CODES_HELP = (
    "Exit codes: 0 success; 1 general or not-implemented failure; "
    "2 usage error; 3 environment/tool error; 4 test/verification failure; 5 build/publish failure."
)

app = typer.Typer(
    name="nvim-forge",
    help=(
        "Scaffold, test and release maintainable Neovim plugins with Lux.\n\n"
        "Commands are grouped into project generation (new/init/templates), "
        "project workflows (dev/test/check/fmt/docs/build/publish), environment "
        "diagnosis (doctor/bootstrap) and optional global skill management (skill)."
    ),
    no_args_is_help=True,
    add_completion=False,
    rich_markup_mode="rich",
    epilog=EXIT_CODES_HELP,
    context_settings={"help_option_names": ["-h", "--help"]},
)

skill_app = typer.Typer(
    help="Manage the optional global nvim-forge skill (never runs during new/init).",
    no_args_is_help=True,
    add_completion=False,
)
app.add_typer(skill_app, name="skill")


def _version_callback(value: bool) -> None:
    if value:
        typer.echo(f"nvim-forge {__version__}")
        raise typer.Exit(code=EXIT_OK)


@app.callback()
def _root(
    ctx: typer.Context,
    version: Annotated[
        bool,
        typer.Option(
            "--version",
            "-V",
            help="Show the version and exit.",
            is_eager=True,
            callback=_version_callback,
        ),
    ] = False,
    verbose: Annotated[
        bool,
        typer.Option(
            "--verbose", "-v", help="Show extra diagnostic detail (including tracebacks)."
        ),
    ] = False,
) -> None:
    _ = version
    ctx.obj = {"verbose": verbose}


def _emit_result(command: str, as_json: bool, result: Result[Any]) -> None:
    Output(json_mode=as_json).emit_success(command, result)
    if result.exit_code != EXIT_OK:
        raise typer.Exit(code=result.exit_code)


def _run(command: str, as_json: bool, action: Callable[[], Result[Any]]) -> None:
    _emit_result(command, as_json, action())


# ---------------------------------------------------------------------------
# Project generation
# ---------------------------------------------------------------------------


@app.command("new")
def new_command(
    name: Annotated[str, typer.Argument(help="Project name (single directory name).")],
    template: Annotated[
        str, typer.Option("--template", "-t", help="Template ID (default: basic).")
    ] = "basic",
    path: Annotated[
        Path | None,
        typer.Option("--path", help="Parent directory for the new project (default: cwd)."),
    ] = None,
    no_mcp: Annotated[
        bool,
        typer.Option("--no-mcp", help="Skip nvim-pilot client configs and project skills."),
    ] = False,
    managed: Annotated[
        bool,
        typer.Option(
            "--managed",
            help="Add the managed development variant (nvim-pilot.toml examples; basic only).",
        ),
    ] = False,
    dry_run: Annotated[
        bool, typer.Option("--dry-run", help="Preview actions without writing to disk.")
    ] = False,
    as_json: Annotated[bool, typer.Option("--json", help="Emit versioned JSON to stdout.")] = False,
) -> None:
    """Create a new Neovim plugin project from a template."""

    from nvim_forge.workflows.scaffold import run_new

    def action() -> Result[Any]:
        return run_new(
            AppConfig.from_environment(cwd=Path.cwd()),
            name=name,
            template=template,
            path=path,
            no_mcp=no_mcp,
            dry_run=dry_run,
            managed=managed,
        )

    _run("new", as_json, action)


@app.command("init")
def init_command(
    path: Annotated[
        Path | None,
        typer.Option("--path", help="Existing project directory (default: cwd)."),
    ] = None,
    template: Annotated[
        str | None,
        typer.Option(
            "--template",
            "-t",
            help="Template ID for projects without metadata (default: detected or basic).",
        ),
    ] = None,
    no_mcp: Annotated[
        bool,
        typer.Option("--no-mcp", help="Skip nvim-pilot client configs and project skills."),
    ] = False,
    managed: Annotated[
        bool,
        typer.Option(
            "--managed",
            help="Preview/add the managed variant (basic only; never overwrites).",
        ),
    ] = False,
    dry_run: Annotated[
        bool,
        typer.Option("--dry-run", help="Preview actions and conflicts without writing."),
    ] = False,
    as_json: Annotated[bool, typer.Option("--json", help="Emit versioned JSON to stdout.")] = False,
) -> None:
    """Add missing engineering files to an existing plugin without overwriting code."""

    from nvim_forge.workflows.scaffold import run_init

    def action() -> Result[Any]:
        return run_init(
            AppConfig.from_environment(cwd=Path.cwd()),
            path=path,
            template=template,
            no_mcp=no_mcp,
            dry_run=dry_run,
            managed=managed,
        )

    _run("init", as_json, action)


@app.command("sync")
def sync_command(
    lua_version: Annotated[
        str,
        typer.Option(
            "--lua-version",
            help="Lux Lua profile to synchronize (default: 5.1).",
        ),
    ] = "5.1",
    as_json: Annotated[bool, typer.Option("--json", help="Emit versioned JSON to stdout.")] = False,
) -> None:
    """Create/update lux.lock and the target .lux tree with Lux."""
    from nvim_forge.workflows.sync import run_sync

    def action() -> Result[Any]:
        return run_sync(
            AppConfig.from_environment(cwd=Path.cwd()),
            lua_version=lua_version,
        )

    _run("sync", as_json, action)


@app.command("templates")
def templates_command(
    as_json: Annotated[bool, typer.Option("--json", help="Emit versioned JSON to stdout.")] = False,
) -> None:
    """List available templates, descriptions and capability requirements."""

    from nvim_forge.workflows.scaffold import run_templates

    def action() -> Result[Any]:
        return run_templates()

    _run("templates", as_json, action)


# ---------------------------------------------------------------------------
# Environment diagnosis and tool bootstrap
# ---------------------------------------------------------------------------


@app.command("doctor")
def doctor_command(
    as_json: Annotated[bool, typer.Option("--json", help="Emit versioned JSON to stdout.")] = False,
) -> None:
    """Check required and optional tools without modifying user configuration."""
    from nvim_forge.workflows.doctor import run_doctor

    def action() -> Result[Any]:
        return run_doctor(AppConfig.from_environment(cwd=Path.cwd()))

    _run("doctor", as_json, action)


@app.command("bootstrap")
def bootstrap_command(
    dry_run: Annotated[
        bool, typer.Option("--dry-run", help="Show missing tools and planned actions only.")
    ] = False,
    execute: Annotated[
        bool,
        typer.Option(
            "--execute",
            help=(
                "Install explicitly selected --tool into --target-dir after checksum verification."
            ),
        ),
    ] = False,
    tools: Annotated[
        list[str] | None,
        typer.Option("--tool", help="Select a tool for explicit installation (repeatable)."),
    ] = None,
    target_dir: Annotated[
        Path | None,
        typer.Option("--target-dir", help="Explicit directory for installed tool binaries."),
    ] = None,
    as_json: Annotated[bool, typer.Option("--json", help="Emit versioned JSON to stdout.")] = False,
) -> None:
    """Report or plan installation of missing tools; never installs silently."""
    from nvim_forge.workflows.bootstrap import run_bootstrap

    def action() -> Result[Any]:
        return run_bootstrap(
            AppConfig.from_environment(cwd=Path.cwd()),
            dry_run=dry_run,
            execute=execute,
            tools=tools,
            target_dir=target_dir,
        )

    _run("bootstrap", as_json, action)


# ---------------------------------------------------------------------------
# Project workflows
# ---------------------------------------------------------------------------


@app.command("dev")
def dev_command(
    headless: Annotated[
        bool, typer.Option("--headless", help="Run the isolated instance without a UI.")
    ] = False,
    keep_env: Annotated[
        bool, typer.Option("--keep-env", help="Keep the temporary isolated environment.")
    ] = False,
) -> None:
    """Launch an isolated Neovim development instance for the current project."""

    from nvim_forge.workflows.dev import run_dev

    def action() -> Result[Any]:
        return run_dev(
            AppConfig.from_environment(cwd=Path.cwd()),
            headless=headless,
            keep_env=keep_env,
        )

    _run("dev", False, action)


@app.command("test")
def test_command(
    suite: Annotated[
        str,
        typer.Option("--suite", "-s", help="Test suite: smoke|unit|integration|ui|all."),
    ] = "all",
    as_json: Annotated[bool, typer.Option("--json", help="Emit versioned JSON to stdout.")] = False,
    keep_artifacts: Annotated[
        bool, typer.Option("--keep-artifacts", help="Keep logs and temp dirs on failure.")
    ] = False,
) -> None:
    """Run the selected real test suites for the current project."""

    from nvim_forge.workflows.test_runner import run_test

    def action() -> Result[Any]:
        return run_test(
            AppConfig.from_environment(cwd=Path.cwd()),
            suite=suite,
            keep_artifacts=keep_artifacts,
        )

    _run("test", as_json, action)


@app.command("verify")
def verify_command(
    manager: Annotated[
        str,
        typer.Option("--manager", help="Plugin manager to verify: lazy, vim-plug or all."),
    ] = "all",
    source: Annotated[
        str,
        typer.Option("--source", help="Installation source: local, git or remote."),
    ] = "local",
    lazy_path: Annotated[
        Path | None,
        typer.Option("--lazy-path", help="lazy.nvim checkout containing lua/lazy/init.lua."),
    ] = None,
    plug_path: Annotated[
        Path | None,
        typer.Option("--plug-path", help="Path to vim-plug's plug.vim file."),
    ] = None,
    morph_path: Annotated[
        Path | None,
        typer.Option("--morph-path", help="Local morph.nvim v0.2.4 copy for tui verification."),
    ] = None,
    repo: Annotated[
        str | None,
        typer.Option("--repo", help="Trusted HTTPS repository URL (required for --source remote)."),
    ] = None,
    commit: Annotated[
        str | None,
        typer.Option("--commit", help="Full 40-hex commit (required for --source remote)."),
    ] = None,
    timeout: Annotated[
        float | None,
        typer.Option("--timeout", help="Per-process timeout in seconds (default 180)."),
    ] = None,
    as_json: Annotated[bool, typer.Option("--json", help="Emit versioned JSON to stdout.")] = False,
) -> None:
    """Verify plugin-manager installation, first use and uninstall via scripts/verify.lua."""

    from nvim_forge.workflows.verify import run_verify

    def action() -> Result[Any]:
        return run_verify(
            AppConfig.from_environment(cwd=Path.cwd()),
            manager=manager,
            source=source,
            lazy_path=lazy_path,
            plug_path=plug_path,
            morph_path=morph_path,
            repo=repo,
            commit=commit,
            timeout=timeout,
        )

    _run("verify", as_json, action)


@app.command("check")
def check_command(
    as_json: Annotated[bool, typer.Option("--json", help="Emit versioned JSON to stdout.")] = False,
) -> None:
    """Run static checks and health checks for the current project."""

    from nvim_forge.workflows.checks import run_check

    def action() -> Result[Any]:
        return run_check(AppConfig.from_environment(cwd=Path.cwd()))

    _run("check", as_json, action)


@app.command("fmt")
def fmt_command(
    check: Annotated[
        bool, typer.Option("--check", help="Check formatting only; never write files.")
    ] = False,
) -> None:
    """Format project Lua files (or check formatting with --check)."""

    from nvim_forge.workflows.checks import run_fmt

    def action() -> Result[Any]:
        return run_fmt(AppConfig.from_environment(cwd=Path.cwd()), check=check)

    _run("fmt", False, action)


@app.command("docs")
def docs_command(
    check: Annotated[
        bool, typer.Option("--check", help="Validate help docs and helptags without rewriting.")
    ] = False,
) -> None:
    """Generate or validate Neovim help documentation."""

    from nvim_forge.workflows.checks import run_docs

    def action() -> Result[Any]:
        return run_docs(AppConfig.from_environment(cwd=Path.cwd()), check=check)

    _run("docs", False, action)


@app.command("build")
def build_command(
    version: Annotated[
        str | None,
        typer.Option("--version", help="Release version (default: lux.toml version)."),
    ] = None,
    lua_version: Annotated[
        str,
        typer.Option("--lua-version", help="Lux Lua profile for rockspec generation."),
    ] = "5.1",
    sync: Annotated[
        bool,
        typer.Option("--sync", help="Run `lx sync` in an isolated Lux sandbox first."),
    ] = False,
    tests: Annotated[
        bool,
        typer.Option("--tests", help="Run the full project test suite before building."),
    ] = False,
    check: Annotated[
        bool,
        typer.Option("--check", help="Run static project checks before building."),
    ] = False,
    verify_install: Annotated[
        bool,
        typer.Option(
            "--verify-install",
            help="Install the generated rockspec into an isolated tree and require it.",
        ),
    ] = False,
    force: Annotated[
        bool,
        typer.Option("--force", help="Replace conflicting existing files in dist/."),
    ] = False,
    release: Annotated[
        bool,
        typer.Option(
            "--release",
            help=(
                "Strict release build from a clean tagged Git commit with dependency "
                "sync, check, smoke, tests and both-manager Git verification."
            ),
        ),
    ] = False,
    as_json: Annotated[bool, typer.Option("--json", help="Emit versioned JSON to stdout.")] = False,
) -> None:
    """Build local plugin artifacts and an artifact manifest into dist/."""

    from nvim_forge.workflows.build import run_build

    def action() -> Result[Any]:
        return run_build(
            AppConfig.from_environment(cwd=Path.cwd()),
            version=version,
            lua_version=lua_version,
            run_sync=sync,
            run_tests=tests,
            run_check=check,
            verify_install=verify_install,
            force=force,
            release=release,
        )

    _run("build", as_json, action)


@app.command("publish")
def publish_command(
    dry_run: Annotated[
        bool,
        typer.Option(
            "--dry-run", help="Explicit dry-run request (default when --execute is absent)."
        ),
    ] = False,
    execute: Annotated[
        bool,
        typer.Option(
            "--execute",
            help="Attempt publishing (requires --confirm; no external action is performed).",
        ),
    ] = False,
    confirm: Annotated[
        bool,
        typer.Option("--confirm", help="Explicitly confirm the release plan for --execute."),
    ] = False,
    target: Annotated[
        str,
        typer.Option("--target", help="Publish target: git, luarocks or all."),
    ] = "all",
    version: Annotated[
        str | None,
        typer.Option("--version", help="Release version (default: lux.toml version)."),
    ] = None,
    as_json: Annotated[bool, typer.Option("--json", help="Emit versioned JSON to stdout.")] = False,
) -> None:
    """Prepare publishing; defaults to dry-run and never uploads implicitly."""

    from nvim_forge.workflows.publish import run_publish

    def action() -> Result[Any]:
        return run_publish(
            AppConfig.from_environment(cwd=Path.cwd()),
            dry_run=dry_run,
            execute=execute,
            confirm=confirm,
            target=target,
            version=version,
        )

    _run("publish", as_json, action)


# ---------------------------------------------------------------------------
# Global skill management
# ---------------------------------------------------------------------------


@skill_app.command("list")
def skill_list_command(
    as_json: Annotated[bool, typer.Option("--json", help="Emit versioned JSON to stdout.")] = False,
) -> None:
    """List skills bundled with nvim-forge."""
    from nvim_forge.workflows.skill import run_skill_list

    def action() -> Result[Any]:
        return run_skill_list()

    _run("skill list", as_json, action)


@skill_app.command("show")
def skill_show_command(
    name: Annotated[str, typer.Argument(help="Skill name.")],
    as_json: Annotated[bool, typer.Option("--json", help="Emit versioned JSON to stdout.")] = False,
) -> None:
    """Show metadata and files of a bundled skill."""
    from nvim_forge.workflows.skill import run_skill_show

    def action() -> Result[Any]:
        return run_skill_show(name)

    _run("skill show", as_json, action)


@skill_app.command("install")
def skill_install_command(
    target_dir: Annotated[
        Path,
        typer.Option("--target-dir", help="Explicit user-level or temporary directory."),
    ],
    dry_run: Annotated[
        bool, typer.Option("--dry-run", help="Preview installation actions without writing.")
    ] = False,
    as_json: Annotated[bool, typer.Option("--json", help="Emit versioned JSON to stdout.")] = False,
) -> None:
    """Install the optional global nvim-forge skill into an explicit directory."""
    from nvim_forge.workflows.skill import run_skill_install

    def action() -> Result[Any]:
        return run_skill_install(target_dir, dry_run=dry_run)

    _run("skill install", as_json, action)


@skill_app.command("export")
def skill_export_command(
    output: Annotated[
        Path,
        typer.Option("--output", "-o", help="Destination zip path for the standalone skill tree."),
    ],
    force: Annotated[
        bool,
        typer.Option("--force", help="Replace an existing zip file at --output."),
    ] = False,
    as_json: Annotated[bool, typer.Option("--json", help="Emit versioned JSON to stdout.")] = False,
) -> None:
    """Export the bundled global nvim-forge skill as a standalone zip."""

    from nvim_forge.workflows.skill import run_skill_export

    def action() -> Result[Any]:
        return run_skill_export(output, overwrite=force)

    _run("skill export", as_json, action)


@skill_app.command("uninstall")
def skill_uninstall_command(
    target_dir: Annotated[
        Path,
        typer.Option("--target-dir", help="Explicit directory previously installed into."),
    ],
    as_json: Annotated[bool, typer.Option("--json", help="Emit versioned JSON to stdout.")] = False,
) -> None:
    """Uninstall only unmodified files owned by nvim-forge."""
    from nvim_forge.workflows.skill import run_skill_uninstall

    def action() -> Result[Any]:
        return run_skill_uninstall(target_dir)

    _run("skill uninstall", as_json, action)


# ---------------------------------------------------------------------------
# Entry point
# ---------------------------------------------------------------------------


def _detect_command(args: Sequence[str]) -> str:
    tokens: list[str] = []
    for part in args:
        if part.startswith("-"):
            continue
        tokens.append(part)
        if len(tokens) == 1 and part != "skill":
            break
        if len(tokens) == 2:
            break
    return " ".join(tokens) if tokens else "nvim-forge"


def main(argv: Sequence[str] | None = None) -> int:
    """Console-script entry point returning a documented exit code."""
    args = list(sys.argv[1:] if argv is None else argv)
    json_mode = "--json" in args
    verbose = "--verbose" in args or "-v" in args
    command = _detect_command(args)
    output = Output(json_mode=json_mode)
    try:
        exit_code = app(args=args, prog_name="nvim-forge", standalone_mode=False)
        if isinstance(exit_code, int):
            return exit_code
        return EXIT_OK
    except typer.Exit as exc:
        return int(getattr(exc, "exit_code", EXIT_OK))
    except ForgeError as exc:
        output.emit_error(command, exc)
        return exc.exit_code
    except typer.TyperException as exc:
        code = int(getattr(exc, "exit_code", EXIT_USAGE) or EXIT_USAGE)
        if json_mode:
            output.emit_error(command, UsageError(str(exc), code="usage_error"))
        else:
            show = getattr(exc, "show", None)
            if callable(show):
                try:
                    show(file=sys.stderr)
                except TypeError:
                    show()
            else:
                print(f"Usage error: {exc}", file=sys.stderr)
        return code
    except typer.Abort:
        print("Aborted!", file=sys.stderr)
        return EXIT_ERROR
    except PermissionError as exc:
        location = f": {exc.filename}" if exc.filename else ""
        output.emit_error(
            command,
            UsageError(
                f"permission denied{location}",
                code="permission_denied",
                hint="Check filesystem permissions or choose a writable target directory.",
            ),
        )
        return EXIT_USAGE
    except Exception as exc:  # pragma: no cover - defensive boundary
        if verbose:
            traceback.print_exc(file=sys.stderr)
        error = ForgeError(
            f"internal error: {type(exc).__name__}",
            code="internal_error",
            exit_code=EXIT_ERROR,
        )
        output.emit_error(command, error)
        return error.exit_code


if __name__ == "__main__":  # pragma: no cover
    raise SystemExit(main())
