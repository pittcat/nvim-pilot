//! MCP `project` tool: bounded, plan-confirmed engineering operations routed
//! through the bundled nvim-forge process bridge (Plan 2 U2 / KTD2).
//!
//! Read-only discovery (`templates`, `doctor`) and planning (`plan`) never run
//! project code. Write/execute operations (`new`, `init`, `sync`, `test`,
//! `verify`) require a plan digest bound to this server session and to the
//! canonical target metadata (symlink chain + inode), then execute once in
//! the target directory. `dev`, publishing, arbitrary shell commands and
//! unlisted Forge subcommands are never exposed.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rmcp::{
    ErrorData as McpError, handler::server::wrapper::Parameters, model::CallToolResult, schemars,
    tool, tool_router,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tracing::instrument;

use crate::forge::{self, ForgeBridgeError};
use crate::resources::sha256_hex;
use crate::server::core::NvimPilotServer;

/// Maximum lifetime of a stored project plan.
pub const PLAN_TTL: Duration = Duration::from_secs(30 * 60);
/// Operations that can be planned and applied.
pub const PLANNED_OPERATIONS: &[&str] = &["new", "init", "sync", "test", "verify"];
const ALLOWED_SUITES: &[&str] = &["smoke", "unit", "integration", "ui", "all"];
const ALLOWED_MANAGERS: &[&str] = &["lazy", "vim-plug", "all"];
const ALLOWED_TEMPLATES: &[&str] = &["basic", "library", "tui", "agent", "rpc", "cli"];

/// One pending plan record bound to a server session.
#[derive(Debug, Clone)]
struct StoredPlan {
    digest: String,
    session: String,
    operation: String,
    params: Value,
    created: Instant,
    consumed: bool,
}

/// Per-server-session project plan registry.
#[derive(Debug)]
pub struct ForgeProjectRegistry {
    session: String,
    counter: AtomicU64,
    plans: Mutex<HashMap<String, StoredPlan>>,
}

impl Default for ForgeProjectRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ForgeProjectRegistry {
    pub fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        Self {
            session: format!("{:x}-{nanos:x}", std::process::id()),
            counter: AtomicU64::new(1),
            plans: Mutex::new(HashMap::new()),
        }
    }

    pub fn session(&self) -> &str {
        &self.session
    }

    fn next_id(&self) -> String {
        let count = self.counter.fetch_add(1, Ordering::SeqCst);
        format!(
            "proj-{}-{count}",
            &self.session[..self.session.len().min(8)]
        )
    }

    fn prune(&self, plans: &mut HashMap<String, StoredPlan>) {
        plans.retain(|_, plan| plan.created.elapsed() < PLAN_TTL);
    }

    fn take_for_apply(&self, plan_id: &str, plan_digest: &str) -> Result<StoredPlan, McpError> {
        let mut guard = self.plans.lock().expect("project plan registry");
        self.prune(&mut guard);
        let plan = guard.get(plan_id).cloned().ok_or_else(|| {
            invalid(
                "unknown_plan",
                "project plan was not found in this server session; create a new plan",
            )
        })?;
        if plan.session != self.session {
            return Err(invalid(
                "cross_session_plan",
                "project plan belongs to another session and cannot be applied",
            ));
        }
        if plan.consumed {
            return Err(invalid(
                "plan_consumed",
                "project plan was already applied; create a new plan for another operation",
            ));
        }
        if plan.digest != plan_digest {
            return Err(invalid(
                "plan_digest_mismatch",
                "plan_digest does not match the stored project plan",
            ));
        }
        // Consume before execution so a retry cannot duplicate writes.
        if let Some(entry) = guard.get_mut(plan_id) {
            entry.consumed = true;
        }
        Ok(plan)
    }

    fn restore_on_stale(&self, plan_id: &str, digest: &str) {
        let mut guard = self.plans.lock().expect("project plan registry");
        if let Some(entry) = guard.get_mut(plan_id)
            && entry.digest == digest
        {
            entry.consumed = false;
        }
    }
}

