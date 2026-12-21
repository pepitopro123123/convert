//! Port of `src/handlers/htmlEmbed.ts`: embeds files into a single HTML document.

use crate::common::{change_ext, decode, encode};
use crate::errors::ConvertError;
use crate::format_handler::{FileData, FileFormat, FormatHandler, HandlerDefinition};
use crate::formats;

/// WHATWG `Uint8Array.prototype.toBase64()` (standard alphabet with padding).
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[((triple >> 18) & 63) as usize] as char);
        out.push(ALPHABET[((triple >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[((triple >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(triple & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Port of `htmlEmbedHandler`.
pub struct HtmlEmbedHandler {
    definition: HandlerDefinition,
    ready: bool,
}

impl HtmlEmbedHandler {
    /// Creates the handler in its uninitialized state.
    pub fn new() -> Self {
        let supported = vec![
            formats::html().builder("html").lossless().to(),
            formats::png().builder("png").from(),
            formats::jpeg().builder("jpeg").from(),
            formats::webp().builder("webp").from(),
            formats::gif().builder("gif").from(),
            formats::svg().builder("svg").from(),
            formats::text().builder("text").from(),
            formats::mp4().builder("mp4").from(),
            formats::mp3().builder("mp3").from(),
        ];
        Self {
            definition: HandlerDefinition::with_formats("htmlEmbed", supported),
            ready: false,
        }
    }
}

impl Default for HtmlEmbedHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl FormatHandler for HtmlEmbedHandler {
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
        if output_format.internal != "html" {
            return Err(ConvertError::type_error(format!(
                "Unsupported output format: {}",
                output_format.internal
            )));
        }

        let mut html = String::from("<meta charset=\"utf-8\">");
        for input_file in input_files {
            if input_format.internal == "text" {
                let text = decode(&input_file.bytes)
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;");
                html.push_str(&format!("<pre>{text}</pre>"));
            } else if input_format.internal == "svg" {
                html.push_str(&format!(
                    "<div><template shadowrootmode=\"open\">{}</template></div><br>",
                    decode(&input_file.bytes)
                ));
            } else {
                let data = base64(&input_file.bytes);
                let mime = &input_format.mime;
                if mime.starts_with("image/") {
                    html.push_str(&format!("<img src=\"data:{mime};base64,{data}\"><br>"));
                } else if mime.starts_with("audio/") {
                    html.push_str(&format!(
                        "<audio controls>\n            <source src=\"data:{mime};base64,{data}\" type=\"{mime}\"></source>\n          </audio><br>"
                    ));
                } else {
                    html.push_str(&format!(
                        "<video controls>\n            <source src=\"data:{mime};base64,{data}\" type=\"{mime}\"></source>\n          </video><br>"
                    ));
                }
            }
        }

        let first = input_files.first().ok_or_else(|| {
            ConvertError::type_error("Cannot read properties of undefined (reading 'name')")
        })?;
        Ok(vec![FileData {
            name: change_ext(&first.name, &output_format.extension, ""),
            path: None,
            bytes: encode(&html),
        }])
    }
}
