use std::time::Duration;

use crate::neovim::NeovimClientTrait;
use crate::neovim::NeovimError;

/// Where an identity was observed. Only local scopes trust the reported PID;
/// a remote TCP PID is never merged with a local PID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentityScope {
    Local,
    Remote,
}

/// A read-only snapshot of who an instance is, collected over a live channel.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InstanceIdentity {
    pub scope: IdentityScope,
    /// PID reported by `vim.fn.getpid()`. Only trustworthy for local sockets.
    pub pid: Option<u64>,
    /// Working directory reported by the instance.
    pub cwd: Option<String>,
    /// `vim.v.servername`.
    pub servername: Option<String>,
    /// Neovim version string.
    pub version: Option<String>,
}

impl InstanceIdentity {
    /// Whether two identities describe the same physical instance.
    ///
    /// Two local scopes compare PIDs; everything else compares server names
    /// (and never merges across scopes).
    pub fn is_same_instance(&self, other: &InstanceIdentity) -> bool {
        if self.scope != other.scope {
            return false;
        }
        match (self.pid, other.pid) {
            (Some(a), Some(b)) if self.scope == IdentityScope::Local => a == b,
            _ => self
                .servername
                .as_ref()
                .zip(other.servername.as_ref())
                .is_some_and(|(a, b)| a == b),
        }
    }
}

/// Collect identity information from a live instance using a read-only probe.
///
/// The Lua only reads (`getpid`, `getcwd`, `v:servername`, `vim.version`);
/// it never loads plugins, registers tools, or mutates state.
pub async fn probe_identity(
    client: &dyn NeovimClientTrait,
    scope: IdentityScope,
    timeout: Duration,
) -> Result<InstanceIdentity, NeovimError> {
    let lua = r#"
        return vim.json.encode({
            pid = vim.fn.getpid(),
            cwd = vim.fn.getcwd(),
            servername = vim.v.servername,
            version = tostring(vim.version().major) .. "."
                .. tostring(vim.version().minor) .. "."
                .. tostring(vim.version().patch),
        })
    "#;

    let value = client.execute_lua_bounded(lua, Vec::new(), timeout).await?;
    let raw = value
        .as_str()
        .ok_or_else(|| NeovimError::Api("Invalid identity probe format".to_string()))?;
    let parsed: ProbeResult = serde_json::from_str(raw)
        .map_err(|e| NeovimError::Api(format!("Failed to parse identity probe: {e}")))?;

    Ok(InstanceIdentity {
        scope,
        pid: parsed.pid,
        cwd: parsed.cwd,
        servername: parsed.servername,
        version: parsed.version,
    })
}

#[derive(Debug, serde::Deserialize)]
struct ProbeResult {
    pid: Option<u64>,
    cwd: Option<String>,
    servername: Option<String>,
    version: Option<String>,
}

/// Local-only process liveness and start-time fingerprint used to detect
/// confirmed process exit or PID reuse. Never interpreted for remote targets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalProcessEvidence {
    pub pid_alive: bool,
    pub start_marker: Option<String>,
}

/// Probe local process state without sending any signal (signal 0 check).
pub fn probe_local_process(pid: u64) -> LocalProcessEvidence {
    #[cfg(unix)]
    {
        if pid == 0 || pid > i32::MAX as u64 {
            return LocalProcessEvidence {
                pid_alive: false,
                start_marker: None,
            };
        }
        let sig_ok = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0;
        let exists = if sig_ok {
            true
        } else {
            std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
        };
        if !exists {
            return LocalProcessEvidence {
                pid_alive: false,
                start_marker: None,
            };
        }

        #[cfg(target_os = "linux")]
        {
            if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat"))
                && let Some(close) = stat.rfind(')')
            {
                let fields: Vec<&str> = stat[close + 1..].split_whitespace().collect();
                // fields[0] is field 3 (state); fields[19] is field 22 (starttime).
                let state = fields.first().copied().unwrap_or("");
                let alive = !matches!(state, "Z" | "X");
                return LocalProcessEvidence {
                    pid_alive: alive,
                    start_marker: fields.get(19).map(|start| format!("proc-start:{start}")),
                };
            }
        }

        let mut cmd = std::process::Command::new("ps");
        cmd.args(["-o", "lstart=,stat=", "-p", &pid.to_string()]);
        cmd.env("LC_ALL", "C");
        if let Ok(output) = cmd.output()
            && output.status.success()
        {
            let text = String::from_utf8_lossy(&output.stdout);
            let line = text.lines().next().unwrap_or("").trim_end();
            if line.len() >= 24 {
                let marker = line[..24].to_string();
                let stat = line[24..].split_whitespace().next().unwrap_or("");
                let alive = !stat.starts_with('Z') && !stat.starts_with('X');
                return LocalProcessEvidence {
                    pid_alive: alive,
                    start_marker: Some(format!("ps-start:{marker}")),
                };
            }
        }

        LocalProcessEvidence {
            pid_alive: true,
            start_marker: None,
        }
    }

    #[cfg(not(unix))]
    {
        let _ = pid;
        LocalProcessEvidence {
            pid_alive: true,
            start_marker: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_instance_compares_local_pids() {
        let a = InstanceIdentity {
            scope: IdentityScope::Local,
            pid: Some(42),
            cwd: Some("/x".to_string()),
            servername: None,
            version: None,
        };
        let b = InstanceIdentity {
            scope: IdentityScope::Local,
            pid: Some(42),
            cwd: Some("/y".to_string()),
            servername: None,
            version: None,
        };
        let c = InstanceIdentity {
            scope: IdentityScope::Local,
            pid: Some(43),
            cwd: Some("/x".to_string()),
            servername: None,
            version: None,
        };
        assert!(a.is_same_instance(&b));
        assert!(!a.is_same_instance(&c));
    }

    #[test]
    fn same_instance_never_merges_across_scopes() {
        let local = InstanceIdentity {
            scope: IdentityScope::Local,
            pid: Some(42),
            cwd: None,
            servername: Some("sock".to_string()),
            version: None,
        };
        let remote = InstanceIdentity {
            scope: IdentityScope::Remote,
            pid: Some(42),
            cwd: None,
            servername: Some("sock".to_string()),
            version: None,
        };
        assert!(!local.is_same_instance(&remote));
    }

    #[cfg(unix)]
    #[test]
    fn local_process_probe_distinguishes_live_and_reaped_process() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .expect("spawn sleep");
        let pid = u64::from(child.id());
        let live = probe_local_process(pid);
        assert!(live.pid_alive);
        assert!(live.start_marker.is_some());
        child.kill().expect("kill");
        child.wait().expect("reap");
        let dead = probe_local_process(pid);
        assert!(!dead.pid_alive);
    }

    #[test]
    fn same_instance_falls_back_to_servername_for_remote() {
        let a = InstanceIdentity {
            scope: IdentityScope::Remote,
            pid: Some(7),
            cwd: None,
            servername: Some("A".to_string()),
            version: None,
        };
        let b = InstanceIdentity {
            scope: IdentityScope::Remote,
            pid: Some(8),
            cwd: None,
            servername: Some("A".to_string()),
            version: None,
        };
        let c = InstanceIdentity {
            scope: IdentityScope::Remote,
            pid: Some(7),
            cwd: None,
            servername: Some("B".to_string()),
            version: None,
        };
        assert!(a.is_same_instance(&b));
        assert!(!a.is_same_instance(&c));
    }
}
