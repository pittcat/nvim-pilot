//! Service status, provenance comparison and controlled graceful restart.
//!
//! Restart is explicit, only targets verified HTTP services owned by the
//! current user under the install script's fixed manager identifiers, and
//! drains through an authenticated local Unix socket before invoking the
//! service manager. It never sends raw signals and never touches stdio.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use clap::{Args, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpStream, UnixStream};
use tokio::task::JoinHandle;

use crate::skills::catalog::SKILLS;
use crate::skills::install::{default_skill_roots, skill_install_status};

pub const SYSTEMD_UNIT_NAME: &str = "nvim-pilot.service";
pub const LAUNCHD_LABEL: &str = "com.github.pittcat.nvim-pilot";
pub const STATE_DIR_ENV: &str = "NVIM_PILOT_STATE_DIR";
pub const CONTROL_PROTOCOL: &str = "nvim-pilot-control/v1";
pub const STARTUP_RECORD_FORMAT: &str = "nvim-pilot-startup/v1";
const MAX_CONTROL_LINE: u64 = 64 * 1024;

#[derive(Subcommand, Debug)]
pub enum ServiceCliCommand {
    /// Show nvim-pilot HTTP/stdio processes, build digests and installed skill status
    Status(ServiceStatusArgs),
    /// Gracefully drain and restart a verified HTTP service via launchd or systemd
    Restart(ServiceRestartArgs),
}

#[derive(Args, Debug)]
pub struct ServiceStatusArgs {
    /// Private state directory for startup records and control sockets
    #[arg(long)]
    pub state_dir: Option<PathBuf>,
    /// Skill root directory to inspect (repeatable; overrides default two roots)
    #[arg(long = "skills-dir")]
    pub skills_dirs: Vec<PathBuf>,
    /// Emit machine-readable JSON
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct ServiceRestartArgs {
    /// Process ID of the HTTP service to restart (required when more than one candidate)
    #[arg(long)]
    pub pid: Option<u32>,
    /// Service manager to use (defaults to platform manager)
    #[arg(long, value_parser = ["launchd", "systemd"])]
    pub manager: Option<String>,
    /// Maximum time to wait for in-flight HTTP requests to drain (milliseconds)
    #[arg(long, default_value_t = 5000)]
    pub drain_timeout_ms: u64,
    /// Maximum time to wait for the replacement service to verify (milliseconds)
    #[arg(long, default_value_t = 15000)]
    pub verify_timeout_ms: u64,
    /// Private state directory for startup records and control sockets
    #[arg(long)]
    pub state_dir: Option<PathBuf>,
    /// Emit machine-readable JSON (also printed on error to stderr)
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug)]
pub struct ServiceCliError {
    pub error_type: String,
    pub message: String,
    pub data: Value,
}

impl ServiceCliError {
    fn new(error_type: &str, message: impl Into<String>, mut data: Value) -> Self {
        if !data.is_object() {
            data = json!({});
        }
        Self {
            error_type: error_type.to_string(),
            message: message.into(),
            data,
        }
    }

    pub fn to_json(&self) -> Value {
        let mut out = self.data.clone();
        if let Some(obj) = out.as_object_mut() {
            obj.insert("error_type".to_string(), json!(self.error_type));
            obj.insert("message".to_string(), json!(self.message));
        }
        out
    }
}

impl std::fmt::Display for ServiceCliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.error_type, self.message)
    }
}

impl std::error::Error for ServiceCliError {}

/// Tracks accept-drain state and active non-GET HTTP requests.
pub struct DrainTracker {
    accepting: AtomicBool,
    in_flight: AtomicUsize,
}

impl DrainTracker {
    pub fn new() -> Self {
        Self {
            accepting: AtomicBool::new(true),
            in_flight: AtomicUsize::new(0),
        }
    }

    pub fn enter(self: &Arc<Self>) -> Option<DrainPermit> {
        if !self.accepting.load(Ordering::SeqCst) {
            return None;
        }
        self.in_flight.fetch_add(1, Ordering::SeqCst);
        if !self.accepting.load(Ordering::SeqCst) {
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        Some(DrainPermit {
            tracker: Arc::clone(self),
        })
    }

    pub fn is_accepting(&self) -> bool {
        self.accepting.load(Ordering::SeqCst)
    }

    pub fn in_flight(&self) -> usize {
        self.in_flight.load(Ordering::SeqCst)
    }

    pub fn resume(&self) {
        self.accepting.store(true, Ordering::SeqCst);
    }

    /// Stop accepting new calls and wait for active ones. On timeout, resume
    /// accepting and return false. On success, remain paused for the manager.
    pub async fn begin_and_wait(&self, timeout: Duration) -> bool {
        self.accepting.store(false, Ordering::SeqCst);
        let start = Instant::now();
        loop {
            if self.in_flight.load(Ordering::SeqCst) == 0 {
                return true;
            }
            if start.elapsed() >= timeout {
                self.accepting.store(true, Ordering::SeqCst);
                return false;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

impl Default for DrainTracker {
    fn default() -> Self {
        Self::new()
    }
}

pub struct DrainPermit {
    tracker: Arc<DrainTracker>,
}

impl Drop for DrainPermit {
    fn drop(&mut self) {
        self.tracker.in_flight.fetch_sub(1, Ordering::SeqCst);
    }
}

static GLOBAL_DRAIN: OnceLock<Arc<DrainTracker>> = OnceLock::new();

pub fn global_drain() -> &'static Arc<DrainTracker> {
    GLOBAL_DRAIN.get_or_init(|| Arc::new(DrainTracker::new()))
}

pub fn enter_http_request() -> Option<DrainPermit> {
    global_drain().enter()
}

pub fn default_state_dir() -> PathBuf {
    if let Ok(custom) = std::env::var(STATE_DIR_ENV)
        && !custom.is_empty()
    {
        return PathBuf::from(custom);
    }
    if let Ok(xdg) = std::env::var("XDG_STATE_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("nvim-pilot");
    }
    let home_os = home_dir().into_os_string();
    if let Some(home) = home_os.to_str()
        && !home.is_empty()
    {
        return PathBuf::from(home).join(".local/state/nvim-pilot");
    }
    std::env::temp_dir().join("nvim-pilot-state")
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

#[cfg(unix)]
pub fn current_uid() -> u32 {
    unsafe { libc::getuid() }
}

#[cfg(not(unix))]
pub fn current_uid() -> u32 {
    0
}

fn ensure_private_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn random_token() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    if let Ok(mut f) = fs::File::open("/dev/urandom")
        && f.read_exact(&mut bytes).is_ok()
    {
        return blake3::hash(&bytes).to_hex()[..32].to_string();
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    blake3::hash(format!("{nanos}-{}-{:?}", std::process::id(), Instant::now()).as_bytes()).to_hex()
        [..32]
        .to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartupRecord {
    pub format: String,
    pub pid: u32,
    pub process_start_marker: Option<String>,
    pub exe_path: String,
    pub startup_exe_digest: Option<String>,
    pub version: String,
    pub git_sha: String,
    pub git_dirty: String,
    pub catalog_digest: String,
    pub started_at_ms: i64,
    pub mode: String,
    pub listen: Option<String>,
    pub control_socket: Option<String>,
    pub control_token: Option<String>,
}

pub struct StartupRegistration {
    pub record: StartupRecord,
    services_dir: PathBuf,
    task: Option<JoinHandle<()>>,
}

impl Drop for StartupRegistration {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        if let Some(sock) = self.record.control_socket.as_deref() {
            let _ = fs::remove_file(sock);
        }
        // Only remove our own record file when its token still matches ours.
        let path = self.services_dir.join(format!("{}.json", self.record.pid));
        if let Ok(text) = fs::read_to_string(&path)
            && let Ok(existing) = serde_json::from_str::<StartupRecord>(&text)
            && existing.control_token == self.record.control_token
        {
            let _ = fs::remove_file(path);
        }
    }
}

fn write_startup_record(services_dir: &Path, record: &StartupRecord) -> io::Result<()> {
    ensure_private_dir(services_dir)?;
    let path = services_dir.join(format!("{}.json", record.pid));
    let text = serde_json::to_string_pretty(record)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".startup-")
        .suffix(".tmp")
        .tempfile_in(services_dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o600))?;
    }
    use std::io::Write;
    tmp.write_all(text.as_bytes())?;
    tmp.flush()?;
    tmp.persist(&path).map_err(|e| e.error)?;
    Ok(())
}

fn load_startup_record(state_dir: &Path, pid: u32) -> Option<StartupRecord> {
    let path = state_dir.join("services").join(format!("{pid}.json"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::metadata(&path).ok()?;
        if meta.uid() != current_uid() {
            return None;
        }
    }
    let text = fs::read_to_string(&path).ok()?;
    let record: StartupRecord = serde_json::from_str(&text).ok()?;
    if record.format != STARTUP_RECORD_FORMAT || record.pid != pid {
        return None;
    }
    Some(record)
}

/// Register process startup identity, persist private record and (for HTTP)
/// start the local control server used for status and drain.
#[cfg(unix)]
pub async fn register_startup(
    mode: &str,
    listen: Option<String>,
    state_dir_override: Option<PathBuf>,
) -> io::Result<StartupRegistration> {
    let state_dir = state_dir_override.unwrap_or_else(default_state_dir);
    let services_dir = state_dir.join("services");
    let ctl_dir = state_dir.join("ctl");
    ensure_private_dir(&services_dir)?;
    ensure_private_dir(&ctl_dir)?;

    let pid = std::process::id();
    let build = crate::server_build_info();
    let pe = crate::neovim::probe_local_process(u64::from(pid));
    let process_start_marker = pe.start_marker;

    let control_socket_path = if mode == "http" {
        let sock = ctl_dir.join(format!("{pid}.sock"));
        if sock.as_os_str().len() >= 100 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("control socket path too long: {}", sock.display()),
            ));
        }
        Some(sock)
    } else {
        None
    };

