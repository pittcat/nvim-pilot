# MCP Tools Reference

The server provides the built-in tools listed below. Tools discovered
from Neovim Lua are described under [Dynamic tools](#dynamic-tools).

## Connection Management

- **`get_targets`**: Discover available Neovim targets
  - Returns a path array of live plugin and native runtime sockets across all
    projects; it does not verify identity or filter by project and returns an
    empty success result when none are live
  - No parameters required
  - Notes: treat paths as candidates; verify project and identity with
    `list_instances`/`inspect_instance` and bind with `connect` plus
    `expected`, and stop automatic selection when several candidates match

- **`connect`**: Connect via Unix socket/named pipe
  - Parameters: `target` (string) - Socket path from get_targets
  - Optional: `expected` (`pid`, `servername`) - verify the instance before binding
  - Returns: `connection_id` (string) - Deterministic connection identifier

- **`connect_tcp`**: Connect via TCP
  - Parameters: `target` (string) - TCP address (e.g., "127.0.0.1:6666")
  - Returns: `connection_id` (string) - Deterministic connection identifier
  - **Note**: Unix socket paths are not accepted; use `connect` tool for Unix sockets

- **`disconnect`**: Disconnect from specific Neovim instance
  - Parameters: `connection_id` (string) - Connection identifier to disconnect

- **`reconnect`**: Re-establish a dropped binding by verified identity
  - Parameters: `connection_id` (string) - Binding to recover
  - A live channel returns `already_active`; a timed-out one returns
    `unresponsive` without replacing the binding
  - A dead binding is restored only when a discovered instance matches the
    original identity, under the same `connection_id` with a new `generation`
  - Removed dead IDs are kept as stale hints briefly (5 minutes, at most 64
    per session registry), so repeated access and reconnect still distinguish
    them from unknown IDs and first dial failures. Hints never auto-replay
    execution requests, and a new binding takes a generation above the stale
    one

## Instance Discovery

These tools discover verified instances without registering a connection. They
are available even when nothing is connected yet.

- **`list_instances`**: Discover verified instances
  - Parameters: `all` (boolean, optional) - Include every project
    instead of the current one; `targets` (array of strings, optional) -
    explicit socket paths or TCP addresses added to the default candidates;
    `restrict_to_targets` (boolean, optional, default false) - when true
    probe ONLY `targets` and skip `$NVIM`, plugin and runtime socket sources
  - Omit `targets` or pass `[]` (with `restrict_to_targets` false) to keep
    default discovery. `restrict_to_targets: true` requires non-empty `targets`
    (else `invalid_params`); under restriction `all: true` only relaxes project
    filtering. Exact-`target` `resolve_instance`/`inspect_instance` likewise
    only probe the given address. `aliases` always serializes as an array and
    lists only other verified addresses of the same process in that call
  - Custom socket paths (for example a custom `--listen` address) may not be
    auto-discovered; add them with `targets`, or resolve one directly with
    `resolve_instance` using `target`
  - Returns: `instances` (array with `pid`, `target`, `source`, `aliases`,
    `project_root`, `version`), `warnings`, `complete`
  - An empty list is a successful result; `warnings` distinguishes no
    candidate addresses, candidates that could not be verified (unreachable,
    another project or excluded sandbox) and probing that did not finish
    (`complete: false`). Listing never binds a connection

- **`inspect_instance`**: Inspect exactly one instance
  - Parameters: at least one of `pid` (number), `target` (string),
    `project` (string), `file` (string)
  - Returns: identity, project, loaded-buffer summary and probe capabilities
  - `file` only matches an already-loaded buffer; it is never opened
  - Ambiguous or empty selections return the candidates or the unmet criteria

- **`resolve_instance`**: Resolve one instance for a follow-up operation
  - Parameters: at least one of `pid`, `target`, `project`, `file`
  - `target` accepts a custom socket path or TCP address directly, even when
    `list_instances` found no candidates
  - Returns the unique verified instance or the candidate list
  - Does not register a connection

- **`connection_status`**: Report this session's bindings
  - Returns: `connections` (`connection_id`, `target`, `generation`, `state`,
    `identity`, `last_probe_ms`) and `count`
  - Confirmed-dead connections are removed; empty is a success

The `nvim-instances://` resource returns the same process set as
`list_instances` for the current project.

In `auto` connect mode the session refreshes liveness at a low frequency on
tool and resource access, and applies bounded backoff recovery to a dead
binding only when the original identity is found again. Manual mode never
recovers on its own: call `reconnect`, or `disconnect` and connect again.

## Connection Error Handling

When using connection-aware tools, the following error conditions may occur:

### Stale Connection Detection

If a Neovim connection becomes stale (e.g., Neovim process terminated), the
server will:
1. Automatically detect the stale connection when attempting to use it
2. Remove the stale connection from the registry
3. Return a clear error message with `error_type: "stale_connection"` and
   `suggested_action: "reconnect"`

To recover from a stale connection:
```bash
# Use the connect tool to re-establish the connection
connect {"target": "/path/to/nvim.sock"}
```

### Connection Not Found

If an invalid or non-existent `connection_id` is provided, the server returns
an error indicating the connection was not found.

## Connection-Aware Tools

All tools below require a `connection_id` parameter from the connection
establishment phase. Their tool descriptions begin with a note explaining
where to get it: call `connect` after verifying the instance with
`list_instances`, `resolve_instance` or `inspect_instance`, and use the
returned `connection_id`; or reuse an active binding shown by
`connection_status` / `nvim-connections://`. If `connection_id` is omitted,
the server returns `invalid_params` with `error_type: "missing_parameter"`,
`parameter: "connection_id"`, `suggested_action:
"obtain_verified_connection_id"` and `guidance` before running any Lua. Tools
whose schema does not require `connection_id` (for example `list_instances`,
`connect` and `debug_sandbox`) remain callable without it.

- **`get_editor_state`**: Observe the editor mode without executing Lua or sending input
  - Parameters: `connection_id` (string)
  - Uses one coalesced fast `nvim_get_mode` request with a 200 ms budget and
    appends best-effort read-only window metadata
  - Returns separate `connection`, `probe`, `editor`, `windows` and `evidence`
    sections with `observed`, `inferred` and `unknown` labels and a sample time
  - `r` is reported as a hit-enter candidate only; `rm` (pager), `r?` (confirm)
    and `c` (command line) are never auto-answered, and no execution is
    attributed without an `execution_id`
  - A probe timeout returns `probe.status: "timeout"` and an unknown editor
    state; a lost connection returns `connection_lost`

### Navigation and Positioning

- **`navigate`**: Navigate to a specific position in the current buffer or open
  a file at a specific position
  - Parameters: `connection_id` (string), `document` (DocumentIdentifier),
    `line` (number), `character` (number) (all positions are 0-indexed),
    `expected` (object, optional) - Context observed earlier,
    `mode` (switch or show, optional, default switch),
    `window` (current, reuse, smart, auto or split, optional),
    `preserve_focus` (boolean, optional), `center` (boolean, optional)
  - `mode`: `switch` preserves the legacy behavior and shows the target in the
    current window. `show` reuses a suitable code window or opens a split
    without changing input focus. `window` is a policy alias: `current`
    switches, `reuse` behaves like `show`, and `split` forces a new split in
    show mode. `preserve_focus: true` also selects show mode.
  - `show` skips floating windows, terminal, help, Quickfix and other
    non-file buffers, and modified windows that would lose unsaved work. It
    first reuses a window already showing the target buffer, then an ordinary
    unmodified file window in the current tab, then opens a split. Paths are
    normalized and compared through symbolic links.
  - `expected`: `buffer_id`, `path`, and/or `changedtick`. The target verifies
    it in the same call before moving and refuses with
    `error_type: "context_changed"` (`suggested_action: "re-read"`) when the
    selected document drifted, so a stale selection can never move a different
    buffer. Invalid coordinates and unreadable targets are refused with
    `invalid_params` or `invalid_target` before any visible window, buffer or
    cursor change.
  - Returns: Navigation result with `path` (string), `line` (number, 0-based),
    `column` (number, 0-based, UTF-8 byte offset), and in show mode
    `buffer_id`, `window_id`, `focus_preserved`, `reused_window`,
    `created_window` and `centered`. Columns are UTF-8 byte offsets on
    character boundaries; a column inside a multibyte character is refused.

- **`cursor_position`**: Get the current cursor position: buffer name,
  and zero-based row/col index
  - Parameters: `connection_id` (string) - Target Neovim connection

### Context snapshot

- **`get_context`**: Get a compact, versioned snapshot from the live editor in one target-side call
  - Parameters: `connection_id` (string), `buffer` (number, optional),
    `expected` (object, optional), `include_text` (boolean, optional),
    `max_lines` (number, optional), `max_bytes` (number, optional)
  - Returns `buffer` (`id`, `path`, `name`, `filetype`, `modified`,
    `changedtick`, `line_count`), `version`, `expected` (directly usable as
    the read/navigate `expected` guard), `cursor` (zero-based line, UTF-8 byte
    column, window, mode), `selection` (active visual range or an explicit
    inactive result that never uses historical marks), `diagnostics`
    (per-severity counts only), `scope` (attached Tree-sitter ancestor chain
    with node types, names and ranges, or an unavailable state) and `warnings`.
  - By default no text is returned. `include_text: true` adds a bounded live
    excerpt (`max_lines` default 80, maximum 400; `max_bytes` default 16384,
    maximum 65536), truncated on a UTF-8 boundary with flags and warnings. A
    blockwise selection is returned as separate `lines` with
    `contiguous: false` instead of fabricated contiguous text. Blocks may
    omit columns when `columns_known` is false.
  - `expected` is verified in the same call and a mismatch returns
    `context_changed` (`suggested_action: "re-read"`). Missing parsers still
    return the basic fields with `scope.available: false`.
  - Side effects: none

### Quickfix and review lists

- **`get_quickfix`**: Read the current or a specific Quickfix list
  - Parameters: `connection_id` (string), `cursor` (string, optional),
    `limit` (number, optional), `list_id` (number, optional)
  - Returns `list_id`, `changedtick`, `title`, `context`, `current_index`,
    `size`, `empty`, `offset`, `limit`, `returned`, `items`,
    `invalid_entries`, `invalid_count` and `next_cursor`. `items` carry
    zero-based `line` and UTF-8 byte `character` when unambiguous alongside
    native `lnum`, `col`, `vcol`, `end_lnum` and `end_col`. Text-only and
    invalid entries keep their message and are marked not jumpable; virtual
    columns retain native `col`/`vcol` and are never converted or jumped
    automatically. Pagination uses the opaque `next_cursor`; if the list is
    replaced while paging the call fails with `error_type: "list_changed"` and
    the caller restarts from the first page. An empty list is a successful
    result with `empty: true`.
  - Side effects: none

- **`get_location_list`**: Read a window's location list
  - Parameters: `connection_id` (string), `window` (number, optional),
    `cursor` (string, optional), `limit` (number, optional),
    `list_id` (number, optional)
  - `window` defaults to the current window; an invalid or closed window
    returns `error_type: "invalid_window"`. Result shape and pagination match
    `get_quickfix`, scoped to that window.
  - Side effects: none

- **`publish_findings`**: Publish validated findings as a new list
  - Parameters: `connection_id` (string), `findings` (array), `target`
    (quickfix or location, optional), `window` (number, optional), `title`
    (string, optional), `source` (string, optional), `review_marks`
    (boolean, optional)
  - Each finding has `message` and either flattened `path`, `line`,
    `character`, `end_line`, `end_character`, `severity`, `expected`, `nr`,
    `module`, `user_data` or a nested `document` with the same location
    fields. `line` is zero-based, `character` is a zero-based UTF-8 byte
    offset on a character boundary, and end positions are zero-based
    half-open. Paths are normalized, must be regular files or loaded buffers,
    and `expected` (`buffer_id`, `path`, `changedtick`) is verified against
    the live buffer before publishing. Any invalid item rejects the whole
    batch with `error_type: "invalid_finding"` (or `context_changed` for a
    version drift) and leaves the existing list untouched.
  - On success a new native Quickfix or location list is created with the
    given title and source context using Neovim's list API. No window opens
    and input focus does not change. The current list is replaced; the
    previous list remains available through Neovim's native history up to its
    history capacity (`:colder` / `:lolder`), and the result warns about this.
    Location lists and the Quickfix list are independent. Lists are visible
    to every user of the same Neovim instance. Passing `review_marks: true`
    also creates review marks for findings whose buffers are loaded, in a
    batch whose ID is returned as `review_batch_id` and `review_marks`.

### Review marks

Review marks are opt-in visual extmarks in the dedicated `nvim-pilot-review`
namespace. They never modify source files or buffer text. Hook marks are
enabled only with `nvim-pilot hook --marks`; `publish_findings` creates review
marks only when its `review_marks` option is true. Batches are bounded and
older batches are evicted to release their indices.

- **`review_marks`**: List, jump to, or clear review marks
  - Parameters: `connection_id` (string), `action` (list, next, prev, jump or
    clear; optional, default list), `batch_id` (number, optional), `buffer`
    (number, optional), `mark_id` (number, optional), `all` (boolean,
    optional)
  - `list` returns marks with actual positions (extmark tracking keeps them
    valid after later line inserts), `kind` (added, changed, deleted or
    review), `batch_id`, `mark_id`, `buffer_id`, `path`, `line`,
    `character`, optional `end_line`/`end_character`, severity/message for
    review marks, and `attribution` (agent or external). Deleted lines use a
    valid anchor line and record `original_line`.
  - `next`, `prev` and `jump` select a mark in the current buffer (or
    `buffer`, filtered by `batch_id`; `jump` requires `mark_id`) and move the
    cursor using the focus-preserving navigation mode. They return `target`,
    `navigation` and `jumped`.
  - `clear` removes one batch when `batch_id` is given, optionally limited to
    one `buffer`; `all: true` is required to clear every batch. It reports
    `cleared_marks`, `removed_batches` and `remaining_batches`.
  - Saving a buffer successfully clears its modification (added/changed/
    deleted) marks; review marks stay until cleared by batch. A failed save
    keeps the marks. Buffer wipeout prunes its mark index.

### Buffer Operations

- **`list_buffers`**: List all open buffers with names and line counts
  - Parameters: `connection_id` (string) - Target Neovim connection

- **`read`**: Read document content with universal document identification
  - Parameters: `connection_id` (string), `document` (DocumentIdentifier),
    `start` (number, optional, default: 0) - Start line index (0-based),
    `end` (number, optional, default: -1) - End line index, exclusive
    (0-based, -1 for end of buffer),
    `expected` (object, optional) - Context observed earlier
  - `expected`: `buffer_id`, `path`, and/or `changedtick`. The target verifies
    it in the same call before reading and refuses with
    `error_type: "context_changed"` (`suggested_action: "re-read"`) when the
    buffer, path, or revision no longer matches
  - Returns: Document content as text
  - Notes: Supports reading from buffer IDs, project-relative paths, and
    absolute file paths with the same 0-based half-open line range. `end: -1`
    resolves to the line count and valid empty ranges return empty text.
    Negative `start`, `end < -1`, reversed or out-of-range ranges return a
    parameter error naming the range and line count instead of truncating;
    callers that relied on lenient clamping must adjust. Invalid or unloaded
    buffers return a parameter error with a clear reason; `buffer_id: 0` reads
    the current buffer, and unsaved edits appear only via buffer IDs

## Code Execution

- **`exec_lua`**: Execute Lua code in Neovim at most once
  - Parameters: `connection_id`, `code`, `format`, `timeout_ms`, `interaction`
  - Optional: `format` (`auto` default, `debug` or `json`), `timeout_ms` (give up
    waiting after this many milliseconds), `interaction` (`observe` or
    `auto_dismiss`) - monitored execution mode; omit for the direct path.
    Unknown `format` values return `invalid_params` before any Lua runs.
  - User code and `format` are passed as RPC arguments to a shared Lua wrapper
    that compiles the user chunk once (`loadstring` on LuaJIT, `load` otherwise,
    fixed chunk name, global environment), runs it once under `xpcall` with a
    pre-unwind error handler (traceback captured before stack unwinding), keeps
    the first return value and returns one sanitized JSON string over RPC.
    Internal `execute_lua` callers are unchanged
  - Returns (`isError: false`): `{ "result": ... }` in text content (and matching
    `structuredContent`). `auto` returns native JSON for strings, finite
    numbers, booleans, arrays, string-keyed objects, `null` and empty tables
    (empty list `[]` for `{}`, empty object `{}` for `vim.empty_dict()`);
    `return nil` gives `result: null` and `return 1, 2` keeps the first value
    `1`. When a result is not JSON-representable (for example userdata such as
    `io.stdout`, non-string or mixed keys, invalid UTF-8, non-finite floats,
    cycles, depth/node limits or function/thread values), `auto` returns
    bounded Lua inspect text as `result` with `result_format: "debug"`,
    `fallback_reason` (for example `userdata_value` or `non_string_key`), `path`
    (such as `result.u` or numeric key path `result[2]`), `type` and `truncated`.
    Explicit `debug` always returns bounded Lua inspect text with `truncated`
    (depth, item count, per-line width and total bytes bounded before inspect;
    user `__tostring`/`__index`/`__pairs` metamethods are never invoked).
    Explicit `json` returns native JSON on success and fails on unencodable values
  - Failures (`isError: true`): syntax (`syntax_precheck`), runtime
    (`runtime_error`) and strict JSON encoding (`result_encoding`) failures
    return a normal MCP tool result with `isError: true`, equivalent JSON text
    in `content` and the same object in `structuredContent`:
    - `syntax_precheck`: `line`, `message`, `stage: "compile"`, `executed: false`,
      `side_effects: "none"` — compilation failed before any statement ran, so
      buffers and globals are unchanged
    - `runtime_error`: `line`, `message`, `traceback`, `executed: true`,
      `side_effects: "partial_possible"` — statements before the failure ran
      once and their changes remain (verify with a fresh read). Non-string
      error objects are reported safely; `hint` (`lua_module_load_failed` with
      `advice` and `module` when extractable) is attached only for previous
      module-load failures, both top-level and under `error.hint`
    - `result_encoding`: `fallback_reason` category, `path`, `type`, `message`
      and `executed: true`, `side_effects: "partial_possible"` — the chunk ran
      and returned; only result encoding failed, so never rerun the script
      just to get its value
    All three carry `auto_retry: false` and `recovery_note`. Timeouts
    (`timeout_ms` elapsed, protocol `error_type: "timeout"`) and post-send
    connection loss (protocol `error_type: "connection_lost"`) stay JSON-RPC
    protocol errors with `auto_retry: false` and unknown execution/side-effect
    state; parameter, permission and connection-binding errors also stay on
    their original protocol classifications
  - Monitored mode requires a finite `timeout_ms` between 1 and 600000. It
    preflights the editor baseline, refuses to send when an interactive prompt
    already exists or the baseline is unavailable (`status: "not_started"`),
    sends the wrapper once via bounded execution and returns `execution_id`,
    `revision`, `status`, `elapsed_ms`, `editor`, `action` and result/error
    fields. Completion branches share the direct path's Lua result mapping
    (including debug recording drain). Native JSON results over 1 MiB are not
    retained (`result_too_large` with `succeeded` status). A first return that
    is already terminal `lua_error` or `conversion_failed` also sets
    `isError: true` and `structuredContent`. The original task stays owned
    until its own deadline and is never resubmitted; timeout only changes
    waiting state (`status: "result_unknown"`), never running the code twice.
    `auto_dismiss` additionally requires local grants and target-side guarded
    consumption; otherwise it observes and reports `manual_required`

#### `exec_lua` client migration

Older clients that only parse JSON-RPC `error` must also check
`result.isError` and read `result.structuredContent` (or the equivalent JSON
text in `result.content[0].text`):

- Script errors (`syntax_precheck`, `runtime_error`) and JSON result encoding
  errors (`result_encoding`) are tool errors (`isError: true`), not JSON-RPC
  protocol errors. Runtime errors that previously surfaced as `api_error`
  and strict-JSON conversion failures that surfaced as `conversion_error`
  now use `error_type` `runtime_error` and `result_encoding`.
- Explicit `format: "debug"` and `auto` fallback text changed from Rust
  `Value` Debug (`Map(...)`/`Utf8String(...)`) to bounded Lua inspect text
  with `truncated` metadata. Debug rendering of `{ a = 1 }` is Lua table
  text, not `Map(...)`.
- Unencodable userdata or mixed-key tables now run and return a structured
  outcome instead of failing in msgpack conversion with `Cannot convert
  userdata` or `Cannot convert given Lua table`.
- To work against both an older server and this server: handle JSON-RPC
  `error` (`api_error` / `conversion_error`) AND `result.isError` with
  `structuredContent.error_type`. In both cases never auto-replay a failed
  or timed-out write; `side_effects: "partial_possible"` or `result_unknown`
  means read state first, and `syntax_precheck` (`side_effects: "none"`)
  means nothing ran.

- **`execution_status`**: Read or wait for a monitored execution
  - Parameters: `connection_id` (string), optional `execution_id` (string),
    optional `action` (observe, wait or list), optional `after_revision`
    (number), optional `wait_ms` (number, maximum 30000)
  - With `execution_id`, returns the current snapshot immediately, or waits
    until the revision is newer than `after_revision` or the record is
    terminal; waiting expires at `wait_ms` or the original deadline and never
    extends it
  - Omitting `execution_id` lists active and recent execution identifiers,
    elapsed and remaining time and status for the same connection and
    generation in this MCP session. List entries never include results,
    error body text, `result_format` or `fallback_reason`
  - Unknown, expired, invalidated or cross-session identifiers return
    `execution_unavailable`; no result is leaked and no Lua is replayed.
    Invalidation clears retained results and fallback metadata together

## Diagnostics

### `diagnose` (read-only, tool group `diagnostics`)

`diagnose` answers a fixed-target question for one of seven topics: `keymap`,
`option`, `command`, `plugin`, `autocmd`, `lsp` or `treesitter`. It is
read-only: it never runs callbacks, plugin setup, health checks, arbitrary
Lua expressions or repairs, and never loads a parser on the target or clears
query caches.

- Parameters: `connection_id` (string), optional `action` (`sample` default,
  `expand`, `page`), `topic` (required for `sample`), `target` (object:
  keymap requires `mode`/`lhs`; option/command/plugin require `name`; autocmd
  requires `event`; lsp requires `buffer`; allowed extra fields follow each
  probe), `expected` (optional scalar map for fixed fields), `detail`
  (`summary` default, `normal`, `full`), `budget_ms` (1..5000, default 1500),
  `since_revision`, `revision`, `evidence_id`, `cursor`, `limit` (1..200)
- Input is limited to 16 KiB and unknown target/expected fields are rejected
  before RPC. `summary` is bounded to 4096 bytes of compact JSON and carries
  `status`, `revision`, observed/inferred/unknown records, evidence references
  and `next_read`; `normal` includes key evidence; `full` pages the complete
  evidence set with an opaque cursor.
- `expand` returns one frozen evidence record by `evidence_id`; `page` uses
  the opaque `cursor` bound to the revision. Both verify session ownership,
  connection generation and cache validity without resampling.
- Status is `explained` (verifiable conflict or expectation mismatch),
  `healthy` (explicit expectations all met or complete evidence with no
  conflict), `partial` (usable evidence with missing key items) or `unknown`.
- Snapshots are cached per MCP session for 60 seconds, at most 32 revisions
  and 8 MiB, keyed by session, connection generation, target and topic.
  `since_revision` returns `added`, `changed` and `removed` evidence IDs only
  when both snapshots are complete; missing, expired, evicted or partial
  revisions return `revision_invalidated` with `full_reread_required: true`.
- Context changes during sampling (`window`, `buffer`, focus, `changedtick`,
  topic fingerprint) discard the mixed snapshot with `context_changed`;
  timeouts stop new RPCs and return collected evidence plus `gap` records.
  Redaction runs before caching; responses, expanded evidence and diffs never
  contain credential-like values.
- The server option `--tool-group diagnostics` restricts `tools/list` and
  direct calls to discovery, connection, status, `diagnose`, the seven topic
  probes and listed runtime inspection probes. Tools outside the group
  (including `debug_inspect_function`) are hidden and direct calls return
  `tool_group_denied`.

#### `treesitter` topic

- `target` allows optional `language` (letters, digits, `_` or `-`), `query_kind`
  or `query` (query name or array, up to 8 kinds; default highlights and
  injections), `buffer`, `window` and `verify_disk` (boolean, default false).
  Omitting `language` enumerates runtimepath query/parser candidates plus
  attached languages up to a per-sample cap; skipped languages are listed in
  `unchecked_languages` and marked unknown, never treated as passed.
- Evidence kinds: `treesitter_parser_candidate` (path order, size, mtime,
  content digest when within budget), `treesitter_parser_memory` (loaded
  flag, node state count, symbol counts, named-symbol fingerprint and
  expandable `named_symbols`), `treesitter_query_file` (active `get_files`
  chain with `inherits`/`extends` roles preserved),
  `treesitter_query_health`, `treesitter_shadowed_query` (separate lower-
  priority non-extension base files, never compiled or counted in
  `active_failures`), `treesitter_summary`, and `treesitter_sandbox_verification`
  (only with `verify_disk: true`).
- Live query health runs fresh C parsing of the current active file chain on
  confirmed-loaded languages (`vim._ts_has_language` true) and also calls
  protected `query.get` without clearing cache. Unloaded languages report
  `live_status: "unverified"` and `healthy: null` and are never loaded by the
  probe. `active_failures` counts verified live active failures only.
- Failed query health records carry `error_message` (including `Invalid node
  type ...`), `node_name`, `file` and local `line` (`local_line`), plus
  `details.node_is_symbol` and `details.similar_symbols` to compare against
  real memory symbols (e.g. `dictionnary` vs `dictionary`). Under explicit
  `query.set` override, unread files or unmapped positions, `file` is null
  and `unknown` items preserve original error and candidate paths.
- Separate inferred warnings report distinct parser binary digests on disk
  and disk mtime newer than process start. `verify_disk: true` runs an
  isolated fresh headless Neovim (same target executable, explicit runtimepath,
  `-u NONE --noplugin`) for unloaded languages and labels results
  `evidence_origin: "isolated_sandbox"` (`source: "inferred"`); they never
  count as live passes or live `active_failures`. Missing isolated
  environment or parser is reported unverified, never as a pass.

The `debug_*` tools show which configuration is in effect, why a plugin
misbehaves, and reproduce a failure in an isolated instance. They fall into
three classes:

- **Read-only probes** query a live instance and change nothing:
  `debug_get_environment`, `debug_get_messages`, `debug_inspect_keymap`,
  `debug_inspect_option`, `debug_inspect_autocmd`, `debug_inspect_command`,
  `debug_inspect_runtime`, `debug_inspect_plugin`, `debug_inspect_lsp`,
  `debug_inspect_treesitter`, `debug_inspect_highlight`,
  `debug_inspect_function`.
- **Temporary observation** records what a live instance does for a limited
  time: `debug_trace` and `debug_snapshot`.
- **Runs configuration** executes a copy of a configuration in a Neovim
  instance owned by the server: `debug_sandbox`, `debug_reproduce_issue`,
  `debug_check_health`, `debug_profile`, `debug_bisect_plugins`,
  `debug_reduce_repro`. The working
  instance is not modified. Authorized live observation/input on a working
  instance is a separate explicit flow through `debug_ui`, but the copied configuration runs with the
  current user's permissions.

Every answer uses the same envelope:

- `target`: the connection or experiment the data came from
- `collected_at`: collection time (UTC)
- `data`: the records
- `warnings`: missing data, truncation and inferences
- `page`: `cursor`, `limit`, `returned`, `total`, `next_cursor` and
  `truncated_record`; `null` when the answer is not a list

Records carry `source` (`observed`, `inferred` or `unknown`) and the `basis`
(the API or script) they come from. Lists default to 50 records per page and
at most 200 records; continue with `page.next_cursor`. Every debug response,
including outer fields, warnings and snapshot differences, is bounded to
64 KiB total: records are dropped whole until the encoded response fits, and
oversized fields or warnings are shortened with a warning and truncation
markers. Truncated responses never claim to be complete.

### Read-only probes

- **`debug_get_environment`**: Identify the target process
  - Parameters: `connection_id`
  - Returns: target Neovim PID, version, configuration root and entry, launch
    arguments, working directory, window, buffer, cursor, mode and
    capabilities, plus `server_build` for the MCP server process itself
    (`version`, `git_sha`, `git_dirty`, `dirty` null when unknown, `built_time_utc`,
    `built_time_source`, `catalog_version`, `catalog_digest`, `exe_path`,
    `startup_exe_digest`, `current_exe_digest`, `stale_binary` and `basis`).
    `stale_binary` compares process-start digest with current digest of the
    executable file on disk and is null when startup evidence is missing
  - Side effects: none

- **`debug_get_messages`**: Page through the message history, newest first
  - Parameters: `connection_id`, `limit`, `cursor`, `contains` (literal filter, mutually exclusive with `pattern`), `pattern` (regex filter), `group_tracebacks` (merge traceback tab lines before filtering)
  - Returns: message lines kept verbatim, without a guessed level; filtered and grouped queries also return `unfiltered_count` and `matched_count`
  - Side effects: none

- **`debug_inspect_function`**: Locate a function definition without executing it
  - Parameters: `connection_id`, `name`, `language` (`lua` or `vimscript`, default `lua`)
  - Returns: for Vimscript, definition body lines, script source and script line from verbose function output; for Lua, source file and line range from debug info over raw global or loaded-module fields. Missing, built-in C and dynamic-chunk functions report explicit `kind` and `reason`; pipes and newlines in `name` are rejected
  - Side effects: none; never calls `require` or the function and never reads upvalue values

- **`debug_inspect_keymap`**: Explain a mapping
  - Parameters: `connection_id`, `mode` (n, i, v, x, s, o, c, t), `lhs`
    (omit to list the mode), `buffer`, `window`, `limit`, `cursor`
  - Returns: the effective mapping, the global and buffer-local definitions
    with their registration and definition locations, and candidates in
    other buffers
  - Side effects: none; the current window is not switched

- **`debug_inspect_option`**: Explain an option
  - Parameters: `connection_id`, `name`, `buffer`, `window`
  - Returns: effective value, scope, global and local values, and where the
    value was last set
  - Side effects: none. A window and a buffer that do not belong together
    are refused

- **`debug_inspect_autocmd`**: List autocommands of an event
  - Parameters: `connection_id`, `event` (omit for all), `group`, `buffer`,
    `limit`, `cursor`
  - Returns: group, pattern, buffer scope and callback description
  - Side effects: none; callbacks are described, never run

- **`debug_inspect_command`**: Show a user command
  - Parameters: `connection_id`, `name`, `buffer`
  - Returns: global and buffer-local definitions; the buffer-local one is
    marked as effective
  - Side effects: none; the command is not executed

- **`debug_inspect_runtime`**: Show module candidates
  - Parameters: `connection_id`, `module`, `filter`, `limit`, `cursor`
  - Returns: runtimepath order, loaded scripts and, for a module, the file
    candidates on the runtimepath and whether it is cached
  - Side effects: none; the module is never required

- **`debug_inspect_plugin`**: Report plugin state
  - Parameters: `connection_id`, `name`, `filter`, `limit`, `cursor`
  - Returns: for lazy.nvim, install and load evidence, declared triggers,
    dependencies, dependents and recorded errors; without a supported
    manager, native directory information with an unknown load state.
    Manager state and module cache are reported separately: `loaded` only
    when the manager's loaded record is set (a `false` value is not load
    evidence), `not_loaded` when installed but not loaded, `module_cached`
    when only a same-named module cache exists, and `not_installed` when
    the directory is missing. Evidence distinguishes missing, `false` and
    real values
  - Side effects: none; no plugin is loaded

