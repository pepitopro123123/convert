//! TOON decoder: port of the `decode` path of `@toon-format/toon` v4.4.0 with
//! its default options (`strict: true`, `indentSize: 2`, comma delimiter).
//!
//! The upstream decoder is a generator yielding JSON events that are fed into
//! `buildValueFromEvents`. Here the event builder is called directly by the
//! recursive decoder functions.

use super::decode_parse::{
    Header, assert_expected_count, count_leaf_fields, is_array_header_content, is_data_row,
    is_key_value_content, parse_array_header_line, parse_delimited_values, parse_key_token,
    parse_primitive_token, resolve_array_header, validate_no_blank_lines_in_range,
    validate_no_extra_list_items, validate_no_extra_tabular_rows,
};
use super::decode_scan::{Line, Reader, toon_error, trim_spaces};
use super::value::{FieldNode, Val};
use crate::errors::ConvertError;
use indexmap::IndexMap;
use std::collections::HashSet;

const DEFAULT_DELIMITER: char = ',';

// ---------------------------------------------------------------------------
// Event builder
// ---------------------------------------------------------------------------

enum Slot {
    Root,
    ObjectKey(String),
    ArrayIndex(usize),
}

enum Frame {
    Object {
        map: IndexMap<String, Val>,
        current_key: Option<String>,
        slot: Slot,
    },
    Array {
        items: Vec<Val>,
        slot: Slot,
    },
}

struct EventBuilder {
    stack: Vec<Frame>,
    root: Option<Val>,
}

impl EventBuilder {
    fn new() -> Self {
        Self {
            stack: Vec::new(),
            root: None,
        }
    }

    fn start_object(&mut self) -> Result<(), ConvertError> {
        let slot = if let Some(parent) = self.stack.last_mut() {
            match parent {
                Frame::Object {
                    map, current_key, ..
                } => {
                    let key = current_key.take().ok_or_else(|| {
                        ConvertError::general("Object startObject event without preceding key")
                    })?;
                    map.insert(key.clone(), Val::Null);
                    Slot::ObjectKey(key)
                }
                Frame::Array { items, .. } => {
                    let index = items.len();
                    items.push(Val::Null);
                    Slot::ArrayIndex(index)
                }
            }
        } else {
            Slot::Root
        };
        self.stack.push(Frame::Object {
            map: IndexMap::new(),
            current_key: None,
            slot,
        });
        Ok(())
    }

    fn end_object(&mut self) -> Result<(), ConvertError> {
        let frame = self
            .stack
            .pop()
            .ok_or_else(|| ConvertError::general("Unexpected endObject event"))?;
        let (map, slot) = match frame {
            Frame::Object { map, slot, .. } => (map, slot),
            Frame::Array { .. } => {
                return Err(ConvertError::general("Mismatched endObject event"));
            }
        };
        self.store(slot, Val::Object(map))
    }

    fn start_array(&mut self) -> Result<(), ConvertError> {
        let slot = if let Some(parent) = self.stack.last_mut() {
            match parent {
                Frame::Object {
                    map, current_key, ..
                } => {
                    let key = current_key.take().ok_or_else(|| {
                        ConvertError::general("Array startArray event without preceding key")
                    })?;
                    map.insert(key.clone(), Val::Null);
                    Slot::ObjectKey(key)
                }
                Frame::Array { items, .. } => {
                    let index = items.len();
                    items.push(Val::Null);
                    Slot::ArrayIndex(index)
                }
            }
        } else {
            Slot::Root
        };
        self.stack.push(Frame::Array {
            items: Vec::new(),
            slot,
        });
        Ok(())
    }

    fn end_array(&mut self) -> Result<(), ConvertError> {
        let frame = self
            .stack
            .pop()
            .ok_or_else(|| ConvertError::general("Unexpected endArray event"))?;
        let (items, slot) = match frame {
            Frame::Array { items, slot } => (items, slot),
            Frame::Object { .. } => {
                return Err(ConvertError::general("Mismatched endArray event"));
            }
        };
        self.store(slot, Val::Array(items))
    }

