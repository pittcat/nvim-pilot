//! Process bridge between the nvim-pilot CLI and the embedded Python
//! `nvim-forge` CLI (KTD4).
//!
//! Rust invokes Python with explicit argument arrays only. Machine mode
//! (`--json`) accepts exactly one bounded JSON document whose
//! `schema_version`/`command`/`status` shape matches `nvim-forge/v1`; child
//! logs and errors are forwarded on stderr. Interactive `dev` and human mode
//! inherit the terminal and return the child's exit status without JSON
//! parsing. Timed-out children are killed together with their process group.
//! Forge only calls back into the current trusted `nvim-pilot` binary for
//! `--version` and `skills`; re-entering a routed engineering command is
//! refused through an environment guard.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

/// Machine-readable protocol version emitted by nvim-forge.
pub const FORGE_SCHEMA_VERSION: &str = "nvim-forge/v1";
/// Maximum accepted stdout document in machine mode (bytes).
pub const MAX_JSON_BYTES: usize = 8 * 1024 * 1024;
/// Maximum stderr text forwarded from the child process (bytes).
pub const MAX_STDERR_BYTES: usize = 1024 * 1024;
/// Default timeout for machine-mode commands.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
/// Timeout for the lightweight `uv --version` probe.
pub const UV_PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Explicit Forge source override (primarily for tests and source checkouts).
pub const FORGE_DIR_ENV: &str = "NVIM_PILOT_FORGE_DIR";
/// Optional machine-mode timeout override in milliseconds.
pub const FORGE_TIMEOUT_ENV: &str = "NVIM_PILOT_FORGE_TIMEOUT_MS";
/// Environment guard set for every Forge child process.
pub const FORGE_ROUTE_GUARD_ENV: &str = "NVIM_PILOT_FORGE_ROUTED";
/// Environment variable telling Forge which nvim-pilot binary is trusted.
pub const FORGE_PILOT_CALLBACK_ENV: &str = "NVIM_FORGE_NVIM_PILOT";
/// Minimum supported uv version.
pub const MIN_UV_VERSION: (u64, u64, u64) = (0, 5, 0);

/// Engineering commands routed from `nvim-pilot` to `nvim-forge`.
pub const ROUTED_COMMANDS: &[&str] = &[
    "new",
    "init",
    "templates",
    "sync",
    "doctor",
    "dev",
    "test",
    "verify",
    "docs",
    "build",
    "publish",
];

/// Stable error with an explicit CLI exit status.
#[derive(Debug)]
pub struct ForgeBridgeError {
    pub code: &'static str,
    pub message: String,
    pub hint: Option<String>,
    pub exit_code: u8,
    pub cleanup: Option<Value>,
}

impl ForgeBridgeError {
    fn new(code: &'static str, message: impl Into<String>, exit_code: u8) -> Self {
        Self {
            code,
            message: message.into(),
            hint: None,
            exit_code,
            cleanup: None,
        }
    }

    fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    fn with_cleanup(mut self, cleanup: Value) -> Self {
        self.cleanup = Some(cleanup);
        self
    }
}

impl std::fmt::Display for ForgeBridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "forge {}: {}", self.code, self.message)?;
        if let Some(hint) = &self.hint {
            write!(f, " (hint: {hint})")?;
        }
        Ok(())
    }
}

impl std::error::Error for ForgeBridgeError {}

/// Whether a raw argument list names a routed engineering command.
pub fn routed_command_name(args: &[OsString]) -> Option<String> {
    for arg in args {
        let text = arg.to_string_lossy();
        if text.starts_with('-') {
            continue;
        }
        return ROUTED_COMMANDS
            .contains(&text.as_ref())
            .then(|| text.into_owned());
    }
    None
}

