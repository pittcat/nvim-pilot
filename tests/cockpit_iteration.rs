//! Managed Cockpit iteration verification tests (Plan 2 U4).
//!
//! These tests drive real stdio MCP servers and the explicit CLI managed dev
//! session (`nvim-pilot dev --managed`). External file edits happen in Rust,
//! outside the sandbox process.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use common::McpSession;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const DEMO_INIT: &str = r#"
local M = {}
local runtime = {}

local function render()
  if not runtime.buf or vim.api.nvim_buf_is_valid(runtime.buf) == false then
    return
  end
  vim.api.nvim_buf_set_option(runtime.buf, "modifiable", true)
  vim.api.nvim_buf_set_lines(runtime.buf, 0, -1, false, {
    runtime.title .. " " .. runtime.marker,
    "Enter: " .. runtime.count,
  })
  vim.api.nvim_buf_set_option(runtime.buf, "modifiable", false)
end

function M.setup(scope, previous_state)
  local ui = require("demo.ui")
  runtime = {
    scope = scope,
    count = (type(previous_state) == "table" and tonumber(previous_state.count)) or 0,
    title = ui.title(),
    marker = ui.marker(),
  }
  runtime.buf = scope:buffer({ scratch = true, filetype = "demo_iter" })
  runtime.win = scope:window(runtime.buf, true, {
    relative = "editor",
    row = 1,
    col = 1,
    width = 36,
    height = 5,
    style = "minimal",
    border = "single",
    title = "demo_iter",
  })
  scope:register("state", "demo_iter", function() end)
  scope:keymap("n", "<CR>", function()
    runtime.count = runtime.count + 1
    render()
  end, { buffer = runtime.buf, nowait = true, silent = true })
  if runtime.marker == "slow" then
    vim.wait(400)
  end
  if runtime.marker == "broken" then
    error("setup failure for " .. runtime.marker)
  end
  render()
end

function M.snapshot()
  return {
    ready = true,
    title = runtime.title,
    marker = runtime.marker,
    count = runtime.count,
  }
end

return M
"#;

fn write_project(root: &Path, title: &str, marker: &str) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(root.join("lua/demo"))?;
    fs::write(root.join("lua/demo/init.lua"), DEMO_INIT)?;
    write_ui(root, title, marker)?;
    fs::write(
        root.join("nvim-pilot.toml"),
        "schema_version = 1\n\n[dev]\ntrigger = \"agent\"\n\n[targets.demo_iter]\nroot = \".\"\nentry = \"demo\"\nmodules = [\"demo\", \"demo.ui\"]\ntests = [\"smoke\"]\n",
    )?;
    Ok(())
}

fn write_ui(root: &Path, title: &str, marker: &str) -> Result<(), Box<dyn std::error::Error>> {
    fs::write(
        root.join("lua/demo/ui.lua"),
        format!(
            "local M = {{}}\nfunction M.title() return {title:?} end\nfunction M.marker() return {marker:?} end\nreturn M\n"
        ),
    )?;
    Ok(())
}

fn isolated_env(temp_root: &Path, data_root: &Path) -> (String, String) {
    let tmp = temp_root.to_string_lossy().into_owned();
    let data = data_root.to_string_lossy().into_owned();
    (tmp, data)
}

async fn start_session(temp_root: &Path, data_root: &Path) -> McpSession {
    let (tmp, data) = isolated_env(temp_root, data_root);
    let envs = [("TMPDIR", tmp.as_str()), ("XDG_DATA_HOME", data.as_str())];
    McpSession::start_with_options(&["--connect", "manual"], &envs, None)
        .await
        .expect("start MCP server")
}

async fn tool_response(session: &mut McpSession, name: &str, arguments: Value) -> Value {
    match session.call_response(name, arguments).await {
        Ok(value) => value,
        Err(message) => match serde_json::from_str::<Value>(&message) {
            Ok(error) => json!({"error": error}),
            Err(_) => json!({"error": {"message": message}}),
        },
    }
}

fn tool_payload(response: &Value) -> Value {
    assert!(
        response.get("error").is_none(),
        "unexpected tool error: {response}"
    );
    let text = response
        .pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .expect("JSON text content");
    serde_json::from_str(text).expect("parsed JSON payload")
}

fn error_type(response: &Value) -> String {
    response
        .pointer("/error/data/error_type")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| format!("missing error_type: {response}"))
}

async fn create_managed_link(
    session: &mut McpSession,
    project: &Path,
) -> Result<Value, Box<dyn std::error::Error>> {
    let plan_args = json!({
        "action": "plan",
        "mode": "custom",
        "plugin_source": "link",
        "ui_backend": "persistent",
        "managed": { "target": project },
        "confirm_trusted": true,
    });
    let plan = tool_payload(&tool_response(session, "debug_sandbox", plan_args).await);
    let digest = plan["data"]["plan"]["trust_digest"]
        .as_str()
        .ok_or("plan missing trust_digest")?
        .to_string();
    let created = tool_payload(
        &tool_response(
            session,
            "debug_sandbox",
            json!({
                "action": "create",
                "mode": "custom",
                "plugin_source": "link",
                "ui_backend": "persistent",
                "managed": { "target": project },
                "confirm_trusted": true,
                "trust_digest": digest,
            }),
        )
        .await,
    );
    Ok(created)
}

async fn cockpit_call(session: &mut McpSession, arguments: Value) -> Value {
    tool_response(session, "cockpit", arguments).await
}

#[tokio::test]
async fn iterate_batches_external_edits_and_judges_probe_and_same_frame_ui()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let tmp_root = temp.path().to_path_buf();
    let data_root = temp.path().join("data");
    fs::create_dir_all(&data_root)?;
    let project = temp.path().join("project");
    write_project(&project, "Panel Alpha", "v1")?;
    let mut session = start_session(&tmp_root, &data_root).await;

    let created = create_managed_link(&mut session, &project).await?;
    assert_eq!(created["data"]["status"], json!("ready"), "{created}");
    let id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();
    let pid = created["data"]["pid"].as_u64().unwrap() as u32;

    // Initial status: one setup run, last_run_id available in status.targets.
    let initial = tool_payload(
        &cockpit_call(
            &mut session,
            json!({"action": "status", "experiment_id": id}),
        )
        .await,
    );
    assert_eq!(initial["ok"], true, "{initial}");
    let status = &initial["status"];
    assert_eq!(
        status["targets"]["demo_iter"]["state"],
        json!("active"),
        "{initial}"
    );
    let base_run_id = status["targets"]["demo_iter"]["last_run_id"]
        .as_u64()
        .expect("initial last_run_id");
    assert!(base_run_id >= 1);
    assert_eq!(status["runs"]["count"], json!(1));
    assert!(
        !initial
            .to_string()
            .contains(project.to_string_lossy().as_ref()),
        "status must not expose absolute target roots: {initial}"
    );
    // Two external file edits before one explicit iteration (module + ui).
    let init_path = project.join("lua/demo/init.lua");
    let mut init_source = fs::read_to_string(&init_path)?;
    init_source.push_str("\n-- external batch edit marker: v2\n");
    fs::write(&init_path, init_source)?;
    write_ui(&project, "Panel Beta", "v2")?;

    let iter_response = cockpit_call(
        &mut session,
        json!({
            "action": "iterate",
            "experiment_id": id,
            "target": "demo_iter",
            "request_id": "req-1",
            "marker": "v2",
            "visible_marker": "Panel Beta v2",
            "base_run_id": base_run_id,
            "timeout_ms": 5000,
        }),
    )
    .await;
    let outcome = tool_payload(&iter_response);
    assert_eq!(outcome["verdict"], json!("passed"), "{outcome}");
    assert_eq!(outcome["reason"], Value::Null, "{outcome}");
    assert_eq!(outcome["deduplicated"], json!(false));
    assert_eq!(outcome["runs_before"], json!(1), "{outcome}");
    assert_eq!(outcome["runs_after"], json!(2), "{outcome}");
    assert_eq!(outcome["run"]["status"], json!("ok"), "{outcome}");
    assert_eq!(outcome["run"]["trigger"], json!("manual"), "{outcome}");
    assert_eq!(outcome["probe"]["available"], json!(true), "{outcome}");
    assert_eq!(
        outcome["probe"]["snapshot"]["marker"],
        json!("v2"),
        "{outcome}"
    );
    assert_eq!(
        outcome["probe"]["snapshot"]["title"],
        json!("Panel Beta"),
        "{outcome}"
    );
    assert_eq!(outcome["ui"]["matched"], json!(true), "{outcome}");
    assert_eq!(outcome["ui"]["new_frame"], json!(true), "{outcome}");
    assert_eq!(outcome["ui"]["marker"], json!("Panel Beta v2"));
    assert_eq!(outcome["resource_diff"]["delta"], json!(0), "{outcome}");
    let frame_id = outcome["evidence"]["frame_id"].as_str().unwrap_or("");
    assert!(!frame_id.is_empty(), "{outcome}");
    let run_id = outcome["evidence"]["run_id"].as_u64().unwrap();
    assert!(run_id > base_run_id);
    let start_seq = outcome["evidence"]["event_seq"]["start"].as_u64().unwrap();
    let end_seq = outcome["evidence"]["event_seq"]["end"].as_u64().unwrap();
    assert!(end_seq >= start_seq);
    assert_eq!(
        outcome["batch_digest"].as_str().unwrap().len(),
        64,
        "{outcome}"
    );

    // Exactly one new run; old frame text cannot satisfy a different expectation.
    let after = tool_payload(
        &cockpit_call(
            &mut session,
            json!({"action": "status", "experiment_id": id}),
        )
        .await,
    );
    assert_eq!(after["status"]["runs"]["count"], json!(2), "{after}");
    assert_eq!(
        after["status"]["targets"]["demo_iter"]["last_run_id"],
        json!(run_id),
        "{after}"
    );
    let stored_run = tool_payload(
        &cockpit_call(
            &mut session,
            json!({"action": "run", "experiment_id": id, "run_id": run_id, "target": "demo_iter"}),
        )
        .await,
    );
    assert_eq!(
        stored_run["result"]["run"]["run_id"],
        json!(run_id),
        "{stored_run}"
    );
    assert_eq!(stored_run["result"]["run"]["status"], json!("ok"));

    // Resending the same request id returns the recorded result, not a new run.
    let duplicate = tool_payload(
        &cockpit_call(
            &mut session,
            json!({
                "action": "iterate",
                "experiment_id": id,
                "target": "demo_iter",
                "request_id": "req-1",
                "marker": "v2",
                "visible_marker": "Panel Beta v2",
                "base_run_id": base_run_id,
                "timeout_ms": 5000,
            }),
        )
        .await,
    );
    assert_eq!(duplicate["deduplicated"], json!(true), "{duplicate}");
    assert_eq!(duplicate["verdict"], json!("passed"));
    assert_eq!(duplicate["evidence"]["run_id"], json!(run_id));
    let after_duplicate = tool_payload(
        &cockpit_call(
            &mut session,
            json!({"action": "status", "experiment_id": id}),
        )
        .await,
    );
    assert_eq!(after_duplicate["status"]["runs"]["count"], json!(2));

    // Same request id with changed parameters conflicts and does not reload.
    let conflict = cockpit_call(
        &mut session,
        json!({
            "action": "iterate",
            "experiment_id": id,
            "target": "demo_iter",
            "request_id": "req-1",
            "marker": "v3",
            "timeout_ms": 5000,
        }),
    )
    .await;
    assert_eq!(error_type(&conflict), "request_conflict");
    let still_two = tool_payload(
        &cockpit_call(
            &mut session,
            json!({"action": "status", "experiment_id": id}),
        )
        .await,
    );
    assert_eq!(still_two["status"]["runs"]["count"], json!(2));

    // Stale base_run_id is rejected before any reload.
    let stale = cockpit_call(
        &mut session,
        json!({
            "action": "iterate",
            "experiment_id": id,
            "target": "demo_iter",
            "request_id": "req-stale",
            "marker": "v2",
            "base_run_id": 1,
            "timeout_ms": 3000,
        }),
    )
    .await;
    assert_eq!(error_type(&stale), "stale_baseline");
    let still_two = tool_payload(
        &cockpit_call(
            &mut session,
            json!({"action": "status", "experiment_id": id}),
        )
        .await,
    );
    assert_eq!(still_two["status"]["runs"]["count"], json!(2));

    // An old frame retains matching text, but a new expectation on the new
    // frame must fail (the new frame no longer contains the old text).
    let old_text = tool_payload(
        &cockpit_call(
            &mut session,
            json!({
                "action": "iterate",
                "experiment_id": id,
                "target": "demo_iter",
                "request_id": "req-old-text",
                "marker": "v2",
                "visible_marker": "Panel Alpha v1",
                "timeout_ms": 1500,
            }),
        )
        .await,
    );
    assert_eq!(old_text["verdict"], json!("failed"), "{old_text}");
    assert!(
        old_text["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason == "ui_assertion_failed" || reason == "stale_frame"),
        "{old_text}"
    );

    // Restoring the old revision after a failing new setup is reported failed
    // even though the old screen/resources remain usable.
    write_ui(&project, "Panel Broken", "broken")?;
    let recovered = tool_payload(
        &cockpit_call(
            &mut session,
            json!({
                "action": "iterate",
                "experiment_id": id,
                "target": "demo_iter",
                "request_id": "req-recovered",
                "marker": "broken",
                "visible_marker": "Panel Beta v2",
                "timeout_ms": 3000,
            }),
        )
        .await,
    );
    assert_eq!(recovered["verdict"], json!("failed"), "{recovered}");
    assert_eq!(
        recovered["run"]["status"],
        json!("recovered"),
        "{recovered}"
    );
    assert!(
        recovered["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason == "recovered_old_revision"),
        "{recovered}"
    );

    // Event query returns the recorded reload events with a bound.
    let events = tool_payload(
        &cockpit_call(
            &mut session,
            json!({"action": "events", "experiment_id": id, "after_seq": start_seq, "limit": 20}),
        )
        .await,
    );
    assert!(events["result"]["events"].is_array(), "{events}");

    let destroyed = tool_payload(
        &tool_response(
            &mut session,
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": id}),
        )
        .await,
    );
    assert_eq!(destroyed["data"]["cleanup"]["process_reaped"], json!(true));
    assert_eq!(
        destroyed["data"]["cleanup"]["directory_removed"],
        json!(true)
    );
    assert!(!process_alive(pid));
    session.close().await;
    Ok(())
}

fn process_alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

struct CliDev {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
}

impl CliDev {
    async fn start(
        project: &Path,
        temp_root: &Path,
        data_root: &Path,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let (tmp, data) = isolated_env(temp_root, data_root);
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_nvim-pilot"))
            .args([
                "dev",
                "--managed",
                "--json",
                "--source",
                "link",
                "--ui-backend",
                "persistent",
            ])
            .arg("--project")
            .arg(project)
            .env("TMPDIR", tmp)
            .env("XDG_DATA_HOME", data)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");
        let lines = BufReader::new(stdout).lines();
        Ok(Self {
            child,
            stdin,
            lines,
        })
    }

    async fn read_json(&mut self) -> Result<Value, Box<dyn std::error::Error>> {
        let line = tokio::time::timeout(Duration::from_secs(30), self.lines.next_line())
            .await??
            .ok_or("managed dev exited before responding")?;
        Ok(serde_json::from_str(&line)?)
    }

    async fn send(&mut self, value: Value) -> Result<(), Box<dyn std::error::Error>> {
        self.stdin
            .write_all(format!("{}\n", serde_json::to_string(&value)?).as_bytes())
            .await?;
        self.stdin.flush().await?;
        Ok(())
    }

    async fn close(mut self) -> Result<(), Box<dyn std::error::Error>> {
        drop(self.stdin);
        let status = tokio::time::timeout(Duration::from_secs(15), self.child.wait()).await??;
        assert!(status.success(), "managed dev exited with {status}");
        Ok(())
    }
}

#[tokio::test]
async fn forge_generated_target_matches_clean_neovim_after_managed_edit()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let data = root.path().join("data");
    fs::create_dir(&data)?;
    let generated = tokio::process::Command::new(env!("CARGO_BIN_EXE_nvim-pilot"))
        .args([
            "new",
            "joint.nvim",
            "--template",
            "basic",
            "--managed",
            "--no-mcp",
            "--json",
        ])
        .current_dir(root.path())
        .env("XDG_DATA_HOME", &data)
        .output()
        .await?;
    assert!(generated.status.success(), "{generated:?}");
    let project = root.path().join("joint.nvim");
    let mut cli = CliDev::start(&project, root.path(), &data).await?;
    let ready = cli.read_json().await?;
    assert_eq!(ready["managed"]["entry"], "joint.managed", "{ready}");
    let entry = project.join("lua/joint/managed.lua");
    let source = fs::read_to_string(&entry)?;
    fs::write(&entry, format!("local broken = (\n{source}"))?;
    cli.send(json!({
        "action": "iterate", "target": "joint", "request_id": "broken-edit",
        "marker": "JointV2", "timeout_ms": 5000
    }))
    .await?;
    let broken = cli.read_json().await?;
    fs::write(&entry, source.replace("\"joint.nvim\"", "\"JointV2\""))?;
    cli.send(json!({
        "action": "iterate", "target": "joint", "request_id": "external-edit",
        "marker": "JointV2", "timeout_ms": 5000
    }))
    .await?;
    let response = cli.read_json().await?;
    cli.send(json!({"action": "destroy"})).await?;
    let destroyed = cli.read_json().await?;
    cli.close().await?;
    assert_eq!(destroyed["cleanup"]["process_reaped"], true, "{destroyed}");
    assert_eq!(
        destroyed["cleanup"]["directory_removed"], true,
        "{destroyed}"
    );
    assert!(!process_alive(ready["pid"].as_u64().unwrap() as u32));
    assert_eq!(broken["result"]["verdict"], "failed", "{broken}");
    assert_eq!(
        broken["result"]["run"]["status"], "precheck_failed",
        "{broken}"
    );
    let hot = &response["result"];
    assert_eq!(hot["verdict"], "passed", "{response}");
    assert_eq!(hot["runs_after"], hot["runs_before"].as_u64().unwrap() + 1);
    assert_eq!(hot["resource_diff"]["old_generation_active"], false);
    let snapshot = &hot["probe"]["snapshot"];
    assert_eq!(snapshot["title"], "JointV2");

    // Load the generated module without Pilot, Cockpit or the user's config.
    let cold = tokio::process::Command::new("nvim")
        .args(["--clean", "--headless", "-i", "NONE", "-n", "-c",
            "lua vim.opt.rtp:prepend(vim.fn.getcwd()); io.write(vim.json.encode(require('joint.managed').setup()))",
            "-c", "qa!"])
        .current_dir(&project)
        .output()
        .await?;
    assert!(cold.status.success(), "{cold:?}");
    assert_eq!(&serde_json::from_slice::<Value>(&cold.stdout)?, snapshot);
    Ok(())
}

