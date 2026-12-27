//! Owned short-job supervision and Unix process-group cleanup (KTD1).
//!
//! Every short job runs in its own process group. One supervisor task owns the
//! direct `Child` handle for the whole run, including when the caller's future
//! is dropped (cancellation): the caller only awaits a result channel. Stream
//! readers drain concurrently into bounded head + rolling tail buffers and are
//! explicitly aborted and joined when they miss their deadline. After the
//! leader is reaped, cleanup verifies residual group members rather than
//! signaling the reaped leader PID individually.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};

/// Result of cleaning one owned process group.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub(crate) struct GroupCleanupReport {
    pub pgid: u32,
    pub group_verified: bool,
    pub term_sent: bool,
    pub kill_sent: bool,
    pub remaining_pids: Vec<u32>,
    pub confirmed: bool,
    pub notes: Vec<String>,
}

#[cfg(unix)]
pub(crate) fn host_pgid() -> i32 {
    // SAFETY: getpgrp is always safe and returns the calling process group.
    unsafe { libc::getpgrp() }
}

/// A group is only signalable when it is a dedicated non-host group we created
/// (`pgid > 1` and never our own process group).
#[cfg(unix)]
pub(crate) fn is_safe_owned_group(pgid: u32) -> bool {
    pgid > 1 && pgid as i32 != host_pgid()
}

#[cfg(unix)]
pub(crate) fn signal_owned_group(pgid: u32, signal: i32) -> bool {
    if !is_safe_owned_group(pgid) {
        return false;
    }
    // SAFETY: negative pid targets only the verified dedicated process group.
    unsafe { libc::kill(-(pgid as i32), signal) == 0 }
}

/// Live (non-zombie) member PIDs of `pgid`. Zombies are already dead and only
/// await reaping by their parent/init, so they do not count as residual work.
#[cfg(unix)]
pub(crate) fn group_live_pids(pgid: u32) -> Vec<u32> {
    if !is_safe_owned_group(pgid) {
        return Vec::new();
    }
    let output = std::process::Command::new("ps")
        .args(["-axo", "pgid=,stat=,pid="])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    let Ok(output) = output else {
        // If `ps` cannot run, fall back to signal 0 and report an unverified
        // live member rather than falsely confirming an empty group.
        return if signal_owned_group_probe(pgid) {
            vec![0]
        } else {
            Vec::new()
        };
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut pids = Vec::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let Some(group) = fields.next().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        if group != pgid {
            continue;
        }
        let stat = fields.next().unwrap_or("");
        if stat.starts_with('Z') {
            continue;
        }
        if let Some(pid) = fields.next().and_then(|s| s.parse::<u32>().ok()) {
            pids.push(pid);
        }
    }
    pids
}

#[cfg(unix)]
fn signal_owned_group_probe(pgid: u32) -> bool {
    // Signal 0 checks existence only; never signal a non-owned group.
    if !is_safe_owned_group(pgid) {
        return false;
    }
    // SAFETY: signal 0 has no side effects on the target group.
    unsafe { libc::kill(-(pgid as i32), 0) == 0 }
}

