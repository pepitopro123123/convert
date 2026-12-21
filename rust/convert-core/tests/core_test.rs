//! Unit tests for the browser-free core: formats, format handler types, settings,
//! validation, common helpers, errors, PriorityQueue and format detection.
//!
//! Expected values come from the TypeScript sources (`src/*.ts`) and from the oracles
//! saved under `tests/fixtures/`.

use convert_core::common::path::{SplitPath, extracted_parent, file_path, join_path, split_path};
use convert_core::common::{
    change_ext, decode, encode, get_ext, is_string_record, owned_bytes, strip_ext,
};
use convert_core::detect_format::{
    FileLike, FormatMatch, MATCH_ORDER, detect_format_matches, detect_formats, get_mime_candidates,
    mime_get_type,
};
use convert_core::errors::ConvertError;
use convert_core::format_handler::{
    ConvertPathNode, FileData, FileFormat, FormatBuilder, FormatHandler, HandlerDefinition,
    format_identifier, same_format, strip_handler,
};
use convert_core::formats::{
    self, Category, FORMAT_COUNT, FormatCategory, FormatDefinition, is_category, special_formats,
};
use convert_core::normalize_mime::normalize_mime_type;
use convert_core::priority_queue::PriorityQueue;
use convert_core::settings::{
    ConvertOptions, FormatOptionDecl, FormatOptions, OptionSpec, OptionSpecKind, SharedSetting,
    distribute_options, is_shared, is_valid_option, local_key, number_option,
    path_supports_options, qualify_key, sanitize_options, setting_categories, settings, spec_of,
    step_supports, string_option,
};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::str::FromStr;

fn inline_options(value: Value) -> FormatOptions {
    serde_json::from_value(value).expect("valid FormatOptions JSON")
}

fn options(value: Value) -> ConvertOptions {
    serde_json::from_value(value).expect("valid ConvertOptions JSON")
}

// ---------------------------------------------------------------------------
// Formats.ts
// ---------------------------------------------------------------------------

#[test]
fn categories_cover_all_fourteen_in_source_order() {
    let names: Vec<&str> = Category::ALL.iter().map(|c| c.as_str()).collect();
    assert_eq!(
        names,
        [
            "image",
            "vector",
            "video",
            "audio",
            "text",
            "data",
            "code",
            "document",
            "spreadsheet",
            "presentation",
            "archive",
            "font",
            "model",
            "database"
        ]
    );
    assert_eq!(Category::ALL.len(), 14);
    for category in Category::ALL {
        assert_eq!(category.to_string(), category.as_str());
        assert_eq!(Category::from_str(category.as_str()), Ok(category));
        assert!(is_category(category.as_str()));
        let encoded = serde_json::to_value(category).unwrap();
        assert_eq!(encoded, Value::String(category.as_str().to_string()));
        let decoded: Category = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, category);
    }
    assert!(!is_category("Image"));
    assert!(!is_category(""));
    assert!(!is_category("toString"));
    assert_eq!(
        Category::from_str("nope"),
        Err("unknown category: nope".to_string())
    );
}

#[test]
fn format_category_single_and_multiple() {
    let single: FormatCategory = Category::Image.into();
    assert_eq!(single, FormatCategory::Single(Category::Image));
    assert_eq!(single.to_vec(), vec![Category::Image]);
    assert!(single.contains(Category::Image));
    assert!(!single.contains(Category::Video));
    assert!(!single.is_empty());

    let multiple: FormatCategory = vec![Category::Image, Category::Video].into();
    assert_eq!(multiple.to_vec(), vec![Category::Image, Category::Video]);
    assert!(multiple.contains(Category::Image));
    assert!(multiple.contains(Category::Video));
    assert!(!multiple.contains(Category::Audio));
    assert!(!multiple.is_empty());

    let none = FormatCategory::Multiple(vec![]);
    assert!(none.is_empty());
    assert!(none.to_vec().is_empty());
    assert!(!none.contains(Category::Image));

    // serde untagged: single category is a string, multiple is an array.
    assert_eq!(serde_json::to_value(&single).unwrap(), json!("image"));
    assert_eq!(
        serde_json::to_value(&multiple).unwrap(),
        json!(["image", "video"])
    );
}

#[test]
fn format_table_matches_formats_ts() {
    assert_eq!(FORMAT_COUNT, 233);
    let all = formats::all();
    assert_eq!(all.len(), FORMAT_COUNT);
    let keys: HashSet<&str> = all.iter().map(|(key, _)| *key).collect();
    assert_eq!(keys.len(), FORMAT_COUNT, "keys are unique");
    assert!(keys.contains("PNG"));
    assert!(keys.contains("ANY"));
    assert!(keys.contains("LZH"));

    let png = formats::png();
    assert_eq!(png.name, "Portable Network Graphics");
    assert_eq!(png.format, "png");
    assert_eq!(png.extension, "png");
    assert_eq!(png.mime, "image/png");
    assert_eq!(png.category, FormatCategory::Single(Category::Image));

    let apng = formats::apng();
    assert_eq!(apng.format, "apng");
    assert_eq!(apng.mime, "image/png");
    assert_eq!(apng.category, FormatCategory::Single(Category::Image));

    let jpeg = formats::jpeg();
    assert_eq!(jpeg.format, "jpeg");
    assert_eq!(jpeg.extension, "jpg");
    assert_eq!(jpeg.mime, "image/jpeg");

    let gif = formats::gif();
    assert_eq!(gif.format, "gif");
    assert_eq!(
        gif.category,
        FormatCategory::Multiple(vec![Category::Image, Category::Video])
    );

    let svg = formats::svg();
    assert_eq!(svg.format, "svg");
    assert_eq!(svg.mime, "image/svg+xml");
    assert_eq!(
        svg.category,
        FormatCategory::Multiple(vec![Category::Image, Category::Vector, Category::Document])
    );
    assert!(svg.category.contains(Category::Vector));

    let mp4 = formats::mp4();
    assert_eq!(
        (mp4.format.as_str(), mp4.extension.as_str()),
        ("mp4", "mp4")
    );
    assert_eq!(mp4.mime, "video/mp4");
    assert_eq!(mp4.category, FormatCategory::Single(Category::Video));

    let mp3 = formats::mp3();
    assert_eq!(mp3.format, "mp3");
    assert_eq!(mp3.mime, "audio/mpeg");
    assert_eq!(mp3.category, FormatCategory::Single(Category::Audio));

    let wav = formats::wav();
    assert_eq!(wav.mime, "audio/wav");
    assert_eq!(wav.category, FormatCategory::Single(Category::Audio));

    let text = formats::text();
    assert_eq!(text.format, "text");
    assert_eq!(text.extension, "txt");
    assert_eq!(text.mime, "text/plain");
    assert_eq!(text.category, FormatCategory::Single(Category::Text));

    let md = formats::md();
    assert_eq!(md.format, "markdown");
    assert_eq!(md.extension, "markdown");
    assert_eq!(md.mime, "text/markdown");
    assert_eq!(
        md.category,
        FormatCategory::Multiple(vec![Category::Document, Category::Text])
    );

    let zip = formats::zip();
    assert_eq!(zip.format, "zip");
    assert_eq!(zip.mime, "application/zip");
    assert_eq!(zip.category, FormatCategory::Single(Category::Archive));

    let lzh = formats::lzh();
    assert_eq!(lzh.format, "lzh");
    assert_eq!(lzh.extension, "lzh");
    assert_eq!(lzh.mime, "application/x-lzh-compressed");
    assert_eq!(lzh.category, FormatCategory::Single(Category::Archive));

    // The table's ANY entry and SpecialFormats.ANY agree.
    let any = special_formats::any();
    assert_eq!(any.name, "ANY");
    assert_eq!(any.format, "ANY");
    assert_eq!(any.extension, "ANY");
    assert_eq!(any.mime, "ANY");
    assert!(any.category.is_empty());
    let table_any = all.iter().find(|(k, _)| *k == "ANY").unwrap().1.clone();
    assert_eq!(any, table_any);
    assert_eq!(any, formats::any());

    // Every entry survives a JSON round trip through the public definition type.
    for (_, def) in &all {
        let json = serde_json::to_value(def).unwrap();
        let back: FormatDefinition = serde_json::from_value(json).unwrap();
        assert_eq!(&back, def);
    }
}

#[test]
fn format_definition_constructor_and_equality() {
    let def = FormatDefinition::new("Test", "tst", "tst", "application/x-test", Category::Data);
    assert_eq!(def.name, "Test");
    assert_eq!(def.format, "tst");
    assert_eq!(def.extension, "tst");
    assert_eq!(def.mime, "application/x-test");
    assert_eq!(def.category, FormatCategory::Single(Category::Data));
    let same = FormatDefinition::new("Test", "tst", "tst", "application/x-test", Category::Data);
    assert_eq!(def, same);
}

// ---------------------------------------------------------------------------
// FormatHandler.ts
// ---------------------------------------------------------------------------

