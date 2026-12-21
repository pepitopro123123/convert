//! Port of `src/errors.ts`: the custom error classes used across the core.

use std::fmt;

/// The error kinds of `src/errors.ts` plus the standard JS error classes handlers throw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConvertError {
    /// `BadMagicError`: the input does not have the expected signature.
    BadMagic(String),
    /// `EOFError`: the input ended before the expected data.
    Eof(String),
    /// `InitializationError`: a handler was used before it was initialized.
    Initialization(String),
    /// A plain `Error`.
    General(String),
    /// A JS `TypeError`.
    TypeError(String),
    /// A JS `RangeError`.
    RangeError(String),
    /// A JS `SyntaxError`.
    SyntaxError(String),
    /// A `bson` npm `BSONError`.
    Bson(String),
    /// A `@toon-format/toon` `ToonDecodeError` (a `SyntaxError` subclass).
    ToonDecodeError(String),
}

impl ConvertError {
    /// `new BadMagicError(message)`
    pub fn bad_magic(message: impl Into<String>) -> Self {
        Self::BadMagic(message.into())
    }

    /// `new EOFError(message)`
    pub fn eof(message: impl Into<String>) -> Self {
        Self::Eof(message.into())
    }

    /// `new InitializationError(message = "Handler not initialized.")`
    pub fn initialization(message: Option<&str>) -> Self {
        Self::Initialization(message.unwrap_or("Handler not initialized.").to_string())
    }

    /// A plain `new Error(message)`.
    pub fn general(message: impl Into<String>) -> Self {
        Self::General(message.into())
    }

    /// A JS `new TypeError(message)`.
    pub fn type_error(message: impl Into<String>) -> Self {
        Self::TypeError(message.into())
    }

    /// A JS `new RangeError(message)`.
    pub fn range_error(message: impl Into<String>) -> Self {
        Self::RangeError(message.into())
    }

    /// A JS `new SyntaxError(message)`.
    pub fn syntax_error(message: impl Into<String>) -> Self {
        Self::SyntaxError(message.into())
    }

    /// A `new BSONError(message)` from the npm `bson` package.
    pub fn bson(message: impl Into<String>) -> Self {
        Self::Bson(message.into())
    }

    /// A `new ToonDecodeError(message)` from `@toon-format/toon`.
    pub fn toon_decode_error(message: impl Into<String>) -> Self {
        Self::ToonDecodeError(message.into())
    }

    /// The JS `error.name` (`BadMagicError`, `EOFError`, `InitializationError`, standard JS classes).
    pub fn name(&self) -> &'static str {
        match self {
            Self::BadMagic(_) => "BadMagicError",
            Self::Eof(_) => "EOFError",
            Self::Initialization(_) => "InitializationError",
            Self::General(_) => "Error",
            Self::TypeError(_) => "TypeError",
            Self::RangeError(_) => "RangeError",
            Self::SyntaxError(_) => "SyntaxError",
            Self::Bson(_) => "BSONError",
            Self::ToonDecodeError(_) => "ToonDecodeError",
        }
    }

    /// The JS `error.message`.
    pub fn message(&self) -> &str {
        match self {
            Self::BadMagic(m)
            | Self::Eof(m)
            | Self::Initialization(m)
            | Self::General(m)
            | Self::TypeError(m)
            | Self::RangeError(m)
            | Self::SyntaxError(m)
            | Self::Bson(m)
            | Self::ToonDecodeError(m) => m,
        }
    }

    /// `e instanceof EOFError || e instanceof BadMagicError` (plain `Error` is not damaged).
    pub fn is_damaged_archive_error(&self) -> bool {
        matches!(self, Self::Eof(_) | Self::BadMagic(_))
    }
}

impl fmt::Display for ConvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.name(), self.message())
    }
}

impl std::error::Error for ConvertError {}
