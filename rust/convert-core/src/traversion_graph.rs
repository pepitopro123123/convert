//! Port of `src/TraversionGraph.ts`: the conversion graph of format nodes and handler edges,
//! with Dijkstra cost estimates and an A* path search.
//!
//! The browser worker proxy (`searchPathProxied`, comlink / `MessagePort`) is engine glue and
//! is not part of the sync core; cancellation is offered through `SearchPathOptions::is_cancelled`.

use crate::format_handler::{
    ConvertPathNode, FileFormat, HandlerDefinition, format_identifier, same_format,
};
use crate::formats::{Category, special_formats};
use crate::priority_queue::PriorityQueue;
use crate::settings::{ConvertOptions, path_supports_options};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// One labelled cost component of an edge or adaptive rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CostEntry {
    pub reason: String,
    pub cost: f64,
}

fn sum_costs(costs: &[CostEntry]) -> f64 {
    costs.iter().map(|entry| entry.cost).sum()
}

/// A [`CostEntry`] reported to the debug callback, tagged with its step number (1-based).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CostEntryWithStep {
    pub step: usize,
    pub reason: String,
    pub cost: f64,
}

/// `GraphInitOptions`.
#[derive(Debug, Clone, Default)]
pub struct GraphInitOptions {
    /// Apply category change costs strictly for every differing category pair, even when the
    /// formats share another category.
    pub strict_categories: bool,
    /// Bytes each handler downloads on first use, from handler-sizes.json.
    pub handler_sizes: HashMap<String, f64>,
    /// Weigh each handler's download size much more heavily.
    pub data_saver: bool,
}

/// `SearchPathOptions`.
pub struct SearchPathOptions {
    pub simple_mode: bool,
    /// Visited after every 1000 iterations; returning `true` stops the search.
    pub is_cancelled: Option<Box<dyn FnMut() -> bool>>,
    /// Receives the cost breakdown of every found path and its total cost.
    pub debug: Option<Box<dyn FnMut(&[CostEntryWithStep], f64)>>,
    /// Settings the found path must support on its last step.
    pub required_settings: ConvertOptions,
}

impl Default for SearchPathOptions {
    fn default() -> Self {
        Self {
            simple_mode: false,
            is_cancelled: None,
            debug: None,
            required_settings: ConvertOptions::new(),
        }
    }
}

/// Direction of a format-cost query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    From,
    To,
}

#[derive(Debug, Clone)]
struct CostTrace {
    previous: Option<Rc<CostTrace>>,
    costs: Vec<CostEntry>,
}

struct QueueNode {
    index: usize,
    cost: f64,
    path: Vec<ConvertPathNode>,
    trace: Option<Rc<CostTrace>>,
    /// Whether an anyInput edge was taken. Going to the ANY node is forbidden afterwards.
    used_any_input: bool,
}

const ANY_IDENTIFIER: &str = "ANY(ANY)";

/// `CategoryChangeCost`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CategoryChangeCost {
    pub from: Category,
    pub to: Category,
    /// Optional handler name: the cost only applies when using this handler.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handler: Option<String>,
    pub cost: f64,
}

/// `CategoryAdaptiveCost`: applied when a path walks through all listed categories in sequence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CategoryAdaptiveCost {
    pub categories: Vec<Category>,
    pub cost: f64,
}

// Parameters for the pathfinding algorithm (values and names mirror the source).
const DEPTH_COST: f64 = 1.0;
const DEFAULT_CATEGORY_CHANGE_COST: f64 = 0.6;
const LOSSY_COST_MULTIPLIER: f64 = 1.4;
const SPECIFICITY_COST: f64 = 0.05;
const CONNECTIVITY_COST: f64 = 0.05;
const DOWNLOAD_SIZE_COST: f64 = 0.005;
const DATA_SAVER_SIZE_COST: f64 = 0.05;
const QUALITY_COST: f64 = 2.0;
const ANY_OUTPUT_COST: f64 = 20.0;
const ANY_INPUT_COST: f64 = 2.0;
const MIN_STEP_COST: f64 = 0.05;
const LOG_FREQUENCY: u64 = 1000;
const MAX_QUEUED_PATHS: usize = 15_000_000;

/// A format node in the graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub identifier: String,
    pub format: FileFormat,
    /// Indices into the graph's edge list.
    pub edges: Vec<usize>,
}

/// An endpoint of an [`Edge`]: the format and its node index.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FormatRef {
    pub format: FileFormat,
    pub index: usize,
}

/// Marks edges created from every format into a handler that accepts `SpecialFormats.ANY`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EdgeKind {
    AnyInput,
}

/// A conversion edge in the graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Edge {
    pub from: FormatRef,
    pub to: FormatRef,
    pub handler: String,
    pub cost: f64,
    pub costs: Vec<CostEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<EdgeKind>,
}

/// Snapshot returned by [`TraversionGraph::get_data`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphData {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub category_change_costs: Vec<CategoryChangeCost>,
    pub category_adaptive_costs: Vec<CategoryAdaptiveCost>,
}

fn non_empty_handler(handler: &Option<String>) -> Option<&str> {
    handler.as_deref().filter(|h| !h.is_empty())
}