#[test]
fn format_identifier_and_same_format() {
    let png = formats::png().builder("png").from_to(true, true);
    let png2 = formats::png()
        .builder("other-internal")
        .from_to(false, false);
    let apng = formats::apng().builder("apng").from_to(true, true);
    assert_eq!(format_identifier(&png), "image/png(png)");
    assert_eq!(
        format_identifier(&formats::jpeg().builder("jpeg").from_to(true, true)),
        "image/jpeg(jpeg)"
    );
    assert_eq!(
        format_identifier(&formats::md().builder("md").from_to(true, true)),
        "text/markdown(markdown)"
    );

    // Internal names / flags do not matter, only mime + short format.
    assert!(same_format(Some(&png), Some(&png2)));
    assert!(same_format(Some(&png), Some(&formats::png())));
    assert!(!same_format(Some(&png), Some(&apng)));
    assert!(!same_format(
        Some(&png),
        Some(&formats::jpeg().builder("jpeg").from_to(true, true))
    ));
    assert!(same_format::<FileFormat, FileFormat>(None, None));
    assert!(!same_format(Some(&png), None::<&FileFormat>));
    assert!(!same_format::<FileFormat, FileFormat>(None, Some(&png)));
}

#[test]
fn format_builder_flags_and_metadata() {
    let def = formats::png();
    let built = def.builder("internal").from_to(true, true);
    assert_eq!(built.name, def.name);
    assert_eq!(built.format, def.format);
    assert_eq!(built.extension, def.extension);
    assert_eq!(built.mime, def.mime);
    assert_eq!(built.category, def.category);
    assert_eq!(built.internal, "internal");
    assert!(built.from && built.to);
    assert!(!built.lossless);
    assert_eq!(built.options, None);

    let from = def.builder("i").from();
    assert!(from.from && !from.to && !from.lossless);
    let to = def.builder("i").to();
    assert!(!to.from && to.to && !to.lossless);
    let nowhere = def.builder("i").nowhere();
    assert!(!nowhere.from && !nowhere.to);
    let from_false = def.builder("i").from_value(false);
    assert!(!from_false.from && !from_false.to);
    let to_false = def.builder("i").to_value(false);
    assert!(!to_false.from && !to_false.to);
    let both = def.builder("i").lossless().from_to(true, false);
    assert!(both.from && !both.to && both.lossless);
    let unlose = def
        .builder("i")
        .lossless()
        .lossless_value(false)
        .from_to(true, true);
    assert!(!unlose.lossless);
    let explicit = def.builder("i").lossless_value(true).from_to(false, true);
    assert!(explicit.lossless && !explicit.from && explicit.to);

    // The builder does not mutate the shared definition or leak between builders.
    let plain = formats::png().builder("p").from_to(true, true);
    assert!(!plain.lossless);
    assert_eq!(plain.options, None);

    let opts = inline_options(json!({
        "width": true,
        "preset": {"type": "enum", "values": ["fast", "slow"]}
    }));
    let with_opts = def.builder("i").options(opts.clone()).from_to(true, true);
    assert_eq!(with_opts.options, Some(opts));
    let without = def.builder("i").from_to(true, true);
    assert_eq!(without.options, None);
}

#[test]
fn format_builder_direct_new() {
    // FormatBuilder::new is the public constructor used by FormatDefinition::builder.
    let def = formats::jpeg();
    let a: FormatBuilder = FormatBuilder::new(&def, "j");
    let built = a.from_to(false, false);
    assert_eq!(built.internal, "j");
    assert!(!built.from && !built.to);
}

#[test]
fn file_data_and_handler_definition_serde() {
    let loose = FileData {
        name: "a.txt".to_string(),
        path: None,
        bytes: vec![1, 2, 3],
    };
    let loose_json = serde_json::to_value(&loose).unwrap();
    assert_eq!(loose_json, json!({"name": "a.txt", "bytes": [1, 2, 3]}));
    let back: FileData = serde_json::from_value(loose_json).unwrap();
    assert_eq!(back, loose);

    let nested = FileData {
        name: "b.bin".to_string(),
        path: Some("dir/sub".to_string()),
        bytes: vec![],
    };
    let nested_json = serde_json::to_value(&nested).unwrap();
    assert_eq!(
        nested_json,
        json!({"name": "b.bin", "path": "dir/sub", "bytes": []})
    );
    let back: FileData = serde_json::from_value(nested_json).unwrap();
    assert_eq!(back, nested);

    let bare = HandlerDefinition::new("Mock");
    assert_eq!(bare.name, "Mock");
    assert_eq!(bare.supported_formats, None);
    assert_eq!(bare.offload, None);
    assert_eq!(bare.abortable, None);
    assert_eq!(bare.quality, None);
    let bare_json = serde_json::to_value(&bare).unwrap();
    assert_eq!(bare_json, json!({"name": "Mock"}));

    let png = formats::png().builder("png").lossless().from_to(true, true);
    let full = HandlerDefinition {
        name: "Mock".to_string(),
        supported_formats: Some(vec![png.clone()]),
        offload: Some(true),
        abortable: Some(false),
        quality: Some(0.75),
    };
    let full_json = serde_json::to_value(&full).unwrap();
    assert_eq!(full_json["name"], "Mock");
    assert_eq!(full_json["offload"], true);
    assert_eq!(full_json["abortable"], false);
    assert_eq!(full_json["quality"], 0.75);
    assert_eq!(full_json["supportedFormats"][0]["format"], "png");
    assert_eq!(full_json["supportedFormats"][0]["mime"], "image/png");
    assert!(full_json.get("supported_formats").is_none());
    let back: HandlerDefinition = serde_json::from_value(full_json).unwrap();
    assert_eq!(back, full);
}

#[test]
fn handler_definition_with_formats_and_strip() {
    let png = formats::png().builder("png").lossless().from_to(true, true);
    let with = HandlerDefinition::with_formats("Mock", vec![png.clone()]);
    assert_eq!(with.name, "Mock");
    assert_eq!(with.supported_formats, Some(vec![png.clone()]));
    assert_eq!(with.offload, None);

    let full = HandlerDefinition {
        name: "Mock".to_string(),
        supported_formats: Some(vec![png.clone()]),
        offload: Some(true),
        abortable: Some(true),
        quality: Some(0.5),
    };
    let stripped = strip_handler(&full);
    assert_eq!(stripped, full);
    assert_eq!(stripped.name, "Mock");
    assert_eq!(stripped.offload, Some(true));
}

#[test]
fn convert_path_node_and_options() {
    let handler = HandlerDefinition::new("FFmpeg");
    let format = formats::mp3().builder("mp3").from_to(true, true);
    let node = ConvertPathNode::new(handler.clone(), format.clone());
    assert_eq!(node.handler.name, "FFmpeg");
    assert_eq!(node.format.format, "mp3");
    assert_eq!(node.options, None);

    let opts = options(json!({"quality": 80}));
    let with = ConvertPathNode::with_options(handler, format, opts.clone());
    assert_eq!(with.options, Some(opts));
    let json = serde_json::to_value(&with).unwrap();
    assert_eq!(json["options"]["quality"], 80);
    let back: ConvertPathNode = serde_json::from_value(json).unwrap();
    assert_eq!(back, with);
}

struct MockHandler {
    definition: HandlerDefinition,
    ready: bool,
    init_calls: usize,
}

impl FormatHandler for MockHandler {
    fn definition(&self) -> &HandlerDefinition {
        &self.definition
    }
    fn is_ready(&self) -> bool {
        self.ready
    }
    fn init(&mut self) -> Result<(), ConvertError> {
        self.init_calls += 1;
        if self.definition.name == "broken" {
            return Err(ConvertError::initialization(None));
        }
        self.ready = true;
        Ok(())
    }
    fn do_convert(
        &mut self,
        input_files: &[FileData],
        _input_format: &FileFormat,
        output_format: &FileFormat,
    ) -> Result<Vec<FileData>, ConvertError> {
        if !self.ready {
            return Err(ConvertError::initialization(None));
        }
        Ok(input_files
            .iter()
            .map(|file| FileData {
                name: change_ext(&file.name, &output_format.extension, ""),
                path: file.path.clone(),
                bytes: file.bytes.clone(),
            })
            .collect())
    }
}

#[test]
fn format_handler_trait_contract() {
    let png = formats::png().builder("png").lossless().from_to(true, true);
    let mp3 = formats::mp3().builder("mp3").from_to(true, true);
    let mut handler = MockHandler {
        definition: HandlerDefinition::with_formats("Mock", vec![png.clone(), mp3.clone()]),
        ready: false,
        init_calls: 0,
    };
    let input = vec![FileData {
        name: "photo.png".to_string(),
        path: Some("album".to_string()),
        bytes: vec![9, 8, 7],
    }];

    {
        let dynamic: &mut dyn FormatHandler = &mut handler;
        assert_eq!(dynamic.definition().name, "Mock");
        assert_eq!(
            dynamic
                .definition()
                .supported_formats
                .as_ref()
                .unwrap()
                .len(),
            2
        );
        assert!(!dynamic.is_ready());
        assert_eq!(
            dynamic.do_convert(&input, &png, &mp3),
            Err(ConvertError::Initialization(
                "Handler not initialized.".to_string()
            ))
        );
        assert_eq!(dynamic.init(), Ok(()));
        assert!(dynamic.is_ready());
        let output = dynamic.do_convert(&input, &png, &mp3).unwrap();
        assert_eq!(
            output,
            vec![FileData {
                name: "photo.mp3".to_string(),
                path: Some("album".to_string()),
                bytes: vec![9, 8, 7],
            }]
        );
    }
    assert_eq!(handler.init_calls, 1);

    let mut broken = MockHandler {
        definition: HandlerDefinition::new("broken"),
        ready: false,
        init_calls: 0,
    };
    let err = broken.init().unwrap_err();
    assert_eq!(err.name(), "InitializationError");
    assert_eq!(err.message(), "Handler not initialized.");
    assert!(!broken.is_ready());
}

