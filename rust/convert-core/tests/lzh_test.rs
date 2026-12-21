//! Tests for the LZH/LHA encoder and decoder against the TS oracle
//! (`tests/fixtures/lzh-oracle.json`, generated on this machine by
//! `ts-oracle/lzh-oracle.mjs`).
//!
//! Timestamps in the fixture are ISO instants produced by JS `Date` in local time, so this
//! test compares the same instants from `chrono::Local`.

use chrono::{Datelike, Local, SecondsFormat, TimeZone, Utc};
use convert_core::common::decode;
use convert_core::errors::ConvertError;
use convert_core::handlers::lzh::decoder::{LHAFile, LZHDecoder};
use convert_core::handlers::lzh::encoder::{LHAFileInput, LZHEncoder, calculate_crc16};
use serde_json::{Value, json};

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/lzh-oracle.json")).unwrap()
}

fn hex_to_bytes(hex: &str) -> Vec<u8> {
    assert!(hex.len() % 2 == 0);
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn decode_with_warnings(bytes: &[u8]) -> (Result<Vec<LHAFile>, ConvertError>, Vec<String>) {
    let mut warnings = Vec::new();
    {
        let mut warn = |message: &str| warnings.push(message.to_string());
        let result = LZHDecoder::new(bytes).extract_all(Some(&mut warn));
        (result, warnings)
    }
}

fn assert_file_matches(file: &LHAFile, expected: &Value, context: &str) {
    assert_eq!(
        file.filename,
        expected["filename"].as_str().unwrap(),
        "filename ({context})"
    );
    assert_eq!(
        file.original_size,
        expected["originalSize"].as_i64().unwrap(),
        "originalSize ({context})"
    );
    assert_eq!(
        file.compressed_size,
        expected["compressedSize"].as_i64().unwrap(),
        "compressedSize ({context})"
    );
    let expected_time = expected["time"].as_str().unwrap();
    let actual_time = file
        .timestamp
        .with_timezone(&Utc)
        .to_rfc3339_opts(SecondsFormat::Millis, true);
    assert_eq!(actual_time, expected_time, "timestamp ({context})");
    assert_eq!(
        file.crc as u64,
        expected["crc"].as_u64().unwrap(),
        "crc ({context})"
    );
    assert_eq!(
        file.method,
        expected["method"].as_str().unwrap(),
        "method ({context})"
    );
    assert_eq!(
        file.os as u64,
        expected["os"].as_u64().unwrap(),
        "os ({context})"
    );
    let expected_data: Vec<u8> = serde_json::from_value(expected["data"].clone()).unwrap();
    assert_eq!(file.data, expected_data, "data ({context})");
}

fn local_time(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> chrono::DateTime<Local> {
    Local
        .with_ymd_and_hms(year, month, day, hour, minute, second)
        .single()
        .expect("valid local wall-clock time")
}

fn input(name: &str, data: &[u8], time: chrono::DateTime<Local>) -> LHAFileInput {
    LHAFileInput {
        filename: name.to_string(),
        data: data.to_vec(),
        timestamp: Some(time),
    }
}

fn golden_inputs() -> Vec<LHAFileInput> {
    vec![
        input(
            "hello.txt",
            b"Hello, LHA!",
            local_time(2024, 0 + 1, 15, 10, 30, 44),
        ),
        input("empty.bin", &[], local_time(1980, 1, 1, 0, 0, 0)),
        input(
            "\u{00f1}and\u{00fa}/\u{6570}\u{636e}.txt",
            &[0, 1, 2, 255],
            local_time(2026, 12, 16, 23, 59, 59),
        ),
        input(
            &format!("{}.txt", "\u{00e9}".repeat(140)),
            &[7],
            local_time(1979, 6, 5, 5, 5, 5),
        ),
    ]
}

/// The filename the encoder writes: dropped from the end, one code point at a time, until
/// its UTF-8 encoding fits in 233 bytes.
fn expected_encoded_filename(name: &str) -> String {
    let mut name = name.to_string();
    while name.len() > 233 {
        name.pop();
    }
    name
}

#[test]
fn encoder_is_byte_identical_to_ts_oracle() {
    let fx = fixture();
    let expected_hex = fx["goldenHex"].as_str().unwrap();
    let expected = hex_to_bytes(expected_hex);
    assert_eq!(expected.len(), 381);

    let mut encoder = LZHEncoder::new();
    let bytes = encoder.create(&golden_inputs());
    assert_eq!(bytes.len(), expected.len());
    assert_eq!(
        bytes, expected,
        "encoded archive differs from the TS encoder"
    );

    // Encoding is repeatable and resets previous state.
    let again = encoder.create(&golden_inputs());
    assert_eq!(again, expected);
    let empty = encoder.create(&[]);
    assert_eq!(empty, vec![0u8]);
    // A following run still produces the full archive (state was reset).
    assert_eq!(encoder.create(&golden_inputs()), expected);

    // Default timestamp is "now"; the result still decodes as a stored archive.
    let mut no_ts = LZHEncoder::new();
    let bytes = no_ts.create(&[LHAFileInput {
        filename: "now.txt".to_string(),
        data: b"abc".to_vec(),
        timestamp: None,
    }]);
    let (result, warnings) = decode_with_warnings(&bytes);
    let files = result.unwrap();
    assert!(warnings.is_empty());
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].filename, "now.txt");
    assert_eq!(files[0].data, b"abc");
    assert_eq!(files[0].original_size, 3);
    assert_eq!(files[0].compressed_size, 3);
    assert_eq!(files[0].method, "-lh0-");
    assert_eq!(files[0].os, 0);
    assert_eq!(files[0].crc, calculate_crc16(b"abc"));
}

