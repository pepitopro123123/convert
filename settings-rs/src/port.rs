//! The Rust port of `src/Settings.ts`.
//!
//! Replace each `unimplemented!` with the port of the source function. Return `Err` where
//! the source throws or raises: the caller gets an error there too. After changing a
//! signature, run `rust-anything refresh` to regenerate the bindings. `rust-anything diff` checks
//! behavior against what the source recorded.

#![forbid(unsafe_code)]

/// The keys of the shared `Settings` table in `src/Settings.ts`, in source order.
const SETTINGS_KEYS: [&str; 11] = [
    "width",
    "height",
    "quality",
    "videoCodec",
    "fps",
    "videoBitrate",
    "audioCodec",
    "audioBitrate",
    "sampleRate",
    "channels",
    "compression",
];

/// Port of `isShared` (`src/Settings.ts:110`): `Object.hasOwn(Settings, key)`.
pub fn is_shared(key: String) -> Result<bool, String> {
    Ok(SETTINGS_KEYS.contains(&key.as_str()))
}

/// Port of `qualifyKey` (`src/Settings.ts:112`).
pub fn qualify_key(handler: String, key: String) -> Result<String, String> {
    if is_shared(key.clone())? {
        Ok(key)
    } else {
        Ok(format!("{handler}/{key}"))
    }
}
