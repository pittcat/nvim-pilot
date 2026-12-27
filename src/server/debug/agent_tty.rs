//! Optional agent-tty backend (KTD1-KTD3, R1-R5).
//!
//! `agent-tty` owns the managed pseudo-terminal and renderer. This module
//! talks to its released CLI through a fixed executable, fixed subcommands,
//! separate arguments and JSON envelopes. It never goes through a shell and
//! never falls back to another backend when a capability is missing.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::Mutex as AsyncMutex;

use super::recovery::{self, ProcessQuery, ProcessVerdict};
use crate::neovim::ui::grid::{Cell, Cursor, Frame, MAX_GRID_COLS, MAX_GRID_ROWS};
use crate::neovim::ui::{HistoryError, UiRuntime};

/// Default executable name. Resolved once through `PATH`.
pub const AGENT_TTY_BIN: &str = "agent-tty";
/// Environment override used by tests and controlled environments. It must
/// name an executable file; the value is never spliced into a command line.
pub const AGENT_TTY_BIN_ENV: &str = "NVIM_PILOT_AGENT_TTY_BIN";
/// Highest output accepted from one CLI invocation.
pub const MAX_CLI_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
/// Maximum accepted screenshot or recording bytes.
pub const MAX_MEDIA_BYTES: usize = 8 * 1024 * 1024;
/// Timeout allowed for a recording export.
pub const RECORD_EXPORT_TIMEOUT: Duration = Duration::from_secs(180);
/// Supported released minor line (0.5.x).
pub const SUPPORTED_CLI_MAJOR: u64 = 0;
pub const SUPPORTED_CLI_MINOR: u64 = 5;
/// Supported protocol line (0.1.x).
pub const SUPPORTED_PROTOCOL_MAJOR: u64 = 0;
pub const SUPPORTED_PROTOCOL_MINOR: u64 = 1;
/// Lifetime of a returned media artifact reference.
pub const MEDIA_ARTIFACT_TTL_MS: u64 = 5 * 60 * 1000;
/// Released npm package pinned to the verified CLI compatibility line.
pub const AGENT_TTY_PACKAGE: &str = "agent-tty@0.5.0";
/// Install or upgrade command shown to users and agents. It is never run by
/// nvim-pilot itself.
pub const AGENT_TTY_INSTALL_COMMAND: &str = "npm install -g agent-tty@0.5.0";
/// Documentation reference for prerequisites and compatibility.
pub const AGENT_TTY_DOCS_REFERENCE: &str = "docs/agent-tty.md";
/// Upstream project location.
pub const AGENT_TTY_REPOSITORY_URL: &str = "https://github.com/coder/agent-tty";

/// Structured CLI/transport error. It never carries raw stderr beyond a
/// bounded message.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentTtyError {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub auto_retry: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Structured install/upgrade guidance for a failed preflight. It is purely
/// advisory: nvim-pilot never downloads or installs the CLI automatically.
pub fn remediation_for(error: &AgentTtyError) -> Option<Value> {
    let action = match error.code.as_str() {
        "cli_missing" => "install_cli",
        "unsupported_cli_version" | "unsupported_protocol" => "upgrade_cli",
        _ => return None,
    };
    Some(json!({
        "action": action,
        "package": AGENT_TTY_PACKAGE,
        "command": AGENT_TTY_INSTALL_COMMAND,
        "supported_cli": format!("{SUPPORTED_CLI_MAJOR}.{SUPPORTED_CLI_MINOR}.x"),
        "supported_protocol": format!("{SUPPORTED_PROTOCOL_MAJOR}.{SUPPORTED_PROTOCOL_MINOR}.x"),
        "verified_platform": "linux-x86_64",
        "prerequisites": [
            "Node.js runtime with node-pty build support",
            "Playwright Chromium only for screenshot and recording export",
        ],
        "requires_user_confirmation": true,
        "automatic_install": false,
        "alternatives": ["temporary", "persistent"],
        "docs": AGENT_TTY_DOCS_REFERENCE,
        "repository": AGENT_TTY_REPOSITORY_URL,
        "instruction": "Ask the user before running the install command; nvim-pilot never installs or downloads agent-tty automatically.",
    }))
}

impl AgentTtyError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            exit_code: None,
            details: None,
            auto_retry: false,
        }
    }

    pub fn with_exit(mut self, exit_code: Option<i32>) -> Self {
        self.exit_code = exit_code;
        self
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| {
            json!({
                "code": self.code,
                "message": self.message,
                "auto_retry": false,
            })
        })
    }
}

impl std::fmt::Display for AgentTtyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for AgentTtyError {}

/// Error reported inside an agent-tty JSON envelope.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CliError {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub details: Option<Value>,
}

/// One parsed JSON command envelope.
#[derive(Debug, Clone)]
pub struct CliEnvelope {
    pub ok: bool,
    pub result: Option<Value>,
    pub error: Option<CliError>,
}

impl CliEnvelope {
    pub fn require_result(&self, command: &str) -> Result<Value, AgentTtyError> {
        if self.ok
            && let Some(result) = &self.result
        {
            return Ok(result.clone());
        }
        let error = self.error.clone();
        Err(AgentTtyError {
            code: error
                .as_ref()
                .map(|error| error.code.clone())
                .unwrap_or_else(|| "cli_command_failed".to_string()),
            message: error
                .as_ref()
                .map(|error| error.message.clone())
                .unwrap_or_else(|| format!("agent-tty {command} did not return a result")),
            exit_code: None,
            details: error.and_then(|error| error.details),
            auto_retry: false,
        })
    }

    pub fn error_type(&self) -> AgentTtyError {
        match &self.error {
            Some(error) => AgentTtyError {
                code: error.code.clone(),
                message: error.message.clone(),
                exit_code: None,
                details: error.details.clone(),
                auto_retry: false,
            },
            None => AgentTtyError::new(
                "cli_command_failed",
                "agent-tty returned an unsuccessful envelope without an error object",
            ),
        }
    }
}

/// Shared executable resolution. The path is validated once and passed as a
/// single argv element to every spawn.
pub fn resolve_program() -> Result<PathBuf, AgentTtyError> {
    if let Some(raw) = std::env::var_os(AGENT_TTY_BIN_ENV) {
        let path = PathBuf::from(&raw);
        if raw.is_empty() {
            return Err(AgentTtyError::new(
                "cli_missing",
                format!("{AGENT_TTY_BIN_ENV} is empty"),
            ));
        }
        if raw.to_string_lossy().contains(std::path::MAIN_SEPARATOR) {
            return validate_program(path);
        }
        return find_in_path(&path);
    }
    find_in_path(Path::new(AGENT_TTY_BIN))
}

fn validate_program(path: PathBuf) -> Result<PathBuf, AgentTtyError> {
    let metadata = std::fs::metadata(&path).map_err(|error| {
        AgentTtyError::new(
            "cli_missing",
            format!(
                "agent-tty executable {} is not usable: {error}; ask the user to reinstall it with `{AGENT_TTY_INSTALL_COMMAND}` (never install automatically)",
                path.display()
            ),
        )
    })?;
    if !metadata.is_file() {
        return Err(AgentTtyError::new(
            "cli_missing",
            format!(
                "agent-tty path {} is not a regular file; ask the user to reinstall it with `{AGENT_TTY_INSTALL_COMMAND}` (never install automatically)",
                path.display()
            ),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return Err(AgentTtyError::new(
                "cli_missing",
                format!(
                    "agent-tty path {} is not executable; ask the user to reinstall it with `{AGENT_TTY_INSTALL_COMMAND}` (never install automatically)",
                    path.display()
                ),
            ));
        }
    }
    let canonical = path.canonicalize().map_err(|error| {
        AgentTtyError::new(
            "cli_missing",
            format!("cannot resolve agent-tty path {}: {error}", path.display()),
        )
    })?;
    Ok(canonical)
}

fn find_in_path(name: &Path) -> Result<PathBuf, AgentTtyError> {
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let Ok(meta) = candidate.metadata() else {
                    continue;
                };
                if meta.permissions().mode() & 0o111 == 0 {
                    continue;
                }
            }
            if let Ok(canonical) = candidate.canonicalize() {
                return Ok(canonical);
            }
        }
    }
    Err(AgentTtyError::new(
        "cli_missing",
        format!(
            "agent-tty CLI not found (looked for {} on PATH or {AGENT_TTY_BIN_ENV}); ask the user to install the released package with `{AGENT_TTY_INSTALL_COMMAND}` (verified {SUPPORTED_CLI_MAJOR}.{SUPPORTED_CLI_MINOR}.x; never install automatically) or select the native temporary/persistent backend",
            name.display()
        ),
    ))
}

struct CliOutput {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    exit_code: Option<i32>,
}

async fn read_bounded<R: AsyncRead + Unpin>(
    mut reader: R,
    limit: usize,
) -> std::io::Result<(Vec<u8>, bool)> {
    let mut output = Vec::new();
    let mut buffer = [0u8; 8192];
    let mut truncated = false;
    loop {
        let read = reader.read(&mut buffer).await?;
        if read == 0 {
            break;
        }
        if output.len() + read > limit {
            let keep = limit.saturating_sub(output.len());
            output.extend_from_slice(&buffer[..keep]);
            truncated = true;
            // Stop consuming; dropping the pipe signals the child.
            break;
        }
        output.extend_from_slice(&buffer[..read]);
    }
    Ok((output, truncated))
}

fn cli_args(home: Option<&Path>, args: &[String]) -> Vec<OsString> {
    let mut all_args: Vec<OsString> = Vec::new();
    if let Some(home) = home {
        all_args.push(OsString::from("--home"));
        all_args.push(home.as_os_str().to_os_string());
    }
    all_args.push(OsString::from("--no-color"));
    for arg in args {
        all_args.push(OsString::from(arg));
    }
    all_args
}

const CLI_ENV_WHITELIST: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "TMPDIR",
    "TMP",
    "TEMP",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "XDG_CACHE_HOME",
    "PLAYWRIGHT_BROWSERS_PATH",
    "SYSTEMROOT",
    "COMSPEC",
    "PATHEXT",
];

fn cli_env_values() -> Vec<(String, OsString)> {
    let mut envs: Vec<(String, OsString)> = Vec::new();
    for key in CLI_ENV_WHITELIST {
        if let Some(value) = std::env::var_os(key) {
            envs.push(((*key).to_string(), value));
        }
    }
    envs.push(("NO_COLOR".to_string(), OsString::from("1")));
    if !envs
        .iter()
        .any(|(key, _)| key == "PLAYWRIGHT_BROWSERS_PATH")
        && let Some(home) = std::env::var_os("HOME")
    {
        let cache = PathBuf::from(home).join(".cache/ms-playwright");
        if cache.is_dir() {
            envs.push((
                "PLAYWRIGHT_BROWSERS_PATH".to_string(),
                cache.into_os_string(),
            ));
        }
    }
    envs
}

fn cli_command(program: &Path, home: Option<&Path>, args: &[String]) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    command.args(cli_args(home, args));
    // Whitelist the inherited environment. Neovim-specific variables and
    // caller-authored values never leak through the CLI host.
    command.env_clear();
    for (key, value) in cli_env_values() {
        command.env(key, value);
    }
    command
}

fn cli_command_std(program: &Path, home: Option<&Path>, args: &[String]) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    command.args(cli_args(home, args));
    command.env_clear();
    for (key, value) in cli_env_values() {
        command.env(key, value);
    }
    command
}

