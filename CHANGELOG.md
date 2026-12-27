# Changelog

<!-- markdownlint-configure-file
{
  "no-duplicate-heading": false
}
-->

All notable changes to this project will be documented in this file.

## [Unreleased]

### Fixed

- **Test runner ownership and Plenary**: Plenary now calls
  `require('plenary.busted').run(file)` in the same `nvim --headless` process
  with the experiment runtimepath instead of spawning a nested
  `PlenaryBustedFile` process with relative `rtp+=.`. Test short jobs run in
  dedicated process groups supervised to completion (even on caller
  cancellation); stdout/stderr drain concurrently into bounded head plus
  rolling tail buffers, pipe reader tasks are aborted and joined on deadline,
  and group residuals are verified and cleaned after the leader exits (also
  covering detached mini.test child groups captured before SIGKILL).
  Non-Mini results distinguish `passed`, `failed`, `timeout`, `empty`,
  `incomplete`, `unparsed` and `error` (`runner_invalid`, `startup_error`,
  `load_error`, `cleanup_unconfirmed`), with `cleanup_confirmed` and
  `summary_complete` fields; `tests` steps never map empty, incomplete or
  infrastructure outcomes to business failures.
- **Forge and scheduler cleanup**: the Rust Forge bridge drains stdout and
  stderr concurrently (including `NVIM_PILOT_FORGE_TIMEOUT_MS=0`) and keeps
  draining past retention caps without SIGPIPE, reporting group and inner
  cleanup state in timeout `cleanup` details. Python `CommandRunner` keeps
  its spawn-time PGID, escalates TERM to KILL and on outer SIGTERM cleans the
  inner session group and emits an `NVIM_FORGE_INNER_CLEANUP` marker.
  Parallel job scheduling and CP sample runners keep tracking groups until
  verified empty rather than dropping groups when leaders exit on TERM.
- **Sandbox write containment and Lua/message attribution**: a timed-out
  write Lua RPC (`lua`, `command`, `trigger`, `open`, `reload`) returns
  `step_timeout` with `status: "timeout"`, `quarantined: true`,
  `side_effects: "unknown"` and one bounded `editor_state` (`mode`,
  `blocking`, `keys_sent: 0`), and quarantines further writes while read-only
  probes and `destroy` stay available. Native sandbox spawn, startup
  failure, TTL, `Drop` and `destroy` all clean dedicated process groups. Lua
  step returns are validated and JSON-encoded in Lua before crossing RPC
  (no `E1502`), `returned` is explicit `null` for `nil` with `count`, and
  errors carry `error_type` (`syntax_error`/`runtime_error`/
  `return_value_not_encodable`), `line`, bounded `traceback`, `executed` and
  `side_effects`. Message deltas use overlap-window anchoring, are not
  attached to quiet successful runs, and return chronological blocks with
  explicit gap codes. Reduction signatures separate assertion, timeout,
  syntax, runtime exception and encoding failures.
- **Instance handoff discovery**: `list_instances` adds opt-in
  `restrict_to_targets: true`; exact-`target` `resolve_instance` and
  `inspect_instance` only probe the given address. Restricted discovery
  never contacts `$NVIM`, plugin sockets or runtime sockets, and `all: true`
  only relaxes project filtering.
- **Cockpit run business evidence**: `verify` freezes a plain-data business
  snapshot (up to 256 KiB encoded) persisted on the run record after health,
  cache and commit succeed. `iterate` `probe` and `cockpit` `action: "run"`
  `result.business_probe` read that record (never re-sampling `snapshot()`
  or borrowing current module state), while current live `target`/`resources`
  are labeled with sources and sampling timestamps.

### Changed

- **Backward-compatible additions**: `debug_sandbox` `create` and `run` accept
  optional `compact: true` (default omitted/`false` keeps the full legacy
  shape); `run` responses add `timed_out` and `error_type` and `verdict` inside
  `run`; `cockpit` `run` adds `result.business_probe` while `result.run` stays
  the clean run record; `list_instances` adds optional `restrict_to_targets`
  (default `false`). Skills and installed `references/` now use
  `restrict_to_targets` for dual-address alias checks, prefer `compact` and
  follow write-timeout quarantine and `run` business-probe recovery rules.

