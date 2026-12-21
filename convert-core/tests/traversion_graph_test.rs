//! Tests for `TraversionGraph` and its helpers against the TS oracles
//! (`tests/fixtures/traversion-oracle.json` and `tests/fixtures/extra-oracle.json`).
//!
//! The fixtures were regenerated from the unmodified TypeScript sources after restoring
//! the Unicode arrows (`→`) and multiplication signs (`×`) in the oracle runner's copy.

use convert_core::format_handler::{ConvertPathNode, FileFormat, HandlerDefinition};
use convert_core::formats::{self, Category, special_formats};
use convert_core::settings::{ConvertOptions, FormatOptions, distribute_options};
use convert_core::traversion_graph::{
    CostEntryWithStep, Direction, EdgeKind, GraphData, GraphInitOptions, SearchPathOptions,
    TraversionGraph,
};
use indexmap::IndexMap;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

// ---------------------------------------------------------------------------
// Fixtures and helpers
// ---------------------------------------------------------------------------

fn traversion_fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/traversion-oracle.json")).unwrap()
}

fn extra_fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/extra-oracle.json")).unwrap()
}

fn string_vec(value: &Value) -> Vec<String> {
    serde_json::from_value(value.clone()).expect("array of strings")
}

fn assert_approx(actual: f64, expected: f64, context: &str) {
    let tolerance = 1e-9 * expected.abs().max(1.0);
    assert!(
        (actual - expected).abs() <= tolerance,
        "{context}: expected {expected}, got {actual} (diff {})",
        (actual - expected).abs()
    );
}

fn png_format() -> FileFormat {
    formats::png().builder("png").lossless().from_to(true, true)
}

fn jpeg_format() -> FileFormat {
    formats::jpeg().builder("jpeg").from_to(true, true)
}

fn svg_format() -> FileFormat {
    formats::svg().builder("svg").lossless().from_to(true, true)
}

fn wav_format() -> FileFormat {
    formats::wav().builder("wav").from_to(true, true)
}

fn mp3_format() -> FileFormat {
    formats::mp3().builder("mp3").from_to(true, true)
}

fn mp4_format() -> FileFormat {
    formats::mp4().builder("mp4").lossless().from_to(true, true)
}

fn zip_format() -> FileFormat {
    formats::zip()
        .builder("zip")
        .lossless()
        .from_to(false, true)
}

fn any_from_format() -> FileFormat {
    special_formats::any().builder("ANY").from()
}

fn handler(name: &str, formats: Vec<FileFormat>) -> HandlerDefinition {
    HandlerDefinition {
        name: name.to_string(),
        supported_formats: Some(formats),
        offload: None,
        abortable: None,
        quality: None,
    }
}

fn mk_handlers() -> Vec<HandlerDefinition> {
    vec![
        handler(
            "canvasToBlob",
            vec![png_format(), jpeg_format(), svg_format()],
        ),
        handler(
            "meyda",
            vec![
                jpeg_format(),
                formats::png().builder("png").from_to(true, true),
                wav_format(),
            ],
        ),
        handler(
            "FFmpeg",
            vec![
                png_format(),
                mp3_format(),
                formats::wav().builder("wav").lossless().from_to(true, true),
                mp4_format(),
            ],
        ),
        handler("sevenZip", vec![any_from_format(), zip_format()]),
    ]
}

fn mk_handlers_with_mp3_options(mp3_options: Value) -> Vec<HandlerDefinition> {
    let options: FormatOptions = serde_json::from_value(mp3_options).expect("valid FormatOptions");
    let mut handlers = mk_handlers();
    let ffmpeg = handlers
        .iter_mut()
        .find(|h| h.name == "FFmpeg")
        .expect("FFmpeg handler");
    let supported = ffmpeg.supported_formats.as_mut().unwrap();
    let mp3 = supported
        .iter_mut()
        .find(|f| f.format == "mp3")
        .expect("mp3 format");
    *mp3 = formats::mp3()
        .builder("mp3")
        .options(options)
        .from_to(true, true);
    handlers
}

fn handler_by_name<'a>(handlers: &'a [HandlerDefinition], name: &str) -> &'a HandlerDefinition {
    handlers
        .iter()
        .find(|h| h.name == name)
        .unwrap_or_else(|| panic!("missing handler {name}"))
}

fn node_for(handlers: &[HandlerDefinition], name: &str, format: FileFormat) -> ConvertPathNode {
    ConvertPathNode::new(handler_by_name(handlers, name).clone(), format)
}

fn png_node(handlers: &[HandlerDefinition]) -> ConvertPathNode {
    node_for(handlers, "canvasToBlob", png_format())
}

fn mp3_node(handlers: &[HandlerDefinition]) -> ConvertPathNode {
    node_for(handlers, "FFmpeg", mp3_format())
}

fn zip_node(handlers: &[HandlerDefinition]) -> ConvertPathNode {
    node_for(handlers, "sevenZip", zip_format())
}

fn brief(path: &[ConvertPathNode]) -> String {
    path.iter()
        .map(|node| format!("{}:{}", node.handler.name, node.format.format))
        .collect::<Vec<_>>()
        .join(">")
}

fn briefs(paths: &[Vec<ConvertPathNode>]) -> Vec<String> {
    paths.iter().map(|path| brief(path)).collect()
}

fn format_names(path: &[ConvertPathNode]) -> Vec<String> {
    path.iter().map(|node| node.format.format.clone()).collect()
}

fn simple() -> SearchPathOptions {
    SearchPathOptions {
        simple_mode: true,
        ..Default::default()
    }
}

fn search(
    graph: &mut TraversionGraph,
    from: &ConvertPathNode,
    to: &ConvertPathNode,
    options: SearchPathOptions,
) -> Vec<Vec<ConvertPathNode>> {
    graph.search_path(from, to, options).collect()
}

fn search_simple(
    graph: &mut TraversionGraph,
    from: &ConvertPathNode,
    to: &ConvertPathNode,
) -> Vec<String> {
    briefs(&search(graph, from, to, simple()))
}

fn search_required(
    graph: &mut TraversionGraph,
    from: &ConvertPathNode,
    to: &ConvertPathNode,
    required: Value,
) -> Vec<String> {
    let options = SearchPathOptions {
        simple_mode: true,
        required_settings: serde_json::from_value(required).expect("valid ConvertOptions"),
        ..Default::default()
    };
    briefs(&search(graph, from, to, options))
}

fn init_graph(handlers: Vec<HandlerDefinition>) -> TraversionGraph {
    let mut graph = TraversionGraph::new();
    graph.init(handlers, GraphInitOptions::default());
    graph
}