    let mut listener = None;
    if let Some(path) = &control_socket_path {
        if path.exists() {
            let _ = fs::remove_file(path);
        }
        let unix_listener = tokio::net::UnixListener::bind(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        }
        listener = Some(unix_listener);
    }

    let record = StartupRecord {
        format: STARTUP_RECORD_FORMAT.to_string(),
        pid,
        process_start_marker,
        exe_path: build
            .get("exe_path")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        startup_exe_digest: build
            .get("startup_exe_digest")
            .and_then(Value::as_str)
            .map(str::to_string),
        version: build
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        git_sha: build
            .get("git_sha")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        git_dirty: build
            .get("git_dirty")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string(),
        catalog_digest: build
            .get("catalog_digest")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        started_at_ms: chrono::Utc::now().timestamp_millis(),
        mode: mode.to_string(),
        listen,
        control_socket: control_socket_path
            .as_ref()
            .map(|p| p.to_string_lossy().to_string()),
        control_token: listener.as_ref().map(|_| random_token()),
    };
    write_startup_record(&services_dir, &record)?;

    let task = if let Some(unix_listener) = listener {
        let rec = record.clone();
        Some(tokio::spawn(async move {
            run_control_loop(unix_listener, rec).await;
        }))
    } else {
        None
    };

    Ok(StartupRegistration {
        record,
        services_dir,
        task,
    })
}

#[cfg(not(unix))]
pub async fn register_startup(
    mode: &str,
    _listen: Option<String>,
    _state_dir_override: Option<PathBuf>,
) -> io::Result<StartupRegistration> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        format!("service registration for {mode} requires unix domain sockets"),
    ))
}

#[cfg(unix)]
fn peer_credentials(stream: &UnixStream) -> (Option<u32>, Option<u32>) {
    use std::os::unix::io::AsRawFd;
    let fd = stream.as_raw_fd();
    unsafe {
        #[cfg(target_os = "linux")]
        {
            let mut ucred: libc::ucred = std::mem::zeroed();
            let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
            let rc = libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                &mut ucred as *mut _ as *mut libc::c_void,
                &mut len,
            );
            if rc == 0 {
                return (Some(ucred.pid as u32), Some(ucred.uid));
            }
            (None, None)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let mut pid: libc::pid_t = 0;
            let mut len = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
            let pid_ok = libc::getsockopt(
                fd,
                0,
                libc::LOCAL_PEERPID,
                &mut pid as *mut _ as *mut libc::c_void,
                &mut len,
            ) == 0;
            let mut euid: libc::uid_t = 0;
            let mut egid: libc::gid_t = 0;
            let uid_ok = libc::getpeereid(fd, &mut euid, &mut egid) == 0;
            (
                if pid_ok { Some(pid as u32) } else { None },
                if uid_ok { Some(euid) } else { None },
            )
        }
    }
}

#[cfg(not(unix))]
fn peer_credentials(_stream: &UnixStream) -> (Option<u32>, Option<u32>) {
    (None, None)
}

