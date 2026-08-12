//! Lifecycle event tests — ported from Java SDK's LifeCycleEventsTest

use super::*;

/// Collects lifecycle CloudEvents published to the bus while a workflow runs
async fn collect_lifecycle_events(
    bus: &crate::events::SharedEventBus,
    workflow: WorkflowDefinition,
    configure: impl FnOnce(crate::runner::WorkflowRunner) -> crate::runner::WorkflowRunner,
) -> Vec<crate::events::CloudEvent> {
    let mut subscription = bus.subscribe_all().await;
    let runner = configure(
        WorkflowRunner::new(workflow)
            .unwrap()
            .with_event_bus(bus.clone()),
    );
    let _ = runner.run(json!({})).await;
    // Give async lifecycle publications a moment to propagate
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let mut events = Vec::new();
    while let Ok(Some(event)) = tokio::time::timeout(
        std::time::Duration::from_millis(5),
        bus.recv(&mut subscription),
    )
    .await
    {
        events.push(event);
    }
    events
}

#[tokio::test]
async fn test_lifecycle_simple_workflow_events() {
    // Java LifeCycleEventsTest.simpleWorkflow: workflow.started, task.started,
    // task.completed and workflow.completed lifecycle events are published.
    let bus: crate::events::SharedEventBus = Arc::new(crate::events::InMemoryEventBus::new());
    let workflow: WorkflowDefinition = serde_yaml::from_str(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: lifecycle-simple
  version: '0.1.0'
do:
  - greet:
      set:
        hello: world
"#,
    )
    .unwrap();

    let events = collect_lifecycle_events(&bus, workflow, |runner| runner).await;

    let has = |event_type: &str| events.iter().any(|e| e.event_type == event_type);
    assert!(has(crate::listener::WorkflowEvent::WORKFLOW_STARTED_TYPE));
    assert!(has(crate::listener::WorkflowEvent::TASK_STARTED_TYPE));
    assert!(has(crate::listener::WorkflowEvent::TASK_COMPLETED_TYPE));
    assert!(has(crate::listener::WorkflowEvent::WORKFLOW_COMPLETED_TYPE));

    // The workflow.completed event carries the final output
    let completed = events
        .iter()
        .find(|e| e.event_type == crate::listener::WorkflowEvent::WORKFLOW_COMPLETED_TYPE)
        .unwrap();
    assert_eq!(completed.data["output"]["hello"], json!("world"));
}

#[tokio::test]
async fn test_lifecycle_suspend_and_resume_events() {
    // Java LifeCycleEventsTest.testSuspendResumeNotWait: suspended and
    // resumed lifecycle events are emitted (and the workflow completes).
    use crate::listener::CollectingListener;

    let listener = Arc::new(CollectingListener::new());
    let workflow: WorkflowDefinition = serde_yaml::from_str(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: lifecycle-suspend
  version: '0.1.0'
do:
  - waitABit:
      wait:
        milliseconds: 30
  - afterWait:
      set:
        name: Javierito
"#,
    )
    .unwrap();

    let runner = WorkflowRunner::new(workflow)
        .unwrap()
        .with_listener(listener.clone());
    let handle = runner.handle();
    let run_task = tokio::spawn(async move { runner.run(json!({})).await });

    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    assert!(handle.suspend());
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    assert!(handle.resume());

    let output = run_task.await.unwrap().unwrap();
    assert_eq!(output["name"], json!("Javierito"));

    let events = listener.events();
    assert!(events
        .iter()
        .any(|e| matches!(e, WorkflowEvent::WorkflowSuspended { .. })));
    assert!(events
        .iter()
        .any(|e| matches!(e, WorkflowEvent::WorkflowResumed { .. })));
    assert!(events
        .iter()
        .any(|e| matches!(e, WorkflowEvent::WorkflowCompleted { .. })));
}

#[tokio::test]
async fn test_lifecycle_cancel_events() {
    // Java LifeCycleEventsTest.testCancel: cancelling the instance emits a
    // workflow.cancelled event and the run fails.
    use crate::listener::CollectingListener;

    let listener = Arc::new(CollectingListener::new());
    let workflow: WorkflowDefinition = serde_yaml::from_str(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: lifecycle-cancel
  version: '0.1.0'
do:
  - waitLong:
      wait:
        seconds: 5
"#,
    )
    .unwrap();

    let runner = WorkflowRunner::new(workflow)
        .unwrap()
        .with_listener(listener.clone());
    let handle = runner.handle();
    let run_task = tokio::spawn(async move { runner.run(json!({})).await });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    handle.cancel();

    let result = tokio::time::timeout(std::time::Duration::from_secs(2), run_task)
        .await
        .expect("cancellation should abort the run promptly")
        .unwrap();
    assert!(result.is_err(), "cancelled workflow must fail");

    let events = listener.events();
    assert!(events
        .iter()
        .any(|e| matches!(e, WorkflowEvent::WorkflowCancelled { .. })));
}

#[tokio::test]
async fn test_lifecycle_suspended_workflow_does_not_complete() {
    // Java LifeCycleEventsTest.testSuspendTimeout: a suspended instance does
    // not complete while suspended.
    let workflow: WorkflowDefinition = serde_yaml::from_str(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: lifecycle-suspend-timeout
  version: '0.1.0'
do:
  - waitABit:
      wait:
        milliseconds: 50
  - afterWait:
      set:
        done: true
"#,
    )
    .unwrap();

    let runner = WorkflowRunner::new(workflow).unwrap();
    let handle = runner.handle();
    let run_task = tokio::spawn(async move { runner.run(json!({})).await });

    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    assert!(handle.suspend());

    // While suspended (and beyond the wait duration) the run must not complete
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    assert!(
        !run_task.is_finished(),
        "suspended workflow must not complete"
    );

    // Resume and let the workflow finish
    assert!(handle.resume());
    let output = run_task.await.unwrap().unwrap();
    assert_eq!(output["done"], json!(true));
}

#[tokio::test]
async fn test_lifecycle_error_faulted_event() {
    // Java LifeCycleEventsTest.testError: a failing workflow emits a
    // workflow.faulted lifecycle event carrying the error.
    let bus: crate::events::SharedEventBus = Arc::new(crate::events::InMemoryEventBus::new());
    let workflow: WorkflowDefinition = serde_yaml::from_str(
        r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: lifecycle-error
  version: '0.1.0'
do:
  - notImplemented:
      raise:
        error:
          type: https://serverlessworkflow.io/spec/1.0.0/errors/not-implemented
          status: 500
          title: Not Implemented
"#,
    )
    .unwrap();

    let events = collect_lifecycle_events(&bus, workflow, |runner| runner).await;

    let faulted = events
        .iter()
        .find(|e| e.event_type == crate::listener::WorkflowEvent::WORKFLOW_FAILED_TYPE)
        .expect("workflow.faulted lifecycle event");
    assert!(faulted.data["error"]["detail"]
        .as_str()
        .unwrap_or_default()
        .contains("Not Implemented"));
}