fn build_queue(
    remaining: &[f64],
) -> PriorityQueue<QueueNode, Box<dyn FnMut(&QueueNode, &QueueNode) -> f64>> {
    let costs = remaining.to_vec();
    let comparator: Box<dyn FnMut(&QueueNode, &QueueNode) -> f64> =
        Box::new(move |a, b| a.cost + costs[a.index] - (b.cost + costs[b.index]));
    PriorityQueue::new(comparator)
}

/// The conversion graph: nodes for unique formats, edges for every supported conversion.
pub struct TraversionGraph {
    handlers: Vec<HandlerDefinition>,
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    category_change_costs: Vec<CategoryChangeCost>,
    category_adaptive_costs: Vec<CategoryAdaptiveCost>,
    /// Path segments that failed during the last run.
    temporary_dead_ends: Vec<Vec<ConvertPathNode>>,
    /// Index of the `SpecialFormats.ANY` node, if any handler supports it.
    any_index: Option<usize>,

    // lookup caches rebuilt on every init() call
    node_index_by_identifier: HashMap<String, usize>,
    handler_by_name: HashMap<String, HandlerDefinition>,
    format_count_by_handler: HashMap<String, usize>,
    readers_by_format: HashMap<String, usize>,
    handler_sizes: HashMap<String, f64>,
    data_saver: bool,
    handler_pairs: HashMap<String, HashSet<String>>,
    incoming_edges: Vec<Vec<usize>>,
    edge_cost_cache: HashMap<String, Vec<f64>>,

    listeners: Vec<Box<dyn FnMut(&str, &[ConvertPathNode])>>,
}

impl Default for TraversionGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl TraversionGraph {
    /// `new TraversionGraph()` with the source's default category costs.
    pub fn new() -> Self {
        Self {
            handlers: Vec::new(),
            nodes: Vec::new(),
            edges: Vec::new(),
            category_change_costs: vec![
                CategoryChangeCost {
                    from: Category::Image,
                    to: Category::Video,
                    handler: None,
                    cost: 0.2,
                },
                CategoryChangeCost {
                    from: Category::Video,
                    to: Category::Image,
                    handler: None,
                    cost: 0.4,
                },
                CategoryChangeCost {
                    from: Category::Image,
                    to: Category::Audio,
                    handler: Some("ffmpeg".into()),
                    cost: 100.0,
                },
                CategoryChangeCost {
                    from: Category::Audio,
                    to: Category::Image,
                    handler: Some("ffmpeg".into()),
                    cost: 100.0,
                },
                CategoryChangeCost {
                    from: Category::Text,
                    to: Category::Audio,
                    handler: Some("ffmpeg".into()),
                    cost: 100.0,
                },
                CategoryChangeCost {
                    from: Category::Audio,
                    to: Category::Text,
                    handler: Some("ffmpeg".into()),
                    cost: 100.0,
                },
                CategoryChangeCost {
                    from: Category::Image,
                    to: Category::Audio,
                    handler: None,
                    cost: 1.4,
                },
                CategoryChangeCost {
                    from: Category::Audio,
                    to: Category::Image,
                    handler: None,
                    cost: 1.0,
                },
                CategoryChangeCost {
                    from: Category::Video,
                    to: Category::Audio,
                    handler: None,
                    cost: 1.4,
                },
                CategoryChangeCost {
                    from: Category::Audio,
                    to: Category::Video,
                    handler: None,
                    cost: 1.0,
                },
                CategoryChangeCost {
                    from: Category::Text,
                    to: Category::Image,
                    handler: None,
                    cost: 1.6,
                },
                CategoryChangeCost {
                    from: Category::Image,
                    to: Category::Text,
                    handler: None,
                    cost: 0.5,
                },
                CategoryChangeCost {
                    from: Category::Text,
                    to: Category::Audio,
                    handler: None,
                    cost: 0.6,
                },
                CategoryChangeCost {
                    from: Category::Document,
                    to: Category::Text,
                    handler: None,
                    cost: 1.0,
                },
            ],
            category_adaptive_costs: vec![
                CategoryAdaptiveCost {
                    categories: vec![Category::Text, Category::Image, Category::Audio],
                    cost: 15.0,
                },
                CategoryAdaptiveCost {
                    categories: vec![Category::Image, Category::Video, Category::Audio],
                    cost: 10000.0,
                },
                CategoryAdaptiveCost {
                    categories: vec![Category::Audio, Category::Video, Category::Image],
                    cost: 10000.0,
                },
            ],
            temporary_dead_ends: Vec::new(),
            any_index: None,
            node_index_by_identifier: HashMap::new(),
            handler_by_name: HashMap::new(),
            format_count_by_handler: HashMap::new(),
            readers_by_format: HashMap::new(),
            handler_sizes: HashMap::new(),
            data_saver: false,
            handler_pairs: HashMap::new(),
            incoming_edges: Vec::new(),
            edge_cost_cache: HashMap::new(),
            listeners: Vec::new(),
        }
    }

