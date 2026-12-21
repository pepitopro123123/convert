//! Oracle tests for `src/handlers/toon.ts` (and the ported
//! `@toon-format/toon` v4.4.0 codec with its default options).
//!
//! `tests/fixtures/toon-oracle.json` records the output of the original
//! TypeScript handler under Node 26 (`toon-oracle.mjs` in the temporary oracle
//! directory). Malformed JSON inputs are excluded from the fixture because
//! V8's `JSON.parse` message wording is engine-specific; they are covered by
//! `malformed_json_is_reported_as_syntax_error` below.

use convert_core::errors::ConvertError;
use convert_core::format_handler::{FileData, FileFormat, FormatHandler};
use convert_core::handlers::toon::ToonHandler;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FixtureFile {
    name: String,
    bytes_hex: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Case {
    handler: String,
    label: String,
    input_files: Vec<FixtureFile>,
    input_format: FileFormat,
    output_format: FileFormat,
    ok: bool,
    #[serde(default)]
    output_files: Option<Vec<FixtureFile>>,
    #[serde(default)]
    error_name: Option<String>,
    #[serde(default)]
    error_message: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HandlerFixture {
    supported_formats: Vec<FileFormat>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Oracle {
    toon: HandlerFixture,
    cases: Vec<Case>,
}

fn decode_hex(hex: &str) -> Vec<u8> {
    assert!(hex.len() % 2 == 0, "odd hex length");
    hex.as_bytes()
        .chunks(2)
        .map(|pair| {
            let text = std::str::from_utf8(pair).expect("ascii hex");
            u8::from_str_radix(text, 16).expect("valid hex")
        })
        .collect()
}

fn to_files(files: &[FixtureFile]) -> Vec<FileData> {
    files
        .iter()
        .map(|file| FileData {
            name: file.name.clone(),
            path: None,
            bytes: decode_hex(&file.bytes_hex),
        })
        .collect()
}

#[test]
fn toon_matches_ts_oracle() {
    let oracle: Oracle = serde_json::from_str(include_str!("fixtures/toon-oracle.json"))
        .expect("toon-oracle.json is valid");

    let mut toon = ToonHandler::new();
    assert_eq!(
        toon.definition().supported_formats.as_deref(),
        Some(oracle.toon.supported_formats.as_slice()),
        "toon supportedFormats differ from TS"
    );
    assert_eq!(toon.definition().name, "toon");
    let format_names: Vec<&str> = oracle
        .toon
        .supported_formats
        .iter()
        .map(|format| format.format.as_str())
        .collect();
    assert_eq!(format_names, vec!["json", "toon"]);
    assert!(!toon.is_ready());
    toon.init().expect("toon init succeeds");
    assert!(toon.is_ready());

    let mut cases_seen = 0usize;
    let mut ok_cases = 0usize;
    let mut error_cases = 0usize;
    for case in &oracle.cases {
        assert_eq!(case.handler, "toon", "{}: unexpected handler", case.label);
        cases_seen += 1;
        let input_files = to_files(&case.input_files);
        let result = toon.do_convert(&input_files, &case.input_format, &case.output_format);
        if case.ok {
            ok_cases += 1;
            let actual = match result {
                Ok(files) => files,
                Err(error) => panic!("{}: expected success, got {error:?}", case.label),
            };
            let expected = to_files(case.output_files.as_deref().unwrap_or(&[]));
            assert_eq!(actual, expected, "{}: output files differ", case.label);
        } else {
            error_cases += 1;
            let error: ConvertError = match result {
                Ok(files) => panic!(
                    "{}: expected error {}: {}, got {} file(s)",
                    case.label,
                    case.error_name.as_deref().unwrap_or(""),
                    case.error_message.as_deref().unwrap_or(""),
                    files.len()
                ),
                Err(error) => error,
            };
            assert_eq!(
                error.name(),
                case.error_name.as_deref().unwrap_or(""),
                "{}: error class differs",
                case.label
            );
            assert_eq!(
                error.message(),
                case.error_message.as_deref().unwrap_or(""),
                "{}: error message differs",
                case.label
            );
        }
    }
    assert_eq!(cases_seen, 605);
    assert_eq!(oracle.cases.len(), 605);
    assert_eq!(ok_cases, 436);
    assert_eq!(error_cases, 169);
}

#[test]
fn malformed_json_is_reported_as_syntax_error() {
    let mut toon = ToonHandler::new();
    toon.init().expect("toon init succeeds");
    let formats = toon.definition().supported_formats.clone().unwrap();
    let json = formats
        .iter()
        .find(|f| f.internal == "json")
        .expect("json format");
    let toon_format = formats
        .iter()
        .find(|f| f.internal == "toon")
        .expect("toon format");

    for input in [
        "",
        "{",
        "}",
        "[1,]",
        "{\"a\":}",
        "tru",
        "01",
        "\"\\x\"",
        "{} trailing",
        "\"\\u12\"",
        "\"\n\"",
        "{\"a\":1,}",
        "[1 2]",
    ] {
        let files = vec![FileData {
            name: "bad.json".to_string(),
            path: None,
            bytes: input.as_bytes().to_vec(),
        }];
        let error = toon
            .do_convert(&files, json, toon_format)
            .expect_err("malformed JSON must fail");
        assert_eq!(error.name(), "SyntaxError", "input {input:?}");
    }
}

#[test]
fn unsupported_format_mime_errors_match_handler() {
    let mut toon = ToonHandler::new();
    toon.init().expect("toon init succeeds");
    let formats = toon.definition().supported_formats.clone().unwrap();
    let json = formats
        .iter()
        .find(|f| f.internal == "json")
        .expect("json format");
    let toon_format = formats
        .iter()
        .find(|f| f.internal == "toon")
        .expect("toon format");
    let files = vec![FileData {
        name: "data.json".to_string(),
        path: None,
        bytes: b"{}".to_vec(),
    }];

    // JSON input must ask for TOON output.
    let error = toon
        .do_convert(&files, json, json)
        .expect_err("json -> json must fail");
    assert_eq!(error.name(), "TypeError");
    assert_eq!(
        error.message(),
        "Unsupported output format MIME: application/json"
    );

    // TOON input must ask for JSON output.
    let error = toon
        .do_convert(&files, toon_format, toon_format)
        .expect_err("toon -> toon must fail");
    assert_eq!(error.name(), "TypeError");
    assert_eq!(error.message(), "Unsupported output format MIME: text/toon");

    // Unsupported input format is reported by its internal name.
    let other = FileFormat {
        name: "Other".to_string(),
        format: "other".to_string(),
        extension: "other".to_string(),
        mime: "application/x-other".to_string(),
        category: json.category.clone(),
        from: true,
        to: true,
        lossless: true,
        options: None,
        internal: "other".to_string(),
    };
    let error = toon
        .do_convert(&files, &other, json)
        .expect_err("unknown input format must fail");
    assert_eq!(error.name(), "TypeError");
    assert_eq!(error.message(), "Unsupported input format: other");
}
