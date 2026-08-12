//! Workflow graph builder — a directed graph representation of a workflow
//! definition.
//!
//! Ported from the TypeScript SDK's `graph-builder.ts`. Nodes are identified
//! by index-free, pointer-shaped ids (e.g. `/do/init`) while each task node
//! carries its indexed RFC 6901 JSON Pointer as `task_reference`
//! (e.g. `/do/0/init`). Subgraphs are created for composite tasks (`do`,
//! `for`, `fork`, `try/catch`) with `port-`-prefixed entry/exit port nodes;
//! the root graph uses `root-entry-node`/`root-exit-node` with Start/End
//! types.

use crate::models::task::TaskDefinition;
use crate::models::workflow::WorkflowDefinition;
use std::collections::HashMap;

pub mod mermaid;
pub use mermaid::{convert_to_mermaid_code, MermaidDiagram};

const ENTRY_SUFFIX: &str = "-entry-node";
const EXIT_SUFFIX: &str = "-exit-node";

const ROOT_ID: &str = "root";
const PORT_PREFIX: &str = "port-";

const DO_REFERENCE: &str = "/do";
const CATCH_REFERENCE: &str = "/catch";
const BRANCH_REFERENCE: &str = "/fork/branches";
const TRY_REFERENCE: &str = "/try";

const FLOW_EXIT: &str = "exit";
const FLOW_END: &str = "end";
const FLOW_CONTINUE: &str = "continue";

/// Enumeration of possible node types in a graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphNodeType {
    Root,
    Start,
    End,
    Entry,
    Exit,
    Call,
    Catch,
    Do,
    Emit,
    For,
    Fork,
    Listen,
    Raise,
    Run,
    Set,
    Switch,
    Try,
    TryCatch,
    Wait,
}

/// Represents a node within the graph.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphNode {
    /// A unique identifier for this graph element.
    pub id: String,
    /// An optional label to provide additional context or naming.
    pub label: Option<String>,
    /// The type of the node.
    pub node_type: GraphNodeType,
    /// The id of the parent graph, if any.
    pub parent_id: Option<String>,
    /// The related task, if any.
    pub task: Option<TaskDefinition>,
    /// The task's indexed RFC 6901 JSON Pointer within the workflow document.
    pub task_reference: Option<String>,
}

/// Represents a directed edge connecting two nodes in the graph.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphEdge {
    /// A unique identifier for this graph element.
    pub id: String,
    /// The edge label, if any (empty when unset).
    pub label: String,
    /// The unique identifier of the node where the edge originates.
    pub source_id: String,
    /// The unique identifier of the node where the edge terminates.
    pub target_id: String,
}

/// An item within a graph's node collection: either a plain node or a
/// nested subgraph.
#[derive(Debug, Clone, PartialEq)]
pub enum GraphItem {
    Node(Box<GraphNode>),
    Graph(Box<Graph>),
}

/// Represents a graph or a subgraph. A graph is itself a node (it carries an
/// id, type, optional task, etc.).
#[derive(Debug, Clone, PartialEq)]
pub struct Graph {
    /// A unique identifier for this graph.
    pub id: String,
    /// An optional label to provide additional context or naming.
    pub label: Option<String>,
    /// The type of the graph node.
    pub node_type: GraphNodeType,
    /// The id of the parent graph, if any.
    pub parent_id: Option<String>,
    /// The related task, if any.
    pub task: Option<TaskDefinition>,
    /// The task's indexed RFC 6901 JSON Pointer within the workflow document.
    pub task_reference: Option<String>,
    /// A collection of nodes that belong to this graph.
    pub nodes: Vec<GraphItem>,
    /// A collection of edges that define relationships between nodes.
    pub edges: Vec<GraphEdge>,
    /// The entry node of the graph, if any.
    pub entry_node: Option<GraphNode>,
    /// The exit node of the graph, if any.
    pub exit_node: Option<GraphNode>,
}

/// Represents a flattened graph: a single-level node and edge collection.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatGraph {
    /// A unique identifier for this graph (the root graph's id).
    pub id: String,
    /// An optional label.
    pub label: Option<String>,
    /// The type of the graph node.
    pub node_type: GraphNodeType,
    /// The related task, if any.
    pub task: Option<TaskDefinition>,
    /// The task's indexed RFC 6901 JSON Pointer, if any.
    pub task_reference: Option<String>,
    /// All nodes of the graph and its subgraphs (excluding the root
    /// itself), with `parent_id` set on nested entries.
    pub nodes: Vec<GraphNode>,
    /// All edges of the graph and its subgraphs.
    pub edges: Vec<GraphEdge>,
    /// The entry node of the graph, if any.
    pub entry_node: Option<GraphNode>,
    /// The exit node of the graph, if any.
    pub exit_node: Option<GraphNode>,
}

/// The information provided to a custom task id factory when resolving a
/// task's node id.
pub struct TaskIdFactoryContext<'a> {
    /// The task definition.
    pub task: &'a TaskDefinition,
    /// The task name.
    pub name: &'a str,
    /// The task's indexed RFC 6901 JSON Pointer within the workflow document,
    /// e.g. `/do/0/init`.
    pub reference: &'a str,
    /// The id of the graph the node will be added to (`root` for top-level
    /// tasks).
    pub parent_id: &'a str,
    /// The id the builder would assign by default, e.g. `/do/init`.
    pub default_id: &'a str,
}

/// A factory returning a custom node id for a task (or `None` to keep the
/// default id).
pub type TaskIdFactory = Box<dyn for<'a> Fn(TaskIdFactoryContext<'a>) -> Option<String>>;

/// Options used to customize how a graph is built.
#[derive(Default)]
pub struct GraphBuildOptions {
    /// Returns a custom node id for a task, or `None` to keep the default id.
    ///
    /// The factory is invoked at most once per task per build: the first
    /// resolution is cached and reused wherever the task is reached again.
    /// Returned ids must be unique across the whole graph, must not start
    /// with `port-` and must not be a root port id; the build fails
    /// otherwise. Derived ids (ports, try/catch subgraphs, child task lists)
    /// compose on the returned id, so children of a renamed container keep
    /// default ids under it.
    pub task_id: Option<TaskIdFactory>,
}