#[test]
fn decoder_matches_ts_oracle_on_golden_archive() {
    let fx = fixture();
    assert_eq!(fx["golden"]["ok"], true);
    let bytes = hex_to_bytes(fx["goldenHex"].as_str().unwrap());
    let (result, warnings) = decode_with_warnings(&bytes);
    let files = result.expect("golden archive decodes");
    let expected_warnings: Vec<String> =
        serde_json::from_value(fx["golden"]["warnings"].clone()).unwrap();
    assert_eq!(warnings, expected_warnings);
    assert!(warnings.is_empty());

    let expected_files = fx["golden"]["files"].as_array().unwrap();
    assert_eq!(files.len(), expected_files.len());
    assert_eq!(files.len(), 4);
    for (file, expected) in files.iter().zip(expected_files) {
        assert_file_matches(
            file,
            expected,
            &expected["filename"]
                .as_str()
                .unwrap()
                .chars()
                .take(12)
                .collect::<String>(),
        );
    }

    // Spot-check the decoded content independently of the fixture.
    assert_eq!(decode(&files[0].data), "Hello, LHA!");
    assert_eq!(
        files[0]
            .timestamp
            .with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::Millis, true),
        "2024-01-15T13:30:44.000Z"
    );
    assert_eq!(files[0].crc, 0xD3E8);
    assert_eq!(files[0].original_size, 11);
    assert_eq!(files[0].compressed_size, 11);
    assert_eq!(files[0].method, "-lh0-");
    assert_eq!(files[1].filename, "empty.bin");
    assert!(files[1].data.is_empty());
    assert_eq!(files[1].crc, 0);
    assert_eq!(
        files[2].filename,
        "\u{00f1}and\u{00fa}/\u{6570}\u{636e}.txt"
    );
    assert_eq!(files[2].data, vec![0, 1, 2, 255]);
    assert_eq!(files[2].compressed_size, 4);
    // The 140 x "é" filename + ".txt" is truncated to fit 233 UTF-8 bytes: 116 x "é".
    assert_eq!(files[3].filename, "\u{00e9}".repeat(116));
    assert_eq!(files[3].filename.len(), 232);
    assert_eq!(files[3].data, vec![7]);
    // The 1979 timestamp is clamped to 1980 by the DOS date fields (years start at 1980).
    assert!(
        files[3]
            .timestamp
            .with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::Millis, true)
            .starts_with("1980-06-05T")
    );
}