/// Parameters for the `project` MCP tool.
#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectRequest {
    /// Action: templates | doctor | plan | apply
    pub action: String,
    /// Planned operation for plan/apply: new | init | sync | test | verify
    #[serde(default)]
    pub operation: Option<String>,
    /// Target directory (parent for new, project root for init/sync/test/verify, optional for doctor)
    #[serde(default)]
    pub target: Option<String>,
    /// Project directory name for new
    #[serde(default)]
    pub name: Option<String>,
    /// Forge template identifier (default basic for new)
    #[serde(default)]
    pub template: Option<String>,
    /// Skip nvim-pilot client configs/skills (default false)
    #[serde(default)]
    pub no_mcp: Option<bool>,
    /// Select the explicit managed development variant (basic only)
    #[serde(default)]
    pub managed: Option<bool>,
    /// Test suite for test: smoke | unit | integration | ui | all
    #[serde(default)]
    pub suite: Option<String>,
    /// Plugin manager for verify: lazy | vim-plug | all
    #[serde(default)]
    pub manager: Option<String>,
    /// Verify source; only local is allowed by this tool
    #[serde(default)]
    pub source: Option<String>,
    /// Lua profile for sync; only 5.1 is supported
    #[serde(default)]
    pub lua_version: Option<String>,
    /// Plan identifier returned by action=plan (required for apply)
    #[serde(default)]
    pub plan_id: Option<String>,
    /// Plan digest returned by action=plan (required for apply)
    #[serde(default)]
    pub plan_digest: Option<String>,
}

#[derive(Debug, Clone)]
struct PreparedOperation {
    operation: &'static str,
    canonical_root: PathBuf,
    params: Value,
    read_scope: Vec<String>,
    write_scope: Vec<String>,
    network: Value,
    execution_risk: Value,
    target_fingerprint: Value,
    forge_args: Vec<OsString>,
    cwd: PathBuf,
    target_path: Option<PathBuf>,
}

fn invalid(code: &'static str, message: impl Into<String>) -> McpError {
    McpError::invalid_request(message.into(), Some(json!({ "error_type": code })))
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
        Value::Array(values) => {
            let parts: Vec<String> = values.iter().map(canonical_json).collect();
            format!("[{}]", parts.join(","))
        }
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

fn absolute_path(raw: &str) -> Result<PathBuf, McpError> {
    let path = PathBuf::from(raw);
    if raw.trim().is_empty() {
        return Err(invalid("invalid_target", "target must not be empty"));
    }
    if path.is_absolute() {
        Ok(path)
    } else {
        let cwd = std::env::current_dir()
            .map_err(|error| invalid("invalid_target", format!("cannot resolve cwd: {error}")))?;
        Ok(cwd.join(path))
    }
}

fn lexical_clean(path: &Path) -> Result<PathBuf, McpError> {
    let mut cleaned = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                if !cleaned.pop() {
                    return Err(invalid(
                        "invalid_target",
                        "target escapes the filesystem root",
                    ));
                }
            }
            Component::CurDir => {}
            other => cleaned.push(other.as_os_str()),
        }
    }
    Ok(cleaned)
}

fn metadata_fingerprint(path: &Path) -> Result<Value, McpError> {
    let meta = fs::symlink_metadata(path).map_err(|_| {
        invalid(
            "target_missing",
            format!("target does not exist: {}", path.display()),
        )
    })?;
    let kind = if meta.file_type().is_symlink() {
        "symlink"
    } else if meta.is_dir() {
        "dir"
    } else if meta.is_file() {
        "file"
    } else {
        "other"
    };
    let mut value = serde_json::Map::new();
    value.insert("path".into(), json!(path.to_string_lossy()));
    value.insert("type".into(), json!(kind));
    if meta.file_type().is_symlink() {
        let link = fs::read_link(path)
            .map(|target| target.to_string_lossy().into_owned())
            .unwrap_or_default();
        value.insert("link_target".into(), json!(link));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        value.insert("dev".into(), json!(meta.dev()));
        value.insert("ino".into(), json!(meta.ino()));
        value.insert("mode".into(), json!(meta.mode()));
    }
    Ok(Value::Object(value))
}

/// Fingerprint the requested path plus every ancestor (symlink targets,
/// inode/device and type) and the canonical target metadata.
fn target_fingerprint(requested: &Path, canonical: Option<&Path>) -> Result<Value, McpError> {
    let absolute = lexical_clean(requested)?;
    let mut chain = Vec::new();
    let mut current = Some(absolute.as_path());
    while let Some(path) = current {
        match metadata_fingerprint(path) {
            Ok(mut entry) => {
                if let Some(object) = entry.as_object_mut() {
                    object.insert("requested_ancestor".into(), json!(true));
                }
                chain.push(entry);
            }
            Err(_) => {
                chain.push(json!({"path": path.to_string_lossy(), "type": "missing"}));
            }
        }
        current = path.parent();
    }
    if let Some(canonical) = canonical {
        match metadata_fingerprint(canonical) {
            Ok(entry) => chain.push(entry),
            Err(_) => chain.push(json!({"path": canonical.to_string_lossy(), "type": "missing"})),
        }
    }
    Ok(Value::Array(chain))
}

