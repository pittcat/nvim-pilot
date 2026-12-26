//! Managed Cockpit end-to-end scenarios CP01-CP04, CP10, CP11, CP14, CP18,
//! CP21 (Plan 3 U1/U2).

mod common;

use std::time::Duration;

use common::cockpit::*;
use serde_json::{Value, json};

struct Lab {
    session: common::McpSession,
    id: String,
    pid: u32,
    root: String,
}

impl Lab {
    async fn status(&mut self) -> Result<Value, String> {
        cockpit_status(&mut self.session, &self.id, Some("demo_panel")).await
    }

    async fn runs_count(&mut self) -> Result<u64, String> {
        Ok(self
            .status()
            .await?
            .pointer("/runs/count")
            .and_then(Value::as_u64)
            .unwrap_or(0))
    }

    async fn cleanup(mut self) -> Result<(), Box<dyn std::error::Error>> {
        destroy_clean(&mut self.session, &self.id)
            .await
            .map_err(std::io::Error::other)?;
        assert!(!process_alive(self.pid), "experiment process remained");
        assert!(
            !std::path::Path::new(&self.root).exists(),
            "private root remained"
        );
        assert!(
            list_experiments(&mut self.session)
                .await
                .map_err(std::io::Error::other)?
                .is_empty()
        );
        Ok(())
    }
}

