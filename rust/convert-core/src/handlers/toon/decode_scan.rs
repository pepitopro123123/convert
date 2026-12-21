//! String scanning helpers, line scanner and lazy line reader for the TOON
//! decoder (port of the shared string-utils, scanner and line-reader sources).

use crate::errors::ConvertError;
use std::collections::VecDeque;

pub(super) fn toon_error(line_number: usize, message: impl AsRef<str>) -> ConvertError {
    ConvertError::toon_decode_error(format!("Line {}: {}", line_number, message.as_ref()))
}

pub(super) fn trim_spaces(value: &str) -> &str {
    value.trim_matches(' ')
}

pub(super) fn trim_trailing_spaces(value: &str) -> &str {
    value.trim_end_matches(' ')
}

pub(super) fn trim_whitespace(value: &str) -> &str {
    value.trim_matches(|c| c == ' ' || c == '\t')
}

pub(super) fn ends_with_whitespace(value: &str) -> bool {
    value.ends_with(' ') || value.ends_with('\t')
}

pub(super) fn find_closing_quote(content: &str, start: usize) -> Option<usize> {
    let bytes = content.as_bytes();
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == b'"' {
            return Some(i);
        }
        i += 1;
    }
    None
}

pub(super) fn find_unquoted_char(content: &str, target: char, start: usize) -> Option<usize> {
    if !target.is_ascii() {
        return None;
    }
    let target = target as u8;
    let bytes = content.as_bytes();
    let mut in_quotes = false;
    let mut i = start.min(bytes.len());
    while i < bytes.len() {
        let byte = bytes[i];
        if byte == b'\\' && i + 1 < bytes.len() && in_quotes {
            i += 2;
            continue;
        }
        if byte == b'"' {
            in_quotes = !in_quotes;
            i += 1;
            continue;
        }
        if byte == target && !in_quotes {
            return Some(i);
        }
        i += 1;
    }
    None
}

pub(super) fn find_matching_brace(content: &str, brace_start: usize) -> Option<usize> {
    let bytes = content.as_bytes();
    let mut in_quotes = false;
    let mut brace_depth: i32 = 0;
    let mut i = brace_start;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte == b'\\' && i + 1 < bytes.len() && in_quotes {
            i += 2;
            continue;
        }
        if byte == b'"' {
            in_quotes = !in_quotes;
            i += 1;
            continue;
        }
        if !in_quotes {
            if byte == b'{' {
                brace_depth += 1;
            } else if byte == b'}' {
                brace_depth -= 1;
                if brace_depth == 0 {
                    return Some(i);
                }
            }
        }
        i += 1;
    }
    None
}

fn slice_utf16_prefix(value: &str, max_units: usize) -> String {
    let mut out = String::new();
    let mut units = 0usize;
    for ch in value.chars() {
        let len = ch.len_utf16();
        if units + len > max_units {
            break;
        }
        units += len;
        out.push(ch);
    }
    out
}

/// `unescapeString(value)`: processes TOON string escapes; rejects lone
/// surrogates in `\uXXXX` escapes.
pub(super) fn unescape_string(value: &str) -> Result<String, ConvertError> {
    let bytes = value.as_bytes();
    let mut out = String::new();
    let mut i = 0usize;
    while i < value.len() {
        if bytes[i] == b'\\' {
            if i + 1 >= value.len() {
                return Err(ConvertError::syntax_error(
                    "Invalid escape sequence: backslash at end of string",
                ));
            }
            let next = bytes[i + 1];
            match next {
                b'n' => {
                    out.push('\n');
                    i += 2;
                }
                b't' => {
                    out.push('\t');
                    i += 2;
                }
                b'r' => {
                    out.push('\r');
                    i += 2;
                }
                b'\\' => {
                    out.push('\\');
                    i += 2;
                }
                b'"' => {
                    out.push('"');
                    i += 2;
                }
                b'u' => {
                    if value[i..].encode_utf16().count() < 6 {
                        let truncated = slice_utf16_prefix(&value[i..], 6);
                        return Err(ConvertError::syntax_error(format!(
                            "Invalid escape sequence: truncated \\u escape at \"{}\"",
                            truncated
                        )));
                    }
                    let hex: String = value[i + 2..].chars().take(4).collect();
                    if hex.chars().count() != 4 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit())
                    {
                        return Err(ConvertError::syntax_error(format!(
                            "Invalid escape sequence: \\u must be followed by 4 hex digits, got \"{}\"",
                            hex
                        )));
                    }
                    let code = u16::from_str_radix(&hex, 16).expect("validated hex");
                    if (0xD800..=0xDFFF).contains(&code) {
                        return Err(ConvertError::syntax_error(format!(
                            "Invalid escape sequence: \\u{} is a lone surrogate. Supplementary code points MUST appear as literal UTF-8",
                            hex
                        )));
                    }
                    out.push(char::from_u32(code as u32).expect("non-surrogate BMP"));
                    i += 6;
                }
                _ => {
                    let next_char = value[i + 1..].chars().next().expect("next char exists");
                    return Err(ConvertError::syntax_error(format!(
                        "Invalid escape sequence: \\{}",
                        next_char
                    )));
                }
            }
            continue;
        }
        let ch = value[i..].chars().next().expect("char boundary");
        out.push(ch);
        i += ch.len_utf8();
    }
    Ok(out)
}

