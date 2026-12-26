//! Managed Cockpit fault, recovery and isolation scenarios CP06-CP09,
//! CP12-CP13, CP15-CP17, CP19-CP20, CP22-CP23 (Plan 3 U3).

mod common;

use std::time::Duration;

use common::cockpit::*;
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
