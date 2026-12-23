//! Verification Contract scenario matrix and installed-skill example replay.
//! The native persistent Grid row runs by default; explicit agent_tty rows
//! live in the optional backend acceptance suite.

mod common;

use std::process::Command;

use common::{McpSession, ui_scenarios};
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_nvim-pilot");

#[tokio::test]
async fn scenario_matrix_persistent() -> Result<(), Box<dyn std::error::Error>> {
    let mut session = McpSession::start().await?;
    for backend in ["persistent"] {
        for scenario in ui_scenarios::SCENARIOS {
            if let Err(error) = ui_scenarios::run_scenario(&mut session, backend, scenario).await {
                return Err(format!("{backend}/{scenario}: {error}").into());
            }
        }
    }
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn a7_and_async_loading_repeat_twenty_rounds() -> Result<(), Box<dyn std::error::Error>> {
    let mut session = McpSession::start().await?;
    for backend in ["persistent"] {
        let id = ui_scenarios::create_fixture(&mut session, backend).await?;
        for round in 0..20 {
            ui_scenarios::scenario_float(&mut session, &id, backend)
                .await
                .map_err(|error| format!("{backend} round {round} float: {error}"))?;
            // The float counterexample intentionally fails before closing the
            // float; close it before the next scenario in the same sandbox.
            let cleanup = ui_scenarios::run_steps(
                &mut session,
                &id,
                json!([
                    {"type": "keys", "keys": "<F3>"},
                    {"type": "screen_wait", "condition": "text_absent", "text": "FLOAT-CONTENT", "timeout_ms": 2000}
                ]),
                3000,
            )
            .await?;
            ui_scenarios::assert_pass(&cleanup, "float cleanup")?;
            ui_scenarios::scenario_async_loading(&mut session, &id)
                .await
                .map_err(|error| format!("{backend} round {round} async: {error}"))?;
        }
        ui_scenarios::destroy_fixture(&mut session, &id).await;
    }
    session.close().await;
    Ok(())
}

fn extract_json_example(markdown: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let start = markdown
        .find("```json")
        .ok_or("no json example block in ui-automation reference")?;
    let body = &markdown[start + "```json".len()..];
    let end = body.find("```").ok_or("unterminated json example block")?;
    Ok(serde_json::from_str(body[..end].trim())?)
}

#[tokio::test]
async fn installed_ui_automation_example_matches_schema_and_replays()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::TempDir::new()?;
    let target = temp.path().join("installed skills");
    let output = Command::new(BIN)
        .args([
            "skills",
            "install",
            "nvim-plugin-dev",
            "--dir",
            target.to_str().unwrap(),
        ])
        .current_dir(temp.path())
        .env("HOME", temp.path())
        .output()?;
    assert!(
        output.status.success(),
        "skill install failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let reference = std::fs::read_to_string(
        target
            .join("nvim-plugin-dev")
            .join("references")
            .join("ui-automation.md"),
    )?;
    let example = extract_json_example(&reference)?;
    assert_eq!(example["action"], json!("run"));

    let mut session = McpSession::start().await?;
    let tools = session.list_tools().await.map_err(std::io::Error::other)?;
    let sandbox_tool = tools
        .iter()
        .find(|tool| tool["name"] == json!("debug_sandbox"))
        .ok_or("debug_sandbox tool missing")?;
    let schema = sandbox_tool
        .get("inputSchema")
        .ok_or("debug_sandbox input schema missing")?;
    let validator = jsonschema::validator_for(schema)?;
    assert!(
        validator.is_valid(&example),
        "installed example does not match debug_sandbox input schema: {example}"
    );

    let created = session
        .call(
            "debug_sandbox",
            json!({
                "action": "create",
                "mode": "clean",
                "ui_backend": "persistent",
                "cols": 80,
                "rows": 24
            }),
        )
        .await?;
    let id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();
    let mut replay = example.clone();
    replay["experiment_id"] = json!(id);
    let result = session.call("debug_sandbox", replay).await?;
    assert_eq!(
        result["data"]["verdict"],
        json!("pass"),
        "installed example replay failed: {result}"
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