/// An error raised while building a workflow graph.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphBuildError {
    pub message: String,
}

impl GraphBuildError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for GraphBuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for GraphBuildError {}

/// Escapes a JSON Pointer segment per RFC 6901 ('~' -> '~0', '/' -> '~1')
fn escape_pointer_segment(segment: &str) -> String {
    segment.replace('~', "~0").replace('/', "~1")
}

/// Appends a (named) segment to an RFC 6901 JSON Pointer or pointer-shaped
/// path, escaping it.
fn append_pointer_segment(base: &str, segment: &str) -> String {
    format!("{}/{}", base, escape_pointer_segment(segment))
}

/// Appends an index segment to a JSON Pointer (indices need no escaping).
fn append_pointer_index(base: &str, index: usize) -> String {
    format!("{}/{}", base, index)
}

// ---------------------------------------------------------------------------
// Build arena
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct NodeRec {
    id: String,
    label: Option<String>,
    node_type: GraphNodeType,
    graph: usize,
    task: Option<TaskDefinition>,
    task_reference: Option<String>,
}

#[derive(Debug)]
enum Child {
    Node(usize),
    Graph(usize),
}

#[derive(Debug)]
struct GraphRec {
    id: String,
    label: Option<String>,
    node_type: GraphNodeType,
    parent: Option<usize>,
    task: Option<TaskDefinition>,
    task_reference: Option<String>,
    children: Vec<Child>,
    edge_idxs: Vec<usize>,
    entry_node: usize,
    exit_node: usize,
}

#[derive(Debug)]
struct EdgeRec {
    id: String,
    label: String,
    source_id: String,
    target_id: String,
}

/// Identity information for a transition between tasks.
#[derive(Debug)]
struct TransitionInfo {
    /// Name of the task (or flow directive) to transition to.
    name: String,
    /// Index position in the task list; -1 marks a flow directive.
    index: isize,
    /// The task to transition to, if any.
    task: Option<TaskDefinition>,
    /// Optional label of the transition.
    label: Option<String>,
}

/// Per-task processing context (the Rust analog of the TS `TaskContext`).
struct TaskCtx {
    graph: usize,
    task_list_reference: String,
    task_list_id: String,
    task_list: Vec<(String, TaskDefinition)>,
    task_name: Option<String>,
    task_reference: String,
    task_id: String,
}

struct BuildState {
    graphs: Vec<GraphRec>,
    graph_index: HashMap<String, usize>,
    nodes: Vec<NodeRec>,
    node_index: HashMap<String, usize>,
    edges: Vec<EdgeRec>,
    options: Option<GraphBuildOptions>,
    task_ids_by_reference: HashMap<String, String>,
    task_references_by_id: HashMap<String, String>,
}

impl BuildState {
    fn new(options: Option<GraphBuildOptions>) -> Self {
        Self {
            graphs: Vec::new(),
            graph_index: HashMap::new(),
            nodes: Vec::new(),
            node_index: HashMap::new(),
            edges: Vec::new(),
            options,
            task_ids_by_reference: HashMap::new(),
            task_references_by_id: HashMap::new(),
        }
    }

    fn add_node(
        &mut self,
        id: String,
        label: Option<String>,
        node_type: GraphNodeType,
        graph: usize,
        task: Option<TaskDefinition>,
        task_reference: Option<String>,
    ) -> usize {
        let idx = self.nodes.len();
        self.node_index.insert(id.clone(), idx);
        self.nodes.push(NodeRec {
            id,
            label,
            node_type,
            graph,
            task,
            task_reference,
        });
        idx
    }

    /// Initializes a graph with default entry and exit nodes.
    fn init_graph(
        &mut self,
        node_type: GraphNodeType,
        id: &str,
        task: Option<TaskDefinition>,
        label: Option<String>,
        parent: Option<usize>,
        task_reference: Option<String>,
    ) -> usize {
        let is_root = id == ROOT_ID;
        let graph_idx = self.graphs.len();
        let (entry_type, exit_type) = if is_root {
            (GraphNodeType::Start, GraphNodeType::End)
        } else {
            (GraphNodeType::Entry, GraphNodeType::Exit)
        };
        let entry_id = if is_root {
            format!("{}{}", id, ENTRY_SUFFIX)
        } else {
            format!("{}{}{}", PORT_PREFIX, id, ENTRY_SUFFIX)
        };
        let exit_id = if is_root {
            format!("{}{}", id, EXIT_SUFFIX)
        } else {
            format!("{}{}{}", PORT_PREFIX, id, EXIT_SUFFIX)
        };

        self.graphs.push(GraphRec {
            id: id.to_string(),
            label,
            node_type,
            parent,
            task,
            task_reference,
            children: Vec::new(),
            edge_idxs: Vec::new(),
            entry_node: 0,
            exit_node: 0,
        });
        self.graph_index.insert(id.to_string(), graph_idx);

        let entry_node = self.add_node(entry_id, None, entry_type, graph_idx, None, None);
        let exit_node = self.add_node(exit_id, None, exit_type, graph_idx, None, None);
        self.graphs[graph_idx].entry_node = entry_node;
        self.graphs[graph_idx].exit_node = exit_node;
        self.graphs[graph_idx]
            .children
            .push(Child::Node(entry_node));
        self.graphs[graph_idx].children.push(Child::Node(exit_node));
        if let Some(parent_idx) = parent {
            self.graphs[parent_idx]
                .children
                .push(Child::Graph(graph_idx));
        }
        graph_idx
    }

    /// Returns the id of a node's entry anchor: subgraphs anchor at their
    /// entry node, plain nodes at themselves.
    fn entry_anchor(&self, id: &str) -> String {
        if let Some(&graph_idx) = self.graph_index.get(id) {
            let entry = self.graphs[graph_idx].entry_node;
            self.nodes[entry].id.clone()
        } else {
            id.to_string()
        }
    }

