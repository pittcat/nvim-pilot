//! Shared harness for managed Cockpit integration scenarios (Plan 3).
//!
//! Every scenario gets its own isolated TMPDIR, XDG_DATA_HOME, disposable
//! project copy and MCP server process. Edits to target files are performed
//! from Rust outside the sandbox process.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::McpSession;

pub struct Isolated {
    _temp: tempfile::TempDir,
    pub tmp_root: PathBuf,
    pub data_root: PathBuf,
}

impl Isolated {
    pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let tmp_root = temp.path().to_path_buf();
        let data_root = tmp_root.join("data");
        fs::create_dir_all(&data_root)?;
        Ok(Self {
            _temp: temp,
            tmp_root,
            data_root,
        })
    }
}

pub struct DemoProject {
    pub path: PathBuf,
}

impl DemoProject {
    pub fn new(parent: &Path, name: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("cockpit")
            .join("demo_project");
        let path = parent.join(name);
        copy_dir(&fixture, &path)?;
        Ok(Self { path })
    }

    pub fn copy(&self, parent: &Path, name: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let path = parent.join(name);
        copy_dir(&self.path, &path)?;
        Ok(Self { path })
    }

    pub fn set_title(&self, title: &str) -> Result<(), Box<dyn std::error::Error>> {
        let path = self.path.join("lua/demo_panel/init.lua");
        let source = fs::read_to_string(&path)?;
        let mut replaced = false;
        let lines: Vec<String> = source
            .lines()
            .map(|line| {
                if !replaced && line.starts_with("M.default_title =") {
                    replaced = true;
                    format!("M.default_title = {title:?}")
                } else {
                    line.to_string()
                }
            })
            .collect();
        if !replaced {
            return Err("M.default_title marker missing in fixture".into());
        }
        fs::write(&path, format!("{}\n", lines.join("\n")))?;
        Ok(())
    }

    pub fn write_ui(
        &self,
        counter_prefix: &str,
        revision: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        fs::write(
            self.path.join("lua/demo_panel/ui.lua"),
            format!(
                "local M = {{}}\n\nfunction M.format_counter(count)\n  return {counter_prefix:?} .. tostring(count)\nend\n\nfunction M.revision_label()\n  return {revision:?}\nend\n\nreturn M\n"
            ),
        )?;
        Ok(())
    }

    pub fn write_atomic(
        &self,
        relative: &str,
        content: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let target = self.path.join(relative);
        let parent = target.parent().ok_or("path has no parent")?;
        fs::create_dir_all(parent)?;
        let temp = parent.join(format!(
            ".{}.tmp-{}",
            target
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file".to_string()),
            std::process::id()
        ));
        fs::write(&temp, content)?;
        fs::rename(&temp, &target)?;
        Ok(())
    }

    pub fn append_init(&self, code: &str) -> Result<(), Box<dyn std::error::Error>> {
        let path = self.path.join("lua/demo_panel/init.lua");
        let source = fs::read_to_string(&path)?;
        let marker = "\nreturn M\n";
        let replaced = match source.rfind(marker) {
            Some(index) => format!("{}{}{}", &source[..index], code, marker),
            None => format!("{source}{code}\n"),
        };
        fs::write(&path, replaced)?;
        Ok(())
    }

    pub fn replace_in_init(
        &self,
        search: &str,
        replacement: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        write_replace(
            &self.path.join("lua/demo_panel/init.lua"),
            search,
            replacement,
        )
    }

    pub fn write_config_trigger(&self, trigger: &str) -> Result<(), Box<dyn std::error::Error>> {
        write_replace(
            &self.path.join("nvim-pilot.toml"),
            "trigger = \"agent\"",
            &format!("trigger = {trigger:?}"),
        )
    }

    pub fn file_text(&self, relative: &str) -> Result<String, Box<dyn std::error::Error>> {
        Ok(fs::read_to_string(self.path.join(relative))?)
    }

    pub fn module_text(&self) -> Result<String, Box<dyn std::error::Error>> {
        self.file_text("lua/demo_panel/init.lua")
    }
}