fn canonical_existing_dir(raw: &str) -> Result<(PathBuf, PathBuf, Value), McpError> {
    let requested = absolute_path(raw)?;
    let metadata = fs::symlink_metadata(&requested).map_err(|_| {
        invalid(
            "target_missing",
            format!("target directory does not exist: {}", requested.display()),
        )
    })?;
    if !metadata.is_dir() && !metadata.file_type().is_symlink() {
        return Err(invalid(
            "invalid_target",
            format!("target is not a directory: {}", requested.display()),
        ));
    }
    let canonical = fs::canonicalize(&requested).map_err(|error| {
        invalid(
            "invalid_target",
            format!("cannot resolve target {}: {error}", requested.display()),
        )
    })?;
    if !canonical.is_dir() {
        return Err(invalid(
            "invalid_target",
            format!("target is not a directory: {}", canonical.display()),
        ));
    }
    let fingerprint = target_fingerprint(&requested, Some(&canonical))?;
    Ok((requested, canonical, fingerprint))
}

fn normalize_bool(value: Option<bool>, default: bool) -> bool {
    value.unwrap_or(default)
}

fn normalize_template(raw: Option<&str>) -> Result<String, McpError> {
    let template = raw.unwrap_or("basic").trim();
    if !ALLOWED_TEMPLATES.contains(&template) {
        return Err(invalid(
            "invalid_parameter",
            format!("template must be one of {}", ALLOWED_TEMPLATES.join(", ")),
        ));
    }
    Ok(template.to_string())
}

fn validate_project_name(name: &str) -> Result<(), McpError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
        || name.starts_with('-')
    {
        return Err(invalid(
            "invalid_parameter",
            "name must be a single safe directory component",
        ));
    }
    Ok(())
}

