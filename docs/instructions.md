# Nvim Pilot installation instructions

Nvim Pilot ships two pieces that are installed separately:

1. **MCP server / CLI binary** (`nvim-pilot`): install with Cargo, Nix, a release
   archive, or from source.
2. **Neovim plugin** (`lua/nvim-pilot/`): load with your plugin manager (for
   example `lazy.nvim`) or add the repository to `runtimepath`, then ensure
   `require("nvim-pilot").setup({})` runs.

The first independent release is `0.8.0` (after candidate `0.8.0-rc.1`).
Until that release is published, install from a source checkout:

```bash
git clone https://github.com/pittcat/nvim-pilot.git
cd nvim-pilot
cargo install --path . --force --locked
nvim-pilot --version
```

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
sockets, services or skill aliases are provided. Release and licence status are
tracked in `docs/release.md`.