### Compatibility and migration notes (explicit rejection of formerly ignored inputs)

- Non-`bisect` non-empty `plugins` used to be silently ignored and now fails in
  `plan`/`create` before side effects. Replace
  `{"mode": "custom", "plugins": [{"name": "p", "dir": "/abs/p"}]}` with
  `{"mode": "custom", "plugin_dirs": ["/abs/p"]}`.
- Explicit per-step `timeout_ms` outside 100–30000 ms (and top-level
  `run`/`compare`/`reproduce`/`profile`/`bisect` step `timeout_ms` outside
  100–30000 ms) used to be silently clamped to 30000 ms and now fails before
  any step runs. For long test suites replace
  `{"type": "lua", "code": "vim.system({'go', 'test', './...'}):wait(200000)", "timeout_ms": 220000}`
  with `debug_run_tests` (`{"runner": "lua", "file": "runner_spec.lua", "timeout_ms": 240000}`)
  or `{"type": "tests", "runner": "lua", "file": "runner_spec.lua", "timeout_ms": 240000}`.
- `Step` now uses `deny_unknown_fields`: misspelled fields such as `"cod"` and
  `timeout_ms` on `trigger` (which never read it) now return `invalid_params`
  instead of running with the field dropped. Move fields to a variant that
  declares them or remove them.
- `list_instances` with `restrict_to_targets: true` and `targets: []` returns
  `invalid_params` (`field: "targets"`). Omit `restrict_to_targets` (or pass
  `false`) for default discovery.
- Step error `result.error_type` for `lua` steps now distinguishes
  `syntax_error`, `runtime_error`, `return_value_not_encodable` and
  `step_timeout` instead of collapsing everything into `step_error`; step
  `status` for RPC timeouts is `timeout` (still `verdict: "invalid"`, so
  bisect/reduction do not treat timeouts or script errors as business
  assertion failures). Callers matching only `"step_error"` on `lua` runtime
  errors should match specific `error_type` values (or `code`) instead.

## [0.8.0-rc.1] - 2026-12-22

### Changed

- **Independent Nvim Pilot identity**: the repository, Cargo package, binary,
  CLI, Nix package, Lua module (`nvim-pilot`), plugin socket prefix
  (`/tmp/nvim-pilot.<project>.<pid>.sock`), environment variables
  (`NVIM_PILOT_*`), macOS service label (`com.github.pittcat.nvim-pilot`),
  debug commands (`:NvimPilotDebug*`) and runtime state identifiers now use
  the new name. MCP tool names, parameters, permissions and resource semantics
  are unchanged; no old command, Lua module, environment variable, socket,
  service or skill alias is provided.
- **Main skill rename**: `nvim-mcp` is now `nvim-pilot`; the nine functional
  skills keep their names. Offline install updates same-named skills with
  `--force` and leaves an old main skill directory untouched for manual
  migration.
- **Vendored vt100**: `vendor/vt100` is now the internal module `src/vt100/`
  with its MIT licence and upstream attribution preserved, so published crates
  keep the grapheme-cluster patches.
- **Migration and release docs**: added `docs/migration.md` (manual backup,
  service stop, plugin/command/env/skill switch, verification and rollback) and
  `docs/release.md` (licence review blocker, release gates and desktop status).
  CI now separates desktop acceptance, adds the compatibility matrix and
  nightly workflow, and replaces `CD.yaml` with `release.yaml`.
- **Release gates**: added `scripts/check-release.sh`, `tests/release_checks.sh`,
  `tests/install_migration.sh` and `tests/workflow_checks.sh`.

### Known blockers

- `Cargo.toml` declares `MIT` while the repository `LICENSE` is Apache-2.0;
  publishing is intentionally blocked until the rights holder records a
  resolution (see `docs/release.md`).

