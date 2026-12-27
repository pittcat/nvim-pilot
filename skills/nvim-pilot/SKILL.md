---
name: nvim-pilot
description: Connect an MCP client to the Neovim instance for the current project, prove which instance was selected, list the available tools, and recover an empty or stale connection. Use when the user asks to connect, attach, list Neovim instances, pastes an `@nvim-pilot` instance identifier to pin a local instance, or when another tool reports a missing or stale connection. Do not use for reading buffer content (use nvim-context) or for diagnosing editor behavior (use nvim-debug).
---

# Connect and verify

This skill establishes a connection and proves that it points at the instance
the user meant. It does not read or change buffer content beyond the
identification fields returned by `debug_get_environment`.

Read `references/connection-safety.md` first. It defines instance
identification, the resource fallback and the read-only default. For remote
hosts, Quickfix/review lists, review marks, temporary observation or live
capture consent, read `references/connection-operations.md` before acting.
For authorized repair handoff and asynchronous plugin completion read
`references/authorized-repair.md` and `references/async-execution.md`.

## Two ways the user names an instance

- **With a pasted `@nvim-pilot` identifier** from `:NvimPilotCopy`,
  `:NvimPilotCopyContext` or `y`/`c` in `:NvimPilotInfo`. Follow "Select from
  a pasted `@nvim-pilot` identifier" in `references/connection-safety.md`
  exactly; do not substitute the project-only steps below. Examples the user
  may paste (after the prefix, one JSON object on one line):

  ```text
  @nvim-pilot {"pid":23456,"target":"/tmp/nvim.23456.0"}
  @nvim-pilot {"pid":23456,"target":"/tmp/nvim-pilot.%work%demo.23456.sock","context":{"project":"/work/demo","file":"src/lib.rs","line":128,"byte_col":16,"modified":true}}
  ```

  For `connect` pass `expected: {"pid": <pid>}` and include
  `"servername"` inside `expected` only from the probed `servername` field of
  `identity` (that is, the identity's servername property),
  never from the plugin socket in `target`. A plugin target can contain a
  project path, so remind users to check pasted text when privacy matters.
  Example calls once B's identifier resolves uniquely (PID 23456, probed
  `servername` `/tmp/nvim.23456.0`):

  ```json
  {
    "tool": "connect",
    "arguments": {
      "target": "/tmp/nvim.23456.0",
      "expected": {"pid": 23456, "servername": "/tmp/nvim.23456.0"}
    }
  }
  ```

  If verification fails, resolves to zero or several processes, mismatches a
  stated project, fails alias check or fails `expected` at bind time, stop and
  ask the user to re-copy or re-specify; never run the task on instance A.

- **Without an identifier** (user names only a project, file, or nothing):
  use the existing multi-instance disambiguation workflow below unchanged.

## Workflow (no pasted `@nvim-pilot` identifier)

1. **Name the project.** Ask for or confirm the project root the user is
   working in. The user may also name a concrete pid, socket, or TCP target.