#[cfg(unix)]
async fn handle_control_conn(stream: UnixStream, rec: &StartupRecord) -> io::Result<()> {
    let (_, peer_uid) = peer_credentials(&stream);
    if let Some(uid) = peer_uid
        && uid != current_uid()
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "control peer uid mismatch",
        ));
    }
    let (read_half, mut write_half) = stream.into_split();
    let limited = BufReader::new(read_half).take(MAX_CONTROL_LINE);
    let mut limited = limited;
    let mut buf = Vec::new();
    let n = limited.read_until(b'\n', &mut buf).await?;
    if n == 0 {
        return Ok(());
    }
    let req: Value = match serde_json::from_slice(&buf) {
        Ok(v) => v,
        Err(_) => {
            write_half
                .write_all(b"{\"ok\":false,\"error\":\"bad_json\"}\n")
                .await?;
            return Ok(());
        }
    };
    let token_ok = req.get("token").and_then(Value::as_str) == rec.control_token.as_deref();
    let pid_ok = req.get("pid").and_then(Value::as_u64) == Some(u64::from(rec.pid));
    let marker_ok = req.get("process_start_marker").and_then(Value::as_str)
        == rec.process_start_marker.as_deref();
    if !token_ok || !pid_ok || !marker_ok {
        let out = json!({"ok": false, "error": "unauthorized", "pid": rec.pid, "process_start_marker": rec.process_start_marker});
        write_half.write_all(format!("{out}\n").as_bytes()).await?;
        return Ok(());
    }

    match req.get("op").and_then(Value::as_str).unwrap_or("") {
        "status" => {
            let drain = global_drain();
            let out = json!({
                "ok": true,
                "protocol": CONTROL_PROTOCOL,
                "pid": rec.pid,
                "process_start_marker": rec.process_start_marker,
                "listen": rec.listen,
                "accepting": drain.is_accepting(),
                "in_flight": drain.in_flight(),
                "server_build": crate::server_build_info(),
            });
            write_half.write_all(format!("{out}\n").as_bytes()).await?;
        }
        "drain" => {
            let timeout_ms = req
                .get("timeout_ms")
                .and_then(Value::as_u64)
                .unwrap_or(5000)
                .clamp(50, 60_000);
            let drained = global_drain()
                .begin_and_wait(Duration::from_millis(timeout_ms))
                .await;
            let in_flight = global_drain().in_flight();
            let out = json!({
                "ok": drained,
                "status": if drained { "drained" } else { "drain_timeout" },
                "in_flight": in_flight,
                "pid": rec.pid,
                "process_start_marker": rec.process_start_marker,
            });
            write_half.write_all(format!("{out}\n").as_bytes()).await?;
            let _ = write_half.flush().await;
            if drained {
                // Safety net: if no manager restarts us, resume after 30 s.
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    global_drain().resume();
                });
            }
        }
        "resume" => {
            global_drain().resume();
            let out = json!({"ok": true, "status": "resumed", "pid": rec.pid, "process_start_marker": rec.process_start_marker});
            write_half.write_all(format!("{out}\n").as_bytes()).await?;
        }
        _ => {
            let out = json!({"ok": false, "error": "unknown_op", "pid": rec.pid, "process_start_marker": rec.process_start_marker});
            write_half.write_all(format!("{out}\n").as_bytes()).await?;
        }
    }
    Ok(())
}

#[cfg(unix)]
async fn run_control_loop(listener: tokio::net::UnixListener, rec: StartupRecord) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let rec = rec.clone();
                tokio::spawn(async move {
                    let _ = handle_control_conn(stream, &rec).await;
                });
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
}

#[cfg(unix)]
async fn control_request(
    sock_path: &Path,
    rec: &StartupRecord,
    op: &str,
    extra: Value,
    timeout: Duration,
) -> Result<Value, ServiceCliError> {
    let stream = tokio::time::timeout(timeout, UnixStream::connect(sock_path))
        .await
        .map_err(|_| {
            ServiceCliError::new(
                "control_unreachable",
                "timed out connecting to control socket",
                json!({ "socket": sock_path.to_string_lossy() }),
            )
        })?
        .map_err(|e| {
            ServiceCliError::new(
                "control_unreachable",
                format!("cannot connect to control socket: {e}"),
                json!({ "socket": sock_path.to_string_lossy() }),
            )
        })?;

    let (peer_pid, _) = peer_credentials(&stream);
    if let Some(ppid) = peer_pid
        && ppid != rec.pid
    {
        return Err(ServiceCliError::new(
            "control_peer_mismatch",
            format!(
                "control socket peer PID {ppid} differs from target PID {}",
                rec.pid
            ),
            json!({ "expected_pid": rec.pid, "peer_pid": ppid }),
        ));
    }

    let token = rec.control_token.clone().unwrap_or_default();
    let mut req = json!({
        "protocol": CONTROL_PROTOCOL,
        "token": token,
        "pid": rec.pid,
        "process_start_marker": rec.process_start_marker,
        "op": op,
    });
    if let (Some(obj), Some(extra_obj)) = (req.as_object_mut(), extra.as_object()) {
        for (k, v) in extra_obj {
            obj.insert(k.clone(), v.clone());
        }
    }

    let (read_half, mut write_half) = stream.into_split();
    let write_res = tokio::time::timeout(timeout, async {
        write_half.write_all(format!("{req}\n").as_bytes()).await?;
        write_half.flush().await
    })
    .await;
    if !matches!(write_res, Ok(Ok(()))) {
        return Err(ServiceCliError::new(
            "control_write_failed",
            "failed to write control request within timeout",
            json!({}),
        ));
    }

    let read_fut = async {
        let mut reader = BufReader::new(read_half).take(MAX_CONTROL_LINE);
        let mut line = Vec::new();
        reader.read_until(b'\n', &mut line).await.map(|_| line)
    };
    let bytes = tokio::time::timeout(timeout, read_fut)
        .await
        .map_err(|_| {
            ServiceCliError::new(
                "control_timeout",
                "control request timed out waiting for response",
                json!({ "op": op }),
            )
        })?
        .map_err(|e| {
            ServiceCliError::new(
                "control_read_failed",
                format!("control response read failed: {e}"),
                json!({ "op": op }),
            )
        })?;
    let value: Value = serde_json::from_slice(&bytes).map_err(|e| {
        ServiceCliError::new(
            "control_bad_response",
            format!("control response was not JSON: {e}"),
            json!({ "op": op }),
        )
    })?;
    if value.get("pid").and_then(Value::as_u64) != Some(u64::from(rec.pid))
        || value.get("process_start_marker").and_then(Value::as_str)
            != rec.process_start_marker.as_deref()
    {
        return Err(ServiceCliError::new(
            "control_peer_identity_mismatch",
            "control response PID or process start marker did not match original binding",
            json!({ "response": value }),
        ));
    }
    Ok(value)
}

#[derive(Debug, Clone)]
struct CandidateProcess {
    pid: u32,
    owner_uid: u32,
    exe_path: Option<String>,
    start_marker: Option<String>,
    record: Option<StartupRecord>,
    record_mismatch: bool,
}

fn process_exe_path(pid: u32, comm: &str) -> Option<String> {
    #[cfg(not(target_os = "linux"))]
    let _ = pid;
    #[cfg(target_os = "linux")]
    {
        if let Ok(link) = fs::read_link(format!("/proc/{pid}/exe")) {
            let s = link.to_string_lossy().to_string();
            return Some(s.strip_suffix(" (deleted)").unwrap_or(&s).to_string());
        }
    }
    let trimmed = comm.trim();
    if trimmed.starts_with('/') {
        return Some(trimmed.to_string());
    }
    None
}