// ---------------------------------------------------------------------------
// errors.ts
// ---------------------------------------------------------------------------

#[test]
fn error_kinds_names_messages_and_display() {
    let bad = ConvertError::bad_magic("Invalid LZH entry header.");
    assert_eq!(bad.name(), "BadMagicError");
    assert_eq!(bad.message(), "Invalid LZH entry header.");
    assert_eq!(bad.to_string(), "BadMagicError: Invalid LZH entry header.");
    assert!(bad.is_damaged_archive_error());

    let eof = ConvertError::eof("Unexpected end of file.");
    assert_eq!(eof.name(), "EOFError");
    assert_eq!(eof.message(), "Unexpected end of file.");
    assert_eq!(eof.to_string(), "EOFError: Unexpected end of file.");
    assert!(eof.is_damaged_archive_error());

    let default_init = ConvertError::initialization(None);
    assert_eq!(default_init.name(), "InitializationError");
    assert_eq!(default_init.message(), "Handler not initialized.");
    assert_eq!(
        default_init.to_string(),
        "InitializationError: Handler not initialized."
    );
    assert!(!default_init.is_damaged_archive_error());

    let custom_init = ConvertError::initialization(Some("not ready"));
    assert_eq!(custom_init.message(), "not ready");
    assert!(!custom_init.is_damaged_archive_error());

    let general = ConvertError::general("boom");
    assert_eq!(general.name(), "Error");
    assert_eq!(general.message(), "boom");
    assert_eq!(general.to_string(), "Error: boom");
    assert!(!general.is_damaged_archive_error());

    // Usable as a std::error::Error.
    let boxed: Box<dyn std::error::Error> = Box::new(general.clone());
    assert_eq!(boxed.to_string(), "Error: boom");
    assert_eq!(
        bad.clone(),
        ConvertError::BadMagic("Invalid LZH entry header.".into())
    );
    assert_ne!(bad, eof);
}

// ---------------------------------------------------------------------------
// common/index.ts and common/path.ts
// ---------------------------------------------------------------------------

#[test]
fn extension_helpers_match_js() {
    assert_eq!(strip_ext("a.tar.gz"), "a.tar");
    assert_eq!(get_ext("a.tar.gz"), "gz");
    assert_eq!(strip_ext("file.TXT"), "file");
    assert_eq!(get_ext("file.TXT"), "TXT");
    assert_eq!(strip_ext(".bashrc"), ".bashrc");
    assert_eq!(get_ext(".bashrc"), "");
    assert_eq!(strip_ext("noext"), "noext");
    assert_eq!(get_ext("noext"), "");
    assert_eq!(strip_ext("trailing."), "trailing");
    assert_eq!(get_ext("trailing."), "");
    assert_eq!(strip_ext(".a.b"), ".a");
    assert_eq!(get_ext(".a.b"), "b");
    assert_eq!(strip_ext(""), "");
    assert_eq!(get_ext(""), "");
    assert_eq!(strip_ext("dir/na.me.png"), "dir/na.me");
    assert_eq!(get_ext("dir/na.me.png"), "png");
    assert_eq!(strip_ext("ñ.数据"), "ñ");
    assert_eq!(get_ext("ñ.数据"), "数据");

    assert_eq!(change_ext("a.png", "jpg", ""), "a.jpg");
    assert_eq!(change_ext("a.tar.gz", "zip", "_small"), "a.tar_small.zip");
    assert_eq!(change_ext(".bashrc", "txt", ""), ".bashrc.txt");
    assert_eq!(change_ext("noext", "mp3", ""), "noext.mp3");
}

#[test]
fn text_codec_matches_text_encoder_and_decoder() {
    assert_eq!(encode(""), Vec::<u8>::new());
    assert_eq!(encode("abc"), b"abc".to_vec());
    assert_eq!(encode("héllo"), vec![0x68, 0xC3, 0xA9, 0x6C, 0x6C, 0x6F]);
    assert_eq!(encode("😀"), vec![0xF0, 0x9F, 0x98, 0x80]);
    assert_eq!(encode("\u{FEFF}a"), vec![0xEF, 0xBB, 0xBF, 0x61]);

    assert_eq!(decode(&[]), "");
    assert_eq!(decode(&encode("héllo 😀 数据")), "héllo 😀 数据");
    // One leading UTF-8 BOM is stripped.
    assert_eq!(decode(&[0xEF, 0xBB, 0xBF, b'h', b'i']), "hi");
    // A second BOM is kept as U+FEFF.
    assert_eq!(
        decode(&[0xEF, 0xBB, 0xBF, 0xEF, 0xBB, 0xBF, b'h', b'i']),
        "\u{FEFF}hi"
    );
    // A BOM in the middle of the input is kept.
    assert_eq!(decode(&[b'a', 0xEF, 0xBB, 0xBF, b'b']), "a\u{FEFF}b");
    // Invalid bytes become U+FFFD like TextDecoder.
    assert_eq!(decode(&[0xFF, b'a']), "\u{FFFD}a");
    assert_eq!(decode(&[0xC3]), "\u{FFFD}");
    assert_eq!(decode(&[0xE2, 0x82]), "\u{FFFD}");
    assert_eq!(decode(&[0xC0, 0xAF]), "\u{FFFD}\u{FFFD}");
    assert_eq!(decode(&[0xED, 0xA0, 0x80]), "\u{FFFD}\u{FFFD}\u{FFFD}");

    let source = vec![1u8, 2, 3];
    let owned = owned_bytes(&source);
    assert_eq!(owned, source);
    // Like JS `new Uint8Array(bytes)`, a slice-backed input is copied into its own buffer.
    assert_ne!(owned.as_ptr(), source.as_ptr());
}

#[test]
fn is_string_record_cases() {
    assert!(is_string_record(&json!({"a": "b", "c": "d"})));
    assert!(is_string_record(&json!({})));
    assert!(!is_string_record(&json!({"a": 1})));
    assert!(!is_string_record(&json!({"a": "b", "c": null})));
    assert!(!is_string_record(&json!(["a", "b"])));
    assert!(!is_string_record(&json!([])));
    assert!(!is_string_record(&Value::Null));
    assert!(!is_string_record(&json!("text")));
    assert!(!is_string_record(&json!(42)));
    assert!(!is_string_record(&json!(true)));
}

#[test]
fn virtual_path_helpers() {
    assert_eq!(join_path(&[]), "");
    assert_eq!(join_path(&["", ""]), "");
    assert_eq!(join_path(&["a", "", "b"]), "a/b");
    assert_eq!(join_path(&["a/b", "c"]), "a/b/c");
    assert_eq!(file_path("f.txt", None), "f.txt");
    assert_eq!(file_path("f.txt", Some("")), "f.txt");
    assert_eq!(file_path("f.txt", Some("dir/sub")), "dir/sub/f.txt");

    assert_eq!(
        split_path("a/b/c.txt", None),
        SplitPath {
            name: "c.txt".to_string(),
            path: Some("a/b".to_string())
        }
    );
    assert_eq!(
        split_path("a\\b\\c.txt", Some("p")),
        SplitPath {
            name: "c.txt".to_string(),
            path: Some("p/a/b".to_string())
        }
    );
    assert_eq!(
        split_path("./a/../b/./c.txt", None),
        SplitPath {
            name: "c.txt".to_string(),
            path: Some("a/b".to_string())
        }
    );
    assert_eq!(
        split_path("c.txt", None),
        SplitPath {
            name: "c.txt".to_string(),
            path: None
        }
    );
    assert_eq!(
        split_path("c.txt", Some("p/q")),
        SplitPath {
            name: "c.txt".to_string(),
            path: Some("p/q".to_string())
        }
    );
    // Everything filtered out: JS `parts.pop() ?? entryPath` falls back to the raw entry.
    assert_eq!(
        split_path("../..", None),
        SplitPath {
            name: "../..".to_string(),
            path: None
        }
    );
    assert_eq!(
        split_path("", Some("p")),
        SplitPath {
            name: "".to_string(),
            path: Some("p".to_string())
        }
    );
    assert_eq!(
        split_path("/leading//double//file.bin", Some("base")),
        SplitPath {
            name: "file.bin".to_string(),
            path: Some("base/leading/double".to_string())
        }
    );

    assert_eq!(extracted_parent("a.zip", None, false), None);
    assert_eq!(
        extracted_parent("a.zip", Some("dir"), false),
        Some("dir".to_string())
    );
    assert_eq!(extracted_parent("a.zip", None, true), Some("a".to_string()));
    assert_eq!(
        extracted_parent("a.tar.gz", None, true),
        Some("a.tar".to_string())
    );
    assert_eq!(
        extracted_parent("a.zip", Some("dir"), true),
        Some("dir/a".to_string())
    );
    assert_eq!(
        extracted_parent(".bashrc", Some("dir"), true),
        Some("dir/.bashrc".to_string())
    );
    assert_eq!(
        extracted_parent("a.zip", Some(""), true),
        Some("a".to_string())
    );
}

// ---------------------------------------------------------------------------
// Settings.ts
// ---------------------------------------------------------------------------

