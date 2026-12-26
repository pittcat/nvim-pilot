# Shared UI automation guidance

This reference is distributed as `references/ui-automation.md` inside each
role skill (`nvim-pilot`, `nvim-debug`, `nvim-plugin-dev`, `nvim-theme-dev`,
`nvim-config-fix`). It holds the common backend selection, scenarios,
parameters, failure evidence and offline trace rules; each skill keeps its
own scope and safety rules.

## Backends and capabilities

`debug_sandbox` plan/create report `ui_backend`, `refresh_basis`,
`capabilities.supports` and, for the external backend,
`capabilities.availability` with a per-item `available` flag and reason. Check
them before selecting a step; an unsupported capability fails before side
effects and never silently falls back to another backend.

| Backend | Use for | Refresh basis | Notes |
| --- | --- | --- | --- |
| `persistent` | normal UI, floating windows, colors and focus checks | `flush` (complete redraw) | native grid cells, float geometry, mode and cursor assertions; screen resources and subscriptions |
| `temporary` | one-shot legacy sampling | `flush` | unchanged old behavior; not exposed as a screen resource |
| `agent_tty` | optional terminal TUI checks through the separately installed `agent-tty` CLI | `demand_snapshot` | numbered sampled snapshots, on-demand wait; no continuous frames/subscriptions, no frame float-geometry or mode assertions |

- Choose `persistent` for plugin, config and theme verification. `nvim-theme-dev`
  uses only native persistent frames for color attributes; `agent_tty`
  snapshots and `temporary` frames never provide color attributes.
- Choose `agent_tty` only explicitly and after explaining that it requires the
  released CLI (0.5.x), may record terminal transcripts/input, and needs
  explicit confirmation. Missing CLI, incompatible version, missing renderer
  or missing screenshot/recording capability must be reported with the
  returned reason; never substitute another backend. Core text capabilities
  can work while screenshot/recording is unavailable.
- When `agent_tty` preflight or create fails with `cli_missing` or an
  incompatible CLI/protocol version, report the `failure_code` (or
  `failure.code` in the plan), the reason and the returned `remediation`
  object. Show the user `remediation.command`
  (`npm install -g agent-tty@0.5.0`), its prerequisites, verified platform and
  the fact that installing is the user's decision; never execute an install or
  download yourself. Let the user choose between installing the released CLI
  and selecting the native `persistent`/`temporary` backend.
- `agent_tty` always requires `confirm_trusted: true` and the exact
  `trust_digest` from `plan`, including clean mode. A CLI version change
  between plan and create invalidates the digest.
- Removed `pty`/`kitty` backends and the old `terminal` selection field are
  rejected before side effects with migration hints; removed actions
  `terminal_input`/`terminal_resize` point to `input`/`resize`.

## Batch interaction

Drive an interaction in one `debug_sandbox` `action: "run"` step list. The
run stops at the first failing step and reports `failed_index` and
`failure_context`; later steps are not executed. Prefer this over repeated
polling or fixed sleeps.

```json
{
  "action": "run",
  "experiment_id": "exp-0001",
  "steps": [
    {"type": "keys", "keys": "ihello<Esc>"},
    {"type": "screen_wait", "condition": "text_present", "text": "hello", "timeout_ms": 2000},
    {"type": "screen_assert", "frame_id": "step:1", "line": 0, "col": 0, "text_at": "hello"}
  ]
}
```

Frame references:

- Explicit `frame_id` names one immutable frame; a missing, evicted
  (32 frames / 16 MiB) or stale-generation reference fails instead of
  falling back to the latest frame.
- Inside one run, `frame_id`, `since`, `base` and `target` accept `step:N`
  where `N` is the zero-based index of a completed frame-producing step
  (`screen`, `screen_wait`, or an `agent_tty` `resize`). Forward references,
  non-frame steps and references from another run are rejected.