    /// Returns the id of a node's exit anchor: subgraphs anchor at their
    /// exit node, plain nodes at themselves.
    fn exit_anchor(&self, id: &str) -> String {
        if let Some(&graph_idx) = self.graph_index.get(id) {
            let exit = self.graphs[graph_idx].exit_node;
            self.nodes[exit].id.clone()
        } else {
            id.to_string()
        }
    }

    /// Returns the root graph's exit node id, walking up the parent chain.
    fn end_node_id(&self, graph_idx: usize) -> Result<String, GraphBuildError> {
        let mut current = graph_idx;
        while self.graphs[current].id != ROOT_ID {
            match self.graphs[current].parent {
                Some(parent) => current = parent,
                None => {
                    return Err(GraphBuildError::new(format!(
                        "Unable to reach root graph from graph id '{}'",
                        self.graphs[graph_idx].id
                    )))
                }
            }
        }
        let exit = self.graphs[current].exit_node;
        Ok(self.nodes[exit].id.clone())
    }

    /// Builds an edge between two elements, deduplicating by source/target
    /// across the whole build and merging labels.
    fn build_edge(&mut self, graph_idx: usize, source_id: &str, target_id: &str, label: &str) {
        if let Some(existing_idx) = self
            .edges
            .iter()
            .position(|e| e.source_id == source_id && e.target_id == target_id)
        {
            if !label.is_empty() && !self.edges[existing_idx].label.contains(label) {
                let current = self.edges[existing_idx].label.clone();
                self.edges[existing_idx].label = if current.is_empty() {
                    label.to_string()
                } else {
                    format!("{} / {}", current, label)
                };
            }
            return;
        }
        let edge_idx = self.edges.len();
        self.edges.push(EdgeRec {
            id: format!("{}-{}", source_id, target_id),
            label: label.to_string(),
            source_id: source_id.to_string(),
            target_id: target_id.to_string(),
        });
        self.graphs[graph_idx].edge_idxs.push(edge_idx);
    }

    /// Resolves the node id of a task, delegating to the custom task id
    /// factory when one is provided. The first resolution per task reference
    /// is cached and reused.
    fn resolve_task_id(
        &mut self,
        parent_graph: usize,
        task: &TaskDefinition,
        name: &str,
        reference: &str,
        default_id: &str,
    ) -> Result<String, GraphBuildError> {
        if let Some(cached) = self.task_ids_by_reference.get(reference) {
            return Ok(cached.clone());
        }
        let mut custom_id: Option<String> = None;
        if let Some(ref options) = self.options {
            if let Some(ref factory) = options.task_id {
                custom_id = factory(TaskIdFactoryContext {
                    task,
                    name,
                    reference,
                    parent_id: &self.graphs[parent_graph].id,
                    default_id,
                });
                if let Some(ref id) = custom_id {
                    if id.is_empty() {
                        return Err(GraphBuildError::new(format!(
                            "The task id factory returned an invalid id for task '{}'",
                            reference
                        )));
                    }
                    if id.starts_with(PORT_PREFIX)
                        || id == ROOT_ID
                        || id.as_str() == format!("{}{}", ROOT_ID, ENTRY_SUFFIX)
                        || id.as_str() == format!("{}{}", ROOT_ID, EXIT_SUFFIX)
                    {
                        return Err(GraphBuildError::new(format!(
                            "The task id factory returned the reserved id '{}' for task '{}'",
                            id, reference
                        )));
                    }
                }
            }
        }
        let id = custom_id.unwrap_or_else(|| default_id.to_string());
        if let Some(known_reference) = self.task_references_by_id.get(&id) {
            if known_reference != reference {
                return Err(GraphBuildError::new(format!(
                    "The task id '{}' is assigned to both tasks '{}' and '{}'",
                    id, known_reference, reference
                )));
            }
        }
        self.task_ids_by_reference
            .insert(reference.to_string(), id.clone());
        self.task_references_by_id
            .insert(id.clone(), reference.to_string());
        Ok(id)
    }

    /// Gets the next task to be executed in the workflow.
    fn get_next_task(
        task_list: &[(String, TaskDefinition)],
        task_name: Option<&str>,
        transition: Option<String>,
    ) -> Result<TransitionInfo, GraphBuildError> {
        if task_list.is_empty() {
            return Ok(TransitionInfo {
                name: FLOW_EXIT.to_string(),
                index: -1,
                task: None,
                label: None,
            });
        }
        let current_index = task_name.and_then(|name| {
            task_list
                .iter()
                .position(|(entry_name, _)| entry_name == name)
        });
        let current_task = current_index.map(|i| &task_list[i].1);
        let then_directive = current_task
            .and_then(|t| t.common_fields().then.clone())
            .unwrap_or_default();
        let transition = match transition {
            Some(t) if !t.is_empty() => t,
            _ => then_directive,
        };
        if transition == FLOW_END || transition == FLOW_EXIT {
            return Ok(TransitionInfo {
                name: transition,
                index: -1,
                task: None,
                label: None,
            });
        }
        let index = if !transition.is_empty() && transition != FLOW_CONTINUE {
            match task_list
                .iter()
                .position(|(entry_name, _)| entry_name == &transition)
            {
                Some(i) => i,
                None => {
                    return Err(GraphBuildError::new(format!(
                        "Unable to find task to transition to '{}' from '{}'",
                        transition,
                        task_name.unwrap_or("")
                    )))
                }
            }
        } else if let Some(i) = current_index {
            let next = i + 1;
            if next >= task_list.len() {
                return Ok(TransitionInfo {
                    name: FLOW_EXIT.to_string(),
                    index: -1,
                    task: None,
                    label: None,
                });
            }
            next
        } else {
            0
        };
        let (name, task) = &task_list[index];
        Ok(TransitionInfo {
            index: index as isize,
            name: name.clone(),
            task: Some(task.clone()),
            label: None,
        })
    }

