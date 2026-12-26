Re-establish a dropped binding to the original instance

- Probes the current channel first: a live instance returns `status: "already_active"` and keeps its generation.
- A timed-out probe of an active binding returns `unresponsive` without replacing the binding; retry later.
- Stale lookup errors keep the full original `target` (never truncated), `identity`, `generation`, `stale_since_ms`, `close_reason`, `auto_retry: false`, `recovery_note`, `error_type` and `suggested_action`; messages may preview the target, structured `target` is always complete.
- Recovery classification and suggested action follow verified evidence only:
  - Original target replied with matching identity: `error_type: "stale_connection"`, `suggested_action: "reconnect"`; call explicit `reconnect` to restore that binding once. The failed tool call is never replayed automatically.
  - Original local process confirmed exited or its PID reused: `error_type: "process_exited"`, `suggested_action: "resolve_instance"` (`close_reason: "process_exited"`). Never reconnect to or replay calls on a replacement process; explicit `reconnect` on that stale ID is refused.
  - Original target answered with a different identity: `error_type: "identity_mismatch"`, `suggested_action: "resolve_instance"`. Explicit `reconnect` is refused rather than binding the replacement process.
  - Identity could not be verified (timeout, permission failure or only PID liveness), including sync lookups before verification: `error_type: "identity_unverified"`, `suggested_action: "resolve_instance"`. Do not auto-reconnect or auto-replay.
  - Generation changed during verification: `error_type: "binding_changed"`, `suggested_action: "connection_status"`. The old probe result is discarded and the newer binding is left untouched.
  - Never-connected ID: `error_type: "unknown_connection"` with no `suggested_action`.
- Explicit `reconnect` on a verified `stale_connection` ID reconnects to the original target, re-verifies identity and checks the stale generation before install, then returns `status: "reconnected"` with a higher `generation`. It clears the stale hint on success.
- A recently removed dead ID is remembered for 5 minutes (at most 64 IDs per session registry). Explicit `disconnect` on a stale ID clears the hint (and its `recently_closed` entry); unknown IDs stay `unknown_connection`.
- A new binding for the same ID always gets a generation above the stale one, so old callbacks cannot overwrite the new connection.
- Recovery hints never authorize automatic replay of execution requests; reconnect only restores the binding, and the caller decides what to re-run.
- Auto mode refreshes at low frequency and applies bounded backoff recovery on its own; manual mode needs this explicit call.
