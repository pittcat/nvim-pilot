//! Offline trace archive validation, export and comparison (U7, KTD5).
//!
//! An archive is a strict ZIP with manifest.json, events.jsonl, bounded
//! frames/, evidence/, optional trials.json, approved PNG assets and an
//! optional WebM sibling attachment. Export embeds only validated data into a
//! single self-contained HTML file with a strict CSP; no archive script is
//! ever executed and no host path is read while viewing.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path};

use serde_json::{Value, json};

pub mod recorder;
pub mod redact;
pub use recorder::{TraceOptions, TracePlan, TraceRecorder};

use crate::evidence::sha256_hex;

pub const TRACE_SCHEMA_MAJOR: u64 = 1;
pub const TRACE_SCHEMA_MINOR: u64 = 1;
/// Versioned correlation record schema stored as `correlations.json`.
pub const CORRELATION_SCHEMA_VERSION: &str = "nvim-pilot-correlation/v1";
/// Maximum correlation records accepted in one archive.
pub const MAX_CORRELATION_RECORDS: usize = 512;
pub const MAX_ARCHIVE_BYTES: u64 = 160 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 5000;
pub const MAX_UNCOMPRESSED_TOTAL: u64 = 128 * 1024 * 1024;
pub const MAX_ENTRY_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_JSON_DEPTH: usize = 32;
pub const MAX_EVENTS: usize = 100_000;
pub const MAX_EVENT_LINE_BYTES: usize = 256 * 1024;
pub const MAX_MEDIA_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_PNG_PIXELS: u64 = 16_000_000;
/// Maximum PNG bytes embedded into an HTML export when assets are approved.
pub const MAX_EMBED_ASSET_BYTES: usize = 2 * 1024 * 1024;

const VIEWER_HTML: &str = include_str!("../../viewer/index.html");
const VIEWER_SCRIPT: &str = include_str!("../../viewer/dist/main.js");

/// CLI-visible error with a stable process exit code.
#[derive(Debug, Clone)]
pub struct TraceCliError {
    pub exit_code: u8,
    pub message: String,
}

