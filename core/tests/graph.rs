//! Graph builder tests — ported from sdk-typescript tests/graph/*.spec.ts

use swf_core::graph::{
    build_flat_graph, build_graph, flatten_edges, flatten_graph, flatten_nodes,
    get_node_at_pointer, get_node_by_task_reference, remap_edges, Graph, GraphBuildOptions,
    GraphItem, GraphNodeType, TaskIdFactoryContext,
};
use swf_core::models::workflow::WorkflowDefinition;

fn parse(yaml: &str) -> WorkflowDefinition {
    serde_yaml::from_str(yaml).expect("test workflow YAML should parse")
}

fn find_node<'a>(graph: &'a Graph, id: &str) -> Option<&'a GraphItem> {
    graph.nodes.iter().find(|item| match item {
        GraphItem::Node(node) => node.id == id,
        GraphItem::Graph(g) => g.id == id,
    })
}

fn as_graph(item: &GraphItem) -> &Graph {
    match item {
        GraphItem::Graph(g) => g,
        GraphItem::Node(_) => panic!("expected a subgraph, found a plain node"),
    }
}

fn node_type(item: &GraphItem) -> GraphNodeType {
    match item {
        GraphItem::Node(node) => node.node_type,
        GraphItem::Graph(g) => g.node_type,
    }
}

fn node_label(item: &GraphItem) -> Option<&str> {
    match item {
        GraphItem::Node(node) => node.label.as_deref(),
        GraphItem::Graph(g) => g.label.as_deref(),
    }
}

fn has_edge(graph: &Graph, source: &str, target: &str) -> bool {
    graph
        .edges
        .iter()
        .any(|e| e.source_id == source && e.target_id == target)
}

fn edge_label(graph: &Graph, source: &str, target: &str) -> Option<String> {
    graph
        .edges
        .iter()
        .find(|e| e.source_id == source && e.target_id == target)
        .map(|e| e.label.clone())
}

const SET_WORKFLOW: &str = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: set
  version: '0.1.0'
do:
  - initialize:
      set:
        foo: bar
"#;

#[test]
fn test_graph_set_task_build_graph_function() {
    let workflow = parse(SET_WORKFLOW);
    let graph = build_graph(&workflow, None).unwrap();

    let initialize = find_node(&graph, "/do/initialize").expect("initialize node");
    assert_eq!(node_type(initialize), GraphNodeType::Set);
    assert_eq!(node_label(initialize), Some("initialize"));

    assert!(has_edge(&graph, "root-entry-node", "/do/initialize"));
    assert!(has_edge(&graph, "/do/initialize", "root-exit-node"));

    assert_eq!(graph.nodes.len(), 3); // start --> initialize --> end
    assert_eq!(graph.edges.len(), 2);
}

#[test]
fn test_graph_set_task_from_programmatic_workflow() {
    // TS 'using the instance method' variant — same workflow, built
    // programmatically instead of from YAML
    let mut workflow: WorkflowDefinition = serde_yaml::from_str(SET_WORKFLOW).unwrap();
    workflow.document.name = "set".to_string();
    let graph = build_graph(&workflow, None).unwrap();

    assert!(find_node(&graph, "/do/initialize").is_some());
    assert!(has_edge(&graph, "root-entry-node", "/do/initialize"));
    assert!(has_edge(&graph, "/do/initialize", "root-exit-node"));
    assert_eq!(graph.nodes.len(), 3);
    assert_eq!(graph.edges.len(), 2);
}

#[test]
fn test_graph_set_task_from_plain_object() {
    // TS 'using the static method' variant — workflow built via JSON value
    let json = serde_json::json!({
        "document": {
            "dsl": "1.0.3",
            "name": "set",
            "version": "1.0.0",
            "namespace": "test"
        },
        "do": [
            {"initialize": {"set": {"foo": "bar"}}}
        ]
    });
    let workflow: WorkflowDefinition = serde_json::from_value(json).unwrap();
    let graph = build_graph(&workflow, None).unwrap();

    let initialize = find_node(&graph, "/do/initialize").expect("initialize node");
    assert_eq!(node_type(initialize), GraphNodeType::Set);
    assert!(has_edge(&graph, "root-entry-node", "/do/initialize"));
    assert!(has_edge(&graph, "/do/initialize", "root-exit-node"));
    assert_eq!(graph.nodes.len(), 3);
    assert_eq!(graph.edges.len(), 2);
}

#[test]
fn test_graph_multiple_set_tasks() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: set
  version: '0.1.0'
do:
  - step1:
      set:
        foo: bar
  - step2:
      set:
        foo2: bar
  - step3:
      set:
        foo3: bar
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();

    for step in ["/do/step1", "/do/step2", "/do/step3"] {
        let item = find_node(&graph, step).expect("step node");
        assert_eq!(node_type(item), GraphNodeType::Set);
    }

    assert!(has_edge(&graph, "root-entry-node", "/do/step1"));
    assert!(has_edge(&graph, "/do/step1", "/do/step2"));
    assert!(has_edge(&graph, "/do/step2", "/do/step3"));
    assert!(has_edge(&graph, "/do/step3", "root-exit-node"));

    assert_eq!(graph.nodes.len(), 5); // start --> step1 --> step2 --> step3 --> end
    assert_eq!(graph.edges.len(), 4);
}

#[test]
fn test_graph_if_clause_produces_alternative_edge() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: set
  version: '0.1.0'
do:
  - initialize:
      if: ${ input.data == true }
      set:
        foo: bar
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();

    let initialize = find_node(&graph, "/do/initialize").expect("initialize node");
    assert_eq!(node_type(initialize), GraphNodeType::Set);

    // Conditional edge: start -- (if expression) --> initialize
    assert_eq!(
        edge_label(&graph, "root-entry-node", "/do/initialize"),
        Some("${ input.data == true }".to_string())
    );
    // Bypass edge: start -> end (taken when the condition is false)
    assert!(has_edge(&graph, "root-entry-node", "root-exit-node"));
    // Completion edge: initialize -> end
    assert!(has_edge(&graph, "/do/initialize", "root-exit-node"));

    assert_eq!(graph.nodes.len(), 3); // start --> initialize --> end
    assert_eq!(graph.edges.len(), 3); //       ----------------->
}

#[test]
fn test_graph_for_task_produces_subgraph() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: for-example
  version: '0.1.0'