    /// `addCategoryChangeCost(from, to, cost, handler?, updateIfExists = true)`.
    pub fn add_category_change_cost(
        &mut self,
        from: Category,
        to: Category,
        cost: f64,
        handler: Option<&str>,
        update_if_exists: bool,
    ) -> bool {
        if self.has_category_change_cost(from, to, handler) {
            if update_if_exists {
                self.update_category_change_cost(from, to, cost, handler);
                return true;
            }
            return false;
        }
        self.category_change_costs.push(CategoryChangeCost {
            from,
            to,
            cost,
            handler: handler.map(str::to_lowercase),
        });
        true
    }

    /// `removeCategoryChangeCost(from, to, handler?)`.
    pub fn remove_category_change_cost(
        &mut self,
        from: Category,
        to: Category,
        handler: Option<&str>,
    ) -> bool {
        let initial_len = self.category_change_costs.len();
        let handler = handler.map(str::to_lowercase);
        self.category_change_costs
            .retain(|c| !(c.from == from && c.to == to && c.handler == handler));
        self.category_change_costs.len() < initial_len
    }

    /// `updateCategoryChangeCost(from, to, cost, handler?)`.
    pub fn update_category_change_cost(
        &mut self,
        from: Category,
        to: Category,
        cost: f64,
        handler: Option<&str>,
    ) {
        let handler = handler.map(str::to_lowercase);
        if let Some(entry) = self
            .category_change_costs
            .iter_mut()
            .find(|c| c.from == from && c.to == to && c.handler == handler)
        {
            entry.cost = cost;
        } else {
            self.add_category_change_cost(from, to, cost, handler.as_deref(), true);
        }
    }

    /// `hasCategoryChangeCost(from, to, handler?)`.
    pub fn has_category_change_cost(
        &self,
        from: Category,
        to: Category,
        handler: Option<&str>,
    ) -> bool {
        let handler = handler.map(str::to_lowercase);
        self.category_change_costs
            .iter()
            .any(|c| c.from == from && c.to == to && c.handler == handler)
    }

    /// `addCategoryAdaptiveCost(categories, cost, updateIfExists = true)`.
    pub fn add_category_adaptive_cost(
        &mut self,
        categories: Vec<Category>,
        cost: f64,
        update_if_exists: bool,
    ) -> bool {
        if self.has_category_adaptive_cost(&categories) {
            if update_if_exists {
                self.update_category_adaptive_cost(&categories, cost);
                return true;
            }
            return false;
        }
        self.category_adaptive_costs
            .push(CategoryAdaptiveCost { categories, cost });
        true
    }

    /// `removeCategoryAdaptiveCost(categories)`.
    pub fn remove_category_adaptive_cost(&mut self, categories: &[Category]) -> bool {
        let initial_len = self.category_adaptive_costs.len();
        self.category_adaptive_costs
            .retain(|c| c.categories.as_slice() != categories);
        self.category_adaptive_costs.len() < initial_len
    }

    /// `updateCategoryAdaptiveCost(categories, cost)`.
    pub fn update_category_adaptive_cost(&mut self, categories: &[Category], cost: f64) {
        if let Some(entry) = self
            .category_adaptive_costs
            .iter_mut()
            .find(|c| c.categories.as_slice() == categories)
        {
            entry.cost = cost;
        } else {
            self.add_category_adaptive_cost(categories.to_vec(), cost, true);
        }
    }

    /// `hasCategoryAdaptiveCost(categories)`.
    pub fn has_category_adaptive_cost(&self, categories: &[Category]) -> bool {
        self.category_adaptive_costs
            .iter()
            .any(|c| c.categories.as_slice() == categories)
    }

    /// `addDeadEndPath(pathFragment)`.
    pub fn add_dead_end_path(&mut self, path_fragment: Vec<ConvertPathNode>) {
        self.temporary_dead_ends.push(path_fragment);
    }

    /// `clearDeadEndPaths()`.
    pub fn clear_dead_end_paths(&mut self) {
        self.temporary_dead_ends.clear();
    }

