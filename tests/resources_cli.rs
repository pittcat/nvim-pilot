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

use serde_json::json;

mod common;
use common::cockpit as cpc;
use common::forge_lab as fl;

async fn plan_managed_raw(
    session: &mut common::McpSession,
    project: &Path,
) -> Result<Value, String> {
    cpc::debug_sandbox(
        session,
        serde_json::json!({
            "action": "plan", "mode": "custom", "plugin_source": "link",
            "ui_backend": "persistent",
            "managed": { "target": project }, "confirm_trusted": true,
            "allow_network": false,
        }),
    )
    .await
}

#[tokio::test]
async fn j15_fresh_installed_bundle_missing_rx_preflight_block_and_pointer_fallback()
-> Result<(), Box<dyn std::error::Error>> {
    let lab = fl::ForgeLab::new()?;
    let project = lab
        .generate_basic(&lab.root.join("host"), "j15-res.nvim", &[])
        .await?;
    let ns = fl::project_namespace(&project, "j15-res.nvim").map_err(std::io::Error::other)?;

    let pack_dir = lab.root.join("packed-bundle");
    let packed = pack(&pack_dir, &lab.data_home);
    assert_eq!(packed["status"], json!("ok"), "{packed}");
    let installed = run_ok(
        &[
            "resources".into(),
            "install".into(),
            "--from".into(),
            pack_dir.to_string_lossy().into_owned(),
            "--json".into(),
        ],
        &lab.data_home,
    );
    assert_eq!(installed["status"], json!("ok"), "{installed}");
    let base = resources_base(&lab.data_home);
    let bundle_root = base.join(version());
    assert!(
        bundle_root
            .join("lua/nvim-pilot/cockpit/init.lua")
            .is_file()
    );
    assert!(base.join(CURRENT_FILE).is_file());
    let bundle_lux_dir = bundle_root.join(".lux/5.1");
    let bundle_has_lux = bundle_lux_dir.exists();
    let bundle_has_rx_src = fs::read_dir(&bundle_lux_dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            entry.file_name().to_string_lossy().contains("rxlua@")
                && entry.path().join("src/rx.lua").is_file()
        });
    assert!(
        bundle_has_rx_src,
        "fresh bundle must ship rxlua src: {bundle_root:?}"
    );
    let bundle_canon = bundle_root.canonicalize()?;

    let mut session = lab.start_mcp(Some(&lab.root)).await?;

    // Fresh installed bundle carries rxlua: preflight passes and both Cockpit and rx load from bundle.
    let plan_installed = plan_managed_raw(&mut session, &project)
        .await
        .map_err(std::io::Error::other)?;
    let pm = &plan_installed["data"]["plan"]["managed"];
    assert_eq!(pm["resource"]["kind"], json!("installed"), "{pm}");
    assert_eq!(pm["preflight_ok"], json!(true), "{pm}");
    assert_eq!(pm["capabilities"]["rx_available"], json!(true), "{pm}");

    let created_bundle =
        cpc::plan_and_create_managed(&mut session, &project, serde_json::json!({}))
            .await
            .map_err(std::io::Error::other)?;
    assert_eq!(
        created_bundle["data"]["managed"]["resource"]["kind"],
        json!("installed")
    );
    let bid = cpc::experiment_id(&created_bundle).map_err(std::io::Error::other)?;
    let bpid = cpc::experiment_pid(&created_bundle).map_err(std::io::Error::other)?;
    let cock_src_b = cpc::lua_eval(&mut session, &bid, "return (function() local s = debug.getinfo(require('nvim-pilot.cockpit').setup, 'S').source:gsub('^@',''); return vim.fn.fnamemodify(s, ':p') end)()").await.map_err(std::io::Error::other)?;
    let rx_path_b = cpc::lua_eval(
        &mut session,
        &bid,
        "return package.searchpath('rx', package.path)",
    )
    .await
    .map_err(std::io::Error::other)?;
    assert!(
        PathBuf::from(cock_src_b.as_str().unwrap())
            .canonicalize()?
            .starts_with(&bundle_canon),
        "Cockpit must load from installed bundle: {cock_src_b}"
    );
    assert!(
        PathBuf::from(rx_path_b.as_str().unwrap())
            .canonicalize()?
            .starts_with(&bundle_canon),
        "rx must load from installed bundle .lux: {rx_path_b}"
    );
    cpc::destroy_clean(&mut session, &bid)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!fl::process_alive(bpid));

    // Removing bundled .lux on disk still triggers explicit missing-rx preflight failure with zero residue.
    let bundle_lux_backup = lab.root.join("bundle-lux-hidden");
    fs::rename(&bundle_lux_dir, &bundle_lux_backup)?;
    let plan_missing_rx = plan_managed_raw(&mut session, &project)
        .await
        .map_err(std::io::Error::other)?;
    let pm_missing = &plan_missing_rx["data"]["plan"]["managed"];
    assert_eq!(
        pm_missing["resource"]["kind"],
        json!("installed"),
        "{pm_missing}"
    );
    assert_eq!(pm_missing["preflight_ok"], json!(false), "{pm_missing}");
    assert_eq!(pm_missing["capabilities"]["rx_available"], json!(false));
    assert!(
        pm_missing["preflight_errors"].to_string().contains("rxlua"),
        "{pm_missing}"
    );
    let digest = plan_missing_rx["data"]["plan"]["trust_digest"]
        .as_str()
        .unwrap()
        .to_string();
    let create_failed = cpc::debug_sandbox(
        &mut session,
        serde_json::json!({
            "action": "create", "mode": "custom", "plugin_source": "link",
            "ui_backend": "persistent", "managed": { "target": project },
            "confirm_trusted": true, "trust_digest": digest, "allow_network": false,
        }),
    )
    .await;
    assert!(
        create_failed.is_err(),
        "create must fail preflight on rx-less bundle: {create_failed:?}"
    );
    assert!(
        cpc::list_experiments(&mut session)
            .await
            .map_err(std::io::Error::other)?
            .is_empty()
    );
    assert!(
        fl::sandbox_dirs_under(&lab.root).is_empty(),
        "preflight failure must not leave sandbox dirs"
    );
    fs::rename(&bundle_lux_backup, &bundle_lux_dir)?;

    // Remove pointer -> falls back to compliant source checkout and starts, loading rx & Cockpit from checkout.
    let pointer_path = base.join(CURRENT_FILE);
    let pointer_backup = base.join("current.json.j15-backup");
    fs::rename(&pointer_path, &pointer_backup)?;
    let plan_checkout = plan_managed_raw(&mut session, &project)
        .await
        .map_err(std::io::Error::other)?;
    let pm2 = &plan_checkout["data"]["plan"]["managed"];
    assert_eq!(
        pm2["resource"]["kind"],
        json!("source"),
        "pointer removal must fall back to source checkout: {pm2}"
    );
    assert_eq!(pm2["preflight_ok"], json!(true), "{pm2}");

    let created = cpc::plan_and_create_managed(&mut session, &project, serde_json::json!({}))
        .await
        .map_err(std::io::Error::other)?;
    let id = cpc::experiment_id(&created).map_err(std::io::Error::other)?;
    let pid = cpc::experiment_pid(&created).map_err(std::io::Error::other)?;
    let cock_src = cpc::lua_eval(&mut session, &id, "return (function() local s = debug.getinfo(require('nvim-pilot.cockpit').setup, 'S').source:gsub('^@',''); return vim.fn.fnamemodify(s, ':p') end)()").await.map_err(std::io::Error::other)?;
    let rx_path = cpc::lua_eval(
        &mut session,
        &id,
        "return package.searchpath('rx', package.path)",
    )
    .await
    .map_err(std::io::Error::other)?;
    let repo_root = fl::repo_root().canonicalize()?;
    assert!(
        PathBuf::from(cock_src.as_str().unwrap())
            .canonicalize()?
            .starts_with(&repo_root),
        "Cockpit loaded from source checkout: {cock_src}"
    );
    assert!(
        PathBuf::from(rx_path.as_str().unwrap())
            .canonicalize()?
            .starts_with(&repo_root)
            && rx_path.as_str().unwrap().contains(".lux/5.1"),
        "rx loaded from source checkout .lux: {rx_path}"
    );
    cpc::destroy_clean(&mut session, &id)
        .await
        .map_err(std::io::Error::other)?;
    assert!(!fl::process_alive(pid));
    session.close().await;

    // Restore pointer -> fresh installed bundle runs again directly from bundle.
    fs::rename(&pointer_backup, &pointer_path)?;
    let mut session2 = lab.start_mcp(Some(&lab.root)).await?;
    let plan_again = plan_managed_raw(&mut session2, &project)
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        plan_again["data"]["plan"]["managed"]["resource"]["kind"],
        json!("installed")
    );
    assert_eq!(
        plan_again["data"]["plan"]["managed"]["preflight_ok"],
        json!(true),
        "{plan_again}"
    );
    session2.close().await;
    assert!(fl::sandbox_dirs_under(&lab.root).is_empty());

    fl::record_j_evidence(
        "J15",
        "fresh-installed-bundle-rx-and-pointer-fallback",
        &json!({
            "pack_contains_lux_tree": bundle_has_lux,
            "fresh_installed_bundle_selected_kind": pm["resource"]["kind"],
            "fresh_installed_bundle_preflight_ok": true,
            "fresh_installed_bundle_loaded_cockpit_and_rx_from_bundle": true,
            "missing_rx_bundle_preflight_blocked": true,
            "missing_rx_bundle_error_contains_rxlua": true,
            "zero_experiment_or_sandbox_dir_after_preflight_rejection": true,
            "pointer_removed_fallback_kind": pm2["resource"]["kind"],
            "fallback_loaded_cockpit_from_checkout": true,
            "fallback_loaded_rx_from_checkout_lux": true,
            "pointer_restored_installed_bundle_preflight_ok": true,
            "classification": "fixed: pack/install bundle rxlua src into .lux/5.1 so fresh installed bundles run managed experiments directly; incomplete rx-less bundles still fail preflight explicitly",
            "cleanup_verified_external": true,
            "target_ns": ns,
        }),
    );
    Ok(())
}

