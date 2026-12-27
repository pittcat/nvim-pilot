pub mod catalog;
pub mod install;

pub const SETUP_GUIDE: &str = include_str!("../../docs/skills/setup.md");

pub const TOP_LEVEL_LONG_HELP: &str = "\
MCP server for Neovim.

Without a subcommand the server keeps its existing behavior: stdio by
default, HTTP with --http-port, and the --connect, --log-file and --log-level
options. Management subcommands print their result and exit; they never start
the server or write to the MCP standard output.

Install the bundled agent skills into a directory the client discovers:

  nvim-pilot skills list
  nvim-pilot skills install --dir \"$HOME/.agents/skills\"
  nvim-pilot skills install nvim-debug --dir \"$HOME/.claude/skills\" --dry-run

Scaffold and work on plugin projects through the bundled nvim-forge routes:

  nvim-pilot new --help
  nvim-pilot init --help
  nvim-pilot templates --help
  nvim-pilot resources --help

Show files or run one opt-in client hook event:

  nvim-pilot open --project . README.md
  nvim-pilot hook --project .

Register the server with a client (the program never runs these commands):

  codex mcp add nvim -- nvim-pilot --connect auto
  claude mcp add --transport stdio --scope local nvim -- nvim-pilot --connect auto

See `nvim-pilot skills install --help` for file operations and
`nvim-pilot setup --help` (or `nvim-pilot setup`) for the offline guide covering
Neovim, Codex, Claude Code, connection verification and troubleshooting.";

pub const SKILLS_LONG_HELP: &str = "\
List and install the twelve agent skills embedded in this binary.

The same resources work offline: listing, previewing and installing do not
need the source tree, the network, Python or Neovim. The two Lua skills
include a Python preflight script that needs Python 3 when it is run.

  nvim-pilot skills list
  nvim-pilot skills install [NAME...] --dir DIR [--dry-run] [--force]";

pub const INSTALL_AFTER_HELP: &str = "\
Examples:

  nvim-pilot skills install --dir \"$HOME/.agents/skills\"
  nvim-pilot skills install nvim-debug --dir \"./my skills\"
  nvim-pilot skills install nvim-debug nvim-context --dir ./skills --dry-run
  nvim-pilot skills install nvim-debug --dir ./skills --force

Each entry is written as DIR/<name>/SKILL.md plus its references. Omit the
names to install all twelve. A preview writes nothing. Different content blocks
the whole batch unless --force is given; --force replaces only same-named
regular files of the selected skills and preserves extra files.

A custom directory is allowed, but the client must be able to discover it.
Check the Codex and Claude Code skill discovery directories before choosing a
location. The program never edits client configuration.";
