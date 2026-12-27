//! Independent stdio lifecycle tests for debug sandboxes: process trees,
//! directory ownership and failure cleanup are observed from outside the
//! server process, in an isolated TMPDIR.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use common::McpSession;
use serde_json::{Value, json};

fn manifest_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixture(name: &str) -> String {
    manifest_root()
        .join("src/testdata/debug")
        .join(name)
        .display()
        .to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ProcInfo {
    pid: u32,
    ppid: u32,
    start: String,
    command: String,
}

fn process_snapshot(token: &str) -> Result<Vec<ProcInfo>, Box<dyn std::error::Error>> {
    let output = std::process::Command::new("ps")
        .args(["-axo", "pid=,ppid=,lstart=,command="])
        .output()?;
    if !output.status.success() {
        return Err(format!("ps failed: {}", String::from_utf8_lossy(&output.stderr)).into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut found = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.contains(token) {
            continue;
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.len() < 8 {
            continue;
        }
        let pid = tokens[0].parse::<u32>()?;
        let ppid = tokens[1].parse::<u32>()?;
        let start = tokens[2..7].join(" ");
        let command = tokens[7..].join(" ");
        found.push(ProcInfo {
            pid,
            ppid,
            start,
            command,
        });
    }
    found.sort_by_key(|process| process.pid);
    Ok(found)
}

fn process_table_by_pid(token: &str) -> Result<BTreeMap<u32, String>, Box<dyn std::error::Error>> {
    Ok(process_snapshot(token)?
        .into_iter()
        .map(|process| (process.pid, process.start))
        .collect())
}

fn collect_sandbox_dirs(
    dir: &Path,
    root: &Path,
    out: &mut BTreeSet<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        let metadata = std::fs::symlink_metadata(&path)?;
        if metadata.is_dir() {
            if name.starts_with("nvim-pilot-dbg-") && !name.starts_with("nvim-pilot-dbg-test-") {
                out.insert(
                    path.strip_prefix(root)
                        .unwrap_or(&path)
                        .display()
                        .to_string(),
                );
            }
            collect_sandbox_dirs(&path, root, out)?;
        }
    }
    Ok(())
}

fn sandbox_dirs(root: &Path) -> Result<BTreeSet<String>, Box<dyn std::error::Error>> {
    let mut dirs = BTreeSet::new();
    collect_sandbox_dirs(root, root, &mut dirs)?;
    Ok(dirs)
}

fn process_exists(pid: u32) -> bool {
    let status = std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status();
    matches!(status, Ok(status) if status.success())
}

fn tool_payload(value: &Value) -> Value {
    let text = value
        .pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .unwrap_or("");
    serde_json::from_str(text).unwrap_or(Value::Null)
}

async fn raw_call(
    session: &mut McpSession,
    name: &str,
    arguments: Value,
) -> Result<Value, Box<dyn std::error::Error>> {
    let id = session
        .send_call(name, arguments)
        .await
        .map_err(std::io::Error::other)?;
    let mut responses = session
        .read_responses(&[id])
        .await
        .map_err(std::io::Error::other)?;
    let value = responses
        .remove(&id)
        .ok_or_else(|| std::io::Error::other("missing response"))?;
    if let Some(error) = value.get("error") {
        return Err(Box::new(std::io::Error::other(error.to_string())));
    }
    Ok(tool_payload(&value))
}

async fn expect_tool_error(
    session: &mut McpSession,
    name: &str,
    arguments: Value,
) -> Result<Value, Box<dyn std::error::Error>> {
    let id = session
        .send_call(name, arguments)
        .await
        .map_err(std::io::Error::other)?;
    let mut responses = session
        .read_responses(&[id])
        .await
        .map_err(std::io::Error::other)?;
    let value = responses
        .remove(&id)
        .ok_or_else(|| std::io::Error::other("missing response"))?;
    match value.get("error") {
        Some(error) => Ok(error.get("data").cloned().unwrap_or(Value::Null)),
        None => Err(format!("expected a tool error, got {value}").into()),
    }
}

async fn plan_and_digest(
    session: &mut McpSession,
    arguments: Value,
) -> Result<String, Box<dyn std::error::Error>> {
    let mut plan_args = arguments;
    plan_args["action"] = json!("plan");
    let plan = raw_call(session, "debug_sandbox", plan_args).await?;
    plan["data"]["plan"]["trust_digest"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "plan missing trust_digest".into())
}

#[tokio::test]
async fn confirmation_refusals_do_not_change_process_or_directory_baseline()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = tempfile::tempdir()?;
    let token = isolated
        .path()
        .to_string_lossy()
        .trim_end_matches('/')
        .to_string();
    let temp_env = [("TMPDIR", token.as_str())];

    // An unrelated user Neovim instance that must survive every refusal and
    // the server disconnect.
    let user_sock = isolated.path().join("user-nvim.sock");
    let mut user_nvim = tokio::process::Command::new("nvim")
        .args(["--headless", "-n", "-i", "NONE", "--clean", "--listen"])
        .arg(&user_sock)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let user_pid = user_nvim.id().expect("user nvim pid");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !user_sock.exists() {
        if Instant::now() >= deadline {
            return Err("user nvim did not listen".into());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let before_server = process_table_by_pid(&token)?;
    assert!(before_server.contains_key(&user_pid));

    let mut session =
        McpSession::start_with_options(&["--connect", "auto"], &temp_env, Some(isolated.path()))
            .await?;
    let after_connect = process_table_by_pid(&token)?;
    assert_eq!(
        after_connect, before_server,
        "auto-connect without project instances must not spawn Neovim"
    );
    assert!(sandbox_dirs(isolated.path())?.is_empty());

    let config = fixture("replay/init.lua");
    let plugin_a = fixture("plugins/bisect/plugin-a");
    let plugin_b = fixture("plugins/bisect/plugin-b");
    let plan_args = json!({
        "mode": "custom",
        "config_path": config,
        "plugin_dirs": [plugin_a, plugin_b]
    });
    let digest = plan_and_digest(&mut session, plan_args.clone()).await?;
    assert_eq!(
        process_table_by_pid(&token)?,
        before_server,
        "plan must not spawn processes"
    );
    assert!(sandbox_dirs(isolated.path())?.is_empty());

    // One existing experiment represents the concurrent group.
    let existing = raw_call(
        &mut session,
        "debug_sandbox",
        json!({ "action": "create", "mode": "minimal" }),
    )
    .await?;
    let existing_id = existing["data"]["experiment_id"]
        .as_str()
        .expect("experiment id")
        .to_string();
    let existing_pid = existing["data"]["pid"].as_u64().expect("pid") as u32;
    let existing_root = existing["data"]["private_root"]
        .as_str()
        .expect("private_root")
        .to_string();
    let dirs_with_existing = sandbox_dirs(isolated.path())?;
    assert_eq!(dirs_with_existing.len(), 1, "{dirs_with_existing:?}");
    let procs_with_existing = process_table_by_pid(&token)?;
    assert!(procs_with_existing.contains_key(&existing_pid));
    assert!(procs_with_existing.contains_key(&user_pid));

    let refusals = vec![
        json!({
            "action": "create", "mode": "custom", "config_path": config,
            "plugin_dirs": [plugin_a, plugin_b], "ttl_ms": 1000,
            "confirm_trusted": true, "trust_digest": digest
        }),
        json!({
            "action": "create", "mode": "custom", "config_path": config,
            "plugin_dirs": [plugin_a, plugin_b], "startup_timeout_ms": 1000,
            "confirm_trusted": true, "trust_digest": digest
        }),
        json!({
            "action": "create", "mode": "custom", "config_path": config,
            "plugin_dirs": [plugin_b, plugin_a],
            "confirm_trusted": true, "trust_digest": digest
        }),
        json!({
            "action": "create", "mode": "custom", "config_path": config,
            "plugin_dirs": [plugin_a, plugin_b],
            "confirm_trusted": true, "trust_digest": "stale-digest"
        }),
    ];
    // Sequential and parallel retries both stay on the rejection path.
    for arguments in &refusals {
        let data = expect_tool_error(&mut session, "debug_sandbox", arguments.clone()).await?;
        assert_eq!(data["error_type"], json!("confirmation_required"), "{data}");
        assert!(data["plan"]["trust_digest"].is_string(), "{data}");
    }
    let mut ids = Vec::new();
    for arguments in &refusals {
        ids.push(
            session
                .send_call("debug_sandbox", arguments.clone())
                .await?,
        );
    }
    let responses = session.read_responses(&ids).await?;
    for id in &ids {
        let value = responses.get(id).expect("parallel response");
        let error = value
            .get("error")
            .expect("parallel refusal must be an error");
        assert_eq!(
            error["data"]["error_type"],
            json!("confirmation_required"),
            "{value}"
        );
    }

    assert_eq!(
        sandbox_dirs(isolated.path())?,
        dirs_with_existing,
        "refusals changed the directory set"
    );
    assert_eq!(
        process_table_by_pid(&token)?,
        procs_with_existing,
        "refusals changed the process tree or start identities"
    );
    assert!(process_exists(existing_pid));
    assert!(Path::new(&existing_root).is_dir());
    let listed = raw_call(&mut session, "debug_sandbox", json!({ "action": "list" })).await?;
    let experiments = listed["data"]["experiments"]
        .as_array()
        .expect("experiments array");
    assert_eq!(experiments.len(), 1, "{listed}");
    assert_eq!(experiments[0]["experiment_id"], json!(existing_id));

    // Reconfirming the changed plan creates and destroys exactly one new
    // sandbox without disturbing the existing experiment or user Neovim.
    let changed_args = json!({
        "mode": "custom",
        "config_path": config,
        "plugin_dirs": [plugin_b, plugin_a],
        "ttl_ms": 1000,
        "startup_timeout_ms": 1000
    });
    let changed_digest = plan_and_digest(&mut session, changed_args.clone()).await?;
    let mut create_args = changed_args;
    create_args["action"] = json!("create");
    create_args["confirm_trusted"] = json!(true);
    create_args["trust_digest"] = json!(changed_digest);
    let created = raw_call(&mut session, "debug_sandbox", create_args).await?;
    let created_id = created["data"]["experiment_id"]
        .as_str()
        .expect("created id")
        .to_string();
    let created_pid = created["data"]["pid"].as_u64().expect("created pid") as u32;
    assert_ne!(created_pid, existing_pid);
    let destroyed = raw_call(
        &mut session,
        "debug_sandbox",
        json!({ "action": "destroy", "experiment_id": created_id }),
    )
    .await?;
    assert_eq!(destroyed["data"]["status"], json!("closed"), "{destroyed}");
    assert_eq!(destroyed["data"]["cleanup"]["process_reaped"], json!(true));
    assert_eq!(
        destroyed["data"]["cleanup"]["directory_removed"],
        json!(true)
    );
    assert!(!process_exists(created_pid));
    assert_eq!(sandbox_dirs(isolated.path())?, dirs_with_existing);
    assert!(process_exists(existing_pid));
    assert!(process_exists(user_pid));

    // Normal EOF disconnects the server; it must release all session sandboxes
    // without touching the user Neovim instance.
    let status = session.close_stdin_and_wait().await?;
    assert!(status.success(), "server status: {status:?}");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if !process_exists(existing_pid) && sandbox_dirs(isolated.path())?.is_empty() {
            break;
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "EOF left sandbox process {existing_pid} or dirs {:?}",
                sandbox_dirs(isolated.path())?
            )
            .into());
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        process_exists(user_pid),
        "user Neovim must survive disconnect"
    );
    let after_disconnect = process_table_by_pid(&token)?;
    assert!(after_disconnect.contains_key(&user_pid));
    assert_eq!(after_disconnect.len(), 1, "{after_disconnect:?}");

    user_nvim.start_kill()?;
    let _ = user_nvim.wait().await;
    Ok(())
}

#[tokio::test]
async fn lost_create_response_and_startup_failures_leave_no_residue()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = tempfile::tempdir()?;
    let token = isolated
        .path()
        .to_string_lossy()
        .trim_end_matches('/')
        .to_string();
    let temp_env = [("TMPDIR", token.as_str())];

    let mut session =
        McpSession::start_with_options(&["--connect", "manual"], &temp_env, None).await?;
    let baseline = sandbox_dirs(isolated.path())?;
    assert!(baseline.is_empty());

    // Spawn-time exit and handshake timeout failures report cleanup and leave
    // the process/directory baseline unchanged.
    let quit = isolated.path().join("quit-init");
    std::fs::create_dir_all(&quit)?;
    std::fs::write(quit.join("init.lua"), "vim.cmd('cquit 1')")?;
    let quit_args = json!({
        "mode": "user_config", "config_path": quit, "confirm_trusted": true
    });
    let quit_digest = plan_and_digest(&mut session, quit_args.clone()).await?;
    let mut quit_create = quit_args;
    quit_create["action"] = json!("create");
    quit_create["trust_digest"] = json!(quit_digest);
    let failed = expect_tool_error(&mut session, "debug_sandbox", quit_create).await?;
    assert_eq!(
        failed["error_type"],
        json!("sandbox_start_failed"),
        "{failed}"
    );
    assert_eq!(failed["cleanup"]["process_reaped"], json!(true), "{failed}");
    assert_eq!(
        failed["cleanup"]["directory_removed"],
        json!(true),
        "{failed}"
    );
    assert_eq!(failed["residual_pid"], Value::Null, "{failed}");
    assert!(sandbox_dirs(isolated.path())?.is_empty());
    assert!(process_table_by_pid(&token)?.is_empty());

    let hang = isolated.path().join("hang-init");
    std::fs::create_dir_all(&hang)?;
    std::fs::write(
        hang.join("init.lua"),
        "local t = vim.uv.hrtime() while vim.uv.hrtime() - t < 60e9 do end",
    )?;
    let hang_args = json!({
        "mode": "user_config", "config_path": hang,
        "confirm_trusted": true, "startup_timeout_ms": 700
    });
    let hang_digest = plan_and_digest(&mut session, hang_args.clone()).await?;
    let mut hang_create = hang_args;
    hang_create["action"] = json!("create");
    hang_create["trust_digest"] = json!(hang_digest);
    let timed_out = expect_tool_error(&mut session, "debug_sandbox", hang_create).await?;
    assert_eq!(
        timed_out["error_type"],
        json!("sandbox_start_failed"),
        "{timed_out}"
    );
    assert_eq!(timed_out["stage"], json!("handshake"), "{timed_out}");
    assert_eq!(
        timed_out["cleanup"]["process_reaped"],
        json!(true),
        "{timed_out}"
    );
    assert_eq!(
        timed_out["cleanup"]["directory_removed"],
        json!(true),
        "{timed_out}"
    );
    assert_eq!(timed_out["residual_pid"], Value::Null, "{timed_out}");
    assert!(sandbox_dirs(isolated.path())?.is_empty());
    assert!(process_table_by_pid(&token)?.is_empty());

    // Simulate a lost create response: complete create, discard its success
    // payload as if the response never reached the client, then recover the
    // experiment from the same session's list result and destroy it.
    let create_id = session
        .send_call(
            "debug_sandbox",
            json!({ "action": "create", "mode": "minimal" }),
        )
        .await?;
    let mut responses = session.read_responses(&[create_id]).await?;
    let create_value = responses.remove(&create_id).expect("create response");
    assert!(create_value.get("result").is_some(), "{create_value}");
    let _ = tool_payload(&create_value);
    let list = raw_call(&mut session, "debug_sandbox", json!({ "action": "list" })).await?;
    let experiments = list["data"]["experiments"].as_array().expect("experiments");
    let recovered = experiments
        .iter()
        .find(|experiment| experiment["status"] == json!("ready"))
        .expect("registered experiment visible in same session");
    let recovered_id = recovered["experiment_id"]
        .as_str()
        .expect("recovered id")
        .to_string();
    let destroyed = raw_call(
        &mut session,
        "debug_sandbox",
        json!({ "action": "destroy", "experiment_id": recovered_id }),
    )
    .await?;
    assert_eq!(destroyed["data"]["status"], json!("closed"), "{destroyed}");
    assert!(sandbox_dirs(isolated.path())?.is_empty());
    assert!(process_table_by_pid(&token)?.is_empty());

    let status = session.close_stdin_and_wait().await?;
    assert!(status.success(), "server status: {status:?}");
    Ok(())
}