fn assert_costs_match(actual: &IndexMap<String, f64>, expected: &Value, context: &str) {
    let expected_pairs: Vec<(String, f64)> = serde_json::from_value(expected.clone()).unwrap();
    let actual_keys: Vec<&str> = actual.keys().map(String::as_str).collect();
    let expected_keys: Vec<&str> = expected_pairs.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(actual_keys, expected_keys, "{context}: keys and order");
    for (key, value) in actual {
        let (_, expected_value) = expected_pairs
            .iter()
            .find(|(k, _)| k == key)
            .expect("matching key");
        assert_approx(*value, *expected_value, &format!("{context}[{key}]"));
    }
}

// ---------------------------------------------------------------------------
// traversion-oracle.json: paths, topology, categories and adaptive costs
// ---------------------------------------------------------------------------

#[test]
fn oracle_graph_topology_and_paths_match_ts() {
    let fx = traversion_fixture();
    let handlers = mk_handlers();

    let mut graph = init_graph(handlers.clone());
    let data = graph.get_data();
    assert_eq!(
        data.nodes.len() as u64,
        fx["initNodes"].as_u64().unwrap(),
        "init node count"
    );
    assert_eq!(
        data.edges.len() as u64,
        fx["initEdges"].as_u64().unwrap(),
        "init edge count"
    );
    assert_eq!(data.nodes.len(), 8);
    assert_eq!(data.edges.len(), 41);

    let identifiers: Vec<&str> = data.nodes.iter().map(|n| n.identifier.as_str()).collect();
    assert_eq!(
        identifiers,
        [
            "image/png(png)",
            "image/jpeg(jpeg)",
            "image/svg+xml(svg)",
            "audio/wav(wav)",
            "audio/mpeg(mp3)",
            "video/mp4(mp4)",
            "ANY(ANY)",
            "application/zip(zip)",
        ]
    );
    // Handlers accepting ANY add one "anyInput" edge from every other non-ANY node into
    // their output. sevenZip has 6 such edges: 7 non-ANY nodes minus the zip self-edge.
    let any_inputs: Vec<&str> = data
        .edges
        .iter()
        .filter(|e| e.kind == Some(EdgeKind::AnyInput))
        .map(|e| data.nodes[e.from.index].identifier.as_str())
        .collect();
    assert_eq!(
        any_inputs,
        [
            "image/png(png)",
            "image/jpeg(jpeg)",
            "image/svg+xml(svg)",
            "audio/wav(wav)",
            "audio/mpeg(mp3)",
            "video/mp4(mp4)",
        ]
    );
    assert!(
        data.edges
            .iter()
            .filter(|e| e.kind == Some(EdgeKind::AnyInput))
            .all(|e| e.to.index == 7 && e.from.index != e.to.index)
    );

    let from = png_node(&handlers);
    let to = mp3_node(&handlers);
    assert_eq!(
        search_simple(&mut graph, &from, &to),
        string_vec(&fx["pngToMp3"])
    );
    assert_eq!(string_vec(&fx["pngToMp3"]).len(), 13);

    let mut strict = TraversionGraph::new();
    strict.init(
        handlers.clone(),
        GraphInitOptions {
            strict_categories: true,
            ..Default::default()
        },
    );
    assert_eq!(
        search_simple(&mut strict, &from, &to),
        string_vec(&fx["pngToMp3Strict"])
    );

    // addCategoryChangeCost("image", "audio", 100) updates the default handler-less
    // image→audio entry and survives a rebuild.
    assert!(graph.add_category_change_cost(Category::Image, Category::Audio, 100.0, None, true));
    graph.init(handlers.clone(), GraphInitOptions::default());
    assert_eq!(
        search_simple(&mut graph, &from, &to),
        string_vec(&fx["afterAddCat"])
    );

    let mut updated = TraversionGraph::new();
    updated.update_category_change_cost(Category::Image, Category::Audio, 100.0, None);
    updated.init(handlers.clone(), GraphInitOptions::default());
    assert_eq!(
        search_simple(&mut updated, &from, &to),
        string_vec(&fx["afterUpdateCat"])
    );
    assert!(updated.remove_category_change_cost(Category::Image, Category::Audio, None));
    updated.init(handlers.clone(), GraphInitOptions::default());
    assert_eq!(
        search_simple(&mut updated, &from, &to),
        string_vec(&fx["afterRemoveCat"])
    );

    let mut adaptive = init_graph(handlers.clone());
    assert_eq!(
        search_simple(&mut adaptive, &from, &to),
        string_vec(&fx["beforeAdaptive"])
    );
    assert!(adaptive.add_category_adaptive_cost(
        vec![Category::Image, Category::Audio],
        20000.0,
        true
    ));
    adaptive.init(handlers.clone(), GraphInitOptions::default());
    assert_eq!(
        search_simple(&mut adaptive, &from, &to),
        string_vec(&fx["afterAdaptiveAdd"])
    );

    let mut removed = init_graph(handlers.clone());
    assert_eq!(
        search_simple(&mut removed, &from, &to),
        string_vec(&fx["beforeAdaptiveRemove"])
    );
    assert!(removed.remove_category_adaptive_cost(&[
        Category::Image,
        Category::Video,
        Category::Audio
    ]));
    removed.init(handlers.clone(), GraphInitOptions::default());
    assert_eq!(
        search_simple(&mut removed, &from, &to),
        string_vec(&fx["afterAdaptiveRemove"])
    );
}

