//! Port of `src/handlers/textEncoding.ts`: re-encodes text between UTF-8/16/32, UTF-1,
//! UTF-7, UTF-8-Mod and UTF-EBCDIC.

pub mod extra_utf;

use self::extra_utf::{
    decode_utf_ebcdic, decode_utf8_mod, encode_utf_ebcdic, encode_utf8_mod, from_utf1, from_utf7,
    to_utf1, to_utf7,
};
use crate::errors::ConvertError;
use crate::format_handler::{FileData, FileFormat, FormatHandler, HandlerDefinition};
use crate::formats;

fn has_prefix(bytes: &[u8], prefix: &[u8]) -> bool {
    bytes.len() >= prefix.len() && &bytes[..prefix.len()] == prefix
}

/// WHATWG `TextDecoder("utf-8").decode(bytes)`: strips one leading UTF-8 BOM, replaces malformed input.
fn decode_utf8_text_decoder(bytes: &[u8]) -> Vec<u16> {
    let (text, _) = encoding_rs::UTF_8.decode_with_bom_removal(bytes);
    text.encode_utf16().collect()
}

/// WHATWG `TextEncoder().encode(text)` (lone surrogates become U+FFFD).
fn encode_utf8_text_encoder(units: &[u16]) -> Vec<u8> {
    String::from_utf16_lossy(units).into_bytes()
}

fn read_u16(bytes: &[u8], little_endian: bool) -> u16 {
    let pair = [bytes[0], bytes[1]];
    if little_endian {
        u16::from_le_bytes(pair)
    } else {
        u16::from_be_bytes(pair)
    }
}

/// `decodeUTF32(bytes, littleEndian)`: incomplete trailing code units are ignored.
fn decode_utf32(bytes: &[u8], little_endian: bool) -> Result<Vec<u16>, ConvertError> {
    let mut out = Vec::new();
    for chunk in bytes.chunks_exact(4) {
        let cp = if little_endian {
            u32::from_le_bytes(chunk.try_into().expect("4-byte chunk"))
        } else {
            u32::from_be_bytes(chunk.try_into().expect("4-byte chunk"))
        };
        if cp > 0x10ffff {
            return Err(ConvertError::range_error(format!(
                "Invalid code point {cp}"
            )));
        }
        if cp <= 0xffff {
            out.push(cp as u16);
        } else {
            let value = cp - 0x10000;
            out.push((0xd800 + (value >> 10)) as u16);
            out.push((0xdc00 + (value & 0x3ff)) as u16);
        }
    }
    Ok(out)
}

/// `decodeUTF16(bytes, littleEndian)`: incomplete trailing bytes are ignored. The resulting
/// JS string has exactly the decoded UTF-16 code units (pairing does not change the units).
fn decode_utf16(bytes: &[u8], little_endian: bool) -> Vec<u16> {
    bytes
        .chunks_exact(2)
        .map(|pair| read_u16(pair, little_endian))
        .collect()
}

/// `encodeUTF16(str, littleEndian, addBOM = false)`.
fn encode_utf16(units: &[u16], little_endian: bool, add_bom: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(units.len() * 2 + if add_bom { 2 } else { 0 });
    if add_bom {
        if little_endian {
            out.extend_from_slice(&[0xff, 0xfe]);
        } else {
            out.extend_from_slice(&[0xfe, 0xff]);
        }
    }
    for &unit in units {
        if little_endian {
            out.extend_from_slice(&unit.to_le_bytes());
        } else {
            out.extend_from_slice(&unit.to_be_bytes());
        }
    }
    out
}

/// `encodeUTF32(str, littleEndian, addBOM = false)`.
fn encode_utf32(units: &[u16], little_endian: bool, add_bom: bool) -> Vec<u8> {
    let mut out = Vec::new();
    if add_bom {
        let bom: u32 = 0xfeff;
        if little_endian {
            out.extend_from_slice(&bom.to_le_bytes());
        } else {
            out.extend_from_slice(&bom.to_be_bytes());
        }
    }
    let mut index = 0;
    while index < units.len() {
        let cp = extra_utf::next_code_point(units, &mut index);
        if little_endian {
            out.extend_from_slice(&cp.to_le_bytes());
        } else {
            out.extend_from_slice(&cp.to_be_bytes());
        }
    }
    out
}

/// Port of `textEncodingHandler`.
pub struct TextEncodingHandler {
    definition: HandlerDefinition,
    ready: bool,
}

impl TextEncodingHandler {
    /// Creates the handler in its uninitialized state.
    pub fn new() -> Self {
        let supported = vec![
            formats::text()
                .builder("txt")
                .lossless()
                .from_to(true, true),
            formats::text_utf8_no_bom()
                .builder("utf8NB")
                .lossless()
                .to(),
            formats::text_utf8_bom().builder("utf8WB").lossless().to(),
            formats::text_utf16le()
                .builder("utf16le")
                .lossless()
                .from_to(true, true),
            formats::text_utf16be()
                .builder("utf16be")
                .lossless()
                .from_to(true, true),
            formats::text_utf32le()
                .builder("utf32le")
                .lossless()
                .from_to(true, true),
            formats::text_utf32be()
                .builder("utf32be")
                .lossless()
                .from_to(true, true),
            formats::text_utf1()
                .builder("utf1")
                .lossless()
                .from_to(true, true),
            formats::text_utf7()
                .builder("utf7")
                .lossless()
                .from_to(true, true),
            formats::text_utf8_mod()
                .builder("utf8Mod")
                .lossless()
                .from_to(true, true),
            formats::text_utf_ebcdic()
                .builder("utfebcdic")
                .lossless()
                .from_to(true, true),
        ];
        Self {
            definition: HandlerDefinition::with_formats("textEncoding", supported),
            ready: false,
        }
    }
}

