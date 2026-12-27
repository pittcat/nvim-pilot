//! Versioned runtime resource bundles for nvim-pilot (KTD2/KTD5).
//!
//! A bundle contains the Forge Python source and templates, the Lua plugin
//! tree (core + embedded Cockpit), Lux manifests, bundled skills and licences.
//! `pack` records a manifest with per-file SHA-256 digests and a bundle digest;
//! `install` validates every digest and atomic-switches `current.json` to the
//! version directory, keeping the previous complete version available for
//! rollback. Validation failures never touch the active version.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Schema for the bundle manifest.
pub const MANIFEST_SCHEMA: &str = "nvim-pilot-resources/v1";
/// Schema for `resources status/install/pack/rollback --json` output.
pub const RESULT_SCHEMA: &str = "nvim-pilot.resources/v1";
/// Manifest file name inside every bundle directory.
pub const MANIFEST_FILE: &str = "manifest.json";
/// Active version pointer file name.
pub const CURRENT_FILE: &str = "current.json";
/// Previous complete version pointer file name.
pub const PREVIOUS_FILE: &str = "previous.json";
/// Maximum total uncompressed bytes accepted from one bundle.
pub const MAX_BUNDLE_BYTES: u64 = 128 * 1024 * 1024;
/// Maximum number of files accepted from one bundle.
pub const MAX_BUNDLE_FILES: usize = 20_000;

/// Files every bundle must contain.
pub const REQUIRED_FILES: &[&str] = &[
    "forge/pyproject.toml",
    "forge/uv.lock",
    "forge/src/nvim_forge/__init__.py",
    "lua/nvim-pilot/init.lua",
    "lua/nvim-pilot/cockpit/init.lua",
    "lux.toml",
    "lux.lock",
    "LICENSE",
    "NOTICE",
    "skills/nvim-pilot/SKILL.md",
    "skills/nvim-chaos-test/SKILL.md",
    "skills/nvim-forge/SKILL.md",
    "plugin/nvim_pilot_cockpit.lua",
];

/// One file recorded in the bundle manifest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ResourceFile {
    pub path: String,
    pub sha256: String,
    pub size: u64,
}

/// Versioned bundle manifest written into a packed resource directory.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ResourceManifest {
    pub schema_version: String,
    pub package: String,
    pub version: String,
    pub git_sha: String,
    pub bundle_sha256: String,
    pub files: Vec<ResourceFile>,
}

/// Pointer to an installed complete resource version.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VersionPointer {
    pub version: String,
    pub sha256: String,
    pub bundle_sha256: String,
}

/// Error with a stable message for resource CLI commands.
#[derive(Debug)]
pub struct ResourceError {
    pub code: &'static str,
    pub message: String,
    pub exit_code: u8,
}

impl ResourceError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            exit_code: 1,
        }
    }

    fn usage(message: impl Into<String>) -> Self {
        Self {
            code: "usage",
            message: message.into(),
            exit_code: 2,
        }
    }
}

impl std::fmt::Display for ResourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ResourceError {}

fn io_error(code: &'static str, context: &str, error: impl std::fmt::Display) -> ResourceError {
    ResourceError::new(code, format!("{context}: {error}"))
}

/// Data directory holding resources: `$XDG_DATA_HOME/nvim-pilot/resources`.
pub fn resources_base() -> Result<PathBuf, ResourceError> {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .ok_or_else(|| ResourceError::new("no_home", "HOME and XDG_DATA_HOME are unset"))?;
    Ok(data_home.join("nvim-pilot").join("resources"))
}

/// Writable cache directory used for uv environments when Forge runs from
/// read-only or versioned resources.
pub fn cache_base() -> Option<PathBuf> {
    let cache_home = std::env::var_os("XDG_CACHE_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(cache_home.join("nvim-pilot"))
}

/// Resolve the active installed Forge directory, if one is recorded.
pub fn current_forge_root() -> Option<PathBuf> {
    let base = resources_base().ok()?;
    let pointer = read_pointer(&base.join(CURRENT_FILE))?;
    let root = base.join(&pointer.version).join("forge");
    (root.join("pyproject.toml").is_file() && root.join("uv.lock").is_file()).then_some(root)
}

/// Resolve the active installed bundle root, if one is recorded.
pub fn current_bundle_root() -> Option<PathBuf> {
    let base = resources_base().ok()?;
    let pointer = read_pointer(&base.join(CURRENT_FILE))?;
    let root = base.join(&pointer.version);
    root.join(MANIFEST_FILE).is_file().then_some(root)
}

fn read_pointer(path: &Path) -> Option<VersionPointer> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_atomic(path: &Path, content: &[u8]) -> Result<(), ResourceError> {
    let parent = path.parent().ok_or_else(|| {
        ResourceError::new("io", format!("path has no parent: {}", path.display()))
    })?;
    fs::create_dir_all(parent).map_err(|error| io_error("io", "create directory", error))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let temp = parent.join(format!(
        ".{}.tmp-{}-{stamp}",
        file_name(path),
        std::process::id()
    ));
    fs::write(&temp, content).map_err(|error| io_error("io", "write temporary file", error))?;
    fs::rename(&temp, path).map_err(|error| io_error("io", "replace pointer", error))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string())
}