#[test]
fn oracle_any_handlers_and_format_costs_match_ts() {
    let fx = traversion_fixture();
    let canvas = handler("canvasToBlob", vec![png_format(), jpeg_format()]);
    let seven_zip = handler(
        "sevenZip",
        vec![
            formats::zip().builder("zip").lossless().from_to(true, true),
            special_formats::any()
                .builder("ANY")
                .lossless()
                .from_to(true, true),
        ],
    );
    let handlers = vec![canvas, seven_zip];
    let mut graph = init_graph(handlers.clone());

    // Nodes: png, jpeg, zip, ANY. ANY as a lossless fromTo format creates a self-loop
    // skipped by the "No self-loops for SpecialFormats.ANY" rule plus any-input edges.
    let data = graph.get_data();
    assert_eq!(
        data.nodes
            .iter()
            .map(|n| n.identifier.as_str())
            .collect::<Vec<_>>(),
        [
            "image/png(png)",
            "image/jpeg(jpeg)",
            "application/zip(zip)",
            "ANY(ANY)"
        ]
    );
    assert!(
        !data
            .edges
            .iter()
            .any(|e| e.from.index == 3 && e.to.index == 3),
        "ANY never gets a self-loop"
    );

    let png = node_for(&handlers, "canvasToBlob", png_format());
    let jpeg = node_for(&handlers, "canvasToBlob", jpeg_format());
    let zip = node_for(
        &handlers,
        "sevenZip",
        formats::zip().builder("zip").lossless().from_to(true, true),
    );
    let any = node_for(
        &handlers,
        "sevenZip",
        special_formats::any()
            .builder("ANY")
            .lossless()
            .from_to(true, true),
    );

    let zip_to_jpeg = search_simple(&mut graph, &zip, &jpeg);
    assert_eq!(zip_to_jpeg.len(), 1, "zip → jpeg has one simple path");
    let paths = search(&mut graph, &zip, &jpeg, simple());
    assert_eq!(paths.len(), 1);
    assert_eq!(
        json!(paths.iter().map(|p| format_names(p)).collect::<Vec<_>>()),
        fx["zipToJpeg"]
    );

    let paths = search(&mut graph, &any, &zip, simple());
    assert_eq!(paths.len(), 1);
    assert_eq!(
        json!(paths.iter().map(|p| format_names(p)).collect::<Vec<_>>()),
        fx["anyToZip"]
    );

    let paths = search(&mut graph, &png, &jpeg, simple());
    assert_eq!(paths.len(), 1);
    assert_eq!(
        json!(paths.iter().map(|p| format_names(p)).collect::<Vec<_>>()),
        fx["pngToJpeg"]
    );

    // Direction::From with optimistic=true includes the ANY node at ANY_OUTPUT_COST.
    let to_jpeg_true = graph.get_format_costs(&jpeg.format, Direction::From, true);
    assert_costs_match(&to_jpeg_true, &fx["toJpegTrue"], "toJpegTrue");
    let to_jpeg_false = graph.get_format_costs(&jpeg.format, Direction::From, false);
    assert_costs_match(&to_jpeg_false, &fx["toJpegFalse"], "toJpegFalse");
}

#[test]
fn oracle_debug_costs_and_path_events_match_ts() {
    let fx = traversion_fixture();
    let handlers = mk_handlers();
    let mut graph = init_graph(handlers.clone());
    let from = png_node(&handlers);
    let to = zip_node(&handlers);

    let events: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let events_sink = Rc::clone(&events);
    graph.add_path_event_listener(Box::new(move |state, path| {
        events_sink
            .borrow_mut()
            .push(format!("{state}|{}", brief(path)));
    }));

    let debug_snapshots: Rc<RefCell<Vec<(Vec<CostEntryWithStep>, f64)>>> =
        Rc::new(RefCell::new(Vec::new()));
    let debug_sink = Rc::clone(&debug_snapshots);
    let options = SearchPathOptions {
        simple_mode: true,
        debug: Some(Box::new(move |costs, total| {
            debug_sink.borrow_mut().push((costs.to_vec(), total));
        })),
        ..Default::default()
    };

    let paths = search(&mut graph, &from, &to, options);
    assert_eq!(paths.len(), 54);
    assert_eq!(
        paths.len() as u64,
        fx["debugFoundCount"].as_u64().unwrap(),
        "found path count"
    );
    assert_eq!(
        *events.borrow(),
        string_vec(&fx["eventsForPngZip"]),
        "path events (state|brief path)"
    );
    let events = events.borrow();
    assert_eq!(
        events
            .iter()
            .filter(|e| e.starts_with("searching|"))
            .count(),
        54
    );
    assert_eq!(
        events.iter().filter(|e| e.starts_with("found|")).count(),
        54
    );

    let snapshots = debug_snapshots.borrow();
    assert_eq!(snapshots.len(), 54, "one debug report per found path");
    let (last_costs, last_total) = snapshots.last().expect("debug was reported");
    let expected = &fx["debugLast"];
    assert_approx(
        *last_total,
        expected["total"].as_f64().unwrap(),
        "debugLast.total",
    );
    let expected_costs = expected["costs"].as_array().unwrap();
    assert_eq!(last_costs.len(), expected_costs.len());
    assert_eq!(last_costs.len(), 26);
    for (i, (entry, expected_entry)) in last_costs.iter().zip(expected_costs).enumerate() {
        let context = format!("debugLast.costs[{i}]");
        assert_eq!(
            entry.step as u64,
            expected_entry["step"].as_u64().unwrap(),
            "{context}.step"
        );
        assert_eq!(
            entry.reason,
            expected_entry["reason"].as_str().unwrap(),
            "{context}.reason"
        );
        assert_approx(
            entry.cost,
            expected_entry["cost"].as_f64().unwrap(),
            &format!("{context}.cost"),
        );
    }
    // The fixture carries real Unicode characters, not mojibake.
    assert!(last_costs.iter().any(|entry| entry.reason == "Lossy ×1.4"));
    assert!(
        last_costs
            .iter()
            .any(|entry| entry.reason == "Category image → video (FFmpeg)")
    );
    assert!(
        last_costs
            .iter()
            .any(|entry| entry.reason == "Adaptive image → video → audio")
    );
}

#[test]
fn oracle_default_graph_format_costs_match_ts() {
    let fx = extra_fixture();
    let handlers = mk_handlers();
    let mut graph = init_graph(handlers);

    let png = png_format();
    let mp3 = mp3_format();
    let zip = zip_format();
    let flac = formats::flac().builder("flac").from_to(true, true);
    let costs = &fx["costs"];

    assert_costs_match(
        &graph.get_format_costs(&png, Direction::From, true),
        &costs["pngFromTrue"],
        "pngFromTrue",
    );
    assert_costs_match(
        &graph.get_format_costs(&png, Direction::From, false),
        &costs["pngFromFalse"],
        "pngFromFalse",
    );
    assert_costs_match(
        &graph.get_format_costs(&png, Direction::To, true),
        &costs["pngToTrue"],
        "pngToTrue",
    );
    assert_costs_match(
        &graph.get_format_costs(&png, Direction::To, false),
        &costs["pngToFalse"],
        "pngToFalse",
    );
    assert_costs_match(
        &graph.get_format_costs(&mp3, Direction::From, true),
        &costs["mp3FromTrue"],
        "mp3FromTrue",
    );
    assert_costs_match(
        &graph.get_format_costs(&mp3, Direction::To, true),
        &costs["mp3ToTrue"],
        "mp3ToTrue",
    );
    assert_costs_match(
        &graph.get_format_costs(&zip, Direction::From, true),
        &costs["zipFromTrue"],
        "zipFromTrue",
    );
    assert!(
        graph
            .get_format_costs(&flac, Direction::To, true)
            .is_empty()
    );
    assert!(costs["unknown"].as_array().unwrap().is_empty());
    // The pngFromTrue list includes the ANY node (reachable via sevenZip's ANY output).
    assert_eq!(graph.get_format_costs(&png, Direction::From, true).len(), 7);
    assert_eq!(
        graph.get_format_costs(&png, Direction::From, false).len(),
        6
    );
}

