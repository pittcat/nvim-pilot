//! Real MCP acceptance tests for the `project` tool (Plan 2 U2).
//!
//! Every case starts a fresh `nvim-pilot` stdio server and drives it through
//! JSON-RPC. Forge runs through the real bundled checkout and `uv`.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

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

use common::cockpit as cpc;
use common::forge_lab as fl;

fn tomllib_parse_file(path: &std::path::Path) -> Result<Value, String> {
    let out = Command::new("python3")
        .args([
            "-c",
            "import sys, tomllib, json; print(json.dumps(tomllib.loads(open(sys.argv[1], 'rb').read().decode('utf-8'))))",
            &path.to_string_lossy(),
        ])
        .output()
        .expect("run python3 tomllib");
    if out.status.success() {
        Ok(serde_json::from_slice(&out.stdout).unwrap())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).to_string())
    }
}

async fn sandbox_plan_raw(
    session: &mut McpSession,
    project: &std::path::Path,
    managed_extra: Value,
) -> Result<Value, String> {
    let mut managed = json!({ "target": project });
    if let (Some(m), Some(e)) = (managed.as_object_mut(), managed_extra.as_object()) {
        for (k, v) in e {
            m.insert(k.clone(), v.clone());
        }
    }
    cpc::debug_sandbox(
        session,
        json!({
            "action": "plan", "mode": "custom", "plugin_source": "link",
            "ui_backend": "persistent", "managed": managed, "confirm_trusted": true,
            "allow_network": false,
        }),
    )
    .await
}