2. **List candidates.**
   - Read `nvim-instances://` or call `list_instances` for the verified
     process set. It works without a plugin and without an existing
     connection. A known custom socket path (for example the user's
     `--listen` address) may not be auto-discovered: pass it in `targets`, or
     call `resolve_instance` with `target` directly. By default `targets` are
     added to default discovery candidates and `all` only controls the project
     filter. When you only want those explicit addresses probed (never `$NVIM`
     or socket directories), pass `restrict_to_targets: true` together with a
     non-empty `targets` (`restrict_to_targets: true` with empty `targets` is
     an `invalid_params` error; `all: true` then only relaxes project filter).
     With an exact `target`, `resolve_instance` and `inspect_instance` also
     probe only that address and never scan default candidates.
   - Read `nvim-connections://` or call `connection_status` for this
     session's bindings.
   - Call `resolve_instance` with the pid, target, project or file the user
     named. It returns the unique instance or the candidates; it never
     registers a connection.
   - Call `inspect_instance` for the identity and loaded-buffer summary of one
     process.
   - To verify that two addresses belong to the same PID, pass both to
     `list_instances` with `restrict_to_targets: true` (and `all: true` if
     needed) and require one record containing both addresses across `target`
     and `aliases`. On an older server without `restrict_to_targets` stop
     automatic handoff — never fall back to a machine-wide `targets` +
     `all: true` scan (`references/connection-safety.md`).
   - For sandbox runs pass `compact: true` on `create`/`run` in routine loops to
     avoid duplicated capability/plan and failure-context blocks (use `plan` or
     omit `compact` for full details). A timed-out write step (`step_timeout`,
     `quarantined: true`) blocks further writes (`experiment_quarantined`) until
     same-operation terminal confirmation; never auto-retry or send `<CR>` —
     use read-only probes or `destroy` (`references/managed-development.md` and
     `references/interaction-state.md`).
3. **Select by evidence.** Compare the working directory, project root, pid
   and current buffer with the project. Ask the user when the evidence is
   ambiguous; do not use the first connection by default.
4. **Bind only when needed.** `connect` with a socket, or `connect_tcp` with
   an address such as `127.0.0.1:6666`. Binding verifies the identity again;
   a same-address replacement process must not be accepted silently.
5. **Report the basis.** Return:
   - the `connection_id` and target, plus the pid and generation when the
     session reports them;
   - the working directory, configuration root and entry, and the sanitized
     launch summary (`clean`, whether `--listen` was used, number of start-up
     commands). Do not request or echo raw process arguments; they can carry
     unrelated paths or sensitive values from start-up commands;
   - the current buffer, window and cursor;
   - the available tools, from `nvim-tools://{connection_id}` or, when that
     resource is unavailable, the static tools plus the dynamic tools
     reported for the connection.
6. **Continue or hand off.** Point the user to the specific skill for the next
   step instead of doing unrelated reads here. For read-only diagnosis, the
   optional `diagnose` tool covers keymap, option, command, plugin, autocmd
   and lsp with bounded summaries, expandable evidence, paged full snapshots
   and revision diffs. When the server starts with `--tool-group diagnostics`,
   discovery, connection, status, `diagnose` and the six topic probes remain;
   other tools are hidden and direct calls are rejected. Older servers without
   `diagnose` use the existing probes. Permission denial stops; invalidated
   revisions require a full re-read.

## Project scaffolding, resources and embedded Cockpit

- The same binary routes bundled Forge project commands (`nvim-pilot new`,
  `init`, `templates`, `sync`, `doctor`, `dev`, `test`, `verify`, `docs`,
  `build`, `publish`). Use `--json` for one bounded `nvim-forge/v1` document;
  never retry automatically after a timeout, corrupt JSON or protocol
  mismatch — inspect the target read-only first.
- If Forge assets are missing, run `nvim-pilot resources status --json` and ask
  the user to install matching resources with `nvim-pilot resources install
  --from <archive-or-checkout>`; never point Forge at another nvim-pilot
  binary discovered on `PATH`.
- For managed plugin development (`nvim-pilot.toml` targets) read
  `references/managed-development.md` before creating or iterating
  experiments. It unifies trigger selection, managed `debug_sandbox`
  sessions, `cockpit` status/iterate evidence, failure routing and cleanup.
  `nvim-pilot dev --managed` starts a CLI-owned session; default `dev` stays
  the Forge terminal route. Do not attach one session's experiment id to
  another session, and do not retry after an authorization refusal, stale
  plan, missing capability or expired idempotency record.
- The embedded Cockpit (`require("nvim-pilot.cockpit")`) is opt-in on Neovim
  >= 0.13, requires `rxlua` for managed targets, and is enabled explicitly by
  the plugin configuration (`require("nvim-pilot").setup({ cockpit = ... })`).
  `:checkhealth nvim-pilot` reports base and enabled Cockpit state without
  loading rx or starting timers. On older Neovim or missing `rxlua`, keep using
  base Pilot operations and report the missing requirement instead of forcing
  Cockpit setup.