#[tokio::test]
async fn j15_resource_version_manifest_corruption_rx_candidates_and_loaded_sources()
-> Result<(), Box<dyn std::error::Error>> {
    let lab = fl::ForgeLab::new()?;
    let project = lab
        .generate_basic(&lab.root.join("host"), "j15-ver.nvim", &[])
        .await?;
    let pack_dir = lab.root.join("packed-ver");
    pack(&pack_dir, &lab.data_home);
    run_ok(
        &[
            "resources".into(),
            "install".into(),
            "--from".into(),
            pack_dir.to_string_lossy().into_owned(),
            "--json".into(),
        ],
        &lab.data_home,
    );
    let base = resources_base(&lab.data_home);
    let bundle_root = base.join(version());
    let manifest_path = bundle_root.join(MANIFEST_FILE);
    let orig_manifest_bytes = fs::read(&manifest_path)?;

    let mut session = lab.start_mcp(Some(&lab.root)).await?;

    // (A) Installed bundle manifest version mismatch -> hard rejection (no fallback to checkout).
    let mut m: Value = serde_json::from_slice(&orig_manifest_bytes)?;
    m["version"] = json!("9.9.9-mismatch");
    fs::write(&manifest_path, serde_json::to_vec_pretty(&m)?)?;
    let ver_err = plan_managed_raw(&mut session, &project)
        .await
        .expect_err("installed version mismatch must reject");
    assert!(
        ver_err
            .contains("installed resource version 9.9.9-mismatch does not match this nvim-pilot"),
        "{ver_err}"
    );
    assert!(
        cpc::list_experiments(&mut session)
            .await
            .map_err(std::io::Error::other)?
            .is_empty()
    );
    fs::write(&manifest_path, &orig_manifest_bytes)?;

    // (B) Corrupt manifest JSON -> rejected by bundle_identity (invalid_manifest), no silent fallback.
    fs::write(&manifest_path, b"{not valid json")?;
    let corrupt_err = plan_managed_raw(&mut session, &project)
        .await
        .expect_err("corrupt manifest must reject");
    assert!(
        corrupt_err.contains("manifest")
            || corrupt_err.contains("identify managed runtime resources"),
        "{corrupt_err}"
    );
    assert!(
        cpc::list_experiments(&mut session)
            .await
            .map_err(std::io::Error::other)?
            .is_empty()
    );
    fs::write(&manifest_path, &orig_manifest_bytes)?;

    // (C) Replace bundled rx entry with the full rock dir from checkout -> installed bundle still loads from bundle.
    let repo_lux = fl::repo_root().join(".lux/5.1");
    let real_rx_entry = fs::read_dir(&repo_lux)?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .contains("rxlua@")
        })
        .expect("repo .lux has rxlua dir");
    let real_rx_name = real_rx_entry
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    let bundle_lux_dir = bundle_root.join(".lux/5.1");
    fs::create_dir_all(&bundle_lux_dir)?;
    let target_rx_dir = bundle_lux_dir.join(&real_rx_name);
    if target_rx_dir.exists() {
        fs::remove_dir_all(&target_rx_dir)?;
    }
    fl::copy_tree(&real_rx_entry, &target_rx_dir).map_err(std::io::Error::other)?;

    let created_bundle =
        cpc::plan_and_create_managed(&mut session, &project, serde_json::json!({}))
            .await
            .map_err(std::io::Error::other)?;
    assert_eq!(
        created_bundle["data"]["managed"]["resource"]["kind"],
        json!("installed")
    );
    let bid = cpc::experiment_id(&created_bundle).map_err(std::io::Error::other)?;
    let cock_src_bundle = cpc::lua_eval(&mut session, &bid, "return (function() local s = debug.getinfo(require('nvim-pilot.cockpit').setup, 'S').source:gsub('^@',''); return vim.fn.fnamemodify(s, ':p') end)()").await.map_err(std::io::Error::other)?;
    let rx_path_bundle = cpc::lua_eval(
        &mut session,
        &bid,
        "return package.searchpath('rx', package.path)",
    )
    .await
    .map_err(std::io::Error::other)?;
    let cock_bundle_canon = PathBuf::from(cock_src_bundle.as_str().unwrap()).canonicalize()?;
    assert!(
        cock_bundle_canon.starts_with(bundle_root.canonicalize()?),
        "Cockpit must load from installed bundle: {cock_src_bundle}"
    );
    let rx_bundle_canon = PathBuf::from(rx_path_bundle.as_str().unwrap()).canonicalize()?;
    assert!(
        rx_bundle_canon.starts_with(bundle_root.canonicalize()?),
        "rx must load from bundle .lux: {rx_path_bundle}"
    );
    cpc::destroy_clean(
        &mut session,
        &cpc::experiment_id(&created_bundle).map_err(std::io::Error::other)?,
    )
    .await
    .map_err(std::io::Error::other)?;

    // (C2) Bundle layout corruption (missing cockpit init.lua) with pointer active -> falls back to source checkout.
    let cockpit_init_in_bundle = bundle_root.join("lua/nvim-pilot/cockpit/init.lua");
    let cockpit_init_backup = lab.root.join("cockpit-init-layout-backup.lua");
    fs::rename(&cockpit_init_in_bundle, &cockpit_init_backup)?;
    let plan_layout_broken = plan_managed_raw(&mut session, &project)
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(
        plan_layout_broken["data"]["plan"]["managed"]["resource"]["kind"],
        json!("source"),
        "layout-corrupt installed bundle must fall back to source checkout"
    );
    assert_eq!(
        plan_layout_broken["data"]["plan"]["managed"]["preflight_ok"],
        json!(true)
    );
    fs::rename(&cockpit_init_backup, &cockpit_init_in_bundle)?;
    assert!(cockpit_init_in_bundle.is_file(), "layout file restored");

    // (D) Add a second rx candidate dir that sorts FIRST alphabetically with version-looking name 0.0.1:
    // find_rx_lua_source sorts directory paths lexicographically and never checks rx version.
    let fake_rx_name = "0000-zfake-rxlua@0.0.1".to_string();
    let fake_rx_root = bundle_lux_dir.join(&fake_rx_name);
    fl::copy_tree(&real_rx_entry, &fake_rx_root).map_err(std::io::Error::other)?;
    let fake_rx_lua = fake_rx_root.join("src/rx.lua");
    fs::write(
        &fake_rx_lua,
        format!(
            "{}\n-- j15 candidate marker 0.0.1\n",
            fs::read_to_string(&fake_rx_lua)?
        ),
    )?;
    let fake_sha = fl::sha256_file(&fake_rx_lua);

    // Assert expected candidate by independent lexicographic sort of all candidate src/rx.lua files.
    let mut candidates: Vec<PathBuf> = fs::read_dir(&bundle_lux_dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .contains("rxlua@")
                && p.join("src/rx.lua").is_file()
        })
        .collect();
    candidates.sort();
    assert_eq!(
        candidates.first().unwrap(),
        &fake_rx_root,
        "fake candidate must sort first"
    );

    let created_two_rx =
        cpc::plan_and_create_managed(&mut session, &project, serde_json::json!({}))
            .await
            .map_err(std::io::Error::other)?;
    let tid = cpc::experiment_id(&created_two_rx).map_err(std::io::Error::other)?;
    let rx_selected = cpc::lua_eval(
        &mut session,
        &tid,
        "return package.searchpath('rx', package.path)",
    )
    .await
    .map_err(std::io::Error::other)?;
    let rx_selected_canon = PathBuf::from(rx_selected.as_str().unwrap()).canonicalize()?;
    assert_eq!(
        rx_selected_canon,
        fake_rx_lua.canonicalize()?,
        "lexicographically first candidate must be loaded"
    );
    let loaded_rx_sha = cpc::lua_eval(&mut session, &tid, &format!("return (function() local p = {}; local f = io.open(p, 'rb'); local b = f:read('*a'); f:close(); return vim.fn.sha256(b) end)()", fl::lua_string(&fake_rx_lua.canonicalize()?.to_string_lossy()))).await.map_err(std::io::Error::other)?;
    assert_eq!(loaded_rx_sha, json!(fake_sha));
    cpc::destroy_clean(&mut session, &tid)
        .await
        .map_err(std::io::Error::other)?;

    // Remove the extra 0.0.1 candidate -> returns to real locked candidate (no leftover interference).
    fs::remove_dir_all(&fake_rx_root)?;
    let created_clean_rx =
        cpc::plan_and_create_managed(&mut session, &project, serde_json::json!({}))
            .await
            .map_err(std::io::Error::other)?;
    let cid = cpc::experiment_id(&created_clean_rx).map_err(std::io::Error::other)?;
    let rx_restored = cpc::lua_eval(
        &mut session,
        &cid,
        "return package.searchpath('rx', package.path)",
    )
    .await
    .map_err(std::io::Error::other)?;
    assert!(
        rx_restored.as_str().unwrap().contains(&real_rx_name),
        "removing extra candidate restores original rx source: {rx_restored}"
    );
    cpc::destroy_clean(&mut session, &cid)
        .await
        .map_err(std::io::Error::other)?;
    session.close().await;

    assert!(fl::sandbox_dirs_under(&lab.root).is_empty());
    fl::record_j_evidence(
        "J15",
        "resource-version-corruption-and-rx-selection",
        &json!({
            "version_mismatch_rejected_without_fallback": true,
            "version_mismatch_error_fragment": "installed resource version 9.9.9-mismatch does not match this nvim-pilot",
            "corrupt_manifest_rejected_without_fallback": true,
            "with_bundled_rx_installed_bundle_loads_cockpit_and_rx_from_bundle": true,
            "multiple_rx_candidates_selected_by_lexicographic_dir_sort": true,
            "selected_rx_dir": fake_rx_name,
            "selected_rx_file_sha_matches_marker_copy": true,
            "rx_version_constraint_not_checked_behavior_recorded_only": true,
            "removing_extra_candidate_restores_original_rx": true,
            "layout_corruption_fallback_to_source_checkout_verified": true,
            "cleanup_verified_external": true,
        }),
    );
    Ok(())
}