## [Unreleased]

### Added

- **Minimal reproduction reduction and portable regressions**:
  `debug_reduce_repro` (`plan`/`start`/`status`/`cancel`/`export`) minimizes a
  stable failure with dependency-aware ddmin, fresh isolated trials, frozen
  failure signatures (`same`/`other`/`invalid`/`blocked`/`flaky`), locked
  observation steps, budget/cancellation bounds and per-group 1-minimality
  proof. Export previews a redacted patch plus versioned v1 record; writing
  stays inside an authorized `project_root`, preserves existing entries and
  never overwrites user edits. Generated mini.test files and the standalone
  `run_regression.lua` runner run offline without MCP. Acceptance suite:
  `python3 tests/accept_reduction.py --suite deterministic --json`.

### Fixed

- **Adversarial-test fixes (sandbox, reads, diagnostics)**:
  - Sandbox `create` now requires `confirm_trusted: true` together with the
    plan's `trust_digest` whenever confirmation is required (caller
    configuration modes, and clean/minimal runs with `seed_data_from` or
    `data_dirs`). A missing or mismatched digest returns
    `confirmation_required` with a fresh plan; bisect start requires the same
    two fields and an invalid plan is a parameter error. Re-plan when inputs
    or resolved paths change.
  - `read` uses one 0-based half-open line range for buffer IDs, relative
    paths and absolute paths; `end: -1` resolves to the line count. Negative
    `start`, `end < -1`, reversed or out-of-range ranges now return a
    parameter error (code -32602) naming the range and line count instead of
    silently clamping. Callers that relied on lenient truncation should
    clamp with `list_buffers` line counts or handle the error (for example,
    read a 3-line file with `start: 0, end: -1` instead of `end: 999`).
  - Discovery no longer deletes candidate socket paths; stale connection IDs
    remain recoverable with `stale_connection`/`reconnect` hints for a short
    bounded window; plugin inventory compares lock declarations with the
    directories actually mounted; Lua preflight and reload/trace/snapshot
    diagnostics report script execution vs setup, expired targets and
    idempotent deletes accurately; profile attribution uses path-component
    matching and rejects out-of-range samples/budget values; stdio logging
    writes only to the requested file and diagnostics stay on stderr.
- **Diagnostics review fixes**: trusted confirmation is bound to the plan
  digest, sandbox copy destinations are validated inside the private
  directory and runtime paths are passed without Ex interpolation, tracing
  spans never record Lua payloads, trace frozen retention and disconnect
  cleanup are bounded, sandbox destroy is cancellation-safe, read-only
  treesitter/highlight probes never create parsers, bisect rejects load
  errors and mismatched failure identities, responses including diffs and
  warnings are bounded to 64 KiB, callback/plugin measurement is attributed
  correctly, and connection records are replaced atomically.

### New Features

- **Default `exec_lua` result format is now `auto`**: Omitted `format` and
  explicit `auto` return native JSON for strings, numbers, booleans, arrays,
  nested objects and nil. When a value cannot be converted (binary values,
  invalid UTF-8, non-string keys, non-finite floats or extension values), the
  response keeps the Debug text and adds sibling `result_format: "debug"` and a
  finite `fallback_reason`. Explicit `debug` keeps the previous text output;
  explicit `json` stays strict with `conversion_error`. Unknown formats fail
  before Lua runs. Legacy and monitored executions share the conversion rules,
  and monitored fallback metadata is returned at the same revision as the
  result, excluded from list entries and cleared on invalidation.
  - **Migration:** callers that parse Debug text should pass
    `format: "debug"`; callers that require strict JSON or `conversion_error`
    should pass `format: "json"`. Built-in queries for older servers should
    keep an explicit `debug` or `json`. `format: "auto"` is independent of
    `interaction: "auto_dismiss"`.