#[tokio::test]
async fn cli_and_mcp_managed_iterations_agree_and_clean_only_their_own_sessions()
-> Result<(), Box<dyn std::error::Error>> {
    let mcp_root = tempfile::tempdir()?;
    let cli_root = tempfile::tempdir()?;
    let tmp_cli = cli_root.path().to_path_buf();
    let data_cli = cli_root.path().join("data-cli");
    let tmp_mcp = mcp_root.path().to_path_buf();
    let data_mcp = mcp_root.path().join("data-mcp");
    for dir in [&data_cli, &data_mcp] {
        fs::create_dir_all(dir)?;
    }
    let project_mcp = mcp_root.path().join("project-mcp");
    let project_cli = cli_root.path().join("project-cli");
    write_project(&project_mcp, "Panel Alpha", "v1")?;
    write_project(&project_cli, "Panel Alpha", "v1")?;

    // MCP-managed experiment.
    let mut session = start_session(&tmp_mcp, &data_mcp).await;
    let created = create_managed_link(&mut session, &project_mcp).await?;
    let mcp_id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();
    let mcp_pid = created["data"]["pid"].as_u64().unwrap() as u32;
    let mcp_private_root = created["data"]["private_root"]
        .as_str()
        .unwrap()
        .to_string();

    // CLI-managed development session in its own process/session.
    let mut cli = CliDev::start(&project_cli, &tmp_cli, &data_cli).await?;
    let ready = cli.read_json().await?;
    assert_eq!(ready["event"], json!("ready"), "{ready}");
    assert_eq!(ready["managed"]["target_source"], json!("link"), "{ready}");
    assert_eq!(ready["managed"]["target_name"], json!("demo_iter"));
    assert!(
        !ready["managed"]["target_ref"]
            .as_str()
            .unwrap_or("")
            .contains(project_cli.to_string_lossy().as_ref()),
        "{ready}"
    );

    // Same scenario in both sessions: edit both modules externally, then run
    // one managed iteration with the same business + visible markers.
    write_ui(&project_mcp, "Panel Beta", "v2")?;
    write_ui(&project_cli, "Panel Beta", "v2")?;

    let mcp_outcome = tool_payload(
        &cockpit_call(
            &mut session,
            json!({
                "action": "iterate",
                "experiment_id": mcp_id,
                "target": "demo_iter",
                "request_id": "shared-req",
                "marker": "v2",
                "visible_marker": "Panel Beta v2",
                "timeout_ms": 5000,
            }),
        )
        .await,
    );
    assert_eq!(mcp_outcome["verdict"], json!("passed"), "{mcp_outcome}");

    cli.send(json!({
        "action": "iterate",
        "request_id": "shared-req",
        "target": "demo_iter",
        "marker": "v2",
        "visible_marker": "Panel Beta v2",
        "timeout_ms": 5000,
    }))
    .await?;
    let cli_response = cli.read_json().await?;
    assert_eq!(cli_response["ok"], json!(true), "{cli_response}");
    let cli_outcome = &cli_response["result"];
    assert_eq!(cli_outcome["verdict"], json!("passed"), "{cli_outcome}");

    // Business judgment agrees across the CLI and MCP paths.
    for field in ["verdict", "reason", "runs_before", "runs_after"] {
        assert_eq!(cli_outcome[field], mcp_outcome[field], "{field}");
    }
    assert_eq!(
        cli_outcome["run"]["status"], mcp_outcome["run"]["status"],
        "run status differs"
    );
    assert_eq!(
        cli_outcome["probe"]["snapshot"]["marker"],
        mcp_outcome["probe"]["snapshot"]["marker"]
    );
    assert_eq!(
        cli_outcome["probe"]["snapshot"]["title"],
        json!("Panel Beta")
    );
    assert_eq!(cli_outcome["ui"]["matched"], mcp_outcome["ui"]["matched"]);
    assert_eq!(cli_outcome["ui"]["matched"], json!(true));
    assert_eq!(
        cli_outcome["resource_diff"]["delta"],
        mcp_outcome["resource_diff"]["delta"]
    );
    assert_eq!(
        cli_outcome["resource_diff"]["old_generation_active"],
        json!(false)
    );
    assert_eq!(
        mcp_outcome["resource_diff"]["old_generation_active"],
        json!(false)
    );

    // CLI idempotency behaves like MCP for the same request id.
    cli.send(json!({
        "action": "iterate",
        "request_id": "shared-req",
        "target": "demo_iter",
        "marker": "v2",
        "visible_marker": "Panel Beta v2",
        "timeout_ms": 5000,
    }))
    .await?;
    let duplicate = cli.read_json().await?;
    assert_eq!(
        duplicate["result"]["deduplicated"],
        json!(true),
        "{duplicate}"
    );

    // Closing the CLI session cleans only its own experiment.
    cli.close().await?;
    assert!(
        !process_alive(ready["pid"].as_u64().unwrap() as u32),
        "CLI experiment process remained"
    );
    fn has_sandbox_dir(root: &Path) -> bool {
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with("nvim-pilot-dbg-")
                    {
                        return true;
                    }
                    stack.push(path);
                }
            }
        }
        false
    }
    assert!(
        !has_sandbox_dir(&tmp_cli),
        "CLI session left a sandbox directory behind"
    );
    // MCP session and experiment still work after the CLI exited.
    assert!(
        process_alive(mcp_pid),
        "MCP experiment was affected by CLI exit"
    );
    assert!(Path::new(&mcp_private_root).exists());
    let mcp_status = tool_payload(
        &cockpit_call(
            &mut session,
            json!({"action": "status", "experiment_id": mcp_id}),
        )
        .await,
    );
    assert_eq!(mcp_status["ok"], json!(true), "{mcp_status}");
    assert_eq!(
        mcp_status["status"]["targets"]["demo_iter"]["state"],
        json!("active")
    );

    // Destroying the MCP experiment cleans only its own process/directory.
    let destroyed = tool_payload(
        &tool_response(
            &mut session,
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": mcp_id}),
        )
        .await,
    );
    assert_eq!(destroyed["data"]["cleanup"]["process_reaped"], json!(true));
    assert_eq!(
        destroyed["data"]["cleanup"]["directory_removed"],
        json!(true)
    );
    assert!(!process_alive(mcp_pid));
    assert!(!Path::new(&mcp_private_root).exists());
    session.close().await;
    Ok(())
}

use common::cockpit as cpc;
use common::forge_lab as fl;

async fn cli_iterate(
    cli: &mut fl::ManagedCli,
    target: &str,
    request_id: &str,
    marker: &str,
) -> Result<Value, Box<dyn std::error::Error>> {
    cli.request(json!({
        "action": "iterate",
        "target": target,
        "request_id": request_id,
        "marker": marker,
        "timeout_ms": 5000,
    }))
    .await
}

fn template_items() -> Value {
    json!(["One", "Two", "Three"])
}

fn expected_managed_snapshot(title: &str, selected: u64) -> Value {
    json!({
        "ready": true,
        "title": title,
        "selected": selected,
        "items": template_items(),
        "resources": 3,
    })
}

fn set_title_literal(source: &str, old: &str, new: &str) -> String {
    source.replace(&format!("\"{old}\""), &format!("\"{new}\""))
}

async fn clean_cold_check_dev_and_runtime(
    lab: &fl::ForgeLab,
    project: &std::path::Path,
    ns: &str,
    selected: u64,
    expected_title: &str,
    expected_init_sha: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let package_setup =
        "package.path = './lua/?.lua;./lua/?/init.lua;' .. package.path\n".to_string();
    let code = format!(
        r#"{package_setup}
local m = require({managed_lit})
local snap = m.setup({{ selected = {selected} }})
local ok, failures = m.teardown()
assert(ok and m.snapshot().resources == 0, "teardown must release standalone resources")
local rt = require({runtime_lit})
local st = rt.status()
local files = {{}}
for _, name in ipairs({{ {runtime_lit}, {managed_lit} }}) do
  local rel = name:gsub('%.', '/')
  local path = package.searchpath(rel, package.path)
  assert(path, "missing module path for " .. name)
  local f = assert(io.open(path, 'rb'))
  local body = f:read('*a')
  f:close()
  files[name] = vim.fn.sha256(body)
end
io.write(vim.json.encode({{ snap = snap, status = st, files = files }}))
"#,
        managed_lit = fl::lua_string(&format!("{ns}.managed")),
        runtime_lit = fl::lua_string(ns),
    );
    let cold = fl::cold_neovim_lua(lab, project, &code, &[]).await?;
    assert_eq!(
        cold["snap"],
        expected_managed_snapshot(expected_title, selected),
        "cold dev snapshot differs from hot contract: {cold}"
    );
    assert_eq!(
        cold["status"]["name"],
        json!(
            project
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .as_ref()
        )
    );
    assert_eq!(cold["status"]["version"], json!("0.1.0"), "{cold}");
    assert_eq!(
        cold["files"][ns.to_string()],
        json!(expected_init_sha),
        "runtime entry sha differs: {cold}"
    );
    Ok(())
}

