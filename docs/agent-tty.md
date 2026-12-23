# Optional agent-tty backend

`nvim-pilot` keeps its native `temporary` and `persistent` Grid backends for
editor tests and can explicitly route terminal observations through the
external [`agent-tty`](https://github.com/coder/agent-tty) CLI. The CLI is
never installed, downloaded or started implicitly. Selecting `ui_backend:
"agent_tty"` probes it with `version --json` and `doctor --json` and reports
each capability with an availability flag and, when missing, a reason.

## Installation and prerequisites

`agent-tty` is optional and separate from `nvim-pilot`. When it is missing,
`debug_sandbox` `plan` reports `status: "unavailable"`, every capability
unavailable with a reason, and `agent_tty.failure.code: "cli_missing"`. The
plan and the `create` refusal both include a `remediation` object:

```json
{
  "action": "install_cli",
  "package": "agent-tty@0.5.0",
  "command": "npm install -g agent-tty@0.5.0",
  "supported_cli": "0.5.x",
  "supported_protocol": "0.1.x",
  "verified_platform": "linux-x86_64",
  "requires_user_confirmation": true,
  "automatic_install": false,
  "alternatives": ["temporary", "persistent"]
}
```

The same object is returned for `unsupported_cli_version` and
`unsupported_protocol` with `action: "upgrade_cli"`. `create` refusals also
carry the `failure_code` and `remediation` in their error data so an agent can
prompt the user without parsing free text. Agents must show the command and
prerequisites to the user and wait for an explicit decision; `nvim-pilot`
never runs the install command, downloads Node, or installs Playwright.

Prerequisites for the released CLI: a Node.js runtime able to build
`node-pty`, and Playwright Chromium only for the visual capabilities
(`screenshot`, `recording`). Without them, core/text capabilities can still
work and the unavailable capabilities report their own reasons. The verified
line is Linux x86_64; other platforms are rejected or reported per capability
rather than assumed. Set `NVIM_PILOT_AGENT_TTY_BIN` to point at an existing
executable when the CLI is not on `PATH`.

## Supported release

The compatibility line is verified against the released npm package
`agent-tty@0.5.0` (protocol `0.1.x`) on Linux x86_64. The server rejects other
CLI minor lines, unknown protocol versions, invalid JSON, truncated or
oversized output and executable paths that are not regular executable files.
Tests also cover a fake CLI that implements the same fixed subcommands.

Observed in the 0.5.0 release environment:

| Item | Result |
| --- | --- |
| CLI / protocol | `0.5.0` / `0.1.0` |
| Runtime | Node 24.15.0, Linux x64 |
| Semantic renderer | `libghostty-vt` (`snapshot`, `wait`) |
| Visual renderer | `ghostty-web` through Playwright Chromium (`screenshot`, `record export --format webm`) |
| Native dependencies | `node-pty` build plus Playwright Chromium for visual media |
| Core terminal path | pty spawn, structured snapshot, `type`/`send-keys`, resize command, RPC verification |
| Resize observation | **Unverified / known gap**: after resizing 80x24 to 96x28 the released CLI could return a stable snapshot that omitted buffer content while Neovim RPC retained it. When sensor and RPC evidence disagree the resize result reports both and visual assertions cannot pass; no redraw key is sent automatically. |

The CLI creates private homes and session logs and can leave a session host
running until `destroy` confirms exit. Sessions are owned by the experiment's
private directory; `debug_sandbox` destroys them before removing that
directory. When cleanup cannot be confirmed the private directory is kept and
reported as residual. The managed terminal transcript may contain typed input,
terminal output and rendered screens, and CLI arguments can appear in the
process list: use isolated fixtures and never type credentials.

## Choosing the backend

- Native `persistent` is the default for plugin, config and theme UI work
  (grid cells, floating geometry, mode, cursor and color attributes).
- `temporary` remains the legacy one-shot sampling default.
- Select `agent_tty` explicitly only for terminal TUI checks. Show the plan and
  its per-item availability first: a missing CLI, unsupported CLI/protocol
  version, missing semantic/visual renderer, or unavailable screenshot/recording
  capability is reported with its reason and never silently replaced by
  another backend. Core text capability can remain available when only media
  is missing. Refused create, resize or input returns the capability reason,
  `failure_code` and any `remediation` with no session/input side effect. Ask
  the user before installing the CLI; never install it automatically.

## Capabilities and confirmation

Every `agent_tty` plan/create result includes `capabilities.availability` and
`capabilities.unavailable` with reasons for `core`, `text`, `wait`, `input`,
`resize`, `recover`, `screenshot` and `recording`. Missing optional renderers
only remove the affected capabilities (for example screenshots fail while text
snapshots still work). Missing core capabilities refuse creation before a
session is created. Unsupported operations never fall back to another backend.

`agent_tty` always requires `confirm_trusted=true` and a matching
`trust_digest`, including in `clean` mode. The digest includes the resolved
configuration, backend, CLI/protocol version, runtime, renderer set,
availability table and media scope. A CLI version change between `plan` and
`create` invalidates the digest.

## Operations and evidence

- `plan` preflights the CLI in a temporary private directory and removes it.
- `create` re-probes and verifies the RPC instance in the private socket by
  checking that Neovim's `argv` points at that socket and that the session
  record belongs to the private home. The agent-tty host PID is never used as
  the Neovim PID.
- `observe_terminal` returns a numbered, sampled snapshot (`sampled: true`,
  `continuous: false`). No continuous frame stream is promised.
- `run` screen waits poll numbered snapshots within the step deadline. Text
  assertions use sampled frames; semantic assertions use Neovim RPC and are
  not mixed with terminal text assertions.
- `input` sends literal text and recognized key tokens through the CLI exactly
  once. If the acknowledgement is lost the result is `input_outcome_unknown`
  and no bytes are retried. `recover` sends one whitelisted control key
  (`enter`, `ctrl-c`, `ctrl-d`, `escape`, `tab`) through the serialized input
  path. Explicit `normal`/`insert` editor operations keep Neovim semantics and
  are not treated as terminal key input.
- `resize` reads a post-resize snapshot and compares it with RPC-confirmed
  screen text. Visual trust is marked unverified as soon as the resize starts
  and is only restored when the dimensions, snapshot sequence and screen text
  agree. On mismatch, or when the operation lock is busy, the result contains
  both evidences, `visual_verified: false` and `visual_issue`; visual
  assertions then fail with `visual_evidence_incomplete`. Screen payloads
  expose the same state as `visual_trusted`.
- `capture` exports a PNG into the session's controlled directory and validates
  it before storing a bounded session image. `export_recording` exports WebM
  into a controlled directory, requires a regular file inside the private home
  (symlinks and path escapes are rejected), validates the bounded WebM
  container structure (EBML header with DocType `webm`, a video track and a
  media cluster) and stores an expiring session media reference (`read_media`). `read_image` and
  `read_media` are session-scoped. Recording references record the session
  event-log end sequence and explicitly mark the start as unverified; no
  per-frame video timestamp is inferred. Corrupt media, symlinks, paths
  outside the private home, oversized payloads and expired references are
  rejected. A `run` request with `capture_on_failure: true` attempts a
  best-effort screenshot only after a step fails: a capture error becomes an
  `evidence_gap` warning while the original assertion result and verdict stay
  unchanged.

## Trace records and offline viewing

Use `debug_trace_record` (`plan`, `start` with confirmation, `status`, `stop`,
`revoke`) to capture a failing reproduction from the same experiment without
changing its verdict. Stop validates and writes a private trace archive with
bounded frames/evidence and explicit gaps. When `include_media` is authorized,
stop captures a validated PNG screenshot and, when the session declares the
capability, exports the WebM recording into the archive; unavailable or failed
media is reported as a gap. Every archive value passes one redaction entry
point: raw `actual` values are summarized, absolute host paths are sanitized
and assertion messages are scrubbed, so no variable value or host path is
stored. Export it offline with
`nvim-pilot trace export <archive> --output report.html` (media is written as
the sibling `<stem>.media.webm` named in the page metadata) and compare runs with
`nvim-pilot trace compare`; see the main README for CLI exit codes and viewer
behavior. Missing media or unavailable renderer is shown as a gap; an
exported HTML copy cannot be withdrawn.

## Migration from removed terminal fields

| Previous interface | Replacement |
| --- | --- |
| omitted backend or `temporary` | unchanged native behavior |
| `persistent` | unchanged native persistent Grid testing |
| `pty`, `terminal` | explicitly select `ui_backend: "agent_tty"` and confirm its plan/digest |
| `kitty`, `desktop`, `real_terminal` | removed; real window pixel capture has no replacement; test terminal rendering through `agent_tty` |
| request field `terminal` | removed and rejected before side effects; use `ui_backend` |
| actions `terminal_input`, `terminal_resize` | use `input` and `resize` (enabled only when declared available) |
| `observe_terminal`, `recover` | retained as controlled external operations |
| `capture`, `read_image` | the session-scoped image/media artifacts above |
