use super::*;

#[tokio::test]
async fn test_runner_emit_event() {
    let output = run_workflow_from_yaml(&testdata("emit_event.yaml"), json!({}))
        .await
        .unwrap();
    // Emit returns input unchanged
    assert_eq!(output, json!({}));
}

// === Lifecycle CloudEvent publishing ===

#[tokio::test]
async fn test_runner_emit_out() {
    let output = run_workflow_from_yaml(&testdata("emit_out.yaml"), json!({}))
        .await
        .unwrap();
    // Emit without data returns input unchanged
    assert_eq!(output, json!({}));
}

// === Emit: With input expression in data ===

#[tokio::test]
async fn test_runner_emit_doctor() {
    let output =
        run_workflow_from_yaml(&testdata("emit_doctor.yaml"), json!({"temperature": 38.5}))
            .await
            .unwrap();
    // Emit with expression in data
    assert_eq!(output, json!({"temperature": 38.5}));
}

// === Emit: With data containing expressions ===

#[tokio::test]
async fn test_runner_emit_data() {
    let output = run_workflow_from_yaml(
        &testdata("emit_data.yaml"),
        json!({"firstName": "John", "lastName": "Doe"}),
    )
    .await
    .unwrap();
    // Emit returns input unchanged (event is emitted as side effect)
    assert_eq!(output["firstName"], json!("John"));
    assert_eq!(output["lastName"], json!("Doe"));
}

// === Try-Catch: Retry inline policy ===

#[tokio::test]
async fn test_runner_emit_structured_event() {
    let yaml_str = r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: emit-structured
  version: '0.1.0'
do:
  - emitOrder:
      emit:
        event:
          with:
            source: https://petstore.com
            type: com.petstore.order.placed.v1
            data:
              client:
                firstName: Cruella
                lastName: de Vil
              items:
                - breed: dalmatian
                  quantity: 101
  - setResult:
      set:
        emitted: true
"#;
    let output = run_workflow_yaml(&yaml_str, json!({})).await.unwrap();
    // Emit returns input unchanged, then set adds emitted field
    assert_eq!(output["emitted"], json!(true));
}

// === Switch: then goto continues at specific task ===

#[tokio::test]
async fn test_runner_emit_with_source_and_type() {
    let yaml_str = r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: emit-source-type
  version: '0.1.0'
do:
  - emitOrder:
      emit:
        event:
          with:
            source: '${ "https://" + .domain + "/orders" }'
            type: com.petstore.order.placed.v1
            data:
              orderId: "${ .orderId }"
  - setResult:
      set:
        emitted: true
"#;
    let runner = WorkflowRunner::new(serde_yaml::from_str(&yaml_str).unwrap()).unwrap();

    let output = runner
        .run(json!({"domain": "petstore.com", "orderId": "12345"}))
        .await
        .unwrap();
    assert_eq!(output["emitted"], json!(true));
}

// === Wait with ISO8601 duration in different formats ===

#[tokio::test]
async fn test_runner_emit_multiple_events() {
    let yaml_str = r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: emit-multiple
  version: '0.1.0'
do:
  - emitFirst:
      emit:
        event:
          with:
            source: https://test.com
            type: com.test.first.v1
            data:
              id: 1
  - emitSecond:
      emit:
        event:
          with:
            source: https://test.com
            type: com.test.second.v1
            data:
              id: 2
  - setResult:
      set:
        done: true
"#;
    let output = run_workflow_yaml(&yaml_str, json!({})).await.unwrap();
    assert_eq!(output["done"], json!(true));
}

// === Do: then:end ends only current do level ===

#[tokio::test]
async fn test_runner_emit_with_data_expr_v2() {
    let yaml_str = r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: emit-data-expr-v2
  version: '0.1.0'
do:
  - emitResult:
      emit:
        event:
          type: resultEvent
          data: "${ . }"
  - done:
      set:
        emitted: true
"#;
    let output = run_workflow_yaml(&yaml_str, json!({"value": 42}))
        .await
        .unwrap();
    assert_eq!(output["emitted"], json!(true));
}