// ---------------------------------------------------------------------------
// extra-oracle.json: dead ends, required settings, simple mode, cancellation
// ---------------------------------------------------------------------------

#[test]
fn oracle_dead_ends_and_required_settings_match_ts() {
    let fx = extra_fixture();
    let handlers = mk_handlers();
    let from = png_node(&handlers);
    let to = mp3_node(&handlers);

    // Dead ends (temporaryDeadEnds).
    let mut graph = init_graph(handlers.clone());
    graph.add_dead_end_path(vec![
        from.clone(),
        node_for(&handlers, "meyda", wav_format()),
    ]);
    let dead_end_two = search_simple(&mut graph, &from, &to);
    assert_eq!(dead_end_two, string_vec(&fx["deadEndTwo"]));
    assert_eq!(
        dead_end_two.len(),
        11,
        "two-node prefix filters 2 of 13 paths"
    );

    // clearDeadEndPaths restores every path.
    graph.clear_dead_end_paths();
    assert_eq!(
        search_simple(&mut graph, &from, &to),
        string_vec(&fx["deadEndCleared"])
    );

    // A single-node dead end starting at the input node filters every path.
    graph.add_dead_end_path(vec![from.clone()]);
    let dead_end_one = search_simple(&mut graph, &from, &to);
    assert_eq!(dead_end_one, string_vec(&fx["deadEndOne"]));
    assert!(dead_end_one.is_empty());

    // A dead end that does not match the path prefix changes nothing.
    graph.clear_dead_end_paths();
    graph.add_dead_end_path(vec![node_for(&handlers, "FFmpeg", png_format())]);
    assert_eq!(
        search_simple(&mut graph, &from, &to),
        string_vec(&fx["deadEndNoMatch"])
    );

    // Required settings: shared `width` (FormatOptionDecl::Shared(true)).
    let shared_handlers = mk_handlers_with_mp3_options(json!({"width": true}));
    let mut shared_graph = init_graph(shared_handlers.clone());
    let shared_from = png_node(&shared_handlers);
    let shared_to = mp3_node(&shared_handlers);
    assert_eq!(
        search_required(
            &mut shared_graph,
            &shared_from,
            &shared_to,
            json!({"width": 1280})
        ),
        string_vec(&fx["reqWidth1280"])
    );
    assert_eq!(
        search_required(
            &mut shared_graph,
            &shared_from,
            &shared_to,
            json!({"width": 0})
        ),
        string_vec(&fx["reqWidth0"])
    );
    assert_eq!(
        search_required(
            &mut shared_graph,
            &shared_from,
            &shared_to,
            json!({"height": 100})
        ),
        string_vec(&fx["reqHeight"])
    );
    assert_eq!(
        search_required(&mut shared_graph, &shared_from, &shared_to, json!({})),
        string_vec(&fx["reqEmpty"])
    );

    // Required settings with an inline numeric spec: width >= 10.
    let inline_handlers = mk_handlers_with_mp3_options(json!({
        "width": {"type": "number", "min": 10}
    }));
    let mut inline_graph = init_graph(inline_handlers.clone());
    let inline_from = png_node(&inline_handlers);
    let inline_to = mp3_node(&inline_handlers);
    assert_eq!(
        search_required(
            &mut inline_graph,
            &inline_from,
            &inline_to,
            json!({"width": 5})
        ),
        string_vec(&fx["reqInline5"])
    );
    assert_eq!(
        search_required(
            &mut inline_graph,
            &inline_from,
            &inline_to,
            json!({"width": 12.5})
        ),
        string_vec(&fx["reqInline12_5"])
    );

    // distributeOptions over the first found path of the inline graph.
    let first_path = search(&mut inline_graph, &inline_from, &inline_to, simple())
        .into_iter()
        .next()
        .expect("at least one path");
    let input: ConvertOptions =
        serde_json::from_value(json!({"width": 12.5, "height": 20})).expect("valid settings");
    let distributed = distribute_options(&first_path, &input);
    let actual = json!({
        "unsupported": &distributed.unsupported,
        "path": distributed
            .path
            .iter()
            .map(|node| json!({
                "handler": node.handler.name,
                "format": node.format.format,
                "options": node.options,
            }))
            .collect::<Vec<_>>(),
    });
    assert_eq!(actual, fx["distributeSample"]);
}

#[test]
fn oracle_simple_mode_and_empty_graph_edge_cases() {
    let fx = extra_fixture();
    let handlers = mk_handlers();
    let mut graph = init_graph(handlers.clone());
    let from = png_node(&handlers);
    let to_ff = mp3_node(&handlers);
    let to_dummy = ConvertPathNode::new(HandlerDefinition::new("dummy"), mp3_format());

    // simpleMode=false requires the last step's handler to match the target node's handler.
    let non_simple = || SearchPathOptions {
        simple_mode: false,
        ..Default::default()
    };
    let dummy_paths = search(&mut graph, &from, &to_dummy, non_simple());
    assert_eq!(briefs(&dummy_paths), string_vec(&fx["nonSimpleDummy"]));
    assert!(dummy_paths.is_empty());
    let ff_paths = search(&mut graph, &from, &to_ff, non_simple());
    assert_eq!(briefs(&ff_paths), string_vec(&fx["nonSimpleFF"]));
    assert_eq!(ff_paths.len(), 13);

    // Unknown from/to formats are not in the graph.
    let flac = formats::flac().builder("flac").from_to(true, true);
    let unknown_from = ConvertPathNode::new(HandlerDefinition::new("dummy"), flac.clone());
    let unknown_to = ConvertPathNode::new(HandlerDefinition::new("dummy"), flac);
    let count = search(&mut graph, &unknown_from, &to_ff, simple()).len() as u64;
    assert_eq!(count, fx["unknownFrom"].as_u64().unwrap());
    assert_eq!(count, 0);
    let count = search(&mut graph, &from, &unknown_to, simple()).len() as u64;
    assert_eq!(count, fx["unknownTo"].as_u64().unwrap());
    assert_eq!(count, 0);

    // Empty handler definitions (no supportedFormats field).
    let mut empty_handler = TraversionGraph::new();
    empty_handler.init(
        vec![HandlerDefinition::new("empty")],
        GraphInitOptions::default(),
    );
    let data = empty_handler.get_data();
    assert_eq!(
        json!({"nodes": data.nodes.len(), "edges": data.edges.len()}),
        fx["emptyHandler"]
    );
    assert_eq!(data.nodes.len(), 0);
    assert_eq!(data.edges.len(), 0);

    // Handler with an explicitly empty supportedFormats list.
    let mut empty_formats = TraversionGraph::new();
    empty_formats.init(
        vec![handler("nonefmt", vec![])],
        GraphInitOptions::default(),
    );
    let data = empty_formats.get_data();
    assert_eq!(
        json!({"nodes": data.nodes.len(), "edges": data.edges.len()}),
        fx["emptyFormats"]
    );

    // One-way formats: png from+to, wav from only, mp3 to only, zip nowhere.
    let one_way_handlers = vec![handler(
        "fmt",
        vec![
            formats::png().builder("png").from_to(true, true),
            formats::wav().builder("wav").from(),
            formats::mp3().builder("mp3").to(),
            formats::zip().builder("zip").nowhere(),
        ],
    )];
    let mut one_way = TraversionGraph::new();
    one_way.init(one_way_handlers, GraphInitOptions::default());
    let data = one_way.get_data();
    let actual = json!({
        "nodes": data.nodes.iter().map(|n| n.identifier.clone()).collect::<Vec<_>>(),
        "edges": data
            .edges
            .iter()
            .map(|edge| {
                let kind = match edge.kind {
                    Some(EdgeKind::AnyInput) => "anyInput",
                    None => "",
                };
                format!(
                    "{}->{}:{}:{}",
                    data.nodes[edge.from.index].identifier,
                    data.nodes[edge.to.index].identifier,
                    edge.handler,
                    kind
                )
            })
            .collect::<Vec<_>>(),
    });
    assert_eq!(actual, fx["oneWay"]);
    assert_eq!(data.nodes.len(), 4);
    assert_eq!(data.edges.len(), 4);
}