/// Files mapped by relative bundle path.
type BundleMap = BTreeMap<String, Vec<u8>>;

/// Compute lowercase hex SHA-256 (dependency-free for portable manifests).
#[allow(clippy::chunks_exact_to_as_chunks)]
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut message = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in message.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (index, word) in chunk.chunks_exact(4).enumerate() {
            w[index] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for index in 16..64 {
            let s0 = w[index - 15].rotate_right(7)
                ^ w[index - 15].rotate_right(18)
                ^ (w[index - 15] >> 3);
            let s1 = w[index - 2].rotate_right(17)
                ^ w[index - 2].rotate_right(19)
                ^ (w[index - 2] >> 10);
            w[index] = w[index - 16]
                .wrapping_add(s0)
                .wrapping_add(w[index - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[index])
                .wrapping_add(w[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(value);
        }
    }
    state.iter().map(|word| format!("{word:08x}")).collect()
}

fn bundle_digest(files: &[ResourceFile]) -> String {
    let mut hasher_input = Vec::new();
    for file in files {
        hasher_input.extend_from_slice(file.path.as_bytes());
        hasher_input.push(0);
        hasher_input.extend_from_slice(file.sha256.as_bytes());
        hasher_input.push(b'\n');
    }
    sha256_hex(&hasher_input)
}

fn validate_relative_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.starts_with('/') || path.contains('\\') || path.contains('\0') {
        return Err(format!("unsafe resource path: {path:?}"));
    }
    for component in path.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(format!("unsafe resource path: {path:?}"));
        }
    }
    Ok(())
}

