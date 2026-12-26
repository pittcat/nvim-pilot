//! Explicit, authorized trace recording attached to one experiment (U7).
//!
//! Recording is off by default. A plan binds the session-owned experiment,
//! policy and byte/event budgets; start requires the reviewed digest and
//! confirmation. Frames are copied at step boundaries only while the recording
//! is active; revoke clears unpublished data immediately.

use std::collections::BTreeMap;
use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use serde_json::{Value, json};

use super::{
    MAX_EVENTS, MAX_MEDIA_BYTES, build_archive_bytes, load_archive_bytes,
    redact::redact_archive_values, validate_webm_container, write_new_output,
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
    media: Option<(String, Vec<u8>)>,
    trials: Option<Value>,
    correlations: Vec<Value>,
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
    execution_counter: AtomicU64,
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
            execution_counter: AtomicU64::new(0),
            state: StdMutex::new(RecorderState {
                status: RecorderStatus::Active,
                events: Vec::new(),
                frames: BTreeMap::new(),
                evidence: BTreeMap::new(),
                assets: BTreeMap::new(),
                media: None,
                trials: None,
                correlations: Vec::new(),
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

    /// Allocate a unique execution identifier for one `run` invocation so
    /// step ids never collide across runs inside the same recording.
    pub fn begin_execution(&self) -> String {
        let next = self.execution_counter.fetch_add(1, Ordering::SeqCst) + 1;
        format!("x{next}")
    }

    pub fn step_id(&self, execution_id: &str, index: usize) -> String {
        format!("{}:{}:s{}", self.id, execution_id, index)
    }

    /// Sequence numbers recorded for one execution, used to link failure
    /// context to the actual authorized recording events.
    pub fn event_seqs_for_execution(&self, execution_id: &str) -> Vec<u64> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state
            .events
            .iter()
            .filter(|event| event.get("execution_id").and_then(Value::as_str) == Some(execution_id))
            .filter_map(|event| event.get("seq").and_then(Value::as_u64))
            .collect()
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
    #[allow(clippy::too_many_arguments)]
    pub fn record_step(
        &self,
        sandbox: &Sandbox,
        step: &Step,
        index: usize,
        execution_id: &str,
        outcome: &StepOutcome,
        before_frame: Option<&Frame>,
        after_frame: Option<&Frame>,
        after_gap: Option<Value>,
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
        let step_id = self.step_id(execution_id, index);
        let mut before_key = Value::Null;
        let mut after_key = Value::Null;
        let mut frame_gaps = Vec::new();
        if let Some(gap) = after_gap {
            frame_gaps.push(gap);
        }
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
                "step_id": step_id.clone(),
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
            "execution_id": execution_id,
            "step_id": step_id,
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
    pub fn attach_failure_context(&self, execution_id: &str, index: usize, context: &Value) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.status != RecorderStatus::Active {
            return;
        }
        let Some(event_index) = state.events.iter().rposition(|event| {
            event.get("execution_id").and_then(Value::as_str) == Some(execution_id)
                && event.get("step_index").and_then(Value::as_u64) == Some(index as u64)
        }) else {
            return;
        };
        let evidence_id = state.events[event_index]
            .get("evidence")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(Value::as_str)
            .map(str::to_string);
        let mut candidate_event = state.events[event_index].clone();
        candidate_event["context"] = context.clone();
        let mut candidate_evidence = evidence_id
            .as_ref()
            .and_then(|id| state.evidence.get(id).cloned());
        if let (Some(evidence), Some(id)) = (candidate_evidence.as_mut(), evidence_id.as_ref()) {
            let _ = id;
            evidence["source_location"] = context
                .get("source_location")
                .cloned()
                .unwrap_or(Value::Null);
            evidence["event_gaps"] = context.get("event_gaps").cloned().unwrap_or(json!([]));
            evidence["relation_hints"] = context.get("relations").cloned().unwrap_or(json!({}));
        }
        let old_bytes = serde_json::to_vec(&state.events[event_index])
            .map(|value| value.len())
            .unwrap_or(0)
            + evidence_id
                .as_ref()
                .and_then(|id| state.evidence.get(id))
                .and_then(|value| serde_json::to_vec(value).ok())
                .map(|value| value.len())
                .unwrap_or(0);
        let new_bytes = serde_json::to_vec(&candidate_event)
            .map(|value| value.len())
            .unwrap_or(0)
            + candidate_evidence
                .as_ref()
                .and_then(|value| serde_json::to_vec(value).ok())
                .map(|value| value.len())
                .unwrap_or(0);
        let delta = new_bytes.saturating_sub(old_bytes);
        if state.bytes + delta > self.options.max_bytes {
            state.dropped_gaps.push(json!({
                "kind": "failure_context_over_budget",
                "step_index": index,
                "bytes": delta,
            }));
            return;
        }
        state.bytes += delta;
        state.events[event_index] = candidate_event;
        if let (Some(id), Some(evidence)) = (evidence_id, candidate_evidence) {
            state.evidence.insert(id, evidence);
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
        let previous = state
            .trials
            .as_ref()
            .and_then(|value| serde_json::to_vec(value).ok())
            .map(|value| value.len())
            .unwrap_or(0);
        if state.bytes.saturating_sub(previous) + bytes > self.options.max_bytes {
            return Err(format!(
                "trials metadata is {bytes} bytes and would exceed the recording budget"
            ));
        }
        // Validate that reduction step mappings refer to steps recorded in
        // this recording; unknown ids are rejected instead of linked loosely.
        let mut known: Vec<String> = Vec::new();
        for event in &state.events {
            for key in ["checkpoint", "step_id"] {
                if let Some(value) = event.get(key).and_then(Value::as_str) {
                    known.push(value.to_string());
                    if let Some(suffix) = value.rsplit(':').next() {
                        known.push(suffix.to_string());
                    }
                }
            }
        }
        if let Some(steps) = trials.get("steps").and_then(Value::as_array) {
            for entry in steps {
                for key in ["id", "original_step_id", "mapped_from", "mapped_to"] {
                    if let Some(value) = entry.get(key).and_then(Value::as_str)
                        && !known.iter().any(|candidate| candidate == value)
                    {
                        return Err(format!(
                            "trials metadata references unknown step {value:?} ({key})"
                        ));
                    }
                }
            }
        }
        state.bytes = state.bytes.saturating_sub(previous) + bytes;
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
        let previous = state.assets.get(&path).map(Vec::len).unwrap_or(0);
        if state.bytes.saturating_sub(previous) + bytes.len() > self.options.max_bytes {
            return Err(format!(
                "asset {name} would exceed the recording byte budget"
            ));
        }
        state.bytes = state.bytes.saturating_sub(previous) + bytes.len();
        state.assets.insert(path, bytes);
        Ok(())
    }

    /// Attach a validated WebM recording as the trace media attachment.
    pub fn add_media(&self, name: &str, bytes: Vec<u8>) -> Result<(), String> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.status != RecorderStatus::Active {
            return Err("recording is not active".to_string());
        }
        if name != "recording.webm" {
            return Err(format!("unsupported trace media name {name:?}"));
        }
        if bytes.len() > MAX_MEDIA_BYTES {
            return Err(format!(
                "media {name} exceeds the {MAX_MEDIA_BYTES} byte limit"
            ));
        }
        validate_webm_container(&bytes)
            .map_err(|reason| format!("media {name} is not valid WebM: {reason}"))?;
        let previous = state
            .media
            .as_ref()
            .map(|(_, data)| data.len())
            .unwrap_or(0);
        if state.bytes.saturating_sub(previous) + bytes.len() > self.options.max_bytes {
            return Err(format!(
                "media {name} would exceed the recording byte budget"
            ));
        }
        state.bytes = state.bytes.saturating_sub(previous) + bytes.len();
        state.media = Some((name.to_string(), bytes));
        Ok(())
    }

    /// Current recorded event sequence number.
    pub fn event_seq(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .seq
    }

    /// Record a versioned correlation operation, projecting only explicitly
    /// allowed fields (KTD6) and rejecting cross-experiment or forged
    /// references. Missing frames or events become explicit gaps.
    pub fn record_correlation(&self, raw: Value) -> Result<Value, String> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.status != RecorderStatus::Active {
            return Err("recording is not active".to_string());
        }
        let entry = raw
            .as_object()
            .ok_or_else(|| "correlation record must be an object".to_string())?;
        let record_id = match entry.get("record_id").and_then(Value::as_str) {
            Some(value) if !value.is_empty() && value.len() <= 128 => value.to_string(),
            Some(_) => return Err("correlation record_id is invalid".to_string()),
            None => format!("corr-{}", random_hex(6)),
        };
        if state
            .correlations
            .iter()
            .any(|item| item.get("record_id").and_then(Value::as_str) == Some(record_id.as_str()))
        {
            return Err(format!("duplicate correlation record_id {record_id}"));
        }
        let kind = entry
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("managed_iteration");
        if kind.is_empty() || kind.len() > 64 {
            return Err("correlation kind is invalid".to_string());
        }
        let experiment_id = entry
            .get("experiment_id")
            .and_then(Value::as_str)
            .unwrap_or(self.experiment_id.as_str());
        if experiment_id != self.experiment_id {
            return Err("correlation record references another experiment".to_string());
        }
        let string_field = |name: &str, max: usize| -> Result<Option<String>, String> {
            match entry.get(name) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(text)) if text.len() <= max => {
                    Ok(Some(super::redact::sanitize_text(text)))
                }
                Some(_) => Err(format!("correlation field {name} is invalid")),
            }
        };
        let number_field = |name: &str| -> Result<Option<u64>, String> {
            match entry.get(name) {
                None | Some(Value::Null) => Ok(None),
                Some(value) => value.as_u64().map(Some).ok_or_else(|| {
                    format!("correlation field {name} must be a non-negative integer")
                }),
            }
        };
        let bool_field = |name: &str| -> Result<Option<bool>, String> {
            match entry.get(name) {
                None | Some(Value::Null) => Ok(None),
                Some(value) => value
                    .as_bool()
                    .map(Some)
                    .ok_or_else(|| format!("correlation field {name} must be a boolean")),
            }
        };
        let seq_field = |name: &str| -> Result<Option<Value>, String> {
            match entry.get(name) {
                None | Some(Value::Null) => Ok(None),
                Some(value) => {
                    let object = value
                        .as_object()
                        .ok_or_else(|| format!("correlation field {name} must be an object"))?;
                    let start = object
                        .get("start")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| format!("correlation field {name}.start is required"))?;
                    let end = object
                        .get("end")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| format!("correlation field {name}.end is required"))?;
                    if start > end {
                        return Err(format!("correlation field {name} start exceeds end"));
                    }
                    Ok(Some(json!({"start": start, "end": end})))
                }
            }
        };
        let mut record = serde_json::Map::new();
        record.insert("record_id".to_string(), json!(record_id));
        record.insert("kind".to_string(), json!(kind));
        record.insert("experiment_id".to_string(), json!(experiment_id));
        for (name, max) in [
            ("target", 255usize),
            ("request_id", 256),
            ("batch_digest", 128),
            ("revision", 256),
            ("previous_revision", 256),
            ("frame_id", 512),
            ("verdict", 16),
            ("reason", 512),
        ] {
            if let Some(value) = string_field(name, max)? {
                if name == "verdict" && !matches!(value.as_str(), "passed" | "failed") {
                    return Err("correlation verdict must be passed or failed".to_string());
                }
                record.insert(name.to_string(), json!(value));
            }
        }
        for name in [
            "base_run_id",
            "run_id",
            "generation",
            "previous_generation",
            "active_resources_after",
        ] {
            if let Some(value) = number_field(name)? {
                record.insert(name.to_string(), json!(value));
            }
        }
        if let Some(value) = entry.get("resource_delta").and_then(Value::as_i64) {
            record.insert("resource_delta".to_string(), json!(value));
        }
        for name in [
            "probe_available",
            "probe_marker_matched",
            "visible_marker_matched",
            "old_generation_active",
        ] {
            if let Some(value) = bool_field(name)? {
                record.insert(name.to_string(), json!(value));
            }
        }
        if let Some(reasons) = entry.get("reasons").and_then(Value::as_array) {
            if reasons.len() > 32 {
                return Err("correlation reasons list is too long".to_string());
            }
            let mut values = Vec::new();
            for item in reasons {
                let text = item
                    .as_str()
                    .ok_or_else(|| "correlation reasons must be strings".to_string())?;
                if text.len() > 256 {
                    return Err("correlation reason is too long".to_string());
                }
                values.push(json!(super::redact::sanitize_text(text)));
            }
            record.insert("reasons".to_string(), Value::Array(values));
        }
        for name in ["event_seq", "trace_event_seq", "cockpit_event_seq"] {
            if let Some(value) = seq_field(name)? {
                record.insert(name.to_string(), value);
            }
        }
        let mut gaps: Vec<Value> = Vec::new();
        if let Some(raw_gaps) = entry.get("gaps").and_then(Value::as_array) {
            if raw_gaps.len() > 16 {
                return Err("correlation gaps list is too long".to_string());
            }
            for gap in raw_gaps {
                let object = gap
                    .as_object()
                    .ok_or_else(|| "correlation gaps must be objects".to_string())?;
                let kind = object
                    .get("kind")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty() && value.len() <= 64)
                    .ok_or_else(|| "correlation gap lacks kind".to_string())?;
                let mut projected = serde_json::Map::new();
                projected.insert("kind".to_string(), json!(kind));
                if let Some(reason) = object.get("reason").and_then(Value::as_str) {
                    projected.insert(
                        "reason".to_string(),
                        json!(super::redact::sanitize_text(
                            &reason.chars().take(512).collect::<String>()
                        )),
                    );
                }
                if let Some(frame_id) = object.get("frame_id").and_then(Value::as_str) {
                    projected.insert("frame_id".to_string(), json!(frame_id));
                }
                gaps.push(Value::Object(projected));
            }
        }
        let mut frame_linked = false;
        if let Some(frame_id) = record
            .get("frame_id")
            .and_then(Value::as_str)
            .map(str::to_string)
        {
            match state.frames.get(&frame_id) {
                Some(frame) => {
                    let frame_experiment = frame
                        .get("experiment_id")
                        .and_then(Value::as_str)
                        .unwrap_or(self.experiment_id.as_str());
                    if frame_experiment != self.experiment_id {
                        return Err(
                            "correlation references a frame from another experiment".to_string()
                        );
                    }
                    frame_linked = true;
                }
                None => {
                    gaps.push(json!({
                        "kind": "correlation_frame_gap",
                        "frame_id": frame_id,
                        "reason": "frame is not retained in this recording (frozen, evicted or not captured)",
                    }));
                }
            }
        }
        let mut traced_event_linked = false;
        if let Some(sequence) = record
            .get("trace_event_seq")
            .or_else(|| record.get("event_seq"))
        {
            let start = sequence.get("start").and_then(Value::as_u64).unwrap_or(0);
            let end = sequence.get("end").and_then(Value::as_u64).unwrap_or(0);
            traced_event_linked = state.events.iter().any(|event| {
                event
                    .get("seq")
                    .and_then(Value::as_u64)
                    .is_some_and(|seq| seq >= start && seq <= end)
            });
            if !traced_event_linked {
                gaps.push(json!({
                    "kind": "correlation_event_gap",
                    "start": start,
                    "end": end,
                    "reason": "no recorded event falls inside the declared event seq range",
                }));
            }
        }
        if !frame_linked && !traced_event_linked {
            gaps.push(json!({
                "kind": "correlation_unlinked",
                "reason": "no explicit archived frame or event could be linked; see gaps",
            }));
        }
        record.insert("frame_linked".to_string(), json!(frame_linked));
        if !gaps.is_empty() {
            record.insert("gaps".to_string(), Value::Array(gaps));
        }
        let value = Value::Object(record);
        let bytes = serde_json::to_vec(&value)
            .map(|data| data.len())
            .unwrap_or(0);
        if state.bytes + bytes > self.options.max_bytes {
            state.dropped_gaps.push(json!({
                "kind": "correlation_budget_exceeded",
                "record_id": record_id,
                "bytes": bytes,
            }));
            return Err("correlation record would exceed the recording byte budget".to_string());
        }
        state.bytes += bytes;
        state.correlations.push(value.clone());
        Ok(value)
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
    pub fn stop(&self, stopped_at: String, now_ms: u64) -> Result<Value, String> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.status == RecorderStatus::Active && now_ms >= self.expires_at_ms {
            state.status = RecorderStatus::Revoked;
            state.revoked_reason = Some("recording expired".to_string());
            state.events.clear();
            state.frames.clear();
            state.evidence.clear();
            state.assets.clear();
            state.media = None;
            state.trials = None;
            state.bytes = 0;
        }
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
        // Unified redaction entry point: no variable value or host path may
        // reach any archive entry.
        let mut combined: Vec<Value> = Vec::new();
        combined.extend(state.events.iter().cloned());
        combined.extend(state.evidence.values().cloned());
        if let Some(trials) = state.trials.clone() {
            combined.push(trials);
        }
        let correlations_count = state.correlations.len();
        combined.extend(state.correlations.iter().cloned());
        combined.extend(gaps.iter().cloned());
        redact_archive_values(&mut combined);
        let mut cursor = 0usize;
        let events_len = state.events.len();
        let redacted_events: Vec<Value> = combined[cursor..cursor + events_len].to_vec();
        cursor += events_len;
        let evidence_len = state.evidence.len();
        let redacted_evidence_values: Vec<Value> = combined[cursor..cursor + evidence_len].to_vec();
        cursor += evidence_len;
        let redacted_trials = if state.trials.is_some() {
            let value = combined[cursor].clone();
            cursor += 1;
            Some(value)
        } else {
            None
        };
        let redacted_correlations: Vec<Value> =
            combined[cursor..cursor + correlations_count].to_vec();
        cursor += correlations_count;
        let redacted_gaps: Vec<Value> = combined[cursor..].to_vec();
        let correlation_document = if redacted_correlations.is_empty() {
            None
        } else {
            Some(json!({
                "schema_version": super::CORRELATION_SCHEMA_VERSION,
                "records": redacted_correlations,
            }))
        };
        let redacted_evidence: BTreeMap<String, Value> = state
            .evidence
            .keys()
            .cloned()
            .zip(redacted_evidence_values)
            .collect();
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
            "correlations_recorded": correlations_count,
            "correlation_schema_version": super::CORRELATION_SCHEMA_VERSION,
            "events_total": state.events.len(),
            "frames_total": state.frames.len(),
        });
        let (zip, manifest) = build_archive_bytes(
            &manifest_base,
            &redacted_events,
            &state.frames,
            &redacted_evidence,
            redacted_trials.as_ref(),
            correlation_document.as_ref(),
            &state.assets,
            state.media.as_ref(),
            partial,
            &redacted_gaps,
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
                "correlations": validated
                    .correlations
                    .as_ref()
                    .and_then(|doc| doc.get("records").and_then(Value::as_array))
                    .map(Vec::len)
                    .unwrap_or(0),
                "gaps": validated.gaps,
            },
            "gaps": validated.gaps,
            "schema_version": manifest.get("schema_version").cloned().unwrap_or(Value::Null),
            "manifest_sha256": sha256_hex(serde_json::to_string(&manifest).unwrap_or_default().as_bytes()),
            "exportable_offline": true,
        });
        state.status = RecorderStatus::Stopped;
        state.stopped_at = Some(stopped_at);
        state.gaps = redacted_gaps;
        state.events = redacted_events;
        state.evidence = redacted_evidence;
        state.trials = redacted_trials;
        state.correlations = redacted_correlations;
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
        state.media = None;
        state.trials = None;
        state.correlations.clear();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn recorder() -> TraceRecorder {
        TraceRecorder::new(
            "trace-test".to_string(),
            "session-test".to_string(),
            "exp-test".to_string(),
            "temporary".to_string(),
            24,
            80,
            TraceOptions::from_request(Some(true), Some(false), Some(60_000), None, None),
            "2026-01-01T00:00:00.000Z".to_string(),
            0,
        )
    }

    fn insert_frame(recorder: &TraceRecorder, id: &str, experiment: &str) {
        let mut state = recorder.state.lock().unwrap();
        state.frames.insert(
            id.to_string(),
            json!({
                "id": id,
                "experiment_id": experiment,
                "run_id": recorder.run_id,
                "width": 8,
                "height": 1,
                "lines": ["safe"],
            }),
        );
    }

    #[test]
    fn correlation_projects_only_allowed_fields_and_rejects_cross_experiment() {
        let recorder = recorder();
        insert_frame(&recorder, "frame-1", "exp-test");
        recorder.state.lock().unwrap().events.push(json!({
            "seq": 1,
            "kind": "screen",
            "status": "ok",
        }));
        let recorded = recorder
            .record_correlation(json!({
                "experiment_id": "exp-test",
                "target": "/Users/alice/secret-project",
                "request_id": "req-1",
                "verdict": "failed",
                "reason": "recovered_old_revision",
                "reasons": ["recovered_old_revision", "ui_assertion_failed"],
                "batch_digest": "a".repeat(64),
                "run_id": 4,
                "generation": 2,
                "revision": "rev-2",
                "frame_id": "frame-1",
                "trace_event_seq": {"start": 1, "end": 1},
                "cockpit_event_seq": {"start": 2, "end": 5},
                "probe_available": true,
                "probe_marker_matched": false,
                "visible_marker_matched": true,
                "resource_delta": 0,
                "old_generation_active": false,
                "active_resources_after": 3,
                "raw_config": "SENTINEL-RAW-CONFIG",
                "typed_text": "SENTINEL-TYPED-TEXT",
                "environment": {"token": "SENTINEL-ENV"},
                "snapshot": {"secret": "SENTINEL-SNAPSHOT"},
            }))
            .expect("record correlation");
        let encoded = recorded.to_string();
        for forbidden in [
            "SENTINEL-RAW-CONFIG",
            "SENTINEL-TYPED-TEXT",
            "SENTINEL-ENV",
            "SENTINEL-SNAPSHOT",
            "/Users/alice",
        ] {
            assert!(
                !encoded.contains(forbidden),
                "{forbidden} leaked: {encoded}"
            );
        }
        assert_eq!(recorded["frame_linked"], json!(true));
        assert_eq!(recorded["verdict"], json!("failed"));
        assert_eq!(recorded["verdict"], recorded["verdict"]);
        assert!(recorded.get("gaps").is_none(), "{recorded}");
        assert_eq!(recorder.state.lock().unwrap().correlations.len(), 1);

        let error = recorder
            .record_correlation(json!({
                "experiment_id": "other-exp",
                "target": "demo",
                "frame_id": "frame-1",
            }))
            .expect_err("cross-experiment correlation must fail");
        assert!(error.contains("another experiment"), "{error}");

        insert_frame(&recorder, "frame-other", "other-exp");
        let error = recorder
            .record_correlation(json!({
                "experiment_id": "exp-test",
                "target": "demo",
                "frame_id": "frame-other",
            }))
            .expect_err("cross-experiment frame reference must fail");
        assert!(error.contains("another experiment"), "{error}");
    }

    #[test]
    fn correlation_records_missing_frame_and_unlinked_gaps() {
        let recorder = recorder();
        let missing = recorder
            .record_correlation(json!({
                "experiment_id": "exp-test",
                "target": "demo",
                "request_id": "req-missing",
                "verdict": "failed",
                "frame_id": "frozen-frame",
            }))
            .expect("missing frame is recorded as a gap");
        assert_eq!(missing["frame_linked"], json!(false));
        assert!(
            missing["gaps"]
                .as_array()
                .unwrap()
                .iter()
                .any(|gap| gap["kind"] == "correlation_frame_gap"),
            "{missing}"
        );
        assert!(
            missing["gaps"]
                .as_array()
                .unwrap()
                .iter()
                .any(|gap| gap["kind"] == "correlation_unlinked"),
            "{missing}"
        );
        let unlinked = recorder
            .record_correlation(json!({
                "experiment_id": "exp-test",
                "target": "demo",
                "request_id": "req-unlinked",
                "verdict": "passed",
            }))
            .expect("unlinked record is recorded with a gap");
        assert!(
            unlinked["gaps"]
                .as_array()
                .unwrap()
                .iter()
                .any(|gap| gap["kind"] == "correlation_unlinked"),
            "{unlinked}"
        );
    }

    #[test]
    fn correlation_respects_stop_and_archive_redaction() {
        let recorder = recorder();
        insert_frame(&recorder, "frame-1", "exp-test");
        recorder
            .record_correlation(json!({
                "experiment_id": "exp-test",
                "target": "demo",
                "request_id": "req-1",
                "verdict": "passed",
                "reason": "ok",
                "frame_id": "frame-1",
            }))
            .expect("record");
        let package = recorder
            .stop("2026-01-01T00:00:01.000Z".to_string(), 1)
            .expect("stop");
        assert_eq!(package["integrity"]["valid"], json!(true));
        assert_eq!(package["integrity"]["correlations"], json!(1));
        let path = package["package_path"].as_str().unwrap().to_string();
        let archive = super::super::load_archive(&std::path::PathBuf::from(&path))
            .expect("archive validates with correlation");
        assert_eq!(
            archive.correlations.as_ref().unwrap()["schema_version"],
            "nvim-pilot-correlation/v1"
        );
        let _ = std::fs::remove_file(&path);
        // After stop, further correlations cannot change the published archive.
        assert!(
            recorder
                .record_correlation(json!({"experiment_id": "exp-test"}))
                .is_err()
        );
    }
}
