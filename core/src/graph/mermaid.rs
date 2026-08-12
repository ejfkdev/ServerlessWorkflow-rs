//! Mermaid flowchart converter for workflow definitions.
//!
//! Ported from the TypeScript SDK's `mermaid-converter.ts`. Nodes are
//! rendered under renderer-local aliases (`n0`, `n1`, ...) rather than their
//! graph ids, so the output stays valid whatever characters task names
//! contain.

use super::{build_flat_graph, FlatGraph, GraphEdge, GraphNode, GraphNodeType};
use crate::models::workflow::WorkflowDefinition;
use std::collections::HashMap;

/// Adds indentation to each line of the provided code
fn indent(code: &str) -> String {
    code.split('\n')
        .map(|line| format!("    {}", line))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Escapes Mermaid-significant characters in a displayed label
fn escape_label(label: &str) -> String {
    label.replace('"', "#quot;")
}

struct AliasResolver {
    aliases: HashMap<String, String>,
}

impl AliasResolver {
    /// Builds a resolver mapping node ids to renderer-local aliases (`n0`,
    /// `n1`, ...). Aliases are assigned in node declaration order, making
    /// them deterministic for a given graph.
    fn new(root: &FlatGraph) -> Self {
        let mut resolver = Self {
            aliases: HashMap::new(),
        };
        for node in &root.nodes {
            resolver.alias(&node.id);
        }
        resolver
    }

    fn alias(&mut self, id: &str) -> String {
        if let Some(existing) = self.aliases.get(id) {
            return existing.clone();
        }
        let value = format!("n{}", self.aliases.len());
        self.aliases.insert(id.to_string(), value.clone());
        value
    }
}

/// Converts a graph to Mermaid code
fn convert_graph_to_code(
    root: &FlatGraph,
    aliases: &mut AliasResolver,
    subgraph_node: Option<&GraphNode>,
) -> String {
    let nodes: Vec<&GraphNode> = match subgraph_node {
        None => root.nodes.iter().collect(),
        Some(parent) => root
            .nodes
            .iter()
            .filter(|n| n.parent_id.as_deref() == Some(parent.id.as_str()))
            .collect(),
    };
    let edges: Vec<&GraphEdge> = match subgraph_node {
        None => root.edges.iter().collect(),
        Some(_) => Vec::new(),
    };
    let header = match subgraph_node {
        None => "flowchart TD".to_string(),
        Some(node) => {
            let label = node
                .label
                .clone()
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| node.id.clone());
            format!(
                "subgraph {} [\"{}\"]",
                aliases.alias(&node.id),
                escape_label(&label)
            )
        }
    };
    let node_code = nodes
        .iter()
        .map(|node| convert_node_to_code(root, aliases, node))
        .collect::<Vec<_>>()
        .join("\n");
    let edge_code = edges
        .iter()
        .map(|edge| convert_edge_to_code(edge, aliases))
        .collect::<Vec<_>>()
        .join("\n");
    let mut code = format!(
        "{}\n{}\n{}\n",
        header,
        indent(&node_code),
        indent(&edge_code)
    );
    if subgraph_node.is_some() {
        code.push_str("end");
    }
    code
}

/// Converts a node to Mermaid code
fn convert_node_to_code(root: &FlatGraph, aliases: &mut AliasResolver, node: &GraphNode) -> String {
    let has_children = root
        .nodes
        .iter()
        .any(|n| n.parent_id.as_deref() == Some(node.id.as_str()));
    if has_children {
        return convert_graph_to_code(root, aliases, Some(node));
    }
    let mut code = aliases.alias(&node.id);
    match node.node_type {
        // Entry/Exit shouldn't exist in a simplified graph
        GraphNodeType::Entry | GraphNodeType::Exit => {
            code.push_str("[ ]:::hidden");
        }
        GraphNodeType::Start => {
            code.push_str("(( ))");
        }
        GraphNodeType::End => {
            code.push_str("((( )))");
        }
        _ => {
            let label = node
                .label
                .clone()
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| " ".to_string());
            code.push_str(&format!("[\"{}\"]", escape_label(&label)));
        }
    }
    code
}

/// Converts an edge to Mermaid code
fn convert_edge_to_code(edge: &GraphEdge, aliases: &mut AliasResolver) -> String {
    let ignore_end_arrow = edge.target_id.starts_with("port-")
        && (edge.target_id.ends_with("-entry-node") || edge.target_id.ends_with("-exit-node"));
    let source = aliases.alias(&edge.source_id);
    let target = aliases.alias(&edge.target_id);
    let arrow = if ignore_end_arrow { "-" } else { ">" };
    if edge.label.is_empty() {
        format!("{} --{} {}", source, arrow, target)
    } else {
        format!(
            "{} --\"{}\"--{} {}",
            source,
            escape_label(&edge.label),
            arrow,
            target
        )
    }
}

/// Converts the provided workflow to Mermaid code.
///
/// Nodes are rendered under renderer-local aliases (`n0`, `n1`, ...) rather
/// than their graph ids, so the output stays valid whatever characters task
/// names contain.
pub fn convert_to_mermaid_code(workflow: &WorkflowDefinition) -> String {
    let graph = build_flat_graph(workflow, true, None)
        .expect("mermaid conversion should build a valid graph");
    let mut aliases = AliasResolver::new(&graph);
    // should be "classDef hidden display: none;" but it can induce a
    // Mermaid bug - https://github.com/mermaid-js/mermaid/issues/6452
    format!(
        "{}\n\nclassDef hidden width: 1px, height: 1px;",
        convert_graph_to_code(&graph, &mut aliases, None)
    )
}

/// Represents a Mermaid diagram generator for a given workflow.
pub struct MermaidDiagram<'a> {
    workflow: &'a WorkflowDefinition,
}

impl<'a> MermaidDiagram<'a> {
    pub fn new(workflow: &'a WorkflowDefinition) -> Self {
        Self { workflow }
    }

    /// Generates the Mermaid code representation of the workflow.
    pub fn source_code(&self) -> String {
        convert_to_mermaid_code(self.workflow)
    }
}