## Discover UI automation capabilities

Read `references/ui-automation.md` for the shared scenario, parameter, error
recovery and compatibility contract. Before selecting an automation surface,
call `debug_sandbox` `action: "plan"` (or inspect an existing experiment) and
report `ui_backend`, `refresh_basis` and `capabilities.supports`. Route by
task:

- isolated plugin or config reproduction with batch input, waits, assertions
  and frame comparisons → `nvim-plugin-dev`;
- read-only diagnosis on the working instance, moving to a sandbox for
  reproducible visible faults → `nvim-debug`;
- configuration copy comparison with before/after evidence → `nvim-config-fix`;
- `persistent` for normal UI, floating windows, focus and color work;
  `temporary` remains the legacy one-shot sampling default.
- `agent_tty` only when the user explicitly wants terminal TUI checks after
  showing the plan and its `capabilities.availability`: it needs the separately
  installed released CLI, requires `confirm_trusted: true` plus `trust_digest`,
  and records terminal transcripts in a private home. Missing CLI, renderer or
  media capability is reported with its reason and is never replaced by
  another backend. When `failure_code` is `cli_missing` or a version check
  fails, surface the returned `remediation` (`command`, prerequisites,
  `requires_user_confirmation`) and ask the user to install it; never run the
  install command yourself. Removed `pty`/`kitty` or old `terminal` fields are
  rejected with migration hints.
- Use semantic `locator` checks for target/focus/mode before actions; a zero
  match waits within the deadline, multiple matches return candidates, and a
  failed locator performs no keys action. Failures carry `failure_context`
  (authorized source location, explicit event gaps, never inferred causality).

The structured debug tools (`debug_sandbox`, `debug_reproduce_issue`,
`debug_ui`, `debug_trace_record`) declare `outputSchema` and return
`structuredContent` alongside the JSON text block; old text-only clients keep
reading `content[0].text`. For reproducible failures, plan/start/stop a trace
with `debug_trace_record` and export it with `nvim-pilot trace export` for the
offline viewer. Discover screen resources (`nvim://sandbox/{id}/screen` and
`nvim://sandbox/{id}/frames/{frame_id}`) and resource templates only for this
session's active managed experiments. They are read-only, do not renew TTL
and produce no input; fixed-frame resources are not subscribable, and
`agent_tty` reads fresh numbered snapshots without continuous subscriptions.
Treat authorization failures as JSON-RPC errors with stable `error_type` data
and never bypass them with `exec_lua`.

## Theme and color tools

Read-only theme tools (`theme_inspect_cursor`, `theme_get_highlight`,
`theme_get_palette`, `theme_inspect_region`, `theme_get_screen`) take a pinned
connection or a session-owned experiment; `theme_check_contrast` needs no
connection. Working-instance queries never move the cursor or modify the
editor, and screen reads never renew a sandbox lease. These theme tools are
outside the fixed `--tool-group diagnostics` allowlist: discovery hides them
and direct calls return `tool_group_denied`. When an older server lacks them,
report which tool is missing rather than approximating colors through
`exec_lua`. Route colorscheme, palette and contrast tasks to `nvim-theme-dev`.

## Remote and runtime capability checks

When the MCP server is launched over SSH, every target, socket, project root
and sandbox path belongs to the remote host. Use a preconfigured fixed SSH
command/alias, verify the remote binary and plugin version, then select a
remote target through `get_targets`/`list_instances`/`resolve_instance` and
confirm its remote PID, cwd and buffer. Never feed a local socket path to a
remote server or fall back to a local instance when SSH, authentication, host
key verification, the remote binary or remote plugin fails. Remote consent
prompts appear on the remote Neovim UI; after disconnect, rediscover and
re-request consent rather than reusing old session identifiers. Check the
actual schema for scoped `calls`/`variables` capabilities and report missing
capabilities for older server/plugin pairs instead of promising P1 runtime
snapshots or interactive pause.