    fn store(&mut self, slot: Slot, value: Val) -> Result<(), ConvertError> {
        match slot {
            Slot::Root => {
                self.root = Some(value);
                Ok(())
            }
            Slot::ObjectKey(key) => match self.stack.last_mut() {
                Some(Frame::Object { map, .. }) => {
                    map.insert(key, value);
                    Ok(())
                }
                _ => Err(ConvertError::general("Value stored without parent object")),
            },
            Slot::ArrayIndex(index) => match self.stack.last_mut() {
                Some(Frame::Array { items, .. }) => {
                    items[index] = value;
                    Ok(())
                }
                _ => Err(ConvertError::general("Value stored without parent array")),
            },
        }
    }

    fn key(&mut self, key: String) -> Result<(), ConvertError> {
        let frame = self
            .stack
            .last_mut()
            .ok_or_else(|| ConvertError::general("Key event outside of object context"))?;
        match frame {
            Frame::Object { current_key, .. } => {
                *current_key = Some(key);
                Ok(())
            }
            Frame::Array { .. } => {
                Err(ConvertError::general("Key event outside of object context"))
            }
        }
    }

    fn primitive(&mut self, value: Val) -> Result<(), ConvertError> {
        if self.stack.is_empty() {
            self.root = Some(value);
            return Ok(());
        }
        match self.stack.last_mut().expect("checked non-empty") {
            Frame::Object {
                map, current_key, ..
            } => {
                let key = current_key.take().ok_or_else(|| {
                    ConvertError::general("Primitive event without preceding key in object")
                })?;
                map.insert(key, value);
                Ok(())
            }
            Frame::Array { items, .. } => {
                items.push(value);
                Ok(())
            }
        }
    }

    fn finish(self) -> Result<Val, ConvertError> {
        if !self.stack.is_empty() {
            return Err(ConvertError::general(
                "Incomplete event stream: unclosed objects or arrays",
            ));
        }
        self.root
            .ok_or_else(|| ConvertError::general("No root value built from events"))
    }
}

// ---------------------------------------------------------------------------
// Decoder
// ---------------------------------------------------------------------------

pub(super) fn decode_toon(input: &str) -> Result<Val, ConvertError> {
    let mut reader = Reader::new(input);
    let mut builder = EventBuilder::new();
    decode_document(&mut reader, &mut builder)?;
    builder.finish()
}

/// `withLine(line, fn)`: wraps non-`ToonDecodeError` errors as a `ToonDecodeError`
/// carrying the line prefix, leaving already-prefixed decode errors untouched.
fn with_line<T>(line: &Line, result: Result<T, ConvertError>) -> Result<T, ConvertError> {
    match result {
        Ok(value) => Ok(value),
        Err(error @ ConvertError::ToonDecodeError(_)) => Err(error),
        Err(error) => Err(toon_error(line.line_number, error.message())),
    }
}

fn over_indented_line_error(line: &Line, expected_depth: usize) -> ConvertError {
    toon_error(
        line.line_number,
        format!(
            "Over-indented line: expected depth {}, but found {}",
            expected_depth, line.depth
        ),
    )
}

fn assert_no_depth_jump(first_nested_line: &Line, parent_depth: usize) -> Result<(), ConvertError> {
    if first_nested_line.depth > parent_depth + 1 {
        return Err(toon_error(
            first_nested_line.line_number,
            format!(
                "Indentation depth jump: expected depth {}, but found {}",
                parent_depth + 1,
                first_nested_line.depth
            ),
        ));
    }
    Ok(())
}

fn keyless_keyed_error(line: &Line) -> ConvertError {
    toon_error(
        line.line_number,
        "Keyless keyed header is only valid at the document root",
    )
}

fn keyless_header_error(line: &Line) -> ConvertError {
    toon_error(
        line.line_number,
        "Keyless array header is only valid at the document root or as a list item",
    )
}

fn keyless_fields_header_error(line: &Line) -> ConvertError {
    toon_error(
        line.line_number,
        "Keyless header with a field list is only valid at the document root",
    )
}

fn assert_no_duplicate_key(
    key: &str,
    line: &Line,
    seen_keys: &mut HashSet<String>,
) -> Result<(), ConvertError> {
    if seen_keys.contains(key) {
        return Err(toon_error(
            line.line_number,
            format!("Duplicate sibling key \"{}\"", key),
        ));
    }
    seen_keys.insert(key.to_string());
    Ok(())
}