fn build_prepared(operation: &'static str, params: Value) -> Result<PreparedOperation, McpError> {
    let object = params
        .as_object()
        .ok_or_else(|| invalid("invalid_parameter", "operation params must be an object"))?;
    let operation_name = object
        .get("operation")
        .and_then(Value::as_str)
        .unwrap_or(operation);
    if operation_name != operation {
        return Err(invalid(
            "invalid_parameter",
            "stored operation parameters do not match the plan operation",
        ));
    }
    let write_scope_from = |paths: Vec<String>| paths;
    match operation {
        "new" => {
            let parent_raw = object
                .get("target")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    invalid("invalid_parameter", "new requires target parent directory")
                })?;
            let name = object
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid("invalid_parameter", "new requires name"))?;
            validate_project_name(name)?;
            let template = object
                .get("template")
                .and_then(Value::as_str)
                .unwrap_or("basic");
            if !ALLOWED_TEMPLATES.contains(&template) {
                return Err(invalid(
                    "invalid_parameter",
                    format!("template must be one of {}", ALLOWED_TEMPLATES.join(", ")),
                ));
            }
            let managed = object
                .get("managed")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let no_mcp = object
                .get("no_mcp")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let (requested, canonical_parent, mut fingerprint) =
                canonical_existing_dir(parent_raw)?;
            let target_path = canonical_parent.join(name);
            if target_path.parent() != Some(canonical_parent.as_path()) {
                return Err(invalid(
                    "invalid_target",
                    "generated project path escapes the target parent",
                ));
            }
            match fs::symlink_metadata(&target_path) {
                Ok(_) => {
                    return Err(invalid(
                        "target_exists",
                        format!("target already exists: {}", target_path.display()),
                    ));
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(invalid(
                        "invalid_target",
                        format!("cannot inspect generated target: {error}"),
                    ));
                }
            }
            if let Some(chain) = fingerprint.as_array_mut() {
                chain.push(json!({
                    "path": target_path.to_string_lossy(),
                    "type": "absent",
                    "generated_target": true
                }));
            }
            let mut args: Vec<OsString> = vec![
                name.into(),
                "--template".into(),
                template.into(),
                "--path".into(),
                canonical_parent.as_os_str().to_os_string(),
            ];
            if no_mcp {
                args.push("--no-mcp".into());
            }
            if managed {
                args.push("--managed".into());
            }
            args.push("--json".into());
            let params = json!({
                "operation": "new",
                "target": requested.to_string_lossy(),
                "parent": canonical_parent.to_string_lossy(),
                "name": name,
                "template": template,
                "no_mcp": no_mcp,
                "managed": managed,
            });
            Ok(PreparedOperation {
                operation: "new",
                canonical_root: canonical_parent.clone(),
                params,
                read_scope: vec![canonical_parent.to_string_lossy().into_owned()],
                write_scope: write_scope_from(vec![target_path.to_string_lossy().into_owned()]),
                network: json!({"allowed": false, "summary": "No network access requested."}),
                execution_risk: json!({
                    "level": "writes_files",
                    "runs_project_code": false,
                    "summary": "Creates a new plugin project directory after Neovim syntax validation; no publishing or shell commands."
                }),
                target_fingerprint: fingerprint,
                forge_args: args,
                cwd: canonical_parent,
                target_path: Some(target_path),
            })
        }
        "init" | "sync" | "test" | "verify" => {
            let target_raw = object
                .get("target")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    invalid("invalid_parameter", format!("{operation} requires target"))
                })?;
            let (requested, canonical, fingerprint) = canonical_existing_dir(target_raw)?;
            let mut args: Vec<OsString> = Vec::new();
            let params = match operation {
                "init" => {
                    let template = object
                        .get("template")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|value| !value.is_empty());
                    if let Some(template) = template
                        && !ALLOWED_TEMPLATES.contains(&template)
                    {
                        return Err(invalid(
                            "invalid_parameter",
                            format!("template must be one of {}", ALLOWED_TEMPLATES.join(", ")),
                        ));
                    }
                    let managed = object
                        .get("managed")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let no_mcp = object
                        .get("no_mcp")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    args.push("--path".into());
                    args.push(canonical.as_os_str().to_os_string());
                    if let Some(template) = template {
                        args.push("--template".into());
                        args.push(template.into());
                    }
                    if no_mcp {
                        args.push("--no-mcp".into());
                    }
                    if managed {
                        args.push("--managed".into());
                    }
                    args.push("--json".into());
                    json!({
                        "operation": "init",
                        "target": requested.to_string_lossy(),
                        "canonical_root": canonical.to_string_lossy(),
                        "template": template,
                        "no_mcp": no_mcp,
                        "managed": managed,
                    })
                }
                "sync" => {
                    let lua_version = object
                        .get("lua_version")
                        .and_then(Value::as_str)
                        .unwrap_or("5.1");
                    if lua_version != "5.1" {
                        return Err(invalid(
                            "invalid_parameter",
                            "sync supports only the locked Lua 5.1 profile",
                        ));
                    }
                    args.push("--lua-version".into());
                    args.push(lua_version.into());
                    args.push("--json".into());
                    json!({
                        "operation": "sync",
                        "target": requested.to_string_lossy(),
                        "canonical_root": canonical.to_string_lossy(),
                        "lua_version": lua_version,
                    })
                }
                "test" => {
                    let suite = object.get("suite").and_then(Value::as_str).unwrap_or("all");
                    if !ALLOWED_SUITES.contains(&suite) {
                        return Err(invalid(
                            "invalid_parameter",
                            format!("suite must be one of {}", ALLOWED_SUITES.join(", ")),
                        ));
                    }
                    args.push("--suite".into());
                    args.push(suite.into());
                    args.push("--json".into());
                    json!({
                        "operation": "test",
                        "target": requested.to_string_lossy(),
                        "canonical_root": canonical.to_string_lossy(),
                        "suite": suite,
                    })
                }
                "verify" => {
                    let manager = object
                        .get("manager")
                        .and_then(Value::as_str)
                        .unwrap_or("all");
                    if !ALLOWED_MANAGERS.contains(&manager) {
                        return Err(invalid(
                            "invalid_parameter",
                            format!("manager must be one of {}", ALLOWED_MANAGERS.join(", ")),
                        ));
                    }
                    let source = object
                        .get("source")
                        .and_then(Value::as_str)
                        .unwrap_or("local");
                    if source != "local" {
                        return Err(invalid(
                            "invalid_parameter",
                            "verify accepts only source=local; remote/git sources are not authorized through MCP",
                        ));
                    }
                    args.push("--manager".into());
                    args.push(manager.into());
                    args.push("--source".into());
                    args.push(source.into());
                    args.push("--json".into());
                    json!({
                        "operation": "verify",
                        "target": requested.to_string_lossy(),
                        "canonical_root": canonical.to_string_lossy(),
                        "manager": manager,
                        "source": source,
                    })
                }
                _ => unreachable!(),
            };
            let (network, execution_risk, read_scope, write_scope) = match operation {
                "init" => (
                    json!({"allowed": false, "summary": "No network access requested."}),
                    json!({
                        "level": "writes_files",
                        "runs_project_code": false,
                        "summary": "Adds missing engineering files and never overwrites conflicting user files; no publishing."
                    }),
                    vec![canonical.to_string_lossy().into_owned()],
                    vec![canonical.to_string_lossy().into_owned()],
                ),
                "sync" => (
                    json!({
                        "allowed": true,
                        "summary": "lx sync may fetch declared locked Lua dependencies (lockfile constrained)."
                    }),
                    json!({
                        "level": "dependency_sync",
                        "runs_project_code": false,
                        "summary": "Runs Lux sync in the target project and updates lux.lock/.lux from the lockfile."
                    }),
                    vec![
                        canonical.join("lux.toml").to_string_lossy().into_owned(),
                        canonical.join("lux.lock").to_string_lossy().into_owned(),
                    ],
                    vec![
                        canonical.join(".lux").to_string_lossy().into_owned(),
                        canonical.join("lux.lock").to_string_lossy().into_owned(),
                    ],
                ),
                "test" => (
                    json!({"allowed": false, "summary": "Native test suites run in the target project; no network access is requested."}),
                    json!({
                        "level": "executes_project_code",
                        "runs_project_code": true,
                        "summary": "Runs the generated project's Lua tests via Neovim, executing project code in an isolated environment."
                    }),
                    vec![canonical.to_string_lossy().into_owned()],
                    Vec::new(),
                ),
                "verify" => (
                    json!({"allowed": false, "summary": "Local plugin-manager verification only; remote/git sources are refused."}),
                    json!({
                        "level": "executes_project_code",
                        "runs_project_code": true,
                        "summary": "Verifies plugin-manager installation from the local source with Neovim in temporary directories."
                    }),
                    vec![canonical.to_string_lossy().into_owned()],
                    Vec::new(),
                ),
                _ => unreachable!(),
            };
            Ok(PreparedOperation {
                operation,
                canonical_root: canonical.clone(),
                params,
                read_scope,
                write_scope,
                network,
                execution_risk,
                target_fingerprint: fingerprint,
                forge_args: args,
                cwd: canonical,
                target_path: None,
            })
        }
        _ => Err(invalid(
            "invalid_parameter",
            format!("operation must be one of {}", PLANNED_OPERATIONS.join(", ")),
        )),
    }
}

