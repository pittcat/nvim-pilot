//! Lightweight lifecycle/stress checks for the UI/terminal release gates
//! (T090/T095/T096 model-level coverage and a short PTY create/observe/destroy
//! cycle). Full S1-S8 thresholds belong to dedicated long-running runners.

use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

mod common;

const BIN: &str = env!("CARGO_BIN_EXE_nvim-pilot");

struct Session {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    next_id: u64,
}

impl Session {
    async fn start() -> Result<Self, Box<dyn std::error::Error>> {
        let mut child = tokio::process::Command::new(BIN)
            .args(["--connect", "manual"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut lines = BufReader::new(stdout).lines();
        let init = serde_json::json!({
            "jsonrpc":"2.0","id":0,"method":"initialize",
            "params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"stress","version":"1"}}
        });
        stdin.write_all(format!("{init}\n").as_bytes()).await?;
        stdin
            .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
            .await?;
        stdin.flush().await?;
        loop {
            let line = tokio::time::timeout(Duration::from_secs(10), lines.next_line())
                .await??
                .expect("line");
            let value: serde_json::Value = serde_json::from_str(&line)?;
            if value.get("id") == Some(&serde_json::json!(0)) {
                break;
            }
        }
        Ok(Self {
            child,
            stdin,
            lines,
            next_id: 1,
        })
    }

    async fn call(
        &mut self,
        name: &str,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
        let id = self.next_id;
        self.next_id += 1;
        let request = serde_json::json!({
            "jsonrpc":"2.0","id":id,"method":"tools/call",
            "params":{"name":name,"arguments":arguments}
        });
        self.stdin
            .write_all(format!("{}\n", request).as_bytes())
            .await?;
        self.stdin.flush().await?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            let line = tokio::time::timeout(remaining, self.lines.next_line())
                .await??
                .expect("line");
            let value: serde_json::Value = serde_json::from_str(&line)?;
            if value.get("id") != Some(&serde_json::json!(id)) {
                continue;
            }
            if let Some(error) = value.get("error") {
                return Err(format!("tool error: {error}").into());
            }
            let text = value
                .pointer("/result/content/0/text")
                .and_then(|text| text.as_str())
                .unwrap_or("");
            return Ok(serde_json::from_str(text).unwrap_or(serde_json::json!({"text": text})));
        }
    }

    async fn close(mut self) {
        drop(self.stdin);
        let _ = tokio::time::timeout(Duration::from_secs(5), self.child.kill()).await;
        let _ = self.child.wait().await;
    }
}

#[tokio::test]
async fn t095_persistent_cycles_create_observe_refusal_destroy_without_residue()
-> Result<(), Box<dyn std::error::Error>> {
    let mut session = Session::start().await?;
    let mut private_dirs_before = count_private_dirs();
    for round in 0..3 {
        let created = session
            .call(
                "debug_sandbox",
                serde_json::json!({"action":"create","mode":"clean","ui_backend":"persistent","cols":40,"rows":12}),
            )
            .await?;
        assert_eq!(created["data"]["status"], serde_json::json!("ready"));
        let id = created["data"]["experiment_id"]
            .as_str()
            .unwrap()
            .to_string();
        let pid = created["data"]["pid"].as_u64().unwrap() as u32;
        let refused = session
            .call(
                "debug_sandbox",
                serde_json::json!({"action":"observe_terminal","experiment_id":id}),
            )
            .await
            .expect_err("native persistent backend must not declare terminal observation");
        assert!(
            refused.to_string().contains("unsupported_capability"),
            "{refused}"
        );
        let destroyed = session
            .call(
                "debug_sandbox",
                serde_json::json!({"action":"destroy","experiment_id":id}),
            )
            .await?;
        assert_eq!(destroyed["data"]["status"], serde_json::json!("closed"));
        assert_eq!(
            destroyed["data"]["cleanup"]["process_reaped"],
            serde_json::json!(true)
        );
        assert_eq!(
            destroyed["data"]["cleanup"]["directory_removed"],
            serde_json::json!(true)
        );
        assert!(!process_exists(pid), "round {round} left pid {pid}");
        let after = count_private_dirs();
        assert!(
            after <= private_dirs_before,
            "round {round} left a private directory: before {private_dirs_before}, after {after}"
        );
        private_dirs_before = after;
    }
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn t090_sessions_are_isolated_for_unknown_handles_and_images()
-> Result<(), Box<dyn std::error::Error>> {
    let mut first = Session::start().await?;
    let mut second = Session::start().await?;
    let a = first
        .call(
            "debug_ui",
            serde_json::json!({
                "action":"observe",
                "handle_id":"ui-does-not-exist"
            }),
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(
        a.contains("unknown_authorization_handle") || a.contains("unknown"),
        "{a}"
    );
    let b = second
        .call(
            "debug_sandbox",
            serde_json::json!({"action":"read_image","image_id":"img-0001"}),
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(
        b.contains("image_not_found") || b.contains("unknown"),
        "{b}"
    );
    first.close().await;
    second.close().await;
    Ok(())
}

#[tokio::test]
async fn resource_stress_twenty_create_destroy_rounds_restore_baseline()
-> Result<(), Box<dyn std::error::Error>> {
    let mut client = common::McpSession::start().await?;
    let dirs_before = count_private_dirs();
    let mut pids = Vec::new();
    for _round in 0..20 {
        let created = client
            .call(
                "debug_sandbox",
                serde_json::json!({
                    "action": "create",
                    "mode": "clean",
                    "ui_backend": "persistent",
                    "cols": 40,
                    "rows": 12
                }),
            )
            .await?;
        let id = created["data"]["experiment_id"]
            .as_str()
            .unwrap()
            .to_string();
        pids.push(created["data"]["pid"].as_u64().unwrap() as u32);
        let destroyed = client
            .call(
                "debug_sandbox",
                serde_json::json!({"action": "destroy", "experiment_id": id}),
            )
            .await?;
        assert_eq!(destroyed["data"]["status"], serde_json::json!("closed"));
        assert_eq!(
            destroyed["data"]["cleanup"]["process_reaped"],
            serde_json::json!(true)
        );
        assert_eq!(
            destroyed["data"]["cleanup"]["directory_removed"],
            serde_json::json!(true)
        );
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let alive = pids
            .iter()
            .copied()
            .filter(|pid| process_exists(*pid))
            .count();
        let dirs = count_private_dirs();
        if alive == 0 && dirs <= dirs_before {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            panic!("leftover processes={alive}, private dirs before={dirs_before} after={dirs}");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let listed = client
        .call("debug_sandbox", serde_json::json!({"action": "list"}))
        .await?;
    assert!(
        listed["data"]["experiments"]
            .as_array()
            .map(|items| items.is_empty())
            .unwrap_or(false),
        "experiments remained registered: {listed}"
    );
    client.close().await;
    Ok(())
}

#[tokio::test]
async fn a9_missing_agent_tty_reports_blocked_without_residue()
-> Result<(), Box<dyn std::error::Error>> {
    let dirs_before = count_private_dirs();
    let mut client = common::McpSession::start_with_env(&[(
        "NVIM_PILOT_AGENT_TTY_BIN",
        "/nonexistent/nvim-pilot-no-agent-tty",
    )])
    .await?;
    let error = client
        .call_raw(
            "debug_sandbox",
            serde_json::json!({
                "action": "create",
                "mode": "clean",
                "ui_backend": "agent_tty",
                "cols": 40,
                "rows": 12,
                "confirm_trusted": true,
                "trust_digest": "0000000000000000000000000000000000000000000000000000000000000000"
            }),
        )
        .await
        .expect_err("missing agent-tty must fail");
    assert!(
        error.to_ascii_lowercase().contains("agent_tty")
            || error.to_ascii_lowercase().contains("agent-tty"),
        "unexpected missing agent-tty error: {error}"
    );
    let listed = client
        .call("debug_sandbox", serde_json::json!({"action": "list"}))
        .await?;
    assert!(
        listed["data"]["experiments"]
            .as_array()
            .map(|items| items.is_empty())
            .unwrap_or(false),
        "failed agent_tty create registered an experiment: {listed}"
    );
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if count_private_dirs() <= dirs_before {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            panic!(
                "missing agent-tty left private directories: before={dirs_before} after={}",
                count_private_dirs()
            );
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    client.close().await;
    Ok(())
}

fn count_private_dirs() -> usize {
    let temp = std::env::temp_dir();
    let mut count = 0;
    let Ok(entries) = std::fs::read_dir(&temp) else {
        return 0;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("nvim-pilot-sbx-") && entry.path().is_dir() {
            if let Ok(children) = std::fs::read_dir(entry.path()) {
                count += children
                    .flatten()
                    .filter(|child| {
                        let name = child.file_name().to_string_lossy().to_string();
                        name.starts_with("nvim-pilot-dbg-")
                            && !name.starts_with("nvim-pilot-dbg-test-")
                    })
                    .count();
            }
        } else if name.starts_with("nvim-pilot-dbg-") && !name.starts_with("nvim-pilot-dbg-test-") {
            count += 1;
        }
    }
    count
}

fn process_exists(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}