fn write_ownership_record(
    dir: &Path,
    id: &str,
    state: &str,
    service: (u32, &str),
    child: Option<(u32, &str)>,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    let mut record = json!({
        "format_version": 1,
        "sandbox_id": id,
        "session_id": "old-session",
        "created_at": "2026-12-18T00:00:00.000Z",
        "state": state,
        "service": { "pid": service.0, "start": service.1 },
    });
    if let Some((pid, start)) = child {
        record["child"] = json!({ "pid": pid, "start": start });
    }
    std::fs::write(
        dir.join(".nvim-pilot-ownership.json"),
        serde_json::to_string_pretty(&record)?,
    )?;
    Ok(())
}

type TreeEntry = (String, u64, u128);

fn tree_state(root: &Path) -> Result<Vec<TreeEntry>, Box<dyn std::error::Error>> {
    fn walk(
        dir: &Path,
        base: &Path,
        out: &mut Vec<TreeEntry>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<_, _>>()?;
        entries.sort();
        for path in entries {
            let meta = std::fs::symlink_metadata(&path)?;
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|duration| duration.as_nanos())
                .unwrap_or_default();
            out.push((
                path.strip_prefix(base)
                    .unwrap_or(&path)
                    .display()
                    .to_string(),
                meta.len(),
                modified,
            ));
            if meta.is_dir() {
                walk(&path, base, out)?;
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    Ok(out)
}

fn wait_process_gone(pid: u32, budget: Duration) -> bool {
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        if !process_exists(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    !process_exists(pid)
}

fn kill_external(pid: u32) {
    let _ = std::process::Command::new("kill")
        .args(["-KILL", &pid.to_string()])
        .status();
}

#[tokio::test]
async fn forced_termination_orphan_listing_and_cleanup_across_restart()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = tempfile::tempdir()?;
    let token = isolated
        .path()
        .to_string_lossy()
        .trim_end_matches('/')
        .to_string();
    let temp_env = [("TMPDIR", token.as_str())];

    let mut first =
        McpSession::start_with_options(&["--connect", "manual"], &temp_env, None).await?;
    let server_pid = first.pid().expect("server pid");
    let created = raw_call(
        &mut first,
        "debug_sandbox",
        json!({ "action": "create", "mode": "minimal" }),
    )
    .await?;
    let old_id = created["data"]["experiment_id"]
        .as_str()
        .expect("experiment id")
        .to_string();
    let child_pid = created["data"]["pid"].as_u64().expect("child pid") as u32;
    let root = PathBuf::from(
        created["data"]["private_root"]
            .as_str()
            .expect("private root"),
    );
    let root_name = root
        .file_name()
        .expect("root name")
        .to_string_lossy()
        .to_string();
    let record_path = root.join(".nvim-pilot-ownership.json");
    let record_text = std::fs::read_to_string(&record_path)?;
    let record: Value = serde_json::from_str(&record_text)?;
    assert_eq!(record["format_version"], json!(1), "{record}");
    assert_eq!(record["state"], json!("running"), "{record}");
    assert_eq!(record["service"]["pid"], json!(server_pid), "{record}");
    assert_eq!(record["child"]["pid"], json!(child_pid), "{record}");
    let sandbox_id = record["sandbox_id"]
        .as_str()
        .expect("sandbox id")
        .to_string();
    assert_eq!(root_name, format!("nvim-pilot-dbg-{sandbox_id}"));
    assert!(record["session_id"].as_str().is_some());
    assert!(record["created_at"].as_str().is_some());
    for forbidden in ["trust_digest", "config_path", "plugin_dirs", "token"] {
        assert!(
            !record_text.contains(forbidden),
            "ownership record must not contain {forbidden}: {record_text}"
        );
    }

    // Force termination: no destructors or shutdown run in the server.
    first.force_kill().await;
    if !wait_process_gone(server_pid, Duration::from_secs(5)) {
        return Err(format!("forced-terminated server {server_pid} still exists").into());
    }
    assert!(
        process_exists(child_pid),
        "sandbox child should outlive SIGKILL"
    );
    assert!(root.is_dir());

    // A new server session starts with an empty experiment table.
    let mut second =
        McpSession::start_with_options(&["--connect", "manual"], &temp_env, None).await?;
    let old_destroy = expect_tool_error(
        &mut second,
        "debug_sandbox",
        json!({ "action": "destroy", "experiment_id": old_id }),
    )
    .await?;
    assert_eq!(
        old_destroy["error_type"],
        json!("invalid_request"),
        "{old_destroy}"
    );
    let session_list = raw_call(&mut second, "debug_sandbox", json!({ "action": "list" })).await?;
    assert!(
        session_list["data"]["experiments"]
            .as_array()
            .is_some_and(Vec::is_empty)
    );

    // While the child is alive the candidate is reported but not reclaimable
    // and no cleanup digest is issued; cleanup cannot be forced with an old id
    // or an arbitrary digest.
    let alive_list = raw_call(
        &mut second,
        "debug_sandbox",
        json!({ "action": "list_orphans" }),
    )
    .await?;
    let parent = PathBuf::from(alive_list["data"]["parent"].as_str().expect("parent path"));
    let orphans = alive_list["data"]["orphans"]
        .as_array()
        .expect("orphan list");
    let live = orphans
        .iter()
        .find(|entry| entry["directory_name"] == json!(root_name))
        .expect("orphan listed while child alive");
    assert_eq!(live["reclaimable"], json!(false), "{live}");
    assert!(
        live["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason == "child_alive"),
        "{live}"
    );
    assert!(live.get("cleanup_digest").is_none(), "{live}");
    let rejected = expect_tool_error(
        &mut second,
        "debug_sandbox",
        json!({
            "action": "cleanup_orphan",
            "confirm_cleanup": true,
            "candidate_id": sandbox_id,
            "cleanup_digest": "0".repeat(64)
        }),
    )
    .await?;
    assert_eq!(
        rejected["error_type"],
        json!("orphan_candidate_rejected"),
        "{rejected}"
    );
    assert!(root.is_dir());
    assert!(process_exists(child_pid));

    // Confirm the recorded child exited, then a fresh listing is read-only and
    // issues a session-bound digest.
    kill_external(child_pid);
    assert!(wait_process_gone(child_pid, Duration::from_secs(5)));
    let before_listing = tree_state(&parent)?;
    let ready = raw_call(
        &mut second,
        "debug_sandbox",
        json!({ "action": "list_orphans" }),
    )
    .await?;
    let after_listing = tree_state(&parent)?;
    assert_eq!(
        before_listing, after_listing,
        "list_orphans must not write disk"
    );
    let ready_orphans = ready["data"]["orphans"].as_array().expect("orphans");
    let candidate = ready_orphans
        .iter()
        .find(|entry| entry["directory_name"] == json!(root_name))
        .expect("dead orphan listed");
    assert_eq!(candidate["reclaimable"], json!(true), "{candidate}");
    assert_eq!(candidate["candidate_id"], json!(sandbox_id), "{candidate}");
    assert_eq!(candidate["reasons"], json!([]), "{candidate}");
    assert_eq!(
        candidate["digest_expires_in_ms"],
        json!(300000),
        "{candidate}"
    );
    let digest = candidate["cleanup_digest"]
        .as_str()
        .expect("cleanup digest")
        .to_string();
    assert_eq!(digest.len(), 64);

    // Old experiment ids and path-like values are not accepted as candidates.
    let old_as_candidate = expect_tool_error(
        &mut second,
        "debug_sandbox",
        json!({
            "action": "cleanup_orphan",
            "confirm_cleanup": true,
            "candidate_id": old_id,
            "cleanup_digest": digest
        }),
    )
    .await?;
    assert_eq!(
        old_as_candidate["error_type"],
        json!("orphan_candidate_rejected"),
        "{old_as_candidate}"
    );
    let path_candidate = expect_tool_error(
        &mut second,
        "debug_sandbox",
        json!({
            "action": "cleanup_orphan",
            "confirm_cleanup": true,
            "candidate_id": "../escape",
            "cleanup_digest": digest
        }),
    )
    .await?;
    assert_eq!(
        path_candidate["error_type"],
        json!("invalid_params"),
        "{path_candidate}"
    );
    let no_confirm = expect_tool_error(
        &mut second,
        "debug_sandbox",
        json!({
            "action": "cleanup_orphan",
            "candidate_id": sandbox_id,
            "cleanup_digest": digest
        }),
    )
    .await?;
    assert_eq!(
        no_confirm["error_type"],
        json!("confirmation_required"),
        "{no_confirm}"
    );
    assert!(root.is_dir());

    // Two concurrent cleanup calls with the same digest: at most one succeeds.
    let first_id = second
        .send_call(
            "debug_sandbox",
            json!({
                "action": "cleanup_orphan",
                "confirm_cleanup": true,
                "candidate_id": sandbox_id,
                "cleanup_digest": digest
            }),
        )
        .await?;
    let second_id = second
        .send_call(
            "debug_sandbox",
            json!({
                "action": "cleanup_orphan",
                "confirm_cleanup": true,
                "candidate_id": sandbox_id,
                "cleanup_digest": digest
            }),
        )
        .await?;
    let responses = second.read_responses(&[first_id, second_id]).await?;
    let mut successes = 0;
    let mut rejections = 0;
    for id in [first_id, second_id] {
        let value = responses.get(&id).expect("cleanup response");
        if value.get("error").is_some() {
            let error = &value["error"];
            assert!(
                error["data"]["error_type"] == json!("orphan_candidate_rejected")
                    || error["data"]["error_type"] == json!("orphan_cleanup_failed"),
                "{value}"
            );
            rejections += 1;
        } else {
            let payload = tool_payload(value);
            assert_eq!(payload["data"]["status"], json!("cleaned"), "{payload}");
            assert_eq!(payload["data"]["directory_removed"], json!(true));
            assert_eq!(payload["data"]["record_removed"], json!(true));
            assert_eq!(payload["data"]["processes_verified_exited"], json!(true));
            successes += 1;
        }
    }
    assert_eq!(successes, 1, "exactly one concurrent cleanup may succeed");
    assert_eq!(rejections, 1);
    assert!(!root.exists(), "cleaned orphan directory must be removed");
    assert!(!root.join(".nvim-pilot-ownership.json").exists());
    let final_list = raw_call(
        &mut second,
        "debug_sandbox",
        json!({ "action": "list_orphans" }),
    )
    .await?;
    let remaining = final_list["data"]["orphans"].as_array().unwrap();
    assert!(
        remaining
            .iter()
            .all(|entry| entry["directory_name"] != json!(root_name)),
        "{final_list}"
    );
    let status = second.close_stdin_and_wait().await?;
    assert!(status.success());
    Ok(())
}

#[tokio::test]
async fn active_services_pid_reuse_corrupt_records_and_changed_directories_are_refused()
-> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt;
    let isolated = tempfile::tempdir()?;
    let token = isolated
        .path()
        .to_string_lossy()
        .trim_end_matches('/')
        .to_string();
    let temp_env = [("TMPDIR", token.as_str())];

    // Two services run at once: service B must not reclaim service A's live
    // sandbox, and service A's own destroy still works.
    let mut service_a =
        McpSession::start_with_options(&["--connect", "manual"], &temp_env, None).await?;
    let created_a = raw_call(
        &mut service_a,
        "debug_sandbox",
        json!({ "action": "create", "mode": "minimal" }),
    )
    .await?;
    let id_a = created_a["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();
    let pid_a = created_a["data"]["pid"].as_u64().unwrap() as u32;
    let root_a = PathBuf::from(created_a["data"]["private_root"].as_str().unwrap());
    let name_a = root_a.file_name().unwrap().to_string_lossy().to_string();

    let mut service_b =
        McpSession::start_with_options(&["--connect", "manual"], &temp_env, None).await?;
    let list_b = raw_call(
        &mut service_b,
        "debug_sandbox",
        json!({ "action": "list_orphans" }),
    )
    .await?;
    let parent = PathBuf::from(list_b["data"]["parent"].as_str().unwrap());
    let entry_a = list_b["data"]["orphans"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["directory_name"] == json!(name_a))
        .expect("service A sandbox listed by service B")
        .clone();
    assert_eq!(entry_a["reclaimable"], json!(false), "{entry_a}");
    assert!(
        entry_a["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason == "service_alive"),
        "{entry_a}"
    );
    assert!(entry_a.get("cleanup_digest").is_none(), "{entry_a}");
    let refused = expect_tool_error(
        &mut service_b,
        "debug_sandbox",
        json!({
            "action": "cleanup_orphan",
            "confirm_cleanup": true,
            "candidate_id": entry_a["candidate_id"],
            "cleanup_digest": "f".repeat(64)
        }),
    )
    .await?;
    assert_eq!(
        refused["error_type"],
        json!("orphan_candidate_rejected"),
        "{refused}"
    );
    assert!(root_a.is_dir());
    assert!(process_exists(pid_a));

    let destroyed_a = raw_call(
        &mut service_a,
        "debug_sandbox",
        json!({ "action": "destroy", "experiment_id": id_a }),
    )
    .await?;
    assert_eq!(
        destroyed_a["data"]["status"],
        json!("closed"),
        "{destroyed_a}"
    );
    assert!(!root_a.exists());
    let status_a = service_a.close_stdin_and_wait().await?;
    assert!(status_a.success());

    // Crafted leftover candidates in the same private parent.
    let dead_service = (3_000_000u32, "old-service-start");
    let dead_child = (3_000_001u32, "old-child-start");

    let reused_dir = parent.join("nvim-pilot-dbg-reused0001");
    let service_b_pid = service_b.pid().unwrap();
    write_ownership_record(
        &reused_dir,
        "reused0001",
        "running",
        dead_service,
        Some((service_b_pid, "forged-old-start")),
    )?;
    std::fs::write(reused_dir.join("sentinel.txt"), "keep reused")?;

    let corrupt_dir = parent.join("nvim-pilot-dbg-corrupt0001");
    std::fs::create_dir_all(&corrupt_dir)?;
    std::fs::set_permissions(&corrupt_dir, std::fs::Permissions::from_mode(0o700))?;
    std::fs::write(corrupt_dir.join(".nvim-pilot-ownership.json"), "{broken")?;
    std::fs::write(corrupt_dir.join("sentinel.txt"), "keep corrupt")?;

    let unknown_dir = parent.join("nvim-pilot-dbg-unknown0001");
    std::fs::create_dir_all(&unknown_dir)?;
    std::fs::set_permissions(&unknown_dir, std::fs::Permissions::from_mode(0o700))?;
    std::fs::write(
        unknown_dir.join(".nvim-pilot-ownership.json"),
        serde_json::json!({"format_version": 99, "sandbox_id": "unknown0001"}).to_string(),
    )?;
    std::fs::write(unknown_dir.join("sentinel.txt"), "keep unknown")?;

    let outside = tempfile::tempdir()?;
    let outside_sentinel = outside.path().join("outside.txt");
    std::fs::write(&outside_sentinel, "outside intact")?;
    std::os::unix::fs::symlink(outside.path(), parent.join("nvim-pilot-dbg-link00000001"))?;

    let changed_dir = parent.join("nvim-pilot-dbg-changed001");
    write_ownership_record(
        &changed_dir,
        "changed001",
        "running",
        dead_service,
        Some(dead_child),
    )?;
    std::fs::write(changed_dir.join("sentinel.txt"), "keep changed")?;

    let perm_dir = parent.join("nvim-pilot-dbg-perm0000001");
    let is_root = unsafe { libc::geteuid() == 0 };
    if !is_root {
        write_ownership_record(
            &perm_dir,
            "perm0000001",
            "running",
            dead_service,
            Some(dead_child),
        )?;
        std::fs::write(perm_dir.join("sentinel.txt"), "keep perm")?;
    }

    let scan = raw_call(
        &mut service_b,
        "debug_sandbox",
        json!({ "action": "list_orphans" }),
    )
    .await?;
    let entries = scan["data"]["orphans"].as_array().unwrap();
    let find = |name: &str| {
        entries
            .iter()
            .find(|entry| entry["directory_name"] == json!(name))
            .unwrap_or_else(|| panic!("missing {name} in {entries:?}"))
            .clone()
    };
    let reused = find("nvim-pilot-dbg-reused0001");
    assert_eq!(reused["reclaimable"], json!(false), "{reused}");
    assert!(
        reused["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason == "child_pid_reused"),
        "{reused}"
    );
    let corrupt = find("nvim-pilot-dbg-corrupt0001");
    assert_eq!(corrupt["reclaimable"], json!(false), "{corrupt}");
    assert!(
        corrupt["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason == "invalid_record"),
        "{corrupt}"
    );
    let unknown = find("nvim-pilot-dbg-unknown0001");
    assert_eq!(unknown["reclaimable"], json!(false), "{unknown}");
    assert!(
        unknown["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason == "unknown_record_version"),
        "{unknown}"
    );
    let link = find("nvim-pilot-dbg-link00000001");
    assert_eq!(link["reclaimable"], json!(false), "{link}");
    assert!(
        link["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason == "symlink"),
        "{link}"
    );
    assert_eq!(
        std::fs::read_to_string(&outside_sentinel)?,
        "outside intact"
    );
    assert_eq!(
        std::fs::read_to_string(reused_dir.join("sentinel.txt"))?,
        "keep reused"
    );
    assert_eq!(
        std::fs::read_to_string(corrupt_dir.join("sentinel.txt"))?,
        "keep corrupt"
    );
    assert_eq!(
        std::fs::read_to_string(unknown_dir.join("sentinel.txt"))?,
        "keep unknown"
    );
    assert_eq!(
        std::fs::read_to_string(changed_dir.join("sentinel.txt"))?,
        "keep changed"
    );

    // Directory replaced after listing: the old digest is rejected as stale
    // and the replacement's sentinel is untouched.
    let changed = find("nvim-pilot-dbg-changed001");
    assert_eq!(changed["reclaimable"], json!(true), "{changed}");
    let changed_digest = changed["cleanup_digest"].as_str().unwrap().to_string();
    std::fs::remove_dir_all(&changed_dir)?;
    write_ownership_record(
        &changed_dir,
        "changed001",
        "running",
        dead_service,
        Some(dead_child),
    )?;
    std::fs::write(changed_dir.join("sentinel.txt"), "replacement fixture")?;
    let stale = expect_tool_error(
        &mut service_b,
        "debug_sandbox",
        json!({
            "action": "cleanup_orphan",
            "confirm_cleanup": true,
            "candidate_id": "changed001",
            "cleanup_digest": changed_digest
        }),
    )
    .await?;
    assert_eq!(
        stale["error_type"],
        json!("orphan_cleanup_failed"),
        "{stale}"
    );
    assert_eq!(stale["reason"], json!("stale_candidate"), "{stale}");
    assert_eq!(
        std::fs::read_to_string(changed_dir.join("sentinel.txt"))?,
        "replacement fixture"
    );

    // Permission failure reports failure and keeps the record; after restoring
    // permissions a fresh listing yields a retryable digest.
    if !is_root {
        let perm = find("nvim-pilot-dbg-perm0000001");
        assert_eq!(perm["reclaimable"], json!(true), "{perm}");
        let perm_digest = perm["cleanup_digest"].as_str().unwrap().to_string();
        std::fs::set_permissions(&perm_dir, std::fs::Permissions::from_mode(0o500))?;
        let denied = expect_tool_error(
            &mut service_b,
            "debug_sandbox",
            json!({
                "action": "cleanup_orphan",
                "confirm_cleanup": true,
                "candidate_id": "perm0000001",
                "cleanup_digest": perm_digest
            }),
        )
        .await?;
        assert_eq!(
            denied["error_type"],
            json!("orphan_cleanup_failed"),
            "{denied}"
        );
        assert!(
            matches!(
                denied["reason"].as_str(),
                Some("permission_denied") | Some("cleanup_failed")
            ),
            "{denied}"
        );
        assert!(perm_dir.join(".nvim-pilot-ownership.json").exists());
        std::fs::set_permissions(&perm_dir, std::fs::Permissions::from_mode(0o700))?;
        let relisted = raw_call(
            &mut service_b,
            "debug_sandbox",
            json!({ "action": "list_orphans" }),
        )
        .await?;
        let retry_entry = relisted["data"]["orphans"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["directory_name"] == json!("nvim-pilot-dbg-perm0000001"))
            .expect("relisted permission candidate")
            .clone();
        assert_eq!(retry_entry["reclaimable"], json!(true), "{retry_entry}");
        let retry_digest = retry_entry["cleanup_digest"].as_str().unwrap().to_string();
        let cleaned = raw_call(
            &mut service_b,
            "debug_sandbox",
            json!({
                "action": "cleanup_orphan",
                "confirm_cleanup": true,
                "candidate_id": "perm0000001",
                "cleanup_digest": retry_digest
            }),
        )
        .await?;
        assert_eq!(cleaned["data"]["status"], json!("cleaned"), "{cleaned}");
        assert!(!perm_dir.exists());
    }

    // The refused crafted candidates and their sentinels remain untouched.
    assert!(reused_dir.join("sentinel.txt").exists());
    assert!(corrupt_dir.join("sentinel.txt").exists());
    assert!(unknown_dir.join("sentinel.txt").exists());
    assert_eq!(
        std::fs::read_to_string(&outside_sentinel)?,
        "outside intact"
    );
    let status_b = service_b.close_stdin_and_wait().await?;
    assert!(status_b.success());
    Ok(())
}

fn write_managed_lifecycle_project(
    root: &Path,
    module: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(root.join("lua").join(module))?;
    std::fs::write(
        root.join("lua").join(module).join("init.lua"),
        r#"
local M = {}
function M.setup(scope, previous_state)
  M.scope = scope
  M.count = (type(previous_state) == "table" and tonumber(previous_state.count)) or 0
  scope:register("state", "managed", function() end)
end
function M.snapshot()
  return { ready = true, count = M.count or 0 }
end
return M
"#,
    )?;
    std::fs::write(
        root.join("nvim-pilot.toml"),
        format!(
            "schema_version = 1\n\n[dev]\ntrigger = \"agent\"\n\n[targets.{module}]\nroot = \".\"\nentry = \"{module}\"\nmodules = [\"{module}\"]\ntests = [\"smoke\"]\n"
        ),
    )?;
    Ok(())
}

#[tokio::test]
async fn managed_experiment_lifecycle_leaves_no_process_or_directory_residue()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = tempfile::tempdir()?;
    let temp_root = isolated.path().to_path_buf();
    let data_root = isolated.path().join("data");
    std::fs::create_dir_all(&data_root)?;
    let project = isolated.path().join("managed-project");
    write_managed_lifecycle_project(&project, "managed_lifecycle")?;
    let temp_dir = temp_root.to_string_lossy().into_owned();
    let data_dir = data_root.to_string_lossy().into_owned();
    let forge_env = format!(
        "{}:{}",
        env!("CARGO_MANIFEST_DIR"),
        std::env::var("PATH").unwrap_or_default()
    );
    let envs = [
        ("TMPDIR", temp_dir.as_str()),
        ("XDG_DATA_HOME", data_dir.as_str()),
        ("PATH", forge_env.as_str()),
    ];
    let mut session =
        McpSession::start_with_options(&["--connect", "manual"], &envs, Some(isolated.path()))
            .await?;

    let plan_args = json!({
        "action": "plan",
        "mode": "custom",
        "managed": { "target": project }
    });
    let plan = raw_call(&mut session, "debug_sandbox", plan_args).await?;
    let planned = &plan["data"]["plan"];
    assert_eq!(
        planned["managed"]["source_mode"],
        json!("copy"),
        "{planned}"
    );
    assert_eq!(planned["managed"]["preflight_ok"], json!(true), "{planned}");
    assert_eq!(planned["requires_confirmation"], json!(true));
    assert!(
        !planned["managed"]["target_ref"]
            .as_str()
            .unwrap_or("")
            .contains(project.to_string_lossy().as_ref())
    );

    let created = raw_call(
        &mut session,
        "debug_sandbox",
        json!({
            "action": "create",
            "mode": "custom",
            "managed": { "target": project },
            "confirm_trusted": true,
            "trust_digest": planned["trust_digest"]
        }),
    )
    .await?;
    assert_eq!(created["data"]["status"], json!("ready"), "{created}");
    let id = created["data"]["experiment_id"]
        .as_str()
        .unwrap()
        .to_string();
    let pid = created["data"]["pid"].as_u64().unwrap() as u32;
    let root = created["data"]["private_root"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(created["data"]["managed"]["target_source"], json!("copy"));
    assert!(
        process_exists(pid),
        "managed child must be alive while ready"
    );
    let dirs = sandbox_dirs(&temp_root)?;
    assert_eq!(dirs.len(), 1, "expected one isolated sandbox dir: {dirs:?}");
    assert!(project.join("lua/managed_lifecycle/init.lua").is_file());

    let destroyed = raw_call(
        &mut session,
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
    assert_eq!(
        destroyed["data"]["cleanup"]["directory_removed"],
        json!(true),
        "{destroyed}"
    );
    assert!(
        !process_exists(pid),
        "managed child left running after destroy"
    );
    assert!(!Path::new(&root).exists(), "managed directory left behind");
    assert!(sandbox_dirs(&temp_root)?.is_empty());
    let listed = raw_call(&mut session, "debug_sandbox", json!({ "action": "list" })).await?;
    assert_eq!(listed["data"]["experiments"], json!([]));
    session.close_stdin_and_wait().await?;
    Ok(())
}

use common::cockpit as cpc;
use common::forge_lab as fl;

async fn reclaim_owned_orphan_via_new_session(
    lab: &fl::ForgeLab,
    child_pid: u32,
    root: &Path,
) -> Result<Value, Box<dyn std::error::Error>> {
    // First observation already captured by caller; recover only confirmed owned child.
    if process_exists(child_pid) {
        kill_external(child_pid);
        assert!(
            wait_process_gone(child_pid, Duration::from_secs(5)),
            "owned child pid {child_pid} did not exit after SIGKILL"
        );
    }
    let mut reaper = lab.start_mcp(Some(&lab.root)).await?;
    let root_name = root
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let listing = raw_call(
        &mut reaper,
        "debug_sandbox",
        json!({"action":"list_orphans"}),
    )
    .await?;
    let orphans = listing["data"]["orphans"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let candidate = orphans
        .iter()
        .find(|e| e["directory_name"] == json!(root_name))
        .cloned();
    let mut report = json!({"candidate_found": candidate.is_some(), "cleaned": false});
    if let Some(c) = candidate {
        assert_eq!(
            c["reclaimable"],
            json!(true),
            "dead owned orphan must be reclaimable: {c}"
        );
        let digest = c["cleanup_digest"].as_str().unwrap().to_string();
        let cid = c["candidate_id"].as_str().unwrap().to_string();
        let cleaned = raw_call(
            &mut reaper,
            "debug_sandbox",
            json!({
                "action": "cleanup_orphan", "confirm_cleanup": true,
                "candidate_id": cid, "cleanup_digest": digest,
            }),
        )
        .await?;
        assert_eq!(cleaned["data"]["status"], json!("cleaned"), "{cleaned}");
        assert_eq!(
            cleaned["data"]["directory_removed"],
            json!(true),
            "{cleaned}"
        );
        report["cleaned"] = json!(true);
        report["service_report"] = cleaned["data"].clone();
    }
    reaper
        .close_stdin_and_wait()
        .await
        .map_err(std::io::Error::other)?;
    Ok(report)
}

#[tokio::test]
async fn j9_interrupt_modes_two_same_name_projects_reopen_and_neighbor_survival_ae10()
-> Result<(), Box<dyn std::error::Error>> {
    for mode in [
        "explicit_destroy",
        "cli_eof",
        "cli_sigint",
        "mcp_eof",
        "mcp_sigkill_idle",
        "mcp_sigkill_inflight",
    ] {
        let lab = fl::ForgeLab::new()?;
        let name = "same-name.nvim";
        let proj_a = lab.generate_basic(&lab.root.join("pa"), name, &[]).await?;
        let proj_b = lab.generate_basic(&lab.root.join("pb"), name, &[]).await?;
        let ns = fl::project_namespace(&proj_a, name).map_err(std::io::Error::other)?;
        assert_eq!(
            ns,
            fl::project_namespace(&proj_b, name).map_err(std::io::Error::other)?
        );
        let managed_rel = format!("lua/{ns}/managed.lua");
        let managed_module = format!("{ns}.managed");
        let toml_sha_a = fl::sha256_file(&proj_a.join("nvim-pilot.toml"));

        // Marker A and B versions differ on disk.
        // replace_once may only replace initial table literal; replace both title literals explicitly.
        let a_text = fs::read_to_string(proj_a.join(&managed_rel))?
            .replace(&format!("\"{name}\""), "\"MarkAlphaA\"");
        fs::write(proj_a.join(&managed_rel), a_text)?;
        let b_text = fs::read_to_string(proj_b.join(&managed_rel))?
            .replace(&format!("\"{name}\""), "\"MarkBetaB\"");
        fs::write(proj_b.join(&managed_rel), b_text)?;

        // Neighbor session B (its own MCP server process).
        let mut sess_b = lab.start_mcp(Some(&lab.root)).await?;
        let b_server_pid = sess_b.pid().unwrap();
        let created_b = cpc::plan_and_create_managed(&mut sess_b, &proj_b, json!({}))
            .await
            .map_err(std::io::Error::other)?;
        let id_b = cpc::experiment_id(&created_b).map_err(std::io::Error::other)?;
        let pid_b = cpc::experiment_pid(&created_b).map_err(std::io::Error::other)?;
        let root_b = cpc::private_root(&created_b).map_err(std::io::Error::other)?;
        let b_init = cpc::lua_eval(
            &mut sess_b,
            &id_b,
            &format!(
                "return require({}).snapshot()",
                fl::lua_string(&managed_module)
            ),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(b_init["title"], json!("MarkBetaB"), "{b_init}");

        let mut evidence = json!({
            "mode": mode,
            "a_title_initial": "MarkAlphaA",
            "b_title_initial": "MarkBetaB",
        });

        if mode == "explicit_destroy" {
            let mut sess_a = lab.start_mcp(Some(&lab.root)).await?;
            let created_a = cpc::plan_and_create_managed(&mut sess_a, &proj_a, json!({}))
                .await
                .map_err(std::io::Error::other)?;
            let id_a = cpc::experiment_id(&created_a).map_err(std::io::Error::other)?;
            let pid_a = cpc::experiment_pid(&created_a).map_err(std::io::Error::other)?;
            let root_a = cpc::private_root(&created_a).map_err(std::io::Error::other)?;
            let destroyed = cpc::destroy(&mut sess_a, &id_a)
                .await
                .map_err(std::io::Error::other)?;
            evidence["service_cleanup_report"] = destroyed["data"]["cleanup"].clone();
            assert_eq!(destroyed["data"]["cleanup"]["process_reaped"], json!(true));
            assert_eq!(
                destroyed["data"]["cleanup"]["directory_removed"],
                json!(true)
            );
            assert!(!process_exists(pid_a) && !Path::new(&root_a).exists());
            evidence["external_first_observation"] =
                json!({"child_alive": false, "dir_exists": false});
            sess_a
                .close_stdin_and_wait()
                .await
                .map_err(std::io::Error::other)?;
        } else if mode == "cli_eof" || mode == "cli_sigint" {
            let mut cli = fl::ManagedCli::start(&lab, &proj_a, &["--source", "link"]).await?;
            let ready = cli.read_json().await?;
            assert_eq!(ready["event"], json!("ready"));
            let sandbox_pid = ready["pid"].as_u64().unwrap() as u32;
            // Determine private root via sandbox dir whose ownership record references pid or socket.
            let sockets = fl::find_rpc_sockets(&lab.root);
            let socket = sockets
                .iter()
                .find(|s| {
                    // Socket parent belongs to sandbox; identify by pid existence check via /proc not needed:
                    // choose the socket under a dir whose .nvim-pilot-ownership.json names this child pid.
                    let dir = s.parent().unwrap();
                    fs::read_to_string(dir.join(".nvim-pilot-ownership.json"))
                        .ok()
                        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                        .and_then(|v| v["child"]["pid"].as_u64())
                        == Some(sandbox_pid as u64)
                })
                .cloned()
                .unwrap_or_else(|| sockets[0].clone());
            let private_root = socket.parent().unwrap().to_path_buf();
            assert!(process_exists(sandbox_pid));

            if mode == "cli_sigint" {
                let cli_pid = cli.pid.unwrap() as i32;
                tokio::time::sleep(Duration::from_millis(150)).await;
                let rc = unsafe { libc::kill(cli_pid, libc::SIGINT) };
                assert_eq!(rc, 0, "kill(SIGINT) must succeed");
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            let (status, events) = cli.close_eof().await?;
            assert!(status.success(), "CLI exit status after {mode}: {status}");
            let destroyed_event = events.iter().find(|e| {
                e.get("event").and_then(Value::as_str) == Some("destroyed")
                    || e.get("action").and_then(Value::as_str) == Some("destroy")
            });
            evidence["service_events_tail"] = Value::Array(events.clone());
            let child_gone = !process_exists(sandbox_pid);
            let dir_gone = !private_root.exists();
            evidence["external_first_observation"] =
                json!({"child_alive": !child_gone, "dir_exists": !dir_gone});
            assert!(
                child_gone && dir_gone,
                "{mode} must clean child and dir: {events:?}"
            );
            if let Some(ev) = destroyed_event {
                evidence["service_cleanup_report"] = ev["cleanup"].clone();
            }
        } else {
            // MCP A in its own server process.
            let mut sess_a = lab.start_mcp(Some(&lab.root)).await?;
            let a_server_pid = sess_a.pid().unwrap();
            assert_ne!(a_server_pid, b_server_pid);
            let created_a = cpc::plan_and_create_managed(&mut sess_a, &proj_a, json!({}))
                .await
                .map_err(std::io::Error::other)?;
            let id_a = cpc::experiment_id(&created_a).map_err(std::io::Error::other)?;
            let pid_a = cpc::experiment_pid(&created_a).map_err(std::io::Error::other)?;
            let root_a =
                PathBuf::from(cpc::private_root(&created_a).map_err(std::io::Error::other)?);
            assert_ne!(pid_a, pid_b);

            if mode == "mcp_eof" {
                let exit_status = sess_a
                    .close_stdin_and_wait()
                    .await
                    .map_err(std::io::Error::other)?;
                assert!(
                    exit_status.success(),
                    "MCP server clean EOF exit status: {exit_status}"
                );
                let child_alive = process_exists(pid_a);
                let dir_exists = root_a.exists();
                evidence["server_exit_status_success"] = json!(true);
                evidence["external_first_observation"] = json!({"child_alive": child_alive, "dir_exists": dir_exists, "list_queryable": false});
                if child_alive || dir_exists {
                    evidence["fallback_orphan_reclaim"] =
                        reclaim_owned_orphan_via_new_session(&lab, pid_a, &root_a).await?;
                }
                assert!(!process_exists(pid_a) && !root_a.exists());
            } else {
                if mode == "mcp_sigkill_inflight" {
                    // Edit A to a slow-loading title, save to disk, submit iterate and confirm run in flight via external rpc.sock.
                    let a_text = fs::read_to_string(proj_a.join(&managed_rel))?
                        .replace("M.state.ready = true", "M.state.ready = true\n  if M.state.title == \"MarkAlphaPending\" then vim.wait(1200) end");
                    let a_text = a_text.replace("\"MarkAlphaA\"", "\"MarkAlphaPending\"");
                    fs::write(proj_a.join(&managed_rel), &a_text)?;
                    let iter_args = json!({
                        "action": "iterate", "experiment_id": id_a, "target": ns,
                        "request_id": "inflight-j9", "marker": "MarkAlphaPending", "timeout_ms": 5000,
                    });
                    let inflight_req = sess_a
                        .send_call("cockpit", iter_args)
                        .await
                        .map_err(std::io::Error::other)?;
                    let _ = inflight_req;
                    let sock_path = Some(root_a.join("rpc.sock"));
                    let mut saw_running = false;
                    let obs_deadline = Instant::now() + Duration::from_secs(3);
                    while Instant::now() < obs_deadline && !saw_running {
                        if let Some(sock) = &sock_path {
                            let code = format!(
                                "(function() local s = require('nvim-pilot.cockpit').status(); local t = s.targets[{ns_lit}]; local r = t and t.last_run_id and require('nvim-pilot.cockpit.runs').get(t.last_run_id) or nil; return r and r.status or 'none' end)()",
                                ns_lit = fl::lua_string(&ns)
                            );
                            if let Ok(st) = fl::external_rpc_eval(&lab, sock, &code).await
                                && st == json!("running")
                            {
                                saw_running = true;
                            }
                        }
                        if !saw_running {
                            tokio::time::sleep(Duration::from_millis(30)).await;
                        }
                    }
                    evidence["observed_in_flight_running_run"] = json!(saw_running);
                    assert!(
                        saw_running,
                        "must confirm in-flight run before interrupting host (J10/U8 stage evidence)"
                    );
                }

                sess_a.force_kill().await;
                assert!(
                    !process_exists(a_server_pid),
                    "A server must be dead after force_kill"
                );
                let child_alive_after_kill = process_exists(pid_a);
                let dir_exists_after_kill = root_a.exists();
                evidence["external_first_observation"] = json!({
                    "child_alive": child_alive_after_kill, "dir_exists": dir_exists_after_kill,
                    "server_killed_pid": a_server_pid,
                });

                // B must still respond to its NEXT edit while A's server is dead.
                let b_mark = if mode == "mcp_sigkill_idle" {
                    "MarkBetaAfterIdle"
                } else {
                    "MarkBetaAfterInflight"
                };
                let b_edit = fs::read_to_string(proj_b.join(&managed_rel))?
                    .replace("\"MarkBetaB\"", &format!("\"{b_mark}\""));
                fs::write(proj_b.join(&managed_rel), b_edit)?;
                let b_iter = cpc::iterate(
                    &mut sess_b,
                    &id_b,
                    &ns,
                    &format!("b-next-{mode}"),
                    b_mark,
                    None,
                    None,
                    Some(5000),
                )
                .await
                .map_err(std::io::Error::other)?;
                assert_eq!(
                    b_iter["verdict"],
                    json!("passed"),
                    "B must keep working after A host interrupted: {b_iter}"
                );
                assert_eq!(b_iter["probe"]["snapshot"]["title"], json!(b_mark));
                assert!(process_exists(pid_b) && Path::new(&root_b).exists());

                // Reclaim old A orphan completely BEFORE reopening new A instance.
                evidence["fallback_orphan_reclaim"] =
                    reclaim_owned_orphan_via_new_session(&lab, pid_a, &root_a).await?;
                assert!(
                    !process_exists(pid_a) && !root_a.exists(),
                    "old A resources must be reclaimed first"
                );
            }
        }

        // Original A project config untouched and disk source has last saved version.
        assert_eq!(
            fl::sha256_file(&proj_a.join("nvim-pilot.toml")),
            toml_sha_a,
            "project config must be untouched"
        );
        let a_disk_title = fl::cold_neovim_lua(&lab, &proj_a, &format!(
            "package.path = './lua/?.lua;./lua/?/init.lua;' .. package.path\nlocal s = require({ml}).setup({{}})\nio.write(vim.json.encode({{ title = s.title, sha = vim.fn.sha256(io.open('{mp}', 'rb'):read('*a')) }}))\n",
            ml = fl::lua_string(&managed_module),
            mp = proj_a.join(&managed_rel).to_string_lossy().replace('\\', "/"),
        ), &[]).await?;
        let expected_a_disk_title = if mode == "mcp_sigkill_inflight" {
            "MarkAlphaPending"
        } else {
            "MarkAlphaA"
        };
        assert_eq!(
            a_disk_title["title"],
            json!(expected_a_disk_title),
            "A disk source integrity: {a_disk_title}"
        );

        // Reopen A on a fresh session -> reads A's last saved disk source, not B's experiment.
        let mut reopen = lab.start_mcp(Some(&lab.root)).await?;
        let reopened = cpc::plan_and_create_managed(&mut reopen, &proj_a, json!({}))
            .await
            .map_err(std::io::Error::other)?;
        let reid = cpc::experiment_id(&reopened).map_err(std::io::Error::other)?;
        let rpid = cpc::experiment_pid(&reopened).map_err(std::io::Error::other)?;
        let rroot = cpc::private_root(&reopened).map_err(std::io::Error::other)?;
        let re_snap = cpc::lua_eval(
            &mut reopen,
            &reid,
            &format!(
                "return require({}).snapshot()",
                fl::lua_string(&managed_module)
            ),
        )
        .await
        .map_err(std::io::Error::other)?;
        assert_eq!(
            re_snap["title"],
            json!(expected_a_disk_title),
            "reopened A reads A saved disk title: {re_snap}"
        );
        assert_ne!(Path::new(&rroot), Path::new(&root_b));
        // B still unaffected by reopening A.
        assert!(process_exists(pid_b) && Path::new(&root_b).exists());
        cpc::destroy_clean(&mut reopen, &reid)
            .await
            .map_err(std::io::Error::other)?;
        assert!(!process_exists(rpid) && !Path::new(&rroot).exists());
        reopen.close().await;

        // Clean B at end.
        cpc::destroy_clean(&mut sess_b, &id_b)
            .await
            .map_err(std::io::Error::other)?;
        sess_b.close().await;
        assert!(
            fl::sandbox_dirs_under(&lab.root).is_empty(),
            "mode {mode} left sandbox dirs"
        );
        evidence["neighbor_b_survived_and_cleaned"] = json!(true);
        evidence["reopened_a_disk_title"] = re_snap["title"].clone();
        evidence["final_cleanup_external_verified"] = json!(true);
        fl::record_j_evidence("J9", mode, &evidence);
    }
    Ok(())
}

#[tokio::test]
async fn managed_long_tmpdir_socket_length_startup_and_cleanup_probe()
-> Result<(), Box<dyn std::error::Error>> {
    // One fixed generated project and candidate; only TMPDIR path length changes.
    let proj_lab = fl::ForgeLab::new()?;
    let project = proj_lab
        .generate_basic(&proj_lab.root.join("host"), "long-probe.nvim", &[])
        .await?;
    let forge_env = fl::repo_root().join("forge").to_string_lossy().into_owned();

    let mut records = Vec::new();
    for target_tmp_len in [42usize, 61usize, 62usize, 78usize] {
        let base = PathBuf::from("/tmp").canonicalize()?;
        let prefix = format!("ltp-{}-", std::process::id());
        let need = target_tmp_len.saturating_sub(base.join(&prefix).to_string_lossy().len() + 6);
        let tmp_dir = base.join(format!("{prefix}{}{}", "x".repeat(need), "y".repeat(6)));
        fs::create_dir_all(&tmp_dir)?;
        let tmp_canon = tmp_dir.canonicalize()?;
        let tmp_str = tmp_canon.to_string_lossy().into_owned();
        let xdg_dir = tmp_canon.join("xdg");
        fs::create_dir_all(&xdg_dir)?;

        let started = Instant::now();
        let mut session = McpSession::start_with_options(
            &["--connect", "manual"],
            &[
                ("TMPDIR", tmp_str.as_str()),
                ("XDG_DATA_HOME", xdg_dir.to_string_lossy().as_ref()),
                ("NVIM_PILOT_FORGE_DIR", forge_env.as_str()),
            ],
            None,
        )
        .await?;
        let attempt = cpc::plan_and_create_managed(&mut session, &project, json!({})).await;
        let mut rec = json!({
            "target_tmp_len": target_tmp_len,
            "actual_tmpdir_bytes": tmp_str.len(),
            "tmpdir": tmp_str,
        });
        match attempt {
            Ok(created) => {
                let pid = cpc::experiment_pid(&created).map_err(std::io::Error::other)?;
                let root = cpc::private_root(&created).map_err(std::io::Error::other)?;
                let sock_path = Path::new(&root).join("rpc.sock");
                rec["startup_ok"] = json!(true);
                rec["rpc_sock_path_bytes"] = json!(sock_path.to_string_lossy().len());
                rec["duration_ms"] = json!(started.elapsed().as_millis() as u64);
                let destroyed = cpc::destroy_clean(
                    &mut session,
                    &cpc::experiment_id(&created).map_err(std::io::Error::other)?,
                )
                .await;
                rec["destroy_ok"] = json!(destroyed.is_ok());
                rec["external_child_alive_after_destroy"] = json!(process_exists(pid));
                rec["external_dir_exists_after_destroy"] = json!(Path::new(&root).exists());
                session
                    .close_stdin_and_wait()
                    .await
                    .map_err(std::io::Error::other)?;
                fs::remove_dir_all(&tmp_canon)?;
            }
            Err(err) => {
                rec["startup_ok"] = json!(false);
                rec["startup_error"] = json!(err.chars().take(500).collect::<String>());
                rec["duration_ms"] = json!(started.elapsed().as_millis() as u64);
                // First external observation before closing session or fallback cleanup.
                let procs_before = process_snapshot(&tmp_str)?;
                let procs_before: Vec<_> = procs_before
                    .into_iter()
                    .filter(|p| p.pid != std::process::id())
                    .collect();
                let dirs_before = sandbox_dirs(&tmp_canon)?;
                rec["external_processes_before_session_close"] = json!(procs_before.iter().map(|p| json!({"pid": p.pid, "command_head": p.command.chars().take(120).collect::<String>()})).collect::<Vec<_>>());
                rec["external_sandbox_dirs_before_session_close"] = json!(dirs_before);
                session.close().await;
                rec["server_cleanup_after_observation"] = json!("session.close (kill+reap)");
                tokio::time::sleep(Duration::from_millis(300)).await;
                let procs_after = process_snapshot(&tmp_str)?;
                rec["external_processes_after_session_close"] =
                    json!(procs_after.iter().map(|p| p.pid).collect::<Vec<_>>());
                // Fallback cleanup only for confirmed processes whose command contains our unique tmp_str and nvim.
                for p in &procs_after {
                    if p.pid != std::process::id()
                        && p.command.contains("nvim")
                        && p.command.contains(&tmp_str)
                    {
                        kill_external(p.pid);
                    }
                }
                for p in &procs_after {
                    let _ = wait_process_gone(p.pid, Duration::from_secs(3));
                }
                rec["remaining_procs_after_fallback"] = json!(
                    process_snapshot(&tmp_str)?
                        .into_iter()
                        .filter(|p| p.pid != std::process::id() && p.command.contains("nvim"))
                        .count()
                );
                fs::remove_dir_all(&tmp_canon)?;
                rec["fallback_tmpdir_removed"] = json!(!tmp_canon.exists());
            }
        }
        records.push(rec.clone());
        fl::record_j_evidence(
            "J9-risk",
            "long-tmpdir-socket-length",
            &Value::Array(records.clone()),
        );
        assert!(
            !tmp_canon.exists(),
            "probe TMPDIR must be removed at end: {}",
            tmp_canon.display()
        );
    }
    fl::record_j_evidence(
        "J9-risk",
        "long-tmpdir-socket-length",
        &Value::Array(records),
    );
    Ok(())
}

fn j14_save_buffer_lua(path: &Path, content: &str) -> String {
    format!(
        "return (function() local p = {path}; local c = {content}; local b = vim.fn.bufadd(p); vim.fn.bufload(b); local lines = vim.split(c, '\\n', {{ plain = true }}); if lines[#lines] == '' then table.remove(lines) end; vim.api.nvim_buf_set_lines(b, 0, -1, false, lines); vim.api.nvim_buf_call(b, function() vim.cmd('silent write') end); pcall(vim.api.nvim_buf_delete, b, {{ force = true }}); return true end)()",
        path = fl::lua_string(&path.to_string_lossy()),
        content = fl::lua_string(content),
    )
}

fn materialize_historical_forge(
    lab: &fl::ForgeLab,
) -> Result<(PathBuf, String), Box<dyn std::error::Error>> {
    let out_dir = lab.root.join("historical-forge-50def55");
    fs::create_dir_all(&out_dir)?;
    let tar_path = out_dir.join("src.tar");
    let commit = "50def55897536a7e086b75779db33c09f2c463e8";
    let archive = std::process::Command::new("git")
        .args([
            "archive",
            "--format=tar",
            &format!("--output={}", tar_path.display()),
            commit,
            "forge/src/nvim_forge",
        ])
        .current_dir(fl::repo_root())
        .output()?;
    assert!(
        archive.status.success(),
        "git archive failed: {}",
        String::from_utf8_lossy(&archive.stderr)
    );
    let untar = std::process::Command::new("tar")
        .args([
            "-xf",
            &tar_path.to_string_lossy(),
            "-C",
            &out_dir.to_string_lossy(),
        ])
        .output()?;
    assert!(untar.status.success(), "tar extract failed");
    let _ = fs::remove_file(&tar_path);
    Ok((out_dir.join("forge/src"), commit.to_string()))
}

async fn make_old_basic_project(
    lab: &fl::ForgeLab,
    forge_src: &Path,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let out_parent = lab.root.join("old-basic-origin");
    fs::create_dir_all(&out_parent)?;
    let py = r#"
import json, sys
from pathlib import Path
sys.path.insert(0, sys.argv[1])
import nvim_forge
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.workflows.scaffold import run_new

assert Path(nvim_forge.__file__).resolve().is_relative_to(Path(sys.argv[1]).resolve()), f"not historical module: {nvim_forge.__file__}"
parent = Path(sys.argv[2])
cfg = AppConfig(cwd=parent, tools=ToolPaths(nvim=sys.argv[3], git="git"))
res = run_new(cfg, name="old-basic.nvim", template="basic", path=parent, no_mcp=True)
proj = parent / "old-basic.nvim"
meta = json.loads((proj / ".nvim-forge.json").read_text())
assert "variant" not in meta, f"expected pre-managed metadata without variant: {meta}"
assert not (proj / "nvim-pilot.toml").exists()
assert not (proj / "lua" / "old_basic" / "managed.lua").exists()
print(json.dumps({"ok": bool(res.ok), "generator": meta["generator"], "module_file": nvim_forge.__file__}))
"#;
    let venv_py = fl::repo_root().join("forge/.venv/bin/python");
    let out = tokio::process::Command::new(&venv_py)
        .args([
            "-c",
            py,
            &forge_src.to_string_lossy(),
            &out_parent.to_string_lossy(),
            &fl::nvim_bin(),
        ])
        .env("PYTHONPATH", forge_src)
        .env("HOME", &lab.config_home)
        .env("XDG_DATA_HOME", &lab.data_home)
        .env("XDG_CONFIG_HOME", &lab.config_home)
        .env("XDG_CACHE_HOME", &lab.cache_home)
        .env("TMPDIR", &lab.root)
        .output()
        .await?;
    assert!(
        out.status.success(),
        "historical new failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let info: Value = serde_json::from_slice(&out.stdout)?;
    assert_eq!(info["ok"], json!(true));
    Ok(out_parent.join("old-basic.nvim"))
}

#[tokio::test]
async fn j14_historical_basic_upgrade_user_bytes_native_cold_and_ae13_combined()
-> Result<(), Box<dyn std::error::Error>> {
    let lab = fl::ForgeLab::new()?;
    let (forge_src, commit_sha) = materialize_historical_forge(&lab)?;
    let origin = make_old_basic_project(&lab, &forge_src).await?;
    let origin_sha = fl::sha256_file(&origin.join(".nvim-forge.json"));
    let origin_tree = fl::tree_digest(&origin);

    // Fixed old-version copy (KTD3 upgrade exception).
    let upgrade_root = lab.root.join("upgrade-work");
    fs::create_dir_all(&upgrade_root)?;
    fl::copy_tree(&origin, &upgrade_root.join("old-basic.nvim")).map_err(std::io::Error::other)?;
    let project = upgrade_root.join("old-basic.nvim");
    let ns = fl::project_namespace(&project, "old-basic.nvim").map_err(std::io::Error::other)?;
    assert_eq!(fl::tree_digest(&project), origin_tree);

    // User custom config with non-default trigger + user entry/README edits + old metadata.
    let user_toml = format!(
        "# user custom pre-upgrade config (must survive byte-for-byte)\nschema_version = 1\n\n[dev]\ntrigger = \"editor\"\n\n[targets.{ns}]\nroot = \".\"\nentry = \"{ns}.managed\"\nmodules = [\"{ns}\", \"{ns}.managed\"]\ntests = [\"smoke\"]\n"
    );
    let toml_path = project.join("nvim-pilot.toml");
    fs::write(&toml_path, &user_toml)?;
    let init_path = project.join(format!("lua/{ns}/init.lua"));
    fs::write(
        &init_path,
        format!(
            "{}\n-- user edited init.lua\n",
            fs::read_to_string(&init_path)?
        ),
    )?;
    let readme_path = project.join("README.md");
    fs::write(
        &readme_path,
        format!(
            "{}\nUser README custom line.\n",
            fs::read_to_string(&readme_path)?
        ),
    )?;
    let toml_before = fs::read(&toml_path)?;
    let init_before = fs::read(&init_path)?;
    let readme_before = fs::read(&readme_path)?;

    // Preview leaves directory byte-identical.
    let before_preview = fl::tree_digest(&project);
    let preview = lab
        .run_pilot_ok(
            &[
                "init".into(),
                "--path".into(),
                project.to_string_lossy().into_owned(),
                "--template".into(),
                "basic".into(),
                "--managed".into(),
                "--no-mcp".into(),
                "--dry-run".into(),
                "--json".into(),
            ],
            &project,
        )
        .await?;
    assert_eq!(preview["data"]["dry_run"], json!(true), "{preview}");
    assert_eq!(
        fl::tree_digest(&project),
        before_preview,
        "preview must not modify files"
    );

    // Apply: user config/init/README preserved byte-for-byte, metadata upgraded, migration diff reported.
    let applied = lab
        .run_pilot_ok(
            &[
                "init".into(),
                "--path".into(),
                project.to_string_lossy().into_owned(),
                "--template".into(),
                "basic".into(),
                "--managed".into(),
                "--no-mcp".into(),
                "--json".into(),
            ],
            &project,
        )
        .await?;
    assert_eq!(applied["status"], json!("ok"), "{applied}");
    assert_eq!(
        fs::read(&toml_path)?,
        toml_before,
        "user config bytes must be preserved verbatim"
    );
    assert_eq!(
        fs::read(&init_path)?,
        init_before,
        "user init.lua preserved"
    );
    assert_eq!(
        fs::read(&readme_path)?,
        readme_before,
        "user README preserved"
    );
    let meta_after: Value =
        serde_json::from_str(&fs::read_to_string(project.join(".nvim-forge.json"))?)?;
    assert_eq!(meta_after["variant"], json!("managed"));
    assert_eq!(meta_after["names"]["namespace"], json!(ns));
    let mig = applied["data"]["migration_differences"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        mig.iter().any(|d| d["path"] == json!("README.md")),
        "README difference must be reported as migration difference: {mig:?}"
    );

    // Second init produces zero diff.
    let after_first = fl::tree_digest(&project);
    let again = lab
        .run_pilot_ok(
            &[
                "init".into(),
                "--path".into(),
                project.to_string_lossy().into_owned(),
                "--template".into(),
                "basic".into(),
                "--managed".into(),
                "--no-mcp".into(),
                "--json".into(),
            ],
            &project,
        )
        .await?;
    assert_eq!(again["status"], json!("ok"));
    assert_eq!(
        fl::tree_digest(&project),
        after_first,
        "second init must be idempotent"
    );

    // Native tests on upgraded project pass after seeded Lux sync.
    lab.seed_lux(&project)?;
    lab.run_pilot_ok(&["sync".into(), "--json".into()], &project)
        .await?;
    let test_res = lab
        .run_pilot_ok(
            &[
                "test".into(),
                "--suite".into(),
                "all".into(),
                "--json".into(),
            ],
            &project,
        )
        .await?;
    assert_eq!(test_res["data"]["state"], json!("passed"), "{test_res}");

    let managed_rel = format!("lua/{ns}/managed.lua");
    let managed_module = format!("{ns}.managed");
    let managed_path = project.join(&managed_rel);
    let mut session = lab.start_mcp(Some(&lab.root)).await?;

    // Clean baseline: trigger = editor from preserved user TOML; one save -> one auto run.
    let clean_created = cpc::plan_and_create_managed(&mut session, &project, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        clean_created["data"]["managed"]["trigger"],
        json!("editor"),
        "{clean_created}"
    );
    let cid = cpc::experiment_id(&clean_created).map_err(std::io::Error::other)?;
    let st_clean0 = cpc::cockpit_status(&mut session, &cid, Some(&ns))
        .await
        .map_err(std::io::Error::other)?;
    let run0 = st_clean0["targets"][&ns]["last_run_id"].as_u64().unwrap();
    assert_eq!(st_clean0["targets"][&ns]["watch_enabled"], json!(true));

    let orig_managed = fs::read_to_string(&managed_path)?;
    let clean_save_text = orig_managed.replace("\"old-basic.nvim\"", "\"UserCleanTitle\"");
    assert_ne!(
        clean_save_text, orig_managed,
        "template title literal found for replacement"
    );
    cpc::lua_eval(
        &mut session,
        &cid,
        &j14_save_buffer_lua(&managed_path, &clean_save_text),
    )
    .await
    .map_err(std::io::Error::other)?;
    let mut clean_auto = Value::Null;
    for _ in 0..60 {
        let st = cpc::cockpit_status(&mut session, &cid, Some(&ns))
            .await
            .map_err(std::io::Error::other)?;
        let lr = st["targets"][&ns]["last_run_id"].as_u64().unwrap_or(0);
        if lr > run0 {
            let rv = cpc::cockpit(
                &mut session,
                json!({"action":"run","experiment_id":cid,"run_id":lr,"target":ns}),
            )
            .await
            .map_err(std::io::Error::other)?;
            if rv["result"]["run"]["status"] != json!("running") {
                clean_auto = rv["result"]["run"].clone();
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert_eq!(
        clean_auto["status"],
        json!("ok"),
        "clean auto run must pass: {clean_auto}"
    );
    assert_eq!(clean_auto["trigger"], json!("auto"), "{clean_auto}");
    assert_eq!(
        clean_auto["run_id"],
        json!(run0 + 1),
        "one save must trigger exactly one run"
    );
    let clean_snap = cpc::lua_eval(
        &mut session,
        &cid,
        &format!(
            "return require({}).snapshot()",
            fl::lua_string(&managed_module)
        ),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(clean_snap["title"], json!("UserCleanTitle"), "{clean_snap}");
    let clean_loaded = cpc::lua_eval(
        &mut session,
        &cid,
        &format!("return {}", fl::module_identity_lua_expr(&managed_module)),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        clean_loaded["canonical"],
        json!(managed_path.canonicalize()?.to_string_lossy())
    );
    let clean_cockpit_src = cpc::lua_eval(&mut session, &cid, "return (function() local s = debug.getinfo(require('nvim-pilot.cockpit').setup, 'S').source:gsub('^@',''); local f = io.open(s,'rb'); local b = f:read('*a'); f:close(); return { path = s, sha = vim.fn.sha256(b) } end)()").await.map_err(std::io::Error::other)?;
    cpc::destroy_clean(&mut session, &cid)
        .await
        .map_err(std::io::Error::other)?;

    // J15 interference on the upgraded J14 project: same-name plugin in plugin_dirs.
    let decoy = lab.root.join("decoy-same-name-plugin");
    fs::create_dir_all(decoy.join(format!("lua/{ns}")))?;
    fs::write(
        decoy.join(format!("lua/{ns}/init.lua")),
        "-- DECOY same-name plugin\nlocal M = {}\nfunction M.setup() end\nreturn M\n",
    )?;
    let tree_before_interference = fl::tree_digest(&project);
    let interference =
        cpc::plan_and_create_managed(&mut session, &project, json!({"plugin_dirs": [decoy]})).await;
    assert!(
        interference.is_err(),
        "same-name plugin shadowing declared module must not silently pass managed start"
    );
    let interference_err = interference.unwrap_err();
    assert!(
        cpc::list_experiments(&mut session)
            .await
            .map_err(std::io::Error::other)?
            .is_empty(),
        "rejected create must leave zero experiments"
    );
    assert!(
        fl::sandbox_dirs_under(&lab.root).is_empty(),
        "rejected create must leave zero sandbox dirs"
    );
    assert_eq!(
        fl::tree_digest(&project),
        tree_before_interference,
        "rejected interference must not write user project"
    );
    assert_eq!(
        fs::read(&toml_path)?,
        toml_before,
        "user config bytes still intact after interference"
    );

    // Restore clean baseline (remove plugin_dirs interference) -> same project starts again with same trigger count and load source.
    let restored = cpc::plan_and_create_managed(&mut session, &project, json!({}))
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(restored["data"]["managed"]["trigger"], json!("editor"));
    let rid = cpc::experiment_id(&restored).map_err(std::io::Error::other)?;
    let st_r0 = cpc::cockpit_status(&mut session, &rid, Some(&ns))
        .await
        .map_err(std::io::Error::other)?;
    let r_run0 = st_r0["targets"][&ns]["last_run_id"].as_u64().unwrap();
    let restored_save = orig_managed.replace("\"old-basic.nvim\"", "\"UserRestoredTitle\"");
    cpc::lua_eval(
        &mut session,
        &rid,
        &j14_save_buffer_lua(&managed_path, &restored_save),
    )
    .await
    .map_err(std::io::Error::other)?;
    let mut restored_auto = Value::Null;
    for _ in 0..60 {
        let st = cpc::cockpit_status(&mut session, &rid, Some(&ns))
            .await
            .map_err(std::io::Error::other)?;
        let lr = st["targets"][&ns]["last_run_id"].as_u64().unwrap_or(0);
        if lr > r_run0 {
            let rv = cpc::cockpit(
                &mut session,
                json!({"action":"run","experiment_id":rid,"run_id":lr,"target":ns}),
            )
            .await
            .map_err(std::io::Error::other)?;
            if rv["result"]["run"]["status"] != json!("running") {
                restored_auto = rv["result"]["run"].clone();
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert_eq!(restored_auto["status"], json!("ok"), "{restored_auto}");
    assert_eq!(restored_auto["trigger"], json!("auto"));
    assert_eq!(
        restored_auto["run_id"],
        json!(r_run0 + 1),
        "restored sample must have same one-save-one-run trigger count as clean baseline"
    );
    let restored_loaded = cpc::lua_eval(
        &mut session,
        &rid,
        &format!("return {}", fl::module_identity_lua_expr(&managed_module)),
    )
    .await
    .map_err(std::io::Error::other)?;
    assert_eq!(
        restored_loaded["canonical"], clean_loaded["canonical"],
        "loaded entry path must match clean baseline"
    );
    assert_ne!(
        restored_loaded["sha"], clean_loaded["sha"],
        "new title edit sha differs, both point to project managed.lua"
    );
    assert_eq!(
        restored_loaded["sha"],
        json!(fl::sha256_file(&managed_path))
    );

    cpc::destroy_clean(&mut session, &rid)
        .await
        .map_err(std::io::Error::other)?;
    session.close().await;
    assert!(fl::sandbox_dirs_under(&lab.root).is_empty());
    assert_eq!(
        fl::sha256_file(&origin.join(".nvim-forge.json")),
        origin_sha,
        "origin old sample untouched"
    );

    fl::record_j_evidence(
        "J14",
        "old-basic-50def55-upgrade",
        &json!({
            "source_commit": commit_sha,
            "origin_module_loaded_from_extracted_src": true,
            "origin_had_no_variant_or_managed_toml": true,
            "preview_zero_diff": true,
            "user_toml_preserved_bytes": true,
            "user_init_preserved_bytes": true,
            "user_readme_preserved_and_listed_migration_difference": true,
            "second_init_idempotent": true,
            "native_test_all_passed": true,
            "custom_editor_trigger_used": true,
            "clean_auto_trigger_delta": 1,
            "loaded_cockpit_path": clean_cockpit_src["path"],
            "cleanup_verified_external": true,
        }),
    );
    fl::record_j_evidence(
        "J14-J15",
        "upgraded-project-same-name-interference-joint",
        &json!({
            "interference_rejected": true,
            "interference_error": interference_err.chars().take(400).collect::<String>(),
            "zero_experiment_or_sandbox_dir_left_after_rejection": true,
            "user_config_bytes_unchanged": true,
            "restored_starts_with_same_trigger_count": true,
            "clean_loaded_path": clean_loaded["canonical"],
            "restored_loaded_path": restored_loaded["canonical"],
            "loaded_paths_identical_across_clean_and_restored": true,
            "cleanup_verified_external": true,
        }),
    );
    Ok(())
}

#[tokio::test]
async fn u4_ttl_expiry_and_disconnect_drop_reap_owned_group_members()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = tempfile::tempdir()?;
    let token = isolated
        .path()
        .to_string_lossy()
        .trim_end_matches('/')
        .to_string();
    let temp_env = [("TMPDIR", token.as_str())];
    let mut session =
        McpSession::start_with_options(&["--connect", "manual"], &temp_env, Some(isolated.path()))
            .await?;

    let spawn_bg = "os.execute('sleep 40 & echo $! > ttl_bg.pid'); local d = vim.uv.now() + 1500; while not vim.uv.fs_stat('ttl_bg.pid') and vim.uv.now() < d do vim.wait(10) end; return true";

    // 1. TTL expiry path reaps sandbox and group members (including Lua-spawned sleep).
    let c1 = raw_call(
        &mut session,
        "debug_sandbox",
        json!({ "action": "create", "mode": "minimal", "ttl_ms": 1000 }),
    )
    .await?;
    let id1 = c1["data"]["experiment_id"].as_str().unwrap().to_string();
    let pid1 = c1["data"]["pid"].as_u64().unwrap() as u32;
    let root1 = PathBuf::from(c1["data"]["private_root"].as_str().unwrap());
    let r1 = raw_call(
        &mut session,
        "debug_sandbox",
        json!({ "action": "run", "experiment_id": id1, "steps": [{ "type": "lua", "code": spawn_bg }] }),
    )
    .await?;
    assert_eq!(r1["data"]["verdict"], json!("pass"), "{r1}");
    let bg1: u32 = std::fs::read_to_string(root1.join("work/ttl_bg.pid"))?
        .trim()
        .parse()?;

    // Trigger idle reaping via list calls until closed/expired and directories removed.
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        let listed = raw_call(&mut session, "debug_sandbox", json!({ "action": "list" })).await?;
        let exps = listed["data"]["experiments"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let closed = exps
            .iter()
            .find(|e| e["experiment_id"] == json!(id1))
            .is_none_or(|e| {
                e["expired"] == json!(true)
                    || e["status"] == json!("expired")
                    || e["reclaimed"] == json!(true)
            });
        let dirs = sandbox_dirs(isolated.path())?;
        if closed && dirs.is_empty() {
            break;
        }
        if Instant::now() >= deadline {
            return Err(
                format!("TTL reaper did not reclaim group/dir: {listed}, dirs={dirs:?}").into(),
            );
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(!process_exists(pid1), "TTL sandbox leader still alive");
    for _ in 0..40 {
        if !process_exists(bg1) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        !process_exists(bg1),
        "TTL group background child {bg1} survived"
    );

    // 2. Server stdin EOF / Drop path reaps sandbox group and child too.
    let c2 = raw_call(
        &mut session,
        "debug_sandbox",
        json!({ "action": "create", "mode": "minimal" }),
    )
    .await?;
    let pid2 = c2["data"]["pid"].as_u64().unwrap() as u32;
    let root2 = PathBuf::from(c2["data"]["private_root"].as_str().unwrap());
    raw_call(
        &mut session,
        "debug_sandbox",
        json!({ "action": "run", "experiment_id": c2["data"]["experiment_id"], "steps": [{ "type": "lua", "code": spawn_bg }] }),
    )
    .await?;
    let bg2: u32 = std::fs::read_to_string(root2.join("work/ttl_bg.pid"))?
        .trim()
        .parse()?;
    assert!(process_exists(pid2) && process_exists(bg2));

    let status = session.close_stdin_and_wait().await?;
    assert!(status.success(), "server exit status: {status}");
    assert!(
        !process_exists(pid2),
        "Drop cleanup left sandbox process alive"
    );
    let mut bg2_gone = false;
    for _ in 0..40 {
        if !process_exists(bg2) {
            bg2_gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        bg2_gone,
        "Drop cleanup left group background child {bg2} alive"
    );
    assert!(
        sandbox_dirs(isolated.path())?.is_empty(),
        "Drop left sandbox dirs"
    );
    Ok(())
}

#[tokio::test]
async fn u8_compact_create_and_run_are_smaller_and_legacy_shape_preserved()
-> Result<(), Box<dyn std::error::Error>> {
    let isolated = tempfile::tempdir()?;
    let tmp = isolated.path().to_string_lossy().to_string();
    let temp_env = [("TMPDIR", tmp.as_str())];
    let mut session =
        McpSession::start_with_options(&["--connect", "manual"], &temp_env, Some(isolated.path()))
            .await?;

    // Ordinary fixture: create full vs create compact.
    let ord_args = json!({ "mode": "minimal" });
    let full = raw_call(
        &mut session,
        "debug_sandbox",
        json!({ "action": "create", "mode": "minimal" }),
    )
    .await?;
    let mut compact_args = ord_args;
    compact_args["action"] = json!("create");
    compact_args["compact"] = json!(true);
    let comp = raw_call(&mut session, "debug_sandbox", compact_args).await?;
    assert!(
        comp["data"]["plan"].is_null(),
        "compact create must omit full plan: {}",
        comp["data"]["plan"]
    );
    assert!(comp["data"]["capabilities"].is_object(), "{comp}");
    assert_eq!(comp["data"]["compact"], json!(true));
    let cap_occurrences = comp["data"]
        .to_string()
        .matches("\"capabilities\":")
        .count();
    assert_eq!(
        cap_occurrences, 1,
        "compact create must have exactly one capabilities block: {}",
        comp["data"]
    );
    let full_len = full["data"].to_string().len();
    let comp_len = comp["data"].to_string().len();
    assert!(
        comp_len + 500 < full_len,
        "compact ({comp_len}) must be meaningfully smaller than full ({full_len})"
    );

    // Legacy fields still present on default create; both experiments usable.
    assert!(full["data"]["plan"].is_object());
    assert!(full["data"]["capabilities"].is_object());
    let id_full = full["data"]["experiment_id"].as_str().unwrap().to_string();
    let id_comp = comp["data"]["experiment_id"].as_str().unwrap().to_string();

    // Run failure full vs compact on same sandbox (non-quarantining runtime error).
    let fail_code = "for i = 1, 6 do vim.cmd('echomsg ' .. vim.fn.string('u8 msg ' .. i)) end; error('u8 context body')";
    let full_run = raw_call(&mut session, "debug_sandbox", json!({
        "action": "run", "experiment_id": id_comp, "steps": [{ "type": "lua", "code": fail_code }]
    })).await?;
    let comp_run = raw_call(
        &mut session,
        "debug_sandbox",
        json!({
            "action": "run", "experiment_id": id_comp, "compact": true,
            "steps": [{ "type": "lua", "code": fail_code }]
        }),
    )
    .await?;
    let frun = &full_run["data"]["run"];
    let crun = &comp_run["data"]["run"];
    assert!(
        frun["steps"][0].get("context").is_some(),
        "full run keeps per-step context"
    );
    assert!(
        frun["failure_context"]["relations_policy"].is_string(),
        "full run keeps policy template"
    );
    assert!(
        crun["steps"][0].get("context").is_none(),
        "compact run omits per-step duplicate context"
    );
    assert_eq!(
        crun["failure_context"]["error_type"],
        json!("runtime_error")
    );
    assert_eq!(crun["failure_context"]["causal_inference"], json!(false));
    assert!(crun["failure_context"]["gap_codes"].is_array());
    assert!(crun["failure_context"]["lua_messages"].is_array());
    assert_eq!(crun["verdict"], json!("invalid"));
    assert_eq!(crun["completed"], json!(false));
    let frun_len = full_run["data"].to_string().len();
    let crun_len = comp_run["data"].to_string().len();
    assert!(
        crun_len < frun_len,
        "compact run ({crun_len}) must be smaller than full run ({frun_len})"
    );

    // Managed fixture comparison when local preflight allows (Neovim >=0.13 + rxlua).
    let project = common::cockpit::DemoProject::new(isolated.path(), "u8-managed")?;
    let managed_spec = json!({
        "mode": "custom", "plugin_source": "link", "ui_backend": "persistent",
        "managed": { "target": project.path }
    });
    let plan = raw_call(
        &mut session,
        "debug_sandbox",
        json!({
            "action": "plan", "mode": managed_spec["mode"], "plugin_source": "link",
            "ui_backend": "persistent", "managed": managed_spec["managed"]
        }),
    )
    .await?;
    let preflight_ok = plan["data"]["plan"]["managed"]["preflight_ok"]
        .as_bool()
        .unwrap_or(false);
    if preflight_ok {
        let digest = plan["data"]["plan"]["trust_digest"]
            .as_str()
            .unwrap()
            .to_string();
        let mf_full = raw_call(
            &mut session,
            "debug_sandbox",
            json!({
                "mode": "custom", "plugin_source": "link", "ui_backend": "persistent",
                "managed": managed_spec["managed"], "action": "create",
                "confirm_trusted": true, "trust_digest": digest
            }),
        )
        .await?;
        let mf_comp = raw_call(
            &mut session,
            "debug_sandbox",
            json!({
                "mode": "custom", "plugin_source": "link", "ui_backend": "persistent",
                "managed": managed_spec["managed"], "action": "create",
                "confirm_trusted": true, "trust_digest": digest, "compact": true
            }),
        )
        .await?;
        assert!(
            mf_full["data"]["managed"].get("capabilities").is_some(),
            "legacy managed full summary kept"
        );
        assert!(mf_full["data"]["plan"].is_object());
        assert!(mf_comp["data"]["plan"].is_null(), "{mf_comp}");
        assert_eq!(
            mf_comp["data"]["managed"]["capabilities"],
            Value::Null,
            "{mf_comp}"
        );
        assert!(mf_comp["data"]["managed"]["name"].is_string(), "{mf_comp}");
        assert!(
            mf_comp["data"]["managed"]["resource_version"].is_string(),
            "{mf_comp}"
        );
        assert!(
            mf_comp["data"]["managed"]["preflight_ok"].is_boolean(),
            "{mf_comp}"
        );
        assert_eq!(
            mf_comp["data"]
                .to_string()
                .matches("\"capabilities\":")
                .count(),
            1,
            "managed compact must have one capabilities block: {}",
            mf_comp["data"]
        );
        assert!(mf_comp["data"].to_string().len() < mf_full["data"].to_string().len());
        for exp in [
            mf_full["data"]["experiment_id"].as_str().unwrap(),
            mf_comp["data"]["experiment_id"].as_str().unwrap(),
        ] {
            raw_call(
                &mut session,
                "debug_sandbox",
                json!({ "action": "destroy", "experiment_id": exp }),
            )
            .await?;
        }
    } else {
        eprintln!(
            "managed compact comparison skipped: managed preflight not available on this host"
        );
    }

    raw_call(
        &mut session,
        "debug_sandbox",
        json!({ "action": "destroy", "experiment_id": id_full }),
    )
    .await?;
    raw_call(
        &mut session,
        "debug_sandbox",
        json!({ "action": "destroy", "experiment_id": id_comp }),
    )
    .await?;
    let _ = session.close_stdin_and_wait().await?;
    Ok(())
}