    /// `init(handlers, { strictCategories = false, handlerSizes = {}, dataSaver = false })`.
    /// Builds nodes for each unique format and edges for every supported conversion.
    pub fn init(&mut self, handlers: Vec<HandlerDefinition>, options: GraphInitOptions) {
        let GraphInitOptions {
            strict_categories,
            handler_sizes,
            data_saver,
        } = options;
        self.handlers = handlers;
        self.handler_sizes = handler_sizes;
        self.data_saver = data_saver;
        self.edge_cost_cache.clear();
        self.node_index_by_identifier.clear();

        // rebuild lookup caches
        self.handler_by_name = self
            .handlers
            .iter()
            .map(|h| (h.name.clone(), h.clone()))
            .collect();
        self.format_count_by_handler.clear();
        self.readers_by_format.clear();
        let any = special_formats::any();
        for h in &self.handlers {
            let formats: Vec<&FileFormat> = h
                .supported_formats
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .filter(|f| f.mime != any.mime)
                .collect();
            let unique: HashSet<String> = formats.iter().map(|f| format_identifier(*f)).collect();
            self.format_count_by_handler
                .insert(h.name.clone(), unique.len());
            let mut read: Vec<String> = Vec::new();
            for f in formats.iter().filter(|f| f.from) {
                let id = format_identifier(*f);
                if !read.contains(&id) {
                    read.push(id);
                }
            }
            for id in read {
                *self.readers_by_format.entry(id).or_insert(0) += 1;
            }
        }
        self.handler_pairs.clear();
        for c in &self.category_change_costs {
            let Some(handler) = non_empty_handler(&c.handler) else {
                continue;
            };
            let pair = format!("{}->{}", c.from.as_str(), c.to.as_str());
            self.handler_pairs
                .entry(pair)
                .or_default()
                .insert(handler.to_string());
        }

        let mut nodes: Vec<Node> = Vec::new();
        let mut edges: Vec<Edge> = Vec::new();
        let mut node_index: HashMap<String, usize> = HashMap::new();

        for handler_index in 0..self.handlers.len() {
            let handler_name = self.handlers[handler_index].name.clone();
            let formats = self.handlers[handler_index]
                .supported_formats
                .clone()
                .unwrap_or_default();
            let mut from_indices: Vec<(FileFormat, usize)> = Vec::new();
            let mut to_indices: Vec<(FileFormat, usize)> = Vec::new();
            for format in formats {
                let identifier = format_identifier(&format);
                let index = match node_index.get(&identifier).copied() {
                    Some(index) => index,
                    None => {
                        let index = nodes.len();
                        nodes.push(Node {
                            identifier: identifier.clone(),
                            format: format.clone(),
                            edges: Vec::new(),
                        });
                        node_index.insert(identifier, index);
                        index
                    }
                };
                if format.from {
                    from_indices.push((format.clone(), index));
                }
                if format.to {
                    to_indices.push((format, index));
                }
            }
            for from in &from_indices {
                for to in &to_indices {
                    // No self-loops for SpecialFormats.ANY
                    if from.1 == to.1 && format_identifier(&from.0) == ANY_IDENTIFIER {
                        continue;
                    }
                    let costs = self.cost_function(
                        &FormatRef {
                            format: from.0.clone(),
                            index: from.1,
                        },
                        &FormatRef {
                            format: to.0.clone(),
                            index: to.1,
                        },
                        strict_categories,
                        &handler_name,
                    );
                    let cost = sum_costs(&costs);
                    edges.push(Edge {
                        from: FormatRef {
                            format: from.0.clone(),
                            index: from.1,
                        },
                        to: FormatRef {
                            format: to.0.clone(),
                            index: to.1,
                        },
                        handler: handler_name.clone(),
                        cost,
                        costs,
                        kind: None,
                    });
                    nodes[from.1].edges.push(edges.len() - 1);
                }
            }
        }

        let any_index = node_index.get(ANY_IDENTIFIER).copied();

        // Add edges for handlers that accept SpecialFormats.ANY as input: every known format
        // node can go to each of their output formats.
        let handlers_snapshot = self.handlers.clone();
        for handler in &handlers_snapshot {
            let accepts_any = handler
                .supported_formats
                .as_ref()
                .is_some_and(|fs| fs.iter().any(|f| f.from && f.mime == any.mime));
            if !accepts_any {
                continue;
            }
            let Some(supported) = &handler.supported_formats else {
                continue;
            };
            let mut to_entries: Vec<(FileFormat, usize)> = Vec::new();
            for f in supported.iter().filter(|f| f.to) {
                let Some(idx) = node_index.get(&format_identifier(f)).copied() else {
                    continue;
                };
                if Some(idx) == any_index {
                    continue;
                }
                to_entries.push((f.clone(), idx));
            }
            let mut existing_edge_keys: HashSet<String> = HashSet::new();
            for node in &nodes {
                for &e_idx in &node.edges {
                    let e = &edges[e_idx];
                    existing_edge_keys
                        .insert(format!("{}:{}:{}", e.from.index, e.to.index, e.handler));
                }
            }
            for from_index in 0..nodes.len() {
                if Some(from_index) == any_index {
                    continue; // ANY is never converted from directly
                }
                for (to_format, to_index) in &to_entries {
                    if from_index == *to_index {
                        continue;
                    }
                    if existing_edge_keys
                        .contains(&format!("{}:{}:{}", from_index, to_index, handler.name))
                    {
                        continue;
                    }
                    let mut costs = self.cost_function(
                        &FormatRef {
                            format: nodes[from_index].format.clone(),
                            index: from_index,
                        },
                        &FormatRef {
                            format: to_format.clone(),
                            index: *to_index,
                        },
                        strict_categories,
                        &handler.name,
                    );
                    costs.push(CostEntry {
                        reason: "Any input surcharge".to_string(),
                        cost: ANY_INPUT_COST,
                    });
                    let cost = sum_costs(&costs);
                    edges.push(Edge {
                        from: FormatRef {
                            format: nodes[from_index].format.clone(),
                            index: from_index,
                        },
                        to: FormatRef {
                            format: to_format.clone(),
                            index: *to_index,
                        },
                        handler: handler.name.clone(),
                        cost,
                        costs,
                        kind: Some(EdgeKind::AnyInput),
                    });
                    nodes[from_index].edges.push(edges.len() - 1);
                }
            }
        }

        let mut incoming_edges: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
        for (index, edge) in edges.iter().enumerate() {
            incoming_edges[edge.to.index].push(index);
        }

        self.nodes = nodes;
        self.edges = edges;
        self.node_index_by_identifier = node_index;
        self.any_index = any_index;
        self.incoming_edges = incoming_edges;
    }