do:
  - checkup:
      for:
        each: pet
        in: .pets
        at: index
      while: .vet != null
      do:
        - waitForCheckup:
            listen:
              to:
                one:
                  with:
                    type: com.fake.petclinic.pets.checkup.completed.v2
            output:
              as: '.pets + [{ "id": $pet.id }]'
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();

    let for_item = find_node(&graph, "/do/checkup").expect("for subgraph");
    let for_subgraph = as_graph(for_item);
    assert_eq!(for_subgraph.node_type, GraphNodeType::For);

    // Root edges wire the For subgraph's entry/exit ports into the root pipeline.
    assert!(has_edge(
        &graph,
        "root-entry-node",
        "port-/do/checkup-entry-node"
    ));
    assert!(has_edge(
        &graph,
        "port-/do/checkup-exit-node",
        "root-exit-node"
    ));
    assert_eq!(graph.nodes.len(), 3); // start --> checkup --> end
    assert_eq!(graph.edges.len(), 2);

    // Subgraph internals: entry -> waitForCheckup -> exit
    let wait_node = find_node(for_subgraph, "/do/checkup/do/waitForCheckup").expect("wait node");
    assert_eq!(node_type(wait_node), GraphNodeType::Listen);
    assert!(has_edge(
        for_subgraph,
        "port-/do/checkup-entry-node",
        "/do/checkup/do/waitForCheckup"
    ));
    assert!(has_edge(
        for_subgraph,
        "/do/checkup/do/waitForCheckup",
        "port-/do/checkup-exit-node"
    ));
    assert_eq!(for_subgraph.nodes.len(), 3); // entry --> waitForCheckup --> exit
    assert_eq!(for_subgraph.edges.len(), 2);
}

#[test]
fn test_graph_empty_workflow() {
    let workflow = WorkflowDefinition::default();
    let graph = build_graph(&workflow, None).unwrap();

    // Only the root Start and End port nodes should be present.
    let start = graph
        .nodes
        .iter()
        .find(|item| node_type(item) == GraphNodeType::Start)
        .expect("start node");
    assert_eq!(
        match start {
            GraphItem::Node(n) => &n.id,
            GraphItem::Graph(g) => &g.id,
        },
        "root-entry-node"
    );
    let end = graph
        .nodes
        .iter()
        .find(|item| node_type(item) == GraphNodeType::End)
        .expect("end node");
    assert_eq!(
        match end {
            GraphItem::Node(n) => &n.id,
            GraphItem::Graph(g) => &g.id,
        },
        "root-exit-node"
    );

    // A single edge should go straight from start to end.
    assert!(has_edge(&graph, "root-entry-node", "root-exit-node"));

    assert_eq!(graph.nodes.len(), 2); // start --> end
    assert_eq!(graph.edges.len(), 1);
}

#[test]
fn test_graph_merges_duplicate_switch_transitions() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: switch
  version: '0.1.0'
do:
  - decide:
      switch:
        - first:
            when: ${ input.data == 1 }
            then: done
        - second:
            when: ${ input.data == 2 }
            then: done
        - otherwise:
            then: done
  - done:
      set:
        foo: bar
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();
    let decide_to_done: Vec<_> = graph
        .edges
        .iter()
        .filter(|e| e.source_id == "/do/decide" && e.target_id == "/do/done")
        .collect();

    assert_eq!(decide_to_done.len(), 1);
    assert_eq!(decide_to_done[0].label, "first / second / otherwise");
}

#[test]
fn test_graph_cyclic_then_directive() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: cycle-test
  version: '0.1.0'
do:
  - taskA:
      set:
        step: a
      then: taskB
  - taskB:
      set:
        step: b
      then: taskA
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();

    let task_a = find_node(&graph, "/do/taskA").expect("taskA");
    let task_b = find_node(&graph, "/do/taskB").expect("taskB");
    assert_eq!(node_type(task_a), GraphNodeType::Set);
    assert_eq!(node_type(task_b), GraphNodeType::Set);

    assert!(has_edge(&graph, "root-entry-node", "/do/taskA"));
    assert!(has_edge(&graph, "/do/taskA", "/do/taskB"));
    assert!(has_edge(&graph, "/do/taskB", "/do/taskA"));

    assert_eq!(graph.nodes.len(), 4); // start, taskA, taskB, end
    assert_eq!(graph.edges.len(), 3); // start->taskA, taskA->taskB, taskB->taskA
}

#[test]
fn test_graph_self_referencing_then_directive() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: self-loop
  version: '0.1.0'
do:
  - loopTask:
      set:
        counter: 1
      then: loopTask
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();

    let loop_task = find_node(&graph, "/do/loopTask").expect("loopTask");
    assert_eq!(node_type(loop_task), GraphNodeType::Set);

    assert!(has_edge(&graph, "root-entry-node", "/do/loopTask"));
    assert!(has_edge(&graph, "/do/loopTask", "/do/loopTask"));

    assert_eq!(graph.nodes.len(), 3); // start, loopTask, end
    assert_eq!(graph.edges.len(), 2); // start->loopTask, loopTask->loopTask
}

#[test]
fn test_graph_recursive_workflow_with_do_task_cycles() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: recursive-workflow
  version: '0.1.0'
do:
  - awaitForDevWork:
      do:
        - notifyDev:
            set:
              status: waiting-for-dev
      then: awaitDetailsFromQA
  - awaitDetailsFromQA:
      do:
        - notifyQA:
            set:
              status: waiting-for-qa
      then: awaitForDevWork
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();

    let dev_item = find_node(&graph, "/do/awaitForDevWork").expect("dev subgraph");
    let qa_item = find_node(&graph, "/do/awaitDetailsFromQA").expect("qa subgraph");
    let dev_subgraph = as_graph(dev_item);
    let qa_subgraph = as_graph(qa_item);
    assert_eq!(dev_subgraph.node_type, GraphNodeType::Do);
    assert_eq!(qa_subgraph.node_type, GraphNodeType::Do);
    assert!(find_node(dev_subgraph, "/do/awaitForDevWork/do/notifyDev").is_some());
    assert!(find_node(qa_subgraph, "/do/awaitDetailsFromQA/do/notifyQA").is_some());

    // Entry edge into the first subgraph
    assert!(has_edge(
        &graph,
        "root-entry-node",
        "port-/do/awaitForDevWork-entry-node"
    ));
    // Forward edge from dev -> qa (subgraph exit to subgraph entry)
    assert!(has_edge(
        &graph,
        "port-/do/awaitForDevWork-exit-node",
        "port-/do/awaitDetailsFromQA-entry-node"
    ));
    // Back edge: qa -> dev
    assert!(has_edge(
        &graph,
        "port-/do/awaitDetailsFromQA-exit-node",
        "port-/do/awaitForDevWork-entry-node"
    ));

    assert_eq!(graph.nodes.len(), 4); // start, end, awaitForDevWork, awaitDetailsFromQA
    assert_eq!(graph.edges.len(), 3);
}

