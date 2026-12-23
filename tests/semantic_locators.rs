//! U6 semantic locator and failure context tests over MCP stdio.

mod common;

use common::McpSession;
use serde_json::{Value, json};

async fn start() -> McpSession {
    McpSession::start().await.expect("start MCP session")
}

async fn create_sandbox(
    session: &mut McpSession,
    extra: Value,
) -> Result<String, Box<dyn std::error::Error>> {
    let mut request = json!({
        "action": "create",
        "mode": "clean",
        "cols": 60,
        "rows": 16,
    });
    if let (Some(target), Some(extra)) = (request.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            target.insert(key.clone(), value.clone());
        }
    }
    let created = session.call("debug_sandbox", request).await?;
    Ok(created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string())
}

async fn run(
    session: &mut McpSession,
    id: &str,
    steps: Value,
    timeout_ms: u64,
) -> Result<Value, Box<dyn std::error::Error>> {
    session
        .call(
            "debug_sandbox",
            json!({
                "action": "run",
                "experiment_id": id,
                "steps": steps,
                "timeout_ms": timeout_ms,
            }),
        )
        .await
}

#[tokio::test]
async fn locator_waits_for_async_float_and_marks_observation_source()
-> Result<(), Box<dyn std::error::Error>> {
    let mut session = start().await;
    let id = create_sandbox(&mut session, json!({})).await?;
    let report = run(
        &mut session,
        &id,
        json!([
            {
                "type": "lua",
                "code": "vim.defer_fn(function() local b=vim.api.nvim_create_buf(false, true); vim.bo[b].filetype='special'; vim.api.nvim_open_win(b, true, {relative='editor', row=2, col=2, width=24, height=4, border='single', title='AsyncTitle'}) end, 120); return true"
            },
            {
                "type": "assert",
                "locator": {"filetype": "special", "float": true, "float_title": "AsyncTitle", "focused": true},
                "lua": "vim.bo.filetype",
                "op": "eq",
                "value": "special"
            },
            {
                "type": "query",
                "probe": "floats",
                "locator": {"filetype": "special", "float": true},
                "params": {}
            }
        ]),
        3000,
    )
    .await?;
    assert_eq!(report["data"]["verdict"], json!("pass"), "{report}");
    let assert_step = &report["data"]["run"]["steps"][1];
    let result = &assert_step["result"];
    assert_eq!(result["observation_source"], json!("rpc_semantic"));
    let locator = &result["locator_resolution"];
    assert_eq!(locator["filetype"], json!("special"));
    assert_eq!(locator["float"], json!(true));
    assert_eq!(locator["focused"], json!(true));
    assert_eq!(locator["matched"], json!(1));
    assert!(
        locator["waited_ms"].as_u64().unwrap() >= 50,
        "locator should have waited for the async float: {locator}"
    );
    assert_eq!(
        locator["observation_source"],
        json!("rpc_read_only_locator")
    );
    let query_step = &report["data"]["run"]["steps"][2];
    assert_eq!(
        query_step["result"]["observation_source"],
        json!("rpc_semantic")
    );
    assert_eq!(
        query_step["result"]["locator_resolution"]["filetype"],
        json!("special")
    );
    session
        .call(
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": id}),
        )
        .await?;
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn locator_reports_ambiguous_stale_focus_mode_and_timeout_results()
-> Result<(), Box<dyn std::error::Error>> {
    let mut session = start().await;
    let id = create_sandbox(&mut session, json!({})).await?;

    // Two matching windows return candidates instead of guessing.
    let duplicate = run(
        &mut session,
        &id,
        json!([
            {
                "type": "lua",
                "code": "for i=1,2 do local b=vim.api.nvim_create_buf(false, true); vim.bo[b].filetype='dup'; vim.api.nvim_open_win(b, false, {relative='editor', row=i, col=1, width=10, height=2}) end; return true"
            },
            {
                "type": "assert",
                "locator": {"filetype": "dup", "float": true},
                "lua": "true",
                "op": "eq",
                "value": true
            }
        ]),
        1500,
    )
    .await?;
    assert_eq!(
        duplicate["data"]["verdict"],
        json!("invalid"),
        "{duplicate}"
    );
    let step = &duplicate["data"]["run"]["steps"][1];
    assert_eq!(step["result"]["error_type"], json!("locator_ambiguous"));
    assert_eq!(step["result"]["matches"], json!(2));
    assert_eq!(step["result"]["candidates"].as_array().unwrap().len(), 2);
    assert_eq!(step["result"]["action_not_executed"], json!(true));

    // A stale/closed window handle fails clearly.
    let stale = run(
        &mut session,
        &id,
        json!([
            {
                "type": "keys",
                "keys": "x",
                "locator": {"window": 999999}
            }
        ]),
        1000,
    )
    .await?;
    assert_eq!(stale["data"]["verdict"], json!("invalid"), "{stale}");
    let step = &stale["data"]["run"]["steps"][0];
    assert_eq!(step["result"]["error_type"], json!("stale_window_handle"));
    assert_eq!(step["result"]["invalid_window"], json!(999999));
    assert_eq!(step["result"]["action_not_executed"], json!(true));

    // Zero matches wait until the remaining deadline.
    let missing = run(
        &mut session,
        &id,
        json!([
            {
                "type": "assert",
                "locator": {"filetype": "does-not-exist"},
                "lua": "true",
                "op": "eq",
                "value": true
            }
        ]),
        150,
    )
    .await?;
    assert_eq!(missing["data"]["verdict"], json!("invalid"), "{missing}");
    let step = &missing["data"]["run"]["steps"][0];
    assert_eq!(step["status"], json!("timeout"));
    assert_eq!(step["result"]["error_type"], json!("locator_timeout"));
    assert!(step["duration_ms"].as_u64().unwrap() >= 100, "{step}");

    // Keys targeting an unfocused float fail before sending input, leaving
    // the current buffer untouched.
    let focus = run(
        &mut session,
        &id,
        json!([
            {"type": "lua", "code": "vim.api.nvim_buf_set_lines(0,0,-1,false,{'UNCHANGED'}); return true"},
            {
                "type": "lua",
                "code": "local b=vim.api.nvim_create_buf(false, true); vim.bo[b].filetype='unfocused'; vim.api.nvim_open_win(b, false, {relative='editor', row=1, col=1, width=12, height=2}); return true"
            },
            {
                "type": "keys",
                "keys": "x",
                "locator": {"filetype": "unfocused", "float": true}
            },
            {
                "type": "assert",
                "lua": "vim.api.nvim_buf_get_lines(0,0,1,false)[1]",
                "op": "eq",
                "value": "UNCHANGED"
            }
        ]),
        1500,
    )
    .await?;
    // The run stops at the focus mismatch, so add a separate assertion to
    // verify the buffer was not modified by the rejected keys step.
    assert_eq!(focus["data"]["verdict"], json!("invalid"), "{focus}");
    let step = &focus["data"]["run"]["steps"][2];
    assert_eq!(
        step["result"]["error_type"],
        json!("locator_focus_mismatch")
    );
    assert_eq!(step["result"]["action_not_executed"], json!(true));
    let check = run(
        &mut session,
        &id,
        json!([
            {
                "type": "assert",
                "lua": "vim.api.nvim_buf_get_lines(0,0,1,false)[1]",
                "op": "eq",
                "value": "UNCHANGED"
            }
        ]),
        1500,
    )
    .await?;
    assert_eq!(check["data"]["verdict"], json!("pass"), "{check}");

    // Mode mismatch reports expected and actual modes.
    let mode = run(
        &mut session,
        &id,
        json!([
            {
                "type": "assert",
                "locator": {"mode": "i"},
                "lua": "true",
                "op": "eq",
                "value": true
            }
        ]),
        1000,
    )
    .await?;
    let step = &mode["data"]["run"]["steps"][0];
    assert_eq!(step["result"]["error_type"], json!("locator_mode_mismatch"));
    assert_eq!(step["result"]["expected_mode"], json!("i"));
    assert_ne!(step["result"]["actual_mode"], json!("i"));

    session
        .call(
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": id}),
        )
        .await?;
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn failure_context_links_authorized_source_and_keeps_gaps_explicit()
-> Result<(), Box<dyn std::error::Error>> {
    let source = tempfile::Builder::new().suffix(".lua").tempfile()?;
    std::fs::write(
        source.path(),
        "local function fail()\n  error('BOOM-CONTEXT')\nend\nfail()\n",
    )?;
    let mut session = start().await;
    let id = create_sandbox(
        &mut session,
        json!({"files": [source.path().display().to_string()]}),
    )
    .await?;
    // The copied file keeps its host basename in the private work directory.
    let copied_name = source
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    let report = run(
        &mut session,
        &id,
        json!([
            {"type": "command", "command": format!("source {copied_name}")}
        ]),
        1500,
    )
    .await?;
    assert_eq!(report["data"]["verdict"], json!("invalid"), "{report}");
    let context = &report["data"]["run"]["failure_context"];
    assert_eq!(context["step"], json!(0));
    assert_eq!(
        context["source_location"]["verified"],
        json!(true),
        "{context}"
    );
    assert_eq!(context["source_location"]["line"], json!(2));
    assert_eq!(
        context["source_location"]["file"],
        json!(format!("work/{copied_name}"))
    );
    assert!(
        context["source_location"]["snippet"]
            .to_string()
            .contains("BOOM-CONTEXT"),
        "{context}"
    );
    assert_eq!(context["event_evidence"]["available"], json!(false));
    assert_eq!(context["event_evidence"]["causal_inference"], json!(false));
    assert!(
        context["event_gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|gap| gap["kind"] == json!("lua_events_unattached")),
        "{context}"
    );
    assert_eq!(context["relations"], json!({}));
    assert_eq!(
        context["observation_source"],
        json!(Value::Null),
        "non-locator steps do not invent an observation source"
    );

    // Unauthorized source path is not attributed as a verified location.
    let leak = run(
        &mut session,
        &id,
        json!([
            {"type": "lua", "code": "error('/etc/should-not-be-attributed.lua:1: unauthorized')"}
        ]),
        1500,
    )
    .await?;
    let context = &leak["data"]["run"]["failure_context"];
    assert_eq!(context["source_location"], json!(Value::Null), "{context}");
    assert!(
        context["event_gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|gap| gap["kind"] == json!("source_location_unverified")),
        "{context}"
    );
    assert!(!context.to_string().contains("should-not-be-attributed"));

    session
        .call(
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": id}),
        )
        .await?;
    session.close().await;
    Ok(())
}