#[test]
fn oracle_cancellation_matches_ts() {
    let fx = extra_fixture();
    let handlers = mk_handlers();
    let mut graph = init_graph(handlers.clone());
    let png = png_node(&handlers);
    let mp3 = mp3_node(&handlers);
    let zip = zip_node(&handlers);

    fn run_cancel(
        graph: &mut TraversionGraph,
        from: &ConvertPathNode,
        to: &ConvertPathNode,
        threshold: Option<usize>,
    ) -> (usize, Vec<String>) {
        let calls = Rc::new(Cell::new(0usize));
        let calls_sink = Rc::clone(&calls);
        let options = SearchPathOptions {
            simple_mode: true,
            is_cancelled: Some(Box::new(move || {
                let count = calls_sink.get() + 1;
                calls_sink.set(count);
                threshold.is_some_and(|limit| count >= limit)
            })),
            ..Default::default()
        };
        let paths = search(graph, from, to, options);
        (calls.get(), briefs(&paths))
    }

    fn check(actual: (usize, Vec<String>), expected: &Value, context: &str) {
        assert_eq!(
            actual.0 as u64,
            expected["calls"].as_u64().unwrap(),
            "{context}: cancellation poll count"
        );
        assert_eq!(
            actual.1.len() as u64,
            expected["count"].as_u64().unwrap(),
            "{context}: found path count"
        );
        let first = actual
            .1
            .first()
            .cloned()
            .map(Value::String)
            .unwrap_or(Value::Null);
        let last = actual
            .1
            .last()
            .cloned()
            .map(Value::String)
            .unwrap_or(Value::Null);
        assert_eq!(first, expected["first"], "{context}: first path");
        assert_eq!(last, expected["last"], "{context}: last path");
    }

    let cancel_mp3 = &fx["cancelPngMp3"];
    for (key, threshold) in [("tInfinity", None), ("t1", Some(1)), ("t2", Some(2))] {
        check(
            run_cancel(&mut graph, &png, &mp3, threshold),
            &cancel_mp3[key],
            key,
        );
    }
    // Threshold 1 cancels on the first poll (before any iteration); threshold 2 is never
    // reached again because the small search finishes before the next 1000-iteration poll.
    assert_eq!(cancel_mp3["t1"]["count"], 0);
    assert_eq!(cancel_mp3["tInfinity"]["count"], 13);
    assert_eq!(cancel_mp3["t2"]["count"], 13);

    let cancel_zip = &fx["cancelPngZip"];
    for (key, threshold) in [
        ("tInfinity", None),
        ("t1", Some(1)),
        ("t2", Some(2)),
        ("t3", Some(3)),
    ] {
        check(
            run_cancel(&mut graph, &png, &zip, threshold),
            &cancel_zip[key],
            key,
        );
    }
    assert_eq!(cancel_zip["t1"]["count"], 0);
    assert_eq!(cancel_zip["t2"]["count"], 54);
    assert_eq!(cancel_zip["t3"]["count"], 54);
}

// ---------------------------------------------------------------------------
// extra-oracle.json: custom handler sizes, quality, strict categories
// ---------------------------------------------------------------------------

fn custom_cost_handlers() -> Vec<HandlerDefinition> {
    vec![
        HandlerDefinition {
            name: "alpha".to_string(),
            supported_formats: Some(vec![
                png_format(),
                formats::wav().builder("wav").from_to(true, true),
            ]),
            offload: Some(true),
            abortable: Some(false),
            quality: Some(0.5),
        },
        HandlerDefinition {
            name: "beta".to_string(),
            supported_formats: Some(vec![
                formats::png().builder("png").from_to(true, true),
                formats::jpeg()
                    .builder("jpeg")
                    .lossless()
                    .from_to(true, true),
            ]),
            offload: None,
            abortable: None,
            quality: Some(0.8),
        },
        HandlerDefinition {
            name: "gamma".to_string(),
            supported_formats: Some(vec![any_from_format(), zip_format()]),
            offload: None,
            abortable: None,
            quality: None,
        },
    ]
}