#[test]
fn test_graph_then_end_from_deeply_nested_task() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: nested-end
  version: '0.1.0'
do:
  - outerDo:
      do:
        - innerDo:
            do:
              - deepTask:
                  set:
                    value: done
                  then: end
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();
    // The deep `then: end` edge must reach the root exit node. It is stored
    // on the innermost subgraph (where the transition is built), so check
    // the flattened edge collection.
    let all_edges = flatten_edges(&graph);
    assert!(all_edges.iter().any(|e| {
        e.source_id == "/do/outerDo/do/innerDo/do/deepTask" && e.target_id == "root-exit-node"
    }));
}

#[test]
fn test_graph_root_shape() {
    let workflow = parse(SET_WORKFLOW);
    let graph = build_graph(&workflow, None).unwrap();
    assert_eq!(graph.node_type, GraphNodeType::Root);
    assert_eq!(graph.id, "root");
    assert_eq!(
        graph.entry_node.as_ref().unwrap().node_type,
        GraphNodeType::Start
    );
    assert_eq!(
        graph.exit_node.as_ref().unwrap().node_type,
        GraphNodeType::End
    );
    assert!(graph.parent_id.is_none());
}

#[test]
fn test_graph_call_task() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: call-example
  version: '0.1.0'
do:
  - fetchOrder:
      call: http
      with:
        method: get
        endpoint: https://example.com/orders/1
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();

    let call_node = find_node(&graph, "/do/fetchOrder").expect("call node");
    assert_eq!(node_type(call_node), GraphNodeType::Call);
    assert_eq!(node_label(call_node), Some("fetchOrder"));

    assert!(has_edge(&graph, "root-entry-node", "/do/fetchOrder"));
    assert!(has_edge(&graph, "/do/fetchOrder", "root-exit-node"));

    assert_eq!(graph.nodes.len(), 3);
    assert_eq!(graph.edges.len(), 2);
}

#[test]
fn test_graph_emit_task() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: emit-example
  version: '0.1.0'
do:
  - notify:
      emit:
        event:
          with:
            source: https://example.com/service
            type: com.example.order.placed.v1
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();

    let emit_node = find_node(&graph, "/do/notify").expect("emit node");
    assert_eq!(node_type(emit_node), GraphNodeType::Emit);

    assert!(has_edge(&graph, "root-entry-node", "/do/notify"));
    assert!(has_edge(&graph, "/do/notify", "root-exit-node"));

    assert_eq!(graph.nodes.len(), 3);
    assert_eq!(graph.edges.len(), 2);
}

#[test]
fn test_graph_fork_task_produces_subgraph_with_branches() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: fork-example
  version: '0.1.0'
do:
  - split:
      fork:
        branches:
          - branchA:
              set:
                a: 1
          - branchB:
              set:
                b: 2
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();

    let fork_item = find_node(&graph, "/do/split").expect("fork subgraph");
    let fork_subgraph = as_graph(fork_item);
    assert_eq!(fork_subgraph.node_type, GraphNodeType::Fork);

    let branch_a = find_node(fork_subgraph, "/do/split/fork/branches/branchA").expect("branchA");
    let branch_b = find_node(fork_subgraph, "/do/split/fork/branches/branchB").expect("branchB");
    assert_eq!(node_type(branch_a), GraphNodeType::Set);
    assert_eq!(node_type(branch_b), GraphNodeType::Set);

    // Each branch fans out from the fork subgraph entry and joins its exit.
    assert!(has_edge(
        fork_subgraph,
        "port-/do/split-entry-node",
        "/do/split/fork/branches/branchA"
    ));
    assert!(has_edge(
        fork_subgraph,
        "port-/do/split-entry-node",
        "/do/split/fork/branches/branchB"
    ));
    assert!(has_edge(
        fork_subgraph,
        "/do/split/fork/branches/branchA",
        "port-/do/split-exit-node"
    ));
    assert!(has_edge(
        fork_subgraph,
        "/do/split/fork/branches/branchB",
        "port-/do/split-exit-node"
    ));

    // entry, exit, branchA, branchB
    assert_eq!(fork_subgraph.nodes.len(), 4);
    // entry -> branchA, entry -> branchB, branchA -> exit, branchB -> exit
    assert_eq!(fork_subgraph.edges.len(), 4);
}

#[test]
fn test_graph_listen_task() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: listen-example
  version: '0.1.0'
do:
  - waitForOrder:
      listen:
        to:
          one:
            with:
              type: com.example.order.placed.v1
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();

    let listen_node = find_node(&graph, "/do/waitForOrder").expect("listen node");
    assert_eq!(node_type(listen_node), GraphNodeType::Listen);

    assert!(has_edge(&graph, "root-entry-node", "/do/waitForOrder"));
    assert!(has_edge(&graph, "/do/waitForOrder", "root-exit-node"));

    assert_eq!(graph.nodes.len(), 3);
    assert_eq!(graph.edges.len(), 2);
}

#[test]
fn test_graph_raise_task() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: raise-example
  version: '0.1.0'
do:
  - fail:
      raise:
        error:
          type: https://example.com/errors/validation
          status: 400
          title: Validation Error
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();

    let raise_node = find_node(&graph, "/do/fail").expect("raise node");
    assert_eq!(node_type(raise_node), GraphNodeType::Raise);

    assert!(has_edge(&graph, "root-entry-node", "/do/fail"));
    assert!(has_edge(&graph, "/do/fail", "root-exit-node"));

    assert_eq!(graph.nodes.len(), 3);
    assert_eq!(graph.edges.len(), 2);
}

#[test]
fn test_graph_run_task() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: run-example
  version: '0.1.0'
do:
  - runScript:
      run:
        shell:
          command: echo "hello"
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();

    let run_node = find_node(&graph, "/do/runScript").expect("run node");
    assert_eq!(node_type(run_node), GraphNodeType::Run);

    assert!(has_edge(&graph, "root-entry-node", "/do/runScript"));
    assert!(has_edge(&graph, "/do/runScript", "root-exit-node"));

    assert_eq!(graph.nodes.len(), 3);
    assert_eq!(graph.edges.len(), 2);
}

#[test]
fn test_graph_wait_task() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: wait-example
  version: '0.1.0'
do:
  - pause:
      wait:
        seconds: 5
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();

    let wait_node = find_node(&graph, "/do/pause").expect("wait node");
    assert_eq!(node_type(wait_node), GraphNodeType::Wait);

    assert!(has_edge(&graph, "root-entry-node", "/do/pause"));
    assert!(has_edge(&graph, "/do/pause", "root-exit-node"));

    assert_eq!(graph.nodes.len(), 3);
    assert_eq!(graph.edges.len(), 2);
}

