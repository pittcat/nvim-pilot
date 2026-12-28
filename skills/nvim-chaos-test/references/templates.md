# Forge template criteria and assets

Forge projects ship a normal scenario, a chaos scenario and criteria:
`tests/scenarios/chaos.md` (human/agent steps and expected results) and
`tests/scenarios/chaos.json` (seven-layer matrix with scenario IDs, assertions,
native case names and evidence). `tui` additionally ships
`tests/scenarios/panel.md`; `agent` additionally ships
`tests/scenarios/stream.md`. Existing projects derive scenarios from their
own source/tests instead of being regenerated or migrated.

Native tests are discovered by `scripts/test.lua` from
`tests/{unit,integration,ui}/test_*.lua`. Stable regressions belong in the
matching directory and run through `nvim-pilot test --suite all --json` or
the project's original grouped entry. Local stand-ins live under `scripts/`
or `tests/support/` and use only predefined local modes; they never require
network, accounts or external tools.

| Template | Normal scenario | Chaos scenario / criteria | Local stand-ins and key offline assets |
|---|---|---|---|
| `basic` | `:Command` status notification baseline; see `.agents/rules/testing.md` and `tests/unit/test_config.lua` | `tests/scenarios/chaos.md`, `tests/scenarios/chaos.json` | config/status notification capture and reload checks in `tests/integration/test_plugin.lua` |
| `library` | pure Lua spec and unit baseline | `tests/scenarios/chaos.md`, `tests/scenarios/chaos.json` | `tests/pure_lua_spec.lua` (no `vim`), `tests/unit/test_library.lua` boundary/chunk/weak-ref checks |
| `cli` | demo query roundtrip and smoke | `tests/scenarios/chaos.md`, `tests/scenarios/chaos.json` | `scripts/mock_cli.lua` predefined modes (`badjson`, `wrongtype`, `sleep`, `ignore-term`, `exit`, `signal`, `empty`, `stderr-ok`) and `tests/support/` helpers as needed |
| `tui` | `tests/scenarios/panel.md` normal panel flow and screenshot baseline | `tests/scenarios/chaos.md`, `tests/scenarios/chaos.json` | `morph.nvim` pinned Git runtime dependency; `tests/integration/test_panel.lua`, `tests/ui/test_panel_ui.lua` |
| `agent` | `tests/scenarios/stream.md` normal fixture/mock CLI completion | `tests/scenarios/chaos.md`, `tests/scenarios/chaos.json` | `scripts/mock_agent_cli.lua` normal/fault modes and `tests/support/barrier_transport.lua` explicit event barriers |
| `rpc` | framing roundtrip, stdio echo/add and shutdown baseline | `tests/scenarios/chaos.md`, `tests/scenarios/chaos.json` | `scripts/mock_rpc_server.lua` normal/defer/flush/duplicate/split/crash modes; `tests/unit/test_framing.lua`, `tests/unit/test_client.lua`, `tests/integration/test_stdio_server.lua` |

## Using the criteria

1. Read `tests/scenarios/chaos.json` and the corresponding `.md` first; each
   applicable cell names its `cases` and `evidence`. Run the normal baseline
   scenario (and existing tests) before injecting interference.
2. Pick variants by capability from `capabilities.md`; keep the template's
   seven-layer IDs as the report keys so coverage can be summarized per cell.
3. For each variant, record expected/actual, first failure, observation
   channel and cleanup. When a cell's evidence depends on a real terminal
   frame/focus/key observation, keep that requirement; offline window/buffer
   assertions do not replace the MCP screen conclusion.
4. Temporary defects used to prove detection are applied only to a temporary
   project copy, with the test files frozen. Restore the implementation and
   rerun the same case to verify it passes; never weaken the assertion.
5. A new Forge template is incomplete until its manifest ships a chaos
   scenario, criteria JSON covering all seven layers (with basis for each
   `not_applicable` cell), local stand-ins and collected offline cases. The
   repository completeness gate compares the dynamic template set, Skill
   criteria and the acceptance matrix and fails on missing adaptation.
6. `nvim-forge` remains global-only; the chaos skill is a project-level skill
   installed by nvim-pilot. Never copy the global `nvim-forge` skill into a
   generated project.

## Multi-component and adapted projects

Forge records one base template in .nvim-forge.json and `chaos.json`'s template
field. When a project has been adapted to combine capabilities (CLI + panel,
pure library + command adapter, RPC/agent service + UI, or an external tool
wrapper without a new CLI):

1. Keep `template` in `chaos.json` equal to the base template ID and keep
   existing matrix cells' scenario IDs stable. Never run a second template's
   `init` or rewrite template metadata to claim another template's default
   scenarios exist on disk.
2. Select variants from `capabilities.md` — several capability rows plus its
   `Multi-component and cross-boundary capabilities` section. Use
   `seven-layers.md`'s per-template matrix for matching archetypes and its
   `Composed and multi-component projects` section for cross-boundary layers.
   Report per-component/capability and cross-boundary seven-layer summaries
   alongside the base template matrix, each with its own applicable,
   verified, failed, undetermined and `not_applicable` counts.
3. Ground assertions in the project's own component contracts
   (.agents/rules/composition.md and ./docs/architecture.md): real built
   artifact path (not PATH decoy and not a mock stand-in), cwd and argv
   contract, excluded dependencies/protocols and process ownership. An
   exclusion requested by the user (e.g. morph.nvim removed or non-JSON-RPC
   protocol) means tests built for the excluded implementation are
   `not_applicable` with the exclusion recorded as basis — or replaced by
   tests of the actual chosen implementation. Do not count an unrun required
   real-integration test as `not_applicable` just to pass.
4. Stand-ins under `scripts/` or `tests/support/` still serve fault tests.
   Add cross-boundary regressions as native `tests/{unit,integration,ui}/test_*.lua`
   files run by `scripts/test.lua` or `nvim-pilot test --suite all --json`;
   never add Chaos exploration to default smoke runs. Without MCP or this
   skill's automation, native mini.test cases plus manual isolated scenarios
   still execute the same falsifiable checks and report unobserved items as
   unverified.

## Template-specific pitfalls

- **basic:** validate before mutating config; `status()` must return a deep
  copy; reload must not duplicate command registrations or listeners.
- **library:** no `vim` global in core code; inputs must stay unchanged; chunk
  tail must preserve fewer-than-size trailing elements; weak refs show no
  retention after multiple rounds.
- **cli:** pass arguments as single argv items; classify bad JSON/wrong type
  as `invalid_output`; cancel/timeout must reap direct child processes and
  timers; restore config after missing executable and retry.
- **tui:** close must restore focus/cursor and editable source buffer; reopen
  starts at configured initial value (zero by default); force close then
  immediate reopen must invalidate the old callback; missing `morph.nvim`
  must name the dependency and recovery command without leaking windows.
- **agent:** cancel freezes output, new session has no old text, late chunks
  or duplicate done do not write twice, and old subscriptions/timers are
  released after close/rebuild; fixture failure does not poison later
  sessions.
- **rpc:** responses belong to request IDs even out of order/split/duplicate;
  late responses after timeout do not overwrite terminal state; pending
  callbacks converge when server exits early; shutdown releases child, pipes
  and timers, and a new client can then request.