/// Invoke one fixed agent-tty command and parse its JSON envelope. One
/// absolute deadline covers process start, wait and pipe draining.
pub async fn run_cli(
    program: &Path,
    home: Option<&Path>,
    args: &[String],
    timeout: Duration,
) -> Result<CliEnvelope, AgentTtyError> {
    let mut command = cli_command(program, home, args);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let deadline = tokio::time::Instant::from_std(Instant::now() + timeout);
    let mut child = command.spawn().map_err(|error| {
        AgentTtyError::new(
            "cli_spawn_failed",
            format!("cannot start agent-tty: {error}"),
        )
    })?;
    let stdout = child.stdout.take().ok_or_else(|| {
        AgentTtyError::new("cli_spawn_failed", "agent-tty stdout pipe was not captured")
    })?;
    let stderr = child.stderr.take().ok_or_else(|| {
        AgentTtyError::new("cli_spawn_failed", "agent-tty stderr pipe was not captured")
    })?;
    let mut stdout_task = tokio::spawn(read_bounded(stdout, MAX_CLI_OUTPUT_BYTES));
    let mut stderr_task = tokio::spawn(read_bounded(stderr, 64 * 1024));
    let mut timed_out = false;
    let status = match tokio::time::timeout_at(deadline, child.wait()).await {
        Ok(Ok(status)) => Some(status),
        Ok(Err(error)) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            stdout_task.abort();
            stderr_task.abort();
            let _ = (&mut stdout_task).await;
            let _ = (&mut stderr_task).await;
            return Err(AgentTtyError::new(
                "cli_wait_failed",
                format!("agent-tty wait failed: {error}"),
            ));
        }
        Err(_) => {
            timed_out = true;
            let _ = child.kill().await;
            let _ = child.wait().await;
            None
        }
    };
    if timed_out {
        stdout_task.abort();
        stderr_task.abort();
        let _ = (&mut stdout_task).await;
        let _ = (&mut stderr_task).await;
        return Err(AgentTtyError::new(
            "cli_timeout",
            format!(
                "agent-tty {} timed out after {} ms",
                args.first().map(String::as_str).unwrap_or("command"),
                timeout.as_millis()
            ),
        ));
    }
    // Pipe readers share the same absolute deadline: a descendant holding a
    // pipe open must not extend the operation deadline.
    let pipes = tokio::time::timeout_at(deadline, async {
        let stdout = (&mut stdout_task).await;
        let stderr = (&mut stderr_task).await;
        (stdout, stderr)
    })
    .await;
    let (stdout_result, stderr_result) = match pipes {
        Ok(value) => value,
        Err(_) => {
            stdout_task.abort();
            stderr_task.abort();
            return Err(AgentTtyError::new(
                "cli_timeout",
                format!(
                    "agent-tty {} timed out while draining output after {} ms",
                    args.first().map(String::as_str).unwrap_or("command"),
                    timeout.as_millis()
                ),
            ));
        }
    };
    let (stdout_bytes, stdout_truncated) = match stdout_result {
        Ok(Ok(value)) => value,
        _ => (Vec::new(), false),
    };
    let (stderr_bytes, stderr_truncated) = match stderr_result {
        Ok(Ok(value)) => value,
        _ => (Vec::new(), false),
    };
    let exit_code = status.and_then(|status| status.code());
    if stdout_truncated {
        return Err(AgentTtyError::new(
            "cli_output_too_large",
            format!(
                "agent-tty output exceeded the {} byte limit",
                MAX_CLI_OUTPUT_BYTES
            ),
        ));
    }
    let _ = stderr_truncated;
    let output = CliOutput {
        stdout: stdout_bytes,
        stderr: stderr_bytes,
        exit_code,
    };
    parse_envelope(
        &output,
        args.first().map(String::as_str).unwrap_or("command"),
    )
}

fn parse_envelope(output: &CliOutput, command: &str) -> Result<CliEnvelope, AgentTtyError> {
    let text = String::from_utf8(output.stdout.clone()).map_err(|_| {
        AgentTtyError::new(
            "cli_invalid_json",
            format!("agent-tty {command} wrote non-UTF-8 JSON output"),
        )
    })?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let message = stderr.trim();
        return Err(AgentTtyError::new(
            "cli_invalid_json",
            format!(
                "agent-tty {command} wrote no JSON output{}",
                if message.is_empty() {
                    String::new()
                } else {
                    format!(": {}", truncate_message(message))
                }
            ),
        )
        .with_exit(output.exit_code));
    }
    let raw: Value = serde_json::from_str(trimmed).map_err(|error| {
        let stderr = String::from_utf8_lossy(&output.stderr);
        AgentTtyError::new(
            "cli_invalid_json",
            format!(
                "agent-tty {command} wrote invalid JSON: {error}; stderr: {}",
                truncate_message(stderr.trim())
            ),
        )
        .with_exit(output.exit_code)
    })?;
    if !raw.is_object() {
        return Err(AgentTtyError::new(
            "cli_invalid_json",
            format!("agent-tty {command} JSON envelope is not an object"),
        )
        .with_exit(output.exit_code));
    }
    let ok = raw.get("ok").and_then(Value::as_bool).ok_or_else(|| {
        AgentTtyError::new(
            "cli_invalid_json",
            format!("agent-tty {command} envelope lacks boolean ok"),
        )
        .with_exit(output.exit_code)
    })?;
    let result = match raw.get("result") {
        Some(Value::Null) | None => None,
        Some(value) => Some(value.clone()),
    };
    let error = match raw.get("error") {
        Some(Value::Object(map)) => Some(CliError {
            code: map
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("cli_error")
                .to_string(),
            message: map
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("agent-tty command failed")
                .to_string(),
            details: map.get("details").cloned(),
        }),
        _ => None,
    };
    if ok && result.is_none() && output.exit_code != Some(0) {
        return Err(AgentTtyError::new(
            "cli_invalid_json",
            format!(
                "agent-tty {command} reported ok without a result (exit {:?})",
                output.exit_code
            ),
        ));
    }
    if !ok && error.is_none() {
        // Some transport-level errors print an error envelope with only a
        // message. Keep it as a bounded failure rather than inventing retries.
        return Ok(CliEnvelope {
            ok: false,
            result,
            error: Some(CliError {
                code: "cli_error".to_string(),
                message: format!("agent-tty {command} failed"),
                details: None,
            }),
        });
    }
    Ok(CliEnvelope { ok, result, error })
}

fn truncate_message(text: &str) -> String {
    const MAX: usize = 512;
    if text.len() <= MAX {
        return text.to_string();
    }
    let mut end = MAX;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &text[..end])
}

/// One availability item reported to plan/create.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Availability {
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Availability {
    pub fn yes() -> Self {
        Self {
            available: true,
            reason: None,
        }
    }

    pub fn no(reason: impl Into<String>) -> Self {
        Self {
            available: false,
            reason: Some(reason.into()),
        }
    }
}

/// Result of probing the explicit external backend. Every supported item
/// states whether it is available and why not.
#[derive(Debug, Clone, Serialize)]
pub struct PreflightReport {
    pub status: String,
    pub cli_version: String,
    pub protocol_version: String,
    pub runtime: Value,
    pub renderer_backends: Vec<String>,
    pub checks: Value,
    pub capabilities: Value,
    pub availability: BTreeMap<String, Availability>,
    pub unavailable: Vec<Value>,
    pub reasons: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Value>,
    /// Install or upgrade guidance when the CLI is missing or incompatible.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remediation: Option<Value>,
}

impl PreflightReport {
    pub fn available(&self) -> bool {
        self.status == "ok"
    }

    pub fn core_available(&self) -> bool {
        self.availability
            .get("core")
            .is_some_and(|availability| availability.available)
    }

    pub fn text_available(&self) -> bool {
        self.availability
            .get("text")
            .is_some_and(|availability| availability.available)
    }

    pub fn wait_available(&self) -> bool {
        self.availability
            .get("wait")
            .is_some_and(|availability| availability.available)
    }

    pub fn screenshot_available(&self) -> bool {
        self.availability
            .get("screenshot")
            .is_some_and(|availability| availability.available)
    }

    pub fn recording_available(&self) -> bool {
        self.availability
            .get("recording")
            .is_some_and(|availability| availability.available)
    }

    pub fn input_available(&self) -> bool {
        self.availability
            .get("input")
            .is_some_and(|availability| availability.available)
    }

    pub fn resize_available(&self) -> bool {
        self.availability
            .get("resize")
            .is_some_and(|availability| availability.available)
    }

    pub fn recover_available(&self) -> bool {
        self.availability
            .get("recover")
            .is_some_and(|availability| availability.available)
    }

    /// Stable digest material for the confirmation digest: backend, CLI
    /// version, protocol, runtime, renderer set and each capability decision.
    pub fn digest_payload(&self) -> Value {
        json!({
            "backend": "agent_tty",
            "program": self.failure.as_ref().and_then(|failure| failure.get("program")).cloned(),
            "status": self.status,
            "cli_version": self.cli_version,
            "protocol_version": self.protocol_version,
            "runtime": self.runtime,
            "renderer_backends": self.renderer_backends,
            "availability": self.availability,
            "failure": self.failure,
            "recording_scope": {
                "max_media_bytes": MAX_MEDIA_BYTES,
                "max_cli_output_bytes": MAX_CLI_OUTPUT_BYTES,
                "media_ttl_ms": MEDIA_ARTIFACT_TTL_MS,
            },
        })
    }

    /// An unavailable report used only for plan output when the CLI probe
    /// could not run. Creation always refuses this report.
    pub fn unavailable(error: &AgentTtyError, program: Option<String>) -> Self {
        let reason = error.message.clone();
        let mut availability = BTreeMap::new();
        for item in [
            "core",
            "text",
            "wait",
            "input",
            "resize",
            "recover",
            "screenshot",
            "recording",
        ] {
            availability.insert(item.to_string(), Availability::no(reason.clone()));
        }
        let unavailable: Vec<Value> = availability
            .iter()
            .map(|(name, item)| {
                json!({
                    "capability": name,
                    "reason": item.reason.clone().unwrap_or_default(),
                })
            })
            .collect();
        let mut reasons = BTreeMap::new();
        reasons.insert("preflight".to_string(), reason);
        Self {
            status: "unavailable".to_string(),
            cli_version: String::new(),
            protocol_version: String::new(),
            runtime: Value::Null,
            renderer_backends: Vec::new(),
            checks: Value::Null,
            capabilities: json!([]),
            availability,
            unavailable,
            reasons,
            failure: Some(json!({
                "code": error.code,
                "message": error.message,
                "exit_code": error.exit_code,
                "program": program,
            })),
            remediation: remediation_for(error),
        }
    }
}

fn parse_semver(value: &str) -> Option<(u64, u64, u64)> {
    let core = value.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

fn parse_protocol(value: &str) -> Option<(u64, u64)> {
    let core = value.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    if parts.any(|patch| patch.parse::<u64>().is_err()) {
        return None;
    }
    Some((major, minor))
}

fn find_check<'a>(checks: &'a Value, key: &str, name: &str) -> Option<&'a Value> {
    checks
        .get(key)
        .and_then(Value::as_array)?
        .iter()
        .find(|item| item.get("name").and_then(Value::as_str) == Some(name))
}

fn check_status(check: Option<&Value>) -> Option<&str> {
    check?.get("status").and_then(Value::as_str)
}

fn check_reason(check: Option<&Value>) -> Option<String> {
    let check = check?;
    let message = check.get("message").and_then(Value::as_str).unwrap_or("");
    Some(format!(
        "{} {}: {}",
        check.get("name").and_then(Value::as_str).unwrap_or("check"),
        check_status(Some(check)).unwrap_or("failed"),
        truncate_message(message)
    ))
}

fn capability_entry<'a>(capabilities: &'a Value, name: &str) -> Option<&'a Value> {
    capabilities
        .as_array()?
        .iter()
        .find(|item| item.get("name").and_then(Value::as_str) == Some(name))
}

fn sanitize_capabilities(capabilities: &Value) -> Value {
    let Some(items) = capabilities.as_array() else {
        return json!([]);
    };
    Value::Array(
        items
            .iter()
            .filter_map(|item| {
                let name = item.get("name").and_then(Value::as_str)?;
                let status = item
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                let reason = item
                    .get("reason")
                    .and_then(Value::as_str)
                    .map(truncate_message);
                Some(json!({
                    "name": name,
                    "status": status,
                    "reason": reason,
                }))
            })
            .collect(),
    )
}

fn sanitize_checks(checks: &Value) -> Value {
    let mut out = serde_json::Map::new();
    if let Some(map) = checks.as_object() {
        for (group, items) in map {
            let Some(items) = items.as_array() else {
                continue;
            };
            out.insert(
                group.clone(),
                Value::Array(
                    items
                        .iter()
                        .filter_map(|item| {
                            let name = item.get("name").and_then(Value::as_str)?;
                            let status = item
                                .get("status")
                                .and_then(Value::as_str)
                                .unwrap_or("unknown");
                            let message = item
                                .get("message")
                                .and_then(Value::as_str)
                                .map(truncate_message);
                            Some(json!({
                                "name": name,
                                "status": status,
                                "message": message,
                            }))
                        })
                        .collect(),
                ),
            );
        }
    }
    Value::Object(out)
}

/// Probe the CLI with `version --json` and `doctor --json` in a fresh private
/// directory. The probe directory is removed before returning.
pub async fn preflight(timeout: Duration) -> Result<PreflightReport, AgentTtyError> {
    let program = resolve_program()?;
    preflight_program(&program, timeout).await
}