fn check_custom_graph(data: &GraphData, expected: &Value, context: &str) {
    let expected_nodes = expected["nodes"].as_array().unwrap();
    assert_eq!(
        data.nodes.len(),
        expected_nodes.len(),
        "{context}: node count"
    );
    for (i, (node, expected_node)) in data.nodes.iter().zip(expected_nodes).enumerate() {
        assert_eq!(
            node.identifier,
            expected_node["identifier"].as_str().unwrap(),
            "{context}: node[{i}].identifier"
        );
        let expected_edges: Vec<usize> =
            serde_json::from_value(expected_node["edges"].clone()).unwrap();
        assert_eq!(node.edges, expected_edges, "{context}: node[{i}].edges");
    }

    let expected_edges = expected["edges"].as_array().unwrap();
    assert_eq!(
        data.edges.len(),
        expected_edges.len(),
        "{context}: edge count"
    );
    for (i, (edge, expected_edge)) in data.edges.iter().zip(expected_edges).enumerate() {
        let ctx = format!("{context}: edge[{i}] ({})", edge.handler);
        assert_eq!(
            edge.from.index as u64,
            expected_edge["from"].as_u64().unwrap(),
            "{ctx}.from"
        );
        assert_eq!(
            edge.to.index as u64,
            expected_edge["to"].as_u64().unwrap(),
            "{ctx}.to"
        );
        assert_eq!(
            data.nodes[edge.from.index].identifier,
            expected_edge["fromId"].as_str().unwrap(),
            "{ctx}.fromId"
        );
        assert_eq!(
            data.nodes[edge.to.index].identifier,
            expected_edge["toId"].as_str().unwrap(),
            "{ctx}.toId"
        );
        assert_eq!(
            edge.handler,
            expected_edge["handler"].as_str().unwrap(),
            "{ctx}.handler"
        );
        assert_eq!(
            edge.from.format.format, data.nodes[edge.from.index].format.format,
            "{ctx}: from.format matches the node's format"
        );
        assert_eq!(
            edge.from.format.mime, data.nodes[edge.from.index].format.mime,
            "{ctx}: from.format matches the node's mime"
        );
        assert_eq!(
            edge.to.format.format, data.nodes[edge.to.index].format.format,
            "{ctx}: to.format matches the node's format"
        );
        assert_eq!(
            edge.to.format.mime, data.nodes[edge.to.index].format.mime,
            "{ctx}: to.format matches the node's mime"
        );
        assert_approx(
            edge.cost,
            expected_edge["cost"].as_f64().unwrap(),
            &format!("{ctx}.cost"),
        );
        let sum: f64 = edge.costs.iter().map(|entry| entry.cost).sum();
        assert_approx(edge.cost, sum, &format!("{ctx}.cost == sum(costs)"));

        let expected_costs = expected_edge["costs"].as_array().unwrap();
        assert_eq!(edge.costs.len(), expected_costs.len(), "{ctx}.costs.len");
        for (j, (entry, expected_entry)) in edge.costs.iter().zip(expected_costs).enumerate() {
            assert_eq!(
                entry.reason,
                expected_entry["reason"].as_str().unwrap(),
                "{ctx}.costs[{j}].reason"
            );
            assert_approx(
                entry.cost,
                expected_entry["cost"].as_f64().unwrap(),
                &format!("{ctx}.costs[{j}].cost"),
            );
        }
        let kind = serde_json::to_value(&edge.kind).unwrap();
        assert_eq!(kind, expected_edge["kind"], "{ctx}.kind");
    }
}