- **`debug_inspect_lsp`**: Explain language server state for a buffer
  - Parameters: `connection_id`, `buffer`, `log_tail` (omit for no log;
    at most 200 tail lines)
  - Returns: attached clients, configuration root, command availability,
    capabilities, diagnostics, formatter candidates and whether `definition`
    is available with its basis. When `log_tail` is set, only the last
    64 KiB of the LSP log file is read and only the requested tail lines
    are returned; reading a larger file or returning fewer lines adds a
    warning
  - Side effects: none; no client is started and nothing is formatted

- **`debug_inspect_treesitter`**: Explain parser state at a position
  - Parameters: `connection_id`, `buffer`, `row` (zero-based), `col`
    (zero-based byte column)
  - Returns: root language, recursive `injections`, `languages`, `parser`
    (`available` and `parser_attached`), top-level `parser_attached` (true,
    false or null when `get_parser` is wrapped/unverifiable and no active
    highlighter holds a tree), `highlighter_active`, `node`, `captures` and
    `captures_complete`. Captures cover the point over half-open byte ranges
    (`range.start_row/start_col/end_row/end_col`, start inclusive and end
    exclusive, `coordinate_system` `zero_based_row_and_utf8_byte_column`),
    including multi-line ancestors and recursive injections, and keep
    same-name captures with different ranges. Without a verifiable parser
    `captures` is empty and `basis`/warnings state the reason rather than
    claiming no match. Language availability (`parsers`) still uses
    `vim.treesitter.language.inspect` without creating a parser
  - Side effects: none; no parser is created or installed on a live
    instance (only experiment instances may create and parse)