/// Build the manifest from a path->bytes map (excluding `manifest.json`).
pub fn build_manifest(
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<ResourceManifest, ResourceError> {
    let mut entries = Vec::with_capacity(files.len());
    for (path, bytes) in files {
        validate_relative_path(path)
            .map_err(|message| ResourceError::new("unsafe_path", message))?;
        if path == MANIFEST_FILE {
            continue;
        }
        entries.push(ResourceFile {
            path: path.clone(),
            sha256: sha256_hex(bytes),
            size: bytes.len() as u64,
        });
    }
    entries.sort_by(|left, right| left.path.cmp(&right.path));
    for required in REQUIRED_FILES {
        if !entries.iter().any(|entry| entry.path == *required) {
            return Err(ResourceError::new(
                "missing_required_file",
                format!("resource bundle is missing required file {required}"),
            ));
        }
    }
    let bundle_sha256 = bundle_digest(&entries);
    Ok(ResourceManifest {
        schema_version: MANIFEST_SCHEMA.to_string(),
        package: "nvim-pilot".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        git_sha: env!("GIT_COMMIT_SHA").to_string(),
        bundle_sha256,
        files: entries,
    })
}

/// Collect bundle files from a source checkout.
pub fn collect_bundle_files(root: &Path) -> Result<BTreeMap<String, Vec<u8>>, ResourceError> {
    let mut files = BTreeMap::new();
    let mut add_dir = |relative: &str| -> Result<(), ResourceError> {
        let start = root.join(relative);
        if !start.is_dir() {
            return Err(ResourceError::new(
                "missing_source",
                format!("source checkout lacks directory {relative}"),
            ));
        }
        let mut stack = vec![start];
        while let Some(dir) = stack.pop() {
            let entries = fs::read_dir(&dir)
                .map_err(|error| io_error("io", "read source directory", error))?;
            for entry in entries {
                let entry =
                    entry.map_err(|error| io_error("io", "read source directory entry", error))?;
                let path = entry.path();
                let metadata = fs::symlink_metadata(&path)
                    .map_err(|error| io_error("io", "inspect source entry", error))?;
                if metadata.file_type().is_symlink() {
                    return Err(ResourceError::new(
                        "symlink_rejected",
                        format!("source tree contains a symlink: {}", path.display()),
                    ));
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if name == "__pycache__" || name == ".pytest_cache" || name == ".venv" {
                    continue;
                }
                if metadata.is_dir() {
                    stack.push(path);
                    continue;
                }
                if !metadata.is_file() || name.ends_with(".pyc") || name.ends_with(".pyo") {
                    continue;
                }
                let relative_path = path
                    .strip_prefix(root)
                    .map_err(|_| ResourceError::new("unsafe_path", "source path escaped root"))?
                    .to_string_lossy()
                    .replace('\\', "/");
                validate_relative_path(&relative_path)
                    .map_err(|message| ResourceError::new("unsafe_path", message))?;
                let bytes =
                    fs::read(&path).map_err(|error| io_error("io", "read source file", error))?;
                files.insert(relative_path, bytes);
            }
        }
        Ok(())
    };
    add_dir("forge/src")?;
    add_dir("lua")?;
    add_dir("skills")?;
    add_dir("plugin")?;
    for explicit in [
        "forge/pyproject.toml",
        "forge/uv.lock",
        "forge/hatch_build.py",
        "forge/README.md",
        "forge/LICENSE",
        "forge/THIRD_PARTY_NOTICES.md",
        "lux.toml",
        "lux.lock",
        "LICENSE",
        "NOTICE",
        "doc/nvim-pilot-cockpit.txt",
        "doc/tags",
        "lua/nvim-pilot/cockpit/THIRD_PARTY.md",
    ] {
        let path = root.join(explicit);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        if metadata.file_type().is_symlink() {
            return Err(ResourceError::new(
                "symlink_rejected",
                format!("source file is a symlink: {explicit}"),
            ));
        }
        if metadata.is_file() {
            let bytes =
                fs::read(&path).map_err(|error| io_error("io", "read source file", error))?;
            files.insert(explicit.to_string(), bytes);
        }
    }
    if let Some(rx_src) = find_synced_rx_src_dir(root) {
        let rock_name = rx_src
            .parent()
            .and_then(|rock| rock.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .ok_or_else(|| ResourceError::new("unsafe_path", "cannot name rxlua rock directory"))?;
        let mut stack = vec![rx_src.clone()];
        while let Some(dir) = stack.pop() {
            let entries = fs::read_dir(&dir)
                .map_err(|error| io_error("io", "read rxlua source directory", error))?;
            for entry in entries {
                let entry =
                    entry.map_err(|error| io_error("io", "read rxlua source entry", error))?;
                let path = entry.path();
                let metadata = fs::symlink_metadata(&path)
                    .map_err(|error| io_error("io", "inspect rxlua source entry", error))?;
                if metadata.file_type().is_symlink() {
                    return Err(ResourceError::new(
                        "symlink_rejected",
                        format!("rxlua source contains a symlink: {}", path.display()),
                    ));
                }
                if metadata.is_dir() {
                    stack.push(path);
                    continue;
                }
                if !metadata.is_file() {
                    continue;
                }
                let rel_src = path
                    .strip_prefix(&rx_src)
                    .map_err(|_| ResourceError::new("unsafe_path", "rxlua path escaped src"))?
                    .to_string_lossy()
                    .replace('\\', "/");
                let relative_path = format!(".lux/5.1/{rock_name}/src/{rel_src}");
                validate_relative_path(&relative_path)
                    .map_err(|message| ResourceError::new("unsafe_path", message))?;
                let bytes =
                    fs::read(&path).map_err(|error| io_error("io", "read rxlua file", error))?;
                files.insert(relative_path, bytes);
            }
        }
    }
    Ok(files)
}

fn find_synced_rx_src_dir(root: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(root.join(".lux").join("5.1")).ok()?;
    let mut candidates: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().contains("rxlua@"))
                .unwrap_or(false)
        })
        .collect();
    candidates.sort();
    for candidate in candidates {
        let src = candidate.join("src");
        if src.join("rx.lua").is_file() {
            return Some(src);
        }
    }
    None
}

/// Write a packed bundle directory (files + manifest.json).
pub fn pack_to_dir(root: &Path, output: &Path) -> Result<ResourceManifest, ResourceError> {
    if output.exists()
        && fs::read_dir(output)
            .map(|mut d| d.next().is_some())
            .unwrap_or(true)
    {
        return Err(ResourceError::usage(format!(
            "output directory is not empty: {}",
            output.display()
        )));
    }
    let files = collect_bundle_files(root)?;
    let manifest = build_manifest(&files)?;
    fs::create_dir_all(output).map_err(|error| io_error("io", "create output directory", error))?;
    for (path, bytes) in &files {
        let target = output.join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| io_error("io", "create output directory", error))?;
        }
        fs::write(&target, bytes).map_err(|error| io_error("io", "write bundle file", error))?;
    }
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|error| io_error("io", "serialize manifest", error))?;
    fs::write(output.join(MANIFEST_FILE), manifest_bytes)
        .map_err(|error| io_error("io", "write manifest", error))?;
    Ok(manifest)
}