async fn wait_for_runs(lab: &mut Lab, target: u64, timeout: Duration) -> Result<(), String> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let status = lab.status().await?;
        let last = status
            .pointer("/targets/demo_panel/last_run_id")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let running = status
            .pointer("/targets/demo_panel/running_run_id")
            .is_some_and(|value| !value.is_null());
        if last >= target && !running {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return Err(format!("timed out waiting for run >= {target}: {status}"));
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn assert_screen_text(
    session: &mut common::McpSession,
    id: &str,
    text: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let response = run_steps(
        session,
        id,
        json!([
            { "type": "screen_wait", "condition": "text_present", "text": text, "timeout_ms": 2500 },
            { "type": "screen_assert", "frame_id": "step:0", "text": text }
        ]),
        4000,
    )
    .await
    .map_err(std::io::Error::other)?;
    let completed = response
        .pointer("/data/run/completed")
        .and_then(Value::as_bool)
        == Some(true);
    assert!(completed, "screen did not show {text:?}: {response}");
    Ok(())
}

async fn press_enter_and_wait(
    session: &mut common::McpSession,
    id: &str,
    expected_label: &str,
) -> Result<Value, Box<dyn std::error::Error>> {
    let steps = json!([
        {
            "type": "lua",
            "code": "local found=nil; for _,w in ipairs(vim.api.nvim_list_wins()) do local b=vim.api.nvim_win_get_buf(w); if vim.api.nvim_buf_is_valid(b) and vim.bo[b].filetype=='demo_panel' then found=w; break end end; assert(found,'no demo_panel window'); vim.api.nvim_set_current_win(found); return true"
        },
        { "type": "keys", "keys": "<CR>" },
        { "type": "screen_wait", "condition": "text_present", "text": expected_label, "timeout_ms": 2500 },
        { "type": "screen_assert", "frame_id": "step:2", "text": expected_label }
    ]);
    let response = run_steps(session, id, steps, 4000)
        .await
        .map_err(std::io::Error::other)?;
    let completed = response
        .pointer("/data/run/completed")
        .and_then(Value::as_bool)
        == Some(true);
    assert!(
        completed,
        "Enter did not produce {expected_label:?}: {response}"
    );
    Ok(response)
}

async fn snapshot(session: &mut common::McpSession, id: &str) -> Result<Value, String> {
    lua_eval(session, id, "return require('demo_panel').snapshot()").await
}

async fn focus_filetype(session: &mut common::McpSession, id: &str) -> Result<String, String> {
    let value = lua_eval(
        session,
        id,
        "return vim.bo[vim.api.nvim_get_current_buf()].filetype",
    )
    .await?;
    Ok(value.as_str().unwrap_or("").to_string())
}

fn make_cp_project(
    isolated: &Isolated,
    name: &str,
) -> Result<DemoProject, Box<dyn std::error::Error>> {
    DemoProject::new(&isolated.tmp_root, name)
}

#[tokio::test]
async fn cp00_baseline_experiment_isolated_and_cleanable() -> Result<(), Box<dyn std::error::Error>>
{
    let isolated = Isolated::new()?;
    let project = make_cp_project(&isolated, "cp00")?;
    let mut session = start_session(&isolated).await?;
    let created = plan_and_create_managed(&mut session, &project.path, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id = experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = private_root(&created).map_err(std::io::Error::other)?;
    assert_screen_text(&mut session, &id, "Title: Alpha").await?;
    assert_screen_text(&mut session, &id, "> Three").await?;
    let initial = snapshot(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(initial["title"], json!("Alpha"));
    assert_eq!(initial["selected"], json!(3));
    assert_eq!(initial["counter"], json!(0));
    assert!(
        cockpit_status(&mut session, &id, Some("demo_panel"))
            .await
            .map_err(std::io::Error::other)?["runs"]["count"]
            .as_u64()
            .unwrap()
            >= 1
    );
    // The working fixture directory is not modified by the sandbox startup.
    assert!(project.path.join("nvim-pilot.toml").is_file());
    destroy_clean(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid));
    assert!(!std::path::Path::new(&root).exists());
    assert!(
        list_experiments(&mut session)
            .await
            .map_err(std::io::Error::other)?
            .is_empty()
    );
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn cp01_external_direct_and_atomic_writes_wait_for_one_explicit_reload()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = make_cp_project(&isolated, "cp01")?;
    let mut session = start_session(&isolated).await?;
    let created = plan_and_create_managed(&mut session, &project.path, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id = experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = private_root(&created).map_err(std::io::Error::other)?;

    let baseline_runs = cockpit_status(&mut session, &id, Some("demo_panel"))
        .await
        .map_err(std::io::Error::other)?;
    let base_run = baseline_runs["targets"]["demo_panel"]["last_run_id"]
        .as_u64()
        .unwrap();
    let base_count = baseline_runs["runs"]["count"].as_u64().unwrap();
    assert_screen_text(&mut session, &id, "Title: Alpha").await?;

    // External direct write (from Rust, outside the sandbox process).
    project.set_title("Direct")?;
    project.write_ui("Enter: ", "ui-direct")?;
    tokio::time::sleep(Duration::from_millis(120)).await;
    let after_direct = cockpit_status(&mut session, &id, Some("demo_panel"))
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        after_direct["targets"]["demo_panel"]["last_run_id"],
        json!(base_run),
        "external direct write without submit must not reload"
    );
    assert_screen_text(&mut session, &id, "Title: Alpha").await?;

    // External atomic replace (temp file + rename), still not submitted.
    let init_path = project.path.join("lua/demo_panel/init.lua");
    let new_init = std::fs::read_to_string(&init_path)?.replace("Title: ", "Title: ");
    let _ = new_init;
    project.write_atomic(
        "lua/demo_panel/ui.lua",
        "local M = {}\nfunction M.format_counter(count) return 'Enter: ' .. tostring(count) end\nfunction M.revision_label() return 'ui-atomic' end\nreturn M\n",
    )?;
    tokio::time::sleep(Duration::from_millis(120)).await;
    let after_atomic = cockpit_status(&mut session, &id, Some("demo_panel"))
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        after_atomic["targets"]["demo_panel"]["last_run_id"],
        json!(base_run),
        "atomic replace without submit must not reload"
    );

    // One explicit submit produces exactly one new run and the new marker.
    let outcome = iterate(
        &mut session,
        &id,
        "demo_panel",
        "cp01-req",
        "Direct",
        Some("Title: Direct"),
        Some(base_run),
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(outcome["verdict"], json!("passed"), "{outcome}");
    assert_eq!(
        outcome["runs_after"].as_u64(),
        Some(base_count + 1),
        "{outcome}"
    );
    assert_eq!(outcome["run"]["status"], json!("ok"), "{outcome}");
    assert_eq!(
        outcome["run"]["changed_paths"],
        json!([]),
        "manual batch reload records the explicit batch without per-file churn"
    );
    assert_screen_text(&mut session, &id, "Title: Direct").await?;

    destroy_clean(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid));
    assert!(!std::path::Path::new(&root).exists());
    assert!(
        list_experiments(&mut session)
            .await
            .map_err(std::io::Error::other)?
            .is_empty()
    );
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn cp02_batch_title_and_ui_submodule_are_loaded_from_one_generation()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = make_cp_project(&isolated, "cp02")?;
    let mut session = start_session(&isolated).await?;
    let created = plan_and_create_managed(&mut session, &project.path, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id = experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = private_root(&created).map_err(std::io::Error::other)?;

    project.set_title("Batch Title")?;
    project.write_ui("Batch: ", "ui-batch")?;
    let outcome = iterate(
        &mut session,
        &id,
        "demo_panel",
        "cp02-req",
        "Batch Title",
        Some("Title: Batch Title"),
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(outcome["verdict"], json!("passed"), "{outcome}");
    // Only one generation changed for the whole batch.
    assert_eq!(
        outcome["run"]["generation"].as_u64(),
        outcome["run"]["previous_generation"]
            .as_u64()
            .map(|value| value + 1),
        "{outcome}"
    );

    // The first Enter label comes from the same batch's delayed submodule.
    press_enter_and_wait(&mut session, &id, "Batch: 1").await?;
    let snap = snapshot(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(snap["title"], json!("Batch Title"));
    assert_eq!(snap["counter"], json!(1));
    assert_eq!(
        lua_eval(
            &mut session,
            &id,
            "return require('demo_panel.ui').revision_label()"
        )
        .await
        .map_err(std::io::Error::other)?,
        json!("ui-batch")
    );

    destroy_clean(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid));
    assert!(!std::path::Path::new(&root).exists());
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn cp03_editor_watch_debounces_saves_and_coalesces_save_during_reload()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = make_cp_project(&isolated, "cp03")?;
    project.write_config_trigger("editor")?;
    let mut session = start_session(&isolated).await?;
    let created = plan_and_create_managed(&mut session, &project.path, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id = experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = private_root(&created).map_err(std::io::Error::other)?;

    assert_eq!(
        cockpit_status(&mut session, &id, Some("demo_panel"))
            .await
            .map_err(std::io::Error::other)?["targets"]["demo_panel"]["watch_enabled"],
        json!(true)
    );
    let base_count = cockpit_status(&mut session, &id, Some("demo_panel"))
        .await
        .map_err(std::io::Error::other)?["runs"]["count"]
        .as_u64()
        .unwrap();

    // Two real BufWritePost saves inside the debounce window merge into one
    // reload of the final on-disk batch.
    let ui_path = project.path.join("lua/demo_panel/ui.lua");
    let init_path = project.path.join("lua/demo_panel/init.lua");
    // Two real BufWritePost saves inside the debounce window (one Lua chunk)
    // merge into a single reload of the final on-disk batch.
    let save_script = format!(
        r#"
local function save(path, mutate)
  local b = vim.fn.bufadd(path)
  vim.fn.bufload(b)
  local lines = vim.api.nvim_buf_get_lines(b, 0, -1, false)
  lines = mutate(lines)
  vim.api.nvim_buf_set_lines(b, 0, -1, false, lines)
  vim.api.nvim_buf_call(b, function() vim.cmd('silent write') end)
end
save({ui_path:?}, function()
  return {{
    "local M = {{}}",
    "function M.format_counter(count) return 'Watch: ' .. tostring(count) end",
    "function M.revision_label() return 'ui-watch' end",
    "return M",
  }}
end)
save({init_path:?}, function(lines)
  for index, line in ipairs(lines) do
    if line:find('M.default_title =', 1, true) then
      lines[index] = 'M.default_title = "Watch Title"'
    end
  end
  return lines
end)
"#,
        ui_path = ui_path.display().to_string(),
        init_path = init_path.display().to_string()
    );
    lua_eval(&mut session, &id, &save_script)
        .await
        .map_err(std::io::Error::other)?;

    let mut lab = Lab {
        session,
        id: id.clone(),
        pid,
        root: root.clone(),
    };
    wait_for_runs(&mut lab, base_count + 1, Duration::from_secs(3))
        .await
        .map_err(std::io::Error::other)?;
    tokio::time::sleep(Duration::from_millis(250)).await;
    let after_debounce = lab.runs_count().await.map_err(std::io::Error::other)?;
    assert_eq!(
        after_debounce,
        base_count + 1,
        "two saves inside the debounce window must merge into one reload"
    );
    let snap = snapshot(&mut lab.session, &lab.id)
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(snap["title"], json!("Watch Title"));
    assert_eq!(
        lua_eval(
            &mut lab.session,
            &lab.id,
            "return require('demo_panel.ui').revision_label()"
        )
        .await
        .map_err(std::io::Error::other)?,
        json!("ui-watch")
    );

    // A save that lands while a reload is running is queued once. Rewrite the
    // file through a real save to include a slow setup.
    let slow_script = format!(
        r#"
local path = {init_path:?}
local b = vim.fn.bufadd(path)
vim.fn.bufload(b)
local lines = vim.api.nvim_buf_get_lines(b, 0, -1, false)
local out = {{}}
for _, line in ipairs(lines) do
  if line ~= 'return M' then table.insert(out, line) end
end
table.insert(out, 'vim.wait(250)')
table.insert(out, 'return M')
vim.api.nvim_buf_set_lines(b, 0, -1, false, out)
vim.api.nvim_buf_call(b, function() vim.cmd('silent write') end)
"#,
        init_path = init_path.display().to_string()
    );
    lua_eval(&mut lab.session, &lab.id, &slow_script)
        .await
        .map_err(std::io::Error::other)?;
    // Wait for the first reload to enter its slow setup, then schedule a save
    // during it. The follow-up reload must be coalesced to exactly one.
    tokio::time::sleep(Duration::from_millis(60)).await;
    let followup_script = format!(
        r#"
vim.defer_fn(function()
  local path = {ui_path:?}
  local b = vim.fn.bufadd(path)
  vim.fn.bufload(b)
  vim.api.nvim_buf_set_lines(b, 0, -1, false, {{
    "local M = {{}}",
    "function M.format_counter(count) return 'After: ' .. tostring(count) end",
    "function M.revision_label() return 'ui-after' end",
    "return M",
  }})
  vim.api.nvim_buf_call(b, function() vim.cmd('silent write') end)
end, 40)
return true
"#,
        ui_path = ui_path.display().to_string()
    );
    lua_eval(&mut lab.session, &lab.id, &followup_script)
        .await
        .map_err(std::io::Error::other)?;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let counts = lab.runs_count().await.map_err(std::io::Error::other)?;
    assert!(
        counts >= base_count + 2,
        "save during running reload did not schedule a follow-up: {counts}"
    );
    tokio::time::sleep(Duration::from_millis(700)).await;
    let settled = lab.runs_count().await.map_err(std::io::Error::other)?;
    assert_eq!(
        settled,
        base_count + 3,
        "save during reload must append exactly one run"
    );
    assert_eq!(
        lua_eval(
            &mut lab.session,
            &lab.id,
            "return require('demo_panel.ui').revision_label()"
        )
        .await
        .map_err(std::io::Error::other)?,
        json!("ui-after")
    );

    lab.cleanup().await
}

#[tokio::test]
async fn cp04_hundred_iterations_keep_counter_selection_and_no_old_generation_resources()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = make_cp_project(&isolated, "cp04")?;
    let mut session = start_session(&isolated).await?;
    let created = plan_and_create_managed(&mut session, &project.path, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id = experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = private_root(&created).map_err(std::io::Error::other)?;

    for round in 1..=100u64 {
        let title = format!("Round {round}");
        project.set_title(&title)?;
        let outcome = iterate(
            &mut session,
            &id,
            "demo_panel",
            &format!("cp04-{round}"),
            &title,
            Some(&format!("Title: {title}")),
            None,
            Some(5000),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(
            outcome["verdict"],
            json!("passed"),
            "round {round}: {outcome}"
        );
        let press = run_steps(
            &mut session,
            &id,
            json!([
                {
                    "type": "lua",
                    "code": "local found=nil; for _,w in ipairs(vim.api.nvim_list_wins()) do local b=vim.api.nvim_win_get_buf(w); if vim.api.nvim_buf_is_valid(b) and vim.bo[b].filetype=='demo_panel' then found=w; break end end; vim.api.nvim_set_current_win(found); return true"
                },
                { "type": "keys", "keys": "<CR>" }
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
            "press failed round {round}: {press}"
        );
        let snap = snapshot(&mut session, &id)
            .await
            .map_err(std::io::Error::other)?;
        assert_eq!(snap["title"], json!(title), "round {round}");
        assert_eq!(snap["counter"], json!(round), "round {round}");
        assert_eq!(snap["selected"], json!(3), "round {round}");
        assert_eq!(
            outcome["resource_diff"]["old_generation_active"],
            json!(false),
            "round {round}: old generation active"
        );
        if round % 10 == 0 || round == 1 {
            let snapshot = resources(&mut session, &id, "demo_panel")
                .await
                .map_err(std::io::Error::other)?;
            assert_eq!(
                snapshot["old_generation_active"],
                json!(false),
                "round {round}: {snapshot}"
            );
            assert_eq!(snapshot["failures"], json!([]), "round {round}: {snapshot}");
        }
    }

    destroy_clean(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid));
    assert!(!std::path::Path::new(&root).exists());
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn cp10_rebuilt_float_and_mapping_assert_same_frame_and_focus()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = make_cp_project(&isolated, "cp10")?;
    let mut session = start_session(&isolated).await?;
    let created = plan_and_create_managed(&mut session, &project.path, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id = experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = private_root(&created).map_err(std::io::Error::other)?;

    for (round, title) in [(1u64, "Float One"), (2, "Float Two"), (3, "Float Three")] {
        project.set_title(title)?;
        let outcome = iterate(
            &mut session,
            &id,
            "demo_panel",
            &format!("cp10-{round}"),
            title,
            Some(&format!("Title: {title}")),
            None,
            Some(5000),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(outcome["verdict"], json!("passed"), "{outcome}");
        let frame_id = outcome["evidence"]["frame_id"]
            .as_str()
            .unwrap()
            .to_string();
        let same_frame = run_steps(
            &mut session,
            &id,
            json!([
                { "type": "screen_assert", "frame_id": frame_id, "text": format!("Title: {title}") },
                { "type": "screen_assert", "frame_id": frame_id, "text": "> Three" }
            ]),
            3000,
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(
            same_frame
                .pointer("/data/run/completed")
                .and_then(Value::as_bool),
            Some(true),
            "{same_frame}"
        );
        press_enter_and_wait(&mut session, &id, &format!("Enter: {round}")).await?;
        assert_eq!(
            focus_filetype(&mut session, &id)
                .await
                .map_err(std::io::Error::other)?,
            "demo_panel",
            "focus should be on the rebuilt demo panel"
        );
        // Exactly one demo_panel window remains after each rebuild.
        let windows = lua_eval(
            &mut session,
            &id,
            "local n=0; for _,w in ipairs(vim.api.nvim_list_wins()) do local b=vim.api.nvim_win_get_buf(w); if vim.api.nvim_buf_is_valid(b) and vim.bo[b].filetype=='demo_panel' then n=n+1 end end; return n",
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(windows, json!(1), "round {round}: {windows}");
    }

    destroy_clean(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid));
    assert!(!std::path::Path::new(&root).exists());
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn cp11_copy_target_ignores_host_edits_and_reads_host_only_after_rebuild()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = make_cp_project(&isolated, "cp11")?;
    let mut session = start_session(&isolated).await?;
    let created = plan_and_create_managed(
        &mut session,
        &project.path,
        json!({"plugin_source": "copy"}),
    )
    .await
    .map_err(std::io::Error::other)?;
    let id = experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = private_root(&created).map_err(std::io::Error::other)?;
    let target_root = lua_eval(
        &mut session,
        &id,
        "return require('nvim-pilot.cockpit').status().targets.demo_panel.root",
    )
    .await
    .map_err(std::io::Error::other)?
    .as_str()
    .unwrap()
    .to_string();
    assert_ne!(target_root, project.path.canonicalize()?.to_string_lossy());
    assert!(
        target_root.starts_with(&root)
            || target_root
                .starts_with(&std::fs::canonicalize(&root)?.to_string_lossy().to_string())
    );

    // Host edit: must not be visible and must not trigger a reload.
    project.set_title("Host Edit")?;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_screen_text(&mut session, &id, "Title: Alpha").await?;
    let snap = snapshot(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(snap["title"], json!("Alpha"));

    // Private copy edit: visible after an explicit reload.
    let private_init = format!("{target_root}/lua/demo_panel/init.lua");
    let script = format!(
        r#"
local path = {private_init:?}
local b = vim.fn.bufadd(path)
vim.fn.bufload(b)
local lines = vim.api.nvim_buf_get_lines(b, 0, -1, false)
for i, line in ipairs(lines) do
  if line:find('M.default_title =', 1, true) then lines[i] = 'M.default_title = "Private Edit"' end
end
vim.api.nvim_buf_set_lines(b, 0, -1, false, lines)
vim.api.nvim_buf_call(b, function() vim.cmd('silent write') end)
"#
    );
    lua_eval(&mut session, &id, &script)
        .await
        .map_err(std::io::Error::other)?;
    let outcome = iterate(
        &mut session,
        &id,
        "demo_panel",
        "cp11-private",
        "Private Edit",
        Some("Title: Private Edit"),
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(outcome["verdict"], json!("passed"), "{outcome}");

    destroy_clean(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid));
    assert!(!std::path::Path::new(&root).exists());

    // Rebuilding a new copy reads the host's new value.
    let rebuilt = plan_and_create_managed(
        &mut session,
        &project.path,
        json!({"plugin_source": "copy"}),
    )
    .await
    .map_err(std::io::Error::other)?;
    let rebuilt_id = experiment_id(&rebuilt).map_err(std::io::Error::other)?;
    let rebuilt_pid = experiment_pid(&rebuilt).map_err(std::io::Error::other)?;
    let rebuilt_root = private_root(&rebuilt).map_err(std::io::Error::other)?;
    assert_screen_text(&mut session, &rebuilt_id, "Title: Host Edit").await?;
    destroy_clean(&mut session, &rebuilt_id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(rebuilt_pid));
    assert!(!std::path::Path::new(&rebuilt_root).exists());
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn cp14_old_frame_text_and_ambiguous_window_locator_cannot_satisfy_input()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = make_cp_project(&isolated, "cp14")?;
    let mut session = start_session(&isolated).await?;
    let created = plan_and_create_managed(&mut session, &project.path, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id = experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = private_root(&created).map_err(std::io::Error::other)?;

    // The old frame currently contains "Panel Alpha"; update to Beta.
    project.set_title("Panel Beta")?;
    let old_text = iterate(
        &mut session,
        &id,
        "demo_panel",
        "cp14-old-frame",
        "Panel Beta",
        Some("Panel Alpha"),
        None,
        Some(1500),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(old_text["verdict"], json!("failed"), "{old_text}");
    assert!(
        old_text["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason == "ui_assertion_failed" || reason == "stale_frame"),
        "old frame text must not satisfy the new expectation: {old_text}"
    );

    // Ambiguous locator (two demo_panel windows) fails before sending keys.
    let prep = lua_eval(
        &mut session,
        &id,
        "local b=vim.api.nvim_create_buf(false,true); vim.bo[b].filetype='demo_panel'; local w=vim.api.nvim_open_win(b,false,{relative='editor',row=10,col=2,width=30,height=4,style='minimal',border='single',title='duplicate'}); vim.g.cp14_duplicate_win=w; return true",
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(prep, json!(true));
    let before = snapshot(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    let ambiguous = run_steps(
        &mut session,
        &id,
        json!([
            { "type": "keys", "keys": "<CR>", "locator": { "filetype": "demo_panel" } }
        ]),
        1500,
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        ambiguous
            .pointer("/data/run/completed")
            .and_then(Value::as_bool),
        Some(false),
        "ambiguous locator must fail: {ambiguous}"
    );
    assert_eq!(
        snapshot(&mut session, &id)
            .await
            .map_err(std::io::Error::other)?["counter"],
        before["counter"],
        "ambiguous locator must not send the key"
    );
    // Remove the duplicate and focus the real window: unambiguous input works.
    lua_eval(
        &mut session,
        &id,
        "local w=vim.g.cp14_duplicate_win; if w and vim.api.nvim_win_is_valid(w) then vim.api.nvim_win_close(w,true) end; vim.g.cp14_duplicate_win=nil; return true",
    )
    .await
    .map_err(std::io::Error::other)?;
    let press = run_steps(
        &mut session,
        &id,
        json!([
            {
                "type": "lua",
                "code": "local found=nil; for _,w in ipairs(vim.api.nvim_list_wins()) do local b=vim.api.nvim_win_get_buf(w); if vim.api.nvim_buf_is_valid(b) and vim.bo[b].filetype=='demo_panel' then found=w; break end end; vim.api.nvim_set_current_win(found); return true"
            },
            { "type": "keys", "keys": "<CR>" }
        ]),
        3000,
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
    let after = snapshot(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(after["counter"], json!(1), "{after}");

    destroy_clean(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid));
    assert!(!std::path::Path::new(&root).exists());
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn cp18_hot_reload_and_fresh_instance_agree_after_replaying_actions()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = make_cp_project(&isolated, "cp18")?;
    let mut session = start_session(&isolated).await?;
    let created = plan_and_create_managed(&mut session, &project.path, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let hot_id = experiment_id(&created).map_err(std::io::Error::other)?;
    let hot_pid = experiment_pid(&created).map_err(std::io::Error::other)?;
    let hot_root = private_root(&created).map_err(std::io::Error::other)?;

    project.set_title("Final Title")?;
    let outcome = iterate(
        &mut session,
        &hot_id,
        "demo_panel",
        "cp18-hot",
        "Final Title",
        Some("Title: Final Title"),
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(outcome["verdict"], json!("passed"), "{outcome}");
    press_enter_and_wait(&mut session, &hot_id, "Enter: 1").await?;
    let hot_snapshot = snapshot(&mut session, &hot_id)
        .await
        .map_err(std::io::Error::other)?;
    let hot_health = lua_eval(
        &mut session,
        &hot_id,
        "return require('demo_panel').health()",
    )
    .await
    .map_err(std::io::Error::other)?;
    let hot_focus = focus_filetype(&mut session, &hot_id)
        .await
        .map_err(std::io::Error::other)?;
    destroy_clean(&mut session, &hot_id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(hot_pid));
    assert!(!std::path::Path::new(&hot_root).exists());

    // Fresh instance from final source replays the same interaction.
    let cold = plan_and_create_managed(&mut session, &project.path, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let cold_id = experiment_id(&cold).map_err(std::io::Error::other)?;
    let cold_pid = experiment_pid(&cold).map_err(std::io::Error::other)?;
    let cold_root = private_root(&cold).map_err(std::io::Error::other)?;
    assert_screen_text(&mut session, &cold_id, "Title: Final Title").await?;
    press_enter_and_wait(&mut session, &cold_id, "Enter: 1").await?;
    let cold_snapshot = snapshot(&mut session, &cold_id)
        .await
        .map_err(std::io::Error::other)?;
    let cold_health = lua_eval(
        &mut session,
        &cold_id,
        "return require('demo_panel').health()",
    )
    .await
    .map_err(std::io::Error::other)?;
    let cold_focus = focus_filetype(&mut session, &cold_id)
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        cold_snapshot, hot_snapshot,
        "cold start snapshot differs from hot reload"
    );
    assert_eq!(
        cold_health, hot_health,
        "cold start health differs from hot reload"
    );
    assert_eq!(
        cold_focus, hot_focus,
        "cold start focus differs from hot reload"
    );

    destroy_clean(&mut session, &cold_id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(cold_pid));
    assert!(!std::path::Path::new(&cold_root).exists());
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn cp21_vim_loader_switch_preserves_hot_and_recovered_code_revisions()
-> Result<(), Box<dyn std::error::Error>> {
    for loader_enabled in [false, true] {
        let isolated = Isolated::new()?;
        let project = make_cp_project(&isolated, &format!("cp21-{loader_enabled}"))?;
        // Inject a setup failure branch that is only reachable in the broken
        // revision (CP07-style recovered old revision).
        project.append_init(
            r#"
local original_setup = M.setup
M.setup = function(scope, previous_state)
  if M.default_title == "Broken Loader" then
    scope:register("state", "loader-partial", function() end)
    error("loader setup failure")
  end
  return original_setup(scope, previous_state)
end
"#,
        )?;
        let mut session = start_session(&isolated).await?;
        let created = plan_and_create_managed(&mut session, &project.path, json!({}))
            .await
            .map_err(std::io::Error::other)?;
        let id = experiment_id(&created).map_err(std::io::Error::other)?;
        let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
        let root = private_root(&created).map_err(std::io::Error::other)?;
        lua_eval(
            &mut session,
            &id,
            &format!("if vim.loader then vim.loader.enable({loader_enabled}) end; return true"),
        )
        .await
        .map_err(std::io::Error::other)?;

        project.set_title("Loader Hot")?;
        project.write_ui("Enter: ", "ui-loader-hot")?;
        let outcome = iterate(
            &mut session,
            &id,
            "demo_panel",
            &format!("cp21-hot-{loader_enabled}"),
            "Loader Hot",
            Some("Title: Loader Hot"),
            None,
            Some(5000),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(
            outcome["verdict"],
            json!("passed"),
            "loader={loader_enabled}: {outcome}"
        );
        assert_eq!(
            lua_eval(
                &mut session,
                &id,
                "return require('demo_panel.ui').revision_label()"
            )
            .await
            .map_err(std::io::Error::other)?,
            json!("ui-loader-hot")
        );

        // Broken new setup restores the previous revision; delayed require
        // must still read the old ui module under both loader modes.
        project.set_title("Broken Loader")?;
        project.write_ui("Enter: ", "ui-loader-broken")?;
        let recovered = iterate(
            &mut session,
            &id,
            "demo_panel",
            &format!("cp21-recover-{loader_enabled}"),
            "Broken Loader",
            Some("Title: Loader Hot"),
            None,
            Some(3000),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(recovered["verdict"], json!("failed"), "{recovered}");
        assert_eq!(
            recovered["run"]["status"],
            json!("recovered"),
            "{recovered}"
        );
        assert_eq!(
            snapshot(&mut session, &id)
                .await
                .map_err(std::io::Error::other)?["title"],
            json!("Loader Hot"),
            "old revision restored"
        );
        assert_eq!(
            lua_eval(
                &mut session,
                &id,
                "return require('demo_panel.ui').revision_label()"
            )
            .await
            .map_err(std::io::Error::other)?,
            json!("ui-loader-hot"),
            "delayed require must read the restored old code, loader={loader_enabled}"
        );

        destroy_clean(&mut session, &id)
            .await
            .map_err(std::io::Error::other)?;
        assert!(!process_alive(pid));
        assert!(!std::path::Path::new(&root).exists());
        session.close().await;
    }
    Ok(())
}