#[test]
fn shared_settings_table_order_content_flags_and_specs() {
    let table = settings();
    let keys: Vec<&str> = table.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        [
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
            "compression"
        ]
    );
    assert_eq!(table.len(), 11);

    let content: Vec<&str> = table
        .iter()
        .filter(|(_, s)| s.content)
        .map(|(k, _)| k.as_str())
        .collect();
    assert_eq!(
        content,
        ["width", "height", "fps", "sampleRate", "channels"]
    );
    for (key, setting) in table {
        assert_eq!(is_shared(key), true);
        assert!(
            matches!(
                setting.spec.display.category.as_deref(),
                Some("size" | "quality" | "video" | "audio" | "archive")
            ),
            "category of {key}"
        );
    }
    assert!(!is_shared("bogus"));
    assert!(!is_shared("toString"));
    assert!(!is_shared("constructor"));

    let width = &table["width"].spec;
    assert_eq!(width.display.label.as_deref(), Some("Width"));
    assert_eq!(width.display.unit.as_deref(), Some("px"));
    assert_eq!(width.display.category.as_deref(), Some("size"));
    assert_eq!(
        width.kind,
        OptionSpecKind::Number {
            min: Some(1.0),
            max: None,
            integer: Some(true)
        }
    );
    let height = &table["height"].spec;
    assert_eq!(height.display.label.as_deref(), Some("Height"));
    assert_eq!(height.display.unit.as_deref(), Some("px"));
    assert_eq!(
        height.kind,
        OptionSpecKind::Number {
            min: Some(1.0),
            max: None,
            integer: Some(true)
        }
    );
    let quality = &table["quality"].spec;
    assert_eq!(quality.display.label.as_deref(), Some("Quality"));
    assert_eq!(quality.display.unit, None);
    assert_eq!(quality.display.category.as_deref(), Some("quality"));
    assert_eq!(
        quality.kind,
        OptionSpecKind::Number {
            min: Some(1.0),
            max: Some(100.0),
            integer: Some(true)
        }
    );
    let video_codec = &table["videoCodec"].spec;
    assert_eq!(video_codec.display.label.as_deref(), Some("Codec"));
    assert_eq!(video_codec.display.category.as_deref(), Some("video"));
    assert_eq!(video_codec.kind, OptionSpecKind::Enum { values: vec![] });
    let fps = &table["fps"].spec;
    assert_eq!(fps.display.label.as_deref(), Some("Frame rate"));
    assert_eq!(fps.display.unit.as_deref(), Some("fps"));
    assert_eq!(fps.display.category.as_deref(), Some("video"));
    assert_eq!(
        fps.kind,
        OptionSpecKind::Number {
            min: Some(1.0),
            max: Some(240.0),
            integer: None
        }
    );
    let video_bitrate = &table["videoBitrate"].spec;
    assert_eq!(video_bitrate.display.label.as_deref(), Some("Bitrate"));
    assert_eq!(video_bitrate.display.unit.as_deref(), Some("kbps"));
    assert_eq!(
        video_bitrate.kind,
        OptionSpecKind::Number {
            min: Some(1.0),
            max: None,
            integer: Some(true)
        }
    );
    let audio_codec = &table["audioCodec"].spec;
    assert_eq!(audio_codec.display.label.as_deref(), Some("Codec"));
    assert_eq!(audio_codec.display.category.as_deref(), Some("audio"));
    assert_eq!(audio_codec.kind, OptionSpecKind::Enum { values: vec![] });
    let audio_bitrate = &table["audioBitrate"].spec;
    assert_eq!(audio_bitrate.display.label.as_deref(), Some("Bitrate"));
    assert_eq!(audio_bitrate.display.unit.as_deref(), Some("kbps"));
    assert_eq!(
        audio_bitrate.kind,
        OptionSpecKind::Number {
            min: Some(1.0),
            max: None,
            integer: Some(true)
        }
    );
    let sample_rate = &table["sampleRate"].spec;
    assert_eq!(sample_rate.display.label.as_deref(), Some("Sample rate"));
    assert_eq!(sample_rate.display.unit.as_deref(), Some("Hz"));
    assert_eq!(sample_rate.display.category.as_deref(), Some("audio"));
    assert_eq!(
        sample_rate.kind,
        OptionSpecKind::Number {
            min: Some(1000.0),
            max: Some(384000.0),
            integer: Some(true)
        }
    );
    let channels = &table["channels"].spec;
    assert_eq!(channels.display.label.as_deref(), Some("Channels"));
    assert_eq!(channels.display.unit, None);
    assert_eq!(
        channels.kind,
        OptionSpecKind::Number {
            min: Some(1.0),
            max: Some(8.0),
            integer: Some(true)
        }
    );
    let compression = &table["compression"].spec;
    assert_eq!(
        compression.display.label.as_deref(),
        Some("Compression level")
    );
    assert_eq!(compression.display.unit, None);
    assert_eq!(compression.display.category.as_deref(), Some("archive"));
    assert_eq!(
        compression.kind,
        OptionSpecKind::Number {
            min: Some(0.0),
            max: Some(9.0),
            integer: Some(true)
        }
    );

    // Serialization omits content:false and flattens display + kind.
    let width_json = serde_json::to_value(&table["width"]).unwrap();
    assert_eq!(
        width_json,
        json!({
            "content": true,
            "label": "Width",
            "unit": "px",
            "category": "size",
            "type": "number",
            "min": 1.0,
            "integer": true
        })
    );
    let quality_json = serde_json::to_value(&table["quality"]).unwrap();
    assert_eq!(
        quality_json,
        json!({
            "label": "Quality",
            "category": "quality",
            "type": "number",
            "min": 1.0,
            "max": 100.0,
            "integer": true
        })
    );
    assert!(quality_json.get("content").is_none());
    let codec_json = serde_json::to_value(&table["videoCodec"]).unwrap();
    assert_eq!(
        codec_json,
        json!({"label": "Codec", "category": "video", "type": "enum", "values": []})
    );

    // A parsed SharedSetting round-trips through serde.
    let parsed: SharedSetting = serde_json::from_value(json!({
        "content": true,
        "label": "Thing",
        "type": "boolean"
    }))
    .unwrap();
    assert!(parsed.content);
    assert_eq!(parsed.spec.display.label.as_deref(), Some("Thing"));
    assert_eq!(parsed.spec.kind, OptionSpecKind::Boolean);

    let categories = setting_categories();
    let cat_keys: Vec<&str> = categories.keys().copied().collect();
    assert_eq!(
        cat_keys,
        ["size", "quality", "video", "audio", "archive", "other"]
    );
    assert_eq!(
        categories["size"],
        ("Size", Some("Streches the image when both are set."))
    );
    assert_eq!(
        categories["quality"],
        (
            "Quality",
            Some("1 is the smallest file, 100 the best quality.")
        )
    );
    assert_eq!(categories["video"], ("Video", None));
    assert_eq!(categories["audio"], ("Audio", None));
    assert_eq!(
        categories["archive"],
        (
            "Archive",
            Some("0 stores files uncompressed, 9 is the smallest.")
        )
    );
    assert_eq!(categories["other"], ("Other", None));
}

#[test]
fn option_validation_number_bounds_and_integers() {
    let spec: OptionSpec = serde_json::from_value(json!({
        "type": "number", "min": 1, "max": 10, "integer": true
    }))
    .unwrap();
    assert!(is_valid_option(&spec, &json!(1)));
    assert!(is_valid_option(&spec, &json!(10)));
    assert!(is_valid_option(&spec, &json!(5)));
    assert!(is_valid_option(&spec, &json!(5.0)));
    assert!(!is_valid_option(&spec, &json!(0)));
    assert!(!is_valid_option(&spec, &json!(11)));
    assert!(!is_valid_option(&spec, &json!(5.5)));
    assert!(!is_valid_option(&spec, &json!(1.0001)));
    assert!(!is_valid_option(&spec, &json!("5")));
    assert!(!is_valid_option(&spec, &json!(true)));
    assert!(!is_valid_option(&spec, &json!(null)));
    assert!(!is_valid_option(&spec, &json!([5])));
    assert!(!is_valid_option(&spec, &json!({"value": 5})));

    let float_spec: OptionSpec =
        serde_json::from_value(json!({"type": "number", "min": 1, "max": 2.5})).unwrap();
    assert!(is_valid_option(&float_spec, &json!(1)));
    assert!(is_valid_option(&float_spec, &json!(1.5)));
    assert!(is_valid_option(&float_spec, &json!(2.5)));
    assert!(!is_valid_option(&float_spec, &json!(0.999)));
    assert!(!is_valid_option(&float_spec, &json!(2.5001)));

    let integer_flag: OptionSpec =
        serde_json::from_value(json!({"type": "number", "integer": true})).unwrap();
    assert!(is_valid_option(&integer_flag, &json!(-1000000)));
    assert!(is_valid_option(&integer_flag, &json!(0)));
    assert!(!is_valid_option(&integer_flag, &json!(0.5)));

    let unbounded: OptionSpec = serde_json::from_value(json!({"type": "number"})).unwrap();
    assert!(is_valid_option(&unbounded, &json!(-999999)));
    assert!(is_valid_option(&unbounded, &json!(1e300)));
    assert!(!is_valid_option(&unbounded, &json!("1")));
}