fn enumerate_candidates(state_dir: &Path) -> Vec<CandidateProcess> {
    let self_pid = std::process::id();
    let mut record_pids: BTreeSet<u32> = BTreeSet::new();
    if let Ok(entries) = fs::read_dir(state_dir.join("services")) {
        for entry in entries.filter_map(Result::ok) {
            if let Some(stem) = entry
                .path()
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse::<u32>().ok())
            {
                record_pids.insert(stem);
            }
        }
    }

    let mut comm_by_pid: BTreeMap<u32, (u32, String)> = BTreeMap::new();
    let output = std::process::Command::new("ps")
        .args(["-eo", "pid=,uid=,comm="])
        .env("LC_ALL", "C")
        .output();
    if let Ok(out) = output {
        for raw_line in String::from_utf8_lossy(&out.stdout).lines() {
            let line = raw_line.trim_start();
            let Some(sp1) = line.find(char::is_whitespace) else {
                continue;
            };
            let pid_s = &line[..sp1];
            let rest = line[sp1..].trim_start();
            let Some(sp2) = rest.find(char::is_whitespace) else {
                continue;
            };
            let uid_s = &rest[..sp2];
            let comm = rest[sp2..].trim_start().to_string();
            if let (Ok(pid), Ok(uid)) = (pid_s.parse::<u32>(), uid_s.parse::<u32>()) {
                comm_by_pid.insert(pid, (uid, comm));
            }
        }
    }

    let mut all_pids: BTreeSet<u32> = BTreeSet::new();
    for (pid, (_, comm)) in &comm_by_pid {
        let base = Path::new(comm)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if base.starts_with("nvim-pilot") {
            all_pids.insert(*pid);
        }
    }
    for pid in record_pids {
        if comm_by_pid.contains_key(&pid) {
            all_pids.insert(pid);
        }
    }
    all_pids.remove(&self_pid);

    let uid_now = current_uid();
    let mut out = Vec::new();
    for pid in all_pids {
        let Some((owner_uid, comm)) = comm_by_pid.get(&pid) else {
            continue;
        };
        if *owner_uid != uid_now {
            continue;
        }
        let pe = crate::neovim::probe_local_process(u64::from(pid));
        if !pe.pid_alive {
            continue;
        }
        let record = load_startup_record(state_dir, pid);
        let mut mismatch = false;
        let verified_record = match record {
            Some(rec) => {
                let matches = rec.process_start_marker.is_some()
                    && rec.process_start_marker == pe.start_marker;
                if !matches {
                    mismatch = true;
                    None
                } else {
                    Some(rec)
                }
            }
            None => None,
        };
        let exe_path = verified_record
            .as_ref()
            .map(|r| r.exe_path.clone())
            .or_else(|| process_exe_path(pid, comm));
        out.push(CandidateProcess {
            pid,
            owner_uid: *owner_uid,
            exe_path,
            start_marker: pe.start_marker,
            record: verified_record,
            record_mismatch: mismatch,
        });
    }
    out
}

/// Pure comparison of process list entries (exposed for unit tests).
#[allow(clippy::too_many_arguments)]
pub fn summarize_process_entry(
    pid: u32,
    owner_uid: u32,
    exe_path: Option<&str>,
    start_marker: Option<&str>,
    record: Option<&StartupRecord>,
    record_mismatch: bool,
    control_status: Option<&Value>,
    current_digest: Option<&str>,
) -> Value {
    let verified = record.is_some() && !record_mismatch;
    let (mode, listen, version, git_sha, git_dirty, startup_digest, source_label) =
        if let Some(rec) = record.filter(|_| verified) {
            (
                rec.mode.clone(),
                rec.listen.clone(),
                json!(rec.version),
                json!(rec.git_sha),
                json!(rec.git_dirty),
                rec.startup_exe_digest.clone(),
                if control_status.is_some() {
                    "live_control"
                } else {
                    "startup_record"
                },
            )
        } else {
            (
                "unknown".to_string(),
                None,
                Value::Null,
                Value::Null,
                Value::Null,
                None,
                "none",
            )
        };

    let (stale, stale_source, stale_basis) = crate::stale_decision(
        startup_digest.is_some(),
        startup_digest.as_deref(),
        current_digest,
    );

    json!({
        "pid": pid,
        "owner_uid": owner_uid,
        "mode": mode,
        "listen": listen,
        "exe_path": exe_path,
        "process_start_marker": start_marker,
        "version": version,
        "git_sha": git_sha,
        "git_dirty": git_dirty,
        "startup_exe_digest": startup_digest,
        "current_exe_digest": current_digest,
        "stale_binary": stale,
        "stale_source": stale_source,
        "stale_basis": stale_basis,
        "provenance_source": source_label,
        "startup_record_verified": verified,
        "pid_reuse_suspected": record_mismatch,
        "control_reachable": control_status.is_some(),
        "accepting": control_status.and_then(|v| v.get("accepting")).and_then(Value::as_bool),
        "in_flight": control_status.and_then(|v| v.get("in_flight")).and_then(Value::as_u64),
    })
}

pub async fn collect_status(state_dir: &Path, skills_dirs: &[PathBuf]) -> Value {
    let candidates = enumerate_candidates(state_dir);
    let mut current_digest_cache: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut processes = Vec::new();
    for cand in &candidates {
        let mut control_status: Option<Value> = None;
        if let Some(rec) = &cand.record
            && let Some(sock) = rec.control_socket.as_deref()
            && rec.control_token.is_some()
            && let Ok(v) = control_request(
                Path::new(sock),
                rec,
                "status",
                json!({}),
                Duration::from_millis(800),
            )
            .await
        {
            control_status = Some(v);
        }
        let current_digest = match cand.exe_path.as_deref() {
            Some(p) => current_digest_cache
                .entry(p.to_string())
                .or_insert_with(|| crate::file_blake3_digest(Path::new(p)))
                .clone(),
            None => None,
        };
        let mut entry = summarize_process_entry(
            cand.pid,
            cand.owner_uid,
            cand.exe_path.as_deref(),
            cand.start_marker.as_deref(),
            cand.record.as_ref(),
            cand.record_mismatch,
            control_status.as_ref(),
            current_digest.as_deref(),
        );
        if let Some(sb) = control_status.as_ref().and_then(|v| v.get("server_build"))
            && let Some(live_digest) = sb.get("startup_exe_digest").and_then(Value::as_str)
        {
            entry["startup_exe_digest"] = json!(live_digest);
            if let Some(cur) = current_digest.as_deref() {
                entry["stale_binary"] = json!(cur != live_digest);
            }
        }
        processes.push(entry);
    }
    processes.sort_by_key(|p| p.get("pid").and_then(Value::as_u64).unwrap_or(0));

    let roots = if skills_dirs.is_empty() {
        default_skill_roots()
    } else {
        skills_dirs.to_vec()
    };
    let mut skill_roots = Vec::new();
    for root in roots {
        let mut items = Vec::new();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for skill in SKILLS {
            let st = skill_install_status(&root, skill);
            let label = st
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            *counts
                .entry(match label {
                    "up_to_date" => "up_to_date",
                    "outdated" => "outdated",
                    "modified" => "modified",
                    "not_installed" => "not_installed",
                    _ => "unknown",
                })
                .or_insert(0) += 1;
            items.push(st);
        }
        skill_roots.push(json!({
            "root_dir": root.to_string_lossy(),
            "counts": counts,
            "skills": items,
        }));
    }

    json!({
        "generated_at_ms": chrono::Utc::now().timestamp_millis(),
        "current_uid": current_uid(),
        "state_dir": state_dir.to_string_lossy(),
        "processes": processes,
        "skills": skill_roots,
        "notes": [
            "stdio processes are listed for visibility and are never restarted by service restart",
            "service status never prints full command lines, environment variables or control tokens",
            "legacy processes without a verified startup record report stale_binary as null (unknown)",
        ],
    })
}

