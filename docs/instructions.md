# Nvim Pilot installation instructions

Nvim Pilot ships two pieces that are installed separately:

1. **MCP server / CLI binary** (`nvim-pilot`): install with Cargo, Nix, a release
   archive, or from source.
2. **Neovim plugin** (`lua/nvim-pilot/`): load with your plugin manager (for
   example `lazy.nvim`) or add the repository to `runtimepath`, then ensure
   `require("nvim-pilot").setup({})` runs.

Install the binary directly from the GitHub repository (available now):

```bash
cargo install --git https://github.com/pittcat/nvim-pilot.git nvim-pilot --locked
nvim-pilot --version
```

Or install from a source checkout (also available now):

```bash
git clone https://github.com/pittcat/nvim-pilot.git
cd nvim-pilot
cargo install --path . --force --locked
nvim-pilot --version
```

The crates.io package and prebuilt release archives become available once the
first independent release (`0.8.0`, after candidate `0.8.0-rc.1`) is published.

Install the bundled skills offline (ten entries; the main skill is
`nvim-pilot`):

```bash
nvim-pilot skills install --dir "$HOME/.agents/skills"
# or for Claude Code
nvim-pilot skills install --dir "$HOME/.claude/skills"
```

Register an MCP client:

```bash
claude mcp add --transport stdio --scope local nvim -- nvim-pilot --connect auto
codex mcp add nvim -- nvim-pilot --connect auto
```

Read the full offline guide with `nvim-pilot setup` (also in
`docs/skills/setup.md`). If you are upgrading from `nvim-mcp`, follow
`docs/migration.md`; no old commands, Lua modules, environment variables,
sockets, services or skill aliases are provided. Release gates and licence
provenance (Apache-2.0, see `LICENSE` and `NOTICE`) are recorded in
`docs/release.md`.