/// Refuse re-entrant engineering routing from a Forge callback child.
pub fn refuse_reentrant_route() -> Result<(), ForgeBridgeError> {
    if std::env::var(FORGE_ROUTE_GUARD_ENV).ok().as_deref() == Some("1") {
        return Err(ForgeBridgeError::new(
            "reentrant_route",
            "nvim-forge callbacks may only invoke nvim-pilot --version or skills; engineering routes are refused",
            2,
        ));
    }
    Ok(())
}

/// Resolve the Forge source directory (with `pyproject.toml` and `uv.lock`).
pub fn resolve_forge_root() -> Result<PathBuf, ForgeBridgeError> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(explicit) = std::env::var_os(FORGE_DIR_ENV) {
        candidates.push(PathBuf::from(explicit));
    }
    // Prefer the checkout that built a development binary over any stale
    // user-installed resources. Installed binaries outside a source tree
    // still fall through to the versioned resource bundle below.
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().skip(1).take(6) {
            if ancestor.join("Cargo.toml").is_file() {
                candidates.push(ancestor.join("forge"));
            }
        }
    }
    if let Some(active) = crate::resources::current_forge_root() {
        candidates.push(active);
    }
    if let Some(data_home) = data_home() {
        let base = data_home.join("nvim-pilot");
        candidates.push(base.join("resources").join("current").join("forge"));
        candidates.push(
            base.join("resources")
                .join(env!("CARGO_PKG_VERSION"))
                .join("forge"),
        );
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(prefix) = exe.parent().and_then(|dir| dir.parent()) {
            candidates.push(prefix.join("share/nvim-pilot/forge"));
            candidates.push(
                prefix
                    .join("share/nvim-pilot/resources")
                    .join(env!("CARGO_PKG_VERSION"))
                    .join("forge"),
            );
        }
    }
    for candidate in &candidates {
        if candidate.join("pyproject.toml").is_file() && candidate.join("uv.lock").is_file() {
            return candidate
                .canonicalize()
                .map_err(|error| ForgeBridgeError::new("forge_root", error.to_string(), 3));
        }
    }
    Err(ForgeBridgeError::new(
        "forge_root_missing",
        "the bundled nvim-forge assets were not found",
        3,
    )
    .with_hint(
        "Install matching nvim-pilot resources or run from the nvim-pilot source checkout (or set NVIM_PILOT_FORGE_DIR to an explicit forge/ directory)",
    ))
}

fn data_home() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME")
        && !xdg.is_empty()
    {
        return Some(PathBuf::from(xdg));
    }
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    path.is_file()
        && std::fs::metadata(path)
            .map(|meta| {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    meta.permissions().mode() & 0o111 != 0
                }
                #[cfg(not(unix))]
                {
                    let _ = meta;
                    true
                }
            })
            .unwrap_or(false)
}

fn parse_version_tuple(text: &str) -> Option<(u64, u64, u64)> {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index].is_ascii_digit() {
            let mut parts = Vec::new();
            while parts.len() < 3 {
                let start = index;
                while index < bytes.len() && bytes[index].is_ascii_digit() {
                    index += 1;
                }
                if start == index {
                    break;
                }
                parts.push(text[start..index].parse::<u64>().ok()?);
                if index + 1 < bytes.len()
                    && bytes[index] == b'.'
                    && bytes[index + 1].is_ascii_digit()
                {
                    index += 1;
                } else {
                    break;
                }
            }
            if parts.len() >= 2 {
                return Some((parts[0], parts[1], parts.get(2).copied().unwrap_or(0)));
            }
            return None;
        }
        index += 1;
    }
    None
}

