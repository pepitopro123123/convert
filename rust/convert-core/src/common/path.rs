//! Port of `src/common/path.ts`: virtual folder-path helpers for archive entries.

use super::strip_ext;

/// `joinPath(...parts)`: joins segments with `/`, skipping empty ones.
pub fn join_path(parts: &[&str]) -> String {
    parts
        .iter()
        .filter(|part| !part.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("/")
}

/// `filePath(file)`: the path of a file inside its container, folders included: `path/name`.
pub fn file_path(name: &str, path: Option<&str>) -> String {
    join_path(&[path.unwrap_or(""), name])
}

/// Result of [`split_path`]. `path` is absent for loose files.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SplitPath {
    /// File name with extension.
    pub name: String,
    /// Folder the file sits in, if any.
    pub path: Option<String>,
}

/// `splitPath(entryPath, parent?)`: splits a container entry path into a file name and folder.
/// Accepts `\` separators and drops empty, `.` and `..` segments.
pub fn split_path(entry_path: &str, parent: Option<&str>) -> SplitPath {
    let mut parts: Vec<&str> = entry_path
        .split(['\\', '/'])
        .filter(|p| !p.is_empty() && *p != "." && *p != "..")
        .collect();
    let name = parts.pop().unwrap_or(entry_path).to_string();
    let path = join_path(&[&[parent.unwrap_or("")], parts.as_slice()].concat());
    if path.is_empty() {
        SplitPath { name, path: None }
    } else {
        SplitPath {
            name,
            path: Some(path),
        }
    }
}

/// `extractedParent(archive, multiple)`: folder to extract an archive's entries into —
/// next to the archive itself, and in a folder named after it when several archives are
/// extracted together.
pub fn extracted_parent(
    archive_name: &str,
    archive_path: Option<&str>,
    multiple: bool,
) -> Option<String> {
    let sub = if multiple {
        strip_ext(archive_name)
    } else {
        ""
    };
    let joined = join_path(&[archive_path.unwrap_or(""), sub]);
    if joined.is_empty() {
        None
    } else {
        Some(joined)
    }
}