#[test]
fn test_graph_do_task_produces_subgraph() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: do-example
  version: '0.1.0'
do:
  - group:
      do:
        - inner1:
            set:
              a: 1
        - inner2:
            set:
              b: 2
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();

    let do_item = find_node(&graph, "/do/group").expect("do subgraph");
    let do_subgraph = as_graph(do_item);
    assert_eq!(do_subgraph.node_type, GraphNodeType::Do);

    let inner1 = find_node(do_subgraph, "/do/group/do/inner1").expect("inner1");
    let inner2 = find_node(do_subgraph, "/do/group/do/inner2").expect("inner2");
    assert_eq!(node_type(inner1), GraphNodeType::Set);
    assert_eq!(node_type(inner2), GraphNodeType::Set);

    // entry -> inner1 -> inner2 -> exit
    assert!(has_edge(
        do_subgraph,
        "port-/do/group-entry-node",
        "/do/group/do/inner1"
    ));
    assert!(has_edge(
        do_subgraph,
        "/do/group/do/inner1",
        "/do/group/do/inner2"
    ));
    assert!(has_edge(
        do_subgraph,
        "/do/group/do/inner2",
        "port-/do/group-exit-node"
    ));

    // entry, exit, inner1, inner2
    assert_eq!(do_subgraph.nodes.len(), 4);
    // entry -> inner1, inner1 -> inner2, inner2 -> exit
    assert_eq!(do_subgraph.edges.len(), 3);
}

#[test]
fn test_graph_try_task_without_catch_do() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: try-nocatch
  version: '0.1.0'
do:
  - protect:
      try:
        - attempt:
            set:
              ok: true
      catch:
        as: err
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();
    let try_catch_item = graph
        .nodes
        .iter()
        .find(|item| node_label(item) == Some("protect"))
        .expect("try/catch container");
    let try_catch_graph = as_graph(try_catch_item);
    assert_eq!(try_catch_graph.node_type, GraphNodeType::TryCatch);

    let try_subgraph = try_catch_graph
        .nodes
        .iter()
        .find(|item| node_type(item) == GraphNodeType::Try)
        .expect("try subgraph");
    let try_graph = as_graph(try_subgraph);
    assert!(try_graph
        .nodes
        .iter()
        .any(|item| node_label(item) == Some("attempt")));

    // With no catch.do, a single Catch node (not a subgraph) should be created.
    let catch_item = try_catch_graph
        .nodes
        .iter()
        .find(|item| node_type(item) == GraphNodeType::Catch)
        .expect("catch node");
    assert!(
        matches!(catch_item, GraphItem::Node(_)),
        "catch without do must be a plain node"
    );
}

#[test]
fn test_graph_try_task_with_catch_do_produces_catch_subgraph() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: try-catch
  version: '0.1.0'
do:
  - protect:
      try:
        - attempt:
            set:
              ok: true
      catch:
        as: err
        do:
          - recover:
              set:
                recovered: true
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();
    let try_catch_item = graph
        .nodes
        .iter()
        .find(|item| node_label(item) == Some("protect"))
        .expect("try/catch container");
    let try_catch_graph = as_graph(try_catch_item);
    assert_eq!(try_catch_graph.node_type, GraphNodeType::TryCatch);

    let catch_item = try_catch_graph
        .nodes
        .iter()
        .find(|item| node_type(item) == GraphNodeType::Catch)
        .expect("catch subgraph");
    let catch_subgraph = as_graph(catch_item);
    assert!(catch_subgraph
        .nodes
        .iter()
        .any(|item| node_label(item) == Some("recover")));
}

#[test]
fn test_graph_switch_task_with_default_case() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: switch-default
  version: '0.1.0'
do:
  - decide:
      switch:
        - matched:
            when: ${ .value == 1 }
            then: matchedStep
        - default:
            then: defaultStep
  - matchedStep:
      set:
        path: matched
  - defaultStep:
      set:
        path: default
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();
    let decide = graph
        .nodes
        .iter()
        .find(|item| node_label(item) == Some("decide"))
        .expect("decide node");
    assert_eq!(node_type(decide), GraphNodeType::Switch);

    assert_eq!(
        edge_label(&graph, "/do/decide", "/do/matchedStep"),
        Some("matched".to_string())
    );
    assert_eq!(
        edge_label(&graph, "/do/decide", "/do/defaultStep"),
        Some("default".to_string())
    );

    // Because the switch has a default case, there must be no implicit
    // fall-through edge from decide.
    let fallthrough: Vec<_> = graph
        .edges
        .iter()
        .filter(|e| {
            e.source_id == "/do/decide"
                && e.target_id != "/do/matchedStep"
                && e.target_id != "/do/defaultStep"
        })
        .collect();
    assert_eq!(fallthrough.len(), 0);
}

#[test]
fn test_graph_then_exit_flow_directive() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: then-exit
  version: '0.1.0'
do:
  - bail:
      set:
        done: true
      then: exit
  - unreachable:
      set:
        never: true
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();
    assert!(has_edge(&graph, "/do/bail", "root-exit-node"));
}

// ===========================================================================
// Simplified graph tests — ported from simplified-graph.spec.ts
// ===========================================================================

const FOR_WORKFLOW: &str = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: for-example
  version: '0.1.0'
do:
  - checkup:
      for:
        each: pet
        in: .pets
        at: index
      while: .vet != null
      do:
        - waitForCheckup:
            listen:
              to:
                one:
                  with:
                    type: com.fake.petclinic.pets.checkup.completed.v2
            output:
              as: '.pets + [{ "id": $pet.id }]'
"#;

#[test]
fn test_flat_graph_set_task() {
    let workflow = parse(SET_WORKFLOW);
    let graph = build_flat_graph(&workflow, true, None).unwrap();

    assert!(graph
        .nodes
        .iter()
        .any(|n| n.node_type == GraphNodeType::Start));
    assert!(graph
        .nodes
        .iter()
        .any(|n| n.node_type == GraphNodeType::End));
    let initialize = graph
        .nodes
        .iter()
        .find(|n| n.id == "/do/initialize")
        .unwrap();
    assert_eq!(initialize.node_type, GraphNodeType::Set);

    assert!(graph
        .edges
        .iter()
        .any(|e| e.source_id == "root-entry-node" && e.target_id == "/do/initialize"));
    assert!(graph
        .edges
        .iter()
        .any(|e| e.source_id == "/do/initialize" && e.target_id == "root-exit-node"));

    assert_eq!(graph.nodes.len(), 3); // start --> initialize --> end
    assert_eq!(graph.edges.len(), 2);
}