// === Try-catch: retry exhausted propagates error ===

#[tokio::test]
async fn test_runner_emit_doctor_data() {
    // Matches Java SDK's emit-doctor.yaml - emit with data expression
    let yaml_str = r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: emit-doctor
  version: '0.1.0'
do:
  - emitEvent:
      emit:
        event:
          with:
            source: https://hospital.com
            type: com.fake-hospital.vitals.measurements.temperature
            data:
              temperature: '${.temperature}'
"#;
    let output = run_workflow_yaml(&yaml_str, json!({"temperature": 38.5}))
        .await
        .unwrap();
    // Emit task returns the input unchanged
    assert_eq!(output["temperature"], json!(38.5));
}

#[tokio::test]
async fn test_runner_emit_with_data_and_type() {
    // Emit event with specific type and data
    let yaml_str = r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: emit-data-type
  version: '0.1.0'
do:
  - emitEvent:
      emit:
        event:
          with:
            type: com.example.greeting
            data: '${ .message }'
  - afterEmit:
      set:
        done: true
"#;
    let output = run_workflow_yaml(&yaml_str, json!({"message": "hello"}))
        .await
        .unwrap();
    // Emit doesn't change output, next task runs
    assert_eq!(output["done"], json!(true));
}

// === Secret missing error test ===

// === Emit source resolution (ported from Java SDK's EmitExecutorTest) ===

const APP_ID: &str = "test-app";

/// Builds a workflow with a single emit task of the given type
fn emit_workflow(name: &str, event_type: Option<&str>) -> WorkflowDefinition {
    let with = match event_type {
        Some(t) => format!("type: {}", t),
        None => "data:\n              message: no-type".to_string(),
    };
    let yaml = format!(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: {}
  version: '0.1.0'
do:
  - emitEvent:
      emit:
        event:
          with:
            {}
"#,
        name, with
    );
    serde_yaml::from_str(&yaml).unwrap()
}

/// Runs an emit workflow wired to an in-memory bus and returns the emitted events
async fn run_emit_and_collect(
    workflow: WorkflowDefinition,
    configure: impl FnOnce(crate::runner::WorkflowRunner) -> crate::runner::WorkflowRunner,
) -> Vec<crate::events::CloudEvent> {
    use crate::events::{EventBus, InMemoryEventBus};

    let bus = Arc::new(InMemoryEventBus::new());
    let mut subscription = bus.subscribe_all().await;
    let runner = configure(
        WorkflowRunner::new(workflow)
            .unwrap()
            .with_event_bus(bus.clone()),
    );
    runner.run(json!({})).await.unwrap();
    // Give the publish a moment to propagate, then drain the subscription
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    let mut events = Vec::new();
    while let Ok(Some(event)) = tokio::time::timeout(
        std::time::Duration::from_millis(5),
        bus.recv(&mut subscription),
    )
    .await
    {
        if !crate::event_matching::is_lifecycle_event(&event) {
            events.push(event);
        }
    }
    events
}

#[tokio::test]
async fn test_emit_missing_type_fails() {
    // Java EmitExecutorTest.whenMissingType_throwsIllegalArgumentException
    let workflow = emit_workflow("emit-no-type", None);
    let bus = Arc::new(crate::events::InMemoryEventBus::new());
    let runner = WorkflowRunner::new(workflow).unwrap().with_event_bus(bus);
    let error = runner.run(json!({})).await.unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Type is required for emitting events"),
        "unexpected error: {}",
        error
    );
}

#[tokio::test]
async fn test_emit_type_only_default_source() {
    // Java EmitExecutorTest.whenTypeOnly_sourceCombinesApplicationIdAndDefinitionId
    let workflow = emit_workflow("emit-source-resolver", Some("org.example.event"));
    let events = run_emit_and_collect(workflow, |runner| runner.with_application_id(APP_ID)).await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_type, "org.example.event");
    assert_eq!(
        events[0].source.as_deref(),
        Some("/test-app/test/emit-source-resolver/0.1.0")
    );
}

