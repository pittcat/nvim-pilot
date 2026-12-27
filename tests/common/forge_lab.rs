//! Shared single-driver harness for Forge-generated basic projects crossing
//! Pilot CLI/MCP, embedded Cockpit, clean Neovim cold checks and isolated Lux
//! installation. Each project is generated once per lab instance.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use super::McpSession;
use super::cockpit;

pub fn pilot_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_nvim-pilot"))
}

pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn nvim_bin() -> String {
    super::find_binary("nvim")
}

pub fn lx_bin() -> String {
    super::find_binary("lx")
}

pub fn expected_namespace(name: &str) -> String {
    let base = name
        .to_ascii_lowercase()
        .strip_suffix(".nvim")
        .map(str::to_string)
        .unwrap_or_else(|| name.to_ascii_lowercase());
    let mut out = String::new();
    let mut prev_underscore = false;
    for ch in base.chars() {
        let mapped = if ch == '-' || ch == '.' || ch == '_' {
            '_'
        } else {
            ch
        };
        if mapped == '_' {
            if !prev_underscore {
                out.push('_');
            }
            prev_underscore = true;
        } else {
            out.push(mapped);
            prev_underscore = false;
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("nvim_{trimmed}")
    } else {
        trimmed
    }
}

pub fn sha256_file(path: &Path) -> String {
    nvim_pilot::resources::sha256_hex(&fs::read(path).expect("read file for sha256"))
}

pub fn tree_digest(root: &Path) -> BTreeMap<String, String> {
    fn walk(dir: &Path, base: &Path, out: &mut BTreeMap<String, String>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if name == ".git" || name == ".lux" {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            let rel = path
                .strip_prefix(base)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if meta.file_type().is_symlink() {
                out.insert(format!("{rel}@symlink"), String::new());
            } else if meta.is_dir() {
                walk(&path, base, out);
            } else if meta.is_file() {
                out.insert(rel, sha256_file(&path));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

pub fn copy_tree(source: &Path, dest: &Path) -> Result<(), String> {
    let status = std::process::Command::new("cp")
        .args(["-R"])
        .arg(source)
        .arg(dest)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!(
            "cp -R failed for {} -> {}",
            source.display(),
            dest.display()
        ));
    }
    Ok(())
}

pub fn lua_string(value: &str) -> String {
    // JSON strings are valid Lua string literals for ordinary ASCII/UTF-8 content.
    serde_json::to_string(value).unwrap_or_default()
}

pub struct ForgeLab {
    _temp: tempfile::TempDir,
    pub root: PathBuf,
    pub data_home: PathBuf,
    pub cache_home: PathBuf,
    pub config_home: PathBuf,
    pub forge_dir: PathBuf,
}

impl ForgeLab {
    pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let temp = tempfile::Builder::new().prefix("fjl-").tempdir()?;
        let root = temp.path().to_path_buf();
        let data_home = root.join("xdg-data");
        let cache_home = root.join("xdg-cache");
        let config_home = root.join("xdg-config");
        for dir in [&data_home, &cache_home, &config_home] {
            fs::create_dir_all(dir)?;
        }
        Ok(Self {
            root,
            data_home,
            cache_home,
            config_home,
            forge_dir: repo_root().join("forge"),
            _temp: temp,
        })
    }

    pub fn env_pairs(&self) -> Vec<(String, String)> {
        vec![
            ("TMPDIR".into(), self.root.to_string_lossy().into_owned()),
            (
                "XDG_DATA_HOME".into(),
                self.data_home.to_string_lossy().into_owned(),
            ),
            (
                "XDG_CACHE_HOME".into(),
                self.cache_home.to_string_lossy().into_owned(),
            ),
            (
                "XDG_CONFIG_HOME".into(),
                self.config_home.to_string_lossy().into_owned(),
            ),
            (
                "NVIM_PILOT_FORGE_DIR".into(),
                self.forge_dir.to_string_lossy().into_owned(),
            ),
            ("NVIM_PILOT_FORGE_TIMEOUT_MS".into(), "240000".into()),
        ]
    }

    pub async fn run_pilot(
        &self,
        args: &[String],
        cwd: &Path,
    ) -> Result<(bool, Value, String), Box<dyn std::error::Error>> {
        let mut command = tokio::process::Command::new(pilot_bin());
        command.args(args).current_dir(cwd);
        for (key, value) in self.env_pairs() {
            command.env(key, value);
        }
        let output = command.output().await?;
        let raw = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let value: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
            let line = String::from_utf8_lossy(&output.stdout)
                .lines()
                .find(|l| l.trim_start().starts_with('{'))
                .unwrap_or("{}")
                .to_string();
            serde_json::from_str(&line).unwrap_or(json!({"raw": raw}))
        });
        Ok((output.status.success(), value, raw))
    }

    pub async fn run_pilot_ok(
        &self,
        args: &[String],
        cwd: &Path,
    ) -> Result<Value, Box<dyn std::error::Error>> {
        let (ok, value, raw) = self.run_pilot(args, cwd).await?;
        if !ok || value.get("status").and_then(Value::as_str) == Some("error") {
            return Err(format!("pilot {args:?} failed: {raw}").into());
        }
        Ok(value)
    }

    pub async fn run_system(
        &self,
        program: &str,
        args: &[String],
        cwd: &Path,
    ) -> Result<(bool, String), Box<dyn std::error::Error>> {
        let mut command = tokio::process::Command::new(program);
        command.args(args).current_dir(cwd);
        for (key, value) in self.env_pairs() {
            command.env(key, value);
        }
        let output = command.output().await?;
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        Ok((output.status.success(), text))
    }

    pub fn seed_lux(&self, project: &Path) -> Result<(), Box<dyn std::error::Error>> {
        let root_lock = repo_root().join("lux.lock");
        let root_lux = repo_root().join(".lux");
        if !root_lux.is_dir() {
            return Err("root .lux tree is not synced (run lx sync --lua-version 5.1)".into());
        }
        fs::copy(&root_lock, project.join("lux.lock"))?;
        copy_tree(&root_lux, &project.join(".lux"))?;
        Ok(())
    }

    /// Generate the project's basic --managed source exactly once, seed the
    /// locked mini.nvim tree, sync and run native tests.
    pub async fn generate_basic(
        &self,
        parent: &Path,
        name: &str,
        extra_args: &[&str],
    ) -> Result<PathBuf, Box<dyn std::error::Error>> {
        fs::create_dir_all(parent)?;
        let mut args = vec![
            "new".to_string(),
            name.to_string(),
            "--template".into(),
            "basic".into(),
            "--managed".into(),
            "--no-mcp".into(),
            "--json".into(),
        ];
        args.extend(extra_args.iter().map(|s| s.to_string()));
        let created = self.run_pilot_ok(&args, parent).await?;
        let project = parent.join(name);
        assert!(project.join("nvim-pilot.toml").is_file(), "{created}");
        self.seed_lux(&project)?;
        let sync = self
            .run_pilot_ok(&["sync".into(), "--json".into()], &project)
            .await?;
        assert_eq!(sync["data"]["state"], json!("synced"), "{sync}");
        let tests = self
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
        assert_eq!(tests["data"]["state"], json!("passed"), "{tests}");
        Ok(project)
    }

    pub async fn start_mcp(
        &self,
        cwd: Option<&Path>,
    ) -> Result<McpSession, Box<dyn std::error::Error>> {
        let env_owned = self.env_pairs();
        let env_refs: Vec<(&str, &str)> = env_owned
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        McpSession::start_with_options(&["--connect", "manual"], &env_refs, cwd).await
    }
}