#[test]
fn test_flat_graph_for_task_collapses_ports() {
    let workflow = parse(FOR_WORKFLOW);
    let graph = build_flat_graph(&workflow, true, None).unwrap();

    assert!(graph
        .nodes
        .iter()
        .any(|n| n.node_type == GraphNodeType::Start));
    assert!(graph
        .nodes
        .iter()
        .any(|n| n.node_type == GraphNodeType::End));
    assert_eq!(
        graph
            .nodes
            .iter()
            .find(|n| n.id == "/do/checkup")
            .unwrap()
            .node_type,
        GraphNodeType::For
    );
    assert_eq!(
        graph
            .nodes
            .iter()
            .find(|n| n.id == "/do/checkup/do/waitForCheckup")
            .unwrap()
            .node_type,
        GraphNodeType::Listen
    );

    // After remapping, the inner entry/exit ports are collapsed, so:
    // root-entry -> waitForCheckup, waitForCheckup -> root-exit
    assert!(graph.edges.iter().any(|e| {
        e.source_id == "root-entry-node" && e.target_id == "/do/checkup/do/waitForCheckup"
    }));
    assert!(graph.edges.iter().any(|e| {
        e.source_id == "/do/checkup/do/waitForCheckup" && e.target_id == "root-exit-node"
    }));

    assert_eq!(graph.nodes.len(), 4); // start --[--> waitForCheckup --]--> end
    assert_eq!(graph.edges.len(), 2);
}

#[test]
fn test_flatten_graph_optionally_removes_ports() {
    let workflow = parse(FOR_WORKFLOW);
    let graph = build_graph(&workflow, None).unwrap();
    let full_flat = flatten_graph(&graph, false);
    let simplified_flat = flatten_graph(&graph, true);

    assert_eq!(full_flat.nodes.len(), 6); // start --> [entry --> waitForCheckup --> exit] --> end
    assert_eq!(full_flat.edges.len(), 4);

    assert_eq!(simplified_flat.nodes.len(), 4); // start --[--> waitForCheckup --]--> end
    assert_eq!(simplified_flat.edges.len(), 2);
}

const FOR_MINIMAL_WORKFLOW: &str = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: for-minimal
  version: '0.1.0'
do:
  - checkup:
      for:
        each: pet
        in: .pets
      do:
        - waitForCheckup:
            listen:
              to:
                one:
                  with:
                    type: com.fake.petclinic.pets.checkup.completed.v2
"#;

#[test]
fn test_flatten_edges_hoists_nested_edges() {
    let workflow = parse(FOR_MINIMAL_WORKFLOW);
    let graph = build_graph(&workflow, None).unwrap();
    let edges = flatten_edges(&graph);

    // Root has 2 edges (start -> checkup-entry, checkup-exit -> end).
    // The For subgraph has 2 edges (entry -> waitForCheckup, waitForCheckup -> exit).
    assert_eq!(edges.len(), 4);
    assert!(edges.iter().any(|e| e.source_id == "root-entry-node"));
    assert!(edges.iter().any(|e| e.target_id == "root-exit-node"));
    assert!(edges
        .iter()
        .any(|e| e.source_id.ends_with("waitForCheckup")));
}

#[test]
fn test_flatten_nodes_hoists_nested_nodes_and_sets_parent_id() {
    let workflow = parse(FOR_MINIMAL_WORKFLOW);
    let graph = build_graph(&workflow, None).unwrap();
    let nodes: Vec<_> = graph.nodes.iter().flat_map(flatten_nodes).collect();

    // start, end, For subgraph, For entry, For exit, waitForCheckup
    assert_eq!(nodes.len(), 6);
    let wait_node = nodes
        .iter()
        .find(|n| n.label.as_deref() == Some("waitForCheckup"))
        .unwrap();
    // Nested node's parentId should point at its enclosing subgraph.
    assert_eq!(wait_node.parent_id.as_deref(), Some("/do/checkup"));
    // Root's direct children should have 'root' as parentId.
    assert_eq!(
        nodes
            .iter()
            .find(|n| n.node_type == GraphNodeType::Start)
            .unwrap()
            .parent_id
            .as_deref(),
        Some("root")
    );
    assert_eq!(
        nodes
            .iter()
            .find(|n| n.node_type == GraphNodeType::End)
            .unwrap()
            .parent_id
            .as_deref(),
        Some("root")
    );
}

#[test]
fn test_remap_edges_collapses_port_routes() {
    let workflow = parse(FOR_MINIMAL_WORKFLOW);
    let graph = build_graph(&workflow, None).unwrap();
    let edges = flatten_edges(&graph);
    let remapped = remap_edges(&edges);

    // After remapping, no edge should lead to an inner entry/exit port node.
    let leads_to_inner_port = remapped.iter().any(|e| {
        e.target_id != "root-exit-node"
            && (e.target_id.ends_with("-entry-node") || e.target_id.ends_with("-exit-node"))
    });
    assert!(!leads_to_inner_port);

    // The original graph had 4 edges routed via ports; after remapping we
    // should end up with exactly 2 direct edges.
    assert_eq!(remapped.len(), 2);
    assert!(remapped.iter().any(|e| {
        e.source_id == "root-entry-node" && e.target_id == "/do/checkup/do/waitForCheckup"
    }));
    assert!(remapped.iter().any(|e| {
        e.source_id == "/do/checkup/do/waitForCheckup" && e.target_id == "root-exit-node"
    }));
}

#[test]
fn test_remap_edges_concatenates_labels() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: remap-labels
  version: '0.1.0'
do:
  - outer:
      if: ${ .flag == true }
      do:
        - inner:
            set:
              ok: true
"#,
    );
    let graph = build_graph(&workflow, None).unwrap();
    let edges = flatten_edges(&graph);
    let remapped = remap_edges(&edges);

    let into_inner = remapped
        .iter()
        .find(|e| e.target_id.ends_with("inner"))
        .unwrap();
    assert!(into_inner.label.contains("${ .flag == true }"));
}

#[test]
fn test_build_flat_graph_port_defaults() {
    let workflow = parse(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: build-flat-defaults
  version: '0.1.0'
do:
  - group:
      do:
        - inner:
            set:
              foo: bar
"#,
    );

    let with_ports = build_flat_graph(&workflow, false, None).unwrap();
    // The inner Do subgraph's entry/exit port nodes must be preserved by default.
    assert!(with_ports
        .nodes
        .iter()
        .any(|n| n.node_type == GraphNodeType::Entry));
    assert!(with_ports
        .nodes
        .iter()
        .any(|n| n.node_type == GraphNodeType::Exit));
    // The root Start/End nodes are always present.
    assert!(with_ports
        .nodes
        .iter()
        .any(|n| n.node_type == GraphNodeType::Start));
    assert!(with_ports
        .nodes
        .iter()
        .any(|n| n.node_type == GraphNodeType::End));

    let without_ports = build_flat_graph(&workflow, true, None).unwrap();
    // Inner entry/exit ports are stripped.
    assert!(!without_ports
        .nodes
        .iter()
        .any(|n| n.node_type == GraphNodeType::Entry));
    assert!(!without_ports
        .nodes
        .iter()
        .any(|n| n.node_type == GraphNodeType::Exit));
    // Root Start/End nodes are preserved (they are kept as anchors).
    assert!(without_ports
        .nodes
        .iter()
        .any(|n| n.node_type == GraphNodeType::Start));
    assert!(without_ports
        .nodes
        .iter()
        .any(|n| n.node_type == GraphNodeType::End));
}