- **Plugin diagnostics and repair workflows**: `nvim-debug` now loads a
  short base guide with symptom-scoped references for plugin effective state,
  connection operations, transient capture, prompts, UI evidence and scoped
  runtime tracing. Authorized repair handoff and asynchronous plugin
  completion guides are distributed with `nvim-debug`, `nvim-config-fix` and
  `nvim-mcp` so diagnosis stays read-only and repairs require explicit scope.
- **Configuration and Plugin Diagnostics**: Added `debug_*` tools for finding
  out which configuration is in effect and why a plugin misbehaves: read-only
  probes (environment, messages, keymaps, options, autocommands, commands,
  runtime paths, plugins, LSP, treesitter, highlights), time-limited event
  traces, in-memory configuration snapshots with diffs, and isolated
  experiment instances for replay, health checks, profiling and plugin
  bisection. Every answer labels its evidence as observed, inferred or
  unknown and is bounded in size.
- **`exec_lua` Options**: Added an optional `format` (`auto`, `debug` or
  `json`) and `timeout_ms`. The default result format is `auto`.

## v0.7.2 - 2025-12-03

### Fixed

- **Dependency Compatibility**: Fixed installation error with rmcp-0.10.0

## [v0.7.1] - 2025-10-09

### Fixed

- Generate default schema for tools with no params. Resolves #122

## [v0.7.0] - 2025-09-19

### New Features

- **Document Reading Tool**: Added new `read` tool for reading document content
  with universal document identification support. The tool supports reading from
  buffer IDs, project-relative paths, and absolute file paths with optional
  line range specification (start/end parameters). This enables comprehensive
  document content access for analysis and processing workflows
- **LSP Call Hierarchy Support**: Added comprehensive call hierarchy support
  with three new LSP tools: `lsp_call_hierarchy_prepare`,
  `lsp_call_hierarchy_incoming_calls`, and `lsp_call_hierarchy_outgoing_calls`.
  These tools provide full call hierarchy navigation capabilities including
  preparing call hierarchy items at specific positions, finding incoming
  callers, and discovering outgoing calls with complete range information
- **LSP Type Hierarchy Support**: Added comprehensive type hierarchy support
  with three new LSP tools: `lsp_type_hierarchy_prepare`,
  `lsp_type_hierarchy_supertypes`, and `lsp_type_hierarchy_subtypes`.
  These tools provide full type hierarchy navigation capabilities including
  preparing type hierarchy items at specific positions, finding supertypes
  (parent types/interfaces), and discovering subtypes (implementations/derived types)
  with complete range and symbol information
- **Dynamic Connection Status in Server Info**: Enhanced server information to
  include real-time connection status display showing current connection mode
  and active connections with their IDs and targets. This provides better
  visibility into the server state for debugging and operational awareness

### Improved

- **Enhanced Tool Documentation**: Added external documentation for `buffer_diagnostics`
  tool with separate markdown file containing detailed parameter descriptions.
  Updated tool registration to use external documentation instead of inline
  descriptions for better maintainability and richer documentation
- **Enhanced Cursor Position Tool**: Extended cursor position tool to include
  buffer ID and window ID in addition to existing buffer name and coordinates,
  providing more comprehensive cursor context information
- **Reduce Token Usage and Improve Compatibility**:
  Removed redundant MCP server instructions and enriched tool descriptions
  to ensure compatibility with agents that do not parse server-level instructions.
- **Position Parameter Refactoring**: Refactored LSP tool parameter structures
  to use a unified `Position` type with `#[serde(flatten)]` attribute instead of
  separate `line` and `character` fields. This improves API consistency and
  reduces boilerplate code across all LSP tools that accept position parameters
- **Position Type Documentation**: Simplified Position struct documentation by
  removing redundant encoding details that are better handled at the protocol level
- **Connection Setup Refactoring**: Extracted common client setup logic into
  `setup_new_client` method to reduce code duplication between `connect_path`
  and `connect_tcp` methods
- **Tool Filtering Enhancement**: Improved tool filtering to automatically
  filter out connection-aware tools when no active connections exist,
  providing cleaner tool listings for users

