//! Managed Cockpit fault, recovery and isolation scenarios CP06-CP09,
//! CP12-CP13, CP15-CP17, CP19-CP20, CP22-CP23 (Plan 3 U3).

mod common;

use std::fs;
use std::time::Duration;

use common::cockpit::*;
use common::forge_lab as fl;
use serde_json::{Value, json};

async fn start_managed(
    isolated: &Isolated,
    project: &DemoProject,
) -> Result<(common::McpSession, String, u32, String), Box<dyn std::error::Error>> {
    let mut session = start_session(isolated).await?;
    let created = plan_and_create_managed(&mut session, &project.path, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id = experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = private_root(&created).map_err(std::io::Error::other)?;
    Ok((session, id, pid, root))
}

async fn cleanup_experiment(
    session: &mut common::McpSession,
    id: &str,
    pid: u32,
    root: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    destroy_clean(session, id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid), "experiment process remained");
    assert!(
        !std::path::Path::new(root).exists(),
        "private root remained"
    );
    let active: Vec<Value> = list_experiments(session)
        .await
        .map_err(std::io::Error::other)?
        .into_iter()
        .filter(|item| item.get("reclaimed").and_then(Value::as_bool) != Some(true))
        .collect();
    assert!(active.is_empty(), "experiments remained: {active:?}");
    Ok(())
}

async fn status_of(
    session: &mut common::McpSession,
    id: &str,
) -> Result<Value, Box<dyn std::error::Error>> {
    Ok(cockpit_status(session, id, Some("demo_panel"))
        .await
        .map_err(std::io::Error::other)?)
}

async fn snapshot(session: &mut common::McpSession, id: &str) -> Result<Value, String> {
    lua_eval(session, id, "return require('demo_panel').snapshot()").await
}