    /// Builds the provided transition from the source anchor node.
    fn build_transition(
        &mut self,
        anchor_id: &str,
        transition: &TransitionInfo,
        ctx: &TaskCtx,
    ) -> Result<(), GraphBuildError> {
        if transition.index != -1 {
            let task_reference = append_pointer_segment(
                &append_pointer_index(&ctx.task_list_reference, transition.index as usize),
                &transition.name,
            );
            let task = transition
                .task
                .as_ref()
                .expect("transition with an index always carries a task");
            let default_id = append_pointer_segment(&ctx.task_list_id, &transition.name);
            let task_id = self.resolve_task_id(
                ctx.graph,
                task,
                &transition.name,
                &task_reference,
                &default_id,
            )?;
            let inner_ctx = TaskCtx {
                graph: ctx.graph,
                task_list_reference: ctx.task_list_reference.clone(),
                task_list_id: ctx.task_list_id.clone(),
                task_list: ctx.task_list.clone(),
                task_name: Some(transition.name.clone()),
                task_reference,
                task_id,
            };
            let target_id = self.build_task_node(&inner_ctx)?;
            let target_anchor = self.entry_anchor(&target_id);
            let label = transition.label.clone().unwrap_or_default();
            self.build_edge(ctx.graph, anchor_id, &target_anchor, &label);
        } else if transition.name == FLOW_EXIT {
            let exit_id = {
                let exit = self.graphs[ctx.graph].exit_node;
                self.nodes[exit].id.clone()
            };
            let label = transition.label.clone().unwrap_or_default();
            self.build_edge(ctx.graph, anchor_id, &exit_id, &label);
        } else if transition.name == FLOW_END {
            let end_id = self.end_node_id(ctx.graph)?;
            let label = transition.label.clone().unwrap_or_default();
            self.build_edge(ctx.graph, anchor_id, &end_id, &label);
        } else {
            return Err(GraphBuildError::new("Invalid transition"));
        }
        Ok(())
    }

    /// Builds all the possible transitions from the provided source node.
    /// The source is either a plain node id or a graph's exit anchor — the
    /// caller passes the anchor to use.
    fn build_transitions(
        &mut self,
        source_anchor: &str,
        ctx: &TaskCtx,
    ) -> Result<(), GraphBuildError> {
        let mut transitions: Vec<TransitionInfo> = Vec::new();
        let mut next = Self::get_next_task(&ctx.task_list, ctx.task_name.as_deref(), None)?;
        // Skip-edge chain: while the next task is conditional (`if`), also
        // transition past it.
        loop {
            let has_if = next
                .task
                .as_ref()
                .and_then(|t| t.common_fields().if_.clone());
            transitions.push(next);
            let last = transitions.last_mut().expect("just pushed");
            match has_if {
                Some(if_expr) => {
                    last.label = Some(if_expr);
                    next = Self::get_next_task(
                        &ctx.task_list,
                        Some(&last.name.clone()),
                        Some(FLOW_CONTINUE.to_string()),
                    )?;
                }
                None => break,
            }
        }
        // Deduplicate transitions by (index, name)
        let mut seen: Vec<(isize, String)> = Vec::new();
        let unique: Vec<TransitionInfo> = transitions
            .into_iter()
            .filter(|t| {
                let key = (t.index, t.name.clone());
                if seen.contains(&key) {
                    false
                } else {
                    seen.push(key);
                    true
                }
            })
            .collect();
        for transition in &unique {
            self.build_transition(source_anchor, transition, ctx)?;
        }
        Ok(())
    }

    /// Builds a graph representation of a task (dedups by node id within the
    /// current graph).
    fn build_task_node(&mut self, ctx: &TaskCtx) -> Result<String, GraphBuildError> {
        // Existing node (or subgraph) with the same id in the current graph
        for child in &self.graphs[ctx.graph].children {
            let id = match child {
                Child::Node(idx) => &self.nodes[*idx].id,
                Child::Graph(idx) => &self.graphs[*idx].id,
            };
            if id == &ctx.task_id {
                return Ok(ctx.task_id.clone());
            }
        }
        let task = ctx
            .task_list
            .iter()
            .find(|(name, _)| Some(name.as_str()) == ctx.task_name.as_deref())
            .map(|(_, task)| task.clone())
            .ok_or_else(|| {
                GraphBuildError::new(format!(
                    "Unabled to find the task '{}' in the current context",
                    ctx.task_name.as_deref().unwrap_or("")
                ))
            })?;
        match &task {
            TaskDefinition::Call(_) => {
                self.build_generic_task_node(&task, GraphNodeType::Call, ctx)
            }
            TaskDefinition::Try(_) => self.build_try_catch_task_node(&task, ctx),
            TaskDefinition::Emit(_) => {
                self.build_generic_task_node(&task, GraphNodeType::Emit, ctx)
            }
            TaskDefinition::For(_) => self.build_for_task_node(&task, ctx),
            TaskDefinition::Fork(_) => self.build_fork_task_node(&task, ctx),
            TaskDefinition::Listen(_) => {
                self.build_generic_task_node(&task, GraphNodeType::Listen, ctx)
            }
            TaskDefinition::Raise(_) => {
                self.build_generic_task_node(&task, GraphNodeType::Raise, ctx)
            }
            TaskDefinition::Run(_) => self.build_generic_task_node(&task, GraphNodeType::Run, ctx),
            TaskDefinition::Set(_) => self.build_generic_task_node(&task, GraphNodeType::Set, ctx),
            TaskDefinition::Switch(_) => self.build_switch_task_node(&task, ctx),
            TaskDefinition::Wait(_) => {
                self.build_generic_task_node(&task, GraphNodeType::Wait, ctx)
            }
            TaskDefinition::Do(_) => self.build_do_task_node(&task, ctx),
            TaskDefinition::Custom(_) => Err(GraphBuildError::new(format!(
                "Unable to defined task type of task named '{}'",
                ctx.task_name.as_deref().unwrap_or("")
            ))),
        }
    }

