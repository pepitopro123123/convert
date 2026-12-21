//! Headless conversion job used by the GUI worker thread.
//!
//! One [`FileOutcome`] is produced per input file: it holds the written output paths, the
//! executed format route, warnings and a user-facing error message when the conversion fails.
//! Keeping this separated from egui makes the whole pipeline unit-testable without a window.

use convert_cli::engine::{ConvertRequest, Engine};
use convert_cli::registry::Registry;
use convert_core::format_handler::FileData;
use convert_core::settings::ConvertOptions;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Options shared by every file of one conversion run.
#[derive(Debug, Clone)]
pub struct JobOptions {
    /// Target format short name, e.g. `toon` or `json`.
    pub target: String,
    /// Destination folder; `None` writes next to each input file.
    pub output_dir: Option<PathBuf>,
    /// Replace existing files instead of choosing `name (n).ext`.
    pub overwrite: bool,
}

/// A file written by the conversion job.
#[derive(Debug, Clone)]
pub struct OutputFile {
    pub path: PathBuf,
    pub size: usize,
    /// True when the natural output name already existed and a numbered name was used.
    pub renamed: bool,
}

/// Result for one input file.
#[derive(Debug, Clone)]
pub struct FileOutcome {
    pub name: String,
    /// Format short names along the executed path, e.g. `["json", "toon"]`.
    pub route: Vec<String>,
    pub outputs: Vec<OutputFile>,
    pub warnings: Vec<String>,
    pub error: Option<String>,
}

impl FileOutcome {
    pub fn is_ok(&self) -> bool {
        self.error.is_none()
    }
}

/// Messages sent from the worker thread to the UI.
pub enum WorkerMsg {
    Started(String),
    Done(FileOutcome),
    Finished,
}

/// Formats `bytes` for display in the file list (`1.50 KB`, `2.08 MB`, ...).
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        return format!("{bytes} B");
    }
    if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else if value >= 10.0 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.2} {}", UNITS[unit])
    }
}

/// `name.ext` -> `name (n).ext`, keeping any relative folder in `name`.
pub fn numbered_name(name: &str, n: u32) -> String {
    let path = Path::new(name);
    let Some(file_name) = path.file_name() else {
        return format!("{name} ({n})");
    };
    let file_name = Path::new(file_name);
    let stem = file_name
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| file_name.to_string_lossy().into_owned());
    let numbered = match file_name.extension() {
        Some(extension) => format!("{stem} ({n}).{}", extension.to_string_lossy()),
        None => format!("{stem} ({n})"),
    };
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            parent.join(numbered).to_string_lossy().into_owned()
        }
        _ => numbered,
    }
}

fn path_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// Picks `dir/name`, or the first free `dir/stem (n).ext` when it is already taken.
fn free_output_path(dir: &Path, name: &str, taken: &HashSet<String>) -> PathBuf {
    let base = dir.join(name);
    if !base.exists() && !taken.contains(&path_key(&base)) {
        return base;
    }
    for n in 1..=9999_u32 {
        let candidate = dir.join(numbered_name(name, n));
        if !candidate.exists() && !taken.contains(&path_key(&candidate)) {
            return candidate;
        }
    }
    base
}