    /// Cost function for converting from one format to another using a specific handler.
    fn cost_function(
        &self,
        from: &FormatRef,
        to: &FormatRef,
        strict_categories: bool,
        handler: &str,
    ) -> Vec<CostEntry> {
        let handler_lower = handler.to_lowercase();
        let mut costs: Vec<CostEntry> = vec![CostEntry {
            reason: "Base step".to_string(),
            cost: DEPTH_COST,
        }];
        let category_entry = |from: &str, to: &str, cost: f64| CostEntry {
            reason: format!("Category {from} → {to} ({handler})"),
            cost,
        };

        let from_categories = from.format.category.to_vec();
        let to_categories = to.format.category.to_vec();
        if strict_categories {
            for from_cat in &from_categories {
                for to_cat in &to_categories {
                    if from_cat == to_cat {
                        continue;
                    }
                    let matching: Vec<&CategoryChangeCost> = self
                        .category_change_costs
                        .iter()
                        .filter(|c| {
                            let c_handler = non_empty_handler(&c.handler);
                            c.from == *from_cat
                                && c.to == *to_cat
                                && (c_handler.is_none()
                                    || c_handler == Some(handler_lower.as_str()))
                        })
                        .collect();
                    if !matching.is_empty() {
                        for c in matching {
                            costs.push(category_entry(c.from.as_str(), c.to.as_str(), c.cost));
                        }
                    } else {
                        costs.push(category_entry(
                            from_cat.as_str(),
                            to_cat.as_str(),
                            DEFAULT_CATEGORY_CHANGE_COST,
                        ));
                    }
                }
            }
        } else if !from_categories.is_empty()
            && !to_categories.is_empty()
            && !from_categories.iter().any(|c| to_categories.contains(c))
        {
            let matching: Vec<&CategoryChangeCost> = self
                .category_change_costs
                .iter()
                .filter(|c| {
                    let c_handler = non_empty_handler(&c.handler);
                    from_categories.contains(&c.from)
                        && to_categories.contains(&c.to)
                        && ((c_handler.is_none()
                            && !self
                                .handler_pairs
                                .get(&format!("{}->{}", c.from.as_str(), c.to.as_str()))
                                .is_some_and(|handlers| handlers.contains(&handler_lower)))
                            || c_handler == Some(handler_lower.as_str()))
                })
                .collect();
            if matching.is_empty() {
                let from_joined = from_categories
                    .iter()
                    .map(|c| c.as_str())
                    .collect::<Vec<_>>()
                    .join("/");
                let to_joined = to_categories
                    .iter()
                    .map(|c| c.as_str())
                    .collect::<Vec<_>>()
                    .join("/");
                costs.push(category_entry(
                    &from_joined,
                    &to_joined,
                    DEFAULT_CATEGORY_CHANGE_COST,
                ));
            } else {
                let selected = matching
                    .into_iter()
                    .reduce(|a, b| if a.cost <= b.cost { a } else { b })
                    .expect("non-empty");
                costs.push(category_entry(
                    selected.from.as_str(),
                    selected.to.as_str(),
                    selected.cost,
                ));
            }
        }

        // Prefer specific handlers: generic ones (many formats) pay more per step.
        let format_count = self
            .format_count_by_handler
            .get(handler)
            .copied()
            .unwrap_or(1)
            .max(1);
        costs.push(CostEntry {
            reason: format!("Specificity ({format_count} formats)"),
            cost: SPECIFICITY_COST * (format_count as f64).log2(),
        });

        // Avoid handlers marked as lower quality.
        let quality = self
            .handler_by_name
            .get(handler)
            .and_then(|h| h.quality)
            .unwrap_or(1.0);
        if quality != 1.0 {
            costs.push(CostEntry {
                reason: format!("Quality ({quality})"),
                cost: QUALITY_COST * (1.0 - quality),
            });
        }

        // Prefer handlers that download less, strongly so with data saver on.
        if let Some(&bytes) = self.handler_sizes.get(handler) {
            if bytes != 0.0 && !bytes.is_nan() {
                let mb = bytes / 1_000_000.0;
                costs.push(CostEntry {
                    reason: format!("Download size ({mb:.1} MB)"),
                    cost: (if self.data_saver {
                        DATA_SAVER_SIZE_COST
                    } else {
                        DOWNLOAD_SIZE_COST
                    }) * mb,
                });
            }
        }

        // Prefer outputs that many handlers can read. ANY is priced by ANY_OUTPUT_COST instead.
        if to.format.mime != special_formats::any().mime {
            let readers = self
                .readers_by_format
                .get(&format_identifier(&to.format))
                .copied()
                .unwrap_or(0)
                .max(1);
            costs.push(CostEntry {
                reason: format!("Connectivity ({readers} readers)"),
                cost: CONNECTIVITY_COST * (self.handlers.len() as f64 / readers as f64).log2(),
            });
        }

        // Add cost multiplier for lossy conversions.
        if !to.format.lossless {
            let subtotal = sum_costs(&costs);
            costs.push(CostEntry {
                reason: format!("Lossy ×{LOSSY_COST_MULTIPLIER}"),
                cost: subtotal * LOSSY_COST_MULTIPLIER - subtotal,
            });
        }

        let total = sum_costs(&costs);
        if total < MIN_STEP_COST {
            costs.push(CostEntry {
                reason: "Minimum step cost".to_string(),
                cost: MIN_STEP_COST - total,
            });
        }
        costs
    }