#[test]
fn option_validation_enum_boolean_string() {
    let enum_spec: OptionSpec =
        serde_json::from_value(json!({"type": "enum", "values": ["a", "b"]})).unwrap();
    assert!(is_valid_option(&enum_spec, &json!("a")));
    assert!(is_valid_option(&enum_spec, &json!("b")));
    assert!(!is_valid_option(&enum_spec, &json!("c")));
    assert!(!is_valid_option(&enum_spec, &json!("A")));
    assert!(!is_valid_option(&enum_spec, &json!(1)));
    assert!(!is_valid_option(&enum_spec, &json!(null)));
    let empty_enum: OptionSpec =
        serde_json::from_value(json!({"type": "enum", "values": []})).unwrap();
    assert!(!is_valid_option(&empty_enum, &json!("")));

    let bool_spec: OptionSpec = serde_json::from_value(json!({"type": "boolean"})).unwrap();
    assert!(is_valid_option(&bool_spec, &json!(true)));
    assert!(is_valid_option(&bool_spec, &json!(false)));
    assert!(!is_valid_option(&bool_spec, &json!("true")));
    assert!(!is_valid_option(&bool_spec, &json!(1)));
    assert!(!is_valid_option(&bool_spec, &json!(null)));

    // maxLength counts UTF-16 code units (JS `value.length`): "😀" is 2 units.
    let len_spec: OptionSpec =
        serde_json::from_value(json!({"type": "string", "maxLength": 2})).unwrap();
    assert!(is_valid_option(&len_spec, &json!("")));
    assert!(is_valid_option(&len_spec, &json!("ab")));
    assert!(is_valid_option(&len_spec, &json!("😀")));
    assert!(!is_valid_option(&len_spec, &json!("abc")));
    assert!(!is_valid_option(&len_spec, &json!("😀a")));
    assert!(!is_valid_option(&len_spec, &json!(2)));
    assert!(!is_valid_option(&len_spec, &json!(null)));

    let plain_string: OptionSpec = serde_json::from_value(json!({"type": "string"})).unwrap();
    assert!(is_valid_option(&plain_string, &json!("")));
    assert!(is_valid_option(&plain_string, &json!("anything 😀")));
    assert!(!is_valid_option(&plain_string, &json!(true)));

    // Patterns are wrapped in ^(?:...)$ with the u flag.
    let pat: OptionSpec =
        serde_json::from_value(json!({"type": "string", "pattern": "[a-z]+"})).unwrap();
    assert!(is_valid_option(&pat, &json!("abc")));
    assert!(!is_valid_option(&pat, &json!("abc1")));
    assert!(!is_valid_option(&pat, &json!("1abc")));
    assert!(!is_valid_option(&pat, &json!("ABC")));
    assert!(!is_valid_option(&pat, &json!("")));
    assert!(is_valid_option(&pat, &json!("a\nb")) == false);

    let alt: OptionSpec =
        serde_json::from_value(json!({"type": "string", "pattern": "a|b"})).unwrap();
    assert!(is_valid_option(&alt, &json!("a")));
    assert!(is_valid_option(&alt, &json!("b")));
    assert!(!is_valid_option(&alt, &json!("ab")));
    assert!(!is_valid_option(&alt, &json!("ba")));
    assert!(!is_valid_option(&alt, &json!("")));

    let digits: OptionSpec =
        serde_json::from_value(json!({"type": "string", "pattern": "^\\d{2}$"})).unwrap();
    assert!(is_valid_option(&digits, &json!("12")));
    assert!(!is_valid_option(&digits, &json!("123")));

    let invalid_pattern: OptionSpec =
        serde_json::from_value(json!({"type": "string", "pattern": "("})).unwrap();
    assert!(!is_valid_option(&invalid_pattern, &json!("anything")));
    assert!(!is_valid_option(&invalid_pattern, &json!("")));

    let both: OptionSpec = serde_json::from_value(json!({
        "type": "string", "maxLength": 3, "pattern": "[a-z]+"
    }))
    .unwrap();
    assert!(is_valid_option(&both, &json!("ab")));
    assert!(!is_valid_option(&both, &json!("abcd")));
    assert!(!is_valid_option(&both, &json!("AB")));
}

#[test]
fn shared_format_option_resolution_and_sanitize() {
    let format = formats::webp()
        .builder("webp")
        .options(inline_options(json!({
            "width": true,
            "quality": true,
            "alpha": {"type": "number", "min": 0, "max": 255, "integer": true},
            "label": {"type": "string", "maxLength": 2},
            "disabled": false
        })))
        .from_to(true, true);

    assert!(spec_of(&format, "width").is_some());
    assert_eq!(
        spec_of(&format, "width").unwrap().kind,
        OptionSpecKind::Number {
            min: Some(1.0),
            max: None,
            integer: Some(true)
        }
    );
    assert_eq!(spec_of(&format, "alpha").unwrap().display.label, None);
    assert!(spec_of(&format, "disabled").is_none());
    assert!(spec_of(&format, "height").is_none());
    assert!(spec_of(&formats::png().builder("png").from_to(true, true), "width").is_none());

    let input = options(json!({
        "height": 50,
        "alpha": 3,
        "width": 100,
        "nope": true,
        "quality": 0,
        "label": "😀",
        "disabled": 1
    }));
    let sanitized = sanitize_options(&format, Some(&input));
    let keys: Vec<&str> = sanitized.keys().map(String::as_str).collect();
    assert_eq!(keys, ["alpha", "width", "label"]);
    assert_eq!(sanitized["alpha"], json!(3));
    assert_eq!(sanitized["width"], json!(100));
    assert_eq!(sanitized["label"], json!("😀"));

    assert!(sanitize_options(&format, None).is_empty());
    assert!(sanitize_options(&format, Some(&options(json!({})))).is_empty());
    let rejected = sanitize_options(
        &format,
        Some(&options(
            json!({"alpha": 256, "width": 0, "label": "abc", "quality": 101}),
        )),
    );
    assert!(rejected.is_empty());
}

#[test]
fn option_accessors_and_keys() {
    let opts = options(json!({"n": 5, "f": 5.5, "zero": 0, "s": "hi", "b": true, "nul": null}));
    assert_eq!(number_option(Some(&opts), "n"), Some(5.0));
    assert_eq!(number_option(Some(&opts), "f"), Some(5.5));
    assert_eq!(number_option(Some(&opts), "zero"), Some(0.0));
    assert_eq!(number_option(Some(&opts), "s"), None);
    assert_eq!(number_option(Some(&opts), "b"), None);
    assert_eq!(number_option(Some(&opts), "nul"), None);
    assert_eq!(number_option(Some(&opts), "missing"), None);
    assert_eq!(number_option(None, "n"), None);
    assert_eq!(string_option(Some(&opts), "s"), Some("hi"));
    assert_eq!(string_option(Some(&opts), "n"), None);
    assert_eq!(string_option(Some(&opts), "b"), None);
    assert_eq!(string_option(Some(&opts), "missing"), None);
    assert_eq!(string_option(None, "s"), None);

    assert_eq!(qualify_key("FFmpeg", "quality"), "quality");
    assert_eq!(qualify_key("FFmpeg", "width"), "width");
    assert_eq!(qualify_key("FFmpeg", "preset"), "FFmpeg/preset");
    assert_eq!(qualify_key("canvasToBlob", "a/b"), "canvasToBlob/a/b");
    assert_eq!(qualify_key("", "x"), "/x");

    let handler = HandlerDefinition::new("FFmpeg");
    let format = formats::mp3().builder("mp3").from_to(true, true);
    let node = ConvertPathNode::new(handler.clone(), format.clone());
    assert_eq!(local_key(&node, "width").as_deref(), Some("width"));
    assert_eq!(local_key(&node, "FFmpeg/preset").as_deref(), Some("preset"));
    assert_eq!(local_key(&node, "FFmpeg/a/b").as_deref(), Some("a/b"));
    assert_eq!(local_key(&node, "FFmpeg/").as_deref(), Some(""));
    assert_eq!(local_key(&node, "FFmpeg/width"), None);
    assert_eq!(local_key(&node, "other/preset"), None);
    assert_eq!(local_key(&node, "preset"), None);
    assert_eq!(local_key(&node, "FFmpeg"), None);
    let unnamed = ConvertPathNode::new(HandlerDefinition::new(""), format);
    assert_eq!(local_key(&unnamed, "/x").as_deref(), Some("x"));
}

