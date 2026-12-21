//! Port of `src/Formats.ts`: categories and the shared table of format definitions.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// `Category` from `src/Formats.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Image,
    Vector,
    Video,
    Audio,
    Text,
    Data,
    Code,
    Document,
    Spreadsheet,
    Presentation,
    Archive,
    Font,
    Model,
    Database,
}

impl Category {
    /// All categories in the source's declaration order.
    pub const ALL: [Category; 14] = [
        Category::Image,
        Category::Vector,
        Category::Video,
        Category::Audio,
        Category::Text,
        Category::Data,
        Category::Code,
        Category::Document,
        Category::Spreadsheet,
        Category::Presentation,
        Category::Archive,
        Category::Font,
        Category::Model,
        Category::Database,
    ];

    /// The lower-case string of `Category`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Vector => "vector",
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Text => "text",
            Self::Data => "data",
            Self::Code => "code",
            Self::Document => "document",
            Self::Spreadsheet => "spreadsheet",
            Self::Presentation => "presentation",
            Self::Archive => "archive",
            Self::Font => "font",
            Self::Model => "model",
            Self::Database => "database",
        }
    }
}

impl fmt::Display for Category {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Category {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Category::ALL
            .into_iter()
            .find(|c| c.as_str() == value)
            .ok_or_else(|| format!("unknown category: {value}"))
    }
}

/// `isCategory(value)` from `src/Formats.ts`.
pub fn is_category(value: &str) -> bool {
    Category::ALL.iter().any(|c| c.as_str() == value)
}

/// `category: CategoryType[] | CategoryType` — keeps the distinction of the source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FormatCategory {
    Single(Category),
    Multiple(Vec<Category>),
}

impl FormatCategory {
    /// The categories as a list (what `Array.isArray(c) ? c : [c]` gives in JS).
    pub fn to_vec(&self) -> Vec<Category> {
        match self {
            Self::Single(c) => vec![*c],
            Self::Multiple(cs) => cs.clone(),
        }
    }

    /// Whether the format belongs to `category`.
    pub fn contains(&self, category: Category) -> bool {
        match self {
            Self::Single(c) => *c == category,
            Self::Multiple(cs) => cs.contains(&category),
        }
    }

    /// Whether the format belongs to no category.
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Multiple(cs) if cs.is_empty())
    }
}

impl From<Category> for FormatCategory {
    fn from(value: Category) -> Self {
        Self::Single(value)
    }
}

impl From<Vec<Category>> for FormatCategory {
    fn from(value: Vec<Category>) -> Self {
        Self::Multiple(value)
    }
}

/// `IFormatDefinition` from `src/FormatHandler.ts`: the basic info of a file format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatDefinition {
    /// Format description (long name) for displaying to the user.
    pub name: String,
    /// Short, "formal" name for displaying to the user and telling apart formats with the same MIME type.
    pub format: String,
    /// File extension.
    pub extension: String,
    /// MIME type.
    pub mime: String,
    /// Category for grouping formats.
    pub category: FormatCategory,
}

/// Alias for the interface name in `src/FormatHandler.ts`.
pub type IFormatDefinition = FormatDefinition;

impl FormatDefinition {
    /// `new FormatDefinition(name, format, extension, mime, category)`.
    pub fn new(
        name: impl Into<String>,
        format: impl Into<String>,
        extension: impl Into<String>,
        mime: impl Into<String>,
        category: impl Into<FormatCategory>,
    ) -> Self {
        Self {
            name: name.into(),
            format: format.into(),
            extension: extension.into(),
            mime: mime.into(),
            category: category.into(),
        }
    }
}

mod table {
    include!("formats_table.rs");
}
pub use table::*;

/// `SpecialFormats` from `src/Formats.ts`.
pub mod special_formats {
    use super::{FormatCategory, FormatDefinition};

    /// Placeholder for any format being accepted or produced.
    pub fn any() -> FormatDefinition {
        FormatDefinition::new(
            "ANY",
            "ANY",
            "ANY",
            "ANY",
            FormatCategory::Multiple(Vec::new()),
        )
    }
}