## Live capture capability check

Before routing a transient-fault request to `nvim-debug`, inspect the
`debug_session` schema and the target capabilities. If the tool exists, the
capture requires explicit user consent through the local `nvim-pilot.ui` prompt,
one target generation, bounded scopes and cleanup; the skill document in
`nvim-debug` holds the workflow. Never assume an older server has this tool:
when it is missing, report that live capture is unavailable and fall back to
the read-only probes or `debug_trace` the schema actually advertises. Do not
bypass a refusal or use `exec_lua` to answer or fake consent.

## Monitored Lua and waiting prompts

Read `references/interaction-state.md` before running Lua that may wait on
input. Preflight the pinned generation with `get_editor_state`; when a plugin
call may pause, use monitored `exec_lua` with `interaction: "observe"` and a
finite `timeout_ms`. The response carries `execution_id`, `revision` and
`status`; `interaction` belongs to `exec_lua`, while `after_revision` and
`wait_ms` belong to `execution_status`. Omitted or explicit `auto` format
returns native JSON and falls back to bounded Lua inspect text with
`result_format` (`debug`), `fallback_reason`, `path` and `type` only when JSON
conversion fails; explicit `debug` returns bounded Lua text with `truncated`;
pass explicit `json` when strict `result_encoding` failure reporting is
required. Script (`syntax_precheck`, `runtime_error`) and encoding
(`result_encoding`) failures return `isError: true` plus matching text and
`structuredContent` (`error_type`, `message`, `line`, `traceback` when runtime,
`executed`, `side_effects` and `recovery_note`); read `structuredContent` or
parse the text and never resubmit the script. Timeouts and post-send
disconnects remain protocol errors (`timeout` / `connection_lost`); treat
both with unknown outcome and never replay. Continue the same call with
`execution_status` using `after_revision` and bounded `wait_ms` instead of
resubmitting Lua. Treat a `result_unknown` outcome as unknown side effects and
re-read state before any further write. A plugin callback or background task
is separate evidence from a Lua return: follow `references/async-execution.md`
and never announce completion from an early return or resend a write whose
outcome is unknown. When the server schema lacks these tools or fields, report
the missing capability and avoid prompt-causing calls. Automatic dismissal
needs the layered local grants in the reference; never request it implicitly,
and never reuse an execution or connection identifier after session close,
disconnect or generation replacement. Real repairs after diagnosis need the
explicit authorization and handoff contract in
`references/authorized-repair.md`.

## Resources and subscriptions

For a bound connection, read `nvim-session://{connection_id}`,
`nvim-buffers://{connection_id}`, `nvim-diagnostics://{connection_id}`,
`nvim-quickfix://{connection_id}` and `nvim-selection://{connection_id}`. When
the host supports MCP resource subscriptions, subscribe to a URI with
`resources/subscribe` and stop with `resources/unsubscribe`. Notifications
contain only the changed URI; re-read the resource to get the new snapshot.
A subscribe does not emit an initial update, so read once after subscribing.
Bursts may be coalesced and the latest snapshot is authoritative.

Subscriptions are per session and per connection generation. If a second
session subscribes to the same instance, the sessions update independently.
Unsubscribing in one session never affects another. When a connection is
disconnected or replaced, or an address is reused by a new process, old
subscriptions stop; do not claim that events continue across a replacement,
and subscribe again after binding the new generation. Publishing findings
invalidates Quickfix immediately; other Quickfix changes reach subscribers
through the periodic version check.