- **`debug_inspect_highlight`**: Explain what highlights a position
  - Parameters: `connection_id`, `buffer`, `row`, `col` (byte column)
  - Returns: syntax groups, treesitter capture layers covering the point
    (same half-open byte `range`, `language`, `capture` and `priority` as
    `debug_inspect_treesitter`), semantic tokens, extmarks with namespace
    and priority, highlight definitions with links, per-window differences,
    and the final layer when one clearly wins. `data.treesitter` and
    `data.parser_attached` / `data.highlighter_active` separate probe
    availability, parser attachment and highlight activation; when no
    existing parser is verifiable the treesitter summary has
    `available: false` and `parser_attached` true or null with basis, never
    a fabricated absence
  - Side effects: none. Out-of-range positions are refused

### Temporary observation

- **`debug_trace`**: Record autocommand events for a limited time
  - Parameters: `connection_id`, `action` (`start`, `get`, `stop`, `clear`),
    `trace_id`, `events` (at most 64 valid Neovim events), `buffer`,
    `user_pattern`, `duration_ms` (default 30000, maximum 120000),
    `retention_ms` (default 60000, maximum 120000), `capacity` (default 500,
    maximum 2000), `after`, `limit`, `cursor`
  - Returns: the trace handle and ordered events with sequence number and
    time, plus the number of dropped events
  - Notes: records events that fired, never how often a registered callback
    ran. Unknown event names are refused. Event payload text is truncated
    per event. `stop` freezes the record and starts an independent
    retention timer (`retention_ms`); the frozen record stays readable until
    that timer expires, then is released on the target and in the session.
    A trace that reaches its duration without `stop` removes its listeners
    and data. `stop` claims success only when the target confirms
    `stopped: true`; if the target record is already gone (natural expiry,
    retention end or clear), the trace is marked `expired` with a warning
    explaining why and is not reported as stopped. `clear` reports target
    failures instead of pretending success.
    Disconnecting or replacing a connection clears the traces of every
    session that shares it. A handle stops working after the connection is
    replaced or disconnected