#[test]
fn step_and_path_option_support() {
    let handler = HandlerDefinition::new("FFmpeg");
    let mp3 = formats::mp3()
        .builder("mp3")
        .options(inline_options(json!({
            "width": true,
            "preset": {"type": "enum", "values": ["fast", "slow"]},
            "bitrate": {"type": "number", "min": 1, "max": 320, "integer": true},
            "label": {"type": "string", "maxLength": 3}
        })))
        .from_to(true, true);
    let node = ConvertPathNode::new(handler.clone(), mp3.clone());

    assert!(step_supports(&node, "width", &json!(100)));
    assert!(!step_supports(&node, "width", &json!(0)));
    assert!(!step_supports(&node, "height", &json!(100)));
    assert!(step_supports(&node, "FFmpeg/preset", &json!("fast")));
    assert!(!step_supports(&node, "FFmpeg/preset", &json!("turbo")));
    assert!(!step_supports(&node, "preset", &json!("fast")));
    assert!(!step_supports(&node, "other/preset", &json!("fast")));
    assert!(!step_supports(&node, "FFmpeg/width", &json!(100)));
    assert!(step_supports(&node, "FFmpeg/bitrate", &json!(320)));
    assert!(!step_supports(&node, "FFmpeg/bitrate", &json!(321)));
    assert!(!step_supports(&node, "FFmpeg/bitrate", &json!(12.5)));
    assert!(step_supports(&node, "FFmpeg/label", &json!("abc")));
    assert!(!step_supports(&node, "FFmpeg/label", &json!("abcd")));

    let bare_format = formats::mp3().builder("mp3").from_to(true, true);
    let bare = ConvertPathNode::new(handler.clone(), bare_format);
    assert!(!step_supports(&bare, "width", &json!(100)));

    // pathSupportsOptions: every setting must be accepted by the last step, and the path
    // must contain at least one conversion (length > 1). Empty settings always pass.
    let first = ConvertPathNode::new(
        HandlerDefinition::new("canvasToBlob"),
        formats::png().builder("png").lossless().from_to(true, true),
    );
    let second = ConvertPathNode::new(
        handler.clone(),
        formats::mp3()
            .builder("mp3")
            .options(inline_options(
                json!({"width": true, "preset": {"type": "enum", "values": ["fast"]}}),
            ))
            .from_to(true, true),
    );
    let path = vec![first.clone(), second.clone()];
    assert!(path_supports_options(&path, &options(json!({}))));
    assert!(path_supports_options(
        &path,
        &options(json!({"width": 100}))
    ));
    assert!(path_supports_options(
        &path,
        &options(json!({"width": 100, "FFmpeg/preset": "fast"}))
    ));
    assert!(!path_supports_options(&path, &options(json!({"width": 0}))));
    assert!(!path_supports_options(
        &path,
        &options(json!({"height": 100}))
    ));
    assert!(!path_supports_options(
        &path,
        &options(json!({"width": 100, "height": 100}))
    ));
    assert!(!path_supports_options(
        &path,
        &options(json!({"FFmpeg/preset": "slow"}))
    ));

    // Last step is the first node: its own options do not count as the last step here.
    let reversed = vec![second.clone(), first.clone()];
    assert!(!path_supports_options(
        &reversed,
        &options(json!({"width": 100}))
    ));
    assert!(path_supports_options(&reversed, &options(json!({}))));

    // A single node never supports non-empty settings, even if the node itself does.
    assert!(path_supports_options(
        &[second.clone()],
        &options(json!({}))
    ));
    assert!(!path_supports_options(
        &[second.clone()],
        &options(json!({"width": 100}))
    ));
    assert!(path_supports_options(&[], &options(json!({}))));
    assert!(!path_supports_options(&[], &options(json!({"width": 100}))));
}

fn distribute_fixture() -> Vec<ConvertPathNode> {
    let canvas = HandlerDefinition::new("canvasToBlob");
    let meyda = HandlerDefinition::new("meyda");
    let ffmpeg = HandlerDefinition::new("FFmpeg");

    let png = formats::png().builder("png").lossless().from_to(true, true);
    let wav = formats::wav()
        .builder("wav")
        .options(inline_options(json!({
            "width": true,
            "tag": {"type": "enum", "values": ["x", "y"]}
        })))
        .from_to(true, true);
    let mp3 = formats::mp3()
        .builder("mp3")
        .options(inline_options(json!({
            "width": true,
            "quality": true,
            "preset": {"type": "enum", "values": ["fast", "slow"]},
            "crf": {"type": "number", "min": 0, "max": 51, "integer": true}
        })))
        .from_to(true, true);

    let first = ConvertPathNode::with_options(canvas, png, options(json!({"old": 1})));
    let second =
        ConvertPathNode::with_options(meyda, wav, options(json!({"width": 999, "tag": "y"})));
    let third = ConvertPathNode::new(ffmpeg, mp3);
    vec![first, second, third]
}

#[test]
fn distribute_options_content_and_non_content() {
    let path = distribute_fixture();
    let original = path.clone();
    let input = options(json!({
        "width": 1280,
        "height": 720,
        "quality": 50,
        "FFmpeg/preset": "fast",
        "FFmpeg/crf": 23,
        "meyda/tag": "x",
        "unknown": 1
    }));
    let result = distribute_options(&path, &input);
    assert_eq!(result.unsupported, vec!["height", "meyda/tag", "unknown"]);
    assert_eq!(result.path.len(), 3);

    // Content settings go to every step after the first that supports them.
    assert_eq!(result.path[0].options, None);
    assert_eq!(
        result.path[1].options,
        Some(options(json!({"width": 1280})))
    );
    // Non-content settings only go to the last step, with handler prefixes stripped.
    let third = result.path[2].options.clone().unwrap();
    let keys: Vec<&str> = third.keys().map(String::as_str).collect();
    assert_eq!(keys, ["width", "quality", "preset", "crf"]);
    assert_eq!(third["width"], json!(1280));
    assert_eq!(third["quality"], json!(50));
    assert_eq!(third["preset"], json!("fast"));
    assert_eq!(third["crf"], json!(23));

    // Fresh nodes: old options are neither kept nor mutated on the input path.
    assert_eq!(path, original);
    assert_eq!(path[0].options, Some(options(json!({"old": 1}))));
    assert_eq!(
        path[1].options,
        Some(options(json!({"width": 999, "tag": "y"})))
    );
    assert_ne!(result.path[0], path[0]);
    assert_eq!(result.path[0].handler.name, "canvasToBlob");
    assert_eq!(result.path[0].format.format, "png");
    assert_eq!(result.path[2].handler.name, "FFmpeg");
    assert_eq!(result.path[2].format.format, "mp3");
    assert_eq!(result.path[2].options.as_ref().unwrap().len(), 4);

    // No settings: path is rebuilt without options and nothing is unsupported.
    let empty = distribute_options(&path, &options(json!({})));
    assert!(empty.unsupported.is_empty());
    assert!(empty.path.iter().all(|node| node.options.is_none()));
}

#[test]
fn distribute_options_passes_oracle_sample() {
    // Matches `distributeSample` in tests/fixtures/extra-oracle.json.
    let ffmpeg = HandlerDefinition::new("FFmpeg");
    let canvas = HandlerDefinition::new("canvasToBlob");
    let meyda = HandlerDefinition::new("meyda");
    let path = vec![
        ConvertPathNode::new(
            canvas,
            formats::png().builder("png").lossless().from_to(true, true),
        ),
        ConvertPathNode::new(meyda, formats::wav().builder("wav").from_to(true, true)),
        ConvertPathNode::new(
            ffmpeg,
            formats::mp3()
                .builder("mp3")
                .options(inline_options(
                    json!({"width": {"type": "number", "min": 10}}),
                ))
                .from_to(true, true),
        ),
    ];
    let result = distribute_options(&path, &options(json!({"width": 12.5, "height": 20})));
    assert_eq!(result.unsupported, vec!["height"]);
    assert_eq!(result.path[0].options, None);
    assert_eq!(result.path[1].options, None);
    assert_eq!(
        result.path[2].options,
        Some(options(json!({"width": 12.5})))
    );
}

#[test]
fn distribute_options_edge_cases() {
    let ffmpeg = HandlerDefinition::new("FFmpeg");
    let format = formats::mp3()
        .builder("mp3")
        .options(inline_options(json!({"width": true, "quality": true})))
        .from_to(true, true);
    let single = vec![ConvertPathNode::new(ffmpeg.clone(), format.clone())];

    // A one-node path has no step to receive anything: content starts at index 1 and
    // non-content starts at max(1, len - 1) = 1.
    let result = distribute_options(&single, &options(json!({"width": 100, "quality": 50})));
    assert_eq!(result.unsupported, vec!["width", "quality"]);
    assert_eq!(result.path.len(), 1);
    assert_eq!(result.path[0].options, None);

    // Empty path: every setting is unsupported.
    let result = distribute_options(&[], &options(json!({"width": 100, "FFmpeg/quality": 50})));
    assert_eq!(result.unsupported, vec!["width", "FFmpeg/quality"]);
    assert!(result.path.is_empty());

    // Two-node path: non-content starts at max(1, 2 - 1) = 1 (the last node).
    let other = ConvertPathNode::new(
        HandlerDefinition::new("meyda"),
        formats::wav().builder("wav").from_to(true, true),
    );
    let pair = vec![other, single[0].clone()];
    let result = distribute_options(&pair, &options(json!({"width": 100, "quality": 50})));
    assert!(result.unsupported.is_empty());
    assert_eq!(result.path[0].options, None);
    assert_eq!(
        result.path[1].options,
        Some(options(json!({"width": 100, "quality": 50})))
    );

    // Invalid values are unsupported and do not attach partial options.
    let result = distribute_options(&pair, &options(json!({"width": 0, "quality": 101})));
    assert_eq!(result.unsupported, vec!["width", "quality"]);
    assert!(result.path.iter().all(|node| node.options.is_none()));

    // A qualified key whose local part is a shared setting is rejected by localKey.
    let result = distribute_options(
        &pair,
        &options(json!({"FFmpeg/width": 100, "other/quality": 50})),
    );
    assert_eq!(result.unsupported, vec!["FFmpeg/width", "other/quality"]);
    assert!(result.path.iter().all(|node| node.options.is_none()));

    // A scoped content key still only targets steps of that handler; the earlier step is skipped.
    let meyda_with_tag = ConvertPathNode::new(
        HandlerDefinition::new("meyda"),
        formats::wav()
            .builder("wav")
            .options(inline_options(
                json!({"tag": {"type": "enum", "values": ["x"]}}),
            ))
            .from_to(true, true),
    );
    let pair = vec![meyda_with_tag.clone(), single[0].clone()];
    let result = distribute_options(&pair, &options(json!({"meyda/tag": "x"})));
    // Non-content goes only to the last step (FFmpeg), which does not accept meyda/tag.
    assert_eq!(result.unsupported, vec!["meyda/tag"]);
    assert!(result.path.iter().all(|node| node.options.is_none()));

    // Qualified content? Custom keys are not in Settings, so never content.
    let result = distribute_options(&pair, &options(json!({"meyda/tag": "x"})));
    assert_eq!(result.unsupported, vec!["meyda/tag"]);
}