async fn preflight_program(
    program: &Path,
    timeout: Duration,
) -> Result<PreflightReport, AgentTtyError> {
    let version_envelope = run_cli(
        program,
        None,
        &["version".to_string(), "--json".to_string()],
        timeout.min(Duration::from_secs(15)),
    )
    .await?;
    let version = version_envelope.require_result("version")?;
    let cli_version = version
        .get("cliVersion")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            AgentTtyError::new(
                "cli_protocol_error",
                "agent-tty version result lacks cliVersion",
            )
        })?
        .to_string();
    let protocol_version = version
        .get("protocolVersion")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            AgentTtyError::new(
                "cli_protocol_error",
                "agent-tty version result lacks protocolVersion",
            )
        })?
        .to_string();
    let runtime = version.get("runtime").cloned().unwrap_or(Value::Null);
    let renderer_backends: Vec<String> = version
        .get("rendererBackends")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            AgentTtyError::new(
                "cli_protocol_error",
                "agent-tty version result lacks rendererBackends",
            )
        })?
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    if renderer_backends.is_empty() {
        return Err(AgentTtyError::new(
            "cli_protocol_error",
            "agent-tty version result declares no renderer backends",
        ));
    }
    let (major, minor, _) = parse_semver(&cli_version).ok_or_else(|| {
        AgentTtyError::new(
            "cli_protocol_error",
            format!("agent-tty reported an invalid CLI version: {cli_version}"),
        )
    })?;
    if (major, minor) != (SUPPORTED_CLI_MAJOR, SUPPORTED_CLI_MINOR) {
        return Err(AgentTtyError::new(
            "unsupported_cli_version",
            format!(
                "agent-tty CLI {cli_version} is outside the verified {SUPPORTED_CLI_MAJOR}.{SUPPORTED_CLI_MINOR}.x line"
            ),
        )
        .with_details(json!({
            "reported": cli_version,
            "supported": format!("{SUPPORTED_CLI_MAJOR}.{SUPPORTED_CLI_MINOR}.x"),
        })));
    }
    let (protocol_major, protocol_minor) = parse_protocol(&protocol_version).ok_or_else(|| {
        AgentTtyError::new(
            "unsupported_protocol",
            format!("agent-tty reported an invalid protocol version: {protocol_version}"),
        )
    })?;
    if (protocol_major, protocol_minor) != (SUPPORTED_PROTOCOL_MAJOR, SUPPORTED_PROTOCOL_MINOR) {
        return Err(AgentTtyError::new(
            "unsupported_protocol",
            format!(
                "agent-tty protocol {protocol_version} is not the verified {SUPPORTED_PROTOCOL_MAJOR}.{SUPPORTED_PROTOCOL_MINOR} protocol"
            ),
        )
        .with_details(json!({
            "reported": protocol_version,
            "supported": format!("{SUPPORTED_PROTOCOL_MAJOR}.{SUPPORTED_PROTOCOL_MINOR}"),
        })));
    }

    let probe_home = tempfile::Builder::new()
        .prefix("nvim-pilot-agent-tty-probe-")
        .tempdir()
        .map_err(|error| {
            AgentTtyError::new(
                "probe_directory_failed",
                format!("cannot create the preflight directory: {error}"),
            )
        })?;
    let doctor_envelope = run_cli(
        program,
        Some(probe_home.path()),
        &["doctor".to_string(), "--json".to_string()],
        timeout.max(Duration::from_secs(20)),
    )
    .await?;
    let doctor_result = match doctor_envelope.require_result("doctor") {
        Ok(result) => result,
        Err(error) => {
            let report = unavailable_doctor_report(
                cli_version,
                protocol_version,
                runtime,
                renderer_backends,
                error,
            );
            drop(probe_home);
            return Ok(report);
        }
    };
    if !doctor_result.is_object() {
        return Err(AgentTtyError::new(
            "cli_protocol_error",
            "agent-tty doctor result is not an object",
        ));
    }
    let doctor_ok = doctor_result
        .get("ok")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let checks = doctor_result.get("checks").cloned().unwrap_or(json!({}));
    let capabilities_raw = doctor_result
        .get("capabilities")
        .cloned()
        .unwrap_or(Value::Null);

    let mut reasons: BTreeMap<String, String> = BTreeMap::new();
    let pty_check = find_check(&checks, "environment", "pty-spawn");
    let pty_ok = match check_status(pty_check) {
        Some("pass") => true,
        Some(_) => {
            reasons.insert(
                "core".to_string(),
                check_reason(pty_check).unwrap_or_else(|| "pty-spawn check failed".to_string()),
            );
            false
        }
        None => {
            reasons.insert(
                "core".to_string(),
                "doctor did not report the pty-spawn check".to_string(),
            );
            false
        }
    };

    let capabilities_present = capabilities_raw.as_array().is_some();
    let cap_status = |name: &str| -> Option<bool> {
        capability_entry(&capabilities_raw, name)
            .map(|entry| entry.get("status").and_then(Value::as_str) == Some("available"))
    };
    let cap_reason = |name: &str| -> Option<String> {
        let entry = capability_entry(&capabilities_raw, name)?;
        let status = entry
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let reason = entry.get("reason").and_then(Value::as_str).unwrap_or("");
        Some(format!("{name} {status}: {}", truncate_message(reason)))
    };

    let snapshot_check = cap_status("snapshot");
    let ghostty_check = check_status(find_check(&checks, "renderer", "ghostty_web_available"));
    let native_check = check_status(find_check(&checks, "renderer", "libghostty_vt_available"));
    let text_available = match snapshot_check {
        Some(available) => available,
        None if capabilities_present => false,
        None => pty_ok && (ghostty_check == Some("pass") || native_check == Some("pass")),
    };
    if !text_available {
        let reason = if capabilities_present {
            cap_reason("snapshot").unwrap_or_else(|| "CLI did not declare snapshot".to_string())
        } else {
            let failed: Vec<String> = ["libghostty_vt_available", "ghostty_web_available"]
                .iter()
                .filter_map(|name| {
                    let check = find_check(&checks, "renderer", name);
                    let status = check_status(check);
                    if status == Some("pass") {
                        None
                    } else {
                        Some(check_reason(check).unwrap_or_else(|| format!("{name} not reported")))
                    }
                })
                .collect();
            format!(
                "no semantic snapshot renderer available ({})",
                failed.join("; ")
            )
        };
        reasons.insert("text".to_string(), reason);
    }

    let wait_available = match cap_status("wait") {
        Some(available) => available && pty_ok && text_available,
        None if capabilities_present => false,
        None => text_available,
    };
    if !wait_available {
        reasons.insert(
            "wait".to_string(),
            cap_reason("wait").unwrap_or_else(|| {
                if capabilities_present {
                    "CLI did not declare wait".to_string()
                } else {
                    "text snapshot renderer unavailable".to_string()
                }
            }),
        );
    }

    let screenshot_viable = find_check(&checks, "renderer", "screenshot_viable");
    let screenshot_cap = cap_status("screenshot");
    let screenshot_available = match screenshot_cap {
        Some(available) => {
            available && matches!(check_status(screenshot_viable), Some("pass") | None)
        }
        None if capabilities_present => false,
        None => {
            check_status(find_check(&checks, "renderer", "playwright_available")) == Some("pass")
                && check_status(find_check(&checks, "renderer", "browser_launch")) == Some("pass")
                && check_status(find_check(&checks, "renderer", "ghostty_web_available"))
                    == Some("pass")
                && check_status(screenshot_viable) == Some("pass")
        }
    };
    if !screenshot_available {
        let mut parts = Vec::new();
        if let Some(reason) = cap_reason("screenshot") {
            parts.push(reason);
        }
        for name in [
            "playwright_available",
            "browser_launch",
            "ghostty_web_available",
            "screenshot_viable",
        ] {
            let check = find_check(&checks, "renderer", name);
            if let Some(status) = check_status(check)
                && status != "pass"
            {
                parts.push(check_reason(check).unwrap_or_else(|| format!("{name} {status}")));
            }
        }
        if parts.is_empty() {
            parts.push("screenshot capability unavailable".to_string());
        }
        reasons.insert("screenshot".to_string(), parts.join("; "));
    }

    let recording_cap = cap_status("record-export-webm");
    let recording_available = recording_cap.unwrap_or_default();
    if !recording_available {
        reasons.insert(
            "recording".to_string(),
            cap_reason("record-export-webm")
                .unwrap_or_else(|| "CLI did not declare record-export-webm".to_string()),
        );
    }

    let core_available = pty_ok && text_available;
    let input_available = core_available;
    let resize_available = core_available;
    let recover_available = core_available;
    for item in ["input", "resize", "recover"] {
        if !core_available {
            reasons.insert(
                item.to_string(),
                reasons
                    .get("core")
                    .cloned()
                    .or_else(|| reasons.get("text").cloned())
                    .unwrap_or_else(|| "core terminal capabilities unavailable".to_string()),
            );
        }
    }
    if !core_available {
        let core_reason = reasons
            .get("core")
            .or_else(|| reasons.get("text"))
            .cloned()
            .unwrap_or_else(|| "core capabilities unavailable".to_string());
        reasons.entry("core".to_string()).or_insert(core_reason);
    }

    let mut availability = BTreeMap::new();
    let mut insert = |name: &str, available: bool| {
        let reason = if available {
            None
        } else {
            reasons
                .get(name)
                .cloned()
                .or_else(|| reasons.values().next().cloned())
                .or_else(|| Some("capability unavailable".to_string()))
        };
        availability.insert(name.to_string(), Availability { available, reason });
    };
    insert("core", core_available);
    insert("text", text_available && pty_ok);
    insert("wait", wait_available);
    insert("input", input_available);
    insert("resize", resize_available);
    insert("recover", recover_available);
    insert("screenshot", screenshot_available);
    insert("recording", recording_available);

    let unavailable: Vec<Value> = availability
        .iter()
        .filter(|(_, item)| !item.available)
        .map(|(name, item)| {
            json!({
                "capability": name,
                "reason": item.reason.clone().unwrap_or_default(),
            })
        })
        .collect();

    let status = if core_available && doctor_ok {
        "ok".to_string()
    } else {
        "unavailable".to_string()
    };

    let report = PreflightReport {
        status,
        cli_version,
        protocol_version,
        runtime,
        renderer_backends,
        checks: sanitize_checks(&checks),
        capabilities: sanitize_capabilities(&capabilities_raw),
        availability,
        unavailable,
        reasons,
        failure: if doctor_ok {
            None
        } else {
            Some(json!({
                "code": "doctor_failed",
                "message": "agent-tty doctor reported failing checks",
                "program": program.display().to_string(),
            }))
        },
        remediation: None,
    };
    drop(probe_home);
    Ok(report)
}

fn unavailable_doctor_report(
    cli_version: String,
    protocol_version: String,
    runtime: Value,
    renderer_backends: Vec<String>,
    error: AgentTtyError,
) -> PreflightReport {
    let mut report = PreflightReport::unavailable(&error, None);
    report.cli_version = cli_version;
    report.protocol_version = protocol_version;
    report.runtime = runtime;
    report.renderer_backends = renderer_backends;
    report
}

// ---------------------------------------------------------------------------
// Snapshot model and frame conversion
// ---------------------------------------------------------------------------

/// A snapshot read from `agent-tty snapshot --format structured --json`.
#[derive(Debug, Clone, Serialize)]
pub struct AgentSnapshot {
    /// Renderer event-log sequence. `-1` means no events had been recorded.
    pub seq: i64,
    pub cols: u16,
    pub rows: u16,
    pub cursor_row: u16,
    pub cursor_col: u16,
    pub is_alt_screen: bool,
    pub screen_hash: Option<String>,
    pub lines: Vec<String>,
    pub raw_lines: Vec<String>,
}

impl AgentSnapshot {
    pub fn frame(&self) -> Frame {
        let cols = self.cols.max(1);
        let rows = self.rows.max(1);
        let mut cells = Vec::with_capacity(usize::from(cols) * usize::from(rows));
        let mut lines = Vec::with_capacity(usize::from(rows));
        let mut raw_lines = Vec::with_capacity(usize::from(rows));
        for row in 0..usize::from(rows) {
            let text = self.lines.get(row).cloned().unwrap_or_default();
            let mut raw = String::new();
            let mut width_used = 0usize;
            for grapheme in
                unicode_segmentation::UnicodeSegmentation::graphemes(text.as_str(), true)
            {
                let width = unicode_width::UnicodeWidthStr::width(grapheme).max(1);
                if width_used >= usize::from(cols) {
                    break;
                }
                if width_used + width > usize::from(cols) {
                    break;
                }
                if width == 1 && grapheme.is_empty() {
                    continue;
                }
                cells.push(Cell::glyph(grapheme, 0));
                raw.push_str(grapheme);
                for _ in 1..width {
                    cells.push(Cell::continuation(0));
                }
                width_used += width;
            }
            while width_used < usize::from(cols) {
                cells.push(Cell::glyph(" ", 0));
                raw.push(' ');
                width_used += 1;
            }
            let trimmed = raw.trim_end_matches(' ').to_string();
            lines.push(trimmed);
            raw_lines.push(raw);
        }
        Frame {
            frame_id: String::new(),
            seq: 0,
            generation: 0,
            width: cols,
            height: rows,
            lines,
            raw_lines,
            cursor: Cursor {
                row: self.cursor_row.min(rows.saturating_sub(1)),
                col: self.cursor_col.min(cols.saturating_sub(1)),
            },
            mode: "unknown".to_string(),
            cells,
            source: "agent_tty_snapshot".to_string(),
            basis: "demand_snapshot".to_string(),
            cursor_available: true,
            columns_source: "snapshot_text_width".to_string(),
            colors: None,
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "seq": self.seq,
            "cols": self.cols,
            "rows": self.rows,
            "cursor": { "row": self.cursor_row, "col": self.cursor_col },
            "alt_screen": self.is_alt_screen,
            "screen_hash": self.screen_hash,
            "lines": self.lines,
        })
    }
}