- **`debug_snapshot`**: Capture and compare configuration state
  - Parameters: `action` (`create`, `list`, `diff`, `delete`),
    `connection_id`, `snapshot_id`, `other_snapshot_id`, `sections`, `label`,
    `buffer`
  - Sections: `options`, `keymaps`, `commands`, `autocmds`, `plugins`,
    `modules`, `runtimepath`, `lsp`, `highlights`
  - Returns: snapshot metadata with both `collection_started_at` and
    `collected_at`, or per-section `added`, `removed`, `changed` and
    `uncomparable` entries
  - Notes: snapshots live in session memory (15 minutes idle expiry,
    16 MiB per session; the byte budget includes labels and every retained
    field, not only sections) and stay comparable after the connection is
    gone. Entries are paired by file path, scope and identity; unnamed
    buffers and truncated sections are listed as `uncomparable` instead of
    as changes. Expired snapshots, expired traces and closed experiment
    records have final deletion deadlines so long-lived sessions reclaim
    their memory. Snapshot `delete` is idempotent: `deleted` is `true` on the
    first removal and `false` on a repeat delete; other snapshots are
    unaffected

### Isolated experiments

- **`debug_sandbox`**: Manage isolated Neovim instances and run steps
  - Parameters: `action` (`plan`, `create`, `list`, `destroy`, `run`,
    `compare`, `reload`, `observe_terminal`, `capture`, `read_image`,
    `export_recording`, `read_media`, `recover`, `resize`, `input`,
    `list_orphans`, `cleanup_orphan`), `experiment_id`,
    `other_experiment_id`, `candidate_id`, `cleanup_digest`,
    `confirm_cleanup`, `mode` (`clean`, `minimal`, `user_config`, `custom`,
    `bisect`), `config_path`, `plugin_dirs`, `files`, `plugins`, `label`,
    `confirm_trusted`, `trust_digest`, `steps`, `timeout_ms`,
    `seed_data_from`, `data_dirs`, `allow_network`, `startup_timeout_ms`,
    `ttl_ms`, `plugin_source`, `module_prefixes`, `setup`, `managed`,
    `ui_backend` (`temporary` default, `persistent`, `agent_tty`), `rows`
    (default 24, maximum 200), `cols` (default 80, maximum 500), `terminal` (removed
    legacy field, rejected), `image_id`, `artifact_id`, `capture_on_failure`,
    `control_key`, `keys`, `key_mode`, `idle_ms`, `cursor`, `limit`, `compact`
  - Returns: the plan with entry points, risks, `trust_digest`,
    `requires_confirmation`, `data_sources`, `network_allowed`,
    `network_boundary`, `isolation_not_guaranteed`, plugin inventory
    (`detected`, `missing`, `source_dirs`, `warnings`, `conflicts`) and
    timing settings; the experiment handle with its own `pid`,
    `private_root`, `network_allowed`, `isolation_not_guaranteed` and
    `ttl_ms`; step results, reload results or the cleanup report; `list`
    entries include `status`, `ttl_ms`, `remaining_ms`, `expired` and
    `reclaimed`
  - Notes:
    - Each instance gets a private directory, XDG directories and RPC
      socket, so it never appears in `get_targets`. `user_config`, `custom`
      and `bisect` run caller-supplied configuration; clean and minimal need
      confirmation when `seed_data_from` or `data_dirs` is set. A required
      `create` needs `confirm_trusted: true` and `trust_digest` equal to the
      digest recomputed by the server. A missing or mismatched digest returns
      `error_type: "confirmation_required"` with the new plan and creates no
      process, experiment or background task. The digest binds the resolved
      inputs (mode, entry, paths, order, dependencies, data sources,
      copy/link, network and timing) but does not prove the user read the
      plan and does not freeze file contents at a path.
      Plugin names are validated as single safe path components and
      rejected if duplicated; copied destinations are server-generated and
      verified to stay inside the private directory. Runtime paths reach
      Neovim as a structured environment list, never interpolated into an
      Ex command.
    - **Managed experiments**: `managed` ({target, config, name, trigger,
      modules}) requires `mode: "custom"` (or omitted) and loads the target
      project declared in `nvim-pilot.toml` through the bundled Cockpit
      runtime, with trigger values agent or editor. Plans include the redacted
      `managed` section (resource identity kind/version/digest, `target_ref`,
      `source_mode` copy/link, entry, modules, trigger, tests,
      `config_digest`, `capabilities` and preflight errors). Managed creation
      requires Neovim 0.13.0 or newer and rxlua (`rx.lua` 0.0.3) in the
      runtime `.lux` tree; missing requirements fail creation without starting
      the child while ordinary experiments remain available. A successful
      create reports the redacted target identifier, source mode and
      capabilities; linked targets are not isolated from host edits. Create
      failures, TTL expiry and destroy shut the Cockpit down and reclaim the
      process and private directory.
    - **Data fidelity**: `user_config` and `custom` can load host plugins
      without the network. `seed_data_from` copies a host XDG data
      directory (containing `lazy/` and `lazy-lock.json`) into the private
      XDG data directory; changes never write back. `data_dirs` adds host
      data directories to the runtimepath in place; they are not read-only,
      edits are visible and `isolation_not_guaranteed: true` is set. Paths
      are resolved once per plan and reused for the launch; if a resolved
      path changes, the new plan has a different digest. Without either, the plan warns
      that plugins may be missing. Missing plugins declared in
      `lazy-lock.json` are reported by name. Lock files are read from the
      config directory, seed and data directories in supported layouts even
      when `lazy/` is absent, aggregated across sources, and compared with
      plugin directories actually mounted or copied (including direct plugin
      directories and explicit bisect plugin names). Directories are
      deduplicated by canonical path; same-name conflicts and malformed or
      unreadable lock files are reported in `warnings`/`conflicts` and the
      plan risks. A missing name means not found in this sandbox, not that
      the host lacks it.
    - **Network**: disabled by default (`allow_network: false`). The
      boundary sets `http_proxy`, `https_proxy`, `all_proxy`, `no_proxy`
      and `GIT_*` variables to an unreachable address; `allow_network: true`
      inherits the host environment. It is best-effort and is not a
      security boundary. `network_allowed` and `network_boundary` are
      reported in the plan and create result.
    - **Ownership and restart recovery**: each sandbox root under the private
      parent `$TMPDIR/nmcp-<uid>` carries an ownership record written before
      launch and completed with the child identity after spawn (format
      version, random id, session, process identities, timestamps; no
      config/token/trust digest). After a restart, `action: "list_orphans"`
      is read-only and reports leftover candidates with reasons (live
      service/child, reused PID, unknown platform identity, corrupt/unknown
      record, missing record, symlink, mount crossing, incomplete record).
      Reclaimable candidates get a short-lived session-bound
      `cleanup_digest`; `action: "cleanup_orphan"` requires
      `confirm_cleanup: true`, `candidate_id` and that digest, re-verifies
      identity/record/process/mount under an exclusive lock, deletes via
      opened directory handles without following links, reports per-item
      results, and never kills processes. Repeated or concurrent cleanups
      have no extra effect; changed objects and permission failures are
      refused and remain retryable after a fresh listing. Old directories
      without records are left for manual inspection.
    - **Timeouts and lifetime**: start-up has an independent deadline:
      `startup_timeout_ms` defaults to `60000` ms and is capped at `180000`
      ms; a failure reports `stage`, `log_tail`, `cleanup`, `pid` and
      `residual_pid`. `ttl_ms` defaults to `900000` ms (15 minutes); every
      successful call renews the sandbox, `list` reports `remaining_ms`,
      and an idle sandbox is reclaimed as `expired` with
      `reclaimed: true`. A running tool call is never reclaimed mid-call.
    - **Loading modes**: `custom` mode `config_path` is optional; without it
      a generated minimal entry loads only the declared plugins.
      `plugin_source` is `copy` (default, isolated copy) or `link` (the
      original directory is added to `runtimepath`; edits are visible
      immediately and the plan marks `isolation_not_guaranteed: true` with
      `隔离不成立`). `plugin_dirs` must be non-empty in `custom` mode.
    - **Reload**: `action: "reload"` or a `reload` step clears modules from
      `package.loaded`, re-executes `plugin/` and `after/plugin/` scripts,
      and optionally calls `setup` once with explicit arguments. The result
      has `reloaded` (cleared modules and re-executed scripts), `skipped`
      (missing directories, unmatched `module_prefixes`, setup not
      requested), `errors` (per-script errors, without aborting the rest),
      `scripts_executed`, `setup_applied` and `warnings`. Script execution
      does not prove setup took effect: global load guards may still be set;
      do not bulk-delete user globals — use an explicit setup call or rebuild
      the instance. `setup` is never replayed implicitly. Reload addresses
      the loaded module cache, not source visibility or residual side
      effects: `link` mode exposes source edits immediately while `copy`
      mode needs a fresh experiment, and old autocommands, mappings, timers,
      scheduled callbacks and buffers can survive. Use a clean restart (a new
      experiment) after a failed module load, a newly added dependency, or
      when setup must rerun from clean globals; `require` returns cached
      values until reload or restart. Observe expected asynchronous changes
      with a fresh per-round marker and bounded later reads across
      `vim.schedule`/`on_lines`, reporting the last observed value on timeout
      and cleaning up listeners and temporary buffers. A `TextChanged`
      timing difference remains unverified until its event order is observed.
    - **UI backends and capabilities**: `ui_backend: "temporary"` keeps the
      legacy one-shot grid sampling for `screen`. `persistent` subscribes to
      redraw before attaching, attaches once at create, keeps an ordered
      bounded frame history across calls, and supports explicit resize plus
      native grid/float/mode/cursor/color assertions and screen
      subscriptions. `agent_tty` is optional and uses the separately installed
      released `agent-tty` CLI through fixed subcommands and JSON envelopes;
      plan/create probe its version, protocol, runtime and doctor capabilities
      and report `capabilities.availability` (`core`, `text`, `wait`, `input`,
      `resize`, `recover`, `screenshot`, `recording`) with missing reasons.
      Missing CLI/renderer/media is never replaced by another backend. A
      missing or incompatible CLI includes `failure.code` and a structured
      `remediation` (`command`, `package`, prerequisites,
      `requires_user_confirmation`, `automatic_install: false`), and a refused
      create returns `failure_code` plus the same `remediation`; the server
      never runs the install command. It
      always requires `confirm_trusted: true` and matching `trust_digest`
      (bound to backend, CLI/protocol version, runtime, renderer set,
      availability and media scope), even in clean mode; changing the CLI
      version between plan and create invalidates the digest. Its private
      home/session ownership is recorded before creation, the RPC instance is
      verified by private socket argv and session status, and the agent-tty
      host PID is never used as the Neovim PID. Removed legacy backends
      (`pty`, `kitty`, `desktop`, `real_terminal`), the old `terminal`
      selection field and old `terminal_input`/`terminal_resize` action names
      are rejected before side effects with migration hints.
    - **Frames, history and waits**: frame references bind the MCP session,
      experiment, target generation and monotonic sequence. Each history
      keeps at most 32 frames or 16 MiB (oldest evicted first); current frames
      over 500x200 or over budget fail explicitly. Queue overflow or an
      invalid primary-grid delta invalidates the generation and requires
      reattach plus a fresh baseline; stale or evicted references never
      silently resolve to the latest frame. Text results use a 256 KiB
      default budget with fixed-frame pagination (`cursor`, `limit`,
      `max_bytes`) on a requested `frame_id`. Text waits check every complete
      frame in order, check the current frame first, and report timeout with
      the condition and last trusted frame summary; next-refresh allows
      identical content, changed requires a visible difference after the
      baseline, and idle resets on every refresh. `agent_tty` provides
      numbered snapshots on demand (`sampled: true`, `continuous: false`); a
      newer snapshot sequence is required for next-refresh, stale sequences
      are rejected, and no continuous screen subscription is declared.
    - **Semantic locators and failure context**: `query`, `wait`, `assert` and
      `keys` steps accept a read-only `locator` (window, buffer, filetype,
      float, relative, anchor, float_title, bufname_contains, focused, mode).
      Zero matches wait within the remaining step deadline; multiple matches
      return `locator_ambiguous` candidates; invalid handles return
      `stale_window_handle`; focus/mode mismatches return explicit evidence.
      `keys` verifies target/focus before input and sends nothing on locator
      failure. Explicit `normal`/`insert` modes remain Neovim editor
      operations; terminal key input uses `input`. Failed runs include
      `failure_context` with authorized relative source locations and bounded
      snippets, Lua messages, explicit event gaps and only explicitly supplied
      relation ids; outside paths are omitted and gaps never infer causality.
    - **Terminal evidence (agent_tty)**: independent actions
      `observe_terminal`, `input`, `resize`, `recover`, `capture`,
      `export_recording` and `read_media` use the owned external session
      outside the run lock. Literal text and key tokens are sent once through
      serialized CLI calls; an uncertain acknowledgement reports accepted
      bytes, `uncertain` and `auto_retry: false` without replay. `recover`
      sends one whitelisted control key (`enter`, `ctrl-c`, `ctrl-d`,
      `escape`, `tab`). `resize` reads a post-resize snapshot and compares it
      with RPC-confirmed screen text; a mismatch returns both evidences,
      `visual_issue` and makes visual assertions fail with
      `visual_evidence_incomplete` (no automatic redraw key). `capture`
      validates an exported PNG into the bounded session image store;
      `export_recording` validates a bounded WebM container (DocType, video
      track and media cluster) into an expiring session media reference (with
      source sequence range and no inferred video timestamps); `read_image` and `read_media` are owner-session only, with
      corrupt, symlinked, escaped and expired artifacts rejected. A run with
      `capture_on_failure: true` attempts a best-effort screenshot after a
      failure: failure becomes an `evidence_gap` warning while the original
      assertion result/verdict stays unchanged.
    - **Steps**: `open` accepts only files inside the experiment's private
      directory. `destroy` asks the instance to quit, kills and reaps it if
      needed, then removes the private directory and its session images. The
      nvim-pilot plugin does not start its server inside an experiment.

