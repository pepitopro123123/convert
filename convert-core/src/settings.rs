//! Port of `src/Settings.ts`: shared conversion options, validation and distribution.

use crate::format_handler::{ConvertPathNode, FileFormat};
use indexmap::IndexMap;
use regress::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::OnceLock;

/// `ConvertOptions`: option name → arbitrary JS value (JSON values cover all real uses).
pub type ConvertOptions = IndexMap<String, Value>;

/// `OptionDisplay`: UI metadata shared by every option spec.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct OptionDisplay {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}

/// The `type`-discriminated part of `OptionSpec`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum OptionSpecKind {
    Number {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        integer: Option<bool>,
    },
    Enum {
        values: Vec<String>,
    },
    Boolean,
    String {
        #[serde(default, rename = "maxLength", skip_serializing_if = "Option::is_none")]
        max_length: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pattern: Option<String>,
    },
}

/// `OptionSpec = OptionDisplay & (number | enum | boolean | string)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OptionSpec {
    #[serde(flatten)]
    pub display: OptionDisplay,
    #[serde(flatten)]
    pub kind: OptionSpecKind,
}

/// An entry as stored in `Settings`: a spec plus `content: true` (applied at every step).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SharedSetting {
    #[serde(skip_serializing_if = "is_false")]
    pub content: bool,
    #[serde(flatten)]
    pub spec: OptionSpec,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// An entry of `FormatOptions`: either `true` (use the shared setting of that name) or a spec.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FormatOptionDecl {
    /// `true`: defer to the shared `Settings` entry with the same key.
    Shared(bool),
    /// An inline `OptionSpec`.
    Spec(OptionSpec),
}

/// `FormatOptions = Record<string, OptionSpec | true>`.
pub type FormatOptions = IndexMap<String, FormatOptionDecl>;

fn display(label: &str, unit: Option<&str>, category: &str) -> OptionDisplay {
    OptionDisplay {
        label: Some(label.to_string()),
        unit: unit.map(str::to_string),
        category: Some(category.to_string()),
    }
}

fn number_spec(
    display: OptionDisplay,
    min: Option<f64>,
    max: Option<f64>,
    integer: bool,
) -> OptionSpec {
    OptionSpec {
        display,
        kind: OptionSpecKind::Number {
            min,
            max,
            integer: if integer { Some(true) } else { None },
        },
    }
}

fn enum_spec(display: OptionDisplay, values: &[&str]) -> OptionSpec {
    OptionSpec {
        display,
        kind: OptionSpecKind::Enum {
            values: values.iter().map(|v| v.to_string()).collect(),
        },
    }
}

/// `SettingCategories` from `src/Settings.ts` (labels and notes only; kept for completeness).
pub fn setting_categories() -> IndexMap<&'static str, (&'static str, Option<&'static str>)> {
    let mut map = IndexMap::new();
    map.insert(
        "size",
        ("Size", Some("Streches the image when both are set.")),
    );
    map.insert(
        "quality",
        (
            "Quality",
            Some("1 is the smallest file, 100 the best quality."),
        ),
    );
    map.insert("video", ("Video", None));
    map.insert("audio", ("Audio", None));
    map.insert(
        "archive",
        (
            "Archive",
            Some("0 stores files uncompressed, 9 is the smallest."),
        ),
    );
    map.insert("other", ("Other", None));
    map
}