- A successful `screen_wait` keeps the matched frame id; later assertions on
  that reference still inspect the matched frame even if the screen changed.

Waiting semantics:

- `text_present` / `text_absent` check the current complete frame first, then
  each published frame in order. `text_absent` only proves absence in the
  current complete frame; to prove "appeared then disappeared", wait for
  appearance first.
- `changed` compares against the named `since`/`base` frame (or the frame at
  wait start). `next_refresh` follows the backend's `refresh_basis`; for
  `agent_tty` it requires a newer numbered snapshot, not a guessed redraw.
- `idle` requires the full quiet window from the later of wait start and the
  last observable refresh.
- Destroying the experiment wakes waiters with cancellation. A closed
  `agent_tty` session or process reports `source_lost`, not text absence.
- For `agent_tty`, an external wait checks the actual snapshot and sequence
  after waiting; a stale sequence is rejected and never treated as a match.

## Semantic locators and editor actions

Query, wait, assert and keys steps accept an optional `locator` with window,
buffer, filetype, float, relative, anchor, float_title, bufname_contains,
focused and mode conditions. Resolution is read-only RPC:

- Zero matches wait until the remaining step deadline, then return
  `locator_timeout`; all code waits within the same deadline and never repeats
  an action with a new timeout.
- Multiple matches return `error_type: "locator_ambiguous"` with candidate
  windows; narrow the locator or wait for the unique match. Never guess.
- A closed window handle returns `stale_window_handle`; focus and mode
  mismatches return `locator_focus_mismatch` / `locator_mode_mismatch`.
  For `keys`, the target and focus are checked before input and a failed
  locator performs no input.
- Explicit `normal`/`insert` key modes keep Neovim editor semantics through
  RPC. Only `input` keys or the `input` action send terminal keys through the
  managed terminal; never present explicit editor operations as terminal
  key tests. Terminal text assertions use frames; semantic property
  assertions use RPC queries/assertions and are not mixed.

## Regions, columns and matching

- `region` is zero-based, right-open: `row`, `col`, `width`, `height`.
  Width and height must be positive and the rectangle must fit completely
  inside the frame. Starting or ending inside a wide-character continuation
  cell returns `region_boundary`; it is never silently expanded. A region read
  returns `range`/`region`, region `width`/`height`, `row_count`, exact
  `lines` (spaces preserved inside the rectangle), `frame_size` and the fixed
  `frame_id`.
- `line` + `col` keeps the legacy single-cell meaning. `text_at` with `line`
  and `col` checks literal continuous text starting at that display column
  (spaces preserved; no regex). It rejects a continuation column with
  `wide_char_boundary` and does not change old single-cell assertions.
- `pattern` and `text` are mutually exclusive. `pattern` is a regular
  expression matched per line inside the screen or region; matching never
  spans lines. Pattern size is limited to 4 KiB and compiled size to 1 MiB.
  Invalid, oversized or conflicting arguments fail before the step executes.
  Coordinate `text_at` is literal only.
- Persistent frames use grid cells (`columns_source: "grid"`). `agent_tty`
  frames occupy display columns derived from snapshot text
  (`columns_source: "snapshot_text_width"`). If a backend lacks a column layer
  or geometry, report it missing instead of inferring it from tail-trimmed
  text.

## Failure evidence and recovery

A failed assertion or timeout returns evidence from the same frame, not a
later re-read:

- `frame_id`, `backend`, `step`, `position` (region or line/col), `expected`,
  `actual`, `elapsed_ms` and `excerpt` (at most 5 lines / 4 KiB, UTF-8 safe,
  truncated flag, never containing text outside a requested region).
- A timeout with no complete frame sets `has_evidence: false`, `excerpt: null`
  and `actual: null`.
- Run failures add `failure_context` (and per-step `context`): failure status,
  message, expected/actual, an authorized `source_location` with relative path,
  line and bounded snippet, bounded Lua messages, explicit event gaps and any
  explicitly supplied reduction/recording relations. Paths outside the
  experiment's files are not attributed or echoed; event gaps never imply
  causality.