fn resolve_header_on_line(
    line: &Line,
    content: &str,
) -> Result<Option<super::decode_parse::ResolvedHeader>, ConvertError> {
    with_line(
        line,
        parse_array_header_line(content, DEFAULT_DELIMITER).and_then(resolve_array_header),
    )
}

fn assert_fully_consumed(reader: &mut Reader) -> Result<(), ConvertError> {
    if let Some(line) = reader.peek_line()? {
        return Err(toon_error(
            line.line_number,
            "Unexpected content after the document root",
        ));
    }
    Ok(())
}

fn decode_document(reader: &mut Reader, builder: &mut EventBuilder) -> Result<(), ConvertError> {
    let first = match reader.peek_line()? {
        Some(line) => line,
        None => {
            builder.start_object()?;
            builder.end_object()?;
            return Ok(());
        }
    };
    if first.depth != 0 {
        return Err(over_indented_line_error(&first, 0));
    }
    if trim_spaces(&first.content) == "[]" {
        reader.read_line()?;
        builder.start_array()?;
        builder.end_array()?;
        assert_fully_consumed(reader)?;
        return Ok(());
    }
    if is_array_header_content(&first.content) {
        let header_info = resolve_header_on_line(&first, &first.content)?;
        if let Some(info) = header_info {
            reader.read_line()?;
            decode_array_from_header(
                &info.header,
                info.inline_values.as_deref(),
                reader,
                0,
                &first,
                builder,
            )?;
            assert_fully_consumed(reader)?;
            return Ok(());
        }
    }
    reader.read_line()?;
    let following = reader.peek_line()?;
    if following.is_none() && !is_key_value_content(&first.content) {
        let value = with_line(&first, parse_primitive_token(&first.content))?;
        builder.primitive(value)?;
        return Ok(());
    }
    let following_at_root = following
        .as_ref()
        .map(|line| line.depth == 0)
        .unwrap_or(false);
    if !is_key_value_content(&first.content) && following_at_root {
        return Err(toon_error(
            first.line_number,
            "Top-level document must start with a key-value or array-header line",
        ));
    }
    let mut root_seen_keys = HashSet::new();
    builder.start_object()?;
    decode_key_value(&first, reader, 0, &mut root_seen_keys, builder)?;
    loop {
        let line = match reader.peek_line()? {
            Some(line) => line,
            None => break,
        };
        if line.depth != 0 {
            return Err(over_indented_line_error(&line, 0));
        }
        reader.read_line()?;
        decode_key_value(&line, reader, 0, &mut root_seen_keys, builder)?;
    }
    builder.end_object()?;
    Ok(())
}

fn decode_key_value(
    line: &Line,
    reader: &mut Reader,
    base_depth: usize,
    seen_keys: &mut HashSet<String>,
    builder: &mut EventBuilder,
) -> Result<(), ConvertError> {
    let content = &line.content;
    let array_header = resolve_header_on_line(line, content)?;
    if let Some(info) = array_header {
        if let Some(key) = &info.header.key {
            assert_no_duplicate_key(key, line, seen_keys)?;
            builder.key(key.clone())?;
            decode_array_from_header(
                &info.header,
                info.inline_values.as_deref(),
                reader,
                base_depth,
                line,
                builder,
            )?;
            return Ok(());
        }
        return Err(if info.header.keyed {
            keyless_keyed_error(line)
        } else {
            keyless_header_error(line)
        });
    }
    let (key, end) = with_line(line, parse_key_token(content, 0))?;
    let rest = trim_spaces(&content[end..]).to_string();
    assert_no_duplicate_key(&key, line, seen_keys)?;
    builder.key(key)?;
    if rest.is_empty() {
        let next_line = reader.peek_line()?;
        if let Some(next) = &next_line {
            if next.depth > base_depth {
                assert_no_depth_jump(next, base_depth)?;
                builder.start_object()?;
                decode_object_fields(reader, base_depth + 1, builder)?;
                builder.end_object()?;
                return Ok(());
            }
        }
        builder.start_object()?;
        builder.end_object()?;
        return Ok(());
    }
    if rest == "[]" {
        builder.start_array()?;
        builder.end_array()?;
        return Ok(());
    }
    let value = with_line(line, parse_primitive_token(&rest))?;
    builder.primitive(value)?;
    Ok(())
}

