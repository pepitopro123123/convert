//! TOON encoder: port of the `encode` path of `@toon-format/toon` v4.4.0 with
//! its default options (comma delimiter, indent size 2, no replacer/raw strings).

use super::value::{FieldNode, Val};
use crate::js_json::{js_number_to_string, js_ordered_entries};
use indexmap::IndexMap;

const INDENT_SIZE: usize = 2;

pub(super) fn encode_toon(value: &Val) -> String {
    let mut lines: Vec<String> = Vec::new();
    encode_json_value(value, 0, &mut lines);
    lines.join("\n")
}

fn indented_line(depth: usize, content: &str) -> String {
    format!("{}{}", " ".repeat(INDENT_SIZE * depth), content)
}

fn indented_list_item(depth: usize, content: &str) -> String {
    indented_line(depth, &format!("- {}", content))
}

fn is_boolean_or_null_literal(token: &str) -> bool {
    matches!(token, "true" | "false" | "null")
}

fn is_numeric_like(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut i = 0usize;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let digits_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == digits_start {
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

fn is_valid_unquoted_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    if !(bytes[0].is_ascii_alphabetic() || bytes[0] == b'_') {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'.')
}

fn is_safe_unquoted(value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    let first = value.chars().next().expect("non-empty");
    let last = value.chars().last().expect("non-empty");
    if first == ' ' || first == '\t' || last == ' ' || last == '\t' {
        return false;
    }
    if is_boolean_or_null_literal(value) || is_numeric_like(value) {
        return false;
    }
    if value.contains(':') {
        return false;
    }
    if value.contains('"') || value.contains('\\') {
        return false;
    }
    if value.chars().any(|c| matches!(c, '[' | ']' | '{' | '}')) {
        return false;
    }
    if value.chars().any(|c| (c as u32) <= 0x1F) {
        return false;
    }
    if value.contains(',') {
        return false;
    }
    if value.starts_with('-') {
        return false;
    }
    if value.starts_with('#') {
        return false;
    }
    true
}

fn escape_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) <= 0x1F => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn encode_string_literal(value: &str) -> String {
    if is_safe_unquoted(value) {
        value.to_string()
    } else {
        format!("\"{}\"", escape_string(value))
    }
}

fn encode_key(key: &str) -> String {
    if is_valid_unquoted_key(key) {
        key.to_string()
    } else {
        format!("\"{}\"", escape_string(key))
    }
}

fn encode_primitive(value: &Val) -> String {
    match value {
        Val::Null => "null".to_string(),
        Val::Bool(true) => "true".to_string(),
        Val::Bool(false) => "false".to_string(),
        Val::Number(number) => js_number_to_string(*number),
        Val::String(text) => encode_string_literal(text),
        _ => String::new(),
    }
}

fn encode_and_join_primitives(values: &[Val]) -> String {
    values
        .iter()
        .map(encode_primitive)
        .collect::<Vec<String>>()
        .join(",")
}

fn format_field_segment(fields: &[FieldNode]) -> String {
    fields
        .iter()
        .map(|field| {
            let mut out = encode_key(&field.name);
            if let Some(children) = &field.children {
                out.push('{');
                out.push_str(&format_field_segment(children));
                out.push('}');
            }
            out
        })
        .collect::<Vec<String>>()
        .join(",")
}

fn format_header(
    length: usize,
    key: Option<&str>,
    fields: Option<&[FieldNode]>,
    keyed: bool,
) -> String {
    let mut header = String::new();
    if let Some(key) = key {
        header.push_str(&encode_key(key));
    }
    header.push_str(&format!("[{}", length));
    if keyed {
        header.push(':');
    }
    header.push(']');
    if let Some(fields) = fields {
        header.push('{');
        header.push_str(&format_field_segment(fields));
        header.push('}');
    }
    header.push(':');
    header
}

fn is_encodable_primitive(value: &Val) -> bool {
    matches!(
        value,
        Val::Null | Val::Bool(_) | Val::Number(_) | Val::String(_)
    )
}

fn is_json_array(value: &Val) -> bool {
    matches!(value, Val::Array(_))
}

fn is_json_object(value: &Val) -> bool {
    matches!(value, Val::Object(_))
}

fn is_array_of_primitives(items: &[Val]) -> bool {
    items.is_empty() || items.iter().all(is_encodable_primitive)
}

