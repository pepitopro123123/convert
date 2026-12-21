//! TOON decoder parsing helpers: array headers, field lists, delimited values,
//! primitive tokens and strict-mode validation errors.

use super::decode_scan::{
    BlankLine, Line, ends_with_whitespace, find_closing_quote, find_matching_brace,
    find_unquoted_char, toon_error, trim_spaces, trim_whitespace, unescape_string,
};
use super::value::{FieldNode, Val};
use crate::errors::ConvertError;
use crate::js_json::js_number_to_string;
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub(super) struct Header {
    pub(super) key: Option<String>,
    pub(super) length: f64,
    pub(super) delimiter: char,
    pub(super) fields: Option<Vec<FieldNode>>,
    pub(super) keyed: bool,
}

#[derive(Debug)]
pub(super) struct ResolvedHeader {
    pub(super) header: Header,
    pub(super) inline_values: Option<String>,
}

pub(super) enum ArrayHeaderParse {
    NotHeader,
    Invalid(String),
    Header {
        header: Header,
        inline_values: Option<String>,
        strict_error: Option<String>,
    },
}

/// `resolveArrayHeader(result, strict = true)`.
pub(super) fn resolve_array_header(
    result: ArrayHeaderParse,
) -> Result<Option<ResolvedHeader>, ConvertError> {
    match result {
        ArrayHeaderParse::NotHeader => Ok(None),
        ArrayHeaderParse::Invalid(reason) => Err(ConvertError::syntax_error(reason)),
        ArrayHeaderParse::Header {
            header,
            inline_values,
            strict_error,
        } => match strict_error {
            Some(reason) => Err(ConvertError::syntax_error(reason)),
            None => Ok(Some(ResolvedHeader {
                header,
                inline_values,
            })),
        },
    }
}

struct ParsedBracket {
    length: f64,
    delimiter: char,
    keyed: bool,
}

fn is_bracket_length(content: &str) -> bool {
    let bytes = content.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    if content == "0" {
        return true;
    }
    if !(b'1'..=b'9').contains(&bytes[0]) {
        return false;
    }
    bytes[1..].iter().all(|byte| byte.is_ascii_digit())
}

fn parse_bracket_segment(
    seg: &str,
    default_delimiter: char,
) -> Result<ParsedBracket, ConvertError> {
    let mut content = seg;
    let mut delimiter = default_delimiter;
    if let Some(rest) = content.strip_suffix('\t') {
        delimiter = '\t';
        content = rest;
    } else if let Some(rest) = content.strip_suffix('|') {
        delimiter = '|';
        content = rest;
    }
    let mut keyed = false;
    if let Some(rest) = content.strip_suffix(':') {
        keyed = true;
        content = rest;
    }
    if !is_bracket_length(content) {
        return Err(ConvertError::syntax_error(format!(
            "Invalid array length: \"{}\" (expected non-negative integer with no leading zeros)",
            seg
        )));
    }
    let length = content.parse::<f64>().unwrap_or(f64::INFINITY);
    Ok(ParsedBracket {
        length,
        delimiter,
        keyed,
    })
}

fn split_field_entries(content: &str, delimiter: char) -> Vec<String> {
    let bytes = content.as_bytes();
    let delim = delimiter as u8;
    let mut entries = Vec::new();
    let mut in_quotes = false;
    let mut brace_depth: i32 = 0;
    let mut start = 0usize;
    let mut i = 0usize;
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
            } else if byte == delim && brace_depth == 0 {
                entries.push(content[start..i].to_string());
                start = i + 1;
                i += 1;
                continue;
            }
        }
        i += 1;
    }
    entries.push(content[start..].to_string());
    entries
}

fn parse_field_entries(
    fields_content: &str,
    delimiter: char,
) -> Result<Vec<FieldNode>, ConvertError> {
    let entries = split_field_entries(fields_content, delimiter);
    let mut fields = Vec::with_capacity(entries.len());
    for entry in entries {
        let trimmed = trim_spaces(&entry);
        if trimmed.is_empty() {
            return Err(ConvertError::syntax_error("Empty field name in field list"));
        }
        match find_unquoted_char(trimmed, '{', 0) {
            None => {
                let name = parse_string_literal(trimmed)?;
                fields.push(FieldNode {
                    name,
                    children: None,
                });
            }
            Some(group_start) => {
                let name_part = &trimmed[..group_start];
                if name_part.is_empty() {
                    return Err(ConvertError::syntax_error(
                        "Missing field name before nested field group",
                    ));
                }
                if name_part.ends_with(' ') {
                    return Err(ConvertError::syntax_error(
                        "Unexpected whitespace before nested field group",
                    ));
                }
                let group_end = find_matching_brace(trimmed, group_start)
                    .ok_or_else(|| ConvertError::syntax_error("Unmatched brace in field list"))?;
                if group_end != trimmed.len() - 1 {
                    return Err(ConvertError::syntax_error(
                        "Unexpected content after nested field group",
                    ));
                }
                let children =
                    parse_field_entries(&trimmed[group_start + 1..group_end], delimiter)?;
                let name = parse_string_literal(name_part)?;
                fields.push(FieldNode {
                    name,
                    children: Some(children),
                });
            }
        }
    }
    Ok(fields)
}

