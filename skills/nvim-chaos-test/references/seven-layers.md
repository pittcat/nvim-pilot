# Seven-layer acceptance model

Evaluate every template or plugin capability across seven layers. Each
applicable cell must cite a scenario ID, at least one independent assertion
and one piece of evidence. One sequence may verify several layers, but keep
per-layer results separate in the report. A cell may be marked
`not_applicable` only when the capability genuinely does not exist and the
basis is recorded. Missing dependency, missing permission, unobservable state
or exhausted budget stays in the applicable denominator as
`unverified`/`blocked`.

## Composed and multi-component projects

When a project combines capabilities from more than one template (for example
`cli` + `tui`, `basic` + `library` or `agent` + `rpc` + UI), `.nvim-forge.json`
and `chaos.json` still describe one base template. Do not change the recorded
template ID, do not invent extra template IDs as matrix columns, and do not
run another template's generator into the project.

Instead evaluate the same seven layers twice and keep both summaries:
1. **Per component/capability:** map each capability to the applicable rows of
   `capabilities.md` and use this matrix's matching template column or closest
   archetype column as a reference rubric. A layer is `not_applicable` only
   when that capability genuinely lacks it (with basis, e.g. pure Lua library
   without UI); a UI added to `cli` makes UI/交互 applicable even though the
   `cli` matrix column marks some UI cells not applicable for the plain default.
2. **Cross-boundary layer checks** between components (report under explicit
   component/capability scenario IDs with the same `coverage` and `pass_rate`
   rules and the same seven layer names):
   - **UI (界面/UI):** cross-process result renders on the current frame after
     the matching run ID; stale frame not used; closed window leaves focus and
     cursor on source window.
   - **交互 (Interaction):** repeated command/cancel/reopen cycles trigger one
     action each; keys after close reach the source buffer, not a hidden panel.
   - **状态 (State):** old CLI/service response or cancelled session A's tail
     never overwrites new run/session B; config copies remain isolated.
   - **协议 (Protocol):** argv stays single items with spaces/UTF-8; real
     artifact schema validated; non-JSON-RPC services are judged by their real
     framing contract, not Content-Length tests.
   - **生命周期 (Lifecycle):** repeated setup/reload keeps one entry; service
     restart or reconnect allows new requests and old client/session callbacks
     are retired.
   - **资源 (Resources):** owned child PIDs, pipes and timers return to warm
     baseline after cancel/exit; pre-existing external services stay running
     and untouched.
   - **环境 (Environment):** missing or stale/incompatible built binary gives a
     clear terminal error with no PATH decoy or mock fallback, and recovers
     when the correct artifact is restored; missing build toolchain marks
     affected checks `blocked`/`unverified`, not passed.

## Matrix

| Layer | basic | library | cli | tui | agent | rpc |
|---|---|---|---|---|---|---|
| UI | Notification shows latest prefix | Not applicable, no UI | Success and error prompts match this result | Shrinking does not hide count; close restores focus and cursor | Text freezes after stop; new session has no old text | Status prompt matches public state |
| 交互 | Consecutive commands notify once each | Not applicable, no editor entry | Start, cancel with !, start again completes | Repeated increment/decrement/reset/close; original window editable | Press cancel during output, close/reopen works | Repeated status viewing sends no extra requests |
| 状态 | Modifying status copy does not change actual config | Repeated operations give same result; input unchanged | Old task end does not overwrite new result | Count, parity, display and reopen initial value agree | Old events after cancel cannot change new session | Completed requests leave pending set |
| 协议 | Not applicable, no transport channel | Not applicable, no transport channel | Arguments stay single items; bad JSON and wrong field types rejected | Not applicable, local panel update | Late chunks and duplicate done events produce no second write | Split, out-of-order, duplicate and timeout-late responses handled by ID |
| 生命周期 | First implicit init, repeated setup, command works after reload | Reload module gives same output for same input | Teardown while running then run again | Force-close window then reopen; old callback invalid | Old subscriptions invalid after cancel/destroy/rebuild | New client can request after shutdown |
| 资源 | Reload does not accumulate commands or listeners | Multiple chunk rounds do not retain released input | Cancel and exit release direct child and timers | Windows, temp buffers and listeners return to baseline | Subscriptions and timers released after session | Subprocess, pipes and request timers released |
| 环境 | Unknown field and wrong type do not break old config | Lua 5.1/LuaJIT without `vim` global still runs | Missing executable then restored config retries | Missing morph.nvim gives locatable reason; recovers after install | New session works after stand-in transport failure | Requests reach clear terminal state after local server exits early |

## What each layer means

- **UI.** Observe the latest frame after an operation, not an earlier frame.
  Check content, layout, occlusion, focus, cursor and contracted highlight
  attributes. Combine with editor state queries (window IDs, buffer lines,
  mode, cursor) where the screen alone is ambiguous.
- **Interaction.** Record real keys or commands, mode and the final buffer
  that received input. Repeated actions must produce exactly the contracted
  number of notifications, requests or state updates.
- **State.** Compare the public API and actual editor results. Check copies vs
  shared references, parity/derived display, old-task/new-task ownership and
  pending-set convergence.
- **Protocol.** Record request IDs, chunk order, terminal state and callback
  counts. Split/out-of-order/duplicate/timeout-late cases must resolve by ID;
  a late event must not mutate terminal or newer state.
- **Lifecycle.** Cover initialization, supported reload or recreate, destroy
  and reuse. After an environment fault is cleared, run the normal path again.
  Remove old subscriptions/callbacks when windows or sessions are rebuilt.
- **Resources.** Sample at warm baseline, operation peak and steady state
  after cleanup. Attribute processes, timers, listeners and handles by
  ownership. For memory use multi-round post-GC trends with a control group;
  a single RSS increase is only a clue. Pure Lua can verify released inputs
  with weak references.
- **Environment.** Missing dependency/executable/server or bad config must
  produce a clear reason without destroying previous valid state, and the
  normal path must work after restoration.

## Per-template matrix metadata

Forge templates ship `tests/scenarios/chaos.md` and a machine-readable
`tests/scenarios/chaos.json`. The JSON file maps each layer to either:

- `status: "applicable"` with a unique `scenario_id`, `criteria`,
  `assertions`, `cases` (`file` + `name` for collected native mini.test
  cases) and `evidence`; or
- `status: "not_applicable"` with a non-empty `basis`.

The repository completeness check compares template IDs, exclusive scenarios,
Skill criteria and the 42 matrix cells. Missing cells, missing evidence,
an applicable cell mislabeled `not_applicable`, or a new template without
criteria must fail the gate.

The baseline for each template is a normal-flow scenario and is reported
separately from fault variants. A normal, faulty and insufficient-evidence
sample for a cell describe: at which step the fault occurs, which evidence
suffices to call it a failure, and which outcome can only be marked
`unverified`.

## Summary and rates

For each template report counts per layer and overall:

- `applicable`: cells with status applicable (including unverified/blocked).
- `verified`: applicable cells with valid evidence and passing assertions.
- `failed`: applicable cells with at least one confirmed failure.
- `undetermined`: applicable cells with missing evidence, unobserved steps,
  budget exhaustion or blocked checks.
- `not_applicable`: cells with a confirmed absent capability and basis.

Compute `coverage = verified / applicable` and separately
`pass_rate = verified / (verified + failed)` (or report not enough verified
items when the denominator is zero). Seven layers must all have a recorded
result before the evaluation closes. Claiming full pass is allowed only when
every applicable cell is verified and no cleanup/proof gap remains.
