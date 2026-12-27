# Capability selection guide

Select rows from this table after reading the plugin's public contract,
entry points, tests, `tests/scenarios/` files and relevant source. A plugin
can match several rows. For every chosen row, write the precondition, at
least one operation sequence, the falsifiable criterion and how to handle a
result that cannot be verified. Templates are starting points only; ordinary
plugins do not need to migrate to Forge.

Before any interference, run a normal baseline for the same scenario. If the
baseline fails, report it separately and do not attribute later failures to
the interference.

| Capability and typical plugins | Interference operations | Criteria | First-release coverage |
|---|---|---|---|
| Floating window, picker, panel | Repeated input, shrink window, close and reopen | Current-frame content matches count; after close the original window really receives input | tui automation |
| Streaming chat, completion | Cancel A after first chunk, start B, then deliver A's tail | No A marker in B; old callbacks cannot rewrite new state | agent automation |
| RPC, language-service client | Two requests returned out of order, split, late after timeout, subprocess exit | Results belong to the right ID; callbacks at most once; pending requests converge | rpc local stdio automation |
| Lifecycle and resources | Many open/close rounds, delete associated buffers, trigger callbacks | Compare against post-warm baseline; inspect attributable windows, subscriptions, timers and subprocesses | six templates select resources by matrix |
| Editing enhancement | Multibyte input, read-only buffer, undo/redo | Compare text, cursor and agreed undo boundaries | Skill selection guide |
| File tree, Git | Rename inside temp dir, file disappears, stand-in command fails | Error visible; untouched sentinel files unchanged; next operation works | Skill selection guide |
| Theme, status line | Switch background, window and highlights, then restore | Check highlight attributes, invalidation and refresh against plugin contract | Skill selection guide |
| Lua library | Empty input, boundary values, invalid types, repeated calls | Check return values, errors and whether inputs were modified against public API | library automation |
| Configuration and commands | Commit valid config then an invalid value | Configuration preserved; command still works | basic automation |
| External command | Bad JSON, timeout, cancel then rerun | Correct terminal state and no leftover child process | cli automation |

## Prerequisites and sequences

Each entry below gives the minimum prerequisite and one starting sequence.
Adapt the values to the plugin's public contract and record the exact values
used.

### Floating window / picker / panel

- **Prerequisite:** an isolated experiment with a persistent Grid at a fixed
  size; two ordinary windows with sentinel buffers; source window, buffer,
  cursor and mode recorded.
- **Sequence:** open panel → press increment/reset keys → resize to a smaller
  still-valid size → close → inspect current window, buffer, cursor and mode →
  enter insert mode with a unique marker and exit → verify only the source
  buffer changed → reopen and verify initial state.
- **Unverifiable:** if the current frame is stale, the terminal backend lacks
  required capability, or a key arrives after the cancellation/close window,
  mark the step `unverified` and retry in a fresh instance; never judge from
  an old frame or an internal-only probe.

### Streaming chat / completion

- **Prerequisite:** an isolated experiment; a controllable local transport or
  fixture with explicit event barriers; two separate session objects A and B.
- **Sequence:** start A → deliver first chunk → cancel A (by UI key when
  applicable) and confirm cancelled terminal state → start B → deliver A's
  late tail and delayed end event through the old path → assert B's model,
  current frame and terminal state contain no A marker → finish B normally.
- **Unverifiable:** if the stand-in never delivers the late event, record the
  ownership check as `unverified` rather than passed. Offline regression
  verifies data ownership; MCP additionally verifies the screen.

### RPC / language-service client

- **Prerequisite:** local stdio mock server with predefined deterministic
  modes only; explicit request IDs; event barriers or queued responses, not
  guessed sleeps.
- **Sequence:** send request ID 1 (deferred) → send request ID 2 (answered
  first) → flush ID 1 → callback mapping is by ID → send duplicate response
  for one ID → callback invoked once → request timeout then late response →
  ignored for final state and tracked as late → crash/exit server with a
  pending request → every pending callback reaches a terminal transport error
  → start a new client and make a normal request.
- **Unverifiable:** no valid server or pipe observation, missing capability to
  inject the event, or a timeout with no promised deadline; report `unverified`
  or `blocked` accordingly.

### Lifecycle and resources