- `agent_tty` resize compares the sampled snapshot with RPC-confirmed screen
  text. Visual trust is unverified from resize start until dimensions,
  snapshot sequence and screen text agree; if they differ or the operation
  lock is busy, both evidences, `visual_verified: false` and `visual_issue`
  are returned and visual assertions fail with `visual_evidence_incomplete`.
  Do not send a redraw key automatically to hide the difference.
- Business failures (`verdict: "fail"` / `"invalid"`, step status `failed` /
  `timeout` / `error`) are returned in the structured result with stable
  `error_type` values. Invalid arguments, unsupported action-level
  capabilities and authorization failures stay JSON-RPC errors with
  `data.error_type`; they are not disguised as successful structured results.
- Input is sent at most once. Partial/unknown delivery reports accepted bytes
  and `uncertain` with `auto_retry: false`; do not replay input. `recover`
  sends one explicitly chosen whitelisted control key and never replays prior
  input. Explicit `normal`/`insert` editor operations are not terminal input.
- Unsupported capabilities (for example continuous `agent_tty` frames, float
  geometry or mode on terminal snapshots, or color attributes on non-persistent
  frames) fail with `error_type: "unsupported_capability"` and the capability
  name.

## Media evidence

- `capture` exports a PNG screenshot on `agent_tty`; `read_image` returns its
  bytes in the owning MCP session only, after the JSON metadata block.
  `export_recording` exports a WebM into the server-controlled directory and
  returns an expiring media reference; `read_media` reads it before expiry.
  The WebM container structure (DocType, video track, media cluster) is
  validated, not just its magic bytes; corrupt, truncated, symlinked or
  escaped artifacts are rejected.
- A `run` with `capture_on_failure: true` attempts a screenshot only after a
  failed step. If capture fails, an `evidence_gap` warning is reported and
  the original assertion result/verdict remains unchanged.
- Report missing media, renderer or permission as unverified instead of
  accepting blank images or substituting another backend.

## Offline trace record and viewer

Use `debug_trace_record` for explicit, authorized failure evidence:

1. Call `action: "plan"` with `experiment_id`, `include_text_frames` (default
   true), optional `include_media`, and bounded `ttl_ms`, `max_bytes`,
   `max_events`. Show the private storage warning: exported HTML cannot be
   withdrawn after sharing.
2. Call `action: "start"` with `confirm_trusted: true`, the plan's `plan_id`
   and `trust_digest`; run the reproducing steps; call `action: "stop"`.
   Stop returns `package_id`, `package_path`, `sha256`, integrity counts and
   explicit gaps; stop is idempotent. `revoke` clears unpublished data and
   prevents publishing. Recording never changes step verdicts. With
   `include_media`, stop attaches a validated PNG and (when declared) the WebM
   recording, reporting unavailable media as a gap. Raw variable values and
   absolute host paths are redacted from every archive entry; assertions keep
   a non-reversible actual-value summary.
3. Validate, export and compare offline with the installed
   `nvim-pilot trace validate`, `trace export` and `trace compare` CLI. Exit 0 is complete, 4 is
   incomplete but viewable, 3 invalid archive, 5 I/O or existing output,
   2 arguments. The HTML is self-contained with a strict CSP (no network),
   opens on the first failure, supports keyboard/step navigation, shows
   before/after frames, assertions, source locations, gap markers and
   logical comparison pairings. Media is delivered as a sibling attachment
   named in the page metadata, never loaded by the page.

## Structured results, resources and old clients

- `debug_sandbox`, `debug_reproduce_issue`, `debug_ui` and
  `debug_trace_record` declare `outputSchema` and return `structuredContent`
  generated from the same envelope object as the JSON text block. Old
  text-only clients keep working; new clients can read `structuredContent`
  directly without parsing text.
