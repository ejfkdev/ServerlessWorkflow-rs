//! Mermaid converter tests — ported from sdk-typescript tests/mermaid/mermaid.spec.ts

use swf_core::graph::{convert_to_mermaid_code, MermaidDiagram};
use swf_core::models::workflow::WorkflowDefinition;

fn parse(yaml: &str) -> WorkflowDefinition {
    serde_yaml::from_str(yaml).expect("test workflow YAML should parse")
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

const EXPECTED_SET_DIAGRAM: &str = r#"flowchart TD
    n0(( ))
    n1((( )))
    n2["initialize"]
    n2 --> n1
    n0 --> n2


classDef hidden width: 1px, height: 1px;"#;

#[test]
fn test_mermaid_set_task_convert_function() {
    let workflow = parse(SET_WORKFLOW);
    let code = convert_to_mermaid_code(&workflow);
    assert_eq!(code.trim(), EXPECTED_SET_DIAGRAM);
}

#[test]
fn test_mermaid_set_task_from_yaml_roundtrip() {
    // TS 'using the instance method' variant — same workflow round-tripped
    // through serialization first
    let workflow = parse(SET_WORKFLOW);
    let yaml = serde_yaml::to_string(&workflow).unwrap();
    let reparsed: WorkflowDefinition = serde_yaml::from_str(&yaml).unwrap();
    let code = convert_to_mermaid_code(&reparsed);
    assert_eq!(code.trim(), EXPECTED_SET_DIAGRAM);
}

#[test]
fn test_mermaid_set_task_from_plain_object() {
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
    let code = convert_to_mermaid_code(&workflow);
    assert_eq!(code.trim(), EXPECTED_SET_DIAGRAM);
}

#[test]
fn test_mermaid_set_task_legacy_diagram_wrapper() {
    let workflow = parse(SET_WORKFLOW);
    let diagram = MermaidDiagram::new(&workflow);
    assert_eq!(diagram.source_code().trim(), EXPECTED_SET_DIAGRAM);
}

#[test]
fn test_mermaid_alternative_labelled_edge() {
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
    let code = convert_to_mermaid_code(&workflow);
    assert_eq!(
        code.trim(),
        r#"flowchart TD
    n0(( ))
    n1((( )))
    n2["initialize"]
    n2 --> n1
    n0 --"${ input.data == true }"--> n2
    n0 --> n1


classDef hidden width: 1px, height: 1px;"#
    );
}

#[test]
fn test_mermaid_for_task_subgraph() {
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
    let code = convert_to_mermaid_code(&workflow);
    assert_eq!(
        code.trim(),
        r#"flowchart TD
    n0(( ))
    n1((( )))
    subgraph n2 ["checkup"]
        n3["waitForCheckup"]
        
    end
    n3["waitForCheckup"]
    n0 --> n3
    n3 --> n1


classDef hidden width: 1px, height: 1px;"#
    );
}

#[test]
fn test_mermaid_escapes_significant_characters() {
    let json = serde_json::json!({
        "document": {
            "dsl": "1.0.3",
            "name": "special-characters",
            "version": "1.0.0",
            "namespace": "test"
        },
        "do": [
            {"say \"hello world\" (loudly)": {"set": {"foo": "bar"}}}
        ]
    });
    let workflow: WorkflowDefinition = serde_json::from_value(json).unwrap();
    let code = convert_to_mermaid_code(&workflow);
    assert_eq!(
        code.trim(),
        r#"flowchart TD
    n0(( ))
    n1((( )))
    n2["say #quot;hello world#quot; (loudly)"]
    n2 --> n1
    n0 --> n2


classDef hidden width: 1px, height: 1px;"#
    );
}