async fn resolve_uv() -> Result<PathBuf, ForgeBridgeError> {
    let uv = find_in_path("uv").ok_or_else(|| {
        ForgeBridgeError::new(
            "uv_missing",
            "uv is required to run nvim-forge project commands",
            3,
        )
        .with_hint("Install uv >= 0.5 from https://docs.astral.sh/uv/ and retry")
    })?;
    let output = tokio::time::timeout(
        UV_PROBE_TIMEOUT,
        Command::new(&uv).arg("--version").output(),
    )
    .await
    .map_err(|_| ForgeBridgeError::new("uv_incompatible", "timed out probing uv --version", 3))?
    .map_err(|error| {
        ForgeBridgeError::new(
            "uv_incompatible",
            format!("failed to run uv --version: {error}"),
            3,
        )
    })?;
    let text = String::from_utf8_lossy(&output.stdout);
    let text = if text.trim().is_empty() {
        String::from_utf8_lossy(&output.stderr).into_owned()
    } else {
        text.into_owned()
    };
    let version = parse_version_tuple(&text).ok_or_else(|| {
        ForgeBridgeError::new(
            "uv_incompatible",
            format!("could not parse uv version output: {}", text.trim()),
            3,
        )
        .with_hint("Install uv >= 0.5 from https://docs.astral.sh/uv/ and retry")
    })?;
    if version < MIN_UV_VERSION {
        return Err(ForgeBridgeError::new(
            "uv_incompatible",
            format!(
                "uv {}.{}.{} is older than required {}.{}.{}",
                version.0,
                version.1,
                version.2,
                MIN_UV_VERSION.0,
                MIN_UV_VERSION.1,
                MIN_UV_VERSION.2
            ),
            3,
        )
        .with_hint("Upgrade uv (>= 0.5) and retry"));
    }
    Ok(uv)
}

fn machine_timeout() -> Option<Duration> {
    match std::env::var(FORGE_TIMEOUT_ENV) {
        Ok(raw) => match raw.trim().parse::<u64>() {
            Ok(0) => None,
            Ok(ms) => Some(Duration::from_millis(ms)),
            Err(_) => Some(DEFAULT_TIMEOUT),
        },
        Err(_) => Some(DEFAULT_TIMEOUT),
    }
}

fn build_command(uv: &Path, forge_root: &Path, command: &str, args: &[OsString]) -> Command {
    let mut cmd = Command::new(uv);
    cmd.arg("run")
        .arg("--frozen")
        .arg("--no-dev")
        .arg("--project")
        .arg(forge_root)
        .arg("nvim-forge")
        .arg(command)
        .args(args);
    if let Ok(exe) = std::env::current_exe() {
        cmd.env(FORGE_PILOT_CALLBACK_ENV, exe);
    }
    cmd.env(FORGE_ROUTE_GUARD_ENV, "1");
    // Installed bundles may live in a read-only (for example Nix store)
    // location; keep uv's virtualenv and Python bytecode caches in the
    // writable user cache so running Forge never mutates resource files.
    if is_resources_or_nix_forge(forge_root)
        && let Some(cache) = crate::resources::cache_base()
    {
        if std::env::var_os("UV_PROJECT_ENVIRONMENT").is_none() {
            cmd.env(
                "UV_PROJECT_ENVIRONMENT",
                cache
                    .join("forge")
                    .join(format!("{}-venv", env!("CARGO_PKG_VERSION"))),
            );
        }
        if std::env::var_os("PYTHONPYCACHEPREFIX").is_none() {
            cmd.env(
                "PYTHONPYCACHEPREFIX",
                cache
                    .join("forge")
                    .join(format!("{}-pycache", env!("CARGO_PKG_VERSION"))),
            );
        }
    }
    cmd
}

fn is_resources_or_nix_forge(forge_root: &Path) -> bool {
    let text = forge_root.to_string_lossy();
    if text.contains("/nvim-pilot/resources/")
        || text.contains("/share/nvim-pilot/resources/")
        || text.contains("/share/nvim-pilot/forge")
    {
        return true;
    }
    // A read-only forge tree (for example a Nix store path) uses the cache.
    std::fs::metadata(forge_root)
        .map(|meta| meta.permissions().readonly())
        .unwrap_or(true)
}