/// Parse the structured snapshot result and bound every field.
pub fn parse_snapshot(result: &Value) -> Result<AgentSnapshot, AgentTtyError> {
    let seq = result
        .get("capturedAtSeq")
        .and_then(Value::as_i64)
        .ok_or_else(|| AgentTtyError::new("snapshot_invalid", "snapshot lacks capturedAtSeq"))?;
    if seq < -1 {
        return Err(AgentTtyError::new(
            "snapshot_invalid",
            format!("snapshot sequence {seq} is invalid"),
        ));
    }
    let cols = result
        .get("cols")
        .and_then(Value::as_u64)
        .ok_or_else(|| AgentTtyError::new("snapshot_invalid", "snapshot lacks cols"))?;
    let rows = result
        .get("rows")
        .and_then(Value::as_u64)
        .ok_or_else(|| AgentTtyError::new("snapshot_invalid", "snapshot lacks rows"))?;
    if cols == 0 || cols as usize > MAX_GRID_COLS || rows == 0 || rows as usize > MAX_GRID_ROWS {
        return Err(AgentTtyError::new(
            "snapshot_invalid",
            format!("snapshot dimensions {cols}x{rows} are outside the supported bounds"),
        ));
    }
    let cursor_row = result.get("cursorRow").and_then(Value::as_u64).unwrap_or(0);
    let cursor_col = result.get("cursorCol").and_then(Value::as_u64).unwrap_or(0);
    let lines = result
        .get("visibleLines")
        .and_then(Value::as_array)
        .ok_or_else(|| AgentTtyError::new("snapshot_invalid", "snapshot lacks visibleLines"))?;
    let mut out_lines = Vec::with_capacity(usize::from(rows as u16));
    let mut seen = vec![false; rows as usize];
    for item in lines {
        let row = item.get("row").and_then(Value::as_u64).ok_or_else(|| {
            AgentTtyError::new("snapshot_invalid", "visibleLines entry lacks row")
        })?;
        let text = item.get("text").and_then(Value::as_str).ok_or_else(|| {
            AgentTtyError::new("snapshot_invalid", "visibleLines entry lacks text")
        })?;
        if row >= rows {
            return Err(AgentTtyError::new(
                "snapshot_invalid",
                format!("visibleLines row {row} is outside {rows} rows"),
            ));
        }
        if seen[row as usize] {
            return Err(AgentTtyError::new(
                "snapshot_invalid",
                format!("visibleLines row {row} is duplicated"),
            ));
        }
        if text.chars().count() > usize::from(cols as u16) * 2 + 16 {
            return Err(AgentTtyError::new(
                "snapshot_invalid",
                format!("visibleLines row {row} exceeds the {cols} column bound"),
            ));
        }
        seen[row as usize] = true;
        out_lines.push((row as usize, text.to_string()));
    }
    if out_lines.len() != rows as usize {
        return Err(AgentTtyError::new(
            "snapshot_incomplete",
            format!("snapshot returned {} of {rows} rows", out_lines.len()),
        ));
    }
    out_lines.sort_by_key(|(row, _)| *row);
    let raw_lines: Vec<String> = out_lines.iter().map(|(_, text)| text.clone()).collect();
    let lines: Vec<String> = raw_lines
        .iter()
        .map(|line| line.trim_end_matches(' ').to_string())
        .collect();
    let cursor_row = cursor_row.min(rows - 1) as u16;
    let cursor_col = cursor_col.min(cols - 1) as u16;
    Ok(AgentSnapshot {
        seq,
        cols: cols as u16,
        rows: rows as u16,
        cursor_row,
        cursor_col,
        is_alt_screen: result
            .get("isAltScreen")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        screen_hash: result
            .get("screenHash")
            .and_then(Value::as_str)
            .map(str::to_string),
        lines,
        raw_lines,
    })
}

// ---------------------------------------------------------------------------
// Session handle
// ---------------------------------------------------------------------------

/// Input outcome reported by the managed terminal.
#[derive(Debug, Clone, Serialize)]
pub struct InputReport {
    pub status: String,
    pub accepted_bytes: usize,
    pub total_bytes: usize,
    pub uncertain: bool,
    pub accepted_keys: Vec<String>,
    pub seqs: Vec<i64>,
    pub writes: Vec<Value>,
    pub auto_retry: bool,
}

impl InputReport {
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Shutdown summary returned by the blocking fallback used in Drop.
#[derive(Debug, Clone, Default)]
pub struct AgentTtyShutdown {
    pub process_reaped: bool,
    pub reader_stopped: bool,
    pub notes: Vec<String>,
}

/// Managed agent-tty session owned by one experiment.
pub struct AgentTtySession {
    pub experiment_id: String,
    pub program: PathBuf,
    pub home: PathBuf,
    pub session_id: String,
    pub cli_version: String,
    pub preflight: Arc<PreflightReport>,
    observation: StdMutex<ObservationState>,
    input_lock: AsyncMutex<()>,
    state: StdMutex<SessionState>,
    visual_issue: StdMutex<Option<Value>>,
    shutdown_lock: AsyncMutex<()>,
    shutdown_result: StdMutex<Option<AgentTtyShutdown>>,
    identities: StdMutex<Vec<recovery::ProcessIdentity>>,
}

#[derive(Debug, Clone)]
enum SessionState {
    Ready,
    Uncertain(String),
    Closing,
    Closed,
    Residual(String),
}

#[derive(Debug)]
struct ObservationState {
    last_seq: i64,
    last_published_seq: i64,
    cols: u16,
    rows: u16,
}

impl std::fmt::Debug for AgentTtySession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentTtySession")
            .field("experiment_id", &self.experiment_id)
            .field("session_id", &self.session_id)
            .field("cli_version", &self.cli_version)
            .field("cols", &self.size().0)
            .field("rows", &self.size().1)
            .finish()
    }
}