- **Prerequisite:** isolated experiment with a baseline snapshot of windows,
  buffers, commands, keymaps, autocmds, listeners, timers, child PIDs and
  handles after one warm-up cycle.
- **Sequence:** run multiple open/close or start/stop cycles; force-close an
  associated window/buffer; trigger a deferred callback after close; wait for
  the real completion signal; compare resource counts with warm baseline.
- **Unverifiable:** resource ownership cannot be established, process/handle
  counts cannot be observed, or cleanup confirmation is missing; keep the
  affected item in the applicable denominator as `unverified`/`blocked`.

### Editing enhancement

- **Prerequisite:** isolated experiment copy with synthetic buffers and
  read-only/multibyte/undo cases.
- **Sequence:** insert multibyte text, attempt edit in a read-only buffer,
  perform undo/redo and compare text, cursor and undo boundary; repeat with
  plugin mapping or command.
- **Unverifiable:** UI/terminal event missing or expected undo boundary not
  documented; list conflict with docs and pending confirmation instead of
  asserting it.

### File tree / Git

- **Prerequisite:** temp directory with sentinel files and a local stand-in
  command; never point at the user's repository.
- **Sequence:** rename a file, delete a file, make the stand-in fail with a
  bad output/nonzero exit, then check visible error, sentinel untouched and a
  following normal operation.
- **Unverifiable:** external service missing, no sentinel observation, or
  failure came from the stand-in rather than the plugin; report `blocked` or
  `unverified`.

### Theme / status line

- **Prerequisite:** persistent Grid experiment; capture resolved highlight
  attributes before change.
- **Sequence:** switch background/window/highlight groups, inspect resolved
  semantic groups and refresh behavior, restore original and compare against
  baseline.
- **Unverifiable:** missing color/attribute observation or renderer mismatch;
  report missing capability instead of approximating from text.

### Lua library

- **Prerequisite:** project module loaded from the isolated copy; for pure Lua
  also a Lua 5.1/LuaJIT interpreter without `vim`.
- **Sequence:** run empty input, boundary values (min/max/zero/one/off-by-one),
  non-finite numbers where relevant, invalid types, repeated calls; compare
  return values, error fragments and input immutability; repeat split/rejoin
  and weak-reference retention checks.
- **Unverifiable:** missing pure interpreter; report the environment gap and
  still run the Neovim host separately.

### Configuration and commands

- **Prerequisite:** isolated child Neovim with plugin entry loaded exactly
  once and notification capture.
- **Sequence:** apply valid config → submit unknown field/wrong type → verify
  original config and status copy isolation → run command and check one
  notification with the new value → reload module/entry and verify command
  still works without accumulating commands or listeners.
- **Unverifiable:** notification/command observation unavailable or reload
  guard semantics unknown; record the gap, not a pass.

### External command

- **Prerequisite:** local mock executable/script providing bad JSON, wrong
  field type, sleep/timeout, cancel and nonzero exit modes, plus success.
- **Sequence:** pass arguments with spaces/metacharacters as single argv items
  → bad JSON/wrong type rejected with no success result → issue cancel and
  concurrent cancel → wait for process signal/exit and OS-level pid check →
  run one normal request successfully → remove executable and retry after
  restoring configuration.
- **Unverifiable:** cannot observe child exit or process ownership; mark the
  cleanup/resource item `blocked` or `unverified`.

## Multi-component and cross-boundary capabilities

A project that combines several templates' capabilities (for example a
same-repo CLI binary plus plugin, pure core plus command adapter, or RPC/agent
service plus session UI) matches **several rows above plus the cross-boundary
rows below**. Read ./docs/architecture.md (or the project's component contract
document) and .agents/rules/composition.md to find actual artifact paths,
process owners, contracts and exclusions. Keep the project's single template
metadata unchanged.