fn request_params(request: &ProjectRequest) -> Result<Value, McpError> {
    let operation = request
        .operation
        .as_deref()
        .ok_or_else(|| invalid("invalid_parameter", "plan/apply requires operation"))?;
    if !PLANNED_OPERATIONS.contains(&operation) {
        return Err(invalid(
            "invalid_parameter",
            format!("operation must be one of {}", PLANNED_OPERATIONS.join(", ")),
        ));
    }
    match operation {
        "new" => {
            let name = request
                .name
                .as_deref()
                .ok_or_else(|| invalid("invalid_parameter", "new requires name"))?;
            validate_project_name(name)?;
            let template = normalize_template(request.template.as_deref())?;
            let target = request
                .target
                .as_deref()
                .ok_or_else(|| invalid("invalid_parameter", "new requires target parent"))?;
            Ok(json!({
                "operation": "new",
                "target": target,
                "name": name,
                "template": template,
                "no_mcp": normalize_bool(request.no_mcp, false),
                "managed": normalize_bool(request.managed, false),
            }))
        }
        "init" => {
            let target = request
                .target
                .as_deref()
                .ok_or_else(|| invalid("invalid_parameter", "init requires target"))?;
            if let Some(suite) = &request.suite {
                let _ = suite;
                return Err(invalid(
                    "invalid_parameter",
                    "suite is only valid for operation=test",
                ));
            }
            let template = match request.template.as_deref() {
                Some(template) => Some(normalize_template(Some(template))?),
                None => None,
            };
            Ok(json!({
                "operation": "init",
                "target": target,
                "template": template,
                "no_mcp": normalize_bool(request.no_mcp, false),
                "managed": normalize_bool(request.managed, false),
            }))
        }
        "sync" => {
            let target = request
                .target
                .as_deref()
                .ok_or_else(|| invalid("invalid_parameter", "sync requires target"))?;
            let lua_version = request.lua_version.as_deref().unwrap_or("5.1");
            if lua_version != "5.1" {
                return Err(invalid(
                    "invalid_parameter",
                    "sync supports only the locked Lua 5.1 profile",
                ));
            }
            Ok(json!({
                "operation": "sync",
                "target": target,
                "lua_version": lua_version,
            }))
        }
        "test" => {
            let target = request
                .target
                .as_deref()
                .ok_or_else(|| invalid("invalid_parameter", "test requires target"))?;
            let suite = request.suite.as_deref().unwrap_or("all");
            if !ALLOWED_SUITES.contains(&suite) {
                return Err(invalid(
                    "invalid_parameter",
                    format!("suite must be one of {}", ALLOWED_SUITES.join(", ")),
                ));
            }
            Ok(json!({"operation": "test", "target": target, "suite": suite}))
        }
        "verify" => {
            let target = request
                .target
                .as_deref()
                .ok_or_else(|| invalid("invalid_parameter", "verify requires target"))?;
            let manager = request.manager.as_deref().unwrap_or("all");
            if !ALLOWED_MANAGERS.contains(&manager) {
                return Err(invalid(
                    "invalid_parameter",
                    format!("manager must be one of {}", ALLOWED_MANAGERS.join(", ")),
                ));
            }
            let source = request.source.as_deref().unwrap_or("local");
            if source != "local" {
                return Err(invalid(
                    "invalid_parameter",
                    "verify accepts only source=local; remote/git sources are not authorized through MCP",
                ));
            }
            Ok(json!({
                "operation": "verify",
                "target": target,
                "manager": manager,
                "source": source,
            }))
        }
        _ => unreachable!(),
    }
}

