//! Managed iteration verification shared by MCP `cockpit` actions and the
//! explicit CLI `dev --managed` session (Plan 2 U4).
//!
//! One iteration submits a single managed reload, waits for the exact run
//! record with a bounded deadline, records the resource diff, checks the
//! business probe marker, optionally asserts the visible marker on one new
//! frame, and stores an idempotent result keyed by experiment, target and
//! request id. Retries with the same request id return the recorded result
//! (or an explicit unknown/expired error) and never replay the reload.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rmcp::{
    ErrorData as McpError, handler::server::wrapper::Parameters, model::CallToolResult, schemars,
    tool, tool_router,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};
use tracing::instrument;

use crate::resources::sha256_hex;
use crate::server::core::NvimPilotServer;

use super::replay::{Step, run_steps};
use super::sandbox::{ManagedSpec, PluginSource, Sandbox, SandboxMode, SandboxSpec, UiBackend};

/// How long completed iteration records remain available for idempotent
/// lookups before returning an explicit expired/unknown error.
pub const ITERATION_RECORD_TTL: Duration = Duration::from_secs(30 * 60);
/// Maximum retained iteration records per session before the oldest completed
/// record is evicted into the expired-request set.
pub const MAX_ITERATION_RECORDS: usize = 256;
/// Default deadline for one iteration (wait for run terminal status).
pub const DEFAULT_ITERATION_TIMEOUT_MS: u64 = 5_000;
/// Maximum iteration deadline.
pub const MAX_ITERATION_TIMEOUT_MS: u64 = 30_000;

/// Structured error returned by cockpit helpers.
#[derive(Debug, Clone)]
pub struct CockpitError {
    pub code: &'static str,
    pub message: String,
    pub details: Option<Value>,
}

impl CockpitError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            details: None,
        }
    }

    fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    fn into_mcp(self) -> McpError {
        let mut data = json!({ "error_type": self.code });
        if let Some(details) = self.details
            && let (Some(target), Some(extra)) = (data.as_object_mut(), details.as_object())
        {
            for (key, value) in extra {
                target.insert(key.clone(), value.clone());
            }
        }
        McpError::invalid_request(format!("{}: {}", self.code, self.message), Some(data))
    }
}

/// Parameters for one bounded iteration.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct IterateParams {
    /// Cockpit target name.
    pub target: String,
    /// Idempotency key for this iteration request (unique per operation).
    pub request_id: String,
    /// Expected business/version marker in the target's snapshot probe.
    pub marker: String,
    /// Optional expected visible marker on one newly produced UI frame.
    #[serde(default)]
    pub visible_marker: Option<String>,
    /// Optional baseline last_run_id; reject when the current last run differs.
    #[serde(default)]
    pub base_run_id: Option<u64>,
    /// Bounded wait for the run terminal record in milliseconds.
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

impl IterateParams {
    fn timeout(&self) -> Duration {
        Duration::from_millis(
            self.timeout_ms
                .unwrap_or(DEFAULT_ITERATION_TIMEOUT_MS)
                .clamp(100, MAX_ITERATION_TIMEOUT_MS),
        )
    }

    fn validate(&self) -> Result<(), CockpitError> {
        if self.target.trim().is_empty() || self.target.len() > 128 {
            return Err(CockpitError::new(
                "invalid_parameter",
                "target must be a short non-empty name",
            ));
        }
        if self.request_id.trim().is_empty() || self.request_id.len() > 256 {
            return Err(CockpitError::new(
                "invalid_parameter",
                "request_id must be a non-empty string up to 256 characters",
            ));
        }
        if self.marker.is_empty() || self.marker.len() > 512 {
            return Err(CockpitError::new(
                "invalid_parameter",
                "marker must be a non-empty string up to 512 characters",
            ));
        }
        if let Some(visible) = &self.visible_marker
            && (visible.is_empty() || visible.len() > 512)
        {
            return Err(CockpitError::new(
                "invalid_parameter",
                "visible_marker must be a non-empty string up to 512 characters",
            ));
        }
        Ok(())
    }

    fn digest(&self) -> String {
        let value = json!({
            "target": self.target,
            "request_id": self.request_id,
            "marker": self.marker,
            "visible_marker": self.visible_marker,
            "base_run_id": self.base_run_id,
            "timeout_ms": self.timeout_ms,
        });
        sha256_hex(canonical_json(&value).as_bytes())
    }
}

fn canonical_json(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .iter()
                .map(|key| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(key).unwrap_or_default(),
                        canonical_json(&map[*key])
                    )
                })
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(canonical_json).collect();
            format!("[{}]", parts.join(","))
        }
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

#[derive(Debug, Clone)]
struct IterationRecord {
    digest: String,
    in_progress: bool,
    completed: Option<Value>,
    completed_at: Option<Instant>,
}

/// Session-scoped idempotency registry and per-target serialization locks.
///
/// Evicted or TTL-expired keys stay in `expired` for the lifetime of this
/// session-scoped registry so a previously submitted request_id can never be
/// admitted as a fresh execution after tombstone eviction.
#[derive(Debug)]
pub struct CockpitRegistry {
    ttl: Duration,
    max_records: usize,
    records: Mutex<HashMap<String, IterationRecord>>,
    expired: Mutex<HashSet<String>>,
    locks: Mutex<HashMap<String, Arc<AsyncMutex<()>>>>,
}

impl Default for CockpitRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl CockpitRegistry {
    pub fn new() -> Self {
        Self::with_limits(ITERATION_RECORD_TTL, MAX_ITERATION_RECORDS)
    }

    pub fn with_limits(ttl: Duration, max_records: usize) -> Self {
        Self {
            ttl,
            max_records: max_records.max(1),
            records: Mutex::new(HashMap::new()),
            expired: Mutex::new(HashSet::new()),
            locks: Mutex::new(HashMap::new()),
        }
    }

    fn prune_locked(&self, records: &mut HashMap<String, IterationRecord>) {
        let expired_keys: Vec<String> = records
            .iter()
            .filter(|(_, record)| {
                !record.in_progress
                    && record
                        .completed_at
                        .is_some_and(|completed_at| completed_at.elapsed() >= self.ttl)
            })
            .map(|(key, _)| key.clone())
            .collect();
        if expired_keys.is_empty() {
            return;
        }
        let mut expired = self.expired.lock().expect("cockpit expired set");
        for key in expired_keys {
            records.remove(&key);
            expired.insert(key);
        }
    }

    fn lookup_result(&self, key: &str) -> Result<Option<(String, Value)>, CockpitError> {
        let mut records = self.records.lock().expect("cockpit registry");
        self.prune_locked(&mut records);
        if let Some(record) = records.get(key) {
            if record.in_progress {
                return Err(CockpitError::new(
                    "request_in_progress",
                    "an iteration with this request_id is still running in this session",
                ));
            }
            if let Some(outcome) = &record.completed {
                return Ok(Some((record.digest.clone(), outcome.clone())));
            }
        }
        let expired = self.expired.lock().expect("cockpit expired set");
        if expired.contains(key) {
            return Err(CockpitError::new(
                "request_expired",
                "the recorded result for this request_id expired or was evicted; inspect status/run before retrying with a new request_id (automatic replay refused)",
            ));
        }
        Ok(None)
    }

    fn begin(&self, key: &str, digest: &str) -> Result<Option<Value>, CockpitError> {
        let mut records = self.records.lock().expect("cockpit registry");
        self.prune_locked(&mut records);
        if let Some(record) = records.get(key) {
            if record.digest != digest {
                return Err(CockpitError::new(
                    "request_conflict",
                    "request_id was already used with different parameters",
                ));
            }
            if record.in_progress {
                return Err(CockpitError::new(
                    "request_in_progress",
                    "an iteration with this request_id is still running in this session",
                ));
            }
            return Ok(record.completed.clone());
        }
        {
            let expired = self.expired.lock().expect("cockpit expired set");
            if expired.contains(key) {
                return Err(CockpitError::new(
                    "request_expired",
                    "the recorded result for this request_id expired or was evicted; inspect status/run before retrying with a new request_id (automatic replay refused)",
                ));
            }
        }
        while records.len() >= self.max_records {
            let oldest = records
                .iter()
                .filter(|(_, record)| !record.in_progress && record.completed.is_some())
                .min_by_key(|(_, record)| record.completed_at)
                .map(|(key, _)| key.clone());
            match oldest {
                Some(key) => {
                    records.remove(&key);
                    self.expired
                        .lock()
                        .expect("cockpit expired set")
                        .insert(key);
                }
                None => {
                    return Err(CockpitError::new(
                        "registry_full",
                        "too many in-progress iterations in this session",
                    ));
                }
            }
        }
        records.insert(
            key.to_string(),
            IterationRecord {
                digest: digest.to_string(),
                in_progress: true,
                completed: None,
                completed_at: None,
            },
        );
        Ok(None)
    }

