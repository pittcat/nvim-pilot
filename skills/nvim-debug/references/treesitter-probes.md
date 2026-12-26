# Tree-sitter position probes and `diagnose` treesitter topic

Read this reference before diagnosing Tree-sitter highlight, injection,
parser attachment or query failures. Every entry point is read-only: it never
calls `vim.treesitter.get_parser` or `get_node` to create a parser, never loads
a language/parser on the target and never clears the query cache.

## Position probes (`debug_inspect_treesitter`, `debug_inspect_highlight`, `theme_inspect_cursor`)

All three point views use one shared probe and report:

- `parser_attached`: `true` when an existing `LanguageTree` was found (from the
  active highlighter tree, or from the native unwrapped `get_parser` named
  `parsers` upvalue read via `rawget` with source and layout checks);
  `false` only when native `get_parser` is unwrapped, its registry is
  verifiable and has no entry for the buffer; `null` (`source: "unknown"`) when
  `get_parser` is wrapped, debug info is missing or layout/source mismatches
  (unless an active highlighter already proves a parser). Null is unknown,
  never "not attached".
- `highlighter_active`: whether `vim.treesitter.highlighter.active[buf]` is
  active. A plain `get_parser` without highlighter gives `parser_attached:
  true` and `highlighter_active: false`.
- `parser.available` (`treesitter` data) and `treesitter.available`
  (`highlight` data) mean the probe could inspect an existing parser; read
  `parser_attached` and `highlighter_active` for runtime state.
- Captures cover the point over half-open byte ranges `[start, end)` (start
  inclusive, end exclusive), metadata-adjusted via `vim.treesitter.get_range`,
  with `range` `{start_row, start_col, end_row, end_col}` and
  `coordinate_system: "zero_based_row_and_utf8_byte_column"`. Traversal visits
  each `LanguageTree`'s `parse()` trees via `children()` `pairs` recursively
  (not `ipairs`, since children are keyed by language name), so multi-line
  ancestors and recursive injections (`markdown`, `markdown_inline`, `lua`,
  `vim` fences) appear. Same capture name with different ranges is kept;
  identical `(language, capture, range, node)` duplicates are deduplicated;
  priority comes from capture/pattern metadata (default treesitter priority).
- "no highlights capture applies at this position" is warned only after
  queries and trees were checked completely; missing trees or query/iteration
  errors add explicit reasons in `warnings` (and `captures_complete` false in
  treesitter data). Never interpret an incomplete or missing-parser result as
  "no capture matches".

## `diagnose` topic `treesitter`

`diagnose` `topic: "treesitter"` uses the same evidence envelope, stable IDs
(keyed by language, query kind, source kind and canonical path; changing
size/mtime/digest/health changes content and revision, not ID), summary
(<= 4 KiB), `expand`, `page` and `since_revision` diffs.

- `target` fields: optional `language` (safe name `[%w_-]` max 64), `query_kind`
  or `query` (name or array, max 8 kinds, default `highlights` and `injections`),
  `buffer`, `window`, `verify_disk` (bool, default false). Omitting `language`
  enumerates runtimepath `queries/*` directories, `parser/*` libraries and
  attached highlighter/buffer languages, capped per sample; languages beyond
  the cap or skipped by budget appear in `unchecked_languages` and `unknown`.
- `expected` fields: `active_failures`, `unverified_queries`, `healthy`
  (`active_failures == 0 && unverified_queries == 0`), `shadowed_count`,
  `parser_loaded` (set for single-language targets). `active_failures` counts
  only verified live active failures on loaded languages.

### Evidence kinds and interpretation

- `treesitter_parser_candidate`: per `parser/<lang>.*` runtimepath candidate:
  `path`, `canonical_path`, `runtime_index`, `preferred_by_runtime`, `size`,
  `mtime_sec`, `digest` (SHA-256 of base64 content, so NUL-safe), `newer_than_process`
  and `loaded_in_memory` in `value`. `details` carries `distinct_digest_count`
  and `parser_candidates_differ`. Runtimepath order does not prove which file
  is mapped into the running process (Neovim does not expose that path).
