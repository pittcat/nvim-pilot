# Nvim Pilot Usage Guide

This guide covers detailed usage patterns, workflows, and transport modes for the
nvim-pilot server.

> **Installation status:** the `pittcat/nvim-pilot` GitHub repository, Nix flake
> and `lazy.nvim` plugin work now. The crates.io package and prebuilt release
> archives become available with release `0.8.0` (candidate `0.8.0-rc.1`).
> Until then install the binary with
> `cargo install --git https://github.com/pittcat/nvim-pilot.git nvim-pilot --locked`
> or from a local checkout, and see `docs/migration.md` when upgrading from
> `nvim-mcp`.

## Quick Start

### 1. Setup Neovim Integration

#### Option A: Using Neovim Plugin (Recommended)

With a plugin manager like `lazy.nvim`:

```lua
return {
    "pittcat/nvim-pilot",
    -- install the mcp server binary automatically
    -- build = "cargo install --path .",
    build = [[
      nix build .#nvim-pilot
      nix profile remove nvim-pilot
      nix profile install .#nvim-pilot
    ]],
    opts = {},
}
```

This plugin automatically creates a Unix-Socket/pipe for MCP connections.
To pick one exact instance when several Neovim windows share a project, see
[Selecting a Specific Neovim Instance](#selecting-a-specific-neovim-instance).

#### Option B: Manual Setup

Start Neovim with TCP listening or creating Unix-Socket:

```bash
nvim --listen 127.0.0.1:6666

# Or creating Unix-Socket
nvim --listen ./nvim.sock
```

Or add to your Neovim config:

```lua
vim.fn.serverstart("127.0.0.1:6666")

-- Or creating Unix-Socket
vim.fn.serverstart("./nvim.sock")
```

#### Option C: Using Install Script (HTTP Daemon Mode)

For a persistent HTTP server that runs as a system service:

```bash
# Clone the repository first, then run from the repository root
git clone https://github.com/pittcat/nvim-pilot.git && cd nvim-pilot

# Build from source and install as a system service
./install.sh

# Use an existing binary
./install.sh --binary ./target/release/nvim-pilot

# Custom HTTP port
./install.sh --port 9090

# Binary already in ~/.local/bin/, configure service only
./install.sh --skip-build
```

The install script will:
- Build the binary from source (or use provided binary)
- Install to `~/.local/bin/`
- Configure a system service (systemd on Linux, launchd on macOS)
- Start the HTTP server with auto-connect mode

Inspect and gracefully restart only verified managed HTTP services:

```bash
# Compare running processes (HTTP and stdio), build digests, stale binaries and skill manifests
nvim-pilot service status --json

# Graceful drain + manager restart for one verified HTTP service
nvim-pilot service restart --pid <pid> --drain-timeout-ms 5000
```

`service status` merges current-user process enumeration with private startup
records (matched by PID and start marker) and per-skill manifests in both
`~/.agents/skills` and `~/.claude/skills`. Legacy processes without startup
records are listed with unknown startup digest, and `stale_binary` is null
rather than guessed.

`service restart` requires explicit target selection when more than one
verified HTTP service exists (`--pid`). It checks ownership, service
definition, binary, listener and start marker, verifies the local
token-authenticated control socket, drains in-flight HTTP requests, then calls
`systemctl --user restart nvim-pilot.service` or launchd stop/start for
`com.github.pittcat.nvim-pilot`. Stdio processes and unverified processes are
never restarted, and it never sends raw signals. On drain timeout it resumes
accepting and stops; on old services without drain support it returns manual
upgrade guidance instead of sending a signal. Existing HTTP MCP sessions must
be re-initialized after a restart.

After installation, configure your MCP client:

```bash
claude mcp add -s local --transport http nvim http://127.0.0.1:8080
```

### 2. Start the Server working with various clients

```bash
# Configure claude to auto-connect to current project Neovim instances (recommended)
claude mcp add -s local nvim -- nvim-pilot --log-file ./nvim-pilot.log \
  --log-level debug --connect auto

# Your full options to start the server
# Start as stdio MCP server (default, manual connection mode)
nvim-pilot

# Auto-connect to current project Neovim instances
nvim-pilot --connect auto

# Connect to specific target (TCP address or socket path)
nvim-pilot --connect 127.0.0.1:6666
nvim-pilot --connect /tmp/nvim.sock

# With custom logging
nvim-pilot --log-file ./nvim-pilot.log --log-level debug

# HTTP server mode with auto-connection
nvim-pilot --http-port 8080 --connect auto

# HTTP server mode with custom bind address
nvim-pilot --http-port 8080 --http-host 127.0.0.1
```

## Command Line Options

- `--connect <MODE>`: Connection mode (default: manual)
  - `manual`: Traditional workflow using get_targets and connect tools
  - `auto`: Automatically connect to all project-associated Neovim instances
  - Specific target: TCP address (e.g., `127.0.0.1:6666`) or absolute socket path
- `--log-file <PATH>`: Path to log file (defaults to stderr)
- `--log-level <LEVEL>`: Log level (trace, debug, info, warn, error;
  defaults to debug)
- `--http-port <PORT>`: Enable HTTP server mode on the specified port
- `--http-host <HOST>`: HTTP server bind address (defaults to 127.0.0.1)
- `--allow-prompt-auto-dismiss`: Locally allow guarded automatic Enter for a
  confirmed hit-enter prompt. Disabled by default; `NVIM_PILOT_PROMPT_AUTO_DISMISS=1`
  enables the same fixed server-side ceiling. Tool parameters can only narrow
  this permission and still need the target plugin's local grant and an
  explicit `interaction: "auto_dismiss"` request

## Bundled Agent Skills

The binary embeds ten agent skills and can list and install them offline.
Management subcommands print their result and exit; they never start the
server.

```bash
# List the ten skill names and their purposes
nvim-pilot skills list

# Install all entries into a Codex skills directory
nvim-pilot skills install --dir "$HOME/.agents/skills"

# Preview a single entry for Claude Code
nvim-pilot skills install nvim-debug --dir "$HOME/.claude/skills" --dry-run
```

Remove `--dry-run` to write. `--force` replaces only same-named regular files
of the selected skills and preserves extra files. Each entry is installed as
`DIR/<name>/SKILL.md` plus its references. The directory is required and may
be relative or absolute.

`nvim-pilot setup` (or `nvim-pilot setup --help`) prints the offline guide for
the Neovim plugin, Codex and Claude Code registration, connection verification
and troubleshooting. See [Offline Setup](skills/setup.md).

## Usage Workflows

Once both the MCP server and Neovim are running, here are the available workflows:

### Automatic Connection Mode (Recommended)

When using `--connect auto`, the server automatically discovers and connects to
Neovim instances associated with your current project:

1. **Start server with auto-connect**:

   ```bash
   nvim-pilot --connect auto
   ```

2. **Server automatically**:
   - Detects current project root (git repository or working directory)
   - Finds all Neovim instances for the current project
   - Establishes connections with deterministic `connection_id`s
   - Reports connection status and IDs
3. **Use connection-aware tools directly**:
   - Server logs will show the `connection_id`s for connected instances
   - Use tools like `list_buffers`, `read`, etc. with these IDs
   - Access resources immediately without manual connection setup

### Specific Target Mode

For direct connection to a known target:

1. **Connect to specific target**:

   ```bash
   # TCP connection
   nvim-pilot --connect 127.0.0.1:6666

   # Unix socket connection
   nvim-pilot --connect /tmp/nvim.sock
   ```

2. **Server automatically connects and reports the `connection_id`**
3. **Use connection-aware tools with the reported ID**

### Manual Connection Mode (Traditional)

For traditional discovery-based workflow:

1. **Discover available Neovim instances**:
   - Use `get_targets` tool to list available socket paths
2. **Connect to Neovim**:
   - Use `connect` tool with a socket path from step 1
   - Save the returned `connection_id` for subsequent operations
3. **Perform operations**:
   - Use tools like `list_buffers`, `read`, etc. with your `connection_id`
   - Access resources like `nvim-connections://` or `nvim-tools://`
4. **Optional cleanup**:
   - Use `disconnect` tool when completely done

## Monitored Lua execution and prompt recovery

Third-party plugin updates can change state and then wait at a Neovim
hit-enter prompt while the original RPC has not returned. Use the monitored
path instead of guessing from connection noise or retrying the update:

1. Preflight with `get_editor_state` to see the connection, probe, editor
   mode and optional window metadata separately. Do not start when a prompt
   already exists or the probe is unavailable.
2. Call `exec_lua` with a finite `timeout_ms` (1–600000) and
   `interaction: "observe"`. Omit `interaction` only for the legacy behavior.
   The first response returns within 2 seconds with `execution_id`,
   `revision`, `status` and the latest editor evidence. `format` defaults to
   `auto`: native JSON is returned when the value is representable, and the
   Debug text is kept with sibling `result_format: "debug"` and
   `fallback_reason` when conversion fails. Pass explicit `json` when a strict
   conversion error is required, or `debug` for the legacy text rendering.
   `interaction` belongs to `exec_lua`; `after_revision` and `wait_ms` belong
   to `execution_status`.
3. Continue the same call with `execution_status` using `after_revision` and
   `wait_ms` (maximum 30000). Waiting never extends the original deadline and
   never resubmits Lua. If the initial request was interrupted before you
   received the identifier, list active and recent executions with
   `execution_status` (omit `execution_id`, `action: "list"`).
4. After the prompt is handled by the user, the waiter returns the original
   `result` or `error`. A timeout or connection loss returns `result_unknown`:
   the Lua code may still run, so re-read the editor or plugin state before
   any further write. Never retry a timed-out write automatically. A Lua
   return is not proof that a plugin callback or background install finished;
   confirm with the plugin's own state or a bounded callback wait before
   reporting success.

Prompt recovery is off by default. Guarded automatic Enter needs all of:
the server started with `--allow-prompt-auto-dismiss` or
`NVIM_PILOT_PROMPT_AUTO_DISMISS=1`; the target plugin configured locally, for
example `require("nvim-pilot.ui").configure_prompt_recovery({ auto_dismiss = true })`
or `require("nvim-pilot").setup({ prompt_recovery = { auto_dismiss = true } })`;
and the tool call requesting `interaction: "auto_dismiss"`. Without them the
response stays observation-only and reports the refusal reason
(`manual_required`, `server_grant_missing`, `plugin_grant_missing`,
`plugin_missing`, `prompt_changed`, `request_cancelled` and similar). Experiment
steps request the same capability with `auto_dismiss: true`, require an
exclusive persistent or terminal UI and reject recorded drafts. Pager,
confirmation, password, input, override, auth and selection prompts are never
answered automatically, and global message options are never changed.
See `skills/shared/interaction-state.md` for the full evidence and refusal
contract.

### Upgrading callers for `exec_lua` result and error contracts

The default `exec_lua` result format is `auto` (native JSON when representable,
otherwise bounded Lua inspect text with `result_format: "debug"`,
`fallback_reason`, `path` and `type`). On current servers script and result
encoding failures return MCP `isError: true` with `structuredContent`, and
debug text is bounded Lua inspect text (not Rust `Map` debug strings):

- Callers that parse Lua inspect text should pass `format: "debug"` explicitly
  and honor `truncated`.
- Callers that require strict JSON should pass `format: "json"` and handle
  `isError: true` with `error_type: "result_encoding"` (`path`, `type`,
  `fallback_reason`). A failed chunk already ran; do not resubmit it to fetch
  the value.
- Clients that only check JSON-RPC `error` must also check `result.isError` and
  `result.structuredContent`. To support older servers too, keep handling
  JSON-RPC `api_error` (runtime/syntax) and `conversion_error` (strict JSON)
  alongside the new `runtime_error`/`syntax_precheck`/`result_encoding` codes.
  `syntax_precheck` has `side_effects: "none"`; `runtime_error` and
  `result_encoding` have `side_effects: "partial_possible"`. Timeouts and
  `connection_lost` stay protocol errors. Never auto-replay any failure.
- `format: "auto"` (automatic result conversion) is unrelated to
  `interaction: "auto_dismiss"` (guarded prompt recovery).

The bundled skills now include symptom-scoped plugin-state guidance,
authorized repair handoff and asynchronous completion rules; reinstall them
with `nvim-pilot skills install --dir <skills-dir> --force` after upgrading
(for example `--dir "$HOME/.agents/skills"`).

## Selecting a Specific Neovim Instance

When two Neovim instances open the same project and even the same file, a file
path alone cannot tell an Agent which window you are looking at. The plugin's
local handoff commands copy a compact identifier that you paste together with
your request. No MCP tools or server permissions change, automatic
multi-instance discovery keeps working, and this flow covers same-host local
IPC sockets only (remote SSH hosts still use the SSH workflow in `nvim-pilot`).

### Commands and info float

The commands are registered by `require("nvim-pilot").setup(...)` on normal
instances. Instances started with `NVIM_PILOT_DISABLE=1` (for example debug
sandboxes) do not register them.

| Command | Result |
| --- | --- |
| `:NvimPilotCopy` | One line `@nvim-pilot {"pid":23456,"target":"/tmp/..."}` with only this process's PID and a local listening address. |
| `:NvimPilotCopyContext` | Same identifier plus `"context"` with `project`, `file` (`null` for unnamed or special buffers), 1-based `line` and `byte_col` (byte column), and `modified`. |
| `:NvimPilotInfo` | Opens a floating window with the source window's instance info and keys `y` (copy identifier), `c` (copy the context snapshot shown in the float) and `q` (close and return to the source window). `<Esc>` also closes. |

Both copy formats exclude buffer body text, selections, environment variables
and startup arguments. `context` never affects identity selection: it is a
snapshot taken when the identifier was created (or when `:NvimPilotInfo`
opened), so moving the cursor afterwards does not change what `c` copies.

Inside `:NvimPilotInfo`:

- After a successful provider write, the float closes and focus returns to the
  original source window.
- If the source window was closed or switched to another buffer while you were
  viewing the float, `y` and `c` refuse to copy and prompt you to reopen
  `:NvimPilotInfo`. Pressing `q` then closes the float without opening another
  file.
- Long paths and small screens stay usable with horizontal and vertical
  scrolling; reopening `:NvimPilotInfo` does not accumulate scratch buffers.

### Address choice and clipboard fallback

The identifier's `target` is verified against Neovim's current `serverlist()`:
the plugin prefers local `v:servername` when still listening, and otherwise the
plugin socket address recorded during `setup()` if still listening. It never
computes an address from the current directory and never starts a temporary
server. Changing `:cd` therefore does not change `target`.

Note that the default plugin socket path contains an escaped project path
(for example `/tmp/nvim-pilot.%work%demo.<pid>.sock`). Review the pasted line
before sharing it outside your machine.

Clipboard writes follow Neovim's
[provider model](https://neovim.io/doc/user/provider/#provider-clipboard):

- The plugin writes to register `+` through the configured provider **only**
  when you run a copy command or press `y`/`c`. Setup never writes clipboard.
- A successful write notification only says the text was **handed to the
  provider**; the plugin never reads `+` back to verify desktop paste. Paste
  somewhere to confirm if your provider is asynchronous.
- If no clipboard provider is available, the provider raises an error or
  explicitly fails, a read-only temporary floating buffer opens with the full
  one-line identifier for manual yanking (for example `yy`), and `q` closes it
  and returns to the source window. This view is never reported as a
  successful copy and does not print the identifier into `:messages`.
- If no valid listening local address exists, the command explains the reason
  and leaves the original clipboard unchanged.

### Optional keymaps (no defaults)

The plugin creates **no global keymaps by default**. Add your own if you want
shortcuts:

```lua
vim.keymap.set("n", "<leader>np", "<Cmd>NvimPilotInfo<CR>", { desc = "Nvim Pilot: instance info" })
vim.keymap.set("n", "<leader>nc", "<Cmd>NvimPilotCopyContext<CR>", { desc = "Nvim Pilot: copy instance context" })
```

### Pasting to the Agent

Install or update the bundled Skills first so the Agent has the shared
handoff rules:

```bash
nvim-pilot skills install --dir "$HOME/.agents/skills" --force
# and for other client skill directories you use, for example:
# nvim-pilot skills install --dir "$HOME/.claude/skills" --force
```

Then paste the line together with your task in any chat session whose MCP
client can reach this host's `nvim-pilot` server, for example:

```text
@nvim-pilot {"pid":23456,"target":"/run/user/1000/nvim.23456.0"}
Report the current cursor position in this instance.
```

With the bundled Skills, the Agent treats the fields strictly as data, calls
`resolve_instance` with both `pid` and `target`, checks `inspect_instance` and
`connection_status`, and then either:

1. reuses an already verified session binding (verifying a second local
   address on the same PID through `list_instances` `targets` before reusing
   an existing connection under an alias, without changing its
   `connection_id` or generation), or
2. calls `connect` on the verified local target with `expected.pid` (and
   `expected.servername` only from a probed `identity.servername`, since the
   plugin socket can differ from `v:servername`), then re-checks
   `connection_status`.

It reports `pid`, `target`, `connection_id` and generation, passes that
`connection_id` explicitly to task tools, and re-reads live state before using
any position (`context` is only the copy-time snapshot). The Agent stops and
asks you to re-copy or re-specify when the identifier is malformed, mixed from
two instances, remote/TCP, unresolvable, conflicting with a project you
stated, replaced by a different PID, or fails alias/bind verification — it
never falls back to another instance such as A, and leaves A's existing
connection usable. Without a pasted identifier, the normal multi-instance
disambiguation flow applies.

Because the format carries no process start time, a restart that reuses both
PID and socket address cannot be independently proven from the text alone.
After restarting Neovim, run `:NvimPilotCopy` again.

## HTTP Server Transport

The server supports HTTP transport mode for web-based integrations and
applications that cannot use stdio transport. This is useful for web
applications, browser extensions, or other HTTP-based MCP clients.

> **Tip**: Use the [`install.sh`](#option-c-using-install-script-http-daemon-mode) script to automatically set up HTTP server as a system service.

### Starting HTTP Server Mode

```bash
# Start HTTP server on default localhost:8080
nvim-pilot --http-port 8080

# Bind explicitly to localhost
nvim-pilot --http-port 8080 --http-host 127.0.0.1

# With custom logging
nvim-pilot --http-port 8080 --log-file ./nvim-pilot.log --log-level debug
```

Important: `--http-port` only changes how `nvim-pilot` serves MCP after it starts. If your MCP client is still using a `command`/`args` child-process configuration, that client is still expecting `stdio` unless it has a separate HTTP URL transport configuration. Do not assume that adding `--http-port` to a `stdio` server entry automatically converts the client side to HTTP.

For Claude Code specifically:

```bash
# Stdio mode: Claude Code starts nvim-pilot as a subprocess
claude mcp add -s project nvim-pilot-stdio -- nvim-pilot \
  --connect auto --log-file ./nvim-pilot.log --log-level debug

# HTTP mode: start nvim-pilot separately, then point Claude Code at the MCP endpoint
./target/release/nvim-pilot --http-port 8080 --http-host 127.0.0.1 --connect auto

# With explicit log file and debug logging
nvim-pilot --http-port 8080 --http-host 127.0.0.1 --connect auto --log-file ./nvim-pilot-http.log --log-level debug
claude mcp add -s project --transport http nvim-pilot-http http://127.0.0.1:8080
```

The `nvim-pilot-http` entry in `docs/nvim.json` does not start the HTTP server for you. Start the `nvim-pilot --http-port 8080 ...` process yourself first, then let Claude Code connect to `http://127.0.0.1:8080`.

For local Claude Code usage, prefer `--http-host 127.0.0.1` over `0.0.0.0`. On macOS, a different process bound to a more specific address such as `127.0.0.1:8080` can intercept localhost traffic even if `nvim-pilot` is also listening on `0.0.0.0:8080`.

### Multi-Client HTTP Mode (Shared Daemon)

The HTTP server supports multiple concurrent MCP clients sharing the same `nvim-pilot` daemon process. This enables scenarios like multiple Claude Code windows or other MCP clients connecting to a single long-running server.

#### Usage Pattern

> **Note**: You can use `install.sh` to automatically set up the HTTP server as a persistent system service. See [Option C](#option-c-using-install-script-http-daemon-mode) above.

```bash
# 1. Start the HTTP server (single daemon)
nvim-pilot --http-port 8080 --connect auto --log-file ./nvim-pilot.log --log-level info

# 2. Configure multiple clients to connect to the same MCP endpoint
# Client A (e.g., first Claude Code window)
claude mcp add -s project --transport http nvim-shared http://127.0.0.1:8080

# Client B (e.g., second Claude Code window)
claude mcp add -s project --transport http nvim-shared http://127.0.0.1:8080
```

#### Shared Connection Semantics

When using multi-client HTTP mode, the following semantics apply:

1. **Connection Visibility**: Neovim connections created by one client are visible to all clients sharing the same daemon. All clients can see and use the same `connection_id`s.

2. **Connection Persistence**: Connections persist across client sessions. If Client A creates a connection, Client B can use the same `connection_id` without reconnecting.

3. **Concurrent Requests**: Multiple clients can make requests concurrently without interfering with each other, even when accessing the same Neovim instance.

4. **Session Independence**: Each client maintains its own MCP session while sharing the underlying Neovim connection pool.

#### Configuration Tuning

The HTTP server is configured with settings optimized for multi-client scenarios:

- **Channel Capacity**: 64 concurrent requests (increased from default 16)
- **Keep-Alive**: Sessions remain active until explicitly closed (no timeout)

These settings ensure stable operation when multiple clients are active simultaneously.

#### Session Recovery

In multi-client HTTP mode, sessions may occasionally need to be recovered:

**Session Resume Behavior:**

- When resuming a session with an invalid or expired `mcp-session-id`, the
  server returns a 401 Unauthorized response instead of HTTP 500
- This is a recoverable error - clients should re-initialize their MCP session
- The error response includes clear messaging to guide recovery

**Recovery Steps:**

1. If you receive a session resume error, your client should re-initialize:
   - Re-send the `initialize` request to establish a new session
   - Re-discover and reconnect to Neovim instances as needed
2. Existing Neovim connections remain intact during session recovery
3. Other clients sharing the daemon are not affected

**Preventing Session Issues:**

- Use the server's default multi-client configuration (64 channel capacity,
  no keep-alive timeout)
- Avoid restarting the HTTP server while clients are active
- Monitor `debug_log.txt` for session-related warnings

#### Limitations and Best Practices

**Limitations:**

1. **Socket Lifecycle**: If a Neovim socket becomes stale (Neovim process terminates), the connection will fail gracefully with a clear error message, but other clients/sessions are not affected.

2. **No Built-in Authentication**: The HTTP server binds to localhost by default. Use `--http-host` with caution - only bind to external interfaces if you have appropriate network security in place.

3. **Client Disconnection**: When a client disconnects, other clients continue to function normally. However, consider using `--connect auto` so new clients automatically benefit from existing connections.

**Best Practices:**

1. **Use `--connect auto`**: When running as a shared daemon, auto-connection mode ensures all clients see the same pre-connected Neovim instances.

2. **Monitor Logs**: Enable appropriate logging to diagnose multi-client issues:
   ```bash
   nvim-pilot --http-port 8080 --connect auto --log-level debug
   ```

3. **Graceful Shutdown**: To stop the shared daemon, press `Ctrl+C` or send a termination signal. All sessions will be cleaned up properly.

4. **Connection Cleanup**: When done with a Neovim instance, use the `disconnect` tool to close the connection cleanly. This frees resources for all clients.

#### Troubleshooting

| Issue | Possible Cause | Solution |
|-------|---------------|----------|
| `Channel closed` errors | Session timeout or server overload | Ensure server uses default multi-client config; check logs for resource exhaustion |
| Connection not visible to other clients | Used `--connect manual` and client-specific connections | Use `--connect auto` for shared connections |
| Stale socket errors | Neovim process terminated | Restart Neovim and reconnect; stale socket errors are now handled gracefully |
| Port already in use | Another instance running | Kill existing process or use different port with `--http-port` |
| HTTP 401 Unauthorized on resume | Session expired or server restarted | Re-initialize MCP session; connections will need to be re-established |
| `connect_tcp` rejects path | Unix socket path passed to `connect_tcp` | Use `connect` tool for Unix sockets, `connect_tcp` for TCP addresses only |

## Remote Neovim over SSH

Run `nvim-pilot` on the SSH host that owns the editor; the local MCP client talks
only stdio to that remote process. The SSH host resolves all project paths,
sockets and sandbox directories, so local paths are never sent to a remote
server and a failed remote launch never falls back to a local instance.

### Preconfigure a fixed SSH host and launch command

Use an SSH alias in `~/.ssh/config` with host-key checking and non-interactive
authentication, for example:

```sshconfig
Host nvim-remote
    HostName devbox.example.internal
    User alice
    IdentityFile ~/.ssh/id_ed25519
    IdentitiesOnly yes
    StrictHostKeyChecking yes
    BatchMode yes
    ConnectTimeout 10
```

Install the same `nvim-pilot` binary, Neovim plugin and bundled Skills on the
remote host, then register a fixed command. Keep the command in the MCP
client configuration; do not build remote paths from model output or shell
interpolation.

```bash
# Codex
codex mcp add nvim-remote -- ssh -T -o BatchMode=yes nvim-remote \
  -- /home/alice/.local/bin/nvim-pilot --connect manual

# Claude Code
claude mcp add --transport stdio --scope local nvim-remote -- \
  ssh -T -o BatchMode=yes nvim-remote -- \
  /home/alice/.local/bin/nvim-pilot --connect manual
```

`--connect manual` is the safest remote default: after `initialize`, call
`get_targets`, `list_instances` and `resolve_instance` to choose the remote
instance by PID, remote working directory and buffer, then `connect` with the
returned remote socket. Do not use a local socket or local `--listen` path on
the remote server. When the remote project is fixed, a preconfigured wrapper
script or `Host` block may run `cd` to that fixed directory and use
`--connect auto`; never concatenate a model-generated project path into an
SSH remote command.

The remote Neovim plugin must be installed and `require("nvim-pilot").setup()`
loaded. A remote target without the plugin reports `plugin_missing`; an older
plugin reports `plugin_incompatible`. Resolve the remote installation instead
of injecting Lua or retrying against a local editor.

### Verify and troubleshoot the remote hop

Run these from the local machine before registering the client:

```bash
# 1. Non-interactive authentication and clean stdout (no banner pollution)
ssh -T -o BatchMode=yes nvim-remote -- true

# 2. Remote binary and version
ssh -T -o BatchMode=yes nvim-remote -- /home/alice/.local/bin/nvim-pilot --version

# 3. Remote project and plugin socket
ssh -T -o BatchMode=yes nvim-remote -- sh -c 'cd "$HOME/project" && ls -l /tmp/nvim-pilot.*.sock'
```

| Symptom | Meaning / action |
| --- | --- |
| `Host key verification failed` | Do not disable host checking. Verify the host fingerprint with the user, update `known_hosts`, then retry |
| `Permission denied (publickey)` | Fix the SSH agent/key or `User`/`IdentityFile`; never put credentials in examples or MCP config |
| SSH exits `127` / `not found` | Install the binary at the configured absolute path on the remote host; no local fallback is attempted |
| Non-JSON text before the MCP frame | A login shell banner polluted stdout. Use a silent non-interactive shell or fixed command; the MCP handshake fails diagnostically and must not be worked around by redirecting to a local server |
| `get_targets` returns several remote sockets | Compare remote PID, cwd and buffer with `inspect_instance`; ask the user if still ambiguous. Do not pick the first |
| `debug_session` reports `plugin_missing` | Install/enable the nvim-pilot plugin on the remote Neovim; do not answer consent locally |
| `debug_session` reports `plugin_incompatible` with a protocol-2 plugin | Update `lua/nvim-pilot` on the remote Neovim; protocol 2 cannot guarantee redacted error and range-pinned frame evidence, so the server refuses before reservation |
| Local stop runs while the MCP client is gone | The remote target starts its own retention timer and destroys the temporary capture queue by the read deadline; verify cleanup independently instead of assuming the dead client released it |
| SSH disconnects during a wait | The remote server exits and remote lease cleanup releases its owned collectors; on reconnect, re-run target discovery and request a new capture authorization rather than reusing any old session or handle |

### Remote live capture and replay

All `debug_session` confirmation prompts appear on the remote Neovim UI; the
local user does not see or approve them locally. Remote paths with spaces or
non-ASCII characters are resolved on the remote host, and `debug_sandbox` /
`debug_reproduce_issue` create and destroy their temporary files there, not
on the local filesystem. Authorized files and roots are canonicalized on the
remote host before breakpoint or variable binding; a symlink under an approved
root that points outside is rejected there, never reinterpreted locally.
Capture evidence keeps only redacted error metadata and bounded range-pinned
UI frames, and an expired or cleared capture draft is rejected on the remote
server before any replay step starts. Record the remote host alias, remote
version and cleanup receipt in the report; never describe a loopback SSH test
as proof of separate-host filesystem isolation.

## Diagnostics Workflows

The `debug_*` tools (see [Tools Reference](tools.md#diagnostics)) cover three
common investigations without writing Lua by hand.

### A key mapping does nothing

1. `debug_get_environment` confirms the target process and buffer.
2. `debug_inspect_keymap` with the mode and key shows the effective mapping
   and every global and buffer-local definition.
3. `debug_inspect_lsp` for the same buffer states whether a client is
   attached and whether it supports `definition`.

### A save runs something twice

1. `debug_inspect_autocmd` for `BufWritePre` lists the registrations.
2. `debug_trace` with `action: start` and `events: ["BufWritePre"]`, one
   save, then `action: get`: the trace shows how many events fired, not how
   many callbacks are registered.
3. To count callback invocations, create an experiment with `debug_sandbox`
   and run `debug_profile` with `measures: ["callbacks"]`.

### Two plugins only fail together

1. `debug_inspect_plugin` confirms that both plugins load.
2. `debug_sandbox` with `action: create`, `mode: bisect` and the plugin
   list, then `debug_bisect_plugins` with `action: start` and an `assert`
   step that describes the failure.
3. Poll with `action: status`: the result is a verified local minimum with
   the single-plugin results and the trial log, or an explicit reason why it
   is undecided.