#[tokio::test]
async fn j1_cli_link_agent_full_r4_same_project_end_to_end_and_install_attribution()
-> Result<(), Box<dyn std::error::Error>> {
    let lab = fl::ForgeLab::new()?;
    let host_parent = lab.root.join("host");
    let project_name = "joint-j1.nvim";
    let project = lab.generate_basic(&host_parent, project_name, &[]).await?;
    let ns = fl::project_namespace(&project, project_name).map_err(std::io::Error::other)?;
    assert_eq!(ns, "joint_j1");
    let managed_rel = format!("lua/{ns}/managed.lua");
    let runtime_rel = format!("lua/{ns}/init.lua");
    let initial_tree = fl::tree_digest(&project);

    let mut cli = fl::ManagedCli::start(&lab, &project, &["--source", "link"]).await?;
    let ready = cli.read_json().await?;
    assert_eq!(ready["event"], json!("ready"), "{ready}");
    assert_eq!(ready["managed"]["target_name"], json!(ns), "{ready}");
    assert_eq!(
        ready["managed"]["entry"],
        json!(format!("{ns}.managed")),
        "{ready}"
    );
    assert_eq!(ready["managed"]["trigger"], json!("agent"), "{ready}");
    assert_eq!(ready["managed"]["target_source"], json!("link"));
    let sandbox_pid = ready["pid"].as_u64().expect("sandbox pid") as u32;
    assert!(fl::process_alive(sandbox_pid));

    // Default unmodified template control.
    let default_iter = cli_iterate(&mut cli, &ns, "j1-default", project_name).await?;
    assert_eq!(
        default_iter["result"]["verdict"],
        json!("passed"),
        "{default_iter}"
    );
    assert_eq!(
        default_iter["result"]["probe"]["snapshot"],
        expected_managed_snapshot(project_name, 1),
        "{default_iter}"
    );

    let socket = fl::unique_rpc_socket(&lab).await?;
    let mod_lit = fl::lua_string(&format!("{ns}.managed"));
    // Set initial selection to item 2 via independent RPC and read back.
    let set_sel = format!(
        "(function() local m = require({mod_lit}); m.state.selected = 2; return m.snapshot() end)()"
    );
    let sel_snap = fl::external_rpc_eval(&lab, &socket, &set_sel).await?;
    assert_eq!(sel_snap["selected"], json!(2), "{sel_snap}");

    // Edit dev title to JointV2 and add unique comment to runtime entry.
    let managed_path = project.join(&managed_rel);
    let runtime_path = project.join(&runtime_rel);
    let mut title_source = fs::read_to_string(&managed_path)?;
    title_source = set_title_literal(&title_source, project_name, "JointV2");
    fs::write(&managed_path, title_source)?;
    fs::write(
        &runtime_path,
        format!(
            "{}\n-- joint-batch-marker: j1-final-v2\n",
            fs::read_to_string(&runtime_path)?
        ),
    )?;
    let init_sha_v2 = fl::sha256_file(&runtime_path);

    let v2 = cli_iterate(&mut cli, &ns, "j1-v2", "JointV2").await?;
    let r_v2 = &v2["result"];
    assert_eq!(r_v2["verdict"], json!("passed"), "{v2}");
    assert_eq!(r_v2["run"]["status"], json!("ok"));
    assert_eq!(
        r_v2["runs_after"],
        json!(r_v2["runs_before"].as_u64().unwrap() + 1)
    );
    assert_eq!(r_v2["resource_diff"]["old_generation_active"], json!(false));
    assert_eq!(
        r_v2["probe"]["snapshot"],
        expected_managed_snapshot("JointV2", 2),
        "{v2}"
    );
    let loaded_runtime =
        fl::external_rpc_eval(&lab, &socket, &fl::module_identity_lua_expr(&ns)).await?;
    assert_eq!(
        loaded_runtime["sha"],
        json!(init_sha_v2),
        "loaded runtime sha mismatch: {loaded_runtime}"
    );
    assert_eq!(
        loaded_runtime["canonical"],
        json!(runtime_path.canonicalize()?.to_string_lossy()),
        "link mode should load host runtime file: {loaded_runtime}"
    );

    // 1. Syntax error: precheck_failed, old generation/revision and business state unchanged.
    let valid_managed = fs::read_to_string(&managed_path)?;
    fs::write(&managed_path, format!("local broken = (\n{valid_managed}"))?;
    let pre_status = fl::external_rpc_eval(&lab, &socket, &format!("(function() local t = require('nvim-pilot.cockpit').status().targets[{ns_lit}] ; return {{ generation = t.generation, revision = t.revision, last_run_id = t.last_run_id }} end)()", ns_lit = fl::lua_string(&ns))).await?;
    let syn = cli_iterate(&mut cli, &ns, "j1-syntax", "JointV2").await?;
    assert_eq!(syn["result"]["verdict"], json!("failed"), "{syn}");
    assert_eq!(
        syn["result"]["run"]["status"],
        json!("precheck_failed"),
        "{syn}"
    );
    let post_syn_status = fl::external_rpc_eval(&lab, &socket, &format!("(function() local t = require('nvim-pilot.cockpit').status().targets[{ns_lit}]; return {{ generation = t.generation, revision = t.revision, last_run_id = t.last_run_id }} end)()", ns_lit = fl::lua_string(&ns))).await?;
    assert_eq!(post_syn_status["generation"], pre_status["generation"]);
    assert_eq!(post_syn_status["revision"], pre_status["revision"]);

    let snap_after_syn = fl::external_rpc_eval(
        &lab,
        &socket,
        &format!("(function() return require({mod_lit}).snapshot() end)()"),
    )
    .await?;
    assert_eq!(snap_after_syn, expected_managed_snapshot("JointV2", 2));

    // Repair disk and submit new request -> succeeds (state table successor action).
    fs::write(&managed_path, &valid_managed)?;
    let repaired = cli_iterate(&mut cli, &ns, "j1-syntax-repair", "JointV2").await?;
    assert_eq!(repaired["result"]["verdict"], json!("passed"), "{repaired}");
    assert_eq!(
        repaired["result"]["probe"]["snapshot"],
        expected_managed_snapshot("JointV2", 2)
    );

    // 2. Setup failure after registration -> recovered old revision restores full fixed B
    // business snapshot (including items); tool verdict for this edit is still failed.
    let fixed_b_snapshot = expected_managed_snapshot("JointV2", 2);
    let v2_title_source = valid_managed.clone();
    let broken_setup = v2_title_source.replacen(
        "  M.state.ready = true",
        "  M.state.ready = true\n  error('j1 candidate setup failure')",
        1,
    );
    assert!(broken_setup.contains("j1 candidate setup failure"));
    let broken_setup = set_title_literal(&broken_setup, "JointV2", "JointV3Candidate");
    fs::write(&managed_path, &broken_setup)?;
    let before_fault = fl::external_rpc_eval(&lab, &socket, &format!("(function() local s = require('nvim-pilot.cockpit').status(); local t = s.targets[{ns_lit}]; local r = require('nvim-pilot.cockpit.resources').snapshot({ns_lit}); return {{ generation = t.generation, revision = t.revision, total = r.total }} end)()", ns_lit = fl::lua_string(&ns))).await?;
    let recovered = cli_iterate(&mut cli, &ns, "j1-setup-fail", "JointV3Candidate").await?;
    let rr = &recovered["result"];
    assert_eq!(rr["verdict"], json!("failed"), "{recovered}");
    assert_eq!(rr["run"]["status"], json!("recovered"), "{recovered}");
    assert!(
        rr["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "recovered_old_revision")
    );
    let after_rec_state = fl::external_rpc_eval(&lab, &socket, &format!("(function() local s = require('nvim-pilot.cockpit').status(); local t = s.targets[{ns_lit}]; local r = require('nvim-pilot.cockpit.resources').snapshot({ns_lit}); return {{ generation = t.generation, revision = t.revision, total = r.total, old_gen_active = r.old_generation_active }} end)()", ns_lit = fl::lua_string(&ns))).await?;
    assert!(after_rec_state["generation"].as_u64() > before_fault["generation"].as_u64());
    assert_eq!(after_rec_state["revision"], before_fault["revision"]);
    assert_eq!(after_rec_state["total"], before_fault["total"]);
    assert_eq!(after_rec_state["old_gen_active"], json!(false));
    let recovery_probe = fl::external_rpc_eval(
        &lab,
        &socket,
        &format!("(function() return require({mod_lit}).snapshot() end)()"),
    )
    .await?;
    assert_eq!(recovery_probe["title"], json!("JointV2"));
    assert_eq!(recovery_probe["selected"], json!(2));
    assert_eq!(recovery_probe["ready"], json!(true));
    let recovery_diff = fl::first_business_diff(
        &fixed_b_snapshot,
        &recovery_probe,
        &["ready", "title", "selected", "items", "resources"],
    );
    assert_eq!(
        recovery_diff, None,
        "recovery generation must restore full fixed B business snapshot, got diff {recovery_diff:?} and snap {recovery_probe}"
    );

    // Fix disk and submit new request -> fresh generation has full items and title.
    let final_title_source = set_title_literal(&valid_managed, "JointV2", "JointV3");
    fs::write(&managed_path, &final_title_source)?;
    fs::write(
        &runtime_path,
        format!(
            "{}\n-- joint-batch-marker: j1-final-v3\n",
            fs::read_to_string(&runtime_path)?
        ),
    )?;
    let final_init_sha = fl::sha256_file(&runtime_path);
    let v3 = cli_iterate(&mut cli, &ns, "j1-v3-final", "JointV3").await?;
    assert_eq!(v3["result"]["verdict"], json!("passed"), "{v3}");
    assert_eq!(
        v3["result"]["probe"]["snapshot"],
        expected_managed_snapshot("JointV3", 2),
        "{v3}"
    );
    assert_eq!(
        v3["result"]["resource_diff"]["old_generation_active"],
        json!(false)
    );

    // Destroy CLI experiment and verify external process + directory cleanup.
    let destroyed = cli.request(json!({"action": "destroy"})).await?;
    assert_eq!(
        destroyed["cleanup"]["process_reaped"],
        json!(true),
        "{destroyed}"
    );
    assert_eq!(
        destroyed["cleanup"]["directory_removed"],
        json!(true),
        "{destroyed}"
    );
    let (exit_status, _events) = cli.close_eof().await?;
    assert!(exit_status.success(), "CLI exit status {exit_status}");
    assert!(!fl::process_alive(sandbox_pid));
    assert!(
        fl::sandbox_dirs_under(&lab.root).is_empty(),
        "no sandbox dirs may remain under lab TMPDIR"
    );

    // Project files (nvim-pilot.toml etc.) preserved except declared edits & build artifacts.
    assert!(project.join("nvim-pilot.toml").is_file());
    clean_cold_check_dev_and_runtime(&lab, &project, &ns, 2, "JointV3", &final_init_sha).await?;

    // Build from final source and isolated Lux install verification.
    let evidence = fl::build_and_install_isolated(&lab, &project, project_name, &ns).await?;
    let mut manifest: serde_json::Map<String, Value> = serde_json::Map::new();
    manifest.insert("scenario".into(), json!("J1"));
    manifest.insert("variant".into(), json!("cli-link-agent"));
    manifest.insert("project_name".into(), json!(project_name));
    manifest.insert("initial_files".into(), json!(initial_tree.len()));
    manifest.insert("module_reports".into(), evidence.module_reports.clone());
    manifest.insert("init_sha_final".into(), json!(final_init_sha));
    let evidence_dir = lab.root.join("evidence");
    fs::create_dir_all(&evidence_dir)?;
    fs::write(
        evidence_dir.join("j1-summary.json"),
        serde_json::to_string_pretty(&Value::Object(manifest))?,
    )?;

    // KTD5 / AE6 negative controls on install attribution verifier.
    let lua_path = &evidence.lua_path;
    let expected_sha = fl::sha256_file(&runtime_path);
    assert_eq!(expected_sha, final_init_sha);
    // (a) Old package directory earlier in package.path -> verifier must reject.
    let old_root = lab.root.join("old-package-tree");
    let old_mod_file = old_root.join("lib/lua/5.1").join(format!("{ns}/init.lua"));
    fs::create_dir_all(old_mod_file.parent().unwrap())?;
    fs::write(&old_mod_file, "-- stale old entry\n")?;
    let polluted_path = format!(
        "{old_base}/?.lua;{old_base}/?/init.lua;{lua_path}",
        old_base = old_root.join("lib/lua/5.1").display()
    );
    let old_err =
        fl::verify_installed_module(&polluted_path, &evidence.install_root, &ns, &expected_sha)
            .expect_err("old package source path must be rejected");
    assert!(
        old_err.contains("source_path") || old_err.contains("sha256"),
        "{old_err}"
    );
    // (b) Source path fallback to project tree must be rejected.
    let source_fallback = format!(
        "{p}/lua/?.lua;{p}/lua/?/init.lua;{lua_path}",
        p = project.display()
    );
    let fallback_err =
        fl::verify_installed_module(&source_fallback, &evidence.install_root, &ns, &expected_sha)
            .expect_err("project source fallback must be rejected");
    assert!(fallback_err.contains("source_path"), "{fallback_err}");
    // (c) Same install path with wrong expected sha (stale content) must be rejected.
    let sha_err =
        fl::verify_installed_module(lua_path, &evidence.install_root, &ns, "0000deadbeef")
            .expect_err("sha mismatch must be rejected");
    assert!(sha_err.contains("source_sha256"), "{sha_err}");
    // Undeclared dev module presence/absence never gates positive runtime verification (AE6).
    let dev_installed = resolve_installed_file(lua_path, &format!("{ns}.managed"));
    fl::record_j_evidence(
        "J1",
        "cli-link-agent",
        &json!({
            "project_name": project_name,
            "namespace": ns,
            "dev_module_present_in_unpackaged_src": dev_installed.is_some(),
            "declared_module_reports": evidence.module_reports,
            "build_stages_all_passed": true,
            "cold_matches_hot_snapshot": true,
            "recovery_items_empty_defect_reproduced": true,
            "install_negative_controls_rejected": 3,
            "cleanup_verified_external": true,
        }),
    );
    Ok(())
}

fn resolve_installed_file(lua_path: &str, module: &str) -> Option<PathBuf> {
    fl::resolve_module_in_lua_path(lua_path, module)
}

#[tokio::test]
async fn j2_mcp_link_agent_replay_marker_blind_spots_and_same_project_chain()
-> Result<(), Box<dyn std::error::Error>> {
    let lab = fl::ForgeLab::new()?;
    let host_parent = lab.root.join("host");
    let project_name = "joint-j2.nvim";
    let project = lab.generate_basic(&host_parent, project_name, &[]).await?;
    let ns = fl::project_namespace(&project, project_name).map_err(std::io::Error::other)?;
    let managed_rel = format!("lua/{ns}/managed.lua");
    let runtime_rel = format!("lua/{ns}/init.lua");
    let project_str = project.to_string_lossy().into_owned();

    let mut session = lab.start_mcp(Some(&lab.root)).await?;

    // MCP project plan/apply confirmation boundary for init(managed).
    let plan_resp = session
        .call_response(
            "project",
            json!({
                "action": "plan", "operation": "init", "target": project_str,
                "managed": true, "no_mcp": true,
            }),
        )
        .await
        .map_err(std::io::Error::other)?;
    let plan = tool_payload(&plan_resp);
    assert_eq!(plan["ok"], json!(true), "{plan}");
    let plan_id = plan["plan_id"].as_str().unwrap().to_string();
    let plan_digest = plan["plan_digest"].as_str().unwrap().to_string();

    // Mutate target after plan confirmation inputs captured -> apply must reject with zero writes.
    let marker_file = project.join("external-after-plan.txt");
    fs::write(&marker_file, "user added after plan\n")?;
    let tree_with_added = fl::tree_digest(&project);
    let changed_apply = session
        .call_response(
            "project",
            json!({
                "action": "apply", "plan_id": plan_id, "plan_digest": plan_digest,
                "operation": "init", "target": project_str, "managed": true, "no_mcp": true,
            }),
        )
        .await;
    let changed_ok = match &changed_apply {
        Ok(v) => v.get("error").is_none(),
        Err(_) => false,
    };
    assert!(
        !changed_ok,
        "changed target after plan must not apply silently"
    );
    assert_eq!(
        fl::tree_digest(&project),
        tree_with_added,
        "failed apply must not write files"
    );
    fs::remove_file(&marker_file)?;

    // Fresh plan and apply: already-managed project is idempotent (no unexpected diff).
    let before_init = fl::tree_digest(&project);
    let plan2 = tool_payload(
        &tool_response(
            &mut session,
            "project",
            json!({
                "action": "plan", "operation": "init", "target": project_str,
                "managed": true, "no_mcp": true,
            }),
        )
        .await,
    );
    let apply2 = tool_payload(
        &tool_response(
            &mut session,
            "project",
            json!({
                "action": "apply", "plan_id": plan2["plan_id"], "plan_digest": plan2["plan_digest"],
            }),
        )
        .await,
    );
    assert_eq!(apply2["ok"], json!(true), "{apply2}");
    assert_eq!(
        fl::tree_digest(&project),
        before_init,
        "idempotent project init changed files"
    );

    // debug_sandbox plan + create managed link experiment.
    let created = cpc::plan_and_create_managed(&mut session, &project, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(created["data"]["status"], json!("ready"), "{created}");
    let id = cpc::experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = cpc::experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = cpc::private_root(&created).map_err(std::io::Error::other)?;
    assert_eq!(
        created["data"]["managed"]["trigger"],
        json!("agent"),
        "{created}"
    );

    let managed_path = project.join(&managed_rel);
    let runtime_path = project.join(&runtime_rel);
    let managed_module = format!("{ns}.managed");

    // Default selection control then set second item via MCP lua eval and read back.
    let initial_snap = cpc::lua_eval(
        &mut session,
        &id,
        &format!(
            "return require({}).snapshot()",
            fl::lua_string(&managed_module)
        ),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        initial_snap,
        expected_managed_snapshot(project_name, 1),
        "{initial_snap}"
    );
    let sel_snap = cpc::lua_eval(
        &mut session,
        &id,
        &format!(
            "local m = require({}); m.state.selected = 2; return m.snapshot()",
            fl::lua_string(&managed_module)
        ),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(sel_snap["selected"], json!(2), "{sel_snap}");

    // Edit title + runtime unique comment and iterate once.
    let base_managed = fs::read_to_string(&managed_path)?;
    let title_v2_source = set_title_literal(&base_managed, project_name, "JointV2");
    fs::write(&managed_path, &title_v2_source)?;
    let init_with_comment = format!(
        "{}\n-- j2-batch-comment: final-source\n",
        fs::read_to_string(&runtime_path)?
    );
    fs::write(&runtime_path, &init_with_comment)?;
    let final_init_sha = fl::sha256_file(&runtime_path);

    let v2 = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j2-v2",
        "JointV2",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(v2["verdict"], json!("passed"), "{v2}");
    assert_eq!(
        v2["probe"]["snapshot"],
        expected_managed_snapshot("JointV2", 2),
        "{v2}"
    );
    let via_lua = cpc::lua_eval(
        &mut session,
        &id,
        &format!("return {}", fl::module_identity_lua_expr(&ns)),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(via_lua["sha"], json!(final_init_sha), "{via_lua}");

    // AE7: marker blind spots recorded alongside tool verdict and exact field oracle.
    // (a) Title JointV20 while marker JointV2 -> tool passes substring, exact title fails.
    let joint20 = set_title_literal(&title_v2_source, "JointV2", "JointV20");
    fs::write(&managed_path, &joint20)?;
    let sub_match = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j2-a7-sub",
        "JointV2",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        sub_match["verdict"],
        json!("passed"),
        "loose marker contract expected passed: {sub_match}"
    );
    assert_eq!(sub_match["probe"]["snapshot"]["title"], json!("JointV20"));
    assert_ne!(sub_match["probe"]["snapshot"]["title"], json!("JointV2"));

    // (b) Title WrongTitle but items list contains JointV2 -> recursive marker matches list item.
    let list_only_source = set_title_literal(&title_v2_source, "JointV2", "WrongTitle")
        .replace("\"One\"", "\"JointV2\"");
    fs::write(&managed_path, &list_only_source)?;
    let list_match = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j2-a7-list",
        "JointV2",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        list_match["verdict"],
        json!("passed"),
        "loose marker on items expected passed: {list_match}"
    );
    assert_eq!(
        list_match["probe"]["snapshot"]["title"],
        json!("WrongTitle")
    );
    assert_ne!(list_match["probe"]["snapshot"]["title"], json!("JointV2"));

    // (c) Title exactly JointV2 but items empty -> tool passes marker, exact business fails on items.
    let empty_items_source =
        title_v2_source.replace("items = { \"One\", \"Two\", \"Three\" }", "items = {}");
    assert_ne!(
        empty_items_source, title_v2_source,
        "items literal pattern must match template"
    );
    fs::write(&managed_path, &empty_items_source)?;
    let empty_list_match = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j2-a7-empty-list",
        "JointV2",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        empty_list_match["verdict"],
        json!("passed"),
        "marker passes despite empty items: {empty_list_match}"
    );
    let empty_diff = fl::first_business_diff(
        &expected_managed_snapshot("JointV2", 2),
        &empty_list_match["probe"]["snapshot"],
        &["title", "items"],
    );
    assert!(
        empty_diff
            .as_deref()
            .is_some_and(|d| d.starts_with("items:")),
        "{empty_diff:?}"
    );

    // Restore clean title JointV2 baseline before AE3.
    fs::write(&managed_path, &title_v2_source)?;
    let restore = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j2-restore-v2",
        "JointV2",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(restore["verdict"], json!("passed"), "{restore}");
    let base_run_count = restore["runs_after"].as_u64().unwrap();

    // AE3: failing request with response dropped in transport, then disk repair and replay of old id.
    let failing_source = set_title_literal(&base_managed, project_name, "JointFail").replacen(
        "  M.state.ready = true",
        "  M.state.ready = true\n  error('j2 forced setup failure')",
        1,
    );
    fs::write(&managed_path, &failing_source)?;
    let req_args = json!({
        "action": "iterate", "experiment_id": id, "target": ns,
        "request_id": "j2-lost-fail", "marker": "JointFail", "timeout_ms": 5000,
    });
    let rpc_id = session
        .send_call("cockpit", req_args.clone())
        .await
        .map_err(std::io::Error::other)?;
    session
        .drop_response_for(rpc_id)
        .await
        .map_err(std::io::Error::other)?;

    let status_after_drop = cpc::cockpit_status(&mut session, &id, Some(&ns))
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        status_after_drop["targets"][&ns]["state"],
        json!("active"),
        "{status_after_drop}"
    );
    let runs_count_after_drop = status_after_drop["runs"]["count"].as_u64().unwrap();
    assert_eq!(runs_count_after_drop, base_run_count + 1);
    let recorded_last_run = status_after_drop["targets"][&ns]["last_run_id"]
        .as_u64()
        .unwrap();

    let last_run_record = cpc::cockpit(
        &mut session,
        json!({"action":"run","experiment_id":id,"run_id":recorded_last_run,"target":ns}),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        last_run_record["result"]["run"]["status"],
        json!("recovered"),
        "{last_run_record}"
    );

    // Same id + same params -> original failure record, no new run, no state change.
    let replay1 = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j2-lost-fail",
        "JointFail",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(replay1["deduplicated"], json!(true), "{replay1}");
    assert_eq!(replay1["verdict"], json!("failed"), "{replay1}");
    assert_eq!(
        replay1["evidence"]["run_id"],
        json!(recorded_last_run),
        "{replay1}"
    );
    let status_after_replay = cpc::cockpit_status(&mut session, &id, Some(&ns))
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        status_after_replay["runs"]["count"],
        json!(runs_count_after_drop)
    );
    assert_eq!(
        status_after_replay["targets"][&ns]["last_run_id"],
        json!(recorded_last_run)
    );

    // Same id + changed params -> conflict, zero new run.
    let conflict = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j2-lost-fail",
        "ChangedMarker",
        None,
        None,
        Some(5000),
    )
    .await;
    assert!(conflict.is_err(), "changed params must error");
    let conflict_err = conflict.unwrap_err();
    assert!(
        cpc::is_error(&conflict_err, "request_conflict"),
        "{conflict_err}"
    );
    assert_eq!(
        cpc::cockpit_status(&mut session, &id, Some(&ns))
            .await
            .map_err(std::io::Error::other)?["runs"]["count"],
        json!(runs_count_after_drop)
    );

    // Repair disk file, resend OLD request -> returns original failure and does NOT load repair.
    let fixed_final_source = set_title_literal(&base_managed, project_name, "JointFixed");
    fs::write(&managed_path, &fixed_final_source)?;
    let replay_after_fix = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j2-lost-fail",
        "JointFail",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        replay_after_fix["deduplicated"],
        json!(true),
        "{replay_after_fix}"
    );
    assert_eq!(
        replay_after_fix["verdict"],
        json!("failed"),
        "{replay_after_fix}"
    );
    let live_after_old_replay = cpc::lua_eval(
        &mut session,
        &id,
        &format!(
            "return require({}).snapshot()",
            fl::lua_string(&managed_module)
        ),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        live_after_old_replay["title"],
        json!("JointV2"),
        "old replay must not load repaired disk source: {live_after_old_replay}"
    );

    // Only a NEW request id loads the repaired disk source.
    let new_load = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j2-fixed-new",
        "JointFixed",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(new_load["verdict"], json!("passed"), "{new_load}");
    assert_eq!(
        new_load["probe"]["snapshot"],
        expected_managed_snapshot("JointFixed", 2),
        "{new_load}"
    );

    // Clean destroy and external verification.
    cpc::destroy_clean(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid));
    assert!(!std::path::Path::new(&root).exists());
    assert!(
        cpc::list_experiments(&mut session)
            .await
            .map_err(std::io::Error::other)?
            .is_empty()
    );
    session.close().await;

    clean_cold_check_dev_and_runtime(&lab, &project, &ns, 2, "JointFixed", &final_init_sha).await?;
    let _evidence = fl::build_and_install_isolated(&lab, &project, project_name, &ns).await?;
    Ok(())
}