fn decode_object_fields(
    reader: &mut Reader,
    base_depth: usize,
    builder: &mut EventBuilder,
) -> Result<(), ConvertError> {
    let mut computed_depth: Option<usize> = None;
    let mut seen_keys = HashSet::new();
    loop {
        let line = match reader.peek_line()? {
            Some(line) => line,
            None => break,
        };
        if line.depth < base_depth {
            break;
        }
        let depth = match computed_depth {
            Some(depth) => depth,
            None => {
                computed_depth = Some(line.depth);
                line.depth
            }
        };
        if line.depth != depth {
            return Err(over_indented_line_error(&line, depth));
        }
        reader.read_line()?;
        decode_key_value(&line, reader, depth, &mut seen_keys, builder)?;
    }
    Ok(())
}

fn scope_content_depth(reader: &mut Reader, base_depth: usize) -> Result<usize, ConvertError> {
    let first = match reader.peek_line()? {
        Some(line) => line,
        None => return Ok(base_depth + 1),
    };
    if first.depth <= base_depth + 1 {
        return Ok(base_depth + 1);
    }
    assert_no_depth_jump(&first, base_depth)?;
    Ok(first.depth)
}

fn decode_array_from_header(
    header: &Header,
    inline_values: Option<&str>,
    reader: &mut Reader,
    base_depth: usize,
    header_line: &Line,
    builder: &mut EventBuilder,
) -> Result<(), ConvertError> {
    if header.keyed {
        return decode_keyed_object(header, reader, base_depth, header_line, builder);
    }
    builder.start_array()?;
    if let Some(inline_values) = inline_values {
        decode_inline_primitive_array(header, inline_values, header_line, builder)?;
        builder.end_array()?;
        return Ok(());
    }
    if let Some(fields) = &header.fields {
        if !fields.is_empty() {
            decode_tabular_array(header, fields, reader, base_depth, header_line, builder)?;
            builder.end_array()?;
            return Ok(());
        }
    }
    decode_list_array(header, reader, base_depth, header_line, builder)?;
    builder.end_array()?;
    Ok(())
}

fn map_row_values_to_primitives(values: &[String]) -> Result<Vec<Val>, ConvertError> {
    values
        .iter()
        .map(|value| parse_primitive_token(value))
        .collect()
}

fn decode_inline_primitive_array(
    header: &Header,
    inline_values: &str,
    header_line: &Line,
    builder: &mut EventBuilder,
) -> Result<(), ConvertError> {
    let values = with_line(
        header_line,
        Ok(parse_delimited_values(inline_values, header.delimiter)),
    )?;
    let primitives = with_line(header_line, map_row_values_to_primitives(&values))?;
    assert_expected_count(
        primitives.len(),
        header.length,
        "inline-form values",
        header_line,
    )?;
    for primitive in primitives {
        builder.primitive(primitive)?;
    }
    Ok(())
}

fn yield_object_from_fields(
    fields: &[FieldNode],
    primitives: &[Val],
    cell_index: &mut usize,
    builder: &mut EventBuilder,
) -> Result<(), ConvertError> {
    builder.start_object()?;
    for node in fields {
        builder.key(node.name.clone())?;
        if let Some(children) = &node.children {
            yield_object_from_fields(children, primitives, cell_index, builder)?;
        } else {
            let value = primitives
                .get(*cell_index)
                .cloned()
                .ok_or_else(|| ConvertError::general("Missing primitive for object field"))?;
            *cell_index += 1;
            builder.primitive(value)?;
        }
    }
    builder.end_object()?;
    Ok(())
}