fn find_duplicate_field_name(fields: &[FieldNode]) -> Option<String> {
    let mut seen: HashSet<String> = HashSet::new();
    for field in fields {
        if seen.contains(&field.name) {
            return Some(field.name.clone());
        }
        seen.insert(field.name.clone());
        if let Some(children) = &field.children {
            if let Some(duplicate) = find_duplicate_field_name(children) {
                return Some(duplicate);
            }
        }
    }
    None
}

pub(super) fn count_leaf_fields(fields: &[FieldNode]) -> usize {
    fields
        .iter()
        .map(|field| match &field.children {
            Some(children) => count_leaf_fields(children),
            None => 1,
        })
        .sum()
}

fn find_unquoted_mismatched_delimiter(content: &str, active: char) -> Option<char> {
    for candidate in [',', '\t', '|'] {
        if candidate == active {
            continue;
        }
        if find_unquoted_char(content, candidate, 0).is_some() {
            return Some(candidate);
        }
    }
    None
}

fn format_delimiter(delimiter: char) -> String {
    if delimiter == '\t' {
        "\\t".to_string()
    } else {
        delimiter.to_string()
    }
}

pub(super) fn parse_array_header_line(
    content: &str,
    default_delimiter: char,
) -> Result<ArrayHeaderParse, ConvertError> {
    let bracket_start: usize;
    if content.starts_with('"') {
        let closing_quote = match find_closing_quote(content, 0) {
            Some(index) => index,
            None => return Ok(ArrayHeaderParse::NotHeader),
        };
        if content.as_bytes().get(closing_quote + 1) != Some(&b'[') {
            return Ok(ArrayHeaderParse::NotHeader);
        }
        bracket_start = closing_quote + 1;
    } else {
        match find_unquoted_char(content, '[', 0) {
            Some(index) => bracket_start = index,
            None => return Ok(ArrayHeaderParse::NotHeader),
        }
    }

    let first_colon = find_unquoted_char(content, ':', 0);
    match first_colon {
        Some(index) if index >= bracket_start => {}
        _ => return Ok(ArrayHeaderParse::NotHeader),
    }

    let bracket_end = match find_unquoted_char(content, ']', bracket_start) {
        Some(index) => index,
        None => {
            return Ok(ArrayHeaderParse::Invalid(
                "Unterminated bracket segment".to_string(),
            ));
        }
    };

    let mut colon_index = bracket_end + 1;
    let mut brace_end = colon_index;
    let brace_start = find_unquoted_char(content, '{', bracket_end);
    if let (Some(brace_start), Some(colon_after_bracket)) =
        (brace_start, find_unquoted_char(content, ':', bracket_end))
    {
        if brace_start < colon_after_bracket {
            let gap_before_brace = &content[bracket_end + 1..brace_start];
            if !gap_before_brace.is_empty() {
                let trimmed_gap = trim_whitespace(gap_before_brace);
                let reason = if trimmed_gap.is_empty() {
                    "Unexpected whitespace between bracket segment and field list".to_string()
                } else {
                    format!(
                        "Unexpected content \"{}\" between bracket segment and field list",
                        trimmed_gap
                    )
                };
                return Ok(ArrayHeaderParse::Invalid(reason));
            }
            if let Some(found_brace_end) = find_matching_brace(content, brace_start) {
                brace_end = found_brace_end + 1;
            }
        }
    }

    colon_index = match find_unquoted_char(content, ':', bracket_end.max(brace_end)) {
        Some(index) => index,
        None => {
            return Ok(ArrayHeaderParse::Invalid(
                "Missing colon after array header".to_string(),
            ));
        }
    };

    let gap_start = (bracket_end + 1).max(brace_end);
    let gap_before_colon = &content[gap_start..colon_index];
    if !gap_before_colon.is_empty() {
        let trimmed_gap = trim_whitespace(gap_before_colon);
        let reason = if trimmed_gap.is_empty() {
            "Unexpected whitespace between bracket segment and colon".to_string()
        } else {
            format!(
                "Unexpected content \"{}\" between bracket segment and colon",
                trimmed_gap
            )
        };
        return Ok(ArrayHeaderParse::Invalid(reason));
    }

    let mut key: Option<String> = None;
    if bracket_start > 0 {
        let raw_key = &content[..bracket_start];
        if ends_with_whitespace(raw_key) {
            return Ok(ArrayHeaderParse::Invalid(
                "Unexpected whitespace between key and bracket segment".to_string(),
            ));
        }
        let parsed_key = if raw_key.starts_with('"') {
            parse_string_literal(raw_key)?
        } else {
            raw_key.to_string()
        };
        key = Some(parsed_key);
    }

    let after_colon = trim_spaces(&content[colon_index + 1..]).to_string();
    let bracket_content = &content[bracket_start + 1..bracket_end];
    let parsed_bracket = match parse_bracket_segment(bracket_content, default_delimiter) {
        Ok(parsed) => parsed,
        Err(error) => return Ok(ArrayHeaderParse::Invalid(error.message().to_string())),
    };
    let ParsedBracket {
        length,
        delimiter,
        keyed,
    } = parsed_bracket;

    let mut fields: Option<Vec<FieldNode>> = None;
    if let Some(brace_start) = brace_start {
        if brace_start < colon_index {
            if let Some(found_brace_end) = find_matching_brace(content, brace_start) {
                if found_brace_end < colon_index {
                    let fields_content = &content[brace_start + 1..found_brace_end];
                    if let Some(mismatched) =
                        find_unquoted_mismatched_delimiter(fields_content, delimiter)
                    {
                        return Ok(ArrayHeaderParse::Invalid(format!(
                            "Header delimiter mismatch: bracket declares \"{}\" but field list contains unquoted \"{}\"",
                            format_delimiter(delimiter),
                            format_delimiter(mismatched)
                        )));
                    }
                    match parse_field_entries(fields_content, delimiter) {
                        Ok(parsed_fields) => fields = Some(parsed_fields),
                        Err(error) => {
                            return Ok(ArrayHeaderParse::Invalid(error.message().to_string()));
                        }
                    }
                }
            }
        }
    }

    let duplicate_field_name = fields
        .as_ref()
        .and_then(|parsed_fields| find_duplicate_field_name(parsed_fields));
    let duplicate_reason = duplicate_field_name.and_then(|name| {
        if name.is_empty() {
            None
        } else {
            Some(format!("Duplicate field name \"{}\" in field list", name))
        }
    });

    if keyed && fields.is_none() {
        return Ok(ArrayHeaderParse::Invalid(
            "Keyed header requires a field list".to_string(),
        ));
    }
    if fields.is_some() && !after_colon.is_empty() {
        let reason = duplicate_reason
            .unwrap_or_else(|| "Unexpected content after fields-bearing header colon".to_string());
        return Ok(ArrayHeaderParse::Invalid(reason));
    }

    Ok(ArrayHeaderParse::Header {
        header: Header {
            key,
            length,
            delimiter,
            fields,
            keyed,
        },
        inline_values: if after_colon.is_empty() {
            None
        } else {
            Some(after_colon)
        },
        strict_error: duplicate_reason,
    })
}

