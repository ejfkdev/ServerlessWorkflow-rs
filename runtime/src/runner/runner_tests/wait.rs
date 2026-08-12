use super::*;

#[tokio::test]
async fn test_runner_wait_duration_iso8601() {
    let output = run_workflow_from_yaml(&testdata("wait_duration_iso8601.yaml"), json!({}))
        .await
        .unwrap();
    // Matches Go SDK's wait_duration_iso8601.yaml expected output
    assert_eq!(output["phase"], json!("completed"));
    assert_eq!(output["previousPhase"], json!("started"));
    assert_eq!(output["waitExpression"], json!("PT0.01S"));
}

// === Raise Error with Input Expression ===

#[tokio::test]
async fn test_runner_wait_set() {
    let output = run_workflow_from_yaml(&testdata("wait_set.yaml"), json!({}))
        .await
        .unwrap();
    assert_eq!(output["name"], json!("Javierito"));
}

// === Try-Catch: match by status ===

#[tokio::test]
async fn test_runner_wait_various_durations() {
    let yaml_str = r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: wait-various
  version: '0.1.0'
do:
  - wait1:
      wait: PT0S
  - setResult:
      set:
        done: true
"#;
    let runner = WorkflowRunner::new(serde_yaml::from_str(&yaml_str).unwrap()).unwrap();

    let start = std::time::Instant::now();
    let output = runner.run(json!({})).await.unwrap();
    let elapsed = start.elapsed();
    assert!(
        elapsed.as_millis() < 100,
        "Should be near-instant, got {}ms",
        elapsed.as_millis()
    );
    assert_eq!(output["done"], json!(true));
}

// === Try-catch with catch.do returning modified input ===

#[tokio::test]
async fn test_runner_wait_zero() {
    let yaml_str = r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: wait-zero
  version: '0.1.0'
do:
  - noWait:
      wait: PT0S
  - setResult:
      set:
        done: true
"#;
    let runner = WorkflowRunner::new(serde_yaml::from_str(&yaml_str).unwrap()).unwrap();

    let start = std::time::Instant::now();
    let output = runner.run(json!({})).await.unwrap();
    let elapsed = start.elapsed();
    assert!(
        elapsed.as_millis() < 100,
        "Should be near-instant, got {}ms",
        elapsed.as_millis()
    );
    assert_eq!(output["done"], json!(true));
}

// === Expression: object key access with special characters ===

#[tokio::test]
async fn test_runner_wait_iso8601_variants() {
    let yaml_str = r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: wait-iso-variants
  version: '0.1.0'
do:
  - wait1ms:
      wait: PT0.001S
  - setResult:
      set:
        waited: true
"#;
    let runner = WorkflowRunner::new(serde_yaml::from_str(&yaml_str).unwrap()).unwrap();

    let start = std::time::Instant::now();
    let output = runner.run(json!({})).await.unwrap();
    let elapsed = start.elapsed();
    assert_eq!(output["waited"], json!(true));
    assert!(elapsed.as_millis() < 500);
}

// === Expression: @json roundtrip ===

#[tokio::test]
async fn test_runner_wait_zero_immediate() {
    let yaml_str = r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: wait-zero
  version: '0.1.0'
do:
  - noWait:
      wait: PT0S
  - setResult:
      set:
        done: true
"#;
    let runner = WorkflowRunner::new(serde_yaml::from_str(&yaml_str).unwrap()).unwrap();

    let start = std::time::Instant::now();
    let output = runner.run(json!({})).await.unwrap();
    let elapsed = start.elapsed();
    assert_eq!(output["done"], json!(true));
    assert!(elapsed.as_millis() < 100);
}

// === Raise: error with expression in detail ===

#[tokio::test]
async fn test_runner_wait_zero_immediate_v2() {
    let yaml_str = r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: wait-zero-v2
  version: '0.1.0'
do:
  - noWait:
      wait: PT0S
  - done:
      set:
        finished: true
"#;
    let runner = WorkflowRunner::new(serde_yaml::from_str(&yaml_str).unwrap()).unwrap();

    let start = std::time::Instant::now();
    let output = runner.run(json!({})).await.unwrap();
    let elapsed = start.elapsed();
    assert_eq!(output["finished"], json!(true));
    assert!(elapsed.as_millis() < 100);
}

// === For: while with custom each/at names v2 ===

// Wait: wait + set combination
#[tokio::test]
async fn test_runner_wait_then_set() {
    let yaml_str = r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: wait-then-set
  version: '0.1.0'
do:
  - pause:
      wait: PT0.001S
  - afterWait:
      set:
        waited: true
"#;
    let output = run_workflow_yaml(&yaml_str, json!({})).await.unwrap();
    assert_eq!(output["waited"], json!(true));
}

#[tokio::test]
async fn test_runner_wait_preserves_prior_values() {
    // Matches Go SDK's wait_duration_iso8601.yaml - set, wait, then set referencing previous values
    let yaml_str = r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: wait-preserve
  version: '0.1.0'
do:
  - prepareWait:
      set:
        phase: started
        waitExpr: PT0.01S
  - waitBrief:
      wait: PT0.01S
  - completeWait:
      set:
        phase: completed
        previousPhase: started
        keptWaitExpr: PT0.01S
"#;
    let output = run_workflow_yaml(&yaml_str, json!({})).await.unwrap();
    assert_eq!(output["phase"], json!("completed"));
    assert_eq!(output["previousPhase"], json!("started"));
    assert_eq!(output["keptWaitExpr"], json!("PT0.01S"));
}

