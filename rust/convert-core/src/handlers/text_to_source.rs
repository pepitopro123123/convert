//! Port of `src/handlers/textToSource.ts`: wraps plain text in runnable source code.

use crate::common::{change_ext, decode, encode};
use crate::errors::ConvertError;
use crate::format_handler::{FileData, FileFormat, FormatHandler, HandlerDefinition};
use crate::formats;

type Converter = fn(&str) -> String;

/// JSON string literal as produced by `JSON.stringify(text)` for a string.
fn json_quote(text: &str) -> String {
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
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn python(text: &str) -> String {
    format!("print({})", json_quote(text))
}

fn javascript(text: &str) -> String {
    format!("console.log({});", json_quote(text))
}

/// C string literal with octal escapes for control characters.
fn c_string(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        let code = ch as u32;
        if ch == '\\' || ch == '"' || ch == '?' {
            out.push('\\');
            out.push(ch);
        } else if ch == '\n' {
            out.push_str("\\n");
        } else if ch == '\t' {
            out.push_str("\\t");
        } else if code < 0x20 || code == 0x7f {
            out.push_str(&format!("\\{code:03o}"));
        } else {
            out.push(ch);
        }
    }
    out.push('"');
    out
}

fn c(text: &str) -> String {
    format!(
        "#include <stdio.h>\n\nint main() {{ printf(\"%s\\n\", {}); }}",
        c_string(text)
    )
}

fn cpp(text: &str) -> String {
    format!(
        "#include <iostream>\n\nint main() {{ std::cout << {} << std::endl; }}",
        json_quote(text)
    )
}

fn go(text: &str) -> String {
    format!(
        "package main\n\nimport \"fmt\"\n\nfunc main() {{\n\tfmt.Println({})\n}}\n",
        json_quote(text)
    )
}

fn batch(text: &str) -> String {
    let percent = text.replace('%', "%%");
    let mut escaped = String::with_capacity(percent.len());
    for ch in percent.chars() {
        if matches!(ch, '^' | '&' | '|' | '<' | '>' | '"') {
            escaped.push('^');
        }
        escaped.push(ch);
    }
    let mut echos = String::new();
    for line in escaped.split('\n') {
        echos.push_str("echo(");
        echos.push_str(line);
        echos.push_str("\r\n");
    }
    format!("@echo off\r\nchcp 65001 >nul\r\n{echos}pause\r\n")
}

fn shell(text: &str) -> String {
    let escaped = text.replace('\'', "'\"'\"'");
    format!("#!/bin/sh\nprintf '%s\n' '{escaped}'")
}

fn csharp(text: &str) -> String {
    let escaped = text.replace('"', "\"\"");
    format!("using System;\n\nConsole.WriteLine(@\"{escaped}\");\n\nConsole.Read();\n")
}

fn rust(text: &str) -> String {
    let mut escaped = String::new();
    for ch in text.chars() {
        let code = ch as u32;
        match ch {
            '\\' | '"' => {
                escaped.push('\\');
                escaped.push(ch);
            }
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            _ if code < 0x20 || code == 0x7f => escaped.push_str(&format!("\\u{{{code:x}}}")),
            _ => escaped.push(ch),
        }
    }
    format!("fn main() {{ println!(\"{{}}\", \"{escaped}\"); }}")
}

/// `converters` from `textToSourceHandler`: `(internal, converter)` in declaration order.
const CONVERTERS: [(&str, Converter); 9] = [
    ("py", python),
    ("js", javascript),
    ("c", c),
    ("cpp", cpp),
    ("go", go),
    ("bat", batch),
    ("sh", shell),
    ("csharp", csharp),
    ("rs", rust),
];

/// Port of `textToSourceHandler`.
pub struct TextToSourceHandler {
    definition: HandlerDefinition,
    ready: bool,
}

impl TextToSourceHandler {
    /// Creates the handler in its uninitialized state.
    pub fn new() -> Self {
        let mut supported = vec![formats::text().builder("txt").lossless().from()];
        for (definition, internal) in [
            (formats::python(), "py"),
            (formats::js(), "js"),
            (formats::c(), "c"),
            (formats::cpp(), "cpp"),
            (formats::go(), "go"),
            (formats::batch(), "bat"),
            (formats::sh(), "sh"),
            (formats::csharp(), "csharp"),
            (formats::rust(), "rs"),
        ] {
            supported.push(definition.builder(internal).lossless().to());
        }
        Self {
            definition: HandlerDefinition::with_formats("textToSource", supported),
            ready: false,
        }
    }
}

impl Default for TextToSourceHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl FormatHandler for TextToSourceHandler {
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
        _input_format: &FileFormat,
        output_format: &FileFormat,
    ) -> Result<Vec<FileData>, ConvertError> {
        let converter = CONVERTERS
            .iter()
            .find(|(internal, _)| *internal == output_format.internal)
            .map(|(_, converter)| *converter)
            .ok_or_else(|| {
                ConvertError::general(format!(
                    "could not find a textToSource converter to convert to {}",
                    output_format.mime
                ))
            })?;

        let mut output_files = Vec::with_capacity(input_files.len());
        for input_file in input_files {
            let text = decode(&input_file.bytes).replace("\r\n", "\n");
            let converted = converter(&text);
            output_files.push(FileData {
                name: change_ext(&input_file.name, &output_format.extension, ""),
                path: None,
                bytes: encode(&converted),
            });
        }
        Ok(output_files)
    }
}