    /// A deep copy of the graph data: nodes, edges, category change and adaptive costs.
    pub fn get_data(&self) -> GraphData {
        GraphData {
            nodes: self.nodes.clone(),
            edges: self.edges.clone(),
            category_change_costs: self.category_change_costs.clone(),
            category_adaptive_costs: self.category_adaptive_costs.clone(),
        }
    }

    /// Human-readable dump of nodes and edges (what `print()` logs in the source).
    pub fn print(&self) -> String {
        let mut output = String::from("Nodes:\n");
        for (index, node) in self.nodes.iter().enumerate() {
            output.push_str(&format!("{index}: {}\n", node.identifier));
        }
        output.push_str("Edges:\n");
        for (index, edge) in self.edges.iter().enumerate() {
            output.push_str(&format!(
                "{index}: {} -> {} (handler: {}, cost: {})\n",
                edge.from.format.mime, edge.to.format.mime, edge.handler, edge.cost
            ));
        }
        output
    }

    /// `addPathEventListener(listener)`: `listener(state, path)` on "searching", "skipped" and "found".
    pub fn add_path_event_listener(&mut self, listener: Box<dyn FnMut(&str, &[ConvertPathNode])>) {
        self.listeners.push(listener);
    }

    fn dispatch_event(&mut self, state: &str, path: &[ConvertPathNode]) {
        for listener in &mut self.listeners {
            listener(state, path);
        }
    }

    /// Cheapest cost from (or, reversed, to) `start_index` for every node.
    /// `optimistic`: assume the ANY node leads to every format at `ANY_OUTPUT_COST`.
    fn calculate_edge_costs(
        &mut self,
        start_index: usize,
        reverse: bool,
        optimistic: bool,
    ) -> Vec<f64> {
        let key = format!("{start_index}:{reverse}:{optimistic}");
        if let Some(cached) = self.edge_cost_cache.get(&key) {
            return cached.clone();
        }
        let mut costs = vec![f64::INFINITY; self.nodes.len()];
        if start_index >= costs.len() {
            self.edge_cost_cache.insert(key, costs.clone());
            return costs;
        }
        costs[start_index] = 0.0;
        let mut queue: PriorityQueue<(usize, f64), _> =
            PriorityQueue::new(|a: &(usize, f64), b: &(usize, f64)| a.1 - b.1);
        queue.add((start_index, 0.0));
        // The ANY node is assumed to lead to every format at ANY_OUTPUT_COST.
        if optimistic && reverse {
            if let Some(any) = self.any_index {
                if any != start_index {
                    costs[any] = ANY_OUTPUT_COST;
                    queue.add((any, ANY_OUTPUT_COST));
                }
            }
        }
        while queue.size() > 0 {
            let current = queue.poll().unwrap();
            if current.1 > costs[current.0] {
                continue;
            }
            if optimistic && !reverse && Some(current.0) == self.any_index {
                let cost = current.1 + ANY_OUTPUT_COST;
                for next in 0..costs.len() {
                    if cost >= costs[next] {
                        continue;
                    }
                    costs[next] = cost;
                    queue.add((next, cost));
                }
            }
            if reverse {
                for &edge_index in &self.incoming_edges[current.0] {
                    let edge = &self.edges[edge_index];
                    let next = edge.from.index;
                    let cost = current.1 + edge.cost;
                    if cost >= costs[next] {
                        continue;
                    }
                    costs[next] = cost;
                    queue.add((next, cost));
                }
            } else {
                for &edge_index in &self.nodes[current.0].edges {
                    let edge = &self.edges[edge_index];
                    let next = edge.to.index;
                    let cost = current.1 + edge.cost;
                    if cost >= costs[next] {
                        continue;
                    }
                    costs[next] = cost;
                    queue.add((next, cost));
                }
            }
        }
        self.edge_cost_cache.insert(key, costs.clone());
        costs
    }

    /// `getFormatCosts(format, direction = "to", optimistic = true)`: known cheapest cost from
    /// (or to, with `direction = From`) `format` to every reachable node, keyed by identifier.
    pub fn get_format_costs(
        &mut self,
        format: &FileFormat,
        direction: Direction,
        optimistic: bool,
    ) -> IndexMap<String, f64> {
        let Some(index) = self
            .node_index_by_identifier
            .get(&format_identifier(format))
            .copied()
        else {
            return IndexMap::new();
        };
        let costs = self.calculate_edge_costs(index, direction == Direction::From, optimistic);
        let mut result = IndexMap::new();
        for (i, node) in self.nodes.iter().enumerate() {
            if let Some(&cost) = costs.get(i) {
                if cost.is_finite() {
                    result.insert(node.identifier.clone(), cost);
                }
            }
        }
        result
    }