- **`debug_run_tests`**: Run a test suite in a separate child process
  - Parameters: `experiment_id`, `runner` (`auto` default, `plenary`,
    `mini`, `lua`), `file`, `timeout_ms` (default `120000` ms, maximum
    `600000` ms), `cursor`, `limit` (default `50`, maximum `200`)
  - Returns: structured `counts` (`pass`, `fail`, `error`, `skip`,
    `total`), `failure_names`, `failures` entries with `name` and bounded
    `output` snippets, `exit_code`, `timed_out`, `parsed`, `report_path`
    (complete report stored in the sandbox private directory), `status`,
    and paging via `page.cursor`, `page.returned`, `page.total`,
    `page.next_cursor`; the whole response is bounded to 64 KiB while the
    complete report preserves every failure name and output
  - Notes: runs `nvim --headless` with `sandbox.test_args` (XDG environment
    and runtimepath). `plenary` calls `require('plenary.busted').run` in that
    same process (requires `lua/plenary/busted.lua` on runtimepath; statuses
    include `passed`/`failed`/`timeout`/`empty`/`incomplete`/`unparsed`/`error`);
    `mini` requires `lua/mini/test.lua`; `lua` has no
    runner dependency and uses the contract "first stdout line is a JSON
    object with `pass`/`fail`/`error`/`skip` and optional `failures`".
    `auto` selects from the file content. Results come from the process
    exit code and output; a non-zero exit with output reporting no failures
    is conservatively marked failed (`process_exit`). On timeout, completed
    cases are kept. A missing runner returns `error_type:
    "runner_missing"` and never "0 passed"; a `mini` source outside the
    reviewed finite map (`v0.18.0` and the older `4038466` copy) returns
    `error_type: "runner_invalid"` before execution. The child loads a
    private snapshot of the verified bytes and rejects runtimepath shadowing
    or a post-check replacement.

- **`debug_trace_record`**: Explicitly authorize and drive an offline trace
  recording for one experiment
  - Parameters: `action` (`plan`, `start`, `status`, `stop`, `revoke`),
    `experiment_id`, `plan_id`, `trust_digest`, `confirm_trusted`,
    `recording_id`, `include_text_frames`, `include_media`, `ttl_ms`,
    `max_bytes`, `max_events`, `trials`, `reason`
  - Returns: `plan` returns the reviewed scope, budgets, `plan_id` and
    `trust_digest`; `start` requires `confirm_trusted=true` plus the matching
    digest and attaches recording at step boundaries; `status` reports counts,
    gaps and package state; `stop` validates and atomically writes a private
    trace archive returning `package_id`, `package_path`, `sha256`, integrity
    and gaps; `revoke` clears unpublished data and prevents publishing.
  - Notes: recording never changes step verdicts or results. Only authorized
    metadata, assertions, sampled frames, Lua messages and optional approved
    media are stored; raw variable values are replaced by summaries and
    absolute host paths are sanitized, so no variable values or host paths are
    recorded. Output
    paths are server-selected. Exported archives are validated and viewed
    offline with `nvim-pilot trace validate|export|compare`; exported copies
    cannot be withdrawn after sharing.

- **`debug_reproduce_issue`**: Replay steps and compare before and after
  - Parameters: `experiment_id`, `steps`, `draft`, `snapshot_sections`,
    `timeout_ms`
  - Returns: step results with messages, the verdict, and the snapshot
    difference between before and after (bounded to 64 KiB)
  - Notes: the first step that fails, times out or errors ends the run.
    Steps can run arbitrary Lua (`lua`, `wait`, `assert.lua`) and Ex
    commands (`command`) inside the experiment instance with the current
    user's permissions and side effects; only use steps you trust. When a
    `draft` confirmation object is supplied (`session_id`, `draft_hash`,
    `config_digest`, `confirm: true`), the server requires explicit
    confirmation, re-verifies the executing experiment's confirmed plan
    digest, re-checks the owning capture session's read authorization at
    validation and again at execution admission after all asynchronous
    preparation (an expired read window, revoked or cleared session rejects
    with `authorization_expired`/`session_closed`/`draft_invalidated`), rejects
    evicted/mismatched steps (`draft_changed`) and refuses drafts with gaps
    (`draft_gaps_blocked`) before running any step; legacy
    requests that omit `draft` keep the original validation and response
    shape. The response includes a `draft` verification block only when a
    draft was supplied; a run that times out still reports the failed step
    index/status and never replays uncertain input