    /// Builds a plain graph node and its transitions.
    fn build_generic_task_node(
        &mut self,
        task: &TaskDefinition,
        node_type: GraphNodeType,
        ctx: &TaskCtx,
    ) -> Result<String, GraphBuildError> {
        let node_idx = self.add_node(
            ctx.task_id.clone(),
            ctx.task_name.clone(),
            node_type,
            ctx.graph,
            Some(task.clone()),
            Some(ctx.task_reference.clone()),
        );
        self.graphs[ctx.graph].children.push(Child::Node(node_idx));
        let node_id = self.nodes[node_idx].id.clone();
        self.build_transitions(&node_id, ctx)?;
        Ok(node_id)
    }

    /// Builds a subgraph for a `do` task.
    fn build_do_task_node(
        &mut self,
        task: &TaskDefinition,
        ctx: &TaskCtx,
    ) -> Result<String, GraphBuildError> {
        let do_tasks = match task {
            TaskDefinition::Do(do_task) => do_task.do_.entries.clone(),
            _ => unreachable!("build_do_task_node called with a non-do task"),
        };
        self.build_list_subgraph(task, GraphNodeType::Do, ctx, do_tasks, DO_REFERENCE, None)
    }

    /// Builds a subgraph for a `for` task.
    fn build_for_task_node(
        &mut self,
        task: &TaskDefinition,
        ctx: &TaskCtx,
    ) -> Result<String, GraphBuildError> {
        let do_tasks = match task {
            TaskDefinition::For(for_task) => for_task.do_.entries.clone(),
            _ => unreachable!("build_for_task_node called with a non-for task"),
        };
        self.build_list_subgraph(task, GraphNodeType::For, ctx, do_tasks, DO_REFERENCE, None)
    }

    /// Shared builder for composite tasks wrapping a single child task list
    /// (`do` and `for`).
    fn build_list_subgraph(
        &mut self,
        task: &TaskDefinition,
        node_type: GraphNodeType,
        ctx: &TaskCtx,
        task_list: Vec<(String, TaskDefinition)>,
        list_suffix: &str,
        label_suffix: Option<&str>,
    ) -> Result<String, GraphBuildError> {
        let label = match label_suffix {
            Some(suffix) => ctx.task_name.as_ref().map(|n| format!("{}{}", n, suffix)),
            None => ctx.task_name.clone(),
        };
        let subgraph = self.init_graph(
            node_type,
            &ctx.task_id,
            Some(task.clone()),
            label,
            Some(ctx.graph),
            Some(ctx.task_reference.clone()),
        );
        let entry_anchor = {
            let entry = self.graphs[subgraph].entry_node;
            self.nodes[entry].id.clone()
        };
        let inner_ctx = TaskCtx {
            graph: subgraph,
            task_list_reference: format!("{}{}", ctx.task_reference, list_suffix),
            task_list_id: format!("{}{}", ctx.task_id, list_suffix),
            task_list,
            task_name: None,
            task_reference: ctx.task_reference.clone(),
            task_id: ctx.task_id.clone(),
        };
        self.build_transitions(&entry_anchor, &inner_ctx)?;
        // Outgoing transitions of the subgraph itself (outer context)
        let exit_anchor = {
            let exit = self.graphs[subgraph].exit_node;
            self.nodes[exit].id.clone()
        };
        self.build_transitions(&exit_anchor, ctx)?;
        Ok(self.graphs[subgraph].id.clone())
    }

    /// Builds a subgraph for a `fork` task, fanning out one node per branch.
    fn build_fork_task_node(
        &mut self,
        task: &TaskDefinition,
        ctx: &TaskCtx,
    ) -> Result<String, GraphBuildError> {
        let branches = match task {
            TaskDefinition::Fork(fork_task) => fork_task.fork.branches.entries.clone(),
            _ => unreachable!("build_fork_task_node called with a non-fork task"),
        };
        let subgraph = self.init_graph(
            GraphNodeType::Fork,
            &ctx.task_id,
            Some(task.clone()),
            ctx.task_name.clone(),
            Some(ctx.graph),
            Some(ctx.task_reference.clone()),
        );
        for (i, (branch_name, branch_task)) in branches.iter().enumerate() {
            let branch_list_id = format!("{}{}", ctx.task_id, BRANCH_REFERENCE);
            let branch_list_reference = format!("{}{}", ctx.task_reference, BRANCH_REFERENCE);
            let branch_task_reference = append_pointer_segment(
                &append_pointer_index(&branch_list_reference, i),
                branch_name,
            );
            let branch_default_id = append_pointer_segment(&branch_list_id, branch_name);
            let branch_task_id = self.resolve_task_id(
                subgraph,
                branch_task,
                branch_name,
                &branch_task_reference,
                &branch_default_id,
            )?;
            let branch_ctx = TaskCtx {
                graph: subgraph,
                task_list_reference: branch_list_reference,
                task_list_id: branch_list_id,
                task_list: vec![(branch_name.clone(), branch_task.clone())],
                task_name: Some(branch_name.clone()),
                task_reference: branch_task_reference,
                task_id: branch_task_id,
            };
            let branch_node_id = self.build_task_node(&branch_ctx)?;
            let branch_entry = self.entry_anchor(&branch_node_id);
            let branch_exit = self.exit_anchor(&branch_node_id);
            let subgraph_entry = {
                let entry = self.graphs[subgraph].entry_node;
                self.nodes[entry].id.clone()
            };
            let subgraph_exit = {
                let exit = self.graphs[subgraph].exit_node;
                self.nodes[exit].id.clone()
            };
            self.build_edge(subgraph, &subgraph_entry, &branch_entry, "");
            self.build_edge(subgraph, &branch_exit, &subgraph_exit, "");
        }
        let exit_anchor = {
            let exit = self.graphs[subgraph].exit_node;
            self.nodes[exit].id.clone()
        };
        self.build_transitions(&exit_anchor, ctx)?;
        Ok(self.graphs[subgraph].id.clone())
    }

