# Symptom to probe map

Start with `debug_get_messages` for error symptoms. Prefer `diagnose`
(`detail: "summary"` <= 4 KiB, `expand`/`page` on `detail: "full"`, diffs via
`since_revision`) for `keymap`, `option`, `command`, `plugin`, `autocmd`, `lsp`
and `treesitter`. Status is `explained`, `healthy`, `partial` or `unknown`;
`unknown` gaps are evidence. On `revision_invalidated`/`context_changed`
re-read full snapshot; without `diagnose` use probes below. Denials stop.

## Keys

| Observation | Probe | Parameters to check |
| --- | --- | --- |
| Key does nothing | `debug_inspect_keymap` | `mode`, `lhs`, `buffer`, `window` |
| Global mapping wins over a buffer mapping | `debug_inspect_keymap` | same; compare candidates |
| Mapping exists in another buffer | `debug_inspect_keymap` | omit `buffer` to see candidates |
| Mapping registered by a plugin | `debug_inspect_keymap` | read the registration and definition locations |

`lhs` is expanded key text (`<leader>` expanded); window is not switched.

## Options

| Observation | Probe | Parameters to check |
| --- | --- | --- |
| Unexpected value | `debug_inspect_option` | `name`, `buffer`, `window` |
| Global and local values differ | `debug_inspect_option` | check scope and local value |
| Last writer unknown | `debug_inspect_option` | read where the value was last set |

## Commands and autocommands

| Observation | Probe | Parameters to check |
| --- | --- | --- |
| User command missing | `debug_inspect_command` | `name`, `buffer` |
| Buffer-local command shadows a global one | `debug_inspect_command` | check the effective marker |
| Autocommand does not fire | `debug_inspect_autocmd` | `event`, `group`, `buffer` |
| Need to know whether an event fires | `debug_trace` | smallest `events` list, `duration_ms` |

`debug_inspect_autocmd` never runs callbacks. `diagnose` `topic: "autocmd"`
matches pattern/buffer, marks complex patterns unknown and never proves run.

## Loading and plugins

| Observation | Probe | Parameters to check |
| --- | --- | --- |
| Module not found | `debug_inspect_runtime` | `module`, `filter` |
| Old module still loaded | `debug_inspect_runtime` | check loaded scripts and cache |
| Plugin not loaded | `debug_inspect_plugin` | `name` |
| Plugin dependency missing | `debug_inspect_plugin` | check dependencies and errors |
| Plugin manager unsupported | `debug_inspect_plugin` | directory evidence only |

`loaded` needs manager loaded record (`module_cached` is cache; missing dir is
`not_installed`). For failing plugin commands read `plugin-state.md` first.

## Syntax, Tree-sitter and highlights

| Observation | Probe | Parameters to check |
| --- | --- | --- |
| Wrong node or injection | `debug_inspect_treesitter` | `buffer`, zero-based `row` and byte `col` |
| Parser state unclear | `debug_inspect_treesitter` | `parser_attached`, `highlighter_active`, `basis` |
| Wrong colour | `debug_inspect_highlight` | `buffer`, byte `col` |
| Plugin extmark overrides syntax | `debug_inspect_highlight` | extmarks, priorities, final layer |
| Window-specific highlight | `debug_inspect_highlight` | per-window differences |

Point probes report half-open byte `range` captures covering the point (root,
ancestors, recursive injections, distinct same-name ranges kept) plus
`parser_attached` (true/false/null; null = unknown, never "not attached") and
`highlighter_active`. Never create a parser. Full rules and `diagnose`
`topic: "treesitter"` evidence kinds: `references/treesitter-probes.md`.

## Functions and messages

`debug_inspect_function` (`name`, `language` `lua`/`vimscript`) is read-only:
never runs function/`require` or reads upvalue values. Vimscript returns body
and script source/line; Lua returns `line_range` and `source_file`. Rejects
pipes/newlines; C functions (`c_function`), dynamic chunks and missing items
return `found: false` with explicit `kind`.

`debug_get_messages` `contains` and `pattern` are mutually exclusive (bad
regex `invalid_pattern`); `group_tracebacks: true` merges header plus tab
lines chronologically, filters whole blocks (middle-frame match keeps block
and next normal message) then pages newest first. Default stays legacy lines.

## State comparison and escape hatches

| Need | Probe |
| --- | --- |
| Compare options, keymaps, commands, autocmds, plugins or LSP | `debug_snapshot` |
| Reproduce in a clean or minimal configuration | `debug_sandbox` |
| Measure startup, callback or Lua cost | `debug_profile` |
| Narrow a stable failure to plugins | `debug_bisect_plugins` |

Use `debug_sandbox` and `debug_reproduce_issue` only after reading
`nvim-plugin-dev`. Use `debug_profile` and `debug_bisect_plugins` only after
reading `nvim-performance`.