/// `parseDelimitedValues(input, delimiter)`.
pub(super) fn parse_delimited_values(input: &str, delimiter: char) -> Vec<String> {
    let bytes = input.as_bytes();
    let delim = delimiter as u8;
    let mut values = Vec::new();
    let mut in_quotes = false;
    let mut start = 0usize;
    let mut i = 0usize;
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
        if byte == delim && !in_quotes {
            values.push(trim_spaces(&input[start..i]).to_string());
            start = i + 1;
            i += 1;
            continue;
        }
        i += 1;
    }
    let tail = &input[start..];
    if !tail.is_empty() || !values.is_empty() {
        values.push(trim_spaces(tail).to_string());
    }
    values
}

fn is_boolean_or_null_literal(token: &str) -> bool {
    matches!(token, "true" | "false" | "null")
}

fn is_numeric_literal_pattern(token: &str) -> bool {
    let bytes = token.as_bytes();
    let mut i = 0usize;
    if i < bytes.len() && bytes[i] == b'-' {
        i += 1;
    }
    if i >= bytes.len() {
        return false;
    }
    if bytes[i] == b'0' {
        i += 1;
        if i < bytes.len() && bytes[i].is_ascii_digit() {
            return false;
        }
    } else if (b'1'..=b'9').contains(&bytes[i]) {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
    } else {
        return false;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let fraction_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == fraction_start {
            return false;
        }
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let exponent_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == exponent_start {
            return false;
        }
    }
    i == bytes.len()
}

fn is_numeric_literal(token: &str) -> bool {
    if token.is_empty() || !is_numeric_literal_pattern(token) {
        return false;
    }
    match token.parse::<f64>() {
        Ok(value) => !value.is_nan() && value.is_finite(),
        Err(_) => false,
    }
}

