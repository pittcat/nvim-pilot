//! Explicit, authorized trace recording attached to one experiment (U7).
//!
//! Recording is off by default. A plan binds the session-owned experiment,
//! policy and byte/event budgets; start requires the reviewed digest and
//! confirmation. Frames are copied at step boundaries only while the recording
//! is active; revoke clears unpublished data immediately.

use std::collections::BTreeMap;
use std::sync::Mutex as StdMutex;
use std::time::Instant;

use serde_json::{Value, json};

use super::{
    MAX_EVENTS, MAX_MEDIA_BYTES, build_archive_bytes, load_archive_bytes, write_new_output,
};
use crate::evidence::sha256_hex;
use crate::neovim::ui::Frame;
use crate::server::debug::recovery::random_hex;
use crate::server::debug::replay::{Step, StepOutcome};
use crate::server::debug::sandbox::Sandbox;

pub const DEFAULT_TTL_MS: u64 = 300_000;
pub const MAX_TTL_MS: u64 = 1_800_000;
pub const DEFAULT_MAX_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_MAX_BYTES: usize = 32 * 1024 * 1024;
pub const DEFAULT_MAX_EVENTS: usize = 5_000;
pub const MIN_MAX_EVENTS: usize = 10;

#[derive(Debug, Clone)]
pub struct TraceOptions {
    pub include_text_frames: bool,
    pub include_media: bool,
    pub ttl_ms: u64,
    pub max_bytes: usize,
    pub max_events: usize,
}

impl TraceOptions {
    pub fn from_request(
        include_text_frames: Option<bool>,
        include_media: Option<bool>,
        ttl_ms: Option<u64>,
        max_bytes: Option<usize>,
        max_events: Option<usize>,
    ) -> Self {
        Self {
            include_text_frames: include_text_frames.unwrap_or(true),
            include_media: include_media.unwrap_or(false),
            ttl_ms: ttl_ms.unwrap_or(DEFAULT_TTL_MS).clamp(100, MAX_TTL_MS),
            max_bytes: max_bytes
                .unwrap_or(DEFAULT_MAX_BYTES)
                .clamp(1024, MAX_MAX_BYTES),
            max_events: max_events
                .unwrap_or(DEFAULT_MAX_EVENTS)
                .clamp(MIN_MAX_EVENTS, MAX_EVENTS),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "include_text_frames": self.include_text_frames,
            "include_media": self.include_media,
            "ttl_ms": self.ttl_ms,
            "max_bytes": self.max_bytes,
            "max_events": self.max_events,
        })
    }
}

#[derive(Debug, Clone)]
pub struct TracePlan {
    pub id: String,
    pub session_id: String,
    pub experiment_id: String,
    pub backend: String,
    pub rows: u16,
    pub cols: u16,
    pub options: TraceOptions,
    pub digest: String,
    pub expires_at_ms: u64,
}