#[derive(Debug, Clone)]
pub(super) struct BlankLine {
    pub(super) line_number: usize,
}

#[derive(Debug, Default)]
pub(super) struct ScanState {
    pub(super) line_number: usize,
    pub(super) blank_lines: Vec<BlankLine>,
}

#[derive(Debug, Clone)]
pub(super) struct Line {
    pub(super) content: String,
    pub(super) depth: usize,
    pub(super) line_number: usize,
}

fn parse_line_incremental(
    raw_input: &str,
    state: &mut ScanState,
    indent_size: usize,
) -> Result<Option<Line>, ConvertError> {
    state.line_number += 1;
    let line_number = state.line_number;
    let mut raw: &str = raw_input;
    if line_number == 1 {
        if let Some(rest) = raw.strip_prefix('\u{FEFF}') {
            raw = rest;
        }
    }
    if let Some(rest) = raw.strip_suffix('\r') {
        raw = rest;
    }

    let bytes = raw.as_bytes();
    let mut leading_len = 0usize;
    let mut first_tab_index: Option<usize> = None;
    while leading_len < bytes.len() {
        match bytes[leading_len] {
            b' ' => leading_len += 1,
            b'\t' => {
                if first_tab_index.is_none() {
                    first_tab_index = Some(leading_len);
                }
                leading_len += 1;
            }
            _ => break,
        }
    }

    // Strict mode is the decoder default: a tab cuts the indent at the first tab,
    // `tabIndent` is 0 and tabs are rejected below.
    let indent = first_tab_index.unwrap_or(leading_len);
    let content = trim_trailing_spaces(&raw[indent..]);
    if first_tab_index.is_none() && content.starts_with('#') {
        return Ok(None);
    }
    let depth = indent / indent_size;
    if content.is_empty() {
        state.blank_lines.push(BlankLine { line_number });
        return Ok(None);
    }
    if first_tab_index.is_some() {
        return Err(toon_error(
            line_number,
            "Tabs are not allowed in indentation in strict mode",
        ));
    }
    if indent > 0 && indent % indent_size != 0 {
        return Err(toon_error(
            line_number,
            format!(
                "Indentation must be exact multiple of {}, but found {} spaces",
                indent_size, indent
            ),
        ));
    }
    Ok(Some(Line {
        content: content.to_string(),
        depth,
        line_number,
    }))
}

pub(super) struct Reader {
    raw_lines: Vec<String>,
    next_raw: usize,
    buffer: VecDeque<Line>,
    done: bool,
    pub(super) scan_state: ScanState,
    indent_size: usize,
    pub(super) last_line: Option<Line>,
}

impl Reader {
    pub(super) fn new(input: &str) -> Self {
        Self {
            raw_lines: input.split('\n').map(|line| line.to_string()).collect(),
            next_raw: 0,
            buffer: VecDeque::new(),
            done: false,
            scan_state: ScanState::default(),
            indent_size: 2,
            last_line: None,
        }
    }

    fn fill_buffer(&mut self) -> Result<(), ConvertError> {
        while self.buffer.is_empty() && !self.done {
            if self.next_raw >= self.raw_lines.len() {
                self.done = true;
                return Ok(());
            }
            let raw = self.raw_lines[self.next_raw].clone();
            self.next_raw += 1;
            if let Some(line) =
                parse_line_incremental(&raw, &mut self.scan_state, self.indent_size)?
            {
                self.buffer.push_back(line);
            }
        }
        Ok(())
    }

    pub(super) fn peek_line(&mut self) -> Result<Option<Line>, ConvertError> {
        self.fill_buffer()?;
        Ok(self.buffer.front().cloned())
    }

    pub(super) fn read_line(&mut self) -> Result<Option<Line>, ConvertError> {
        self.fill_buffer()?;
        let line = self.buffer.pop_front();
        if let Some(line) = &line {
            self.last_line = Some(line.clone());
        }
        Ok(line)
    }
}