#[test]
fn encode_decode_round_trip() {
    let inputs = golden_inputs();
    let bytes = LZHEncoder::new().create(&inputs);
    let (result, warnings) = decode_with_warnings(&bytes);
    let files = result.unwrap();
    assert!(warnings.is_empty());
    assert_eq!(files.len(), inputs.len());
    for (file, source) in files.iter().zip(&inputs) {
        assert_eq!(file.filename, expected_encoded_filename(&source.filename));
        assert_eq!(file.data, source.data);
        assert_eq!(file.original_size, source.data.len() as i64);
        assert_eq!(file.compressed_size, source.data.len() as i64);
        assert_eq!(file.crc, calculate_crc16(&source.data));
        assert_eq!(file.method, "-lh0-");
        assert_eq!(file.os, 0);
        let expected_ts = source.timestamp.unwrap();
        // Stored DOS timestamps have 2-second resolution and 1980..=2107 years.
        let expected_local = if expected_ts.year() < 1980 {
            // Only the 1979 input hits this; all others keep at least the date part.
            None
        } else {
            Some(expected_ts)
        };
        if let Some(expected) = expected_local {
            let diff =
                (file.timestamp.with_timezone(&Utc) - expected.with_timezone(&Utc)).num_seconds();
            assert!(
                diff.abs() <= 1,
                "timestamp off by {diff}s for {}",
                source.filename
            );
        }
    }
}

#[test]
fn decoder_edge_cases_match_ts_oracle() {
    let fx = fixture();
    let cases = fx["cases"].as_object().unwrap();
    assert!(cases.len() >= 20, "fixture has all edge cases");

    // The JS oracle does not store inputs for these cases, so reconstruct each crafted
    // archive with the same builder used to generate the fixture.
    let checked = [
        "empty",
        "endMarkerOnly",
        "truncatedHeader",
        "badMagic",
        "tooLarge",
        "compressedBounds",
        "unsupportedMethod",
        "directory",
        "lh5Synthetic",
        "lh1Synthetic",
        "sanitizeControl",
        "sanitizeNbsp",
        "sanitizeSpaces",
        "sanitizeInteriorNull",
        "dosMonthZero",
        "dosDayZeroLeap",
        "dosTimeRollover",
        "dosFeb30NonLeap",
        "level1Ext",
        "level1NoExt",
        "level2",
        "damagedMagicSecond",
        "damagedTruncatedSecond",
        "nonDamagedErrorSecond",
    ];
    for name in checked {
        let expected = &cases[name];
        let bytes = build_case(name);
        let (result, warnings) = decode_with_warnings(&bytes);
        if expected["ok"].as_bool().unwrap() {
            let files = result.unwrap_or_else(|e| panic!("{name}: unexpected error {e}"));
            let expected_warnings: Vec<String> =
                serde_json::from_value(expected["warnings"].clone()).unwrap();
            assert_eq!(warnings, expected_warnings, "warnings for {name}");
            let expected_files = expected["files"].as_array().unwrap();
            assert_eq!(files.len(), expected_files.len(), "file count for {name}");
            for (i, (file, exp)) in files.iter().zip(expected_files).enumerate() {
                assert_file_matches(file, exp, &format!("{name}[{i}]"));
            }
        } else {
            let err = result
                .err()
                .unwrap_or_else(|| panic!("{name}: expected error"));
            assert_eq!(
                err.name(),
                expected["errorName"].as_str().unwrap(),
                "error name for {name}"
            );
            assert_eq!(
                err.message(),
                expected["errorMessage"].as_str().unwrap(),
                "error message for {name}"
            );
            assert!(
                warnings.is_empty(),
                "no warnings emitted before the error in {name}"
            );
        }
    }

    // Values verified directly, independent of the fixture.
    let lh5 = decode_with_warnings(&build_case("lh5Synthetic")).0.unwrap();
    assert_eq!(lh5[0].data, b"ABCABC");
    assert_eq!(lh5[0].method, "-lh5-");
    assert_eq!(lh5[0].crc, 1234);
    let lh1 = decode_with_warnings(&build_case("lh1Synthetic")).0.unwrap();
    assert_eq!(lh1[0].data, b"AAAAAA");
    assert_eq!(lh1[0].method, "-lh1-");
    let dir = decode_with_warnings(&build_case("directory")).0.unwrap();
    assert_eq!(dir[0].method, "-lhd-");
    assert!(dir[0].data.is_empty());
    assert_eq!(dir[0].filename, "dir");
    let sanitized = decode_with_warnings(&build_case("sanitizeControl"))
        .0
        .unwrap();
    assert_eq!(sanitized[0].filename, "unnamed");
    let spaced = decode_with_warnings(&build_case("sanitizeNbsp")).0.unwrap();
    assert_eq!(spaced[0].filename, "x");
    let spaces = decode_with_warnings(&build_case("sanitizeSpaces"))
        .0
        .unwrap();
    assert_eq!(spaces[0].filename, "hi.txt");
    let interior = decode_with_warnings(&build_case("sanitizeInteriorNull"))
        .0
        .unwrap();
    assert_eq!(interior[0].filename, "a");
    let month_zero = decode_with_warnings(&build_case("dosMonthZero")).0.unwrap();
    assert_eq!(
        month_zero[0]
            .timestamp
            .with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::Millis, true),
        cases["dosMonthZero"]["files"][0]["time"].as_str().unwrap()
    );
    let day_zero = decode_with_warnings(&build_case("dosDayZeroLeap"))
        .0
        .unwrap();
    assert_eq!(
        day_zero[0]
            .timestamp
            .with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::Millis, true),
        cases["dosDayZeroLeap"]["files"][0]["time"]
            .as_str()
            .unwrap()
    );
    let rollover = decode_with_warnings(&build_case("dosTimeRollover"))
        .0
        .unwrap();
    assert_eq!(
        rollover[0]
            .timestamp
            .with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::Millis, true),
        cases["dosTimeRollover"]["files"][0]["time"]
            .as_str()
            .unwrap()
    );
    let l1 = decode_with_warnings(&build_case("level1Ext")).0.unwrap();
    assert_eq!(l1[0].os, 3);
    assert_eq!(l1[0].data, b"XY");
    let l2 = decode_with_warnings(&build_case("level2")).0.unwrap();
    assert_eq!(l2[0].os, 1);
    assert_eq!(l2[0].data, b"XY");

    let damaged = &cases["damagedMagicSecond"];
    assert_eq!(
        damaged["warnings"][0],
        "Archive is damaged, only got the first 1 file(s): Invalid LZH entry header."
    );
    let damaged_trunc = &cases["damagedTruncatedSecond"];
    assert_eq!(
        damaged_trunc["warnings"][0],
        "Archive is damaged, only got the first 1 file(s): Unexpected end of file."
    );
    let non_damaged = &cases["nonDamagedErrorSecond"];
    assert_eq!(non_damaged["errorName"], "Error");
    assert_eq!(
        non_damaged["errorMessage"],
        "LZH entry is too large (104857601 bytes)."
    );
}

