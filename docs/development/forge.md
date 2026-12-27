# Forge 模板与工程命令

The Forge module in `forge/` uses uv and Python 3.12+. Its
commands are also routed through the Pilot CLI:

```bash
cd forge
uv lock --check
uv run ruff check . && uv run ruff format --check .
uv run ty check src tests
uv run pytest
cd ..

# Exercise the public Pilot route from the repository root:
cargo run -- templates --json
cargo run -- new demo.nvim --template basic --no-mcp --dry-run --json
```

## Forge conventions

Work in `forge/` with Python 3.12+ and uv. Keep Typer, rendering and exit
codes in `cli.py`. Workflows return `Result`. Adapters use explicit argv,
cwd, environment and timeout without `shell=True`. Keep generators in
`scaffolding/` and packaged templates in `templates/`. Use Lux for Lua
dependencies. Do not introduce mise or nvelope. Reject traversal, escaping
symlinks and overwrites. Do not silently install tools or change global
configuration or PATH. Write Forge reports in Chinese and source, CLI commands
and commit messages in English. Preserve imported Forge plans as records.

Run the Forge checks above before committing changes to that module.
Use `skills/nvim-forge/` as the global-only source for both the Pilot catalog
and the Python wheel.