fn read_directory_map(root: &Path) -> Result<BTreeMap<String, Vec<u8>>, ResourceError> {
    let mut files = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries =
            fs::read_dir(&dir).map_err(|error| io_error("io", "read bundle directory", error))?;
        for entry in entries {
            let entry =
                entry.map_err(|error| io_error("io", "read bundle directory entry", error))?;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let metadata = fs::symlink_metadata(&path)
                .map_err(|error| io_error("io", "inspect bundle entry", error))?;
            if metadata.file_type().is_symlink() {
                return Err(ResourceError::new(
                    "symlink_rejected",
                    format!("bundle contains a symlink: {}", path.display()),
                ));
            }
            if metadata.is_dir() {
                if name != "__pycache__" {
                    stack.push(path);
                }
                continue;
            }
            if name.ends_with(".pyc") || name.ends_with(".pyo") {
                continue;
            }
            if !metadata.is_file() {
                return Err(ResourceError::new(
                    "unsupported_entry",
                    format!("bundle contains a non-regular file: {}", path.display()),
                ));
            }
            let relative = path
                .strip_prefix(root)
                .map_err(|_| ResourceError::new("unsafe_path", "bundle path escaped root"))?
                .to_string_lossy()
                .replace('\\', "/");
            validate_relative_path(&relative).map_err(|m| ResourceError::new("unsafe_path", m))?;
            if files.len() >= MAX_BUNDLE_FILES {
                return Err(ResourceError::new(
                    "bundle_too_large",
                    format!("bundle exceeds {MAX_BUNDLE_FILES} files"),
                ));
            }
            let bytes =
                fs::read(&path).map_err(|error| io_error("io", "read bundle file", error))?;
            files.insert(relative, bytes);
        }
    }
    Ok(files)
}

fn parse_octal(field: &[u8]) -> Result<u64, String> {
    let text = std::str::from_utf8(field)
        .map_err(|_| "tar header is not ASCII".to_string())?
        .trim_matches(|ch: char| ch == '\0' || ch == ' ');
    if text.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(text, 8).map_err(|_| format!("invalid tar size field {text:?}"))
}

fn read_tar_gz(path: &Path) -> Result<BTreeMap<String, Vec<u8>>, ResourceError> {
    let file =
        fs::File::open(path).map_err(|error| io_error("io", "open resource archive", error))?;
    let mut decoder = GzDecoder::new(std::io::BufReader::new(file));
    let mut archive = Vec::new();
    decoder
        .read_to_end(&mut archive)
        .map_err(|error| io_error("invalid_archive", "decompress resource archive", error))?;
    let mut files = BTreeMap::new();
    let mut offset = 0usize;
    let mut total: u64 = 0;
    let mut pending_name: Option<String> = None;
    let mut pending_pax_path: Option<String> = None;
    while offset + 512 <= archive.len() {
        let header = &archive[offset..offset + 512];
        if header.iter().all(|byte| *byte == 0) {
            break;
        }
        let name_field = &header[0..100];
        let name_end = name_field
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(name_field.len());
        let name = String::from_utf8_lossy(&name_field[..name_end]).to_string();
        let prefix_field = &header[345..500];
        let prefix_end = prefix_field
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(prefix_field.len());
        let prefix = String::from_utf8_lossy(&prefix_field[..prefix_end]).to_string();
        let size = parse_octal(&header[124..136])
            .map_err(|message| ResourceError::new("invalid_archive", message))?;
        let type_flag = header[156];
        let data_start = offset + 512;
        let data_end = data_start
            .checked_add(size as usize)
            .ok_or_else(|| ResourceError::new("invalid_archive", "tar size overflow"))?;
        if data_end > archive.len() {
            return Err(ResourceError::new(
                "invalid_archive",
                "truncated tar entry payload",
            ));
        }
        let payload = &archive[data_start..data_end];
        let padded = data_end + ((512 - (data_end % 512)) % 512);
        offset = padded.min(archive.len());

        match type_flag {
            b'L' => {
                pending_name = Some(
                    String::from_utf8_lossy(payload)
                        .trim_end_matches('\0')
                        .to_string(),
                );
                continue;
            }
            b'x' | b'g' => {
                for line in String::from_utf8_lossy(payload).lines() {
                    if let Some(path) = line.strip_prefix("path=") {
                        pending_pax_path = Some(path.to_string());
                    }
                }
                continue;
            }
            b'5' => {
                pending_name = None;
                pending_pax_path = None;
                continue;
            }
            b'0' | 0 => {}
            b'2' | b'1' => {
                return Err(ResourceError::new(
                    "symlink_rejected",
                    "resource archive contains a link entry",
                ));
            }
            _ => {
                pending_name = None;
                pending_pax_path = None;
                continue;
            }
        }
        let raw_name = pending_pax_path
            .take()
            .or_else(|| pending_name.take())
            .unwrap_or_else(|| {
                if prefix.is_empty() {
                    name
                } else {
                    format!("{prefix}/{name}")
                }
            });
        let cleaned = raw_name.trim_start_matches("./").to_string();
        let components: Vec<&str> = cleaned.split('/').collect();
        if components.first().copied() == Some("__MACOSX")
            || components
                .last()
                .is_some_and(|component| component.starts_with("._"))
        {
            pending_name = None;
            pending_pax_path = None;
            continue;
        }
        validate_relative_path(&cleaned)
            .map_err(|message| ResourceError::new("unsafe_path", message))?;
        if cleaned.split('/').any(|part| part == "__pycache__")
            || cleaned.ends_with(".pyc")
            || cleaned.ends_with(".pyo")
        {
            continue;
        }
        if files.len() >= MAX_BUNDLE_FILES {
            return Err(ResourceError::new(
                "bundle_too_large",
                format!("bundle exceeds {MAX_BUNDLE_FILES} files"),
            ));
        }
        total = total
            .checked_add(size)
            .ok_or_else(|| ResourceError::new("bundle_too_large", "bundle size overflow"))?;
        if total > MAX_BUNDLE_BYTES {
            return Err(ResourceError::new(
                "bundle_too_large",
                format!("bundle exceeds {MAX_BUNDLE_BYTES} bytes"),
            ));
        }
        if cleaned == MANIFEST_FILE {
            // manifest is kept as a normal entry
        }
        files.insert(cleaned, payload.to_vec());
    }
    if files.is_empty() {
        return Err(ResourceError::new(
            "invalid_archive",
            "archive contains no files",
        ));
    }
    Ok(files)
}