impl TracePlan {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: String,
        session_id: String,
        experiment_id: String,
        backend: String,
        rows: u16,
        cols: u16,
        options: TraceOptions,
        now_ms: u64,
    ) -> Self {
        let expires_at_ms = now_ms.saturating_add(options.ttl_ms);
        let digest = compute_plan_digest(
            &id,
            &session_id,
            &experiment_id,
            &backend,
            rows,
            cols,
            &options,
            expires_at_ms,
        );
        Self {
            id,
            session_id,
            experiment_id,
            backend,
            rows,
            cols,
            options,
            digest,
            expires_at_ms,
        }
    }

    pub fn describe(&self) -> Value {
        json!({
            "plan_id": self.id,
            "experiment_id": self.experiment_id,
            "backend": self.backend,
            "options": self.options.to_json(),
            "trust_digest": self.digest,
            "confirmation_required": true,
            "expires_in_ms": self.options.ttl_ms,
            "scope": {
                "owned_experiment_only": true,
                "text_frames": self.options.include_text_frames,
                "media": self.options.include_media,
                "max_bytes": self.options.max_bytes,
                "max_events": self.options.max_events,
                "redaction": "no variable values or host paths are recorded",
            },
            "warnings": [
                "Recording copies authorized step frames, assertions and Lua messages into a private server directory; exported HTML archives cannot be withdrawn after sharing."
            ],
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_plan_digest(
    plan_id: &str,
    session_id: &str,
    experiment_id: &str,
    backend: &str,
    rows: u16,
    cols: u16,
    options: &TraceOptions,
    expires_at_ms: u64,
) -> String {
    let payload = json!({
        "plan_id": plan_id,
        "session_id": session_id,
        "experiment_id": experiment_id,
        "backend": backend,
        "rows": rows,
        "cols": cols,
        "options": options.to_json(),
        "expires_at_ms": expires_at_ms,
    });
    blake3::hash(payload.to_string().as_bytes())
        .to_hex()
        .to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecorderStatus {
    Active,
    Stopped,
    Revoked,
}

impl RecorderStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            RecorderStatus::Active => "active",
            RecorderStatus::Stopped => "stopped",
            RecorderStatus::Revoked => "revoked",
        }
    }
}

struct RecorderState {
    status: RecorderStatus,
    events: Vec<Value>,
    frames: BTreeMap<String, Value>,
    evidence: BTreeMap<String, Value>,
    assets: BTreeMap<String, Vec<u8>>,
    trials: Option<Value>,
    seq: u64,
    bytes: usize,
    dropped_events: usize,
    dropped_gaps: Vec<Value>,
    gaps: Vec<Value>,
    revoked_reason: Option<String>,
    stopped_at: Option<String>,
    package: Option<Value>,
}

/// Active or stopped recorder owned by one MCP session.
pub struct TraceRecorder {
    pub id: String,
    pub run_id: String,
    pub session_id: String,
    pub experiment_id: String,
    pub backend: String,
    pub rows: u16,
    pub cols: u16,
    pub options: TraceOptions,
    pub created_at: String,
    pub created_ms: u64,
    pub expires_at_ms: u64,
    started: Instant,
    state: StdMutex<RecorderState>,
}

impl std::fmt::Debug for TraceRecorder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TraceRecorder")
            .field("id", &self.id)
            .field("experiment_id", &self.experiment_id)
            .field("run_id", &self.run_id)
            .finish()
    }
}

fn truncate(value: &str, max: usize) -> String {
    if value.len() <= max {
        return value.to_string();
    }
    let mut end = max;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…[truncated {} bytes]", &value[..end], value.len() - end)
}

fn frame_json(frame: &Frame, run_id: &str, experiment_id: &str, backend: &str) -> (String, Value) {
    let key = if frame.frame_id.is_empty() {
        format!(
            "{run_id}:{experiment_id}:g{}:s{}",
            frame.generation, frame.seq
        )
    } else {
        frame.frame_id.clone()
    };
    let cells: Vec<Value> = frame
        .cells
        .iter()
        .map(|cell| {
            json!({
                "text": cell.text,
                "continuation": cell.continuation,
            })
        })
        .collect();
    let value = json!({
        "id": key,
        "run_id": run_id,
        "experiment_id": experiment_id,
        "backend": backend,
        "generation": frame.generation,
        "seq": frame.seq,
        "width": frame.width,
        "height": frame.height,
        "lines": frame.lines,
        "raw_lines": frame.raw_lines,
        "cells": cells,
        "cursor": { "row": frame.cursor.row, "col": frame.cursor.col },
        "cursor_available": frame.cursor_available,
        "mode": frame.mode,
        "source": frame.source,
        "basis": frame.basis,
        "columns_source": frame.columns_source,
    });
    (key, value)
}

