//! Port of `src/handlers/minecraftLang.ts`: converts JSON objects to Minecraft `.lang` files and back.

use crate::common::{change_ext, decode, encode};
use crate::errors::ConvertError;
use crate::format_handler::{FileData, FileFormat, FormatHandler, HandlerDefinition};
use crate::formats;
use crate::js_json::{js_ordered_entries, js_stringify_compact, json_quote};
use indexmap::IndexMap;
use serde_json::Value;

/// `String.prototype.trim()`: Rust's whitespace plus U+FEFF (which JS trims but Rust does not).
fn js_trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

/// `JSON.stringify(result, null, 2)` for a flat object of strings in JS property order.
fn js_stringify_pretty_two_spaces(entries: &[(&String, &String)]) -> String {
    if entries.is_empty() {
        return "{}".to_string();
    }
    let body: Vec<String> = entries
        .iter()
        .map(|(key, value)| format!("  {}: {}", json_quote(key), json_quote(value)))
        .collect();
    format!("{{\n{}\n}}", body.join(",\n"))
}

/// Port of `minecraftLangHandler`.
pub struct MinecraftLangHandler {
    definition: HandlerDefinition,
    ready: bool,
}

impl MinecraftLangHandler {
    /// Creates the handler in its uninitialized state.
    pub fn new() -> Self {
        let supported = vec![
            formats::json()
                .builder("json")
                .lossless()
                .from_to(true, true),
            formats::mc_lang()
                .builder("minecraft-lang")
                .lossless()
                .from_to(true, true),
        ];
        Self {
            definition: HandlerDefinition::with_formats("minecraftLang", supported),
            ready: false,
        }
    }
}

impl Default for MinecraftLangHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl FormatHandler for MinecraftLangHandler {
    fn definition(&self) -> &HandlerDefinition {
        &self.definition
    }

    fn is_ready(&self) -> bool {
        self.ready
    }

    fn init(&mut self) -> Result<(), ConvertError> {
        self.ready = true;
        Ok(())
    }

    fn do_convert(
        &mut self,
        input_files: &[FileData],
        input_format: &FileFormat,
        output_format: &FileFormat,
    ) -> Result<Vec<FileData>, ConvertError> {
        let mut output_files = Vec::with_capacity(input_files.len());
        for file in input_files {
            let text = decode(&file.bytes);
            let result_text: String;

            if input_format.format == "json" && output_format.format == "minecraft-lang" {
                let value: Value = serde_json::from_str(&text)
                    .map_err(|error| ConvertError::syntax_error(error.to_string()))?;
                if value.is_null() {
                    return Err(ConvertError::type_error(
                        "Cannot convert undefined or null to object",
                    ));
                }
                let Value::Object(object) = value else {
                    return Err(ConvertError::type_error("JSON must be a flat object"));
                };
                let entries = js_ordered_entries(object.iter());
                let lines: Vec<String> = entries
                    .into_iter()
                    .map(|(key, value)| {
                        let rendered = match value {
                            Value::String(text) => text.clone(),
                            other => js_stringify_compact(other),
                        };
                        format!("{key}={rendered}")
                    })
                    .collect();
                result_text = lines.join("\n");
            } else if input_format.format == "minecraft-lang" && output_format.format == "json" {
                let mut result: IndexMap<String, String> = IndexMap::new();
                for raw_line in text.split('\n') {
                    let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
                    if js_trim(line).is_empty() || line.starts_with('#') {
                        continue;
                    }
                    let Some(index) = line.find('=') else {
                        continue;
                    };
                    let key = js_trim(&line[..index]).to_string();
                    let value = js_trim(&line[index + 1..]).to_string();
                    result.insert(key, value);
                }
                let ordered = js_ordered_entries(result.iter());
                result_text = js_stringify_pretty_two_spaces(&ordered);
            } else {
                return Err(ConvertError::type_error(format!(
                    "Unsupported conversion direction: {} -> {}",
                    input_format.internal, output_format.internal
                )));
            }

            output_files.push(FileData {
                name: change_ext(&file.name, &output_format.extension, ""),
                path: None,
                bytes: encode(&result_text),
            });
        }
        Ok(output_files)
    }
}
