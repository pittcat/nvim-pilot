//! CP24: modify the real picker-demo plugin's rendering and async handling,
//! replay independent business assertions and compare hot reload with a fresh
//! instance.

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use common::cockpit::*;
use serde_json::{Value, json};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn create_picker_project(parent: &std::path::Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let project = parent.join("picker-project");
    fs::create_dir_all(project.join("lua/picker"))?;
    fs::create_dir_all(project.join("lua/picker_managed"))?;
    let picker_source =
        repo_root().join("src/testdata/debug/plugins/picker-demo/lua/picker/init.lua");
    fs::copy(&picker_source, project.join("lua/picker/init.lua"))?;
    let adapter = repo_root().join("tests/fixtures/cockpit/picker_managed.lua");
    fs::copy(&adapter, project.join("lua/picker_managed/init.lua"))?;
    fs::write(
        project.join("nvim-pilot.toml"),
        "schema_version = 1\n\n[dev]\ntrigger = \"agent\"\n\n[targets.picker_managed]\nroot = \".\"\nentry = \"picker_managed\"\nmodules = [\"picker_managed\", \"picker\"]\ntests = [\"smoke\"]\n",
    )?;
    Ok(project)
}

async fn wait_ready(
    session: &mut common::McpSession,
    id: &str,
) -> Result<Value, Box<dyn std::error::Error>> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let snap: Value = lua_eval(session, id, "return require('picker_managed').snapshot()")
            .await
            .map_err(std::io::Error::other)?;
        if snap["async_state"] == json!("ready") {
            return Ok(snap);
        }
        if std::time::Instant::now() >= deadline {
            return Err(format!("picker async state did not become ready: {snap}").into());
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn picker_float_count(
    session: &mut common::McpSession,
    id: &str,
) -> Result<u64, Box<dyn std::error::Error>> {
    let value = lua_eval(
        session,
        id,
        "local n=0; for _,w in ipairs(vim.api.nvim_list_wins()) do local cfg=vim.api.nvim_win_get_config(w); if cfg.relative and cfg.relative ~= '' then local b=vim.api.nvim_win_get_buf(w); if vim.api.nvim_buf_is_valid(b) and vim.bo[b].filetype=='picker' then n=n+1 end end end; return n",
    )
    .await
    .map_err(std::io::Error::other)?;
    Ok(value.as_u64().unwrap_or(0))
}

async fn screen_contains(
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
    assert_eq!(
        response
            .pointer("/data/run/completed")
            .and_then(Value::as_bool),
        Some(true),
        "screen did not show {text}: {response}"
    );
    Ok(())
}

async fn replay_selection(
    session: &mut common::McpSession,
    id: &str,
) -> Result<Value, Box<dyn std::error::Error>> {
    let value = lua_eval(
        session,
        id,
        r#"
local picker = require("picker")
picker.next()
picker.select()
return require("picker_managed").snapshot()
"#,
    )
    .await
    .map_err(std::io::Error::other)?;
    Ok(value)
}

#[tokio::test]
async fn cp24_real_picker_render_and_async_change_hot_and_cold_agree()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = Isolated::new()?;
    let project = create_picker_project(&isolated.tmp_root)?;
    let mut session = start_session(&isolated).await?;

    let created = plan_and_create_managed(&mut session, &project, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id = experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = experiment_pid(&created).map_err(std::io::Error::other)?;
    let root = private_root(&created).map_err(std::io::Error::other)?;
    let baseline = wait_ready(&mut session, &id).await?;
    assert_eq!(baseline["open"], json!(true), "{baseline}");
    assert_eq!(baseline["fetch_count"], json!(1), "{baseline}");
    assert_eq!(
        baseline["events"],
        json!(["alpha", "beta", "gamma"]),
        "{baseline}"
    );
    assert_eq!(
        baseline["lines"],
        json!(["alpha", "beta", "gamma"]),
        "{baseline}"
    );
    screen_contains(&mut session, &id, "alpha").await?;
    assert_eq!(picker_float_count(&mut session, &id).await?, 1);

    // External real-plugin changes: rendering prefix and async result suffix.
    let picker_path = project.join("lua/picker/init.lua");
    let source = fs::read_to_string(&picker_path)?;
    let render_updated = source.replace(
        "table.insert(lines, item)",
        "table.insert(lines, 'R2:' .. item)",
    );
    assert_ne!(render_updated, source, "render call sites missing");
    let async_updated = render_updated.replace(
        "state.filtered = vim.deepcopy(results or {})",
        "state.filtered = vim.deepcopy(results or {})\n                for index, value in ipairs(state.filtered) do\n                    state.filtered[index] = tostring(value) .. '*'\n                end",
    );
    assert_ne!(
        async_updated, render_updated,
        "async result commit site missing"
    );
    fs::write(&picker_path, async_updated)?;

    let outcome = iterate(
        &mut session,
        &id,
        "picker_managed",
        "cp24-hot",
        "R2:alpha",
        Some("R2:alpha"),
        None,
        Some(5000),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(outcome["verdict"], json!("passed"), "{outcome}");
    let hot = wait_ready(&mut session, &id).await?;
    assert_eq!(
        hot["fetch_count"],
        json!(1),
        "async fetch duplicated: {hot}"
    );
    assert_eq!(
        hot["lines"],
        json!(["R2:alpha*", "R2:beta*", "R2:gamma*"]),
        "{hot}"
    );
    assert_eq!(hot["select_count"], json!(0), "{hot}");
    assert_eq!(picker_float_count(&mut session, &id).await?, 1);

    let hot_selection = replay_selection(&mut session, &id).await?;
    assert_eq!(hot_selection["select_count"], json!(1), "{hot_selection}");
    assert_eq!(
        hot_selection["selected_item"],
        json!("beta*"),
        "{hot_selection}"
    );
    assert_eq!(hot_selection["open"], json!(false), "{hot_selection}");
    assert_eq!(picker_float_count(&mut session, &id).await?, 0);

    destroy_clean(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(pid));
    assert!(!std::path::Path::new(&root).exists());

    // Fresh instance replays the same business assertions on the final source.
    let cold_created = plan_and_create_managed(&mut session, &project, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let cold_id = experiment_id(&cold_created).map_err(std::io::Error::other)?;
    let cold_pid = experiment_pid(&cold_created).map_err(std::io::Error::other)?;
    let cold_root = private_root(&cold_created).map_err(std::io::Error::other)?;
    let cold = wait_ready(&mut session, &cold_id).await?;
    for field in [
        "renderer",
        "async_state",
        "fetch_count",
        "select_count",
        "events",
        "selected",
        "lines",
        "open",
    ] {
        assert_eq!(cold[field], hot[field], "hot/cold mismatch on {field}");
    }
    screen_contains(&mut session, &cold_id, "R2:alpha*").await?;
    assert_eq!(picker_float_count(&mut session, &cold_id).await?, 1);
    let cold_selection = replay_selection(&mut session, &cold_id).await?;
    assert_eq!(cold_selection["select_count"], json!(1), "{cold_selection}");
    assert_eq!(
        cold_selection["selected_item"],
        json!("beta*"),
        "{cold_selection}"
    );
    assert_eq!(cold_selection["open"], json!(false), "{cold_selection}");
    assert_eq!(picker_float_count(&mut session, &cold_id).await?, 0);

    destroy_clean(&mut session, &cold_id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!process_alive(cold_pid));
    assert!(!std::path::Path::new(&cold_root).exists());
    session.close().await;
    Ok(())
}