    fn complete(&self, key: &str, digest: &str, outcome: Value) {
        let mut records = self.records.lock().expect("cockpit registry");
        if let Some(record) = records.get_mut(key)
            && record.digest == digest
        {
            record.in_progress = false;
            record.completed = Some(outcome);
            record.completed_at = Some(Instant::now());
        }
    }

    fn abort(&self, key: &str, digest: &str) {
        let mut records = self.records.lock().expect("cockpit registry");
        if let Some(record) = records.get(key)
            && record.digest == digest
            && record.in_progress
        {
            records.remove(key);
        }
    }

    fn try_target_lock(&self, key: &str) -> Result<OwnedMutexGuard<()>, CockpitError> {
        let lock = {
            let mut locks = self.locks.lock().expect("cockpit locks");
            locks
                .entry(key.to_string())
                .or_insert_with(|| Arc::new(AsyncMutex::new(())))
                .clone()
        };
        lock.try_lock_owned().map_err(|_| {
            CockpitError::new(
                "target_busy",
                "another iteration or reload is already running for this experiment target",
            )
        })
    }
}

/// Outcome of one iteration request.
#[derive(Debug, Clone)]
struct RunSnapshot {
    run: Value,
    terminal: bool,
    target_state: Option<String>,
    resources: Value,
    events_seq: Option<u64>,
    runs_count: u64,
    last_run_id: Option<u64>,
}

fn while_running(state: &Value) -> bool {
    state
        .get("run")
        .and_then(|run| run.get("status"))
        .and_then(Value::as_str)
        .is_none_or(|status| status == "running")
}

fn decode_lua_json(value: Value) -> Value {
    match value {
        Value::String(text) => serde_json::from_str(&text).unwrap_or(Value::Null),
        other => other,
    }
}

