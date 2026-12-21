//! Port of `src/detectFormat.ts`: ranks formats for a file by exact, extension, MIME and loose match.

use crate::common::get_ext;
use crate::format_handler::FileFormat;
use crate::normalize_mime::normalize_mime_type;
use serde::{Deserialize, Serialize};

mod mime_table {
    include!("mime_table.rs");
}
use mime_table::lookup_extension;

/// Anything with a name: a browser `File` or a `FileData`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FileLike {
    /// File name (may include folders, as browser `File.name` usually does not).
    pub name: String,
    /// MIME type reported by the browser, if any (`file.type`).
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
}

impl FileLike {
    /// A file with only a name.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            mime_type: None,
        }
    }

    /// A file with a name and a reported MIME type.
    pub fn with_type(name: impl Into<String>, mime_type: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            mime_type: Some(mime_type.into()),
        }
    }
}

/// How well a format matched, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FormatMatch {
    Exact,
    Extension,
    Mime,
    Loose,
}

impl FormatMatch {
    /// Position in `MATCH_ORDER`.
    pub fn rank(self) -> usize {
        match self {
            Self::Exact => 0,
            Self::Extension => 1,
            Self::Mime => 2,
            Self::Loose => 3,
        }
    }
}

/// `MATCH_ORDER`: best match first.
pub const MATCH_ORDER: [FormatMatch; 4] = [
    FormatMatch::Exact,
    FormatMatch::Extension,
    FormatMatch::Mime,
    FormatMatch::Loose,
];

/// These containers are often mislabeled as each other.
const MIME_ALIASES: [&[&str]; 1] = [&["video/mp4", "video/quicktime"]];

/// A port of `mime@4.1.2`'s `getType(path)` against the package's own extension→type table.
///
/// Returns the MIME type for the extension after the last dot of the last path segment,
/// or `None` for unknown extensions and for names without an extension inside a folder.
pub fn mime_get_type(path: &str) -> Option<&'static str> {
    // const last = path.replace(/^.*[/\\]/s, '').toLowerCase();
    let basename = match path.rfind(['/', '\\']) {
        Some(index) => &path[index + 1..],
        None => path,
    };
    let last = basename.to_lowercase();
    // const ext = last.replace(/^.*\./s, '').toLowerCase();
    let ext = match last.rfind('.') {
        Some(index) => &last[index + 1..],
        None => last.as_str(),
    };
    let path_len = path.encode_utf16().count() as i64;
    let last_len = last.encode_utf16().count() as i64;
    let ext_len = ext.encode_utf16().count() as i64;
    let has_path = last_len < path_len;
    let has_dot = ext_len < last_len - 1;
    if !has_dot && has_path {
        return None;
    }
    lookup_extension(ext)
}

fn set_add(set: &mut Vec<String>, value: &str) {
    if !set.iter().any(|existing| existing == value) {
        set.push(value.to_string());
    }
}

/// Normalized MIME type guesses from the file's own type, its name and its extension.
/// Insertion order matches the JS `Set`.
pub fn get_mime_candidates(file: &FileLike) -> Vec<String> {
    let mut set: Vec<String> = Vec::new();
    if let Some(raw) = &file.mime_type {
        let raw = raw.trim();
        if !raw.is_empty() {
            set_add(&mut set, normalize_mime_type(raw));
        }
    }
    if let Some(from_name) = mime_get_type(&file.name) {
        set_add(&mut set, normalize_mime_type(from_name));
    }
    for aliases in MIME_ALIASES {
        if aliases.iter().any(|alias| set.iter().any(|s| s == alias)) {
            for alias in aliases {
                set_add(&mut set, alias);
            }
        }
    }
    set
}

fn match_format(
    format: &FileFormat,
    ext: &str,
    mimes: &[String],
    loose: bool,
) -> Option<FormatMatch> {
    let same_ext = !ext.is_empty() && format.extension.to_lowercase() == ext;
    let same_mime = mimes.iter().any(|mime| mime == &format.mime);
    if same_ext && same_mime {
        return Some(FormatMatch::Exact);
    }
    if same_ext {
        return Some(FormatMatch::Extension);
    }
    if same_mime {
        return Some(FormatMatch::Mime);
    }
    if loose && !ext.is_empty() {
        let fields = [&format.extension, &format.format, &format.internal];
        if fields
            .iter()
            .any(|field| field.to_lowercase().contains(ext))
        {
            return Some(FormatMatch::Loose);
        }
    }
    None
}

/// One format that matched a file, with how well it matched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FormatMatchEntry {
    pub format: FileFormat,
    #[serde(rename = "match")]
    pub match_: FormatMatch,
}

/// Lists the formats a file could be, best match first. Formats with the same match quality
/// keep their input order, so handler priority is preserved.
///
/// `loose`: also match formats whose extension, short name or internal name merely contain
/// the file's extension. Good for suggestions, too broad for deciding what a file is.
pub fn detect_format_matches(
    file: &FileLike,
    formats: &[FileFormat],
    loose: bool,
) -> Vec<FormatMatchEntry> {
    let ext = get_ext(&file.name).to_lowercase();
    let mimes = get_mime_candidates(file);
    let mut matches: Vec<FormatMatchEntry> = Vec::new();
    for format in formats {
        if let Some(m) = match_format(format, &ext, &mimes, loose) {
            matches.push(FormatMatchEntry {
                format: format.clone(),
                match_: m,
            });
        }
    }
    // Array.prototype.toSorted is stable.
    matches.sort_by_key(|entry| entry.match_.rank());
    matches
}

/// The formats a file most likely is: only the best matches found.
///
/// Note: the source reads `matches[0].match` unconditionally and throws when nothing matched;
/// this port returns an empty list in that case instead.
pub fn detect_formats(file: &FileLike, formats: &[FileFormat]) -> Vec<FileFormat> {
    let matches = detect_format_matches(file, formats, false);
    let Some(best) = matches.first().map(|m| m.match_) else {
        return Vec::new();
    };
    matches
        .into_iter()
        .filter(|m| m.match_ == best)
        .map(|m| m.format)
        .collect()
}