- `treesitter_parser_memory`: per language, `loaded` (from `vim._ts_has_language`),
  `state_count`, `abi_version`, `symbol_count`, `named_symbol_count` and
  `named_symbol_fingerprint` in `value`; sorted `named_symbols` list in
  `details` (expand to read exact node names). Unloaded languages have
  `loaded: false` and null counts and `source: "unknown"`.
- `treesitter_query_file`: each active file returned by `query.get_files` with
  `order`, `role` (`base`, `inherits` or `extends`), `inherits`, `extends`,
  `size`, `mtime_sec`, `digest` and `in_active_chain: true`. Inheritance and
  `extends` order follows `get_files` and is never labeled shadowed.
- `treesitter_query_health`: one per `(language, query_kind, source_kind)`:
  - `live_status`: `healthy`, `no_query` (empty query, `healthy: true` with
    `query_present: false`), `failed` (`healthy: false`) or `unverified`
    (`healthy: null`, language not loaded — never compiled on target).
  - On loaded languages the probe runs a fresh C parse of the current active
    `get_files` chain via `vim._ts_parse_query` (does not touch memoized Lua
    query cache) plus protected `query.get` for Neovim's live query state
    (preserved, never cleared). This makes active-chain failures track
    current runtimepath priority immediately even when Lua's memoized cache
    still holds an older compiled query; `query.get` cache presence is noted
    internally without causing false `changed` diffs on unchanged re-reads.
  - Failure `value` has `error_message` (including `Invalid node type "..."`),
    `node_name` (e.g. `"dictionnary"`), `file` and local `local_line` (mapped
    by concatenated byte spans of `get_files` files, since Neovim concatenates
    with `""`), `column`, `attribution` (`mapped_file` when mapped). `details`
    has `node_is_symbol` and `similar_symbols` (memory named symbols sharing
    prefix) so expand distinguishes `dictionnary` from real `dictionary`
    (and `details.node_is_symbol` false for the typo, true for real symbol).
  - Unsafe attribution (`explicit_override` from `vim.treesitter.query.set`,
    `unread_files`, `unmapped_position`, `no_position_in_error`) keeps `file`
    null and emits `unknown` `unattributed_query_error` with original
    `error_message` and candidate paths — never invent a file path.
- `treesitter_shadowed_query`: lower-priority non-extension base files on
  runtimepath that `get_files` did not select. Never compiled in isolation and
  never counted in `active_failures` (`details.compiled_on_target` false).
- `treesitter_summary`: `active_failures`, `unverified_queries`,
  `shadowed_count`, `healthy`, `query_checks` and `unchecked_languages` in
  `value` — convenient first record to expand.
- `unknown` items cover `unverified_live_query` (per unloaded language, with
  candidate paths), `unattributed_query_error` and `unchecked_languages`.

### Isolated disk reproduction (`verify_disk: true`)

When explicitly authorized by `target.verify_disk: true` and live queries are
`unverified` (unloaded language), `diagnose` spawns a fresh isolated headless
Neovim using the target's own `progpath` (same version) and explicit target
`runtimepath` with `-u NONE --noplugin -i NONE` and plugin-disable env (never
user config). It loads/compiles there and records
`treesitter_sandbox_verification` evidence with `evidence_origin:
"isolated_sandbox"`, `source: "inferred"` and `status`/`healthy`/`node_name`/
`file`/`local_line`. Results never count toward live `active_failures` or live
pass. If the isolated executable, parser library or query files are missing or
the child times out, items are `unverified` or `unknown`
(`sandbox_disk_verification_unavailable`), never a pass. Target process
language load state is unchanged after both normal and `verify_disk` probes.