#[test]
fn python_bytecode_caches_do_not_invalidate_installed_resources() {
    let tmp = tempfile::tempdir().unwrap();
    let data_home = tmp.path().join("data");
    let bundle = tmp.path().join("bundle");
    pack(&bundle, &data_home);
    run_ok(
        &[
            "resources".into(),
            "install".into(),
            "--from".into(),
            bundle.to_string_lossy().into_owned(),
            "--json".into(),
        ],
        &data_home,
    );
    let installed_root = resources_base(&data_home).join(version());
    for rel in [
        "forge/__pycache__/hatch_build.cpython-313.pyc",
        "forge/src/nvim_forge/__pycache__/cli.cpython-313.pyc",
    ] {
        let target = installed_root.join(rel);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, b"fake-bytecode-cache").unwrap();
    }
    let status = run_ok(
        &["resources".into(), "status".into(), "--json".into()],
        &data_home,
    );
    assert_eq!(status["verified"], json!(true), "{status}");

    let manifest_target = installed_root.join("forge/pyproject.toml");
    let original = fs::read(&manifest_target).unwrap();
    fs::write(&manifest_target, b"corrupted manifest member").unwrap();
    let tampered = run_ok(
        &["resources".into(), "status".into(), "--json".into()],
        &data_home,
    );
    assert_eq!(tampered["verified"], json!(false), "{tampered}");
    fs::write(&manifest_target, original).unwrap();
}
