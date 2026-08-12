//! Builder tests — ported from sdk-typescript tests/builders/*.spec.ts

use serde_json::{json, Value};
use std::collections::HashMap;
use swf_builders::services::task::TaskDefinitionBuilder;
use swf_builders::WorkflowBuilder;
use swf_core::models::call::CallTaskDefinition;
use swf_core::models::task::TaskDefinition;
use swf_core::models::workflow::WorkflowDefinition;

fn unwrap_call(task: &TaskDefinition) -> &CallTaskDefinition {
    match task {
        TaskDefinition::Call(call) => call,
        other => panic!("expected a call task, got {:?}", other),
    }
}

// ===========================================================================
// Workflow builder — ported from workflow-builder.spec.ts
// ===========================================================================

#[test]
fn test_workflow_builder_fluent_api() {
    let workflow = WorkflowBuilder::new()
        .use_dsl("1.0.3")
        .with_namespace("test")
        .with_name("builder-workflow")
        .with_version("0.1.0")
        .do_("initialize", |t| {
            t.set().put("foo", json!("bar"));
        })
        .build();

    assert_eq!(workflow.document.dsl, "1.0.3");
    assert_eq!(workflow.document.namespace, "test");
    assert_eq!(workflow.document.name, "builder-workflow");
    assert_eq!(workflow.document.version, "0.1.0");
    assert!(workflow.do_.contains_key(&"initialize".to_string()));
}

#[test]
fn test_workflow_builder_complex_with_authentications() {
    // TS: 'should build a complex workflow with fluent api' — use block with
    // basic/bearer/oauth2 authentication policies
    let workflow = WorkflowBuilder::new()
        .use_dsl("1.0.3")
        .with_name("complex-workflow")
        .use_authentication("basicAuth", |a| {
            a.basic().with_username("john").with_password("secret");
        })
        .use_authentication("bearerAuth", |a| {
            a.bearer().with_token("token-123");
        })
        .use_authentication("oauth2Auth", |a| {
            a.oauth2()
                .with_authority("https://auth.example.com")
                .with_grant("client_credentials")
                .with_client_id("client-1")
                .with_client_secret("secret-1");
        })
        .do_("step1", |t| {
            t.set().put("done", json!(true));
        })
        .build();

    let use_ = workflow.use_.expect("use block should be set");
    let authentications = use_.authentications.expect("authentications should be set");
    assert_eq!(authentications.len(), 3);
    assert!(authentications.contains_key("basicAuth"));
    assert!(authentications.contains_key("bearerAuth"));
    assert!(authentications.contains_key("oauth2Auth"));
}

#[test]
fn test_workflow_builder_with_input() {
    // TS: 'should build with input' — builder seeded with an existing model
    let yaml = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: input-workflow
  version: '0.1.0'
do:
  - step1:
      set:
        foo: bar
"#;
    let base: WorkflowDefinition = serde_yaml::from_str(yaml).unwrap();
    let workflow = WorkflowBuilder::from_definition(base).build();
    assert_eq!(workflow.document.name, "input-workflow");
    assert!(workflow.do_.contains_key(&"step1".to_string()));
}

#[test]
fn test_workflow_builder_invalid_fails_validation() {
    // TS: 'should throw when invalid' — an empty workflow fails validation
    let result = WorkflowBuilder::new().try_build();
    assert!(result.is_err(), "empty workflow must be invalid");
    let errors = result.unwrap_err();
    assert!(!errors.errors.is_empty());
}

#[test]
fn test_workflow_builder_unvalidated_build_succeeds() {
    // TS: 'should not throw when validation is disabled'
    let workflow = WorkflowBuilder::new().build();
    assert!(workflow.document.name.is_empty());
}

// ===========================================================================
// CallHTTP builder — ported from call-http-builder.spec.ts
// ===========================================================================

#[test]
fn test_call_http_builder_fluent_api() {
    let endpoint = "https://open-workflow-specification.org";
    let method = "get";
    let mut builder = TaskDefinitionBuilder::new();
    builder.call_http(method, endpoint);
    let task = builder.build();

    match unwrap_call(&task) {
        CallTaskDefinition::HTTP(http) => {
            assert_eq!(http.call, "http");
            assert_eq!(http.with.method, "get");
            match &http.with.endpoint {
                swf_core::models::resource::OneOfEndpointDefinitionOrUri::Uri(uri) => {
                    assert_eq!(uri, endpoint)
                }
                other => panic!("expected a URI endpoint, got {:?}", other),
            }
        }
        other => panic!("expected an HTTP call, got {:?}", other),
    }
}