## [v0.6.0] - 2025-08-30

### Fixed

- **FormattingOptions Deserialization**: Fixed `FormattingOptions` to support both
  string and struct deserialization formats for better compatibility with various
  MCP clients
- **Dynamic Tools Plugin Dependency** (#62): Added plugin availability check before
  Lua tool discovery to prevent errors when nvim-mcp plugin is not installed.
  Server now gracefully handles missing plugin and continues with static tools only
- **Lua Tool Discovery for Empty Registries**: Fixed handling of cases where no
  Lua tools are registered by returning null/empty map instead of failing. Added
  fallback values for missing tool descriptions and input schemas to prevent
  errors during tool registration
- **Test Environment Isolation**: Added `-i NONE` flag to Neovim test instances
  to disable shada file loading, ensuring consistent test behavior across different
  environments and preventing interference from user's vim history and settings

### New Features

- **Navigation Tool**: Added `navigate` tool to navigate to a specific position
  in the current buffer or open a file at a specific position with universal
  document identification support
- **Cursor Position Tool**: Added `cursor_position` tool to get current cursor
  position with buffer name and zero-based row/col coordinates
- **LSP Readiness Tool**: Added `wait_for_lsp_ready` tool for ensuring LSP client
  readiness before performing operations, improving reliability of LSP workflows

### Improved

- **Configurable LSP Timeout**: Added `NeovimClientConfig` with configurable LSP
  timeout settings (default: 3000ms) for better control over LSP operation timing
- **Enhanced Notification Tracking**: Comprehensive notification tracking system
  for robust LSP synchronization and event handling
- **Autocmd Setup**: Unified autocmd setup replacing diagnostics-specific
  implementation with more comprehensive event handling
- **Test Performance**: Optimized integration tests with better timing and
  one-time binary compilation for improved CI performance
- **Code Coverage**: Use **grcov** for LLVM-based code coverage
  with HTML, Cobertura, and Markdown report generation
- **CI Coverage Integration**: Added codecov.io integration with automated
  coverage reporting in GitHub Actions
- **Lua Plugin Type Annotations**: Added comprehensive type annotations for
  `SetupOptions`, `CustomTool`, and `JSONSchema` classes to improve IDE support
  and documentation clarity

## [v0.5.0] - 2025-08-20

### Fixed

- **LSP Workspace Symbols**: Fixed `lsp_workspace_symbols` return type to use
  `Option<DocumentSymbolResult>` instead of `WorkspaceSymbolResult` for
  consistency with other LSP tools
- **Diagnostic Schema**: Relaxed Diagnostic JSON schema to accept code as
  number or string for better compatibility

### New Features

- **Automatic Connection**: Added automatic connection feature with CLI support
  for seamless integration with current project Neovim instances
- **Project-Scoped Auto-Discovery**: Automatically find and connect to Neovim
  instances associated with the current project directory
- **Flexible Connection Modes**: Support for manual, automatic, and specific
  target connection modes via CLI
- **HTTP Server Transport**: Added HTTP server mode for web-based integrations
  with streamable HTTP transport support
- **Multi-Transport Support**: Server now supports both stdio (default) and
  HTTP server transport modes for different integration scenarios

### Experimental Features (Unstable)

⚠️ **Warning**: The following features are experimental and unstable. They may
change significantly or be removed in future versions without prior notice.
Use at your own risk.

- **Dynamic Tool System**: Sophisticated dynamic tool registration system through
  `HybridToolRouter` enabling extensible tool functionality without code changes
- **Lua Integration**: Custom tool registration through Neovim configuration
  using Lua functions with automatic discovery and validation
- **Connection-Scoped Tools**: Tools automatically registered/unregistered with
  connection lifecycle for enhanced modularity
- **Tool Visibility**: Enhanced tool visibility through new resource system
- **Tool Registration Resources**: New `nvim-tools://` URI scheme for monitoring
  tool availability and connection mappings
- **HybridToolRouter**: Combines static tools (from `#[tool_router]` macro) with
  dynamic tools using lock-free concurrent data structures
- **Conflict Resolution**: Prevents naming conflicts between static and dynamic tools
- **Dynamic Routing**: Enhanced modular architecture with dynamic routing
  capabilities
- **Tool Registration API**: Improved extensibility through dynamic tool
  registration API
- **MCP Helper Functions**: Lua plugin provides helper functions (`MCP.success`,
  `MCP.error`, `MCP.text`, `MCP.json`) for creating compatible MCP responses

### New CLI Options

- `--connect <MODE>` - Connection mode: 'manual' (default), 'auto', or specific
  target (TCP address/socket path)
  - `manual`: Traditional workflow using get_targets and connect tools
  - `auto`: Automatically connect to all project-associated Neovim instances
  - Specific target: Direct connection to TCP address or socket path
- `--http-port <PORT>` - Enable HTTP server mode on the specified port
- `--http-host <HOST>` - HTTP server bind address (defaults to 127.0.0.1)

### Auto-Connection Behavior

- **Project Detection**: Automatically detects current project root using git
  repository or working directory
- **Socket Pattern Matching**: Finds Neovim instances using project-specific
  socket naming patterns
- **Graceful Fallback**: Continues serving with manual connection capability
  if auto-connection fails
- **Connection Validation**: Validates target formats and provides clear error
  messages for invalid targets

### Dependencies

- Added `hyper` for high-performance HTTP server transport
- Added `hyper-util` for HTTP utilities with server and service features
- Added `tower-http` for HTTP middleware and CORS support
- Added `jsonschema` for JSON Schema validation in Lua custom tool parameters
- Updated `rmcp` to include streamable HTTP server transport features

## [v0.4.0] - 2025-08-16

### New Features

- **LSP Import Organization**: Added `lsp_organize_imports` tool for sorting and
  organizing imports using LSP with auto-apply enabled by default
- **LSP Document Range Formatting**: Added `lsp_range_formatting` tool for
  formatting specific ranges in documents using LSP with support for LSP 3.15.0+
  formatting preferences
- **LSP Document Formatting**: Added `lsp_formatting` tool for formatting documents
  using LSP with support for LSP 3.15.0+ formatting preferences
- **LSP Symbol Renaming**: Added `lsp_rename` tool for renaming symbols across
  workspace with optional prepare rename validation
- **LSP Declaration Support**: Added `lsp_declaration` tool for finding symbol
  declarations with universal document identification

### New Tools (5 additional, 23 total)

**Enhanced LSP Integration:**

- `lsp_organize_imports` - Sort and organize imports using LSP with auto-apply
  enabled by default (buffer IDs, project paths, absolute paths)
- `lsp_range_formatting` - Format a specific range in a document using LSP with
  support for LSP 3.15.0+ formatting preferences and optional auto-apply
  (buffer IDs, project paths, absolute paths)
- `lsp_formatting` - Format document using LSP with support for LSP 3.15.0+
  formatting preferences and optional auto-apply (buffer IDs, project paths,
  absolute paths)
- `lsp_rename` - Rename symbol across workspace using LSP with optional
  validation via prepare rename (buffer IDs, project paths, absolute paths)
- `lsp_declaration` - Get LSP declaration with universal document identification
  (buffer IDs, project paths, absolute paths)

## [v0.3.0] - 2025-08-15

### New Features

- **LSP Implementation Support**: Added `lsp_implementations` tool for finding
  interface/abstract class implementations with universal document
  identification (#33)
- **LSP Definition and Type Definition Support**: Added `lsp_definition` and
  `lsp_type_definition` tools for comprehensive symbol navigation with universal
  document identification

### New Tools (3 additional, 18 total)

**Enhanced LSP Integration:**

- `lsp_implementations` - Get LSP implementations with universal document
  identification (buffer IDs, project paths, absolute paths)
- `lsp_definition` - Get LSP definition with universal document identification
  (buffer IDs, project paths, absolute paths)
- `lsp_type_definition` - Get LSP type definition with universal document
  identification (buffer IDs, project paths, absolute paths)

### Fixed

- **Package Metadata**: Fixed commit SHA detection for crates.io packages (#38)
- **Rust Compatibility**: Added minimum supported Rust version (MSRV) requirement
  to prevent cryptic let-chains errors on older Rust compilers (#37)

### Infrastructure

- **Build System**: Enhanced crate metadata and build-time information

## [v0.2.0] - 2025-08-14

### New Features

- **Universal Document Identifier System**: Enhanced LSP operations
  supporting buffer IDs, project-relative paths, and absolute file paths (#15)
- **Complete LSP Code Action Workflow**: Full lifecycle support for code
  actions with resolve and apply capabilities (#20)
- **Enhanced Symbol Navigation**: Workspace symbol search and document symbol analysis
- **Advanced LSP Integration**: References tracking and comprehensive code
  analysis tools

### New Tools (3 additional, 13 total)

**Enhanced LSP Integration:**

- `lsp_workspace_symbols` - Search workspace symbols by query
- `lsp_references` - Get LSP references with universal document identification
- `lsp_resolve_code_action` - Resolve code actions with incomplete data
- `lsp_apply_edit` - Apply workspace edits using Neovim's LSP utility functions

**Universal LSP Tools** (enhanced existing tools):

- `lsp_code_actions` - Now supports universal document identification
  (buffer IDs, project paths, absolute paths)
- `lsp_hover` - Enhanced with universal document identification
- `lsp_document_symbols` - Get document symbols with universal document identification

### Installation Improvements

- **Primary Installation**: Now available via `cargo install nvim-mcp` from crates.io
- **Alternative Methods**: Nix and source installation still supported

### Technical Enhancements

- Build-time metadata with Git information and timestamp (#28)
- Enhanced DocumentIdentifier deserialization for Claude Code compatibility
- Complete LSP code action lifecycle with native Neovim integration

### Fixed

- Connection resource leak in connect and connect_tcp tools (#13)
- Updated dependencies and fixed rmcp API compatibility

## [v0.1.0] - 2025-08-08

### Features

- **Multi-Connection Support**: Manage multiple concurrent Neovim instances
  with deterministic connection IDs
- **Connection Management**: Connect via TCP or Unix socket/named pipe
  with automatic discovery
- **Buffer Operations**: List and inspect all open buffers with detailed information
- **Diagnostics Access**: Retrieve diagnostics for buffers with error/warning details
- **LSP Integration**: Access code actions and LSP client information
- **MCP Resources**: Structured diagnostic data via connection-aware URI schemes
- **Lua Execution**: Execute arbitrary Lua code directly in Neovim
- **Plugin Integration**: Automatic setup through Neovim plugin
- **Modular Architecture**: Clean separation between core infrastructure,
  MCP tools, and resource handlers

### Tools (10 available)

**Connection Management:**

- `get_targets` - Discover available Neovim targets
- `connect` - Connect via Unix socket/named pipe
- `connect_tcp` - Connect via TCP
- `disconnect` - Disconnect from specific Neovim instance

**Buffer Operations:**

- `list_buffers` - List all open buffers with names and line counts
- `buffer_diagnostics` - Get diagnostics for a specific buffer

**LSP Integration:**

- `lsp_clients` - Get workspace LSP clients
- `buffer_code_actions` - Get available code actions for buffer range
- `buffer_hover` - Get symbol hover information via LSP

**Code Execution:**

- `exec_lua` - Execute Lua code in Neovim

### Resources

**Connection Monitoring:**

- `nvim-connections://` - List all active Neovim connections

**Connection-Scoped Diagnostics:**

- `nvim-diagnostics://{connection_id}/workspace` - All diagnostic messages
  across workspace
- `nvim-diagnostics://{connection_id}/buffer/{buffer_id}` - Diagnostics
  for specific buffer