#[test]
fn oracle_custom_handler_costs_match_ts() {
    let fx = extra_fixture();
    let handlers = custom_cost_handlers();

    for data_saver in [false, true] {
        for strict_categories in [false, true] {
            let mut handler_sizes = HashMap::new();
            handler_sizes.insert("alpha".to_string(), 2_500_000.0);
            handler_sizes.insert("beta".to_string(), 500_000.0);
            handler_sizes.insert("gamma".to_string(), 0.0);

            let mut graph = TraversionGraph::new();
            graph.init(
                handlers.clone(),
                GraphInitOptions {
                    strict_categories,
                    handler_sizes,
                    data_saver,
                },
            );
            let data = graph.get_data();
            let key = format!("custom_ds{data_saver}_strict{strict_categories}");
            check_custom_graph(&data, &fx[key.as_str()], &key);

            assert_eq!(data.nodes.len(), 5, "{key}: node count");
            assert_eq!(data.edges.len(), 12, "{key}: edge count");
            let any_inputs: Vec<usize> = data
                .edges
                .iter()
                .enumerate()
                .filter(|(_, edge)| edge.kind == Some(EdgeKind::AnyInput))
                .map(|(index, _)| index)
                .collect();
            assert_eq!(any_inputs, [9, 10, 11], "{key}: ANY input edges");

            // Handler-specific category costs matter in strict mode: alpha's
            // image → audio edge uses the explicit 1.4 default entry, while other handlers
            // crossing categories pay default 0.6 or the least-cost matching entry.
            assert_eq!(data.edges[9].handler, "gamma");
            assert_eq!(
                data.edges[9].costs.last().unwrap().reason,
                "Any input surcharge"
            );
            assert_eq!(data.edges[9].costs.last().unwrap().cost, 2.0);
            // gamma has download size 0 so it gets no "Download size" entry, but the edge
            // to zip does get connectivity pricing when a reader count is known.
            assert!(
                !data.edges[8]
                    .costs
                    .iter()
                    .any(|entry| entry.reason.starts_with("Download size"))
            );
            if let Some(entry) = data.edges[8]
                .costs
                .iter()
                .find(|entry| entry.reason.starts_with("Connectivity"))
            {
                assert!(entry.reason.ends_with(" readers)"), "{}", entry.reason);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Public API semantics not covered directly by the oracle scripts
// ---------------------------------------------------------------------------

#[test]
fn default_graph_data_and_customization_api() {
    let mut graph = TraversionGraph::new();
    let data = graph.get_data();
    assert!(data.nodes.is_empty());
    assert!(data.edges.is_empty());
    assert_eq!(data.category_change_costs.len(), 14);
    assert_eq!(data.category_adaptive_costs.len(), 3);
    assert_eq!(
        data.category_adaptive_costs
            .iter()
            .map(|c| (c.categories.clone(), c.cost))
            .collect::<Vec<_>>(),
        vec![
            (vec![Category::Text, Category::Image, Category::Audio], 15.0),
            (
                vec![Category::Image, Category::Video, Category::Audio],
                10000.0
            ),
            (
                vec![Category::Audio, Category::Video, Category::Image],
                10000.0
            ),
        ]
    );
    let find_change = |data: &GraphData, from, to, handler: Option<&str>| -> Vec<f64> {
        data.category_change_costs
            .iter()
            .filter(|c| {
                c.from == from
                    && c.to == to
                    && c.handler.as_deref() == handler.map(|h| h.to_lowercase()).as_deref()
            })
            .map(|c| c.cost)
            .collect()
    };
    assert_eq!(
        find_change(&data, Category::Image, Category::Video, None),
        [0.2]
    );
    assert_eq!(
        find_change(&data, Category::Video, Category::Image, None),
        [0.4]
    );
    assert_eq!(
        find_change(&data, Category::Image, Category::Audio, None),
        [1.4]
    );
    assert_eq!(
        find_change(&data, Category::Image, Category::Audio, Some("ffmpeg")),
        [100.0]
    );
    assert_eq!(
        find_change(&data, Category::Audio, Category::Image, Some("ffmpeg")),
        [100.0]
    );
    assert_eq!(
        find_change(&data, Category::Text, Category::Audio, None),
        [0.6]
    );
    assert_eq!(
        find_change(&data, Category::Text, Category::Image, None),
        [1.6]
    );
    assert_eq!(
        find_change(&data, Category::Image, Category::Text, None),
        [0.5]
    );
    assert_eq!(
        find_change(&data, Category::Document, Category::Text, None),
        [1.0]
    );

    // get_data() serializes with camelCase field names and omits absent handlers.
    let value = serde_json::to_value(&data).unwrap();
    assert_eq!(
        value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [
            "nodes",
            "edges",
            "categoryChangeCosts",
            "categoryAdaptiveCosts"
        ]
    );
    assert_eq!(value["categoryChangeCosts"][0]["from"], "image");
    assert_eq!(value["categoryChangeCosts"][0]["to"], "video");
    assert_eq!(value["categoryChangeCosts"][0]["cost"], 0.2);
    assert!(value["categoryChangeCosts"][0].get("handler").is_none());
    assert_eq!(
        value["categoryChangeCosts"][2]["handler"], "ffmpeg",
        "handler-specific entry keeps its name"
    );
    assert_eq!(value["categoryChangeCosts"][2]["to"], "audio");
    assert_eq!(
        value["categoryAdaptiveCosts"][0],
        json!({"categories": ["text", "image", "audio"], "cost": 15.0})
    );

    // hasCategoryChangeCost is handler-case-insensitive and distinguishes handler=None.
    assert!(graph.has_category_change_cost(Category::Image, Category::Video, None));
    assert!(!graph.has_category_change_cost(Category::Image, Category::Video, Some("ffmpeg")));
    assert!(graph.has_category_change_cost(Category::Image, Category::Audio, Some("FFMPEG")));
    assert!(graph.has_category_change_cost(Category::Image, Category::Audio, Some("ffmpeg")));
    assert!(graph.has_category_change_cost(Category::Image, Category::Audio, None));
    assert!(!graph.has_category_change_cost(Category::Image, Category::Audio, Some("meyda")));

    // Updating an existing entry.
    assert!(graph.add_category_change_cost(Category::Image, Category::Video, 0.25, None, true));
    assert_eq!(graph.get_data().category_change_costs.len(), 14);
    assert_eq!(
        find_change(&graph.get_data(), Category::Image, Category::Video, None),
        [0.25]
    );
    // updateIfExists=false refuses to change an existing entry.
    assert!(!graph.add_category_change_cost(Category::Image, Category::Video, 0.9, None, false));
    assert_eq!(
        find_change(&graph.get_data(), Category::Image, Category::Video, None),
        [0.25]
    );

    // Adding a handler-specific entry stores the handler lowercased.
    assert!(graph.add_category_change_cost(
        Category::Data,
        Category::Code,
        3.5,
        Some("MyHandler"),
        true
    ));
    assert_eq!(graph.get_data().category_change_costs.len(), 15);
    assert!(graph.has_category_change_cost(Category::Data, Category::Code, Some("myhandler")));
    assert!(graph.has_category_change_cost(Category::Data, Category::Code, Some("MYHANDLER")));
    assert!(!graph.add_category_change_cost(
        Category::Data,
        Category::Code,
        9.0,
        Some("MYHANDLER"),
        false
    ));
    assert_eq!(
        find_change(
            &graph.get_data(),
            Category::Data,
            Category::Code,
            Some("myhandler")
        ),
        [3.5]
    );
    assert!(graph.add_category_change_cost(
        Category::Data,
        Category::Code,
        4.0,
        Some("myhandler"),
        true
    ));
    assert_eq!(
        find_change(
            &graph.get_data(),
            Category::Data,
            Category::Code,
            Some("myhandler")
        ),
        [4.0]
    );

    // updateCategoryChangeCost updates an existing entry or adds it when missing.
    graph.update_category_change_cost(Category::Data, Category::Code, 4.5, Some("MyHandler"));
    assert_eq!(
        find_change(
            &graph.get_data(),
            Category::Data,
            Category::Code,
            Some("myhandler")
        ),
        [4.5]
    );
    graph.update_category_change_cost(Category::Data, Category::Text, 2.0, Some("Tool"));
    assert!(graph.has_category_change_cost(Category::Data, Category::Text, Some("tool")));
    assert_eq!(
        find_change(
            &graph.get_data(),
            Category::Data,
            Category::Text,
            Some("tool")
        ),
        [2.0]
    );
    graph.update_category_change_cost(Category::Data, Category::Text, 2.5, Some("TOOL"));
    assert_eq!(
        find_change(
            &graph.get_data(),
            Category::Data,
            Category::Text,
            Some("tool")
        ),
        [2.5]
    );
    assert_eq!(graph.get_data().category_change_costs.len(), 16);

    // Removal is handler-case-insensitive and only removes exact matches.
    assert!(!graph.remove_category_change_cost(Category::Data, Category::Code, Some("other")));
    assert!(graph.remove_category_change_cost(Category::Data, Category::Code, Some("MYHANDLER")));
    assert!(!graph.has_category_change_cost(Category::Data, Category::Code, Some("myhandler")));
    assert!(!graph.remove_category_change_cost(Category::Data, Category::Code, Some("myhandler")));
    // Removing the handler-less image→audio entry leaves ffmpeg's entry untouched.
    assert!(graph.remove_category_change_cost(Category::Image, Category::Audio, None));
    assert!(!graph.has_category_change_cost(Category::Image, Category::Audio, None));
    assert!(graph.has_category_change_cost(Category::Image, Category::Audio, Some("ffmpeg")));
    assert!(graph.remove_category_change_cost(Category::Image, Category::Audio, Some("FFMPEG")));
    assert!(!graph.has_category_change_cost(Category::Image, Category::Audio, Some("ffmpeg")));

    // Adaptive costs: exact category-sequence match.
    assert!(graph.has_category_adaptive_cost(&[Category::Text, Category::Image, Category::Audio]));
    assert!(!graph.has_category_adaptive_cost(&[Category::Text, Category::Image]));
    assert!(!graph.has_category_adaptive_cost(&[Category::Image, Category::Text, Category::Audio]));
    assert!(!graph.add_category_adaptive_cost(
        vec![Category::Text, Category::Image, Category::Audio],
        99.0,
        false
    ));
    assert_eq!(graph.get_data().category_adaptive_costs[0].cost, 15.0);
    assert!(graph.add_category_adaptive_cost(
        vec![Category::Text, Category::Image, Category::Audio],
        25.0,
        true
    ));
    assert_eq!(graph.get_data().category_adaptive_costs[0].cost, 25.0);
    assert_eq!(graph.get_data().category_adaptive_costs.len(), 3);

    assert!(graph.add_category_adaptive_cost(vec![Category::Data, Category::Code], 7.5, false));
    assert_eq!(graph.get_data().category_adaptive_costs.len(), 4);
    assert!(!graph.add_category_adaptive_cost(vec![Category::Data, Category::Code], 1.0, false));
    assert_eq!(graph.get_data().category_adaptive_costs[3].cost, 7.5);
    graph.update_category_adaptive_cost(&[Category::Data, Category::Code], 8.5);
    assert_eq!(graph.get_data().category_adaptive_costs[3].cost, 8.5);
    // Updating a missing sequence adds it.
    graph.update_category_adaptive_cost(&[Category::Font, Category::Model], 9.5);
    assert!(graph.has_category_adaptive_cost(&[Category::Font, Category::Model]));
    assert_eq!(graph.get_data().category_adaptive_costs.len(), 5);

    assert!(!graph.remove_category_adaptive_cost(&[
        Category::Audio,
        Category::Image,
        Category::Video
    ]));
    assert!(graph.remove_category_adaptive_cost(&[Category::Data, Category::Code]));
    assert!(!graph.has_category_adaptive_cost(&[Category::Data, Category::Code]));
    assert!(!graph.remove_category_adaptive_cost(&[Category::Data, Category::Code]));
    assert!(!graph.remove_category_adaptive_cost(&[
        Category::Data,
        Category::Text,
        Category::Audio
    ]));
    assert!(graph.remove_category_adaptive_cost(&[
        Category::Text,
        Category::Image,
        Category::Audio
    ]));
    assert!(!graph.has_category_adaptive_cost(&[Category::Text, Category::Image, Category::Audio]));
    assert!(graph.remove_category_adaptive_cost(&[Category::Font, Category::Model]));

    // Empty category sequence is a valid exact-match key.
    assert!(!graph.has_category_adaptive_cost(&[]));
    assert!(graph.add_category_adaptive_cost(vec![], 1.25, false));
    assert!(graph.has_category_adaptive_cost(&[]));
    assert!(!graph.add_category_adaptive_cost(vec![], 2.0, false));
    assert_eq!(
        graph
            .get_data()
            .category_adaptive_costs
            .iter()
            .find(|c| c.categories.is_empty())
            .unwrap()
            .cost,
        1.25
    );
    assert!(graph.remove_category_adaptive_cost(&[]));
    assert!(!graph.has_category_adaptive_cost(&[]));
}

#[test]
fn graph_data_is_a_deep_copy_print_and_defaults() {
    let options = GraphInitOptions::default();
    assert!(!options.strict_categories);
    assert!(!options.data_saver);
    assert!(options.handler_sizes.is_empty());
    let cloned_options = options.clone();
    assert!(!cloned_options.strict_categories);

    let handlers = mk_handlers();
    let mut graph = init_graph(handlers.clone());
    let snapshot = graph.get_data();
    let original_nodes = snapshot.nodes.clone();
    let original_edges = snapshot.edges.clone();
    assert_eq!(original_nodes.len(), 8);
    assert_eq!(original_edges.len(), 41);

    // Mutating a returned snapshot does not touch the graph or other snapshots.
    let mut mutable = graph.get_data();
    mutable.nodes.clear();
    mutable.edges.clear();
    mutable.category_change_costs.clear();
    mutable.category_adaptive_costs.clear();
    assert_eq!(graph.get_data().nodes, original_nodes);
    assert_eq!(graph.get_data().edges, original_edges);
    assert_eq!(graph.get_data().category_change_costs.len(), 14);
    assert_eq!(graph.get_data().category_adaptive_costs.len(), 3);

    // Graph mutations after a snapshot do not alter the earlier snapshot.
    assert!(graph.add_category_adaptive_cost(vec![Category::Data, Category::Code], 1.0, true));
    assert_eq!(mutable.category_adaptive_costs.len(), 0);
    assert_eq!(snapshot.category_adaptive_costs.len(), 3);
    assert_eq!(graph.get_data().category_adaptive_costs.len(), 4);

    // print() dumps nodes and edges in index order.
    let text = graph.print();
    let lines: Vec<&str> = text.lines().collect();
    let nodes = &graph.get_data().nodes;
    let edges = &graph.get_data().edges;
    assert_eq!(lines[0], "Nodes:");
    assert_eq!(lines[1 + nodes.len()], "Edges:");
    assert_eq!(lines.len(), 1 + nodes.len() + 1 + edges.len());
    for (i, node) in nodes.iter().enumerate() {
        assert_eq!(lines[1 + i], format!("{i}: {}", node.identifier));
    }
    assert!(lines[1].starts_with("0: image/png(png)"));
    for (i, edge) in edges.iter().enumerate() {
        let line = lines[2 + nodes.len() + i];
        let prefix = format!(
            "{i}: {} -> {} (handler: {}, cost: ",
            edge.from.format.mime, edge.to.format.mime, edge.handler
        );
        assert!(line.starts_with(&prefix), "print edge line: {line}");
        assert!(line.ends_with(')'));
    }
    let text2 = TraversionGraph::default().print();
    assert_eq!(text2, "Nodes:\nEdges:\n");
}

#[test]
fn graph_reinit_replaces_previous_state_and_empty_search() {
    let handlers = mk_handlers();
    let mut graph = init_graph(handlers.clone());
    assert_eq!(graph.get_data().nodes.len(), 8);
    // Re-init with an empty handler list clears old nodes and edges.
    graph.init(vec![], GraphInitOptions::default());
    let data = graph.get_data();
    assert!(data.nodes.is_empty());
    assert!(data.edges.is_empty());
    // Category tables survive init().
    assert_eq!(data.category_change_costs.len(), 14);
    assert_eq!(data.category_adaptive_costs.len(), 3);

    let from = png_node(&handlers);
    let to = mp3_node(&handlers);
    assert!(search(&mut graph, &from, &to, simple()).is_empty());
    let empty_costs = graph.get_format_costs(&png_format(), Direction::To, true);
    assert!(empty_costs.is_empty());

    // Re-init with the real handlers restores the graph and searches.
    graph.init(handlers.clone(), GraphInitOptions::default());
    assert_eq!(search_simple(&mut graph, &from, &to).len(), 13);

    // A conversion from a node to itself is still a real search: the source's search allows
    // cycles and returns the direct self edge plus every loop back to the format (74 paths
    // with simpleMode in the TS implementation).
    let same = search(&mut graph, &from, &from, simple());
    assert_eq!(same.len(), 74);
    assert_eq!(brief(&same[0]), "canvasToBlob:png>canvasToBlob:png");
    assert!(
        same.iter()
            .all(|path| path.last().unwrap().format.format == "png")
    );
}