fn is_array_of_arrays(items: &[Val]) -> bool {
    items.is_empty() || items.iter().all(is_json_array)
}

fn is_array_of_objects(items: &[Val]) -> bool {
    items.is_empty() || items.iter().all(is_json_object)
}

fn extract_tabular_fields(rows: &[&IndexMap<String, Val>]) -> Option<Vec<FieldNode>> {
    if rows.is_empty() {
        return None;
    }
    let first_keys: Vec<&String> = js_ordered_entries(rows[0].iter())
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    if first_keys.is_empty() {
        return None;
    }
    for row in rows {
        if row.len() != first_keys.len() {
            return None;
        }
        for key in &first_keys {
            if !row.contains_key(*key) {
                return None;
            }
        }
    }
    let mut field_nodes = Vec::with_capacity(first_keys.len());
    for key in first_keys {
        let values: Vec<&Val> = rows
            .iter()
            .map(|row| row.get(key).expect("checked key presence"))
            .collect();
        let node = classify_column(key.clone(), &values)?;
        field_nodes.push(node);
    }
    Some(field_nodes)
}

fn extract_tabular_fields_from_array(items: &[Val]) -> Option<Vec<FieldNode>> {
    if items.is_empty() {
        return None;
    }
    let mut rows: Vec<&IndexMap<String, Val>> = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Val::Object(obj) => rows.push(obj),
            _ => return None,
        }
    }
    extract_tabular_fields(&rows)
}

fn extract_keyed_tabular_fields(obj: &IndexMap<String, Val>) -> Option<Vec<FieldNode>> {
    let entries = js_ordered_entries(obj.iter());
    if entries.len() < 2 {
        return None;
    }
    let mut rows: Vec<&IndexMap<String, Val>> = Vec::with_capacity(entries.len());
    for (_, value) in &entries {
        match value {
            Val::Object(entry) if !entry.is_empty() => rows.push(entry),
            _ => return None,
        }
    }
    extract_tabular_fields(&rows)
}

fn classify_column(name: String, values: &[&Val]) -> Option<FieldNode> {
    if values.iter().all(|value| is_encodable_primitive(value)) {
        return Some(FieldNode {
            name,
            children: None,
        });
    }
    let mut objects: Vec<&IndexMap<String, Val>> = Vec::with_capacity(values.len());
    for value in values {
        match value {
            Val::Object(obj) if !obj.is_empty() => objects.push(obj),
            _ => return None,
        }
    }
    let children = extract_tabular_fields(&objects)?;
    Some(FieldNode {
        name,
        children: Some(children),
    })
}

fn collect_row_leaves(row: &IndexMap<String, Val>, fields: &[FieldNode]) -> Vec<Val> {
    let mut leaves = Vec::new();
    collect_leaf_values(row, fields, &mut leaves);
    leaves
}

fn collect_leaf_values(row: &IndexMap<String, Val>, fields: &[FieldNode], leaves: &mut Vec<Val>) {
    for field in fields {
        let value = row.get(&field.name).expect("tabular field present");
        if let Some(children) = &field.children {
            let nested = match value {
                Val::Object(obj) => obj,
                _ => panic!("tabular nested field is an object"),
            };
            collect_leaf_values(nested, children, leaves);
        } else {
            leaves.push(value.clone());
        }
    }
}

fn encode_json_value(value: &Val, depth: usize, lines: &mut Vec<String>) {
    if is_encodable_primitive(value) {
        let encoded = match value {
            Val::String(text) if text.starts_with('\u{FEFF}') => {
                format!("\"{}\"", escape_string(text))
            }
            _ => encode_primitive(value),
        };
        if !encoded.is_empty() {
            lines.push(encoded);
        }
        return;
    }
    match value {
        Val::Array(items) => encode_array_lines(None, items, depth, lines),
        Val::Object(obj) => {
            if let Some(fields) = extract_keyed_tabular_fields(obj) {
                encode_keyed_object_lines(None, obj, &fields, depth, lines);
            } else {
                let entries = js_ordered_entries(obj.iter());
                encode_object_entries_lines(&entries, depth, lines);
            }
        }
        _ => {}
    }
}

fn encode_object_entries_lines(entries: &[(&String, &Val)], depth: usize, lines: &mut Vec<String>) {
    for (key, value) in entries {
        encode_key_value_pair_lines(key, value, depth, lines);
    }
}