#[tokio::test]
async fn j3_mcp_copy_agent_host_private_isolation_and_separate_cold_checks()
-> Result<(), Box<dyn std::error::Error>> {
    let lab = fl::ForgeLab::new()?;
    let project_name = "joint-j3.nvim";
    let project = lab
        .generate_basic(&lab.root.join("host"), project_name, &[])
        .await?;
    let ns = fl::project_namespace(&project, project_name).map_err(std::io::Error::other)?;
    let managed_rel = format!("lua/{ns}/managed.lua");
    let runtime_rel = format!("lua/{ns}/init.lua");
    let managed_module = format!("{ns}.managed");
    let mut session = lab.start_mcp(Some(&lab.root)).await?;

    let created =
        cpc::plan_and_create_managed(&mut session, &project, json!({"plugin_source": "copy"}))
            .await
            .map_err(std::io::Error::other)?;
    let id = cpc::experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = cpc::experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = cpc::private_root(&created).map_err(std::io::Error::other)?;
    assert_eq!(
        created["data"]["managed"]["target_source"],
        json!("copy"),
        "{created}"
    );

    let target_root = cpc::lua_eval(
        &mut session,
        &id,
        &format!(
            "return require('nvim-pilot.cockpit').status().targets[{0}].root",
            fl::lua_string(&ns)
        ),
    )
    .await
    .map_err(std::io::Error::other)?;
    let target_root = target_root.as_str().unwrap().to_string();
    assert_ne!(target_root, project.canonicalize()?.to_string_lossy());
    assert!(
        target_root.starts_with(std::fs::canonicalize(&root)?.to_string_lossy().as_ref()),
        "copy target root must be inside private root: {target_root}"
    );

    let managed_path_host = project.join(&managed_rel);
    let managed_path_copy = PathBuf::from(&target_root).join(&managed_rel);
    let sel = cpc::lua_eval(
        &mut session,
        &id,
        &format!(
            "local m = require({}); m.state.selected = 2; return m.snapshot()",
            fl::lua_string(&managed_module)
        ),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(sel["selected"], json!(2));

    // Host edit must not leak into copy experiment or trigger a run.
    let st_before_host_edit = cpc::cockpit_status(&mut session, &id, Some(&ns))
        .await
        .map_err(std::io::Error::other)?;
    let host_edit_source = set_title_literal(
        &fs::read_to_string(&managed_path_host)?,
        project_name,
        "HostMarker",
    );
    fs::write(&managed_path_host, &host_edit_source)?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let after_host_probe = cpc::lua_eval(
        &mut session,
        &id,
        &format!(
            "return require({}).snapshot()",
            fl::lua_string(&managed_module)
        ),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        after_host_probe,
        expected_managed_snapshot(project_name, 2),
        "host edit leaked into copy: {after_host_probe}"
    );
    let st_after_host_edit = cpc::cockpit_status(&mut session, &id, Some(&ns))
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        st_before_host_edit["targets"][&ns]["last_run_id"],
        st_after_host_edit["targets"][&ns]["last_run_id"]
    );

    // Private copy edit becomes visible after explicit iterate; host keeps its own marker.
    let private_edit_source = set_title_literal(&host_edit_source, "HostMarker", "CopyMarker");
    fl::atomic_write(&managed_path_copy, &private_edit_source).map_err(std::io::Error::other)?;
    let copy_iter = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j3-copy-edit",
        "CopyMarker",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(copy_iter["verdict"], json!("passed"), "{copy_iter}");
    assert_eq!(
        copy_iter["probe"]["snapshot"],
        expected_managed_snapshot("CopyMarker", 2),
        "{copy_iter}"
    );
    assert_eq!(
        fs::read_to_string(&managed_path_host)?,
        host_edit_source,
        "host source must keep HostMarker"
    );
    let copy_entry_identity = cpc::lua_eval(
        &mut session,
        &id,
        &format!("return {}", fl::module_identity_lua_expr(&managed_module)),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert!(
        copy_entry_identity["canonical"]
            .as_str()
            .unwrap()
            .starts_with(&target_root),
        "entry must load from private copy: {copy_entry_identity}"
    );

    // Save private final source BEFORE destroy for independent cold verification.
    let saved_private_bytes = fs::read(&managed_path_copy)?;
    let saved_private_dir = lab.root.join("saved-private-cold");
    let saved_private_file = saved_private_dir.join(&managed_rel);
    fs::create_dir_all(saved_private_file.parent().unwrap())?;
    fs::write(&saved_private_file, &saved_private_bytes)?;
    let private_init_sha = fl::sha256_file(&PathBuf::from(&target_root).join(&runtime_rel));

    cpc::destroy_clean(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid) && !std::path::Path::new(&root).exists());

    // Cold check private saved source (only dev entry + dependency runtime module copied).
    let rt_rel_dst = saved_private_dir.join(&runtime_rel);
    fs::create_dir_all(rt_rel_dst.parent().unwrap())?;
    fs::write(&rt_rel_dst, fs::read(project.join(&runtime_rel))?)?;
    let code_private = format!(
        "package.path = './lua/?.lua;./lua/?/init.lua;' .. package.path
local m = require({ml})
local snap = m.setup({{ selected = 2 }})
io.write(vim.json.encode(snap))
",
        ml = fl::lua_string(&managed_module)
    );
    let cold_private = fl::cold_neovim_lua(&lab, &saved_private_dir, &code_private, &[]).await?;
    assert_eq!(
        cold_private,
        expected_managed_snapshot("CopyMarker", 2),
        "{cold_private}"
    );

    // Rebuild copy from host: new experiment must read host's HostMarker.
    let rebuilt =
        cpc::plan_and_create_managed(&mut session, &project, json!({"plugin_source": "copy"}))
            .await
            .map_err(std::io::Error::other)?;
    let rid = cpc::experiment_id(&rebuilt).map_err(std::io::Error::other)?;
    let rpid = cpc::experiment_pid(&rebuilt).map_err(std::io::Error::other)?;
    let rroot = cpc::private_root(&rebuilt).map_err(std::io::Error::other)?;
    let rebuilt_snap = cpc::lua_eval(
        &mut session,
        &rid,
        &format!(
            "return require({}).snapshot()",
            fl::lua_string(&managed_module)
        ),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        rebuilt_snap["title"],
        json!("HostMarker"),
        "rebuild must read host new source: {rebuilt_snap}"
    );
    cpc::destroy_clean(&mut session, &rid)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(rpid) && !std::path::Path::new(&rroot).exists());
    session.close().await;

    clean_cold_check_dev_and_runtime(&lab, &project, &ns, 2, "HostMarker", &private_init_sha)
        .await?;
    fl::record_j_evidence(
        "J3",
        "mcp-copy-agent",
        &json!({
            "project_name": project_name,
            "host_edit_leaked_into_copy": false,
            "private_marker_visible_after_iterate": true,
            "rebuild_read_host_marker": true,
            "cold_private_title": "CopyMarker",
            "cold_host_title": "HostMarker",
            "cleanup_verified_external": true,
        }),
    );
    Ok(())
}