pub(super) fn parse_string_literal(token: &str) -> Result<String, ConvertError> {
    let trimmed = trim_spaces(token);
    if trimmed.starts_with('"') {
        let closing = find_closing_quote(trimmed, 0).ok_or_else(|| {
            ConvertError::syntax_error("Unterminated string: missing closing quote")
        })?;
        if closing != trimmed.len() - 1 {
            return Err(ConvertError::syntax_error(
                "Unexpected characters after closing quote",
            ));
        }
        unescape_string(&trimmed[1..closing])
    } else {
        Ok(trimmed.to_string())
    }
}

pub(super) fn parse_primitive_token(token: &str) -> Result<Val, ConvertError> {
    let trimmed = trim_spaces(token);
    if trimmed.is_empty() {
        return Ok(Val::String(String::new()));
    }
    if trimmed.starts_with('"') {
        return Ok(Val::String(parse_string_literal(trimmed)?));
    }
    if is_boolean_or_null_literal(trimmed) {
        if trimmed == "true" {
            return Ok(Val::Bool(true));
        }
        if trimmed == "false" {
            return Ok(Val::Bool(false));
        }
        if trimmed == "null" {
            return Ok(Val::Null);
        }
    }
    if is_numeric_literal(trimmed) {
        let parsed: f64 = trimmed
            .parse()
            .map_err(|_| ConvertError::syntax_error("Invalid number"))?;
        return Ok(Val::Number(if parsed == 0.0 { 0.0 } else { parsed }));
    }
    Ok(Val::String(trimmed.to_string()))
}

pub(super) fn parse_key_token(
    content: &str,
    start: usize,
) -> Result<(String, usize), ConvertError> {
    if content.as_bytes().get(start) == Some(&b'"') {
        let closing = find_closing_quote(content, start)
            .ok_or_else(|| ConvertError::syntax_error("Unterminated quoted key"))?;
        let key = unescape_string(&content[start + 1..closing])?;
        let mut pos = closing + 1;
        while content.as_bytes().get(pos) == Some(&b' ') {
            pos += 1;
        }
        if pos >= content.len() || content.as_bytes()[pos] != b':' {
            return Err(ConvertError::syntax_error("Missing colon after key"));
        }
        pos += 1;
        Ok((key, pos))
    } else {
        let colon = find_unquoted_char(content, ':', start)
            .ok_or_else(|| ConvertError::syntax_error("Missing colon after key"))?;
        let key = trim_spaces(&content[start..colon]).to_string();
        Ok((key, colon + 1))
    }
}

pub(super) fn is_array_header_content(content: &str) -> bool {
    trim_spaces(content).starts_with('[') && find_unquoted_char(content, ':', 0).is_some()
}

pub(super) fn is_key_value_content(content: &str) -> bool {
    find_unquoted_char(content, ':', 0).is_some()
}

pub(super) fn assert_expected_count(
    actual: usize,
    expected: f64,
    item_type: &str,
    line: &Line,
) -> Result<(), ConvertError> {
    if actual as f64 != expected {
        return Err(toon_error(
            line.line_number,
            format!(
                "Expected {} {}, but got {}",
                js_number_to_string(expected),
                item_type,
                actual
            ),
        ));
    }
    Ok(())
}

pub(super) fn validate_no_extra_list_items(
    next_line: Option<&Line>,
    item_depth: usize,
    expected_count: f64,
) -> Result<(), ConvertError> {
    if let Some(line) = next_line {
        if line.depth == item_depth && line.content.starts_with("- ") {
            return Err(toon_error(
                line.line_number,
                format!(
                    "Expected {} list-form items, but found more",
                    js_number_to_string(expected_count)
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_no_extra_tabular_rows(
    next_line: Option<&Line>,
    row_depth: usize,
    header: &Header,
) -> Result<(), ConvertError> {
    if let Some(line) = next_line {
        if line.depth == row_depth
            && !line.content.starts_with("- ")
            && is_data_row(&line.content, header.delimiter)
        {
            return Err(toon_error(
                line.line_number,
                format!(
                    "Expected {} tabular rows, but found more",
                    js_number_to_string(header.length)
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_no_blank_lines_in_range(
    start_line: Option<usize>,
    end_line: Option<usize>,
    blank_lines: &[BlankLine],
    context: &str,
) -> Result<(), ConvertError> {
    if let (Some(start), Some(end)) = (start_line, end_line) {
        if let Some(blank) = blank_lines
            .iter()
            .find(|blank| blank.line_number > start && blank.line_number < end)
        {
            return Err(toon_error(
                blank.line_number,
                format!(
                    "Blank lines inside {} are not allowed in strict mode",
                    context
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn is_data_row(content: &str, delimiter: char) -> bool {
    let colon_pos = find_unquoted_char(content, ':', 0);
    let delimiter_pos = find_unquoted_char(content, delimiter, 0);
    match colon_pos {
        None => true,
        Some(colon_pos) => match delimiter_pos {
            Some(delimiter_pos) if delimiter_pos < colon_pos => true,
            _ => false,
        },
    }
}