fn plan_digest(session: &str, prepared: &PreparedOperation) -> String {
    let material = json!({
        "schema": "nvim-pilot.project-plan/v1",
        "session": session,
        "operation": prepared.operation,
        "canonical_root": prepared.canonical_root.to_string_lossy(),
        "params": prepared.params,
        "read_scope": prepared.read_scope,
        "write_scope": prepared.write_scope,
        "network": prepared.network,
        "execution_risk": prepared.execution_risk,
        "target_fingerprint": prepared.target_fingerprint,
    });
    sha256_hex(canonical_json(&material).as_bytes())
}

fn bridge_error(command: &str, error: ForgeBridgeError) -> McpError {
    McpError::internal_error(
        format!(
            "project {} failed in the forge bridge: {}",
            command, error.message
        ),
        Some(json!({
            "error_type": error.code,
            "exit_code": error.exit_code,
            "hint": error.hint,
            "no_automatic_retry": true,
            "cleanup": error.cleanup,
        })),
    )
}

fn payload_ok(outcome: &forge::ForgeJsonOutcome) -> bool {
    outcome.exit_code == 0 && outcome.payload.get("status").and_then(Value::as_str) == Some("ok")
}

fn structured_result(
    action: &str,
    operation: Option<&str>,
    outcome: &forge::ForgeJsonOutcome,
    extra: Value,
) -> Value {
    let mut result = json!({
        "ok": payload_ok(outcome),
        "action": action,
        "operation": operation,
        "exit_code": outcome.exit_code,
        "forge": outcome.payload,
    });
    if let (Some(target), Some(extra_object)) = (result.as_object_mut(), extra.as_object()) {
        for (key, value) in extra_object {
            target.insert(key.clone(), value.clone());
        }
    }
    result
}

impl NvimPilotServer {
    fn diagnostics_only(&self) -> bool {
        !self.tool_groups.is_empty() && self.tool_groups.iter().any(|group| group == "diagnostics")
    }

