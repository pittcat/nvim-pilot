//! Integration tests for routing `nvim-pilot <forge-command>` to the bundled
//! Python nvim-forge CLI (Plan 1 U4).

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn pilot_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_nvim-pilot"))
}

fn forge_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("forge")
}

fn write_executable(path: &Path, script: &str) {
    fs::write(path, script).expect("write script");
    let mut permissions = fs::metadata(path).expect("metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).expect("chmod");
}

fn fake_uv(dir: &Path) -> PathBuf {
    let path = dir.join("uv");
    write_executable(
        &path,
        r#"#!/bin/sh
if [ "${1:-}" = "--version" ]; then
  echo "uv 0.6.9"
  exit 0
fi
if [ -n "${FAKE_UV_ARGS_LOG:-}" ]; then
  printf '%s\n' "$@" >"$FAKE_UV_ARGS_LOG"
fi
if [ -n "${FAKE_UV_COUNT:-}" ]; then
  echo run >>"$FAKE_UV_COUNT"
fi
mode="${FAKE_UV_MODE:-ok}"
case "$mode" in
  corrupt)
    printf 'not-json\n'
    exit 0
    ;;
  oversized)
    /usr/bin/awk 'BEGIN { for (i = 0; i < 9000000; i++) printf "x" }'
    exit 0
    ;;
  protocol)
    printf '%s\n' '{"schema_version":"nvim-forge/v99","command":"templates","status":"ok","data":{},"diagnostics":[],"error":null,"message":null}'
    exit 0
    ;;
  missing_field)
    printf '%s\n' '{"schema_version":"nvim-forge/v1","command":"templates","status":"ok","data":{}}'
    exit 0
    ;;
  timeout)
    sleep 20
    exit 0
    ;;
  stderr_first)
    /usr/bin/awk 'BEGIN { for (i = 0; i < 262144; i++) printf "eeeeeeee" }' >&2
    printf '%s\n' '{"schema_version":"nvim-forge/v1","command":"templates","status":"ok","data":{"templates":[{"id":"basic"}]},"diagnostics":[],"error":null,"message":"ok"}'
    exit 0
    ;;
  term_marker)
    trap 'printf "%s\n" "NVIM_FORGE_INNER_CLEANUP:{\"pgid\":0,\"cleanup_confirmed\":true}" >&2; trap - TERM; kill -TERM $$' TERM
    sleep 20
    exit 0
    ;;
  passthrough)
    IFS= read -r line
    printf 'ECHO:%s\n' "$line"
    printf 'ERR-LINE\n' >&2
    exit 7
    ;;
  *)
    printf '%s\n' '{"schema_version":"nvim-forge/v1","command":"templates","status":"ok","data":{"templates":[{"id":"basic"}]},"diagnostics":[],"error":null,"message":"ok"}'
    exit 0
    ;;
esac
"#,
    );
    path
}

fn fake_forge_dir(root: &Path) -> PathBuf {
    let dir = root.join("forge dir");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("pyproject.toml"),
        "[project]\nname = \"nvim-forge\"\n",
    )
    .unwrap();
    fs::write(dir.join("uv.lock"), "version = 1\n").unwrap();
    dir
}

fn path_with_first(dir: &Path) -> String {
    let current = std::env::var("PATH").unwrap_or_default();
    format!("{}:{current}", dir.display())
}

fn run_pilot_fake(root: &Path, args: &[&str], extra_env: &[(&str, &str)], sink: &Path) -> Output {
    Command::new(pilot_bin())
        .args(args)
        .current_dir(root)
        .env("PATH", path_with_first(&root.join("bin")))
        .env("NVIM_PILOT_FORGE_DIR", root.join("forge dir"))
        .env("FAKE_UV_COUNT", sink.join("count"))
        .env("FAKE_UV_ARGS_LOG", sink.join("args"))
        .env("NVIM_PILOT_FORGE_TIMEOUT_MS", "600")
        .envs(extra_env.iter().copied())
        .output()
        .expect("run nvim-pilot")
}

fn setup_fake(root: &Path) -> PathBuf {
    let bin_dir = root.join("bin");
    fs::create_dir_all(&bin_dir).unwrap();
    fake_uv(&bin_dir);
    fake_forge_dir(root)
}

fn count_lines(path: &Path) -> usize {
    fs::read_to_string(path)
        .map(|text| text.lines().count())
        .unwrap_or(0)
}