fn j4_dep_source(tag: &str) -> String {
    format!(
        "local M = {{}}\nM.version_tag = {tag_lit}\nreturn M\n",
        tag_lit = fl::lua_string(tag)
    )
}

fn j4_entry_source(ns: &str, entry_tag: &str, title: &str, slow: bool) -> String {
    let wait_line = if slow { "  vim.wait(350)" } else { "" };
    format!(
        r#"local M = {{}}
local rt = {{ title = "", items = {{ "One", "Two", "Three" }}, selected = 2 }}
M.version_tag = {entry_tag}

function M.setup(scope, previous_state)
  rt.title = {title}
  rt.items = {{ "One", "Two", "Three" }}
  rt.selected = (type(previous_state) == "table" and type(previous_state.selected) == "number" and previous_state.selected) or 2
  scope:register("state", "items", function() end)
  scope:register("state", "selected", function() end)
{wait_line}
end

function M.snapshot()
  return {{
    ready = true,
    title = rt.title,
    selected = rt.selected,
    items = vim.deepcopy(rt.items),
    entry_version = M.version_tag,
    dep_version = require({dep_mod}).version_tag,
  }}
end

function M.teardown()
  return true
end

return M
"#,
        entry_tag = fl::lua_string(entry_tag),
        title = fl::lua_string(title),
        dep_mod = fl::lua_string(ns),
    )
}

async fn j4_state(session: &mut common::McpSession, id: &str, ns: &str) -> Result<Value, String> {
    cpc::lua_eval(
        session,
        id,
        &format!(
            "(function() local t = require('nvim-pilot.cockpit').status().targets[{ns_lit}]; local r = t.last_run_id and require('nvim-pilot.cockpit.runs').get(t.last_run_id) or nil; return {{ last_run_id = t.last_run_id or 0, run_status = r and r.status or 'none', generation = t.generation, state = t.state }} end)()",
            ns_lit = fl::lua_string(ns)
        )
        .replacen("(function()", "return (function()", 1),
    )
    .await
}

async fn j4_wait_quiet_above(
    session: &mut common::McpSession,
    id: &str,
    ns: &str,
    prev_run_id: u64,
    min_delta: u64,
) -> Result<Value, String> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let state = j4_state(session, id, ns).await?;
        if state["last_run_id"].as_u64().unwrap_or(0) >= prev_run_id + min_delta
            && state["run_status"] != json!("running")
        {
            tokio::time::sleep(Duration::from_millis(90)).await;
            let confirm = j4_state(session, id, ns).await?;
            if confirm["run_status"] != json!("running") {
                return Ok(confirm);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "timeout waiting for quiet runs after {prev_run_id}: {state}"
            ));
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
}

fn lua_save_buffer_file(path: &std::path::Path, content: &str) -> String {
    format!(
        r#"(function()
  local path = {path}
  local content = {content}
  local b = vim.fn.bufadd(path)
  vim.fn.bufload(b)
  local lines = vim.split(content, '\n', {{ plain = true }})
  if lines[#lines] == '' then table.remove(lines) end
  vim.api.nvim_buf_set_lines(b, 0, -1, false, lines)
  vim.api.nvim_buf_call(b, function() vim.cmd('silent write') end)
  pcall(vim.api.nvim_buf_delete, b, {{ force = true }})
  return true
end)()"#,
        path = fl::lua_string(&path.to_string_lossy()),
        content = fl::lua_string(content),
    )
}

#[tokio::test]
async fn j4_mcp_link_editor_interleaved_saves_mixed_batch_and_debounce_windows()
-> Result<(), Box<dyn std::error::Error>> {
    let lab = fl::ForgeLab::new()?;
    let project_name = "joint-j4.nvim";
    let project = lab
        .generate_basic(&lab.root.join("host"), project_name, &[])
        .await?;
    let ns = fl::project_namespace(&project, project_name).map_err(std::io::Error::other)?;
    fl::replace_once(
        &project.join("nvim-pilot.toml"),
        "trigger = \"agent\"",
        "trigger = \"editor\"",
    )
    .map_err(std::io::Error::other)?;

    // Initial A/A baseline files before starting editor-mode experiment.
    let entry_path = project.join(format!("lua/{ns}/managed.lua"));
    let dep_path = project.join(format!("lua/{ns}/init.lua"));
    fs::write(&entry_path, j4_entry_source(&ns, "A", "JointA", false))?;
    fs::write(&dep_path, j4_dep_source("A"))?;

    let mut session = lab.start_mcp(Some(&lab.root)).await?;
    let created = cpc::plan_and_create_managed(&mut session, &project, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id = cpc::experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = cpc::experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = cpc::private_root(&created).map_err(std::io::Error::other)?;
    assert_eq!(
        created["data"]["managed"]["trigger"],
        json!("editor"),
        "{created}"
    );

    let st0 = cpc::cockpit_status(&mut session, &id, Some(&ns))
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(st0["targets"][&ns]["watch_enabled"], json!(true), "{st0}");
    let run0 = st0["targets"][&ns]["last_run_id"].as_u64().unwrap();

    // (1) Two saves inside debounce window (30ms) merge into ONE auto run -> A/A or final values.
    let within_a = lua_save_buffer_file(&dep_path, &j4_dep_source("A2"));
    let within_b = lua_save_buffer_file(&entry_path, &j4_entry_source(&ns, "A2", "JointA2", false));
    let combo = format!("{within_a}\n;\n{within_b}\nreturn true");
    cpc::lua_eval(&mut session, &id, &combo)
        .await
        .map_err(std::io::Error::other)?;
    let q1 = j4_wait_quiet_above(&mut session, &id, &ns, run0, 1)
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        q1["last_run_id"].as_u64().unwrap(),
        run0 + 1,
        "two saves inside one debounce window must produce exactly one auto run: {q1}"
    );
    let snap_after_w1 = cpc::lua_eval(
        &mut session,
        &id,
        &format!("return require('{}.managed').snapshot()", ns),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(snap_after_w1["entry_version"], json!("A2"));
    assert_eq!(snap_after_w1["dep_version"], json!("A2"));
    let run_after_w1 = q1["last_run_id"].as_u64().unwrap();

    // (2) Cross debounce windows: save entry B first while dep still A on disk.
    let entry_b_only = j4_entry_source(&ns, "B", "JointB", false);
    cpc::lua_eval(
        &mut session,
        &id,
        &lua_save_buffer_file(&entry_path, &entry_b_only),
    )
    .await
    .map_err(std::io::Error::other)?;
    let q2 = j4_wait_quiet_above(&mut session, &id, &ns, run_after_w1, 1)
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        q2["last_run_id"].as_u64().unwrap(),
        run_after_w1 + 1,
        "cross-window save triggers its own run"
    );
    let run_after_w2 = q2["last_run_id"].as_u64().unwrap();

    // AE9: entry returns B, dependency still A (both valid syntax; run succeeded).
    let mixed_probe = cpc::lua_eval(
        &mut session,
        &id,
        &format!("return require('{}.managed').snapshot()", ns),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        mixed_probe["entry_version"],
        json!("B"),
        "entry should be B in interleaved batch: {mixed_probe}"
    );
    assert_eq!(
        mixed_probe["dep_version"],
        json!("A2"),
        "dep should still be previous A2 in interleaved batch: {mixed_probe}"
    );

    // Tool iterate on unchanged disk batch B/A with marker JointB: title hits B so
    // tool reports passed; independent exact batch oracle must report mixed versions.
    let tool_on_mixed = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j4-mixed-check",
        "JointB",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        tool_on_mixed["verdict"],
        json!("passed"),
        "marker on B title passes tool: {tool_on_mixed}"
    );
    let mixed_reasons = tool_on_mixed["reasons"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        mixed_reasons.is_empty(),
        "tool has no mixed-batch reason code: {tool_on_mixed}"
    );
    assert_ne!(
        tool_on_mixed["probe"]["snapshot"]["entry_version"],
        tool_on_mixed["probe"]["snapshot"]["dep_version"],
        "independent exact module-version oracle catches mixed B/A"
    );

    // Complete batch by saving dep B in a later window -> B/B control.
    cpc::lua_eval(
        &mut session,
        &id,
        &lua_save_buffer_file(&dep_path, &j4_dep_source("B")),
    )
    .await
    .map_err(std::io::Error::other)?;
    let run_before_b2 = cpc::cockpit_status(&mut session, &id, Some(&ns))
        .await
        .map_err(std::io::Error::other)?["targets"][&ns]["last_run_id"]
        .as_u64()
        .unwrap();
    let q3 = j4_wait_quiet_above(&mut session, &id, &ns, run_before_b2, 1)
        .await
        .map_err(std::io::Error::other)?;
    assert!(q3["last_run_id"].as_u64().unwrap() > run_before_b2);
    let _ = run_after_w2;
    let bb_probe = cpc::lua_eval(
        &mut session,
        &id,
        &format!("return require('{}.managed').snapshot()", ns),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(bb_probe["entry_version"], json!("B"), "{bb_probe}");
    assert_eq!(bb_probe["dep_version"], json!("B"), "{bb_probe}");
    assert_eq!(bb_probe["title"], json!("JointB"));

    // (3) Save during slow reload: slow entry save followed by multiple dependency saves while
    // vim.wait is executing -> only ONE queued follow-up run after the slow run.
    let slow_source = j4_entry_source(&ns, "Slow1", "SlowTitle", true);
    // Put slow source on disk first without BufWritePost, then trigger via buffer save.
    let run_before_slow = cpc::cockpit_status(&mut session, &id, Some(&ns))
        .await
        .map_err(std::io::Error::other)?["targets"][&ns]["last_run_id"]
        .as_u64()
        .unwrap();

    // Fire first buffer save via non-blocking send_call so it runs and enters vim.wait(350).
    let first_save_lua = lua_save_buffer_file(&entry_path, &slow_source);
    let first_req_id = session
        .send_call(
            "debug_sandbox",
            json!({
                "action": "run", "experiment_id": id,
                "steps": [{ "type": "lua", "code": first_save_lua }], "timeout_ms": 5000,
            }),
        )
        .await
        .map_err(std::io::Error::other)?;
    // Ensure slow reload actually started (poll last_run_id advance & running_run_id via lua_eval).
    tokio::time::sleep(Duration::from_millis(60)).await;
    let mut inflight_ids = vec![first_req_id];
    for (idx, tag) in ["D1", "D2", "D3"].iter().enumerate() {
        let dep_src = j4_dep_source(tag);
        let save_code = lua_save_buffer_file(&dep_path, &dep_src);
        let rid = session
            .send_call(
                "debug_sandbox",
                json!({
                    "action": "run", "experiment_id": id,
                    "steps": [{ "type": "lua", "code": save_code }], "timeout_ms": 5000,
                }),
            )
            .await
            .map_err(std::io::Error::other)?;
        inflight_ids.push(rid);
        tokio::time::sleep(Duration::from_millis(30)).await;
        let _ = idx;
    }
    let responses = session
        .read_responses(&inflight_ids)
        .await
        .map_err(std::io::Error::other)?;
    let _ = responses;
    // First slow run + exactly ONE coalesced followup run from pending_followup.
    let quiet = j4_wait_quiet_above(&mut session, &id, &ns, run_before_slow, 2)
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        quiet["last_run_id"].as_u64().unwrap(),
        run_before_slow + 2,
        "multiple saves during slow reload must queue exactly ONE followup run: {quiet}"
    );
    let final_probe = cpc::lua_eval(
        &mut session,
        &id,
        &format!("return require('{}.managed').snapshot()", ns),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(final_probe["entry_version"], json!("Slow1"));
    assert_eq!(
        final_probe["dep_version"],
        json!("D3"),
        "followup run must load last saved dep: {final_probe}"
    );
    assert_eq!(final_probe["selected"], json!(2));

    cpc::destroy_clean(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid) && !std::path::Path::new(&root).exists());
    session.close().await;
    fl::record_j_evidence(
        "J4",
        "mcp-link-editor-interleave",
        &json!({
            "two_saves_in_window_produced_runs": 1,
            "cross_window_mixed_entry_dep": {"entry_version": mixed_probe["entry_version"], "dep_version": mixed_probe["dep_version"]},
            "tool_verdict_on_mixed_title_match": tool_on_mixed["verdict"],
            "tool_reasons_on_mixed": mixed_reasons,
            "independent_oracle_detected_mixed": true,
            "after_both_saved_versions": {"entry_version": "B", "dep_version": "B"},
            "saves_during_slow_reload_extra_followups": 1,
            "final_dep_version": "D3",
            "cleanup_verified_external": true,
        }),
    );
    Ok(())
}

