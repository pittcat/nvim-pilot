use std::env;
use std::process::Command;

fn main() {
    emit_git_commit_sha();
    emit_git_dirty_status();
    emit_built_time_utc();

    emit_git_rerun_paths();
}

fn emit_git_rerun_paths() {
    let git_dir = Command::new("git")
        .args(["rev-parse", "--absolute-git-dir"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty());
    let Some(git_dir) = git_dir else {
        return;
    };
    let git_dir_path = std::path::Path::new(&git_dir);
    for rel in ["HEAD", "index"] {
        let path = git_dir_path.join(rel);
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    if let Ok(head_content) = std::fs::read_to_string(git_dir_path.join("HEAD"))
        && let Some(branch_ref) = head_content.strip_prefix("ref: ").map(|s| s.trim())
        && let Some(ref_path) = Command::new("git")
            .args([
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                branch_ref,
            ])
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
        && std::path::Path::new(&ref_path).exists()
    {
        println!("cargo:rerun-if-changed={ref_path}");
    }
}

fn get_git_commit_sha() -> Option<String> {
    let output = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()?;

    if output.status.success() {
        Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        None
    }
}

fn get_git_commit_sha_from_packaged() -> Option<String> {
    let mut packaged = std::path::PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    packaged.push(".packaged-commit");
    std::fs::read_to_string(&packaged)
        .ok()
        .and_then(|contents| contents.trim().to_string().into())
}

fn get_git_dirty_status() -> Option<String> {
    let output = Command::new("git")
        .args(["status", "--porcelain"])
        .output()
        .ok()?;

    if output.status.success() {
        let is_dirty = !output.stdout.is_empty();
        Some(if is_dirty { "true" } else { "false" }.to_string())
    } else {
        None
    }
}

fn emit_git_commit_sha() {
    println!("cargo:rerun-if-env-changed=GIT_COMMIT_SHA");

    // Get Git commit SHA
    // - packaged commit SHA overrides env var
    // - env var overrides .git
    let git_commit_sha = get_git_commit_sha_from_packaged()
        .or_else(|| env::var("GIT_COMMIT_SHA").ok())
        .or_else(get_git_commit_sha)
        .unwrap_or_else(|| "unknown".to_string());

    println!("cargo:rustc-env=GIT_COMMIT_SHA={git_commit_sha}");
}

fn emit_git_dirty_status() {
    println!("cargo:rerun-if-env-changed=GIT_DIRTY");

    // Get Git dirty status - env var overrides .git
    let git_dirty = env::var("GIT_DIRTY").unwrap_or_else(|_| {
        // fallback to running git command if not set
        get_git_dirty_status().unwrap_or_else(|| "unknown".to_string())
    });

    println!("cargo:rustc-env=GIT_DIRTY={git_dirty}");
}

fn emit_built_time_utc() {
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");

    // Get build time - SOURCE_DATE_EPOCH overrides current time
    let epoch_time = env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|epoch| epoch.parse::<i64>().ok())
        .and_then(|timestamp| chrono::DateTime::from_timestamp(timestamp, 0));
    let (build_time, source) = match epoch_time {
        Some(dt) => (dt.to_rfc3339(), "SOURCE_DATE_EPOCH"),
        None => (chrono::Utc::now().to_rfc3339(), "build_clock"),
    };

    println!("cargo:rustc-env=BUILT_TIME_UTC={build_time}");
    println!("cargo:rustc-env=BUILT_TIME_SOURCE={source}");
}
