//! U9 draft replay and execution verification tests (V01–V05).
//! Evidence is observed through a real MCP stdio session, a disposable PTY
//! target, and isolated sandbox processes. No test asserts internal logs.

mod common;

use std::path::Path;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use common::pty::{PtyTarget, start_pty_target};
use common::{McpSession, find_binary};
use serde_json::{Value, json};

const REGRESSION_FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/testdata/debug/runtime/regression.lua"
);
const REGRESSION_MARKER: &str = "REGRESSION:visible";

fn repo_regression_source() -> Result<String, Box<dyn std::error::Error>> {
    Ok(std::fs::read_to_string(REGRESSION_FIXTURE)?)
}

fn version_source(source: &str, behavior: &str) -> String {
    source.replace(
        "local BEHAVIOR = \"fixed\"",
        &format!("local BEHAVIOR = \"{behavior}\""),
    )
}

struct Target {
    child: Child,
    socket: String,
}

impl Drop for Target {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start_target(dir: &Path, name: &str) -> Result<Target, Box<dyn std::error::Error>> {
    let socket = dir.join(format!("{name}.sock"));
    let socket_text = socket.display().to_string();
    let repo = env!("CARGO_MANIFEST_DIR");
    let rtp = format!("lua vim.opt.rtp:append('{repo}')");
    let child = std::process::Command::new(find_binary("nvim"))
        .args([
            "--headless",
            "--clean",
            "-u",
            "NONE",
            "--listen",
            &socket_text,
            "--cmd",
            &rtp,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let started = Instant::now();
    loop {
        if std::os::unix::net::UnixStream::connect(&socket).is_ok() {
            break;
        }
        if started.elapsed() > Duration::from_secs(10) {
            return Err(format!("work nvim did not listen on {socket_text}").into());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Ok(Target {
        child,
        socket: socket_text,
    })
}

async fn connect_socket(
    session: &mut McpSession,
    socket: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let connected = session.call("connect", json!({"target": socket})).await?;
    Ok(connected["connection_id"].as_str().unwrap().to_string())
}

async fn allow_auto_decision(
    session: &mut McpSession,
    connection_id: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    session
        .call(
            "exec_lua",
            json!({
                "connection_id": connection_id,
                "format": "json",
                "code": "vim.g.nvim_pilot_ui_auto_decision = 'allow'; return true"
            }),
        )
        .await?;
    Ok(())
}

async fn exec_lua(
    session: &mut McpSession,
    connection_id: &str,
    code: &str,
) -> Result<Value, Box<dyn std::error::Error>> {
    let response = session
        .call(
            "exec_lua",
            json!({
                "connection_id": connection_id,
                "format": "json",
                "code": code,
            }),
        )
        .await?;
    Ok(response.get("result").cloned().unwrap_or(response))
}

fn lua_quote(path: &str) -> String {
    path.replace('\\', "\\\\").replace('\'', "\\'")
}

async fn start_capture(
    session: &mut McpSession,
    connection_id: &str,
    scopes: &[&str],
    filters: Option<Value>,
) -> Result<(String, String), Box<dyn std::error::Error>> {
    start_capture_ms(session, connection_id, scopes, filters, 60000).await
}

async fn start_capture_ms(
    session: &mut McpSession,
    connection_id: &str,
    scopes: &[&str],
    filters: Option<Value>,
    duration_ms: u64,
) -> Result<(String, String), Box<dyn std::error::Error>> {
    let mut arguments = json!({
        "action": "start",
        "connection_id": connection_id,
        "capture": scopes,
        "duration_ms": duration_ms,
    });
    if let Some(filters) = filters {
        arguments["filters"] = filters;
    }
    let started = session.call("debug_session", arguments).await?;
    Ok((
        started["data"]["session_id"].as_str().unwrap().to_string(),
        started["data"]["handle_id"].as_str().unwrap().to_string(),
    ))
}

struct DraftFixture {
    session: McpSession,
    target: PtyTarget,
    connection_id: String,
    session_id: String,
    draft: Value,
    draft_hash: String,
}

impl DraftFixture {
    async fn new(dir: &Path, source: &str, width: i64) -> Result<Self, Box<dyn std::error::Error>> {
        Self::new_with_duration(dir, source, width, 60000).await
    }

    async fn new_with_duration(
        dir: &Path,
        source: &str,
        width: i64,
        duration_ms: u64,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let mut target = start_pty_target(dir, "draft-target")?;
        let mut session = McpSession::start().await?;
        let connection_id = connect_socket(&mut session, &target.socket).await?;
        allow_auto_decision(&mut session, &connection_id).await?;
        let path = dir.join("draft-regression.lua");
        std::fs::write(&path, source)?;
        let path_text = lua_quote(&path.display().to_string());
        exec_lua(
            &mut session,
            &connection_id,
            &format!("vim.g.regression_width = {width}; dofile('{path_text}'); return true"),
        )
        .await?;
        let (session_id, _handle_id) = start_capture_ms(
            &mut session,
            &connection_id,
            &["events", "errors", "keys", "ui"],
            Some(json!({
                "keymap_allowlist": [{"lhs": "<C-x>", "action": "open-regression"}],
            })),
            duration_ms,
        )
        .await?;
        tokio::time::sleep(Duration::from_millis(200)).await;
        target.key("<C-x>")?;
        let deadline = Instant::now() + Duration::from_secs(5);
        let draft = loop {
            let response = session
                .call(
                    "debug_session",
                    json!({"action": "status", "session_id": session_id}),
                )
                .await?;
            let lines = response
                .pointer("/data/ui/lines")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let visible = lines.iter().any(|line| {
                line.as_str()
                    .map(|text| text.contains(REGRESSION_MARKER))
                    .unwrap_or(false)
            });
            if visible || Instant::now() >= deadline {
                break session
                    .call(
                        "debug_session",
                        json!({"action": "draft", "session_id": session_id}),
                    )
                    .await?;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let data = draft["data"].clone();
        assert_eq!(
            data["auto_executable"], true,
            "draft should be executable: {data}"
        );
        let steps = data["steps"].as_array().cloned().unwrap_or_default();
        assert!(!steps.is_empty(), "draft steps empty: {data}");
        let draft_hash = data["draft_hash"].as_str().unwrap().to_string();
        let stopped = session
            .call(
                "debug_session",
                json!({"action": "stop", "session_id": session_id}),
            )
            .await?;
        assert_eq!(
            stopped
                .pointer("/data/cleanup/status")
                .and_then(Value::as_str),
            Some("confirmed"),
            "stop cleanup confirmation missing: {stopped}"
        );
        Ok(Self {
            session,
            target,
            connection_id,
            session_id,
            draft,
            draft_hash,
        })
    }
}

struct Experiment {
    id: String,
    pid: u32,
    trust_digest: String,
    private_root: Option<String>,
}

fn process_exists(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

async fn create_experiment(
    session: &mut McpSession,
    root: &Path,
    name: &str,
    behavior: &str,
    width: i64,
    source: &str,
) -> Result<Experiment, Box<dyn std::error::Error>> {
    let version_dir = root.join(name);
    let rtp_dir = version_dir.join("rtp");
    let plugin_dir = rtp_dir.join("plugin");
    std::fs::create_dir_all(&plugin_dir)?;
    let plugin_file = plugin_dir.join("regression.lua");
    std::fs::write(&plugin_file, version_source(source, behavior))?;
    let config = version_dir.join("init.lua");
    std::fs::write(&config, format!("vim.g.regression_width = {width}\n"))?;
    let config_text = config.display().to_string();
    let rtp_text = rtp_dir.display().to_string();
    let plan_args = json!({
        "action": "plan",
        "mode": "custom",
        "config_path": config_text,
        "plugin_dirs": [rtp_text],
        "ui_backend": "persistent",
        "label": name,
        "ttl_ms": 60000,
    });
    let planned = session.call("debug_sandbox", plan_args.clone()).await?;
    let trust_digest = planned
        .pointer("/data/plan/trust_digest")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("plan missing trust_digest: {planned}"))?
        .to_string();
    let mut create_args = plan_args;
    create_args["action"] = json!("create");
    create_args["confirm_trusted"] = json!(true);
    create_args["trust_digest"] = json!(trust_digest);
    let created = session.call("debug_sandbox", create_args).await?;
    let data = &created["data"];
    Ok(Experiment {
        id: data["experiment_id"].as_str().unwrap().to_string(),
        pid: data["pid"].as_u64().unwrap() as u32,
        trust_digest,
        private_root: data["private_root"].as_str().map(str::to_string),
    })
}

async fn destroy_experiment(
    session: &mut McpSession,
    experiment: &Experiment,
) -> Result<(), Box<dyn std::error::Error>> {
    let destroyed = session
        .call(
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": experiment.id}),
        )
        .await?;
    assert_eq!(
        destroyed.pointer("/data/status").and_then(Value::as_str),
        Some("closed"),
        "destroy failed: {destroyed}"
    );
    assert_eq!(
        destroyed.pointer("/data/cleanup/process_reaped"),
        Some(&json!(true)),
        "process not reaped: {destroyed}"
    );
    assert_eq!(
        destroyed.pointer("/data/cleanup/directory_removed"),
        Some(&json!(true)),
        "directory not removed: {destroyed}"
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while process_exists(experiment.pid) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        !process_exists(experiment.pid),
        "sandbox pid {} still alive after destroy",
        experiment.pid
    );
    if let Some(root) = &experiment.private_root {
        assert!(
            !Path::new(root).exists(),
            "sandbox private root still exists: {root}"
        );
    }
    Ok(())
}

async fn run_draft(
    session: &mut McpSession,
    experiment: &Experiment,
    steps: &[Value],
    capture_session_id: &str,
    draft_hash: &str,
    config_digest: &str,
    confirm: Option<bool>,
) -> Result<Value, String> {
    let mut draft = json!({
        "session_id": capture_session_id,
        "draft_hash": draft_hash,
        "config_digest": config_digest,
    });
    if let Some(confirm) = confirm {
        draft["confirm"] = json!(confirm);
    }
    session
        .call_raw(
            "debug_reproduce_issue",
            json!({
                "experiment_id": experiment.id,
                "steps": steps,
                "draft": draft,
            }),
        )
        .await
}

#[tokio::test]
async fn v01_headless_draft_and_three_version_replay() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let source = repo_regression_source()?;
    let mut draft = DraftFixture::new(dir.path(), &source, 0).await?;
    let draft_data = draft.draft["data"].clone();
    let steps = draft_data["steps"].as_array().unwrap().clone();
    assert_eq!(steps[0]["type"], "keys");
    assert_eq!(steps[0]["keys"], "<C-x>");
    assert!(
        steps
            .iter()
            .any(|step| step["type"] == "screen_wait" && step["text"] == REGRESSION_MARKER),
        "draft missing marker wait: {steps:?}"
    );
    assert!(
        steps
            .iter()
            .any(|step| step["type"] == "screen_assert" && step["text"] == REGRESSION_MARKER),
        "draft missing marker assertion: {steps:?}"
    );
    assert_eq!(
        draft_data["gaps"],
        json!([]),
        "unexpected gaps: {draft_data}"
    );
    assert!(
        draft_data["candidate_assertions"]
            .as_array()
            .map(|items| !items.is_empty())
            .unwrap_or(false),
        "candidate assertions missing: {draft_data}"
    );
    assert!(
        draft_data["required_confirmations"]
            .as_array()
            .map(|items| !items.is_empty())
            .unwrap_or(false),
        "required confirmations missing: {draft_data}"
    );
    let step_events = draft_data["step_events"].as_array().unwrap();
    assert!(!step_events.is_empty());
    assert!(
        step_events.iter().all(|event| event["source"]
            .as_str()
            .map(|source| !source.is_empty())
            .unwrap_or(false)),
        "step events missing source: {step_events:?}"
    );

    let mut experiments = Vec::new();
    for (name, behavior) in [("bad", "bad"), ("fixed", "fixed"), ("reverted", "reverted")] {
        experiments.push(
            create_experiment(&mut draft.session, dir.path(), name, behavior, 0, &source).await?,
        );
    }
    let mut results = std::collections::BTreeMap::new();
    for (index, name) in ["bad", "fixed", "reverted"].iter().enumerate() {
        let response = run_draft(
            &mut draft.session,
            &experiments[index],
            &steps,
            &draft.session_id,
            &draft.draft_hash,
            &experiments[index].trust_digest,
            Some(true),
        )
        .await
        .map_err(|error| std::io::Error::other(format!("{name}: {error}")))?;
        results.insert(name.to_string(), response);
    }
    let fixed = &results["fixed"];
    assert_eq!(
        fixed.pointer("/data/run/completed"),
        Some(&json!(true)),
        "fixed run failed: {fixed}"
    );
    assert_eq!(
        fixed.pointer("/data/verdict").and_then(Value::as_str),
        Some("pass"),
        "fixed verdict: {fixed}"
    );
    assert_eq!(fixed.pointer("/data/draft/verified"), Some(&json!(true)));
    assert_eq!(
        fixed
            .pointer("/data/draft/config_digest")
            .and_then(Value::as_str),
        Some(experiments[1].trust_digest.as_str())
    );
    let mut failure_shapes = Vec::new();
    for name in ["bad", "reverted"] {
        let response = &results[name];
        assert_eq!(
            response.pointer("/data/run/completed"),
            Some(&json!(false)),
            "{name} reproduced no failure: {response}"
        );
        let failed_index = response
            .pointer("/data/run/failed_index")
            .and_then(Value::as_u64)
            .expect("failed index");
        assert_eq!(failed_index, 1, "{name} failed at wrong step: {response}");
        let failed_step = response
            .pointer(&format!("/data/run/steps/{failed_index}"))
            .expect("failed step outcome");
        assert_eq!(failed_step["kind"], "screen_wait", "{name}: {failed_step}");
        assert_eq!(failed_step["status"], "timeout", "{name}: {failed_step}");
        assert_eq!(
            response
                .pointer("/data/run/steps")
                .and_then(Value::as_array)
                .map(Vec::len),
            Some(2),
            "{name} executed steps after the timeout: {response}"
        );
        assert_ne!(
            response.pointer("/data/verdict").and_then(Value::as_str),
            Some("pass"),
            "{name} passed despite timeout"
        );
        failure_shapes.push((
            failed_index,
            failed_step["kind"].clone(),
            failed_step["status"].clone(),
        ));
    }
    assert_eq!(
        failure_shapes[0], failure_shapes[1],
        "reverted failure did not match original failure"
    );

    for experiment in &experiments {
        destroy_experiment(&mut draft.session, experiment).await?;
    }
    let listed = draft
        .session
        .call("debug_sandbox", json!({"action": "list"}))
        .await?;
    assert_eq!(
        listed
            .pointer("/data/experiments")
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(0),
        "experiments remain after destroy: {listed}"
    );
    draft.session.close().await;
    drop(draft.target);
    Ok(())
}

#[tokio::test]
async fn v02_normal_width_control_passes_on_all_three_versions()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let source = repo_regression_source()?;
    let mut draft = DraftFixture::new(dir.path(), &source, 0).await?;
    let steps = draft.draft["data"]["steps"].as_array().unwrap().clone();
    let mut experiments = Vec::new();
    for (name, behavior) in [
        ("wide-bad", "bad"),
        ("wide-fixed", "fixed"),
        ("wide-reverted", "reverted"),
    ] {
        let experiment =
            create_experiment(&mut draft.session, dir.path(), name, behavior, 30, &source).await?;
        let response = run_draft(
            &mut draft.session,
            &experiment,
            &steps,
            &draft.session_id,
            &draft.draft_hash,
            &experiment.trust_digest,
            Some(true),
        )
        .await?;
        assert_eq!(
            response.pointer("/data/run/completed"),
            Some(&json!(true)),
            "{name} control run failed: {response}"
        );
        assert_eq!(
            response.pointer("/data/verdict").and_then(Value::as_str),
            Some("pass"),
            "{name} control verdict: {response}"
        );
        assert_eq!(response.pointer("/data/draft/verified"), Some(&json!(true)));
        experiments.push(experiment);
    }
    for experiment in &experiments {
        destroy_experiment(&mut draft.session, experiment).await?;
    }
    draft.session.close().await;
    drop(draft.target);
    Ok(())
}

#[tokio::test]
async fn v03_gaps_block_execution_and_range_gaps_are_explicit()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let source = repo_regression_source()?;
    let sentinel = dir.path().join("u9-gap-sentinel");
    let sentinel_text = sentinel.display().to_string();

    // Session 1: raw/insert/unmatched/recursive/error evidence produces gaps
    // and never turns log text into an executable command.
    let mut target = start_pty_target(dir.path(), "gap-target")?;
    let mut session = McpSession::start().await?;
    let connection_id = connect_socket(&mut session, &target.socket).await?;
    allow_auto_decision(&mut session, &connection_id).await?;
    let path = dir.path().join("gap-regression.lua");
    std::fs::write(&path, &source)?;
    let path_text = lua_quote(&path.display().to_string());
    exec_lua(
        &mut session,
        &connection_id,
        &format!(
            "vim.g.regression_width = 0; dofile('{path_text}'); \
             vim.keymap.set('n', '<C-y>', '<C-x>', {{ remap = true }}); return true"
        ),
    )
    .await?;
    let (session_id, _handle_id) = start_capture(
        &mut session,
        &connection_id,
        &["events", "errors", "keys", "ui"],
        Some(json!({
            "keymap_allowlist": [
                {"lhs": "<C-x>", "action": "safe-action"},
                {"lhs": "<C-y>", "action": "recursive-action"},
            ],
        })),
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    target.key("<C-x>")?;
    tokio::time::sleep(Duration::from_millis(150)).await;
    target.key("<C-y>")?;
    target.key("z")?;
    target.key("<Esc>")?;
    target.key("i")?;
    target.key("PASTED-U9-SECRET")?;
    target.key("<Esc>")?;
    target.key(":")?;
    target.key("<Esc>")?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let draft = session
        .call(
            "debug_session",
            json!({"action": "draft", "session_id": session_id}),
        )
        .await?;
    let data = &draft["data"];
    assert_eq!(
        data["auto_executable"], false,
        "gaps allowed execution: {data}"
    );
    let gaps = data["gaps"].as_array().cloned().unwrap_or_default();
    assert!(!gaps.is_empty(), "expected gaps: {data}");
    let gap_text = serde_json::to_string(&gaps)?;
    assert!(
        gap_text.contains("input_mode_i") || gap_text.contains("synthetic_or_paste_input"),
        "insert/paste gap missing: {gaps:?}"
    );
    assert!(
        gap_text.contains("input_mode_c") || gap_text.contains("input_mode_"),
        "command input gap missing: {gaps:?}"
    );
    assert!(
        gap_text.contains("unmatched_key"),
        "unmatched key gap missing: {gaps:?}"
    );
    assert!(
        gap_text.contains("unresolved_key_mapping") || gap_text.contains("recursive_unresolved"),
        "recursive mapping gap missing: {gaps:?}"
    );
    let steps_text = serde_json::to_string(&data["steps"])?;
    assert!(!steps_text.contains("PASTED-U9-SECRET"));
    assert!(!steps_text.contains(&sentinel_text));
    assert!(!steps_text.contains("touch"));
    assert!(!sentinel.exists(), "log text executed a command");

    // Attempting to execute a gapped draft is refused before any step runs.
    let experiment =
        create_experiment(&mut session, dir.path(), "gap-exp", "fixed", 0, &source).await?;
    let refused = run_draft(
        &mut session,
        &experiment,
        data["steps"].as_array().unwrap(),
        session_id.as_str(),
        data["draft_hash"].as_str().unwrap(),
        &experiment.trust_digest,
        Some(true),
    )
    .await
    .expect_err("gapped draft must be rejected");
    assert!(
        refused.contains("draft_gaps_blocked"),
        "unexpected gap refusal: {refused}"
    );
    assert!(!sentinel.exists());
    destroy_experiment(&mut session, &experiment).await?;

    // Terminal-mode input also records a gap (no raw terminal bytes stored).
    exec_lua(
        &mut session,
        &connection_id,
        "vim.cmd('enew'); local term = vim.api.nvim_get_current_buf(); \
         vim.fn.termopen({'/bin/cat'}); vim.cmd('startinsert'); \
         vim.api.nvim_input('TERM-U9'); return true",
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let terminal_draft = session
        .call(
            "debug_session",
            json!({"action": "draft", "session_id": session_id}),
        )
        .await?;
    let terminal_text = serde_json::to_string(&terminal_draft["data"]["gaps"])?;
    assert!(
        terminal_text.contains("input_mode_t") || terminal_text.contains("terminal"),
        "terminal gap missing: {terminal_text}"
    );
    assert!(!terminal_text.contains("TERM-U9"));
    let _ = session
        .call(
            "debug_session",
            json!({"action": "stop", "session_id": session_id}),
        )
        .await;

    // Headless paste and terminal input also produce gaps without storing
    // raw input text (C03-style programmatic and terminal injection).
    let paste_target = start_target(dir.path(), "paste-gap")?;
    let mut paste_session = McpSession::start().await?;
    let paste_conn = connect_socket(&mut paste_session, &paste_target.socket).await?;
    allow_auto_decision(&mut paste_session, &paste_conn).await?;
    let (paste_session_id, _) = start_capture(
        &mut paste_session,
        &paste_conn,
        &["events", "errors", "keys"],
        None,
    )
    .await?;
    exec_lua(
        &mut paste_session,
        &paste_conn,
        "vim.api.nvim_buf_set_lines(0, 0, -1, false, {''}); \
         vim.api.nvim_feedkeys('i', 'x', false); \
         vim.api.nvim_paste('PASTED-U9-SECRET', true, -1); \
         vim.api.nvim_feedkeys('<Esc>', 'x', false); return true",
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let paste_terminal_ok = exec_lua(
        &mut paste_session,
        &paste_conn,
        "local buf = vim.api.nvim_create_buf(false, true); \
         vim.api.nvim_set_current_buf(buf); \
         local ok = pcall(vim.fn.termopen, {'/bin/cat'}); \
         if ok then vim.cmd('startinsert') end; \
         vim.g.v03_terminal_buf = buf; return ok",
    )
    .await?;
    assert_eq!(paste_terminal_ok, json!(true));
    exec_lua(
        &mut paste_session,
        &paste_conn,
        "vim.api.nvim_input('TERM-U9'); return true",
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let error_text = format!("E999: :!touch {sentinel_text}");
    exec_lua(
        &mut paste_session,
        &paste_conn,
        &format!("vim.api.nvim_err_writeln([[{}]]); return true", error_text),
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(250)).await;
    let paste_draft = paste_session
        .call(
            "debug_session",
            json!({"action": "draft", "session_id": paste_session_id}),
        )
        .await?;
    let paste_data = &paste_draft["data"];
    assert_eq!(paste_data["auto_executable"], false);
    let paste_gaps = serde_json::to_string(&paste_data["gaps"])?;
    assert!(
        paste_gaps.contains("input_mode_i") || paste_gaps.contains("synthetic_or_paste_input"),
        "paste/insert gap missing: {paste_gaps}"
    );
    assert!(
        paste_gaps.contains("input_mode_t") || paste_gaps.contains("terminal"),
        "terminal gap missing: {paste_gaps}"
    );
    assert!(
        paste_gaps.contains("untrusted_error_log"),
        "error log gap missing: {paste_gaps}"
    );
    let paste_text = serde_json::to_string(&paste_data)?;
    assert!(!paste_text.contains("PASTED-U9-SECRET"));
    assert!(!paste_text.contains("TERM-U9"));
    assert!(!paste_text.contains(&sentinel_text));
    assert!(!paste_text.contains("touch"));
    assert!(!sentinel.exists());
    let _ = exec_lua(
        &mut paste_session,
        &paste_conn,
        "pcall(vim.api.nvim_buf_delete, vim.g.v03_terminal_buf, { force = true }); return true",
    )
    .await;
    let _ = paste_session
        .call(
            "debug_session",
            json!({"action": "stop", "session_id": paste_session_id}),
        )
        .await;
    paste_session.close().await;

    // Session 2: range eviction produces an explicit evicted-range gap.
    let mut overflow_target = start_target(dir.path(), "overflow")?;
    let mut overflow_session = McpSession::start().await?;
    let overflow_conn = connect_socket(&mut overflow_session, &overflow_target.socket).await?;
    allow_auto_decision(&mut overflow_session, &overflow_conn).await?;
    let (overflow_session_id, _) =
        start_capture(&mut overflow_session, &overflow_conn, &["events"], None).await?;
    for _chunk in 0..13 {
        exec_lua(
            &mut overflow_session,
            &overflow_conn,
            "for i = 1, 200 do vim.cmd('doautocmd WinEnter') end; return true",
        )
        .await?;
        tokio::time::sleep(Duration::from_millis(40)).await;
        let _ = overflow_session
            .call(
                "debug_session",
                json!({"action": "status", "session_id": overflow_session_id}),
            )
            .await?;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    let overflow_draft = overflow_session
        .call(
            "debug_session",
            json!({
                "action": "draft",
                "session_id": overflow_session_id,
                "from_seq": 0,
            }),
        )
        .await?;
    let overflow_data = &overflow_draft["data"];
    assert_eq!(
        overflow_data["auto_executable"], false,
        "evicted range must not auto execute: {overflow_data}"
    );
    let overflow_gaps = serde_json::to_string(&overflow_data["gaps"])?;
    assert!(
        overflow_gaps.contains("evicted"),
        "evicted range gap missing: {overflow_gaps}"
    );

    // Both capture targets remain usable for normal queries afterwards.
    let still_working = exec_lua(&mut overflow_session, &overflow_conn, "return 2 + 2").await?;
    assert_eq!(still_working, json!(4));
    overflow_session.close().await;
    session.close().await;
    let _ = &mut overflow_target;
    let _ = &mut target;
    Ok(())
}

#[tokio::test]
async fn v04_confirmation_config_steps_and_timeout_checks() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    let source = repo_regression_source()?;
    let mut draft = DraftFixture::new(dir.path(), &source, 0).await?;
    let steps = draft.draft["data"]["steps"].as_array().unwrap().clone();
    let fixed = create_experiment(
        &mut draft.session,
        dir.path(),
        "confirm-fixed",
        "fixed",
        0,
        &source,
    )
    .await?;

    let missing = run_draft(
        &mut draft.session,
        &fixed,
        &steps,
        &draft.session_id,
        &draft.draft_hash,
        &fixed.trust_digest,
        None,
    )
    .await
    .expect_err("missing trust confirmation must be rejected");
    assert!(
        missing.contains("confirmation_required"),
        "unexpected missing confirmation error: {missing}"
    );

    let false_confirm = run_draft(
        &mut draft.session,
        &fixed,
        &steps,
        &draft.session_id,
        &draft.draft_hash,
        &fixed.trust_digest,
        Some(false),
    )
    .await
    .expect_err("confirm=false must be rejected");
    assert!(
        false_confirm.contains("confirmation_required"),
        "unexpected confirm=false error: {false_confirm}"
    );

    let wrong_digest = run_draft(
        &mut draft.session,
        &fixed,
        &steps,
        &draft.session_id,
        &draft.draft_hash,
        "not-the-current-config-digest",
        Some(true),
    )
    .await
    .expect_err("wrong config digest must be rejected");
    assert!(
        wrong_digest.contains("configuration_changed"),
        "unexpected config mismatch error: {wrong_digest}"
    );

    let mut changed_steps = steps.clone();
    changed_steps[0]["keys"] = json!("<C-z>");
    let changed = run_draft(
        &mut draft.session,
        &fixed,
        &changed_steps,
        &draft.session_id,
        &draft.draft_hash,
        &fixed.trust_digest,
        Some(true),
    )
    .await
    .expect_err("changed steps must be rejected");
    assert!(
        changed.contains("draft_changed"),
        "unexpected changed steps error: {changed}"
    );
    assert!(!changed.contains("\"run\""));

    let tampered = run_draft(
        &mut draft.session,
        &fixed,
        &steps,
        &draft.session_id,
        "00000000deadbeef",
        &fixed.trust_digest,
        Some(true),
    )
    .await
    .expect_err("unknown draft hash must be rejected");
    assert!(
        tampered.contains("draft_changed") || tampered.contains("draft_not_found"),
        "unexpected tampered hash error: {tampered}"
    );

    // The working capture target stays usable after every rejection above.
    let edited = exec_lua(
        &mut draft.session,
        &draft.connection_id,
        "vim.api.nvim_buf_set_lines(0, 0, -1, false, {'working-instance-ok'}); return vim.api.nvim_buf_get_lines(0, 0, -1, false)[1]",
    )
    .await?;
    assert_eq!(edited, json!("working-instance-ok"));

    // A confirmed draft on the broken version times out at the wait step and
    // stops before later steps; temporary processes are then cleaned up.
    let bad = create_experiment(
        &mut draft.session,
        dir.path(),
        "confirm-bad",
        "bad",
        0,
        &source,
    )
    .await?;
    let timed_out = run_draft(
        &mut draft.session,
        &bad,
        &steps,
        &draft.session_id,
        &draft.draft_hash,
        &bad.trust_digest,
        Some(true),
    )
    .await?;
    assert_eq!(
        timed_out.pointer("/data/run/completed"),
        Some(&json!(false))
    );
    assert_eq!(timed_out.pointer("/data/run/failed_index"), Some(&json!(1)));
    assert_eq!(
        timed_out.pointer("/data/run/steps/1/status"),
        Some(&json!("timeout")),
        "timeout step outcome: {timed_out}"
    );
    assert_eq!(
        timed_out
            .pointer("/data/run/steps")
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(2),
        "steps after timeout should not run: {timed_out}"
    );
    destroy_experiment(&mut draft.session, &fixed).await?;
    destroy_experiment(&mut draft.session, &bad).await?;
    draft.session.close().await;
    drop(draft.target);
    Ok(())
}

#[tokio::test]
async fn v05_legacy_replay_contract_unchanged() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let mut session = McpSession::start().await?;
    let planned = session
        .call(
            "debug_sandbox",
            json!({"action": "plan", "mode": "minimal"}),
        )
        .await?;
    let trust_digest = planned
        .pointer("/data/plan/trust_digest")
        .and_then(Value::as_str)
        .unwrap()
        .to_string();
    let created = session
        .call(
            "debug_sandbox",
            json!({
                "action": "create",
                "mode": "minimal",
                "confirm_trusted": true,
                "trust_digest": trust_digest,
            }),
        )
        .await?;
    let experiment = Experiment {
        id: created["data"]["experiment_id"]
            .as_str()
            .unwrap()
            .to_string(),
        pid: created["data"]["pid"].as_u64().unwrap() as u32,
        trust_digest: trust_digest.clone(),
        private_root: created["data"]["private_root"].as_str().map(str::to_string),
    };
    let steps = vec![json!({
        "type": "assert",
        "lua": "1 + 1",
        "op": "eq",
        "value": 2,
    })];
    let legacy = session
        .call(
            "debug_reproduce_issue",
            json!({"experiment_id": experiment.id, "steps": steps}),
        )
        .await?;
    assert_eq!(legacy.pointer("/data/run/completed"), Some(&json!(true)));
    assert_eq!(
        legacy.pointer("/data/verdict").and_then(Value::as_str),
        Some("pass")
    );
    assert!(
        legacy.pointer("/data/draft").is_none(),
        "legacy response unexpectedly gained a draft field: {legacy}"
    );

    let failing_steps = vec![json!({
        "type": "assert",
        "lua": "1 + 1",
        "op": "eq",
        "value": 3,
    })];
    let failing = session
        .call(
            "debug_reproduce_issue",
            json!({"experiment_id": experiment.id, "steps": failing_steps}),
        )
        .await?;
    assert_eq!(failing.pointer("/data/run/completed"), Some(&json!(false)));
    assert_eq!(
        failing.pointer("/data/verdict").and_then(Value::as_str),
        Some("fail")
    );
    assert!(failing.pointer("/data/draft").is_none());

    let unknown = session
        .call_raw(
            "debug_reproduce_issue",
            json!({"experiment_id": "exp-does-not-exist", "steps": []}),
        )
        .await
        .expect_err("unknown experiment must be rejected");
    assert!(
        unknown.contains("unknown experiment"),
        "unexpected legacy rejection: {unknown}"
    );
    destroy_experiment(&mut session, &experiment).await?;
    session.close().await;
    drop(dir);
    Ok(())
}

#[tokio::test]
async fn v06_expired_and_cleared_drafts_are_rejected_before_any_step()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let source = repo_regression_source()?;

    // Clear closes the session and its drafts without waiting for a deadline.
    {
        let mut cleared = DraftFixture::new(dir.path(), &source, 0).await?;
        let steps = cleared.draft["data"]["steps"].as_array().unwrap().clone();
        let experiment = create_experiment(
            &mut cleared.session,
            dir.path(),
            "cleared-exp",
            "fixed",
            0,
            &source,
        )
        .await?;
        cleared
            .session
            .call(
                "debug_session",
                json!({"action": "clear", "session_id": cleared.session_id}),
            )
            .await?;
        let refused = run_draft(
            &mut cleared.session,
            &experiment,
            &steps,
            &cleared.session_id,
            &cleared.draft_hash,
            &experiment.trust_digest,
            Some(true),
        )
        .await
        .expect_err("cleared draft must be rejected");
        assert!(
            refused.contains("session_closed")
                || refused.contains("authorization_expired")
                || refused.contains("draft_changed")
                || refused.contains("draft_not_found"),
            "unexpected cleared draft error: {refused}"
        );
        destroy_experiment(&mut cleared.session, &experiment).await?;
        cleared.session.close().await;
    }

    // Expired read window: the same confirmed steps and config digest must be
    // rejected both before and after another read attempt, with zero steps run.
    {
        let mut expired = DraftFixture::new_with_duration(dir.path(), &source, 0, 5000).await?;
        let steps = expired.draft["data"]["steps"].as_array().unwrap().clone();
        let experiment = create_experiment(
            &mut expired.session,
            dir.path(),
            "expired-exp",
            "fixed",
            0,
            &source,
        )
        .await?;
        tokio::time::sleep(Duration::from_millis(61_500)).await;
        let first = run_draft(
            &mut expired.session,
            &experiment,
            &steps,
            &expired.session_id,
            &expired.draft_hash,
            &experiment.trust_digest,
            Some(true),
        )
        .await
        .expect_err("expired draft must be rejected without a prior read");
        assert!(
            first.contains("authorization_expired") || first.contains("draft_not_found"),
            "unexpected expired draft error: {first}"
        );
        assert!(!first.contains("\"run\""));
        let read = expired
            .session
            .call_raw(
                "debug_session",
                json!({"action": "read", "session_id": expired.session_id}),
            )
            .await
            .expect_err("expired session read must fail");
        assert!(
            read.contains("authorization_expired") || read.contains("session_closed"),
            "unexpected expired read error: {read}"
        );
        let second = run_draft(
            &mut expired.session,
            &experiment,
            &steps,
            &expired.session_id,
            &expired.draft_hash,
            &experiment.trust_digest,
            Some(true),
        )
        .await
        .expect_err("expired draft must stay rejected after a read");
        assert!(
            second.contains("authorization_expired")
                || second.contains("draft_not_found")
                || second.contains("session_closed"),
            "unexpected second expired error: {second}"
        );
        destroy_experiment(&mut expired.session, &experiment).await?;
        expired.session.close().await;
    }
    Ok(())
}

#[tokio::test]
async fn v07_frame_evidence_is_pinned_to_range_and_target_loss_blocks_replay()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let source = repo_regression_source()?;

    // Part A: the same marker range must keep the first captured frame even
    // after the screen changes and after the session stops.
    let frame_dir = dir.path().join("frame-target");
    std::fs::create_dir_all(&frame_dir)?;
    let frame_target = start_target(&frame_dir, "frame")?;
    let mut session = McpSession::start().await?;
    let conn = connect_socket(&mut session, &frame_target.socket).await?;
    allow_auto_decision(&mut session, &conn).await?;
    let (frame_session, _) = start_capture(&mut session, &conn, &["events", "ui"], None).await?;
    exec_lua(
        &mut session,
        &conn,
        "vim.api.nvim_buf_set_lines(0, 0, -1, false, {'REGRESSION:first'}); vim.cmd('redraw!'); return true",
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(250)).await;
    let mark = session
        .call(
            "debug_session",
            json!({"action": "mark", "session_id": frame_session, "label": "first"}),
        )
        .await?;
    let seq = mark["data"]["cursor"].as_u64().expect("marker cursor");
    let read = session
        .call(
            "debug_session",
            json!({"action": "read", "session_id": frame_session, "limit": 100}),
        )
        .await?;
    let marker_seq = read["data"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["type"] == json!("marker") && event["label"] == json!("first"))
        .map(|event| event["receive_seq"].as_u64().unwrap())
        .unwrap_or(seq);
    let bounded_request = json!({
        "action": "draft",
        "session_id": frame_session,
        "from_seq": marker_seq,
        "to_seq": marker_seq,
    });
    let first_draft = session
        .call("debug_session", bounded_request.clone())
        .await?;
    let first_assertions = first_draft["data"]["candidate_assertions"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        first_assertions
            .iter()
            .any(|assertion| assertion["text"] == json!("REGRESSION:first")),
        "first range draft missing first marker: {first_draft}"
    );
    assert!(
        !first_assertions
            .iter()
            .any(|assertion| assertion["text"] == json!("REGRESSION:second")),
        "{first_draft}"
    );
    assert!(
        first_draft["data"]["ui_evidence"]
            .as_array()
            .is_some_and(|items| !items.is_empty()),
        "draft lacks ui evidence: {first_draft}"
    );
    exec_lua(
        &mut session,
        &conn,
        "vim.api.nvim_buf_set_lines(0, 0, -1, false, {'REGRESSION:second'}); vim.cmd('redraw!'); return true",
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(250)).await;
    let second_draft = session
        .call("debug_session", bounded_request.clone())
        .await?;
    let second_assertions = second_draft["data"]["candidate_assertions"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        second_assertions
            .iter()
            .any(|assertion| assertion["text"] == json!("REGRESSION:first"))
            && !second_assertions
                .iter()
                .any(|assertion| assertion["text"] == json!("REGRESSION:second")),
        "later screen borrowed into earlier range: {second_draft}"
    );
    session
        .call(
            "debug_session",
            json!({"action": "stop", "session_id": frame_session}),
        )
        .await?;
    let stopped_draft = session
        .call("debug_session", bounded_request.clone())
        .await?;
    assert!(
        stopped_draft["data"]["candidate_assertions"]
            .as_array()
            .is_some_and(|items| items
                .iter()
                .any(|assertion| assertion["text"] == json!("REGRESSION:first"))),
        "frozen draft lost pinned frame: {stopped_draft}"
    );
    session
        .call(
            "debug_session",
            json!({"action": "clear", "session_id": frame_session}),
        )
        .await?;
    let cleared = session
        .call_raw(
            "debug_session",
            json!({"action": "draft", "session_id": frame_session}),
        )
        .await
        .unwrap_err();
    assert!(
        cleared.contains("session_closed") || cleared.contains("authorization_expired"),
        "{cleared}"
    );
    session.close().await;

    // Part B: target queue loss appears as an explicit gap tied to a receive
    // anchor, blocks automatic execution, and an explicit range after the loss
    // is not blocked. Repeated overflow also records Rust-side eviction.
    let overflow_dir = dir.path().join("overflow-target");
    std::fs::create_dir_all(&overflow_dir)?;
    let overflow_target = start_target(&overflow_dir, "overflow")?;
    let mut overflow = McpSession::start().await?;
    let overflow_conn = connect_socket(&mut overflow, &overflow_target.socket).await?;
    allow_auto_decision(&mut overflow, &overflow_conn).await?;
    let (overflow_session, _) =
        start_capture(&mut overflow, &overflow_conn, &["events", "ui"], None).await?;
    exec_lua(
        &mut overflow,
        &overflow_conn,
        "vim.api.nvim_buf_set_lines(0, 0, -1, false, {'REGRESSION:visible'}); vim.cmd('redraw!'); return true",
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(250)).await;
    let original = overflow
        .call(
            "debug_session",
            json!({"action": "draft", "session_id": overflow_session}),
        )
        .await?;
    assert_eq!(
        original["data"]["auto_executable"],
        json!(true),
        "{original}"
    );
    assert!(
        original["data"]["steps"]
            .as_array()
            .is_some_and(|steps| steps
                .iter()
                .any(|step| step["type"] == json!("screen_wait"))),
        "{original}"
    );
    exec_lua(
        &mut overflow,
        &overflow_conn,
        "local ui = require('nvim-pilot.ui'); for _ = 1, 800 do ui.capture_mark('x') end; return true",
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let read = overflow
        .call(
            "debug_session",
            json!({"action": "read", "session_id": overflow_session, "limit": 10}),
        )
        .await?;
    let summary = read["data"]["summary"].clone();
    assert!(
        summary["target_dropped"]["total"].as_u64().unwrap_or(0) > 0,
        "target overflow not reported: {summary}"
    );
    assert_eq!(summary["evicted"]["total"], json!(0), "{summary}");
    let gapped = overflow
        .call(
            "debug_session",
            json!({"action": "draft", "session_id": overflow_session}),
        )
        .await?;
    assert_eq!(gapped["data"]["auto_executable"], json!(false), "{gapped}");
    let gaps = gapped["data"]["gaps"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let loss_gap = gaps
        .iter()
        .find(|gap| gap["kind"] == json!("target_queue_overflow"))
        .cloned()
        .unwrap_or_else(|| panic!("target loss gap missing: {gapped}"));
    let anchor = loss_gap["after_receive_seq"]
        .as_u64()
        .expect("loss anchor receive seq");
    let after_loss = overflow
        .call(
            "debug_session",
            json!({
                "action": "draft",
                "session_id": overflow_session,
                "from_seq": anchor + 2,
                "to_seq": anchor + 2,
            }),
        )
        .await?;
    assert!(
        !after_loss["data"]["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|gap| gap["kind"] == json!("target_queue_overflow")),
        "unrelated loss blocked later range: {after_loss}"
    );
    let rejection = overflow_dir.join("exp");
    std::fs::create_dir_all(&rejection)?;
    let experiment =
        create_experiment(&mut overflow, &rejection, "gapped-exp", "fixed", 0, &source).await?;
    let refused = run_draft(
        &mut overflow,
        &experiment,
        gapped["data"]["steps"].as_array().unwrap(),
        overflow_session.as_str(),
        gapped["data"]["draft_hash"].as_str().unwrap(),
        &experiment.trust_digest,
        Some(true),
    )
    .await
    .expect_err("target-loss draft must be blocked");
    assert!(refused.contains("draft_gaps_blocked"), "{refused}");
    destroy_experiment(&mut overflow, &experiment).await?;

    for _ in 0..3 {
        exec_lua(
            &mut overflow,
            &overflow_conn,
            "local ui = require('nvim-pilot.ui'); for _ = 1, 800 do ui.capture_mark('y') end; return true",
        )
        .await?;
        tokio::time::sleep(Duration::from_millis(450)).await;
    }
    let both = overflow
        .call(
            "debug_session",
            json!({"action": "status", "session_id": overflow_session}),
        )
        .await?;
    assert!(
        both["data"]["captured"]["evicted"]["total"]
            .as_u64()
            .unwrap_or(0)
            > 0
            && both["data"]["captured"]["target_dropped"]["total"]
                .as_u64()
                .unwrap_or(0)
                > 0,
        "both-side loss not recorded: {both}"
    );
    let both_draft = overflow
        .call(
            "debug_session",
            json!({"action": "draft", "session_id": overflow_session}),
        )
        .await?;
    assert_eq!(
        both_draft["data"]["auto_executable"],
        json!(false),
        "{both_draft}"
    );
    let both_gaps = serde_json::to_string(&both_draft["data"]["gaps"])?;
    assert!(
        both_gaps.contains("evicted") && both_gaps.contains("target_queue_overflow"),
        "both-side loss gaps missing: {both_gaps}"
    );
    overflow.close().await;
    Ok(())
}

async fn u345_minimal(
    session: &mut McpSession,
) -> Result<(String, String, u32), Box<dyn std::error::Error>> {
    let created = session
        .call(
            "debug_sandbox",
            json!({ "action": "create", "mode": "minimal" }),
        )
        .await?;
    let id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();
    let root = created["data"]["private_root"]
        .as_str()
        .unwrap()
        .to_string();
    let pid = created["data"]["pid"].as_u64().unwrap() as u32;
    Ok((id, root, pid))
}

async fn u345_run_lua(
    session: &mut McpSession,
    id: &str,
    code: &str,
    extra: Value,
) -> Result<Value, Box<dyn std::error::Error>> {
    let mut step = json!({ "type": "lua", "code": code });
    for (k, v) in extra.as_object().into_iter().flatten() {
        step[k] = v.clone();
    }
    session
        .call(
            "debug_sandbox",
            json!({ "action": "run", "experiment_id": id, "steps": [step] }),
        )
        .await
}

#[tokio::test]
async fn u3_request_schema_budgets_and_plugins_contract() -> Result<(), Box<dyn std::error::Error>>
{
    let mut session = McpSession::start().await?;
    let tools = session.list_tools().await.expect("tools/list");
    let debug_sandbox = tools
        .iter()
        .find(|t| t["name"] == "debug_sandbox")
        .expect("debug_sandbox tool");
    let input_schema = &debug_sandbox["inputSchema"];
    let variants = input_schema["$defs"]["Step"]["oneOf"]
        .as_array()
        .expect("Step oneOf schema");
    let variant = |kind: &str| -> &Value {
        variants
            .iter()
            .find(|v| v["properties"]["type"]["const"] == json!(kind))
            .unwrap_or_else(|| panic!("missing variant {kind}"))
    };
    assert!(variant("lua")["properties"]["timeout_ms"].is_object());
    assert!(variant("command")["properties"]["timeout_ms"].is_object());
    assert!(variant("trigger")["properties"]["timeout_ms"].is_null());
    assert_eq!(variant("lua")["required"], json!(["type", "code"]));

    // Non-bisect non-empty plugins rejected in both plan and create before side effects.
    let plugin_dir = tempfile::tempdir()?;
    for action in ["plan", "create"] {
        let err = session
            .call_raw(
                "debug_sandbox",
                json!({
                    "action": action,
                    "mode": "custom",
                    "plugin_dirs": [plugin_dir.path()],
                    "plugins": [{ "name": "p", "dir": plugin_dir.path(), "module": "p" }]
                }),
            )
            .await
            .expect_err("custom plugins must be rejected");
        assert!(
            err.contains("plugin_dirs") && err.contains("bisect"),
            "{err}"
        );
    }
    let empty_plugins_plan = session
        .call(
            "debug_sandbox",
            json!({
                "action": "plan",
                "mode": "custom",
                "plugin_dirs": [plugin_dir.path()],
                "plugins": []
            }),
        )
        .await?;
    assert_eq!(empty_plugins_plan["data"]["plan"]["mode"], json!("custom"));

    let (id, _root, _pid) = u345_minimal(&mut session).await?;
    // Top-level timeout_ms out-of-range rejected before first write.
    for bad in [99, 30001] {
        let err = session
            .call_raw(
                "debug_sandbox",
                json!({
                    "action": "run",
                    "experiment_id": id,
                    "timeout_ms": bad,
                    "steps": [{ "type": "lua", "code": "io.open('u3_top_sentinel.txt','w'):write('x')" }]
                }),
            )
            .await
            .expect_err("top-level out-of-range timeout_ms must fail");
        assert!(err.contains("100-30000"), "{err}");
    }
    let check = u345_run_lua(
        &mut session,
        &id,
        "return vim.fn.filereadable('u3_top_sentinel.txt')",
        json!({}),
    )
    .await?;
    assert_eq!(
        check["data"]["run"]["steps"][0]["result"]["returned"],
        json!(0),
        "{check}"
    );

    // Step 2 invalid field/budget or Trigger timeout_ms must leave step 1 unexecuted.
    let bad_batches = [
        json!([
            { "type": "lua", "code": "io.open('u3_step1_a.txt','w'):write('x')" },
            { "type": "lua", "code": "return 1", "timeout_ms": 99 }
        ]),
        json!([
            { "type": "lua", "code": "io.open('u3_step1_b.txt','w'):write('x')" },
            { "type": "lua", "cod": "return 1" }
        ]),
        json!([
            { "type": "lua", "code": "io.open('u3_step1_c.txt','w'):write('x')" },
            { "type": "trigger", "event": "BufEnter", "timeout_ms": 500 }
        ]),
        json!([
            { "type": "lua", "code": "io.open('u3_step1_d.txt','w'):write('x')" },
            { "type": "tests", "runner": "lua", "file": "x.lua", "timeout_ms": 700000 }
        ]),
        json!([
            { "type": "lua", "code": "io.open('u3_step1_e.txt','w'):write('x')" },
            { "type": "command", "command": "echo 1", "timeout_ms": 30001 }
        ]),
    ];
    for batch in bad_batches {
        let res = session
            .call(
                "debug_sandbox",
                json!({ "action": "run", "experiment_id": id, "steps": batch }),
            )
            .await;
        assert!(
            res.is_err(),
            "batch must be rejected before step 0: {batch}"
        );
    }
    let files_check = u345_run_lua(
        &mut session,
        &id,
        "return vim.fn.filereadable('u3_step1_a.txt') + vim.fn.filereadable('u3_step1_b.txt') + vim.fn.filereadable('u3_step1_c.txt') + vim.fn.filereadable('u3_step1_d.txt') + vim.fn.filereadable('u3_step1_e.txt')",
        json!({}),
    )
    .await?;
    assert_eq!(
        files_check["data"]["run"]["steps"][0]["result"]["returned"],
        json!(0),
        "{files_check}"
    );

    // Wait condition timeout keeps condition error_type and does not quarantine writes.
    let w = session
        .call(
            "debug_sandbox",
            json!({ "action": "run", "experiment_id": id, "steps": [{ "type": "wait", "condition": "false", "timeout_ms": 150 }] }),
        )
        .await?;
    assert_eq!(
        w["data"]["run"]["steps"][0]["status"],
        json!("timeout"),
        "{w}"
    );
    assert_eq!(
        w["data"]["run"]["steps"][0]["result"]["error_type"],
        json!("wait_timeout"),
        "{w}"
    );
    assert_eq!(
        w["data"]["run"]["steps"][0]["result"]["satisfied"],
        json!(false),
        "{w}"
    );
    let after_wait = u345_run_lua(&mut session, &id, "return 7", json!({})).await?;
    assert_eq!(
        after_wait["data"]["run"]["steps"][0]["result"]["returned"],
        json!(7),
        "{after_wait}"
    );

    // Lua step override shorter than top-level timeout_ms: timeout status + step_timeout.
    let override_run = session
        .call(
            "debug_sandbox",
            json!({
                "action": "run",
                "experiment_id": id,
                "timeout_ms": 10000,
                "steps": [{ "type": "lua", "code": "vim.wait(5000, function() return false end, 20)", "timeout_ms": 250 }]
            }),
        )
        .await?;
    let s0 = &override_run["data"]["run"]["steps"][0];
    assert_eq!(s0["status"], json!("timeout"), "{override_run}");
    assert_eq!(
        s0["result"]["error_type"],
        json!("step_timeout"),
        "{override_run}"
    );
    assert!(s0["duration_ms"].as_u64().unwrap() < 2000, "{s0}");

    session
        .call(
            "debug_sandbox",
            json!({ "action": "destroy", "experiment_id": id }),
        )
        .await?;

    // Tests step uses independent runner budget (120s not capped at 30s).
    let scripts_dir = tempfile::tempdir()?;
    let quick_test = scripts_dir.path().join("quick_spec.lua");
    std::fs::write(
        &quick_test,
        "print(vim.json.encode({ pass = 1, fail = 0 }))\n",
    )?;
    let created = session
        .call(
            "debug_sandbox",
            json!({ "action": "create", "mode": "minimal", "files": [quick_test] }),
        )
        .await?;
    let tid = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();
    let tests_run = session
        .call(
            "debug_sandbox",
            json!({
                "action": "run",
                "experiment_id": tid,
                "steps": [{ "type": "tests", "runner": "lua", "file": "quick_spec.lua", "timeout_ms": 120000 }]
            }),
        )
        .await?;
    let tstep = &tests_run["data"]["run"]["steps"][0];
    assert_eq!(tstep["status"], json!("ok"), "{tests_run}");
    assert_eq!(tstep["result"]["status"], json!("passed"), "{tests_run}");
    assert_eq!(tstep["result"]["timeout_ms"], json!(120000), "{tstep}");
    assert_eq!(tests_run["data"]["timed_out"], json!(false), "{tests_run}");

    session
        .call(
            "debug_sandbox",
            json!({ "action": "destroy", "experiment_id": tid }),
        )
        .await?;
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn u4_timeout_quarantine_hit_enter_state_and_same_op_unlock()
-> Result<(), Box<dyn std::error::Error>> {
    let mut session = McpSession::start().await?;

    // 1. Quarantine unlock only after same operation reaches terminal state.
    let (id_unlock, _root, _pid) = u345_minimal(&mut session).await?;
    let t = u345_run_lua(
        &mut session,
        &id_unlock,
        "vim.g.u4_slow_flag = 'started'; vim.wait(900, function() return false end, 20); return 'finished'",
        json!({ "timeout_ms": 150 }),
    )
    .await?;
    assert_eq!(
        t["data"]["run"]["steps"][0]["status"],
        json!("timeout"),
        "{t}"
    );
    assert_eq!(
        t["data"]["run"]["steps"][0]["result"]["quarantined"],
        json!(true),
        "{t}"
    );
    let blocked = u345_run_lua(
        &mut session,
        &id_unlock,
        "vim.g.u4_should_not_run = true; return 1",
        json!({}),
    )
    .await?;
    assert_eq!(
        blocked["data"]["run"]["steps"][0]["result"]["error_type"],
        json!("experiment_quarantined"),
        "{blocked}"
    );
    tokio::time::sleep(Duration::from_millis(1300)).await;
    let after_term = u345_run_lua(&mut session, &id_unlock, "return 'unlocked'", json!({})).await?;
    assert_eq!(
        after_term["data"]["run"]["steps"][0]["status"],
        json!("ok"),
        "same-operation terminal state must unlock experiment: {after_term}"
    );
    assert_eq!(
        after_term["data"]["run"]["steps"][0]["result"]["returned"],
        json!("unlocked")
    );

    // 2. auto_dismiss without exclusive UI is refused with zero keys.
    let (id_hint, _r2, _p2) = u345_minimal(&mut session).await?;
    let refused = u345_run_lua(
        &mut session,
        &id_hint,
        "return 1",
        json!({ "auto_dismiss": true }),
    )
    .await?;
    let rs = &refused["data"]["run"]["steps"][0];
    assert_eq!(rs["status"], json!("error"), "{refused}");
    assert_eq!(rs["result"]["status"], json!("not_started"), "{refused}");
    assert_eq!(
        rs["result"]["error_type"],
        json!("manual_required"),
        "{refused}"
    );

    // 3. Hit-enter-like multi-line echo timeout records mode/blocking, zero keys, then destroy reaps.
    let hit_enter_code = r#"
        local lines = {}
        for i = 1, 80 do lines[i] = {'u4-prompt-line-' .. i, 'ErrorMsg'} end
        vim.api.nvim_echo(lines, true, {})
        vim.wait(8000, function() return false end, 50)
        return true
    "#;
    let he = u345_run_lua(
        &mut session,
        &id_hint,
        hit_enter_code,
        json!({ "timeout_ms": 500 }),
    )
    .await?;
    let hs = &he["data"]["run"]["steps"][0];
    assert_eq!(hs["status"], json!("timeout"), "{he}");
    let editor_state = &hs["result"]["editor_state"];
    assert!(editor_state.is_object(), "editor_state missing: {he}");
    assert_eq!(editor_state["keys_sent"], json!(0), "{editor_state}");
    if editor_state["status"] == json!("observed") {
        assert!(editor_state["mode"].is_string(), "{editor_state}");
        assert!(editor_state["blocking"].is_boolean(), "{editor_state}");
    }

    // 4. Sandbox group & destroy with live spawned background child after write timeout.
    let bg_code = r#"
        os.execute("sleep 40 & echo $! > u4_bg_child.pid")
        local deadline = vim.uv.now() + 1500
        while not vim.uv.fs_stat("u4_bg_child.pid") and vim.uv.now() < deadline do vim.wait(10) end
        vim.api.nvim_buf_set_lines(0, 0, -1, false, { 'U4_SIDE_EFFECT_LINE' })
        vim.g.u4_first = 'yes'
        vim.wait(8000, function() return false end, 50)
        return true
    "#;
    let (id_bg, root_bg, pid_bg) = u345_minimal(&mut session).await?;
    struct BystanderGuard(std::process::Child);
    impl Drop for BystanderGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut sentinel = BystanderGuard(
        std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .expect("bystander sentinel"),
    );
    let bg = u345_run_lua(&mut session, &id_bg, bg_code, json!({ "timeout_ms": 400 })).await?;
    let bstep = &bg["data"]["run"]["steps"][0];
    assert_eq!(bstep["status"], json!("timeout"), "{bg}");
    assert_eq!(bstep["result"]["error_type"], json!("step_timeout"), "{bg}");
    assert_eq!(bstep["result"]["side_effects"], json!("unknown"), "{bg}");
    assert_eq!(
        bstep["result"]["may_have_side_effects"],
        json!(true),
        "{bg}"
    );
    assert_eq!(bg["data"]["run"]["verdict"], json!("invalid"), "{bg}");

    let bg_pid_file = std::path::PathBuf::from(&root_bg).join("work/u4_bg_child.pid");
    let bg_child_pid: u32 = std::fs::read_to_string(&bg_pid_file)?.trim().parse()?;

    // Second write refused; read-only assert probe still allowed and proves second write did not run.
    let refused2 = u345_run_lua(
        &mut session,
        &id_bg,
        "vim.g.u4_second = 'ran'; return 2",
        json!({}),
    )
    .await?;
    assert_eq!(
        refused2["data"]["run"]["steps"][0]["result"]["error_type"],
        json!("experiment_quarantined"),
        "{refused2}"
    );
    let readonly = session
        .call(
            "debug_sandbox",
            json!({
                "action": "run",
                "experiment_id": id_bg,
                "steps": [{ "type": "assert", "lua": "vim.g.u4_second == nil and vim.g.u4_first == 'yes'", "op": "eq", "value": true }]
            }),
        )
        .await?;
    assert_eq!(
        readonly["data"]["run"]["completed"],
        json!(true),
        "{readonly}"
    );

    // Background child spawned by Lua is still alive before destroy.
    let alive_before = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &bg_child_pid.to_string()])
        .output()?;
    assert!(
        !String::from_utf8_lossy(&alive_before.stdout)
            .trim()
            .is_empty(),
        "bg child should still be alive before destroy"
    );
    let pgid_before = std::process::Command::new("ps")
        .args(["-o", "pgid=", "-p", &bg_child_pid.to_string()])
        .output()?;
    assert_eq!(
        String::from_utf8_lossy(&pgid_before.stdout).trim(),
        pid_bg.to_string(),
        "bg child must be in sandbox's process group"
    );

    let destroyed = session
        .call(
            "debug_sandbox",
            json!({ "action": "destroy", "experiment_id": id_bg }),
        )
        .await?;
    assert_eq!(destroyed["data"]["status"], json!("closed"), "{destroyed}");
    assert_eq!(
        destroyed["data"]["cleanup"]["process_reaped"],
        json!(true),
        "{destroyed}"
    );
    assert_eq!(
        destroyed["data"]["cleanup"]["directory_removed"],
        json!(true),
        "{destroyed}"
    );
    assert!(
        !std::path::Path::new(&root_bg).exists(),
        "private root must be removed after confirmed cleanup"
    );
    assert!(
        session
            .call("debug_sandbox", json!({ "action": "list" }))
            .await?["data"]["experiments"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["experiment_id"] != json!(id_bg))
    );

    // Group empty and bg child gone; bystander sentinel and MCP server alive.
    for _ in 0..40 {
        let ps = std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", &bg_child_pid.to_string()])
            .output()?;
        let stat = String::from_utf8_lossy(&ps.stdout).trim().to_string();
        if stat.is_empty() || stat.starts_with('Z') {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let ps_bg = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &bg_child_pid.to_string()])
        .output()?;
    let stat_bg = String::from_utf8_lossy(&ps_bg.stdout).trim().to_string();
    assert!(
        stat_bg.is_empty() || stat_bg.starts_with('Z'),
        "bg child {bg_child_pid} still running ({stat_bg})"
    );
    let group_ps = std::process::Command::new("ps")
        .args(["-axo", "pgid=,stat="])
        .output()?;
    let gid_target = format!("{pid_bg}");
    for line in String::from_utf8_lossy(&group_ps.stdout).lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() >= 2 && f[0] == gid_target {
            assert!(
                f[1].starts_with('Z'),
                "sandbox process group still has live member: {line}"
            );
        }
    }
    assert_eq!(
        sentinel.0.try_wait()?,
        None,
        "bystander sentinel must survive"
    );
    drop(sentinel);

    session
        .call(
            "debug_sandbox",
            json!({ "action": "destroy", "experiment_id": id_unlock }),
        )
        .await?;
    session
        .call(
            "debug_sandbox",
            json!({ "action": "destroy", "experiment_id": id_hint }),
        )
        .await?;
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn u5_lua_results_encoding_and_message_isolation() -> Result<(), Box<dyn std::error::Error>> {
    let mut session = McpSession::start().await?;
    let (id, _root, _pid) = u345_minimal(&mut session).await?;

    let no_ret = u345_run_lua(&mut session, &id, "local x = 1", json!({})).await?;
    let r0 = &no_ret["data"]["run"]["steps"][0];
    assert_eq!(r0["status"], json!("ok"), "{no_ret}");
    assert!(
        r0["result"].get("returned").is_some(),
        "returned key must exist: {no_ret}"
    );
    assert_eq!(r0["result"]["returned"], Value::Null);
    assert_eq!(r0["result"]["count"], json!(0));

    let nil_ret = u345_run_lua(&mut session, &id, "return nil", json!({})).await?;
    assert_eq!(
        nil_ret["data"]["run"]["steps"][0]["result"]["count"],
        json!(1)
    );
    assert_eq!(
        nil_ret["data"]["run"]["steps"][0]["result"]["returned"],
        Value::Null
    );

    let multi = u345_run_lua(&mut session, &id, "return 10, 20, 30", json!({})).await?;
    assert_eq!(
        multi["data"]["run"]["steps"][0]["result"]["count"],
        json!(3)
    );
    assert_eq!(
        multi["data"]["run"]["steps"][0]["result"]["returned"],
        json!(10)
    );

    let shared = u345_run_lua(
        &mut session,
        &id,
        "local s = { x = 1 }; return { a = s, b = s, empty = vim.empty_dict() }",
        json!({}),
    )
    .await?;
    assert_eq!(
        shared["data"]["run"]["steps"][0]["status"],
        json!("ok"),
        "{shared}"
    );
    assert_eq!(
        shared["data"]["run"]["steps"][0]["result"]["returned"]["a"]["x"],
        json!(1)
    );
    assert_eq!(
        shared["data"]["run"]["steps"][0]["result"]["returned"]["b"]["x"],
        json!(1)
    );

    let bad_returns = [
        "local t = {}; t.self = t; return t",
        "return function() end",
        "local t = {}; local c = t; for i=1,20 do local n = {}; c.next = n; c = n end; return t",
        "local t = {}; for i=1,10100 do t['k'..i] = i end; return t",
        "return 0/0",
        "return string.rep('a', 300 * 1024)",
    ];
    for code in bad_returns {
        let res = u345_run_lua(&mut session, &id, code, json!({})).await?;
        let step = &res["data"]["run"]["steps"][0];
        assert_eq!(step["status"], json!("error"), "case {code}: {res}");
        assert_eq!(
            step["result"]["error_type"],
            json!("return_value_not_encodable"),
            "case {code}: {res}"
        );
        assert_eq!(
            step["result"]["executed"],
            json!(true),
            "case {code}: {res}"
        );
        assert!(
            !serde_json::to_string(&res)?.contains("E1502"),
            "E1502 leaked into editor messages: {res}"
        );
    }

    let syntax = u345_run_lua(
        &mut session,
        &id,
        "io.open('u5_syntax_side.txt', 'w'):write('no') this is not valid lua ===",
        json!({}),
    )
    .await?;
    let ss = &syntax["data"]["run"]["steps"][0];
    assert_eq!(ss["status"], json!("error"), "{syntax}");
    assert_eq!(
        ss["result"]["error_type"],
        json!("syntax_error"),
        "{syntax}"
    );
    assert_eq!(ss["result"]["executed"], json!(false), "{syntax}");
    assert_eq!(ss["result"]["side_effects"], json!("none"), "{syntax}");
    assert!(ss["result"]["line"].as_u64().unwrap_or(0) >= 1, "{syntax}");
    assert!(
        !ss["message"].as_str().unwrap_or("").contains("API error"),
        "{syntax}"
    );

    let rt = u345_run_lua(
        &mut session,
        &id,
        "io.open('u5_rt_side.txt', 'w'):write('yes')\nerror('BOOM_U5_RUNTIME')",
        json!({}),
    )
    .await?;
    let rs = &rt["data"]["run"]["steps"][0];
    assert_eq!(rs["status"], json!("error"), "{rt}");
    assert_eq!(rs["result"]["error_type"], json!("runtime_error"), "{rt}");
    assert_eq!(rs["result"]["executed"], json!(true), "{rt}");
    assert_eq!(rs["result"]["side_effects"], json!("possible"), "{rt}");
    assert!(rs["result"]["line"].as_u64().unwrap_or(0) >= 1, "{rt}");
    assert!(
        rs["result"]["traceback"]
            .as_str()
            .unwrap_or("")
            .contains("traceback"),
        "{rt}"
    );
    assert!(
        rs["result"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("BOOM_U5_RUNTIME"),
        "{rt}"
    );
    assert!(
        !rs["result"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("API error"),
        "{rt}"
    );

    // Silent success after failures carries zero old messages.
    let old_fail = u345_run_lua(
        &mut session,
        &id,
        "vim.cmd('echomsg ' .. vim.fn.string('U5_OLD_HIST')); error('old-fail')",
        json!({}),
    )
    .await?;
    assert_eq!(old_fail["data"]["run"]["completed"], json!(false));
    let ok_quiet = u345_run_lua(&mut session, &id, "return 'quiet-ok'", json!({})).await?;
    assert_eq!(ok_quiet["data"]["run"]["messages"], json!([]), "{ok_quiet}");
    assert_eq!(ok_quiet["data"]["verdict"], json!("pass"));

    // >20 new messages: run messages last 20 chronological; failure lua_messages newest 8 chronological.
    let many_msgs = r#"
        for i = 1, 25 do
            vim.cmd('echomsg ' .. vim.fn.string('U5_MSG_' .. i))
        end
        error('U5_MANY_FAIL')
    "#;
    let many = u345_run_lua(&mut session, &id, many_msgs, json!({})).await?;
    let run = &many["data"]["run"];
    let run_msgs = run["messages"].as_array().unwrap();
    assert_eq!(run_msgs.len(), 20, "{run}");
    assert_eq!(run["messages_meta"]["truncated"], json!(true), "{run}");
    let fc = &run["failure_context"];
    let lua_msgs: Vec<String> = fc["lua_messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    assert_eq!(lua_msgs.len(), 8, "expected newest 8 step messages: {fc}");
    assert_eq!(fc["lua_messages_meta"]["truncated"], json!(true), "{fc}");
    let indices: Vec<u32> = lua_msgs
        .iter()
        .filter_map(|m| m.find("U5_MSG_").map(|pos| &m[pos + 7..]))
        .map(|s| {
            s.chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<u32>()
                .unwrap()
        })
        .collect();
    assert_eq!(
        indices,
        vec![18, 19, 20, 21, 22, 23, 24, 25],
        "lua_messages must be newest 8 oldest-first: {lua_msgs:?}"
    );

    // messages clear produces explicit gap instead of old history.
    let cleared = u345_run_lua(
        &mut session,
        &id,
        "vim.cmd('messages clear'); vim.cmd('echomsg ' .. vim.fn.string('U5_AFTER_CLEAR')); error('after-clear')",
        json!({}),
    )
    .await?;
    let gaps = &cleared["data"]["run"]["failure_context"]["lua_messages_meta"]["gaps"];
    assert!(
        gaps.as_array().is_some_and(|a| !a.is_empty()),
        "clear must declare a message gap: {cleared}"
    );
    let after_clear_msgs = cleared["data"]["run"]["failure_context"]["lua_messages"].to_string();
    assert!(
        !after_clear_msgs.contains("U5_MSG_25"),
        "cleared history leaked stale messages: {after_clear_msgs}"
    );

    // Error kind separation for reduction (verdict kinds distinct via error_type/status).
    assert_eq!(ss["result"]["error_type"], json!("syntax_error"));
    assert_eq!(rs["result"]["error_type"], json!("runtime_error"));

    session
        .call(
            "debug_sandbox",
            json!({ "action": "destroy", "experiment_id": id }),
        )
        .await?;
    session.close().await;
    Ok(())
}