/// Converts one file, writing its outputs, and reports the outcome (never panics on I/O or
/// conversion errors).
pub fn convert_one(input: &Path, options: &JobOptions) -> FileOutcome {
    let name = input
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| input.to_string_lossy().into_owned());
    let mut outcome = FileOutcome {
        name: name.clone(),
        route: Vec::new(),
        outputs: Vec::new(),
        warnings: Vec::new(),
        error: None,
    };

    let bytes = match std::fs::read(input) {
        Ok(bytes) => bytes,
        Err(error) => {
            outcome.error = Some(format!("Failed to read the file: {error}"));
            return outcome;
        }
    };

    let input_files = vec![FileData {
        name: name.clone(),
        path: None,
        bytes,
    }];
    let mut registry = Registry::new();
    let mut engine = Engine::new(&mut registry);
    let request = ConvertRequest {
        from: None,
        to: &options.target,
        handler: None,
        mime: None,
        settings: ConvertOptions::new(),
        simple_mode: false,
        strict_settings: false,
        debug: false,
    };
    let success = match engine.convert(&input_files, &name, &request) {
        Ok(success) => success,
        Err(message) => {
            outcome.error = Some(message);
            return outcome;
        }
    };
    outcome.warnings = engine.warnings.clone();
    outcome.route = success
        .path
        .iter()
        .map(|node| node.format.format.clone())
        .collect();
    drop(engine);

    let out_dir = options.output_dir.clone().unwrap_or_else(|| {
        input
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    });
    if let Err(error) = std::fs::create_dir_all(&out_dir) {
        outcome.error = Some(format!(
            "Failed to create the output folder \"{}\": {error}",
            out_dir.display()
        ));
        return outcome;
    }

    let mut batch_names: HashSet<String> = HashSet::new();
    let mut taken: HashSet<String> = HashSet::new();
    for file in &success.files {
        if !batch_names.insert(file.name.to_lowercase()) {
            outcome.error = Some(format!(
                "Conversion produced two files with the same name: \"{}\"",
                file.name
            ));
            return outcome;
        }
        let base_target = out_dir.join(&file.name);
        let target = if options.overwrite {
            base_target.clone()
        } else {
            free_output_path(&out_dir, &file.name, &taken)
        };
        if let Some(parent) = target.parent() {
            if !parent.as_os_str().is_empty() {
                if let Err(error) = std::fs::create_dir_all(parent) {
                    outcome.error = Some(format!(
                        "Failed to create the folder \"{}\": {error}",
                        parent.display()
                    ));
                    return outcome;
                }
            }
        }
        if let Err(error) = std::fs::write(&target, &file.bytes) {
            outcome.error = Some(format!("Failed to write \"{}\": {error}", target.display()));
            return outcome;
        }
        taken.insert(path_key(&target));
        outcome.outputs.push(OutputFile {
            path: target.clone(),
            size: file.bytes.len(),
            renamed: target != base_target,
        });
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "convert-gui-test-{}-{}-{}",
                std::process::id(),
                tag,
                id
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn numbered_name_keeps_extension_and_folder() {
        assert_eq!(numbered_name("report.tar.gz", 2), "report.tar (2).gz");
        assert_eq!(numbered_name("notes", 1), "notes (1)");
        assert_eq!(
            Path::new(&numbered_name("sub/photo.png", 3)),
            Path::new("sub").join("photo (3).png")
        );
    }

    #[test]
    fn format_size_uses_binary_units() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1024), "1.00 KB");
        assert_eq!(format_size(1536), "1.50 KB");
        assert_eq!(format_size(2 * 1024 * 1024 + 512 * 1024), "2.50 MB");
    }

    #[test]
    fn toon_to_json_next_to_input_and_renames_without_overwrite() {
        let dir = TempDir::new("toon-json");
        let input = dir.path().join("sample.toon");
        std::fs::write(&input, "name: Ada\nage: 30\n").unwrap();
        let existing = dir.path().join("sample.json");
        std::fs::write(&existing, "keep").unwrap();

        let options = JobOptions {
            target: "json".to_owned(),
            output_dir: None,
            overwrite: false,
        };
        let outcome = convert_one(&input, &options);
        assert!(outcome.is_ok(), "error: {:?}", outcome.error);
        assert_eq!(outcome.route, vec!["toon".to_owned(), "json".to_owned()]);
        assert_eq!(outcome.outputs.len(), 1);
        let output = &outcome.outputs[0];
        assert_eq!(output.path, dir.path().join("sample (1).json"));
        assert!(output.renamed);
        assert_eq!(std::fs::read_to_string(&existing).unwrap(), "keep");
        let written = std::fs::read_to_string(&output.path).unwrap();
        assert!(written.contains("\"name\"") && written.contains("\"Ada\""));
        assert!(written.contains("\"age\"") && written.contains("30"));

        let overwrite_outcome = convert_one(
            &input,
            &JobOptions {
                target: "json".to_owned(),
                output_dir: None,
                overwrite: true,
            },
        );
        assert!(overwrite_outcome.is_ok());
        assert!(!overwrite_outcome.outputs[0].renamed);
        assert_eq!(overwrite_outcome.outputs[0].path, existing);
        assert!(std::fs::read_to_string(&existing).unwrap().contains("Ada"));
    }

    #[test]
    fn custom_output_dir_is_created() {
        let dir = TempDir::new("custom-out");
        let input = dir.path().join("sample.toon");
        std::fs::write(&input, "name: Ada\n").unwrap();
        let out_dir = dir.path().join("nested").join("out");
        let outcome = convert_one(
            &input,
            &JobOptions {
                target: "json".to_owned(),
                output_dir: Some(out_dir.clone()),
                overwrite: false,
            },
        );
        assert!(outcome.is_ok(), "error: {:?}", outcome.error);
        assert_eq!(outcome.outputs[0].path, out_dir.join("sample.json"));
        assert!(out_dir.join("sample.json").is_file());
    }

    #[test]
    fn invalid_input_reports_error_without_writing() {
        let dir = TempDir::new("invalid");
        let input = dir.path().join("broken.toon");
        std::fs::write(&input, "a: 1\na: 2\n").unwrap();
        let outcome = convert_one(
            &input,
            &JobOptions {
                target: "json".to_owned(),
                output_dir: None,
                overwrite: false,
            },
        );
        assert!(!outcome.is_ok());
        assert!(outcome.outputs.is_empty());
        let message = outcome.error.unwrap_or_default();
        assert!(
            message.to_lowercase().contains("duplicate"),
            "unexpected error message: {message}"
        );
        assert!(!dir.path().join("broken.json").exists());
    }
}