#[cfg(unix)]
fn isolate_process_group(cmd: &mut Command) {
    // SAFETY: setsid is async-signal-safe and only touches the child's
    // session/process group before exec.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

#[cfg(not(unix))]
fn isolate_process_group(_cmd: &mut Command) {}

fn kill_process_group(pid: Option<u32>) {
    #[cfg(unix)]
    if let Some(pid) = pid {
        use crate::server::debug::process::signal_owned_group;
        let _ = signal_owned_group(pid, libc::SIGKILL);
    }
    #[cfg(not(unix))]
    let _ = pid;
}

/// Guards an isolated child session group so dropping the caller future also
/// signals the group rather than orphaning descendants.
struct ForgeGroupGuard {
    pgid: Option<u32>,
}

impl Drop for ForgeGroupGuard {
    fn drop(&mut self) {
        if let Some(pgid) = self.pgid.take() {
            kill_process_group(Some(pgid));
        }
    }
}

async fn terminate_and_reap(
    child: &mut tokio::process::Child,
    pgid: Option<u32>,
    grace: Duration,
) -> (Option<std::process::ExitStatus>, Value) {
    use crate::server::debug::process::cleanup_owned_group;
    let group = match pgid {
        Some(pgid) => cleanup_owned_group(pgid, grace).await,
        None => crate::server::debug::process::GroupCleanupReport {
            confirmed: true,
            ..Default::default()
        },
    };
    let reaped = tokio::time::timeout(Duration::from_secs(3), child.wait()).await;
    let (status, mut confirmed) = match reaped {
        Ok(Ok(status)) => (Some(status), group.confirmed),
        Ok(Err(_)) | Err(_) => {
            let _ = child.start_kill();
            let second = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            match second {
                Ok(Ok(status)) => (Some(status), false),
                _ => (None, false),
            }
        }
    };
    confirmed = confirmed && status.is_some();
    let value = serde_json::json!({
        "pgid": pgid,
        "group_term_sent": group.term_sent,
        "group_kill_sent": group.kill_sent,
        "direct_child_reaped": status.is_some(),
        "group_remaining_pids": group.remaining_pids,
        "process_group_cleanup": group.confirmed,
        "cleanup_confirmed": confirmed,
        "notes": group.notes,
        "inner_session_cleanup": "inner sessions created by Forge adapters have their own session ids; inner cleanup is confirmed only when the Python adapter reports it before exiting",
    });
    (status, value)
}

async fn drain_stream<R: tokio::io::AsyncRead + Unpin>(
    mut reader: R,
    limit: usize,
    shared: std::sync::Arc<std::sync::Mutex<(Vec<u8>, bool)>>,
) {
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                let mut guard = shared.lock().unwrap_or_else(|p| p.into_inner());
                let would_overflow = guard.0.len() + read > limit;
                if guard.0.len() < limit {
                    let keep = (limit - guard.0.len()).min(read);
                    guard.0.extend_from_slice(&chunk[..keep]);
                }
                if would_overflow {
                    guard.1 = true;
                }
            }
        }
    }
}

fn inner_cleanup_marker(
    stderr: &std::sync::Arc<std::sync::Mutex<(Vec<u8>, bool)>>,
) -> Option<Value> {
    let text =
        String::from_utf8_lossy(&stderr.lock().unwrap_or_else(|p| p.into_inner()).0).into_owned();
    text.lines().rev().find_map(|line| {
        let payload = line.trim().strip_prefix("NVIM_FORGE_INNER_CLEANUP:")?;
        serde_json::from_str(payload).ok()
    })
}

