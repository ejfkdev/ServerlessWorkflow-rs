//! Example: convert a workflow definition into a graph and a Mermaid diagram.
//!
//! Run with: cargo run -p swf-core --example graph_workflow

use swf_core::graph::{build_graph, convert_to_mermaid_code, flatten_graph, GraphItem};
use swf_core::models::workflow::WorkflowDefinition;

fn main() {
    let yaml = r#"
document:
  dsl: '1.0.3'
  namespace: example
  name: graph-demo
  version: '0.1.0'
do:
  - validateOrder:
      set:
        status: validated
  - processPayment:
      fork:
        branches:
          - chargeCard:
              set:
                charged: true
          - reserveStock:
              set:
                reserved: true
  - notify:
      set:
        done: true
"#;

    let workflow: WorkflowDefinition = serde_yaml::from_str(yaml).expect("valid workflow YAML");

    // 1. Hierarchical graph
    let graph = build_graph(&workflow, None).expect("graph builds");
    println!(
        "root graph: {} nodes, {} edges",
        graph.nodes.len(),
        graph.edges.len()
    );
    for item in &graph.nodes {
        match item {
            GraphItem::Node(node) => println!("  node: {} ({:?})", node.id, node.node_type),
            GraphItem::Graph(subgraph) => println!(
                "  subgraph: {} ({:?}) with {} inner nodes",
                subgraph.id,
                subgraph.node_type,
                subgraph.nodes.len()
            ),
        }
    }

    // 2. Flattened graph (port nodes removed, edges remapped)
    let flat = flatten_graph(&graph, true);
    println!(
        "\nflat graph: {} nodes, {} edges",
        flat.nodes.len(),
        flat.edges.len()
    );
    for edge in &flat.edges {
        println!("  edge: {} -> {}", edge.source_id, edge.target_id);
    }

    // 3. Mermaid flowchart
    println!("\nMermaid diagram:\n{}", convert_to_mermaid_code(&workflow));
}