/// Validate file map + manifest and return the verified manifest.
pub fn verify_bundle(
    files: &BTreeMap<String, Vec<u8>>,
    manifest_bytes: &[u8],
    expected_version: &str,
) -> Result<ResourceManifest, ResourceError> {
    let manifest: ResourceManifest = serde_json::from_slice(manifest_bytes).map_err(|error| {
        ResourceError::new(
            "invalid_manifest",
            format!("cannot parse resource manifest: {error}"),
        )
    })?;
    if manifest.schema_version != MANIFEST_SCHEMA {
        return Err(ResourceError::new(
            "invalid_manifest",
            format!(
                "resource manifest schema {:?} is not {MANIFEST_SCHEMA:?}",
                manifest.schema_version
            ),
        ));
    }
    if manifest.package != "nvim-pilot" {
        return Err(ResourceError::new(
            "invalid_manifest",
            format!(
                "resource manifest package {:?} is not nvim-pilot",
                manifest.package
            ),
        ));
    }
    if manifest.version != expected_version {
        return Err(ResourceError::new(
            "version_mismatch",
            format!(
                "resource version {} does not match nvim-pilot {expected_version}",
                manifest.version
            ),
        ));
    }
    if manifest.git_sha.trim().is_empty() {
        return Err(ResourceError::new(
            "invalid_manifest",
            "resource manifest git_sha is empty",
        ));
    }
    let mut seen = BTreeMap::new();
    for entry in &manifest.files {
        validate_relative_path(&entry.path)
            .map_err(|message| ResourceError::new("unsafe_path", message))?;
        if entry.path == MANIFEST_FILE {
            return Err(ResourceError::new(
                "invalid_manifest",
                "manifest.json must not list itself",
            ));
        }
        if entry.sha256.len() != 64 || !entry.sha256.chars().all(|ch| ch.is_ascii_hexdigit()) {
            return Err(ResourceError::new(
                "invalid_manifest",
                format!("invalid sha256 for {}", entry.path),
            ));
        }
        if seen.insert(entry.path.clone(), entry).is_some() {
            return Err(ResourceError::new(
                "invalid_manifest",
                format!("duplicate manifest entry {}", entry.path),
            ));
        }
    }
    for required in REQUIRED_FILES {
        if !seen.contains_key(*required) {
            return Err(ResourceError::new(
                "missing_required_file",
                format!("resource bundle manifest lacks {required}"),
            ));
        }
    }
    let computed_digest = bundle_digest(&manifest.files);
    if computed_digest != manifest.bundle_sha256 {
        return Err(ResourceError::new(
            "bundle_digest_mismatch",
            format!(
                "manifest bundle digest {} does not match computed {computed_digest}",
                manifest.bundle_sha256
            ),
        ));
    }
    let mut files_without_manifest = files.clone();
    files_without_manifest.remove(MANIFEST_FILE);
    if files_without_manifest.len() != seen.len() {
        let extra: Vec<_> = files_without_manifest
            .keys()
            .filter(|path| !seen.contains_key(*path))
            .take(5)
            .cloned()
            .collect();
        return Err(ResourceError::new(
            "unexpected_files",
            format!("bundle contains files not listed in manifest: {extra:?}"),
        ));
    }
    for entry in &manifest.files {
        let bytes = files_without_manifest.get(&entry.path).ok_or_else(|| {
            ResourceError::new(
                "missing_file",
                format!("bundle lacks manifest file {}", entry.path),
            )
        })?;
        if bytes.len() as u64 != entry.size {
            return Err(ResourceError::new(
                "size_mismatch",
                format!(
                    "bundle file {} has size {}, manifest says {}",
                    entry.path,
                    bytes.len(),
                    entry.size
                ),
            ));
        }
        let actual = sha256_hex(bytes);
        if actual != entry.sha256 {
            return Err(ResourceError::new(
                "digest_mismatch",
                format!("bundle file {} digest mismatch", entry.path),
            ));
        }
    }
    Ok(manifest)
}