#[test]
fn decoder_golden_ignores_header_checksum() {
    // The source never validates the per-entry checksum byte.
    let fx = fixture();
    let mut bytes = hex_to_bytes(fx["goldenHex"].as_str().unwrap());
    bytes[1] = bytes[1].wrapping_add(0x55);
    let (result, warnings) = decode_with_warnings(&bytes);
    assert!(warnings.is_empty());
    let files = result.unwrap();
    assert_eq!(files.len(), 4);
    assert_eq!(decode(&files[0].data), "Hello, LHA!");
}

#[test]
fn crc16_arc_vectors() {
    assert_eq!(calculate_crc16(b""), 0);
    assert_eq!(calculate_crc16(b"123456789"), 0xBB3D);
    assert_eq!(calculate_crc16(b"A"), 0x30C0);
    assert_eq!(calculate_crc16(b"Hello, LHA!"), 0xD3E8);
    assert_eq!(calculate_crc16(&[0, 0, 0, 0]), 0);
    // The stored CRCs in the encoder headers are this function's output.
    let fx = fixture();
    let expected_hex = fx["goldenHex"].as_str().unwrap();
    let encoded = hex_to_bytes(expected_hex);
    let encoded_again = LZHEncoder::new().create(&golden_inputs());
    assert_eq!(encoded, encoded_again);
}

