# ADR-002: CLI stack, dependency policy and error model

- Status: Accepted
- Date: 2026-12-17

## Context

The CLI must be scriptable for humans and AI agents, testable, and safe.
The plan suggests Typer, Jinja2 (StrictUndefined), Rich, tomlkit, pytest,
Ruff, and one type checker; Pydantic only if dataclasses prove insufficient.

## Decision

- Runtime dependencies: Typer (CLI), Rich (human rendering),
  Jinja2 (templates, StrictUndefined when rendering begins), tomlkit (minimal
  TOML edits). Pydantic is not introduced; frozen dataclasses suffice.
- Dev dependencies: pytest, Ruff (lint + format), and `ty` as the single type
  checker. No second type checker is installed.
- Error model: `ForgeError` hierarchy in `errors.py` carries `code`,
  `exit_code`, optional `hint` and `details`. Exit codes: 0 success, 1
  general/not-implemented, 2 usage, 3 environment, 4 test, 5 build/publish.
- Results: workflows return `Result` (data, diagnostics, exit_code, message).
- I/O contract: `--json` emits versioned envelope `nvim-forge/v1` to stdout;
  diagnostics/error summaries go to stderr. Business layers never print.
- Secrets: errors never embed environment dumps; unexpected errors report only
  the exception type unless `--verbose` is passed.

## Consequences

- Machine consumers parse JSON by schema version, never CLI prose.
- Adding a runtime dependency requires an ADR update.