fn encode_key_value_pair_lines(key: &str, value: &Val, depth: usize, lines: &mut Vec<String>) {
    let encoded_key = encode_key(key);
    if is_encodable_primitive(value) {
        lines.push(indented_line(
            depth,
            &format!("{}: {}", encoded_key, encode_primitive(value)),
        ));
    } else if let Val::Array(items) = value {
        encode_array_lines(Some(key), items, depth, lines);
    } else if let Val::Object(obj) = value {
        if let Some(fields) = extract_keyed_tabular_fields(obj) {
            encode_keyed_object_lines(Some(key), obj, &fields, depth, lines);
            return;
        }
        lines.push(indented_line(depth, &format!("{}:", encoded_key)));
        if !obj.is_empty() {
            let entries = js_ordered_entries(obj.iter());
            encode_object_entries_lines(&entries, depth + 1, lines);
        }
    }
}

fn encode_keyed_object_lines(
    key: Option<&str>,
    value: &IndexMap<String, Val>,
    fields: &[FieldNode],
    depth: usize,
    lines: &mut Vec<String>,
) {
    let entries = js_ordered_entries(value.iter());
    lines.push(indented_line(
        depth,
        &format_header(entries.len(), key, Some(fields), true),
    ));
    encode_keyed_entry_rows_lines(&entries, fields, depth + 1, lines);
}

fn encode_keyed_entry_rows_lines(
    entries: &[(&String, &Val)],
    fields: &[FieldNode],
    depth: usize,
    lines: &mut Vec<String>,
) {
    for (entry_key, entry_value) in entries {
        let obj = match entry_value {
            Val::Object(obj) => obj,
            _ => panic!("keyed tabular entry is an object"),
        };
        let leaves = collect_row_leaves(obj, fields);
        lines.push(indented_line(
            depth,
            &format!(
                "{}: {}",
                encode_key(entry_key),
                encode_and_join_primitives(&leaves)
            ),
        ));
    }
}

fn encode_array_lines(key: Option<&str>, items: &[Val], depth: usize, lines: &mut Vec<String>) {
    if items.is_empty() {
        let line = match key {
            Some(key) => format!("{}: []", encode_key(key)),
            None => "[]".to_string(),
        };
        lines.push(indented_line(depth, &line));
        return;
    }
    if is_array_of_primitives(items) {
        lines.push(indented_line(depth, &encode_inline_array_line(items, key)));
        return;
    }
    if is_array_of_arrays(items) {
        if items.iter().all(|item| match item {
            Val::Array(arr) => is_array_of_primitives(arr),
            _ => false,
        }) {
            encode_array_of_arrays_as_list_items_lines(key, items, depth, lines);
            return;
        }
    }
    if is_array_of_objects(items) {
        if let Some(fields) = extract_tabular_fields_from_array(items) {
            encode_array_of_objects_as_tabular_lines(key, items, &fields, depth, lines);
        } else {
            encode_mixed_array_as_list_items_lines(key, items, depth, lines);
        }
        return;
    }
    encode_mixed_array_as_list_items_lines(key, items, depth, lines);
}

fn encode_array_of_arrays_as_list_items_lines(
    prefix: Option<&str>,
    values: &[Val],
    depth: usize,
    lines: &mut Vec<String>,
) {
    lines.push(indented_line(
        depth,
        &format_header(values.len(), prefix, None, false),
    ));
    for value in values {
        if let Val::Array(arr) = value {
            if is_array_of_primitives(arr) {
                let array_line = encode_inline_array_line(arr, None);
                lines.push(indented_list_item(depth + 1, &array_line));
            }
        }
    }
}

fn encode_inline_array_line(values: &[Val], prefix: Option<&str>) -> String {
    let header = format_header(values.len(), prefix, None, false);
    let joined = encode_and_join_primitives(values);
    if values.is_empty() {
        header
    } else {
        format!("{} {}", header, joined)
    }
}

fn encode_array_of_objects_as_tabular_lines(
    prefix: Option<&str>,
    rows: &[Val],
    fields: &[FieldNode],
    depth: usize,
    lines: &mut Vec<String>,
) {
    lines.push(indented_line(
        depth,
        &format_header(rows.len(), prefix, Some(fields), false),
    ));
    write_tabular_rows_lines(rows, fields, depth + 1, lines);
}