impl AgentTtySession {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        experiment_id: String,
        program: PathBuf,
        home: PathBuf,
        session_id: String,
        preflight: Arc<PreflightReport>,
        cols: u16,
        rows: u16,
    ) -> Arc<Self> {
        Arc::new(Self {
            experiment_id,
            cli_version: preflight.cli_version.clone(),
            program,
            home,
            session_id,
            preflight,
            observation: StdMutex::new(ObservationState {
                last_seq: -2,
                last_published_seq: -2,
                cols,
                rows,
            }),
            input_lock: AsyncMutex::new(()),
            state: StdMutex::new(SessionState::Ready),
            visual_issue: StdMutex::new(None),
            shutdown_lock: AsyncMutex::new(()),
            shutdown_result: StdMutex::new(None),
            identities: StdMutex::new(Vec::new()),
        })
    }

    pub fn kind(&self) -> &'static str {
        "agent_tty"
    }

    pub fn source(&self) -> &'static str {
        "agent_tty_snapshot"
    }

    pub fn size(&self) -> (u16, u16) {
        let observation = self
            .observation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (observation.cols, observation.rows)
    }

    pub fn output_seq(&self) -> u64 {
        let observation = self
            .observation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if observation.last_seq < 0 {
            0
        } else {
            observation.last_seq as u64
        }
    }

    /// Record live process identities observed at handshake so cleanup can
    /// verify exit instead of trusting a CLI success flag.
    pub fn record_live_process(&self, pid: u32) {
        if let Some(identity) = recovery::process_identity(pid)
            && !self
                .identities
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains(&identity)
        {
            self.identities
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(identity);
        }
    }

    pub fn is_ready(&self) -> bool {
        matches!(
            *self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            SessionState::Ready
        )
    }

    pub fn uncertain_reason(&self) -> Option<String> {
        match &*self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            SessionState::Uncertain(reason) => Some(reason.clone()),
            _ => None,
        }
    }

    pub fn state_name(&self) -> &'static str {
        match *self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            SessionState::Ready => "ready",
            SessionState::Uncertain(_) => "uncertain",
            SessionState::Closing => "closing",
            SessionState::Closed => "closed",
            SessionState::Residual(_) => "residual",
        }
    }

    pub fn mark_uncertain(&self, reason: impl Into<String>) {
        *self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            SessionState::Uncertain(reason.into());
    }

    pub fn resolve_uncertain(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if matches!(*state, SessionState::Uncertain(_)) {
            *state = SessionState::Ready;
        }
    }

    fn ensure_open(&self) -> Result<(), AgentTtyError> {
        match &*self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            SessionState::Closed | SessionState::Closing => Err(AgentTtyError::new(
                "session_closed",
                "agent-tty session is closed",
            )),
            SessionState::Residual(reason) => Err(AgentTtyError::new(
                "session_residual",
                format!("agent-tty session cleanup was not confirmed: {reason}"),
            )),
            _ => Ok(()),
        }
    }

    /// Ordinary input is refused while a previous acknowledgement is
    /// uncertain. The caller must explicitly observe or recover first.
    fn ensure_ready_for_input(&self) -> Result<(), AgentTtyError> {
        match &*self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            SessionState::Ready => Ok(()),
            SessionState::Uncertain(reason) => Err(AgentTtyError::new(
                "session_uncertain",
                format!(
                    "previous input outcome is uncertain ({reason}); observe the terminal or send one explicit recovery key before more input"
                ),
            )),
            SessionState::Closed | SessionState::Closing => Err(AgentTtyError::new(
                "session_closed",
                "agent-tty session is closed",
            )),
            SessionState::Residual(reason) => Err(AgentTtyError::new(
                "session_residual",
                format!("agent-tty session cleanup was not confirmed: {reason}"),
            )),
        }
    }

    pub fn visual_issue(&self) -> Option<Value> {
        self.visual_issue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn set_visual_issue(&self, issue: Option<Value>) {
        *self
            .visual_issue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = issue;
    }

    async fn run_session_cli(
        &self,
        args: Vec<String>,
        timeout: Duration,
    ) -> Result<CliEnvelope, AgentTtyError> {
        self.ensure_open()?;
        run_cli(&self.program, Some(&self.home), &args, timeout).await
    }

    /// Take a structured snapshot and validate sequence ordering.
    pub async fn snapshot(&self, timeout: Duration) -> Result<AgentSnapshot, AgentTtyError> {
        let envelope = self
            .run_session_cli(
                vec![
                    "snapshot".to_string(),
                    self.session_id.clone(),
                    "--format".to_string(),
                    "structured".to_string(),
                    "--json".to_string(),
                ],
                timeout,
            )
            .await?;
        let result = envelope.require_result("snapshot")?;
        let snapshot = parse_snapshot(&result)?;
        {
            let mut observation = self
                .observation
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let previous = observation.last_seq;
            if previous >= -1 && snapshot.seq < previous {
                return Err(AgentTtyError::new(
                    "stale_snapshot_sequence",
                    format!(
                        "snapshot sequence {} is older than the last observed sequence {previous}",
                        snapshot.seq
                    ),
                )
                .with_details(json!({
                    "seq": snapshot.seq,
                    "last_seq": previous,
                    "session_id": self.session_id,
                })));
            }
            observation.last_seq = snapshot.seq;
            observation.cols = snapshot.cols;
            observation.rows = snapshot.rows;
        }
        // A successful explicit observation reconciles an uncertain input
        // acknowledgement without resending anything.
        self.resolve_uncertain();
        Ok(snapshot)
    }

    /// Read and publish one snapshot frame into the shared history. A frame
    /// older than one already published is rejected instead of rewritten.
    pub async fn sync_frame(
        &self,
        ui: &Arc<UiRuntime>,
        force: bool,
        timeout: Duration,
    ) -> Result<Arc<Frame>, String> {
        let snapshot = self
            .snapshot(timeout)
            .await
            .map_err(|error| error.message)?;
        let mut frame = snapshot.frame();
        let seq = snapshot.seq;
        if self.visual_issue().is_some() {
            frame.basis = "resize_visual_incomplete".to_string();
        }
        let mut observation = self
            .observation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let last_published = observation.last_published_seq;
        if seq >= 0 {
            if seq < last_published {
                return Err(format!(
                    "stale snapshot sequence {seq} is older than published sequence {last_published}"
                ));
            }
            frame.seq = seq as u64;
        }
        // Sequence check and frame publication share one critical section so
        // an older concurrent observation can never overwrite a newer frame.
        let (published, changed) = ui
            .publish_external(frame, force)
            .map_err(|error: HistoryError| error.message())?;
        if seq >= 0 && changed {
            observation.last_published_seq = seq;
        }
        Ok(published)
    }

    /// Observation envelope for the `observe_terminal` action.
    pub async fn observation(&self, timeout: Duration) -> Result<Value, AgentTtyError> {
        let snapshot = self.snapshot(timeout).await?;
        let mut observation = json!({
            "experiment_id": self.experiment_id,
            "session_id": self.session_id,
            "terminal_kind": "agent_tty",
            "source": self.source(),
            "backend": "agent_tty",
            "output_seq": snapshot.seq.max(0),
            "captured_at_seq": snapshot.seq,
            "size": { "cols": snapshot.cols, "rows": snapshot.rows },
            "cursor": { "row": snapshot.cursor_row, "col": snapshot.cursor_col },
            "cursor_available": true,
            "alt_screen": snapshot.is_alt_screen,
            "screen_hash": snapshot.screen_hash,
            "lines": snapshot.lines,
            "text": snapshot.lines.join("\n"),
            "sampled": true,
            "continuous": false,
            "refresh_basis": "demand_snapshot",
            "visual_issue": self.visual_issue(),
            "session_state": self.state_name(),
            "uncertain_reason": self.uncertain_reason(),
        });
        if let Some(map) = observation.as_object_mut() {
            map.insert("snapshot_seq".to_string(), json!(snapshot.seq));
        }
        Ok(observation)
    }

    /// Write literal text or key sequences through the independent control
    /// path. One chunk is attempted once; an uncertain acknowledgement stops
    /// the call and never retries remaining input.
    pub async fn write_keys(
        &self,
        keys: &str,
        timeout: Duration,
    ) -> Result<InputReport, AgentTtyError> {
        if keys.is_empty() {
            return Err(AgentTtyError::new("invalid_keys", "keys must not be empty"));
        }
        let deadline = Instant::now() + timeout;
        let _guard = tokio::time::timeout_at(
            tokio::time::Instant::from_std(deadline),
            self.input_lock.lock(),
        )
        .await
        .map_err(|_| {
            AgentTtyError::new(
                "input_timeout",
                "timed out waiting for the serialized terminal input path",
            )
        })?;
        self.ensure_ready_for_input()?;
        let chunks = tokenize_input(keys)?;
        let total_bytes = keys.len();
        let mut accepted_bytes = 0usize;
        let mut accepted_keys = Vec::new();
        let mut seqs = Vec::new();
        let mut writes = Vec::new();
        for chunk in chunks {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                if accepted_keys.is_empty() {
                    return Err(AgentTtyError::new(
                        "input_timeout",
                        format!(
                            "terminal input deadline expired after {} ms before the first chunk",
                            timeout.as_millis()
                        ),
                    ));
                }
                self.mark_uncertain("input deadline expired before remaining chunks");
                writes.push(json!({
                    "kind": "remaining",
                    "status": "not_sent",
                    "reason": "the shared input deadline expired before this chunk",
                    "auto_retry": false,
                }));
                return Ok(InputReport {
                    status: "uncertain".to_string(),
                    accepted_bytes,
                    total_bytes,
                    uncertain: true,
                    accepted_keys,
                    seqs,
                    writes,
                    auto_retry: false,
                });
            }
            let (args, bytes, kind) = match chunk {
                InputChunk::Text(text) => {
                    let bytes = text.len();
                    (
                        vec![
                            "type".to_string(),
                            self.session_id.clone(),
                            text,
                            "--json".to_string(),
                        ],
                        bytes,
                        "text",
                    )
                }
                InputChunk::Key(key) => (
                    vec![
                        "send-keys".to_string(),
                        self.session_id.clone(),
                        key.clone(),
                        "--json".to_string(),
                    ],
                    0,
                    "key",
                ),
            };
            let envelope = match run_cli(&self.program, Some(&self.home), &args, remaining).await {
                Ok(envelope) => envelope,
                Err(error) => {
                    self.mark_uncertain(format!("input outcome unknown: {}", error.message));
                    let write = json!({
                        "kind": kind,
                        "status": "uncertain",
                        "error": error.to_json(),
                        "auto_retry": false,
                    });
                    return Ok(InputReport {
                        status: "uncertain".to_string(),
                        accepted_bytes,
                        total_bytes,
                        uncertain: true,
                        accepted_keys,
                        seqs,
                        writes: vec![write],
                        auto_retry: false,
                    });
                }
            };
            if !envelope.ok {
                let error = envelope.error_type();
                // A rejected request (usage error) was not accepted. Protocol
                // and host errors leave the acknowledgement uncertain.
                let uncertain = !matches!(
                    error.code.as_str(),
                    "INVALID_INPUT" | "SESSION_NOT_FOUND" | "SESSION_ALREADY_DESTROYED"
                );
                if uncertain {
                    self.mark_uncertain(format!("input outcome unknown: {}", error.message));
                }
                writes.push(json!({
                    "kind": kind,
                    "status": if uncertain { "uncertain" } else { "rejected" },
                    "error": error,
                    "auto_retry": false,
                }));
                if uncertain {
                    return Ok(InputReport {
                        status: "uncertain".to_string(),
                        accepted_bytes,
                        total_bytes,
                        uncertain: true,
                        accepted_keys,
                        seqs,
                        writes,
                        auto_retry: false,
                    });
                }
                return Err(error);
            }
            let result = envelope.require_result("input")?;
            let Some(seq) = result.get("seq").and_then(Value::as_i64) else {
                self.mark_uncertain("input response did not confirm a sequence number");
                writes.push(json!({
                    "kind": kind,
                    "status": "uncertain",
                    "error": {
                        "code": "cli_protocol_error",
                        "message": "input acknowledgement lacks a sequence number",
                        "auto_retry": false,
                    },
                    "result": result,
                }));
                return Ok(InputReport {
                    status: "uncertain".to_string(),
                    accepted_bytes,
                    total_bytes,
                    uncertain: true,
                    accepted_keys,
                    seqs,
                    writes,
                    auto_retry: false,
                });
            };
            seqs.push(seq);
            accepted_bytes += bytes;
            accepted_keys.push(args[2].clone());
            writes.push(json!({
                "kind": kind,
                "status": "sent",
                "seq": seq,
                "result": result,
            }));
        }
        Ok(InputReport {
            status: "sent".to_string(),
            accepted_bytes,
            total_bytes,
            uncertain: false,
            accepted_keys,
            seqs,
            writes,
            auto_retry: false,
        })
    }

    /// Send one allowed control key through the same serialized input path.
    pub async fn recover(&self, key: &str, timeout: Duration) -> Result<Value, String> {
        let mapped = map_control_key(key)?;
        let deadline = Instant::now() + timeout;
        let _guard = tokio::time::timeout_at(
            tokio::time::Instant::from_std(deadline),
            self.input_lock.lock(),
        )
        .await
        .map_err(|_| "timed out waiting for the serialized terminal input path".to_string())?;
        self.ensure_open().map_err(|error| error.message)?;
        let args = vec![
            "send-keys".to_string(),
            self.session_id.clone(),
            mapped.clone(),
            "--json".to_string(),
        ];
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("recovery key deadline expired before sending".to_string());
        }
        match run_cli(&self.program, Some(&self.home), &args, remaining).await {
            Ok(envelope) if envelope.ok => {
                let result = envelope
                    .require_result("send-keys")
                    .map_err(|e| e.message)?;
                let Some(seq) = result.get("seq").and_then(Value::as_i64) else {
                    self.mark_uncertain("recovery key response did not confirm a sequence number");
                    return Ok(json!({
                        "status": "uncertain",
                        "control_key": key,
                        "mapped_key": mapped,
                        "error": {
                            "code": "cli_protocol_error",
                            "message": "recovery key acknowledgement lacks a sequence number",
                            "auto_retry": false,
                        },
                        "result": result,
                        "auto_retry": false,
                        "input_replayed": false,
                    }));
                };
                self.resolve_uncertain();
                Ok(json!({
                    "status": "sent",
                    "control_key": key,
                    "mapped_key": mapped,
                    "seq": seq,
                    "result": result,
                    "auto_retry": false,
                    "input_replayed": false,
                }))
            }
            Ok(envelope) => {
                let error = envelope.error_type();
                self.mark_uncertain(format!("recovery key outcome unknown: {}", error.message));
                let mut evidence = error.to_json();
                if let Some(map) = evidence.as_object_mut() {
                    map.insert("status".to_string(), json!("uncertain"));
                    map.insert("control_key".to_string(), json!(key));
                    map.insert("auto_retry".to_string(), json!(false));
                }
                Ok(evidence)
            }
            Err(error) => {
                self.mark_uncertain(format!("recovery key outcome unknown: {}", error.message));
                let mut evidence = error.to_json();
                if let Some(map) = evidence.as_object_mut() {
                    map.insert("status".to_string(), json!("uncertain"));
                    map.insert("control_key".to_string(), json!(key));
                    map.insert("auto_retry".to_string(), json!(false));
                }
                Ok(evidence)
            }
        }
    }

    /// Resize the terminal and read the post-resize snapshot. The caller
    /// compares it with RPC-confirmed state before trusting visual assertions.
    pub async fn resize(
        &self,
        cols: u16,
        rows: u16,
        timeout: Duration,
    ) -> Result<Value, AgentTtyError> {
        if cols == 0 || cols as usize > MAX_GRID_COLS || rows == 0 || rows as usize > MAX_GRID_ROWS
        {
            return Err(AgentTtyError::new(
                "invalid_params",
                format!("resize dimensions {cols}x{rows} are outside the supported bounds"),
            ));
        }
        // Mark visual trust unverified before the RPC/snapshot comparison so a
        // concurrent assertion cannot pass while resize verification is
        // pending or blocked.
        self.set_visual_issue(Some(json!({
            "error_type": "visual_evidence_incomplete",
            "reason": "resize verification is in progress",
            "requested": { "cols": cols, "rows": rows },
            "auto_redraw": false,
            "auto_retry": false,
        })));
        let args = vec![
            "resize".to_string(),
            self.session_id.clone(),
            "--cols".to_string(),
            cols.to_string(),
            "--rows".to_string(),
            rows.to_string(),
            "--json".to_string(),
        ];
        let envelope = self.run_session_cli(args, timeout).await?;
        let result = envelope.require_result("resize")?;
        let actual_cols = result
            .get("cols")
            .and_then(Value::as_u64)
            .map(|value| value as u16)
            .unwrap_or(cols);
        let actual_rows = result
            .get("rows")
            .and_then(Value::as_u64)
            .map(|value| value as u16)
            .unwrap_or(rows);
        {
            let mut observation = self
                .observation
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            observation.cols = actual_cols;
            observation.rows = actual_rows;
        }
        let snapshot = self.snapshot(timeout).await?;
        Ok(json!({
            "resized": true,
            "requested": { "cols": cols, "rows": rows },
            "actual": { "cols": actual_cols, "rows": actual_rows },
            "size": { "cols": snapshot.cols, "rows": snapshot.rows },
            "snapshot": {
                "seq": snapshot.seq,
                "cols": snapshot.cols,
                "rows": snapshot.rows,
                "cursor": { "row": snapshot.cursor_row, "col": snapshot.cursor_col },
                "screen_hash": snapshot.screen_hash,
                "lines": snapshot.lines,
            },
            "visual_issue": self.visual_issue(),
            "resize_result": result,
            "source": self.source(),
            "auto_redraw": false,
        }))
    }

    /// Export a PNG screenshot into the controlled session directory and
    /// validate the regular file and PNG structure.
    pub async fn screenshot(&self, timeout: Duration) -> Result<(Vec<u8>, Value), AgentTtyError> {
        if !self.preflight.screenshot_available() {
            return Err(AgentTtyError::new(
                "capability_unavailable",
                self.preflight
                    .reasons
                    .get("screenshot")
                    .cloned()
                    .unwrap_or_else(|| "screenshot capability is unavailable".to_string()),
            ));
        }
        let envelope = self
            .run_session_cli(
                vec![
                    "screenshot".to_string(),
                    self.session_id.clone(),
                    "--json".to_string(),
                ],
                timeout,
            )
            .await?;
        let result = envelope.require_result("screenshot")?;
        let artifact_path = result
            .get("artifactPath")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AgentTtyError::new("media_invalid", "screenshot result lacks artifactPath")
            })?;
        let bytes = read_controlled_artifact(
            Path::new(artifact_path),
            &self.home,
            MAX_MEDIA_BYTES,
            "screenshot",
        )?;
        let width = result
            .get("pixelWidth")
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok());
        let height = result
            .get("pixelHeight")
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok());
        let metadata = json!({
            "captured_at_seq": result.get("capturedAtSeq").cloned().unwrap_or(Value::Null),
            "profile_name": result.get("profileName").cloned().unwrap_or(Value::Null),
            "renderer_backend": result.get("rendererBackend").cloned().unwrap_or(Value::Null),
            "cursor_visible": result.get("cursorVisible").cloned().unwrap_or(Value::Null),
            "png_size_bytes": result.get("pngSizeBytes").cloned().unwrap_or(Value::Null),
            "reported_sha256": result.get("sha256").cloned().unwrap_or(Value::Null),
        });
        Ok((
            bytes,
            json!({ "width": width, "height": height, "metadata": metadata }),
        ))
    }

    /// Export the recorded WebM into the controlled session directory.
    pub async fn export_recording(
        &self,
        timeout: Duration,
    ) -> Result<(Vec<u8>, Value), AgentTtyError> {
        if !self.preflight.recording_available() {
            return Err(AgentTtyError::new(
                "capability_unavailable",
                self.preflight
                    .reasons
                    .get("recording")
                    .cloned()
                    .unwrap_or_else(|| "recording export is unavailable".to_string()),
            ));
        }
        let envelope = self
            .run_session_cli(
                vec![
                    "record".to_string(),
                    "export".to_string(),
                    self.session_id.clone(),
                    "--format".to_string(),
                    "webm".to_string(),
                    "--json".to_string(),
                ],
                timeout.max(RECORD_EXPORT_TIMEOUT),
            )
            .await?;
        let result = envelope.require_result("record export")?;
        let artifact_path = result
            .get("artifactPath")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AgentTtyError::new("media_invalid", "record export result lacks artifactPath")
            })?;
        let bytes = read_controlled_artifact(
            Path::new(artifact_path),
            &self.home,
            MAX_MEDIA_BYTES,
            "recording",
        )?;
        crate::trace::validate_webm_container(&bytes).map_err(|reason| {
            AgentTtyError::new(
                "media_invalid",
                format!("exported recording is not a valid WebM container: {reason}"),
            )
        })?;
        let metadata = json!({
            "duration_ms": result.get("durationMs").cloned().unwrap_or(Value::Null),
            "captured_at_seq": result.get("capturedAtSeq").cloned().unwrap_or(Value::Null),
            "reported_bytes": result.get("bytes").cloned().unwrap_or(Value::Null),
            "reported_sha256": result.get("sha256").cloned().unwrap_or(Value::Null),
            "metadata": result.get("metadata").cloned().unwrap_or(Value::Null),
            "format": result.get("format").cloned().unwrap_or(json!("webm")),
        });
        Ok((bytes, metadata))
    }

    /// Inspect session status through the CLI (read-only).
    pub async fn inspect(&self, timeout: Duration) -> Result<Value, AgentTtyError> {
        let envelope = self
            .run_session_cli(
                vec![
                    "inspect".to_string(),
                    self.session_id.clone(),
                    "--json".to_string(),
                ],
                timeout,
            )
            .await?;
        envelope.require_result("inspect")
    }

    pub fn try_wait_exit(&self) -> Option<String> {
        let closed = matches!(
            *self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            SessionState::Closed
        );
        if closed {
            return Some("agent-tty session closed".to_string());
        }
        // Read the session manifest synchronously only for read-only exit
        // detection. It never kills or signals any process.
        let path = self
            .home
            .join("sessions")
            .join(&self.session_id)
            .join("session.json");
        let text = std::fs::read_to_string(path).ok()?;
        let value: Value = serde_json::from_str(&text).ok()?;
        let status = value.get("status").and_then(Value::as_str)?;
        match status {
            "exited" | "failed" | "destroyed" => Some(format!("agent-tty session {status}")),
            _ => None,
        }
    }

    pub fn is_exited(&self) -> bool {
        self.try_wait_exit().is_some()
    }

    /// Destroy the owned session through the CLI and verify that the
    /// recorded processes actually exited before reporting success. Repeated
    /// calls return the cached result instead of a blind success.
    pub async fn destroy(&self, timeout: Duration) -> AgentTtyShutdown {
        let _guard = self.shutdown_lock.lock().await;
        if let Some(cached) = self
            .shutdown_result
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        {
            return cached;
        }
        let mut shutdown = AgentTtyShutdown::default();
        *self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = SessionState::Closing;
        let args = vec![
            "destroy".to_string(),
            self.session_id.clone(),
            "--json".to_string(),
        ];
        let mut cli_confirmed = false;
        match run_cli(&self.program, Some(&self.home), &args, timeout).await {
            Ok(envelope) if envelope.ok => {
                let destroyed = envelope
                    .result
                    .as_ref()
                    .and_then(|result| result.get("destroyed"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if destroyed {
                    cli_confirmed = true;
                } else {
                    shutdown
                        .notes
                        .push("agent-tty destroy did not confirm destroyed=true".to_string());
                }
            }
            Ok(envelope) => {
                let error = envelope.error_type();
                if error.code == "SESSION_ALREADY_DESTROYED" {
                    cli_confirmed = true;
                } else {
                    shutdown
                        .notes
                        .push(format!("agent-tty destroy failed: {}", error.message));
                }
            }
            Err(error) => {
                shutdown
                    .notes
                    .push(format!("agent-tty destroy failed: {}", error.message));
            }
        }
        if cli_confirmed {
            let identities = self
                .identities
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            let grace = Instant::now() + Duration::from_secs(5);
            let mut last_notes;
            loop {
                let (confirmed, notes) =
                    verify_session_stopped(&self.home, &self.session_id, &identities);
                if confirmed {
                    shutdown.process_reaped = true;
                    break;
                }
                last_notes = notes;
                if Instant::now() >= grace {
                    shutdown.notes.extend(last_notes);
                    shutdown.notes.push(
                        "agent-tty destroy did not prove the session process exited".to_string(),
                    );
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        shutdown.reader_stopped = true;
        let reason = shutdown.notes.join("; ");
        *self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = if shutdown.process_reaped {
            SessionState::Closed
        } else {
            SessionState::Residual(reason)
        };
        *self
            .shutdown_result
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(shutdown.clone());
        shutdown
    }

    /// Blocking fallback used by Drop and synchronous abort paths. It uses the
    /// same CLI argument/env contract and the same exit verification as the
    /// async path.
    pub fn shutdown_blocking(&self) -> AgentTtyShutdown {
        if let Some(cached) = self
            .shutdown_result
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        {
            return cached;
        }
        let args = vec![
            "destroy".to_string(),
            self.session_id.clone(),
            "--json".to_string(),
        ];
        let mut command = cli_command_std(&self.program, Some(&self.home), &args);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut shutdown = AgentTtyShutdown {
            reader_stopped: true,
            ..Default::default()
        };
        let mut cli_confirmed = false;
        match command.spawn() {
            Ok(mut child) => {
                let deadline = Instant::now() + Duration::from_secs(10);
                let mut status = None;
                loop {
                    match child.try_wait() {
                        Ok(Some(exit)) => {
                            status = Some(exit);
                            break;
                        }
                        Ok(None) => {
                            if Instant::now() >= deadline {
                                let _ = child.kill();
                                let _ = child.wait();
                                shutdown.notes.push(
                                    "agent-tty destroy timed out and was terminated".to_string(),
                                );
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        Err(error) => {
                            shutdown.notes.push(format!("try_wait failed: {error}"));
                            break;
                        }
                    }
                }
                if let Some(exit) = status {
                    let mut stdout = Vec::new();
                    if let Some(pipe) = child.stdout.take() {
                        use std::io::Read;
                        let _ = pipe
                            .take((MAX_CLI_OUTPUT_BYTES + 1) as u64)
                            .read_to_end(&mut stdout);
                    }
                    let output = CliOutput {
                        stdout,
                        stderr: Vec::new(),
                        exit_code: exit.code(),
                    };
                    match parse_envelope(&output, "destroy") {
                        Ok(envelope) if envelope.ok => {
                            let destroyed = envelope
                                .result
                                .as_ref()
                                .and_then(|result| result.get("destroyed"))
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            if destroyed {
                                cli_confirmed = true;
                            } else {
                                shutdown.notes.push(
                                    "agent-tty destroy did not confirm destroyed=true".to_string(),
                                );
                            }
                        }
                        Ok(envelope) => {
                            let error = envelope.error_type();
                            if error.code == "SESSION_ALREADY_DESTROYED" {
                                cli_confirmed = true;
                            } else {
                                shutdown
                                    .notes
                                    .push(format!("agent-tty destroy failed: {}", error.message));
                            }
                        }
                        Err(error) => {
                            if exit.success() {
                                // Some builds print no envelope on success; an
                                // exit code alone is still not proof of exit.
                                shutdown.notes.push(format!(
                                    "agent-tty destroy response could not be verified: {}",
                                    error.message
                                ));
                            } else {
                                shutdown
                                    .notes
                                    .push(format!("agent-tty destroy failed: {}", error.message));
                            }
                        }
                    }
                }
            }
            Err(error) => shutdown
                .notes
                .push(format!("cannot start agent-tty destroy: {error}")),
        }
        if cli_confirmed {
            let identities = self
                .identities
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            let grace = Instant::now() + Duration::from_secs(5);
            loop {
                let (confirmed, notes) =
                    verify_session_stopped(&self.home, &self.session_id, &identities);
                if confirmed {
                    shutdown.process_reaped = true;
                    break;
                }
                if Instant::now() >= grace {
                    shutdown.notes.extend(notes);
                    shutdown.notes.push(
                        "agent-tty destroy did not prove the session process exited".to_string(),
                    );
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        let reason = shutdown.notes.join("; ");
        *self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = if shutdown.process_reaped {
            SessionState::Closed
        } else {
            SessionState::Residual(reason)
        };
        *self
            .shutdown_result
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(shutdown.clone());
        shutdown
    }
}

/// Verify that a destroyed agent-tty session's recorded manifest is terminal
/// and every recorded process identity is gone (or the PID was reused).
pub(crate) fn verify_session_stopped(
    home: &Path,
    session_id: &str,
    identities: &[recovery::ProcessIdentity],
) -> (bool, Vec<String>) {
    let mut notes = Vec::new();
    let mut confirmed = true;
    let manifest_path = home.join("sessions").join(session_id).join("session.json");
    let mut manifest_terminal = false;
    let mut manifest_present = false;
    match std::fs::read_to_string(&manifest_path) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(value) => {
                manifest_present = true;
                let status = value
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                if matches!(status, "exited" | "failed" | "destroyed") {
                    manifest_terminal = true;
                } else {
                    notes.push(format!(
                        "agent-tty session manifest status is still {status:?}"
                    ));
                }
                for key in ["childPid", "hostPid"] {
                    if let Some(pid) = value.get(key).and_then(Value::as_u64)
                        && pid > 0
                    {
                        match recovery::query_process(pid as u32) {
                            ProcessQuery::Exited => {}
                            ProcessQuery::Running(_) => {
                                confirmed = false;
                                notes.push(format!(
                                    "agent-tty session {key} {pid} is still running"
                                ));
                            }
                            ProcessQuery::Unknown(detail) => {
                                confirmed = false;
                                notes.push(format!(
                                    "agent-tty session {key} {pid} exit could not be verified: {detail}"
                                ));
                            }
                        }
                    }
                }
            }
            Err(error) => {
                confirmed = false;
                notes.push(format!("agent-tty session manifest is invalid: {error}"));
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            notes.push("agent-tty session manifest was removed after destroy".to_string());
        }
        Err(error) => {
            confirmed = false;
            notes.push(format!(
                "agent-tty session manifest could not be read: {error}"
            ));
        }
    }
    for identity in identities {
        match recovery::inspect_process(identity) {
            ProcessVerdict::Exited | ProcessVerdict::Reused => {}
            ProcessVerdict::Alive => {
                confirmed = false;
                notes.push(format!(
                    "recorded agent-tty process {} is still running",
                    identity.pid
                ));
            }
            ProcessVerdict::Unknown(detail) => {
                confirmed = false;
                notes.push(format!(
                    "recorded agent-tty process {} exit could not be verified: {detail}",
                    identity.pid
                ));
            }
        }
    }
    if !manifest_present && identities.is_empty() {
        confirmed = false;
        notes.push(
            "no session manifest or process identity was available to verify exit".to_string(),
        );
    }
    if manifest_present && !manifest_terminal {
        confirmed = false;
    }
    (confirmed, notes)
}

enum InputChunk {
    Text(String),
    Key(String),
}

fn tokenize_input(input: &str) -> Result<Vec<InputChunk>, AgentTtyError> {
    let mut chunks = Vec::new();
    let mut text = String::new();
    let mut rest = input;
    let flush_text = |text: &mut String, chunks: &mut Vec<InputChunk>| {
        if text.is_empty() {
            return;
        }
        // Split literal newlines into Enter keys so multiline text reaches
        // the application the same way typed input does.
        let mut parts = text.split('\n');
        if let Some(first) = parts.next() {
            if !first.is_empty() {
                chunks.push(InputChunk::Text(first.to_string()));
            }
            for part in parts {
                chunks.push(InputChunk::Key("Enter".to_string()));
                if !part.is_empty() {
                    chunks.push(InputChunk::Text(part.to_string()));
                }
            }
        }
        text.clear();
    };
    while let Some(start) = rest.find('<') {
        text.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('>') else {
            text.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let token = &after[..end];
        if token.is_empty() || token.chars().any(char::is_whitespace) {
            text.push('<');
            text.push_str(token);
            text.push('>');
        } else if let Some(key) = map_key_token(token)? {
            flush_text(&mut text, &mut chunks);
            chunks.push(InputChunk::Key(key));
        } else {
            return Err(AgentTtyError::new(
                "invalid_keys",
                format!("unsupported key token '<{token}>'"),
            ));
        }
        rest = &after[end + 1..];
    }
    text.push_str(rest);
    flush_text(&mut text, &mut chunks);
    if chunks.is_empty() && !input.is_empty() {
        chunks.push(InputChunk::Text(input.to_string()));
    }
    Ok(chunks)
}

fn map_key_token(token: &str) -> Result<Option<String>, AgentTtyError> {
    let lower = token.to_ascii_lowercase();
    let named = match lower.as_str() {
        "esc" | "escape" => Some("Escape"),
        "cr" | "enter" | "return" => Some("Enter"),
        "tab" => Some("Tab"),
        "bs" | "backspace" => Some("Backspace"),
        "del" | "delete" => Some("Delete"),
        "space" => Some("Space"),
        "up" => Some("ArrowUp"),
        "down" => Some("ArrowDown"),
        "left" => Some("ArrowLeft"),
        "right" => Some("ArrowRight"),
        "home" => Some("Home"),
        "end" => Some("End"),
        "pageup" => Some("PageUp"),
        "pagedown" => Some("PageDown"),
        "lt" => return Ok(None),
        "gt" => return Ok(None),
        "bar" => return Ok(None),
        "bslash" => return Ok(None),
        "nop" => return Ok(None),
        _ => None,
    };
    if let Some(key) = named {
        return Ok(Some(key.to_string()));
    }
    if let Some(rest) = lower
        .strip_prefix("c-")
        .or_else(|| lower.strip_prefix("ctrl-"))
    {
        if rest.len() == 1 && rest.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Ok(Some(format!("Ctrl+{}", rest.to_ascii_uppercase())));
        }
        return Err(AgentTtyError::new(
            "invalid_keys",
            format!("unsupported control key '<{token}>'"),
        ));
    }
    Ok(None)
}

fn map_control_key(key: &str) -> Result<String, String> {
    let lower = key.trim().to_ascii_lowercase();
    match lower.as_str() {
        "enter" | "cr" | "return" => Ok("Enter".to_string()),
        "ctrl-c" | "c-c" | "ctrl+c" => Ok("Ctrl+C".to_string()),
        "ctrl-d" | "c-d" | "ctrl+d" => Ok("Ctrl+D".to_string()),
        "escape" | "esc" => Ok("Escape".to_string()),
        "tab" => Ok("Tab".to_string()),
        _ => Err(format!(
            "unsupported recovery control key '{key}'; allowed keys: enter, ctrl-c, ctrl-d, escape, tab"
        )),
    }
}

/// Validate and read an exported artifact through one open file descriptor:
/// no symlinks, no path escapes, bounded size and bounded read on the same
/// handle so a replacement between check and read cannot bypass validation.
pub fn read_controlled_artifact(
    path: &Path,
    home: &Path,
    limit: usize,
    kind: &str,
) -> Result<Vec<u8>, AgentTtyError> {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::io::Read;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::io::{FromRawFd, OwnedFd, RawFd};

        let canonical_home = home.canonicalize().map_err(|error| {
            AgentTtyError::new(
                "media_invalid",
                format!("cannot resolve agent-tty home {}: {error}", home.display()),
            )
        })?;
        let relative = path
            .strip_prefix(home)
            .or_else(|_| path.strip_prefix(&canonical_home))
            .map_err(|_| {
                AgentTtyError::new(
                    "media_invalid",
                    format!(
                        "{kind} artifact {} escapes the controlled home {}",
                        path.display(),
                        canonical_home.display()
                    ),
                )
            })?;
        let mut components = Vec::new();
        for component in relative.components() {
            match component {
                std::path::Component::Normal(part) => components.push(part.to_os_string()),
                _ => {
                    return Err(AgentTtyError::new(
                        "media_invalid",
                        format!("{kind} artifact path contains a non-normal component"),
                    ));
                }
            }
        }
        let Some((file_name, parents)) = components.split_last() else {
            return Err(AgentTtyError::new(
                "media_invalid",
                format!("{kind} artifact path names no file"),
            ));
        };
        fn open_at(
            dir: RawFd,
            name: &std::ffi::OsStr,
            flags: libc::c_int,
        ) -> Result<OwnedFd, std::io::Error> {
            let c = CString::new(name.as_bytes()).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "NUL in path")
            })?;
            let fd = unsafe { libc::openat(dir, c.as_ptr(), flags | libc::O_CLOEXEC) };
            if fd < 0 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(unsafe { OwnedFd::from_raw_fd(fd) })
            }
        }
        let home_c = CString::new(canonical_home.as_os_str().as_bytes())
            .map_err(|_| AgentTtyError::new("media_invalid", "agent-tty home contains NUL"))?;
        let home_fd = unsafe {
            libc::open(
                home_c.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if home_fd < 0 {
            return Err(AgentTtyError::new(
                "media_invalid",
                format!(
                    "cannot open agent-tty home {}: {}",
                    canonical_home.display(),
                    std::io::Error::last_os_error()
                ),
            ));
        }
        let mut dir_fd = unsafe { OwnedFd::from_raw_fd(home_fd) };
        for parent in parents {
            let next = open_at(
                {
                    use std::os::unix::io::AsRawFd;
                    dir_fd.as_raw_fd()
                },
                parent,
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW,
            )
            .map_err(|error| {
                let code = if error.kind() == std::io::ErrorKind::NotFound {
                    "media_missing"
                } else {
                    "media_invalid"
                };
                AgentTtyError::new(
                    code,
                    format!(
                        "{kind} artifact directory {} is not usable: {error}",
                        path.display()
                    ),
                )
            })?;
            dir_fd = next;
        }
        let file_fd = open_at(
            {
                use std::os::unix::io::AsRawFd;
                dir_fd.as_raw_fd()
            },
            file_name,
            libc::O_RDONLY | libc::O_NOFOLLOW,
        )
        .map_err(|error| {
            let code = if error.kind() == std::io::ErrorKind::NotFound {
                "media_missing"
            } else {
                "media_invalid"
            };
            let message = if error.raw_os_error() == Some(libc::ELOOP) {
                format!("{kind} artifact {} is a symbolic link", path.display())
            } else {
                format!(
                    "{kind} artifact {} is not readable: {error}",
                    path.display()
                )
            };
            AgentTtyError::new(code, message)
        })?;
        let file = std::fs::File::from(file_fd);
        let metadata = file.metadata().map_err(|error| {
            AgentTtyError::new(
                "media_invalid",
                format!("cannot stat {kind} artifact {}: {error}", path.display()),
            )
        })?;
        if !metadata.is_file() {
            return Err(AgentTtyError::new(
                "media_invalid",
                format!("{kind} artifact {} is not a regular file", path.display()),
            ));
        }
        if metadata.len() > limit as u64 {
            return Err(AgentTtyError::new(
                "media_too_large",
                format!(
                    "{kind} artifact is {} bytes, exceeding the {limit} byte limit",
                    metadata.len()
                ),
            ));
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| {
                AgentTtyError::new(
                    "media_missing",
                    format!("cannot read {kind} artifact {}: {error}", path.display()),
                )
            })?;
        if bytes.len() > limit {
            return Err(AgentTtyError::new(
                "media_too_large",
                format!("{kind} artifact grew past the {limit} byte limit"),
            ));
        }
        if bytes.is_empty() {
            return Err(AgentTtyError::new(
                "media_invalid",
                format!("{kind} artifact is empty"),
            ));
        }
        Ok(bytes)
    }
    #[cfg(not(unix))]
    {
        use std::io::Read;
        let meta = std::fs::symlink_metadata(path).map_err(|error| {
            AgentTtyError::new(
                "media_missing",
                format!(
                    "{kind} artifact {} is not readable: {error}",
                    path.display()
                ),
            )
        })?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(AgentTtyError::new(
                "media_invalid",
                format!("{kind} artifact {} is not a regular file", path.display()),
            ));
        }
        let canonical_home = home.canonicalize().map_err(|error| {
            AgentTtyError::new(
                "media_invalid",
                format!("cannot resolve agent-tty home {}: {error}", home.display()),
            )
        })?;
        let canonical_path = path.canonicalize().map_err(|error| {
            AgentTtyError::new(
                "media_invalid",
                format!("cannot resolve {kind} artifact {}: {error}", path.display()),
            )
        })?;
        if !canonical_path.starts_with(&canonical_home) {
            return Err(AgentTtyError::new(
                "media_invalid",
                format!(
                    "{kind} artifact {} escapes the controlled home {}",
                    path.display(),
                    canonical_home.display()
                ),
            ));
        }
        let mut file = std::fs::File::open(&canonical_path).map_err(|error| {
            AgentTtyError::new(
                "media_missing",
                format!(
                    "cannot read {kind} artifact {}: {error}",
                    canonical_path.display()
                ),
            )
        })?;
        let handle_meta = file.metadata().map_err(|error| {
            AgentTtyError::new(
                "media_invalid",
                format!("cannot stat {kind} artifact: {error}"),
            )
        })?;
        if !handle_meta.is_file() {
            return Err(AgentTtyError::new(
                "media_invalid",
                format!("{kind} artifact is not a regular file"),
            ));
        }
        if handle_meta.len() > limit as u64 {
            return Err(AgentTtyError::new(
                "media_too_large",
                format!(
                    "{kind} artifact is {} bytes, exceeding the {limit} byte limit",
                    handle_meta.len()
                ),
            ));
        }
        let mut bytes = Vec::new();
        file.take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| {
                AgentTtyError::new(
                    "media_missing",
                    format!("cannot read {kind} artifact: {error}"),
                )
            })?;
        if bytes.len() > limit {
            return Err(AgentTtyError::new(
                "media_too_large",
                format!("{kind} artifact grew past the {limit} byte limit"),
            ));
        }
        if bytes.is_empty() {
            return Err(AgentTtyError::new(
                "media_invalid",
                format!("{kind} artifact is empty"),
            ));
        }
        Ok(bytes)
    }
}

/// Create a session through the released CLI. On a lost create response the
/// caller must inspect the private home instead of creating again.
#[allow(clippy::too_many_arguments)]
pub async fn create_session(
    program: &Path,
    home: &Path,
    name: &str,
    cwd: &Path,
    cols: u16,
    rows: u16,
    nvim_program: &Path,
    nvim_args: &[String],
    envs: &[(String, String)],
    timeout: Duration,
) -> Result<String, AgentTtyError> {
    let mut args: Vec<String> = vec![
        "create".to_string(),
        "--json".to_string(),
        "--cols".to_string(),
        cols.to_string(),
        "--rows".to_string(),
        rows.to_string(),
        "--cwd".to_string(),
        cwd.display().to_string(),
        "--name".to_string(),
        name.to_string(),
    ];
    for (key, value) in envs {
        args.push("--env".to_string());
        args.push(format!("{key}={value}"));
    }
    args.push("--".to_string());
    args.push(nvim_program.display().to_string());
    args.extend(nvim_args.iter().cloned());
    let envelope = run_cli(program, Some(home), &args, timeout).await?;
    if !envelope.ok {
        let error = envelope.error_type();
        let mut details = json!({
            "auto_retry": false,
            "retry_create": false,
            "home": home.display().to_string(),
        });
        if let Some(extra) = error.details.as_ref()
            && let (Some(map), Some(extra)) = (details.as_object_mut(), extra.as_object())
        {
            for (key, value) in extra {
                map.insert(key.clone(), value.clone());
            }
        }
        return Err(AgentTtyError {
            code: error.code,
            message: error.message,
            exit_code: error.exit_code,
            details: Some(details),
            auto_retry: false,
        });
    }
    let result = envelope.require_result("create")?;
    let session_id = result
        .get("sessionId")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            AgentTtyError::new(
                "cli_protocol_error",
                "agent-tty create result lacks sessionId",
            )
        })?
        .to_string();
    if session_id.is_empty()
        || session_id.len() > 64
        || !session_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(AgentTtyError::new(
            "cli_protocol_error",
            format!("agent-tty returned an invalid sessionId: {session_id:?}"),
        ));
    }
    Ok(session_id)
}