- **`debug_reduce_repro`**: Minimize a stable failure and generate an offline
  mini.test regression
  - Parameters: `action` (`plan`, `start`, `status`, `cancel`, `export`),
    `source` (recording or independent), `session_id`, `draft_hash`,
    `steps`, `control_steps`, `experiment_id`, `spec`, `policy` (`groups`,
    `locked_steps`, `depends_on`), `budget` (`max_launches` default 120,
    `max_total_ms` default 300000, `step_timeout_ms` default 10000),
    `plan_id`, `plan_digest`, `confirm`, `config_digest`, `confirm_trusted`,
    `trust_digest`, `job_id`, `project_root`, `output_dir`, `write`,
    `test_name`, `plugin_module`, `extra_tests`
  - Returns for `plan`: server-side `plan_id`/`plan_digest`, `draft_hash`
    (recording source), `config_digest` (executing experiment `trust_digest`),
    `input_digest`, `locked_steps`, `allowed_groups`, normalized budget and
    output preview; planning is read-only and no sandbox starts. `start`
    requires `confirm: true` with both plan identifiers, re-verifies the
    confirmed configuration/dependencies/draft and returns a `job_id`
    (`duplicate_start: true` with the original id for repeated starts);
    changed steps, policy, budget, configuration content or draft return
    `confirmation_required`/`configuration_changed`/`draft_changed`.
  - Trial semantics: each trial uses a fresh sandbox and private XDG. Baseline
    must reproduce the frozen signature 3/3 and a supplied control must pass
    3/3. Only two fresh trials with the identical signature remove a group;
    different assertions, locations, actual values or exceptions are `other`,
    unrelated timeouts/invalid plans are `invalid`, startup/policy failures are
    `blocked`, and mixed results mark the job `flaky`. Locked observation steps
    and dependency edges (including `step:N` frame references) are never
    deleted; frame references are remapped when earlier steps are removed.
    Deletion is reported per group for 1-minimality under the declared groups
    (not a global shortest claim), and the final sequence is re-verified 3/3.
    Steps that invoke shells, network tools, external writes or hardware are
    rejected at planning with `rejected_side_effect` before any launch.
  - Lifecycle and export: `status`/`cancel`/`export` are bound to the creating
    MCP session and reject other sessions with `job_not_found`. Budgets are
    charged per real launch (including failed launches) and by wall time;
    exhaustion returns `budget_exhausted` with partial records and unfinished
    groups; cancellation is idempotent and reaps children/snapshots. `export`
    previews a redacted patch and a versioned v1 record (`record`) by default;
    `write: true` requires `project_root` and an `output_dir` inside it,
    preserves existing entry files, refuses symlink escapes, is idempotent for
    identical output and returns `write_conflict` with the patch/conflict paths
    instead of overwriting user edits. Generated files use project-relative
    paths and run offline via `nvim --headless -u NONE -i NONE -n -l
    tests/run_regression.lua` (exit 0 pass, 1 expected assertion failure,
    3 blocked environment, 4 invalid test input).

- **`debug_session`**: Consent-gated live capture session for transient editor
  faults
  - Parameters: `action` (`start`, `status`, `stop`, `clear`, `wait`, `mark`,
    `read`, `draft`), `connection_id` or `target`, `capture` (`events`, `errors`
    and explicit optional scopes `ui`, `keys`, `calls`, `variables`),
    `duration_ms` (default `120000`, maximum `300000`),
    `approval_timeout_ms`, `session_id`, `filters`, `cursor`, `around_event`,
    `limit`, `after`, `until`, `timeout_ms`, `label`, `from_seq`, `to_seq`
  - Returns for `start`: a recording `session_id`, `handle_id`, target
    connection/generation/identity, granted `scopes`, capture/authorization
    deadlines, target `capabilities`, a maximum `60000` ms read-only window
    (`read_grace_ms`) after a normal stop, and cleanup status. The target
    plugin (`lua/nvim-pilot/ui.lua`) atomically reserves one capture owner before
    the local confirmation prompt; a second owner gets `capture_busy`, and
    ambiguous targets are refused before any reservation. Denial, timeout,
    missing or older plugin (`plugin_incompatible`), unmatched confirmation
    fields and collector activation failure release the reservation and leave
    no half-created session. Capture protocol 3 (or an explicit
    `filtered_errors` capability) is required before reservation. Activation
    receipts must confirm the owner, installed collector handle and all
    requested scopes; missing, thrown, partial or nil collector starts return
    `collector_install_failed` or `collector_invalid_receipt` and roll back
    owned listeners, and an absent target queue is reported as a coverage gap
    instead of an empty timeline. Only implemented capabilities are published;
    unsupported scopes return `unsupported_capability`.
  - `stop` is idempotent, releases target collectors and the dedicated channel,
    and freezes the already collected copy for at most the remaining
    authorization lifetime capped at 60 seconds; cleanup is reported as
    `confirmed`, `pending` or `failed`, and only a target receipt or verified
    absence is `confirmed`. `clear` is irreversible. `status` reports the
    state, deadlines, cleanup evidence and reason. `mark` inserts an Agent
    marker (origin `agent`) into the Rust timeline; the target command
    `:NvimPilotDebugMark` inserts a local marker (origin `local`) into the target
    queue, distinguished by origin. `wait` waits after `after` for `until`
    rules (marker, error, hit or any; default marker and error) for
    `timeout_ms` (default `30000`, maximum `120000`, capped by the session
    remaining lifetime); a timeout returns `matched: false`, `timed_out: true`
    and the last cursor without stopping collection. `read` returns a summary
    and `events` from `cursor` or `around_event` with `limit` (default `50`,
    maximum `100`, also bounded to `64 KiB`); the Rust timeline retains at most
    `2000` entries or `4 MiB` and evicts the oldest entries, invalidating
    cursors that would skip evicted data (`evicted` with available range).
    Cursors are bound to the session, read filter and query upper bound, so
    appending events does not move an earlier page; `next_cursor` advances or
    `around_event` selects bounded context. A normal stop leaves the frozen
    copy readable until its read deadline; revocation, expiry, disconnect or
    clearing refuses reads. Revocation, authorization
    expiry, disconnect, MCP session destruction or a replaced connection
    generation immediately refuse reads and clear cached data. Local commands
    `:NvimPilotDebugStatus`, `:NvimPilotDebugStop` and `:NvimPilotDebugRevoke` show,
    stop or revoke the active capture on the target. A local stop after the MCP
    client is gone starts an independent target retention timer and destroys
    the temporary queue by the read deadline; a stopped or expired session keeps
    its monitor alive until the read window ends, then clears events, frames,
    stack hits and drafts without requiring another request. Default error
    evidence keeps only error code/class, safe file/line positions and counts;
    message bodies (search terms, commands, exception text) are redacted before
    entering the target queue and are rejected or stripped again on the Rust
    side. Nested sensitive keys are removed at every depth and variable reads
    are limited per frame to authorized real files. The authorization is not
    a sandbox and does not change the target's Lua execution boundary; a
    session handle is private to the MCP session that created it. On a P0
    target/plugin this tool records visible events, errors, approved shortcut
    actions, local and Agent markers and opted-in UI frames; it does not
    identify a Lua callback as the caller and reports the caller as `unknown`.
    When the server and target plugin publish the P1 capabilities, explicitly
    requesting `calls` records scoped `call_enter`/`call_return` events for the
    authorized files/roots with source identity, `call_incomplete` outcomes
    for exceptions/tail calls, `hook_conflict`/`hook_replaced` coverage limits
    and `jit.flush` evidence; explicitly requesting `variables` enables
    non-blocking `debug_breakpoint` hits and frozen `debug_stack` reads under
    the authorized file/root and variable-name allowlist. Unsupported or older
    combinations report `unsupported_capability` or `plugin_incompatible`
    instead of simulating attribution or pausing the working editor;
    interactive pause remains P2 research. `draft`
    converts a bounded `from_seq`/`to_seq` range of a readable session into
    reviewable replay `steps`: selected allowlisted normal-mode key events
    become `keys` steps, trusted `REGRESSION:` UI marker lines from bounded
    frames captured for that range become a conditional `screen_wait` plus
    candidate `screen_assert`, intervals never become fixed sleeps, and error
    log text is never converted into commands. `ui_evidence` lists the frame
    ids and receive anchors used; later screens are never borrowed for earlier
    ranges, and frame copies remain readable in the frozen copy after a normal
    stop until the read deadline. The result includes `draft_hash` (covering
    steps, evidence ids and gaps), `step_events` mapping steps to receive
    sequences/frame ids, `gaps`, `required_confirmations`, `auto_executable`
    and `capture_config_digest`; missing, evicted, target-queue-overflow,
    unresolved or non-replayable evidence becomes an explicit gap that blocks
    automatic execution. Pass the
    returned steps and hash with the experiment's confirmed plan trust digest
    as `draft.config_digest` to `debug_reproduce_issue`

- **`debug_breakpoint`**: Manage non-blocking Lua line breakpoints for a live
  capture session with the `variables` scope
  - Parameters: `action` (`set`, `list`, `remove`, `clear`), `session_id`,
    `file`, `line`, `fields`, `max_hits` (default 1, maximum 5),
    `breakpoint_id`
  - Returns for `set`: the `breakpoint_id`, `state` (`pending` until the target
    binds the source path, then `bound`), canonical and raw path, target
    `line`, authorized `fields`, `max_hits`, hit count, source fingerprint and
    hook state. The session must have been started with explicit `variables`
    files/roots and variable names; requesting an unauthorized or sensitive
    field fails with `unauthorized_variable` or `denied_variable`.
  - Notes: path outside scope (`path_outside_scope`) is decided against
    canonical real paths; symlinks escaping an approved root, same-prefix
    sibling directories and unresolvable paths are rejected, while explicitly
    authorized aliases resolve normally. Missing file (`source_missing`), line
    bound (`line_out_of_range`), blank/comment/declaration lines
    (`non_executable_line`), file changes (`source_changed`) and an
    existing/replaced hook (`hook_conflict`) are distinct errors. A bound file
    modified and reloaded marks the hit `source_changed`/`valid: false`,
    removes the breakpoint and makes `debug_stack` refuse that hit even before
    `list` runs. A hit copies at most 16 frames, 3 value levels, 128 values,
    32 KiB and 256-byte strings without invoking metamethods, then execution
    continues immediately; only authorized frames and variable names are read
    and nested denied keys are stripped before copying. Each hit emits a
    timeline `hit` event with a `hit_id`; the final allowed hit removes the
    breakpoint from the hook map. Only 16 hit snapshots are retained; older
    ids return `hit_evicted`. Listing reports source changes and removes those
    breakpoints rather than returning stale data.

- **`debug_stack`**: Read frozen frames, scopes or variable copies for a
  breakpoint hit
  - Parameters: `action` (`frames`, `scopes`, `variables`), `session_id`,
    `hit_id`, `frame_id`, `ref`, `cursor`
  - Returns for `frames`: hit metadata and bounded frame summaries with their
    scope references and page information. `scopes` requires a `frame_id` from
    the hit and returns the `locals`/`upvalues` refs with counts. `variables`
    requires `frame_id` and `ref` returned by `scopes` and returns raw copies
    with kind, truncation, cycle/repeated-reference markers, limits and page
    cursor.
  - Notes: all reads are bound to the session, hit id, frame id and scope
    ref; a ref from another frame or hit fails with `invalid_ref`, an unknown
    frame fails with `invalid_frame`, and evicted/unknown hits fail with
    `hit_evicted`/`invalid_hit`. Frames outside the authorized real files keep
    only safe location metadata and a `restricted_reason` with zero locals and
    upvalues; nested fields matching the sensitive deny list are removed at
    every depth before any copy or reference is created, and the server
    re-applies frame and field filtering to the returned snapshot. A
    modified-and-reloaded source returns `source_changed` and discards the
    affected hit. Values are copies taken during the hit and
    never evaluate expressions or invoke `__index`, `__pairs`, `__tostring` or
    other metamethods. Reduce this interface to a reviewable fix in a copied
    sandbox; this tool does not pause or evaluate code in the working
    instance.