fn write_tabular_rows_lines(
    rows: &[Val],
    fields: &[FieldNode],
    depth: usize,
    lines: &mut Vec<String>,
) {
    for row in rows {
        if let Val::Object(obj) = row {
            let leaves = collect_row_leaves(obj, fields);
            lines.push(indented_line(depth, &encode_and_join_primitives(&leaves)));
        }
    }
}

fn encode_mixed_array_as_list_items_lines(
    prefix: Option<&str>,
    items: &[Val],
    depth: usize,
    lines: &mut Vec<String>,
) {
    lines.push(indented_line(
        depth,
        &format_header(items.len(), prefix, None, false),
    ));
    for item in items {
        encode_list_item_value_lines(item, depth + 1, lines);
    }
}

fn encode_object_as_list_item_lines(
    obj: &IndexMap<String, Val>,
    depth: usize,
    lines: &mut Vec<String>,
) {
    if obj.is_empty() {
        lines.push(indented_line(depth, "-"));
        return;
    }
    let entries = js_ordered_entries(obj.iter());
    let (first_key, first_value) = entries[0];
    let rest = &entries[1..];

    if let Val::Array(first_items) = first_value {
        if is_array_of_objects(first_items) {
            if let Some(fields) = extract_tabular_fields_from_array(first_items) {
                lines.push(indented_list_item(
                    depth,
                    &format_header(first_items.len(), Some(first_key), Some(&fields), false),
                ));
                write_tabular_rows_lines(first_items, &fields, depth + 2, lines);
                if !rest.is_empty() {
                    encode_object_entries_lines(rest, depth + 1, lines);
                }
                return;
            }
        }
    }
    if let Val::Object(first_obj) = first_value {
        if let Some(keyed_fields) = extract_keyed_tabular_fields(first_obj) {
            let keyed_entries = js_ordered_entries(first_obj.iter());
            lines.push(indented_list_item(
                depth,
                &format_header(
                    keyed_entries.len(),
                    Some(first_key),
                    Some(&keyed_fields),
                    true,
                ),
            ));
            encode_keyed_entry_rows_lines(&keyed_entries, &keyed_fields, depth + 2, lines);
            if !rest.is_empty() {
                encode_object_entries_lines(rest, depth + 1, lines);
            }
            return;
        }
    }

    let encoded_key = encode_key(first_key);
    if is_encodable_primitive(first_value) {
        lines.push(indented_list_item(
            depth,
            &format!("{}: {}", encoded_key, encode_primitive(first_value)),
        ));
    } else if let Val::Array(first_items) = first_value {
        if first_items.is_empty() {
            lines.push(indented_list_item(depth, &format!("{}: []", encoded_key)));
        } else if is_array_of_primitives(first_items) {
            lines.push(indented_list_item(
                depth,
                &format!(
                    "{}{}",
                    encoded_key,
                    encode_inline_array_line(first_items, None)
                ),
            ));
        } else {
            lines.push(indented_list_item(
                depth,
                &format!(
                    "{}{}",
                    encoded_key,
                    format_header(first_items.len(), None, None, false)
                ),
            ));
            for item in first_items {
                encode_list_item_value_lines(item, depth + 2, lines);
            }
        }
    } else if let Val::Object(first_obj) = first_value {
        lines.push(indented_list_item(depth, &format!("{}:", encoded_key)));
        if !first_obj.is_empty() {
            let entries = js_ordered_entries(first_obj.iter());
            encode_object_entries_lines(&entries, depth + 2, lines);
        }
    }
    if !rest.is_empty() {
        encode_object_entries_lines(rest, depth + 1, lines);
    }
}

fn encode_list_item_value_lines(value: &Val, depth: usize, lines: &mut Vec<String>) {
    if is_encodable_primitive(value) {
        lines.push(indented_list_item(depth, &encode_primitive(value)));
    } else if let Val::Array(items) = value {
        if is_array_of_primitives(items) {
            lines.push(indented_list_item(
                depth,
                &encode_inline_array_line(items, None),
            ));
        } else {
            lines.push(indented_list_item(
                depth,
                &format_header(items.len(), None, None, false),
            ));
            for item in items {
                encode_list_item_value_lines(item, depth + 1, lines);
            }
        }
    } else if let Val::Object(obj) = value {
        encode_object_as_list_item_lines(obj, depth, lines);
    }
}
