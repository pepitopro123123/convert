//! JavaScript-like JSON value model shared by the TOON encoder and decoder.
//!
//! `JSON.parse` can produce strings containing lone surrogate code units (from
//! `\uD800` escapes). Those strings are kept as UTF-16 code units until the TOON
//! encoder validates them, matching the JavaScript behaviour of the original
//! handler. The encoded/decoded value tree (`Val`) only holds valid Rust strings.

use crate::errors::ConvertError;
use crate::js_json::{array_index, js_number_to_string, js_ordered_entries, json_quote};
use indexmap::IndexMap;

/// A JavaScript string kept as UTF-16 code units.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct JsString {
    pub(super) units: Vec<u16>,
}

impl JsString {
    pub(super) fn from_units(units: Vec<u16>) -> Self {
        Self { units }
    }

    fn as_ascii(&self) -> Option<String> {
        let mut out = String::with_capacity(self.units.len());
        for &unit in &self.units {
            if unit > 0x7F {
                return None;
            }
            out.push(char::from_u32(unit as u32).expect("ascii"));
        }
        Some(out)
    }
}

/// A value as produced by `JSON.parse` (strings are UTF-16 code units).
#[derive(Debug, Clone)]
pub(super) enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(JsString),
    Array(Vec<JsonValue>),
    Object(IndexMap<JsString, JsonValue>),
}

/// A validated JSON value as encoded/decoded by the TOON codec.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Val {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Val>),
    Object(IndexMap<String, Val>),
}

/// A field in a TOON header field list, optionally with nested fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FieldNode {
    pub(super) name: String,
    pub(super) children: Option<Vec<FieldNode>>,
}

/// Errors a `normalizeValue` string can raise (lone surrogate checks).
fn assert_no_lone_surrogate(value: &JsString, context: &str) -> Result<(), ConvertError> {
    let units = &value.units;
    let mut index = 0usize;
    while index < units.len() {
        let code = units[index];
        if !(0xD800..=0xDFFF).contains(&code) {
            index += 1;
            continue;
        }
        if code <= 0xDBFF {
            if let Some(&next) = units.get(index + 1) {
                if (0xDC00..=0xDFFF).contains(&next) {
                    index += 2;
                    continue;
                }
            }
        }
        return Err(ConvertError::type_error(format!(
            "Cannot encode {} containing an unpaired surrogate U+{:04X} at index {}",
            context, code, index
        )));
    }
    Ok(())
}

/// `Object.entries` order for an object parsed by `JSON.parse`.
fn js_ordered_json_entries<'a>(
    map: &'a IndexMap<JsString, JsonValue>,
) -> Vec<(&'a JsString, &'a JsonValue)> {
    let mut indices: Vec<(u64, &'a JsString, &'a JsonValue)> = Vec::new();
    let mut strings: Vec<(&'a JsString, &'a JsonValue)> = Vec::new();
    for (key, value) in map.iter() {
        match key.as_ascii().and_then(|text| array_index(&text)) {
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

/// `normalizeValue(value)` from `@toon-format/toon` (no replacer/raw strings):
/// maps `-0` to `0`, non-finite numbers to `null`, and validates strings/keys.
pub(super) fn normalize_value(value: &JsonValue) -> Result<Val, ConvertError> {
    match value {
        JsonValue::Null => Ok(Val::Null),
        JsonValue::Bool(value) => Ok(Val::Bool(*value)),
        JsonValue::Number(number) => {
            if *number == 0.0 && number.is_sign_negative() {
                Ok(Val::Number(0.0))
            } else if !number.is_finite() {
                Ok(Val::Null)
            } else {
                Ok(Val::Number(*number))
            }
        }
        JsonValue::String(text) => {
            assert_no_lone_surrogate(text, "string value")?;
            Ok(Val::String(
                String::from_utf16(&text.units).expect("validated UTF-16"),
            ))
        }
        JsonValue::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(normalize_value(item)?);
            }
            Ok(Val::Array(out))
        }
        JsonValue::Object(map) => {
            let mut out = IndexMap::new();
            for (key, item) in js_ordered_json_entries(map) {
                assert_no_lone_surrogate(key, "object key")?;
                let key_text = String::from_utf16(&key.units).expect("validated UTF-16");
                let normalized = normalize_value(item)?;
                out.insert(key_text, normalized);
            }
            Ok(Val::Object(out))
        }
    }
}

/// `JSON.stringify(value)` compact form (used for the TOON -> JSON output).
pub(super) fn stringify_value(value: &Val) -> String {
    match value {
        Val::Null => "null".to_string(),
        Val::Bool(true) => "true".to_string(),
        Val::Bool(false) => "false".to_string(),
        Val::Number(number) => {
            if number.is_finite() {
                js_number_to_string(*number)
            } else {
                "null".to_string()
            }
        }
        Val::String(text) => json_quote(text),
        Val::Array(items) => {
            let parts: Vec<String> = items.iter().map(stringify_value).collect();
            format!("[{}]", parts.join(","))
        }
        Val::Object(map) => {
            let parts: Vec<String> = js_ordered_entries(map.iter())
                .into_iter()
                .map(|(key, item)| format!("{}:{}", json_quote(key), stringify_value(item)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}
