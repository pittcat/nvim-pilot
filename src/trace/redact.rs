//! Unified redaction for exported trace archives (P0-01, R5/R6).
//!
//! The reviewed recording plan promises that no variable values or host
//! paths are stored. Every event, assertion, exception and reduction
//! metadata value passes through these helpers before archive construction:
//! raw `actual` values are replaced with a non-reversible summary, absolute
//! host paths are sanitized, and assertion messages are scrubbed of the
//! redacted actual value.

use serde_json::{Value, json};

use crate::evidence::sha256_hex;

fn is_path_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(byte, b'.' | b'_' | b'-' | b'~' | b'@' | b'%' | b'+' | b'/')
}

fn is_boundary(prev: Option<u8>) -> bool {
    match prev {
        None => true,
        Some(byte) => {
            byte.is_ascii_whitespace()
                || matches!(
                    byte,
                    b'"' | b'\'' | b'(' | b'[' | b'{' | b':' | b'=' | b',' | b';' | b'<'
                )
        }
    }
}

/// Replace absolute host paths (POSIX or Windows) with `<host-path>` while
/// leaving relative paths and ordinary prose intact.
pub fn sanitize_text(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        let prev = if index == 0 {
            None
        } else {
            Some(bytes[index - 1])
        };
        // Windows drive path: C:\... or C:/...
        if byte.is_ascii_alphabetic()
            && index + 2 < bytes.len()
            && bytes[index + 1] == b':'
            && matches!(bytes[index + 2], b'\\' | b'/')
            && is_boundary(prev)
        {
            let mut end = index + 3;
            while end < bytes.len() && (is_path_char(bytes[end]) || bytes[end] == b'\\') {
                end += 1;
            }
            out.push_str("<host-path>");
            index = end;
            continue;
        }
        if byte == b'/' && is_boundary(prev) {
            let mut end = index + 1;
            while end < bytes.len() && is_path_char(bytes[end]) {
                end += 1;
            }
            let candidate = &text[index..end];
            let segments = candidate
                .split('/')
                .filter(|segment| !segment.is_empty() && *segment != ".")
                .count();
            let has_real_segment = candidate
                .split('/')
                .any(|segment| !segment.is_empty() && segment != ".");
            if has_real_segment && (segments >= 2 || candidate.len() > 1 && candidate.contains('.'))
            {
                out.push_str("<host-path>");
                index = end;
                continue;
            }
        }
        let ch = text[index..].chars().next().unwrap();
        out.push(ch);
        index += ch.len_utf8();
    }
    out
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Replace a raw actual value with a non-reversible summary. The value
/// itself (which may be a Lua variable or host path) is never exported.
pub fn redact_actual(value: &Value) -> Value {
    if value.is_null() {
        return Value::Null;
    }
    let encoded = serde_json::to_vec(value).unwrap_or_default();
    let digest = sha256_hex(&encoded);
    json!({
        "redacted": true,
        "type": type_name(value),
        "bytes": encoded.len(),
        "sha256_prefix": digest.chars().take(12).collect::<String>(),
    })
}

fn collect_actual_strings(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, item) in map {
                if key == "actual" && !item.is_null() {
                    let rendered = match item {
                        Value::String(text) => text.clone(),
                        other => serde_json::to_string(other).unwrap_or_default(),
                    };
                    let trimmed = rendered.trim_matches('"');
                    if trimmed.len() >= 3 && !out.iter().any(|existing| existing == trimmed) {
                        out.push(trimmed.to_string());
                    }
                }
                collect_actual_strings(item, out);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_actual_strings(item, out);
            }
        }
        _ => {}
    }
}

fn scrub_text(text: &str, actual_strings: &[String]) -> String {
    let mut out = text.to_string();
    for raw in actual_strings {
        if raw.is_empty() {
            continue;
        }
        out = out.replace(raw, "<redacted>");
    }
    // Common assertion failure suffix: `actual <value>, expected <value>`.
    out = scrub_actual_clause(&out);
    sanitize_text(&out)
}

/// Scrub the `actual ... expected` clause even when the value is not
/// available as a separate JSON field (for example a preformatted message).
fn scrub_actual_clause(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let Some(start) = rest.find("actual ") else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..start]);
        let after = &rest[start + "actual ".len()..];
        let Some(expected_pos) = after
            .find(", expected ")
            .or_else(|| after.find(" expected "))
        else {
            out.push_str(&rest[start..]);
            break;
        };
        out.push_str("actual <redacted>");
        rest = &after[expected_pos..];
    }
    out
}

fn redact_value_inner(value: &Value, actual_strings: &[String]) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (key, item) in map {
                if key == "actual" {
                    out.insert(key.clone(), redact_actual(item));
                } else if key == "host_path" || key == "host_paths" {
                    out.insert(key.clone(), json!("<host-path>"));
                } else {
                    out.insert(key.clone(), redact_value_inner(item, actual_strings));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| redact_value_inner(item, actual_strings))
                .collect(),
        ),
        Value::String(text) => Value::String(scrub_text(text, actual_strings)),
        other => other.clone(),
    }
}

/// Redact a whole collection of archive JSON values in one pass so that an
/// `actual` value recorded in one evidence entry cannot leak through another
/// entry's message or Lua tail.
pub fn redact_archive_values(values: &mut [Value]) {
    let mut actual_strings = Vec::new();
    for value in values.iter() {
        collect_actual_strings(value, &mut actual_strings);
    }
    for value in values.iter_mut() {
        *value = redact_value_inner(value, &actual_strings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_absolute_paths_but_keeps_relative_ones() {
        assert_eq!(
            sanitize_text("error at /home/alice/plugin/lua/init.lua:3: boom"),
            "error at <host-path>:3: boom"
        );
        assert_eq!(
            sanitize_text(r"failed C:\Users\alice\plugin\init.lua"),
            "failed <host-path>"
        );
        assert_eq!(
            sanitize_text("source work/plugin.lua line 3"),
            "source work/plugin.lua line 3"
        );
        assert_eq!(sanitize_text("result = a / b"), "result = a / b");
    }

    #[test]
    fn redacts_actual_values_and_scrubs_messages() {
        let mut values = vec![json!({
            "message": "eq did not hold: actual SECRET-VALUE, expected ok",
            "actual": "SECRET-VALUE",
            "expected": "ok"
        })];
        redact_archive_values(&mut values);
        let text = values[0].to_string();
        assert!(!text.contains("SECRET-VALUE"), "{text}");
        assert!(values[0]["actual"]["redacted"] == json!(true));
    }
}