- `read_image` preserves content order: the JSON metadata text block first,
  then the MCP image block. `structuredContent` contains only metadata, never
  image bytes. Refused live operations return an error without screen content.
- Screen resources exist only for active managed experiments of the current
  session (`persistent` and `agent_tty`; not `temporary`):
  `nvim://sandbox/{encoded_id}/screen` and
  `nvim://sandbox/{encoded_id}/frames/{encoded_frame_id}`. Each path segment is
  percent-encoded once; extra segments, malformed escapes and double-encoded
  segments are rejected. For `agent_tty` reads take a fresh numbered snapshot
  on demand (`sampled: true`, `continuous: false`); no continuous stream is
  promised.
- Screen reads are read-only: they do not renew the sandbox TTL and do not
  produce input. Resource text uses the 256 KiB frame budget; when truncated,
  use the returned `frame_id` and `next_cursor` with `screen` fixed-frame
  pagination. Fixed frames stay immutable across refreshes; evicted frames
  fail explicitly.
- Subscribe only to `.../screen` on persistent experiments; fixed frames are
  not subscribable and `agent_tty` continuous subscriptions fail explicitly
  with `unsupported_capability`. Duplicate subscriptions share one listener,
  static screens emit no duplicate notifications, bursts coalesce to the
  latest state; always re-read the resource after a notification.
  Unsubscribe/cancel, destroy, TTL expiry and disconnect stop watchers.
- Sessions are isolated: another HTTP session or stdio process cannot read,
  subscribe or cancel your sandbox resources or media.

## Color evidence from fixed frames

- Use `theme_get_screen` for explicit color evidence on a persistent sandbox
  frame. It reads only experiments owned by the current session, does not
  trigger terminal synchronization and does not renew the experiment lease.
  `agent_tty`, `temporary` and color-less frames report
  `unsupported_capability`.
- Read the returned `frame_id`, `frame_size`, `region`, `cursor`,
  `grid_default_colors` and `grid_background` separately from `attributes`.
  Per-line runs carry display columns, widths, text and `hl_id`; the page
  attribute dictionary resolves each referenced id with foreground/background/
  special colors, styles and reverse applied last. Missing or undefined ids
  stay `unknown` with a reason. Cursor evidence is grid coordinates only:
  do not infer pixels under or around the cursor.
- `region` uses the same zero-based right-open `FrameRegion` rectangle as
  screen steps. A rectangle starting or ending inside a wide-character
  continuation cell returns `region_boundary`, never a silently shifted
  column.
- Page with `cursor` only on the resolved fixed frame: the continuation is
  bound to that frame and its parameters, and a newer frame can never mix
  into older pages. Frame eviction, stale generations, cross-experiment
  frames, closed or expired experiments report explicit error types instead
  of falling back to the latest frame.
- Never compare raw highlight attribute ids across frames or restarts:
  Neovim may reuse an id for a different definition. Compare resolved colors
  and styles; if text or layout differs, report that frames are not directly
  comparable before concluding anything about color.
- Feed explicit foreground/background evidence to `theme_check_contrast`
  with source labels and optional group/frame ids. Unknown or transparent
  evidence returns `unknown`; the result covers only supplied pairs.

## Live capture UI scope

`debug_session` with the `ui` capture scope attaches the server's own
temporary frame observer after the target's local capture confirmation. It is
observation-only: it never grants `debug_ui` input permission and never
attaches when the user denies or when the schema lacks the scope. Stopping
releases the observer and freezes only the timeline and already captured
copy; revocation, expiry, disconnect or target replacement invalidates reads
and waits immediately. Use `debug_sandbox` for repeatable visual scenarios
with waits, assertions and diffs, and use `debug_ui` only with separate
explicit target/permission consent. Never use capture or a captured frame to
bypass a `debug_ui` refusal.

## Compatibility and migration

- Legacy temporary screen steps keep working with no new required fields:
  `screen`, `screen_wait` with `text`, `screen_diff`, `screen_assert` with
  line/col or float geometry.