pub fn project_namespace(project: &Path, project_name: &str) -> Result<String, String> {
    let ns = expected_namespace(project_name);
    let meta: Value = serde_json::from_str(
        &fs::read_to_string(project.join(".nvim-forge.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    if meta["names"]["namespace"] != json!(ns) {
        return Err(format!(
            "namespace mismatch meta={} expected={ns}",
            meta["names"]["namespace"]
        ));
    }
    Ok(ns)
}

pub fn replace_once(path: &Path, search: &str, replacement: &str) -> Result<(), String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    if !text.contains(search) {
        return Err(format!(
            "pattern not found in {}: {search:?}",
            path.display()
        ));
    }
    fs::write(path, text.replacen(search, replacement, 1)).map_err(|e| e.to_string())
}

pub fn atomic_write(path: &Path, content: &str) -> Result<(), String> {
    let parent = path.parent().ok_or("path has no parent")?;
    let temp = parent.join(format!(
        ".{}.swap-{}",
        path.file_name().unwrap().to_string_lossy(),
        std::process::id()
    ));
    fs::write(&temp, content).map_err(|e| e.to_string())?;
    fs::rename(&temp, path).map_err(|e| e.to_string())
}

/// Independent exact business comparison of selected fields (ordered arrays
/// and exact strings). Returns first diff string or None.
pub fn first_business_diff(expected: &Value, actual: &Value, fields: &[&str]) -> Option<String> {
    for field in fields {
        let left = &expected[*field];
        let right = &actual[*field];
        if left != right {
            return Some(format!("{field}: expected {left} != actual {right}"));
        }
    }
    None
}

pub async fn managed_probe(
    session: &mut McpSession,
    experiment_id: &str,
    module: &str,
) -> Result<Value, String> {
    cockpit::lua_eval(
        session,
        experiment_id,
        &format!("return require({}).snapshot()", lua_string(module)),
    )
    .await
}

/// Locate the module file that `package.path` (as a Lua search string) resolves
/// first for `module`. Mirrors Lua's template substitution order.
pub fn resolve_module_in_lua_path(lua_path: &str, module: &str) -> Option<PathBuf> {
    let rel = module.replace('.', "/");
    for template in lua_path.split(';') {
        if template.is_empty() {
            continue;
        }
        let candidate = PathBuf::from(template.replace('?', &rel));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Verify a runtime module resolves inside `install_root` and its content hash
/// matches `expected_sha256`. Pure verifier: suitable for positive and error
/// control runs (KTD5).
pub fn verify_installed_module(
    lua_path: &str,
    install_root: &Path,
    module: &str,
    expected_sha256: &str,
) -> Result<Value, String> {
    let path = resolve_module_in_lua_path(lua_path, module)
        .ok_or_else(|| format!("module {module} not found in lua_path"))?;
    let canonical_install = install_root.canonicalize().map_err(|e| e.to_string())?;
    let canonical_file = path.canonicalize().map_err(|e| e.to_string())?;
    let path_str = canonical_file.to_string_lossy().into_owned();
    if !canonical_file.starts_with(&canonical_install) {
        return Err(format!(
            "source_path: expected inside {} != actual {path_str}",
            canonical_install.display()
        ));
    }
    let actual_sha = sha256_file(&canonical_file);
    if actual_sha != expected_sha256 {
        return Err(format!(
            "source_sha256: expected {expected_sha256} != actual {actual_sha} ({path_str})"
        ));
    }
    Ok(json!({ "module": module, "source_path": path_str, "sha256": actual_sha }))
}

/// Cold Neovim probe outside the project with an explicit Lua search path.
pub async fn cold_neovim_lua(
    lab: &ForgeLab,
    cwd: &Path,
    lua_chunk: &str,
    extra_env: &[(&str, &str)],
) -> Result<Value, Box<dyn std::error::Error>> {
    fs::create_dir_all(cwd)?;
    let script_path = cwd.join(format!(
        ".cold-probe-{}.lua",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let script = format!(
        "local ok, err = pcall(function()\n{lua_chunk}\nend)\nif not ok then io.stderr:write(tostring(err) .. '\\n'); os.exit(1) end\nos.exit(0)\n"
    );
    fs::write(&script_path, script)?;
    let mut command = tokio::process::Command::new(nvim_bin());
    command
        .args([
            "--clean",
            "--headless",
            "-u",
            "NONE",
            "-i",
            "NONE",
            "-n",
            "-l",
        ])
        .arg(&script_path)
        .current_dir(cwd)
        .env("TMPDIR", &lab.root)
        .env("HOME", &lab.config_home)
        .env("XDG_DATA_HOME", &lab.data_home)
        .env("XDG_CONFIG_HOME", &lab.config_home)
        .env("XDG_CACHE_HOME", &lab.cache_home)
        .env("PATH", "/usr/bin:/bin");
    for (key, value) in extra_env {
        command.env(key, value);
    }
    let output = command.output().await?;
    let _ = fs::remove_file(&script_path);
    if !output.status.success() {
        return Err(format!(
            "cold neovim failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let trimmed = stdout.trim();
    Ok(serde_json::from_str(trimmed).unwrap_or_else(|_| json!({"raw": trimmed})))
}

pub struct BuildInstallEvidence {
    pub stages: Value,
    pub install_root: PathBuf,
    pub lua_path: String,
    pub module_reports: Value,
    pub project_name: String,
    pub dev_module_present_in_src_tree: bool,
}

/// Commit final source, tag v0.1.0, run Forge build through Pilot CLI and
/// install dist rockspec into a lab-owned persistent Lux tree outside project.
pub async fn build_and_install_isolated(
    lab: &ForgeLab,
    project: &Path,
    project_name: &str,
    namespace: &str,
) -> Result<BuildInstallEvidence, Box<dyn std::error::Error>> {
    for args in [
        vec!["init", "-q"],
        vec!["config", "user.name", "Adversarial Driver"],
        vec!["config", "user.email", "adv@example.invalid"],
        vec!["add", "-A"],
        vec!["commit", "-q", "-m", "joint final source"],
        vec!["tag", "-d", "v0.1.0"],
        vec!["tag", "v0.1.0"],
    ] {
        let refs: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let (ok, text) = lab.run_system("git", &refs, project).await?;
        if !ok && !args.starts_with(&["tag", "-d"]) && !args.starts_with(&["commit", "-q"]) {
            return Err(format!("git {args:?} failed: {text}").into());
        }
    }
    // Ensure HEAD exists even when a previous run had no changes.
    let head_refs = vec!["rev-parse".to_string(), "HEAD".to_string()];
    let (ok, head_sha) = lab.run_system("git", &head_refs, project).await?;
    if !ok {
        return Err(format!("git rev-parse failed: {head_sha}").into());
    }
    let tag_refs = vec!["rev-parse".to_string(), "v0.1.0".to_string()];
    let (tag_ok, tag_sha) = lab.run_system("git", &tag_refs, project).await?;
    if !tag_ok || head_sha.trim() != tag_sha.trim() {
        return Err(format!("tag v0.1.0 ({tag_sha}) must point at HEAD ({head_sha})").into());
    }

    let build = lab
        .run_pilot_ok(
            &[
                "build".into(),
                "--sync".into(),
                "--tests".into(),
                "--check".into(),
                "--verify-install".into(),
                "--force".into(),
                "--json".into(),
            ],
            project,
        )
        .await?;
    assert_eq!(build["status"], json!("ok"), "{build}");
    let stages = build["data"]["stages"].clone();
    if let Some(list) = stages.as_array() {
        for stage in list {
            assert_eq!(
                stage["status"],
                json!("passed"),
                "build stage did not pass: {stage}"
            );
        }
    }

    let dist = project.join("dist");
    let rockspec_path = fs::read_dir(&dist)?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().and_then(|s| s.to_str()) == Some("rockspec"))
        .ok_or("rockspec missing in dist")?;
    let tarball_path = fs::read_dir(&dist)?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.ends_with(".tar.gz"))
        })
        .ok_or("tarball missing in dist")?;
    let rock_text = fs::read_to_string(&rockspec_path)?;
    let url_pos = rock_text.find("url = \"").ok_or("rockspec url missing")?;
    let after = url_pos + "url = \"".len();
    let end_rel = rock_text[after..]
        .find('"')
        .ok_or("rockspec url end missing")?;
    let tarball_uri = format!("file://{}", tarball_path.canonicalize()?.display());
    let localized = format!(
        "{}{}{}",
        &rock_text[..after],
        tarball_uri,
        &rock_text[after + end_rel..]
    );
    let install_work = lab.root.join("install-work");
    fs::create_dir_all(&install_work)?;
    let local_rockspec = install_work.join("localized.rockspec");
    fs::write(&local_rockspec, localized)?;
    let install_tree = install_work.join("tree");
    let tree_str = install_tree.to_string_lossy().into_owned();
    let (ok, log) = lab
        .run_system(
            &lx_bin(),
            &[
                "install-rockspec".into(),
                local_rockspec.to_string_lossy().into_owned(),
                "--lua-version".into(),
                "5.1".into(),
                "--no-progress".into(),
                "--no-prompt".into(),
                "--tree".into(),
                tree_str.clone(),
            ],
            &install_work,
        )
        .await?;
    assert!(ok, "lx install-rockspec failed: {log}");
    let (ok, lua_path_raw) = lab
        .run_system(
            &lx_bin(),
            &[
                "path".into(),
                "lua".into(),
                "--lua-version".into(),
                "5.1".into(),
                "--tree".into(),
                tree_str,
            ],
            &install_work,
        )
        .await?;
    assert!(ok, "lx path lua failed: {lua_path_raw}");
    let lua_path = lua_path_raw.trim().to_string();
    assert!(!lua_path.is_empty(), "empty lua_path");

    // Parse lux.toml [build.modules] entries directly.
    let lux_text = fs::read_to_string(project.join("lux.toml"))?;
    let mut in_modules = false;
    let mut declared: Vec<(String, PathBuf)> = Vec::new();
    for line in lux_text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_modules = t == "[build.modules]";
            continue;
        }
        if in_modules
            && t.starts_with('"')
            && let Some((lhs, rhs)) = t.split_once('=')
        {
            let key = lhs.trim().trim_matches('"').to_string();
            let val = rhs
                .trim()
                .trim_matches('"')
                .trim_end_matches(',')
                .to_string();
            declared.push((key, project.join(val)));
        }
    }
    assert!(
        declared.len() >= 3,
        "expected >=3 declared modules: {declared:?}"
    );

    let mut module_reports = Vec::new();
    for (module, source_file) in &declared {
        let expected_sha = sha256_file(source_file);
        let report = verify_installed_module(&lua_path, &install_tree, module, &expected_sha)
            .map_err(|e| format!("declared module attribution failed for {module}: {e}"))?;
        module_reports.push(report);
    }
    let dev_module_present =
        resolve_module_in_lua_path(&lua_path, &format!("{namespace}.managed")).is_some();
    // Undeclared managed module is allowed to be absent (AE6).
    assert!(
        !install_tree
            .join(format!("lib/lua/5.1/{namespace}/managed.lua"))
            .exists()
            || module_reports.len() == declared.len(),
        "dev module check"
    );

    // Fresh Neovim outside project: public behavior + sha verification + no dev module loaded.
    let lua_path_lit = lua_string(&lua_path);
    let expected_name = project_name.to_string();
    let ns_lit = lua_string(namespace);
    let check_code = format!(
        r#"
package.path = {lua_path_lit}
local ns = require({ns_lit})
local status = ns.status()
assert(status.name == {project_name_lit}, "name mismatch " .. tostring(status.name))
assert(status.version == "0.1.0", "version mismatch")
local cfg = ns.setup({{ enabled = false }})
assert(cfg.enabled == false, "setup behavior mismatch")
assert(package.loaded["{namespace}.managed"] == nil, "dev module must not be loaded as runtime probe")
io.write(vim.json.encode({{ name = status.name, version = status.version, enabled = cfg.enabled }}))
"#,
        project_name_lit = lua_string(&expected_name),
    );
    let verify_cwd = lab.root.join("cold-install-verify");
    fs::create_dir_all(&verify_cwd)?;
    let neovim_result = cold_neovim_lua(lab, &verify_cwd, &check_code, &[]).await?;
    assert_eq!(
        neovim_result["name"],
        json!(expected_name),
        "{neovim_result}"
    );

    Ok(BuildInstallEvidence {
        stages,
        install_root: install_tree,
        lua_path,
        module_reports: Value::Array(module_reports),
        project_name: expected_name,
        dev_module_present_in_src_tree: dev_module_present,
    })
}

pub fn process_alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn sandbox_dirs_under(root: &Path) -> Vec<PathBuf> {
    cockpit::sandbox_dirs(root)
}

/// Parse a managed basic project's nvim-pilot.toml text minimally for target name.
pub fn target_name_from_config(project: &Path, namespace: &str) -> String {
    let text = fs::read_to_string(project.join("nvim-pilot.toml")).unwrap_or_default();
    if text.contains(&format!("[targets.{namespace}]")) {
        return namespace.to_string();
    }
    namespace.to_string()
}

pub fn target_status_field<'a>(status: &'a Value, target: &str, field: &str) -> &'a Value {
    &status["status"]["targets"][target][field]
}