fn decode_keyed_object(
    header: &Header,
    reader: &mut Reader,
    base_depth: usize,
    header_line: &Line,
    builder: &mut EventBuilder,
) -> Result<(), ConvertError> {
    let fields = header
        .fields
        .as_ref()
        .expect("keyed header always carries a field list");
    let entry_depth = scope_content_depth(reader, base_depth)?;
    let leaf_field_count = count_leaf_fields(fields);
    let mut seen_entry_keys = HashSet::new();
    let mut entry_count: usize = 0;
    let mut start_line: Option<usize> = None;
    let mut end_line: Option<usize> = None;
    let mut last_entry_line = header_line.clone();
    builder.start_object()?;
    loop {
        let line = match reader.peek_line()? {
            Some(line) => line,
            None => break,
        };
        if line.depth <= base_depth {
            break;
        }
        if line.depth != entry_depth {
            return Err(over_indented_line_error(&line, entry_depth));
        }
        if super::decode_scan::find_unquoted_char(&line.content, ':', 0).is_none() {
            return Err(toon_error(
                line.line_number,
                "Expected entry row inside keyed tabular object",
            ));
        }
        reader.read_line()?;
        if start_line.is_none() {
            start_line = Some(line.line_number);
        }
        end_line = Some(line.line_number);
        last_entry_line = line.clone();
        let (key, end) = with_line(&line, parse_key_token(&line.content, 0))?;
        assert_no_duplicate_key(&key, &line, &mut seen_entry_keys)?;
        builder.key(key)?;
        let cells_content = trim_spaces(&line.content[end..]);
        let values = if cells_content.is_empty() {
            Vec::new()
        } else {
            with_line(
                &line,
                Ok(parse_delimited_values(cells_content, header.delimiter)),
            )?
        };
        assert_expected_count(
            values.len(),
            leaf_field_count as f64,
            "keyed entry cells",
            &line,
        )?;
        let primitives = with_line(&line, map_row_values_to_primitives(&values))?;
        let mut cell_index = 0usize;
        yield_object_from_fields(fields, &primitives, &mut cell_index, builder)?;
        entry_count += 1;
    }
    assert_expected_count(
        entry_count,
        header.length,
        "keyed entries",
        &last_entry_line,
    )?;
    validate_no_blank_lines_in_range(
        start_line,
        end_line,
        &reader.scan_state.blank_lines,
        "keyed tabular object",
    )?;
    builder.end_object()?;
    Ok(())
}

fn decode_tabular_array(
    header: &Header,
    fields: &[FieldNode],
    reader: &mut Reader,
    base_depth: usize,
    header_line: &Line,
    builder: &mut EventBuilder,
) -> Result<(), ConvertError> {
    let row_depth = scope_content_depth(reader, base_depth)?;
    let mut row_count: usize = 0;
    let mut start_line: Option<usize> = None;
    let mut end_line: Option<usize> = None;
    let mut last_row_line = header_line.clone();
    while (row_count as f64) < header.length {
        let line = match reader.peek_line()? {
            Some(line) => line,
            None => break,
        };
        if line.depth <= base_depth {
            break;
        }
        if line.depth != row_depth {
            return Err(over_indented_line_error(&line, row_depth));
        }
        if !is_data_row(&line.content, header.delimiter) {
            break;
        }
        if start_line.is_none() {
            start_line = Some(line.line_number);
        }
        end_line = Some(line.line_number);
        last_row_line = line.clone();
        reader.read_line()?;
        let values = with_line(
            &line,
            Ok(parse_delimited_values(&line.content, header.delimiter)),
        )?;
        assert_expected_count(
            values.len(),
            count_leaf_fields(fields) as f64,
            "tabular row values",
            &line,
        )?;
        let primitives = with_line(&line, map_row_values_to_primitives(&values))?;
        let mut cell_index = 0usize;
        yield_object_from_fields(fields, &primitives, &mut cell_index, builder)?;
        row_count += 1;
    }
    assert_expected_count(row_count, header.length, "tabular rows", &last_row_line)?;
    validate_no_blank_lines_in_range(
        start_line,
        end_line,
        &reader.scan_state.blank_lines,
        "tabular array",
    )?;
    let next_line = reader.peek_line()?;
    validate_no_extra_tabular_rows(next_line.as_ref(), row_depth, header)?;
    Ok(())
}

