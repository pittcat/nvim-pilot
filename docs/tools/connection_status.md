Report this session's Neovim connections and recently closed dead bindings

- Lists only active connections held by the current MCP session in `connections`; `count` is always the active connection count (`recently_closed` is never counted in it).
- Each active entry includes `connection_id`, `target`, `generation`, `state`, `identity` and `last_probe_ms`.
- `state` is `active` after an answer and `unresponsive` after a timed-out probe.
- Confirmed-dead connections are removed from `connections`; an empty active list is a success.
- When recently removed dead IDs are remembered, `recently_closed` projects only `connection_id`, `identity`, `target`, `closed_at_ms` and `close_reason`, newest `closed_at_ms` first.
- `close_reason` is `channel_closed` (RPC channel closed) or `process_exited` (original local process exit or PID reuse confirmed).
- History uses the existing stale record window (5 minutes, at most 64 IDs per session). Reading `recently_closed` never probes the network and never refreshes expiry; an unknown ID or explicit `disconnect` creates no entry, and same-ID reconnect or explicit stale cleanup removes it.
- Compare `generation` before reusing an ID: a replaced instance gets a new generation.