pub fn copy_dir(source: &Path, dest: &Path) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let from = entry.path();
        let to = dest.join(entry.file_name());
        let meta = fs::symlink_metadata(&from)?;
        if meta.file_type().is_symlink() {
            return Err(format!("fixture must not contain symlinks: {}", from.display()).into());
        }
        if meta.is_dir() {
            copy_dir(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

pub fn write_replace(
    path: &Path,
    search: &str,
    replacement: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let text = fs::read_to_string(path)?;
    let updated = if text.contains(search) {
        text.replacen(search, replacement, 1)
    } else {
        text
    };
    fs::write(path, updated)?;
    Ok(())
}

pub async fn start_session(isolated: &Isolated) -> Result<McpSession, Box<dyn std::error::Error>> {
    let tmp = isolated.tmp_root.to_string_lossy().into_owned();
    let data = isolated.data_root.to_string_lossy().into_owned();
    let envs = [("TMPDIR", tmp.as_str()), ("XDG_DATA_HOME", data.as_str())];
    let session = McpSession::start_with_options(&["--connect", "manual"], &envs, None).await?;
    Ok(session)
}

/// Call a tool and return its JSON payload (or a JSON error string).
pub async fn tool_call(
    session: &mut McpSession,
    name: &str,
    arguments: Value,
) -> Result<Value, String> {
    match session.call_response(name, arguments).await {
        Ok(value) => {
            if let Some(error) = value.get("error") {
                return Err(error.to_string());
            }
            let text = value
                .pointer("/result/content/0/text")
                .and_then(Value::as_str)
                .unwrap_or("");
            Ok(serde_json::from_str(text).unwrap_or(value))
        }
        Err(message) => Err(message),
    }
}

pub fn error_type(error: &str) -> String {
    serde_json::from_str::<Value>(error)
        .ok()
        .and_then(|value| {
            value
                .pointer("/data/error_type")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| error.to_string())
}

pub fn is_error(error: &str, expected: &str) -> bool {
    error.contains(expected) || error_type(error) == expected
}

pub async fn debug_sandbox(session: &mut McpSession, arguments: Value) -> Result<Value, String> {
    tool_call(session, "debug_sandbox", arguments).await
}

pub async fn plan_and_create_managed(
    session: &mut McpSession,
    project: &Path,
    options: Value,
) -> Result<Value, String> {
    let mut plan_args = json!({
        "action": "plan",
        "mode": "custom",
        "plugin_source": "link",
        "ui_backend": "persistent",
        "rows": 30,
        "cols": 100,
        "managed": { "target": project },
        "confirm_trusted": true,
        "allow_network": false,
    });
    merge_object(&mut plan_args, &options);
    let plan = debug_sandbox(session, plan_args).await?;
    let digest = plan
        .pointer("/data/plan/trust_digest")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("plan missing trust_digest: {plan}"))?
        .to_string();
    let mut create_args = json!({
        "action": "create",
        "mode": "custom",
        "plugin_source": "link",
        "ui_backend": "persistent",
        "rows": 30,
        "cols": 100,
        "managed": { "target": project },
        "confirm_trusted": true,
        "trust_digest": digest,
        "allow_network": false,
    });
    merge_object(&mut create_args, &options);
    debug_sandbox(session, create_args).await
}

fn merge_object(target: &mut Value, extra: &Value) {
    if let (Some(base), Some(extra)) = (target.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            base.insert(key.clone(), value.clone());
        }
    }
}

pub fn experiment_id(created: &Value) -> Result<String, String> {
    created
        .pointer("/data/experiment_id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("create response lacks experiment_id: {created}"))
}

pub fn experiment_pid(created: &Value) -> Result<u32, String> {
    created
        .pointer("/data/pid")
        .and_then(Value::as_u64)
        .and_then(|pid| u32::try_from(pid).ok())
        .ok_or_else(|| format!("create response lacks pid: {created}"))
}

pub fn private_root(created: &Value) -> Result<String, String> {
    created
        .pointer("/data/private_root")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("create response lacks private_root: {created}"))
}

pub async fn destroy(session: &mut McpSession, experiment_id: &str) -> Result<Value, String> {
    debug_sandbox(
        session,
        json!({"action": "destroy", "experiment_id": experiment_id}),
    )
    .await
}

pub async fn destroy_clean(session: &mut McpSession, experiment_id: &str) -> Result<(), String> {
    let destroyed = destroy(session, experiment_id).await?;
    if destroyed.pointer("/data/status").and_then(Value::as_str) != Some("closed") {
        return Err(format!("destroy did not close experiment: {destroyed}"));
    }
    if destroyed
        .pointer("/data/cleanup/process_reaped")
        .and_then(Value::as_bool)
        != Some(true)
    {
        return Err(format!("destroy did not reap process: {destroyed}"));
    }
    if destroyed
        .pointer("/data/cleanup/directory_removed")
        .and_then(Value::as_bool)
        != Some(true)
    {
        return Err(format!("destroy did not remove directory: {destroyed}"));
    }
    Ok(())
}

pub async fn cockpit(session: &mut McpSession, arguments: Value) -> Result<Value, String> {
    tool_call(session, "cockpit", arguments).await
}

pub async fn cockpit_status(
    session: &mut McpSession,
    experiment_id: &str,
    target: Option<&str>,
) -> Result<Value, String> {
    let mut args = json!({"action": "status", "experiment_id": experiment_id});
    if let Some(target) = target {
        args["target"] = json!(target);
    }
    let response = cockpit(session, args).await?;
    Ok(response["status"].clone())
}

#[allow(clippy::too_many_arguments)]
pub async fn iterate(
    session: &mut McpSession,
    experiment_id: &str,
    target: &str,
    request_id: &str,
    marker: &str,
    visible_marker: Option<&str>,
    base_run_id: Option<u64>,
    timeout_ms: Option<u64>,
) -> Result<Value, String> {
    let mut args = json!({
        "action": "iterate",
        "experiment_id": experiment_id,
        "target": target,
        "request_id": request_id,
        "marker": marker,
    });
    if let Some(visible) = visible_marker {
        args["visible_marker"] = json!(visible);
    }
    if let Some(base) = base_run_id {
        args["base_run_id"] = json!(base);
    }
    if let Some(timeout) = timeout_ms {
        args["timeout_ms"] = json!(timeout);
    }
    cockpit(session, args).await
}

pub async fn run_steps(
    session: &mut McpSession,
    experiment_id: &str,
    steps: Value,
    timeout_ms: u64,
) -> Result<Value, String> {
    debug_sandbox(
        session,
        json!({
            "action": "run",
            "experiment_id": experiment_id,
            "steps": steps,
            "timeout_ms": timeout_ms,
        }),
    )
    .await
}

pub async fn lua_eval(
    session: &mut McpSession,
    experiment_id: &str,
    code: &str,
) -> Result<Value, String> {
    let response = run_steps(
        session,
        experiment_id,
        json!([{ "type": "lua", "code": code }]),
        5000,
    )
    .await?;
    let step = response
        .pointer("/data/run/steps/0")
        .cloned()
        .ok_or_else(|| format!("run response missing step: {response}"))?;
    if step.get("status").and_then(Value::as_str) != Some("ok") {
        return Err(format!("lua step failed: {step}"));
    }
    Ok(step
        .pointer("/result/returned")
        .cloned()
        .unwrap_or(Value::Null))
}

pub async fn events_after(
    session: &mut McpSession,
    experiment_id: &str,
    after_seq: u64,
) -> Result<Value, String> {
    cockpit(
        session,
        json!({
            "action": "events",
            "experiment_id": experiment_id,
            "after_seq": after_seq,
            "limit": 100,
        }),
    )
    .await
}

pub async fn resources(
    session: &mut McpSession,
    experiment_id: &str,
    target: &str,
) -> Result<Value, String> {
    let response = cockpit(
        session,
        json!({"action": "resources", "experiment_id": experiment_id, "target": target}),
    )
    .await?;
    Ok(response["snapshot"].clone())
}

pub async fn list_experiments(session: &mut McpSession) -> Result<Vec<Value>, String> {
    let response = debug_sandbox(session, json!({"action": "list"})).await?;
    Ok(response
        .pointer("/data/experiments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

pub fn process_alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

pub fn sandbox_dirs(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("nvim-pilot-dbg-")
                {
                    found.push(path);
                } else {
                    stack.push(path);
                }
            }
        }
    }
    found
}

pub fn has_sandbox_dir(root: &Path) -> bool {
    !sandbox_dirs(root).is_empty()
}

pub fn wait_until<F: FnMut() -> bool>(timeout: Duration, mut condition: F) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    condition()
}