#[tokio::test]
async fn test_emit_app_default_source_overrides_computed() {
    // Java EmitExecutorTest.whenAppHasDefaultEventSource_itOverridesCalculatedDefault
    let workflow = emit_workflow("emit-app-default", Some("org.example.event"));
    let events = run_emit_and_collect(workflow, |runner| {
        runner
            .with_application_id(APP_ID)
            .with_default_event_source("my.custom.source")
    })
    .await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].source.as_deref(), Some("my.custom.source"));
}

#[tokio::test]
async fn test_emit_explicit_source_takes_precedence() {
    // Java EmitExecutorTest.whenExplicitSourceInEventDefinition_itTakesPrecedenceOverAllDefaults
    let yaml = r#"
document:
  dsl: '1.0.3'
  namespace: my.ns
  name: emit-explicit-source
  version: '1.2.3'
do:
  - emitEvent:
      emit:
        event:
          with:
            type: org.example.event
            source: explicit/source
"#;
    let workflow: WorkflowDefinition = serde_yaml::from_str(yaml).unwrap();
    let events = run_emit_and_collect(workflow, |runner| {
        runner
            .with_default_event_source("app.source")
            .with_emit_source_resolver(|doc| format!("apps/{}", doc.name))
    })
    .await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].source.as_deref(), Some("explicit/source"));
}

#[tokio::test]
async fn test_emit_source_resolver_from_workflow_context() {
    // Java EmitExecutorTest.whenDefaultEventSourceIsResolver_uriIsResolvedFromWorkflowContext
    let workflow = emit_workflow("emit-resolver-default", Some("org.example.event"));
    let events = run_emit_and_collect(workflow, |runner| {
        runner.with_emit_source_resolver(|doc| format!("apps/{}", doc.name))
    })
    .await;
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].source.as_deref(),
        Some("apps/emit-resolver-default")
    );
}

#[tokio::test]
async fn test_emit_default_source_from_yaml() {
    // Java EmitExecutorTest.whenWorkflowIsLoadedFromYaml_sourceCombinesApplicationIdAndDefinitionId
    let yaml_str = std::fs::read_to_string(testdata("emit_default_source.yaml")).unwrap();
    let workflow: WorkflowDefinition = serde_yaml::from_str(&yaml_str).unwrap();
    let events = run_emit_and_collect(workflow, |runner| runner.with_application_id(APP_ID)).await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_type, "com.test.default.source");
    assert_eq!(
        events[0].source.as_deref(),
        Some("/test-app/test/emit-default-source/0.1.0")
    );
    // CloudEvent mandatory metadata is populated
    assert!(events[0].attributes.contains_key("time"));
    let id = events[0].attributes.get("id").and_then(|v| v.as_str());
    assert!(id.is_some_and(|s| !s.is_empty()));
}

#[tokio::test]
async fn test_emit_time_defaults_to_now() {
    // Java EmitExecutorTest.whenTimeIsNotSpecified_defaultsToNow
    let workflow = emit_workflow("emit-time-default", Some("org.example.event"));
    let before = chrono::Utc::now();
    let events = run_emit_and_collect(workflow, |runner| runner).await;
    let after = chrono::Utc::now();
    assert_eq!(events.len(), 1);
    let time = events[0]
        .attributes
        .get("time")
        .and_then(|v| v.as_str())
        .expect("time attribute");
    let parsed = chrono::DateTime::parse_from_rfc3339(time).expect("valid RFC3339 time");
    assert!(parsed >= before - chrono::Duration::seconds(1));
    assert!(parsed <= after + chrono::Duration::seconds(1));
}

#[tokio::test]
async fn test_emit_id_auto_generated() {
    // Java EmitExecutorTest.whenIdIsNotSpecified_autoGeneratedIdIsSet
    let workflow = emit_workflow("emit-id-default", Some("org.example.event"));
    let events = run_emit_and_collect(workflow, |runner| runner).await;
    assert_eq!(events.len(), 1);
    let id = events[0]
        .attributes
        .get("id")
        .and_then(|v| v.as_str())
        .expect("id attribute");
    assert!(!id.is_empty());
}