async fn wait_for_exit(
    mut child: tokio::process::Child,
    timeout: Option<Duration>,
) -> Result<std::process::ExitStatus, ForgeBridgeError> {
    let pid = child.id();
    let mut group_guard = ForgeGroupGuard { pgid: pid };
    let outcome = match timeout {
        Some(duration) => match tokio::time::timeout(duration, child.wait()).await {
            Ok(Ok(status)) => Ok(status),
            Ok(Err(error)) => {
                kill_process_group(pid);
                Err(ForgeBridgeError::new(
                    "spawn_failed",
                    format!("failed to wait for nvim-forge: {error}"),
                    1,
                ))
            }
            Err(_) => {
                let (_status, cleanup) =
                    terminate_and_reap(&mut child, pid, Duration::from_millis(350)).await;
                let confirmed = cleanup
                    .get("cleanup_confirmed")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                Err(ForgeBridgeError::new(
                    "timeout",
                    format!(
                        "nvim-forge did not finish within {} ms; process group cleanup confirmed={confirmed}",
                        duration.as_millis()
                    ),
                    1,
                )
                .with_cleanup(cleanup))
            }
        },
        None => child.wait().await.map_err(|error| {
            ForgeBridgeError::new(
                "spawn_failed",
                format!("failed to wait for nvim-forge: {error}"),
                1,
            )
        }),
    };
    if outcome.is_ok() {
        group_guard.pgid = None;
    }
    outcome
}

/// Outcome of a machine-mode Forge invocation.
#[derive(Debug, Clone)]
pub struct ForgeJsonOutcome {
    pub payload: Value,
    pub exit_code: i32,
}

async fn prepare(command: &str) -> Result<(PathBuf, PathBuf), ForgeBridgeError> {
    if !ROUTED_COMMANDS.contains(&command) {
        return Err(ForgeBridgeError::new(
            "unknown_command",
            format!("{command} is not a routed nvim-forge command"),
            2,
        ));
    }
    refuse_reentrant_route()?;
    let forge_root = resolve_forge_root()?;
    let uv = resolve_uv().await?;
    Ok((forge_root, uv))
}

/// Run one routed Forge command in machine mode and return its validated
/// `nvim-forge/v1` payload without printing it. `cwd` selects the project
/// context (defaults to the process working directory).
pub async fn run_json(
    command: &str,
    args: &[OsString],
    cwd: Option<&Path>,
) -> Result<ForgeJsonOutcome, ForgeBridgeError> {
    let (forge_root, uv) = prepare(command).await?;
    execute_json(command, args, cwd, &forge_root, &uv).await
}