/// List session identifiers recorded inside our private home without invoking
/// the CLI. Used only to clean up or report a session created before the
/// create response was lost.
pub fn sessions_in_home(home: &Path) -> Vec<String> {
    let mut sessions = Vec::new();
    let Ok(entries) = std::fs::read_dir(home.join("sessions")) else {
        return sessions;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.is_empty()
            && name.len() <= 64
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            sessions.push(name);
        }
    }
    sessions.sort();
    sessions
}

/// Destroy sessions that belong to a private home whose create call may have
/// been lost. Never touches a session outside that home.
pub async fn cleanup_private_home(program: &Path, home: &Path, timeout: Duration) -> Vec<String> {
    let mut notes = Vec::new();
    for session_id in sessions_in_home(home) {
        let mut cli_confirmed = false;
        match run_cli(
            program,
            Some(home),
            &[
                "destroy".to_string(),
                session_id.clone(),
                "--json".to_string(),
            ],
            timeout,
        )
        .await
        {
            Ok(envelope) if envelope.ok => {
                let destroyed = envelope
                    .result
                    .as_ref()
                    .and_then(|result| result.get("destroyed"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if destroyed {
                    cli_confirmed = true;
                } else {
                    notes.push(format!(
                        "session {session_id} destroy could not confirm destroyed=true"
                    ));
                }
            }
            Ok(envelope) => {
                let error = envelope.error_type();
                if error.code == "SESSION_ALREADY_DESTROYED" {
                    cli_confirmed = true;
                } else {
                    notes.push(format!(
                        "session {session_id} could not be destroyed: {}",
                        error.message
                    ));
                }
            }
            Err(error) => notes.push(format!(
                "session {session_id} destroy outcome uncertain: {}",
                error.message
            )),
        }
        if cli_confirmed {
            let (confirmed, verify_notes) = verify_session_stopped(home, &session_id, &[]);
            if confirmed {
                notes.push(format!("destroyed session {session_id}"));
            } else {
                notes.push(format!(
                    "session {session_id} destroy could not confirm exit: {}",
                    verify_notes.join("; ")
                ));
            }
        }
    }
    notes
}

/// Evaluate RPC-confirmed screen state against the post-resize snapshot,
/// update the session's visual trust state and return the shared evidence
/// envelope. Missing or differing evidence keeps visual assertions failing.
pub fn evaluate_resize_verification(
    session: &AgentTtySession,
    cols: u16,
    rows: u16,
    last_probe: &Value,
    last_error: Option<String>,
    rpc_verified: bool,
    snapshot: &Result<AgentSnapshot, AgentTtyError>,
) -> Value {
    let snapshot_json = match snapshot {
        Ok(snapshot) => snapshot.to_json(),
        Err(error) => json!({ "error": error.to_json() }),
    };
    let rpc_lines: Vec<String> = last_probe
        .get("text_lines")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|line| line.trim_end().to_string())
                .collect()
        })
        .unwrap_or_default();
    let mut mismatch_rows = Vec::new();
    let mut visual_verified = false;
    if let Ok(snapshot) = snapshot {
        let snap_trimmed: Vec<String> = snapshot
            .lines
            .iter()
            .map(|line| line.trim_end().to_string())
            .collect();
        if snapshot.cols == cols && snapshot.rows == rows && rpc_verified {
            if snap_trimmed == rpc_lines {
                visual_verified = true;
            } else {
                let max_rows = snap_trimmed.len().max(rpc_lines.len());
                for row in 0..max_rows {
                    let visual = snap_trimmed.get(row).cloned().unwrap_or_default();
                    let semantic = rpc_lines.get(row).cloned().unwrap_or_default();
                    if visual != semantic {
                        mismatch_rows.push(json!({
                            "row": row,
                            "snapshot": visual,
                            "rpc_screen": semantic,
                        }));
                        if mismatch_rows.len() >= 8 {
                            break;
                        }
                    }
                }
            }
        }
    }
    let issue = if visual_verified {
        None
    } else {
        Some(json!({
            "error_type": "visual_evidence_incomplete",
            "reason": if !rpc_verified {
                last_error.clone().unwrap_or_else(|| "RPC screen dimensions did not confirm the resize within the deadline".to_string())
            } else if snapshot.is_err() {
                "post-resize snapshot could not be read".to_string()
            } else {
                "post-resize snapshot differs from RPC-confirmed screen text; visual assertions cannot pass".to_string()
            },
            "requested": { "cols": cols, "rows": rows },
            "snapshot": snapshot_json,
            "rpc_confirmation": {
                "dimensions_confirmed": rpc_verified,
                "columns": last_probe.get("columns").cloned().unwrap_or(Value::Null),
                "lines": last_probe.get("lines").cloned().unwrap_or(Value::Null),
                "mode": last_probe.get("mode").cloned().unwrap_or(Value::Null),
                "buffer": last_probe.get("buffer").cloned().unwrap_or(Value::Null),
                "line_count": last_probe.get("line_count").cloned().unwrap_or(Value::Null),
                "rpc_screen_lines": rpc_lines.iter().take(rows as usize).cloned().collect::<Vec<_>>(),
                "error": last_error,
            },
            "mismatch_rows": mismatch_rows,
            "auto_redraw": false,
            "auto_retry": false,
        }))
    };
    session.set_visual_issue(issue.clone());
    json!({
        "available": true,
        "verified": visual_verified,
        "dimensions_confirmed": rpc_verified,
        "rpc": last_probe,
        "snapshot": snapshot_json,
        "mismatch_rows": mismatch_rows,
        "issue": issue,
        "auto_redraw": false,
    })
}