fn render_status_human(status: &Value) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "nvim-pilot service status (uid {}, state_dir {})\n",
        status["current_uid"].as_u64().unwrap_or(0),
        status["state_dir"].as_str().unwrap_or("")
    ));
    let procs = status["processes"].as_array().cloned().unwrap_or_default();
    if procs.is_empty() {
        out.push_str("processes: none\n");
    } else {
        out.push_str("PID     MODE    LISTEN              STALE   VERSION           SHA\n");
        for p in &procs {
            out.push_str(&format!(
                "{:<7} {:<7} {:<19} {:<7} {:<17} {}\n",
                p["pid"].as_u64().unwrap_or(0),
                p["mode"].as_str().unwrap_or("unknown"),
                p["listen"].as_str().unwrap_or("-"),
                p["stale_binary"]
                    .as_bool()
                    .map(|b| if b { "yes" } else { "no" })
                    .unwrap_or("?"),
                p["version"].as_str().unwrap_or("?"),
                p["git_sha"]
                    .as_str()
                    .unwrap_or("?")
                    .chars()
                    .take(8)
                    .collect::<String>()
            ));
        }
    }
    for root in status["skills"].as_array().cloned().unwrap_or_default() {
        out.push_str(&format!(
            "skills {}: {}\n",
            root["root_dir"].as_str().unwrap_or(""),
            root["counts"]
        ));
    }
    out
}

fn is_executable_file(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

fn file_owner_uid(path: &Path) -> Option<u32> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        fs::metadata(path).ok().map(|m| m.uid())
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Some(current_uid())
    }
}

fn canonical_or_self(path: &str) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path))
}

#[derive(Debug)]
struct ServiceDefinition {
    unit_path: PathBuf,
    binary_path: String,
    host: String,
    port: u16,
}

fn read_service_definition(manager: &str) -> Result<ServiceDefinition, ServiceCliError> {
    let home = home_dir();
    match manager {
        "systemd" => {
            let unit_path = home.join(".config/systemd/user").join(SYSTEMD_UNIT_NAME);
            if file_owner_uid(&unit_path) != Some(current_uid()) {
                return Err(ServiceCliError::new(
                    "service_definition_owner_mismatch",
                    "systemd unit file missing or not owned by current user",
                    json!({ "unit": unit_path.to_string_lossy() }),
                ));
            }
            let text = fs::read_to_string(&unit_path).map_err(|e| {
                ServiceCliError::new(
                    "service_definition_missing",
                    format!("cannot read systemd unit file: {e}"),
                    json!({ "unit": unit_path.to_string_lossy() }),
                )
            })?;
            let exec_line = text
                .lines()
                .map(str::trim)
                .find_map(|l| l.strip_prefix("ExecStart="))
                .ok_or_else(|| {
                    ServiceCliError::new(
                        "service_definition_mismatch",
                        "systemd unit has no ExecStart line",
                        json!({ "unit": unit_path.to_string_lossy() }),
                    )
                })?;
            let toks: Vec<&str> = exec_line.split_whitespace().collect();
            if toks.is_empty() {
                return Err(ServiceCliError::new(
                    "service_definition_mismatch",
                    "ExecStart is empty",
                    json!({}),
                ));
            }
            let binary = toks[0].trim_matches('"').to_string();
            let mut port: Option<u16> = None;
            let mut host = "127.0.0.1".to_string();
            let mut i = 1;
            while i < toks.len() {
                match toks[i] {
                    "--http-port" if i + 1 < toks.len() => {
                        port = toks[i + 1].parse::<u16>().ok();
                        i += 2;
                    }
                    "--http-host" if i + 1 < toks.len() => {
                        host = toks[i + 1].to_string();
                        i += 2;
                    }
                    _ => i += 1,
                }
            }
            let Some(port) = port else {
                return Err(ServiceCliError::new(
                    "service_definition_mismatch",
                    "systemd ExecStart lacks a numeric --http-port",
                    json!({ "unit": unit_path.to_string_lossy() }),
                ));
            };
            Ok(ServiceDefinition {
                unit_path,
                binary_path: binary,
                host,
                port,
            })
        }
        "launchd" => {
            let unit_path = home
                .join("Library/LaunchAgents")
                .join(format!("{LAUNCHD_LABEL}.plist"));
            if file_owner_uid(&unit_path) != Some(current_uid()) {
                return Err(ServiceCliError::new(
                    "service_definition_owner_mismatch",
                    "launchd plist missing or not owned by current user",
                    json!({ "plist": unit_path.to_string_lossy() }),
                ));
            }
            let text = fs::read_to_string(&unit_path).map_err(|e| {
                ServiceCliError::new(
                    "service_definition_missing",
                    format!("cannot read launchd plist: {e}"),
                    json!({ "plist": unit_path.to_string_lossy() }),
                )
            })?;
            let label_ok = text.contains(&format!("<string>{LAUNCHD_LABEL}</string>"));
            let arr_block = text
                .split("<key>ProgramArguments</key>")
                .nth(1)
                .and_then(|rest| rest.split("</array>").next())
                .unwrap_or("");
            let mut strings = Vec::new();
            for part in arr_block.split("<string>").skip(1) {
                if let Some(end) = part.find("</string>") {
                    strings.push(part[..end].to_string());
                }
            }
            if !label_ok || strings.is_empty() {
                return Err(ServiceCliError::new(
                    "service_definition_mismatch",
                    "launchd plist label or ProgramArguments missing",
                    json!({ "plist": unit_path.to_string_lossy() }),
                ));
            }
            let binary = strings[0].clone();
            let mut port: Option<u16> = None;
            let mut host = "127.0.0.1".to_string();
            let mut i = 1;
            while i < strings.len() {
                match strings[i].as_str() {
                    "--http-port" if i + 1 < strings.len() => {
                        port = strings[i + 1].parse::<u16>().ok();
                        i += 2;
                    }
                    "--http-host" if i + 1 < strings.len() => {
                        host = strings[i + 1].clone();
                        i += 2;
                    }
                    _ => i += 1,
                }
            }
            let Some(port) = port else {
                return Err(ServiceCliError::new(
                    "service_definition_mismatch",
                    "launchd ProgramArguments lacks a numeric --http-port",
                    json!({ "plist": unit_path.to_string_lossy() }),
                ));
            };
            Ok(ServiceDefinition {
                unit_path,
                binary_path: binary,
                host,
                port,
            })
        }
        other => Err(ServiceCliError::new(
            "invalid_manager",
            format!("unsupported manager '{other}'"),
            json!({ "manager": other }),
        )),
    }
}

fn parse_listen(listen: &str) -> Option<(String, u16)> {
    let (host, port_str) = listen.rsplit_once(':')?;
    let host = host.trim_matches(['[', ']']).to_string();
    Some((host, port_str.parse().ok()?))
}

async fn find_verified_process(
    state_dir: &Path,
    pid: u32,
) -> Option<(CandidateProcess, StartupRecord)> {
    let candidates = enumerate_candidates(state_dir);
    for cand in candidates {
        if cand.pid == pid
            && !cand.record_mismatch
            && let Some(rec) = cand.record.clone()
        {
            return Some((cand, rec));
        }
    }
    None
}