#[test]
fn decoder_negative_size_deviations() {
    // Documented deviation (see rust/DECISIONS.md ADR-006): malformed headers whose length
    // fields become negative make the TS decoder move its cursor backwards; the Rust port
    // treats them as truncation (EOFError "Unexpected end of file.") or, for negative
    // compressed sizes, as out-of-bounds via the existing bounds check.

    // Level 1 extended header with size word 1 => skip(1 - 2) is negative.
    let level1_ext_short = |ext_size: u16| -> Vec<u8> {
        let mut h = Vec::new();
        h.push(0); // header size placeholder
        h.push(0); // checksum
        h.extend_from_slice(b"-lh0-");
        h.extend_from_slice(&0u32.to_le_bytes()); // compressed size
        h.extend_from_slice(&0u32.to_le_bytes()); // original size
        h.extend_from_slice(&0u16.to_le_bytes()); // dos time
        h.extend_from_slice(&0u16.to_le_bytes()); // dos date
        h.push(0x20); // attributes
        h.push(1); // level
        h.push(1); // filename length
        h.push(b'a');
        h.extend_from_slice(&0u16.to_le_bytes()); // crc
        h.push(0); // os
        h.extend_from_slice(&ext_size.to_le_bytes());
        h[0] = (h.len() - 1) as u8;
        h
    };
    // ext_size = 0 is the end-of-extended-headers sentinel and decodes as an empty stored file.
    let bytes = level1_ext_short(0);
    let (result, warnings) = decode_with_warnings(&bytes);
    assert!(warnings.is_empty());
    let files = result.expect("zero-length extended-header list terminates the header");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].filename, "a");
    assert!(files[0].data.is_empty());
    // ext_size = 1 makes skip(ext_size - 2) negative; ext_size = 2 skips nothing and then
    // hits EOF reading the next extension word.
    for ext_size in [1u16, 2] {
        let bytes = level1_ext_short(ext_size);
        let (result, warnings) = decode_with_warnings(&bytes);
        let err = result.expect_err("short extended header is truncated");
        assert!(warnings.is_empty());
        assert_eq!(
            err,
            ConvertError::eof("Unexpected end of file."),
            "ext_size={ext_size}"
        );
    }

    // Level 2 header whose totalHeaderSize is headerSize + 1 => skip(total - headerSize - 2) = -1.
    let level2_short_skip = |header_size: u8, total: u16| -> Vec<u8> {
        let mut h = Vec::new();
        h.push(header_size);
        h.push(0);
        h.extend_from_slice(b"-lh0-");
        h.extend_from_slice(&0u32.to_le_bytes());
        h.extend_from_slice(&0u32.to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        h.push(0x20);
        h.push(2); // level
        h.push(1);
        h.push(b'a');
        h.extend_from_slice(&0u16.to_le_bytes());
        h.push(0); // os
        h.extend_from_slice(&total.to_le_bytes());
        h
    };
    let bytes = level2_short_skip(20, 21);
    let (result, warnings) = decode_with_warnings(&bytes);
    assert!(warnings.is_empty());
    assert_eq!(
        result.unwrap_err(),
        ConvertError::eof("Unexpected end of file.")
    );

    // A level 2 total that exceeds headerSize by 2 skips zero bytes, so the compressed data
    // starts right after the total-header word and decodes normally.
    let mut ok_level2 = level2_short_skip(20, 22);
    ok_level2[7..11].copy_from_slice(&2u32.to_le_bytes()); // compressed size
    ok_level2[11..15].copy_from_slice(&2u32.to_le_bytes()); // original size
    ok_level2.extend_from_slice(b"ZZ");
    let (result, warnings) = decode_with_warnings(&ok_level2);
    assert!(warnings.is_empty(), "warnings: {warnings:?}");
    let files = result.unwrap();
    assert_eq!(files[0].data, b"ZZ");

    // Negative compressedSize (-1 as a signed 32-bit dword) is an EOF with the left shift of
    // the original bounds message, instead of indexing backwards.
    let mut negative_comp = Vec::new();
    negative_comp.push(0u8);
    negative_comp.push(0u8);
    negative_comp.extend_from_slice(b"-lh0-");
    negative_comp.extend_from_slice(&(-1i32 as u32).to_le_bytes());
    negative_comp.extend_from_slice(&0u32.to_le_bytes());
    negative_comp.extend_from_slice(&0u16.to_le_bytes());
    negative_comp.extend_from_slice(&0u16.to_le_bytes());
    negative_comp.push(0x20);
    negative_comp.push(0);
    negative_comp.push(1);
    negative_comp.push(b'a');
    negative_comp.extend_from_slice(&0u16.to_le_bytes());
    let header_len = negative_comp.len();
    negative_comp[0] = (header_len - 2) as u8;
    let (result, warnings) = decode_with_warnings(&negative_comp);
    assert!(warnings.is_empty());
    assert_eq!(
        result.unwrap_err(),
        ConvertError::eof(
            "Compressed data extends beyond file bounds: need -1 bytes, only 0 available"
        )
    );

    // A negative compressed size with trailing data still hits the same bounds error.
    let mut with_data = negative_comp.clone();
    with_data.extend_from_slice(&[1, 2, 3]);
    let (result, _) = decode_with_warnings(&with_data);
    assert_eq!(
        result.unwrap_err(),
        ConvertError::eof(
            "Compressed data extends beyond file bounds: need -1 bytes, only 3 available"
        )
    );
}