- **`debug_ui`**: Authorized observation, waiting, assertions and input on a
  working Neovim instance
  - Parameters: `action` (`request`, `attach`, `observe`, `wait`, `diff`,
    `assert`, `input`, `detach`, `revoke`, `list`), `connection_id` or
    `target`, `handle_id`, `permissions` (`observe` and/or `input`),
    `observe`, `input`, `ttl_ms` (default `300000`, no implicit renewal),
    `approval_timeout_ms`, `keys`, `mode`, `frame_id`, `cursor`, `limit`,
    `max_bytes`, `condition`, `text`, `since`, `timeout_ms`, `idle_ms`,
    `base`, `target_frame`, `path`, `op`, `value`, `text`, `line`, `col`,
    `cursor_row`, `cursor_col`, `float_path`, `float_visible`, `window`,
    `count`, `relative`, `anchor`, `row`, `width`, `height`, `border`,
    `message`, `query`
  - Returns for `request`: the `handle_id`, target connection/generation,
    permissions, expiry and capabilities; the grant is created only after an
    explicit local confirmation in the target through the `nvim-pilot.ui` Lua
    plugin binds one-time challenge, nonce, target PID/servername, MCP
    session, connection generation and permission set. Caller-supplied
    approval fields are ignored; ambiguous targets, missing plugin, denied or
    cancelled prompt, timeout or any mismatched confirmation field return an
    explicit error and attach nothing. `attach` preserves the target's
    existing UI size and only opens a dedicated RPC channel and UI; `observe`,
    `wait`, `diff`, `assert` return frame evidence; `input` requires the
    explicit input permission, is serialized and rechecked immediately before
    each send, and never automatically retries an uncertain outcome;
    `detach` and `revoke` release only this server's own UI and close its
    dedicated channel while preserving the working process, buffers, window
    size and original UI. Local plugin revocation, expiry, disconnect or a
    reconnect that changes the target generation immediately invalidate the
    handle and wake blocked waits. The working instance's Lua execution
    boundary is unchanged and this authorization is not a sandbox.
  - Notes: plugin path `lua/nvim-pilot/ui.lua`; when the target does not have the
    plugin installed the request is refused with `plugin_missing`. A handle
    is private to the MCP session that created it.

- **`debug_check_health`**: Run `:checkhealth` for one component or an
  aggregated health summary
  - Parameters: `experiment_id` (or legacy `mode` and `config_path`),
    `component` (legacy single-component branch), `summary` (true selects
    the summary branch), `components` (non-empty list for summary mode),
    `timeout_ms`
  - Returns: legacy mode returns the report with `status` `checked`,
    `component_missing` or `check_failed`. Summary mode requires
    `experiment_id` and returns `status`/`healthy`/`all_healthy`/`complete`,
    `summary`, per-component results with `source`, `reason`,
    `original_status`, `errors`, `warnings`, `report`, truncation counts and
    diagnostics, startup messages, `plugins.lazy_nvim` status
    (`not_installed`, `deferred`, `loaded`, `error`), merged diagnostics
    preserving original severity, source provenance and duplicate `count`,
    plus warnings/budget. Timeout, collection error, missing component and
    actual report errors stay distinct; a component failure does not hide
    another component's results. `component` mixed with `summary` or
    `components`, an empty summary component list, or a summary without
    `experiment_id` is rejected before any child process starts.
  - Notes: runs in a separate child process. Passing an experiment requires
    that its confirmed configuration digest still matches the executed
    configuration; otherwise `confirmation_required` asks to create or
    recreate the experiment (`suggested_action: "recreate_experiment"`).
    A direct call without an experiment requires a confirmed experiment

- **`debug_profile`**: Measure start-up, callback and Lua cost
  - Parameters: `experiment_id`, `measures` (`startup`, `callbacks`, `lua`),
    `samples` (default 3, valid range 1–10; explicit out-of-range values are
    rejected before any instance starts), `steps`, `timeout_ms`
  - Returns: cold and warm start-up samples with median, per-event callback
    counts and times (keyed by registration ID, actual fired event and
    definition), per-plugin callback and start-up attribution
    (`callbacks_by_plugin`, `startup.by_plugin`, with unmatched entries kept
    as `unknown`; startup attribution matches source paths against copied or
    linked plugin roots by path components and longest prefix, uses the third
    column as self time on three-column sourced lines, excludes unparsable
    lines from the self-time total and reports `self_total_ms`), Lua heap
    before and after, `warnings`, and what was not covered
  - Notes: only experiment instances are instrumented; a live instance is
    never wrapped. The experiment must still match its confirmed plan digest,
    otherwise create it again. If the warm seed cannot be saved, later samples are
    labeled `cold` and a warning is reported

- **`debug_bisect_plugins`**: Narrow a stable failure to a plugin set
  - Parameters: `action` (`start`, `status`, `cancel`), `experiment_id`,
    `bisect_id`, `plugins`, `steps` (must contain an `assert`), `budget`
    (default 32, valid range 4–512; explicit out-of-range values are rejected
    before starting a job or instance), `timeout_ms`, `confirm_trusted`,
    `trust_digest` (both
    required when the configuration differs from the confirmed experiment;
    a changed plugin list returns the full new plan first)
  - Returns: a verified local minimum with single-plugin results and the
    trial log, or an explicit reason why the result is undecided
  - Notes: an invalid plan is a parameter error and cannot be bypassed by
    `confirm_trusted`. A confirmed bisect plan authorizes only that search
    and its plugin subsets. Every trial runs in a fresh instance. Plugin load errors make a
    trial `invalid`; a failure on a different assertion than the baseline
    is not accepted as the same fault, and an unstable failure identity is
    reported as `inconclusive`. Configurations that cannot be filtered
    into plugin trials (`custom` and `user_config` load their configuration
    as a whole) are reported as `inconclusive` with that reason instead of
    being silently simplified; start from `bisect` mode with an explicit
    plugin list, or verify a `clean`/`minimal` experiment plus explicit
    plugins separately. Background jobs are cancelled and their sandboxes
    released when the session closes

#### Steps

`steps` is a list of objects with a `type`:

- `open`: open a file from the experiment's private working directory
  (`path`); paths whose canonical location is outside the experiment
  directory are refused
- `lua`: run a Lua chunk; the first returned value is reported (`code`).
  This executes arbitrary code in the experiment with the current user's
  permissions and side effects. An optional `auto_dismiss` boolean requests
  guarded dismissal of a confirmed hit-enter prompt for a directly submitted
  step; it requires a persistent or explicit agent_tty backend, a fresh baseline
  without an existing prompt and appends `action` evidence to the result.
  Recorded capture drafts reject the field with
  `draft_auto_dismiss_forbidden`
- `command`: run an Ex command (`command`). This also executes arbitrary
  commands in the experiment with the current user's permissions and side
  effects. `auto_dismiss` has the same guarded meaning as for `lua` steps
- `trigger`: fire an autocommand event (`event`, `pattern`, `data`)
- `wait`: wait until a Lua expression is truthy (`condition`, `timeout_ms`)
- `reload`: clear plugin modules, re-run `plugin/` and `after/plugin/`
  scripts and optionally call `setup` (`plugin_dirs`, `module_prefixes`,
  `setup`); returns `reloaded`, `skipped` and `errors`. This clears the
  module cache but not source visibility or residual side effects; check
  whether a clean restart is required after failed loads or dependency fixes
- `keys`: simulate input (`keys`, `mode`: `input` default via `nvim_input` or
  serialized agent_tty CLI input, `normal` via `normal!`, `insert` literal
  text); optional `locator` checks target/focus before input; the result
  echoes `mode`, `keys` and `sent`, and an invalid key name fails inside the
  step without input
- `tests`: run the test runner in a separate process (`runner`, `file`,
  `timeout_ms`, `cursor`, `limit`); the result includes counts, failures,
  `report_path`, `page` and timeout/parse flags
- `screen`: take a main-grid text snapshot. In default temporary mode,
  `width` (default 80) and `height` (default 24) attach, wait for a complete
  `flush` within the step deadline (no fixed sleep), detach on every outcome
  and report primary redraw/cleanup errors separately. In persistent mode no
  reattach occurs; optional `width`/`height` perform an explicit UI resize and
  wait for a complete frame of that size before returning; optional
  `frame_id` reads a specific retained frame, and `cursor`/`limit`/`max_bytes`
  page a fixed frame with a 256 KiB default text budget. Returns `frame_id`,
  `seq`, `generation`, `source`, `lines`, raw/size information, zero-based
  `cursor`, `mode`, `page.next_cursor` and legacy grid fields. Wide-character
  continuation cells contribute no space, real spaces are preserved and
  trailing blanks are trimmed only in the compatibility `lines` view.
  Non-composited floating windows are reported by `window`/`floats` probes
  and composed assertions rather than painted into the main grid.
- `screen_wait`: wait for a screen condition (`condition`: `text_present` /
  `text_absent` / `next_refresh` / `changed` / `idle`; optional `text`,
  `since` baseline frame, `timeout_ms`, `idle_ms`). It checks the current
  frame after arming, then every complete frame in order. Matches return
  `matched_frame` evidence; timeout returns condition, elapsed time and the
  last trusted frame summary; dropped frames report `resync_required`;
  cancellation reports `cancelled`. Empty text is a distinct `empty_text`
  error. `changed` accepts an explicit pre-action baseline and compares
  lines/size/cursor/mode; cursor- or mode-only diffs have empty changed lines
  and report those fields separately.
- `screen_diff`: compare `base` and optional `target` frame references
  (`base_frame`/`target_frame` aliases accepted). Readers never advance a
  shared baseline; stale, evicted, cross-experiment and future references
  fail distinctly. Returns changed rows with both `before`/`after` sides
  (`null` for a missing row, `""` for an existing empty row), size/cursor/mode
  before/after/change flags and `text_changed`.
- `screen_assert`: compose assertions over a chosen or current frame and
  current-page float geometry (`frame_id`, `path`, `op`, `value`/`expected`,
  `text`, `condition`, `line`, `col`, zero-based grid coordinates, `mode`,
  `cursor_row`/`cursor_col`/`cursor`, `float_path`, `window`, `count`,
  `relative`, `anchor`, `row`, `width`, `height`, `border`, `query`,
  `message`). Float probes report actual screen/outer rectangles, borders,
  relative placement, z-order occlusion and `visible_text`; occluded lower
  text is not accepted as visible. The probe records frame sequence before
  and after the Lua probe and retries once if frames changed; a still-unstable
  observation fails as `inconsistent_observation`. Failures return the step
  index, frame/window evidence, actual, expected and evidence source, and end
  the run before later edit steps.
- `resize`: explicitly resize a persistent UI or an explicit agent_tty
  session (`width`/`cols`, `height`/`rows`); agent_tty verifies the visual
  snapshot against RPC-confirmed screen text and reports both evidences on
  mismatch.
- `query`: run a read-only probe (`probe`, `params`, optional `locator`); probes include
  `keymap`, `option`, `autocmd`, `command`, `runtime`, `plugin`, `lsp`,
  `treesitter`, `highlight`, `messages`, `environment`, `window`, `floats`,
  `complete`, `extmarks` and `statusline`. `floats` returns current-tabpage
  windows/floats, geometry, visibility and occlusion evidence.
- `assert`: compare a probe result or a Lua expression (`query` or `lua`,
  `path`, `op`, `value`, `message`, optional `locator`)

Assertion operators: `eq`, `ne`, `gt`, `ge`, `lt`, `le`, `contains`,
`truthy`, `falsy`, `exists`.

## Theme Inspection