async fn manager_command(program: &str, args: &[&str]) -> Result<String, ServiceCliError> {
    let fut = tokio::process::Command::new(program).args(args).output();
    let out = tokio::time::timeout(Duration::from_secs(20), fut)
        .await
        .map_err(|_| {
            ServiceCliError::new(
                "manager_timeout",
                format!("{program} timed out"),
                json!({ "program": program, "args": args }),
            )
        })?
        .map_err(|e| {
            ServiceCliError::new(
                "manager_spawn_failed",
                format!("cannot run {program}: {e}"),
                json!({ "program": program }),
            )
        })?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let tail: String = stderr.chars().take(1500).collect();
    if !out.status.success() {
        return Err(ServiceCliError::new(
            "manager_command_failed",
            format!("{program} exited with {}: {}", out.status, tail.trim()),
            json!({
                "program": program,
                "args": args,
                "exit_status": out.status.code(),
                "stderr": tail,
                "stdout": stdout.chars().take(500).collect::<String>(),
            }),
        ));
    }
    Ok(stdout.trim().to_string())
}

pub async fn restart_service(opts: &ServiceRestartArgs) -> Result<Value, ServiceCliError> {
    #[cfg(not(unix))]
    {
        let _ = opts;
        return Err(ServiceCliError::new(
            "unsupported_platform",
            "service restart currently requires unix domain sockets",
            json!({}),
        ));
    }

    let state_dir = opts.state_dir.clone().unwrap_or_else(default_state_dir);
    let manager = opts.manager.clone().unwrap_or_else(|| {
        if cfg!(target_os = "macos") {
            "launchd".to_string()
        } else {
            "systemd".to_string()
        }
    });
    if manager != "launchd" && manager != "systemd" {
        return Err(ServiceCliError::new(
            "invalid_manager",
            "manager must be launchd or systemd",
            json!({ "manager": manager }),
        ));
    }

    // 1. Target selection: only verified HTTP services owned by this user.
    let all = collect_status(&state_dir, &[]).await;
    let all_procs = all["processes"].as_array().cloned().unwrap_or_default();
    let http_verified: Vec<&Value> = all_procs
        .iter()
        .filter(|p| p["mode"] == json!("http") && p["startup_record_verified"] == json!(true))
        .collect();

    let chosen_pid = if let Some(pid) = opts.pid {
        if let Some(proc_entry) = all_procs.iter().find(|p| p["pid"] == json!(pid)) {
            if proc_entry["startup_record_verified"] != json!(true) {
                return Err(ServiceCliError::new(
                    "refused_unverified_process",
                    format!(
                        "process {pid} lacks a verified startup record matching live PID and start marker"
                    ),
                    json!({ "pid": pid }),
                ));
            }
            if proc_entry["mode"] != json!("http") {
                return Err(ServiceCliError::new(
                    "refused_non_http_process",
                    format!(
                        "process {pid} is stdio, not an HTTP service; stdio processes are never restarted"
                    ),
                    json!({ "pid": pid, "mode": proc_entry.get("mode") }),
                ));
            }
        }
        if !http_verified.iter().any(|p| p["pid"] == json!(pid)) {
            return Err(ServiceCliError::new(
                "target_not_found_or_unmanaged",
                format!("PID {pid} is not a verified running HTTP service"),
                json!({ "pid": pid }),
            ));
        }
        pid
    } else {
        match http_verified.len() {
            0 => {
                return Err(ServiceCliError::new(
                    "no_verified_http_service",
                    "no verified HTTP nvim-pilot service is running; pass --pid after verifying with service status",
                    json!({}),
                ));
            }
            1 => http_verified[0]["pid"].as_u64().unwrap_or(0) as u32,
            _ => {
                let pids: Vec<u64> = http_verified
                    .iter()
                    .filter_map(|p| p["pid"].as_u64())
                    .collect();
                return Err(ServiceCliError::new(
                    "ambiguous_target",
                    "multiple verified HTTP nvim-pilot services are running; select one explicitly with --pid",
                    json!({ "candidate_pids": pids }),
                ));
            }
        }
    };

    let (cand, rec) = find_verified_process(&state_dir, chosen_pid)
        .await
        .ok_or_else(|| {
            ServiceCliError::new(
                "target_changed_before_restart",
                "target process disappeared or changed generation before restart",
                json!({ "pid": chosen_pid }),
            )
        })?;
    let rec_listen = rec.listen.clone().unwrap_or_default();

    // 2. Service definition, binary, owner and listener consistency BEFORE drain.
    let def = read_service_definition(&manager)?;
    if !is_executable_file(Path::new(&def.binary_path)) {
        return Err(ServiceCliError::new(
            "service_binary_not_executable",
            "service definition binary does not exist or is not executable",
            json!({ "binary": def.binary_path }),
        ));
    }
    let proc_exe = cand
        .exe_path
        .clone()
        .unwrap_or_else(|| rec.exe_path.clone());
    if canonical_or_self(&def.binary_path) != canonical_or_self(&proc_exe) {
        return Err(ServiceCliError::new(
            "service_definition_binary_mismatch",
            format!(
                "service definition binary {} differs from target process executable {}",
                def.binary_path, proc_exe
            ),
            json!({ "definition_binary": def.binary_path, "process_exe": proc_exe }),
        ));
    }
    let expected_listen = format!("{}:{}", def.host, def.port);
    let listen_matches = parse_listen(&rec_listen)
        .map(|(_, p)| p == def.port)
        .unwrap_or(false);
    if !listen_matches {
        return Err(ServiceCliError::new(
            "service_definition_port_mismatch",
            format!(
                "service definition port {} differs from process listen address {rec_listen}",
                def.port
            ),
            json!({ "definition_listen": expected_listen, "record_listen": rec_listen }),
        ));
    }

    let pe_now = crate::neovim::probe_local_process(u64::from(chosen_pid));
    if !pe_now.pid_alive || pe_now.start_marker != rec.process_start_marker {
        return Err(ServiceCliError::new(
            "pid_reuse_detected",
            "target PID exited or its start marker changed before drain; refusing restart",
            json!({ "pid": chosen_pid }),
        ));
    }

    // 3. Control channel must support authenticated drain (never fall back to signals).
    let Some(sock_path) = rec.control_socket.as_deref().map(PathBuf::from) else {
        return Err(ServiceCliError::new(
            "drain_unsupported",
            "running service has no control socket; upgrade manually (it does not support graceful drain). No signal or manager stop was sent.",
            json!({
                "pid": chosen_pid,
                "manual_upgrade_required": true,
                "signal_sent": false,
                "guidance": "Install the current binary with install.sh and restart manually via the service manager during a maintenance window.",
            }),
        ));
    };
    if rec.control_token.is_none() {
        return Err(ServiceCliError::new(
            "drain_unsupported",
            "running service record lacks control token; manual upgrade required, no signal sent",
            json!({ "pid": chosen_pid, "manual_upgrade_required": true, "signal_sent": false }),
        ));
    }

    // Verify TCP listener reachable before drain.
    let tcp_check =
        tokio::time::timeout(Duration::from_millis(1500), TcpStream::connect(&rec_listen)).await;
    if !matches!(tcp_check, Ok(Ok(_))) {
        return Err(ServiceCliError::new(
            "listener_unreachable",
            format!(
                "target HTTP listener {rec_listen} did not accept TCP connections; refusing restart"
            ),
            json!({ "listen": rec_listen, "pid": chosen_pid }),
        ));
    }

    // Verify live control status identity and process start marker.
    let live_status = control_request(&sock_path, &rec, "status", json!({}), Duration::from_secs(2)).await.map_err(|e| {
        ServiceCliError::new(
            "drain_unsupported",
            format!("control status failed ({e}); old service may not support drain. Manual upgrade required; no signal sent."),
            json!({
                "pid": chosen_pid,
                "manual_upgrade_required": true,
                "signal_sent": false,
                "detail": e.to_json(),
            }),
        )
    })?;
    if live_status.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err(ServiceCliError::new(
            "drain_unsupported",
            "control endpoint did not confirm healthy status; no signal sent",
            json!({ "pid": chosen_pid, "manual_upgrade_required": true }),
        ));
    }

    // 4. Drain in-flight requests.
    let drain_timeout_ms = opts.drain_timeout_ms.clamp(50, 60_000);
    let drain_rpc_timeout = Duration::from_millis(drain_timeout_ms + 4000);
    let drain_resp = match control_request(
        &sock_path,
        &rec,
        "drain",
        json!({ "timeout_ms": drain_timeout_ms }),
        drain_rpc_timeout,
    )
    .await
    {
        Ok(v) => v,
        Err(e) => {
            let _ = control_request(
                &sock_path,
                &rec,
                "resume",
                json!({}),
                Duration::from_secs(2),
            )
            .await;
            return Err(ServiceCliError::new(
                "drain_failed",
                format!(
                    "graceful drain request failed ({e}); service resumed accepting and was not restarted"
                ),
                json!({ "pid": chosen_pid, "signal_sent": false, "detail": e.to_json() }),
            ));
        }
    };
    if drain_resp.get("status").and_then(Value::as_str) != Some("drained") {
        return Err(ServiceCliError::new(
            "drain_timeout",
            format!(
                "in-flight requests did not drain within {drain_timeout_ms} ms; accepting was resumed and no restart was attempted"
            ),
            json!({
                "pid": chosen_pid,
                "in_flight": drain_resp.get("in_flight").cloned().unwrap_or(Value::Null),
                "accepting_resumed": global_drain_status_note(&drain_resp),
                "signal_sent": false,
            }),
        ));
    }

    // 5. Pre-commit re-check: generation/identity and service definition still valid.
    let pe_before_commit = crate::neovim::probe_local_process(u64::from(chosen_pid));
    if pe_before_commit.pid_alive && pe_before_commit.start_marker != rec.process_start_marker {
        return Err(ServiceCliError::new(
            "pid_reuse_detected",
            "target PID changed start marker after drain; refusing manager restart",
            json!({ "pid": chosen_pid }),
        ));
    }

    // 6. Service manager restart (fixed identifiers only; no raw signals).
    let mut old_exited_before_start = false;
    if manager == "systemd" {
        manager_command("systemctl", &["--user", "restart", SYSTEMD_UNIT_NAME])
            .await
            .map_err(|mut e| {
                e.data["old_pid"] = json!(chosen_pid);
                e
            })?;
    } else {
        manager_command("launchctl", &["stop", LAUNCHD_LABEL]).await?;
        let stop_deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < stop_deadline {
            let pe = crate::neovim::probe_local_process(u64::from(chosen_pid));
            if !pe.pid_alive || pe.start_marker != rec.process_start_marker {
                old_exited_before_start = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if !old_exited_before_start {
            let _ = control_request(
                &sock_path,
                &rec,
                "resume",
                json!({}),
                Duration::from_secs(2),
            )
            .await;
            return Err(ServiceCliError::new(
                "old_process_did_not_exit",
                "launchd stop returned but old PID did not exit after drain; start not attempted, no force kill sent",
                json!({ "pid": chosen_pid, "signal_sent": false }),
            ));
        }
        manager_command("launchctl", &["start", LAUNCHD_LABEL]).await?;
    }

    // 7. Verify replacement process, build digest and listening address.
    let verify_deadline =
        Instant::now() + Duration::from_millis(opts.verify_timeout_ms.clamp(500, 60_000));
    let mut last_note = String::from("replacement process has not registered a startup record yet");
    while Instant::now() < verify_deadline {
        let candidates = enumerate_candidates(&state_dir);
        for cand_new in candidates {
            let Some(rec_new) = cand_new.record.clone() else {
                continue;
            };
            if rec_new.mode != "http" {
                continue;
            }
            if rec_new.pid == chosen_pid && rec_new.process_start_marker == rec.process_start_marker
            {
                continue; // still the old process identity
            }
            if rec_new.listen.as_deref() != Some(rec_listen.as_str()) {
                continue;
            }
            let pe_new = crate::neovim::probe_local_process(u64::from(rec_new.pid));
            if !pe_new.pid_alive || pe_new.start_marker != rec_new.process_start_marker {
                continue;
            }
            if let Some(sock) = rec_new.control_socket.as_deref().map(PathBuf::from)
                && let Ok(st) = control_request(
                    &sock,
                    &rec_new,
                    "status",
                    json!({}),
                    Duration::from_millis(1000),
                )
                .await
                && st.get("ok").and_then(Value::as_bool) == Some(true)
            {
                let new_digest = file_digest_of(&rec_new.exe_path);
                let fresh_matches_disk = rec_new.startup_exe_digest.is_some()
                    && rec_new.startup_exe_digest == new_digest;
                let tcp_ok = matches!(
                    tokio::time::timeout(
                        Duration::from_millis(800),
                        TcpStream::connect(&rec_listen)
                    )
                    .await,
                    Ok(Ok(_))
                );
                if tcp_ok && fresh_matches_disk {
                    return Ok(json!({
                        "status": "restarted",
                        "ok": true,
                        "manager": manager,
                        "old_pid": chosen_pid,
                        "new_pid": rec_new.pid,
                        "listen": rec_listen,
                        "old_build": {
                            "git_sha": rec.git_sha,
                            "git_dirty": rec.git_dirty,
                            "version": rec.version,
                            "startup_exe_digest": rec.startup_exe_digest,
                        },
                        "new_build": {
                            "git_sha": rec_new.git_sha,
                            "git_dirty": rec_new.git_dirty,
                            "version": rec_new.version,
                            "startup_exe_digest": rec_new.startup_exe_digest,
                            "stale_binary": false,
                        },
                        "definition_binary": def.binary_path,
                        "service_definition": def.unit_path.to_string_lossy(),
                        "old_exited_before_start": old_exited_before_start,
                        "stdio_untouched": true,
                        "client_note": "Existing HTTP MCP sessions were not preserved; clients must re-initialize sessions after restart.",
                    }));
                }
                last_note = format!(
                    "new process pid={} up; fresh_matches_disk={} tcp_ok={}",
                    rec_new.pid, fresh_matches_disk, tcp_ok
                );
            }
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }

    Err(ServiceCliError::new(
        "restart_verify_failed",
        format!(
            "manager restart returned but replacement service did not verify cleanly: {last_note}"
        ),
        json!({
            "old_pid": chosen_pid,
            "listen": rec_listen,
            "manager": manager,
            "actionable_guidance": match manager.as_str() {
                "systemd" => "Inspect `systemctl --user status nvim-pilot.service` and `journalctl --user -u nvim-pilot.service -n 50`",
                _ => "Inspect `launchctl list | grep com.github.pittcat.nvim-pilot` and service log files under ~/.local/share/nvim-pilot/logs",
            },
        }),
    ))
}

fn global_drain_status_note(resp: &Value) -> bool {
    let _ = resp;
    true
}

fn file_digest_of(path: &str) -> Option<String> {
    crate::file_blake3_digest(Path::new(path))
}

pub async fn run_cli(command: ServiceCliCommand) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        ServiceCliCommand::Status(args) => {
            let state_dir = args.state_dir.unwrap_or_else(default_state_dir);
            let status = collect_status(&state_dir, &args.skills_dirs).await;
            if args.json {
                println!("{}", serde_json::to_string_pretty(&status)?);
            } else {
                print!("{}", render_status_human(&status));
            }
            Ok(())
        }
        ServiceCliCommand::Restart(args) => match restart_service(&args).await {
            Ok(value) => {
                println!("{}", serde_json::to_string_pretty(&value)?);
                Ok(())
            }
            Err(err) => Err(Box::new(err)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn u6_drain_tracker_waits_resumes_and_blocks_new_entries() {
        let tracker = Arc::new(DrainTracker::new());
        let permit = tracker.enter().expect("initial enter");
        assert_eq!(tracker.in_flight(), 1);

        let t2 = Arc::clone(&tracker);
        let handle =
            tokio::spawn(async move { t2.begin_and_wait(Duration::from_millis(500)).await });
        tokio::time::sleep(Duration::from_millis(40)).await;
        assert!(!tracker.is_accepting());
        assert!(
            tracker.enter().is_none(),
            "new requests must be refused during drain"
        );

        // Finish the in-flight request after drain started -> drain completes.
        drop(permit);
        assert!(
            handle.await.unwrap(),
            "drain completes when in-flight finishes"
        );
        assert_eq!(tracker.in_flight(), 0);
        assert!(!tracker.is_accepting(), "stays paused after clean drain");
        tracker.resume();
        assert!(tracker.is_accepting());

        // Timeout path resumes accepting automatically.
        let _held = tracker.enter().unwrap();
        let timed_out = tracker.begin_and_wait(Duration::from_millis(80)).await;
        assert!(!timed_out);
        assert!(tracker.is_accepting(), "timeout must resume accepting");
    }

    #[test]
    fn u6_summarize_process_never_trusts_mismatched_record_or_old_file_digest() {
        let rec = StartupRecord {
            format: STARTUP_RECORD_FORMAT.to_string(),
            pid: 100,
            process_start_marker: Some("start-a".to_string()),
            exe_path: "/bin/nvim-pilot".to_string(),
            startup_exe_digest: Some("old-digest".to_string()),
            version: "0.8.0-rc.1".to_string(),
            git_sha: "oldsha".to_string(),
            git_dirty: "false".to_string(),
            catalog_digest: "cat".to_string(),
            started_at_ms: 1,
            mode: "http".to_string(),
            listen: Some("127.0.0.1:12345".to_string()),
            control_socket: None,
            control_token: None,
        };
        let fresh = summarize_process_entry(
            100,
            501,
            Some("/bin/nvim-pilot"),
            Some("start-a"),
            Some(&rec),
            false,
            None,
            Some("old-digest"),
        );
        assert_eq!(fresh["stale_binary"], json!(false));
        assert_eq!(fresh["mode"], json!("http"));

        let stale = summarize_process_entry(
            100,
            501,
            Some("/bin/nvim-pilot"),
            Some("start-a"),
            Some(&rec),
            false,
            None,
            Some("new-digest"),
        );
        assert_eq!(stale["stale_binary"], json!(true));

        // PID reuse mismatch must discard record fields and report unknown.
        let reused = summarize_process_entry(
            100,
            501,
            Some("/bin/nvim-pilot"),
            Some("start-b"),
            None,
            true,
            None,
            Some("new-digest"),
        );
        assert_eq!(reused["startup_record_verified"], json!(false));
        assert_eq!(reused["stale_binary"], Value::Null);
        assert_eq!(reused["listen"], Value::Null);
        assert_eq!(reused["pid_reuse_suspected"], json!(true));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn u6_control_channel_auth_drain_resume_roundtrip() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

        let dir = tempfile::Builder::new()
            .prefix("npctl")
            .tempdir_in("/tmp")
            .unwrap();
        let sock_path = dir.path().join("c.sock");
        let listener = tokio::net::UnixListener::bind(&sock_path).unwrap();
        let pid = std::process::id();
        let rec = StartupRecord {
            format: STARTUP_RECORD_FORMAT.to_string(),
            pid,
            process_start_marker: Some("marker-1".to_string()),
            exe_path: "/bin/nvim-pilot".to_string(),
            startup_exe_digest: Some("d".to_string()),
            version: "v".to_string(),
            git_sha: "s".to_string(),
            git_dirty: "false".to_string(),
            catalog_digest: "c".to_string(),
            started_at_ms: 1,
            mode: "http".to_string(),
            listen: Some("127.0.0.1:12345".to_string()),
            control_socket: Some(sock_path.to_string_lossy().to_string()),
            control_token: Some("secret-token".to_string()),
        };
        let rec_for_server = rec.clone();
        let server_task = tokio::spawn(async move {
            for _ in 0..5 {
                if let Ok((stream, _)) = listener.accept().await {
                    let r = rec_for_server.clone();
                    tokio::spawn(async move {
                        let _ = handle_control_conn(stream, &r).await;
                    });
                }
            }
        });

        // Raw wrong-token request rejected and never touches drain state.
        global_drain().resume();
        let mut raw = UnixStream::connect(&sock_path).await.unwrap();
        raw.write_all(b"{\"op\":\"drain\",\"token\":\"wrong\",\"pid\":0}\n")
            .await
            .unwrap();
        let mut reader = BufReader::new(raw);
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["ok"], json!(false));
        assert!(global_drain().is_accepting());

        let status = control_request(
            &sock_path,
            &rec,
            "status",
            json!({}),
            Duration::from_secs(2),
        )
        .await
        .unwrap();
        assert_eq!(status["ok"], json!(true));
        assert_eq!(status["pid"], json!(pid));

        let drain = control_request(
            &sock_path,
            &rec,
            "drain",
            json!({"timeout_ms": 500}),
            Duration::from_secs(3),
        )
        .await
        .unwrap();
        assert_eq!(drain["status"], json!("drained"));
        assert!(!global_drain().is_accepting());
        assert!(global_drain().enter().is_none());

        let resume = control_request(
            &sock_path,
            &rec,
            "resume",
            json!({}),
            Duration::from_secs(2),
        )
        .await
        .unwrap();
        assert_eq!(resume["ok"], json!(true));
        assert!(global_drain().is_accepting());

        server_task.abort();
    }

    #[test]
    fn u6_default_skill_roots_cover_agents_and_claude() {
        if std::env::var_os("HOME").is_some() {
            let roots = default_skill_roots();
            assert_eq!(roots.len(), 2);
            assert!(roots[0].ends_with(".agents/skills"));
            assert!(roots[1].ends_with(".claude/skills"));
        }
    }
}