    /// Starts an A* search for conversion paths from `from` to `to`, cheapest first.
    ///
    /// The returned iterator lazily runs the search; each yielded item is one found path.
    pub fn search_path<'a>(
        &'a mut self,
        from: &ConvertPathNode,
        to: &ConvertPathNode,
        options: SearchPathOptions,
    ) -> SearchPathIter<'a> {
        let SearchPathOptions {
            simple_mode,
            is_cancelled,
            debug,
            required_settings,
        } = options;
        let from_index = self
            .node_index_by_identifier
            .get(&format_identifier(&from.format))
            .copied();
        let to_index = self
            .node_index_by_identifier
            .get(&format_identifier(&to.format))
            .copied();
        let (Some(from_index), Some(to_index)) = (from_index, to_index) else {
            return SearchPathIter::empty(
                self,
                simple_mode,
                required_settings,
                is_cancelled,
                debug,
            );
        };
        let remaining_costs = self.calculate_edge_costs(to_index, true, true);
        if !remaining_costs[from_index].is_finite() {
            return SearchPathIter::empty(
                self,
                simple_mode,
                required_settings,
                is_cancelled,
                debug,
            );
        }
        let mut queue = build_queue(&remaining_costs);
        queue.add(QueueNode {
            index: from_index,
            cost: 0.0,
            path: vec![from.clone()],
            trace: None,
            used_any_input: false,
        });
        SearchPathIter {
            graph: self,
            from_index,
            to_index,
            remaining_costs,
            queue,
            simple_mode,
            required_settings,
            is_cancelled,
            debug,
            to_handler_name: Some(to.handler.name.clone()),
            iterations: 0,
            paths_found: 0,
            done: false,
        }
    }

    /// `calculateAdaptiveCosts(path)`: category-sequence costs plus dead-end detection.
    fn calculate_adaptive_costs(&self, path: &[ConvertPathNode]) -> Vec<CostEntry> {
        for dead_end in &self.temporary_dead_ends {
            let mut is_dead_end = true;
            for i in 0..dead_end.len() {
                let matches = match path.get(i) {
                    Some(node) => {
                        node.handler.name == dead_end[i].handler.name
                            && same_format(Some(&node.format), Some(&dead_end[i].format))
                    }
                    None => false,
                };
                if matches {
                    continue;
                }
                is_dead_end = false;
                break;
            }
            if is_dead_end {
                return vec![CostEntry {
                    reason: "Dead end".to_string(),
                    cost: f64::INFINITY,
                }];
            }
        }
        let mut costs: Vec<CostEntry> = Vec::new();
        let categories_in_path: Vec<Vec<Category>> =
            path.iter().map(|p| p.format.category.to_vec()).collect();
        let ends_with_sequence = |categories: &[Category], end: isize| -> bool {
            if categories.is_empty() {
                return false;
            }
            let mut path_ptr = end;
            let mut category_ptr = categories.len() as isize - 1;
            while path_ptr >= 0 {
                let node_categories = &categories_in_path[path_ptr as usize];
                if node_categories.contains(&categories[category_ptr as usize]) {
                    category_ptr -= 1;
                    path_ptr -= 1;
                    if category_ptr < 0 {
                        return true;
                    }
                } else if category_ptr + 1 < categories.len() as isize
                    && node_categories.contains(&categories[(category_ptr + 1) as usize])
                {
                    path_ptr -= 1;
                } else {
                    return false;
                }
            }
            false
        };
        let last = categories_in_path.len() as isize - 1;
        for c in &self.category_adaptive_costs {
            if ends_with_sequence(&c.categories, last)
                && !ends_with_sequence(&c.categories, last - 1)
            {
                let cats = c
                    .categories
                    .iter()
                    .map(|cat| cat.as_str())
                    .collect::<Vec<_>>()
                    .join(" → ");
                costs.push(CostEntry {
                    reason: format!("Adaptive {cats}"),
                    cost: c.cost,
                });
            }
        }
        costs
    }
}

/// Iterator over the paths found by [`TraversionGraph::search_path`].
pub struct SearchPathIter<'a> {
    graph: &'a mut TraversionGraph,
    #[allow(dead_code)]
    from_index: usize,
    to_index: usize,
    remaining_costs: Vec<f64>,
    queue: PriorityQueue<QueueNode, Box<dyn FnMut(&QueueNode, &QueueNode) -> f64>>,
    simple_mode: bool,
    required_settings: ConvertOptions,
    is_cancelled: Option<Box<dyn FnMut() -> bool>>,
    debug: Option<Box<dyn FnMut(&[CostEntryWithStep], f64)>>,
    to_handler_name: Option<String>,
    iterations: u64,
    paths_found: u64,
    done: bool,
}