fn load_bundle_source(source: &Path) -> Result<(BundleMap, Vec<u8>), ResourceError> {
    let metadata = fs::symlink_metadata(source)
        .map_err(|error| io_error("source_missing", "inspect resource source", error))?;
    if metadata.file_type().is_symlink() {
        return Err(ResourceError::new(
            "symlink_rejected",
            "resource source must not be a symlink",
        ));
    }
    if metadata.is_file() {
        let files = read_tar_gz(source)?;
        let manifest_bytes = files
            .get(MANIFEST_FILE)
            .ok_or_else(|| ResourceError::new("missing_manifest", "archive lacks manifest.json"))?
            .clone();
        return Ok((files, manifest_bytes));
    }
    if !metadata.is_dir() {
        return Err(ResourceError::new(
            "invalid_source",
            "resource source must be a bundle directory, archive or source checkout",
        ));
    }
    let manifest_path = source.join(MANIFEST_FILE);
    if manifest_path.is_file() {
        let files = read_directory_map(source)?;
        let manifest_bytes = files
            .get(MANIFEST_FILE)
            .cloned()
            .ok_or_else(|| ResourceError::new("missing_manifest", "bundle lacks manifest.json"))?;
        return Ok((files, manifest_bytes));
    }
    if source.join("Cargo.toml").is_file() && source.join("forge").join("pyproject.toml").is_file()
    {
        let mut files = collect_bundle_files(source)?;
        let manifest = build_manifest(&files)?;
        let manifest_bytes = serde_json::to_vec_pretty(&manifest)
            .map_err(|error| io_error("io", "serialize manifest", error))?;
        files.insert(MANIFEST_FILE.to_string(), manifest_bytes.clone());
        return Ok((files, manifest_bytes));
    }
    Err(ResourceError::new(
        "missing_manifest",
        "directory is neither a packed resource bundle nor an nvim-pilot source checkout",
    ))
}

fn ensure_valid_target(
    base: &Path,
    version: &str,
    desired_manifest: &ResourceManifest,
) -> Result<PathBuf, ResourceError> {
    let target = base.join(version);
    if target.exists() {
        let files = read_directory_map(&target)?;
        let manifest_bytes = files.get(MANIFEST_FILE).ok_or_else(|| {
            ResourceError::new("invalid_installed", "installed version lacks manifest")
        })?;
        let existing = verify_bundle(&files, manifest_bytes, version)?;
        if existing.bundle_sha256 != desired_manifest.bundle_sha256 {
            return Err(ResourceError::new(
                "version_conflict",
                format!(
                    "version {version} is already installed with different content ({} != {})",
                    existing.bundle_sha256, desired_manifest.bundle_sha256
                ),
            ));
        }
        return Ok(target);
    }
    Ok(target)
}

