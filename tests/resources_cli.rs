//! Integration tests for runtime resource bundles (Plan 1 U5).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use nvim_pilot::resources::{CURRENT_FILE, MANIFEST_FILE, PREVIOUS_FILE, sha256_hex};
use serde_json::Value;

fn binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_nvim-pilot"))
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

fn run(args: &[String], data_home: &Path) -> Output {
    Command::new(binary())
        .args(args)
        .env("XDG_DATA_HOME", data_home)
        .env_remove("NVIM_PILOT_FORGE_DIR")
        .current_dir(std::env::temp_dir())
        .output()
        .expect("run nvim-pilot")
}

fn run_ok(args: &[String], data_home: &Path) -> Value {
    let output = run(args, data_home);
    assert!(
        output.status.success(),
        "command {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("json output")
}

fn pack(output_dir: &Path, data_home: &Path) -> Value {
    run_ok(
        &[
            "resources".into(),
            "pack".into(),
            "--from".into(),
            repo_root().to_string_lossy().into_owned(),
            "--output".into(),
            output_dir.to_string_lossy().into_owned(),
            "--json".into(),
        ],
        data_home,
    )
}

fn copy_dir(source: &Path, dest: &Path) {
    fs::create_dir_all(dest).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let target = dest.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn resources_base(data_home: &Path) -> PathBuf {
    data_home.join("nvim-pilot").join("resources")
}

#[test]
fn pack_install_status_rollback_and_upgrade_safety() {
    let tmp = tempfile::tempdir().unwrap();
    let data_home = tmp.path().join("data");
    let good = tmp.path().join("good-bundle");
    let packed = pack(&good, &data_home);
    assert_eq!(packed["status"], "ok");
    assert_eq!(packed["version"], version());
    let digest = packed["bundle_sha256"].as_str().unwrap().to_string();
    assert_eq!(digest.len(), 64);
    assert!(good.join(MANIFEST_FILE).is_file());
    assert!(good.join("forge/pyproject.toml").is_file());
    assert!(good.join("lua/nvim-pilot/cockpit/init.lua").is_file());
    assert!(good.join("skills/nvim-forge/SKILL.md").is_file());

    // Pre-populate a valid previous version (0.7.0) to simulate an upgrade
    // from an earlier binary's complete resources.
    let base = resources_base(&data_home);
    let old_version = "0.7.0";
    let old_dir = base.join(old_version);
    copy_dir(&good, &old_dir);
    let old_manifest_path = old_dir.join(MANIFEST_FILE);
    let mut old_manifest: Value =
        serde_json::from_slice(&fs::read(&old_manifest_path).unwrap()).unwrap();
    old_manifest["version"] = Value::String(old_version.to_string());
    let old_manifest_bytes = serde_json::to_vec_pretty(&old_manifest).unwrap();
    fs::write(&old_manifest_path, &old_manifest_bytes).unwrap();
    let old_pointer = serde_json::json!({
        "version": old_version,
        "sha256": sha256_hex(&old_manifest_bytes),
        "bundle_sha256": digest,
    });
    fs::write(
        base.join(CURRENT_FILE),
        serde_json::to_vec_pretty(&old_pointer).unwrap(),
    )
    .unwrap();

    let status = run_ok(
        &["resources".into(), "status".into(), "--json".into()],
        &data_home,
    );
    assert_eq!(status["version"], old_version);
    assert_eq!(status["installed"], true);
    assert_eq!(status["verified"], true);

    // Corrupted lock file in a bundle must not replace the active version.
    let corrupt = tmp.path().join("corrupt-bundle");
    copy_dir(&good, &corrupt);
    let mut lock = fs::read(corrupt.join("lux.lock")).unwrap();
    lock.extend_from_slice(b"\n# corrupted\n");
    fs::write(corrupt.join("lux.lock"), lock).unwrap();
    let failed = run(
        &[
            "resources".into(),
            "install".into(),
            "--from".into(),
            corrupt.to_string_lossy().into_owned(),
        ],
        &data_home,
    );
    assert!(!failed.status.success());
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(
        stderr.contains("digest_mismatch") || stderr.contains("size_mismatch"),
        "{stderr}"
    );
    let status = run_ok(
        &["resources".into(), "status".into(), "--json".into()],
        &data_home,
    );
    assert_eq!(status["version"], old_version);
    assert_eq!(status["verified"], true);

    // A manifest digest mismatch and version mismatch are rejected too.
    let tampered = tmp.path().join("tampered-bundle");
    copy_dir(&good, &tampered);
    let manifest_path = tampered.join(MANIFEST_FILE);
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["bundle_sha256"] = Value::String("0".repeat(64));
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    let failed = run(
        &[
            "resources".into(),
            "install".into(),
            "--from".into(),
            tampered.to_string_lossy().into_owned(),
        ],
        &data_home,
    );
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("bundle_digest_mismatch"));

    let wrong_version = tmp.path().join("wrong-version-bundle");
    copy_dir(&good, &wrong_version);
    let manifest_path = wrong_version.join(MANIFEST_FILE);
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["version"] = Value::String("9.9.9".to_string());
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    let failed = run(
        &[
            "resources".into(),
            "install".into(),
            "--from".into(),
            wrong_version.to_string_lossy().into_owned(),
        ],
        &data_home,
    );
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("version_mismatch"));

    // A symlink inside a bundle is refused.
    let linked = tmp.path().join("linked-bundle");
    copy_dir(&good, &linked);
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/hosts", linked.join("escape")).unwrap();
    let failed = run(
        &[
            "resources".into(),
            "install".into(),
            "--from".into(),
            linked.to_string_lossy().into_owned(),
        ],
        &data_home,
    );
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("symlink_rejected"));

    // Fixed bundle upgrades the active version and records the previous one.
    let installed = run_ok(
        &[
            "resources".into(),
            "install".into(),
            "--from".into(),
            good.to_string_lossy().into_owned(),
            "--json".into(),
        ],
        &data_home,
    );
    assert_eq!(installed["status"], "ok");
    assert_eq!(installed["version"], version());
    assert_eq!(installed["previous"], old_version);
    let status = run_ok(
        &["resources".into(), "status".into(), "--json".into()],
        &data_home,
    );
    assert_eq!(status["version"], version());
    assert_eq!(status["previous"], old_version);
    assert_eq!(status["verified"], true);
    assert!(base.join(PREVIOUS_FILE).is_file());

    // Rollback restores the previous complete version; a second rollback
    // switches forward again because the previous pointer was swapped.
    let rolled = run_ok(
        &["resources".into(), "rollback".into(), "--json".into()],
        &data_home,
    );
    assert_eq!(rolled["version"], old_version);
    let status = run_ok(
        &["resources".into(), "status".into(), "--json".into()],
        &data_home,
    );
    assert_eq!(status["version"], old_version);
    assert_eq!(status["verified"], true);
    let forward = run_ok(
        &["resources".into(), "rollback".into(), "--json".into()],
        &data_home,
    );
    assert_eq!(forward["version"], version());

    // Reinstalling the identical version is idempotent and keeps its digest.
    let again = run_ok(
        &[
            "resources".into(),
            "install".into(),
            "--from".into(),
            good.to_string_lossy().into_owned(),
            "--json".into(),
        ],
        &data_home,
    );
    assert_eq!(again["bundle_sha256"], digest);
}