#[tokio::test]
async fn cp06_syntax_error_fails_precheck_keeps_old_generation_and_recovers()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = DemoProject::new(&isolated.tmp_root, "cp06")?;
    let (mut session, id, pid, root) = start_managed(&isolated, &project).await?;

    std::fs::write(
        project.path.join("lua/demo_panel/ui.lua"),
        "local M = {}\nfunction M.format_counter(count)\n",
    )?;
    let failed = iterate(
        &mut session,
        &id,
        "demo_panel",
        "cp06-broken",
        "Alpha",
        Some("Title: Alpha"),
        None,
        Some(2500),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(failed["verdict"], json!("failed"), "{failed}");
    assert_eq!(
        failed["run"]["status"],
        json!("precheck_failed"),
        "{failed}"
    );
    assert!(
        failed["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason == "precheck_failed"),
        "{failed}"
    );
    assert_eq!(
        status_of(&mut session, &id).await?["targets"]["demo_panel"]["state"],
        json!("active")
    );
    // The old generation still handles input while the new source is invalid.
    let press = run_steps(
        &mut session,
        &id,
        json!([
            { "type": "lua", "code": "local found=nil; for _,w in ipairs(vim.api.nvim_list_wins()) do local b=vim.api.nvim_win_get_buf(w); if vim.api.nvim_buf_is_valid(b) and vim.bo[b].filetype=='demo_panel' then found=w; break end end; vim.api.nvim_set_current_win(found); return true" },
            { "type": "keys", "keys": "<CR>" },
            { "type": "screen_wait", "condition": "text_present", "text": "Enter: 1", "timeout_ms": 2000 },
            { "type": "screen_assert", "frame_id": "step:2", "text": "Enter: 1" }
        ]),
        4000,
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        press
            .pointer("/data/run/completed")
            .and_then(Value::as_bool),
        Some(true),
        "{press}"
    );

    project.set_title("Fixed Title")?;
    project.write_ui("Enter: ", "ui-fixed")?;
    let passed = iterate(
        &mut session,
        &id,
        "demo_panel",
        "cp06-fixed",
        "Fixed Title",
        Some("Title: Fixed Title"),
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(passed["verdict"], json!("passed"), "{passed}");
    assert_eq!(
        snapshot(&mut session, &id).await?["title"],
        json!("Fixed Title")
    );

    cleanup_experiment(&mut session, &id, pid, &root).await?;
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn cp07_setup_failure_after_partial_resources_recovers_old_revision()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = DemoProject::new(&isolated.tmp_root, "cp07")?;
    project.append_init(
        r#"
local recover_base_setup = M.setup
M.setup = function(scope, previous_state)
  if M.default_title == "Recover Broken" then
    scope:buffer({ scratch = true, filetype = "recover_orphan" })
    error("recover setup boom")
  end
  return recover_base_setup(scope, previous_state)
end
"#,
    )?;
    let (mut session, id, pid, root) = start_managed(&isolated, &project).await?;
    let base_resources = resources(&mut session, &id, "demo_panel")
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(base_resources["failures"], json!([]));

    project.set_title("Recover Broken")?;
    project.write_ui("Enter: ", "ui-v2")?;
    let outcome = iterate(
        &mut session,
        &id,
        "demo_panel",
        "cp07-recover",
        "Recover Broken",
        None,
        None,
        Some(3000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(outcome["verdict"], json!("failed"), "{outcome}");
    assert_eq!(outcome["run"]["status"], json!("recovered"), "{outcome}");
    assert!(
        outcome["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason == "recovered_old_revision"),
        "{outcome}"
    );
    assert_eq!(snapshot(&mut session, &id).await?["title"], json!("Alpha"));
    let after = resources(&mut session, &id, "demo_panel")
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(after["failures"], json!([]), "{after}");
    assert_eq!(after["total"], base_resources["total"], "{after}");
    assert_eq!(after["old_generation_active"], json!(false), "{after}");
    // No orphan buffer from the failed setup survived.
    let armed = lua_eval(
        &mut session,
        &id,
        "local n=0; for _,b in ipairs(vim.api.nvim_list_bufs()) do if vim.api.nvim_buf_is_valid(b) and vim.bo[b].filetype=='recover_orphan' then n=n+1 end end; return n",
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(armed, json!(0), "orphan buffer from failed setup remained");
    // Delayed require reads the restored old revision's ui module.
    assert_eq!(
        lua_eval(
            &mut session,
            &id,
            "return require('demo_panel.ui').revision_label()"
        )
        .await
        .map_err(std::io::Error::other)?,
        json!("ui-v1")
    );

    cleanup_experiment(&mut session, &id, pid, &root).await?;
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn cp08_both_setups_fail_or_recovery_health_fails_requires_restart_and_stops_watch()
-> Result<(), Box<dyn std::error::Error>> {
    for variant in ["setup", "health"] {
        let isolated = Isolated::new()?;
        let project = DemoProject::new(&isolated.tmp_root, &format!("cp08-{variant}"))?;
        project.write_config_trigger("editor")?;
        project.append_init(
            r#"
local cp08_base_setup = M.setup
M.setup = function(scope, previous_state)
  if _G.cp08_fail_setup or M.default_title == "Broken Health" then
    error("cp08 setup failure")
  end
  return cp08_base_setup(scope, previous_state)
end
local cp08_base_health = M.health
M.health = function()
  if _G.cp08_fail_health then
    return { ok = false, title = "health failed" }
  end
  return cp08_base_health()
end
"#,
        )?;
        let (mut session, id, pid, root) = start_managed(&isolated, &project).await?;
        if variant == "setup" {
            lua_eval(&mut session, &id, "_G.cp08_fail_setup = true; return true")
                .await
                .map_err(std::io::Error::other)?;
            project.set_title("Broken Both")?;
        } else {
            lua_eval(&mut session, &id, "_G.cp08_fail_health = true; return true")
                .await
                .map_err(std::io::Error::other)?;
            project.set_title("Broken Health")?;
        }
        project.write_ui("Enter: ", "ui-broken")?;
        let outcome = iterate(
            &mut session,
            &id,
            "demo_panel",
            &format!("cp08-{variant}"),
            "ignored",
            None,
            None,
            Some(3000),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(outcome["verdict"], json!("failed"), "{variant}: {outcome}");
        assert_eq!(
            outcome["run"]["status"],
            json!("restart_required"),
            "{variant}: {outcome}"
        );
        let status = status_of(&mut session, &id).await?;
        assert_eq!(
            status["targets"]["demo_panel"]["state"],
            json!("restart_required"),
            "{variant}: {status}"
        );
        assert_eq!(
            status["targets"]["demo_panel"]["auto_reload_disabled"],
            json!(true),
            "{variant}: {status}"
        );
        let runs_before = status["runs"]["count"].as_u64().unwrap_or(0);
        let last_before = status["targets"]["demo_panel"]["last_run_id"].clone();
        // A real save after restart_required must not schedule a retry.
        lua_eval(
            &mut session,
            &id,
            r#"
local path = require("nvim-pilot.cockpit").status().targets.demo_panel.root .. "/lua/demo_panel/ui.lua"
local b = vim.fn.bufadd(path)
vim.fn.bufload(b)
vim.api.nvim_buf_set_lines(b, 0, -1, false, {
  "local M = {}",
  "function M.format_counter(count) return 'Never: ' .. tostring(count) end",
  "function M.revision_label() return 'ui-never' end",
  "return M",
})
vim.api.nvim_buf_call(b, function() vim.cmd("silent write") end)
"#,
        )
        .await
        .map_err(std::io::Error::other)?;
        tokio::time::sleep(Duration::from_millis(400)).await;
        let after = status_of(&mut session, &id).await?;
        assert_eq!(
            after["runs"]["count"].as_u64(),
            Some(runs_before),
            "{variant}: {after}"
        );
        assert_eq!(
            after["targets"]["demo_panel"]["last_run_id"], last_before,
            "{variant}: save triggered a retry after restart_required"
        );

        cleanup_experiment(&mut session, &id, pid, &root).await?;
        session.close().await;
    }
    Ok(())
}

#[tokio::test]
async fn cp09_old_generation_timer_and_schedule_callbacks_are_blocked_after_reload()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = DemoProject::new(&isolated.tmp_root, "cp09")?;
    project.append_init(
        r#"
function M.queue_late(label, timeout)
  local rt = runtime
  if not rt.scope then return false end
  rt.scope:timer({ timeout = timeout }, function()
    vim.g.cp09_fired = (vim.g.cp09_fired or 0) + 1
    if rt.state then rt.state.async = label end
    if rt.render then rt.render() end
  end)
  return true
end
function M.queue_late_schedule(label, delay)
  local rt = runtime
  if not rt.scope then return false end
  local scope = rt.scope
  vim.defer_fn(function()
    scope:schedule(function()
      vim.g.cp09_fired = (vim.g.cp09_fired or 0) + 1
      if rt.state then rt.state.async = label end
      if rt.render then rt.render() end
    end)
  end, delay)
  return true
end
"#,
    )?;
    let (mut session, id, pid, root) = start_managed(&isolated, &project).await?;
    lua_eval(
        &mut session,
        &id,
        "vim.g.cp09_fired = 0; local m=require('demo_panel'); assert(m.queue_late('old-timer', 180)); assert(m.queue_late_schedule('old-schedule', 180)); return true",
    )
    .await
    .map_err(std::io::Error::other)?;
    project.set_title("New Gen")?;
    let outcome = iterate(
        &mut session,
        &id,
        "demo_panel",
        "cp09-reload",
        "New Gen",
        Some("Title: New Gen"),
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(outcome["verdict"], json!("passed"), "{outcome}");
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert_eq!(
        lua_eval(&mut session, &id, "return vim.g.cp09_fired or 0")
            .await
            .map_err(std::io::Error::other)?,
        json!(0),
        "old generation callbacks must be blocked and reported as stale"
    );
    let snap = snapshot(&mut session, &id).await?;
    assert_eq!(snap["async"], json!("idle"), "{snap}");
    assert_eq!(snap["counter"], json!(0), "{snap}");

    // New generation callbacks fire normally, once each, without extra business effects.
    lua_eval(
        &mut session,
        &id,
        "assert(require('demo_panel').queue_late('new-timer', 40)); assert(require('demo_panel').queue_late_schedule('new-schedule', 50)); return true",
    )
    .await
    .map_err(std::io::Error::other)?;
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        let fired = lua_eval(&mut session, &id, "return vim.g.cp09_fired or 0")
            .await
            .map_err(std::io::Error::other)?;
        if fired == json!(2) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "new callbacks did not fire: {fired}"
        );
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    let after = snapshot(&mut session, &id).await?;
    assert_eq!(after["async"], json!("new-schedule"), "{after}");
    assert_eq!(after["counter"], json!(0), "{after}");
    assert_eq!(
        lua_eval(&mut session, &id, "return vim.g.cp09_fired or 0")
            .await
            .map_err(std::io::Error::other)?,
        json!(2),
        "each new callback must run once"
    );

    cleanup_experiment(&mut session, &id, pid, &root).await?;
    session.close().await;
    Ok(())
}

fn parse_rpc_response(value: &Value) -> Result<Value, String> {
    if let Some(error) = value.get("error") {
        return Err(error.to_string());
    }
    let text = value
        .pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .unwrap_or("");
    Ok(serde_json::from_str(text).unwrap_or_else(|_| value.clone()))
}

#[tokio::test]
async fn cp12_duplicate_replay_changed_params_and_concurrent_ids_do_not_double_reload()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = DemoProject::new(&isolated.tmp_root, "cp12")?;
    let (mut session, id, pid, root) = start_managed(&isolated, &project).await?;
    let base = status_of(&mut session, &id).await?;
    let base_run = base["targets"]["demo_panel"]["last_run_id"]
        .as_u64()
        .unwrap();
    project.set_title("Idempotent")?;

    let first = iterate(
        &mut session,
        &id,
        "demo_panel",
        "cp12-same",
        "Idempotent",
        Some("Title: Idempotent"),
        Some(base_run),
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(first["verdict"], json!("passed"), "{first}");
    assert_eq!(first["deduplicated"], json!(false), "{first}");
    let after_first = status_of(&mut session, &id).await?;
    let run_after_first = after_first["targets"]["demo_panel"]["last_run_id"].clone();

    let replay = iterate(
        &mut session,
        &id,
        "demo_panel",
        "cp12-same",
        "Idempotent",
        Some("Title: Idempotent"),
        Some(base_run),
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(replay["deduplicated"], json!(true), "{replay}");
    assert_eq!(replay["verdict"], json!("passed"), "{replay}");
    assert_eq!(
        status_of(&mut session, &id).await?["targets"]["demo_panel"]["last_run_id"],
        run_after_first
    );

    let conflict = iterate(
        &mut session,
        &id,
        "demo_panel",
        "cp12-same",
        "Different Marker",
        Some("Title: Idempotent"),
        Some(base_run),
        Some(5000),
    )
    .await
    .expect_err("changed parameters must conflict");
    assert!(is_error(&conflict, "request_conflict"), "{conflict}");
    assert_eq!(
        status_of(&mut session, &id).await?["targets"]["demo_panel"]["last_run_id"],
        run_after_first
    );

    let stale = iterate(
        &mut session,
        &id,
        "demo_panel",
        "cp12-stale",
        "Idempotent",
        None,
        Some(base_run),
        Some(5000),
    )
    .await
    .expect_err("stale baseline must be rejected");
    assert!(is_error(&stale, "stale_baseline"), "{stale}");

    // Two concurrent requests: same id replays once; different ids with the
    // same baseline allow exactly one reload and reject the other.
    project.set_title("Concurrent")?;
    let args = json!({
        "action": "iterate",
        "experiment_id": id,
        "target": "demo_panel",
        "request_id": "cp12-concurrent",
        "marker": "Concurrent",
        "visible_marker": "Title: Concurrent",
        "timeout_ms": 5000,
    });
    let a = session
        .send_call("cockpit", args.clone())
        .await
        .map_err(std::io::Error::other)?;
    let b = session
        .send_call("cockpit", args)
        .await
        .map_err(std::io::Error::other)?;
    let responses = session
        .read_responses(&[a, b])
        .await
        .map_err(std::io::Error::other)?;
    let mut passed = 0;
    let mut deduplicated = 0;
    for response in responses.values() {
        match parse_rpc_response(response) {
            Ok(payload) => {
                if payload["verdict"] == json!("passed") {
                    passed += 1;
                }
                if payload["deduplicated"] == json!(true) {
                    deduplicated += 1;
                }
            }
            Err(error) => assert!(
                is_error(&error, "target_busy")
                    || is_error(&error, "request_in_progress")
                    || is_error(&error, "request_conflict"),
                "unexpected concurrent same-id error: {error}"
            ),
        }
    }
    assert!(passed >= 1, "concurrent same-id had no successful result");
    let after_same = status_of(&mut session, &id).await?;
    let run_after_same = after_same["targets"]["demo_panel"]["last_run_id"]
        .as_u64()
        .unwrap();
    assert_eq!(run_after_same, run_after_first.as_u64().unwrap() + 1);
    let _ = deduplicated;

    project.set_title("Concurrent Two")?;
    let args_two = json!({
        "action": "iterate",
        "experiment_id": id,
        "target": "demo_panel",
        "request_id": "cp12-concurrent-other",
        "marker": "Concurrent Two",
        "visible_marker": "Title: Concurrent Two",
        "base_run_id": run_after_same,
        "timeout_ms": 5000,
    });
    let c = session
        .send_call("cockpit", args_two.clone())
        .await
        .map_err(std::io::Error::other)?;
    let d = session
        .send_call("cockpit", args_two)
        .await
        .map_err(std::io::Error::other)?;
    let responses = session
        .read_responses(&[c, d])
        .await
        .map_err(std::io::Error::other)?;
    let mut ok_count = 0;
    let mut rejected = 0;
    for response in responses.values() {
        match parse_rpc_response(response) {
            Ok(payload) => {
                if payload["verdict"] == json!("passed") {
                    ok_count += 1;
                }
            }
            Err(error) => {
                assert!(
                    is_error(&error, "target_busy")
                        || is_error(&error, "stale_baseline")
                        || is_error(&error, "request_in_progress"),
                    "unexpected concurrent id error: {error}"
                );
                rejected += 1;
            }
        }
    }
    assert_eq!(ok_count, 1, "exactly one concurrent reload may land");
    assert!(
        rejected >= 1,
        "overlapping request must be rejected explicitly"
    );
    assert_eq!(
        status_of(&mut session, &id).await?["targets"]["demo_panel"]["last_run_id"]
            .as_u64()
            .unwrap(),
        run_after_same + 1,
        "overlapping request must not add a reload"
    );

    cleanup_experiment(&mut session, &id, pid, &root).await?;
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn cp13_lost_response_is_resolved_by_querying_and_replaying_same_request_id()
-> Result<(), Box<dyn std::error::Error>> {
    // Registry expiry/eviction and different-session isolation are covered by
    // the unit tests in src/server/debug/cockpit.rs; here the MCP surface is
    // exercised as if the first response had been lost in transit.
    let isolated = Isolated::new()?;
    let project = DemoProject::new(&isolated.tmp_root, "cp13")?;
    let (mut session, id, pid, root) = start_managed(&isolated, &project).await?;
    let base = status_of(&mut session, &id).await?;
    let base_run = base["targets"]["demo_panel"]["last_run_id"]
        .as_u64()
        .unwrap();
    project.set_title("Lost Response")?;

    let iterate_args = json!({
        "action": "iterate",
        "experiment_id": id,
        "target": "demo_panel",
        "request_id": "cp13-lost",
        "marker": "Lost Response",
        "visible_marker": "Title: Lost Response",
        "base_run_id": base_run,
        "timeout_ms": 5000,
    });
    let lost_id = session
        .send_call("cockpit", iterate_args.clone())
        .await
        .map_err(std::io::Error::other)?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let status_id = session
        .send_call(
            "cockpit",
            json!({"action": "status", "experiment_id": id, "target": "demo_panel"}),
        )
        .await
        .map_err(std::io::Error::other)?;
    let responses = session
        .read_responses(&[lost_id, status_id])
        .await
        .map_err(std::io::Error::other)?;
    let original = parse_rpc_response(&responses[&lost_id]).map_err(std::io::Error::other)?;
    assert_eq!(original["verdict"], json!("passed"), "{original}");
    let status = parse_rpc_response(&responses[&status_id]).map_err(std::io::Error::other)?;
    let status_run = status
        .pointer("/status/targets/demo_panel/last_run_id")
        .and_then(Value::as_u64)
        .unwrap_or_else(|| panic!("status response shape: {status}"));
    assert_eq!(status_run, base_run + 1);

    // Exact run record can be queried after the lost response.
    let run_response = cockpit(
        &mut session,
        json!({
            "action": "run",
            "experiment_id": id,
            "target": "demo_panel",
            "run_id": status_run,
        }),
    )
    .await
    .map_err(std::io::Error::other)?;
    let run = run_response
        .pointer("/result/run")
        .cloned()
        .unwrap_or_else(|| panic!("run response shape: {run_response}"));
    assert_eq!(run["run_id"], json!(status_run), "{run_response}");
    assert_eq!(run["status"], json!("ok"), "{run_response}");

    // Replaying the same request id returns the recorded result without a
    // second reload; record expiry/eviction would return an explicit error
    // instead of replaying (unit-covered).
    let replay = iterate(
        &mut session,
        &id,
        "demo_panel",
        "cp13-lost",
        "Lost Response",
        Some("Title: Lost Response"),
        Some(base_run),
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(replay["deduplicated"], json!(true), "{replay}");
    assert_eq!(replay["verdict"], json!("passed"), "{replay}");
    assert_eq!(
        status_of(&mut session, &id).await?["targets"]["demo_panel"]["last_run_id"],
        json!(status_run)
    );

    cleanup_experiment(&mut session, &id, pid, &root).await?;
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn cp15_expiry_and_interrupted_create_leave_no_residue_or_affect_other_experiments()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = DemoProject::new(&isolated.tmp_root, "cp15")?;
    let mut session = start_session(&isolated).await?;

    // Existing healthy experiment must survive neighbouring failures.
    let healthy = plan_and_create_managed(&mut session, &project.path, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let healthy_id = experiment_id(&healthy).map_err(std::io::Error::other)?;
    let healthy_pid = experiment_pid(&healthy).map_err(std::io::Error::other)?;

    // Expiring experiment is reaped without touching the healthy one.
    let expiring_project = project.copy(&isolated.tmp_root, "cp15-expiring")?;
    let expiring =
        plan_and_create_managed(&mut session, &expiring_project.path, json!({"ttl_ms": 300}))
            .await
            .map_err(std::io::Error::other)?;
    let expiring_id = experiment_id(&expiring).map_err(std::io::Error::other)?;
    let expiring_pid = experiment_pid(&expiring).map_err(std::io::Error::other)?;
    let expiring_root = private_root(&expiring).map_err(std::io::Error::other)?;
    let deadline = std::time::Instant::now() + Duration::from_secs(4);
    loop {
        let experiments = list_experiments(&mut session)
            .await
            .map_err(std::io::Error::other)?;
        let record = experiments.iter().find(|item| {
            item.get("experiment_id").and_then(Value::as_str) == Some(expiring_id.as_str())
        });
        let record_reclaimed = match record {
            None => true,
            Some(item) => {
                item.get("reclaimed").and_then(Value::as_bool) == Some(true)
                    && item.get("expired").and_then(Value::as_bool) == Some(true)
            }
        };
        if record_reclaimed
            && !process_alive(expiring_pid)
            && !std::path::Path::new(&expiring_root).exists()
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "expiring experiment was not fully reaped: pid_alive={} root_exists={} list={experiments:?}",
            process_alive(expiring_pid),
            std::path::Path::new(&expiring_root).exists()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let healthy_status = status_of(&mut session, &healthy_id).await?;
    assert_eq!(
        healthy_status["targets"]["demo_panel"]["state"],
        json!("active")
    );
    assert!(process_alive(healthy_pid));

    // Interrupted create: startup setup error must clean process and directory.
    let broken = project.copy(&isolated.tmp_root, "cp15-broken")?;
    let dirs_before = sandbox_dirs(&isolated.tmp_root).len();
    broken.append_init(
        "local cp15_setup = M.setup; M.setup = function(scope, state) error('cp15 startup boom') end\n",
    )?;
    let error = plan_and_create_managed(&mut session, &broken.path, json!({}))
        .await
        .expect_err("broken startup must fail create");
    assert!(
        error.contains("startup") || error.contains("failed") || error.contains("ok"),
        "unexpected startup failure: {error}"
    );
    assert_eq!(
        sandbox_dirs(&isolated.tmp_root).len(),
        dirs_before,
        "interrupted create left a sandbox directory"
    );
    let remaining: Vec<Value> = list_experiments(&mut session)
        .await
        .map_err(std::io::Error::other)?
        .into_iter()
        .filter(|item| item.get("reclaimed").and_then(Value::as_bool) != Some(true))
        .collect();
    assert_eq!(
        remaining.len(),
        1,
        "only the healthy experiment remains: {remaining:?}"
    );
    assert_eq!(
        remaining[0].get("experiment_id").and_then(Value::as_str),
        Some(healthy_id.as_str())
    );

    let healthy_pid_value = healthy_pid;
    cleanup_experiment(
        &mut session,
        &healthy_id,
        healthy_pid_value,
        &private_root(&healthy).map_err(std::io::Error::other)?,
    )
    .await?;
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn cp16_missing_capability_and_restricted_groups_refuse_without_fallback()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let mut normal = start_session(&isolated).await?;
    let created = debug_sandbox(
        &mut normal,
        json!({"action": "create", "mode": "clean", "cols": 60, "rows": 16}),
    )
    .await
    .map_err(std::io::Error::other)?;
    let id = experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = private_root(&created).map_err(std::io::Error::other)?;
    let error = cockpit_status(&mut normal, &id, Some("demo_panel"))
        .await
        .expect_err("cockpit must be unavailable on an ordinary experiment");
    assert!(
        is_error(&error, "cockpit_unavailable") || is_error(&error, "not_managed"),
        "unexpected cockpit refusal: {error}"
    );
    // Ordinary diagnostics still work in the same experiment.
    assert_eq!(
        lua_eval(&mut normal, &id, "return 40 + 2")
            .await
            .map_err(std::io::Error::other)?,
        json!(42)
    );
    destroy_clean(&mut normal, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid));
    assert!(!std::path::Path::new(&root).exists());

    // Restricted diagnostics tool group: read-only project plans work, apply
    // is refused and writes nothing (old-service / missing-capability path).
    let forge = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("forge")
        .display()
        .to_string();
    let tmp = isolated.tmp_root.display().to_string();
    let data = isolated.data_root.display().to_string();
    let mut restricted = common::McpSession::start_with_options(
        &["--connect", "manual", "--tool-group", "diagnostics"],
        &[
            ("NVIM_PILOT_FORGE_DIR", forge.as_str()),
            ("TMPDIR", tmp.as_str()),
            ("XDG_DATA_HOME", data.as_str()),
        ],
        None,
    )
    .await?;
    let templates = tool_call(&mut restricted, "project", json!({"action": "templates"}))
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(templates["ok"], json!(true), "{templates}");
    let parent = isolated.tmp_root.join("cp16-parent");
    std::fs::create_dir_all(&parent)?;
    let plan = tool_call(
        &mut restricted,
        "project",
        json!({
            "action": "plan",
            "operation": "new",
            "target": parent.display().to_string(),
            "name": "restricted.nvim",
            "template": "basic",
            "no_mcp": true,
        }),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(plan["ok"], json!(true), "{plan}");
    let denied = tool_call(
        &mut restricted,
        "project",
        json!({
            "action": "apply",
            "plan_id": plan["plan_id"],
            "plan_digest": plan["plan_digest"],
        }),
    )
    .await
    .expect_err("apply must be refused in diagnostics group");
    assert!(
        is_error(&denied, "tool_group_restricted") || denied.contains("restricted"),
        "{denied}"
    );
    assert!(
        !parent.join("restricted.nvim").exists(),
        "restricted apply wrote to disk"
    );
    restricted.close().await;
    normal.close().await;
    Ok(())
}

#[tokio::test]
async fn cp17_two_sessions_with_same_target_name_stay_isolated()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated_one = Isolated::new()?;
    let isolated_two = Isolated::new()?;
    let project_one = DemoProject::new(&isolated_one.tmp_root, "shared-name")?;
    let project_two = DemoProject::new(&isolated_two.tmp_root, "shared-name")?;
    let (mut session_one, id_one, pid_one, root_one) =
        start_managed(&isolated_one, &project_one).await?;
    // Occupy exp-0001 in session two so the managed experiment has a distinct
    // local id and a cross-session id can be tested unambiguously.
    let mut session_two = start_session(&isolated_two).await?;
    let dummy = debug_sandbox(
        &mut session_two,
        json!({"action": "create", "mode": "clean", "cols": 60, "rows": 16}),
    )
    .await
    .map_err(std::io::Error::other)?;
    let dummy_id = experiment_id(&dummy).map_err(std::io::Error::other)?;
    let dummy_pid = experiment_pid(&dummy).map_err(std::io::Error::other)?;
    let dummy_root = private_root(&dummy).map_err(std::io::Error::other)?;
    let created_two = plan_and_create_managed(&mut session_two, &project_two.path, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id_two = experiment_id(&created_two).map_err(std::io::Error::other)?;
    let pid_two = experiment_pid(&created_two).map_err(std::io::Error::other)?;
    let root_two = private_root(&created_two).map_err(std::io::Error::other)?;
    assert_ne!(id_one, id_two, "experiments must have distinct local ids");

    project_one.set_title("One Edit")?;
    let one = iterate(
        &mut session_one,
        &id_one,
        "demo_panel",
        "cp17-one",
        "One Edit",
        Some("Title: One Edit"),
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(one["verdict"], json!("passed"), "{one}");

    project_two.set_title("Two Edit")?;
    let two = iterate(
        &mut session_two,
        &id_two,
        "demo_panel",
        "cp17-two",
        "Two Edit",
        Some("Title: Two Edit"),
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(two["verdict"], json!("passed"), "{two}");

    // Cross-session reads and destroys are rejected.
    let cross_read = cockpit(
        &mut session_one,
        json!({"action": "status", "experiment_id": id_two, "target": "demo_panel"}),
    )
    .await
    .expect_err("cross-session status must fail");
    assert!(
        is_error(&cross_read, "unknown_experiment") || cross_read.contains("unknown"),
        "unexpected cross-session error: {cross_read}"
    );
    let cross_destroy = destroy(&mut session_one, &id_two)
        .await
        .expect_err("cross-session destroy must fail");
    assert!(
        is_error(&cross_destroy, "unknown_experiment") || cross_destroy.contains("unknown"),
        "unexpected cross-session destroy error: {cross_destroy}"
    );

    // Destroying one session's experiment does not disturb the other.
    destroy_clean(&mut session_two, &id_two)
        .await
        .map_err(std::io::Error::other)?;
    destroy_clean(&mut session_two, &dummy_id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid_two));
    assert!(!std::path::Path::new(&root_two).exists());
    assert!(!process_alive(dummy_pid));
    assert!(!std::path::Path::new(&dummy_root).exists());
    session_two.close().await;
    let status = status_of(&mut session_one, &id_one).await?;
    assert_eq!(status["targets"]["demo_panel"]["state"], json!("active"));
    assert_eq!(
        lua_eval(
            &mut session_one,
            &id_one,
            "return require('demo_panel').title()"
        )
        .await
        .map_err(std::io::Error::other)?,
        json!("One Edit")
    );
    project_one.set_title("Still Alive")?;
    let alive = iterate(
        &mut session_one,
        &id_one,
        "demo_panel",
        "cp17-alive",
        "Still Alive",
        Some("Title: Still Alive"),
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(alive["verdict"], json!("passed"), "{alive}");
    cleanup_experiment(&mut session_one, &id_one, pid_one, &root_one).await?;
    session_one.close().await;
    Ok(())
}

#[tokio::test]
async fn cp19_escape_symlink_same_prefix_and_preload_shadow_are_rejected_without_changes()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = DemoProject::new(&isolated.tmp_root, "cp19-proj")?;
    let sibling = isolated.tmp_root.join("cp19-proj-evil");
    std::fs::create_dir_all(&sibling)?;
    // Same-prefix sibling directory is still outside the target root.
    std::fs::write(
        project.path.join("nvim-pilot.toml"),
        "schema_version = 1\n[dev]\ntrigger = \"agent\"\n[targets.demo_panel]\nroot = \"../cp19-proj-evil\"\nentry = \"demo_panel\"\nmodules = [\"demo_panel\"]\n",
    )?;
    let mut session = start_session(&isolated).await?;
    let escape_error = plan_and_create_managed(&mut session, &project.path, json!({}))
        .await
        .expect_err("same-prefix sibling root must be rejected");
    assert!(
        escape_error.contains("escape")
            || escape_error.contains("outside")
            || escape_error.contains("root"),
        "unexpected target root refusal: {escape_error}"
    );
    assert!(
        list_experiments(&mut session)
            .await
            .map_err(std::io::Error::other)?
            .is_empty()
    );
    std::fs::write(
        project.path.join("nvim-pilot.toml"),
        "schema_version = 1\n[dev]\ntrigger = \"agent\"\n[targets.demo_panel]\nroot = \".\"\nentry = \"demo_panel\"\nmodules = [\"demo_panel\", \"demo_panel.ui\"]\ntests = [\"smoke\"]\n",
    )?;

    let created = plan_and_create_managed(&mut session, &project.path, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id = experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = private_root(&created).map_err(std::io::Error::other)?;
    let baseline = resources(&mut session, &id, "demo_panel")
        .await
        .map_err(std::io::Error::other)?;

    let outside = isolated.tmp_root.join("outside_evil.lua");
    std::fs::write(&outside, "return { setup = function() end }\n")?;
    let link = project.path.join("lua/evil.lua");
    std::os::unix::fs::symlink(&outside, &link)?;

    let project_path = project.path.display().to_string();
    let script = format!(
        r#"
local cockpit = require("nvim-pilot.cockpit")
local resources = require("nvim-pilot.cockpit.resources")
local before_total = resources.snapshot("demo_panel").total
local ok, err = pcall(cockpit.setup, {{
  targets = {{
    evil = {{ root = {project_path:?}, entry = "evil", modules = {{ "evil" }} }},
  }},
}})
local status_after_symlink = cockpit.status()
local symlink_targets = {{}}
for name in pairs(status_after_symlink.targets) do symlink_targets[#symlink_targets + 1] = name end
table.sort(symlink_targets)

local target_root = status_after_symlink.targets.demo_panel.root
package.preload["demo_panel"] = function() return {{}} end
local ok2, err2 = pcall(cockpit.setup, {{
  targets = {{
    demo_panel = {{ root = target_root, entry = "demo_panel", modules = {{ "demo_panel", "demo_panel.ui" }} }},
  }},
}})
package.preload["demo_panel"] = nil
local status_after_preload = cockpit.status()
local preload_targets = {{}}
for name in pairs(status_after_preload.targets) do preload_targets[#preload_targets + 1] = name end
table.sort(preload_targets)
local after_total = resources.snapshot("demo_panel").total
return {{
  ok = ok, err = tostring(err),
  ok2 = ok2, err2 = tostring(err2),
  before_total = before_total, after_total = after_total,
  symlink_targets = symlink_targets, preload_targets = preload_targets,
  active_state = status_after_preload.targets.demo_panel.state,
}}
"#
    );
    let report = lua_eval(&mut session, &id, &script)
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        report["ok"],
        json!(false),
        "escaped symlink target accepted: {report}"
    );
    let err = report["err"].as_str().unwrap_or("");
    assert!(
        err.contains("escape")
            || err.contains("symlink")
            || err.contains("outside")
            || err.contains("root"),
        "unexpected symlink rejection: {report}"
    );
    assert_eq!(
        report["ok2"],
        json!(false),
        "shadowed module accepted: {report}"
    );
    assert!(
        report["err2"]
            .as_str()
            .unwrap_or("")
            .contains("package.preload"),
        "unexpected preload rejection: {report}"
    );
    assert_eq!(report["symlink_targets"], json!(["demo_panel"]), "{report}");
    assert_eq!(report["preload_targets"], json!(["demo_panel"]), "{report}");
    assert_eq!(report["before_total"], report["after_total"], "{report}");
    assert_eq!(report["active_state"], json!("active"), "{report}");
    let after = resources(&mut session, &id, "demo_panel")
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(after["total"], baseline["total"]);
    assert_eq!(after["failures"], json!([]));

    std::fs::remove_file(&link)?;
    cleanup_experiment(&mut session, &id, pid, &root).await?;
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn cp20_frozen_blackbox_reports_gap_and_small_ring_eviction_stays_bounded()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = DemoProject::new(&isolated.tmp_root, "cp20")?;
    let (mut session, id, pid, root) = start_managed(&isolated, &project).await?;
    let before = status_of(&mut session, &id).await?;
    let before_seq = before["events"]["seq"].as_u64().unwrap_or(0);
    lua_eval(
        &mut session,
        &id,
        "require('nvim-pilot.cockpit.events').freeze(); return true",
    )
    .await
    .map_err(std::io::Error::other)?;
    project.set_title("Frozen Title")?;
    let passed = iterate(
        &mut session,
        &id,
        "demo_panel",
        "cp20-frozen",
        "Frozen Title",
        Some("Title: Frozen Title"),
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(passed["verdict"], json!("passed"), "{passed}");
    let frozen = lua_eval(
        &mut session,
        &id,
        "local blackbox=require('nvim-pilot.cockpit.blackbox'); local s=blackbox.stats(); local events=require('nvim-pilot.cockpit.events'); local ok, gap=events.resume(); local after=blackbox.stats(); return { frozen_before=s.frozen, gap_before=s.gap, frozen_skipped=s.frozen_skipped, resumed=ok, resume_gap=gap, frozen_after=after.frozen }",
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(frozen["frozen_before"], json!(true), "{frozen}");
    assert_eq!(frozen["frozen_after"], json!(false), "{frozen}");
    assert!(frozen["gap_before"].as_u64().unwrap_or(0) > 0, "{frozen}");
    assert!(
        frozen["frozen_skipped"].as_u64().unwrap_or(0) > 0,
        "{frozen}"
    );
    assert_eq!(frozen["resumed"], json!(true), "{frozen}");
    assert!(frozen["resume_gap"].as_u64().unwrap_or(0) > 0, "{frozen}");

    let evicted = lua_eval(
        &mut session,
        &id,
        r#"
local blackbox = require("nvim-pilot.cockpit.blackbox")
local events = require("nvim-pilot.cockpit.events")
local cockpit = require("nvim-pilot.cockpit")
blackbox.configure({ enabled = true, capacity = 4 })
for _ = 1, 8 do
  assert(cockpit.reload("demo_panel"))
end
local s = blackbox.stats()
local query = events.query({ after_seq = 0, limit = 100 })
return {
  capacity = s.capacity,
  count = s.count,
  evicted = s.evicted,
  total = s.total,
  recorded = s.recorded,
  query_returned = query.returned,
  query_total = query.total,
  recording = query.recording,
}
"#,
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(evicted["capacity"], json!(4), "{evicted}");
    assert!(evicted["evicted"].as_u64().unwrap_or(0) > 0, "{evicted}");
    assert!(evicted["count"].as_u64().unwrap_or(99) <= 4, "{evicted}");
    assert!(
        evicted["query_returned"].as_u64().unwrap_or(99) <= 4,
        "{evicted}"
    );
    assert_eq!(evicted["recording"]["enabled"], json!(true), "{evicted}");
    let events = events_after(&mut session, &id, 0)
        .await
        .map_err(std::io::Error::other)?;
    assert!(
        events
            .pointer("/result/returned")
            .and_then(Value::as_u64)
            .unwrap_or(99)
            <= 4,
        "bounded events query: {events}"
    );
    assert!(
        events
            .pointer("/result/total")
            .and_then(Value::as_u64)
            .unwrap_or(99)
            <= 4,
        "bounded events total: {events}"
    );
    let _ = before_seq;
    assert_eq!(
        status_of(&mut session, &id).await?["targets"]["demo_panel"]["state"],
        json!("active")
    );

    cleanup_experiment(&mut session, &id, pid, &root).await?;
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn cp22_failing_cleanup_continues_release_keeps_side_resources_and_reports_failure()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = DemoProject::new(&isolated.tmp_root, "cp22")?;
    project.append_init(
        r#"
local cp22_base_setup = M.setup
M.setup = function(scope, previous_state)
  local ok = cp22_base_setup(scope, previous_state)
  _G.cp22_release_order = _G.cp22_release_order or {}
  scope:register("state", "cp22_other", function()
    vim.g.cp22_other_released = true
    table.insert(_G.cp22_release_order, "other")
  end)
  scope:register("state", "cp22_failing", function()
    vim.g.cp22_fail_called = true
    table.insert(_G.cp22_release_order, "failing")
    error("cp22 cleanup boom")
  end)
  return ok
end
"#,
    )?;
    let (mut session, id, pid, root) = start_managed(&isolated, &project).await?;
    let prep = lua_eval(
        &mut session,
        &id,
        r#"
_G.cp22_release_order = {}
local b = vim.api.nvim_create_buf(false, true)
vim.bo[b].filetype = "cp22_side"
local w = vim.api.nvim_open_win(b, false, {
  relative = "editor", row = 1, col = 1, width = 20, height = 3,
  style = "minimal", border = "single", title = "side-window",
})
vim.g.cp22_side_buf = b
vim.g.cp22_side_win = w
vim.keymap.set("n", "<F9>", function()
  vim.g.cp22_side_key = (vim.g.cp22_side_key or 0) + 1
end, { noremap = true })
return true
"#,
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(prep, json!(true));

    project.set_title("Clean Fail")?;
    let outcome = iterate(
        &mut session,
        &id,
        "demo_panel",
        "cp22-reload",
        "ignored",
        None,
        None,
        Some(3000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(outcome["verdict"], json!("failed"), "{outcome}");
    assert_eq!(
        outcome["run"]["status"],
        json!("restart_required"),
        "{outcome}"
    );

    let report = lua_eval(
        &mut session,
        &id,
        r#"
local order = _G.cp22_release_order or {}
local side_buf_ok = vim.api.nvim_buf_is_valid(vim.g.cp22_side_buf)
local side_win_ok = vim.api.nvim_win_is_valid(vim.g.cp22_side_win)
vim.api.nvim_feedkeys(vim.api.nvim_replace_termcodes("<F9>", true, false, true), "x", false)
return {
  order = order,
  fail_called = vim.g.cp22_fail_called == true,
  other_released = vim.g.cp22_other_released == true,
  side_buf_ok = side_buf_ok,
  side_win_ok = side_win_ok,
  side_filetype = side_buf_ok and vim.bo[vim.g.cp22_side_buf].filetype or nil,
  side_key = vim.g.cp22_side_key,
}
"#,
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(report["fail_called"], json!(true), "{report}");
    assert_eq!(
        report["other_released"],
        json!(true),
        "cleanup stopped after the failing resource: {report}"
    );
    let order: Vec<&str> = report["order"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let failing_pos = order.iter().position(|item| *item == "failing");
    let other_pos = order.iter().position(|item| *item == "other");
    assert!(
        failing_pos.is_some() && other_pos.is_some(),
        "release order missing: {report}"
    );
    assert!(
        failing_pos < other_pos,
        "later resources were not released after failure: {report}"
    );
    assert_eq!(report["side_buf_ok"], json!(true), "{report}");
    assert_eq!(report["side_win_ok"], json!(true), "{report}");
    assert_eq!(report["side_filetype"], json!("cp22_side"), "{report}");
    assert_eq!(report["side_key"], json!(1), "{report}");

    let events = events_after(&mut session, &id, 0)
        .await
        .map_err(std::io::Error::other)?;
    let event_text = events.to_string();
    assert!(
        event_text.contains("cleanup") || event_text.contains("restart_required"),
        "cleanup failure was not reported in events: {events}"
    );

    cleanup_experiment(&mut session, &id, pid, &root).await?;
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn cp23_revoked_trace_authorization_never_publishes_and_iterate_still_works()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = DemoProject::new(&isolated.tmp_root, "cp23")?;
    let (mut session, id, pid, root) = start_managed(&isolated, &project).await?;
    let plan = tool_call(
        &mut session,
        "debug_trace_record",
        json!({"action": "plan", "experiment_id": id}),
    )
    .await
    .map_err(std::io::Error::other)?;
    let plan_id = plan["data"]["plan_id"]
        .as_str()
        .expect("plan_id")
        .to_string();

    // A changed authorization digest is refused before any recording starts.
    let refused = tool_call(
        &mut session,
        "debug_trace_record",
        json!({
            "action": "start",
            "plan_id": plan_id,
            "trust_digest": "0".repeat(64),
            "confirm_trusted": true,
        }),
    )
    .await
    .expect_err("stale trace digest must be refused");
    assert!(
        refused.contains("trust") || refused.contains("digest") || refused.contains("confirmation"),
        "unexpected trace refusal: {refused}"
    );

    // The rejected attempt did not start a recording; re-plan for a fresh
    // authorization (a refused plan is invalidated rather than reused).
    let plan = tool_call(
        &mut session,
        "debug_trace_record",
        json!({"action": "plan", "experiment_id": id}),
    )
    .await
    .map_err(std::io::Error::other)?;
    let plan_id = plan["data"]["plan_id"]
        .as_str()
        .expect("plan_id")
        .to_string();
    let trust_digest = plan["data"]["trust_digest"]
        .as_str()
        .expect("trust_digest")
        .to_string();
    let started = tool_call(
        &mut session,
        "debug_trace_record",
        json!({
            "action": "start",
            "plan_id": plan_id,
            "trust_digest": trust_digest,
            "confirm_trusted": true,
        }),
    )
    .await
    .map_err(std::io::Error::other)?;
    let recording_id = started["data"]["recording_id"]
        .as_str()
        .expect("recording_id")
        .to_string();
    project.set_title("Trace One")?;
    let first = iterate(
        &mut session,
        &id,
        "demo_panel",
        "cp23-one",
        "Trace One",
        Some("Title: Trace One"),
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(first["verdict"], json!("passed"), "{first}");

    let revoked = tool_call(
        &mut session,
        "debug_trace_record",
        json!({"action": "revoke", "recording_id": recording_id, "reason": "cp23 test revoke"}),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(revoked["data"]["revoked"], json!(true), "{revoked}");
    let stop_refused = tool_call(
        &mut session,
        "debug_trace_record",
        json!({"action": "stop", "recording_id": recording_id}),
    )
    .await
    .expect_err("revoked recording must not publish");
    assert!(
        stop_refused.contains("trace_stop_failed") || stop_refused.contains("revoked"),
        "unexpected stop refusal: {stop_refused}"
    );

    // Normal iteration continues without trace capture or publishing.
    project.set_title("After Revoke")?;
    let second = iterate(
        &mut session,
        &id,
        "demo_panel",
        "cp23-two",
        "After Revoke",
        Some("Title: After Revoke"),
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(second["verdict"], json!("passed"), "{second}");
    assert_eq!(second["run"]["status"], json!("ok"), "{second}");
    let status = tool_call(
        &mut session,
        "debug_trace_record",
        json!({"action": "status", "recording_id": recording_id}),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(status["data"]["status"], json!("revoked"), "{status}");

    cleanup_experiment(&mut session, &id, pid, &root).await?;
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn j6_j7_default_capacity_99_100_101_255_256_257_real_replay_and_side_effects()
-> Result<(), Box<dyn std::error::Error>> {
    let started = std::time::Instant::now();
    let lab = common::forge_lab::ForgeLab::new()?;
    let project_name = "joint-cap.nvim";
    let project = lab
        .generate_basic(&lab.root.join("host"), project_name, &[])
        .await?;
    let ns = common::forge_lab::project_namespace(&project, project_name)
        .map_err(std::io::Error::other)?;
    let managed_rel = format!("lua/{ns}/managed.lua");
    let managed_path = project.join(&managed_rel);

    fl::replace_once(
        &managed_path,
        "\nreturn M\n",
        "\nlocal __orig_setup = M.setup\nM.setup = function(scope, previous_state)\n  _G.__j6_setup_effects = (_G.__j6_setup_effects or 0) + 1\n  return __orig_setup(scope, previous_state)\nend\n\nreturn M\n",
    )
    .map_err(std::io::Error::other)?;

    let mut session = lab.start_mcp(Some(&lab.root)).await?;
    let created = plan_and_create_managed(&mut session, &project, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id = experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = private_root(&created).map_err(std::io::Error::other)?;

    let mut prev_effects = read_j6_effects(&mut session, &id).await;
    assert!(
        prev_effects >= 1,
        "initial setup effect must be counted: {prev_effects}"
    );
    let mut current_title = project_name.to_string();
    let mut run_id_1 = 0u64;
    let mut run_id_100 = 0u64;
    let mut checkpoints: Vec<Value> = Vec::new();

    for i in 1..=257u64 {
        let new_title = format!("CapM{i:03}");
        fl::replace_once(
            &managed_path,
            &format!("options.title or \"{current_title}\""),
            &format!("options.title or \"{new_title}\""),
        )
        .map_err(std::io::Error::other)?;
        current_title = new_title.clone();
        let req_id = format!("cap-req-{i}");
        let out = iterate(
            &mut session,
            &id,
            &ns,
            &req_id,
            &new_title,
            None,
            None,
            Some(5000),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(out["verdict"], json!("passed"), "iteration {i}: {out}");
        assert_eq!(out["deduplicated"], json!(false), "iteration {i}");
        let rid = out["evidence"]["run_id"].as_u64().expect("run id");
        if i == 1 {
            run_id_1 = rid;
        }
        let effects = read_j6_effects(&mut session, &id).await;
        assert_eq!(
            effects,
            prev_effects + 1,
            "business setup side effect must advance once at i={i}"
        );
        prev_effects = effects;

        let completed = 1 + i;
        if matches!(completed, 99..=101) {
            let st = cockpit_status(&mut session, &id, Some(&ns))
                .await
                .map_err(std::io::Error::other)?;
            let count = st["runs"]["count"].as_u64().unwrap();
            let expected_count = if completed <= 100 { completed } else { 100 };
            assert_eq!(count, expected_count, "completed={completed}: {st}");
            assert_eq!(st["targets"][&ns]["last_run_id"], json!(rid));
            checkpoints.push(json!({
                "completed_including_initial": completed,
                "runs_count_reported": count,
                "last_run_id": rid,
                "effects": effects,
            }));
            if completed == 100 {
                run_id_100 = rid;
            }
            if completed == 101 {
                assert_eq!(
                    rid,
                    run_id_100 + 1,
                    "new run id must advance by exactly one past capped history"
                );
                let r1 = lua_eval(
                    &mut session,
                    &id,
                    "return require('nvim-pilot.cockpit.runs').get(1)",
                )
                .await
                .map_err(std::io::Error::other)?;
                assert_eq!(
                    r1["found"],
                    json!(false),
                    "Cockpit run 1 must be evicted from 100-record history"
                );
                let r_last = lua_eval(
                    &mut session,
                    &id,
                    &format!("return require('nvim-pilot.cockpit.runs').get({rid})"),
                )
                .await
                .map_err(std::io::Error::other)?;
                assert_eq!(r_last["found"], json!(true));

                // AE8 replay after history reached 100: no new run and no new side effect.
                let replay = iterate(
                    &mut session,
                    &id,
                    &ns,
                    "cap-req-100",
                    "CapM100",
                    None,
                    None,
                    Some(5000),
                )
                .await
                .map_err(std::io::Error::other)?;
                assert_eq!(replay["deduplicated"], json!(true), "{replay}");
                assert_eq!(replay["evidence"]["run_id"], json!(rid));
                let st2 = cockpit_status(&mut session, &id, Some(&ns))
                    .await
                    .map_err(std::io::Error::other)?;
                assert_eq!(st2["runs"]["count"], json!(100));
                assert_eq!(st2["targets"][&ns]["last_run_id"], json!(rid));
                assert_eq!(read_j6_effects(&mut session, &id).await, effects);
            }
        }

        if i == 255 || i == 256 {
            let st = cockpit_status(&mut session, &id, Some(&ns))
                .await
                .map_err(std::io::Error::other)?;
            assert_eq!(st["runs"]["count"], json!(100));
            assert_eq!(st["targets"][&ns]["last_run_id"], json!(rid));
            // At 255 and 256 unique iterate requests the first request is still retained.
            let early = iterate(
                &mut session,
                &id,
                &ns,
                "cap-req-1",
                "CapM001",
                None,
                None,
                Some(5000),
            )
            .await
            .map_err(std::io::Error::other)?;
            assert_eq!(
                early["deduplicated"],
                json!(true),
                "i={i} first request must still be retained: {early}"
            );
            assert_eq!(early["evidence"]["run_id"], json!(run_id_1));
            assert_eq!(
                read_j6_effects(&mut session, &id).await,
                effects,
                "replay must not re-execute side effect"
            );
        }
    }

    // At 257 unique requests: first evicted id is explicitly expired and never re-executes.
    let st_pre_exp = cockpit_status(&mut session, &id, Some(&ns))
        .await
        .map_err(std::io::Error::other)?;
    let last_before_exp = st_pre_exp["targets"][&ns]["last_run_id"].clone();
    let exp_err = iterate(
        &mut session,
        &id,
        &ns,
        "cap-req-1",
        "CapM001",
        None,
        None,
        Some(5000),
    )
    .await
    .expect_err("evicted first request must not replay silently");
    assert!(is_error(&exp_err, "request_expired"), "{exp_err}");
    let exp_err_again = iterate(
        &mut session,
        &id,
        &ns,
        "cap-req-1",
        "CapM001",
        None,
        None,
        Some(5000),
    )
    .await
    .expect_err("retry of expired id must stay expired");
    assert!(
        is_error(&exp_err_again, "request_expired"),
        "{exp_err_again}"
    );
    assert_eq!(
        read_j6_effects(&mut session, &id).await,
        prev_effects,
        "expired id must have zero new side effect"
    );
    let st_post_exp = cockpit_status(&mut session, &id, Some(&ns))
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(st_post_exp["targets"][&ns]["last_run_id"], last_before_exp);
    assert_eq!(st_post_exp["runs"]["count"], json!(100));

    // Latest retained request still replays original record.
    let latest_replay = iterate(
        &mut session,
        &id,
        &ns,
        "cap-req-257",
        "CapM257",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(latest_replay["deduplicated"], json!(true));
    assert_eq!(read_j6_effects(&mut session, &id).await, prev_effects);

    // Brand new request id still executes once.
    fl::replace_once(
        &managed_path,
        "options.title or \"CapM257\"",
        "options.title or \"CapMFresh\"",
    )
    .map_err(std::io::Error::other)?;
    let fresh = iterate(
        &mut session,
        &id,
        &ns,
        "cap-req-fresh-after-evict",
        "CapMFresh",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(fresh["verdict"], json!("passed"), "{fresh}");
    assert_eq!(fresh["deduplicated"], json!(false));
    assert_eq!(read_j6_effects(&mut session, &id).await, prev_effects + 1);
    assert_eq!(
        cockpit_status(&mut session, &id, Some(&ns))
            .await
            .map_err(std::io::Error::other)?["runs"]["count"],
        json!(100)
    );

    let elapsed_secs = started.elapsed().as_secs();
    assert!(
        elapsed_secs < 1800,
        "capacity sample must not rely on 30-minute TTL expiry"
    );

    destroy_clean(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid) && !std::path::Path::new(&root).exists());
    session.close().await;

    fl::record_j_evidence(
        "J6",
        "mcp-link-agent-99-100-101-255-256-257",
        &json!({
            "checkpoints": checkpoints,
            "expired_first_request_refused_without_side_effect": true,
            "latest_replay_deduplicated": true,
            "fresh_request_executed_once": true,
            "elapsed_secs": elapsed_secs,
            "default_ttl_secs": 1800,
            "cleanup_verified_external": true,
        }),
    );
    fl::record_j_evidence(
        "J7",
        "mcp-link-agent-256-retention-and-expired-replay",
        &json!({
            "boundary_255_256_retained_and_replayed": true,
            "boundary_257_oldest_request_expired_explicitly": true,
            "registry_expired_set_4095_4096_ok_and_4097_overflow_defect": "see unit test known_defect D-REG-1",
            "elapsed_secs": elapsed_secs,
            "cleanup_verified_external": true,
        }),
    );
    Ok(())
}

async fn read_j6_effects(session: &mut common::McpSession, id: &str) -> u64 {
    lua_eval(session, id, "return { count = _G.__j6_setup_effects or 0 }")
        .await
        .ok()
        .and_then(|v| v.get("count").and_then(|c| c.as_u64()))
        .unwrap_or(0)
}

#[tokio::test]
async fn j10_request_boundaries_precommit_reject_busy_timeout_late_and_dropped_response()
-> Result<(), Box<dyn std::error::Error>> {
    // Variant 1: stale baseline rejected pre-commit; same request_id can be corrected and submitted.
    {
        let lab = common::forge_lab::ForgeLab::new()?;
        let project_name = "j10-stale.nvim";
        let project = lab
            .generate_basic(&lab.root.join("host"), project_name, &[])
            .await?;
        let ns = common::forge_lab::project_namespace(&project, project_name)
            .map_err(std::io::Error::other)?;
        let mut session = lab.start_mcp(Some(&lab.root)).await?;
        let created = plan_and_create_managed(&mut session, &project, json!({}))
            .await
            .map_err(std::io::Error::other)?;
        let id = experiment_id(&created).map_err(std::io::Error::other)?;
        let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
        let root = private_root(&created).map_err(std::io::Error::other)?;
        let base_run = cockpit_status(&mut session, &id, Some(&ns))
            .await
            .map_err(std::io::Error::other)?["targets"][&ns]["last_run_id"]
            .as_u64()
            .unwrap();

        let managed = project.join(format!("lua/{ns}/managed.lua"));
        let src = fs::read_to_string(&managed)?
            .replace(&format!("\"{project_name}\""), "\"StaleTarget\"");
        fs::write(&managed, src)?;

        let stale = iterate(
            &mut session,
            &id,
            &ns,
            "j10-stale-req",
            "StaleTarget",
            None,
            Some(base_run + 99),
            Some(5000),
        )
        .await;
        assert!(stale.is_err());
        assert!(is_error(&stale.unwrap_err(), "stale_baseline"));
        let st_after = cockpit_status(&mut session, &id, Some(&ns))
            .await
            .map_err(std::io::Error::other)?;
        assert_eq!(
            st_after["targets"][&ns]["last_run_id"],
            json!(base_run),
            "stale baseline must produce zero new runs"
        );

        // Same request_id after abort is not poisoned; fresh baseline submits once.
        let corrected = iterate(
            &mut session,
            &id,
            &ns,
            "j10-stale-req",
            "StaleTarget",
            None,
            Some(base_run),
            Some(5000),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(corrected["verdict"], json!("passed"), "{corrected}");
        assert_eq!(corrected["deduplicated"], json!(false));

        destroy_clean(&mut session, &id)
            .await
            .map_err(std::io::Error::other)?;
        assert!(!process_alive(pid) && !std::path::Path::new(&root).exists());
        session.close().await;
        common::forge_lab::record_j_evidence(
            "J10",
            "stale-baseline-precommit-reject",
            &json!({
                "first_error": "stale_baseline",
                "zero_new_run_on_reject": true,
                "aborted_id_reusable_with_fresh_baseline": true,
                "cleanup_verified_external": true,
            }),
        );
    }

    // Variant 2: same target busy (different ID -> target_busy; same ID -> request_in_progress).
    {
        let lab = common::forge_lab::ForgeLab::new()?;
        let project_name = "j10-busy.nvim";
        let project = lab
            .generate_basic(&lab.root.join("host"), project_name, &[])
            .await?;
        let ns = common::forge_lab::project_namespace(&project, project_name)
            .map_err(std::io::Error::other)?;
        let managed = project.join(format!("lua/{ns}/managed.lua"));
        let mut base_src =
            fs::read_to_string(&managed)?.replace(&format!("\"{project_name}\""), "\"SlowBusy\"");
        base_src = base_src.replacen(
            "  M.state.ready = true",
            "  if M.state.title == \"SlowBusy\" then vim.wait(800) end\n  M.state.ready = true",
            1,
        );
        fs::write(&managed, base_src)?;

        let mut session = lab.start_mcp(Some(&lab.root)).await?;
        let created = plan_and_create_managed(&mut session, &project, json!({}))
            .await
            .map_err(std::io::Error::other)?;
        let id = experiment_id(&created).map_err(std::io::Error::other)?;
        let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
        let root = private_root(&created).map_err(std::io::Error::other)?;

        let slow_args = json!({
            "action": "iterate", "experiment_id": id, "target": ns,
            "request_id": "req-inflight-a", "marker": "SlowBusy", "timeout_ms": 5000,
        });
        let slow_id = session
            .send_call("cockpit", slow_args.clone())
            .await
            .map_err(std::io::Error::other)?;

        // Deterministic external RPC observation that run is running before competitors.
        let socket = root_buf_socket(&root);
        let running_code = format!(
            "(function() local t = require('nvim-pilot.cockpit').status().targets[{ns_lit}]; local r = t.last_run_id and require('nvim-pilot.cockpit.runs').get(t.last_run_id) or nil; return r ~= nil and r.status == 'running' and t.running_run_id == t.last_run_id end)()",
            ns_lit = common::forge_lab::lua_string(&ns)
        );
        let mut saw_running = false;
        let state_deadline = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < state_deadline {
            if let Ok(v) = common::forge_lab::external_rpc_eval(&lab, &socket, &running_code).await
                && v == json!(true)
            {
                saw_running = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            saw_running,
            "slow run must be confirmed running before competitors arrive"
        );

        // Same request_id while in progress -> request_in_progress.
        let dup_args = slow_args.clone();
        let dup_call = session
            .send_call("cockpit", dup_args)
            .await
            .map_err(std::io::Error::other)?;
        let other_args = json!({
            "action": "iterate", "experiment_id": id, "target": ns,
            "request_id": "req-other-during", "marker": "SlowBusy", "timeout_ms": 5000,
        });
        let other_call = session
            .send_call("cockpit", other_args)
            .await
            .map_err(std::io::Error::other)?;
        let comp = session
            .read_responses(&[dup_call, other_call])
            .await
            .map_err(std::io::Error::other)?;
        let err_texts: Vec<String> = comp
            .values()
            .map(|v| {
                v.get("error")
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "NO_ERROR".into())
            })
            .collect();
        // Outer per-experiment handle.inner.try_lock() (cockpit.rs:1448) preempts both:
        // both same-ID in-flight and other-ID busy are reported as outer target_busy;
        // registry-level request_in_progress is not surfaced on concurrent MCP iterate.
        assert!(
            err_texts.iter().all(|e| e.contains("target_busy")),
            "outer experiment lock reports target_busy for both competitors: {err_texts:?}"
        );
        assert!(
            err_texts
                .iter()
                .all(|e| e.contains("another operation is already running for this experiment"))
        );
        assert!(
            err_texts.iter().all(|e| e != "NO_ERROR"),
            "neither competing request may execute concurrently: {err_texts:?}"
        );

        let first_responses = session
            .read_responses(&[slow_id])
            .await
            .map_err(std::io::Error::other)?;
        let first_text = first_responses[&slow_id]
            .pointer("/result/content/0/text")
            .and_then(Value::as_str)
            .unwrap_or("");
        let first_out: Value = serde_json::from_str(first_text).unwrap_or(Value::Null);
        assert_eq!(
            first_out["verdict"],
            json!("passed"),
            "original slow iteration must complete independently: {first_out}"
        );
        let st_end = cockpit_status(&mut session, &id, Some(&ns))
            .await
            .map_err(std::io::Error::other)?;
        assert_eq!(st_end["targets"][&ns]["state"], json!("active"));

        destroy_clean(&mut session, &id)
            .await
            .map_err(std::io::Error::other)?;
        assert!(!process_alive(pid) && !std::path::Path::new(&root).exists());
        session.close().await;
        common::forge_lab::record_j_evidence(
            "J10",
            "target-busy-vs-same-id-in-progress",
            &json!({
                "competing_errors": err_texts,
                "outer_lock_code": "target_busy",
                "outer_lock_collapses_same_id_and_other_id": true,
                "registry_request_in_progress_shadowed_by_outer_lock": true,
                "original_completed_verdict": first_out["verdict"],
                "cleanup_verified_external": true,
            }),
        );
    }

    // Variant 3: submitted run times out in eval wait; original run finishes later (AE11).
    {
        let lab = common::forge_lab::ForgeLab::new()?;
        let project_name = "j10-timeout.nvim";
        let project = lab
            .generate_basic(&lab.root.join("host"), project_name, &[])
            .await?;
        let ns = common::forge_lab::project_namespace(&project, project_name)
            .map_err(std::io::Error::other)?;
        let managed = project.join(format!("lua/{ns}/managed.lua"));
        let mut base_src = fs::read_to_string(&managed)?
            .replace(&format!("\"{project_name}\""), "\"SlowTimeout\"");
        base_src = base_src.replacen(
            "  M.state.ready = true",
            "  if M.state.title == \"SlowTimeout\" then vim.wait(1300) end\n  M.state.ready = true",
            1,
        );
        fs::write(&managed, base_src)?;

        let mut session = lab.start_mcp(Some(&lab.root)).await?;
        let created = plan_and_create_managed(&mut session, &project, json!({}))
            .await
            .map_err(std::io::Error::other)?;
        let id = experiment_id(&created).map_err(std::io::Error::other)?;
        let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
        let root = private_root(&created).map_err(std::io::Error::other)?;
        let base_run = cockpit_status(&mut session, &id, Some(&ns))
            .await
            .map_err(std::io::Error::other)?["targets"][&ns]["last_run_id"]
            .as_u64()
            .unwrap();

        let timeout_args = json!({
            "action": "iterate", "experiment_id": id, "target": ns,
            "request_id": "j10-slow-timeout", "marker": "SlowTimeout", "timeout_ms": 150,
        });
        let first_id = session
            .send_call("cockpit", timeout_args.clone())
            .await
            .map_err(std::io::Error::other)?;
        let first_map = session
            .read_responses(&[first_id])
            .await
            .map_err(std::io::Error::other)?;
        let first_val = &first_map[&first_id];
        let first_out = if let Some(t) = first_val
            .pointer("/result/content/0/text")
            .and_then(Value::as_str)
        {
            serde_json::from_str::<Value>(t).unwrap_or_else(|_| json!({"parse_raw": t}))
        } else {
            first_val.get("error").cloned().unwrap_or(Value::Null)
        };

        // Wait for original run to finish in Neovim; read-only query via fresh retries.
        tokio::time::sleep(Duration::from_millis(1600)).await;
        let mut late_run_id = None;
        let mut late_run = Value::Null;
        for _ in 0..30 {
            if let Ok(st) = cockpit_status(&mut session, &id, Some(&ns)).await {
                let lr = st["targets"][&ns]["last_run_id"].as_u64().unwrap_or(0);
                if lr > base_run
                    && let Ok(rv) = cockpit(
                        &mut session,
                        json!({"action":"run","experiment_id":id,"run_id":lr,"target":ns}),
                    )
                    .await
                {
                    let r = &rv["result"]["run"];
                    if r["status"] != json!("running") {
                        late_run_id = Some(lr);
                        late_run = r.clone();
                        break;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            late_run_id.is_some(),
            "original run must complete late in Cockpit and be queryable: first={first_out}"
        );
        let late_run_id = late_run_id.unwrap();
        assert_eq!(first_out["verdict"], json!("failed"), "{first_out}");
        assert_eq!(
            first_out["evidence"]["run_id"],
            json!(late_run_id),
            "{first_out}"
        );
        assert_eq!(
            first_out["run"]["run_id"],
            json!(late_run_id),
            "{first_out}"
        );
        assert_eq!(first_out["runs_after"], json!(base_run + 1), "{first_out}");

        // Replay exact original request -> preserved first observation, no second execution.
        let replay_map = {
            let rid = session
                .send_call("cockpit", timeout_args.clone())
                .await
                .map_err(std::io::Error::other)?;
            session
                .read_responses(&[rid])
                .await
                .map_err(std::io::Error::other)?
        };
        let replay_out = replay_map
            .values()
            .next()
            .and_then(|v| v.pointer("/result/content/0/text"))
            .and_then(Value::as_str)
            .and_then(|t| serde_json::from_str::<Value>(t).ok())
            .unwrap_or_else(|| replay_map.values().next().cloned().unwrap_or(Value::Null));

        let st_after_replay = cockpit_status(&mut session, &id, Some(&ns))
            .await
            .map_err(std::io::Error::other)?;
        assert_eq!(
            st_after_replay["targets"][&ns]["last_run_id"],
            json!(late_run_id),
            "replay must not start new run"
        );
        assert_eq!(
            replay_out["deduplicated"],
            json!(true),
            "replay returns recorded first outcome: {replay_out}"
        );
        assert_eq!(
            replay_out["verdict"], first_out["verdict"],
            "first outcome verdict preserved and not overwritten by late ok"
        );

        destroy_clean(&mut session, &id)
            .await
            .map_err(std::io::Error::other)?;
        assert!(!process_alive(pid) && !std::path::Path::new(&root).exists());
        session.close().await;
        common::forge_lab::record_j_evidence(
            "J10",
            "submitted-timeout-late-completion-ae11",
            &json!({
                "first_observation": first_out,
                "late_run_record": late_run,
                "late_run_id": late_run_id,
                "replay_outcome": replay_out,
                "first_timeout_preserved_not_overwritten": first_out.get("verdict") == replay_out.get("verdict"),
                "first_outcome_run_id_linked_to_submitted_run": first_out["evidence"]["run_id"] == json!(late_run_id)
                    && replay_out["evidence"]["run_id"] == json!(late_run_id),
                "replay_zero_new_run": true,
                "cleanup_verified_external": true,
            }),
        );
    }

    // Variant 4: completed but response dropped at transport layer (successful outcome).
    {
        let lab = common::forge_lab::ForgeLab::new()?;
        let project_name = "j10-dropped-ok.nvim";
        let project = lab
            .generate_basic(&lab.root.join("host"), project_name, &[])
            .await?;
        let ns = common::forge_lab::project_namespace(&project, project_name)
            .map_err(std::io::Error::other)?;
        let mut session = lab.start_mcp(Some(&lab.root)).await?;
        let created = plan_and_create_managed(&mut session, &project, json!({}))
            .await
            .map_err(std::io::Error::other)?;
        let id = experiment_id(&created).map_err(std::io::Error::other)?;
        let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
        let root = private_root(&created).map_err(std::io::Error::other)?;
        let base_run = cockpit_status(&mut session, &id, Some(&ns))
            .await
            .map_err(std::io::Error::other)?["targets"][&ns]["last_run_id"]
            .as_u64()
            .unwrap();

        let managed = project.join(format!("lua/{ns}/managed.lua"));
        fs::write(
            &managed,
            fs::read_to_string(&managed)?
                .replace(&format!("\"{project_name}\""), "\"DeliveredOk\""),
        )?;
        let args = json!({
            "action": "iterate", "experiment_id": id, "target": ns,
            "request_id": "j10-dropped-ok", "marker": "DeliveredOk", "timeout_ms": 5000,
        });
        let wire_id = session
            .send_call("cockpit", args.clone())
            .await
            .map_err(std::io::Error::other)?;
        session
            .drop_response_for(wire_id)
            .await
            .map_err(std::io::Error::other)?;

        // Server-side completion evidence preserved independently of caller's lost response.
        let st = cockpit_status(&mut session, &id, Some(&ns))
            .await
            .map_err(std::io::Error::other)?;
        let completed_run_id = st["targets"][&ns]["last_run_id"].as_u64().unwrap();
        assert_eq!(completed_run_id, base_run + 1);
        let run_q = cockpit(
            &mut session,
            json!({"action":"run","experiment_id":id,"run_id":completed_run_id,"target":ns}),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(run_q["result"]["run"]["status"], json!("ok"));

        let replay = iterate(
            &mut session,
            &id,
            &ns,
            "j10-dropped-ok",
            "DeliveredOk",
            None,
            None,
            Some(5000),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(replay["deduplicated"], json!(true));
        assert_eq!(replay["verdict"], json!("passed"));
        assert_eq!(replay["evidence"]["run_id"], json!(completed_run_id));
        let conflict = iterate(
            &mut session,
            &id,
            &ns,
            "j10-dropped-ok",
            "OtherParam",
            None,
            None,
            Some(5000),
        )
        .await;
        assert!(
            conflict
                .as_ref()
                .err()
                .is_some_and(|e| is_error(e, "request_conflict"))
        );
        assert_eq!(
            cockpit_status(&mut session, &id, Some(&ns))
                .await
                .map_err(std::io::Error::other)?["targets"][&ns]["last_run_id"],
            json!(completed_run_id)
        );

        destroy_clean(&mut session, &id)
            .await
            .map_err(std::io::Error::other)?;
        assert!(!process_alive(pid) && !std::path::Path::new(&root).exists());
        session.close().await;
        common::forge_lab::record_j_evidence(
            "J10",
            "completed-response-dropped",
            &json!({
                "server_completed_run_id": completed_run_id,
                "server_run_status": "ok",
                "replay_deduplicated_same_record": true,
                "changed_param_conflict_no_replay": true,
                "cleanup_verified_external": true,
            }),
        );
    }
    Ok(())
}

fn root_buf_socket(root: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(root).join("rpc.sock")
}

#[tokio::test]
async fn u7_oversize_snapshot_and_health_failure_mark_evidence_unavailable()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = DemoProject::new(&isolated.tmp_root, "u7-limit")?;
    let (mut session, id, pid, root) = start_managed(&isolated, &project).await?;

    // Healthy iterate baseline.
    let base = iterate(
        &mut session,
        &id,
        "demo_panel",
        "u7-base",
        "Alpha",
        None,
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(base["verdict"], json!("passed"), "{base}");
    assert_eq!(base["probe"]["available"], json!(true), "{base}");

    // Make snapshot() include >256 KiB of plain string data plus marker.
    let init_path = project.path.join("lua/demo_panel/init.lua");
    let original = std::fs::read_to_string(&init_path)?;
    let oversized_src = original.replace(
        "return M",
        "local __orig_snap = M.snapshot\nfunction M.snapshot()\n  local s = __orig_snap()\n  s.u7_pad = string.rep('x', 300 * 1024)\n  return s\nend\nreturn M",
    );
    std::fs::write(&init_path, oversized_src)?;
    let over = iterate(
        &mut session,
        &id,
        "demo_panel",
        "u7-over",
        "u7_pad",
        None,
        None,
        Some(8000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        over["run"]["status"],
        json!("ok"),
        "run itself succeeded: {over}"
    );
    assert_eq!(over["probe"]["available"], json!(false), "{over}");
    assert_eq!(over["probe"]["ok"], json!(false), "{over}");
    assert_eq!(
        over["probe"]["reason"],
        json!("evidence_limit_exceeded"),
        "{over}"
    );
    assert_eq!(
        over["verdict"],
        json!("failed"),
        "marker assertion must NOT pass when evidence unavailable: {over}"
    );
    assert_eq!(
        over["probe"]["reason"],
        json!("evidence_limit_exceeded"),
        "{over}"
    );

    let over_run_id = over["run"]["run_id"].as_u64().unwrap();
    let over_query = cockpit(
        &mut session,
        json!({"action":"run","experiment_id": id, "run_id": over_run_id, "target":"demo_panel"}),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        over_query["result"]["run"]["status"],
        json!("ok"),
        "{over_query}"
    );
    assert_eq!(
        over_query["result"]["business_probe"]["available"],
        json!(false),
        "{over_query}"
    );
    assert_eq!(
        over_query["result"]["business_probe"]["reason"],
        json!("evidence_limit_exceeded"),
        "{over_query}"
    );

    // Health failure after verify must fail run and mark business probe unavailable.
    std::fs::write(
        &init_path,
        original.replace(
            "return M",
            "M.health = function() return { ok = false, reason = 'u7-health' } end\nreturn M",
        ),
    )?;
    let health_bad = iterate(
        &mut session,
        &id,
        "demo_panel",
        "u7-health",
        "Alpha",
        None,
        None,
        Some(8000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_ne!(health_bad["run"]["status"], json!("ok"), "{health_bad}");
    assert_eq!(health_bad["verdict"], json!("failed"), "{health_bad}");
    assert_eq!(
        health_bad["probe"]["available"],
        json!(false),
        "{health_bad}"
    );
    assert_eq!(health_bad["probe"]["ok"], json!(false), "{health_bad}");

    let bad_run_id = health_bad["run"]["run_id"].as_u64().unwrap();
    let bad_query = cockpit(
        &mut session,
        json!({"action":"run","experiment_id": id, "run_id": bad_run_id, "target":"demo_panel"}),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        bad_query["result"]["business_probe"]["available"],
        json!(false),
        "{bad_query}"
    );
    assert!(
        bad_query["result"]["business_probe"]["reason"]
            .as_str()
            .unwrap_or("")
            .starts_with("run_status_"),
        "{bad_query}"
    );

    // Earlier baseline run still returns its own valid frozen snapshot.
    let base_run_id = base["run"]["run_id"].as_u64().unwrap();
    let base_query = cockpit(
        &mut session,
        json!({"action":"run","experiment_id": id, "run_id": base_run_id, "target":"demo_panel"}),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        base_query["result"]["business_probe"]["available"],
        json!(true),
        "{base_query}"
    );
    assert_eq!(
        base_query["result"]["business_probe"]["snapshot"], base["probe"]["snapshot"],
        "{base_query}"
    );

    cleanup_experiment(&mut session, &id, pid, &root).await?;
    Ok(())
}