impl TraceCliError {
    pub fn arguments(message: impl Into<String>) -> Self {
        Self {
            exit_code: 2,
            message: message.into(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self {
            exit_code: 3,
            message: message.into(),
        }
    }

    pub fn incomplete(message: impl Into<String>) -> Self {
        Self {
            exit_code: 4,
            message: message.into(),
        }
    }

    pub fn io(message: impl Into<String>) -> Self {
        Self {
            exit_code: 5,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for TraceCliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for TraceCliError {}

/// One validated archive entry before extraction into typed maps.
#[derive(Debug, Clone)]
struct ZipEntry {
    name: String,
    data: Vec<u8>,
}

/// A validated trace package.
#[derive(Debug, Clone)]
pub struct TraceArchive {
    pub manifest: Value,
    pub events: Vec<Value>,
    pub frames: BTreeMap<String, Value>,
    pub evidence: BTreeMap<String, Value>,
    pub trials: Option<Value>,
    pub assets: BTreeMap<String, Vec<u8>>,
    pub media: Option<(String, Vec<u8>)>,
    pub partial: bool,
    pub gaps: Vec<Value>,
    pub notes: Vec<String>,
    pub schema_minor: u64,
    /// Optional versioned correlation document (`nvim-pilot-correlation/v1`).
    pub correlations: Option<Value>,
}

impl TraceArchive {
    /// Payload embedded into the HTML viewer. Only validated values are used.
    pub fn viewer_payload(&self, include_assets: bool) -> Value {
        let mut assets = serde_json::Map::new();
        let mut excluded_assets = Vec::new();
        for (name, bytes) in &self.assets {
            if include_assets && bytes.len() <= MAX_EMBED_ASSET_BYTES {
                assets.insert(
                    name.clone(),
                    json!({
                        "name": name,
                        "mime": "image/png",
                        "bytes": bytes.len(),
                        "sha256": sha256_hex(bytes),
                        "data_uri": format!("data:image/png;base64,{}", base64_encode(bytes)),
                    }),
                );
            } else {
                excluded_assets.push(json!({
                    "name": name,
                    "bytes": bytes.len(),
                    "reason": if include_assets {
                        "asset exceeds the embed budget"
                    } else {
                        "assets were excluded by --compact"
                    },
                }));
            }
        }
        let media = self.media.as_ref().map(|(name, bytes)| {
            json!({
                "name": name,
                "mime": "video/webm",
                "bytes": bytes.len(),
                "sha256": sha256_hex(bytes),
                "embedded": false,
                "note": "recording is delivered as a sibling attachment; the page does not load video",
            })
        });
        json!({
            "schema_version": format!("{}.{}", TRACE_SCHEMA_MAJOR, self.schema_minor),
            "manifest": self.manifest,
            "events": self.events,
            "frames": self.frames,
            "evidence": self.evidence,
            "trials": self.trials,
            "assets": assets,
            "excluded_assets": excluded_assets,
            "media": media,
            "partial": self.partial,
            "gaps": self.gaps,
            "correlations": self.correlations,
        })
    }
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let a = chunk[0];
        let b = *chunk.get(1).unwrap_or(&0);
        let c = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(a >> 2) as usize] as char);
        out.push(TABLE[(((a & 0x03) << 4) | (b >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(((b & 0x0f) << 2) | (c >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(c & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Minimal strict ZIP reader/writer
// ---------------------------------------------------------------------------

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn read_u16(data: &[u8], offset: usize) -> Result<u16, String> {
    let bytes = data
        .get(offset..offset + 2)
        .ok_or_else(|| "truncated ZIP field".to_string())?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, String> {
    let bytes = data
        .get(offset..offset + 4)
        .ok_or_else(|| "truncated ZIP field".to_string())?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_zip(data: &[u8]) -> Result<Vec<ZipEntry>, String> {
    if data.len() as u64 > MAX_ARCHIVE_BYTES {
        return Err(format!(
            "archive is {} bytes, exceeding the {MAX_ARCHIVE_BYTES} byte limit",
            data.len()
        ));
    }
    if data.len() < 22 {
        return Err("archive is too short to be a ZIP file".to_string());
    }
    let eocd_pos = (0..data.len().saturating_sub(21))
        .rev()
        .find(|offset| data[*offset..].starts_with(&[0x50, 0x4b, 0x05, 0x06]))
        .ok_or_else(|| "missing ZIP end of central directory".to_string())?;
    let disk = read_u16(data, eocd_pos + 4)?;
    let cd_disk = read_u16(data, eocd_pos + 6)?;
    let entries_on_disk = read_u16(data, eocd_pos + 8)?;
    let entries_total = read_u16(data, eocd_pos + 10)?;
    let cd_size = read_u32(data, eocd_pos + 12)? as usize;
    let cd_offset = read_u32(data, eocd_pos + 16)? as usize;
    let comment_len = read_u16(data, eocd_pos + 20)? as usize;
    if disk != 0 || cd_disk != 0 || entries_on_disk != entries_total {
        return Err("multi-disk ZIP archives are not supported".to_string());
    }
    if eocd_pos + 22 + comment_len != data.len() {
        return Err("ZIP trailing data or comment is not accepted".to_string());
    }
    if entries_total as usize > MAX_ENTRIES {
        return Err(format!(
            "archive has {entries_total} entries, exceeding the {MAX_ENTRIES} entry limit"
        ));
    }
    if cd_offset
        .checked_add(cd_size)
        .is_none_or(|end| end > eocd_pos)
    {
        return Err("central directory lies outside the archive".to_string());
    }
    let mut entries = Vec::new();
    let mut unique: BTreeSet<String> = BTreeSet::new();
    let mut unique_lower: BTreeSet<String> = BTreeSet::new();
    let mut total_uncompressed: u64 = 0;
    let mut cursor = cd_offset;
    for _ in 0..entries_total {
        if read_u32(data, cursor)? != 0x0201_4b50 {
            return Err("invalid central directory header signature".to_string());
        }
        let flags = read_u16(data, cursor + 8)?;
        let method = read_u16(data, cursor + 10)?;
        let crc_expected = read_u32(data, cursor + 16)?;
        let compressed_size = read_u32(data, cursor + 20)? as usize;
        let uncompressed_size = u64::from(read_u32(data, cursor + 24)?);
        let name_len = read_u16(data, cursor + 28)? as usize;
        let extra_len = read_u16(data, cursor + 30)? as usize;
        let comment_len = read_u16(data, cursor + 32)? as usize;
        let disk_start = read_u16(data, cursor + 34)?;
        let external_attrs = read_u32(data, cursor + 38)?;
        let local_offset = read_u32(data, cursor + 42)? as usize;
        if flags & 0x0001 != 0 {
            return Err("encrypted ZIP entries are not accepted".to_string());
        }
        if flags & 0x0008 != 0 {
            return Err("ZIP data descriptors are not accepted".to_string());
        }
        if flags & !0x0800 != 0 {
            return Err(format!("unsupported ZIP flags 0x{flags:04x}"));
        }
        if method != 0 && method != 8 {
            return Err(format!("unsupported ZIP compression method {method}"));
        }
        if disk_start != 0 {
            return Err("multi-disk ZIP entries are not accepted".to_string());
        }
        let mode = (external_attrs >> 16) & 0o170000;
        if mode == 0o120000 {
            return Err("symbolic links are not accepted in trace archives".to_string());
        }
        if mode != 0 && mode != 0o100000 && mode != 0o040000 {
            return Err("non-regular archive entries are not accepted".to_string());
        }
        let name_start = cursor + 46;
        let name_bytes = data
            .get(name_start..name_start + name_len)
            .ok_or_else(|| "truncated ZIP entry name".to_string())?;
        let name = std::str::from_utf8(name_bytes)
            .map_err(|_| "ZIP entry name is not UTF-8".to_string())?
            .to_string();
        validate_entry_name(&name)?;
        if !unique.insert(name.clone()) || !unique_lower.insert(name.to_ascii_lowercase()) {
            return Err(format!("duplicate or colliding archive path: {name}"));
        }
        if uncompressed_size > MAX_ENTRY_BYTES {
            return Err(format!(
                "entry {name} declares {uncompressed_size} bytes, exceeding the {MAX_ENTRY_BYTES} byte limit"
            ));
        }
        total_uncompressed = total_uncompressed
            .checked_add(uncompressed_size)
            .ok_or_else(|| "uncompressed total overflow".to_string())?;
        if total_uncompressed > MAX_UNCOMPRESSED_TOTAL {
            return Err(format!(
                "archive expands beyond the {MAX_UNCOMPRESSED_TOTAL} byte total limit"
            ));
        }
        let next_cursor = name_start
            .checked_add(name_len)
            .and_then(|value| value.checked_add(extra_len))
            .and_then(|value| value.checked_add(comment_len))
            .ok_or_else(|| "central directory offset overflow".to_string())?;
        if next_cursor > cd_offset + cd_size {
            return Err("central directory entry exceeds its declared size".to_string());
        }
        // Local header.
        if read_u32(data, local_offset)? != 0x0403_4b50 {
            return Err(format!("invalid local header for {name}"));
        }
        let local_flags = read_u16(data, local_offset + 6)?;
        let local_method = read_u16(data, local_offset + 8)?;
        let local_crc = read_u32(data, local_offset + 14)?;
        let local_compressed = read_u32(data, local_offset + 18)? as usize;
        let local_uncompressed = u64::from(read_u32(data, local_offset + 22)?);
        let local_name_len = read_u16(data, local_offset + 26)? as usize;
        let local_extra_len = read_u16(data, local_offset + 28)? as usize;
        if local_flags != flags || local_method != method {
            return Err(format!(
                "local header disagrees with central directory for {name}"
            ));
        }
        if local_crc != crc_expected
            || local_compressed != compressed_size
            || local_uncompressed != uncompressed_size
        {
            return Err(format!(
                "local header sizes or checksum disagree for {name}"
            ));
        }
        let local_name_start = local_offset + 30;
        let local_name = data
            .get(local_name_start..local_name_start + local_name_len)
            .ok_or_else(|| "truncated local ZIP entry name".to_string())?;
        if local_name != name_bytes {
            return Err(format!("local and central names disagree for {name}"));
        }
        let payload_start = local_name_start
            .checked_add(local_name_len)
            .and_then(|value| value.checked_add(local_extra_len))
            .ok_or_else(|| "local header offset overflow".to_string())?;
        let payload_end = payload_start
            .checked_add(compressed_size)
            .ok_or_else(|| "compressed payload overflow".to_string())?;
        if payload_end > cd_offset {
            return Err(format!(
                "compressed payload for {name} overlaps the central directory"
            ));
        }
        let payload = &data[payload_start..payload_end];
        let mut output = Vec::with_capacity(uncompressed_size.min(1024 * 1024) as usize);
        match method {
            0 => {
                if compressed_size != uncompressed_size as usize {
                    return Err(format!("stored entry {name} has mismatched sizes"));
                }
                output.extend_from_slice(payload);
            }
            8 => {
                let mut decoder = flate2::read::DeflateDecoder::new(payload);
                let mut limited = (&mut decoder).take(uncompressed_size + 1);
                limited
                    .read_to_end(&mut output)
                    .map_err(|error| format!("cannot inflate {name}: {error}"))?;
            }
            _ => unreachable!("method checked above"),
        }
        if output.len() as u64 != uncompressed_size {
            return Err(format!(
                "entry {name} expanded to {} bytes, expected {uncompressed_size}",
                output.len()
            ));
        }
        if crc32(&output) != crc_expected {
            return Err(format!("CRC mismatch for archive entry {name}"));
        }
        entries.push(ZipEntry { name, data: output });
        cursor = next_cursor;
    }
    if cursor != cd_offset + cd_size {
        return Err("central directory size does not match its entries".to_string());
    }
    Ok(entries)
}

fn validate_entry_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 512
        || name.contains('\0')
        || name.contains('\\')
        || name.starts_with('/')
        || name.ends_with('/')
        || name.contains("//")
    {
        return Err(format!("unsafe archive path: {name:?}"));
    }
    if name.as_bytes().get(1) == Some(&b':') {
        return Err(format!(
            "drive-qualified archive path is not accepted: {name}"
        ));
    }
    let path = Path::new(name);
    if path.is_absolute() {
        return Err(format!("absolute archive path is not accepted: {name}"));
    }
    for component in path.components() {
        if !matches!(component, Component::Normal(_)) {
            return Err(format!("unsafe archive path (traversal component): {name}"));
        }
    }
    Ok(())
}

fn write_zip(entries: &BTreeMap<String, Vec<u8>>, compress: bool) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        validate_entry_name(name)?;
        let name_bytes = name.as_bytes();
        if name_bytes.len() > u16::MAX as usize || data.len() > u32::MAX as usize {
            return Err(format!("archive entry {name} is too large"));
        }
        let crc = crc32(data);
        let (method, payload): (u16, Vec<u8>) = if compress && data.len() > 128 {
            let mut encoder =
                flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            encoder
                .write_all(data)
                .map_err(|error| format!("cannot compress {name}: {error}"))?;
            let compressed = encoder
                .finish()
                .map_err(|error| format!("cannot finish compression for {name}: {error}"))?;
            if compressed.len() < data.len() {
                (8, compressed)
            } else {
                (0, data.clone())
            }
        } else {
            (0, data.clone())
        };
        let local_offset = out.len() as u32;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0x0021u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&payload);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0x0021u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

fn json_depth(value: &Value) -> usize {
    match value {
        Value::Array(items) => 1 + items.iter().map(json_depth).max().unwrap_or(0),
        Value::Object(map) => 1 + map.values().map(json_depth).max().unwrap_or(0),
        _ => 0,
    }
}

fn parse_json_bounded(name: &str, bytes: &[u8]) -> Result<Value, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| format!("{name} is not valid UTF-8"))?;
    let value: Value =
        serde_json::from_str(text).map_err(|error| format!("{name} is invalid JSON: {error}"))?;
    let depth = json_depth(&value);
    if depth > MAX_JSON_DEPTH {
        return Err(format!(
            "{name} JSON depth {depth} exceeds the {MAX_JSON_DEPTH} limit"
        ));
    }
    Ok(value)
}

fn validate_and_normalize_png(name: &str, bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() < 8 || bytes[..8] != [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a] {
        return Err(format!("{name} is not a PNG file"));
    }
    let decoder = png::Decoder::new(Cursor::new(bytes));
    let mut reader = decoder
        .read_info()
        .map_err(|error| format!("{name} has an invalid PNG header: {error}"))?;
    let info = reader.info();
    let (width, height) = (info.width, info.height);
    if width == 0 || height == 0 {
        return Err(format!("{name} has zero PNG dimensions"));
    }
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or_else(|| format!("{name} PNG dimensions overflow"))?;
    if pixels > MAX_PNG_PIXELS {
        return Err(format!(
            "{name} has {pixels} pixels, exceeding the {MAX_PNG_PIXELS} pixel budget"
        ));
    }
    let output_size = reader.output_buffer_size();
    if output_size > 128 * 1024 * 1024 {
        return Err(format!("{name} PNG decode buffer is too large"));
    }
    let mut buffer = vec![0u8; output_size];
    let frame = reader
        .next_frame(&mut buffer)
        .map_err(|error| format!("{name} cannot be decoded: {error}"))?;
    if frame.width != width || frame.height != height {
        return Err(format!(
            "{name} decoded dimensions disagree with its header"
        ));
    }
    let raw = &buffer[..frame.buffer_size()];
    let rgba = match frame.color_type {
        png::ColorType::Rgba => {
            if frame.bit_depth != png::BitDepth::Eight {
                return Err(format!("{name} uses unsupported 16-bit PNG depth"));
            }
            raw.to_vec()
        }
        png::ColorType::Rgb => {
            if frame.bit_depth != png::BitDepth::Eight {
                return Err(format!("{name} uses unsupported PNG depth"));
            }
            let mut out = Vec::with_capacity(raw.len() / 3 * 4);
            for chunk in raw.as_chunks::<3>().0 {
                out.extend_from_slice(chunk);
                out.push(255);
            }
            out
        }
        png::ColorType::Grayscale => {
            if frame.bit_depth != png::BitDepth::Eight {
                return Err(format!("{name} uses unsupported PNG depth"));
            }
            let mut out = Vec::with_capacity(raw.len() * 4);
            for &value in raw {
                out.extend_from_slice(&[value, value, value, 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            if frame.bit_depth != png::BitDepth::Eight {
                return Err(format!("{name} uses unsupported PNG depth"));
            }
            let mut out = Vec::with_capacity(raw.len() * 2);
            for chunk in raw.as_chunks::<2>().0 {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        _ => return Err(format!("{name} uses an unsupported PNG color type")),
    };
    if rgba.len() as u64 != pixels * 4 {
        return Err(format!("{name} decoded pixel length is inconsistent"));
    }
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|error| format!("{name} cannot be re-encoded: {error}"))?;
        writer
            .write_image_data(&rgba)
            .map_err(|error| format!("{name} cannot be re-encoded: {error}"))?;
    }
    Ok(encoded)
}

/// Read, validate and normalize one trace archive.
pub fn load_archive(path: &Path) -> Result<TraceArchive, TraceCliError> {
    let metadata = std::fs::metadata(path).map_err(|error| {
        TraceCliError::io(format!(
            "cannot read trace archive {}: {error}",
            path.display()
        ))
    })?;
    if !metadata.is_file() {
        return Err(TraceCliError::invalid(format!(
            "{} is not a regular file",
            path.display()
        )));
    }
    if metadata.len() > MAX_ARCHIVE_BYTES {
        return Err(TraceCliError::invalid(format!(
            "archive is {} bytes, exceeding the {MAX_ARCHIVE_BYTES} byte limit",
            metadata.len()
        )));
    }
    let bytes = std::fs::read(path).map_err(|error| {
        TraceCliError::io(format!(
            "cannot read trace archive {}: {error}",
            path.display()
        ))
    })?;
    load_archive_bytes(&bytes)
}

pub fn load_archive_bytes(bytes: &[u8]) -> Result<TraceArchive, TraceCliError> {
    let entries = read_zip(bytes).map_err(TraceCliError::invalid)?;
    let mut map: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for entry in entries {
        map.insert(entry.name, entry.data);
    }
    let manifest_bytes = map
        .remove("manifest.json")
        .ok_or_else(|| TraceCliError::invalid("archive lacks manifest.json"))?;
    let manifest =
        parse_json_bounded("manifest.json", &manifest_bytes).map_err(TraceCliError::invalid)?;
    let manifest_obj = manifest
        .as_object()
        .ok_or_else(|| TraceCliError::invalid("manifest.json must be an object"))?;
    let schema_text = manifest_obj
        .get("schema_version")
        .and_then(Value::as_str)
        .ok_or_else(|| TraceCliError::invalid("manifest lacks schema_version"))?;
    let mut parts = schema_text.split('.');
    let major: u64 = parts
        .next()
        .and_then(|part| part.parse().ok())
        .ok_or_else(|| TraceCliError::invalid("manifest schema_version is invalid"))?;
    let minor: u64 = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    if major != TRACE_SCHEMA_MAJOR {
        return Err(TraceCliError::invalid(format!(
            "unsupported trace schema major version {major}; this build reads {TRACE_SCHEMA_MAJOR}.x"
        )));
    }
    let mut notes = Vec::new();
    if minor > TRACE_SCHEMA_MINOR {
        notes.push(format!(
            "archive uses newer minor schema {major}.{minor}; unknown fields were preserved"
        ));
    }
    let run_id = manifest_obj
        .get("run_id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| TraceCliError::invalid("manifest lacks run_id"))?
        .to_string();
    let integrity = manifest_obj
        .get("integrity")
        .and_then(Value::as_object)
        .ok_or_else(|| TraceCliError::invalid("manifest lacks integrity"))?;
    if integrity.get("algorithm").and_then(Value::as_str) != Some("sha256") {
        return Err(TraceCliError::invalid(
            "manifest integrity.algorithm must be sha256",
        ));
    }
    let declared = integrity
        .get("files")
        .and_then(Value::as_object)
        .ok_or_else(|| TraceCliError::invalid("manifest integrity.files must be an object"))?;
    if declared.len() != map.len() {
        return Err(TraceCliError::invalid(format!(
            "manifest declares {} files but archive holds {} other entries",
            declared.len(),
            map.len()
        )));
    }
    for (name, file_bytes) in &map {
        let entry = declared
            .get(name)
            .and_then(Value::as_object)
            .ok_or_else(|| TraceCliError::invalid(format!("manifest does not declare {name}")))?;
        let expected_sha = entry
            .get("sha256")
            .and_then(Value::as_str)
            .ok_or_else(|| TraceCliError::invalid(format!("manifest entry {name} lacks sha256")))?;
        let expected_bytes = entry
            .get("bytes")
            .and_then(Value::as_u64)
            .ok_or_else(|| TraceCliError::invalid(format!("manifest entry {name} lacks bytes")))?;
        if expected_bytes != file_bytes.len() as u64 {
            return Err(TraceCliError::invalid(format!(
                "manifest size for {name} is {expected_bytes}, actual {}",
                file_bytes.len()
            )));
        }
        let actual_sha = sha256_hex(file_bytes);
        if actual_sha != expected_sha {
            return Err(TraceCliError::invalid(format!(
                "sha256 mismatch for archive entry {name}"
            )));
        }
    }
    for name in declared.keys() {
        if !map.contains_key(name) {
            return Err(TraceCliError::invalid(format!(
                "manifest declares missing archive entry {name}"
            )));
        }
    }

    let mut events = Vec::new();
    let mut frames = BTreeMap::new();
    let mut evidence = BTreeMap::new();
    let mut trials = None;
    let mut correlations: Option<Value> = None;
    let mut assets = BTreeMap::new();
    let mut media = None;
    let mut gaps: Vec<Value> = manifest_obj
        .get("gaps")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut partial = manifest_obj
        .get("partial")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if manifest_obj
        .get("complete")
        .and_then(Value::as_bool)
        .is_some_and(|complete| !complete)
    {
        partial = true;
    }

    for (name, data) in &map {
        if name == "events.jsonl" {
            let text = std::str::from_utf8(data)
                .map_err(|_| TraceCliError::invalid("events.jsonl is not valid UTF-8"))?;
            let mut previous_seq: Option<u64> = None;
            let mut parents: BTreeMap<u64, u64> = BTreeMap::new();
            for (line_no, line) in text.lines().enumerate() {
                if line.len() > MAX_EVENT_LINE_BYTES {
                    return Err(TraceCliError::invalid(format!(
                        "events.jsonl line {} exceeds {MAX_EVENT_LINE_BYTES} bytes",
                        line_no + 1
                    )));
                }
                if line.trim().is_empty() {
                    continue;
                }
                if events.len() >= MAX_EVENTS {
                    return Err(TraceCliError::invalid(format!(
                        "events.jsonl exceeds the {MAX_EVENTS} event limit"
                    )));
                }
                let event = parse_json_bounded("events.jsonl", line.as_bytes())
                    .map_err(TraceCliError::invalid)?;
                let obj = event.as_object().ok_or_else(|| {
                    TraceCliError::invalid(format!(
                        "events.jsonl line {} is not an object",
                        line_no + 1
                    ))
                })?;
                let seq = obj.get("seq").and_then(Value::as_u64).ok_or_else(|| {
                    TraceCliError::invalid(format!("events.jsonl line {} lacks seq", line_no + 1))
                })?;
                if let Some(previous) = previous_seq
                    && seq <= previous
                {
                    return Err(TraceCliError::invalid(format!(
                        "events.jsonl seq {seq} is not greater than previous seq {previous}"
                    )));
                }
                previous_seq = Some(seq);
                if let Some(parent) = obj.get("parent_id").and_then(Value::as_u64)
                    && !parents.contains_key(&parent)
                {
                    return Err(TraceCliError::invalid(format!(
                        "events.jsonl seq {seq} references unknown parent_id {parent}"
                    )));
                }
                parents.insert(seq, seq);
                events.push(event);
            }
        } else if let Some(rest) = name.strip_prefix("frames/") {
            if !rest.ends_with(".json") {
                return Err(TraceCliError::invalid(format!(
                    "frame entry {name} must be a .json file"
                )));
            }
            let frame = parse_json_bounded(name, data).map_err(TraceCliError::invalid)?;
            let Some(obj) = frame.as_object() else {
                return Err(TraceCliError::invalid(format!(
                    "frame {name} is not an object"
                )));
            };
            let stem = rest.trim_end_matches(".json").to_string();
            let id = obj
                .get("id")
                .or_else(|| obj.get("key"))
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .unwrap_or(stem);
            if id.contains('/') || id.contains('\\') || id.contains("..") {
                return Err(TraceCliError::invalid(format!(
                    "frame {name} has an unsafe id"
                )));
            }
            if frames.contains_key(&id) {
                return Err(TraceCliError::invalid(format!("duplicate frame id {id}")));
            }
            if let Some(width) = obj.get("width").and_then(Value::as_u64)
                && (width == 0 || width > 500)
            {
                return Err(TraceCliError::invalid(format!(
                    "frame {id} width {width} is outside 1..=500"
                )));
            }
            if let Some(height) = obj.get("height").and_then(Value::as_u64)
                && (height == 0 || height > 200)
            {
                return Err(TraceCliError::invalid(format!(
                    "frame {id} height {height} is outside 1..=200"
                )));
            }
            if let Some(lines) = obj.get("lines")
                && !lines.is_array()
            {
                return Err(TraceCliError::invalid(format!(
                    "frame {id} lines must be an array"
                )));
            }
            if obj.get("missing_reason").is_some() {
                partial = true;
                gaps.push(json!({
                    "kind": "frame_missing",
                    "frame": id,
                    "reason": obj.get("missing_reason").cloned().unwrap_or(Value::Null),
                }));
            }
            frames.insert(id, frame);
        } else if let Some(rest) = name.strip_prefix("evidence/") {
            if !rest.ends_with(".json") {
                return Err(TraceCliError::invalid(format!(
                    "evidence entry {name} must be a .json file"
                )));
            }
            let value = parse_json_bounded(name, data).map_err(TraceCliError::invalid)?;
            let stem = rest.trim_end_matches(".json").to_string();
            let id = value
                .get("id")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .unwrap_or(stem);
            if evidence.contains_key(&id) {
                return Err(TraceCliError::invalid(format!(
                    "duplicate evidence id {id}"
                )));
            }
            evidence.insert(id, value);
        } else if name == "trials.json" {
            trials = Some(parse_json_bounded(name, data).map_err(TraceCliError::invalid)?);
        } else if name == "correlations.json" {
            correlations = Some(parse_json_bounded(name, data).map_err(TraceCliError::invalid)?);
        } else if let Some(rest) = name.strip_prefix("assets/") {
            if !rest.ends_with(".png") {
                return Err(TraceCliError::invalid(format!(
                    "asset entry {name} must be a .png file"
                )));
            }
            let normalized =
                validate_and_normalize_png(name, data).map_err(TraceCliError::invalid)?;
            assets.insert(name.clone(), normalized);
        } else if let Some(rest) = name.strip_prefix("media/") {
            if rest != "recording.webm" {
                return Err(TraceCliError::invalid(format!(
                    "unsupported media entry {name}; only media/recording.webm is accepted"
                )));
            }
            if data.len() > MAX_MEDIA_BYTES {
                return Err(TraceCliError::invalid(format!(
                    "media entry {name} is {} bytes, exceeding the {MAX_MEDIA_BYTES} byte limit",
                    data.len()
                )));
            }
            validate_webm_container(data).map_err(|reason| {
                TraceCliError::invalid(format!("{name} is not valid WebM: {reason}"))
            })?;
            media = Some((rest.to_string(), data.clone()));
        } else {
            return Err(TraceCliError::invalid(format!(
                "archive entry {name} is not an allowed trace path"
            )));
        }
    }

    // Referential validation after all entries are loaded.
    for event in &events {
        let seq = event["seq"].as_u64().unwrap_or(0);
        if let Some(evidence_ids) = event.get("evidence").and_then(Value::as_array) {
            for id in evidence_ids {
                if let Some(id) = id.as_str()
                    && !evidence.contains_key(id)
                {
                    return Err(TraceCliError::invalid(format!(
                        "event seq {seq} references missing evidence {id}"
                    )));
                }
            }
        }
        for key in ["before", "after"] {
            if let Some(frame_id) = event.get(key).and_then(Value::as_str)
                && !frames.contains_key(frame_id)
                && event
                    .get("missing_reason")
                    .and_then(Value::as_str)
                    .is_none()
            {
                return Err(TraceCliError::invalid(format!(
                    "event seq {seq} {key} references missing frame {frame_id}"
                )));
            }
        }
    }
    if !events.is_empty() && events.iter().all(|event| event.get("seq").is_none()) {
        return Err(TraceCliError::invalid(
            "events.jsonl has no sequenced events",
        ));
    }
    if let Some(document) = correlations.as_mut() {
        if minor < 1 {
            return Err(TraceCliError::invalid(
                "correlations.json requires trace schema 1.1 or newer",
            ));
        }
        let validated = validate_correlations(document, manifest_obj, &events, &frames, &evidence)?;
        if validated.partial {
            partial = true;
        }
        gaps.extend(validated.gaps);
        *document = validated.document;
    }
    if gaps.is_empty() && partial {
        gaps.push(json!({
            "kind": "partial_manifest",
            "reason": "manifest marked the archive partial",
        }));
    }
    if gaps.is_empty()
        && events
            .iter()
            .any(|event| event.get("missing_reason").is_some())
    {
        gaps.push(json!({
            "kind": "event_evidence_gap",
            "reason": "one or more events declare a missing reason",
        }));
    }
    let _ = run_id;
    Ok(TraceArchive {
        manifest,
        events,
        frames,
        evidence,
        trials,
        assets,
        media,
        partial,
        gaps,
        notes,
        schema_minor: minor,
        correlations,
    })
}

struct ValidatedCorrelations {
    document: Value,
    gaps: Vec<Value>,
    partial: bool,
}

fn validate_correlations(
    document: &Value,
    manifest: &serde_json::Map<String, Value>,
    events: &[Value],
    frames: &BTreeMap<String, Value>,
    evidence: &BTreeMap<String, Value>,
) -> Result<ValidatedCorrelations, TraceCliError> {
    let object = document
        .as_object()
        .ok_or_else(|| TraceCliError::invalid("correlations.json must be an object"))?;
    if object.get("schema_version").and_then(Value::as_str) != Some(CORRELATION_SCHEMA_VERSION) {
        return Err(TraceCliError::invalid(format!(
            "correlations.json schema_version must be {CORRELATION_SCHEMA_VERSION:?}"
        )));
    }
    for key in object.keys() {
        if key != "schema_version" && key != "records" {
            return Err(TraceCliError::invalid(format!(
                "correlations.json has unsupported field {key:?}"
            )));
        }
    }
    let records = object
        .get("records")
        .and_then(Value::as_array)
        .ok_or_else(|| TraceCliError::invalid("correlations.json records must be an array"))?;
    if records.len() > MAX_CORRELATION_RECORDS {
        return Err(TraceCliError::invalid(format!(
            "correlations.json exceeds {MAX_CORRELATION_RECORDS} records"
        )));
    }
    let manifest_experiment = manifest
        .get("authorization")
        .and_then(|authorization| authorization.get("experiment_id"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            TraceCliError::invalid("correlations require manifest authorization.experiment_id")
        })?;
    let allowed_fields: &[&str] = &[
        "record_id",
        "kind",
        "experiment_id",
        "target",
        "request_id",
        "verdict",
        "reason",
        "reasons",
        "batch_digest",
        "base_run_id",
        "run_id",
        "generation",
        "previous_generation",
        "revision",
        "previous_revision",
        "cockpit_event_seq",
        "trace_event_seq",
        "event_seq",
        "frame_id",
        "frame_linked",
        "probe_available",
        "probe_marker_matched",
        "visible_marker_matched",
        "resource_delta",
        "old_generation_active",
        "active_resources_after",
        "evidence_ids",
        "gaps",
    ];
    let mut seen_ids = BTreeSet::new();
    let mut gaps = Vec::new();
    let mut partial = false;
    let mut normalized = Vec::with_capacity(records.len());
    for (index, record) in records.iter().enumerate() {
        let entry = record.as_object().ok_or_else(|| {
            TraceCliError::invalid(format!("correlation record {index} must be an object"))
        })?;
        for key in entry.keys() {
            if !allowed_fields.contains(&key.as_str()) {
                return Err(TraceCliError::invalid(format!(
                    "correlation record {index} has unsupported field {key:?}"
                )));
            }
        }
        let record_id = entry
            .get("record_id")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty() && value.len() <= 128)
            .ok_or_else(|| {
                TraceCliError::invalid(format!(
                    "correlation record {index} lacks a valid record_id"
                ))
            })?
            .to_string();
        if !seen_ids.insert(record_id.clone()) {
            return Err(TraceCliError::invalid(format!(
                "duplicate correlation record_id {record_id}"
            )));
        }
        let kind = entry
            .get("kind")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty() && value.len() <= 64)
            .ok_or_else(|| {
                TraceCliError::invalid(format!("correlation record {record_id} lacks kind"))
            })?;
        let experiment_id = entry
            .get("experiment_id")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                TraceCliError::invalid(format!(
                    "correlation record {record_id} lacks experiment_id"
                ))
            })?;
        if experiment_id != manifest_experiment {
            return Err(TraceCliError::invalid(format!(
                "correlation record {record_id} references another experiment"
            )));
        }
        if let Some(verdict) = entry.get("verdict").and_then(Value::as_str)
            && !matches!(verdict, "passed" | "failed")
        {
            return Err(TraceCliError::invalid(format!(
                "correlation record {record_id} has invalid verdict {verdict:?}"
            )));
        }
        let mut record_gaps = Vec::new();
        if let Some(declared) = entry.get("gaps") {
            let items = declared.as_array().ok_or_else(|| {
                TraceCliError::invalid(format!(
                    "correlation record {record_id} gaps must be an array"
                ))
            })?;
            if items.len() > 16 {
                return Err(TraceCliError::invalid(format!(
                    "correlation record {record_id} declares too many gaps"
                )));
            }
            for item in items {
                let gap_obj = item.as_object().ok_or_else(|| {
                    TraceCliError::invalid(format!(
                        "correlation record {record_id} gap must be an object"
                    ))
                })?;
                let gap_kind = gap_obj
                    .get("kind")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty() && value.len() <= 64)
                    .ok_or_else(|| {
                        TraceCliError::invalid(format!(
                            "correlation record {record_id} gap lacks kind"
                        ))
                    })?;
                let mut gap = serde_json::Map::new();
                gap.insert("kind".to_string(), json!(gap_kind));
                gap.insert("record_id".to_string(), json!(record_id));
                if let Some(reason) = gap_obj.get("reason").and_then(Value::as_str) {
                    gap.insert("reason".to_string(), json!(reason));
                }
                if let Some(frame_id) = gap_obj.get("frame_id").and_then(Value::as_str) {
                    gap.insert("frame_id".to_string(), json!(frame_id));
                }
                let gap = Value::Object(gap);
                gaps.push(gap.clone());
                record_gaps.push(gap);
            }
        }
        if let Some(frame_id) = entry.get("frame_id").and_then(Value::as_str) {
            if frame_id.is_empty() || frame_id.len() > 512 {
                return Err(TraceCliError::invalid(format!(
                    "correlation record {record_id} has an invalid frame_id"
                )));
            }
            match frames.get(frame_id) {
                Some(frame) => {
                    let frame_experiment = frame
                        .get("experiment_id")
                        .and_then(Value::as_str)
                        .unwrap_or(manifest_experiment);
                    if frame_experiment != experiment_id {
                        return Err(TraceCliError::invalid(format!(
                            "correlation record {record_id} references frame {frame_id} from another experiment"
                        )));
                    }
                }
                None => {
                    partial = true;
                    let gap = json!({
                        "kind": "correlation_frame_gap",
                        "record_id": record_id,
                        "frame_id": frame_id,
                        "reason": "referenced frame is not present in this archive",
                    });
                    gaps.push(gap.clone());
                    record_gaps.push(gap);
                }
            }
        }
        if let Some(sequence) = entry
            .get("trace_event_seq")
            .or_else(|| entry.get("event_seq"))
        {
            let seq_obj = sequence.as_object().ok_or_else(|| {
                TraceCliError::invalid(format!(
                    "correlation record {record_id} event_seq must be an object"
                ))
            })?;
            let start = seq_obj
                .get("start")
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    TraceCliError::invalid(format!(
                        "correlation record {record_id} event_seq lacks start"
                    ))
                })?;
            let end = seq_obj.get("end").and_then(Value::as_u64).ok_or_else(|| {
                TraceCliError::invalid(format!(
                    "correlation record {record_id} event_seq lacks end"
                ))
            })?;
            if start > end {
                return Err(TraceCliError::invalid(format!(
                    "correlation record {record_id} event_seq start exceeds end"
                )));
            }
            let has_events = events.iter().any(|event| {
                event
                    .get("seq")
                    .and_then(Value::as_u64)
                    .is_some_and(|seq| seq >= start && seq <= end)
            });
            if !has_events {
                partial = true;
                let gap = json!({
                    "kind": "correlation_event_gap",
                    "record_id": record_id,
                    "start": start,
                    "end": end,
                    "reason": "no archived events fall inside the declared event seq range",
                });
                gaps.push(gap.clone());
                record_gaps.push(gap);
            }
        }
        if let Some(cockpit_seq) = entry.get("cockpit_event_seq") {
            let seq_obj = cockpit_seq.as_object().ok_or_else(|| {
                TraceCliError::invalid(format!(
                    "correlation record {record_id} cockpit_event_seq must be an object"
                ))
            })?;
            let start = seq_obj
                .get("start")
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    TraceCliError::invalid(format!(
                        "correlation record {record_id} cockpit_event_seq lacks start"
                    ))
                })?;
            let end = seq_obj.get("end").and_then(Value::as_u64).ok_or_else(|| {
                TraceCliError::invalid(format!(
                    "correlation record {record_id} cockpit_event_seq lacks end"
                ))
            })?;
            if start > end {
                return Err(TraceCliError::invalid(format!(
                    "correlation record {record_id} cockpit_event_seq start exceeds end"
                )));
            }
        }
        if let Some(ids) = entry.get("evidence_ids").and_then(Value::as_array) {
            for id in ids {
                if let Some(id) = id.as_str()
                    && !evidence.contains_key(id)
                {
                    return Err(TraceCliError::invalid(format!(
                        "correlation record {record_id} references missing evidence {id}"
                    )));
                }
            }
        }
        if entry.get("frame_id").is_none_or(Value::is_null)
            && entry.get("trace_event_seq").is_none_or(Value::is_null)
            && entry.get("event_seq").is_none_or(Value::is_null)
        {
            partial = true;
            let gap = json!({
                "kind": "correlation_unlinked",
                "record_id": record_id,
                "reason": "no explicit frame or trace event reference was recorded",
            });
            gaps.push(gap.clone());
            record_gaps.push(gap);
        }
        let mut normalized_record = entry.clone();
        normalized_record.insert("kind".to_string(), Value::String(kind.to_string()));
        if !record_gaps.is_empty() {
            normalized_record.insert("gaps".to_string(), Value::Array(record_gaps));
        }
        normalized.push(Value::Object(normalized_record));
    }
    Ok(ValidatedCorrelations {
        document: json!({
            "schema_version": CORRELATION_SCHEMA_VERSION,
            "records": normalized,
        }),
        gaps,
        partial,
    })
}

/// Read an EBML variable-length integer. Returns (value, total_length).
fn read_ebml_vint(data: &[u8], offset: usize, is_id: bool) -> Result<(u64, usize), String> {
    let first = *data
        .get(offset)
        .ok_or_else(|| "truncated EBML variable-length integer".to_string())?;
    if first == 0 {
        return Err("invalid EBML variable-length integer marker".to_string());
    }
    let length = first.leading_zeros() as usize + 1;
    if length > 8 || offset + length > data.len() {
        return Err("truncated EBML element header".to_string());
    }
    if is_id {
        if length > 4 {
            return Err("EBML element id exceeds 4 bytes".to_string());
        }
        let mut value = u64::from(first);
        for byte in &data[offset + 1..offset + length] {
            value = (value << 8) | u64::from(*byte);
        }
        return Ok((value, length));
    }
    let marker = if length == 8 { 0 } else { 0xffu8 >> length };
    let mut value = u64::from(first & marker);
    for byte in &data[offset + 1..offset + length] {
        value = (value << 8) | u64::from(*byte);
    }
    let unknown = (1u64 << (7 * length)) - 1;
    if value == unknown {
        return Ok((u64::MAX, length));
    }
    Ok((value, length))
}

struct EbmlElement {
    id: u64,
    payload_start: usize,
    payload_end: usize,
    next: usize,
}

fn read_ebml_element(data: &[u8], offset: usize, limit: usize) -> Result<EbmlElement, String> {
    if offset >= limit {
        return Err("truncated EBML element".to_string());
    }
    let (id, id_len) = read_ebml_vint(&data[..limit], offset, true)?;
    let (size, size_len) = read_ebml_vint(&data[..limit], offset + id_len, false)?;
    let payload_start = offset + id_len + size_len;
    let payload_end = if size == u64::MAX {
        limit
    } else {
        let size =
            usize::try_from(size).map_err(|_| "EBML element size is too large".to_string())?;
        payload_start
            .checked_add(size)
            .filter(|end| *end <= limit)
            .ok_or_else(|| "EBML element exceeds its parent".to_string())?
    };
    Ok(EbmlElement {
        id,
        payload_start,
        payload_end,
        next: payload_end,
    })
}

fn ebml_children(
    data: &[u8],
    start: usize,
    end: usize,
    mut visit: impl FnMut(&EbmlElement) -> Result<(), String>,
) -> Result<(), String> {
    let mut offset = start;
    let mut guard = 0usize;
    while offset < end {
        guard += 1;
        if guard > 10_000 {
            return Err("EBML container has too many elements".to_string());
        }
        let element = read_ebml_element(data, offset, end)?;
        visit(&element)?;
        offset = element.next;
    }
    Ok(())
}

fn ebml_uint(data: &[u8], element: &EbmlElement) -> Result<u64, String> {
    let slice = &data[element.payload_start..element.payload_end];
    if slice.is_empty() || slice.len() > 8 {
        return Err("invalid EBML unsigned integer".to_string());
    }
    let mut value = 0u64;
    for byte in slice {
        value = (value << 8) | u64::from(*byte);
    }
    Ok(value)
}

/// Validate a bounded WebM container structure: EBML header with DocType
/// `webm`, a Segment with a video TrackEntry and at least one Cluster.
/// A four-byte magic prefix alone is not accepted.
pub fn validate_webm_container(data: &[u8]) -> Result<(), String> {
    if data.len() < 8 {
        return Err("WebM payload is too short".to_string());
    }
    let header = read_ebml_element(data, 0, data.len())
        .map_err(|error| format!("invalid EBML header: {error}"))?;
    if header.id != 0x1A45DFA3 {
        return Err("WebM payload does not start with the EBML header id".to_string());
    }
    let mut doc_type: Option<String> = None;
    ebml_children(data, header.payload_start, header.payload_end, |element| {
        if element.id == 0x4282 {
            let value = std::str::from_utf8(&data[element.payload_start..element.payload_end])
                .map_err(|_| "EBML DocType is not valid UTF-8".to_string())?;
            doc_type = Some(value.trim_end_matches('\0').to_string());
        }
        Ok(())
    })?;
    match doc_type.as_deref() {
        Some("webm") => {}
        Some(other) => {
            return Err(format!("WebM DocType is {other:?}, expected \"webm\""));
        }
        None => return Err("WebM EBML header lacks a DocType".to_string()),
    }
    let segment = read_ebml_element(data, header.next, data.len())
        .map_err(|error| format!("invalid WebM segment: {error}"))?;
    if segment.id != 0x18538067 {
        return Err("WebM payload does not contain a Segment".to_string());
    }
    let mut has_video_track = false;
    let mut has_cluster = false;
    ebml_children(
        data,
        segment.payload_start,
        segment.payload_end,
        |element| {
            if element.id == 0x1654AE6B {
                ebml_children(data, element.payload_start, element.payload_end, |entry| {
                    if entry.id != 0xAE {
                        return Ok(());
                    }
                    let mut track_type = None;
                    let mut codec_ok = false;
                    ebml_children(data, entry.payload_start, entry.payload_end, |field| {
                        match field.id {
                            0x83 => track_type = Some(ebml_uint(data, field)?),
                            0x86 => {
                                let codec = std::str::from_utf8(
                                    &data[field.payload_start..field.payload_end],
                                )
                                .unwrap_or("");
                                codec_ok = codec.starts_with("V_");
                            }
                            _ => {}
                        }
                        Ok(())
                    })?;
                    if track_type == Some(1) && codec_ok {
                        has_video_track = true;
                    }
                    Ok(())
                })?;
            } else if element.id == 0x1F43B675 {
                has_cluster = true;
            }
            Ok(())
        },
    )?;
    if !has_video_track {
        return Err("WebM container has no video track".to_string());
    }
    if !has_cluster {
        return Err("WebM container has no media cluster".to_string());
    }
    Ok(())
}

/// Build a normalized archive from prepared entries and write it.
#[allow(clippy::too_many_arguments)]
pub fn build_archive_bytes(
    manifest_base: &Value,
    events: &[Value],
    frames: &BTreeMap<String, Value>,
    evidence: &BTreeMap<String, Value>,
    trials: Option<&Value>,
    correlations: Option<&Value>,
    assets: &BTreeMap<String, Vec<u8>>,
    media: Option<&(String, Vec<u8>)>,
    partial: bool,
    gaps: &[Value],
) -> Result<(Vec<u8>, Value), String> {
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut event_lines = String::new();
    for event in events {
        event_lines.push_str(
            &serde_json::to_string(event)
                .map_err(|error| format!("cannot encode event: {error}"))?,
        );
        event_lines.push('\n');
    }
    files.insert("events.jsonl".to_string(), event_lines.into_bytes());
    for (id, frame) in frames {
        let safe: String = id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let name = format!("frames/{safe}.json");
        files.insert(
            name,
            serde_json::to_vec_pretty(frame)
                .map_err(|error| format!("cannot encode frame {id}: {error}"))?,
        );
    }
    for (id, item) in evidence {
        let safe: String = id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let name = format!("evidence/{safe}.json");
        files.insert(
            name,
            serde_json::to_vec_pretty(item)
                .map_err(|error| format!("cannot encode evidence {id}: {error}"))?,
        );
    }
    if let Some(trials) = trials {
        files.insert(
            "trials.json".to_string(),
            serde_json::to_vec_pretty(trials)
                .map_err(|error| format!("cannot encode trials: {error}"))?,
        );
    }
    if let Some(correlations) = correlations {
        files.insert(
            "correlations.json".to_string(),
            serde_json::to_vec_pretty(correlations)
                .map_err(|error| format!("cannot encode correlations: {error}"))?,
        );
    }
    for (name, bytes) in assets {
        let normalized = validate_and_normalize_png(name, bytes)?;
        files.insert(name.clone(), normalized);
    }
    if let Some((name, bytes)) = media {
        validate_webm_container(bytes)
            .map_err(|reason| format!("media attachment is not valid WebM: {reason}"))?;
        files.insert(format!("media/{name}"), bytes.clone());
    }
    let mut declared = serde_json::Map::new();
    for (name, bytes) in &files {
        declared.insert(
            name.clone(),
            json!({"bytes": bytes.len(), "sha256": sha256_hex(bytes)}),
        );
    }
    let mut manifest = manifest_base.clone();
    let map = manifest
        .as_object_mut()
        .ok_or_else(|| "manifest base must be an object".to_string())?;
    map.insert(
        "schema_version".to_string(),
        json!(format!("{TRACE_SCHEMA_MAJOR}.{TRACE_SCHEMA_MINOR}")),
    );
    map.insert(
        "integrity".to_string(),
        json!({
            "algorithm": "sha256",
            "note": "content integrity only; this digest does not prove authorship",
            "files": Value::Object(declared),
        }),
    );
    map.insert("complete".to_string(), json!(!partial));
    map.insert("partial".to_string(), json!(partial));
    map.insert("gaps".to_string(), Value::Array(gaps.to_vec()));
    files.insert(
        "manifest.json".to_string(),
        serde_json::to_vec_pretty(&manifest)
            .map_err(|error| format!("cannot encode manifest: {error}"))?,
    );
    let zip = write_zip(&files, true)?;
    Ok((zip, manifest))
}

// ---------------------------------------------------------------------------
// Viewer HTML rendering
// ---------------------------------------------------------------------------

fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn json_for_script(value: &Value) -> String {
    let text = serde_json::to_string(value).unwrap_or_else(|_| "null".to_string());
    text.replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

pub fn render_viewer_html(payload: &Value, title: &str) -> String {
    let style_hash = sha256_base64(VIEWER_HTML.as_bytes());
    let _ = style_hash;
    // CSP hashes cover the exact style and script blocks embedded below.
    let style = VIEWER_HTML
        .split("/*__VIEWER_STYLE__*/")
        .nth(1)
        .and_then(|rest| rest.split("/*__VIEWER_STYLE_END__*/").next())
        .unwrap_or("body{font-family:monospace}");
    let script = VIEWER_SCRIPT;
    let csp = format!(
        "default-src 'none'; script-src 'sha256-{}'; style-src 'sha256-{}'; img-src data:; connect-src 'none'; form-action 'none'; base-uri 'none'; object-src 'none'; frame-src 'none'; media-src 'none'; font-src 'none'",
        sha256_base64(script.as_bytes()),
        sha256_base64(style.as_bytes())
    );
    let data = json_for_script(payload);
    let mut html = VIEWER_HTML.to_string();
    html = html.replace("__VIEWER_TITLE__", &html_escape(title));
    html = html.replace("__VIEWER_CSP__", &csp);
    // The script is embedded as an external-looking placeholder; the template
    // already contains the exact viewer script inline so its hash is stable.
    html = html.replace("/*__VIEWER_STYLE__*/", "");
    html = html.replace("/*__VIEWER_STYLE_END__*/", "");
    html = html.replace("/*__VIEWER_SCRIPT_PLACEHOLDER__*/", script);
    html = html.replace("__VIEWER_DATA__", &data);
    html
}

fn sha256_base64(bytes: &[u8]) -> String {
    // SHA-256 base64 using the repository's SHA-256 implementation.
    let digest = crate::evidence::sha256(bytes);
    base64_encode(&digest)
}

/// Write atomically without overwriting an existing output path.
pub fn write_new_output(path: &Path, bytes: &[u8]) -> Result<(), TraceCliError> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    let mut file = options.open(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            TraceCliError::io(format!(
                "output path {} already exists; refusing to overwrite",
                path.display()
            ))
        } else {
            TraceCliError::io(format!("cannot create output {}: {error}", path.display()))
        }
    })?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        let _ = std::fs::remove_file(path);
        return Err(TraceCliError::io(format!(
            "cannot write output {}: {error}",
            path.display()
        )));
    }
    Ok(())
}

/// Validate CLI command.
fn correlation_count(archive: &TraceArchive) -> usize {
    archive
        .correlations
        .as_ref()
        .and_then(|document| document.get("records").and_then(Value::as_array))
        .map(Vec::len)
        .unwrap_or(0)
}

pub fn validate_cli(path: &Path) -> Result<(Value, u8), TraceCliError> {
    let archive = load_archive(path)?;
    let summary = json!({
        "valid": true,
        "run_id": archive.manifest.get("run_id").cloned().unwrap_or(Value::Null),
        "schema_version": archive.manifest.get("schema_version").cloned().unwrap_or(Value::Null),
        "events": archive.events.len(),
        "frames": archive.frames.len(),
        "evidence": archive.evidence.len(),
        "assets": archive.assets.len(),
        "has_trials": archive.trials.is_some(),
        "has_media": archive.media.is_some(),
        "correlations": correlation_count(&archive),
        "partial": archive.partial,
        "gaps": archive.gaps.len(),
        "notes": archive.notes,
    });
    Ok((summary, if archive.partial { 4 } else { 0 }))
}

/// Export CLI command.
pub fn export_cli(path: &Path, output: &Path, compact: bool) -> Result<(Value, u8), TraceCliError> {
    let archive = load_archive(path)?;
    let mut payload = archive.viewer_payload(!compact);
    let sibling_path = archive.media.as_ref().map(|(name, _)| {
        let stem = output
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or("trace");
        let _ = name;
        output.with_file_name(format!("{stem}.media.webm"))
    });
    if let (Some(sibling), Some(media)) = (sibling_path.as_ref(), payload.get_mut("media"))
        && let Some(map) = media.as_object_mut()
    {
        map.insert(
            "name".to_string(),
            json!(
                sibling
                    .file_name()
                    .and_then(|value| value.to_str())
                    .unwrap_or("media.webm")
            ),
        );
    }
    let excluded_assets = payload
        .get("excluded_assets")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    let title = archive
        .manifest
        .get("run_id")
        .and_then(Value::as_str)
        .map(|run| format!("Trace {run}"))
        .unwrap_or_else(|| "Trace".to_string());
    let html = render_viewer_html(&payload, &title);
    write_new_output(output, html.as_bytes())?;
    let mut media_path = None;
    if let (Some(sibling), Some((_, bytes))) = (sibling_path, &archive.media) {
        write_new_output(&sibling, bytes)?;
        media_path = Some(sibling.display().to_string());
    }
    let incomplete = archive.partial || excluded_assets > 0;
    let summary = json!({
        "exported": true,
        "output": output.display().to_string(),
        "bytes": html.len(),
        "events": archive.events.len(),
        "frames": archive.frames.len(),
        "evidence": archive.evidence.len(),
        "assets_included": payload.get("assets").and_then(Value::as_object).map(|m| m.len()).unwrap_or(0),
        "assets_excluded": excluded_assets,
        "media_attachment": media_path,
        "partial": archive.partial,
        "gaps": archive.gaps,
        "notes": archive.notes,
        "viewable": true,
    });
    Ok((summary, if incomplete { 4 } else { 0 }))
}

fn checkpoint_of(event: &Value) -> Option<String> {
    for key in ["checkpoint", "step_id", "id"] {
        if let Some(value) = event.get(key).and_then(Value::as_str)
            && !value.is_empty()
        {
            return Some(value.to_string());
        }
    }
    None
}

/// Build a deterministic logical pairing between two event lists. Ambiguous
/// duplicate checkpoints stay unmatched instead of being paired by index.
fn pair_events(left: &[Value], right: &[Value]) -> (Vec<Value>, Vec<Value>, Vec<Value>) {
    let mut left_map: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, event) in left.iter().enumerate() {
        if let Some(key) = checkpoint_of(event) {
            left_map.entry(key).or_default().push(index);
        }
    }
    let mut right_map: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, event) in right.iter().enumerate() {
        if let Some(key) = checkpoint_of(event) {
            right_map.entry(key).or_default().push(index);
        }
    }
    let mut pairs = Vec::new();
    let mut matched_left = BTreeSet::new();
    let mut matched_right = BTreeSet::new();
    let keys: BTreeSet<String> = left_map.keys().chain(right_map.keys()).cloned().collect();
    for key in keys {
        let left_indices = left_map.get(&key).cloned().unwrap_or_default();
        let right_indices = right_map.get(&key).cloned().unwrap_or_default();
        if left_indices.len() == 1 && right_indices.len() == 1 {
            let left_index = left_indices[0];
            let right_index = right_indices[0];
            let l = &left[left_index];
            let r = &right[right_index];
            let left_status = l.get("status").and_then(Value::as_str).unwrap_or("");
            let right_status = r.get("status").and_then(Value::as_str).unwrap_or("");
            let same_frames =
                l.get("before") == r.get("before") && l.get("after") == r.get("after");
            let mapping = l
                .get("original_step_id")
                .or_else(|| l.get("mapped_from"))
                .cloned()
                .unwrap_or(Value::Null);
            pairs.push(json!({
                "checkpoint": key,
                "left_seq": l.get("seq").cloned().unwrap_or(Value::Null),
                "right_seq": r.get("seq").cloned().unwrap_or(Value::Null),
                "left_status": left_status,
                "right_status": right_status,
                "status_changed": left_status != right_status,
                "frames_identical": same_frames,
                "mapping": mapping,
            }));
            matched_left.insert(left_index);
            matched_right.insert(right_index);
        } else if !left_indices.is_empty() && !right_indices.is_empty() {
            pairs.push(json!({
                "checkpoint": key,
                "left_status": Value::Null,
                "right_status": Value::Null,
                "status_changed": false,
                "frames_identical": false,
                "mapping": Value::Null,
                "ambiguous": true,
                "reason": format!("checkpoint appears {} time(s) on the left and {} time(s) on the right; left unmatched", left_indices.len(), right_indices.len()),
            }));
        }
    }
    let unmatched_left: Vec<Value> = left
        .iter()
        .enumerate()
        .filter(|(index, _)| !matched_left.contains(index))
        .map(|(index, event)| {
            json!({
                "index": index,
                "seq": event.get("seq").cloned().unwrap_or(Value::Null),
                "checkpoint": checkpoint_of(event),
                "kind": event.get("kind").cloned().unwrap_or(Value::Null),
                "status": event.get("status").cloned().unwrap_or(Value::Null),
            })
        })
        .collect();
    let unmatched_right: Vec<Value> = right
        .iter()
        .enumerate()
        .filter(|(index, _)| !matched_right.contains(index))
        .map(|(index, event)| {
            json!({
                "index": index,
                "seq": event.get("seq").cloned().unwrap_or(Value::Null),
                "checkpoint": checkpoint_of(event),
                "kind": event.get("kind").cloned().unwrap_or(Value::Null),
                "status": event.get("status").cloned().unwrap_or(Value::Null),
            })
        })
        .collect();
    (pairs, unmatched_left, unmatched_right)
}