#[test]
fn archive_install_and_source_checkout_install_work() {
    let tmp = tempfile::tempdir().unwrap();
    let data_home = tmp.path().join("data");
    let good = tmp.path().join("bundle");
    pack(&good, &data_home);
    let archive = tmp.path().join("nvim-pilot-resources.tar.gz");
    let status = Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(&good)
        .arg(".")
        .status()
        .expect("run tar");
    assert!(status.success());
    let installed = run_ok(
        &[
            "resources".into(),
            "install".into(),
            "--from".into(),
            archive.to_string_lossy().into_owned(),
            "--json".into(),
        ],
        &data_home,
    );
    assert_eq!(installed["status"], "ok");
    assert_eq!(installed["version"], version());

    // Installing directly from a source checkout packs in memory first.
    let other_home = tmp.path().join("data-source");
    let installed = run_ok(
        &[
            "resources".into(),
            "install".into(),
            "--from".into(),
            repo_root().to_string_lossy().into_owned(),
            "--json".into(),
        ],
        &other_home,
    );
    assert_eq!(installed["status"], "ok");
    assert!(installed["files"].as_u64().unwrap() > 100);

    // Point an archive with a path escape at the installer: it must fail.
    let bad_dir = tmp.path().join("bad");
    fs::create_dir_all(bad_dir.join("nested")).unwrap();
    fs::write(bad_dir.join("nested/file"), b"x").unwrap();
    let bad_archive = tmp.path().join("bad.tar.gz");
    let status = Command::new("python3")
        .args([
            "-I",
            "-c",
            "import io,sys,tarfile; t=tarfile.open(sys.argv[1],'w:gz'); data=b'x'; ti=tarfile.TarInfo('../escape.txt'); ti.size=len(data); t.addfile(ti, io.BytesIO(data)); t.close()",
            bad_archive.to_str().unwrap(),
        ])
        .status()
        .expect("create bad archive");
    assert!(status.success());
    let failed = run(
        &[
            "resources".into(),
            "install".into(),
            "--from".into(),
            bad_archive.to_string_lossy().into_owned(),
        ],
        &data_home,
    );
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("unsafe_path"));
}

#[test]
fn installed_resources_let_a_copied_binary_run_forge_outside_the_repo() {
    let tmp = tempfile::tempdir().unwrap();
    let data_home = tmp.path().join("data");
    let good = tmp.path().join("bundle");
    pack(&good, &data_home);
    run_ok(
        &[
            "resources".into(),
            "install".into(),
            "--from".into(),
            good.to_string_lossy().into_owned(),
            "--json".into(),
        ],
        &data_home,
    );

    // Copy the binary to a directory outside the repository so only installed
    // resources can satisfy the Forge asset lookup.
    let outside = tmp.path().join("outside-bin");
    fs::create_dir_all(&outside).unwrap();
    let copied = outside.join("nvim-pilot");
    fs::copy(binary(), &copied).unwrap();
    let output = Command::new(&copied)
        .args(["templates", "--json"])
        .current_dir(tmp.path())
        .env("XDG_DATA_HOME", &data_home)
        .env_remove("NVIM_PILOT_FORGE_DIR")
        .output()
        .expect("run copied binary");
    assert!(
        output.status.success(),
        "copied binary failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let parsed: Value = serde_json::from_slice(&output.stdout).expect("json");
    assert_eq!(parsed["schema_version"], "nvim-forge/v1");
    assert_eq!(parsed["command"], "templates");
}