Read-only theme and color inspection tools answer from one bounded probe and
never move the cursor, create highlight groups, load parsers or run user
expressions. Colors are reported as uppercase `#RRGGBB` with separate terminal
index values; unknown colors keep a reason instead of inventing a value.

- **`theme_inspect_cursor`**: Inspect the active cursor in one call
  - Parameters: `connection_id`
  - Returns the theme name, current window and buffer, cursor character and
    word, a zero-based buffer position, the zero-based screen position when a
    UI is attached (otherwise null with a reason) and the highlight layers,
    link chains and per-attribute color sources at that point. Also returns
    `parser_attached` and `highlighter_active` (and `data.treesitter` summary)
    plus treesitter capture layers with half-open byte `range` covering the
    cursor across root and recursive injected trees. Conflicting equal-
    priority sources keep both candidates and report the color as unknown
  - Side effects: none; the cursor is never moved

- **`theme_get_highlight`**: Resolve highlight group definitions in a batch
  - Parameters: `connection_id`, `names` (array, maximum 256)
  - Returns one record per requested name in request order: raw definition,
    link chain, cycle or depth-limit reason, parsed `#RRGGBB` foreground,
    background and special colors, separate terminal indices and text styles.
    Missing groups, self-references and chains deeper than 16 links are
    explained per item without creating groups
  - Side effects: none

- **`theme_get_palette`**: Enumerate the current global highlight table grouped
  by color
  - Parameters: `connection_id`, optional `cursor` (opaque continuation from
    the previous page), optional `limit` (default 50, maximum 200)
  - Returns RGB colors deduplicated by uppercase `#RRGGBB` and classified by
    usage (`foreground`, `background`, `special`), each with direct groups and
    real link aliases. Same-color independent definitions are listed as direct
    groups, never as link dependencies. Terminal indices are separate
    `cterm_index` entries and are never converted to RGB. Transparent or unset
    backgrounds are flagged with a reason. Entries are sorted by color, usage
    and group name, and oversized records split their reference lists across
    pages with explicit part markers
  - The continuation cursor is bound to the query parameters, connection
    generation and canonical definition digest; a definition or parameter
    change returns `continuation_invalidated` with `reread_required: true`
  - Side effects: none

- **`theme_inspect_region`**: Count colors across a buffer range
  - Parameters: `connection_id`, `window_id`, `start` ({`row`, `col`} zero-based line and UTF-8 byte column, left-closed), `end` ({`row`, `col`} UTF-8 byte column, right-open), optional `cursor`, optional `limit` (default and maximum 512 codepoints per page)
  - Returns a page of at most 512 codepoints counted individually (newlines excluded), with separate foreground and background color totals plus unknown counts and reasons, so known plus unknown equals the sampled codepoint count for each attribute. Adjacent codepoints on the same row with the same resolved attributes and sources merge into continuous ranges. Counts are explicitly labelled as page scope with `complete: false` when a continuation follows; `next_position` and `next_cursor` describe where to continue. Paging checks each page in one probe, and the continuation is rejected with `continuation_invalidated` when the buffer text, window buffer, query parameters or connection generation change. Byte columns inside a multibyte character, reversed ranges and invalid or closed windows are refused, and an empty range returns zero counts
  - Side effects: none

- **`theme_get_screen`**: Read a fixed persistent sandbox frame with colors
  - Parameters: `experiment_id`, optional `frame_id`, optional `region` (`row`, `col`, `width`, `height` zero-based display-cell rectangle, right-open), optional `cursor`, optional `limit` (lines per page, default 50, maximum 200)
  - Reads an existing experiment owned by the current MCP session only; cross-session and unknown experiment ids return the same `experiment_unavailable` error. Only the `persistent` UI backend carries frozen highlight attribute tables; `agent_tty`, temporary or frames without color data return `unsupported_capability`. A destroyed experiment in this session reports `experiment_closed`, an expired one `experiment_expired`, and frame references report `cross_experiment_frame`, `stale_generation`, `frame_evicted` or `no_frame` explicitly
  - Returns `frame_id`, sequence and generation, frame size, validated region, cursor grid coordinates with a note that pixels under the cursor are not inferred, separate `grid_default_colors` and `grid_background`, per-line compressed runs (`col`, `width`, `text`, `hl_id`) and this page's attribute dictionary with resolved foreground, background, special colors, terminal indices, styles and reverse application. Continuation tokens stay bound to the resolved fixed frame and reject parameter changes; new frames never mix into old frame pages. Region boundaries follow `FrameRegion` rules, so a rectangle starting or ending inside a wide-character continuation cell returns `region_boundary`
  - Side effects: none; never triggers terminal synchronization or renews the experiment lease

- **`theme_check_contrast`**: Check explicit color pairs for contrast
  - Parameters: `pairs` (array, maximum 128), optional `threshold` (1..21, default 4.5)
  - Each pair accepts `#RRGGBB` strings or objects with `color`, `source`, `basis` and optional `reason`, plus identifier fields (`id`, `label`, `group`, `foreground_group`, `background_group`, `frame_id`) echoed in the result. Sources are preserved and distinguished from `unknown`; transparent, missing or unknown-source colors return `unknown` with a reason and no HEX or pass conclusion. Malformed HEX is a per-item `input_error` and does not affect known pairs in the same batch
  - Uses WCAG 2.2 relative luminance and contrast ratio definitions with unrounded values; swapping foreground and background keeps the same ratio. An invalid threshold or more than 128 pairs rejects the whole batch before any item is evaluated. Results only evaluate the supplied pairs and never claim theme-wide accessibility compliance
  - No connection is required and the tool has no side effects

### Theme tools and tool groups

Use the `nvim-theme-dev` skill for the end-to-end workflow: cursor tracing,
batch link resolution, palette and region exploration, fixed-frame visual
comparison in a persistent sandbox, and explicit contrast checks. The six
theme tools are read-only; visual changes and color edits are verified in an
isolated experiment, never by modifying the working instance.

Theme tools are read-only and require a subscribed connection. They follow
the same connection generation pinning as other connection-aware tools: a
replaced connection is rejected. Under `--tool-group diagnostics`, tools
outside the fixed diagnostics allowlist, including the theme tools, are
hidden from `tools/list` and direct calls return `tool_group_denied`.


## Project Operations

- **`project`**: Bounded `nvim-forge` project operations with a plan/apply
  authorization gate
  - Parameters: `action` (templates, doctor, plan, apply); `operation` (new,
    init, sync, test, verify; required for plan); `target` (parent for new,
    project directory for init/sync/test/verify, optional directory for
    doctor); `name`, `template`, `no_mcp`, `managed` (new/init); `suite`
    (smoke, unit, integration, ui, all); `manager` (lazy, vim-plug, all);
    `source` (local only); `lua_version` (5.1 only); `plan_id` and
    `plan_digest` (required for apply)
  - `templates` and `doctor` are read-only discovery calls. `plan` validates
    the operation without writing or running project code and returns
    `plan_id`, `plan_digest`, the canonical root, normalized params,
    `read_scope`, `write_scope`, a `network` allowance summary and an
    `execution_risk` summary (`writes_files`, `dependency_sync` or
    `executes_project_code`)
  - `apply` accepts only `plan_id` and `plan_digest`, binds the plan to this
    server session, re-verifies the target symlink chain/inode fingerprint and
    consumes the plan before executing once in the target directory. Changed
    parameters (`plan_params_changed`), a stale target (`plan_stale`), wrong
    digest, cross-session plans, unknown plans and already-applied plans are
    refused before any write
  - `test` and `verify` execute project code and are marked as such; `verify`
    is limited to `source=local`. Arbitrary shell commands, `dev`, `docs`,
    `build`, `publish`, `bootstrap`, `skill` and `check` are never exposed
  - Under the `diagnostics` tool group only `templates`, `doctor` and `plan`
    are accepted; `apply` is refused with `tool_group_restricted`
  - Returns structured content with `ok`, `action`, `operation`, `exit_code`
    and the validated `nvim-forge/v1` payload; failures never retry
    automatically

## Managed Cockpit Iteration

- **`cockpit`**: Inspect and verify one managed Cockpit target inside a
  session-owned managed experiment
  - Parameters: `action` (status, run, events, resources, iterate);
    `experiment_id`; `target`; `run_id`; `request_id`; `marker`;
    `visible_marker`; `base_run_id`; `timeout_ms`; `after_seq`; `kind`;
    `limit`
  - `status` returns initialized/enabled/shutdown flags, per-target state,
    generation, revision, `last_run_id`, `running_run_id` (non-null while a
    reload run is executing; `last_run_id` is either null or a run still
    retained by `runs.get`), watch flags, active resource count and last
    failure (root paths are not returned), plus retained run count (includes
    running records, while completed records are capped at `max_completed`),
    event seq and
    blackbox summary. `run` returns the exact `runs.get` record for
    `run_id`. `events` is a bounded query on `after_seq`, `kind` and
    `limit`. `resources` returns the independent resource snapshot for a
    target
  - `iterate` performs one operation: it validates the target and optional
    `base_run_id` baseline (stale baselines return `stale_baseline` without
    reloading), submits exactly one managed reload, waits up to
    `timeout_ms` (default 5000, maximum 30000) for that run's terminal
    record, requires terminal status ok (recovered old revisions,
    precheck failures and restart-required fail), records the resource diff,
    matches `marker` by recursive substring search across string values in
    the target's `snapshot()` business probe (not exact field equality), and
    when `visible_marker` is provided asserts it on one newly produced UI
    frame using a same-frame `screen_assert`. Old frames containing the same
    text do not satisfy the new marker
  - Results include `verdict` (passed/failed), `reasons`, `request_id`,
    `batch_digest`, `base_run_id`, run record (generation/revision/status),
    run counts before/after, `resource_diff`, business probe snapshot, UI
    frame evidence and an `evidence` object joining `run_id`, `generation`,
    `revision`, `frame_id` and the event `seq` range. `batch_digest` is the
    pre-reload file digest and is not a cross-process write lock; when
    concurrent external edits are possible, verify loaded module sources
    or post-execution disk digests alongside `probe.snapshot` fields.
  - Idempotency: records are keyed by experiment, target and `request_id`.
    Resending the same id with identical parameters returns the recorded
    result (`deduplicated: true`) without another reload; changing
    parameters returns `request_conflict`; concurrent MCP `iterate` calls in
    the same experiment (including a resend of an in-flight `request_id`)
    return `target_busy` at the MCP experiment lock, and
    `request_in_progress` is only emitted by the underlying registry layer
    if reached; expired or evicted records return `request_expired` and are
    never replayed. If `eval` fails after a reload was submitted
    (`cockpit_eval_failed`), a bounded read-only lookup (up to 2s for status,
    0.5s for the run record) links `run` and `evidence.run_id` when a newer
    `last_run_id` is already observable, and sets `failure.linked_submitted_run`;
    the stored first outcome is still returned on replay without re-executing
    or being overwritten by a later terminal result. Experiments are
    session-scoped (`unknown_experiment` for other sessions)

## Dynamic tools

Tools registered from Neovim Lua are listed next to the built-in tools. They
are scoped to one connection and always take `connection_id`. A dynamic tool
whose full name equals a built-in tool is refused at registration; rename
the extension. Dynamic tools are not part of this reference.