#[test]
fn test_call_http_builder_with_input() {
    // TS: 'should build with input' — definition hydrated from plain data
    let data = json!({
        "call": "http",
        "with": {
            "endpoint": "https://open-workflow-specification.org",
            "method": "get"
        }
    });
    let call: CallTaskDefinition = serde_json::from_value(data).unwrap();
    match call {
        CallTaskDefinition::HTTP(http) => {
            assert_eq!(http.call, "http");
            assert_eq!(http.with.method, "get");
        }
        other => panic!("expected an HTTP call, got {:?}", other),
    }
}

#[test]
fn test_call_http_invalid_fails_validation() {
    // TS: 'should throw when invalid' — an HTTP call without method/endpoint
    // fails DSL validation within a workflow
    let yaml = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: invalid-http
  version: '0.1.0'
do:
  - badCall:
      call: http
      with:
        method: ''
        endpoint: ''
"#;
    let workflow: WorkflowDefinition = serde_yaml::from_str(yaml).unwrap();
    let result = swf_core::validation::validate_workflow(&workflow);
    assert!(
        !result.is_valid(),
        "HTTP call without method must be invalid"
    );
}

#[test]
fn test_call_http_unvalidated_build() {
    // TS: 'should not throw when validation is disabled'
    let mut builder = TaskDefinitionBuilder::new();
    builder.call_http("", "");
    let task = builder.build();
    assert!(matches!(unwrap_call(&task), CallTaskDefinition::HTTP(_)));
}

// ===========================================================================
// CallGRPC builder — ported from call-grpc-builder.spec.ts
// ===========================================================================

#[test]
fn test_call_grpc_builder_fluent_api() {
    let service = "MyService";
    let method = "MyMethod";
    let mut builder = TaskDefinitionBuilder::new();
    builder
        .call_grpc("http://proto.com", service, method)
        .with_host("Host");
    let task = builder.build();

    match unwrap_call(&task) {
        CallTaskDefinition::GRPC(grpc) => {
            assert_eq!(grpc.call, "grpc");
            assert_eq!(grpc.with.service.name, service);
            assert_eq!(grpc.with.service.host, "Host");
            assert_eq!(grpc.with.method, method);
        }
        other => panic!("expected a GRPC call, got {:?}", other),
    }
}

#[test]
fn test_call_grpc_builder_with_input() {
    let data = json!({
        "call": "grpc",
        "with": {
            "proto": {"name": "foo", "endpoint": "http://proto.com"},
            "service": {"name": "MyService", "host": "Host"},
            "method": "MyMethod"
        }
    });
    let call: CallTaskDefinition = serde_json::from_value(data).unwrap();
    match call {
        CallTaskDefinition::GRPC(grpc) => {
            assert_eq!(grpc.with.service.name, "MyService");
            assert_eq!(grpc.with.method, "MyMethod");
        }
        other => panic!("expected a GRPC call, got {:?}", other),
    }
}

#[test]
fn test_call_grpc_invalid_fails_validation() {
    let yaml = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: invalid-grpc
  version: '0.1.0'
do:
  - badCall:
      call: grpc
      with:
        proto:
          name: foo
          endpoint: http://proto.com
        service:
          name: ''
          host: ''
        method: ''
"#;
    let workflow: WorkflowDefinition = serde_yaml::from_str(yaml).unwrap();
    let result = swf_core::validation::validate_workflow(&workflow);
    assert!(
        !result.is_valid(),
        "GRPC call without service/method must be invalid"
    );
}

#[test]
fn test_call_grpc_unvalidated_build() {
    let mut builder = TaskDefinitionBuilder::new();
    builder.call_grpc("http://proto.com", "", "");
    let task = builder.build();
    assert!(matches!(unwrap_call(&task), CallTaskDefinition::GRPC(_)));
}

// ===========================================================================
// CallAsyncAPI builder — ported from call-async-api-builder.spec.ts
// ===========================================================================

#[test]
fn test_call_asyncapi_builder_fluent_api() {
    let mut builder = TaskDefinitionBuilder::new();
    builder
        .call_asyncapi("https://example.com/asyncapi.yaml")
        .with_channel("orders")
        .with_operation("publishOrder");
    let task = builder.build();

    match unwrap_call(&task) {
        CallTaskDefinition::AsyncAPI(asyncapi) => {
            assert_eq!(asyncapi.call, "asyncapi");
            assert_eq!(asyncapi.with.channel.as_deref(), Some("orders"));
            assert_eq!(asyncapi.with.operation.as_deref(), Some("publishOrder"));
        }
        other => panic!("expected an AsyncAPI call, got {:?}", other),
    }
}