/// Install a bundle from directory, archive or source checkout.
pub fn install(source: &Path) -> Result<serde_json::Value, ResourceError> {
    let (files, manifest_bytes) = load_bundle_source(source)?;
    let version = env!("CARGO_PKG_VERSION");
    let manifest = verify_bundle(&files, &manifest_bytes, version)?;
    let base = resources_base()?;
    fs::create_dir_all(&base)
        .map_err(|error| io_error("io", "create resources directory", error))?;
    let target = base.join(version);
    let current_path = base.join(CURRENT_FILE);
    let previous_path = base.join(PREVIOUS_FILE);
    let previous_pointer = read_pointer(&current_path);
    let staging = base.join(format!(
        ".staging-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    ));
    let result = (|| -> Result<serde_json::Value, ResourceError> {
        if target.exists() {
            ensure_valid_target(&base, version, &manifest)?;
        } else {
            fs::create_dir_all(&staging)
                .map_err(|error| io_error("io", "create staging directory", error))?;
            for (path, bytes) in &files {
                if path == MANIFEST_FILE {
                    continue;
                }
                let destination = staging.join(path);
                if let Some(parent) = destination.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|error| io_error("io", "create staging subdirectory", error))?;
                }
                fs::write(&destination, bytes)
                    .map_err(|error| io_error("io", "write staged resource file", error))?;
            }
            let canonical_manifest = serde_json::to_vec_pretty(&manifest)
                .map_err(|error| io_error("io", "serialize manifest", error))?;
            fs::write(staging.join(MANIFEST_FILE), canonical_manifest)
                .map_err(|error| io_error("io", "write staged manifest", error))?;
            fs::rename(&staging, &target)
                .map_err(|error| io_error("io", "activate staged version directory", error))?;
        }
        let pointer = VersionPointer {
            version: manifest.version.clone(),
            sha256: sha256_hex(&manifest_bytes),
            bundle_sha256: manifest.bundle_sha256.clone(),
        };
        if let Some(previous) = &previous_pointer
            && previous.version != pointer.version
            && base.join(&previous.version).is_dir()
        {
            let text = serde_json::to_vec_pretty(previous)
                .map_err(|error| io_error("io", "serialize previous pointer", error))?;
            write_atomic(&previous_path, &text)?;
        }
        let text = serde_json::to_vec_pretty(&pointer)
            .map_err(|error| io_error("io", "serialize current pointer", error))?;
        write_atomic(&current_path, &text)?;
        Ok(json!({
            "schema_version": RESULT_SCHEMA,
            "command": "resources install",
            "status": "ok",
            "version": manifest.version,
            "path": target,
            "bundle_sha256": manifest.bundle_sha256,
            "previous": previous_pointer.map(|p| p.version),
            "files": manifest.files.len(),
        }))
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

/// Switch back to the previously installed complete version.
pub fn rollback() -> Result<serde_json::Value, ResourceError> {
    let base = resources_base()?;
    let current = read_pointer(&base.join(CURRENT_FILE)).ok_or_else(|| {
        ResourceError::new("not_installed", "no active resource version is installed")
    })?;
    let previous = read_pointer(&base.join(PREVIOUS_FILE)).ok_or_else(|| {
        ResourceError::new("no_previous", "no previous resource version is recorded")
    })?;
    if !base.join(&previous.version).is_dir() {
        return Err(ResourceError::new(
            "previous_missing",
            format!("previous version directory {} is missing", previous.version),
        ));
    }
    let current_text = serde_json::to_vec_pretty(&current)
        .map_err(|error| io_error("io", "serialize current pointer", error))?;
    write_atomic(&base.join(PREVIOUS_FILE), &current_text)?;
    let previous_text = serde_json::to_vec_pretty(&previous)
        .map_err(|error| io_error("io", "serialize previous pointer", error))?;
    write_atomic(&base.join(CURRENT_FILE), &previous_text)?;
    Ok(json!({
        "schema_version": RESULT_SCHEMA,
        "command": "resources rollback",
        "status": "ok",
        "version": previous.version,
        "path": base.join(&previous.version),
        "bundle_sha256": previous.bundle_sha256,
        "previous": current.version,
    }))
}

/// Report the active and previous resource versions.
pub fn status() -> Result<serde_json::Value, ResourceError> {
    let base = resources_base()?;
    let current = read_pointer(&base.join(CURRENT_FILE));
    let previous = read_pointer(&base.join(PREVIOUS_FILE));
    let (installed, verified, path, version, digest) = match &current {
        Some(pointer) => {
            let path = base.join(&pointer.version);
            let mut verified = false;
            if path.is_dir()
                && let Ok(files) = read_directory_map(&path)
                && let Some(bytes) = files.get(MANIFEST_FILE)
                && let Ok(manifest) = verify_bundle(&files, bytes, &pointer.version)
            {
                verified = manifest.bundle_sha256 == pointer.bundle_sha256;
            }
            (
                path.is_dir(),
                verified,
                Some(path),
                Some(pointer.version.clone()),
                Some(pointer.bundle_sha256.clone()),
            )
        }
        None => (false, false, None, None, None),
    };
    Ok(json!({
        "schema_version": RESULT_SCHEMA,
        "command": "resources status",
        "status": "ok",
        "binary_version": env!("CARGO_PKG_VERSION"),
        "installed": installed,
        "verified": verified,
        "version": version,
        "path": path,
        "bundle_sha256": digest,
        "previous": previous.map(|pointer| pointer.version),
        "base": base,
        "forge_root": current_forge_root(),
    }))
}

/// CLI dispatcher for `nvim-pilot resources ...`.
pub fn run_cli(command: ResourceCommand) -> Result<(), Box<dyn std::error::Error>> {
    let (value, json_mode) = match command {
        ResourceCommand::Pack { from, output, json } => {
            let manifest = pack_to_dir(&from, &output)?;
            (
                json!({
                    "schema_version": RESULT_SCHEMA,
                    "command": "resources pack",
                    "status": "ok",
                    "version": manifest.version,
                    "output": output,
                    "bundle_sha256": manifest.bundle_sha256,
                    "files": manifest.files.len(),
                }),
                json,
            )
        }
        ResourceCommand::Install { from, json } => (install(&from)?, json),
        ResourceCommand::Status { json } => (status()?, json),
        ResourceCommand::Rollback { json } => (rollback()?, json),
    };
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else {
        let title = value
            .get("command")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("resources");
        println!("{title}: {}", value["status"].as_str().unwrap_or("ok"));
        if let Some(version) = value.get("version").and_then(serde_json::Value::as_str) {
            println!("version: {version}");
        }
        if let Some(path) = value.get("path").and_then(serde_json::Value::as_str) {
            println!("path: {path}");
        }
        if let Some(output) = value.get("output").and_then(serde_json::Value::as_str) {
            println!("output: {output}");
        }
        if let Some(digest) = value
            .get("bundle_sha256")
            .and_then(serde_json::Value::as_str)
        {
            println!("bundle_sha256: {digest}");
        }
        if value.get("command").and_then(serde_json::Value::as_str) == Some("resources status") {
            println!(
                "installed: {} verified: {}",
                value["installed"].as_bool().unwrap_or(false),
                value["verified"].as_bool().unwrap_or(false)
            );
        }
    }
    Ok(())
}

/// Resource CLI subcommands.
#[derive(Debug, clap::Subcommand)]
pub enum ResourceCommand {
    /// Pack the current source checkout into a resource bundle directory
    Pack {
        /// Source checkout root
        #[arg(long)]
        from: PathBuf,
        /// Output directory (must not exist or be empty)
        #[arg(long)]
        output: PathBuf,
        /// Emit one JSON document
        #[arg(long)]
        json: bool,
    },
    /// Validate and atomically install a resource bundle or archive
    Install {
        /// Bundle directory, .tar.gz archive or source checkout
        #[arg(long)]
        from: PathBuf,
        /// Emit one JSON document
        #[arg(long)]
        json: bool,
    },
    /// Show the active and previous resource versions
    Status {
        /// Emit one JSON document
        #[arg(long)]
        json: bool,
    },
    /// Switch back to the previously installed complete version
    Rollback {
        /// Emit one JSON document
        #[arg(long)]
        json: bool,
    },
}

/// Identity of a runtime tree: `(kind, version, bundle_sha256)`.
///
/// Installed bundles record their manifest; source checkouts compute the same
/// digest over the files the packer would include.
pub fn bundle_identity(root: &Path) -> Result<(String, String, String), ResourceError> {
    let manifest_path = root.join(MANIFEST_FILE);
    if manifest_path.is_file() {
        let bytes = fs::read(&manifest_path)
            .map_err(|error| io_error("io", "read resource manifest", error))?;
        let manifest: ResourceManifest = serde_json::from_slice(&bytes).map_err(|error| {
            ResourceError::new(
                "invalid_manifest",
                format!("cannot parse resource manifest: {error}"),
            )
        })?;
        if manifest.schema_version != MANIFEST_SCHEMA {
            return Err(ResourceError::new(
                "invalid_manifest",
                format!(
                    "resource manifest schema {:?} is not {MANIFEST_SCHEMA:?}",
                    manifest.schema_version
                ),
            ));
        }
        return Ok((
            "installed".to_string(),
            manifest.version,
            manifest.bundle_sha256,
        ));
    }
    let files = collect_bundle_files(root)?;
    let manifest = build_manifest(&files)?;
    Ok((
        "source".to_string(),
        manifest.version,
        manifest.bundle_sha256,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn unsafe_paths_are_rejected() {
        for path in ["../x", "/abs", "a/../b", "a//b", "a\\b", ""] {
            assert!(validate_relative_path(path).is_err(), "{path}");
        }
        assert!(validate_relative_path("forge/pyproject.toml").is_ok());
    }
}