// ===========================================================================
// Node identity tests — ported from node-identity.spec.ts
// ===========================================================================

/// Builds a workflow from a JSON array of task items
fn workflow_with_tasks(tasks: serde_json::Value) -> WorkflowDefinition {
    let json = serde_json::json!({
        "document": {
            "dsl": "1.0.3",
            "namespace": "test",
            "name": "node-identity",
            "version": "0.1.0"
        },
        "do": tasks
    });
    serde_json::from_value(json).unwrap()
}

fn task_node_ids(graph: &Graph) -> Vec<String> {
    graph
        .nodes
        .iter()
        .filter(|item| match item {
            GraphItem::Node(node) => node.task.is_some(),
            GraphItem::Graph(g) => g.task.is_some(),
        })
        .map(|item| match item {
            GraphItem::Node(node) => node.id.clone(),
            GraphItem::Graph(g) => g.id.clone(),
        })
        .collect()
}

/// Resolves an RFC 6901 pointer against a JSON value
fn resolve_pointer<'a>(
    value: &'a serde_json::Value,
    pointer: &str,
) -> Option<&'a serde_json::Value> {
    let mut current = value;
    for segment in pointer.split('/').skip(1) {
        let segment = segment.replace("~1", "/").replace("~0", "~");
        current = match current {
            serde_json::Value::Array(items) => items.get(segment.parse::<usize>().ok()?),
            serde_json::Value::Object(map) => map.get(&segment),
            _ => None,
        }?;
    }
    Some(current)
}

#[test]
fn test_node_identity_stable_ids_across_sibling_changes() {
    let base = workflow_with_tasks(serde_json::json!([
        {"a": {"set": {"value": "a"}}},
        {"b": {"set": {"value": "b"}}},
        {"c": {"set": {"value": "c"}}}
    ]));
    let inserted = workflow_with_tasks(serde_json::json!([
        {"added": {"set": {"value": "new"}}},
        {"a": {"set": {"value": "a"}}},
        {"b": {"set": {"value": "b"}}},
        {"c": {"set": {"value": "c"}}}
    ]));
    let removed = workflow_with_tasks(serde_json::json!([
        {"a": {"set": {"value": "a"}}},
        {"c": {"set": {"value": "c"}}}
    ]));

    let base_graph = build_graph(&base, None).unwrap();
    let inserted_graph = build_graph(&inserted, None).unwrap();
    let removed_graph = build_graph(&removed, None).unwrap();

    assert_eq!(task_node_ids(&base_graph), vec!["/do/a", "/do/b", "/do/c"]);
    assert_eq!(
        task_node_ids(&inserted_graph),
        vec!["/do/added", "/do/a", "/do/b", "/do/c"]
    );
    assert_eq!(task_node_ids(&removed_graph), vec!["/do/a", "/do/c"]);

    let base_edge = base_graph
        .edges
        .iter()
        .find(|e| e.source_id == "/do/a" && e.target_id == "/do/b")
        .unwrap();
    let inserted_edge = inserted_graph
        .edges
        .iter()
        .find(|e| e.source_id == "/do/a" && e.target_id == "/do/b")
        .unwrap();
    assert_eq!(inserted_edge.id, base_edge.id);
}

#[test]
fn test_node_identity_stable_edge_ids_across_label_changes() {
    let with_condition = |expression: &str| {
        workflow_with_tasks(serde_json::json!([
            {"a": {"set": {"value": "a"}}},
            {"b": {"set": {"value": "b"}, "if": expression}}
        ]))
    };
    let first_graph = build_graph(&with_condition("${ .count > 1 }"), None).unwrap();
    let second_graph = build_graph(&with_condition("${ .count > 2 }"), None).unwrap();
    let first_edge = first_graph
        .edges
        .iter()
        .find(|e| e.source_id == "/do/a" && e.target_id == "/do/b")
        .unwrap();
    let second_edge = second_graph
        .edges
        .iter()
        .find(|e| e.source_id == "/do/a" && e.target_id == "/do/b")
        .unwrap();

    assert_eq!(first_edge.label, "${ .count > 1 }");
    assert_eq!(second_edge.label, "${ .count > 2 }");
    assert_eq!(second_edge.id, first_edge.id);
}

/// Collects the graph itself and all descendant nodes
fn collect_nodes(graph: &Graph) -> Vec<swf_core::graph::GraphNode> {
    let mut nodes = vec![swf_core::graph::GraphNode {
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
            GraphItem::Graph(subgraph) => {
                let mut sub = collect_nodes(subgraph);
                nodes.append(&mut sub);
            }
        }
    }
    nodes
}

#[test]
fn test_node_identity_document_faithful_references() {
    let workflow = workflow_with_tasks(serde_json::json!([
        {
            "loop": {
                "for": {"each": "item", "in": ".items"},
                "do": [{"child": {"set": {"value": true}}}]
            }
        },
        {
            "split": {
                "fork": {"branches": [
                    {"left": {"set": {"value": "left"}}},
                    {"right": {"set": {"value": "right"}}}
                ]}
            }
        },
        {
            "guarded": {
                "try": [{"attempt": {"set": {"value": "try"}}}],
                "catch": {"do": [{"recover": {"set": {"value": "catch"}}}]}
            }
        }
    ]));

    let graph = build_graph(&workflow, None).unwrap();
    let nodes = collect_nodes(&graph);
    let referenced: Vec<_> = nodes
        .iter()
        .filter(|n| n.task_reference.is_some())
        .collect();
    assert!(!referenced.is_empty());

    // Each task reference resolves to the task the node carries
    let workflow_value = serde_json::to_value(&workflow).unwrap();
    for node in &referenced {
        let reference = node.task_reference.as_deref().unwrap();
        let resolved = resolve_pointer(&workflow_value, reference)
            .unwrap_or_else(|| panic!("pointer '{}' should resolve", reference));
        let task_value = serde_json::to_value(node.task.as_ref().unwrap()).unwrap();
        assert_eq!(resolved, &task_value, "reference {}", reference);
    }
    assert!(referenced
        .iter()
        .any(|n| n.task_reference.as_deref() == Some("/do/0/loop/do/0/child")));

    // Structural nodes carry no task reference
    for node in nodes.iter().filter(|n| {
        matches!(
            n.node_type,
            GraphNodeType::Root
                | GraphNodeType::Start
                | GraphNodeType::End
                | GraphNodeType::Entry
                | GraphNodeType::Exit
                | GraphNodeType::Try
                | GraphNodeType::Catch
        )
    }) {
        assert!(
            node.task_reference.is_none(),
            "{:?} node '{}' should have no task reference",
            node.node_type,
            node.id
        );
    }
}