#[test]
fn test_call_asyncapi_builder_with_input() {
    // TS fixture: subscription.consume.until expression
    let data = json!({
        "call": "asyncapi",
        "with": {
            "document": {"endpoint": "https://example.com/asyncapi.yaml"},
            "channel": "orders",
            "subscription": {"consume": {"until": "${ .condition }"}}
        }
    });
    let call: CallTaskDefinition = serde_json::from_value(data).unwrap();
    match call {
        CallTaskDefinition::AsyncAPI(asyncapi) => {
            assert_eq!(asyncapi.with.channel.as_deref(), Some("orders"));
            assert!(asyncapi.with.subscription.is_some());
        }
        other => panic!("expected an AsyncAPI call, got {:?}", other),
    }
}

#[test]
fn test_call_asyncapi_invalid_fails_validation() {
    let yaml = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: invalid-asyncapi
  version: '0.1.0'
do:
  - badCall:
      call: asyncapi
      with:
        document:
          endpoint: https://example.com/asyncapi.yaml
        protocol: unsupported-protocol
"#;
    let workflow: WorkflowDefinition = serde_yaml::from_str(yaml).unwrap();
    let result = swf_core::validation::validate_workflow(&workflow);
    assert!(
        !result.is_valid(),
        "AsyncAPI call with unsupported protocol must be invalid"
    );
}

#[test]
fn test_call_asyncapi_unvalidated_build() {
    let mut builder = TaskDefinitionBuilder::new();
    builder.call_asyncapi("https://example.com/asyncapi.yaml");
    let task = builder.build();
    assert!(matches!(
        unwrap_call(&task),
        CallTaskDefinition::AsyncAPI(_)
    ));
}

// ===========================================================================
// CallFunction builder — ported from call-function-builder.spec.ts
// ===========================================================================

#[test]
fn test_call_function_builder_fluent_api() {
    let mut builder = TaskDefinitionBuilder::new();
    builder.call("myFunction");
    let task = builder.build();
    match unwrap_call(&task) {
        // In the DSL, a function call carries the function name in `call`
        CallTaskDefinition::Function(function) => {
            assert_eq!(function.call, "myFunction");
        }
        other => panic!("expected a function call, got {:?}", other),
    }
}

#[test]
fn test_call_function_builder_with_input() {
    let data = json!({"call": "myFunction"});
    let call: CallTaskDefinition = serde_json::from_value(data).unwrap();
    match call {
        CallTaskDefinition::Function(function) => {
            assert_eq!(function.call, "myFunction");
        }
        other => panic!("expected a function call, got {:?}", other),
    }
}

#[test]
fn test_call_function_builder_with_arguments() {
    let mut arguments: HashMap<String, Value> = HashMap::new();
    arguments.insert("orderId".to_string(), json!("order-1"));
    let mut builder = TaskDefinitionBuilder::new();
    builder.call("myFunction").with_arguments(arguments);
    let task = builder.build();
    match unwrap_call(&task) {
        CallTaskDefinition::Function(function) => {
            let args = function.with.as_ref().expect("arguments should be set");
            assert_eq!(args.get("orderId"), Some(&json!("order-1")));
        }
        other => panic!("expected a function call, got {:?}", other),
    }
}

#[test]
fn test_call_function_builder_with_input_and_arguments() {
    let mut arguments: HashMap<String, Value> = HashMap::new();
    arguments.insert("orderId".to_string(), json!("order-1"));
    let mut builder = TaskDefinitionBuilder::new();
    builder.call("myFunction").with_arguments(arguments);
    let task = builder.build();
    match unwrap_call(&task) {
        CallTaskDefinition::Function(function) => {
            assert_eq!(function.call, "myFunction");
            assert!(function.with.is_some());
        }
        other => panic!("expected a function call, got {:?}", other),
    }
}

#[test]
fn test_call_function_invalid_fails_validation() {
    let mut builder = TaskDefinitionBuilder::new();
    builder.call("");
    let task = builder.build();
    let mut workflow = WorkflowDefinition::default();
    workflow.document.namespace = "test".to_string();
    workflow.document.name = "invalid-function".to_string();
    workflow.document.version = "0.1.0".to_string();
    workflow.do_.add("badCall".to_string(), task);
    let result = swf_core::validation::validate_workflow(&workflow);
    assert!(
        !result.is_valid(),
        "function call without a function name must be invalid"
    );
}

#[test]
fn test_call_function_unvalidated_build() {
    let mut builder = TaskDefinitionBuilder::new();
    builder.call("");
    let task = builder.build();
    assert!(matches!(
        unwrap_call(&task),
        CallTaskDefinition::Function(_)
    ));
}