/// Compare CLI command.
pub fn compare_cli(left: &Path, right: &Path, output: &Path) -> Result<(Value, u8), TraceCliError> {
    let left_archive = load_archive(left)?;
    let right_archive = load_archive(right)?;
    let (pairs, unmatched_left, unmatched_right) =
        pair_events(&left_archive.events, &right_archive.events);
    let payload = json!({
        "mode": "compare",
        "left": left_archive.viewer_payload(true),
        "right": right_archive.viewer_payload(true),
        "pairs": pairs,
        "unmatched_left": unmatched_left,
        "unmatched_right": unmatched_right,
        "partial": left_archive.partial || right_archive.partial,
    });
    let title = format!(
        "Compare {} / {}",
        left_archive
            .manifest
            .get("run_id")
            .and_then(Value::as_str)
            .unwrap_or("left"),
        right_archive
            .manifest
            .get("run_id")
            .and_then(Value::as_str)
            .unwrap_or("right")
    );
    let html = render_viewer_html(&payload, &title);
    write_new_output(output, html.as_bytes())?;
    let incomplete = left_archive.partial || right_archive.partial;
    let summary = json!({
        "compared": true,
        "output": output.display().to_string(),
        "bytes": html.len(),
        "pairs": payload["pairs"],
        "unmatched_left": payload["unmatched_left"],
        "unmatched_right": payload["unmatched_right"],
        "left_partial": left_archive.partial,
        "right_partial": right_archive.partial,
        "viewable": true,
    });
    Ok((summary, if incomplete { 4 } else { 0 }))
}

/// Convenience helper used by tests and recorders.
pub fn archive_manifest_summary(path: &Path) -> Result<Value, TraceCliError> {
    let archive = load_archive(path)?;
    Ok(json!({
        "schema_version": archive.manifest.get("schema_version").cloned().unwrap_or(Value::Null),
        "partial": archive.partial,
        "gaps": archive.gaps,
        "notes": archive.notes,
    }))
}