impl<'a> SearchPathIter<'a> {
    fn empty(
        graph: &'a mut TraversionGraph,
        simple_mode: bool,
        required_settings: ConvertOptions,
        is_cancelled: Option<Box<dyn FnMut() -> bool>>,
        debug: Option<Box<dyn FnMut(&[CostEntryWithStep], f64)>>,
    ) -> Self {
        Self {
            graph,
            from_index: 0,
            to_index: 0,
            remaining_costs: Vec::new(),
            queue: build_queue(&[]),
            simple_mode,
            required_settings,
            is_cancelled,
            debug,
            to_handler_name: None,
            iterations: 0,
            paths_found: 0,
            done: true,
        }
    }

    /// Calls the `debug` callback with the cost breakdown of every step leading to `node`.
    fn report_costs(&mut self, node: &QueueNode) {
        let Some(debug) = self.debug.as_mut() else {
            return;
        };
        let mut steps: Vec<Vec<CostEntry>> = Vec::new();
        let mut trace = node.trace.clone();
        while let Some(t) = trace {
            steps.push(t.costs.clone());
            trace = t.previous.clone();
        }
        steps.reverse();
        let entries: Vec<CostEntryWithStep> = steps
            .iter()
            .enumerate()
            .flat_map(|(i, entries)| {
                entries.iter().map(move |entry| CostEntryWithStep {
                    step: i + 1,
                    reason: entry.reason.clone(),
                    cost: entry.cost,
                })
            })
            .collect();
        debug(&entries, node.cost);
    }
}

impl Iterator for SearchPathIter<'_> {
    type Item = Vec<ConvertPathNode>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        loop {
            if self.queue.size() == 0 {
                self.done = true;
                return None;
            }
            // Cancellation is polled before the iteration counter increments, like the source.
            if self.iterations % LOG_FREQUENCY == 0 {
                if let Some(is_cancelled) = self.is_cancelled.as_mut() {
                    if is_cancelled() {
                        self.done = true;
                        return None;
                    }
                }
            }
            self.iterations += 1;
            let current = self.queue.poll()?;
            // A failed conversion can invalidate paths already in the queue.
            let current_adaptive = self.graph.calculate_adaptive_costs(&current.path);
            if !sum_costs(&current_adaptive).is_finite() {
                continue;
            }
            if Some(current.index) == self.graph.any_index && current.path.len() > 1 {
                // The rest of the path can only be planned once the real outputs are known.
                self.report_costs(&current);
                self.graph.dispatch_event("found", &current.path);
                self.paths_found += 1;
                return Some(current.path);
            }
            if current.index == self.to_index && current.path.len() > 1 {
                let found_last_name = current.path.last().map(|p| p.handler.name.clone());
                if (self.simple_mode
                    || self.to_handler_name.is_none()
                    || self.to_handler_name == found_last_name)
                    && path_supports_options(&current.path, &self.required_settings)
                {
                    self.report_costs(&current);
                    self.graph.dispatch_event("found", &current.path);
                    self.paths_found += 1;
                    return Some(current.path);
                } else {
                    self.graph.dispatch_event("skipped", &current.path);
                }
                continue;
            }
            self.graph.dispatch_event("searching", &current.path);
            let edge_indices = self.graph.nodes[current.index].edges.clone();
            for edge_index in edge_indices {
                let edge = &self.graph.edges[edge_index];
                if !self.remaining_costs[edge.to.index].is_finite() {
                    continue;
                }
                // Don't re-enter a format already on the path, except the target.
                if current
                    .path
                    .iter()
                    .any(|node| same_format(Some(&node.format), Some(&edge.to.format)))
                    && edge.to.index != self.to_index
                {
                    continue;
                }
                // No any → any: an ANY input step followed by an ANY output would just undo itself.
                if Some(edge.to.index) == self.graph.any_index && current.used_any_input {
                    continue;
                }
                let Some(handler) = self.graph.handler_by_name.get(&edge.handler) else {
                    continue;
                };
                let mut path = current.path.clone();
                path.push(ConvertPathNode::new(
                    handler.clone(),
                    edge.to.format.clone(),
                ));
                let adaptive_costs = self.graph.calculate_adaptive_costs(&path);
                let adaptive_sum = sum_costs(&adaptive_costs);
                if !adaptive_sum.is_finite() {
                    continue;
                }
                if self.queue.size() >= MAX_QUEUED_PATHS {
                    self.queue.clear();
                    self.done = true;
                    panic!(
                        "Could not find a path. This usually means the formats have nothing in common, or something failed while converting."
                    );
                }
                let trace = if self.debug.is_some() {
                    let mut costs = edge.costs.clone();
                    costs.extend(adaptive_costs);
                    Some(Rc::new(CostTrace {
                        previous: current.trace.clone(),
                        costs,
                    }))
                } else {
                    None
                };
                self.queue.add(QueueNode {
                    index: edge.to.index,
                    cost: current.cost + edge.cost + adaptive_sum,
                    path,
                    trace,
                    used_any_input: current.used_any_input || edge.kind == Some(EdgeKind::AnyInput),
                });
            }
        }
    }
}