    async fn run_project_action(&self, request: ProjectRequest) -> Result<Value, McpError> {
        let action = request.action.trim();
        match action {
            "templates" => {
                if request.operation.is_some()
                    || request.target.is_some()
                    || request.name.is_some()
                    || request.template.is_some()
                    || request.no_mcp.is_some()
                    || request.managed.is_some()
                    || request.suite.is_some()
                    || request.manager.is_some()
                    || request.source.is_some()
                    || request.lua_version.is_some()
                    || request.plan_id.is_some()
                    || request.plan_digest.is_some()
                {
                    return Err(invalid(
                        "invalid_parameter",
                        "templates accepts no additional parameters",
                    ));
                }
                let outcome = forge::run_json("templates", &[OsString::from("--json")], None)
                    .await
                    .map_err(|error| bridge_error("templates", error))?;
                Ok(structured_result(
                    "templates",
                    None,
                    &outcome,
                    json!({"read_only": true}),
                ))
            }
            "doctor" => {
                if request.operation.is_some()
                    || request.name.is_some()
                    || request.template.is_some()
                    || request.no_mcp.is_some()
                    || request.managed.is_some()
                    || request.suite.is_some()
                    || request.manager.is_some()
                    || request.source.is_some()
                    || request.lua_version.is_some()
                    || request.plan_id.is_some()
                    || request.plan_digest.is_some()
                {
                    return Err(invalid(
                        "invalid_parameter",
                        "doctor accepts only an optional target directory",
                    ));
                }
                let cwd = match request.target.as_deref() {
                    Some(target) => {
                        let (_, canonical, _) = canonical_existing_dir(target)?;
                        Some(canonical)
                    }
                    None => None,
                };
                let outcome =
                    forge::run_json("doctor", &[OsString::from("--json")], cwd.as_deref())
                        .await
                        .map_err(|error| bridge_error("doctor", error))?;
                Ok(structured_result(
                    "doctor",
                    None,
                    &outcome,
                    json!({
                        "read_only": true,
                        "target": cwd.map(|path| path.to_string_lossy().into_owned()),
                    }),
                ))
            }
            "plan" => {
                if request.plan_id.is_some() || request.plan_digest.is_some() {
                    return Err(invalid(
                        "invalid_parameter",
                        "plan does not accept plan_id or plan_digest",
                    ));
                }
                let params = request_params(&request)?;
                let operation = params
                    .get("operation")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let operation_static = PLANNED_OPERATIONS
                    .iter()
                    .copied()
                    .find(|candidate| *candidate == operation)
                    .ok_or_else(|| invalid("invalid_parameter", "unknown operation"))?;
                let prepared = build_prepared(operation_static, params.clone())?;
                let digest = plan_digest(self.forge_projects.session(), &prepared);
                let plan_id = self.forge_projects.next_id();
                let stored = StoredPlan {
                    digest: digest.clone(),
                    session: self.forge_projects.session().to_string(),
                    operation: operation.clone(),
                    params: prepared.params.clone(),
                    created: Instant::now(),
                    consumed: false,
                };
                {
                    let mut guard = self
                        .forge_projects
                        .plans
                        .lock()
                        .expect("project plan registry");
                    self.forge_projects.prune(&mut guard);
                    guard.insert(plan_id.clone(), stored);
                }
                Ok(json!({
                    "ok": true,
                    "action": "plan",
                    "operation": operation,
                    "plan_id": plan_id,
                    "plan_digest": digest,
                    "canonical_root": prepared.canonical_root.to_string_lossy(),
                    "target_path": prepared.target_path.map(|path| path.to_string_lossy().into_owned()),
                    "params": prepared.params,
                    "read_scope": prepared.read_scope,
                    "write_scope": prepared.write_scope,
                    "network": prepared.network,
                    "execution_risk": prepared.execution_risk,
                    "target_fingerprint": prepared.target_fingerprint,
                    "expires_in_ms": PLAN_TTL.as_millis() as u64,
                }))
            }
            "apply" => {
                if self.diagnostics_only() {
                    return Err(invalid(
                        "tool_group_restricted",
                        "diagnostics tool group allows only read-only project actions; apply is refused",
                    ));
                }
                let plan_id = request
                    .plan_id
                    .as_deref()
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| invalid("plan_required", "apply requires plan_id"))?;
                let digest = request
                    .plan_digest
                    .as_deref()
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| invalid("plan_required", "apply requires plan_digest"))?;
                // The apply request carries only plan identifiers; any changed
                // operation parameter must go through a new plan.
                if request.operation.is_some()
                    || request.target.is_some()
                    || request.name.is_some()
                    || request.template.is_some()
                    || request.no_mcp.is_some()
                    || request.managed.is_some()
                    || request.suite.is_some()
                    || request.manager.is_some()
                    || request.source.is_some()
                    || request.lua_version.is_some()
                {
                    return Err(invalid(
                        "plan_params_changed",
                        "apply accepts only plan_id and plan_digest; changing operation parameters requires a new plan",
                    ));
                }
                let plan = self.forge_projects.take_for_apply(plan_id, digest)?;
                let operation_static = PLANNED_OPERATIONS
                    .iter()
                    .copied()
                    .find(|candidate| *candidate == plan.operation)
                    .ok_or_else(|| {
                        invalid("invalid_parameter", "stored plan operation is unknown")
                    })?;
                let prepared = match build_prepared(operation_static, plan.params.clone()) {
                    Ok(prepared) => prepared,
                    Err(error) => {
                        self.forge_projects.restore_on_stale(plan_id, digest);
                        return Err(error);
                    }
                };
                let current_digest = plan_digest(self.forge_projects.session(), &prepared);
                if current_digest != plan.digest {
                    self.forge_projects.restore_on_stale(plan_id, digest);
                    return Err(McpError::invalid_request(
                        "project plan is stale: target metadata (symlink chain, canonical root or parameters) changed since plan time",
                        Some(json!({
                            "error_type": "plan_stale",
                            "plan_id": plan_id,
                            "planned_digest": plan.digest,
                            "current_digest": current_digest,
                            "suggested_action": "create a new plan and confirm it again",
                        })),
                    ));
                }
                let outcome = match forge::run_json(
                    &plan.operation,
                    &prepared.forge_args,
                    Some(&prepared.cwd),
                )
                .await
                {
                    Ok(outcome) => outcome,
                    Err(error) => return Err(bridge_error(&plan.operation, error)),
                };
                Ok(structured_result(
                    "apply",
                    Some(&plan.operation),
                    &outcome,
                    json!({
                        "plan_id": plan_id,
                        "plan_digest": plan.digest,
                        "canonical_root": prepared.canonical_root.to_string_lossy(),
                        "write_scope": prepared.write_scope,
                        "network": prepared.network,
                        "execution_risk": prepared.execution_risk,
                    }),
                ))
            }
            other => Err(invalid(
                "invalid_action",
                format!("unknown project action {other:?}; use templates, doctor, plan or apply"),
            )),
        }
    }
}