    /// Builds a node for a `switch` task plus one labelled edge per case.
    fn build_switch_task_node(
        &mut self,
        task: &TaskDefinition,
        ctx: &TaskCtx,
    ) -> Result<String, GraphBuildError> {
        let cases = match task {
            TaskDefinition::Switch(switch_task) => switch_task.switch.entries.clone(),
            _ => unreachable!("build_switch_task_node called with a non-switch task"),
        };
        let node_id = self.build_generic_task_node(task, GraphNodeType::Switch, ctx)?;
        let mut has_default_case = false;
        for (case_name, switch_case) in &cases {
            if switch_case.when.is_none() {
                has_default_case = true;
            }
            let mut transition = Self::get_next_task(
                &ctx.task_list,
                ctx.task_name.as_deref(),
                switch_case.then.clone(),
            )?;
            transition.label = Some(case_name.clone());
            self.build_transition(&node_id, &transition, ctx)?;
        }
        if !has_default_case {
            self.build_transitions(&node_id, ctx)?;
        }
        Ok(node_id)
    }

    /// Builds the container subgraph of a `try` task with its try subgraph
    /// and either a catch node or a catch subgraph.
    fn build_try_catch_task_node(
        &mut self,
        task: &TaskDefinition,
        ctx: &TaskCtx,
    ) -> Result<String, GraphBuildError> {
        let (try_tasks, catch_tasks) = match task {
            TaskDefinition::Try(try_task) => {
                (try_task.try_.entries.clone(), try_task.catch.do_.clone())
            }
            _ => unreachable!("build_try_catch_task_node called with a non-try task"),
        };
        let container = self.init_graph(
            GraphNodeType::TryCatch,
            &ctx.task_id,
            Some(task.clone()),
            ctx.task_name.clone(),
            Some(ctx.graph),
            Some(ctx.task_reference.clone()),
        );
        let try_subgraph = self.init_graph(
            GraphNodeType::Try,
            &format!("{}{}", ctx.task_id, TRY_REFERENCE),
            Some(task.clone()),
            ctx.task_name.as_ref().map(|n| format!("{} (try)", n)),
            Some(container),
            None,
        );
        let container_entry = {
            let entry = self.graphs[container].entry_node;
            self.nodes[entry].id.clone()
        };
        let try_entry = {
            let entry = self.graphs[try_subgraph].entry_node;
            self.nodes[entry].id.clone()
        };
        self.build_edge(container, &container_entry, &try_entry, "");

        let inner_ctx = TaskCtx {
            graph: try_subgraph,
            task_list_reference: format!("{}{}", ctx.task_reference, TRY_REFERENCE),
            task_list_id: format!("{}{}", ctx.task_id, TRY_REFERENCE),
            task_list: try_tasks,
            task_name: None,
            task_reference: ctx.task_reference.clone(),
            task_id: ctx.task_id.clone(),
        };
        self.build_transitions(&try_entry, &inner_ctx)?;

        let try_exit = {
            let exit = self.graphs[try_subgraph].exit_node;
            self.nodes[exit].id.clone()
        };
        let container_exit = {
            let exit = self.graphs[container].exit_node;
            self.nodes[exit].id.clone()
        };

        match catch_tasks {
            None => {
                let catch_node = self.add_node(
                    format!("{}{}", ctx.task_id, CATCH_REFERENCE),
                    ctx.task_name.as_ref().map(|n| format!("{} (catch)", n)),
                    GraphNodeType::Catch,
                    container,
                    Some(task.clone()),
                    None,
                );
                self.graphs[container]
                    .children
                    .push(Child::Node(catch_node));
                let catch_id = self.nodes[catch_node].id.clone();
                self.build_edge(container, &try_exit, &catch_id, "");
                self.build_edge(container, &catch_id, &container_exit, "");
            }
            Some(catch_list) => {
                let catch_subgraph = self.init_graph(
                    GraphNodeType::Catch,
                    &format!("{}{}{}", ctx.task_id, CATCH_REFERENCE, DO_REFERENCE),
                    Some(task.clone()),
                    ctx.task_name.as_ref().map(|n| format!("{} (catch)", n)),
                    Some(container),
                    None,
                );
                let catch_entry = {
                    let entry = self.graphs[catch_subgraph].entry_node;
                    self.nodes[entry].id.clone()
                };
                self.build_edge(container, &try_exit, &catch_entry, "");
                let catch_ctx = TaskCtx {
                    graph: catch_subgraph,
                    task_list_reference: format!(
                        "{}{}{}",
                        ctx.task_reference, CATCH_REFERENCE, DO_REFERENCE
                    ),
                    task_list_id: format!("{}{}{}", ctx.task_id, CATCH_REFERENCE, DO_REFERENCE),
                    task_list: catch_list.entries.clone(),
                    task_name: None,
                    task_reference: ctx.task_reference.clone(),
                    task_id: ctx.task_id.clone(),
                };
                self.build_transitions(&catch_entry, &catch_ctx)?;
                let catch_exit = {
                    let exit = self.graphs[catch_subgraph].exit_node;
                    self.nodes[exit].id.clone()
                };
                self.build_edge(container, &catch_exit, &container_exit, "");
            }
        }

        let exit_anchor = {
            let exit = self.graphs[container].exit_node;
            self.nodes[exit].id.clone()
        };
        self.build_transitions(&exit_anchor, ctx)?;
        Ok(self.graphs[container].id.clone())
    }

    // -----------------------------------------------------------------------
    // Assembly
    // -----------------------------------------------------------------------

    fn assemble_node(&self, node_idx: usize) -> GraphNode {
        let rec = &self.nodes[node_idx];
        GraphNode {
            id: rec.id.clone(),
            label: rec.label.clone(),
            node_type: rec.node_type,
            parent_id: Some(self.graphs[rec.graph].id.clone()),
            task: rec.task.clone(),
            task_reference: rec.task_reference.clone(),
        }
    }