#[test]
fn routed_templates_matches_direct_forge_single_json_document() {
    let tmp = tempfile::tempdir().unwrap();
    let direct = Command::new("uv")
        .args([
            "run",
            "--frozen",
            "--project",
            forge_dir().to_str().unwrap(),
            "nvim-forge",
            "templates",
            "--json",
        ])
        .current_dir(tmp.path())
        .output()
        .expect("run direct forge");
    assert!(
        direct.status.success(),
        "direct forge failed: {}",
        String::from_utf8_lossy(&direct.stderr)
    );
    let routed = Command::new(pilot_bin())
        .args(["templates", "--json"])
        .current_dir(tmp.path())
        .output()
        .expect("run routed templates");
    assert!(
        routed.status.success(),
        "routed templates failed: {}",
        String::from_utf8_lossy(&routed.stderr)
    );
    let routed_text = String::from_utf8(routed.stdout).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(routed_text.trim()).expect("one JSON doc");
    assert_eq!(parsed["schema_version"], "nvim-forge/v1");
    assert_eq!(parsed["command"], "templates");
    assert_eq!(parsed["status"], "ok");
    let direct_value: serde_json::Value = serde_json::from_slice(&direct.stdout).unwrap();
    assert_eq!(parsed["data"], direct_value["data"]);
    let ids: Vec<&str> = parsed["data"]["templates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["agent", "basic", "cli", "library", "rpc", "tui"]);
}

fn tree_snapshot(root: &Path) -> BTreeMap<String, String> {
    fn walk(dir: &Path, base: &Path, out: &mut BTreeMap<String, String>) {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name == ".git" {
                continue;
            }
            let rel = path
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            if path.is_dir() {
                out.insert(format!("{rel}/"), String::new());
                walk(&path, base, out);
            } else {
                let bytes = fs::read(&path).unwrap();
                out.insert(rel, format!("{}:{}", bytes.len(), fnv1a(&bytes)));
            }
        }
    }
    fn fnv1a(bytes: &[u8]) -> u64 {
        let mut hash: u64 = 0xcbf29ce484222325;
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn new_handles_spaces_non_ascii_paths_and_matches_direct_exit_codes() {
    let tmp = tempfile::tempdir().unwrap();
    let spaced = tmp.path().join("工作 space");
    let direct_parent = spaced.join("direct");
    let routed_parent = spaced.join("routed");
    fs::create_dir_all(&direct_parent).unwrap();
    fs::create_dir_all(&routed_parent).unwrap();
    let name = "parity-check.nvim";

    let direct = Command::new("uv")
        .args([
            "run",
            "--frozen",
            "--project",
            forge_dir().to_str().unwrap(),
            "nvim-forge",
            "new",
            name,
            "--template",
            "basic",
            "--no-mcp",
        ])
        .arg("--path")
        .arg(&direct_parent)
        .output()
        .expect("run direct forge new");
    assert!(
        direct.status.success(),
        "direct new failed: {}",
        String::from_utf8_lossy(&direct.stderr)
    );
    let routed = Command::new(pilot_bin())
        .arg("new")
        .arg(name)
        .args(["--template", "basic", "--no-mcp"])
        .arg("--path")
        .arg(&routed_parent)
        .output()
        .expect("run routed new");
    assert!(
        routed.status.success(),
        "routed new failed: {}",
        String::from_utf8_lossy(&routed.stderr)
    );
    assert_eq!(
        tree_snapshot(&direct_parent.join(name)),
        tree_snapshot(&routed_parent.join(name)),
        "generated projects differ between direct forge and routed nvim-pilot"
    );

    // Unknown template: both entry points exit with usage code 2.
    let direct_bad = Command::new("uv")
        .args([
            "run",
            "--frozen",
            "--project",
            forge_dir().to_str().unwrap(),
            "nvim-forge",
            "new",
            "bad.nvim",
            "--template",
            "nope",
            "--dry-run",
            "--no-mcp",
        ])
        .current_dir(spaced.as_path())
        .output()
        .unwrap();
    let routed_bad = Command::new(pilot_bin())
        .args([
            "new",
            "bad.nvim",
            "--template",
            "nope",
            "--dry-run",
            "--no-mcp",
        ])
        .current_dir(spaced.as_path())
        .output()
        .unwrap();
    assert_eq!(direct_bad.status.code(), Some(2));
    assert_eq!(routed_bad.status.code(), Some(2));

    // Existing target: both exit with general failure code 1.
    let direct_exists = Command::new("uv")
        .args([
            "run",
            "--frozen",
            "--project",
            forge_dir().to_str().unwrap(),
            "nvim-forge",
            "new",
            name,
            "--template",
            "basic",
            "--no-mcp",
        ])
        .arg("--path")
        .arg(&direct_parent)
        .output()
        .unwrap();
    let routed_exists = Command::new(pilot_bin())
        .arg("new")
        .arg(name)
        .args(["--template", "basic", "--no-mcp"])
        .arg("--path")
        .arg(&routed_parent)
        .output()
        .unwrap();
    assert_eq!(direct_exists.status.code(), Some(1));
    assert_eq!(routed_exists.status.code(), Some(1));

    // Non-ASCII project name: rejected before any write by both entry points.
    let direct_unicode = Command::new("uv")
        .args([
            "run",
            "--frozen",
            "--project",
            forge_dir().to_str().unwrap(),
            "nvim-forge",
            "new",
            "示例.nvim",
            "--dry-run",
            "--no-mcp",
        ])
        .current_dir(spaced.as_path())
        .output()
        .unwrap();
    let routed_unicode = Command::new(pilot_bin())
        .args(["new", "示例.nvim", "--dry-run", "--no-mcp"])
        .current_dir(spaced.as_path())
        .output()
        .unwrap();
    assert_eq!(direct_unicode.status.code(), Some(2));
    assert_eq!(routed_unicode.status.code(), Some(2));
    assert!(!spaced.join("示例.nvim").exists());
}

#[test]
fn bridge_rejects_corrupt_oversized_protocol_mismatch_and_timeout_without_retry() {
    let tmp = tempfile::tempdir().unwrap();
    let sink = tmp.path().join("sink");
    fs::create_dir_all(&sink).unwrap();
    setup_fake(tmp.path());

    for (mode, needle) in [
        ("corrupt", "invalid_json"),
        ("oversized", "output_too_large"),
        ("protocol", "protocol_mismatch"),
        ("missing_field", "protocol_mismatch"),
        ("timeout", "timeout"),
    ] {
        let _ = fs::remove_file(sink.join("count"));
        let mut envs = vec![("FAKE_UV_MODE", mode)];
        if mode == "oversized" {
            envs.push(("NVIM_PILOT_FORGE_TIMEOUT_MS", "5000"));
        }
        let output = run_pilot_fake(tmp.path(), &["templates", "--json"], &envs, &sink);
        assert!(!output.status.success(), "{mode} unexpectedly succeeded");
        assert!(
            output.stdout.is_empty(),
            "{mode} wrote unvalidated stdout: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(needle),
            "{mode} stderr missing {needle:?}: {stderr}"
        );
        assert_eq!(
            count_lines(&sink.join("count")),
            1,
            "{mode} invoked uv more than once"
        );
    }

    // A mutating command that times out must not retry or create a target.
    let _ = fs::remove_file(sink.join("count"));
    let started = Instant::now();
    let output = run_pilot_fake(
        tmp.path(),
        &["new", "never-written.nvim", "--no-mcp", "--json"],
        &[("FAKE_UV_MODE", "timeout")],
        &sink,
    );
    assert!(!output.status.success());
    assert!(started.elapsed() < Duration::from_secs(10));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("timeout"), "{stderr}");
    assert!(stderr.contains("inspect"), "{stderr}");
    assert_eq!(count_lines(&sink.join("count")), 1);
    assert!(!tmp.path().join("never-written.nvim").exists());
}

#[test]
fn bridge_drains_large_stderr_concurrently_and_reports_inner_timeout_cleanup() {
    let tmp = tempfile::tempdir().unwrap();
    let sink = tmp.path().join("sink");
    fs::create_dir_all(&sink).unwrap();
    setup_fake(tmp.path());

    // stderr exceeds both pipe buffer and retention limit before stdout is
    // written; also verify machine_timeout=None (env 0) still drains both pipes.
    for timeout_ms in ["0", "10000"] {
        let _ = fs::remove_file(sink.join("count"));
        let output = run_pilot_fake(
            tmp.path(),
            &["templates", "--json"],
            &[
                ("FAKE_UV_MODE", "stderr_first"),
                ("NVIM_PILOT_FORGE_TIMEOUT_MS", timeout_ms),
            ],
            &sink,
        );
        assert!(
            output.status.success(),
            "stderr_first failed with timeout_ms={timeout_ms}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let parsed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(parsed["command"], "templates");
        assert_eq!(count_lines(&sink.join("count")), 1);
    }

    // Bridge TERM on timeout triggers inner cleanup; inner marker on stderr is
    // collected even though the original IO future timed out.
    let output = run_pilot_fake(
        tmp.path(),
        &["templates", "--json"],
        &[
            ("FAKE_UV_MODE", "term_marker"),
            ("NVIM_PILOT_FORGE_TIMEOUT_MS", "600"),
        ],
        &sink,
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("timeout"), "{stderr}");
    assert!(
        stderr.contains("inner cleanup reported=true"),
        "inner cleanup marker was not captured: {stderr}"
    );

    let unreported = run_pilot_fake(
        tmp.path(),
        &["templates", "--json"],
        &[
            ("FAKE_UV_MODE", "timeout"),
            ("NVIM_PILOT_FORGE_TIMEOUT_MS", "600"),
        ],
        &sink,
    );
    assert!(!unreported.status.success());
    assert!(String::from_utf8_lossy(&unreported.stderr).contains("inner cleanup reported=false"));
}

#[test]
fn dev_passthrough_forwards_terminal_and_exit_status_without_json_parsing() {
    let tmp = tempfile::tempdir().unwrap();
    let sink = tmp.path().join("sink");
    fs::create_dir_all(&sink).unwrap();
    setup_fake(tmp.path());

    let mut child = Command::new(pilot_bin())
        .arg("dev")
        .current_dir(tmp.path())
        .env("PATH", path_with_first(&tmp.path().join("bin")))
        .env("NVIM_PILOT_FORGE_DIR", tmp.path().join("forge dir"))
        .env("FAKE_UV_COUNT", sink.join("count"))
        .env("FAKE_UV_ARGS_LOG", sink.join("args"))
        .env("FAKE_UV_MODE", "passthrough")
        .env("NVIM_PILOT_FORGE_TIMEOUT_MS", "600")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn dev");
    {
        use std::io::Write;
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(stdin, "hello terminal").unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(7));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stdout.contains("ECHO:hello terminal"), "{stdout}");
    assert!(stderr.contains("ERR-LINE"), "{stderr}");
    assert!(!stderr.contains("JSON"), "{stderr}");
    assert_eq!(count_lines(&sink.join("count")), 1);
    let args = fs::read_to_string(sink.join("args")).unwrap();
    let lines: Vec<&str> = args.lines().collect();
    assert!(lines.contains(&"run"), "{args}");
    assert!(lines.contains(&"--frozen"), "{args}");
    assert!(lines.contains(&"nvim-forge"), "{args}");
    assert!(lines.contains(&"dev"), "{args}");
    assert!(
        lines.iter().any(|line| line.ends_with("forge dir")),
        "project path with spaces was not passed as one argument: {args}"
    );
}

#[test]
fn forge_callback_uses_current_pilot_binary_not_path() {
    let tmp = tempfile::tempdir().unwrap();
    let fake_bin = tmp.path().join("fake-bin");
    fs::create_dir_all(&fake_bin).unwrap();
    let log = tmp.path().join("fake-pilot.log");
    write_executable(
        &fake_bin.join("nvim-pilot"),
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexit 99\n",
            log.display()
        ),
    );
    let project = tmp.path().join("existing-project");
    fs::create_dir_all(project.join("lua/thing")).unwrap();
    fs::write(project.join("lua/thing/init.lua"), "return {}\n").unwrap();
    let path = path_with_first(&fake_bin);
    let output = Command::new(pilot_bin())
        .args(["init", "--template", "basic", "--dry-run", "--json"])
        .arg("--path")
        .arg(&project)
        .env("PATH", &path)
        .output()
        .expect("run routed init");
    assert!(
        output.status.success(),
        "routed init failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let parsed: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("single JSON document");
    assert_eq!(parsed["command"], "init");
    assert_eq!(parsed["status"], "ok");
    assert!(
        !log.exists(),
        "Forge called the nvim-pilot found on PATH instead of the trusted callback binary"
    );
}

#[test]
fn normal_mcp_startup_and_management_commands_do_not_spawn_python() {
    let tmp = tempfile::tempdir().unwrap();
    let sink = tmp.path().join("sink");
    fs::create_dir_all(&sink).unwrap();
    setup_fake(tmp.path());

    let path = path_with_first(&tmp.path().join("bin"));
    for args in [vec!["skills", "list"], vec!["--help"], vec!["setup"]] {
        let output = Command::new(pilot_bin())
            .args(&args)
            .current_dir(tmp.path())
            .env("PATH", &path)
            .env("NVIM_PILOT_FORGE_DIR", tmp.path().join("forge dir"))
            .env("FAKE_UV_COUNT", sink.join("count"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?} failed");
        assert!(
            !sink.join("count").exists(),
            "{args:?} should not spawn uv/python"
        );
    }

    // Start the stdio MCP server with an immediately closed stdin: it must exit
    // without ever touching uv/python.
    let mut child = Command::new(pilot_bin())
        .current_dir(tmp.path())
        .env("PATH", &path)
        .env("NVIM_PILOT_FORGE_DIR", tmp.path().join("forge dir"))
        .env("FAKE_UV_COUNT", sink.join("count"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("stdio MCP server did not exit after closed stdin");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        !sink.join("count").exists(),
        "stdio MCP startup spawned uv/python"
    );
}

#[test]
fn reentrant_engineering_route_is_refused_for_forge_callbacks() {
    let tmp = tempfile::tempdir().unwrap();
    let sink = tmp.path().join("sink");
    fs::create_dir_all(&sink).unwrap();
    setup_fake(tmp.path());
    let output = run_pilot_fake(
        tmp.path(),
        &["new", "blocked.nvim", "--no-mcp", "--json"],
        &[("NVIM_PILOT_FORGE_ROUTED", "1")],
        &sink,
    );
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("reentrant_route"), "{stderr}");
    assert!(!sink.join("count").exists(), "reentrant route spawned uv");
    assert!(!tmp.path().join("blocked.nvim").exists());
}

#[test]
fn new_cli_template_matches_direct_forge_and_rejects_managed() {
    let tmp = tempfile::tempdir().unwrap();
    let parent = tmp.path().join("cli space 中文");
    let direct_parent = parent.join("direct");
    let routed_parent = parent.join("routed");
    fs::create_dir_all(&direct_parent).unwrap();
    fs::create_dir_all(&routed_parent).unwrap();

    let direct = Command::new("uv")
        .args([
            "run",
            "--frozen",
            "--project",
            forge_dir().to_str().unwrap(),
            "nvim-forge",
            "new",
            "finder.nvim",
            "--template",
            "cli",
            "--no-mcp",
        ])
        .arg("--path")
        .arg(&direct_parent)
        .output()
        .expect("run direct forge new cli");
    assert!(
        direct.status.success(),
        "direct new cli failed: {}",
        String::from_utf8_lossy(&direct.stderr)
    );

    let routed = Command::new(pilot_bin())
        .arg("new")
        .arg("finder.nvim")
        .args(["--template", "cli", "--no-mcp"])
        .arg("--path")
        .arg(&routed_parent)
        .output()
        .expect("run routed new cli");
    assert!(
        routed.status.success(),
        "routed new cli failed: {}",
        String::from_utf8_lossy(&routed.stderr)
    );

    assert_eq!(
        tree_snapshot(&direct_parent.join("finder.nvim")),
        tree_snapshot(&routed_parent.join("finder.nvim")),
        "cli generated trees differ between direct forge and routed nvim-pilot"
    );
    let routed_project = routed_parent.join("finder.nvim");
    assert!(routed_project.join("scripts/mock_cli.lua").is_file());
    assert!(routed_project.join(".nvim-forge.json").is_file());

    let managed_direct = Command::new("uv")
        .args([
            "run",
            "--frozen",
            "--project",
            forge_dir().to_str().unwrap(),
            "nvim-forge",
            "new",
            "managed-cli.nvim",
            "--template",
            "cli",
            "--managed",
            "--no-mcp",
        ])
        .arg("--path")
        .arg(tmp.path())
        .output()
        .expect("direct managed cli");
    let managed_routed = Command::new(pilot_bin())
        .arg("new")
        .arg("managed-cli.nvim")
        .args(["--template", "cli", "--managed", "--no-mcp"])
        .arg("--path")
        .arg(tmp.path())
        .output()
        .expect("routed managed cli");
    assert_eq!(managed_direct.status.code(), Some(2));
    assert_eq!(managed_routed.status.code(), managed_direct.status.code());
    assert!(!tmp.path().join("managed-cli.nvim").exists());
}