#[cfg(unix)]
fn cleanup_group_blocking(pgid: u32, grace: Duration) -> GroupCleanupReport {
    let mut report = GroupCleanupReport {
        pgid,
        ..Default::default()
    };
    if !is_safe_owned_group(pgid) {
        report.notes.push(
            "refused to signal process group because it is not a dedicated non-host group"
                .to_string(),
        );
        return report;
    }
    let initial = group_live_pids(pgid);
    if initial.is_empty() {
        report.group_verified = true;
        report.confirmed = true;
        return report;
    }
    report.group_verified = true;
    report.term_sent = signal_owned_group(pgid, libc::SIGTERM);
    let deadline = std::time::Instant::now() + grace;
    while std::time::Instant::now() < deadline {
        if group_live_pids(pgid).is_empty() {
            report.confirmed = true;
            return report;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if group_live_pids(pgid).is_empty() {
        report.confirmed = true;
        return report;
    }
    report.kill_sent = signal_owned_group(pgid, libc::SIGKILL);
    let kill_deadline = std::time::Instant::now() + grace;
    while std::time::Instant::now() < kill_deadline {
        let live = group_live_pids(pgid);
        if live.is_empty() {
            report.confirmed = true;
            return report;
        }
        report.remaining_pids = live;
        std::thread::sleep(Duration::from_millis(20));
    }
    report.remaining_pids = group_live_pids(pgid);
    report.confirmed = report.remaining_pids.is_empty();
    if !report.confirmed {
        report.notes.push(format!(
            "process group {pgid} still has live members after TERM/KILL: {:?}",
            report.remaining_pids
        ));
    }
    report
}

/// Collect process groups belonging to the descendants of `leader_pid` from a
/// single `ps` snapshot taken while the leader is still alive. Only process
/// group IDs are returned (never PIDs to signal after reaping); host group and
/// non-positive groups are excluded.
#[cfg(unix)]
fn descendant_groups_snapshot(leader_pid: u32) -> Vec<u32> {
    use std::collections::{HashMap, HashSet, VecDeque};
    let output = std::process::Command::new("ps")
        .args(["-axo", "pid=,ppid=,pgid="])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    let Ok(output) = output else {
        return vec![leader_pid];
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut parent_of: HashMap<u32, u32> = HashMap::new();
    let mut group_of: HashMap<u32, u32> = HashMap::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let (Some(pid), Some(ppid), Some(pgid)) = (
            fields.next().and_then(|s| s.parse::<u32>().ok()),
            fields.next().and_then(|s| s.parse::<u32>().ok()),
            fields.next().and_then(|s| s.parse::<u32>().ok()),
        ) else {
            continue;
        };
        parent_of.insert(pid, ppid);
        group_of.insert(pid, pgid);
    }
    let mut seen_pids: HashSet<u32> = HashSet::from([leader_pid]);
    let mut queue = VecDeque::from([leader_pid]);
    let mut groups = vec![leader_pid];
    while let Some(current) = queue.pop_front() {
        for (&pid, &ppid) in &parent_of {
            if ppid == current && seen_pids.insert(pid) {
                queue.push_back(pid);
                if let Some(&group) = group_of.get(&pid)
                    && is_safe_owned_group(group)
                    && !groups.contains(&group)
                {
                    groups.push(group);
                }
            }
        }
    }
    groups
}

fn merge_group_cleanup(target: &mut GroupCleanupReport, extra: GroupCleanupReport) {
    target.confirmed = target.confirmed && extra.confirmed;
    target.group_verified = target.group_verified || extra.group_verified;
    target.term_sent |= extra.term_sent;
    target.kill_sent |= extra.kill_sent;
    target.remaining_pids.extend(extra.remaining_pids);
    target.notes.extend(extra.notes);
}

pub(crate) async fn cleanup_owned_group(pgid: u32, grace: Duration) -> GroupCleanupReport {
    #[cfg(unix)]
    {
        tokio::task::spawn_blocking(move || cleanup_group_blocking(pgid, grace))
            .await
            .unwrap_or_else(|error| GroupCleanupReport {
                pgid,
                notes: vec![format!("group cleanup task failed: {error}")],
                ..Default::default()
            })
    }
    #[cfg(not(unix))]
    {
        let _ = (pgid, grace);
        GroupCleanupReport {
            pgid,
            group_verified: false,
            confirmed: true,
            notes: vec!["process group verification is only supported on Unix".to_string()],
            ..Default::default()
        }
    }
}

#[derive(Debug)]
pub(crate) struct StreamBuffer {
    head: Vec<u8>,
    tail: VecDeque<u8>,
    head_limit: usize,
    tail_limit: usize,
    pub total_bytes: u64,
}

impl StreamBuffer {
    pub(crate) fn new(head_limit: usize, tail_limit: usize) -> Self {
        Self {
            head: Vec::new(),
            tail: VecDeque::new(),
            head_limit,
            tail_limit,
            total_bytes: 0,
        }
    }

    fn push(&mut self, bytes: &[u8]) {
        self.total_bytes += bytes.len() as u64;
        if self.head.len() < self.head_limit {
            let keep = (self.head_limit - self.head.len()).min(bytes.len());
            self.head.extend_from_slice(&bytes[..keep]);
        }
        for &byte in bytes {
            self.tail.push_back(byte);
            while self.tail.len() > self.tail_limit {
                self.tail.pop_front();
            }
        }
    }

    pub(crate) fn truncated(&self) -> bool {
        self.total_bytes > self.head_limit as u64
    }

    /// Bounded head plus rolling tail separated by a newline so a cut line
    /// cannot merge into a forged summary line. Summary lines near the end of a
    /// large output are therefore still present for parsing.
    pub(crate) fn parse_bytes(&self) -> Vec<u8> {
        if !self.truncated() {
            return self.head.clone();
        }
        let mut out = Vec::with_capacity(self.head.len() + self.tail.len() + 1);
        out.extend_from_slice(&self.head);
        out.push(b'\n');
        out.extend(self.tail.iter().copied());
        out
    }

    pub(crate) fn tail_vec(&self) -> Vec<u8> {
        self.tail.iter().copied().collect()
    }

    pub(crate) fn full_bounded_bytes(&self) -> Vec<u8> {
        self.parse_bytes()
    }
}

async fn read_stream<R: AsyncRead + Unpin>(mut reader: R, buffer: Arc<Mutex<StreamBuffer>>) {
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                let mut guard = buffer.lock().unwrap_or_else(|p| p.into_inner());
                guard.push(&chunk[..read]);
            }
        }
    }
}