If the host or server does not support subscriptions or returns an error for
`resources/subscribe`, fall back to reading the resource or using tools such
as `get_context`, `get_quickfix` and `debug_inspect_lsp`. This skill cannot
keep a resident listener alive on
its own and must not claim that updates will arrive without a
subscription-capable host. All five resources remain readable without
subscribing.

## External edit sync (opt-in)

External editor sync is off unless the user registers a hook manually. The
standalone CLI has two entry points:

- `nvim-pilot hook` reads one client hook event from standard input (Claude Code
  Edit/Write or Codex `apply_patch` PostToolUse) and refreshes only clean,
  loaded buffers whose files changed. Unopened files are reported as not
  loaded and are never added to the editor; modified buffers are reported as
  conflicts with their text and modified flag preserved; deletes, failed
  events, unknown formats and ambiguous or missing instances are skipped with
  a reason. It never uses an event-provided address or cwd to widen discovery;
  pass the user's project root with `--project` (or an explicit `--target`).
  Hook execution is deadline-bounded and reports `timeout` instead of blocking
  the host.
- `nvim-pilot open FILE...` is the manual fallback: it shows explicit files with
  the focus-preserving navigation mode in the unique project instance and
  exits non-zero when the target is missing or ambiguous.

Both commands print a JSON report with per-file results and metadata, never
patch text or buffer contents. Enabling sync is a user action: editing the
client's hook configuration is outside this skill. When the user asks how to
enable or disable it, point to the two client snippets and verification steps
in the offline setup guide (`nvim-pilot setup`, section "Optional external edit
hooks"). To disable, remove the hook entry and leave the manual `open` command
as the fallback. Do not claim that sync is active without a recorded hook
report.

## Without the plugin

Modern Neovim exposes a native runtime socket even when the plugin is absent.
`list_instances` and `resolve_instance` probe those runtime directories and
`$NVIM`; a known custom `--listen` address may not be auto-discovered, so add
it with `list_instances` `targets` or resolve it directly with
`resolve_instance` `target`, and pass it to `connect` or `connect_tcp`. A
native address carries no project name, so confirm the working directory and
project root before claiming the instance belongs to the user's project.
Debug sandboxes (`NVIM_PILOT_DISABLE`) are excluded from discovery and must
never be offered as the user's instance.

When the MCP server cannot be reached at all, use the standalone CLI:
`nvim-pilot instances list` (add `--all` for every project), `inspect`, `status`,
`watch` and `resolve` with `--json` for machine output. The CLI never
registers a connection.

## Empty connection

A successful registration only proves that the MCP client can start the
server. An empty instance list means no live Neovim process was verified; it
does not mean the project is connected. Read `warnings` and `complete`:
no candidates found, candidates that could not be verified (unreachable,
another project or excluded sandbox), and probing that did not finish are
different states.

1. Check that Neovim is running in the project.
2. Call `list_instances` again. If the plugin is not installed, look for the
   native runtime socket and `$NVIM` before concluding that nothing exists.
3. If the user already started an instance with a custom `--listen` path, add
   it with `list_instances` `targets` or call `resolve_instance` with
   `target`. If no target is found at all, ask the user to start Neovim with
   `--listen` and use that address.
4. Connect and repeat the identity verification in step 3 of the workflow.

## Stale or replaced connection

Only a verified `error_type: "stale_connection"` with
`suggested_action: "reconnect"` means explicit `reconnect` can restore the
original binding once. Call `reconnect`, then re-check `generation`, PID and
working directory; the failed call is never replayed.

Other dropped-binding classifications use `suggested_action:
"resolve_instance"` (`process_exited`, `identity_mismatch`,
`identity_unverified`) or `connection_status` (`binding_changed`): never
reconnect into a `process_exited` or `identity_mismatch` target and never
replay calls. A removed dead ID stays in a short-lived stale record for the
session registry (5 minutes, at most 64 IDs); a genuinely unknown ID returns
`unknown_connection` with no `suggested_action`. Calling `disconnect` on a
stale binding clears the hint. `connection_status` `recently_closed` is
read-only history of removed IDs (`close_reason` `channel_closed` or
`process_exited`), never part of active `connections` or `count`.

In auto mode the session may recover a dead binding on its own with bounded
backoff. Confirm the recovered generation before continuing. Manual mode never
recovers on its own; use `reconnect` or `disconnect` and connect again.

Candidate scope for `get_targets`: it lists live plugin and native runtime
socket paths across all projects without verifying identity. Verify the
project root and pid with `list_instances`, `resolve_instance` or
`inspect_instance`, and stop automatic selection when more than one candidate
matches instead of picking the first one.

A recovery hint never authorizes automatic replay of execution requests: after
reconnecting, re-check the generation, target and state, and let the caller
decide whether to re-run an operation (for timed-out `exec_lua`, re-read state
first; the code may still be running).

## Server build and managed HTTP service provenance

`debug_get_environment` reports target Neovim fields and a separate
`server_build` object for the MCP server process (`version`, `git_sha`,
`git_dirty` and `dirty` — `dirty` is null when Git is unknown, never assumed
clean — plus `built_time_source`, `catalog_version`, `catalog_digest`,
`startup_exe_digest`, `current_exe_digest` and `stale_binary`). `stale_binary`
compares the startup executable digest with the current digest of the
executable file on disk; null means unknown, not fresh.

Skill installs write an atomic per-skill manifest `.nvim-pilot-skill.json`
inside each installed skill directory. A locally modified file reports
`modified` and a legacy install without a manifest reports `unknown` — neither
counts as up to date. Re-run `skills install --dir <dir> --force` to converge
after inspection.

When the CLI advertises the `service` subcommand:

- `nvim-pilot service status --json` lists current-user HTTP and stdio
  processes, verified startup records (matched by PID and start marker),
  build digests and `stale_binary` plus per-skill status in both default per-user
  skill roots (agents and Claude, or `--skills-dir` overrides).
  Old processes without a startup record are still listed with unknown
  startup digest. Never read full command lines, environment or tokens from
  it (it never prints them).
- `nvim-pilot service restart --pid <pid>` (explicit; also needs `--manager`
  only when non-default or `--state-dir` when non-default) restarts only a
  verified current-user HTTP service under the install script's fixed
  systemd/launchd identifiers. It verifies the service definition, binary,
  owner and listener, drains in-flight requests through the local
  token-authenticated control socket, then invokes the manager and verifies
  the new process, build digest and listen address. It never restarts stdio
  or unverified processes and never sends raw signals.
- Stop on ambiguity (`ambiguous_target` — pass `--pid`), PID/start-marker
  mismatch, definition mismatch, missing drain support (`drain_unsupported`
  with `manual_upgrade_required`: report manual upgrade guidance, never
  kill), or drain timeout (`drain_timeout`: server resumed accepting; do not
  force restart). If `restart_verify_failed` is returned, follow its
  `actionable_guidance` before retrying anything. After a successful
  restart, every existing HTTP MCP session must be re-initialized.

## Sessions

HTTP sessions do not inherit each other's manual bindings. A connection made
in one session is invisible to another, and closing one session must not
disturb the other. After a session is recreated, rediscover the instance;
do not reuse a raw connection ID from an earlier conversation.

## Output

State the evidence, not just "connected":

- `connection_id` and target;
- PID, working directory, configuration root and entry;
- buffer, window and cursor;
- tool names that are actually available.

If a resource or tool is missing, say what could not be read and what remains
unverified.

## Limits

- Discovery cannot enumerate a target the operating system does not expose: a
  remote Neovim, a restricted container, or a platform without a runtime
  directory must be reported by the user as an explicit address.
- The connection ID identifies a target string, not a project or a buffer.
  The generation, not the ID, proves that the channel is still the one you
  validated.
- This skill does not prove that a client-side registration is valid; that is
  checked by the client's own configuration commands.