#[test]
fn format_option_decl_deserialization_variants() {
    let opts = inline_options(json!({
        "a": true,
        "b": false,
        "c": {"type": "boolean", "label": "C"}
    }));
    let keys: Vec<&str> = opts.keys().map(String::as_str).collect();
    assert_eq!(keys, ["a", "b", "c"]);
    assert_eq!(&opts["a"], &FormatOptionDecl::Shared(true));
    assert_eq!(&opts["b"], &FormatOptionDecl::Shared(false));
    match &opts["c"] {
        FormatOptionDecl::Spec(spec) => {
            assert_eq!(spec.kind, OptionSpecKind::Boolean);
            assert_eq!(spec.display.label.as_deref(), Some("C"));
        }
        other => panic!("expected inline spec, got {other:?}"),
    }
    // Shared(false) never resolves a spec.
    assert!(
        spec_of(
            &formats::png()
                .builder("p")
                .options(opts)
                .from_to(true, true),
            "b"
        )
        .is_none()
    );
}

// ---------------------------------------------------------------------------
// normalizeMimeType.ts
// ---------------------------------------------------------------------------

#[test]
fn mime_aliases_normalize() {
    assert_eq!(normalize_mime_type("audio/x-wav"), "audio/wav");
    assert_eq!(normalize_mime_type("audio/vnd.wave"), "audio/wav");
    assert_eq!(normalize_mime_type("application/ogg"), "audio/ogg");
    assert_eq!(
        normalize_mime_type("application/x-gzip"),
        "application/gzip"
    );
    assert_eq!(normalize_mime_type("application/zst"), "application/zstd");
    assert_eq!(
        normalize_mime_type("application/x-zstd"),
        "application/zstd"
    );
    assert_eq!(normalize_mime_type("image/x-icns"), "image/icns");
    assert_eq!(
        normalize_mime_type("image/x-icon"),
        "image/vnd.microsoft.icon"
    );
    assert_eq!(normalize_mime_type("image/qoi"), "image/x-qoi");
    assert_eq!(normalize_mime_type("audio/x-quicktime"), "video/quicktime");
    // Non-aliases are returned unchanged, including case.
    assert_eq!(normalize_mime_type("image/png"), "image/png");
    assert_eq!(normalize_mime_type("IMAGE/PNG"), "IMAGE/PNG");
    assert_eq!(normalize_mime_type(""), "");
    assert_eq!(normalize_mime_type("text/plain"), "text/plain");
}

// ---------------------------------------------------------------------------
// PriorityQueue.ts (oracle cases from extra-oracle.json)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct PqItem {
    id: usize,
    p: f64,
}

#[test]
fn priority_queue_matches_oracle() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/extra-oracle.json")).unwrap();
    let expected: Vec<String> = serde_json::from_value(fixture["pq"].clone()).unwrap();

    let mut q: PriorityQueue<PqItem> = PriorityQueue::new(|a, b| a.p - b.p);
    let priorities = [5.0, 1.0, 4.0, 1.0, 9.0, 2.0, 6.0, 5.0, 3.0, 5.0, 8.0, 9.0];
    let mut log = Vec::new();
    let mut next_id = 0usize;
    for (i, &p) in priorities.iter().enumerate() {
        let item = PqItem { id: next_id, p };
        next_id += 1;
        q.add(item);
        log.push(format!(
            "add{}:{}:{}",
            item.id,
            q.peek().unwrap().id,
            q.size()
        ));
        if i % 3 == 2 {
            log.push(format!("poll:{}:{}", q.poll().unwrap().id, q.size()));
        }
    }
    while !q.empty() {
        log.push(format!("poll:{}:{}", q.poll().unwrap().id, q.size()));
    }
    assert_eq!(log, expected);
    assert!(q.peek().is_none());
    assert_eq!(q.poll().map(|i| i.id), None);
}

#[test]
fn priority_queue_ties_clear_and_size() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/extra-oracle.json")).unwrap();
    // Ties: equal priorities pop in the exact order the TS heap produces.
    let expected_ties: Vec<usize> = serde_json::from_value(fixture["pqTies"].clone()).unwrap();
    let mut q: PriorityQueue<PqItem> = PriorityQueue::new(|a, b| a.p - b.p);
    for (i, p) in [3.0, 1.0, 3.0, 2.0, 1.0, 3.0, 2.0, 1.0, 2.0]
        .into_iter()
        .enumerate()
    {
        q.add(PqItem { id: i, p });
    }
    let mut pops = Vec::new();
    while !q.empty() {
        pops.push(q.poll().unwrap().id);
    }
    assert_eq!(pops, expected_ties);

    // NaN comparator results follow the same `< 0` / `<= 0` checks as the TS heap.
    let expected_nan: Vec<usize> = serde_json::from_value(fixture["pqNaN"].clone()).unwrap();
    let mut q3: PriorityQueue<PqItem> = PriorityQueue::new(|a, b| a.p - b.p);
    for (i, p) in [3.0, f64::NAN, 1.0, 2.0, f64::NAN, 0.0]
        .into_iter()
        .enumerate()
    {
        q3.add(PqItem { id: i, p });
    }
    let mut pops3 = Vec::new();
    while !q3.empty() {
        pops3.push(q3.poll().unwrap().id);
    }
    assert_eq!(pops3, expected_nan);

    let mut empty: PriorityQueue<i32> = PriorityQueue::new(|a, b| (a - b) as f64);
    assert!(empty.empty());
    assert_eq!(empty.size(), 0);
    assert!(empty.peek().is_none());
    assert_eq!(empty.poll(), None);
    empty.add(3);
    empty.add(1);
    empty.add(2);
    assert_eq!(empty.size(), 3);
    assert!(!empty.empty());
    assert_eq!(empty.peek(), Some(&1));
    empty.clear();
    assert!(empty.empty());
    assert_eq!(empty.size(), 0);
}

// ---------------------------------------------------------------------------
// detectFormat.ts
// ---------------------------------------------------------------------------

fn oracle_formats() -> Vec<FileFormat> {
    vec![
        formats::mp3().builder("mp3").from_to(true, true),
        formats::png().builder("png").lossless().from_to(true, true),
        formats::jpeg().builder("jpeg").from_to(true, true),
        formats::svg().builder("svg").lossless().from_to(true, true),
        formats::zip().builder("zip").lossless().to(),
        formats::mp4().builder("mp4").from_to(true, true),
    ]
}

fn match_label(m: FormatMatch) -> &'static str {
    match m {
        FormatMatch::Exact => "exact",
        FormatMatch::Extension => "extension",
        FormatMatch::Mime => "mime",
        FormatMatch::Loose => "loose",
    }
}

#[test]
fn detect_format_matches_ts_oracle() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/detect-oracle.json")).unwrap();
    let table = fixture.as_object().unwrap();
    assert_eq!(table.len(), 13);
    let formats = oracle_formats();

    let mut saw_cases = 0;
    for (file_json, expected) in table {
        let file: FileLike = serde_json::from_str(file_json).unwrap();
        let candidates: Vec<String> =
            serde_json::from_value(expected["candidates"].clone()).unwrap();
        assert_eq!(
            get_mime_candidates(&file),
            candidates,
            "candidates for {file_json}"
        );

        for (loose, key) in [(true, "loose"), (false, "strict")] {
            let labels: Vec<String> = detect_format_matches(&file, &formats, loose)
                .into_iter()
                .map(|entry| format!("{}:{}", entry.format.format, match_label(entry.match_)))
                .collect();
            let want: Vec<String> = serde_json::from_value(expected[key].clone()).unwrap();
            assert_eq!(labels, want, "{key} matches for {file_json}");
        }

        let best: Vec<String> = detect_formats(&file, &formats)
            .into_iter()
            .map(|format| format.format)
            .collect();
        let want_best: Vec<String> = serde_json::from_value(expected["best"].clone()).unwrap();
        assert_eq!(best, want_best, "best formats for {file_json}");
        saw_cases += 1;
    }
    assert_eq!(saw_cases, 13);
}