async fn execute_json(
    command: &str,
    args: &[OsString],
    cwd: Option<&Path>,
    forge_root: &Path,
    uv: &Path,
) -> Result<ForgeJsonOutcome, ForgeBridgeError> {
    let mut cmd = build_command(uv, forge_root, command, args);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    isolate_process_group(&mut cmd);
    let mut child = cmd.spawn().map_err(|error| {
        ForgeBridgeError::new(
            "spawn_failed",
            format!("failed to spawn nvim-forge {command}: {error}"),
            3,
        )
    })?;
    let pid = child.id();
    let mut group_guard = ForgeGroupGuard { pgid: pid };
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| ForgeBridgeError::new("spawn_failed", "missing stdout pipe", 1))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| ForgeBridgeError::new("spawn_failed", "missing stderr pipe", 1))?;
    let timeout = machine_timeout();
    // Drain stdout and stderr concurrently with child.wait(); sequential reads
    // deadlock when stderr fills its pipe before stdout is produced. Reader
    // tasks write into shared buffers and drain past their retention cap so
    // verbose children never block or receive early SIGPIPE, and the timeout
    // branch can still read the inner cleanup marker emitted on SIGTERM.
    let stdout_shared = std::sync::Arc::new(std::sync::Mutex::new((Vec::new(), false)));
    let stderr_shared = std::sync::Arc::new(std::sync::Mutex::new((Vec::new(), false)));
    let mut stdout_task = tokio::spawn(drain_stream(
        stdout,
        MAX_JSON_BYTES,
        std::sync::Arc::clone(&stdout_shared),
    ));
    let mut stderr_task = tokio::spawn(drain_stream(
        stderr,
        MAX_STDERR_BYTES,
        std::sync::Arc::clone(&stderr_shared),
    ));
    let mut io_future =
        Box::pin(async { tokio::join!(child.wait(), &mut stdout_task, &mut stderr_task) });
    let status = match timeout {
        Some(duration) => match tokio::time::timeout(duration, &mut io_future).await {
            Ok((status, _, _)) => {
                group_guard.pgid = None;
                status
            }
            Err(_) => {
                drop(io_future);
                let (_status, mut cleanup) =
                    terminate_and_reap(&mut child, pid, Duration::from_millis(1500)).await;
                group_guard.pgid = None;
                for task in [&mut stdout_task, &mut stderr_task] {
                    if tokio::time::timeout(Duration::from_secs(2), &mut *task)
                        .await
                        .is_err()
                    {
                        task.abort();
                        let _ = task.await;
                    }
                }
                let inner_marker = inner_cleanup_marker(&stderr_shared);
                let inner_confirmed = inner_marker
                    .as_ref()
                    .and_then(|m| m.get("cleanup_confirmed"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if let Some(map) = cleanup.as_object_mut() {
                    map.insert(
                        "inner_cleanup".to_string(),
                        serde_json::json!({
                            "reported": inner_marker.is_some(),
                            "confirmed": inner_marker.is_some() && inner_confirmed,
                            "detail": inner_marker,
                        }),
                    );
                }
                let confirmed = cleanup
                    .get("cleanup_confirmed")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                    && inner_confirmed;
                if let Some(map) = cleanup.as_object_mut() {
                    map.insert("cleanup_confirmed".to_string(), json!(confirmed));
                }
                return Err(ForgeBridgeError::new(
                    "timeout",
                    format!(
                        "nvim-forge {command} did not finish within {} ms; process group cleanup confirmed={confirmed} (inner cleanup reported={})",
                        duration.as_millis(),
                        cleanup.get("inner_cleanup").and_then(|v| v.get("reported")).and_then(Value::as_bool).unwrap_or(false)
                    ),
                    1,
                )
                .with_cleanup(cleanup)
                .with_hint("The operation may have been interrupted before completion; inspect the target state read-only before retrying"));
            }
        },
        None => {
            let (status, _, _) = (&mut io_future).await;
            group_guard.pgid = None;
            status
        }
    };
    let (stdout_bytes, stdout_exceeded) = stdout_shared
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone();
    let (stderr_bytes, _stderr_exceeded) = stderr_shared
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone();
    if !stderr_bytes.is_empty() {
        let _ = tokio::io::AsyncWriteExt::write_all(&mut tokio::io::stderr(), &stderr_bytes).await;
        let _ = tokio::io::AsyncWriteExt::write_all(&mut tokio::io::stderr(), b"\n").await;
    }
    let status = status.map_err(|error| {
        ForgeBridgeError::new(
            "spawn_failed",
            format!("failed to wait for nvim-forge {command}: {error}"),
            1,
        )
    })?;
    if stdout_exceeded {
        return Err(ForgeBridgeError::new(
            "output_too_large",
            format!("nvim-forge {command} JSON output exceeded {MAX_JSON_BYTES} bytes"),
            1,
        )
        .with_hint(
            "No partial output was accepted; inspect the project state read-only before retrying",
        ));
    }
    let text = String::from_utf8(stdout_bytes).map_err(|_| {
        ForgeBridgeError::new(
            "invalid_json",
            format!("nvim-forge {command} produced non-UTF-8 stdout"),
            1,
        )
    })?;
    let parsed: Value = serde_json::from_str(text.trim()).map_err(|error| {
        ForgeBridgeError::new(
            "invalid_json",
            format!("nvim-forge {command} did not emit one JSON document: {error}"),
            1,
        )
        .with_hint("No retry was attempted; inspect the project state read-only before retrying")
    })?;
    let exit_code = status.code().unwrap_or(1);
    validate_payload(command, &parsed, exit_code)?;
    Ok(ForgeJsonOutcome {
        payload: parsed,
        exit_code,
    })
}

/// Run a routed Forge command from the CLI.
///
/// Interactive `dev` and human-mode commands inherit stdio and return the
/// child's exit code. Machine mode (`--json`) validates a single bounded JSON
/// document before writing it to stdout.
pub async fn run_cli(command: &str, args: &[OsString]) -> Result<(), ForgeBridgeError> {
    let json_mode = command != "dev" && args.iter().any(|arg| arg == OsStr::new("--json"));

    if command == "dev" || !json_mode {
        let (forge_root, uv) = prepare(command).await?;
        let mut cmd = build_command(&uv, &forge_root, command, args);
        cmd.stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
        isolate_process_group(&mut cmd);
        let child = cmd.spawn().map_err(|error| {
            ForgeBridgeError::new(
                "spawn_failed",
                format!("failed to spawn nvim-forge {command}: {error}"),
                3,
            )
        })?;
        let timeout = if command == "dev" {
            None
        } else {
            machine_timeout()
        };
        let status = wait_for_exit(child, timeout).await?;
        let code = status.code().unwrap_or(1);
        if code != 0 {
            return Err(ForgeBridgeError::new(
                "command_failed",
                format!("nvim-forge {command} exited with status {code}"),
                normalize_exit_code(code),
            ));
        }
        return Ok(());
    }

    let outcome = run_json(command, args, None).await?;
    println!(
        "{}",
        serde_json::to_string(&outcome.payload).map_err(|error| {
            ForgeBridgeError::new("invalid_json", format!("serialize output: {error}"), 1)
        })?
    );
    let code = outcome.exit_code;
    if code != 0 || outcome.payload.get("status").and_then(Value::as_str) == Some("error") {
        let exit = if code == 0 { 1 } else { code };
        return Err(ForgeBridgeError::new(
            "command_failed",
            format!("nvim-forge {command} failed with status {exit}"),
            normalize_exit_code(exit),
        ));
    }
    Ok(())
}

fn normalize_exit_code(code: i32) -> u8 {
    u8::try_from(code).unwrap_or(1).max(1)
}

fn validate_payload(command: &str, value: &Value, child_code: i32) -> Result<(), ForgeBridgeError> {
    let object = value.as_object().ok_or_else(|| {
        ForgeBridgeError::new(
            "invalid_json",
            format!("nvim-forge {command} JSON document must be an object"),
            1,
        )
    })?;
    let schema = object
        .get("schema_version")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if schema != FORGE_SCHEMA_VERSION {
        return Err(ForgeBridgeError::new(
            "protocol_mismatch",
            format!(
                "nvim-forge {command} schema_version {schema:?} does not match {FORGE_SCHEMA_VERSION:?}"
            ),
            1,
        ));
    }
    for key in [
        "command",
        "status",
        "data",
        "diagnostics",
        "error",
        "message",
    ] {
        if !object.contains_key(key) {
            return Err(ForgeBridgeError::new(
                "protocol_mismatch",
                format!("nvim-forge {command} JSON document is missing {key:?}"),
                1,
            ));
        }
    }
    let payload_command = object
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if payload_command != command {
        return Err(ForgeBridgeError::new(
            "protocol_mismatch",
            format!(
                "nvim-forge JSON command {payload_command:?} does not match routed command {command:?}"
            ),
            1,
        ));
    }
    let status = object
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if status != "ok" && status != "error" {
        return Err(ForgeBridgeError::new(
            "protocol_mismatch",
            format!("nvim-forge {command} JSON status {status:?} is not ok or error"),
            1,
        ));
    }
    if status == "error" && child_code == 0 {
        return Err(ForgeBridgeError::new(
            "protocol_mismatch",
            format!("nvim-forge {command} reported error status with exit code 0"),
            1,
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn version_parsing_handles_uv_output() {
        assert_eq!(parse_version_tuple("uv 0.6.9"), Some((0, 6, 9)));
        assert_eq!(parse_version_tuple("uv 0.5.0 (abc 2024)"), Some((0, 5, 0)));
        assert_eq!(parse_version_tuple("uv 1.2"), Some((1, 2, 0)));
        assert_eq!(parse_version_tuple("no digits"), None);
    }

    #[test]
    fn bundled_forge_command_keeps_venv_and_pycache_outside_resource_root() {
        let forge_root =
            PathBuf::from("/tmp/nvimpilot-test-root/nvim-pilot/resources/0.8.0-rc.1/forge");
        let cmd = build_command(Path::new("/usr/bin/uv"), &forge_root, "templates", &[]);
        let envs: std::collections::BTreeMap<OsString, OsString> = cmd
            .as_std()
            .get_envs()
            .filter_map(|(key, value)| value.map(|v| (key.to_os_string(), v.to_os_string())))
            .collect();
        if std::env::var_os("UV_PROJECT_ENVIRONMENT").is_none() {
            let venv = envs
                .get(OsStr::new("UV_PROJECT_ENVIRONMENT"))
                .expect("installed forge sets UV_PROJECT_ENVIRONMENT");
            assert!(venv.to_string_lossy().ends_with("-venv"), "{venv:?}");
            assert!(
                !Path::new(venv.as_os_str()).starts_with(&forge_root),
                "{venv:?}"
            );
        }
        if std::env::var_os("PYTHONPYCACHEPREFIX").is_none() {
            let pycache = envs
                .get(OsStr::new("PYTHONPYCACHEPREFIX"))
                .expect("installed forge sets PYTHONPYCACHEPREFIX");
            assert!(
                pycache.to_string_lossy().ends_with("-pycache"),
                "{pycache:?}"
            );
            assert!(
                !Path::new(pycache.as_os_str()).starts_with(&forge_root),
                "{pycache:?}"
            );
        }
    }

    #[test]
    fn routed_command_detection_skips_flags() {
        let args = vec![OsString::from("--json"), OsString::from("new")];
        assert_eq!(routed_command_name(&args).as_deref(), Some("new"));
        let args = vec![OsString::from("--help")];
        assert_eq!(routed_command_name(&args), None);
    }

    #[test]
    fn payload_validation_checks_schema_and_command() {
        let good = json!({
            "schema_version": FORGE_SCHEMA_VERSION,
            "command": "templates",
            "status": "ok",
            "data": {"templates": []},
            "diagnostics": [],
            "error": null,
            "message": "ok"
        });
        assert!(validate_payload("templates", &good, 0).is_ok());

        let mut bad_schema = good.clone();
        bad_schema["schema_version"] = json!("nvim-forge/v99");
        let error = validate_payload("templates", &bad_schema, 0).unwrap_err();
        assert_eq!(error.code, "protocol_mismatch");

        let mut wrong_command = good.clone();
        wrong_command["command"] = json!("doctor");
        let error = validate_payload("templates", &wrong_command, 0).unwrap_err();
        assert_eq!(error.code, "protocol_mismatch");

        let mut missing = good;
        missing.as_object_mut().unwrap().remove("diagnostics");
        let error = validate_payload("templates", &missing, 0).unwrap_err();
        assert_eq!(error.code, "protocol_mismatch");

        let error_status = json!({
            "schema_version": FORGE_SCHEMA_VERSION,
            "command": "new",
            "status": "error",
            "data": null,
            "diagnostics": [],
            "error": {"code": "usage_error", "message": "bad"},
            "message": null
        });
        let error = validate_payload("new", &error_status, 0).unwrap_err();
        assert_eq!(error.code, "protocol_mismatch");
        assert!(validate_payload("new", &error_status, 2).is_ok());
    }

    #[test]
    fn exit_codes_normalize_without_zero() {
        assert_eq!(normalize_exit_code(2), 2);
        assert_eq!(normalize_exit_code(0), 1);
        assert_eq!(normalize_exit_code(300), 1);
    }
}