impl Default for TextEncodingHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl FormatHandler for TextEncodingHandler {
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
        let mut results = Vec::with_capacity(input_files.len());
        for file in input_files {
            let in_bytes = &file.bytes;
            let mut text: Vec<u16>;

            match input_format.internal.as_str() {
                "utf8NB" => text = decode_utf8_text_decoder(in_bytes),
                "utf8WB" => {
                    let rest = if in_bytes.len() > 3 {
                        &in_bytes[3..]
                    } else {
                        &[]
                    };
                    text = decode_utf8_text_decoder(rest);
                }
                "utf16le" => text = decode_utf16(in_bytes, true),
                "utf16be" => text = decode_utf16(in_bytes, false),
                "utf32le" => text = decode_utf32(in_bytes, true)?,
                "utf32be" => text = decode_utf32(in_bytes, false)?,
                "utf1" => text = from_utf1(in_bytes)?,
                "utf7" => text = from_utf7(in_bytes)?,
                "utf8Mod" => text = decode_utf8_mod(in_bytes)?,
                "utfebcdic" => text = decode_utf_ebcdic(in_bytes)?,
                _ => {
                    // BOM detection cascade from the TypeScript handler.
                    if has_prefix(in_bytes, &[0xef, 0xbb, 0xbf]) {
                        text = decode_utf8_text_decoder(&in_bytes[3..]);
                    } else if has_prefix(in_bytes, &[0xff, 0xfe, 0x00, 0x00]) {
                        text = decode_utf32(&in_bytes[4..], true)?;
                    } else if has_prefix(in_bytes, &[0x00, 0x00, 0xfe, 0xff]) {
                        text = decode_utf32(&in_bytes[4..], false)?;
                    } else if has_prefix(in_bytes, &[0xff, 0xfe]) {
                        text = decode_utf16(&in_bytes[2..], true);
                    } else if has_prefix(in_bytes, &[0xfe, 0xff]) {
                        text = decode_utf16(&in_bytes[2..], false);
                    } else if has_prefix(in_bytes, &[0xf7, 0x64, 0x4c]) {
                        text = from_utf1(&in_bytes[3..])?;
                    } else if has_prefix(in_bytes, &[0x2b, 0x2f, 0x76])
                        && in_bytes
                            .get(3)
                            .is_some_and(|byte| matches!(*byte, 0x38 | 0x39 | 0x2b | 0x2f))
                    {
                        text = from_utf7(in_bytes)?;
                        if text.first() == Some(&0xfeff) {
                            text.remove(0);
                        }
                    } else if has_prefix(in_bytes, &[0xf1, 0xbf, 0xb7, 0xbf]) {
                        text = decode_utf8_mod(&in_bytes[4..])?;
                    } else if has_prefix(in_bytes, &[0xdd, 0x73, 0x66, 0x73]) {
                        text = decode_utf_ebcdic(&in_bytes[4..])?;
                    } else {
                        text = decode_utf8_text_decoder(in_bytes);
                    }
                }
            }

            if text.first() == Some(&0xfeff) {
                text.remove(0);
            }

            let outf = if output_format.internal.is_empty() {
                "utf8NB"
            } else {
                output_format.internal.as_str()
            };
            let out_bytes = match outf {
                "utf8NB" => {
                    let utf8 = encode_utf8_text_encoder(&text);
                    if has_prefix(&utf8, &[0xef, 0xbb, 0xbf]) {
                        utf8[3..].to_vec()
                    } else {
                        utf8
                    }
                }
                "utf8WB" => {
                    let utf8 = encode_utf8_text_encoder(&text);
                    if has_prefix(&utf8, &[0xef, 0xbb, 0xbf]) {
                        utf8
                    } else {
                        let mut out = Vec::with_capacity(utf8.len() + 3);
                        out.extend_from_slice(&[0xef, 0xbb, 0xbf]);
                        out.extend_from_slice(&utf8);
                        out
                    }
                }
                "utf16le" => encode_utf16(&text, true, true),
                "utf16be" => encode_utf16(&text, false, true),
                "utf32le" => encode_utf32(&text, true, true),
                "utf32be" => encode_utf32(&text, false, true),
                "utf1" => to_utf1(&text, false),
                "utf7" => to_utf7(&text, false, false),
                "utf8Mod" => encode_utf8_mod(&text, false),
                "utfebcdic" => encode_utf_ebcdic(&text, false),
                _ => encode_utf8_text_encoder(&text),
            };

            results.push(FileData {
                name: file.name.clone(),
                path: None,
                bytes: out_bytes,
            });
        }
        Ok(results)
    }
}