fn build_settings() -> IndexMap<String, SharedSetting> {
    let mut s = IndexMap::new();
    let mut add = |key: &str, content: bool, spec: OptionSpec| {
        s.insert(key.to_string(), SharedSetting { content, spec });
    };
    // size
    add(
        "width",
        true,
        number_spec(display("Width", Some("px"), "size"), Some(1.0), None, true),
    );
    add(
        "height",
        true,
        number_spec(display("Height", Some("px"), "size"), Some(1.0), None, true),
    );
    // quality
    add(
        "quality",
        false,
        number_spec(
            display("Quality", None, "quality"),
            Some(1.0),
            Some(100.0),
            true,
        ),
    );
    // video
    add(
        "videoCodec",
        false,
        enum_spec(display("Codec", None, "video"), &[]),
    );
    add(
        "fps",
        true,
        number_spec(
            display("Frame rate", Some("fps"), "video"),
            Some(1.0),
            Some(240.0),
            false,
        ),
    );
    add(
        "videoBitrate",
        false,
        number_spec(
            display("Bitrate", Some("kbps"), "video"),
            Some(1.0),
            None,
            true,
        ),
    );
    // audio
    add(
        "audioCodec",
        false,
        enum_spec(display("Codec", None, "audio"), &[]),
    );
    add(
        "audioBitrate",
        false,
        number_spec(
            display("Bitrate", Some("kbps"), "audio"),
            Some(1.0),
            None,
            true,
        ),
    );
    add(
        "sampleRate",
        true,
        number_spec(
            display("Sample rate", Some("Hz"), "audio"),
            Some(1000.0),
            Some(384000.0),
            true,
        ),
    );
    add(
        "channels",
        true,
        number_spec(
            display("Channels", None, "audio"),
            Some(1.0),
            Some(8.0),
            true,
        ),
    );
    // archive
    add(
        "compression",
        false,
        number_spec(
            display("Compression level", None, "archive"),
            Some(0.0),
            Some(9.0),
            true,
        ),
    );
    s
}

/// `Settings` from `src/Settings.ts`, in source order.
pub fn settings() -> &'static IndexMap<String, SharedSetting> {
    static SETTINGS: OnceLock<IndexMap<String, SharedSetting>> = OnceLock::new();
    SETTINGS.get_or_init(build_settings)
}

/// `numberOption(options, key)`: the value if it is a number.
pub fn number_option(options: Option<&ConvertOptions>, key: &str) -> Option<f64> {
    match options?.get(key)? {
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

/// `stringOption(options, key)`: the value if it is a string.
pub fn string_option<'a>(options: Option<&'a ConvertOptions>, key: &str) -> Option<&'a str> {
    match options?.get(key)? {
        Value::String(s) => Some(s.as_str()),
        _ => None,
    }
}

/// `own(object, key)` for the shared `Settings` table: `Object.hasOwn` semantics (no prototype keys).
fn own_setting(key: &str) -> Option<&'static SharedSetting> {
    settings().get(key)
}

/// `own(format.options, key)` → resolves `true` against the shared `Settings` table.
pub fn spec_of(format: &FileFormat, key: &str) -> Option<OptionSpec> {
    let declared = format.options.as_ref()?.get(key)?;
    match declared {
        FormatOptionDecl::Shared(true) => own_setting(key).map(|s| s.spec.clone()),
        FormatOptionDecl::Shared(false) => None,
        FormatOptionDecl::Spec(spec) => Some(spec.clone()),
    }
}

/// `isValidOption(spec, value)`: validates a JS value against an `OptionSpec`.
pub fn is_valid_option(spec: &OptionSpec, value: &Value) -> bool {
    match &spec.kind {
        OptionSpecKind::Enum { values } => match value {
            Value::String(s) => values.iter().any(|v| v == s),
            _ => false,
        },
        OptionSpecKind::Boolean => value.is_boolean(),
        OptionSpecKind::String {
            max_length,
            pattern,
        } => {
            let Value::String(s) = value else {
                return false;
            };
            // JS `value.length` counts UTF-16 code units.
            let length = s.encode_utf16().count();
            if let Some(max) = max_length {
                if length > *max {
                    return false;
                }
            }
            let Some(pattern) = pattern else {
                return true;
            };
            // `new RegExp(`^(?:${pattern})$`, "u").test(value)`; a bad pattern throws and is caught.
            let source = format!("^(?:{pattern})$");
            match Regex::with_flags(&source, "u") {
                Ok(re) => re.find(s).is_some(),
                Err(_) => false,
            }
        }
        OptionSpecKind::Number { min, max, integer } => {
            let Value::Number(n) = value else {
                return false;
            };
            let Some(v) = n.as_f64() else {
                return false;
            };
            v.is_finite()
                && (!integer.unwrap_or(false) || v.fract() == 0.0)
                && v >= min.unwrap_or(f64::NEG_INFINITY)
                && v <= max.unwrap_or(f64::INFINITY)
        }
    }
}

