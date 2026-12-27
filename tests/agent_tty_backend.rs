//! Optional agent_tty backend acceptance tests (U1-U5).
//!
//! Fake-CLI tests run everywhere and cover preflight, confirmation, failure
//! modes and cleanup. Real-CLI tests run when `agent-tty` is available through
//! `NVIM_PILOT_AGENT_TTY_BIN` or PATH; CI supplies it in the external job.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::McpSession;
use serde_json::{Value, json};

fn fixture_cli() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/agent_tty/fake-agent-tty")
}

fn real_cli() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("NVIM_PILOT_AGENT_TTY_BIN") {
        let path = PathBuf::from(path);
        if path.is_file() && !path.to_string_lossy().contains("fake-agent-tty") {
            return Some(path);
        }
    }
    let output = Command::new("which").arg("agent-tty").output().ok()?;
    let path = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    (output.status.success() && path.is_file()).then_some(path)
}

fn fake_wrapper(dir: &Path, name: &str, mode: Option<&str>, extra: &[(&str, &str)]) -> PathBuf {
    let script = dir.join(format!("{name}.sh"));
    let mut body = String::from("#!/bin/sh\n");
    if let Some(mode) = mode {
        body.push_str(&format!("export FAKE_AGENT_TTY_MODE='{}'\n", mode));
    }
    for (key, value) in extra {
        body.push_str(&format!("export {}='{}'\n", key, value));
    }
    body.push_str(&format!(
        "exec python3 '{}' \"$@\"\n",
        fixture_cli().display()
    ));
    std::fs::write(&script, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    script
}

fn command_log(dir: &Path) -> Vec<String> {
    let path = dir.join("commands.log");
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|value| {
            value
                .get("command")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect()
}

async fn start_with_cli(cli: &Path, extra: &[(&str, &str)]) -> McpSession {
    let cli_text = cli.display().to_string();
    let mut envs: Vec<(&str, &str)> = vec![("NVIM_PILOT_AGENT_TTY_BIN", cli_text.as_str())];
    envs.extend_from_slice(extra);
    McpSession::start_with_env(&envs)
        .await
        .expect("start MCP session")
}

async fn plan_agent_tty(session: &mut McpSession, cols: u16, rows: u16) -> Value {
    session
        .call(
            "debug_sandbox",
            json!({
                "action": "plan",
                "mode": "clean",
                "ui_backend": "agent_tty",
                "cols": cols,
                "rows": rows,
            }),
        )
        .await
        .expect("plan agent_tty")
}

async fn create_agent_tty(
    session: &mut McpSession,
    digest: &str,
    cols: u16,
    rows: u16,
) -> Result<Value, String> {
    session
        .call(
            "debug_sandbox",
            json!({
                "action": "create",
                "mode": "clean",
                "ui_backend": "agent_tty",
                "cols": cols,
                "rows": rows,
                "confirm_trusted": true,
                "trust_digest": digest,
            }),
        )
        .await
        .map_err(|error| error.to_string())
}

#[tokio::test]
async fn u2_preflight_distinguishes_text_and_media_and_refuses_unconfirmed_create()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("commands.log");
    let cli = fake_wrapper(
        dir.path(),
        "no-media",
        Some("no_media_renderer"),
        &[("FAKE_AGENT_TTY_LOG", log.to_str().unwrap())],
    );
    let mut session = start_with_cli(&cli, &[]).await;
    let plan = plan_agent_tty(&mut session, 40, 12).await;
    let plan_data = &plan["data"]["plan"];
    assert_eq!(plan_data["requires_confirmation"], json!(true));
    assert_eq!(plan_data["ui_backend"], json!("agent_tty"));
    assert_eq!(plan_data["capabilities"]["mode"], json!("agent_tty"));
    assert_eq!(
        plan_data["capabilities"]["availability"]["text"]["available"],
        json!(true)
    );
    assert_eq!(
        plan_data["capabilities"]["availability"]["core"]["available"],
        json!(true)
    );
    assert_eq!(
        plan_data["capabilities"]["availability"]["screenshot"]["available"],
        json!(false)
    );
    assert!(
        plan_data["capabilities"]["availability"]["screenshot"]["reason"]
            .as_str()
            .is_some_and(|reason| !reason.is_empty()),
        "{plan}"
    );
    assert_eq!(
        plan_data["capabilities"]["supports"]["screenshot"],
        json!(false)
    );
    assert_eq!(
        plan_data["capabilities"]["supports"]["recording_webm"],
        json!(false)
    );
    assert_eq!(
        plan_data["capabilities"]["supports"]["continuous_screen"],
        json!(false)
    );
    assert_eq!(plan_data["agent_tty"]["status"], json!("ok"), "{plan}");
    assert!(!command_log(dir.path()).iter().any(|c| c == "create"));

    // Confirmation and digest are mandatory even in clean mode.
    let missing = session
        .call_response(
            "debug_sandbox",
            json!({
                "action": "create",
                "mode": "clean",
                "ui_backend": "agent_tty",
                "cols": 40,
                "rows": 12,
            }),
        )
        .await
        .expect_err("unconfirmed create must fail");
    assert!(missing.contains("confirmation_required"), "{missing}");

    let wrong = session
        .call_response(
            "debug_sandbox",
            json!({
                "action": "create",
                "mode": "clean",
                "ui_backend": "agent_tty",
                "cols": 40,
                "rows": 12,
                "confirm_trusted": true,
                "trust_digest": "0".repeat(64),
            }),
        )
        .await
        .expect_err("stale digest must fail");
    assert!(wrong.contains("confirmation_required"), "{wrong}");
    assert!(!command_log(dir.path()).iter().any(|c| c == "create"));
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn u2_missing_capabilities_and_cli_failures_never_start_target()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    // No text renderer: core unavailable, create refused before any create call.
    let log = dir.path().join("commands.log");
    let cli = fake_wrapper(
        dir.path(),
        "no-text",
        Some("no_text_renderer"),
        &[("FAKE_AGENT_TTY_LOG", log.to_str().unwrap())],
    );
    let mut session = start_with_cli(&cli, &[]).await;
    let plan = plan_agent_tty(&mut session, 40, 12).await;
    let plan_data = &plan["data"]["plan"];
    assert_eq!(
        plan_data["capabilities"]["availability"]["core"]["available"],
        json!(false)
    );
    assert_eq!(
        plan_data["capabilities"]["availability"]["text"]["available"],
        json!(false)
    );
    let digest = plan_data["trust_digest"].as_str().unwrap().to_string();
    let created = create_agent_tty(&mut session, &digest, 40, 12).await;
    let error = created.expect_err("unavailable core must refuse creation");
    assert!(error.contains("unsupported_capability"), "{error}");
    assert!(error.contains("agent_tty"), "{error}");
    assert!(!command_log(dir.path()).iter().any(|c| c == "create"));
    session.close().await;

    // Failure modes: missing program, unknown protocol/version, invalid JSON
    // and oversized output all produce an unavailable plan and no create.
    let cases: Vec<(&str, Option<&str>, PathBuf)> = vec![
        ("missing", None, dir.path().join("does-not-exist")),
        (
            "bad-json",
            Some("bad_json"),
            fake_wrapper(dir.path(), "bad-json", Some("bad_json"), &[]),
        ),
        (
            "huge",
            Some("huge_output"),
            fake_wrapper(dir.path(), "huge", Some("huge_output"), &[]),
        ),
        (
            "protocol",
            Some("unknown_protocol"),
            fake_wrapper(dir.path(), "protocol", Some("unknown_protocol"), &[]),
        ),
        (
            "version",
            Some("unknown_version"),
            fake_wrapper(dir.path(), "version", Some("unknown_version"), &[]),
        ),
    ];
    for (label, mode, cli) in cases {
        let case_log = dir.path().join(format!("{label}.log"));
        let cli = if mode.is_some() && label != "missing" {
            let wrapped = dir.path().join(format!("{label}-log.sh"));
            let script = format!(
                "#!/bin/sh\nexport FAKE_AGENT_TTY_LOG='{}'\nexec '{}' \"$@\"\n",
                case_log.display(),
                cli.display()
            );
            std::fs::write(&wrapped, script)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&wrapped, std::fs::Permissions::from_mode(0o755))?;
            }
            wrapped
        } else {
            cli
        };
        let mut session = start_with_cli(&cli, &[]).await;
        let plan = plan_agent_tty(&mut session, 40, 12).await;
        let plan_data = &plan["data"]["plan"];
        assert_eq!(
            plan_data["capabilities"]["availability"]["core"]["available"],
            json!(false),
            "{label}: {plan}"
        );
        assert!(
            plan_data["agent_tty"]["failure"].is_object(),
            "{label}: missing failure evidence: {plan}"
        );
        if label == "missing" {
            assert_eq!(
                plan_data["agent_tty"]["failure"]["code"],
                json!("cli_missing"),
                "{label}: {plan}"
            );
            let remediation = &plan_data["agent_tty"]["remediation"];
            assert_eq!(remediation["action"], json!("install_cli"), "{remediation}");
            assert_eq!(
                remediation["command"],
                json!("npm install -g agent-tty@0.5.0"),
                "{remediation}"
            );
            assert_eq!(remediation["automatic_install"], json!(false));
            assert_eq!(remediation["requires_user_confirmation"], json!(true));
            assert_eq!(
                plan_data["capabilities"]["availability"]["core"]["reason"],
                plan_data["agent_tty"]["failure"]["message"]
            );
            assert!(
                plan_data["capabilities"]["availability"]["core"]["reason"]
                    .as_str()
                    .unwrap()
                    .contains("npm install -g agent-tty@0.5.0"),
                "{plan}"
            );
        }
        let digest = plan_data["trust_digest"].as_str().unwrap().to_string();
        let error = create_agent_tty(&mut session, &digest, 40, 12)
            .await
            .expect_err("unavailable CLI must refuse creation");
        assert!(error.contains("unsupported_capability"), "{label}: {error}");
        if label == "missing" {
            assert!(
                error.contains("\"failure_code\":\"cli_missing\""),
                "{label}: missing failure code: {error}"
            );
            assert!(
                error.contains("npm install -g agent-tty@0.5.0"),
                "{label}: missing install command: {error}"
            );
            assert!(
                error.contains("\"automatic_install\":false"),
                "{label}: install must not be automatic: {error}"
            );
            assert!(
                error.contains("\"requires_user_confirmation\":true"),
                "{label}: install must require user confirmation: {error}"
            );
        }
        assert!(
            !command_log(dir.path()).iter().any(|c| c == "create"),
            "{label}: create must not run"
        );
        session.close().await;
    }
    Ok(())
}