#[test]
fn decoder_negative_original_size_is_rejected_by_decompressors() {
    let build = |method: &[u8; 5], orig: u32, comp_data: &[u8]| -> Vec<u8> {
        let mut h = Vec::new();
        h.push(0);
        h.push(0);
        h.extend_from_slice(method);
        h.extend_from_slice(&(comp_data.len() as u32).to_le_bytes());
        h.extend_from_slice(&orig.to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        h.push(0x20);
        h.push(0);
        h.push(1);
        h.push(b'a');
        h.extend_from_slice(&0u16.to_le_bytes());
        h[0] = (h.len() - 2) as u8;
        h.extend_from_slice(comp_data);
        h
    };
    for method in [b"-lh1-", b"-lh5-"] {
        let bytes = build(method, (-1i32) as u32, &[]);
        let (result, warnings) = decode_with_warnings(&bytes);
        assert!(warnings.is_empty());
        let err = result.unwrap_err();
        assert_eq!(err.name(), "Error");
        assert_eq!(err.message(), "Invalid typed array length: -1");
    }
    // A level-0 stored (-lh0-) entry does not allocate by originalSize, so a negative value
    // passes through as metadata and returns the (empty) compressed bytes.
    let bytes = build(b"-lh0-", (-1i32) as u32, &[]);
    let files = decode_with_warnings(&bytes).0.unwrap();
    assert_eq!(files[0].original_size, -1);
    assert!(files[0].data.is_empty());
}

// ---------------------------------------------------------------------------
// Archive builder mirroring ts-oracle/lzh-oracle.mjs (case inputs are not stored in the
// fixture; only expected results are).
// ---------------------------------------------------------------------------

fn word(v: u16) -> [u8; 2] {
    v.to_le_bytes()
}

fn dword(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

fn header(spec: &Value) -> Vec<u8> {
    let method = spec["method"].as_str().unwrap_or("-lh0-");
    let comp = spec["comp"].as_i64().unwrap_or(0) as u32;
    let orig = spec["orig"].as_i64().unwrap_or(0) as u32;
    let time = spec["time"].as_i64().unwrap_or(0) as u16;
    let date = spec["date"].as_i64().unwrap_or(0) as u16;
    let name = spec["name"].as_str().unwrap_or("f");
    let crc = spec["crc"].as_i64().unwrap_or(0) as u16;
    let level = spec["level"].as_i64().unwrap_or(0) as u8;
    let os = spec["os"].as_i64().unwrap_or(0) as u8;
    let name_bytes = name.as_bytes();

    let mut body: Vec<u8> = Vec::new();
    body.extend_from_slice(method.as_bytes());
    body.extend_from_slice(&dword(comp));
    body.extend_from_slice(&dword(orig));
    body.extend_from_slice(&word(time));
    body.extend_from_slice(&word(date));
    body.push(0x20);
    body.push(level);
    body.push(name_bytes.len() as u8);
    body.extend_from_slice(name_bytes);
    body.extend_from_slice(&word(crc));
    if level >= 1 {
        body.push(os);
    }
    if level == 1 {
        if let Some(ext) = spec["ext"].as_array() {
            for data in ext {
                let data: Vec<u8> = serde_json::from_value(data.clone()).unwrap();
                body.extend_from_slice(&word((data.len() + 2) as u16));
                body.extend_from_slice(&data);
            }
        }
        body.extend_from_slice(&word(0));
    } else if level == 2 {
        let total = spec["totalHeaderSize"]
            .as_i64()
            .unwrap_or((body.len() + 4) as i64) as u16;
        body.extend_from_slice(&word(total));
    }
    let header_size = spec["headerSizeOverride"]
        .as_i64()
        .unwrap_or(body.len() as i64) as u8;
    let mut sum: u8 = 0;
    for &b in &body {
        sum = sum.wrapping_add(b);
    }
    let mut out = vec![header_size, sum];
    out.extend_from_slice(&body);
    out
}

fn first_valid_file() -> Vec<u8> {
    let mut bytes = header(&json!({"name": "ok.txt", "comp": 2, "orig": 2, "crc": 1234}));
    bytes.extend_from_slice(&[0x58, 0x59]);
    bytes
}

fn build_case(name: &str) -> Vec<u8> {
    match name {
        "empty" => Vec::new(),
        "endMarkerOnly" => vec![0],
        "truncatedHeader" => vec![0x1f, 0x00],
        "badMagic" => header(&json!({"method": "XXXXX"})),
        "tooLarge" => header(&json!({"orig": 104857601i64})),
        "compressedBounds" => {
            let mut b = header(&json!({"comp": 10, "orig": 10, "name": "a"}));
            b.extend_from_slice(&[1, 2, 3]);
            b
        }
        "unsupportedMethod" => header(&json!({"method": "-lh2-"})),
        "directory" => header(&json!({"method": "-lhd-", "name": "dir"})),
        "lh5Synthetic" => {
            let mut b = header(
                &json!({"method": "-lh5-", "comp": 6, "orig": 6, "name": "lh5.bin", "crc": 1234}),
            );
            b.extend_from_slice(&[0x07, 0x41, 0x42, 0x43, 0x03, 0x00]);
            b
        }
        "lh1Synthetic" => {
            let comp = lh1_compressed();
            let mut b = header(
                &json!({"method": "-lh1-", "comp": comp.len() as i64, "orig": 6, "name": "lh1.bin"}),
            );
            b.extend_from_slice(&comp);
            b
        }
        "sanitizeControl" => header(&json!({"name": "\u{0001}\u{0002}", "comp": 0, "orig": 0})),
        "sanitizeNbsp" => header(&json!({"name": "\u{00a0}x\u{00a0}", "comp": 0, "orig": 0})),
        "sanitizeSpaces" => header(&json!({"name": "  hi.txt  ", "comp": 0, "orig": 0})),
        "sanitizeInteriorNull" => header(&json!({"name": "a\u{0000}b", "comp": 0, "orig": 0})),
        "dosMonthZero" => header(&json!({"date": 1, "time": 0})),
        "dosDayZeroLeap" => header(&json!({"date": (44 << 9) | (3 << 5), "time": 0})),
        "dosTimeRollover" => {
            header(&json!({"date": (44 << 9) | (1 << 5) | 1, "time": (31 << 11) | (63 << 5) | 31}))
        }
        "dosFeb30NonLeap" => header(&json!({"date": (45 << 9) | (2 << 5) | 30, "time": 0})),
        "level1Ext" => {
            let mut b = header(&json!({
                "level": 1, "os": 3, "name": "a.txt", "comp": 2, "orig": 2,
                "ext": [[1, 2, 3], [9]]
            }));
            b.extend_from_slice(&[0x58, 0x59]);
            b
        }
        "level1NoExt" => {
            let mut b =
                header(&json!({"level": 1, "os": 0, "name": "a.txt", "comp": 2, "orig": 2}));
            b.extend_from_slice(&[0x58, 0x59]);
            b
        }
        "level2" => {
            let mut b =
                header(&json!({"level": 2, "os": 1, "name": "a.txt", "comp": 2, "orig": 2}));
            b.extend_from_slice(&[0x58, 0x59]);
            b
        }
        "damagedMagicSecond" => {
            let mut b = first_valid_file();
            b.extend_from_slice(&header(&json!({"method": "XXXXX"})));
            b
        }
        "damagedTruncatedSecond" => {
            let mut b = first_valid_file();
            b.extend_from_slice(&[0x1f, 0x00]);
            b
        }
        "nonDamagedErrorSecond" => {
            let mut b = first_valid_file();
            b.extend_from_slice(&header(&json!({"orig": 104857601i64})));
            b
        }
        _ => panic!("unknown case {name}"),
    }
}

fn lh1_compressed() -> Vec<u8> {
    // LSB-first bit writer: literal 'A' (flag 1, 8 bits), then match pos=0 len=0+3
    // (flag 0, 12 bits position, 4 bits length); orig size 6 -> "AAAAAA".
    let mut bits: Vec<u8> = Vec::new();
    let mut bit = |b: u8| bits.push(b & 1);
    bit(1);
    for i in 0..8 {
        bit((0x41u8 >> i) & 1);
    }
    bit(0);
    for i in 0..12 {
        bit(((0u16 >> i) & 1) as u8);
    }
    for i in 0..4 {
        bit((2u8 >> i) & 1);
    }
    let mut out = Vec::new();
    let mut cur = 0u8;
    let mut n = 0;
    for b in bits {
        cur |= b << n;
        n += 1;
        if n == 8 {
            out.push(cur);
            cur = 0;
            n = 0;
        }
    }
    if n > 0 {
        out.push(cur);
    }
    out
}
