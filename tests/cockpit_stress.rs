//! Managed Cockpit endurance scenario CP05 (Plan 3 U3).

mod common;

use common::cockpit::*;
use serde_json::{Value, json};

#[tokio::test]
async fn cp05_thousand_alternating_reloads_keep_resources_and_count_lightweight()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = DemoProject::new(&isolated.tmp_root, "cp05")?;
    let mut session = start_session(&isolated).await?;
    let created = plan_and_create_managed(&mut session, &project.path, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id = experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = private_root(&created).map_err(std::io::Error::other)?;

    let script = r#"
local cockpit = require("nvim-pilot.cockpit")
local resources = require("nvim-pilot.cockpit.resources")
local status = cockpit.status()
local target = status.targets.demo_panel
assert(target and target.state == "active", "target is not active before stress")
local path = target.root .. "/lua/demo_panel/ui.lua"
local versions = {
  "local M = {}\nfunction M.format_counter(count) return 'Enter: ' .. tostring(count) end\nfunction M.revision_label() return 'ui-v1' end\nreturn M\n",
  "local M = {}\nfunction M.format_counter(count) return 'Enter: ' .. tostring(count) end\nfunction M.revision_label() return 'ui-v2' end\nreturn M\n",
}
local base_total = resources.snapshot("demo_panel").total
local checkpoints = {}
local failures = {}
local memory = {}
for round = 1, 1000 do
  local handle = assert(io.open(path, "w"))
  handle:write(versions[(round % 2) + 1])
  handle:close()
  local run_id, result = cockpit.reload("demo_panel")
  if not run_id then
    table.insert(failures, "round " .. round .. " reload rejected: " .. tostring(result))
    break
  end
  local snapshot = resources.snapshot("demo_panel")
  local total = snapshot.total or 0
  local failure_count = #(snapshot.failures or {})
  local old_active = snapshot.old_generation_active == true
  if total ~= base_total or failure_count > 0 or old_active then
    table.insert(failures, string.format(
      "round %d: total=%d expected=%d failures=%d old_active=%s",
      round, total, base_total, failure_count, tostring(old_active)
    ))
    break
  end
  if round % 50 == 0 or round == 1000 then
    table.insert(checkpoints, {
      round = round,
      total = total,
      failures = failure_count,
      old_generation_active = old_active,
    })
  end
  if round % 100 == 0 then
    collectgarbage("collect")
    table.insert(memory, { round = round, kb = collectgarbage("count") })
  end
end
local final_snapshot = resources.snapshot("demo_panel")
return {
  base_total = base_total,
  checkpoints = checkpoints,
  failures = failures,
  memory = memory,
  final_total = final_snapshot.total,
  final_failures = #(final_snapshot.failures or {}),
  final_old_active = final_snapshot.old_generation_active == true,
  final_runs = cockpit.runs.count(),
  last_run_id = cockpit.status().targets.demo_panel.last_run_id,
  marker = require("demo_panel.ui").revision_label(),
}
"#;

    let response = run_steps(
        &mut session,
        &id,
        json!([{ "type": "lua", "code": script }]),
        120_000,
    )
    .await
    .map_err(std::io::Error::other)?;
    let step = response
        .pointer("/data/run/steps/0")
        .cloned()
        .unwrap_or(Value::Null);
    assert_eq!(
        step.get("status").and_then(Value::as_str),
        Some("ok"),
        "stress Lua step failed: {response}"
    );
    let report = step
        .pointer("/result/returned")
        .cloned()
        .unwrap_or(Value::Null);
    assert_eq!(report["failures"], json!([]), "{report}");
    let checkpoints = report["checkpoints"].as_array().expect("checkpoints");
    assert_eq!(checkpoints.len(), 20, "every 50 rounds: {report}");
    for checkpoint in checkpoints {
        assert_eq!(
            checkpoint["total"], report["base_total"],
            "resource total drifted: {checkpoint}"
        );
        assert_eq!(
            checkpoint["failures"],
            json!(0),
            "cleanup failures: {checkpoint}"
        );
        assert_eq!(
            checkpoint["old_generation_active"],
            json!(false),
            "old generation active: {checkpoint}"
        );
    }
    assert_eq!(report["final_total"], report["base_total"], "{report}");
    assert_eq!(report["final_failures"], json!(0), "{report}");
    assert_eq!(report["final_old_active"], json!(false), "{report}");
    assert!(
        report["final_runs"].as_u64().unwrap_or(0) <= 100,
        "runs history must stay capped: {report}"
    );
    assert!(
        report["last_run_id"].as_u64().unwrap_or(0) >= 1000,
        "stress run ids did not advance: {report}"
    );
    assert_eq!(report["marker"], json!("ui-v1"));
    let memory = report["memory"].as_array().expect("memory");
    assert_eq!(memory.len(), 10, "memory checkpoints: {report}");
    let first = memory[0]["kb"].as_f64().unwrap_or(0.0);
    let last = memory[memory.len() - 1]["kb"].as_f64().unwrap_or(0.0);
    assert!(
        last <= first + 8192.0,
        "Lua heap grew unexpectedly across 1000 reloads: first={first:.1}KB last={last:.1}KB samples={memory:?}"
    );

    destroy_clean(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid));
    assert!(!std::path::Path::new(&root).exists());
    session.close().await;
    Ok(())
}