async fn eval_json(
    sandbox: &Sandbox,
    lua: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, CockpitError> {
    let value = sandbox
        .eval(lua, &params, timeout)
        .await
        .map_err(|error| CockpitError::new("cockpit_eval_failed", error))?;
    Ok(decode_lua_json(value))
}

const COCKPIT_STATUS_LUA: &str = r#"
local params = vim.json.decode(...)
local ok, cockpit = pcall(require, "nvim-pilot.cockpit")
if not ok then
  return vim.json.encode({ available = false, error = tostring(cockpit) })
end
local status = cockpit.status()
local events = require("nvim-pilot.cockpit.events").stats()
local targets = {}
for name, target in pairs(status.targets or {}) do
  targets[name] = {
    state = target.state,
    generation = target.generation,
    revision = target.revision,
    last_run_id = target.last_run_id,
    running_run_id = target.running_run_id,
    watch = target.watch,
    watch_enabled = target.watch_enabled,
    auto_reload_disabled = target.auto_reload_disabled,
    active_resources = target.active_resources,
    last_failure = target.last_failure,
  }
end
local out = {
  available = true,
  initialized = status.initialized,
  enabled = status.enabled,
  shutdown = status.shutdown,
  targets = targets,
  runs = status.runs,
  resources = status.resources,
  events = { seq = events.seq, emitted = events.emitted, queue_dropped = events.queue_dropped },
  blackbox = status.blackbox,
  target_name = params.target,
}
if params.target and status.targets and status.targets[params.target] then
  out.target_running_run_id = status.targets[params.target].running_run_id
end
return vim.json.encode(out)
"#;

const COCKPIT_RUN_LUA: &str = r#"
local params = vim.json.decode(...)
local ok, cockpit = pcall(require, "nvim-pilot.cockpit")
if not ok then
  return vim.json.encode({ available = false, error = tostring(cockpit) })
end
local runs_mod = require("nvim-pilot.cockpit.runs")
local run = cockpit.runs.get(params.run_id)
if not run or run.found == false then
  return vim.json.encode({ available = true, found = false, run = run, reason = "not_found" })
end
if params.target and run.target ~= params.target then
  return vim.json.encode({
    available = true,
    found = true,
    error = "target_mismatch",
    reason = "target_mismatch",
    requested_target = params.target,
    run_target = run.target,
    run_id = run.run_id,
  })
end
local status = cockpit.status()
local events = require("nvim-pilot.cockpit.events").stats()
local target = params.target and status.targets and status.targets[params.target] or nil
local snapshot = nil
if params.target then
  snapshot = require("nvim-pilot.cockpit.resources").snapshot(params.target)
end
local business_probe = nil
if params.include_business ~= false then
  business_probe = runs_mod.probe(params.run_id, {
    target = params.target or run.target,
    generation = run.generation,
    revision = run.revision,
    entry = target and target.entry or nil,
  })
end
local now_ns = string.format("%.0f", (vim.uv or vim.loop).hrtime())
return vim.json.encode({
  available = true,
  found = true,
  run = run,
  business_probe = business_probe,
  target = target and {
    state = target.state,
    generation = target.generation,
    revision = target.revision,
    last_run_id = target.last_run_id,
    last_failure = target.last_failure,
    active_resources = target.active_resources,
  } or nil,
  target_source = "current_live_status",
  target_sampled_at_ns = now_ns,
  resources = snapshot,
  resources_source = params.target and "current_live_resources" or nil,
  resources_sampled_at_ns = params.target and now_ns or nil,
  events = { seq = events.seq, emitted = events.emitted },
  runs_count = status.runs and status.runs.count or 0,
})
"#;

const COCKPIT_RELOAD_LUA: &str = r#"
local params = vim.json.decode(...)
local ok, cockpit = pcall(require, "nvim-pilot.cockpit")
if not ok then
  return vim.json.encode({ ok = false, reason = "cockpit_unavailable: " .. tostring(cockpit) })
end
local run_id, result = cockpit.reload(params.target)
if not run_id then
  return vim.json.encode({ ok = false, reason = tostring(result) })
end
return vim.json.encode({ ok = true, run_id = run_id, result = result })
"#;

const COCKPIT_RESOURCE_DIFF_LUA: &str = r#"
local params = vim.json.decode(...)
local resources = require("nvim-pilot.cockpit.resources")
local ok, diff = pcall(resources.diff, vim.json.decode(params.before), vim.json.decode(params.after))
if not ok then
  return vim.json.encode({ error = tostring(diff) })
end
return vim.json.encode(diff)
"#;

const COCKPIT_EVENTS_LUA: &str = r#"
local params = vim.json.decode(...)
local ok, events = pcall(require, "nvim-pilot.cockpit.events")
if not ok then
  return vim.json.encode({ error = tostring(events) })
end
local opts = { after_seq = params.after_seq or 0, limit = params.limit or 100 }
if type(params.kind) == "string" and params.kind ~= "" then opts.kind = params.kind end
return vim.json.encode(events.query(opts))
"#;

async fn cockpit_status_value(
    sandbox: &Sandbox,
    target: Option<&str>,
    timeout: Duration,
) -> Result<Value, CockpitError> {
    let value = eval_json(
        sandbox,
        COCKPIT_STATUS_LUA,
        json!({ "target": target }),
        timeout,
    )
    .await?;
    if value.get("available").and_then(Value::as_bool) != Some(true) {
        return Err(CockpitError::new(
            "cockpit_unavailable",
            value
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("embedded Cockpit is not available in this experiment"),
        ));
    }
    Ok(value)
}

async fn cockpit_resources_value(
    sandbox: &Sandbox,
    target: &str,
    timeout: Duration,
) -> Result<Value, CockpitError> {
    let status = cockpit_status_value(sandbox, Some(target), timeout).await?;
    if !status
        .get("targets")
        .and_then(|targets| targets.get(target))
        .is_some()
    {
        return Err(CockpitError::new(
            "unknown_target",
            format!("target {target:?} is not configured in this experiment"),
        ));
    }
    let snapshot = eval_json(
        sandbox,
        r#"
local params = vim.json.decode(...)
local ok, resources = pcall(require, "nvim-pilot.cockpit.resources")
if not ok then return vim.json.encode({ error = tostring(resources) }) end
return vim.json.encode(resources.snapshot(params.target))
"#,
        json!({ "target": target }),
        timeout,
    )
    .await?;
    Ok(snapshot)
}

async fn cockpit_run_value(
    sandbox: &Sandbox,
    run_id: u64,
    target: Option<&str>,
    timeout: Duration,
) -> Result<Value, CockpitError> {
    let value = eval_json(
        sandbox,
        COCKPIT_RUN_LUA,
        json!({ "run_id": run_id, "target": target }),
        timeout,
    )
    .await?;
    if value.get("available").and_then(Value::as_bool) != Some(true) {
        return Err(CockpitError::new(
            "cockpit_unavailable",
            value
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("embedded Cockpit is not available in this experiment"),
        ));
    }
    if value.get("error").and_then(Value::as_str) == Some("target_mismatch") {
        return Err(CockpitError::new(
            "target_mismatch",
            format!(
                "run {run_id} belongs to target {:?}, not requested target {:?}",
                value.get("run_target").and_then(Value::as_str),
                target
            ),
        ));
    }
    if value.get("found").and_then(Value::as_bool) == Some(false)
        || value.get("run").is_none_or(Value::is_null)
    {
        return Err(CockpitError::new(
            "unknown_run",
            format!(
                "run {run_id} was not found or was evicted from this experiment's retained run history"
            ),
        ));
    }
    Ok(value)
}

async fn cockpit_events_value(
    sandbox: &Sandbox,
    after_seq: u64,
    kind: Option<&str>,
    limit: usize,
    timeout: Duration,
) -> Result<Value, CockpitError> {
    let value = eval_json(
        sandbox,
        COCKPIT_EVENTS_LUA,
        json!({
            "after_seq": after_seq,
            "kind": kind,
            "limit": limit.clamp(1, 500),
        }),
        timeout,
    )
    .await?;
    if let Some(error) = value.get("error").and_then(Value::as_str) {
        return Err(CockpitError::new("cockpit_unavailable", error));
    }
    Ok(value)
}

fn marker_in_value(value: &Value, marker: &str) -> bool {
    match value {
        Value::String(text) => text.contains(marker),
        Value::Array(items) => items.iter().any(|item| marker_in_value(item, marker)),
        Value::Object(map) => map.values().any(|item| marker_in_value(item, marker)),
        _ => false,
    }
}

fn batch_digest(root: &Path) -> Result<String, CockpitError> {
    let mut files: Vec<PathBuf> = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|error| {
            CockpitError::new(
                "batch_unavailable",
                format!("cannot inspect managed target for batch digest: {error}"),
            )
        })?;
        for entry in entries {
            let entry = entry.map_err(|error| {
                CockpitError::new(
                    "batch_unavailable",
                    format!("cannot inspect target entry: {error}"),
                )
            })?;
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if matches!(name.as_ref(), ".git" | ".lux" | "node_modules" | "target") {
                continue;
            }
            let metadata = std::fs::symlink_metadata(&path).map_err(|error| {
                CockpitError::new(
                    "batch_unavailable",
                    format!("cannot inspect target file: {error}"),
                )
            })?;
            if metadata.file_type().is_symlink() {
                continue;
            }
            if metadata.is_dir() {
                stack.push(path);
            } else if metadata.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    if files.len() > 5000 {
        return Err(CockpitError::new(
            "batch_unavailable",
            "managed target has too many files for a bounded batch digest",
        ));
    }
    let mut bytes: Vec<u8> = Vec::new();
    for path in files {
        let relative = path.strip_prefix(root).unwrap_or(&path);
        bytes.extend_from_slice(relative.to_string_lossy().as_bytes());
        bytes.push(0);
        let data = std::fs::read(&path).map_err(|error| {
            CockpitError::new(
                "batch_unavailable",
                format!("cannot read target file: {error}"),
            )
        })?;
        if bytes.len() + data.len() > 32 * 1024 * 1024 {
            return Err(CockpitError::new(
                "batch_unavailable",
                "managed target exceeds the bounded batch digest limit",
            ));
        }
        bytes.extend_from_slice(&data);
        bytes.push(b'\n');
    }
    Ok(sha256_hex(&bytes))
}

fn extract_frame_id(report: &Value) -> Option<String> {
    report
        .get("steps")
        .and_then(Value::as_array)
        .and_then(|steps| steps.first())
        .and_then(|step| step.get("result"))
        .and_then(|result| result.get("frame_id"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

async fn capture_baseline_frame(sandbox: &Sandbox) -> Result<Option<String>, CockpitError> {
    let steps: Vec<Step> =
        serde_json::from_value(json!([{ "type": "screen" }])).map_err(|error| {
            CockpitError::new(
                "ui_unavailable",
                format!("cannot build screen step: {error}"),
            )
        })?;
    let report = run_steps(sandbox, &steps, Duration::from_secs(5))
        .await
        .to_json();
    Ok(extract_frame_id(&report))
}

async fn assert_visible_marker(
    sandbox: &Sandbox,
    marker: &str,
    baseline_frame: Option<&str>,
    remaining: Duration,
) -> Result<Value, String> {
    if remaining.as_millis() == 0 {
        return Err("marker assertion budget was exhausted before execution".to_string());
    }
    let timeout_ms = remaining.as_millis() as u64;
    let steps_value = json!([
        { "type": "screen_wait", "condition": "text_present", "text": marker, "timeout_ms": timeout_ms },
        { "type": "screen_assert", "frame_id": "step:0", "text": marker }
    ]);
    let steps: Vec<Step> = serde_json::from_value(steps_value)
        .map_err(|error| format!("cannot build UI assertion steps: {error}"))?;
    let report = run_steps(sandbox, &steps, remaining).await;
    let json = report.to_json();
    let frame_from_step = |index: usize| -> Option<String> {
        let result = json
            .get("steps")
            .and_then(Value::as_array)
            .and_then(|steps| steps.get(index))
            .and_then(|step| step.get("result"))?;
        result
            .get("matched_frame")
            .and_then(|frame| frame.get("frame_id"))
            .and_then(Value::as_str)
            .or_else(|| result.get("frame_id").and_then(Value::as_str))
            .map(str::to_string)
    };
    let frame_id = frame_from_step(0);
    let completed = report.completed;
    let stale = baseline_frame
        .zip(frame_id.as_deref())
        .is_some_and(|(baseline, current)| baseline == current);
    let matched = completed && frame_id.is_some() && !stale;
    let mut value = json!({
        "matched": matched,
        "completed": completed,
        "frame_id": frame_id,
        "baseline_frame_id": baseline_frame,
        "new_frame": !stale,
        "failed_index": json.get("failed_index"),
        "marker": marker,
        "steps": json.get("steps"),
    });
    if stale {
        if let Some(object) = value.as_object_mut() {
            object.insert("reason".to_string(), json!("stale_frame"));
        }
        return Err(serde_json::to_string(&value).unwrap_or_else(|_| "stale frame".to_string()));
    }
    if !completed {
        if let Some(object) = value.as_object_mut() {
            object.insert("reason".to_string(), json!("ui_assertion_failed"));
        }
        return Err(
            serde_json::to_string(&value).unwrap_or_else(|_| "ui assertion failed".to_string())
        );
    }
    Ok(value)
}

/// Run one bounded managed iteration against a sandbox target.
pub async fn iterate(
    sandbox: &Sandbox,
    registry: &CockpitRegistry,
    params: IterateParams,
) -> Result<Value, CockpitError> {
    params.validate()?;
    if sandbox.managed.is_none() {
        return Err(CockpitError::new(
            "not_managed",
            "cockpit iterate requires a managed experiment (debug_sandbox managed block)",
        ));
    }
    let actual_root = sandbox
        .managed
        .as_ref()
        .map(|managed| managed.target_actual_root.clone())
        .expect("checked managed");
    let digest = params.digest();
    let record_key = format!("{}:{}:{}", sandbox.id, params.target, params.request_id);
    if let Some((stored_digest, outcome)) = registry.lookup_result(&record_key)? {
        if stored_digest != digest {
            return Err(CockpitError::new(
                "request_conflict",
                "request_id was already used with different parameters",
            ));
        }
        let mut value = outcome;
        if let Some(object) = value.as_object_mut() {
            object.insert("deduplicated".to_string(), json!(true));
        }
        return Ok(value);
    }
    let lock_key = format!("{}:{}", sandbox.id, params.target);
    let _guard = registry.try_target_lock(&lock_key)?;
    // Re-check after taking the lock in case another request completed while
    // this one was waiting for a slot.
    if let Some(existing) = registry.begin(&record_key, &digest)? {
        let mut value = existing;
        if let Some(object) = value.as_object_mut() {
            object.insert("deduplicated".to_string(), json!(true));
        }
        return Ok(value);
    }
    let timeout = params.timeout();
    let started = Instant::now();
    let eval_timeout = timeout
        .min(Duration::from_secs(10))
        .max(Duration::from_millis(500));
    let trace_start = sandbox
        .trace_recorder()
        .filter(|recorder| recorder.is_active())
        .map(|recorder| recorder.event_seq());

    // ------------------------------------------------------------------
    // Pre-reload phase: validation errors abort the request registration so
    // no side effect is recorded and no reload happened.
    // ------------------------------------------------------------------
    let pre_status = match cockpit_status_value(sandbox, Some(&params.target), eval_timeout).await {
        Ok(value) => value,
        Err(error) => {
            registry.abort(&record_key, &digest);
            return Err(error);
        }
    };
    let target_state = pre_status
        .get("targets")
        .and_then(|targets| targets.get(&params.target));
    let Some(target_state) = target_state else {
        registry.abort(&record_key, &digest);
        return Err(CockpitError::new(
            "unknown_target",
            format!(
                "target {:?} is not configured in this experiment",
                params.target
            ),
        ));
    };
    if pre_status.get("shutdown").and_then(Value::as_bool) == Some(true)
        || pre_status.get("initialized").and_then(Value::as_bool) != Some(true)
    {
        registry.abort(&record_key, &digest);
        return Err(CockpitError::new(
            "cockpit_unavailable",
            "embedded Cockpit is not initialized in this experiment",
        ));
    }
    let pre_last_run_id = target_state.get("last_run_id").and_then(Value::as_u64);
    if let Some(base) = params.base_run_id
        && pre_last_run_id.unwrap_or(0) != base
    {
        registry.abort(&record_key, &digest);
        return Err(CockpitError::new(
            "stale_baseline",
            format!(
                "base_run_id {base} does not match the current last_run_id {:?}",
                pre_last_run_id
            ),
        )
        .with_details(json!({
            "base_run_id": base,
            "current_last_run_id": pre_last_run_id,
            "suggested_action": "observe the current run and re-submit with a fresh request_id and baseline",
        })));
    }
    let pre_runs_count = pre_status
        .get("runs")
        .and_then(|runs| runs.get("count"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let pre_event_seq = pre_status
        .get("events")
        .and_then(|events| events.get("seq"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let pre_resources = match cockpit_resources_value(sandbox, &params.target, eval_timeout).await {
        Ok(value) => value,
        Err(error) => {
            registry.abort(&record_key, &digest);
            return Err(error);
        }
    };
    let batch = match batch_digest(&actual_root) {
        Ok(value) => value,
        Err(error) => {
            registry.abort(&record_key, &digest);
            return Err(error);
        }
    };
    let baseline_frame = if params.visible_marker.is_some() {
        match capture_baseline_frame(sandbox).await {
            Ok(frame) => frame,
            Err(error) => {
                registry.abort(&record_key, &digest);
                return Err(error);
            }
        }
    } else {
        None
    };

    // ------------------------------------------------------------------
    // Reload phase: from here on, complete the record so retries with the
    // same request id never trigger a second reload.
    // ------------------------------------------------------------------
    let reload = match eval_json(
        sandbox,
        COCKPIT_RELOAD_LUA,
        json!({ "target": params.target }),
        eval_timeout,
    )
    .await
    {
        Ok(value) => value,
        Err(error) => {
            let recovered =
                recover_submitted_run_after_eval_error(sandbox, &params.target, pre_last_run_id)
                    .await;
            let linked_submitted_run = recovered.is_some();
            let (run_value, observed_runs_after) = match recovered {
                Some((run_record, runs_count)) => (Some(run_record), Some(runs_count)),
                None => (None, None),
            };
            let outcome = failed_outcome(
                sandbox,
                &params,
                &batch,
                pre_last_run_id,
                pre_runs_count,
                pre_event_seq,
                run_value,
                observed_runs_after,
                pre_resources.clone(),
                json!({
                    "code": error.code,
                    "message": error.message,
                    "linked_submitted_run": linked_submitted_run,
                }),
            );
            registry.complete(&record_key, &digest, outcome.clone());
            return Ok(outcome);
        }
    };
    if reload.get("ok").and_then(Value::as_bool) != Some(true) {
        let reason = reload
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or("reload_rejected");
        let outcome = failed_outcome(
            sandbox,
            &params,
            &batch,
            pre_last_run_id,
            pre_runs_count,
            pre_event_seq,
            None,
            None,
            pre_resources.clone(),
            json!({"code": format!("reload_rejected:{reason}"), "reason": reason}),
        );
        registry.complete(&record_key, &digest, outcome.clone());
        return Ok(outcome);
    }
    let run_id = reload
        .get("run_id")
        .and_then(Value::as_u64)
        .ok_or_else(|| {
            let outcome = failed_outcome(
                sandbox,
                &params,
                &batch,
                pre_last_run_id,
                pre_runs_count,
                pre_event_seq,
                None,
                None,
                pre_resources.clone(),
                json!({"code": "reload_without_run_id"}),
            );
            registry.complete(&record_key, &digest, outcome.clone());
            CockpitError::new("reload_without_run_id", "reload did not return a run id")
        })?;

    let deadline = started + timeout;
    let mut snapshot = RunSnapshot {
        run: Value::Null,
        terminal: false,
        target_state: None,
        resources: pre_resources.clone(),
        events_seq: Some(pre_event_seq),
        runs_count: pre_runs_count,
        last_run_id: pre_last_run_id,
    };
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let poll_timeout = remaining
            .min(Duration::from_millis(1000))
            .max(Duration::from_millis(100));
        if let Ok(value) = eval_json(
            sandbox,
            COCKPIT_RUN_LUA,
            json!({ "run_id": run_id, "target": params.target, "include_business": false }),
            poll_timeout,
        )
        .await
        {
            if value.get("available").and_then(Value::as_bool) != Some(true) {
                break;
            }
            snapshot.run = value.get("run").cloned().unwrap_or(Value::Null);
            snapshot.terminal = !while_running(&value);
            snapshot.target_state = value
                .get("target")
                .and_then(|target| target.get("state"))
                .and_then(Value::as_str)
                .map(str::to_string);
            if let Some(resources) = value.get("resources") {
                snapshot.resources = resources.clone();
            }
            snapshot.events_seq = value
                .get("events")
                .and_then(|events| events.get("seq"))
                .and_then(Value::as_u64);
            snapshot.runs_count = value
                .get("runs_count")
                .and_then(Value::as_u64)
                .unwrap_or(snapshot.runs_count);
            snapshot.last_run_id = value
                .get("target")
                .and_then(|target| target.get("last_run_id"))
                .and_then(Value::as_u64);
            if snapshot.terminal {
                break;
            }
        }
        if Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    if snapshot.run.is_null() {
        snapshot.run = eval_json(
            sandbox,
            COCKPIT_RUN_LUA,
            json!({ "run_id": run_id, "target": params.target, "include_business": false }),
            eval_timeout,
        )
        .await
        .ok()
        .and_then(|value| value.get("run").cloned())
        .unwrap_or(Value::Null);
    }
    let run_status = snapshot
        .run
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();

    // Resource diff (recorded regardless of verdict).
    let resource_diff = match eval_json(
        sandbox,
        COCKPIT_RESOURCE_DIFF_LUA,
        json!({
            "before": serde_json::to_string(&pre_resources).unwrap_or_default(),
            "after": serde_json::to_string(&snapshot.resources).unwrap_or_default(),
        }),
        eval_timeout,
    )
    .await
    {
        Ok(value) => value,
        Err(error) => json!({"error": error.message}),
    };

    // Business evidence: read the frozen snapshot persisted on this run's own
    // record (never re-require or re-sample the current module snapshot()).
    let probe = if snapshot.terminal {
        match cockpit_run_value(sandbox, run_id, Some(&params.target), eval_timeout).await {
            Ok(value) => {
                if let Some(record_run) = value.get("run").filter(|v| v.is_object()) {
                    snapshot.run = record_run.clone();
                }
                value.get("business_probe").cloned().unwrap_or_else(|| {
                    json!({
                        "available": false,
                        "ok": false,
                        "error": "business_evidence_missing",
                        "reason": "business_evidence_missing",
                        "source": "run_record",
                    })
                })
            }
            Err(error) => json!({
                "available": false,
                "ok": false,
                "error": error.message,
                "reason": error.code,
                "source": "run_record",
            }),
        }
    } else {
        json!({
            "available": false,
            "ok": false,
            "error": "run_not_terminal",
            "reason": "run_not_terminal",
            "source": "run_record",
        })
    };
    let probe_available = probe.get("available").and_then(Value::as_bool) == Some(true);
    let probe_ok = probe.get("ok").and_then(Value::as_bool) == Some(true);
    let marker_matched = probe_ok
        && probe
            .get("snapshot")
            .is_some_and(|snapshot| marker_in_value(snapshot, &params.marker));

    // Optional same-frame UI assertion on a newly produced frame.
    let mut ui_value = Value::Null;
    let mut ui_failed = false;
    let mut ui_reason: Option<String> = None;
    if let Some(visible) = &params.visible_marker {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let ui_budget = remaining.max(Duration::from_millis(250));
        match assert_visible_marker(sandbox, visible, baseline_frame.as_deref(), ui_budget).await {
            Ok(value) => ui_value = value,
            Err(message) => {
                ui_failed = true;
                match serde_json::from_str::<Value>(&message) {
                    Ok(parsed) => ui_value = parsed,
                    Err(_) => ui_value = json!({"matched": false, "error": message}),
                }
                ui_reason = ui_value
                    .get("reason")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| Some("ui_assertion_failed".to_string()));
            }
        }
    }

    let post_event_seq = snapshot.events_seq.unwrap_or(pre_event_seq);
    let mut reasons: Vec<String> = Vec::new();
    if !snapshot.terminal {
        reasons.push("run_timeout".to_string());
    } else if run_status != "ok" {
        let code = match run_status.as_str() {
            "recovered" => "recovered_old_revision".to_string(),
            "precheck_failed" => "precheck_failed".to_string(),
            "restart_required" => "restart_required".to_string(),
            other => format!("run_status_{other}"),
        };
        reasons.push(code);
    }
    // `runs.count` is capped by the retained history (100 completed runs), so
    // rely on the exact run ids for single-submit verification as well.
    let expected_run_id = pre_last_run_id.map(|previous| previous.saturating_add(1));
    if expected_run_id.is_some_and(|expected| run_id != expected) {
        reasons.push("unexpected_run_count".to_string());
    }
    if snapshot.runs_count > pre_runs_count.saturating_add(1) {
        reasons.push("unexpected_run_count".to_string());
    }
    if snapshot.last_run_id != Some(run_id) {
        reasons.push("last_run_id_mismatch".to_string());
    }
    let target_active = snapshot.target_state.as_deref() == Some("active");
    if snapshot.terminal && run_status == "ok" && !target_active {
        reasons.push("target_not_active".to_string());
    }
    if resource_diff
        .get("old_generation_active")
        .and_then(Value::as_bool)
        == Some(true)
    {
        reasons.push("old_generation_active".to_string());
    }
    if !probe_available {
        reasons.push("business_probe_missing".to_string());
    } else if !probe_ok {
        reasons.push("business_probe_failed".to_string());
    } else if !marker_matched {
        reasons.push("marker_not_found".to_string());
    }
    if ui_failed {
        reasons.push(ui_reason.unwrap_or_else(|| "ui_assertion_failed".to_string()));
    }
    let verdict = if reasons.is_empty() {
        "passed"
    } else {
        "failed"
    };
    let frame_id = ui_value.get("frame_id").cloned().unwrap_or(Value::Null);
    let generation = snapshot
        .run
        .get("generation")
        .cloned()
        .unwrap_or(Value::Null);
    let revision = snapshot.run.get("revision").cloned().unwrap_or(Value::Null);
    let outcome = json!({
        "ok": verdict == "passed",
        "action": "iterate",
        "experiment_id": sandbox.id,
        "target": params.target,
        "request_id": params.request_id,
        "verdict": verdict,
        "reason": reasons.first(),
        "reasons": reasons,
        "deduplicated": false,
        "batch_digest": batch,
        "base_run_id": pre_last_run_id,
        "run": snapshot.run,
        "runs_before": pre_runs_count,
        "runs_after": snapshot.runs_count,
        "target_state": snapshot.target_state,
        "resource_diff": resource_diff,
        "resources_after": snapshot.resources,
        "probe": probe,
        "ui": ui_value,
        "evidence": {
            "run_id": run_id,
            "generation": generation,
            "revision": revision,
            "frame_id": frame_id,
            "event_seq": { "start": pre_event_seq, "end": post_event_seq },
            "batch_digest": batch,
        },
        "elapsed_ms": started.elapsed().as_millis() as u64,
    });
    if let Some(recorder) = sandbox
        .trace_recorder()
        .filter(|recorder| recorder.is_active())
    {
        let trace_end = recorder.event_seq();
        let trace_start = trace_start.unwrap_or(trace_end);
        let trace_event_seq =
            (trace_end > trace_start).then(|| json!({"start": trace_start + 1, "end": trace_end}));
        let mut correlation_gaps: Vec<Value> = Vec::new();
        if params.visible_marker.is_some()
            && ui_value.get("matched").and_then(Value::as_bool) != Some(true)
        {
            correlation_gaps.push(json!({
                "kind": ui_value
                    .get("reason")
                    .and_then(Value::as_str)
                    .filter(|reason| !reason.is_empty())
                    .unwrap_or("ui_assertion_failed"),
                "reason": ui_value
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("visible marker assertion failed"),
            }));
        }
        if params.visible_marker.is_some() && frame_id.is_null() {
            correlation_gaps.push(json!({
                "kind": "no_frame",
                "reason": "no frame was available for the visible marker assertion",
            }));
        }
        let mut correlation = json!({
            "kind": "managed_iteration",
            "experiment_id": sandbox.id,
            "target": params.target,
            "request_id": params.request_id,
            "verdict": verdict,
            "reason": reasons.first(),
            "reasons": reasons,
            "batch_digest": batch,
            "base_run_id": pre_last_run_id,
            "run_id": run_id,
            "generation": generation,
            "revision": revision,
            "previous_generation": snapshot.run.get("previous_generation").cloned().unwrap_or(Value::Null),
            "previous_revision": snapshot.run.get("previous_revision").cloned().unwrap_or(Value::Null),
            "cockpit_event_seq": {"start": pre_event_seq, "end": post_event_seq},
            "frame_id": frame_id,
            "probe_available": probe_available,
            "probe_marker_matched": marker_matched,
            "visible_marker_matched": ui_value.get("matched").cloned().unwrap_or(Value::Null),
            "resource_delta": resource_diff.get("delta").cloned().unwrap_or(Value::Null),
            "old_generation_active": resource_diff.get("old_generation_active").cloned().unwrap_or(Value::Null),
            "active_resources_after": snapshot.resources.get("total").cloned().unwrap_or(Value::Null),
        });
        if let Some(sequence) = trace_event_seq {
            correlation["trace_event_seq"] = sequence;
        }
        if !correlation_gaps.is_empty() {
            correlation["gaps"] = Value::Array(correlation_gaps);
        }
        if let Err(error) = recorder.record_correlation(correlation) {
            recorder.add_gap(json!({
                "kind": "correlation_record_failed",
                "reason": error,
            }));
        }
    }
    registry.complete(&record_key, &digest, outcome.clone());
    Ok(outcome)
}

#[allow(clippy::too_many_arguments)]
fn failed_outcome(
    sandbox: &Sandbox,
    params: &IterateParams,
    batch: &str,
    pre_last_run_id: Option<u64>,
    pre_runs_count: u64,
    pre_event_seq: u64,
    run: Option<Value>,
    observed_runs_after: Option<u64>,
    resources: Value,
    failure: Value,
) -> Value {
    let reason = failure
        .get("code")
        .and_then(Value::as_str)
        .unwrap_or("iteration_failed")
        .to_string();
    let run_value = run.unwrap_or(Value::Null);
    let run_id = run_value.get("run_id").cloned().unwrap_or(Value::Null);
    let generation = run_value.get("generation").cloned().unwrap_or(Value::Null);
    let revision = run_value.get("revision").cloned().unwrap_or(Value::Null);
    let runs_after = observed_runs_after.unwrap_or(pre_runs_count);
    json!({
        "ok": false,
        "action": "iterate",
        "experiment_id": sandbox.id,
        "target": params.target,
        "request_id": params.request_id,
        "verdict": "failed",
        "reason": reason,
        "reasons": [reason],
        "deduplicated": false,
        "batch_digest": batch,
        "base_run_id": pre_last_run_id,
        "run": run_value,
        "runs_before": pre_runs_count,
        "runs_after": runs_after,
        "resource_diff": Value::Null,
        "resources_after": resources,
        "probe": Value::Null,
        "ui": Value::Null,
        "evidence": {
            "run_id": run_id,
            "generation": generation,
            "revision": revision,
            "frame_id": Value::Null,
            "event_seq": { "start": pre_event_seq, "end": pre_event_seq },
            "batch_digest": batch,
        },
        "failure": failure,
    })
}

async fn recover_submitted_run_after_eval_error(
    sandbox: &Sandbox,
    target: &str,
    pre_last_run_id: Option<u64>,
) -> Option<(Value, u64)> {
    let status = cockpit_status_value(sandbox, Some(target), Duration::from_millis(2000))
        .await
        .ok()?;
    let run_id = status
        .get("targets")?
        .get(target)?
        .get("last_run_id")?
        .as_u64()?;
    if run_id == 0 || Some(run_id) == pre_last_run_id {
        return None;
    }
    let run_response = eval_json(
        sandbox,
        COCKPIT_RUN_LUA,
        json!({ "run_id": run_id, "target": target }),
        Duration::from_millis(500),
    )
    .await
    .ok()?;
    let run = run_response.get("run").cloned()?;
    if run.get("found").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let runs_count = run_response.get("runs_count").and_then(Value::as_u64)?;
    Some((run, runs_count))
}

/// MCP parameters for the `cockpit` tool.
#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CockpitRequest {
    /// Action: status | run | events | resources | iterate
    pub action: String,
    /// Session-owned managed experiment identifier
    pub experiment_id: String,
    /// Target name within the experiment
    #[serde(default)]
    pub target: Option<String>,
    /// Run id for action=run
    #[serde(default)]
    pub run_id: Option<u64>,
    /// Idempotency key for action=iterate
    #[serde(default)]
    pub request_id: Option<String>,
    /// Expected business/version marker for action=iterate
    #[serde(default)]
    pub marker: Option<String>,
    /// Optional expected visible marker on one new UI frame for action=iterate
    #[serde(default)]
    pub visible_marker: Option<String>,
    /// Optional expected last_run_id baseline for action=iterate
    #[serde(default)]
    pub base_run_id: Option<u64>,
    /// Bounded wait in milliseconds for action=iterate
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    /// Event query cursor for action=events
    #[serde(default)]
    pub after_seq: Option<u64>,
    /// Event kind filter for action=events
    #[serde(default)]
    pub kind: Option<String>,
    /// Result limit for action=events
    #[serde(default)]
    pub limit: Option<usize>,
}

impl NvimPilotServer {
    async fn cockpit_action(&self, request: CockpitRequest) -> Result<Value, McpError> {
        if request.action.trim().is_empty() {
            return Err(CockpitError::new("invalid_action", "action is required").into_mcp());
        }
        if request.experiment_id.trim().is_empty() || request.experiment_id.len() > 128 {
            return Err(
                CockpitError::new("invalid_parameter", "experiment_id is required").into_mcp(),
            );
        }
        self.debug_session.reap_idle().await;
        let handle = self
            .debug_session
            .sandbox(&request.experiment_id)
            .ok_or_else(|| {
                CockpitError::new(
                    "unknown_experiment",
                    format!("unknown experiment: {}", request.experiment_id),
                )
                .into_mcp()
            })?;
        handle.touch(self.debug_session.now_ms());
        let action = request.action.trim().to_string();
        let timeout = Duration::from_millis(
            request
                .timeout_ms
                .unwrap_or(DEFAULT_ITERATION_TIMEOUT_MS)
                .clamp(100, MAX_ITERATION_TIMEOUT_MS),
        )
        .min(Duration::from_secs(10));

        if action == "iterate" {
            let params = IterateParams {
                target: request.target.clone().ok_or_else(|| {
                    CockpitError::new("invalid_parameter", "iterate requires target").into_mcp()
                })?,
                request_id: request.request_id.clone().ok_or_else(|| {
                    CockpitError::new("invalid_parameter", "iterate requires request_id").into_mcp()
                })?,
                marker: request.marker.clone().ok_or_else(|| {
                    CockpitError::new("invalid_parameter", "iterate requires marker").into_mcp()
                })?,
                visible_marker: request.visible_marker.clone(),
                base_run_id: request.base_run_id,
                timeout_ms: request.timeout_ms,
            };
            if request.run_id.is_some()
                || request.after_seq.is_some()
                || request.kind.is_some()
                || request.limit.is_some()
            {
                return Err(CockpitError::new(
                    "invalid_parameter",
                    "iterate accepts only iteration parameters",
                )
                .into_mcp());
            }
            let guard = match handle.inner.try_lock() {
                Ok(guard) => guard,
                Err(_) => {
                    return Err(CockpitError::new(
                        "target_busy",
                        "another operation is already running for this experiment",
                    )
                    .into_mcp());
                }
            };
            let mut inner = guard;
            if inner.sandbox.is_none() {
                return Err(CockpitError::new(
                    "experiment_closed",
                    format!("experiment {} is closed", request.experiment_id),
                )
                .into_mcp());
            }
            inner.status = super::session::SandboxStatus::Running;
            let result = {
                let sandbox = inner.sandbox.as_ref().expect("checked above");
                iterate(sandbox, &self.debug_session.cockpit, params).await
            };
            if inner.sandbox.is_some() {
                inner.status = super::session::SandboxStatus::Ready;
            }
            return result.map_err(CockpitError::into_mcp);
        }

        let inner = handle.inner.lock().await;
        let Some(sandbox) = inner.sandbox.as_ref() else {
            return Err(CockpitError::new(
                "experiment_closed",
                format!("experiment {} is closed", request.experiment_id),
            )
            .into_mcp());
        };
        match action.as_str() {
            "status" => {
                let status = cockpit_status_value(sandbox, request.target.as_deref(), timeout)
                    .await
                    .map_err(CockpitError::into_mcp)?;
                Ok(json!({
                    "ok": true,
                    "action": "status",
                    "experiment_id": request.experiment_id,
                    "target": request.target,
                    "status": status,
                }))
            }
            "run" => {
                let run_id = request.run_id.ok_or_else(|| {
                    CockpitError::new("invalid_parameter", "run requires run_id").into_mcp()
                })?;
                let value = cockpit_run_value(sandbox, run_id, request.target.as_deref(), timeout)
                    .await
                    .map_err(CockpitError::into_mcp)?;
                Ok(json!({
                    "ok": true,
                    "action": "run",
                    "experiment_id": request.experiment_id,
                    "run_id": run_id,
                    "result": value,
                }))
            }
            "events" => {
                let value = cockpit_events_value(
                    sandbox,
                    request.after_seq.unwrap_or(0),
                    request.kind.as_deref(),
                    request.limit.unwrap_or(100),
                    timeout,
                )
                .await
                .map_err(CockpitError::into_mcp)?;
                Ok(json!({
                    "ok": true,
                    "action": "events",
                    "experiment_id": request.experiment_id,
                    "result": value,
                }))
            }
            "resources" => {
                let target = request.target.as_deref().ok_or_else(|| {
                    CockpitError::new("invalid_parameter", "resources requires target").into_mcp()
                })?;
                let snapshot = cockpit_resources_value(sandbox, target, timeout)
                    .await
                    .map_err(CockpitError::into_mcp)?;
                Ok(json!({
                    "ok": true,
                    "action": "resources",
                    "experiment_id": request.experiment_id,
                    "target": target,
                    "snapshot": snapshot,
                }))
            }
            other => Err(CockpitError::new(
                "invalid_action",
                format!("unknown cockpit action {other:?}; use status, run, events, resources or iterate"),
            )
            .into_mcp()),
        }
    }
}

#[tool_router(router = cockpit_tool_router, vis = "pub")]
impl NvimPilotServer {
    #[tool(
        name = "cockpit",
        description = "Inspect and verify one managed Cockpit target inside a session-owned managed experiment. Actions: status (target states, last_run_id, running_run_id, generation, revision, runs/events/resources summaries; root paths are redacted), run (persisted run record by run_id plus result.business_probe from that run's frozen verify snapshot, source=run_record and availability/reason when unavailable; current target and resources are also returned labeled current_live_* with sampling timestamps; mismatched explicit target rejects with target_mismatch and missing/evicted run rejects with unknown_run), events (bounded blackbox query by after_seq/kind/limit), resources (independent resource snapshot for a target), iterate (request_id, target, marker, optional visible_marker/base_run_id/timeout_ms). iterate submits exactly one managed reload, waits within a bounded deadline (default 5000ms) for that run's terminal record, requires terminal status ok (recovered old revisions, precheck failures and restart_required fail), records the resource diff, matches marker by recursive substring across string values in the business probe snapshot (not exact field equality), and when visible_marker is provided asserts it on one newly produced frame (same-frame screen_assert; an old frame with matching text fails). batch_digest is the pre-reload file digest, not a cross-process write lock. Same request_id+parameters returns the recorded result without replaying the reload; changed parameters conflict; expired or evicted records return request_expired and never replay; concurrent MCP iterate calls in the same experiment (including the same request_id while running) return target_busy before any reload, while a mismatched base_run_id returns stale_baseline. If an iterate times out after submitting a reload (cockpit_eval_failed), a bounded read-only lookup links run and evidence.run_id when a newer run is observable, and replay still returns that stored first outcome without re-executing. Evidence references include run_id, generation, revision, frame_id and the event seq range.",
        annotations(title = "Cockpit: managed iteration verification")
    )]
    #[instrument(skip(self))]
    pub async fn cockpit(
        &self,
        Parameters(request): Parameters<CockpitRequest>,
    ) -> Result<CallToolResult, McpError> {
        let value = self.cockpit_action(request).await?;
        Ok(CallToolResult::success(vec![rmcp::model::Content::json(
            value,
        )?]))
    }
}

pub fn build_cockpit_tool_router()
-> rmcp::handler::server::router::tool::ToolRouter<NvimPilotServer> {
    NvimPilotServer::cockpit_tool_router()
}

/// Explicit CLI managed development mode: `nvim-pilot dev --managed ...`.
///
/// The Rust process owns the experiment until EOF/destroy/Ctrl-C, emits JSON
/// lines on stdout and accepts newline-delimited JSON commands on stdin
/// (`status`, `run`, `events`, `resources`, `iterate`, `destroy`). It shares
/// the same judgment and idempotency code with the MCP `cockpit` tool.
pub async fn run_managed_dev_cli(args: &[OsString]) -> Result<(), Box<dyn std::error::Error>> {
    let mut project: Option<PathBuf> = None;
    let mut config: Option<PathBuf> = None;
    let mut target_name: Option<String> = None;
    let mut trigger: Option<String> = None;
    let mut modules: Option<Vec<String>> = None;
    let mut source: PluginSource = PluginSource::Link;
    let mut ui_backend: UiBackend = UiBackend::Persistent;
    let mut rows: Option<u16> = None;
    let mut cols: Option<u16> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].to_string_lossy().into_owned();
        let next = |index: &mut usize| -> Result<String, String> {
            *index += 1;
            args.get(*index)
                .map(|value| value.to_string_lossy().into_owned())
                .ok_or_else(|| format!("missing value for {arg}"))
        };
        match arg.as_str() {
            "--managed" | "--json" => {}
            "--project" | "--path" => project = Some(PathBuf::from(next(&mut index)?)),
            "--config" => config = Some(PathBuf::from(next(&mut index)?)),
            "--target-name" => target_name = Some(next(&mut index)?),
            "--trigger" => trigger = Some(next(&mut index)?),
            "--module" => {
                modules.get_or_insert_with(Vec::new).push(next(&mut index)?);
            }
            "--source" | "--plugin-source" => {
                let value = next(&mut index)?;
                source = match value.as_str() {
                    "link" => PluginSource::Link,
                    "copy" => PluginSource::Copy,
                    other => return Err(format!("unknown managed dev source: {other}").into()),
                };
            }
            "--ui-backend" => {
                let value = next(&mut index)?;
                ui_backend = match value.as_str() {
                    "temporary" => UiBackend::Temporary,
                    "persistent" => UiBackend::Persistent,
                    other => {
                        return Err(format!("unsupported managed dev ui backend: {other}").into());
                    }
                };
            }
            "--rows" => rows = Some(next(&mut index)?.parse()?),
            "--cols" => cols = Some(next(&mut index)?.parse()?),
            other => return Err(format!("unknown managed dev option: {other}").into()),
        }
        index += 1;
    }
    if project.is_none() && config.is_none() {
        return Err("managed dev requires --project DIR (or --config path)".into());
    }
    let spec = SandboxSpec {
        mode: Some(SandboxMode::Custom),
        managed: Some(ManagedSpec {
            target: project,
            config,
            name: target_name,
            trigger,
            modules,
        }),
        plugin_source: Some(source),
        ui_backend: Some(ui_backend),
        rows,
        cols,
        ..SandboxSpec::default()
    };
    let resolved =
        super::sandbox::resolve(&spec).map_err(|error| -> Box<dyn std::error::Error> {
            format!("managed dev plan failed: {error}").into()
        })?;
    let plan = resolved.plan(&spec);
    if let Some(managed) = &plan.managed
        && !managed.preflight_ok
    {
        return Err(format!(
            "managed dev preflight failed: {}",
            managed.preflight_errors.join("; ")
        )
        .into());
    }
    let session = format!("cli-{}", std::process::id());
    let id = format!("dev-{}", std::process::id());
    let sandbox = Sandbox::create_resolved_with_session(
        &id,
        &spec,
        &resolved,
        &super::sandbox::LaunchOptions::default(),
        &session,
    )
    .await
    .map_err(|error| -> Box<dyn std::error::Error> { error.to_string().into() })?;
    let registry = CockpitRegistry::new();
    let ready = json!({
        "event": "ready",
        "experiment_id": id,
        "pid": sandbox.pid,
        "session": "cli-owned",
        "managed": sandbox.managed_summary(),
        "plan": { "trust_digest": plan.trust_digest },
    });
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let stdout = tokio::io::stdout();
    let mut out = tokio::io::BufWriter::new(stdout);
    out.write_all(format!("{}\n", serde_json::to_string(&ready)?).as_bytes())
        .await?;
    out.flush().await?;

    let stdin = tokio::io::BufReader::new(tokio::io::stdin());
    let mut lines = stdin.lines();
    let mut destroyed = false;
    let mut sandbox = sandbox;
    loop {
        let line = tokio::select! {
            line = lines.next_line() => match line {
                Ok(Some(line)) => line,
                Ok(None) => break,
                Err(error) => {
                    return Err(format!("managed dev stdin error: {error}").into());
                }
            },
            _ = tokio::signal::ctrl_c() => break,
        };
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(error) => {
                let response = json!({"ok": false, "error": {"error_type": "invalid_json", "message": error.to_string()}});
                out.write_all(format!("{}\n", serde_json::to_string(&response)?).as_bytes())
                    .await?;
                out.flush().await?;
                continue;
            }
        };
        let action = request.get("action").and_then(Value::as_str).unwrap_or("");
        let response = match action {
            "status" => {
                let target = request.get("target").and_then(Value::as_str);
                match cockpit_status_value(&sandbox, target, Duration::from_secs(5)).await {
                    Ok(status) => json!({"ok": true, "action": "status", "status": status}),
                    Err(error) => {
                        json!({"ok": false, "action": "status", "error": {"error_type": error.code, "message": error.message}})
                    }
                }
            }
            "run" => {
                let run_id = request.get("run_id").and_then(Value::as_u64);
                let target = request.get("target").and_then(Value::as_str);
                match run_id {
                    Some(run_id) => {
                        match cockpit_run_value(&sandbox, run_id, target, Duration::from_secs(5))
                            .await
                        {
                            Ok(value) => {
                                json!({"ok": true, "action": "run", "run_id": run_id, "result": value})
                            }
                            Err(error) => {
                                json!({"ok": false, "action": "run", "error": {"error_type": error.code, "message": error.message}})
                            }
                        }
                    }
                    None => {
                        json!({"ok": false, "action": "run", "error": {"error_type": "invalid_parameter", "message": "run requires run_id"}})
                    }
                }
            }
            "events" => {
                let after_seq = request
                    .get("after_seq")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let kind = request.get("kind").and_then(Value::as_str);
                let limit = request.get("limit").and_then(Value::as_u64).unwrap_or(100) as usize;
                match cockpit_events_value(&sandbox, after_seq, kind, limit, Duration::from_secs(5))
                    .await
                {
                    Ok(value) => json!({"ok": true, "action": "events", "result": value}),
                    Err(error) => {
                        json!({"ok": false, "action": "events", "error": {"error_type": error.code, "message": error.message}})
                    }
                }
            }
            "resources" => {
                let target = request.get("target").and_then(Value::as_str);
                match target {
                    Some(target) => {
                        match cockpit_resources_value(&sandbox, target, Duration::from_secs(5))
                            .await
                        {
                            Ok(snapshot) => {
                                json!({"ok": true, "action": "resources", "target": target, "snapshot": snapshot})
                            }
                            Err(error) => {
                                json!({"ok": false, "action": "resources", "error": {"error_type": error.code, "message": error.message}})
                            }
                        }
                    }
                    None => {
                        json!({"ok": false, "action": "resources", "error": {"error_type": "invalid_parameter", "message": "resources requires target"}})
                    }
                }
            }
            "iterate" => match serde_json::from_value::<IterateParams>({
                let mut cleaned = request;
                if let Some(object) = cleaned.as_object_mut() {
                    object.remove("action");
                    object.remove("experiment_id");
                }
                cleaned
            }) {
                Ok(params) => match iterate(&sandbox, &registry, params).await {
                    Ok(outcome) => json!({"ok": true, "action": "iterate", "result": outcome}),
                    Err(error) => {
                        json!({"ok": false, "action": "iterate", "error": {"error_type": error.code, "message": error.message, "details": error.details}})
                    }
                },
                Err(error) => {
                    json!({"ok": false, "action": "iterate", "error": {"error_type": "invalid_parameter", "message": error.to_string()}})
                }
            },
            "destroy" => {
                let cleanup = sandbox.destroy().await;
                let response = json!({"ok": cleanup.ok(), "action": "destroy", "cleanup": cleanup});
                out.write_all(format!("{}\n", serde_json::to_string(&response)?).as_bytes())
                    .await?;
                out.flush().await?;
                destroyed = true;
                break;
            }
            other => {
                json!({"ok": false, "action": other, "error": {"error_type": "invalid_action", "message": "use status, run, events, resources, iterate or destroy"}})
            }
        };
        out.write_all(format!("{}\n", serde_json::to_string(&response)?).as_bytes())
            .await?;
        out.flush().await?;
    }
    if !destroyed {
        let cleanup = sandbox.destroy().await;
        let response = json!({"event": "destroyed", "cleanup": cleanup});
        out.write_all(format!("{}\n", serde_json::to_string(&response)?).as_bytes())
            .await?;
        out.flush().await?;
        if !cleanup.ok() {
            return Err("managed dev cleanup failed".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_digest_tracks_parameters_and_rejects_invalid() {
        let params = IterateParams {
            target: "demo".into(),
            request_id: "req-1".into(),
            marker: "Beta".into(),
            visible_marker: None,
            base_run_id: None,
            timeout_ms: None,
        };
        assert!(params.validate().is_ok());
        let digest = params.digest();
        let mut changed = params.clone();
        changed.marker = "Gamma".into();
        assert_ne!(digest, changed.digest());
        let mut bad = params.clone();
        bad.request_id = String::new();
        assert_eq!(bad.validate().unwrap_err().code, "invalid_parameter");
        let mut bad_marker = params.clone();
        bad_marker.marker = String::new();
        assert_eq!(bad_marker.validate().unwrap_err().code, "invalid_parameter");
    }

    #[test]
    fn registry_deduplicates_conflicts_and_expires() {
        let registry = CockpitRegistry::with_limits(Duration::from_millis(50), 2);
        let key = "exp:target:req";
        assert!(registry.begin(key, "digest-a").unwrap().is_none());
        registry.complete(key, "digest-a", json!({"verdict": "passed"}));
        let existing = registry.begin(key, "digest-a").unwrap().unwrap();
        assert_eq!(existing["verdict"], "passed");
        assert_eq!(
            registry.begin(key, "digest-b").unwrap_err().code,
            "request_conflict"
        );
        std::thread::sleep(Duration::from_millis(70));
        assert_eq!(
            registry.begin(key, "digest-a").unwrap_err().code,
            "request_expired"
        );
        // Retrying the expired id still reports expiry instead of replaying.
        assert_eq!(
            registry.lookup_result(key).unwrap_err().code,
            "request_expired"
        );
        // A new id is accepted.
        assert!(
            registry
                .begin("exp:target:req2", "digest-c")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn registry_in_progress_conflict_and_target_lock() {
        let registry = CockpitRegistry::with_limits(Duration::from_secs(60), 8);
        let key = "exp:target:req";
        assert!(registry.begin(key, "digest").unwrap().is_none());
        assert_eq!(
            registry.begin(key, "digest").unwrap_err().code,
            "request_in_progress"
        );
        let guard = registry.try_target_lock("exp:target").unwrap();
        assert_eq!(
            registry.try_target_lock("exp:target").unwrap_err().code,
            "target_busy"
        );
        drop(guard);
        registry.abort(key, "digest");
        assert!(registry.begin(key, "digest").unwrap().is_none());
    }

    #[test]
    fn marker_matching_searches_nested_snapshot_values() {
        let snapshot = json!({"title": "Panel Beta", "nested": ["alpha", {"revision": "rev-Beta-2"}], "count": 3});
        assert!(marker_in_value(&snapshot, "Beta"));
        assert!(!marker_in_value(&snapshot, "Gamma"));
    }

    #[test]
    fn registry_default_capacity_255_256_257_real_limits() {
        let registry = CockpitRegistry::new();
        assert_eq!(registry.max_records, 256);
        assert_eq!(MAX_ITERATION_RECORDS, 256);
        let mut side_effects = 0u32;
        for i in 1..=257usize {
            let key = format!("exp:target:req-{i}");
            assert!(registry.begin(&key, "d").unwrap().is_none());
            side_effects += 1;
            registry.complete(&key, "d", json!({"seq": i}));
            let done = registry.lookup_result(&key).unwrap();
            assert!(done.is_some());
        }
        assert_eq!(side_effects, 257);
        // Newest retained record still replays its original outcome.
        let latest = registry
            .lookup_result("exp:target:req-257")
            .unwrap()
            .unwrap();
        assert_eq!(latest.1["seq"], 257);
        // First record was evicted at the 257th unique request and is explicitly expired.
        assert_eq!(
            registry.lookup_result("exp:target:req-1").unwrap_err().code,
            "request_expired"
        );
        assert_eq!(
            registry.begin("exp:target:req-1", "d").unwrap_err().code,
            "request_expired"
        );
        assert_eq!(
            side_effects, 257,
            "expired id must not trigger new side effect"
        );
        assert!(registry.begin("exp:target:req-new", "d").unwrap().is_none());
    }

    #[test]
    fn registry_expired_set_capacity_4095_4096_and_beyond_never_replays() {
        let run_evictions = |evicted_target: usize| -> CockpitRegistry {
            let registry = CockpitRegistry::with_limits(Duration::from_secs(3600), 4);
            for i in 1..=(evicted_target + 4) {
                let key = format!("exp:target:real-{i}");
                assert!(registry.begin(&key, "d").unwrap().is_none());
                registry.complete(&key, "d", json!({"ok": true}));
            }
            registry
        };

        for evicted in [4095usize, 4096, 4097, 4200] {
            let registry = run_evictions(evicted);
            assert_eq!(registry.expired.lock().unwrap().len(), evicted);
            for idx in [1usize, evicted / 2, evicted] {
                let key = format!("exp:target:real-{idx}");
                assert_eq!(
                    registry.lookup_result(&key).unwrap_err().code,
                    "request_expired",
                    "evicted id {idx} must stay refused at {evicted} evictions"
                );
                assert_eq!(
                    registry.begin(&key, "d").unwrap_err().code,
                    "request_expired"
                );
            }
            for idx in [evicted + 1, evicted + 4] {
                let key = format!("exp:target:real-{idx}");
                assert!(
                    registry.begin(&key, "d").unwrap().is_some(),
                    "retained record {idx} must still deduplicate"
                );
            }
            let fresh = format!("exp:target:fresh-{evicted}");
            assert!(registry.begin(&fresh, "d").unwrap().is_none());
        }

        // TTL-expiry path beyond 4096 expired ids must also retain tombstones.
        let ttl_registry = CockpitRegistry::with_limits(Duration::from_millis(5), 5000);
        for i in 1..=4200 {
            let key = format!("ttl:req-{i}");
            assert!(ttl_registry.begin(&key, "d").unwrap().is_none());
            ttl_registry.complete(&key, "d", json!({"ok": true}));
        }
        std::thread::sleep(Duration::from_millis(10));
        assert_eq!(
            ttl_registry.lookup_result("ttl:req-4097").unwrap_err().code,
            "request_expired"
        );
        assert_eq!(ttl_registry.expired.lock().unwrap().len(), 4200);
        for idx in [1usize, 4097, 4200] {
            let key = format!("ttl:req-{idx}");
            assert_eq!(
                ttl_registry.begin(&key, "d").unwrap_err().code,
                "request_expired"
            );
        }
    }

    #[test]
    fn registry_ttl_measured_from_completion_and_in_progress_protected() {
        assert_eq!(ITERATION_RECORD_TTL, Duration::from_secs(1800));

        let ttl = Duration::from_millis(90);
        let registry = CockpitRegistry::with_limits(ttl, 16);
        registry.begin("t:before", "d").unwrap();
        registry.complete("t:before", "d", json!({"ok": true}));
        std::thread::sleep(Duration::from_millis(40));
        assert!(
            registry.lookup_result("t:before").unwrap().is_some(),
            "before TTL still present"
        );
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(
            registry.lookup_result("t:before").unwrap_err().code,
            "request_expired"
        );

        // TTL starts at completion: 25ms after a completion that followed 45ms
        // of execution must still be within a 60ms TTL.
        let ttl2 = Duration::from_millis(60);
        let reg2 = CockpitRegistry::with_limits(ttl2, 16);
        reg2.begin("t:completed-basis", "d").unwrap();
        std::thread::sleep(Duration::from_millis(45));
        reg2.complete("t:completed-basis", "d", json!({"ok": true}));
        std::thread::sleep(Duration::from_millis(25));
        assert!(
            reg2.lookup_result("t:completed-basis").unwrap().is_some(),
            "result completed 25ms ago must still be within its 60ms TTL"
        );
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(
            reg2.lookup_result("t:completed-basis").unwrap_err().code,
            "request_expired"
        );

        // In-progress records are never TTL-pruned; duplicates are refused with
        // request_in_progress and the late result is retained after completion.
        let ttl3 = Duration::from_millis(30);
        let reg3 = CockpitRegistry::with_limits(ttl3, 16);
        reg3.begin("t:inflight", "d").unwrap();
        std::thread::sleep(Duration::from_millis(45));
        assert_eq!(
            reg3.begin("t:inflight", "d").unwrap_err().code,
            "request_in_progress"
        );
        assert_eq!(
            reg3.lookup_result("t:inflight").unwrap_err().code,
            "request_in_progress"
        );
        reg3.complete("t:inflight", "d", json!({"late": true}));
        let outcome = reg3
            .lookup_result("t:inflight")
            .unwrap()
            .expect("completed result retained")
            .1;
        assert_eq!(outcome["late"], json!(true));
        assert!(reg3.begin("t:inflight", "d").unwrap().is_some());
        assert_eq!(
            reg3.begin("t:inflight", "d2").unwrap_err().code,
            "request_conflict"
        );
    }
}