| Cross-boundary capability | Interference operations | Falsifiable criteria | Evidence / stand-in notes |
|---|---|---|---|
| Plugin ↔ real in-repo CLI or external binary | Replace configured path with missing path or stale/wrong-schema artifact, put decoy older binary on PATH, query with spaces and multi-byte text, slow run A then fast B, cancel mid-run | Plugin resolves the configured real artifact (not PATH decoy and not mock script); missing/stale artifact yields explicit error (`spawn_error`/`exit_error`/`invalid_output`) with no mock fallback; terminal CLI, Lua API and editor command return matching semantic items for identical input; late A never overwrites B; cancelled child PIDs are reaped at OS level | Run real binary directly for baseline. Stand-ins such as `scripts/mock_cli.lua` are for fault tests only and must be labeled. If real binary is missing/unbuilt, mark real rows blocked/unverified — never substitute mock |
| Pure core ↔ editor adapter | Call core with invalid types/unknown keys, mutate returned table, call repeated setup, reload module and invoke command again | Core runs without `vim` (when pure Lua promised) and without mutating inputs; invalid setup leaves prior config intact; one command/listener after repeated setup and reload; adapter command result equals core result for multi-byte input | Pure spec runs in plain Lua 5.1/LuaJIT or `nvim -u NONE -l` without `vim` globals |
| Long-lived service ↔ session/UI client | Kill/restart session-owned service mid-request, disconnect/reconnect external service, close UI with reply in flight, session A cancel then session B then deliver A's tail | Pending requests converge to explicit terminal state (no hang, callback at most once); new request after owned service restart succeeds with fresh ID; plugin disconnect/teardown never kills pre-existing external service; closed UI keeps focus/cursor on source window and late reply does not redraw it; B contains no A text | Use explicit event barriers for tail delivery; if stand-in never delivered A's tail, mark tail-delivery assertion unverified |

### Cross-boundary: plugin ↔ real CLI / artifact identity

- **Prerequisite:** real built artifact path recorded, standalone terminal
  baseline executed with sample and spaces/multi-byte input; two normal
  windows recorded when editor command/panel is involved; a controlled decoy
  or stale binary prepared only in a temporary directory.
- **Sequence:** run terminal binary with exact argv/cwd → run plugin Lua API
  with explicit `executable` absolute path and same cwd/query → run editor
  command/UI and compare items → point config at missing path (expect explicit
  spawn error, zero mock items) → point config at stale/wrong-schema binary in
  temp dir (expect invalid output or exit error) → restore correct path and
  verify pass again → start slow run A then run B so A finishes last and assert
  B's result/panel is unchanged.
- **Cleanup check:** after cancel and teardown, confirm spawned direct child
  PIDs exited (OS-level check) and no timers remain; confirm pre-existing
  processes with the same binary name started outside the test are still alive.
- **Unverifiable:** real build toolchain missing or binary never built → report
  real-integration cells `blocked`/`unverified` and run only pure Lua/mock unit
  cells separately labeled. No OS-level PID observation → resource cell
  unverified, never pass on handle flags alone.

### Cross-boundary: service ↔ session / UI ownership and restart

- **Prerequisite:** documented protocol/framing (do not apply JSON-RPC
  Content-Length assertions to a non-JSON-RPC service), explicit ownership
  label (spawned-by-session vs pre-existing external service) and recorded
  pending request count baseline.
- **Sequence:** establish normal request/response baseline → start request and
  exit session-owned service (or disconnect) → assert all pending callbacks
  reach terminal error once → restart owned service (or reconnect transport)
  and issue fresh request → assert fresh response matches new ID → for session
  A cancel + session B start, deliver A's tail chunk and duplicate done event
  through barrier transport → assert B model/frame unchanged and B completes
  normally → close UI while request in flight → verify focus/cursor restored
  and late response does not mutate closed window.
- **Unverifiable:** external service shared with user → never kill it to
  simulate crash; test restart only against an owned temp service instance and
  mark external-service crash restart `not_applicable` (external process not
  owned) or `unverified` per reconnect contract, with basis recorded.

## Repeated setup and state retention

Whether repeated `setup` must be idempotent and whether reopening preserves
state are decided by the plugin's public contract, README/help or existing
tests. If the contract is silent, record both observations and mark the
product expectation pending confirmation; never turn a guess into a CI
assertion.

## Unverifiable result handling

- Missing authorization, tool, dependency or observation channel: stop the
  affected variant and report `blocked`/`unverified` with the exact reason.
- Missed cancellation window, stale frame or event arrival uncertainty: use a
  fresh instance and explicit barrier; the attempt is `unverified`, never a
  pass.
- Budget exhausted: return `not_run`/unfinished with the remaining steps and
  actual consumption; do not mark the remaining coverage as passed.
- Cleanup cannot be confirmed: report residual PID/directory and keep cleanup
  state separate from the behavior verdict.
