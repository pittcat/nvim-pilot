//! Real MCP acceptance tests for the `project` tool (Plan 2 U2).
//!
//! Every case starts a fresh `nvim-pilot` stdio server and drives it through
//! JSON-RPC. Forge runs through the real bundled checkout and `uv`.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::McpSession;
use serde_json::{Value, json};

fn forge_dir() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("forge")
        .display()
        .to_string()
}

async fn start_session(extra_env: &[(&str, &str)]) -> McpSession {
    let forge = forge_dir();
    let mut envs = vec![("NVIM_PILOT_FORGE_DIR", forge.as_str())];
    envs.extend_from_slice(extra_env);
    McpSession::start_with_options(&["--connect", "manual"], &envs, None)
        .await
        .expect("start MCP server")
}

async fn call_response(session: &mut McpSession, arguments: Value) -> Value {
    match session.call_response("project", arguments).await {
        Ok(value) => value,
        Err(message) => match serde_json::from_str::<Value>(&message) {
            Ok(error) => json!({"error": error}),
            Err(_) => json!({"error": {"message": message}}),
        },
    }
}

fn success_value(response: &Value) -> Value {
    assert!(
        response.get("error").is_none(),
        "expected successful project call: {response}"
    );
    let text = response
        .pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .expect("JSON text content");
    serde_json::from_str(text).expect("structured JSON payload")
}

fn error_type(response: &Value) -> String {
    response
        .pointer("/error/data/error_type")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| format!("missing error_type: {response}"))
}

