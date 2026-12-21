//! JavaScript JSON helpers shared by handlers that mirror `JSON.stringify` / `JSON.parse`
//! object property behaviour.

use serde_json::Value;

/// JSON string literal as produced by `JSON.stringify(text)`.
pub(crate) fn json_quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Whether `key` is a JS array-index property key (canonical numeric string in `0..=2^32-2`).
pub(crate) fn array_index(key: &str) -> Option<u64> {
    let bytes = key.as_bytes();
    if bytes.is_empty() || bytes.len() > 10 {
        return None;
    }
    if bytes[0] == b'0' {
        return (bytes.len() == 1).then_some(0);
    }
    if !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let value: u64 = key.parse().ok()?;
    (value <= 4_294_967_294).then_some(value)
}

/// `Object.keys(obj)` order: array-index keys ascending, then insertion order.
pub(crate) fn js_ordered_entries<'a, V>(
    entries: impl Iterator<Item = (&'a String, &'a V)>,
) -> Vec<(&'a String, &'a V)> {
    let mut indices: Vec<(u64, &'a String, &'a V)> = Vec::new();
    let mut strings: Vec<(&'a String, &'a V)> = Vec::new();
    for (key, value) in entries {
        match array_index(key) {
            Some(index) => indices.push((index, key, value)),
            None => strings.push((key, value)),
        }
    }
    indices.sort_by_key(|(index, _, _)| *index);
    indices
        .into_iter()
        .map(|(_, key, value)| (key, value))
        .chain(strings)
        .collect()
}

/// ECMAScript `Number::toString(10)` for an `f64` (used by `JSON.stringify` for numbers).
pub(crate) fn js_number_to_string(value: f64) -> String {
    if value == 0.0 {
        return "0".to_string();
    }
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    let negative = value < 0.0;
    let abs = value.abs();
    // Rust's LowerExp yields the shortest round-tripping decimal digits: "d.dddde±x" / "de±x".
    let scientific = format!("{abs:e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let k = digits.len() as i32;
    let n = exponent + 1;
    let mut out = String::new();
    if k <= n && n <= 21 {
        out.push_str(digits);
        for _ in 0..(n - k) {
            out.push('0');
        }
    } else if 0 < n && n <= 21 {
        out.push_str(&digits[..n as usize]);
        out.push('.');
        out.push_str(&digits[n as usize..]);
    } else if -6 < n && n <= 0 {
        out.push_str("0.");
        for _ in 0..(-n) {
            out.push('0');
        }
        out.push_str(digits);
    } else if k == 1 {
        out.push_str(digits);
        out.push('e');
        out.push(if n - 1 >= 0 { '+' } else { '-' });
        out.push_str(&(n - 1).abs().to_string());
    } else {
        out.push_str(&digits[..1]);
        out.push('.');
        out.push_str(&digits[1..]);
        out.push('e');
        out.push(if n - 1 >= 0 { '+' } else { '-' });
        out.push_str(&(n - 1).abs().to_string());
    }
    if negative { format!("-{out}") } else { out }
}

/// `JSON.stringify(value)` compact form for a JSON value parsed by `JSON.parse`.
pub(crate) fn js_stringify_compact(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(true) => "true".to_string(),
        Value::Bool(false) => "false".to_string(),
        Value::Number(number) => js_number_to_string(number.as_f64().unwrap_or(f64::NAN)),
        Value::String(text) => json_quote(text),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(js_stringify_compact).collect();
            format!("[{}]", parts.join(","))
        }
        Value::Object(map) => {
            let parts: Vec<String> = js_ordered_entries(map.iter())
                .into_iter()
                .map(|(key, value)| format!("{}:{}", json_quote(key), js_stringify_compact(value)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}