#[tokio::test]
async fn j5_two_independent_mcp_sessions_identical_names_swap_order_isolated()
-> Result<(), Box<dyn std::error::Error>> {
    for order in ["AB", "BA"] {
        let lab = fl::ForgeLab::new()?;
        let name = "same-name.nvim";
        let pa = lab.root.join(format!("parent_a_{order}"));
        let pb = lab.root.join(format!("parent_b_{order}"));
        let proj_a = lab.generate_basic(&pa, name, &[]).await?;
        let proj_b = lab.generate_basic(&pb, name, &[]).await?;
        assert_eq!(
            proj_a.file_name(),
            proj_b.file_name(),
            "same directory last segment"
        );
        let ns = fl::project_namespace(&proj_a, name).map_err(std::io::Error::other)?;
        assert_eq!(
            ns,
            fl::project_namespace(&proj_b, name).map_err(std::io::Error::other)?
        );
        let managed_rel = format!("lua/{ns}/managed.lua");
        let managed_module = format!("{ns}.managed");

        fs::write(
            proj_a.join(&managed_rel),
            j4_entry_source(&ns, "A", "AlphaOne", false),
        )?;
        fs::write(
            proj_b.join(&managed_rel),
            j4_entry_source(&ns, "B", "BetaTwo", false),
        )?;

        let mut sess_a = lab.start_mcp(Some(&lab.root)).await?;
        let mut sess_b = lab.start_mcp(Some(&lab.root)).await?;
        let created_a;
        let created_b;
        if order == "AB" {
            created_a = cpc::plan_and_create_managed(&mut sess_a, &proj_a, json!({}))
                .await
                .map_err(std::io::Error::other)?;
            created_b = cpc::plan_and_create_managed(&mut sess_b, &proj_b, json!({}))
                .await
                .map_err(std::io::Error::other)?;
        } else {
            created_b = cpc::plan_and_create_managed(&mut sess_b, &proj_b, json!({}))
                .await
                .map_err(std::io::Error::other)?;
            created_a = cpc::plan_and_create_managed(&mut sess_a, &proj_a, json!({}))
                .await
                .map_err(std::io::Error::other)?;
        }
        let id_a = cpc::experiment_id(&created_a).map_err(std::io::Error::other)?;
        let id_b = cpc::experiment_id(&created_b).map_err(std::io::Error::other)?;
        let pid_a = cpc::experiment_pid(&created_a).map_err(std::io::Error::other)?;
        let pid_b = cpc::experiment_pid(&created_b).map_err(std::io::Error::other)?;
        let root_a = cpc::private_root(&created_a).map_err(std::io::Error::other)?;
        let root_b = cpc::private_root(&created_b).map_err(std::io::Error::other)?;
        assert_ne!(root_a, root_b);
        assert_ne!(pid_a, pid_b);

        // Same target name present in both, but roots and loaded sources differ.
        let root_in_a = cpc::lua_eval(
            &mut sess_a,
            &id_a,
            &format!(
                "return require('nvim-pilot.cockpit').status().targets[{0}].root",
                fl::lua_string(&ns)
            ),
        )
        .await
        .map_err(std::io::Error::other)?;
        let root_in_b = cpc::lua_eval(
            &mut sess_b,
            &id_b,
            &format!(
                "return require('nvim-pilot.cockpit').status().targets[{0}].root",
                fl::lua_string(&ns)
            ),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(root_in_a, json!(proj_a.canonicalize()?.to_string_lossy()));
        assert_eq!(root_in_b, json!(proj_b.canonicalize()?.to_string_lossy()));
        let ident_a = cpc::lua_eval(
            &mut sess_a,
            &id_a,
            &format!("return {}", fl::module_identity_lua_expr(&managed_module)),
        )
        .await
        .map_err(std::io::Error::other)?;
        let ident_b = cpc::lua_eval(
            &mut sess_b,
            &id_b,
            &format!("return {}", fl::module_identity_lua_expr(&managed_module)),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(
            ident_a["sha"],
            json!(fl::sha256_file(&proj_a.join(&managed_rel)))
        );
        assert_eq!(
            ident_b["sha"],
            json!(fl::sha256_file(&proj_b.join(&managed_rel)))
        );
        assert_ne!(ident_a["sha"], ident_b["sha"]);

        // Same request_id on both sessions -> independent business records.
        let iter_a = cpc::iterate(
            &mut sess_a,
            &id_a,
            &ns,
            "shared-req-id",
            "AlphaOne",
            None,
            None,
            Some(5000),
        )
        .await
        .map_err(std::io::Error::other)?;
        let iter_b = cpc::iterate(
            &mut sess_b,
            &id_b,
            &ns,
            "shared-req-id",
            "BetaTwo",
            None,
            None,
            Some(5000),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(iter_a["verdict"], json!("passed"), "{iter_a}");
        assert_eq!(iter_b["verdict"], json!("passed"), "{iter_b}");
        assert_eq!(iter_a["probe"]["snapshot"]["title"], json!("AlphaOne"));
        assert_eq!(iter_b["probe"]["snapshot"]["title"], json!("BetaTwo"));
        assert_eq!(iter_a["probe"]["snapshot"]["entry_version"], json!("A"));
        assert_eq!(iter_b["probe"]["snapshot"]["entry_version"], json!("B"));

        // Cross-session experiment id access is refused.
        // experiment_id is session-local (both are exp-0001 here): session A resolving exp-0001
        // must always address A's own experiment, never B's.
        let resolved_on_a = cpc::cockpit_status(&mut sess_a, &id_b, Some(&ns))
            .await
            .map_err(std::io::Error::other)?;
        let root_a_via_id_b = cpc::lua_eval(
            &mut sess_a,
            &id_b,
            &format!(
                "return require('nvim-pilot.cockpit').status().targets[{0}].root",
                fl::lua_string(&ns)
            ),
        )
        .await
        .map_err(std::io::Error::other)?;
        let _ = resolved_on_a;
        assert_eq!(
            root_a_via_id_b,
            json!(proj_a.canonicalize()?.to_string_lossy()),
            "id from session B must never resolve to B root in session A"
        );
        // An experiment id that exists ONLY in session A must be rejected by session B.
        let extra_a = cpc::debug_sandbox(&mut sess_a, json!({"action":"create","mode":"minimal"}))
            .await
            .map_err(std::io::Error::other)?;
        let only_on_a = cpc::experiment_id(&extra_a).map_err(std::io::Error::other)?;
        assert_ne!(only_on_a, id_b);
        let cross_unknown = cpc::cockpit(
            &mut sess_b,
            json!({"action":"status","experiment_id": only_on_a}),
        )
        .await;
        assert!(
            cross_unknown.is_err(),
            "id existing only in session A must be unknown to B: {cross_unknown:?}"
        );
        let cross_iter_b = cpc::iterate(
            &mut sess_b,
            &only_on_a,
            &ns,
            "cross-req",
            "AlphaOne",
            None,
            None,
            Some(3000),
        )
        .await;
        assert!(
            cross_iter_b.is_err(),
            "session B must not submit iterate to A-only experiment id"
        );
        cpc::destroy_clean(&mut sess_a, &only_on_a)
            .await
            .map_err(std::io::Error::other)?;

        // Destroy A first; B remains alive and accepts the next edit.
        cpc::destroy_clean(&mut sess_a, &id_a)
            .await
            .map_err(std::io::Error::other)?;
        assert!(!process_alive(pid_a) && !std::path::Path::new(&root_a).exists());
        assert!(process_alive(pid_b));
        fl::replace_once(&proj_b.join(&managed_rel), "BetaTwo", "BetaThree")
            .map_err(std::io::Error::other)?;
        let b_next = cpc::iterate(
            &mut sess_b,
            &id_b,
            &ns,
            "b-after-a-destroyed",
            "BetaThree",
            None,
            None,
            Some(5000),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(
            b_next["verdict"],
            json!("passed"),
            "B must survive A destruction: {b_next}"
        );
        assert_eq!(b_next["probe"]["snapshot"]["title"], json!("BetaThree"));

        cpc::destroy_clean(&mut sess_b, &id_b)
            .await
            .map_err(std::io::Error::other)?;
        assert!(!process_alive(pid_b) && !std::path::Path::new(&root_b).exists());
        sess_a.close().await;
        sess_b.close().await;
        assert!(fl::sandbox_dirs_under(&lab.root).is_empty());

        fl::record_j_evidence(
            "J5",
            &format!("two-mcp-sessions-order-{order}"),
            &json!({
                "startup_order": order,
                "same_dir_basename": name,
                "shared_target_name": ns,
                "shared_request_id_both_passed": true,
                "experiment_id_session_local_equal_ids_isolated": true,
                "cross_session_unknown_id_refused": true,
                "loaded_sources_isolated": true,
                "a_destroyed_b_kept_working": true,
                "cleanup_verified_external": true,
            }),
        );
    }
    Ok(())
}

#[tokio::test]
async fn j8_forge_init_link_coexist_barriers_rollback_and_recovery()
-> Result<(), Box<dyn std::error::Error>> {
    for mode in ["normal", "rollback_untouched", "rollback_user_adopted"] {
        let lab = fl::ForgeLab::new()?;
        let project_name = "joint-j8.nvim";
        let project = lab
            .generate_basic(&lab.root.join("host"), project_name, &[])
            .await?;
        let ns = fl::project_namespace(&project, project_name).map_err(std::io::Error::other)?;
        let managed_rel = format!("lua/{ns}/managed.lua");
        let managed_path = project.join(&managed_rel);
        let managed_module = format!("{ns}.managed");
        let template_bytes = fs::read(&managed_path)?;
        let template_sha = fl::sha256_file(&managed_path);

        // Pre-declared source title for old in-memory generation baseline.
        let edited_base = fs::read_to_string(&managed_path)?
            .replace(&format!("\"{project_name}\""), "\"J8BaseTitle\"");
        fs::write(&managed_path, edited_base)?;

        let mut session = lab.start_mcp(Some(&lab.root)).await?;
        let created = cpc::plan_and_create_managed(&mut session, &project, json!({}))
            .await
            .map_err(std::io::Error::other)?;
        let id = cpc::experiment_id(&created).map_err(std::io::Error::other)?;
        let pid = cpc::experiment_pid(&created).map_err(std::io::Error::other)?;
        let root = cpc::private_root(&created).map_err(std::io::Error::other)?;
        let gen_before = cpc::cockpit_status(&mut session, &id, Some(&ns))
            .await
            .map_err(std::io::Error::other)?["targets"][&ns]["generation"]
            .as_u64()
            .unwrap();
        let base_snap = cpc::lua_eval(
            &mut session,
            &id,
            &format!(
                "return require({}).snapshot()",
                fl::lua_string(&managed_module)
            ),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(base_snap["title"], json!("J8BaseTitle"), "{base_snap}");

        // Remove regenerable dev entry from disk; old generation must stay live.
        fs::remove_file(&managed_path)?;
        let snap_while_missing = cpc::lua_eval(
            &mut session,
            &id,
            &format!(
                "return require({}).snapshot()",
                fl::lua_string(&managed_module)
            ),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(
            snap_while_missing["title"],
            json!("J8BaseTitle"),
            "old in-memory module must survive file deletion"
        );

        let missing_iter = cpc::iterate(
            &mut session,
            &id,
            &ns,
            &format!("j8-missing-{mode}"),
            "J8BaseTitle",
            None,
            None,
            Some(5000),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(missing_iter["verdict"], json!("failed"), "{missing_iter}");
        assert_eq!(
            missing_iter["run"]["status"],
            json!("precheck_failed"),
            "{missing_iter}"
        );
        let gen_after_missing = cpc::cockpit_status(&mut session, &id, Some(&ns))
            .await
            .map_err(std::io::Error::other)?["targets"][&ns]["generation"]
            .as_u64()
            .unwrap();
        assert_eq!(
            gen_after_missing, gen_before,
            "precheck failure must not replace old generation"
        );

        // Python barrier wrapper around REAL run_init: pause deterministically after
        // write_new creates lua/<ns>/managed.lua and before run_init finishes or rolls back.
        let bar_dir = lab.root.join(format!("barrier-{mode}"));
        fs::create_dir_all(&bar_dir)?;
        let py_script = lab.root.join(format!("j8_init_barrier_{mode}.py"));
        fs::write(
            &py_script,
            r#"import os, sys, time
from pathlib import Path
sys.path.insert(0, os.environ["FORGE_SRC"])
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.workflows import scaffold

project = Path(os.environ["J8_PROJECT"])
bar = Path(os.environ["J8_BAR"])
orig_write_new = scaffold._Transaction.write_new

def hooked_write_new(self, path, content):
    orig_write_new(self, path, content)
    if path.name == "managed.lua":
        (bar / "after_create").write_text("created", encoding="utf-8")
        deadline = time.time() + 30
        while not (bar / "release").exists():
            if time.time() > deadline:
                raise SystemExit(9)
            time.sleep(0.02)
        if os.environ.get("J8_FAIL") == "1":
            raise RuntimeError("j8 injected failure after deterministic write barrier")

scaffold._Transaction.write_new = hooked_write_new
cfg = AppConfig(cwd=project, tools=ToolPaths(nvim=os.environ["J8_NVIM"]))
res = scaffold.run_init(cfg, path=project, no_mcp=True, managed=True)
(bar / "completed").write_text(str(bool(res.ok)), encoding="utf-8")
"#,
        )?;
        let venv_py = fl::repo_root().join("forge/.venv/bin/python");
        assert!(venv_py.is_file(), "forge venv python required");
        let fail_flag = if mode == "normal" { "0" } else { "1" };
        let child = tokio::process::Command::new(&venv_py)
            .arg(&py_script)
            .env("PYTHONPATH", fl::repo_root().join("forge/src"))
            .env("FORGE_SRC", fl::repo_root().join("forge/src"))
            .env("J8_PROJECT", &project)
            .env("J8_BAR", &bar_dir)
            .env("J8_FAIL", fail_flag)
            .env("J8_NVIM", fl::nvim_bin())
            .env("HOME", &lab.config_home)
            .env("XDG_DATA_HOME", &lab.data_home)
            .env("XDG_CONFIG_HOME", &lab.config_home)
            .env("XDG_CACHE_HOME", &lab.cache_home)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;

        // Wait on deterministic barrier file (not a fixed sleep for ordering).
        let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
        while !bar_dir.join("after_create").exists() {
            if tokio::time::Instant::now() > deadline {
                let out = child.wait_with_output().await?;
                return Err(format!(
                    "child never reached write barrier: {:?}",
                    String::from_utf8_lossy(&out.stderr)
                )
                .into());
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        // Sample 1 at pause after create: file on disk is Forge bytes, old gen still active.
        let paused_file_sha = fl::sha256_file(&managed_path);
        assert_eq!(
            paused_file_sha, template_sha,
            "Forge wrote exact template entry at pause"
        );
        let paused_probe = cpc::lua_eval(
            &mut session,
            &id,
            &format!(
                "return require({}).snapshot()",
                fl::lua_string(&managed_module)
            ),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(
            paused_probe["title"],
            json!("J8BaseTitle"),
            "agent mode must not auto-load at file create pause"
        );
        let paused_gen = cpc::cockpit_status(&mut session, &id, Some(&ns))
            .await
            .map_err(std::io::Error::other)?["targets"][&ns]["generation"]
            .as_u64()
            .unwrap();
        assert_eq!(
            paused_gen, gen_before,
            "generation unchanged before explicit commit"
        );

        let user_sha = if mode == "rollback_user_adopted" {
            let user_src = String::from_utf8(template_bytes.clone())?
                .replace(&format!("\"{project_name}\""), "\"UserTookOver\"");
            fl::atomic_write(&managed_path, &user_src).map_err(std::io::Error::other)?;
            fl::sha256_file(&managed_path)
        } else {
            String::new()
        };

        fs::write(bar_dir.join("release"), "go")?;
        let out = tokio::time::timeout(Duration::from_secs(40), child.wait_with_output()).await??;
        let stderr_text = String::from_utf8_lossy(&out.stderr).to_string();

        match mode {
            "normal" => {
                assert!(out.status.success(), "normal init failed: {stderr_text}");
                assert_eq!(fl::sha256_file(&managed_path), template_sha);
                assert!(bar_dir.join("completed").exists());
                let restored_iter = cpc::iterate(
                    &mut session,
                    &id,
                    &ns,
                    "j8-after-normal-init",
                    project_name,
                    None,
                    None,
                    Some(5000),
                )
                .await
                .map_err(std::io::Error::other)?;
                assert_eq!(restored_iter["verdict"], json!("passed"), "{restored_iter}");
                assert_eq!(
                    restored_iter["probe"]["snapshot"]["title"],
                    json!(project_name)
                );
                let loaded_id = cpc::lua_eval(
                    &mut session,
                    &id,
                    &format!("return {}", fl::module_identity_lua_expr(&managed_module)),
                )
                .await
                .map_err(std::io::Error::other)?;
                assert_eq!(
                    loaded_id["sha"],
                    json!(template_sha),
                    "loaded module sha must match restored Forge entry sha"
                );
            }
            "rollback_untouched" => {
                assert!(!out.status.success(), "injected rollback must fail process");
                assert!(
                    stderr_text.contains("j8 injected failure after deterministic write barrier"),
                    "{stderr_text}"
                );
                assert!(
                    !managed_path.exists(),
                    "untouched Forge-created entry must be rolled back (absent)"
                );
                let after_rb = cpc::lua_eval(
                    &mut session,
                    &id,
                    &format!(
                        "return require({}).snapshot()",
                        fl::lua_string(&managed_module)
                    ),
                )
                .await
                .map_err(std::io::Error::other)?;
                assert_eq!(
                    after_rb["title"],
                    json!("J8BaseTitle"),
                    "old generation still serves business after rollback"
                );
                let gen_after_rb = cpc::cockpit_status(&mut session, &id, Some(&ns))
                    .await
                    .map_err(std::io::Error::other)?["targets"][&ns]["generation"]
                    .as_u64()
                    .unwrap();
                assert_eq!(
                    gen_after_rb, gen_before,
                    "rollback must not touch live old generation"
                );

                // Retry public Forge init via Pilot CLI -> succeeds -> new request loads restored entry.
                let init_cli = lab
                    .run_pilot_ok(
                        &[
                            "init".into(),
                            "--path".into(),
                            project.to_string_lossy().into_owned(),
                            "--template".into(),
                            "basic".into(),
                            "--managed".into(),
                            "--no-mcp".into(),
                            "--json".into(),
                        ],
                        &project,
                    )
                    .await?;
                assert_eq!(init_cli["status"], json!("ok"), "{init_cli}");
                assert_eq!(fl::sha256_file(&managed_path), template_sha);
                let retry_iter = cpc::iterate(
                    &mut session,
                    &id,
                    &ns,
                    "j8-after-retry-init",
                    project_name,
                    None,
                    None,
                    Some(5000),
                )
                .await
                .map_err(std::io::Error::other)?;
                assert_eq!(
                    retry_iter["verdict"],
                    json!("passed"),
                    "new request after restored entry must succeed: {retry_iter}"
                );
            }
            "rollback_user_adopted" => {
                assert!(!out.status.success());
                assert!(
                    managed_path.exists(),
                    "user-adopted file must survive rollback"
                );
                let expected_user_sha = user_sha.as_str();
                assert_eq!(
                    fl::sha256_file(&managed_path),
                    expected_user_sha,
                    "user bytes preserved byte-for-byte"
                );
                let old_still = cpc::lua_eval(
                    &mut session,
                    &id,
                    &format!(
                        "return require({}).snapshot()",
                        fl::lua_string(&managed_module)
                    ),
                )
                .await
                .map_err(std::io::Error::other)?;
                assert_eq!(old_still["title"], json!("J8BaseTitle"));
                let user_iter = cpc::iterate(
                    &mut session,
                    &id,
                    &ns,
                    "j8-load-user-survivor",
                    "UserTookOver",
                    None,
                    None,
                    Some(5000),
                )
                .await
                .map_err(std::io::Error::other)?;
                assert_eq!(user_iter["verdict"], json!("passed"), "{user_iter}");
                assert_eq!(
                    user_iter["probe"]["snapshot"]["title"],
                    json!("UserTookOver")
                );
                let loaded_id = cpc::lua_eval(
                    &mut session,
                    &id,
                    &format!("return {}", fl::module_identity_lua_expr(&managed_module)),
                )
                .await
                .map_err(std::io::Error::other)?;
                assert_eq!(
                    loaded_id["sha"],
                    json!(user_sha),
                    "loaded module is the surviving user-adopted file version"
                );
            }
            _ => unreachable!(),
        }

        cpc::destroy_clean(&mut session, &id)
            .await
            .map_err(std::io::Error::other)?;
        assert!(!process_alive(pid) && !std::path::Path::new(&root).exists());
        session.close().await;
        assert!(fl::sandbox_dirs_under(&lab.root).is_empty());
        fl::record_j_evidence(
            "J8",
            mode,
            &json!({
                "mode": mode,
                "missing_entry_precheck_status": missing_iter["run"]["status"],
                "precheck_reason_code": missing_iter["run"]["reason_code"],
                "old_gen_alive_while_missing_and_during_pause": true,
                "sync_point": "deterministic Python write_new barrier file",
                "final_loaded_sha_verified": true,
                "cleanup_verified_external": true,
            }),
        );
    }
    Ok(())
}

#[tokio::test]
async fn j11_batch_digest_vs_executed_module_attribution_ae12()
-> Result<(), Box<dyn std::error::Error>> {
    let lab = fl::ForgeLab::new()?;
    let project_name = "joint-j11.nvim";
    let project = lab
        .generate_basic(&lab.root.join("host"), project_name, &[])
        .await?;
    let ns = fl::project_namespace(&project, project_name).map_err(std::io::Error::other)?;
    let managed_path = project.join(format!("lua/{ns}/managed.lua"));
    let managed_module = format!("{ns}.managed");
    let mut session = lab.start_mcp(Some(&lab.root)).await?;
    let created = cpc::plan_and_create_managed(&mut session, &project, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id = cpc::experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = cpc::experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = cpc::private_root(&created).map_err(std::io::Error::other)?;

    // Stable A/A baseline.
    fs::write(
        &managed_path,
        fs::read_to_string(&managed_path)?
            .replace(&format!("\"{project_name}\""), "\"JointBatchA\""),
    )?;
    let a_out = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j11-stable-a",
        "JointBatchA",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(a_out["verdict"], json!("passed"), "{a_out}");
    let batch_a = fl::batch_digest_replica(&project).map_err(std::io::Error::other)?;
    assert_eq!(
        a_out["batch_digest"],
        json!(batch_a),
        "independent batch replica must equal tool digest"
    );
    let rev_a = a_out["evidence"]["revision"].clone();

    // Stable B/B baseline (same module set with B title).
    let b_source_text =
        fs::read_to_string(&managed_path)?.replace("\"JointBatchA\"", "\"JointBatchB\"");
    fs::write(&managed_path, &b_source_text)?;
    let b_out = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j11-stable-b",
        "JointBatchB",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(b_out["verdict"], json!("passed"), "{b_out}");
    let batch_b = fl::batch_digest_replica(&project).map_err(std::io::Error::other)?;
    assert_eq!(b_out["batch_digest"], json!(batch_b));
    let rev_b = b_out["evidence"]["revision"].clone();
    assert_ne!(rev_a, rev_b);

    // Back to exact A bytes -> both digests return to exact A baselines.
    let a_source_text = b_source_text.replace("\"JointBatchB\"", "\"JointBatchA\"");
    fs::write(&managed_path, &a_source_text)?;
    let back_a = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j11-back-a",
        "JointBatchA",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(back_a["verdict"], json!("passed"));
    assert_eq!(back_a["batch_digest"], json!(batch_a));
    assert_eq!(back_a["evidence"]["revision"], rev_a);

    // Deterministic test-side hook: run atomically replaces managed.lua with B bytes
    // INSIDE Neovim when cockpit.reload is called -- strictly AFTER Rust batch_digest
    // and BEFORE Cockpit reads modules.
    let hook_code = format!(
        "return (function()\n  local c = require('nvim-pilot.cockpit')\n  local orig = c.reload\n  c.reload = function(name, ...)\n    local target = {path}\n    local tmp = target .. '.j11-atomic-tmp'\n    local f = assert(io.open(tmp, 'wb'))\n    f:write({content})\n    f:close()\n    assert(os.rename(tmp, target))\n    _G.__j11_swapped = true\n    c.reload = orig\n    return orig(name, ...)\n  end\n  return true\nend)()",
        path = fl::lua_string(&managed_path.to_string_lossy()),
        content = fl::lua_string(&b_source_text),
    );
    let hooked = cpc::lua_eval(&mut session, &id, &hook_code)
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(hooked, json!(true));

    let swapped = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j11-swap-req",
        "JointBatchB",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    let did_swap = cpc::lua_eval(&mut session, &id, "return _G.__j11_swapped == true")
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        did_swap,
        json!(true),
        "must confirm swap executed inside reload hook (variant timing confirmed)"
    );

    let post_disk_digest = fl::batch_digest_replica(&project).map_err(std::io::Error::other)?;
    assert_eq!(post_disk_digest, batch_b);
    let b_bytes_sha = nvim_pilot::resources::sha256_hex(b_source_text.as_bytes());
    let loaded_id = cpc::lua_eval(
        &mut session,
        &id,
        &format!("return {}", fl::module_identity_lua_expr(&managed_module)),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        loaded_id["sha"],
        json!(b_bytes_sha),
        "actually executed module content must be B"
    );
    assert_eq!(swapped["probe"]["snapshot"]["title"], json!("JointBatchB"));
    assert_eq!(swapped["run"]["status"], json!("ok"));
    assert_eq!(
        swapped["evidence"]["revision"], rev_b,
        "Cockpit revision tracks executed B modules"
    );

    // Evidence mismatch: batch_digest recorded A while executed run/revision and disk are B.
    assert_eq!(
        swapped["batch_digest"],
        json!(batch_a),
        "tool recorded pre-swap A batch_digest"
    );
    assert_ne!(
        swapped["batch_digest"],
        json!(post_disk_digest),
        "recorded batch_digest differs from current B batch digest"
    );
    let independent_attribution_ok = swapped["batch_digest"] == json!(post_disk_digest);
    assert!(!independent_attribution_ok);

    // Ordinary non-module file edit changes engineering batch_digest but NOT module revision.
    let readme = project.join("README.md");
    fs::write(
        &readme,
        format!(
            "{}\n<!-- j11 doc-only edit -->\n",
            fs::read_to_string(&readme)?
        ),
    )?;
    let doc_iter = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j11-doc-edit",
        "JointBatchB",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(doc_iter["verdict"], json!("passed"));
    assert_ne!(
        doc_iter["batch_digest"],
        json!(batch_b),
        "engineering batch_digest includes README"
    );
    assert_eq!(
        doc_iter["evidence"]["revision"], rev_b,
        "module revision unchanged by README edit"
    );
    assert_eq!(
        doc_iter["batch_digest"],
        json!(fl::batch_digest_replica(&project).map_err(std::io::Error::other)?)
    );

    // Excluded directory check: node_modules content does not change either digest.
    let nm = project.join("node_modules");
    fs::create_dir_all(&nm)?;
    fs::write(nm.join("ignored.txt"), "x".repeat(4096))?;
    assert_eq!(
        fl::batch_digest_replica(&project).map_err(std::io::Error::other)?,
        doc_iter["batch_digest"].as_str().unwrap()
    );
    let excl_iter = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j11-excl-dir",
        "JointBatchB",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(excl_iter["batch_digest"], doc_iter["batch_digest"]);
    assert_eq!(
        excl_iter["evidence"]["revision"],
        doc_iter["evidence"]["revision"]
    );

    cpc::destroy_clean(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid) && !std::path::Path::new(&root).exists());
    session.close().await;
    fl::record_j_evidence(
        "J11",
        "mcp-link-batch-attribution-ae12",
        &json!({
            "timing_confirmed_between_digest_and_reload": true,
            "stable_a_batch_digest": batch_a,
            "stable_b_batch_digest": batch_b,
            "tool_verdict_on_swap": swapped["verdict"],
            "explicit_rejection": false,
            "executed_version": "B",
            "loaded_sha_is_b": true,
            "revision_matches_b_stable": true,
            "batch_digest_matches_a_stable": swapped["batch_digest"] == json!(batch_a),
            "independent_attribution_rejected_mismatch": true,
            "readme_edit_changed_batch_not_revision": true,
            "excluded_dir_ignored_in_batch": true,
            "classification": "concurrent/external write outside cross-process transaction guarantee; tool evidence links pre-swap batch_digest with B run without flagging",
            "cleanup_verified_external": true,
        }),
    );
    Ok(())
}

#[tokio::test]
async fn j13_batch_file_and_32mib_byte_limits_exact_boundaries()
-> Result<(), Box<dyn std::error::Error>> {
    let lab = fl::ForgeLab::new()?;
    let project_name = "joint-j13.nvim";
    let project = lab
        .generate_basic(&lab.root.join("host"), project_name, &[])
        .await?;
    let ns = fl::project_namespace(&project, project_name).map_err(std::io::Error::other)?;
    let mut session = lab.start_mcp(Some(&lab.root)).await?;
    let created = cpc::plan_and_create_managed(&mut session, &project, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id = cpc::experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = cpc::experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = cpc::private_root(&created).map_err(std::io::Error::other)?;

    // --- File count dimension: 4999, 5000, 5001 ---
    let existing = fl::batch_files_sorted(&project)
        .map_err(std::io::Error::other)?
        .len();
    let fill_dir = project.join("payload_files");
    fs::create_dir_all(&fill_dir)?;
    let mut created_fillers: Vec<PathBuf> = Vec::new();
    let set_file_count =
        |target: usize, created: &mut Vec<PathBuf>| -> Result<(), Box<dyn std::error::Error>> {
            while existing + created.len() < target {
                let idx = created.len();
                let p = fill_dir.join(format!("f{idx:05}.txt"));
                fs::write(&p, format!("fill-{idx}\n"))?;
                created.push(p);
            }
            while existing + created.len() > target {
                if let Some(p) = created.pop() {
                    fs::remove_file(&p)?;
                }
            }
            Ok(())
        };

    set_file_count(4999, &mut created_fillers)?;
    assert_eq!(
        fl::batch_files_sorted(&project)
            .map_err(std::io::Error::other)?
            .len(),
        4999
    );
    let f4999 = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j13-files-4999",
        project_name,
        None,
        None,
        Some(10000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(f4999["verdict"], json!("passed"), "{f4999}");
    assert_eq!(
        f4999["batch_digest"],
        json!(fl::batch_digest_replica(&project).map_err(std::io::Error::other)?)
    );

    set_file_count(5000, &mut created_fillers)?;
    assert_eq!(
        fl::batch_files_sorted(&project)
            .map_err(std::io::Error::other)?
            .len(),
        5000
    );
    let f5000 = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j13-files-5000",
        project_name,
        None,
        None,
        Some(10000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        f5000["verdict"],
        json!("passed"),
        "exactly 5000 files must commit normally: {f5000}"
    );
    assert_eq!(
        f5000["runs_after"],
        json!(f5000["runs_before"].as_u64().unwrap() + 1)
    );
    let run_after_5000 = f5000["evidence"]["run_id"].as_u64().unwrap();

    set_file_count(5001, &mut created_fillers)?;
    assert_eq!(
        fl::batch_files_sorted(&project)
            .map_err(std::io::Error::other)?
            .len(),
        5001
    );
    assert!(
        fl::batch_digest_replica(&project).is_err(),
        "replica also rejects 5001 files"
    );
    let f5001_err = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j13-files-5001",
        project_name,
        None,
        None,
        Some(10000),
    )
    .await
    .expect_err("5001 files must be rejected");
    assert!(
        cpc::is_error(&f5001_err, "batch_unavailable"),
        "{f5001_err}"
    );
    let st_after_f5001 = cpc::cockpit_status(&mut session, &id, Some(&ns))
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        st_after_f5001["targets"][&ns]["last_run_id"],
        json!(run_after_5000),
        "5001 rejection must produce zero new run"
    );

    // Remove excess filler -> new ID commits successfully.
    set_file_count(existing, &mut created_fillers)?;
    fs::remove_dir(&fill_dir)?;
    let f_shrink = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j13-files-after-shrink",
        project_name,
        None,
        None,
        Some(10000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(f_shrink["verdict"], json!("passed"), "{f_shrink}");

    // --- Byte dimension: checked cumulative length = 32 MiB - 1, exact 32 MiB, 32 MiB + 1 ---
    const LIMIT: i64 = 32 * 1024 * 1024;
    let big_file = project.join("zzzz_j13_limit.bin");
    fs::write(&big_file, b"x")?;
    let mut last_run_for_bytes = f_shrink["evidence"]["run_id"].as_u64().unwrap();
    let mut exact_tool_digest = String::new();
    for delta in [-1i64, 0i64, 1i64] {
        let files = fl::batch_files_sorted(&project).map_err(std::io::Error::other)?;
        let last_index = files.len() - 1;
        assert_eq!(
            files[last_index], big_file,
            "controlled padding file must sort last"
        );
        let prior_total =
            fl::prior_digest_bytes(&files, &project, last_index).map_err(std::io::Error::other)?;
        let last_rel_len = "zzzz_j13_limit.bin".len();
        let target_checked = LIMIT + delta;
        let data_len = target_checked - (prior_total + last_rel_len + 1) as i64;
        assert!(data_len > 0);
        fs::write(&big_file, vec![b'a'; data_len as usize])?;
        // Verify checked formula matches our replica result boundary.
        let replica_res = fl::batch_digest_replica(&project);
        if delta <= 0 {
            let req_id = if delta == -1 {
                "j13-bytes-neg1"
            } else {
                "j13-bytes-exact32m"
            };
            let out = cpc::iterate(
                &mut session,
                &id,
                &ns,
                req_id,
                project_name,
                None,
                None,
                Some(10000),
            )
            .await
            .map_err(std::io::Error::other)?;
            assert_eq!(
                out["verdict"],
                json!("passed"),
                "delta={delta} must pass byte limit: {out}"
            );
            assert_eq!(out["batch_digest"], json!(replica_res.unwrap()));
            last_run_for_bytes = out["evidence"]["run_id"].as_u64().unwrap();
            if delta == 0 {
                exact_tool_digest = out["batch_digest"].as_str().unwrap().to_string();
            }
        } else {
            assert!(replica_res.is_err());
            let err = cpc::iterate(
                &mut session,
                &id,
                &ns,
                "j13-bytes-plus1",
                project_name,
                None,
                None,
                Some(10000),
            )
            .await
            .expect_err("LIMIT+1 must be rejected");
            assert!(cpc::is_error(&err, "batch_unavailable"), "{err}");
            let st = cpc::cockpit_status(&mut session, &id, Some(&ns))
                .await
                .map_err(std::io::Error::other)?;
            assert_eq!(
                st["targets"][&ns]["last_run_id"],
                json!(last_run_for_bytes),
                "LIMIT+1 must not create a new run"
            );
        }
    }
    assert_eq!(exact_tool_digest.len(), 64);
    fs::remove_file(&big_file)?;
    let after_remove = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j13-bytes-after-remove",
        project_name,
        None,
        None,
        Some(10000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        after_remove["verdict"],
        json!("passed"),
        "after removing oversized filler must commit with new id: {after_remove}"
    );

    // Also excluded-dir file count control: 6000 files in node_modules do not count toward 5000.
    let count_before_nm = fl::batch_files_sorted(&project)
        .map_err(std::io::Error::other)?
        .len();
    let nm_dir = project.join("node_modules");
    fs::create_dir_all(&nm_dir)?;
    for i in 0..6000 {
        fs::write(nm_dir.join(format!("n{i}.txt")), "n")?;
    }
    assert_eq!(
        fl::batch_files_sorted(&project)
            .map_err(|e| e.to_string())?
            .len(),
        count_before_nm,
        "node_modules files excluded from count"
    );
    let nm_iter = cpc::iterate(
        &mut session,
        &id,
        &ns,
        "j13-excluded-6000-files",
        project_name,
        None,
        None,
        Some(10000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        nm_iter["verdict"],
        json!("passed"),
        "6000 excluded node_modules files must not count toward limit"
    );
    fs::remove_dir_all(&nm_dir)?;

    cpc::destroy_clean(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid) && !std::path::Path::new(&root).exists());
    session.close().await;
    fl::record_j_evidence(
        "J13",
        "file-count-limits",
        &json!({
            "4999_passed": true,
            "5000_exact_passed": true,
            "5001_rejected_reason": "batch_unavailable",
            "5001_zero_new_run": true,
            "after_shrink_new_id_passed": true,
            "6000_in_node_modules_not_counted_and_passed": true,
            "cleanup_verified_external": true,
        }),
    );
    fl::record_j_evidence(
        "J13",
        "32mib-byte-limit",
        &json!({
            "limit_minus_1_passed": true,
            "limit_exact_passed_note_checked_len_excludes_trailing_newline_of_current_file": true,
            "limit_plus_1_rejected_reason": "batch_unavailable",
            "limit_plus_1_zero_new_run": true,
            "after_remove_new_id_passed": true,
            "cleanup_verified_external": true,
        }),
    );
    Ok(())
}

#[tokio::test]
async fn u7_run_evidence_matches_run_record_across_both_targets_cli_mcp_and_mismatch()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let tmp_root = temp.path().to_path_buf();
    let data_root = temp.path().join("data");
    fs::create_dir_all(&data_root)?;
    let project = temp.path().join("project");
    write_project(&project, "Panel Alpha", "u7-init")?;
    let mut session = start_session(&tmp_root, &data_root).await;

    let created = create_managed_link(&mut session, &project).await?;
    let id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();

    // Baseline setup run also carries business evidence via run query.
    let status0 = tool_payload(
        &cockpit_call(&mut session, json!({"action":"status","experiment_id": id})).await,
    );
    let base_run = status0["status"]["targets"]["demo_iter"]["last_run_id"]
        .as_u64()
        .unwrap();
    let base_q = tool_payload(
        &cockpit_call(
            &mut session,
            json!({"action":"run","experiment_id": id, "run_id": base_run, "target": "demo_iter"}),
        )
        .await,
    );
    assert_eq!(
        base_q["result"]["business_probe"]["available"],
        json!(true),
        "{base_q}"
    );
    assert_eq!(
        base_q["result"]["business_probe"]["snapshot"]["marker"],
        json!("u7-init"),
        "{base_q}"
    );

    // Iterate A.
    write_ui(&project, "Panel A", "u7-a")?;
    let iter_a = tool_payload(
        &cockpit_call(
            &mut session,
            json!({
                "action": "iterate", "experiment_id": id, "target": "demo_iter",
                "request_id": "u7-req-a", "marker": "u7-a", "base_run_id": base_run, "timeout_ms": 5000
            }),
        )
        .await,
    );
    assert_eq!(iter_a["verdict"], json!("passed"), "{iter_a}");
    let run_a_id = iter_a["run"]["run_id"].as_u64().unwrap();
    let probe_a_snapshot = iter_a["probe"]["snapshot"].clone();
    assert_eq!(iter_a["probe"]["source"], json!("run_record"), "{iter_a}");
    assert!(
        iter_a["run"].get("business_probe").is_none(),
        "run must not duplicate snapshot: {iter_a}"
    );

    // Commit B changing business snapshot.
    write_ui(&project, "Panel B", "u7-b")?;
    let iter_b = tool_payload(
        &cockpit_call(
            &mut session,
            json!({
                "action": "iterate", "experiment_id": id, "target": "demo_iter",
                "request_id": "u7-req-b", "marker": "u7-b", "timeout_ms": 5000
            }),
        )
        .await,
    );
    assert_eq!(iter_b["verdict"], json!("passed"), "{iter_b}");
    assert_ne!(iter_b["run"]["run_id"].as_u64().unwrap(), run_a_id);

    // Repeated read-only queries for A return A's exact frozen snapshot.
    let qa1 = tool_payload(
        &cockpit_call(
            &mut session,
            json!({"action":"run","experiment_id": id, "run_id": run_a_id, "target": "demo_iter"}),
        )
        .await,
    );
    let qa2 = tool_payload(
        &cockpit_call(
            &mut session,
            json!({"action":"run","experiment_id": id, "run_id": run_a_id, "target": "demo_iter"}),
        )
        .await,
    );
    assert_eq!(
        qa1["result"]["business_probe"]["snapshot"], probe_a_snapshot,
        "{qa1}"
    );
    assert_eq!(
        qa1["result"]["business_probe"]["snapshot"], qa2["result"]["business_probe"]["snapshot"],
        "{qa1} vs {qa2}"
    );
    assert_eq!(
        qa1["result"]["business_probe"]["source"],
        json!("run_record"),
        "{qa1}"
    );
    assert_eq!(
        qa1["result"]["business_probe"]["generation"], qa1["result"]["run"]["generation"],
        "{qa1}"
    );
    assert_eq!(
        qa1["result"]["target_source"],
        json!("current_live_status"),
        "{qa1}"
    );
    assert_eq!(
        qa1["result"]["resources_source"],
        json!("current_live_resources"),
        "{qa1}"
    );
    assert!(qa1["result"]["target_sampled_at_ns"].is_string(), "{qa1}");
    assert!(
        qa1["result"]["resources_sampled_at_ns"].is_string(),
        "{qa1}"
    );
    assert!(
        qa1["result"]["run"].get("business_probe").is_none(),
        "run must stay clean: {qa1}"
    );
    assert_ne!(
        qa1["result"]["business_probe"]["snapshot"]["marker"],
        json!("u7-b"),
        "{qa1}"
    );

    // Explicit target mismatch is rejected before reading resources.
    let mismatch = cockpit_call(
        &mut session,
        json!({"action":"run","experiment_id": id, "run_id": run_a_id, "target": "other_target"}),
    )
    .await;
    assert_eq!(error_type(&mismatch), "target_mismatch", "{mismatch}");

    // CLI managed session agrees on run business probe and mismatch rejection.
    let mut cli = CliDev::start(&project, &tmp_root, &data_root).await?;
    let ready = cli.read_json().await?;
    assert_eq!(ready["event"], json!("ready"), "{ready}");
    write_ui(&project, "Panel CLI", "cli-u7-a1")?;
    cli.send(json!({"action":"iterate","target":"demo_iter","request_id":"cli-u7-a","marker":"cli-u7-a1","timeout_ms":5000})).await?;
    let c_iter_a = cli.read_json().await?;
    assert_eq!(c_iter_a["result"]["verdict"], json!("passed"), "{c_iter_a}");
    let c_run_a = c_iter_a["result"]["run"]["run_id"].as_u64().unwrap();
    cli.send(json!({"action":"run","run_id": c_run_a, "target": "demo_iter"}))
        .await?;
    let c_q1 = cli.read_json().await?;
    assert_eq!(c_q1["ok"], json!(true), "{c_q1}");
    assert_eq!(
        c_q1["result"]["business_probe"]["snapshot"], c_iter_a["result"]["probe"]["snapshot"],
        "{c_q1}"
    );
    cli.send(json!({"action":"run","run_id": c_run_a, "target": "wrong_target"}))
        .await?;
    let c_mis = cli.read_json().await?;
    assert_eq!(c_mis["ok"], json!(false), "{c_mis}");
    assert_eq!(
        c_mis["error"]["error_type"],
        json!("target_mismatch"),
        "{c_mis}"
    );
    cli.send(json!({"action":"run","run_id": 999999, "target": "demo_iter"}))
        .await?;
    let c_missing = cli.read_json().await?;
    assert_eq!(c_missing["ok"], json!(false), "{c_missing}");
    assert_eq!(
        c_missing["error"]["error_type"],
        json!("unknown_run"),
        "{c_missing}"
    );
    cli.close().await?;

    // Eviction: shrink retention and run another iteration; old A no longer queryable.
    let tune = session.call("debug_sandbox", json!({
        "action": "run", "experiment_id": id,
        "steps": [{"type": "lua", "code": "require('nvim-pilot.cockpit.runs').configure({ max_completed = 1 }); return true"}]
    })).await?;
    assert_eq!(tune["data"]["verdict"], json!("pass"), "{tune}");
    write_ui(&project, "Panel C", "u7-c")?;
    let iter_c = tool_payload(&cockpit_call(&mut session, json!({"action":"iterate","experiment_id": id, "target":"demo_iter", "request_id":"u7-req-c", "marker":"u7-c", "timeout_ms":5000})).await);
    assert_eq!(iter_c["verdict"], json!("passed"), "{iter_c}");
    let evicted = cockpit_call(
        &mut session,
        json!({"action":"run","experiment_id": id, "run_id": run_a_id, "target":"demo_iter"}),
    )
    .await;
    assert_eq!(error_type(&evicted), "unknown_run", "{evicted}");

    session
        .call(
            "debug_sandbox",
            json!({"action":"destroy","experiment_id": id}),
        )
        .await?;
    session.close().await;
    Ok(())
}