impl TraceRecorder {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: String,
        session_id: String,
        experiment_id: String,
        backend: String,
        rows: u16,
        cols: u16,
        options: TraceOptions,
        created_at: String,
        created_ms: u64,
    ) -> Self {
        let run_id = format!("run-{id}");
        let expires_at_ms = created_ms.saturating_add(options.ttl_ms);
        Self {
            run_id,
            id,
            session_id,
            experiment_id,
            backend,
            rows,
            cols,
            options,
            created_at,
            created_ms,
            expires_at_ms,
            started: Instant::now(),
            state: StdMutex::new(RecorderState {
                status: RecorderStatus::Active,
                events: Vec::new(),
                frames: BTreeMap::new(),
                evidence: BTreeMap::new(),
                assets: BTreeMap::new(),
                trials: None,
                seq: 0,
                bytes: 0,
                dropped_events: 0,
                dropped_gaps: Vec::new(),
                gaps: Vec::new(),
                revoked_reason: None,
                stopped_at: None,
                package: None,
            }),
        }
    }

    pub fn status_name(&self) -> &'static str {
        match self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .status
        {
            RecorderStatus::Active => "active",
            RecorderStatus::Stopped => "stopped",
            RecorderStatus::Revoked => "revoked",
        }
    }

    pub fn is_active(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .status
            == RecorderStatus::Active
    }

    pub fn is_expired(&self, now_ms: u64) -> bool {
        now_ms >= self.expires_at_ms
    }

    pub fn describe(&self, now_ms: u64) -> Value {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        json!({
            "recording_id": self.id,
            "run_id": self.run_id,
            "experiment_id": self.experiment_id,
            "backend": self.backend,
            "status": state.status.as_str(),
            "created_at": self.created_at,
            "expires_in_ms": self.expires_at_ms.saturating_sub(now_ms),
            "options": self.options.to_json(),
            "events": state.events.len(),
            "frames": state.frames.len(),
            "evidence": state.evidence.len(),
            "assets": state.assets.len(),
            "bytes": state.bytes,
            "dropped_events": state.dropped_events,
            "gaps": state.gaps,
            "dropped_gaps": state.dropped_gaps,
            "revoked_reason": state.revoked_reason,
            "package": state.package,
            "auto_publish": false,
        })
    }

    fn ensure_capacity(
        state: &mut RecorderState,
        incoming: usize,
        max_bytes: usize,
        max_events: usize,
    ) {
        let mut dropped: Vec<u64> = Vec::new();
        while state.events.len() >= max_events || state.bytes + incoming > max_bytes {
            if state.events.is_empty() {
                break;
            }
            let mut remove_index = None;
            for (index, event) in state.events.iter().enumerate() {
                if event.get("status").and_then(Value::as_str) == Some("ok") {
                    remove_index = Some(index);
                    break;
                }
            }
            let index = remove_index.unwrap_or(0);
            let removed = state.events.remove(index);
            if let Some(seq) = removed.get("seq").and_then(Value::as_u64) {
                dropped.push(seq);
            }
            let bytes = serde_json::to_vec(&removed)
                .map(|value| value.len())
                .unwrap_or(0);
            state.bytes = state.bytes.saturating_sub(bytes);
            state.dropped_events += 1;
        }
        if !dropped.is_empty() {
            let min = dropped.iter().min().copied().unwrap_or(0);
            let max = dropped.iter().max().copied().unwrap_or(0);
            state.dropped_gaps.push(json!({
                "kind": "queue_overflow",
                "dropped_events": dropped.len(),
                "seq_range": { "from": min, "to": max },
                "kept_failures": true,
            }));
        }
    }

    /// Record one executed step. No-op unless the recorder is active.
    pub fn record_step(
        &self,
        sandbox: &Sandbox,
        step: &Step,
        index: usize,
        outcome: &StepOutcome,
        before_frame: Option<&Frame>,
        after_frame: Option<&Frame>,
    ) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.status != RecorderStatus::Active {
            return;
        }
        let seq = state.seq + 1;
        state.seq = seq;
        let mut before_key = Value::Null;
        let mut after_key = Value::Null;
        let mut frame_gaps = Vec::new();
        if self.options.include_text_frames {
            for (slot, frame) in [
                (&mut before_key, before_frame),
                (&mut after_key, after_frame),
            ] {
                if let Some(frame) = frame {
                    let (key, value) =
                        frame_json(frame, &self.run_id, &self.experiment_id, &self.backend);
                    if state.frames.contains_key(&key) {
                        *slot = json!(key);
                    } else {
                        let bytes = serde_json::to_vec(&value).map(|v| v.len()).unwrap_or(0);
                        if state.bytes + bytes <= self.options.max_bytes {
                            state.bytes += bytes;
                            state.frames.insert(key.clone(), value);
                            *slot = json!(key);
                        } else {
                            frame_gaps.push(json!({
                                "kind": "frame_budget_exceeded",
                                "frame": key,
                            }));
                        }
                    }
                }
            }
        } else if before_frame.is_some() || after_frame.is_some() {
            frame_gaps.push(json!({
                "kind": "text_frames_excluded",
                "reason": "include_text_frames is false in the reviewed recording plan",
            }));
        }
        let result = outcome.result.clone().unwrap_or(Value::Null);
        let evidence_id = format!("e{seq}");
        let has_evidence = result.as_object().is_some_and(|map| {
            map.keys().any(|key| {
                matches!(
                    key.as_str(),
                    "expected" | "actual" | "error_type" | "message" | "observation_source"
                )
            })
        });
        let mut evidence_ids = Vec::new();
        if has_evidence {
            let evidence = json!({
                "id": evidence_id,
                "step_id": format!("s{index}"),
                "kind": outcome.kind,
                "status": outcome.status.as_str(),
                "message": outcome.message.as_deref().map(|text| truncate(text, 4096)),
                "expected": result.get("expected").cloned().unwrap_or(Value::Null),
                "actual": result.get("actual").cloned().unwrap_or(Value::Null),
                "error_type": result.get("error_type").cloned().unwrap_or(Value::Null),
                "observation_source": result.get("observation_source").cloned().unwrap_or(Value::Null),
                "source_location": Value::Null,
            });
            let bytes = serde_json::to_vec(&evidence).map(|v| v.len()).unwrap_or(0);
            if state.bytes + bytes <= self.options.max_bytes {
                state.bytes += bytes;
                state.evidence.insert(evidence_id.clone(), evidence);
                evidence_ids.push(evidence_id);
            }
        }
        let kind = match step {
            Step::Keys { .. } => "keys",
            _ => outcome.kind,
        };
        let event = json!({
            "seq": seq,
            "t_us": self.started.elapsed().as_micros() as u64,
            "kind": kind,
            "step_id": format!("s{index}"),
            "step_index": index,
            "checkpoint": format!("s{index}"),
            "status": outcome.status.as_str(),
            "message": outcome.message.as_deref().map(|text| truncate(text, 2048)),
            "before": before_key,
            "after": after_key,
            "evidence": evidence_ids,
            "elapsed_us": outcome.duration_ms * 1000,
            "duration_ms": outcome.duration_ms,
            "missing_reason": if frame_gaps.is_empty() { Value::Null } else { json!("one or more frames were unavailable") },
        });
        let mut gaps = frame_gaps;
        gaps.extend(state.gaps.clone());
        if !gaps.is_empty()
            && let Some(map) = event.as_object().cloned()
        {
            let mut event = Value::Object(map);
            event["gaps"] = json!(gaps);
            self.insert_event(&mut state, event);
            return;
        }
        self.insert_event(&mut state, event);
        let _ = sandbox;
    }

    fn insert_event(&self, state: &mut RecorderState, event: Value) {
        let bytes = serde_json::to_vec(&event)
            .map(|value| value.len())
            .unwrap_or(0);
        Self::ensure_capacity(
            state,
            bytes,
            self.options.max_bytes,
            self.options.max_events,
        );
        if bytes > self.options.max_bytes || state.bytes + bytes > self.options.max_bytes {
            state.dropped_events += 1;
            let seq = event.get("seq").and_then(Value::as_u64).unwrap_or(0);
            state.dropped_gaps.push(json!({
                "kind": "event_dropped_over_budget",
                "seq": seq,
                "bytes": bytes,
            }));
            return;
        }
        state.bytes += bytes;
        state.events.push(event);
    }

    /// Attach failure context (source location/gaps/relations) to the last
    /// event for this step while preserving the configured budget.
    pub fn attach_failure_context(&self, index: usize, context: &Value) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.status != RecorderStatus::Active {
            return;
        }
        let Some(event) =
            state.events.iter_mut().rev().find(|event| {
                event.get("step_index").and_then(Value::as_u64) == Some(index as u64)
            })
        else {
            return;
        };
        event["context"] = context.clone();
        if let Some(evidence_id) = event
            .get("evidence")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(Value::as_str)
            .map(str::to_string)
            && let Some(evidence) = state.evidence.get_mut(&evidence_id)
        {
            evidence["source_location"] = context
                .get("source_location")
                .cloned()
                .unwrap_or(Value::Null);
            evidence["event_gaps"] = context.get("event_gaps").cloned().unwrap_or(json!([]));
            evidence["relation_hints"] = context.get("relations").cloned().unwrap_or(json!({}));
        }
        if let Some(map) = context.as_object()
            && let Some(gaps) = map.get("event_gaps").and_then(Value::as_array)
        {
            for gap in gaps {
                if gap.get("kind").and_then(Value::as_str) == Some("source_location_unverified")
                    && !state.gaps.iter().any(|existing| existing == gap)
                {
                    state.gaps.push(gap.clone());
                }
            }
        }
    }

    pub fn attach_trials(&self, trials: Value) -> Result<(), String> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.status != RecorderStatus::Active {
            return Err("recording is not active".to_string());
        }
        let bytes = serde_json::to_vec(&trials)
            .map(|value| value.len())
            .map_err(|error| format!("cannot encode trials metadata: {error}"))?;
        if bytes > self.options.max_bytes / 2 {
            return Err(format!(
                "trials metadata is {bytes} bytes, exceeding half of the recording budget"
            ));
        }
        state.trials = Some(trials);
        Ok(())
    }

    pub fn add_asset(&self, name: &str, bytes: Vec<u8>) -> Result<(), String> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.status != RecorderStatus::Active {
            return Err("recording is not active".to_string());
        }
        if bytes.len() > MAX_MEDIA_BYTES {
            return Err(format!(
                "asset {name} exceeds the {MAX_MEDIA_BYTES} byte limit"
            ));
        }
        let safe: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let path = if safe.ends_with(".png") {
            format!("assets/{safe}")
        } else {
            format!("assets/{safe}.png")
        };
        state.assets.insert(path, bytes);
        Ok(())
    }

    pub fn add_gap(&self, gap: Value) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.status == RecorderStatus::Active {
            state.gaps.push(gap);
        }
    }

    /// Finalize the recording into a private trace archive. Repeated stop
    /// returns the same package summary.
    pub fn stop(&self, stopped_at: String) -> Result<Value, String> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match state.status {
            RecorderStatus::Stopped => {
                if let Some(package) = state.package.clone() {
                    return Ok(package);
                }
            }
            RecorderStatus::Revoked => {
                return Err(format!(
                    "recording was revoked{}; no package can be published",
                    state
                        .revoked_reason
                        .as_ref()
                        .map(|reason| format!(": {reason}"))
                        .unwrap_or_default()
                ));
            }
            RecorderStatus::Active => {}
        }
        let mut gaps = state.gaps.clone();
        gaps.extend(state.dropped_gaps.clone());
        if state.dropped_events > 0 {
            gaps.push(json!({
                "kind": "dropped_events",
                "count": state.dropped_events,
                "note": "failed assertions and step boundaries were preferred",
            }));
        }
        if !self.options.include_text_frames {
            gaps.push(json!({
                "kind": "text_frames_excluded",
                "reason": "the reviewed plan did not authorize text frames",
            }));
        }
        let partial = !gaps.is_empty();
        let manifest_base = json!({
            "run_id": self.run_id,
            "producer": {
                "name": "nvim-pilot",
                "version": env!("CARGO_PKG_VERSION"),
            },
            "created_at": self.created_at,
            "stopped_at": stopped_at,
            "environment": {
                "os": std::env::consts::OS,
                "arch": std::env::consts::ARCH,
                "backend": self.backend,
                "rows": self.rows,
                "cols": self.cols,
            },
            "time": {
                "clock": "monotonic",
                "note": "t_us is a monotonic step-relative clock; media timestamps are not inferred",
            },
            "authorization": {
                "recording_id": self.id,
                "experiment_id": self.experiment_id,
                "confirmed": true,
                "scope": {
                    "text_frames": self.options.include_text_frames,
                    "media": self.options.include_media,
                    "max_bytes": self.options.max_bytes,
                    "max_events": self.options.max_events,
                },
            },
            "redaction": {
                "variables": "excluded",
                "host_paths": "sanitized",
                "policy": "only authorized step metadata, assertions and approved media are stored",
            },
            "trials_included": state.trials.is_some(),
            "events_total": state.events.len(),
            "frames_total": state.frames.len(),
        });
        let (zip, manifest) = build_archive_bytes(
            &manifest_base,
            &state.events,
            &state.frames,
            &state.evidence,
            state.trials.as_ref(),
            &state.assets,
            None,
            partial,
            &gaps,
        )?;
        // Verify the archive before publishing it to the private directory.
        let validated = load_archive_bytes(&zip)
            .map_err(|error| format!("built trace archive did not validate: {}", error.message))?;
        let package_id = format!("pkg-{}", random_hex(8));
        let directory = private_trace_directory()?;
        let path = directory.join(format!("{}-{}.trace.zip", package_id, random_hex(4)));
        write_new_output(&path, &zip).map_err(|error| error.message)?;
        let sha = sha256_hex(&zip);
        let package = json!({
            "recording_id": self.id,
            "package_id": package_id,
            "package_path": path.display().to_string(),
            "sha256": sha,
            "bytes": zip.len(),
            "complete": !validated.partial,
            "partial": validated.partial,
            "integrity": {
                "valid": true,
                "events": validated.events.len(),
                "frames": validated.frames.len(),
                "evidence": validated.evidence.len(),
                "assets": validated.assets.len(),
                "has_trials": validated.trials.is_some(),
                "has_media": validated.media.is_some(),
                "gaps": validated.gaps,
            },
            "gaps": validated.gaps,
            "schema_version": manifest.get("schema_version").cloned().unwrap_or(Value::Null),
            "manifest_sha256": sha256_hex(serde_json::to_string(&manifest).unwrap_or_default().as_bytes()),
            "exportable_offline": true,
        });
        state.status = RecorderStatus::Stopped;
        state.stopped_at = Some(stopped_at);
        state.gaps = gaps;
        state.package = Some(package.clone());
        Ok(package)
    }

    pub fn revoke(&self, reason: &str) -> Value {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let already = state.status == RecorderStatus::Revoked;
        let published = state.package.clone();
        let discarded_events = state.events.len();
        let discarded_frames = state.frames.len();
        state.events.clear();
        state.frames.clear();
        state.evidence.clear();
        state.assets.clear();
        state.trials = None;
        state.bytes = 0;
        state.gaps.clear();
        state.dropped_gaps.clear();
        state.status = RecorderStatus::Revoked;
        state.revoked_reason = Some(reason.to_string());
        json!({
            "recording_id": self.id,
            "revoked": true,
            "already_revoked": already,
            "reason": reason,
            "discarded_events": discarded_events,
            "discarded_frames": discarded_frames,
            "published_package": published.is_some(),
            "warning": if published.is_some() {
                json!("a previously exported archive copy cannot be withdrawn")
            } else {
                Value::Null
            },
        })
    }

    pub fn package(&self) -> Option<Value> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .package
            .clone()
    }
}

fn private_trace_directory() -> Result<std::path::PathBuf, String> {
    #[cfg(unix)]
    let uid = unsafe { libc::geteuid() };
    #[cfg(not(unix))]
    let uid = 0u32;
    let path = std::env::temp_dir().join(format!("nvim-pilot-traces-{uid}"));
    match std::fs::symlink_metadata(&path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(format!(
                    "trace directory {} is not a regular directory",
                    path.display()
                ));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if meta.uid() != uid {
                    return Err(format!(
                        "trace directory {} is owned by uid {}, expected {uid}",
                        path.display(),
                        meta.uid()
                    ));
                }
                if meta.mode() & 0o077 != 0 {
                    return Err(format!(
                        "trace directory {} must not be accessible by group/other",
                        path.display()
                    ));
                }
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir_all(&path).map_err(|error| {
                format!("cannot create trace directory {}: {error}", path.display())
            })?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).map_err(
                    |error| format!("cannot secure trace directory {}: {error}", path.display()),
                )?;
            }
        }
        Err(error) => {
            return Err(format!(
                "cannot inspect trace directory {}: {error}",
                path.display()
            ));
        }
    }
    Ok(path)
}