/// `sanitizeOptions(format, options = {})`: keeps only the options valid for `format`.
pub fn sanitize_options(format: &FileFormat, options: Option<&ConvertOptions>) -> ConvertOptions {
    let mut result = ConvertOptions::new();
    if let Some(options) = options {
        for (key, value) in options {
            if let Some(spec) = spec_of(format, key) {
                if is_valid_option(&spec, value) {
                    result.insert(key.clone(), value.clone());
                }
            }
        }
    }
    result
}

/// `isShared(key)`: `Object.hasOwn(Settings, key)`.
pub fn is_shared(key: &str) -> bool {
    settings().contains_key(key)
}

/// `qualifyKey(handler, key)`: shared keys stay as-is, others become `handler/key`.
pub fn qualify_key(handler: &str, key: &str) -> String {
    if is_shared(key) {
        key.to_string()
    } else {
        format!("{handler}/{key}")
    }
}

/// `localKey(node, key)`: the option name `node`'s handler sees for `key`, if it is its own.
pub fn local_key(node: &ConvertPathNode, key: &str) -> Option<String> {
    if is_shared(key) {
        return Some(key.to_string());
    }
    let slash = key.find('/')?;
    if &key[..slash] != node.handler.name {
        return None;
    }
    let local = &key[slash + 1..];
    if is_shared(local) {
        None
    } else {
        Some(local.to_string())
    }
}

/// `stepSupports(node, key, value)`.
pub fn step_supports(node: &ConvertPathNode, key: &str, value: &Value) -> bool {
    let Some(local) = local_key(node, key) else {
        return false;
    };
    let Some(spec) = spec_of(&node.format, &local) else {
        return false;
    };
    is_valid_option(&spec, value)
}

/// `pathSupportsOptions(path, settings)`: every setting is accepted by the last step
/// (and the path has at least one conversion step; an empty settings object always passes).
pub fn path_supports_options(path: &[ConvertPathNode], settings: &ConvertOptions) -> bool {
    settings.iter().all(|(key, value)| {
        path.len() > 1
            && path
                .last()
                .is_some_and(|node| step_supports(node, key, value))
    })
}

/// Result of [`distribute_options`].
#[derive(Debug, Clone, PartialEq)]
pub struct DistributeResult {
    /// New path nodes carrying their assigned options.
    pub path: Vec<ConvertPathNode>,
    /// Settings no step could accept.
    pub unsupported: Vec<String>,
}

/// `distributeOptions(path, settings)`: pushes each setting into the steps that honour it.
/// Content settings (`width`, `fps`, …) go to every step except the first; the rest only to
/// the last step. Returns fresh nodes (existing `options` are not carried over).
pub fn distribute_options(path: &[ConvertPathNode], settings: &ConvertOptions) -> DistributeResult {
    let mut result: Vec<ConvertPathNode> = path
        .iter()
        .map(|node| ConvertPathNode::new(node.handler.clone(), node.format.clone()))
        .collect();
    let mut unsupported = Vec::new();
    for (key, value) in settings {
        let content = own_setting(key).is_some_and(|s| s.content);
        let start = if content {
            1
        } else {
            result.len().saturating_sub(1).max(1)
        };
        let steps: Vec<usize> = result
            .iter()
            .enumerate()
            .skip(start)
            .filter(|(_, node)| step_supports(node, key, value))
            .map(|(index, _)| index)
            .collect();
        for &index in &steps {
            let local = local_key(&result[index], key).expect("step_supports implies a local key");
            result[index]
                .options
                .get_or_insert_with(ConvertOptions::new)
                .insert(local, value.clone());
        }
        if steps.is_empty() {
            unsupported.push(key.clone());
        }
    }
    DistributeResult {
        path: result,
        unsupported,
    }
}