    fn assemble_graph(&self, graph_idx: usize) -> Graph {
        let rec = &self.graphs[graph_idx];
        let nodes: Vec<GraphItem> = rec
            .children
            .iter()
            .map(|child| match child {
                Child::Node(idx) => GraphItem::Node(Box::new(self.assemble_node(*idx))),
                Child::Graph(idx) => GraphItem::Graph(Box::new(self.assemble_graph(*idx))),
            })
            .collect();
        let edges: Vec<GraphEdge> = rec
            .edge_idxs
            .iter()
            .map(|idx| {
                let e = &self.edges[*idx];
                GraphEdge {
                    id: e.id.clone(),
                    label: e.label.clone(),
                    source_id: e.source_id.clone(),
                    target_id: e.target_id.clone(),
                }
            })
            .collect();
        Graph {
            id: rec.id.clone(),
            label: rec.label.clone(),
            node_type: rec.node_type,
            parent_id: rec.parent.map(|p| self.graphs[p].id.clone()),
            task: rec.task.clone(),
            task_reference: rec.task_reference.clone(),
            nodes,
            edges,
            entry_node: Some(self.assemble_node(rec.entry_node)),
            exit_node: Some(self.assemble_node(rec.exit_node)),
        }
    }

    fn assert_unique_node_ids(&self) -> Result<(), GraphBuildError> {
        fn visit<'a>(
            state: &'a BuildState,
            graph_idx: usize,
            known: &mut Vec<&'a str>,
        ) -> Result<(), GraphBuildError> {
            let id: &'a str = &state.graphs[graph_idx].id;
            if known.contains(&id) {
                return Err(GraphBuildError::new(format!(
                    "Duplicate node id '{}' produced with the provided task id factory",
                    id
                )));
            }
            known.push(id);
            for child in &state.graphs[graph_idx].children {
                match child {
                    Child::Node(idx) => {
                        let node_id: &'a str = &state.nodes[*idx].id;
                        if known.contains(&node_id) {
                            return Err(GraphBuildError::new(format!(
                                "Duplicate node id '{}' produced with the provided task id factory",
                                node_id
                            )));
                        }
                        known.push(node_id);
                    }
                    Child::Graph(idx) => visit(state, *idx, known)?,
                }
            }
            Ok(())
        }
        let mut known: Vec<&str> = Vec::new();
        visit(self, 0, &mut known)
    }
}

/// Constructs a graph representation based on the given workflow.
pub fn build_graph(
    workflow: &WorkflowDefinition,
    options: Option<GraphBuildOptions>,
) -> Result<Graph, GraphBuildError> {
    let mut state = BuildState::new(options);
    let root = state.init_graph(GraphNodeType::Root, ROOT_ID, None, None, None, None);
    let entry_anchor = {
        let entry = state.graphs[root].entry_node;
        state.nodes[entry].id.clone()
    };
    let ctx = TaskCtx {
        graph: root,
        task_list_reference: DO_REFERENCE.to_string(),
        task_list_id: DO_REFERENCE.to_string(),
        task_list: workflow.do_.entries.clone(),
        task_name: None,
        task_reference: DO_REFERENCE.to_string(),
        task_id: DO_REFERENCE.to_string(),
    };
    state.build_transitions(&entry_anchor, &ctx)?;
    if state.options.as_ref().is_some_and(|o| o.task_id.is_some()) {
        state.assert_unique_node_ids()?;
    }
    Ok(state.assemble_graph(root))
}

/// Constructs a flattened graph representation based on the given workflow.
pub fn build_flat_graph(
    workflow: &WorkflowDefinition,
    remove_ports: bool,
    options: Option<GraphBuildOptions>,
) -> Result<FlatGraph, GraphBuildError> {
    let graph = build_graph(workflow, options)?;
    Ok(flatten_graph(&graph, remove_ports))
}

// ---------------------------------------------------------------------------
// Flattening / remapping
// ---------------------------------------------------------------------------

/// Flattens the edges of the provided graph: all edges declared in the graph
/// and its subgraphs.
pub fn flatten_edges(graph: &Graph) -> Vec<GraphEdge> {
    let mut edges = graph.edges.clone();
    for item in &graph.nodes {
        if let GraphItem::Graph(subgraph) = item {
            edges.extend(flatten_edges(subgraph.as_ref()));
        }
    }
    edges
}

/// Flattens the nodes of the provided graph item: the item itself and all
/// nested nodes, with `parent_id` set on every entry.
pub fn flatten_nodes(item: &GraphItem) -> Vec<GraphNode> {
    match item {
        GraphItem::Node(node) => vec![node.as_ref().clone()],
        GraphItem::Graph(graph) => {
            let mut nodes = vec![GraphNode {
                id: graph.id.clone(),
                label: graph.label.clone(),
                node_type: graph.node_type,
                parent_id: graph.parent_id.clone(),
                task: graph.task.clone(),
                task_reference: graph.task_reference.clone(),
            }];
            for child in &graph.nodes {
                nodes.extend(flatten_nodes(child));
            }
            nodes
        }
    }
}

/// Flattens the provided graph into a single node and edge collection.
/// When `remove_ports` is true, port nodes are dropped and edges passing
/// through them are collapsed via [`remap_edges`].
pub fn flatten_graph(graph: &Graph, remove_ports: bool) -> FlatGraph {
    let edges = flatten_edges(graph);
    let nodes: Vec<GraphNode> = graph.nodes.iter().flat_map(flatten_nodes).collect();
    let flat = FlatGraph {
        id: graph.id.clone(),
        label: graph.label.clone(),
        node_type: graph.node_type,
        task: graph.task.clone(),
        task_reference: graph.task_reference.clone(),
        nodes,
        edges,
        entry_node: graph.entry_node.clone(),
        exit_node: graph.exit_node.clone(),
    };
    if !remove_ports {
        return flat;
    }
    FlatGraph {
        edges: remap_edges(&flat.edges),
        nodes: flat
            .nodes
            .into_iter()
            .filter(|node| {
                node.node_type != GraphNodeType::Entry && node.node_type != GraphNodeType::Exit
            })
            .collect(),
        ..flat
    }
}