pub(crate) struct ShortJobConfig {
    pub timeout: Duration,
    pub head_limit: usize,
    pub tail_limit: usize,
    pub group_grace: Duration,
}

pub(crate) struct ShortJobResult {
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub wait_error: Option<String>,
    pub stdout: StreamSnapshot,
    pub stderr: StreamSnapshot,
    pub cleanup: GroupCleanupReport,
}

pub(crate) struct StreamSnapshot {
    pub parse_bytes: Vec<u8>,
    pub tail: Vec<u8>,
    pub saved: Vec<u8>,
    pub truncated: bool,
}

struct LeaderGuard<'a> {
    child: &'a mut Child,
    pgid: u32,
    armed: bool,
}

impl Drop for LeaderGuard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        #[cfg(unix)]
        {
            signal_owned_group(self.pgid, libc::SIGKILL);
        }
        let _ = self.child.start_kill();
    }
}

async fn join_or_abort(task: tokio::task::JoinHandle<()>, budget: Duration) {
    let mut task = task;
    if tokio::time::timeout(budget, &mut task).await.is_err() {
        task.abort();
        let _ = task.await;
    }
}

/// Spawn and supervise one owned short job. The supervisor task owns `child`
/// and pipe readers even when the caller drops the returned future.
pub(crate) async fn run_owned_child(
    mut command: Command,
    config: ShortJobConfig,
) -> Result<ShortJobResult, String> {
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command
        .spawn()
        .map_err(|error| format!("cannot start test process: {error}"))?;
    let pgid = child.id().unwrap_or(0);
    let stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| "child stdout pipe was not captured".to_string())?;
    let stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| "child stderr pipe was not captured".to_string())?;

    let stdout_buf = Arc::new(Mutex::new(StreamBuffer::new(
        config.head_limit,
        config.tail_limit,
    )));
    let stderr_buf = Arc::new(Mutex::new(StreamBuffer::new(
        config.head_limit,
        config.tail_limit,
    )));
    let out_buf_clone = stdout_buf.clone();
    let err_buf_clone = stderr_buf.clone();

    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let mut guard = LeaderGuard {
            child: &mut child,
            pgid,
            armed: true,
        };
        let stdout_task =
            tokio::spawn(async move { read_stream(stdout_pipe, out_buf_clone).await });
        let stderr_task =
            tokio::spawn(async move { read_stream(stderr_pipe, err_buf_clone).await });
        let deadline = tokio::time::Instant::now() + config.timeout;

        let mut timed_out = false;
        let mut wait_error = None;
        let mut extra_groups: Vec<u32> = Vec::new();
        let exit_status = match tokio::time::timeout_at(deadline, guard.child.wait()).await {
            Ok(Ok(status)) => Some(status),
            Ok(Err(error)) => {
                wait_error = Some(error.to_string());
                #[cfg(unix)]
                {
                    extra_groups = descendant_groups_snapshot(pgid);
                }
                None
            }
            Err(_) => {
                timed_out = true;
                // Snapshot descendants (and any process groups they created,
                // such as mini.test child Neovims) while leader is still alive.
                #[cfg(unix)]
                {
                    extra_groups = descendant_groups_snapshot(pgid);
                }
                #[cfg(unix)]
                {
                    for &group in &extra_groups {
                        signal_owned_group(group, libc::SIGKILL);
                    }
                }
                let _ = guard.child.start_kill();
                match tokio::time::timeout(Duration::from_secs(5), guard.child.wait()).await {
                    Ok(Ok(status)) => Some(status),
                    Ok(Err(error)) => {
                        wait_error = Some(format!("wait after timeout failed: {error}"));
                        None
                    }
                    Err(_) => {
                        wait_error = Some("child did not exit after SIGKILL".to_string());
                        None
                    }
                }
            }
        };
        // Leader handle has been reaped above; never signal the old leader PID
        // individually from here on. Additional captured process groups are
        // cleaned as whole groups only.
        guard.armed = false;
        drop(guard);

        #[cfg(unix)]
        for &group in &extra_groups {
            signal_owned_group(group, libc::SIGKILL);
        }
        let mut cleanup = cleanup_owned_group(pgid, config.group_grace).await;
        for group in extra_groups {
            if group == pgid {
                continue;
            }
            let extra = cleanup_owned_group(group, config.group_grace).await;
            merge_group_cleanup(&mut cleanup, extra);
        }
        let pipes_budget = if timed_out || cleanup.confirmed {
            Duration::from_secs(2)
        } else {
            Duration::from_millis(500)
        };
        tokio::join!(
            join_or_abort(stdout_task, pipes_budget),
            join_or_abort(stderr_task, pipes_budget),
        );

        let snapshot = |buf: &Arc<Mutex<StreamBuffer>>| {
            let guard = buf.lock().unwrap_or_else(|p| p.into_inner());
            StreamSnapshot {
                parse_bytes: guard.parse_bytes(),
                tail: guard.tail_vec(),
                saved: guard.full_bounded_bytes(),
                truncated: guard.truncated(),
            }
        };
        let result = ShortJobResult {
            exit_code: exit_status.and_then(|status| status.code()),
            timed_out,
            wait_error,
            stdout: snapshot(&stdout_buf),
            stderr: snapshot(&stderr_buf),
            cleanup,
        };
        let _ = tx.send(result);
    });

    rx.await
        .map_err(|_| "test process supervisor ended without delivering a result".to_string())
}

/// Synchronous group cleanup for Drop and startup-abort paths where async
/// awaiting is unavailable. Also runs on non-Unix as a conservative fallback.
pub(crate) fn cleanup_owned_group_sync(pgid: u32, grace: Duration) -> GroupCleanupReport {
    #[cfg(unix)]
    {
        cleanup_group_blocking(pgid, grace)
    }
    #[cfg(not(unix))]
    {
        let _ = grace;
        GroupCleanupReport {
            pgid,
            group_verified: false,
            confirmed: true,
            notes: Vec::new(),
        }
    }
}
