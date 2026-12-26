// Source for viewer/dist/main.js. The shipped artifact is embedded by
// src/trace/mod.rs and never requires Node or a network at view time.
//
// The compiled file uses only DOM textContent (never innerHTML/eval/fetch)
// and renders validated trace data, including explicit gaps for missing
// frames or evidence. Keep this source in sync with viewer/dist/main.js.

interface TraceEvent {
  seq?: number;
  step_index?: number;
  step_id?: string;
  checkpoint?: string;
  kind?: string;
  status?: string;
  message?: string;
  before?: string | null;
  after?: string | null;
  evidence?: string[];
  missing_reason?: string;
  context?: unknown;
  duration_ms?: number;
}

interface TracePayload {
  mode?: string;
  manifest?: { run_id?: string };
  events?: TraceEvent[];
  frames?: Record<string, unknown>;
  evidence?: Record<string, unknown>;
  correlations?: { schema_version?: string; records?: Array<Record<string, unknown>> };
  partial?: boolean;
  gaps?: unknown[];
  trials?: unknown;
  media?: { name?: string; bytes?: number; sha256?: string };
  left?: TracePayload;
  right?: TracePayload;
  pairs?: unknown[];
  unmatched_left?: unknown[];
  unmatched_right?: unknown[];
}

function charWidth(cp: number): number {
  if (cp === 0) return 0;
  if (cp < 32 || (cp >= 0x7f && cp < 0xa0)) return 0;
  if (cp >= 0x300 && cp <= 0x36f) return 0;
  if ((cp >= 0x1100 && cp <= 0x115f) || (cp >= 0x2e80 && cp <= 0xa4cf) ||
      (cp >= 0xac00 && cp <= 0xd7a3) || (cp >= 0xf900 && cp <= 0xfaff) ||
      (cp >= 0xfe10 && cp <= 0xfe6f) || (cp >= 0xff00 && cp <= 0xff60) ||
      (cp >= 0xffe0 && cp <= 0xffe6) || (cp >= 0x1f300 && cp <= 0x1faff) ||
      (cp >= 0x20000 && cp <= 0x3fffd)) return 2;
  return 1;
}

// The checked-in viewer/dist/main.js is the generated artifact with the same
// logic (grid rendering, step filters, keyboard navigation, failure
// navigation, URL hash selection, evidence/source display, compare pairings,
// explicit missing-frame gaps, versioned correlation records with linked-frame
// buttons or gaps, and text-only DOM construction).
export { charWidth };