fn tree_snapshot(root: &Path) -> BTreeMap<String, String> {
    fn walk(dir: &Path, base: &Path, out: &mut BTreeMap<String, String>) {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name == ".git" {
                continue;
            }
            let rel = path
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            if path.is_dir() {
                out.insert(format!("{rel}/"), String::new());
                walk(&path, base, out);
            } else {
                let bytes = fs::read(&path).unwrap();
                let mut hash: u64 = 0xcbf29ce484222325;
                for byte in &bytes {
                    hash ^= u64::from(*byte);
                    hash = hash.wrapping_mul(0x100000001b3);
                }
                out.insert(rel, format!("{}:{hash}", bytes.len()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[tokio::test]
async fn templates_and_doctor_are_read_only_structured_calls() {
    let temp = tempfile::tempdir().unwrap();
    let mut session = start_session(&[]).await;
    let tools = session.list_tools().await.expect("tools/list");
    let project = tools
        .iter()
        .find(|tool| tool["name"] == "project")
        .expect("project tool listed");
    let schema = &project["inputSchema"];
    assert!(schema["properties"].get("action").is_some());
    assert!(schema["properties"].get("operation").is_some());
    assert!(schema["properties"].get("plan_id").is_some());
    assert!(schema["properties"].get("plan_digest").is_some());

    let response = call_response(&mut session, json!({"action": "templates"})).await;
    assert!(
        response
            .pointer("/result/structuredContent/action")
            .and_then(Value::as_str)
            == Some("templates"),
        "structuredContent missing: {response}"
    );
    let value = success_value(&response);
    assert_eq!(value["ok"], true);
    assert_eq!(value["read_only"], true);
    assert_eq!(value["forge"]["schema_version"], "nvim-forge/v1");
    assert_eq!(value["forge"]["command"], "templates");
    let ids: Vec<&str> = value["forge"]["data"]["templates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["agent", "basic", "cli", "library", "rpc", "tui"]);

    let response = call_response(
        &mut session,
        json!({"action": "doctor", "target": temp.path().to_string_lossy()}),
    )
    .await;
    let value = success_value(&response);
    assert_eq!(value["ok"], true);
    assert_eq!(value["read_only"], true);
    assert_eq!(value["forge"]["command"], "doctor");
    assert_eq!(
        value["target"],
        temp.path()
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .as_ref()
    );

    let response = call_response(
        &mut session,
        json!({"action": "templates", "target": temp.path().to_string_lossy()}),
    )
    .await;
    assert_eq!(error_type(&response), "invalid_parameter");
    session.close().await;
}

#[tokio::test]
async fn plan_apply_new_matches_cli_and_rejects_changed_or_reused_plans() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().join("projects");
    let cli_parent = temp.path().join("cli-projects");
    fs::create_dir_all(&parent).unwrap();
    fs::create_dir_all(&cli_parent).unwrap();
    let mut session = start_session(&[]).await;

    let response = call_response(
        &mut session,
        json!({
            "action": "plan",
            "operation": "new",
            "target": parent.to_string_lossy(),
            "name": "mcp-demo.nvim",
            "template": "basic",
            "no_mcp": true
        }),
    )
    .await;
    let plan = success_value(&response);
    assert_eq!(plan["ok"], true);
    assert_eq!(plan["operation"], "new");
    let plan_id = plan["plan_id"].as_str().unwrap().to_string();
    let digest = plan["plan_digest"].as_str().unwrap().to_string();
    assert_eq!(digest.len(), 64);
    assert_eq!(
        plan["canonical_root"],
        parent.canonicalize().unwrap().to_string_lossy().as_ref()
    );
    for key in [
        "params",
        "read_scope",
        "write_scope",
        "network",
        "execution_risk",
        "target_fingerprint",
    ] {
        assert!(plan.get(key).is_some(), "plan missing {key}: {plan}");
    }
    assert_eq!(plan["execution_risk"]["level"], "writes_files");
    assert_eq!(plan["execution_risk"]["runs_project_code"], false);
    assert_eq!(plan["network"]["allowed"], false);
    assert!(
        !parent.join("mcp-demo.nvim").exists(),
        "plan must not write files"
    );

    // Changing and replaying a parameter through apply is rejected.
    let response = call_response(
        &mut session,
        json!({
            "action": "apply",
            "plan_id": plan_id,
            "plan_digest": digest,
            "name": "other.nvim"
        }),
    )
    .await;
    assert_eq!(error_type(&response), "plan_params_changed");
    assert!(!parent.join("other.nvim").exists());

    // Wrong digest does not consume the plan or write anything.
    let response = call_response(
        &mut session,
        json!({
            "action": "apply",
            "plan_id": plan_id,
            "plan_digest": "0".repeat(64)
        }),
    )
    .await;
    assert_eq!(error_type(&response), "plan_digest_mismatch");
    assert!(!parent.join("mcp-demo.nvim").exists());

    // Correct apply writes once and returns the validated Forge payload.
    let response = call_response(
        &mut session,
        json!({"action": "apply", "plan_id": plan_id, "plan_digest": digest}),
    )
    .await;
    let applied = success_value(&response);
    assert_eq!(applied["ok"], true, "{applied}");
    assert_eq!(applied["action"], "apply");
    assert_eq!(applied["operation"], "new");
    assert_eq!(applied["forge"]["command"], "new");
    assert_eq!(applied["forge"]["status"], "ok");
    assert_eq!(applied["plan_id"], plan_id);
    assert_eq!(applied["plan_digest"], digest);
    assert_eq!(applied["execution_risk"]["level"], "writes_files");
    let generated = parent.join("mcp-demo.nvim");
    assert!(generated.is_dir());

    // Re-applying the same plan is refused and does not rewrite anything.
    let before = tree_snapshot(&generated);
    let response = call_response(
        &mut session,
        json!({"action": "apply", "plan_id": plan_id, "plan_digest": digest}),
    )
    .await;
    assert_eq!(error_type(&response), "plan_consumed");
    assert_eq!(tree_snapshot(&generated), before);

    // The same operation through the CLI produces identical files and JSON data shape.
    let cli = Command::new(env!("CARGO_BIN_EXE_nvim-pilot"))
        .args([
            "new",
            "mcp-demo.nvim",
            "--template",
            "basic",
            "--no-mcp",
            "--json",
            "--path",
        ])
        .arg(&cli_parent)
        .env("NVIM_PILOT_FORGE_DIR", forge_dir())
        .output()
        .expect("run CLI new");
    assert!(
        cli.status.success(),
        "CLI new failed: {}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_payload: Value = serde_json::from_slice(&cli.stdout).expect("CLI JSON payload");
    assert_eq!(cli_payload["command"], "new");
    assert_eq!(cli_payload["status"], "ok");
    assert_eq!(
        tree_snapshot(&cli_parent.join("mcp-demo.nvim")),
        before,
        "MCP-applied project differs from CLI generation"
    );

    // A plan created by another server session cannot be applied.
    let response = call_response(
        &mut session,
        json!({
            "action": "plan",
            "operation": "new",
            "target": parent.to_string_lossy(),
            "name": "cross-session.nvim",
            "template": "basic",
            "no_mcp": true
        }),
    )
    .await;
    let cross_plan = success_value(&response);
    let mut other = start_session(&[]).await;
    let response = call_response(
        &mut other,
        json!({
            "action": "apply",
            "plan_id": cross_plan["plan_id"],
            "plan_digest": cross_plan["plan_digest"]
        }),
    )
    .await;
    let kind = error_type(&response);
    assert!(
        kind == "unknown_plan" || kind == "cross_session_plan",
        "unexpected cross-session error: {response}"
    );
    assert!(!parent.join("cross-session.nvim").exists());

    other.close().await;
    session.close().await;
}

#[tokio::test]
async fn target_symlink_changes_invalidate_plan_before_writes() {
    let temp = tempfile::tempdir().unwrap();
    let real_a = temp.path().join("real-a");
    let real_b = temp.path().join("real-b");
    fs::create_dir_all(real_a.join("lua/demo")).unwrap();
    fs::create_dir_all(&real_b).unwrap();
    fs::write(real_a.join("lua/demo/init.lua"), "return {}\n").unwrap();
    let link = temp.path().join("project-link");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&real_a, &link).unwrap();
    let mut session = start_session(&[]).await;

    let response = call_response(
        &mut session,
        json!({
            "action": "plan",
            "operation": "init",
            "target": link.to_string_lossy(),
            "template": "basic",
            "no_mcp": true
        }),
    )
    .await;
    let plan = success_value(&response);
    assert_eq!(plan["ok"], true);
    assert_eq!(
        plan["canonical_root"],
        real_a.canonicalize().unwrap().to_string_lossy().as_ref()
    );
    let plan_id = plan["plan_id"].as_str().unwrap().to_string();
    let digest = plan["plan_digest"].as_str().unwrap().to_string();
    let before_b = tree_snapshot(&real_b);

    // Swap the symlink to a different directory after planning.
    #[cfg(unix)]
    {
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&real_b, &link).unwrap();
    }
    let response = call_response(
        &mut session,
        json!({"action": "apply", "plan_id": plan_id, "plan_digest": digest}),
    )
    .await;
    assert_eq!(error_type(&response), "plan_stale");
    assert_eq!(tree_snapshot(&real_b), before_b, "stale apply wrote files");
    assert!(!real_b.join("AGENTS.md").exists());
    assert!(!real_b.join("tests").exists());

    // A fresh plan on the current symlink target applies normally.
    let response = call_response(
        &mut session,
        json!({
            "action": "plan",
            "operation": "init",
            "target": link.to_string_lossy(),
            "template": "basic",
            "no_mcp": true
        }),
    )
    .await;
    let fresh = success_value(&response);
    assert_eq!(
        fresh["canonical_root"],
        real_b.canonicalize().unwrap().to_string_lossy().as_ref()
    );
    let response = call_response(
        &mut session,
        json!({
            "action": "apply",
            "plan_id": fresh["plan_id"],
            "plan_digest": fresh["plan_digest"]
        }),
    )
    .await;
    let applied = success_value(&response);
    assert_eq!(applied["ok"], true, "{applied}");
    assert!(real_b.join("AGENTS.md").is_file());
    session.close().await;
}

#[tokio::test]
async fn operation_allowlist_and_parameter_bounds_are_enforced() {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("bounded.nvim");
    fs::create_dir_all(&project).unwrap();
    let mut session = start_session(&[]).await;

    for operation in [
        "dev",
        "publish",
        "build",
        "docs",
        "bootstrap",
        "skill",
        "check",
    ] {
        let response = call_response(
            &mut session,
            json!({
                "action": "plan",
                "operation": operation,
                "target": project.to_string_lossy()
            }),
        )
        .await;
        assert_eq!(error_type(&response), "invalid_parameter", "{operation}");
    }
    let response = call_response(
        &mut session,
        json!({
            "action": "plan",
            "operation": "verify",
            "target": project.to_string_lossy(),
            "source": "remote"
        }),
    )
    .await;
    assert_eq!(error_type(&response), "invalid_parameter");
    let response = call_response(
        &mut session,
        json!({
            "action": "plan",
            "operation": "verify",
            "target": project.to_string_lossy(),
            "source": "git"
        }),
    )
    .await;
    assert_eq!(error_type(&response), "invalid_parameter");
    let response = call_response(
        &mut session,
        json!({
            "action": "plan",
            "operation": "sync",
            "target": project.to_string_lossy(),
            "lua_version": "5.4"
        }),
    )
    .await;
    assert_eq!(error_type(&response), "invalid_parameter");
    let response = call_response(
        &mut session,
        json!({
            "action": "plan",
            "operation": "test",
            "target": project.to_string_lossy(),
            "suite": "unknown"
        }),
    )
    .await;
    assert_eq!(error_type(&response), "invalid_parameter");
    let response = call_response(
        &mut session,
        json!({
            "action": "plan",
            "operation": "new",
            "target": temp.path().to_string_lossy(),
            "name": "../escape"
        }),
    )
    .await;
    assert_eq!(error_type(&response), "invalid_parameter");
    let response = call_response(
        &mut session,
        json!({
            "action": "plan",
            "operation": "new",
            "target": project.to_string_lossy(),
            "name": "already.nvim",
            "no_mcp": true
        }),
    )
    .await;
    assert!(success_value(&response)["ok"] == true);
    let response = call_response(
        &mut session,
        json!({
            "action": "plan",
            "operation": "new",
            "target": project.to_string_lossy(),
            "name": "bounded.nvim",
            "no_mcp": true
        }),
    )
    .await;
    // Target parent exists; generated target "bounded.nvim" inside it is new.
    assert_eq!(success_value(&response)["ok"], true);
    assert!(fs::read_dir(&project).unwrap().next().is_none());
    session.close().await;
}

#[tokio::test]
async fn diagnostics_tool_group_refuses_project_writes_but_allows_read_only() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().join("parent");
    fs::create_dir_all(&parent).unwrap();
    let forge = forge_dir();
    let mut session = McpSession::start_with_options(
        &["--connect", "manual", "--tool-group", "diagnostics"],
        &[("NVIM_PILOT_FORGE_DIR", forge.as_str())],
        None,
    )
    .await
    .expect("start restricted MCP server");

    let tools = session.list_tools().await.expect("tools/list");
    let names: Vec<&str> = tools
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert!(names.contains(&"project"));
    assert!(!names.contains(&"debug_sandbox"));
    assert!(!names.contains(&"theme_inspect_cursor"));

    let response = call_response(&mut session, json!({"action": "templates"})).await;
    assert_eq!(success_value(&response)["ok"], true);

    let response = call_response(
        &mut session,
        json!({
            "action": "plan",
            "operation": "new",
            "target": parent.to_string_lossy(),
            "name": "restricted.nvim",
            "template": "basic",
            "no_mcp": true
        }),
    )
    .await;
    let plan = success_value(&response);
    assert_eq!(plan["ok"], true);
    let response = call_response(
        &mut session,
        json!({
            "action": "apply",
            "plan_id": plan["plan_id"],
            "plan_digest": plan["plan_digest"]
        }),
    )
    .await;
    assert_eq!(error_type(&response), "tool_group_restricted");
    assert!(
        !parent.join("restricted.nvim").exists(),
        "diagnostics group allowed an apply write"
    );

    // Direct apply without any plan is refused by the group gate too.
    let response = call_response(
        &mut session,
        json!({"action": "apply", "plan_id": "proj-x", "plan_digest": "0".repeat(64)}),
    )
    .await;
    assert_eq!(error_type(&response), "tool_group_restricted");
    session.close().await;
}

#[tokio::test]
async fn cli_template_mcp_and_cli_parity_tamper_and_unknown_rejected() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().join("mcp-cli-projects");
    let cli_parent = temp.path().join("cli-projects");
    fs::create_dir_all(&parent).unwrap();
    fs::create_dir_all(&cli_parent).unwrap();
    let mut session = start_session(&[]).await;

    // Managed variant is rejected before any write.
    let response = call_response(
        &mut session,
        json!({
            "action": "plan",
            "operation": "new",
            "target": parent.to_string_lossy(),
            "name": "managed-cli.nvim",
            "template": "cli",
            "managed": true,
            "no_mcp": true
        }),
    )
    .await;
    if response.get("error").is_none() {
        let plan = success_value(&response);
        assert_eq!(plan["ok"], true);
        let response = call_response(
            &mut session,
            json!({
                "action": "apply",
                "plan_id": plan["plan_id"],
                "plan_digest": plan["plan_digest"]
            }),
        )
        .await;
        if response.get("error").is_none() {
            let applied = success_value(&response);
            assert_eq!(
                applied["ok"], false,
                "managed cli apply unexpectedly succeeded: {applied}"
            );
            assert_eq!(applied["exit_code"], 2, "expected usage exit 2: {applied}");
        }
    }
    assert!(!parent.join("managed-cli.nvim").exists());

    // Unknown template is rejected at plan time with invalid_parameter.
    let response = call_response(
        &mut session,
        json!({
            "action": "plan",
            "operation": "new",
            "target": parent.to_string_lossy(),
            "name": "unknown-cli.nvim",
            "template": "cli-unknown",
            "no_mcp": true
        }),
    )
    .await;
    assert_eq!(error_type(&response), "invalid_parameter");
    assert!(!parent.join("unknown-cli.nvim").exists());

    let response = call_response(
        &mut session,
        json!({
            "action": "plan",
            "operation": "new",
            "target": parent.to_string_lossy(),
            "name": "mcp-cli.nvim",
            "template": "cli",
            "no_mcp": true
        }),
    )
    .await;
    let plan = success_value(&response);
    assert_eq!(plan["ok"], true, "{plan}");
    let plan_id = plan["plan_id"].as_str().unwrap().to_string();
    let digest = plan["plan_digest"].as_str().unwrap().to_string();

    // Changing template after confirmation is refused and writes nothing.
    let response = call_response(
        &mut session,
        json!({
            "action": "apply",
            "plan_id": plan_id,
            "plan_digest": digest,
            "template": "basic"
        }),
    )
    .await;
    assert_eq!(error_type(&response), "plan_params_changed");
    assert!(!parent.join("mcp-cli.nvim").exists());

    let response = call_response(
        &mut session,
        json!({"action": "apply", "plan_id": plan_id, "plan_digest": digest}),
    )
    .await;
    let applied = success_value(&response);
    assert_eq!(applied["ok"], true, "{applied}");

    let cli = Command::new(env!("CARGO_BIN_EXE_nvim-pilot"))
        .args([
            "new",
            "mcp-cli.nvim",
            "--template",
            "cli",
            "--no-mcp",
            "--json",
            "--path",
        ])
        .arg(&cli_parent)
        .env("NVIM_PILOT_FORGE_DIR", forge_dir())
        .output()
        .expect("run CLI new cli");
    assert!(
        cli.status.success(),
        "CLI new cli failed: {}",
        String::from_utf8_lossy(&cli.stderr)
    );
    assert_eq!(
        tree_snapshot(&cli_parent.join("mcp-cli.nvim")),
        tree_snapshot(&parent.join("mcp-cli.nvim")),
        "MCP-applied cli project differs from CLI generation"
    );
    assert!(parent.join("mcp-cli.nvim/scripts/mock_cli.lua").is_file());
    session.close().await;
}