fn decode_list_array(
    header: &Header,
    reader: &mut Reader,
    base_depth: usize,
    header_line: &Line,
    builder: &mut EventBuilder,
) -> Result<(), ConvertError> {
    let item_depth = scope_content_depth(reader, base_depth)?;
    let mut item_count: usize = 0;
    let mut start_line: Option<usize> = None;
    let mut end_line: Option<usize> = None;
    let mut last_item_line = header_line.clone();
    while (item_count as f64) < header.length {
        let line = match reader.peek_line()? {
            Some(line) => line,
            None => break,
        };
        if line.depth <= base_depth {
            break;
        }
        if line.depth != item_depth {
            return Err(over_indented_line_error(&line, item_depth));
        }
        if !(line.content.starts_with("- ") || line.content == "-") {
            break;
        }
        if start_line.is_none() {
            start_line = Some(line.line_number);
        }
        end_line = Some(line.line_number);
        last_item_line = line.clone();
        decode_list_item(reader, item_depth, builder)?;
        if let Some(last_consumed) = &reader.last_line {
            end_line = Some(last_consumed.line_number);
            last_item_line = last_consumed.clone();
        }
        item_count += 1;
    }
    assert_expected_count(
        item_count,
        header.length,
        "list-form items",
        &last_item_line,
    )?;
    validate_no_blank_lines_in_range(
        start_line,
        end_line,
        &reader.scan_state.blank_lines,
        "list-form array",
    )?;
    let next_line = reader.peek_line()?;
    validate_no_extra_list_items(next_line.as_ref(), item_depth, header.length)?;
    Ok(())
}

fn decode_list_item(
    reader: &mut Reader,
    base_depth: usize,
    builder: &mut EventBuilder,
) -> Result<(), ConvertError> {
    let line = reader
        .read_line()?
        .ok_or_else(|| ConvertError::general("Expected list item"))?;
    if line.content == "-" {
        builder.start_object()?;
        builder.end_object()?;
        return Ok(());
    }
    let after_hyphen: String = match line.content.strip_prefix("- ") {
        Some(rest) => rest.trim_start_matches(' ').to_string(),
        None => {
            return Err(toon_error(
                line.line_number,
                "Expected list item to start with \"- \"",
            ));
        }
    };
    if trim_spaces(&after_hyphen).is_empty() {
        builder.start_object()?;
        builder.end_object()?;
        return Ok(());
    }
    if trim_spaces(&after_hyphen) == "[]" {
        builder.start_array()?;
        builder.end_array()?;
        return Ok(());
    }
    let item_line = Line {
        content: after_hyphen.clone(),
        ..line.clone()
    };
    if is_array_header_content(&after_hyphen) {
        let array_header = resolve_header_on_line(&item_line, &after_hyphen)?;
        if let Some(info) = array_header {
            if info.header.keyed || info.header.fields.is_some() {
                return Err(if info.header.keyed {
                    keyless_keyed_error(&item_line)
                } else {
                    keyless_fields_header_error(&item_line)
                });
            }
            decode_array_from_header(
                &info.header,
                info.inline_values.as_deref(),
                reader,
                base_depth,
                &item_line,
                builder,
            )?;
            return Ok(());
        }
    }
    let header_info = resolve_header_on_line(&item_line, &after_hyphen)?;
    if let Some(info) = header_info {
        if info.header.key.is_some() && info.header.fields.is_some() {
            let header = info.header;
            let header_key = header.key.clone().expect("checked key");
            let mut seen_keys = HashSet::new();
            seen_keys.insert(header_key.clone());
            builder.start_object()?;
            builder.key(header_key)?;
            decode_array_from_header(
                &header,
                info.inline_values.as_deref(),
                reader,
                base_depth + 1,
                &item_line,
                builder,
            )?;
            follow_sibling_fields(reader, base_depth + 1, &mut seen_keys, builder)?;
            builder.end_object()?;
            return Ok(());
        }
    }
    if is_key_value_content(&after_hyphen) {
        let mut seen_keys = HashSet::new();
        builder.start_object()?;
        decode_key_value(&item_line, reader, base_depth + 1, &mut seen_keys, builder)?;
        follow_sibling_fields(reader, base_depth + 1, &mut seen_keys, builder)?;
        builder.end_object()?;
        return Ok(());
    }
    let value = with_line(&item_line, parse_primitive_token(&after_hyphen))?;
    builder.primitive(value)?;
    Ok(())
}

fn follow_sibling_fields(
    reader: &mut Reader,
    follow_depth: usize,
    seen_keys: &mut HashSet<String>,
    builder: &mut EventBuilder,
) -> Result<(), ConvertError> {
    loop {
        let next_line = match reader.peek_line()? {
            Some(line) => line,
            None => break,
        };
        if next_line.depth < follow_depth {
            break;
        }
        if next_line.depth != follow_depth {
            return Err(over_indented_line_error(&next_line, follow_depth));
        }
        reader.read_line()?;
        decode_key_value(&next_line, reader, follow_depth, seen_keys, builder)?;
    }
    Ok(())
}