- Old clients read `content[0].text`; new clients read `structuredContent`.
  Both decode to the same object for structured debug tools.
- The migration from removed terminal fields is: omit backend/`temporary` or
  `persistent` unchanged; explicit terminal testing requires
  `ui_backend: "agent_tty"` with confirmation; removed `pty`/`kitty`,
  `terminal`, `terminal_input` and `terminal_resize` are rejected with
  replacement hints. Real desktop/Kitty pixel capture has no replacement.
- Keep `debug_ui` scoped to an explicitly approved target, permission set and
  finite TTL. Never bypass a live refusal with `exec_lua`.

## Working-instance visible fault workflow

When the symptom is what the screen shows (text reconstruction, floating
windows, cursor/mode, menu state), collect frame evidence instead of
inferring from buffer text alone:

1. Prefer an isolated experiment. For a repeated interaction use
   `debug_sandbox` with `ui_backend: "persistent"`; for a one-off legacy
   snapshot use the default temporary `screen` step. Read the initial frame,
   send keys or run the interaction, then use `screen_wait` (`text_present`,
   `text_absent`, `next_refresh`, `changed`, `idle`) rather than fixed sleeps.
   Compare frames with `screen_diff` against an explicit baseline and fail
   with `screen_assert` (which also reports current-page float geometry and
   z-order occlusion). A timeout reports the condition and the last trusted
   frame; a stale or evicted frame reference must be reported and rebuilt,
   not silently replaced.
2. On the working instance, do not attach a grid UI without authorization.
   Use `debug_ui` only after the user explicitly approves the exact target and
   `observe`/`input` scope through the local `nvim-pilot.ui` prompt; detect
   revocation/expiry/disconnect as authorization failure. Never bypass a
   refusal with `exec_lua`.
3. For terminal TUI faults or when RPC is blocked, ask before using the
   optional `agent_tty` backend: show its plan, CLI/version capability
   availability, transcript warning and digest; use `observe_terminal`,
   `capture`/`read_media` and `recover` through the independent control path;
   report unavailable CLI/renderer/media and missing glyphs as gaps. For
   `cli_missing`/version failures, show the returned `remediation.command` and
   ask the user whether to install it. Never auto-install the CLI or fall back
   from a failed backend.
4. For plugin/config faults use `debug_check_health` summary to distinguish
   missing installation, not-collected probes, partial failure and real
   errors; keep startup messages, provenance and duplicate counts.

## Regression evidence for UI faults

When a UI fault is minimized into a permanent regression, assert the plugin's
own completion signal with a bounded deadline and then read the independent
window/floating state; do not substitute main-grid text for floating-window
evidence. Generated mini.test files from `debug_reduce_repro export` use
explicit sizes, real input keys and fail-able assertions, and run offline with
`NVIM_PLUGIN_DEPS`. A missing capability (for example unavailable float
geometry or color attributes on a terminal snapshot) must be reported as
missing, never reconstructed from text.

## Managed reload assertions and trace correlation

For managed targets (`nvim-pilot.toml`, embedded Cockpit), do not accept an
old frame that merely contains the expected text as proof of a reload. Submit
one `cockpit` `iterate` with the business `marker` (checked in the target's
`snapshot()` probe) and, when the target declares UI, `visible_marker`; the
server asserts that marker on one newly produced frame with a same-frame
`screen_assert`. `ui_assertion_failed`/`stale_frame` means the new frame did
not prove the change, even if the prior screen looked healthy. Read the managed development reference
(installed with nvim-plugin-dev and nvim-pilot) for trigger selection,
marker/probe rules, failure routing and cleanup. When an authorized `debug_trace_record` is active,
iterate records a versioned correlation entry linking the operation to the
exact `frame_id`, run, generation, revision and event seq range; missing frames
or events appear as explicit gaps and are never guessed from timing.