/// Build and record the unverified visual state when the RPC confirmation
/// lock is busy; visual assertions must not pass while verification is
/// incomplete.
pub fn busy_resize_verification(
    session: &AgentTtySession,
    cols: u16,
    rows: u16,
    reason: &str,
) -> Value {
    let issue = json!({
        "error_type": "visual_evidence_incomplete",
        "reason": reason,
        "requested": { "cols": cols, "rows": rows },
        "busy": true,
        "snapshot_only": true,
        "auto_redraw": false,
        "auto_retry": false,
    });
    session.set_visual_issue(Some(issue.clone()));
    json!({
        "available": false,
        "verified": false,
        "reason": reason,
        "busy": true,
        "snapshot_only": true,
        "issue": issue,
        "auto_redraw": false,
    })
}

/// Resolve the fixed Neovim executable once. The request cannot choose it.
pub fn resolve_nvim_program() -> Result<PathBuf, AgentTtyError> {
    find_in_path(Path::new("nvim")).map_err(|_| {
        AgentTtyError::new(
            "nvim_missing",
            "Neovim executable 'nvim' was not found on PATH",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_compatibility_lines_are_checked() {
        assert_eq!(parse_semver("0.5.0"), Some((0, 5, 0)));
        assert_eq!(parse_semver("0.5.1-rc.1"), Some((0, 5, 1)));
        assert_eq!(parse_semver("bad"), None);
        assert_eq!(parse_protocol("0.1.0"), Some((0, 1)));
        assert_eq!(parse_protocol("0.2"), Some((0, 2)));
    }

    #[test]
    fn tokenizes_literal_and_key_input_in_order() {
        let chunks = tokenize_input("ihello<Esc>:wq<CR>").unwrap();
        let rendered: Vec<String> = chunks
            .into_iter()
            .map(|chunk| match chunk {
                InputChunk::Text(text) => format!("T:{text}"),
                InputChunk::Key(key) => format!("K:{key}"),
            })
            .collect();
        assert_eq!(rendered, vec!["T:ihello", "K:Escape", "T::wq", "K:Enter"]);
    }

    #[test]
    fn newline_text_becomes_enter_keys() {
        let chunks = tokenize_input("one\ntwo").unwrap();
        assert_eq!(chunks.len(), 3);
        assert!(matches!(&chunks[1], InputChunk::Key(key) if key == "Enter"));
        assert!(tokenize_input("<Unknown>").is_err());
    }

    #[test]
    fn recovery_keys_are_whitelisted() {
        for key in ["enter", "ctrl-c", "ctrl-d", "escape", "tab", "Esc", "C-C"] {
            assert!(map_control_key(key).is_ok(), "{key}");
        }
        for key in ["a", "ctrl-z", "shift-tab", ""] {
            assert!(map_control_key(key).is_err(), "{key}");
        }
    }

    #[test]
    fn parses_snapshot_rows_in_order_and_rejects_gaps() {
        let result = json!({
            "format": "structured",
            "capturedAtSeq": 4,
            "cols": 4,
            "rows": 2,
            "cursorRow": 1,
            "cursorCol": 2,
            "isAltScreen": true,
            "screenHash": "abc",
            "visibleLines": [
                {"row": 1, "text": "b"},
                {"row": 0, "text": "a  "}
            ]
        });
        let snapshot = parse_snapshot(&result).unwrap();
        assert_eq!(snapshot.seq, 4);
        assert_eq!(snapshot.lines, vec!["a", "b"]);
        assert_eq!(snapshot.raw_lines, vec!["a  ", "b"]);
        let frame = snapshot.frame();
        assert_eq!(frame.width, 4);
        assert_eq!(frame.height, 2);
        assert_eq!(frame.cursor.row, 1);
        assert_eq!(frame.columns_source, "snapshot_text_width");
        assert!(frame.cursor_available);

        let gap = json!({
            "capturedAtSeq": 1, "cols": 4, "rows": 2,
            "cursorRow": 0, "cursorCol": 0,
            "visibleLines": [{"row": 0, "text": "a"}]
        });
        assert_eq!(
            parse_snapshot(&gap).unwrap_err().code,
            "snapshot_incomplete"
        );
    }

    #[test]
    fn wide_characters_occupy_continuation_cells() {
        let result = json!({
            "capturedAtSeq": 3, "cols": 4, "rows": 1,
            "cursorRow": 0, "cursorCol": 0,
            "visibleLines": [{"row": 0, "text": "中x"}]
        });
        let frame = parse_snapshot(&result).unwrap().frame();
        assert_eq!(frame.cells[0].text, "中");
        assert!(frame.cells[1].continuation);
        assert_eq!(frame.cells[2].text, "x");
        assert_eq!(frame.lines[0], "中x");
    }

    #[test]
    fn unavailable_report_lists_every_capability_with_reason() {
        let error = AgentTtyError::new("cli_missing", "agent-tty CLI not found");
        let report = PreflightReport::unavailable(&error, None);
        assert_eq!(report.status, "unavailable");
        assert!(!report.core_available());
        assert_eq!(report.unavailable.len(), 8);
        assert!(
            report
                .unavailable
                .iter()
                .all(|item| item["reason"] == json!("agent-tty CLI not found"))
        );
        let remediation = report.remediation.as_ref().expect("install remediation");
        assert_eq!(remediation["action"], json!("install_cli"));
        assert_eq!(
            remediation["command"],
            json!("npm install -g agent-tty@0.5.0")
        );
        assert_eq!(remediation["automatic_install"], json!(false));
        assert_eq!(remediation["requires_user_confirmation"], json!(true));
        assert_eq!(remediation["docs"], json!("docs/agent-tty.md"));
        let serialized = serde_json::to_value(&report).unwrap();
        assert_eq!(
            serialized["remediation"]["command"],
            json!("npm install -g agent-tty@0.5.0")
        );
    }

    #[test]
    fn remediation_distinguishes_missing_and_incompatible_cli() {
        assert!(remediation_for(&AgentTtyError::new("other", "x")).is_none());
        let version = AgentTtyError::new("unsupported_cli_version", "x");
        assert_eq!(
            remediation_for(&version).unwrap()["action"],
            json!("upgrade_cli")
        );
        let protocol = AgentTtyError::new("unsupported_protocol", "x");
        assert_eq!(
            remediation_for(&protocol).unwrap()["command"],
            json!("npm install -g agent-tty@0.5.0")
        );
    }

    #[cfg(unix)]
    #[test]
    fn controlled_artifact_rejects_symlink_and_outside_path() {
        let home = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let file = outside.path().join("a.png");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(
            read_controlled_artifact(&file, home.path(), 10, "screenshot")
                .unwrap_err()
                .code,
            "media_invalid"
        );
        let inside = home.path().join("b.png");
        std::fs::write(&inside, b"x").unwrap();
        std::os::unix::fs::symlink(&file, home.path().join("link.png")).unwrap();
        assert_eq!(
            read_controlled_artifact(&home.path().join("link.png"), home.path(), 10, "screenshot")
                .unwrap_err()
                .code,
            "media_invalid"
        );
    }
}
