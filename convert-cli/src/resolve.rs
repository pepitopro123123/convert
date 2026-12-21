//! Format choice queries: name resolution (`--from`, `--to`) and file detection (`detect`).
//!
//! `detect_matches` mirrors the UI's `getMatchingFromFormats`: loose detection over all
//! from-choices, deduplicated by format identifier in match order (the first handler that
//! offers a format wins). Name resolution ranks exact identifier, short name, internal name,
//! extension, MIME type and finally loose substring matches; ties keep registration order.

use crate::registry::{FormatChoice, Registry};
use convert_core::detect_format::{FileLike, FormatMatch, detect_format_matches};
use convert_core::format_handler::{FileFormat, format_identifier, same_format};
use std::collections::HashSet;

/// Score of `format` for user query `query`; lower is better, `None` when it does not match.
///
/// 0 = exact identifier (`image/png(png)`), 1 = format short name, 2 = internal name,
/// 3 = extension (a leading dot on the query is ignored), 4 = MIME type, 5 = substring.
pub fn format_match_score(format: &FileFormat, query: &str) -> Option<u8> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let identifier = format!("{}({})", format.mime, format.format).to_lowercase();
    if identifier == q {
        return Some(0);
    }
    let short = format.format.to_lowercase();
    if short == q {
        return Some(1);
    }
    if format.internal.to_lowercase() == q {
        return Some(2);
    }
    let ext_query = q.trim_start_matches('.');
    if !ext_query.is_empty() && format.extension.to_lowercase().trim_start_matches('.') == ext_query
    {
        return Some(3);
    }
    let mime = format.mime.to_lowercase();
    if mime == q {
        return Some(4);
    }
    // Loose matching looks at the MIME media type only: parameter names such as `charset`
    // would otherwise make short queries like `rs` match every `text/plain; charset=...`
    // format.
    let media_type = mime.split(';').next().unwrap_or("").trim();
    let fields = [
        short,
        format.internal.to_lowercase(),
        format.extension.to_lowercase(),
        media_type.to_string(),
        format.name.to_lowercase(),
    ];
    if fields
        .iter()
        .any(|field| field.contains(&q) || (!ext_query.is_empty() && field.contains(ext_query)))
    {
        return Some(5);
    }
    None
}

/// Choices whose names match `query` in the best matching tier only (so `--to ico` resolves
/// to the format named `ico`, not to every format whose MIME type happens to contain `ico`).
/// Ties keep slice order, letting several handlers offering the same format be tried in turn.
pub fn resolve_choices(choices: &[FormatChoice], query: &str) -> Vec<FormatChoice> {
    let mut matched: Vec<(u8, usize, FormatChoice)> = choices
        .iter()
        .enumerate()
        .filter_map(|(index, choice)| {
            format_match_score(&choice.format, query).map(|score| (score, index, choice.clone()))
        })
        .collect();
    matched.sort_by_key(|(score, index, _)| (*score, *index));
    let best = matched.first().map(|(score, _, _)| *score);
    matched
        .into_iter()
        .take_while(|(score, _, _)| Some(*score) == best)
        .map(|(_, _, choice)| choice)
        .collect()
}

/// From-choices offered by the registry, optionally restricted to one handler.
pub fn from_choices(registry: &Registry, handler: Option<&str>) -> Vec<FormatChoice> {
    registry
        .from_choices()
        .into_iter()
        .filter(|choice| handler.is_none_or(|name| choice.handler_name == name))
        .collect()
}

/// To-choices offered by the registry, optionally restricted to one handler.
pub fn to_choices(registry: &Registry, handler: Option<&str>) -> Vec<FormatChoice> {
    registry
        .to_choices()
        .into_iter()
        .filter(|choice| handler.is_none_or(|name| choice.handler_name == name))
        .collect()
}

/// A format choice matched against a file name, with how well it matched.
#[derive(Debug, Clone)]
pub struct DetectedChoice {
    pub choice: FormatChoice,
    pub match_: FormatMatch,
}

/// Loose detection of `file` against `choices`, deduplicated by format identifier in match
/// order. Returns candidates best match first.
pub fn detect_matches(choices: &[FormatChoice], file: &FileLike) -> Vec<DetectedChoice> {
    let formats: Vec<FileFormat> = choices.iter().map(|choice| choice.format.clone()).collect();
    let matches = detect_format_matches(file, &formats, true);
    let mut seen: HashSet<String> = HashSet::new();
    let mut result = Vec::new();
    for entry in matches {
        if !seen.insert(format_identifier(&entry.format)) {
            continue;
        }
        if let Some(choice) = choices
            .iter()
            .find(|choice| same_format(Some(&choice.format), Some(&entry.format)))
        {
            result.push(DetectedChoice {
                choice: choice.clone(),
                match_: entry.match_,
            });
        }
    }
    result
}