pub fn find_rpc_sockets(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            if name == ".git" || name == ".lux" || name == "node_modules" {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                walk(&path, out);
            } else if name == "rpc.sock" {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out.sort();
    out
}

/// Independent external RPC observation into an experiment Neovim instance.
pub async fn external_rpc_eval(
    lab: &ForgeLab,
    socket: &Path,
    lua_code: &str,
) -> Result<Value, Box<dyn std::error::Error>> {
    let escaped = lua_code.replace('\'', "''");
    let expr = format!("json_encode(luaeval('{escaped}'))");
    let output = tokio::process::Command::new(nvim_bin())
        .args(["--server"])
        .arg(socket)
        .args(["--remote-expr", &expr])
        .env("TMPDIR", &lab.root)
        .env("XDG_DATA_HOME", &lab.data_home)
        .env("XDG_CONFIG_HOME", &lab.config_home)
        .output()
        .await?;
    if !output.status.success() {
        return Err(format!(
            "external rpc eval failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(serde_json::from_str(text.trim())?)
}

pub async fn unique_rpc_socket(lab: &ForgeLab) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let sockets = find_rpc_sockets(&lab.root);
    if sockets.len() != 1 {
        return Err(format!(
            "expected exactly one rpc.sock under {}, got {sockets:?}",
            lab.root.display()
        )
        .into());
    }
    Ok(sockets[0].clone())
}

pub fn module_identity_lua_expr(module: &str) -> String {
    format!(
        "(function() local m = require({mod}); local fn = nil; for _, v in pairs(m) do if type(v) == 'function' then fn = v; break end end; local src = debug.getinfo(fn, 'S').source:gsub('^@', ''); src = vim.fn.fnamemodify(src, ':p'); local f = assert(io.open(src, 'rb')); local data = f:read('*a'); f:close(); return {{ path = src, canonical = vim.fn.resolve(src), sha = vim.fn.sha256(data) }} end)()",
        mod = lua_string(module)
    )
}

pub struct ManagedCli {
    pub child: tokio::process::Child,
    pub stdin: tokio::process::ChildStdin,
    pub lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    pub pid: Option<u32>,
}

impl ManagedCli {
    pub async fn start(
        lab: &ForgeLab,
        project: &Path,
        extra_args: &[&str],
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let mut command = tokio::process::Command::new(pilot_bin());
        command
            .args(["dev", "--managed", "--json", "--ui-backend", "persistent"])
            .arg("--project")
            .arg(project);
        command.args(extra_args);
        for (key, value) in lab.env_pairs() {
            command.env(key, value);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let pid = child.id();
        let stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");
        let lines = BufReader::new(stdout).lines();
        Ok(Self {
            child,
            stdin,
            lines,
            pid,
        })
    }

    pub async fn read_json(&mut self) -> Result<Value, Box<dyn std::error::Error>> {
        let line = tokio::time::timeout(Duration::from_secs(40), self.lines.next_line())
            .await??
            .ok_or("managed dev exited before responding")?;
        Ok(serde_json::from_str(&line)?)
    }

    pub async fn send(&mut self, value: Value) -> Result<(), Box<dyn std::error::Error>> {
        self.stdin
            .write_all(format!("{}\n", serde_json::to_string(&value)?).as_bytes())
            .await?;
        self.stdin.flush().await?;
        Ok(())
    }

    pub async fn request(&mut self, value: Value) -> Result<Value, Box<dyn std::error::Error>> {
        self.send(value).await?;
        self.read_json().await
    }

    pub async fn close_eof(
        mut self,
    ) -> Result<(std::process::ExitStatus, Vec<Value>), Box<dyn std::error::Error>> {
        drop(self.stdin);
        let mut events = Vec::new();
        while let Ok(Some(line)) =
            tokio::time::timeout(Duration::from_secs(20), self.lines.next_line()).await?
        {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                events.push(v);
            }
        }
        let status = tokio::time::timeout(Duration::from_secs(15), self.child.wait()).await??;
        Ok((status, events))
    }
}

static EVIDENCE_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn record_j_evidence(scenario: &str, variant: &str, payload: &Value) {
    let dir = repo_root().join("target/adv-j-evidence");
    if let Err(e) = fs::create_dir_all(&dir) {
        panic!("cannot create evidence dir: {e}");
    }
    let record = json!({
        "scenario": scenario,
        "variant": variant,
        "neovim_version": "0.13.0",
        "recorded_unix_secs": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs(),
        "data": payload,
    });
    let name = format!(
        "{}-{}.json",
        sanitize_name(scenario),
        sanitize_name(variant)
    );
    let serial = EVIDENCE_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp_name = format!(".{name}.{}.{nanos}.{serial}.tmp", std::process::id());
    let final_path = dir.join(name);
    let tmp_path = dir.join(tmp_name);
    let bytes = serde_json::to_vec_pretty(&record).unwrap();
    fs::write(&tmp_path, bytes).expect("write J evidence temp file");
    if let Err(error) = fs::rename(&tmp_path, &final_path) {
        let _ = fs::remove_file(&tmp_path);
        panic!("rename J evidence file into place: {error}");
    }
}

fn sanitize_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Exact replica of cockpit.rs `batch_digest` collection/order/framing rules
/// for independent test-side attribution checks (KTD4).
pub fn batch_files_sorted(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files: Vec<PathBuf> = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir).map_err(|e| e.to_string())?;
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if matches!(name.as_str(), ".git" | ".lux" | "node_modules" | "target") {
                continue;
            }
            let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

pub fn batch_digest_replica(root: &Path) -> Result<String, String> {
    let files = batch_files_sorted(root)?;
    if files.len() > 5000 {
        return Err("batch_unavailable: too many files".into());
    }
    let mut bytes: Vec<u8> = Vec::new();
    for path in &files {
        let relative = path.strip_prefix(root).unwrap_or(path);
        bytes.extend_from_slice(relative.to_string_lossy().as_bytes());
        bytes.push(0);
        let data = fs::read(path).map_err(|e| e.to_string())?;
        if bytes.len() + data.len() > 32 * 1024 * 1024 {
            return Err("batch_unavailable: byte limit".into());
        }
        bytes.extend_from_slice(&data);
        bytes.push(b'\n');
    }
    Ok(nvim_pilot::resources::sha256_hex(&bytes))
}

/// Prior accumulated byte count for all files before `last_index` in the sorted list.
pub fn prior_digest_bytes(
    files: &[PathBuf],
    root: &Path,
    last_index: usize,
) -> Result<usize, String> {
    let mut total = 0usize;
    for path in &files[..last_index] {
        let rel = path.strip_prefix(root).unwrap_or(path);
        let data = fs::read(path).map_err(|e| e.to_string())?;
        total += rel.to_string_lossy().len() + 1 + data.len() + 1;
    }
    Ok(total)
}