#[tokio::test]
async fn u2_deprecated_terminal_parameters_are_rejected_before_side_effects()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("commands.log");
    let cli = fake_wrapper(
        dir.path(),
        "normal",
        None,
        &[("FAKE_AGENT_TTY_LOG", log.to_str().unwrap())],
    );
    let mut session = start_with_cli(&cli, &[]).await;
    for request in [
        json!({"action": "plan", "mode": "clean", "terminal": "pty"}),
        json!({"action": "plan", "mode": "clean", "ui_backend": "pty"}),
        json!({"action": "plan", "mode": "clean", "ui_backend": "kitty"}),
        json!({
            "action": "create",
            "mode": "clean",
            "ui_backend": "persistent",
            "terminal": "kitty"
        }),
    ] {
        let error = session
            .call_response("debug_sandbox", request)
            .await
            .expect_err("deprecated parameter must fail");
        assert!(
            error.contains("deprecated_parameter") || error.contains("was removed"),
            "expected removal/deprecation error, got {error}"
        );
        assert!(
            error.contains("agent_tty"),
            "missing migration alternative in {error}"
        );
    }
    assert!(command_log(dir.path()).is_empty(), "no CLI call expected");
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn u2_version_change_between_plan_and_create_is_refused()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let version_file = dir.path().join("version.txt");
    std::fs::write(&version_file, "0.5.0")?;
    let log = dir.path().join("commands.log");
    let cli = fake_wrapper(
        dir.path(),
        "version-file",
        None,
        &[
            (
                "FAKE_AGENT_TTY_VERSION_FILE",
                version_file.to_str().unwrap(),
            ),
            ("FAKE_AGENT_TTY_LOG", log.to_str().unwrap()),
        ],
    );
    let mut session = start_with_cli(&cli, &[]).await;
    let plan = plan_agent_tty(&mut session, 40, 12).await;
    let digest = plan["data"]["plan"]["trust_digest"]
        .as_str()
        .unwrap()
        .to_string();
    std::fs::write(&version_file, "0.5.1")?;
    let error = create_agent_tty(&mut session, &digest, 40, 12)
        .await
        .expect_err("changed version must invalidate the digest");
    assert!(error.contains("confirmation_required"), "{error}");
    assert!(!command_log(dir.path()).iter().any(|c| c == "create"));
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn u3_lost_create_response_is_reconciled_only_inside_private_home()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("commands.log");
    let cli = fake_wrapper(
        dir.path(),
        "create-lost",
        Some("create_lost"),
        &[("FAKE_AGENT_TTY_LOG", log.to_str().unwrap())],
    );
    let mut session = start_with_cli(&cli, &[]).await;
    let plan = plan_agent_tty(&mut session, 40, 12).await;
    let digest = plan["data"]["plan"]["trust_digest"]
        .as_str()
        .unwrap()
        .to_string();
    let error = create_agent_tty(&mut session, &digest, 40, 12)
        .await
        .expect_err("lost create response must fail");
    assert!(error.contains("sandbox_start_failed"), "{error}");
    assert!(error.contains("agent_tty_create"), "{error}");
    assert!(error.contains("private home check"), "{error}");
    let commands = command_log(dir.path());
    assert_eq!(
        commands
            .iter()
            .filter(|command| *command == "create")
            .count(),
        1,
        "create must never be retried: {commands:?}"
    );
    assert!(
        commands.iter().any(|command| command == "destroy"),
        "reconciliation must destroy sessions recorded in the private home: {commands:?}"
    );
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn u4_fake_session_routes_input_observation_resize_and_recovery()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("commands.log");
    let cli = fake_wrapper(
        dir.path(),
        "spawn",
        Some("resize_drop"),
        &[
            ("FAKE_AGENT_TTY_LOG", log.to_str().unwrap()),
            ("FAKE_AGENT_TTY_SPAWN", "1"),
            ("FAKE_AGENT_TTY_SESSION", "FAKEACCEPT00000000000000000001"),
            ("FAKE_AGENT_TTY_CHILD_PID", "0"),
        ],
    );
    let mut session = start_with_cli(&cli, &[]).await;
    let plan = plan_agent_tty(&mut session, 40, 12).await;
    let digest = plan["data"]["plan"]["trust_digest"]
        .as_str()
        .unwrap()
        .to_string();
    let created = create_agent_tty(&mut session, &digest, 40, 12)
        .await
        .expect("fake agent_tty session");
    assert_eq!(created["data"]["status"], json!("ready"));
    let id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();
    let pid = created["data"]["pid"].as_u64().unwrap();
    assert!(pid > 0);

    let observed = session
        .call(
            "debug_sandbox",
            json!({"action": "observe_terminal", "experiment_id": id}),
        )
        .await?;
    assert_eq!(observed["data"]["source"], json!("agent_tty_snapshot"));
    assert_eq!(observed["data"]["sampled"], json!(true));
    assert_eq!(observed["data"]["continuous"], json!(false));
    assert_eq!(observed["data"]["size"]["cols"], json!(40));

    let written = session
        .call(
            "debug_sandbox",
            json!({
                "action": "input",
                "experiment_id": id,
                "keys": "iFAKE<Esc>"
            }),
        )
        .await?;
    assert_eq!(written["data"]["status"], json!("sent"));
    assert_eq!(written["data"]["accepted"], json!(true));
    let commands = command_log(dir.path());
    assert!(commands.iter().any(|command| command == "type"));
    assert!(commands.iter().any(|command| command == "send-keys"));

    // Explicit normal/insert actions are editor operations, not terminal keys.
    let editor = session
        .call_response(
            "debug_sandbox",
            json!({
                "action": "input",
                "experiment_id": id,
                "keys": "x",
                "key_mode": "normal"
            }),
        )
        .await
        .expect_err("normal editor operation must not be terminal input");
    assert!(
        editor.contains("editor_operation_not_terminal_input"),
        "{editor}"
    );

    // Resize with a deliberately dropped snapshot: evidence includes both
    // sides and visual assertions cannot pass.
    let resized = session
        .call(
            "debug_sandbox",
            json!({
                "action": "resize",
                "experiment_id": id,
                "cols": 50,
                "rows": 14
            }),
        )
        .await?;
    assert_eq!(resized["data"]["resized"], json!(true));
    assert_eq!(resized["data"]["visual_verified"], json!(false));
    assert!(resized["data"]["rpc_confirmation"].is_object());
    assert!(resized["data"]["visual_issue"]["error_type"] == json!("visual_evidence_incomplete"));
    let assertion = session
        .call(
            "debug_sandbox",
            json!({
                "action": "run",
                "experiment_id": id,
                "steps": [{"type": "screen_assert", "text": "FAKE"}]
            }),
        )
        .await?;
    assert_eq!(assertion["data"]["verdict"], json!("fail"));
    let step = &assertion["data"]["run"]["steps"][0];
    assert_eq!(
        step["result"]["error_type"],
        json!("visual_evidence_incomplete"),
        "{assertion}"
    );

    let recovered = session
        .call(
            "debug_sandbox",
            json!({
                "action": "recover",
                "experiment_id": id,
                "control_key": "escape"
            }),
        )
        .await?;
    assert_eq!(recovered["data"]["recovered"]["status"], json!("sent"));
    assert_eq!(recovered["data"]["auto_retry"], json!(false));

    let invalid = session
        .call_response(
            "debug_sandbox",
            json!({
                "action": "recover",
                "experiment_id": id,
                "control_key": "ctrl-z"
            }),
        )
        .await
        .expect_err("unsupported control key must be rejected");
    assert!(invalid.contains("invalid_control_key"), "{invalid}");

    let destroyed = session
        .call(
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": id}),
        )
        .await?;
    assert_eq!(destroyed["data"]["cleanup"]["process_reaped"], json!(true));
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn u5_fake_media_capture_export_and_read_are_session_scoped()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("commands.log");
    let cli = fake_wrapper(
        dir.path(),
        "media",
        None,
        &[
            ("FAKE_AGENT_TTY_LOG", log.to_str().unwrap()),
            ("FAKE_AGENT_TTY_SPAWN", "1"),
            ("FAKE_AGENT_TTY_SESSION", "FAKEMEDIA000000000000000000001"),
            ("FAKE_AGENT_TTY_CHILD_PID", "0"),
        ],
    );
    let mut session = start_with_cli(&cli, &[]).await;
    let plan = plan_agent_tty(&mut session, 40, 12).await;
    let digest = plan["data"]["plan"]["trust_digest"]
        .as_str()
        .unwrap()
        .to_string();
    let created = create_agent_tty(&mut session, &digest, 40, 12)
        .await
        .expect("fake media session");
    let id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();

    let captured = session
        .call(
            "debug_sandbox",
            json!({"action": "capture", "experiment_id": id}),
        )
        .await?;
    assert_eq!(captured["data"]["source"], json!("agent_tty_screenshot"));
    assert_eq!(captured["data"]["format"], json!("png"));
    assert_eq!(captured["data"]["visual_pass"], json!(true));
    let image_id = captured["data"]["image_id"].as_str().unwrap().to_string();
    let read = session
        .call_response(
            "debug_sandbox",
            json!({"action": "read_image", "image_id": image_id}),
        )
        .await?;
    let contents = read["result"]["content"].as_array().unwrap();
    assert!(contents.iter().any(|item| item["type"] == json!("image")));

    let exported = session
        .call(
            "debug_sandbox",
            json!({"action": "export_recording", "experiment_id": id}),
        )
        .await?;
    assert_eq!(exported["data"]["format"], json!("webm"));
    assert_eq!(exported["data"]["media_kind"], json!("webm_recording"));
    assert!(exported["data"]["expires_in_ms"].as_u64().unwrap() > 0);
    let artifact_id = exported["data"]["artifact_id"]
        .as_str()
        .unwrap()
        .to_string();
    let media = session
        .call_response(
            "debug_sandbox",
            json!({"action": "read_media", "artifact_id": artifact_id}),
        )
        .await?;
    let contents = media["result"]["content"].as_array().unwrap();
    assert!(
        contents
            .iter()
            .any(|item| item["type"] == json!("resource"))
    );

    // A second MCP session cannot read the first session's media reference.
    let mut other = start_with_cli(&cli, &[]).await;
    let denied = other
        .call_response(
            "debug_sandbox",
            json!({"action": "read_media", "artifact_id": artifact_id}),
        )
        .await
        .expect_err("cross-session media read must fail");
    assert!(
        denied.contains("image_not_found") || denied.contains("media"),
        "{denied}"
    );
    other.close().await;

    let destroyed = session
        .call(
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": id}),
        )
        .await?;
    assert_eq!(destroyed["data"]["cleanup"]["process_reaped"], json!(true));
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn u1_native_backend_never_launches_the_external_cli()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("commands.log");
    let cli = fake_wrapper(
        dir.path(),
        "should-not-run",
        Some("bad_json"),
        &[("FAKE_AGENT_TTY_LOG", log.to_str().unwrap())],
    );
    let mut session = start_with_cli(&cli, &[]).await;
    for backend in ["temporary", "persistent"] {
        let created = session
            .call(
                "debug_sandbox",
                json!({
                    "action": "create",
                    "mode": "clean",
                    "ui_backend": backend,
                    "cols": 30,
                    "rows": 8
                }),
            )
            .await?;
        let id = created["data"]["experiment_id"]
            .as_str()
            .unwrap()
            .to_string();
        let run = session
            .call(
                "debug_sandbox",
                json!({
                    "action": "run",
                    "experiment_id": id,
                    "steps": [
                        {"type": "lua", "code": "vim.api.nvim_buf_set_lines(0,0,-1,false,{'NATIVE-OK'}); return true"},
                        {"type": "screen"},
                        {"type": "screen_assert", "text": "NATIVE-OK"}
                    ]
                }),
            )
            .await?;
        assert_eq!(run["data"]["verdict"], json!("pass"), "{backend}: {run}");
        session
            .call(
                "debug_sandbox",
                json!({"action": "destroy", "experiment_id": id}),
            )
            .await?;
    }
    assert!(
        !log.exists(),
        "native backend invoked the external CLI: {:?}",
        command_log(dir.path())
    );
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn u1_real_agent_tty_backend_ae1_ae2_media_and_cleanup()
-> Result<(), Box<dyn std::error::Error>> {
    let Some(cli) = real_cli() else {
        eprintln!(
            "skipping real agent-tty test: set NVIM_PILOT_AGENT_TTY_BIN or install agent-tty 0.5.x"
        );
        return Ok(());
    };
    let mut session = start_with_cli(&cli, &[]).await;
    let strict = std::env::var("NVIM_PILOT_AGENT_TTY_STRICT").as_deref() == Ok("1");
    let plan = plan_agent_tty(&mut session, 40, 12).await;
    let plan_data = &plan["data"]["plan"];
    assert_eq!(plan_data["requires_confirmation"], json!(true), "{plan}");
    assert_eq!(
        plan_data["capabilities"]["availability"]["core"]["available"],
        json!(true),
        "{plan}"
    );
    assert_eq!(
        plan_data["capabilities"]["availability"]["text"]["available"],
        json!(true),
        "{plan}"
    );
    let digest = plan_data["trust_digest"].as_str().unwrap().to_string();
    let created = create_agent_tty(&mut session, &digest, 40, 12)
        .await
        .expect("real agent_tty create");
    let id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();
    let private_root = created["data"]["private_root"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(created["data"]["pid"].as_u64().unwrap() > 0);

    let observed = session
        .call(
            "debug_sandbox",
            json!({"action": "observe_terminal", "experiment_id": id}),
        )
        .await?;
    assert_eq!(observed["data"]["source"], json!("agent_tty_snapshot"));
    assert_eq!(observed["data"]["sampled"], json!(true));
    assert_eq!(observed["data"]["size"]["rows"], json!(12));

    // AE1 via the optional backend: input, semantic state, sampled snapshot.
    let first = session
        .call(
            "debug_sandbox",
            json!({"action": "run", "experiment_id": id, "steps": [
                {"type": "lua", "code": "vim.api.nvim_buf_set_lines(0,0,-1,false,{'TOP-LINE','second'}); return true"},
                {"type": "keys", "mode": "input", "keys": "G"},
                {"type": "screen_wait", "condition": "text_present", "text": "TOP-LINE", "timeout_ms": 3000},
                {"type": "screen_assert", "text": "TOP-LINE"},
                {"type": "assert", "lua": "vim.api.nvim_buf_get_lines(0,0,1,false)[1]", "op": "eq", "value": "TOP-LINE"}
            ]}),
        )
        .await?;
    assert_eq!(first["data"]["verdict"], json!("pass"), "{first}");

    // AE1: open the same floating fixture, wait for focus/content, close it
    // and verify the original window regains focus.
    let float_run = session
        .call(
            "debug_sandbox",
            json!({"action": "run", "experiment_id": id, "steps": [
                {"type": "lua", "code": "vim.g._pilot_orig_win = vim.api.nvim_get_current_win(); local b = vim.api.nvim_create_buf(false, true); vim.api.nvim_buf_set_lines(b, 0, -1, false, {'FLOAT-CONTENT'}); vim.g._pilot_float = vim.api.nvim_open_win(b, true, {relative='editor', row=2, col=2, width=20, height=2, style='minimal'}); return true"},
                {"type": "screen_wait", "condition": "text_present", "text": "FLOAT-CONTENT", "timeout_ms": 3000},
                {"type": "assert", "lua": "vim.api.nvim_get_current_win() == vim.g._pilot_float", "op": "eq", "value": true},
                {"type": "lua", "code": "vim.api.nvim_win_close(vim.g._pilot_float, true); return true"},
                {"type": "screen_wait", "condition": "text_absent", "text": "FLOAT-CONTENT", "timeout_ms": 3000},
                {"type": "assert", "lua": "vim.api.nvim_get_current_win() == vim.g._pilot_orig_win", "op": "eq", "value": true}
            ]}),
        )
        .await?;
    assert_eq!(float_run["data"]["verdict"], json!("pass"), "{float_run}");

    // RPC blocking: an independent recovery key still reaches the terminal
    // while a Lua step is blocking the Neovim RPC channel.
    let run_request = session
        .send_call(
            "debug_sandbox",
            json!({"action": "run", "experiment_id": id, "timeout_ms": 6000, "steps": [
                {"type": "lua", "code": "vim.wait(1500, function() return false end); return true"}
            ]}),
        )
        .await?;
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    let recover_request = session
        .send_call(
            "debug_sandbox",
            json!({"action": "recover", "experiment_id": id, "control_key": "escape"}),
        )
        .await?;
    let responses = session
        .read_responses(&[run_request, recover_request])
        .await?;
    let recovered = &responses[&recover_request];
    assert_eq!(
        recovered["result"]["structuredContent"]["data"]["recovered"]["status"],
        json!("sent"),
        "{recovered}"
    );
    let blocked_run = &responses[&run_request];
    assert_eq!(
        blocked_run["result"]["structuredContent"]["data"]["verdict"],
        json!("pass"),
        "{blocked_run}"
    );
    let after_recovery = session
        .call(
            "debug_sandbox",
            json!({"action": "run", "experiment_id": id, "steps": [
                {"type": "assert", "lua": "vim.api.nvim_buf_get_lines(0,0,1,false)[1]", "op": "eq", "value": "TOP-LINE"}
            ]}),
        )
        .await?;
    assert_eq!(
        after_recovery["data"]["verdict"],
        json!("pass"),
        "{after_recovery}"
    );

    // Resize regression: if the snapshot and RPC-confirmed screen differ,
    // both are reported and visual assertions cannot pass.
    let resize = session
        .call(
            "debug_sandbox",
            json!({
                "action": "resize",
                "experiment_id": id,
                "cols": 60,
                "rows": 16
            }),
        )
        .await?;
    assert!(resize["data"]["rpc_confirmation"].is_object(), "{resize}");
    assert!(resize["data"]["snapshot"].is_object(), "{resize}");
    if resize["data"]["visual_verified"] == json!(false) {
        let run = session
            .call(
                "debug_sandbox",
                json!({"action": "run", "experiment_id": id, "steps": [
                    {"type": "screen_assert", "text": "TOP-LINE"}
                ]}),
            )
            .await?;
        assert_eq!(run["data"]["verdict"], json!("fail"), "{run}");
        assert_eq!(
            run["data"]["run"]["steps"][0]["result"]["error_type"],
            json!("visual_evidence_incomplete"),
            "{run}"
        );
    }

    let recovered = session
        .call(
            "debug_sandbox",
            json!({"action": "recover", "experiment_id": id, "control_key": "tab"}),
        )
        .await?;
    assert_eq!(recovered["data"]["recovered"]["status"], json!("sent"));

    // Media when the probed environment provides the renderer/browser.
    let caps = plan_data["capabilities"]["availability"].clone();
    if strict {
        assert_eq!(
            caps["screenshot"]["available"],
            json!(true),
            "strict external CI requires screenshot capability: {plan}"
        );
        assert_eq!(
            caps["recording"]["available"],
            json!(true),
            "strict external CI requires recording capability: {plan}"
        );
    }
    if caps["screenshot"]["available"] == json!(true) {
        let captured = session
            .call(
                "debug_sandbox",
                json!({"action": "capture", "experiment_id": id}),
            )
            .await?;
        assert_eq!(captured["data"]["source"], json!("agent_tty_screenshot"));
        let image_id = captured["data"]["image_id"].as_str().unwrap().to_string();
        let image = session
            .call_response(
                "debug_sandbox",
                json!({"action": "read_image", "image_id": image_id}),
            )
            .await?;
        assert!(
            image["result"]["content"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["type"] == json!("image"))
        );
    } else {
        let refused = session
            .call_response(
                "debug_sandbox",
                json!({"action": "capture", "experiment_id": id}),
            )
            .await
            .expect_err("unavailable screenshot must fail");
        assert!(refused.contains("capability_unavailable"), "{refused}");
    }
    if caps["recording"]["available"] == json!(true) {
        let exported = session
            .call(
                "debug_sandbox",
                json!({"action": "export_recording", "experiment_id": id}),
            )
            .await?;
        assert_eq!(exported["data"]["format"], json!("webm"));
        let artifact = exported["data"]["artifact_id"]
            .as_str()
            .unwrap()
            .to_string();
        let media = session
            .call_response(
                "debug_sandbox",
                json!({"action": "read_media", "artifact_id": artifact}),
            )
            .await?;
        assert!(
            media["result"]["content"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["type"] == json!("resource"))
        );
    } else if strict {
        panic!("strict external CI requires recording capability: {plan}");
    }

    let destroyed = session
        .call(
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": id}),
        )
        .await?;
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
        !std::path::Path::new(&private_root).exists(),
        "private root was not removed: {private_root}"
    );
    let pid = created["data"]["pid"].as_u64().unwrap() as i32;
    #[cfg(unix)]
    {
        let alive = unsafe { libc::kill(pid, 0) } == 0;
        assert!(
            !alive,
            "Neovim pid {pid} still alive after verified destroy"
        );
    }
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn u3_ownership_record_and_unconfirmed_cleanup_report_residual()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("commands.log");
    let cli = fake_wrapper(
        dir.path(),
        "destroy-fail",
        Some("destroy_fail"),
        &[
            ("FAKE_AGENT_TTY_LOG", log.to_str().unwrap()),
            ("FAKE_AGENT_TTY_SPAWN", "1"),
            ("FAKE_AGENT_TTY_SESSION", "FAKELIFECYCLE000000000000000001"),
            ("FAKE_AGENT_TTY_CHILD_PID", "0"),
        ],
    );
    let mut session = start_with_cli(&cli, &[]).await;
    let plan = plan_agent_tty(&mut session, 40, 12).await;
    let digest = plan["data"]["plan"]["trust_digest"]
        .as_str()
        .unwrap()
        .to_string();
    let created = create_agent_tty(&mut session, &digest, 40, 12)
        .await
        .expect("fake lifecycle session");
    let id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();
    let private_root = PathBuf::from(created["data"]["private_root"].as_str().unwrap());
    let pid = created["data"]["pid"].as_u64().unwrap() as u32;
    let record_path = private_root.join(".nvim-pilot-ownership.json");
    let record: Value = serde_json::from_str(&std::fs::read_to_string(&record_path)?)?;
    assert_eq!(record["state"], json!("running"));
    assert_eq!(
        record["agent_tty_session_id"],
        json!("FAKELIFECYCLE000000000000000001")
    );
    assert!(
        record["agent_tty_home"]
            .as_str()
            .is_some_and(|path| path.ends_with("agent-tty-home")),
        "{record}"
    );

    let destroyed = session
        .call(
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": id}),
        )
        .await?;
    assert_eq!(destroyed["data"]["status"], json!("cleanup_failed"));
    assert_eq!(destroyed["data"]["cleanup"]["process_reaped"], json!(false));
    assert_eq!(
        destroyed["data"]["cleanup"]["directory_removed"],
        json!(false)
    );
    assert_eq!(destroyed["data"]["cleanup"]["residual_pid"], json!(pid));
    assert!(
        destroyed["data"]["cleanup"]["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|note| note.as_str().is_some_and(|text| text.contains("kept"))),
        "{destroyed}"
    );
    assert!(
        private_root.exists(),
        "unconfirmed cleanup must preserve private logs"
    );

    // Repeated destroy is idempotent and does not invoke another destroy.
    let repeated = session
        .call(
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": id}),
        )
        .await?;
    assert_eq!(repeated["data"]["status"], json!("cleanup_failed"));
    let destroy_calls = command_log(dir.path())
        .iter()
        .filter(|command| *command == "destroy")
        .count();
    assert_eq!(destroy_calls, 1);
    session.close().await;

    // Test cleanup: stop the leftover fake child and remove the preserved dir.
    let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
    let _ = std::fs::remove_dir_all(&private_root);
    Ok(())
}

#[tokio::test]
async fn u4_lost_input_ack_is_uncertain_and_recovery_does_not_replay_input()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("commands.log");
    let cli = fake_wrapper(
        dir.path(),
        "lose-input-once",
        None,
        &[
            ("FAKE_AGENT_TTY_LOG", log.to_str().unwrap()),
            ("FAKE_AGENT_TTY_SPAWN", "1"),
            ("FAKE_AGENT_TTY_SESSION", "FAKEINPUT000000000000000000001"),
            ("FAKE_AGENT_TTY_CHILD_PID", "0"),
            ("FAKE_AGENT_TTY_LOSE_INPUT_ONCE", "1"),
        ],
    );
    let mut session = start_with_cli(&cli, &[]).await;
    let plan = plan_agent_tty(&mut session, 40, 12).await;
    let digest = plan["data"]["plan"]["trust_digest"]
        .as_str()
        .unwrap()
        .to_string();
    let created = create_agent_tty(&mut session, &digest, 40, 12)
        .await
        .expect("fake input session");
    let id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();

    let lost = session
        .call_response(
            "debug_sandbox",
            json!({"action": "input", "experiment_id": id, "keys": "iABC<Esc>"}),
        )
        .await
        .expect_err("lost acknowledgement must be uncertain");
    assert!(lost.contains("input_outcome_unknown"), "{lost}");
    assert!(lost.contains("auto_retry\":false"), "{lost}");
    let commands = command_log(dir.path());
    assert_eq!(
        commands.iter().filter(|command| *command == "type").count(),
        1,
        "input must not be retried: {commands:?}"
    );
    assert!(
        !commands.iter().any(|command| command == "send-keys"),
        "remaining chunks of uncertain input must not be sent: {commands:?}"
    );

    let recovered = session
        .call(
            "debug_sandbox",
            json!({"action": "recover", "experiment_id": id, "control_key": "escape"}),
        )
        .await?;
    assert_eq!(recovered["data"]["recovered"]["status"], json!("sent"));
    let commands = command_log(dir.path());
    assert_eq!(
        commands.iter().filter(|command| *command == "type").count(),
        1
    );
    assert_eq!(
        commands
            .iter()
            .filter(|command| *command == "send-keys")
            .count(),
        1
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
async fn u4_sampled_screen_wait_assertions_and_stale_sequence()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let lines = dir.path().join("lines.txt");
    std::fs::write(&lines, "中文 😀 e\u{0301}\nSTATIC\n")?;
    let cli = fake_wrapper(
        dir.path(),
        "sampled-screen",
        None,
        &[
            ("FAKE_AGENT_TTY_SPAWN", "1"),
            ("FAKE_AGENT_TTY_SESSION", "FAKESCREEN0000000000000000001"),
            ("FAKE_AGENT_TTY_CHILD_PID", "0"),
            ("FAKE_AGENT_TTY_LINES_FILE", lines.to_str().unwrap()),
        ],
    );
    let mut session = start_with_cli(&cli, &[]).await;
    let plan = plan_agent_tty(&mut session, 20, 4).await;
    let digest = plan["data"]["plan"]["trust_digest"]
        .as_str()
        .unwrap()
        .to_string();
    let created = create_agent_tty(&mut session, &digest, 20, 4)
        .await
        .expect("fake screen session");
    let id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();

    let first = session
        .call(
            "debug_sandbox",
            json!({"action": "run", "experiment_id": id, "steps": [
                {"type": "screen"},
                {"type": "screen_assert", "text": "中文"},
                {"type": "screen_wait", "condition": "text_present", "text": "STATIC", "timeout_ms": 1000},
                {"type": "screen"},
                {"type": "screen_assert", "text": "😀"}
            ]}),
        )
        .await?;
    assert_eq!(first["data"]["verdict"], json!("pass"), "{first}");
    let screen_step = &first["data"]["run"]["steps"][0];
    assert_eq!(screen_step["result"]["source"], json!("agent_tty_snapshot"));
    assert_eq!(screen_step["result"]["sampled"], json!(true));
    assert_eq!(screen_step["result"]["visual_trusted"], json!(true));
    assert_eq!(screen_step["result"]["backend"], json!("agent_tty"));
    let wait_step = &first["data"]["run"]["steps"][2];
    assert_eq!(wait_step["result"]["matched"], json!(true));
    assert_eq!(wait_step["result"]["sampled"], json!(true));
    assert_eq!(
        wait_step["result"]["refresh_basis"],
        json!("demand_snapshot")
    );

    // Stable but wrong snapshot content cannot satisfy a text assertion.
    std::fs::write(&lines, "WRONG\n")?;
    let failed = session
        .call(
            "debug_sandbox",
            json!({"action": "run", "experiment_id": id, "steps": [
                {"type": "screen_assert", "text": "EXPECTED"}
            ]}),
        )
        .await?;
    assert_eq!(failed["data"]["verdict"], json!("fail"), "{failed}");
    assert_eq!(
        failed["data"]["run"]["steps"][0]["result"]["error_type"],
        json!("screen_assertion_failed"),
        "{failed}"
    );

    // A bounded wait reports timeout with sampled evidence.
    let timeout = session
        .call(
            "debug_sandbox",
            json!({"action": "run", "experiment_id": id, "steps": [
                {"type": "screen_wait", "condition": "text_present", "text": "NEVER", "timeout_ms": 120}
            ]}),
        )
        .await?;
    assert_eq!(timeout["data"]["verdict"], json!("invalid"), "{timeout}");
    let timed_step = &timeout["data"]["run"]["steps"][0];
    assert_eq!(timed_step["status"], json!("timeout"));
    assert_eq!(timed_step["result"]["error_type"], json!("wait_timeout"));
    assert_eq!(timed_step["result"]["source"], json!("agent_tty_snapshot"));

    // Sampled screen resource reads work on demand; continuous subscription
    // is refused explicitly without pretending it exists.
    let resource = session
        .request(
            "resources/read",
            json!({"uri": format!("nvim://sandbox/{id}/screen")}),
        )
        .await?;
    let text = resource["contents"][0]["text"].as_str().unwrap();
    let payload: Value = serde_json::from_str(text)?;
    assert_eq!(payload["backend"], json!("agent_tty"));
    assert_eq!(payload["sampled"], json!(true));
    assert_eq!(payload["continuous"], json!(false));
    assert_eq!(payload["visual_trusted"], json!(true));
    let subscription = session
        .request(
            "resources/subscribe",
            json!({"uri": format!("nvim://sandbox/{id}/screen")}),
        )
        .await
        .expect_err("continuous subscription must be refused");
    assert!(
        subscription.contains("unsupported_capability"),
        "{subscription}"
    );
    assert!(subscription.contains("continuous_screen"), "{subscription}");
    session
        .call(
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": id}),
        )
        .await?;
    session.close().await;

    // Stale snapshot sequences are rejected.
    let stale_cli = fake_wrapper(
        dir.path(),
        "stale",
        Some("snapshot_stale"),
        &[
            ("FAKE_AGENT_TTY_SPAWN", "1"),
            ("FAKE_AGENT_TTY_SESSION", "FAKESTALE00000000000000000001"),
            ("FAKE_AGENT_TTY_CHILD_PID", "0"),
        ],
    );
    let mut stale_session = start_with_cli(&stale_cli, &[]).await;
    let plan = plan_agent_tty(&mut stale_session, 20, 4).await;
    let digest = plan["data"]["plan"]["trust_digest"]
        .as_str()
        .unwrap()
        .to_string();
    let created = create_agent_tty(&mut stale_session, &digest, 20, 4)
        .await
        .expect("fake stale session");
    let stale_id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();
    let first = stale_session
        .call(
            "debug_sandbox",
            json!({"action": "observe_terminal", "experiment_id": stale_id}),
        )
        .await?;
    assert_eq!(first["data"]["captured_at_seq"], json!(100));
    let error = stale_session
        .call_response(
            "debug_sandbox",
            json!({"action": "observe_terminal", "experiment_id": stale_id}),
        )
        .await
        .expect_err("stale sequence must be refused");
    assert!(error.contains("stale_snapshot_sequence"), "{error}");
    stale_session
        .call(
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": stale_id}),
        )
        .await?;
    stale_session.close().await;
    Ok(())
}

#[tokio::test]
async fn u5_media_failures_are_rejected_and_failure_capture_preserves_assertions()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let cases = [
        ("corrupt_png", "capture", "media_invalid"),
        ("symlink_artifact", "capture", "media_invalid"),
        ("media_missing", "capture", "media_missing"),
        ("corrupt_webm", "export_recording", "media_invalid"),
        ("truncated_webm", "export_recording", "media_invalid"),
    ];
    for (index, (mode, action, expected)) in cases.into_iter().enumerate() {
        let session_env = format!("FAKEMEDIAERR{index:021}");
        let cli = fake_wrapper(
            dir.path(),
            mode,
            Some(mode),
            &[
                ("FAKE_AGENT_TTY_SPAWN", "1"),
                ("FAKE_AGENT_TTY_SESSION", &session_env),
                ("FAKE_AGENT_TTY_CHILD_PID", "0"),
            ],
        );
        let mut session = start_with_cli(&cli, &[]).await;
        let plan = plan_agent_tty(&mut session, 40, 12).await;
        let digest = plan["data"]["plan"]["trust_digest"]
            .as_str()
            .unwrap()
            .to_string();
        let created = create_agent_tty(&mut session, &digest, 40, 12)
            .await
            .expect("fake media error session");
        let id = created["data"]["experiment_id"]
            .as_str()
            .unwrap()
            .to_string();
        let error = session
            .call_response(
                "debug_sandbox",
                json!({"action": action, "experiment_id": id}),
            )
            .await
            .expect_err("invalid media must be rejected");
        assert!(
            error.contains(expected),
            "{mode}: expected {expected} in {error}"
        );
        session
            .call(
                "debug_sandbox",
                json!({"action": "destroy", "experiment_id": id}),
            )
            .await?;
        session.close().await;
    }

    // Failure-attached capture error leaves the original assertion result.
    let lines = dir.path().join("wrong-lines.txt");
    std::fs::write(&lines, "WRONG\n")?;
    let cli = fake_wrapper(
        dir.path(),
        "corrupt-failure-capture",
        Some("corrupt_png"),
        &[
            ("FAKE_AGENT_TTY_SPAWN", "1"),
            ("FAKE_AGENT_TTY_SESSION", "FAKEFAILCAP0000000000000000001"),
            ("FAKE_AGENT_TTY_CHILD_PID", "0"),
            ("FAKE_AGENT_TTY_LINES_FILE", lines.to_str().unwrap()),
        ],
    );
    let mut session = start_with_cli(&cli, &[]).await;
    let plan = plan_agent_tty(&mut session, 20, 4).await;
    let digest = plan["data"]["plan"]["trust_digest"]
        .as_str()
        .unwrap()
        .to_string();
    let created = create_agent_tty(&mut session, &digest, 20, 4)
        .await
        .expect("failure capture session");
    let id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();
    let run = session
        .call(
            "debug_sandbox",
            json!({
                "action": "run",
                "experiment_id": id,
                "capture_on_failure": true,
                "steps": [{"type": "screen_assert", "text": "EXPECTED"}]
            }),
        )
        .await?;
    assert_eq!(run["data"]["verdict"], json!("fail"), "{run}");
    let step = &run["data"]["run"]["steps"][0];
    assert_eq!(
        step["result"]["error_type"],
        json!("screen_assertion_failed")
    );
    assert_eq!(step["status"], json!("failed"));
    assert!(
        run["data"]["evidence_gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|gap| gap["error_type"] == json!("evidence_gap")
                && gap["original_result_preserved"] == json!(true)),
        "{run}"
    );
    assert!(
        run["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning
                .as_str()
                .is_some_and(|text| text.contains("original assertion result is preserved"))),
        "{run}"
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
async fn u4_uncertain_state_requires_observation_and_missing_seq_is_uncertain()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let cli = fake_wrapper(
        dir.path(),
        "lose-input-uncertain",
        None,
        &[
            ("FAKE_AGENT_TTY_SPAWN", "1"),
            ("FAKE_AGENT_TTY_SESSION", "FAKEUNCERTAIN00000000000000001"),
            ("FAKE_AGENT_TTY_CHILD_PID", "0"),
            ("FAKE_AGENT_TTY_LOSE_INPUT_ONCE", "1"),
        ],
    );
    let mut session = start_with_cli(&cli, &[]).await;
    let plan = plan_agent_tty(&mut session, 40, 12).await;
    let digest = plan["data"]["plan"]["trust_digest"]
        .as_str()
        .unwrap()
        .to_string();
    let created = create_agent_tty(&mut session, &digest, 40, 12).await?;
    let id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();
    let lost = session
        .call_response(
            "debug_sandbox",
            json!({"action": "input", "experiment_id": id, "keys": "iABC<Esc>"}),
        )
        .await
        .expect_err("lost ack must be uncertain");
    assert!(lost.contains("input_outcome_unknown"), "{lost}");
    // Ordinary input is refused until an explicit observation reconciles it.
    let blocked = session
        .call_response(
            "debug_sandbox",
            json!({"action": "input", "experiment_id": id, "keys": "iXYZ<Esc>"}),
        )
        .await
        .expect_err("input must be refused while uncertain");
    assert!(blocked.contains("session_uncertain"), "{blocked}");
    let observed = session
        .call(
            "debug_sandbox",
            json!({"action": "observe_terminal", "experiment_id": id}),
        )
        .await?;
    assert_eq!(
        observed["data"]["session_state"],
        json!("ready"),
        "{observed}"
    );
    let sent = session
        .call(
            "debug_sandbox",
            json!({"action": "input", "experiment_id": id, "keys": "iXYZ<Esc>"}),
        )
        .await?;
    assert_eq!(sent["data"]["status"], json!("sent"), "{sent}");
    session
        .call(
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": id}),
        )
        .await?;
    session.close().await;

    // A successful response without a sequence number is still uncertain and
    // is not retried.
    let noseq_log = dir.path().join("noseq.log");
    let no_seq_cli = fake_wrapper(
        dir.path(),
        "no-seq",
        Some("input_no_seq"),
        &[
            ("FAKE_AGENT_TTY_LOG", noseq_log.to_str().unwrap()),
            ("FAKE_AGENT_TTY_SPAWN", "1"),
            ("FAKE_AGENT_TTY_SESSION", "FAKENOSEQ000000000000000000001"),
            ("FAKE_AGENT_TTY_CHILD_PID", "0"),
        ],
    );
    let mut no_seq = start_with_cli(&no_seq_cli, &[]).await;
    let plan = plan_agent_tty(&mut no_seq, 40, 12).await;
    let digest = plan["data"]["plan"]["trust_digest"]
        .as_str()
        .unwrap()
        .to_string();
    let created = create_agent_tty(&mut no_seq, &digest, 40, 12).await?;
    let id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();
    let missing = no_seq
        .call_response(
            "debug_sandbox",
            json!({"action": "input", "experiment_id": id, "keys": "iABC"}),
        )
        .await
        .expect_err("missing seq must be uncertain");
    assert!(missing.contains("input_outcome_unknown"), "{missing}");
    let noseq_commands: Vec<String> = std::fs::read_to_string(&noseq_log)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|value| {
            value
                .get("command")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    assert_eq!(
        noseq_commands
            .iter()
            .filter(|command| *command == "type")
            .count(),
        1,
        "missing sequence input must not be retried: {noseq_commands:?}"
    );
    no_seq
        .call(
            "debug_sandbox",
            json!({"action": "destroy", "experiment_id": id}),
        )
        .await?;
    no_seq.close().await;
    Ok(())
}

#[tokio::test]
async fn u4_resize_while_operation_lock_is_busy_keeps_visual_assertions_failed()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let cli = fake_wrapper(
        dir.path(),
        "resize-busy",
        None,
        &[
            ("FAKE_AGENT_TTY_SPAWN", "1"),
            ("FAKE_AGENT_TTY_SESSION", "FAKEBUSY0000000000000000000001"),
            ("FAKE_AGENT_TTY_CHILD_PID", "0"),
        ],
    );
    let mut session = start_with_cli(&cli, &[]).await;
    let plan = plan_agent_tty(&mut session, 40, 12).await;
    let digest = plan["data"]["plan"]["trust_digest"]
        .as_str()
        .unwrap()
        .to_string();
    let created = create_agent_tty(&mut session, &digest, 40, 12).await?;
    let id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();
    let run_request = session
        .send_call(
            "debug_sandbox",
            json!({"action": "run", "experiment_id": id, "timeout_ms": 5000, "steps": [
                {"type": "lua", "code": "vim.wait(900, function() return false end); return true"}
            ]}),
        )
        .await?;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let resize_request = session
        .send_call(
            "debug_sandbox",
            json!({"action": "resize", "experiment_id": id, "cols": 50, "rows": 14}),
        )
        .await?;
    let responses = session
        .read_responses(&[run_request, resize_request])
        .await?;
    let resized = &responses[&resize_request]["result"]["structuredContent"]["data"];
    assert_eq!(resized["visual_verified"], json!(false), "{resized}");
    assert_eq!(
        resized["visual_issue"]["error_type"],
        json!("visual_evidence_incomplete"),
        "{resized}"
    );
    assert_eq!(
        resized["visual_verification"]["busy"],
        json!(true),
        "{resized}"
    );
    let assertion = session
        .call(
            "debug_sandbox",
            json!({"action": "run", "experiment_id": id, "steps": [
                {"type": "screen_assert", "text": "anything"}
            ]}),
        )
        .await?;
    assert_eq!(assertion["data"]["verdict"], json!("fail"), "{assertion}");
    assert_eq!(
        assertion["data"]["run"]["steps"][0]["result"]["error_type"],
        json!("visual_evidence_incomplete"),
        "{assertion}"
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
async fn u4_external_backend_verified_close_once_and_destroy_refuses_unknown()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("commands.log");
    let log_text = log.display().to_string();
    let cli = fake_wrapper(
        dir.path(),
        "close-once-wrapper",
        None,
        &[
            ("FAKE_AGENT_TTY_LOG", log_text.as_str()),
            ("FAKE_AGENT_TTY_SPAWN", "1"),
            ("FAKE_AGENT_TTY_SESSION", "FAKEACCEPT00000000000000000001"),
            ("FAKE_AGENT_TTY_CHILD_PID", "0"),
        ],
    );
    let mut session = start_with_cli(&cli, &[]).await;

    let plan = plan_agent_tty(&mut session, 80, 24).await;
    let digest = plan["data"]["plan"]["trust_digest"]
        .as_str()
        .expect("trust digest")
        .to_string();
    let created = create_agent_tty(&mut session, &digest, 80, 24)
        .await
        .map_err(|e| format!("create failed: {e}"))?;
    let id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();

    let before_log = command_log(dir.path()).len();
    let destroyed = session
        .call(
            "debug_sandbox",
            json!({ "action": "destroy", "experiment_id": id }),
        )
        .await?;
    assert_eq!(destroyed["data"]["status"], json!("closed"), "{destroyed}");
    assert_eq!(
        destroyed["data"]["cleanup"]["process_reaped"],
        json!(true),
        "{destroyed}"
    );
    let close_cmds: Vec<String> = command_log(dir.path())[before_log..]
        .iter()
        .filter(|c| *c == "destroy")
        .cloned()
        .collect();
    assert_eq!(
        close_cmds.len(),
        1,
        "external session destroy must be called once: {close_cmds:?}"
    );

    let listed = session
        .call("debug_sandbox", json!({ "action": "list" }))
        .await?;
    assert!(
        listed["data"]["experiments"].as_array().unwrap().is_empty(),
        "{listed}"
    );
    let second = session
        .call_raw(
            "debug_sandbox",
            json!({ "action": "destroy", "experiment_id": id }),
        )
        .await;
    assert!(
        second.is_err(),
        "second destroy on removed record must fail cleanly: {second:?}"
    );
    let after_second: Vec<String> = command_log(dir.path())
        .into_iter()
        .skip(before_log + close_cmds.len())
        .filter(|c| c == "destroy")
        .collect();
    assert!(
        after_second.is_empty(),
        "second destroy must not re-close external session"
    );

    session.close().await;
    Ok(())
}
