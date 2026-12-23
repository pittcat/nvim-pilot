//! U7 explicit trace recording and offline CLI export tests.

mod common;

use std::process::Command;

use common::McpSession;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_nvim-pilot");

async fn start() -> McpSession {
    McpSession::start().await.expect("start MCP session")
}

async fn create_sandbox(session: &mut McpSession, extra: Value) -> String {
    let mut request = json!({"action": "create", "mode": "clean", "cols": 60, "rows": 12});
    if let (Some(map), Some(extra)) = (request.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            map.insert(key.clone(), value.clone());
        }
    }
    let created = session
        .call("debug_sandbox", request)
        .await
        .expect("create sandbox");
    created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn u7_explicit_trace_recording_exports_validated_offline_viewer()
-> Result<(), Box<dyn std::error::Error>> {
    let source = tempfile::Builder::new().suffix(".lua").tempfile()?;
    std::fs::write(
        source.path(),
        "local function close_callback()\n  error('TRACE-FAIL')\nend\nclose_callback()\n",
    )?;
    let copied_name = source
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    let mut session = start().await;
    let experiment = create_sandbox(
        &mut session,
        json!({"files": [source.path().display().to_string()]}),
    )
    .await;

    // plan -> digest/confirmation required by start
    let plan = session
        .call(
            "debug_trace_record",
            json!({
                "action": "plan",
                "experiment_id": experiment,
                "include_text_frames": true,
                "include_media": false,
                "ttl_ms": 60000,
                "max_bytes": 1048576,
                "max_events": 1000
            }),
        )
        .await?;
    assert_eq!(plan["data"]["confirmation_required"], json!(true), "{plan}");
    let plan_id = plan["data"]["plan_id"].as_str().unwrap().to_string();
    let digest = plan["data"]["trust_digest"].as_str().unwrap().to_string();
    assert_eq!(plan["data"]["scope"]["owned_experiment_only"], json!(true));

    let missing_confirm = session
        .call_response(
            "debug_trace_record",
            json!({
                "action": "start",
                "plan_id": plan_id,
                "trust_digest": digest
            }),
        )
        .await
        .expect_err("start must require confirmation");
    assert!(
        missing_confirm.contains("confirmation_required"),
        "{missing_confirm}"
    );

    let started = session
        .call(
            "debug_trace_record",
            json!({
                "action": "start",
                "plan_id": plan_id,
                "trust_digest": digest,
                "confirm_trusted": true
            }),
        )
        .await?;
    assert_eq!(started["data"]["status"], json!("active"), "{started}");
    let recording_id = started["data"]["recording_id"]
        .as_str()
        .unwrap()
        .to_string();

    // A second MCP session cannot inspect this recording.
    let mut other = start().await;
    let denied = other
        .call_response(
            "debug_trace_record",
            json!({"action": "status", "recording_id": recording_id}),
        )
        .await
        .expect_err("cross-session status must fail");
    assert!(denied.contains("unknown trace recording"), "{denied}");
    other.close().await;

    let run = session
        .call(
            "debug_sandbox",
            json!({
                "action": "run",
                "experiment_id": experiment,
                "steps": [
                    {"type": "lua", "code": "vim.api.nvim_buf_set_lines(0,0,-1,false,{'TRACE-ONE'}); return true"},
                    {"type": "screen"},
                    {"type": "command", "command": format!("source {copied_name}")}
                ],
                "timeout_ms": 1500
            }),
        )
        .await?;
    assert_eq!(run["data"]["verdict"], json!("invalid"), "{run}");
    let step = &run["data"]["run"]["steps"][2];
    assert_eq!(step["status"], json!("error"));

    let trials = json!({
        "schema_version": "1.0",
        "original_run_id": "original-run",
        "steps": [
            {"id": "s0", "original_step_id": "s0"},
            {"id": "s1", "original_step_id": "s1"},
            {"id": "s2", "original_step_id": "s2"}
        ],
        "trials": [{"trial_id": "t1", "kind": "same"}]
    });
    let stopped = session
        .call(
            "debug_trace_record",
            json!({
                "action": "stop",
                "recording_id": recording_id,
                "trials": trials
            }),
        )
        .await?;
    assert_eq!(
        stopped["data"]["integrity"]["valid"],
        json!(true),
        "{stopped}"
    );
    assert!(stopped["data"]["integrity"]["events"].as_u64().unwrap() >= 3);
    assert!(
        stopped["data"]["integrity"]["frames"].as_u64().unwrap() >= 1,
        "{stopped}"
    );
    assert_eq!(stopped["data"]["integrity"]["has_trials"], json!(true));
    let package_path = stopped["data"]["package_path"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(std::path::Path::new(&package_path).is_file());
    let repeated = session
        .call(
            "debug_trace_record",
            json!({"action": "stop", "recording_id": recording_id}),
        )
        .await?;
    assert_eq!(
        repeated["data"]["package_id"],
        stopped["data"]["package_id"]
    );

    // Validate and export via the offline CLI.
    let validate = Command::new(BIN)
        .args(["trace", "validate", &package_path])
        .output()?;
    assert!(
        validate.status.success(),
        "validate failed: {} {}",
        String::from_utf8_lossy(&validate.stdout),
        String::from_utf8_lossy(&validate.stderr)
    );
    let out_dir = tempfile::tempdir()?;
    let html_path = out_dir.path().join("failure.html");
    let export = Command::new(BIN)
        .args([
            "trace",
            "export",
            &package_path,
            "--output",
            html_path.to_str().unwrap(),
        ])
        .output()?;
    assert!(
        export.status.success(),
        "export failed: {} {}",
        String::from_utf8_lossy(&export.stdout),
        String::from_utf8_lossy(&export.stderr)
    );
    let html = std::fs::read_to_string(&html_path)?;
    assert!(html.contains("default-src 'none'"), "CSP missing");
    assert!(html.contains("TRACE-FAIL"), "failure message missing");
    assert!(html.contains("work/"), "relative source path missing");
    assert!(html.contains("original-run"), "trials metadata missing");
    assert!(
        !html.contains("<script src="),
        "external script must not exist"
    );
    assert!(
        !html.contains("https://"),
        "offline page must not reference external URLs"
    );
    // Export never overwrites an existing output.
    let conflict = Command::new(BIN)
        .args([
            "trace",
            "export",
            &package_path,
            "--output",
            html_path.to_str().unwrap(),
        ])
        .output()?;
    assert_eq!(conflict.status.code(), Some(5));

    // Compare archive with itself: every unique checkpoint pairs.
    let compare_path = out_dir.path().join("compare.html");
    let compare = Command::new(BIN)
        .args([
            "trace",
            "compare",
            &package_path,
            &package_path,
            "--output",
            compare_path.to_str().unwrap(),
        ])
        .output()?;
    assert!(
        compare.status.success(),
        "compare failed: {} {}",
        String::from_utf8_lossy(&compare.stdout),
        String::from_utf8_lossy(&compare.stderr)
    );
    let compare_html = std::fs::read_to_string(&compare_path)?;
    assert!(compare_html.contains("\"pairs\""));

    // Revocation clears unpublished data and prevents publishing.
    let plan2 = session
        .call(
            "debug_trace_record",
            json!({"action": "plan", "experiment_id": experiment}),
        )
        .await?;
    let start2 = session
        .call(
            "debug_trace_record",
            json!({
                "action": "start",
                "plan_id": plan2["data"]["plan_id"],
                "trust_digest": plan2["data"]["trust_digest"],
                "confirm_trusted": true
            }),
        )
        .await?;
    let rec2 = start2["data"]["recording_id"].as_str().unwrap().to_string();
    let revoked = session
        .call(
            "debug_trace_record",
            json!({"action": "revoke", "recording_id": rec2, "reason": "test revoke"}),
        )
        .await?;
    assert_eq!(revoked["data"]["revoked"], json!(true));
    let stop_revoked = session
        .call_response(
            "debug_trace_record",
            json!({"action": "stop", "recording_id": rec2}),
        )
        .await
        .expect_err("revoked recording cannot stop");
    assert!(stop_revoked.contains("trace_stop_failed"), "{stop_revoked}");

    // Short TTL expires the recording without publishing.
    let plan3 = session
        .call(
            "debug_trace_record",
            json!({"action": "plan", "experiment_id": experiment, "ttl_ms": 100}),
        )
        .await?;
    let start3 = session
        .call(
            "debug_trace_record",
            json!({
                "action": "start",
                "plan_id": plan3["data"]["plan_id"],
                "trust_digest": plan3["data"]["trust_digest"],
                "confirm_trusted": true
            }),
        )
        .await?;
    let rec3 = start3["data"]["recording_id"].as_str().unwrap().to_string();
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    let expired = session
        .call(
            "debug_trace_record",
            json!({"action": "status", "recording_id": rec3}),
        )
        .await?;
    assert_eq!(expired["data"]["status"], json!("revoked"), "{expired}");
    assert_eq!(
        expired["data"]["revoked_reason"],
        json!("recording expired")
    );

    session
        .call(
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": experiment}),
        )
        .await?;
    session.close().await;
    let _ = std::fs::remove_file(&package_path);
    Ok(())
}

fn exported_payload(html: &str) -> Value {
    let marker = "<script type=\"application/json\" id=\"trace-data\">";
    let start = html.find(marker).expect("trace-data block") + marker.len();
    let end = html[start..].find("</script>").expect("trace-data end") + start;
    serde_json::from_str(&html[start..end]).expect("trace payload json")
}

#[tokio::test]
async fn u7_trace_redacts_values_and_paths_and_assigns_unique_step_ids()
-> Result<(), Box<dyn std::error::Error>> {
    let mut session = start().await;
    let experiment = create_sandbox(&mut session, json!({})).await;
    let plan = session
        .call(
            "debug_trace_record",
            json!({
                "action": "plan",
                "experiment_id": experiment,
                "include_text_frames": false,
                "include_media": false,
                "ttl_ms": 60000,
                "max_bytes": 1048576,
                "max_events": 1000
            }),
        )
        .await?;
    let plan_id = plan["data"]["plan_id"].as_str().unwrap().to_string();
    let digest = plan["data"]["trust_digest"].as_str().unwrap().to_string();
    let started = session
        .call(
            "debug_trace_record",
            json!({
                "action": "start",
                "plan_id": plan_id,
                "trust_digest": digest,
                "confirm_trusted": true
            }),
        )
        .await?;
    let recording_id = started["data"]["recording_id"]
        .as_str()
        .unwrap()
        .to_string();

    // First execution: assertion failure whose actual value is a secret.
    let first = session
        .call(
            "debug_sandbox",
            json!({
                "action": "run",
                "experiment_id": experiment,
                "steps": [
                    {"type": "lua", "code": "vim.g._pilot_secret = 'SECRET-VARIABLE-42'; return true"},
                    {"type": "assert", "lua": "vim.g._pilot_secret", "op": "eq", "value": "EXPECTED-VALUE"}
                ]
            }),
        )
        .await?;
    assert_eq!(first["data"]["verdict"], json!("fail"), "{first}");
    let context = &first["data"]["run"]["steps"][1]["context"];
    assert_eq!(
        context["event_evidence"]["attached"],
        json!(true),
        "recording must be server-linked to failure context: {first}"
    );
    assert_eq!(
        context["event_evidence"]["recording_id"],
        json!(recording_id),
        "{first}"
    );
    assert!(
        context["event_evidence"]["event_seqs"]
            .as_array()
            .is_some_and(|items| !items.is_empty()),
        "{first}"
    );

    // Second execution: a Lua error containing a simulated host path.
    let second = session
        .call(
            "debug_sandbox",
            json!({
                "action": "run",
                "experiment_id": experiment,
                "steps": [
                    {"type": "lua", "code": "error('/home/secret-host/private/plugin.lua:3: SECRET-LUA-ERROR')"}
                ]
            }),
        )
        .await?;
    assert_eq!(second["data"]["verdict"], json!("invalid"), "{second}");

    // Unknown reduction step mappings are rejected instead of linked loosely.
    let bad_trials = session
        .call_response(
            "debug_trace_record",
            json!({
                "action": "stop",
                "recording_id": recording_id,
                "trials": {"schema_version": "1.0", "steps": [{"id": "s99", "original_step_id": "s99"}]}
            }),
        )
        .await
        .expect_err("unknown trial step mapping must be rejected");
    assert!(bad_trials.contains("unknown step"), "{bad_trials}");

    let stopped = session
        .call(
            "debug_trace_record",
            json!({"action": "stop", "recording_id": recording_id}),
        )
        .await?;
    let package_path = stopped["data"]["package_path"]
        .as_str()
        .unwrap()
        .to_string();
    let out_dir = tempfile::tempdir()?;
    let html_path = out_dir.path().join("redaction.html");
    let export = Command::new(BIN)
        .args([
            "trace",
            "export",
            &package_path,
            "--output",
            html_path.to_str().unwrap(),
        ])
        .output()?;
    assert!(
        export.status.success() || export.status.code() == Some(4),
        "export failed: {} {}",
        String::from_utf8_lossy(&export.stdout),
        String::from_utf8_lossy(&export.stderr)
    );
    let html = std::fs::read_to_string(&html_path)?;
    let payload = exported_payload(&html);
    let events = payload["events"].as_array().expect("events");
    assert!(events.len() >= 3, "{payload}");
    let mut ids = std::collections::BTreeSet::new();
    let mut executions = std::collections::BTreeSet::new();
    for event in events {
        let id = event["step_id"].as_str().expect("step_id").to_string();
        assert!(ids.insert(id.clone()), "duplicate step_id {id}");
        executions.insert(event["execution_id"].as_str().unwrap_or("").to_string());
    }
    assert!(
        executions.len() >= 2,
        "runs must have distinct execution ids: {executions:?}"
    );
    let serialized = payload.to_string();
    assert!(
        !serialized.contains("SECRET-VARIABLE-42"),
        "variable value leaked into archive: {serialized}"
    );
    assert!(
        !serialized.contains("/home/secret-host"),
        "host path leaked into archive: {serialized}"
    );
    assert!(
        serialized.contains("\"redacted\":true"),
        "actual value must be summarized: {serialized}"
    );
    assert!(
        serialized.contains("<host-path>") || serialized.contains("<unverified-source>"),
        "host path must be sanitized: {serialized}"
    );

    session
        .call(
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": experiment}),
        )
        .await?;
    session.close().await;
    let _ = std::fs::remove_file(&package_path);
    Ok(())
}

#[tokio::test]
async fn u7_trace_budget_and_expiry_are_enforced_on_stop() -> Result<(), Box<dyn std::error::Error>>
{
    let mut session = start().await;
    let experiment = create_sandbox(&mut session, json!({})).await;
    let plan = session
        .call(
            "debug_trace_record",
            json!({
                "action": "plan",
                "experiment_id": experiment,
                "ttl_ms": 60000,
                "max_bytes": 1024,
                "max_events": 100
            }),
        )
        .await?;
    let started = session
        .call(
            "debug_trace_record",
            json!({
                "action": "start",
                "plan_id": plan["data"]["plan_id"],
                "trust_digest": plan["data"]["trust_digest"],
                "confirm_trusted": true
            }),
        )
        .await?;
    let recording_id = started["data"]["recording_id"]
        .as_str()
        .unwrap()
        .to_string();
    session
        .call(
            "debug_sandbox",
            json!({"action": "run", "experiment_id": experiment, "steps": [
                {"type": "lua", "code": "return true"}
            ]}),
        )
        .await?;
    let huge = json!({
        "schema_version": "1.0",
        "steps": [{"id": "s0", "original_step_id": "s0", "padding": "x".repeat(4096)}]
    });
    let rejected = session
        .call_response(
            "debug_trace_record",
            json!({"action": "stop", "recording_id": recording_id, "trials": huge}),
        )
        .await
        .expect_err("oversized trials must be rejected by the budget");
    assert!(rejected.contains("budget"), "{rejected}");
    let status = session
        .call(
            "debug_trace_record",
            json!({"action": "status", "recording_id": recording_id}),
        )
        .await?;
    assert_eq!(status["data"]["status"], json!("active"), "{status}");
    session
        .call(
            "debug_trace_record",
            json!({"action": "stop", "recording_id": recording_id}),
        )
        .await?;

    // Expiry is re-checked inside the recorder at publish time.
    let plan2 = session
        .call(
            "debug_trace_record",
            json!({"action": "plan", "experiment_id": experiment, "ttl_ms": 100}),
        )
        .await?;
    let started2 = session
        .call(
            "debug_trace_record",
            json!({
                "action": "start",
                "plan_id": plan2["data"]["plan_id"],
                "trust_digest": plan2["data"]["trust_digest"],
                "confirm_trusted": true
            }),
        )
        .await?;
    let recording2 = started2["data"]["recording_id"]
        .as_str()
        .unwrap()
        .to_string();
    tokio::time::sleep(std::time::Duration::from_millis(160)).await;
    let expired = session
        .call_response(
            "debug_trace_record",
            json!({"action": "stop", "recording_id": recording2}),
        )
        .await
        .expect_err("expired recording must not publish");
    assert!(expired.contains("expired"), "{expired}");
    session
        .call(
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": experiment}),
        )
        .await?;
    session.close().await;
    Ok(())
}