#[test]
fn test_node_identity_lookups_by_reference_and_pointer() {
    let workflow = workflow_with_tasks(serde_json::json!([
        {"a": {"set": {"value": true}}}
    ]));
    let graph = build_graph(&workflow, None).unwrap();
    let flat_graph = flatten_graph(&graph, false);

    assert_eq!(
        get_node_by_task_reference(&graph, "/do/0/a").unwrap().id,
        "/do/a"
    );
    assert_eq!(
        get_node_by_task_reference(&flat_graph, "/do/0/a")
            .unwrap()
            .id,
        "/do/a"
    );
    assert!(get_node_by_task_reference(&graph, "/do/0/missing").is_none());
    assert_eq!(
        get_node_at_pointer(&graph, "/do/0/a/set/value").unwrap().id,
        "/do/a"
    );
    assert_eq!(
        get_node_at_pointer(&flat_graph, "/do/0/a/set/value")
            .unwrap()
            .id,
        "/do/a"
    );
    assert!(get_node_at_pointer(&graph, "/do/0/ab/set/value").is_none());
    assert!(get_node_at_pointer(&graph, "/do").is_none());
}

#[test]
fn test_node_identity_escapes_slash_and_tilde() {
    let workflow = workflow_with_tasks(serde_json::json!([
        {"a/b~c": {"set": {"value": true}}}
    ]));
    let graph = build_graph(&workflow, None).unwrap();
    let node = match graph
        .nodes
        .iter()
        .find(|item| matches!(item, GraphItem::Node(n) if n.task.is_some()))
        .unwrap()
    {
        GraphItem::Node(n) => n,
        _ => unreachable!(),
    };

    assert_eq!(node.id, "/do/a~1b~0c");
    assert_eq!(node.task_reference.as_deref(), Some("/do/0/a~1b~0c"));
    let workflow_value = serde_json::to_value(&workflow).unwrap();
    let resolved = resolve_pointer(&workflow_value, "/do/0/a~1b~0c").unwrap();
    assert_eq!(
        resolved,
        &serde_json::to_value(node.task.as_ref().unwrap()).unwrap()
    );
    assert_eq!(
        get_node_by_task_reference(&graph, "/do/0/a~1b~0c")
            .unwrap()
            .id,
        node.id
    );
}

#[test]
fn test_node_identity_qualifies_identical_names_by_task_list() {
    let workflow = workflow_with_tasks(serde_json::json!([
        {"first": {"do": [{"notify": {"set": {"source": "first"}}}]}},
        {"second": {"do": [{"notify": {"set": {"source": "second"}}}]}}
    ]));
    let ids: Vec<String> = build_flat_graph(&workflow, false, None)
        .unwrap()
        .nodes
        .iter()
        .map(|n| n.id.clone())
        .collect();

    assert!(ids.contains(&"/do/first/do/notify".to_string()));
    assert!(ids.contains(&"/do/second/do/notify".to_string()));
}

#[test]
fn test_node_identity_port_like_task_names_stay_distinct() {
    let workflow = workflow_with_tasks(serde_json::json!([
        {"x": {"do": [{"inner": {"set": {"value": true}}}]}},
        {"x-entry-node": {"set": {"value": false}}}
    ]));
    let graph = build_graph(&workflow, None).unwrap();
    let flat_graph = flatten_graph(&graph, false);
    let simplified_graph = build_flat_graph(&workflow, true, None).unwrap();
    let ids: Vec<String> = flat_graph.nodes.iter().map(|n| n.id.clone()).collect();

    let unique: std::collections::HashSet<_> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len());
    assert!(ids.contains(&"port-/do/x-entry-node".to_string()));
    assert!(ids.contains(&"/do/x-entry-node".to_string()));
    assert!(graph
        .edges
        .iter()
        .any(|e| { e.source_id == "port-/do/x-exit-node" && e.target_id == "/do/x-entry-node" }));
    assert!(simplified_graph
        .nodes
        .iter()
        .any(|n| n.id == "/do/x-entry-node"));
    assert!(simplified_graph
        .edges
        .iter()
        .any(|e| { e.source_id == "/do/x/do/inner" && e.target_id == "/do/x-entry-node" }));
}

// ===========================================================================
// Build options tests — ported from build-options.spec.ts
// ===========================================================================

fn options_workflow(tasks: serde_json::Value) -> WorkflowDefinition {
    let json = serde_json::json!({
        "document": {
            "dsl": "1.0.3",
            "namespace": "test",
            "name": "build-options",
            "version": "0.1.0"
        },
        "do": tasks
    });
    serde_json::from_value(json).unwrap()
}

fn flat_ids(
    workflow: &WorkflowDefinition,
    remove_ports: bool,
    options: Option<GraphBuildOptions>,
) -> Vec<String> {
    build_flat_graph(workflow, remove_ports, options)
        .unwrap()
        .nodes
        .iter()
        .map(|n| n.id.clone())
        .collect()
}

#[test]
fn test_build_options_custom_ids_compose_derived_ids() {
    let workflow = options_workflow(serde_json::json!([
        {"wrapper": {"do": [{"child": {"set": {"value": true}}}]}},
        {"other": {"set": {"value": false}}}
    ]));
    let ids = flat_ids(
        &workflow,
        false,
        Some(GraphBuildOptions {
            task_id: Some(Box::new(|ctx: TaskIdFactoryContext<'_>| {
                if ctx.reference == "/do/0/wrapper" {
                    Some("node-1".to_string())
                } else {
                    None
                }
            })),
        }),
    );

    assert!(ids.contains(&"node-1".to_string()));
    assert!(ids.contains(&"port-node-1-entry-node".to_string()));
    assert!(ids.contains(&"port-node-1-exit-node".to_string()));
    assert!(ids.contains(&"node-1/do/child".to_string()));
    assert!(ids.contains(&"/do/other".to_string()));
    assert!(!ids.contains(&"/do/wrapper".to_string()));
}