#[test]
fn mime_type_lookup_matches_mime_package() {
    assert_eq!(mime_get_type("photo.png"), Some("image/png"));
    assert_eq!(mime_get_type("photo.PNG"), Some("image/png"));
    assert_eq!(mime_get_type("folder/sub/photo.JPG"), Some("image/jpeg"));
    assert_eq!(mime_get_type("folder\\sub\\photo.jpg"), Some("image/jpeg"));
    assert_eq!(mime_get_type("archive.tar.gz"), Some("application/gzip"));
    assert_eq!(mime_get_type("weird.bin"), Some("application/octet-stream"));
    // No extension in a folder (the mime@4.1.2 hasPath && !hasDot guard).
    assert_eq!(mime_get_type("folder/noext"), None);
    assert_eq!(mime_get_type("folder\\noext"), None);
    // mime.getType looks up names without a dot as if they were extensions.
    assert_eq!(mime_get_type("png"), Some("image/png"));
    assert_eq!(mime_get_type("noext"), None);
    assert_eq!(mime_get_type(".bashrc"), None);
    assert_eq!(mime_get_type(""), None);
    // Last dot wins; the mime table knows xyz as a chemical format, and a trailing dot
    // looks up the empty extension.
    assert_eq!(mime_get_type("a.txt.xyz"), Some("chemical/x-xyz"));
    assert_eq!(mime_get_type("a.txt."), None);
    assert_eq!(mime_get_type("file.png "), None);
}

#[test]
fn get_mime_candidates_merges_aliases_in_order() {
    // Own type first, then name type, then aliases (mp4 <-> quicktime) in alias order.
    assert_eq!(
        get_mime_candidates(&FileLike::with_type("movie.mov", "video/quicktime")),
        vec!["video/quicktime", "video/mp4"]
    );
    assert_eq!(
        get_mime_candidates(&FileLike::with_type("clip.mp4", "  ")),
        vec!["video/mp4", "video/quicktime"]
    );
    assert_eq!(
        get_mime_candidates(&FileLike::with_type("weird.bin", " audio/x-wav ")),
        vec!["audio/wav", "application/octet-stream"]
    );
    // A type reported by the browser is normalized and comes first even when the name implies
    // a different type.
    assert_eq!(
        get_mime_candidates(&FileLike::with_type("photo.png", "image/jpeg")),
        vec!["image/jpeg", "image/png"]
    );
    // Duplicates collapse.
    assert_eq!(
        get_mime_candidates(&FileLike::with_type("photo.png", "image/png")),
        vec!["image/png"]
    );
    assert_eq!(
        get_mime_candidates(&FileLike::new("noext")),
        Vec::<String>::new()
    );
    assert_eq!(
        get_mime_candidates(&FileLike::with_type("noext", "   ")),
        Vec::<String>::new()
    );
    // Browser-reported types are kept verbatim (normalization only maps known aliases), and
    // the name still contributes the mime package's chemical/x-xyz guess for `.xyz`.
    assert_eq!(
        get_mime_candidates(&FileLike::with_type("a.xyz", "APPLICATION/X-THING")),
        vec!["APPLICATION/X-THING", "chemical/x-xyz"]
    );
}

#[test]
fn detect_format_match_ordering_ties_and_best_only() {
    // Custom formats with unique extensions/mimes so the mime table does not interfere.
    let make = |name: &str, short: &str, ext: &str, mime: &str, internal: &str| {
        FormatDefinition::new(name, short, ext, mime, Category::Data)
            .builder(internal)
            .from_to(true, true)
    };
    let f_exact = make("Exact", "exact", "qqx", "application/x-unique-qqx", "i1");
    let f_ext = make("ExtOnly", "extonly", "qqx", "application/x-other", "i2");
    let f_mime = make(
        "MimeOnly",
        "mimeonly",
        "zzz",
        "application/x-unique-qqx",
        "i3",
    );
    let f_ext2 = make("ExtTie", "exttie", "qqx", "application/x-another", "i4");
    let f_loose_ext = make("LooseExt", "looseext", "xqqx", "application/x-loose", "i5");
    let f_loose_name = make(
        "LooseName",
        "nameqqx",
        "loose1",
        "application/x-loose2",
        "i6",
    );
    let f_loose_internal = make(
        "LooseInternal",
        "looseint",
        "loose2",
        "application/x-loose3",
        "iqqx7",
    );
    let f_none = make("None", "none", "nothing", "application/x-none", "i8");
    let list = vec![
        f_none.clone(),
        f_ext.clone(),
        f_mime.clone(),
        f_ext2.clone(),
        f_exact.clone(),
        f_loose_ext.clone(),
        f_loose_name.clone(),
        f_loose_internal.clone(),
    ];

    let file = FileLike::with_type("thing.qqx", "application/x-unique-qqx");
    let strict = detect_format_matches(&file, &list, false);
    let labels: Vec<(&str, FormatMatch)> = strict
        .iter()
        .map(|entry| (entry.format.format.as_str(), entry.match_))
        .collect();
    // Exact first, then Extension ties in input order, then Mime; no loose-only formats.
    assert_eq!(
        labels,
        vec![
            ("exact", FormatMatch::Exact),
            ("extonly", FormatMatch::Extension),
            ("exttie", FormatMatch::Extension),
            ("mimeonly", FormatMatch::Mime),
        ]
    );
    let best = detect_formats(&file, &list);
    assert_eq!(best.len(), 1);
    assert_eq!(best[0].format, "exact");

    // Extension beats MIME when there is no exact match.
    let file2 = FileLike::with_type("thing.qqx", "application/x-other");
    let matches2 = detect_format_matches(&file2, &list, false);
    let labels2: Vec<(&str, FormatMatch)> = matches2
        .iter()
        .map(|entry| (entry.format.format.as_str(), entry.match_))
        .collect();
    // exact: ext qqx + mime other? exact has mime unique-qqx → Extension only.
    // extonly: ext + mime other → Exact.
    assert_eq!(
        labels2,
        vec![
            ("extonly", FormatMatch::Exact),
            ("exttie", FormatMatch::Extension),
            ("exact", FormatMatch::Extension),
        ]
    );

    // Loose matches use extension, short format or internal name fields (case-insensitive)
    // and are only considered when loose = true. No MIME candidates with .qqx here except
    // the reported type, so pick a type unrelated to these custom formats.
    let file3 = FileLike::with_type("thing.qqx", "application/x-unrelated");
    let matches3 = detect_format_matches(&file3, &list, true);
    let loose: Vec<(&str, FormatMatch)> = matches3
        .iter()
        .map(|entry| (entry.format.format.as_str(), entry.match_))
        .collect();
    assert_eq!(
        loose,
        vec![
            ("extonly", FormatMatch::Extension),
            ("exttie", FormatMatch::Extension),
            ("exact", FormatMatch::Extension),
            ("looseext", FormatMatch::Loose),
            ("nameqqx", FormatMatch::Loose),
            ("looseint", FormatMatch::Loose),
        ]
    );
    let strict3 = detect_format_matches(&file3, &list, false);
    assert_eq!(strict3.len(), 3);
    assert!(
        strict3
            .iter()
            .all(|entry| entry.match_ == FormatMatch::Extension)
    );

    // Match ordering constant.
    assert_eq!(
        MATCH_ORDER.map(match_label),
        ["exact", "extension", "mime", "loose"]
    );
    for (index, m) in MATCH_ORDER.into_iter().enumerate() {
        assert_eq!(m.rank(), index);
    }
    assert_eq!(
        serde_json::to_value(FormatMatch::Exact).unwrap(),
        json!("exact")
    );
    assert_eq!(
        serde_json::to_value(FormatMatch::Loose).unwrap(),
        json!("loose")
    );
}

#[test]
fn detect_format_edge_cases() {
    let png = formats::png().builder("png").lossless().from_to(true, true);
    let jpeg = formats::jpeg().builder("jpeg").from_to(true, true);
    let list = vec![png.clone(), jpeg.clone()];

    // No match (the port returns an empty list instead of throwing like the TS source).
    assert!(detect_formats(&FileLike::new("noext"), &list).is_empty());
    assert!(detect_formats(&FileLike::new("photo.png"), &[]).is_empty());
    assert!(detect_format_matches(&FileLike::new("noext"), &list, true).is_empty());

    // detectFormats returns every format sharing the best match quality, in order.
    let png2 = formats::png().builder("png2").from_to(true, true);
    let best = detect_formats(
        &FileLike::new("photo.png"),
        &[png.clone(), png2.clone(), jpeg.clone()],
    );
    assert_eq!(best.len(), 2);
    assert_eq!(best[0].internal, "png");
    assert_eq!(best[1].internal, "png2");

    // Case-insensitive extension match for a custom format whose mime differs from the
    // mime package's guess for `.xyz` (chemical/x-xyz).
    let custom = FormatDefinition::new(
        "Custom",
        "cust",
        "xyz",
        "application/x-custom",
        Category::Data,
    )
    .builder("cust")
    .from_to(true, true);
    let res = detect_format_matches(
        &FileLike::new("A.XYZ"),
        std::slice::from_ref(&custom),
        false,
    );
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].match_, FormatMatch::Extension);
    // But the MIME comparison itself is case-sensitive (only aliases are normalized).
    let res = detect_format_matches(
        &FileLike::with_type("A.XYZ", "APPLICATION/X-CUSTOM"),
        &[custom.clone()],
        false,
    );
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].match_, FormatMatch::Extension);
    assert_eq!(
        get_mime_candidates(&FileLike::with_type("a.xyz", "APPLICATION/X-CUSTOM")),
        vec!["APPLICATION/X-CUSTOM", "chemical/x-xyz"]
    );

    // FormatDefinition::builder with custom options also works for detection.
    let with_opts = formats::png()
        .builder("opt")
        .options(inline_options(json!({"quality": true})))
        .lossless()
        .from_to(true, true);
    let res = detect_format_matches(&FileLike::new("a.png"), &[with_opts.clone()], false);
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].format.options, with_opts.options);
    assert_eq!(res[0].match_, FormatMatch::Exact);
}