fn is_inner_port(id: &str) -> bool {
    id.starts_with(PORT_PREFIX) && (id.ends_with(ENTRY_SUFFIX) || id.ends_with(EXIT_SUFFIX))
}

fn append_label(current: &str, next: &str) -> String {
    if !current.is_empty() && !next.is_empty() {
        format!("{} / {}", current, next)
    } else if !current.is_empty() {
        current.to_string()
    } else {
        next.to_string()
    }
}

/// Remaps edges by collapsing routes leading through entry/exit port nodes
/// into direct source-to-target edges, concatenating labels with ' / '.
pub fn remap_edges(edges: &[GraphEdge]) -> Vec<GraphEdge> {
    let mut outgoing: HashMap<&str, Vec<&GraphEdge>> = HashMap::new();
    for edge in edges {
        outgoing.entry(&edge.source_id).or_default().push(edge);
    }
    let mut remapped: Vec<GraphEdge> = Vec::new();

    fn add_edge(remapped: &mut Vec<GraphEdge>, source_id: &str, target_id: &str, label: &str) {
        if let Some(existing) = remapped
            .iter_mut()
            .find(|e| e.source_id == source_id && e.target_id == target_id)
        {
            if !label.is_empty() && !existing.label.contains(label) {
                existing.label = append_label(&existing.label.clone(), label);
            }
            return;
        }
        remapped.push(GraphEdge {
            id: format!("{}-{}", source_id, target_id),
            label: label.to_string(),
            source_id: source_id.to_string(),
            target_id: target_id.to_string(),
        });
    }

    fn follow<'a>(
        outgoing: &HashMap<&'a str, Vec<&'a GraphEdge>>,
        remapped: &mut Vec<GraphEdge>,
        source_id: &str,
        edge: &'a GraphEdge,
        label: &str,
        visited: &mut Vec<&'a str>,
    ) {
        if visited.contains(&edge.id.as_str()) {
            return;
        }
        visited.push(&edge.id);
        let next_label = append_label(label, &edge.label);
        if !is_inner_port(&edge.target_id) {
            add_edge(remapped, source_id, &edge.target_id, &next_label);
            return;
        }
        let nexts: Vec<&GraphEdge> = outgoing
            .get(edge.target_id.as_str())
            .cloned()
            .unwrap_or_default();
        for next in nexts {
            follow(outgoing, remapped, source_id, next, &next_label, visited);
        }
    }

    for edge in edges.iter().filter(|e| !is_inner_port(&e.source_id)) {
        let mut visited: Vec<&str> = Vec::new();
        follow(
            &outgoing,
            &mut remapped,
            &edge.source_id,
            edge,
            "",
            &mut visited,
        );
    }
    remapped
}

// ---------------------------------------------------------------------------
// Lookups
// ---------------------------------------------------------------------------

/// Collects all nodes of a hierarchical graph (the root itself plus all
/// descendants).
fn graph_nodes(graph: &Graph) -> Vec<GraphNode> {
    let mut nodes = vec![GraphNode {
        id: graph.id.clone(),
        label: graph.label.clone(),
        node_type: graph.node_type,
        parent_id: graph.parent_id.clone(),
        task: graph.task.clone(),
        task_reference: graph.task_reference.clone(),
    }];
    for item in &graph.nodes {
        match item {
            GraphItem::Node(node) => nodes.push(node.as_ref().clone()),
            GraphItem::Graph(subgraph) => nodes.extend(graph_nodes(subgraph.as_ref())),
        }
    }
    nodes
}

/// Collects all nodes of a flat graph (the root itself plus the flat node
/// collection).
fn flat_graph_nodes(graph: &FlatGraph) -> Vec<GraphNode> {
    let mut nodes = vec![GraphNode {
        id: graph.id.clone(),
        label: graph.label.clone(),
        node_type: graph.node_type,
        parent_id: None,
        task: graph.task.clone(),
        task_reference: graph.task_reference.clone(),
    }];
    nodes.extend(graph.nodes.iter().cloned());
    nodes
}

/// Graph types that support node lookups.
pub trait GraphNodes {
    /// Returns all nodes of the graph, including the graph itself.
    fn all_nodes(&self) -> Vec<GraphNode>;
}

impl GraphNodes for Graph {
    fn all_nodes(&self) -> Vec<GraphNode> {
        graph_nodes(self)
    }
}

impl GraphNodes for FlatGraph {
    fn all_nodes(&self) -> Vec<GraphNode> {
        flat_graph_nodes(self)
    }
}

/// Gets the node whose task reference exactly matches the supplied indexed
/// RFC 6901 JSON Pointer.
pub fn get_node_by_task_reference<G: GraphNodes>(
    graph: &G,
    task_reference: &str,
) -> Option<GraphNode> {
    graph
        .all_nodes()
        .into_iter()
        .find(|node| node.task_reference.as_deref() == Some(task_reference))
}

/// Gets the deepest task node whose task reference contains the supplied
/// workflow pointer. Pointers above task granularity (e.g. a task item at
/// `/do/0` or a task list at `/do`) have no owning task node and resolve to
/// `None`.
pub fn get_node_at_pointer<G: GraphNodes>(graph: &G, pointer: &str) -> Option<GraphNode> {
    graph
        .all_nodes()
        .into_iter()
        .filter(|node| match node.task_reference.as_deref() {
            Some(reference) => {
                pointer == reference || pointer.starts_with(&format!("{}/", reference))
            }
            None => false,
        })
        .max_by_key(|node| node.task_reference.as_ref().map(|r| r.len()).unwrap_or(0))
}