#[test]
fn test_build_options_factory_context_fields() {
    let workflow = options_workflow(serde_json::json!([
        {"outer": {"do": [{"inner": {"set": {"value": 1}}}]}}
    ]));
    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(
        String,
        String,
        String,
        String,
        swf_core::models::task::TaskDefinition,
    )>::new()));
    let calls_for_closure = calls.clone();
    build_graph(
        &workflow,
        Some(GraphBuildOptions {
            task_id: Some(Box::new(move |ctx: TaskIdFactoryContext<'_>| {
                calls_for_closure.lock().unwrap().push((
                    ctx.name.to_string(),
                    ctx.reference.to_string(),
                    ctx.default_id.to_string(),
                    ctx.parent_id.to_string(),
                    ctx.task.clone(),
                ));
                None
            })),
        }),
    )
    .unwrap();

    let calls = calls.lock().unwrap();
    let outer = calls.iter().find(|c| c.0 == "outer").unwrap();
    assert_eq!(outer.1, "/do/0/outer");
    assert_eq!(outer.2, "/do/outer");
    assert_eq!(outer.3, "root");
    let inner = calls.iter().find(|c| c.0 == "inner").unwrap();
    assert_eq!(inner.1, "/do/0/outer/do/0/inner");
    assert_eq!(inner.2, "/do/outer/do/inner");
    assert_eq!(inner.3, "/do/outer");
    // The factory receives the actual task definitions
    let outer_expected: swf_core::models::task::TaskDefinition =
        serde_json::from_value(serde_json::json!({"do": [{"inner": {"set": {"value": 1}}}]}))
            .unwrap();
    assert_eq!(outer.4, outer_expected);
    let inner_expected: swf_core::models::task::TaskDefinition =
        serde_json::from_value(serde_json::json!({"set": {"value": 1}})).unwrap();
    assert_eq!(inner.4, inner_expected);
}

#[test]
fn test_build_options_fork_branches_reach_factory() {
    let workflow = options_workflow(serde_json::json!([
        {
            "split": {
                "fork": {"branches": [
                    {"left": {"set": {"value": "left"}}},
                    {"right": {"set": {"value": "right"}}}
                ]}
            }
        }
    ]));
    let calls = std::sync::Arc::new(std::sync::Mutex::new(
        Vec::<(String, String, String, String)>::new(),
    ));
    let calls_for_closure = calls.clone();
    build_graph(
        &workflow,
        Some(GraphBuildOptions {
            task_id: Some(Box::new(move |ctx: TaskIdFactoryContext<'_>| {
                calls_for_closure.lock().unwrap().push((
                    ctx.name.to_string(),
                    ctx.reference.to_string(),
                    ctx.default_id.to_string(),
                    ctx.parent_id.to_string(),
                ));
                None
            })),
        }),
    )
    .unwrap();

    let calls = calls.lock().unwrap();
    let right = calls.iter().find(|c| c.0 == "right").unwrap();
    assert_eq!(right.1, "/do/0/split/fork/branches/1/right");
    assert_eq!(right.2, "/do/split/fork/branches/right");
    assert_eq!(right.3, "/do/split");
}

#[test]
fn test_build_options_duplicate_id_error() {
    let workflow = options_workflow(serde_json::json!([
        {"a": {"set": {"value": "a"}}},
        {"b": {"set": {"value": "b"}}}
    ]));
    let error = build_graph(
        &workflow,
        Some(GraphBuildOptions {
            task_id: Some(Box::new(|_: TaskIdFactoryContext<'_>| {
                Some("same".to_string())
            })),
        }),
    )
    .unwrap_err();
    assert_eq!(
        error.message,
        "The task id 'same' is assigned to both tasks '/do/0/a' and '/do/1/b'"
    );
}

#[test]
fn test_build_options_resolves_each_task_at_most_once() {
    let workflow = options_workflow(serde_json::json!([
        {
            "decide": {
                "switch": [
                    {"first": {"when": "${ .x == 1 }", "then": "done"}},
                    {"otherwise": {"then": "done"}}
                ]
            }
        },
        {"done": {"set": {"value": true}}}
    ]));
    let counter = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter_for_closure = counter.clone();
    let graph = build_graph(
        &workflow,
        Some(GraphBuildOptions {
            task_id: Some(Box::new(move |ctx: TaskIdFactoryContext<'_>| {
                let n = counter_for_closure.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                Some(format!("{}#{}", ctx.name, n))
            })),
        }),
    )
    .unwrap();
    let task_node_ids = task_node_ids(&graph);

    assert_eq!(counter.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert_eq!(task_node_ids, vec!["decide#1", "done#2"]);
}

#[test]
fn test_build_options_rejects_reserved_and_invalid_ids() {
    let workflow = options_workflow(serde_json::json!([
        {"a": {"set": {"value": "a"}}}
    ]));
    for invalid in ["port-a", "root", ""] {
        let error = build_graph(
            &workflow,
            Some(GraphBuildOptions {
                task_id: Some(Box::new(move |_: TaskIdFactoryContext<'_>| {
                    Some(invalid.to_string())
                })),
            }),
        )
        .unwrap_err();
        let expected = if invalid.is_empty() {
            "The task id factory returned an invalid id for task '/do/0/a'".to_string()
        } else {
            format!(
                "The task id factory returned the reserved id '{}' for task '/do/0/a'",
                invalid
            )
        };
        assert_eq!(error.message, expected);
    }
}

#[test]
fn test_build_options_custom_id_collision_with_derived_subgraph() {
    let workflow = options_workflow(serde_json::json!([
        {"guarded": {"try": [{"attempt": {"set": {"value": "try"}}}], "catch": {}}},
        {"other": {"set": {"value": "other"}}}
    ]));
    let error = build_graph(
        &workflow,
        Some(GraphBuildOptions {
            task_id: Some(Box::new(|ctx: TaskIdFactoryContext<'_>| {
                match ctx.reference {
                    "/do/0/guarded" => Some("X".to_string()),
                    "/do/1/other" => Some("X/try".to_string()),
                    _ => None,
                }
            })),
        }),
    )
    .unwrap_err();
    assert_eq!(
        error.message,
        "Duplicate node id 'X/try' produced with the provided task id factory"
    );
}

#[test]
fn test_build_options_factory_honored_from_yaml_workflow() {
    let workflow = parse(SET_WORKFLOW);
    let graph = build_graph(
        &workflow,
        Some(GraphBuildOptions {
            task_id: Some(Box::new(|_: TaskIdFactoryContext<'_>| {
                Some("custom-init".to_string())
            })),
        }),
    )
    .unwrap();
    assert!(graph
        .nodes
        .iter()
        .any(|item| matches!(item, GraphItem::Node(n) if n.id == "custom-init")));
}