#[tool_router(router = forge_tool_router, vis = "pub")]
impl NvimPilotServer {
    #[tool(
        name = "project",
        description = "Bounded nvim-forge project operations. Read-only discovery: action=templates lists templates; action=doctor diagnoses the toolchain and optional target directory. Engineering operations new/init/sync/test/verify require action=plan first (returns plan_id, plan_digest, canonical root, normalized params, read/write scopes, network allowance and execution risk) and then action=apply with only plan_id+plan_digest. Apply re-verifies the session, plan metadata/symlink chain/inode fingerprint and rejects changed parameters, stale plans, cross-session plans, consumed plans and symlink/target drift before any write. The diagnostics tool group permits only templates, doctor and plan. Arbitrary shell commands, dev sessions, docs/build and publishing are never exposed; verify is limited to source=local and sync to Lua 5.1. Results return structuredContent plus the validated nvim-forge/v1 payload; operational failures return ok=false with the Forge exit code and no automatic retry.",
        annotations(title = "Project: nvim-forge planning and apply")
    )]
    #[instrument(skip(self))]
    pub async fn project(
        &self,
        Parameters(request): Parameters<ProjectRequest>,
    ) -> Result<CallToolResult, McpError> {
        let action = request.action.trim().to_string();
        if self.diagnostics_only() && !matches!(action.as_str(), "templates" | "doctor" | "plan") {
            return Err(invalid(
                "tool_group_restricted",
                "diagnostics tool group allows only read-only project actions (templates, doctor, plan)",
            ));
        }
        let value = self.run_project_action(request).await?;
        Ok(CallToolResult::success(vec![rmcp::model::Content::json(
            value,
        )?]))
    }
}

/// Tool router for project operations.
pub fn build_forge_tool_router() -> rmcp::handler::server::router::tool::ToolRouter<NvimPilotServer>
{
    NvimPilotServer::forge_tool_router()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_json_sorts_keys_and_nested_values() {
        let value = json!({"b": 1, "a": {"z": [2, 1], "y": true}});
        assert_eq!(
            canonical_json(&value),
            r#"{"a":{"y":true,"z":[2,1]},"b":1}"#
        );
    }

    #[test]
    fn project_names_reject_escape_components() {
        for name in ["", ".", "..", "../x", "a/b", "a\\b", "-nope"] {
            assert!(validate_project_name(name).is_err(), "{name}");
        }
        assert!(validate_project_name("demo.nvim").is_ok());
    }

    #[test]
    fn plan_digest_changes_with_params_and_session() {
        let dir = tempfile::tempdir().unwrap();
        let params =
            json!({"operation": "test", "target": dir.path().to_string_lossy(), "suite": "smoke"});
        let prepared = build_prepared("test", params).unwrap();
        let first = plan_digest("session-a", &prepared);
        assert_eq!(first, plan_digest("session-a", &prepared));
        assert_ne!(first, plan_digest("session-b", &prepared));
        let changed = build_prepared(
            "test",
            json!({"operation": "test", "target": dir.path().to_string_lossy(), "suite": "all"}),
        )
        .unwrap();
        assert_ne!(first, plan_digest("session-a", &changed));
    }

    #[test]
    fn unsupported_operations_are_not_planned() {
        for operation in [
            "dev",
            "publish",
            "build",
            "docs",
            "bootstrap",
            "skill",
            "check",
        ] {
            let request = ProjectRequest {
                action: "plan".into(),
                operation: Some(operation.into()),
                target: Some("/tmp".into()),
                ..minimal_request("plan")
            };
            assert!(request_params(&request).is_err(), "{operation}");
        }
    }

    fn minimal_request(action: &str) -> ProjectRequest {
        ProjectRequest {
            action: action.to_string(),
            operation: None,
            target: None,
            name: None,
            template: None,
            no_mcp: None,
            managed: None,
            suite: None,
            manager: None,
            source: None,
            lua_version: None,
            plan_id: None,
            plan_digest: None,
        }
    }
}