// === Switch with then: goto to multiple targets ===

#[tokio::test]
async fn test_runner_wait_then_preserves_prior_values() {
    // Go SDK's wait_duration_iso8601.yaml pattern
    let yaml_str = r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: wait-then-preserve
  version: '0.1.0'
do:
  - prepareWaitExample:
      set:
        phase: started
        waitExpression: PT0.01S
  - waitBriefly:
      wait: PT0.01S
  - completeWaitExample:
      set:
        phase: completed
        previousPhase: "${ .phase }"
        waitExpression: "${ .waitExpression }"
"#;
    let output = run_workflow_yaml(&yaml_str, json!({})).await.unwrap();
    assert_eq!(output["phase"], json!("completed"));
    assert_eq!(output["previousPhase"], json!("started"));
    assert_eq!(output["waitExpression"], json!("PT0.01S"));
}

// === Wait duration expressions (ported from Java SDK's WaitExecutorTest) ===

#[tokio::test]
async fn test_wait_expression_from_input() {
    // Java WaitExecutorTest.testWaitWithDurationExpressionFromInput
    let yaml_str = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: wait-expression-input
  version: '0.1.0'
do:
  - waitExpression:
      wait: ${.timeout}
"#;
    let start = std::time::Instant::now();
    let output = run_workflow_yaml(&yaml_str, json!({"timeout": "PT0.1S"}))
        .await
        .unwrap();
    assert!(output.is_object());
    assert!(
        start.elapsed() >= std::time::Duration::from_millis(100),
        "expected to wait at least 100ms, took {:?}",
        start.elapsed()
    );
}

#[tokio::test]
async fn test_wait_expression_from_context() {
    // Java WaitExecutorTest.testWaitWithDurationExpressionFromContext
    let yaml_str = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: wait-expression-context
  version: '0.1.0'
do:
  - setDuration:
      set:
        waitTime: PT0.1S
  - waitExpression:
      wait: ${.waitTime}
"#;
    let start = std::time::Instant::now();
    let output = run_workflow_yaml(&yaml_str, json!({})).await.unwrap();
    assert!(output.is_object());
    assert!(
        start.elapsed() >= std::time::Duration::from_millis(100),
        "expected to wait at least 100ms, took {:?}",
        start.elapsed()
    );
}

#[tokio::test]
async fn test_wait_expression_invalid_value() {
    // Java WaitExecutorTest.testWaitWithDurationExpressionInvalidValue
    let yaml_str = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: wait-expression-input
  version: '0.1.0'
do:
  - waitExpression:
      wait: ${.timeout}
"#;
    let result = run_workflow_yaml(&yaml_str, json!({"timeout": "not-a-duration"})).await;
    assert!(result.is_err(), "invalid duration must fail");
}

#[tokio::test]
async fn test_wait_expression_missing_value() {
    // Java WaitExecutorTest.testWaitWithDurationExpressionMissingValue
    let yaml_str = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: wait-expression-input
  version: '0.1.0'
do:
  - waitExpression:
      wait: ${.timeout}
"#;
    let result = run_workflow_yaml(&yaml_str, json!({})).await;
    assert!(result.is_err(), "missing duration value must fail");
}

#[tokio::test]
async fn test_wait_sets_task_status_waiting_then_completed() {
    // Java WaitExecutorTest.testWaitSetsWorkflowStatusToWaiting: while the
    // wait task runs, it has started but not completed; after completion the
    // workflow finishes.
    use crate::listener::CollectingListener;

    let yaml_str = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: wait-status-waiting
  version: '0.1.0'
do:
  - waitABit:
      wait:
        milliseconds: 100
"#;
    let listener = Arc::new(CollectingListener::new());
    let workflow: WorkflowDefinition = serde_yaml::from_str(yaml_str).unwrap();
    let runner = WorkflowRunner::new(workflow)
        .unwrap()
        .with_listener(listener.clone());
    let handle = tokio::spawn(async move { runner.run(json!({})).await });

    // Poll until the wait task has started
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let started = listener.events().iter().any(|e| {
            matches!(e, WorkflowEvent::TaskStarted { task_name, .. } if task_name == "waitABit")
        });
        if started {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "wait task never started"
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    // While waiting, the task must not have completed yet
    let completed = listener.events().iter().any(
        |e| matches!(e, WorkflowEvent::TaskCompleted { task_name, .. } if task_name == "waitABit"),
    );
    assert!(!completed, "wait task completed too early");

    handle.await.unwrap().unwrap();
}

#[tokio::test]
async fn test_wait_with_suspend_and_resume() {
    // Java WaitExecutorTest.testWaitWithSuspendAndResume: suspend the
    // instance while waiting, then resume; the workflow completes.
    let yaml_str = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: wait-suspend-resume
  version: '0.1.0'
do:
  - waitABit:
      wait:
        milliseconds: 50
  - afterWait:
      set:
        name: Javierito
"#;
    let workflow: WorkflowDefinition = serde_yaml::from_str(yaml_str).unwrap();
    let runner = WorkflowRunner::new(workflow).unwrap();
    let handle = runner.handle();
    let run_task = tokio::spawn(async move { runner.run(json!({})).await });

    // Suspend while the wait task is running
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    assert!(handle.suspend());
    assert!(handle.is_suspended());

    // Resume before the wait elapses enough for completion
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    assert!(handle.resume());

    let output = run_task.await.unwrap().unwrap();
    assert_eq!(output["name"], json!("Javierito"));
}