#[tokio::test]
async fn j12_managed_config_toml_subset_defaults_overrides_and_parser_divergence()
-> Result<(), Box<dyn std::error::Error>> {
    let lab = fl::ForgeLab::new()?;
    let project_name = "joint-j12.nvim";
    let project = lab
        .generate_basic(&lab.root.join("host"), project_name, &[])
        .await?;
    let ns = fl::project_namespace(&project, project_name).map_err(std::io::Error::other)?;
    let toml_path = project.join("nvim-pilot.toml");
    let base_toml = fs::read_to_string(&toml_path)?;
    let toml_path_str = toml_path.to_string_lossy().into_owned();

    // 1. Unmodified template: tomllib, Pilot plan and create result agree.
    let parsed = tomllib_parse_file(&toml_path).map_err(std::io::Error::other)?;
    assert_eq!(parsed["schema_version"], json!(1));
    assert_eq!(parsed["dev"]["trigger"], json!("agent"));
    assert_eq!(
        parsed["targets"][&ns]["entry"],
        json!(format!("{ns}.managed"))
    );
    assert_eq!(
        parsed["targets"][&ns]["modules"],
        json!([ns, format!("{ns}.managed")])
    );

    let mut session = lab.start_mcp(Some(&lab.root)).await?;
    let plan = sandbox_plan_raw(&mut session, &project, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        plan["data"]["plan"]["managed"]["entry"],
        parsed["targets"][&ns]["entry"]
    );
    assert_eq!(
        plan["data"]["plan"]["managed"]["modules"],
        parsed["targets"][&ns]["modules"]
    );
    assert_eq!(plan["data"]["plan"]["managed"]["trigger"], json!("agent"));

    // Agent default: external disk edit without BufWritePost triggers NO auto run.
    let created = cpc::plan_and_create_managed(&mut session, &project, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id = cpc::experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = cpc::experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = cpc::private_root(&created).map_err(std::io::Error::other)?;
    assert_eq!(created["data"]["managed"]["trigger"], json!("agent"));
    let run_before_ext = cpc::cockpit_status(&mut session, &id, Some(&ns))
        .await
        .map_err(std::io::Error::other)?["targets"][&ns]["last_run_id"]
        .clone();
    let mp = project.join(format!("lua/{ns}/managed.lua"));
    fs::write(
        &mp,
        fs::read_to_string(&mp)?.replace("\"One\"", "\"OneAgentSave\""),
    )?;
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(
        cpc::cockpit_status(&mut session, &id, Some(&ns))
            .await
            .map_err(std::io::Error::other)?["targets"][&ns]["last_run_id"],
        run_before_ext,
        "agent trigger must not reload on external write alone"
    );
    cpc::destroy_clean(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!fl::process_alive(pid) && !std::path::Path::new(&root).exists());
    fs::write(
        &mp,
        fs::read_to_string(&mp)?.replace("\"OneAgentSave\"", "\"One\""),
    )?;

    // Missing trigger field in [dev] defaults to agent.
    let no_trigger_toml = base_toml.replace("trigger = \"agent\"\n", "");
    assert_ne!(no_trigger_toml, base_toml);
    fs::write(&toml_path, &no_trigger_toml)?;
    assert_eq!(
        tomllib_parse_file(&toml_path).map_err(std::io::Error::other)?["dev"].get("trigger"),
        None
    );
    let p_no_trig = sandbox_plan_raw(&mut session, &project, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        p_no_trig["data"]["plan"]["managed"]["trigger"],
        json!("agent")
    );
    fs::write(&toml_path, &base_toml)?;

    // Explicit trigger override via parameter beats TOML ("agent") -> editor real save auto reloads.
    let override_opts = json!({"managed": {"target": project, "trigger": "editor"}});
    let editor_created = cpc::plan_and_create_managed(&mut session, &project, override_opts)
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        editor_created["data"]["managed"]["trigger"],
        json!("editor"),
        "explicit param must override TOML trigger"
    );
    let eid = cpc::experiment_id(&editor_created).map_err(std::io::Error::other)?;
    let st_e = cpc::cockpit_status(&mut session, &eid, Some(&ns))
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(st_e["targets"][&ns]["watch_enabled"], json!(true));
    let e_run_before = st_e["targets"][&ns]["last_run_id"].as_u64().unwrap();
    let save_lua = format!(
        "return (function() local path = {p}; local b = vim.fn.bufadd(path); vim.fn.bufload(b); local lines = vim.api.nvim_buf_get_lines(b, 0, -1, false); for i, l in ipairs(lines) do if l:find('title = ', 1, true) and not l:find('M.state.title', 1, true) then lines[i] = '  title = \"EditorSaved\",' end end; vim.api.nvim_buf_set_lines(b, 0, -1, false, lines); vim.api.nvim_buf_call(b, function() vim.cmd('silent write') end); pcall(vim.api.nvim_buf_delete, b, {{ force = true }}); return true end)()",
        p = fl::lua_string(&mp.to_string_lossy())
    );
    cpc::lua_eval(&mut session, &eid, &save_lua)
        .await
        .map_err(std::io::Error::other)?;
    let mut saw_auto = false;
    let deadline = std::time::Instant::now() + Duration::from_secs(4);
    while std::time::Instant::now() < deadline {
        let st = cpc::cockpit_status(&mut session, &eid, Some(&ns))
            .await
            .map_err(std::io::Error::other)?;
        let lr = st["targets"][&ns]["last_run_id"].as_u64().unwrap_or(0);
        if lr > e_run_before {
            let rv = cpc::cockpit(
                &mut session,
                json!({"action":"run","experiment_id":eid,"run_id":lr,"target":ns}),
            )
            .await
            .map_err(std::io::Error::other)?;
            if rv["result"]["run"]["status"] != json!("running") {
                assert_eq!(
                    rv["result"]["run"]["trigger"],
                    json!("auto"),
                    "editor BufWritePost save must trigger auto run"
                );
                saw_auto = true;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert!(
        saw_auto,
        "explicit editor override must trigger reload on real save"
    );
    cpc::destroy_clean(&mut session, &eid)
        .await
        .map_err(std::io::Error::other)?;
    fs::write(
        &mp,
        fs::read_to_string(&mp)?.replace("\"EditorSaved\"", "\"One\""),
    )?;
    fs::write(&toml_path, &base_toml)?;

    // Multi-target config: rejected without name; chosen name loads only that target.
    let multi_toml = format!(
        "{base_toml}\n[targets.second_t]\nroot = \".\"\nentry = \"{ns}.managed\"\nmodules = [\"{ns}\", \"{ns}.managed\"]\ntests = [\"smoke\"]\n"
    );
    assert!(tomllib_parse_file(&toml_path).is_ok());
    fs::write(&toml_path, &multi_toml)?;
    assert!(tomllib_parse_file(&toml_path).is_ok());
    let multi_err = sandbox_plan_raw(&mut session, &project, json!({}))
        .await
        .expect_err("multiple targets without name must reject");
    assert!(multi_err.contains("multiple targets"), "{multi_err}");
    let second_created = cpc::plan_and_create_managed(
        &mut session,
        &project,
        json!({"managed": {"target": project, "name": "second_t"}}),
    )
    .await
    .map_err(std::io::Error::other)?;
    let sid = cpc::experiment_id(&second_created).map_err(std::io::Error::other)?;
    let st_multi = cpc::cockpit_status(&mut session, &sid, None)
        .await
        .map_err(std::io::Error::other)?;
    let keys: Vec<String> = st_multi["targets"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(
        keys,
        vec!["second_t".to_string()],
        "only named target must be loaded: {keys:?}"
    );
    cpc::destroy_clean(&mut session, &sid)
        .await
        .map_err(std::io::Error::other)?;
    fs::write(&toml_path, &base_toml)?;

    // Explicit modules replaces (not unions) TOML list; omission of entry or empty rejected.
    let only_entry = cpc::plan_and_create_managed(
        &mut session,
        &project,
        json!({"managed": {"target": project, "modules": [format!("{ns}.managed")]}}),
    )
    .await
    .map_err(std::io::Error::other)?;
    let oid = cpc::experiment_id(&only_entry).map_err(std::io::Error::other)?;
    assert_eq!(
        only_entry["data"]["managed"]["modules"],
        json!([format!("{ns}.managed")]),
        "modules override must replace TOML list"
    );
    cpc::destroy_clean(&mut session, &oid)
        .await
        .map_err(std::io::Error::other)?;

    // Structured rejection cases: (name, modified TOML, expected plan error substring, tomllib_should_accept)
    let cases: Vec<(&str, String, &str, bool)> = vec![
        (
            "schema_version_2",
            base_toml.replace("schema_version = 1", "schema_version = 2"),
            "schema_version 2 is unsupported",
            true,
        ),
        (
            "modules_missing_entry",
            base_toml.replace(
                &format!("modules = [\"{ns}\", \"{ns}.managed\"]"),
                &format!("modules = [\"{ns}\"]"),
            ),
            "must be listed in modules",
            true,
        ),
        (
            "modules_empty",
            base_toml.replace(
                &format!("modules = [\"{ns}\", \"{ns}.managed\"]"),
                "modules = []",
            ),
            "must not be empty",
            true,
        ),
        (
            "array_table_unsupported",
            format!("{base_toml}\n[[targets.extra_arr]]\nentry = \"x\"\n"),
            "array tables are not supported",
            true,
        ),
        (
            "unknown_section",
            format!("{base_toml}\n[custom]\nx = 1\n"),
            "unknown section",
            true,
        ),
        (
            "duplicate_trigger_key",
            base_toml.replace(
                "trigger = \"agent\"",
                "trigger = \"agent\"\ntrigger = \"editor\"",
            ),
            "__ACCEPTS_EDITOR_LAST_WINS__",
            false,
        ),
        (
            "duplicate_target_section",
            format!("{base_toml}\n[targets.{ns}]\nentry = \"{ns}.managed\"\n"),
            "__ACCEPTS_DUPLICATE_SECTION__",
            false,
        ),
        (
            "multiline_modules_array",
            base_toml.replace(
                &format!("modules = [\"{ns}\", \"{ns}.managed\"]"),
                &format!("modules = [\n  \"{ns}\",\n  \"{ns}.managed\"\n]"),
            ),
            "expected an array of strings",
            true,
        ),
        (
            "root_escape_parent",
            base_toml.replace("root = \".\"", "root = \"..\""),
            "escapes",
            true,
        ),
        (
            "root_absolute",
            base_toml.replace("root = \".\"", "root = \"/tmp\""),
            "must be relative",
            true,
        ),
    ];

    let mut case_reports = Vec::new();
    for (name, content, expect, toml_ok) in cases {
        fs::write(&toml_path, &content)?;
        let toml_res = tomllib_parse_file(&toml_path);
        assert_eq!(
            toml_res.is_ok(),
            toml_ok,
            "tomllib expectation mismatch for {name}: {toml_res:?}"
        );
        let tree_before = fl::tree_digest(&project);
        let plan_res = sandbox_plan_raw(&mut session, &project, json!({})).await;
        if expect.starts_with("__ACCEPTS_") {
            assert!(
                plan_res.is_ok(),
                "{name}: Pilot parser expected to accept while tomllib rejected: {plan_res:?}"
            );
            // Also verify actual resolution via create for duplicate_trigger_key.
            if name == "duplicate_trigger_key" {
                let c = cpc::plan_and_create_managed(&mut session, &project, json!({}))
                    .await
                    .map_err(std::io::Error::other)?;
                assert_eq!(
                    c["data"]["managed"]["trigger"],
                    json!("editor"),
                    "Pilot silently takes last duplicate trigger key"
                );
                let eid = cpc::experiment_id(&c).map_err(std::io::Error::other)?;
                cpc::destroy_clean(&mut session, &eid)
                    .await
                    .map_err(std::io::Error::other)?;
            }
            case_reports.push(json!({
                "case": name, "tomllib": "rejected", "pilot_parser": "accepted",
                "pilot_resolved_trigger": if name == "duplicate_trigger_key" { json!("editor") } else { json!(null) },
                "contract_consistent_with_toml_spec": false,
            }));
        } else {
            assert!(
                plan_res.is_err(),
                "{name}: Pilot must reject subset/schema violation: {plan_res:?}"
            );
            let err = plan_res.unwrap_err();
            assert!(
                err.contains(expect),
                "{name}: expected error containing {expect:?}, got {err}"
            );
            assert_eq!(
                fl::tree_digest(&project),
                tree_before,
                "{name}: rejected plan must not write files"
            );
            case_reports.push(json!({
                "case": name, "tomllib": if toml_ok { "accepted" } else { "rejected" },
                "pilot_parser": "rejected", "pilot_error_fragment": expect,
            }));
        }
        // Zero experiments left behind by any rejection.
        assert!(
            cpc::list_experiments(&mut session)
                .await
                .map_err(std::io::Error::other)?
                .is_empty(),
            "{name} left experiment"
        );
        fs::write(&toml_path, &base_toml)?;
    }

    // Missing schema_version defaults to 1 (accepted and creatable).
    let no_schema = base_toml.replace("schema_version = 1\n", "");
    fs::write(&toml_path, &no_schema)?;
    let c_no_schema = cpc::plan_and_create_managed(&mut session, &project, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(c_no_schema["data"]["status"], json!("ready"));
    let nsid = cpc::experiment_id(&c_no_schema).map_err(std::io::Error::other)?;
    cpc::destroy_clean(&mut session, &nsid)
        .await
        .map_err(std::io::Error::other)?;
    fs::write(&toml_path, &base_toml)?;

    assert_eq!(
        fs::read_to_string(&toml_path)?,
        base_toml,
        "config must be restored at end"
    );
    session.close().await;
    fl::record_j_evidence(
        "J12",
        "config-toml-pilot-vs-tomllib",
        &json!({
            "base_fields_agree": true,
            "agent_default_external_write_no_reload": true,
            "trigger_omitted_defaults_agent": true,
            "explicit_trigger_param_overrides_toml_and_editor_save_triggers": true,
            "modules_param_replaces_not_unions": true,
            "multi_target_requires_name_and_loads_only_named": true,
            "duplicate_trigger_accepted_last_wins_by_pilot_but_rejected_by_tomllib": true,
            "duplicate_section_merged_by_pilot_but_rejected_by_tomllib": true,
            "multiline_array_valid_toml_accepted_by_tomllib_but_rejected_by_pilot": true,
            "cases": case_reports,
            "config_restored_exactly": true,
            "cleanup_verified_external": true,
            "toml_path_len": toml_path_str.len(),
        }),
    );
    Ok(())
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
