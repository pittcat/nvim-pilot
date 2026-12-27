//! Managed Cockpit iteration verification tests (Plan 2 U4).
//!
//! These tests drive real stdio MCP servers and the explicit CLI managed dev
//! session (`nvim-pilot dev --managed`). External file edits happen in Rust,
//! outside the sandbox process.

mod common;

use std::fs;
use std::path::Path;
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
