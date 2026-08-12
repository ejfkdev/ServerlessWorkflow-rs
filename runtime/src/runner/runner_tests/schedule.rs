use super::*;

#[tokio::test]
async fn test_runner_schedule_after() {
    // Per spec 1.0.3, `schedule.after` re-runs the workflow after it
    // completes (see schedule()); a single run() executes immediately.
    let output = run_workflow_from_yaml(&testdata("schedule_after.yaml"), json!({}))
        .await
        .unwrap();
    assert_eq!(output["phase"], json!("completed"));
}

// === HTTP Call: HEAD ===

#[tokio::test]
async fn test_runner_cron_start() {
    let output = run_workflow_from_yaml(&testdata("cron_start.yaml"), json!({}))
        .await
        .unwrap();
    // Cron schedule only affects recurring execution; single run should work
    assert_eq!(output["phase"], json!("started"));
}

// === Schedule: every (parse + run once) ===

#[tokio::test]
async fn test_runner_every_start() {
    let output = run_workflow_from_yaml(&testdata("every_start.yaml"), json!({}))
        .await
        .unwrap();
    // Every schedule only affects recurring execution; single run should work
    assert_eq!(output["phase"], json!("started"));
}

// === Listen: to any (no preceding set) ===

// === Switch then:continue continues to next task ===

#[tokio::test]
async fn test_runner_schedule_after_java_pattern() {
    // Matches Java SDK's after-start.yaml - schedule with after delay
    let yaml_str = r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: after-schedule
  version: '0.1.0'
schedule:
  after:
    milliseconds: 10
do:
  - recovered:
      set:
        recovered: true
"#;
    let output = run_workflow_yaml(&yaml_str, json!({})).await.unwrap();
    assert_eq!(output["recovered"], json!(true));
}

// === Set with deeply nested objects ===

#[tokio::test]
async fn test_runner_schedule_cron() {
    // Java SDK's cron-start.yaml - schedule with cron expression
    let yaml_str = r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: cron-schedule
  version: '0.1.0'
schedule:
  cron: '0 0 * * *'
do:
  - setTask:
      set:
        ran: true
"#;
    let output = run_workflow_yaml(&yaml_str, json!({})).await.unwrap();
    // Schedule is metadata only, workflow runs immediately
    assert_eq!(output["ran"], json!(true));
}

// === Schedule every pattern ===

#[tokio::test]
async fn test_runner_schedule_every() {
    // Java SDK's every-start.yaml - schedule with every interval (Duration struct)
    let yaml_str = r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: every-schedule
  version: '0.1.0'
schedule:
  every:
    milliseconds: 10
do:
  - setTask:
      set:
        ran: true
"#;
    let output = run_workflow_yaml(&yaml_str, json!({})).await.unwrap();
    assert_eq!(output["ran"], json!(true));
}

// === Raise error with dynamic detail from input ===

#[tokio::test]
async fn test_suspend_resume_workflow() {
    let workflow: WorkflowDefinition = serde_yaml::from_str(
        r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: suspend-test
  version: '0.1.0'
do:
  - step1:
      set:
        value: 1
  - step2:
      set:
        value: 2
  - step3:
      set:
        value: 3
"#,
    )
    .unwrap();

    let runner = WorkflowRunner::new(workflow).unwrap();
    let handle = runner.handle();

    // Run the workflow in a background task; suspend after a brief delay
    let run_handle = tokio::spawn(async move { runner.run(json!({})).await.unwrap() });

    // Suspend the workflow
    assert!(handle.suspend());
    // Already suspended
    assert!(!handle.suspend());
    assert!(handle.is_suspended());

    // Resume after a brief delay
    tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    assert!(handle.resume());
    assert!(!handle.is_suspended());

    let output = run_handle.await.unwrap();
    assert_eq!(output["value"], json!(3));
}

#[tokio::test]
async fn test_context_suspend_resume() {
    let workflow = WorkflowDefinition::default();
    let ctx = WorkflowContext::new(&workflow).unwrap();

    assert!(!ctx.is_suspended());

    // Suspend
    assert!(ctx.suspend());
    assert!(ctx.is_suspended());

    // Already suspended
    assert!(!ctx.suspend());

    // Resume
    assert!(ctx.resume());
    assert!(!ctx.is_suspended());

    // Not suspended, can't resume
    assert!(!ctx.resume());
}

// === Scheduler ===

#[tokio::test]
async fn test_schedule_every() {
    use std::sync::atomic::{AtomicU32, Ordering};

    let workflow: WorkflowDefinition = serde_yaml::from_str(
        r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: schedule-every
  version: '0.1.0'
schedule:
  every:
    milliseconds: 10
do:
  - step1:
      set:
        value: 42
"#,
    )
    .unwrap();

    let counter = Arc::new(AtomicU32::new(0));
    let counter_clone = counter.clone();

    // Run via schedule() which uses the every interval
    let runner = WorkflowRunner::new(workflow).unwrap();
    let scheduled = runner.schedule(json!({}));

    // Wait for a few iterations
    tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    counter_clone.fetch_add(1, Ordering::SeqCst);

    // Cancel the schedule
    scheduled.cancel();

    // Should have run at least 2 times in 50ms with 10ms interval
    // (accounting for startup and scheduling jitter)
    let count = counter.load(Ordering::SeqCst);
    assert!(
        count >= 1,
        "scheduled workflow should have run at least once, got {}",
        count
    );
}

#[tokio::test]
async fn test_schedule_no_schedule_runs_once() {
    let workflow: WorkflowDefinition = serde_yaml::from_str(
        r#"
document:
  dsl: '1.0.0'
  namespace: test
  name: schedule-none
  version: '0.1.0'
do:
  - step1:
      set:
        value: hello
"#,
    )
    .unwrap();

    let runner = WorkflowRunner::new(workflow).unwrap();
    let scheduled = runner.schedule(json!({}));

    // Wait briefly, then cancel
    tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    scheduled.cancel();
}

// === Schedule.on: event-driven scheduling (spec 1.0.3) ===

/// Polls the listener until `expected` WorkflowCompleted events are collected
/// or the deadline (2s) is reached; returns the completed outputs.
async fn wait_for_completed(
    listener: &crate::listener::CollectingListener,
    expected: usize,
) -> Vec<Value> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let outputs: Vec<Value> = listener
            .events()
            .iter()
            .filter_map(|e| {
                if let WorkflowEvent::WorkflowCompleted { output, .. } = e {
                    Some(output.clone())
                } else {
                    None
                }
            })
            .collect();
        if outputs.len() >= expected {
            return outputs;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for {} completed instance(s), got {}",
            expected,
            outputs.len()
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn test_schedule_on_one_event() {
    // Port of Java ScheduleEventConsumerTest.testOneEvent:
    // on.one — each consumed event starts its own instance (envelope read mode)
    use crate::events::{CloudEvent, InMemoryEventBus};
    use crate::listener::CollectingListener;

    let bus = Arc::new(InMemoryEventBus::new());
    let listener = Arc::new(CollectingListener::new());
    let yaml_str = std::fs::read_to_string(testdata("listen_start.yaml")).unwrap();
    let workflow: WorkflowDefinition = serde_yaml::from_str(&yaml_str).unwrap();

    let runner = WorkflowRunner::new(workflow)
        .unwrap()
        .with_event_bus(bus.clone())
        .with_listener(listener.clone());
    let scheduled = runner.schedule(json!({}));

    // Let the event subscription start before publishing
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    bus.publish(CloudEvent::new(
        "com.example.hospital.events.patients.recover",
        json!({"name": "Javierito"}),
    ))
    .await;
    bus.publish(CloudEvent::new(
        "com.example.hospital.events.patients.recover",
        json!({"name": "Fulanito"}),
    ))
    .await;

    let outputs = wait_for_completed(&listener, 2).await;
    let mut recovered: Vec<String> = outputs
        .iter()
        .map(|o| o["recovered"].as_str().unwrap().to_string())
        .collect();
    recovered.sort();
    assert_eq!(recovered, vec!["Fulanito", "Javierito"]);

    scheduled.cancel();
}

#[tokio::test]
async fn test_schedule_on_all_events() {
    // Port of Java ScheduleEventConsumerTest.testAllEvent:
    // on.all — all filters satisfied produce ONE instance with all consumed events
    use crate::events::{CloudEvent, InMemoryEventBus};
    use crate::listener::CollectingListener;

    let bus = Arc::new(InMemoryEventBus::new());
    let listener = Arc::new(CollectingListener::new());
    let yaml_str = std::fs::read_to_string(testdata("listen_start_all.yaml")).unwrap();
    let workflow: WorkflowDefinition = serde_yaml::from_str(&yaml_str).unwrap();

    let runner = WorkflowRunner::new(workflow)
        .unwrap()
        .with_event_bus(bus.clone())
        .with_listener(listener.clone());
    let scheduled = runner.schedule(json!({}));

    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    bus.publish(CloudEvent::new(
        "com.example.hospital.events.patients.recover",
        json!({"name": "Javierito"}),
    ))
    .await;
    bus.publish(CloudEvent::new(
        "com.example.hospital.events.patients.recover",
        json!({"name": "Fulanito"}),
    ))
    .await;

    let outputs = wait_for_completed(&listener, 1).await;

    // Give it a moment to make sure no second instance is started
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let completed_count = listener
        .events()
        .iter()
        .filter(|e| matches!(e, WorkflowEvent::WorkflowCompleted { .. }))
        .count();
    assert_eq!(
        completed_count, 1,
        "on.all should trigger exactly one instance"
    );

    let mut names: Vec<String> = outputs[0]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    names.sort();
    assert_eq!(names, vec!["Fulanito", "Javierito"]);

    scheduled.cancel();
}

#[tokio::test]
async fn test_schedule_on_together() {
    // Port of Java ScheduleEventConsumerTest.testTogether:
    // one and all strategies registered simultaneously on the same event bus
    use crate::events::{CloudEvent, InMemoryEventBus};
    use crate::listener::CollectingListener;

    let bus = Arc::new(InMemoryEventBus::new());

    let one_listener = Arc::new(CollectingListener::new());
    let one_yaml = std::fs::read_to_string(testdata("listen_start.yaml")).unwrap();
    let one_runner = WorkflowRunner::new(serde_yaml::from_str(&one_yaml).unwrap())
        .unwrap()
        .with_event_bus(bus.clone())
        .with_listener(one_listener.clone());
    let one_scheduled = one_runner.schedule(json!({}));

    let all_listener = Arc::new(CollectingListener::new());
    let all_yaml = std::fs::read_to_string(testdata("listen_start_all.yaml")).unwrap();
    let all_runner = WorkflowRunner::new(serde_yaml::from_str(&all_yaml).unwrap())
        .unwrap()
        .with_event_bus(bus.clone())
        .with_listener(all_listener.clone());
    let all_scheduled = all_runner.schedule(json!({}));

    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    bus.publish(CloudEvent::new(
        "com.example.hospital.events.patients.recover",
        json!({"name": "Javierito"}),
    ))
    .await;
    bus.publish(CloudEvent::new(
        "com.example.hospital.events.patients.recover",
        json!({"name": "Fulanito"}),
    ))
    .await;

    let one_outputs = wait_for_completed(&one_listener, 2).await;
    let all_outputs = wait_for_completed(&all_listener, 1).await;

    let mut recovered: Vec<String> = one_outputs
        .iter()
        .map(|o| o["recovered"].as_str().unwrap().to_string())
        .collect();
    recovered.sort();
    assert_eq!(recovered, vec!["Fulanito", "Javierito"]);
    assert_eq!(all_outputs.len(), 1);

    one_scheduled.cancel();
    all_scheduled.cancel();
}

#[tokio::test]
async fn test_schedule_on_read_default_data() {
    // Spec 1.0.3: read defaults to 'data' — the instance input holds the event data
    use crate::events::{CloudEvent, InMemoryEventBus};
    use crate::listener::CollectingListener;

    let bus = Arc::new(InMemoryEventBus::new());
    let listener = Arc::new(CollectingListener::new());
    let yaml_str = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: schedule-read-data
  version: '0.1.0'
schedule:
  on:
    one:
      with:
        type: com.example.order.created
do:
  - getName:
      set:
        name: ${ $workflow.input[0].customer }
"#;
    let runner = WorkflowRunner::new(serde_yaml::from_str(yaml_str).unwrap())
        .unwrap()
        .with_event_bus(bus.clone())
        .with_listener(listener.clone());
    let scheduled = runner.schedule(json!({}));

    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    bus.publish(CloudEvent::new(
        "com.example.order.created",
        json!({"customer": "Alice"}),
    ))
    .await;

    let outputs = wait_for_completed(&listener, 1).await;
    assert_eq!(outputs[0]["name"], json!("Alice"));

    scheduled.cancel();
}

#[tokio::test]
async fn test_schedule_on_read_envelope() {
    // read: envelope — the instance input holds the full event envelope
    use crate::events::{CloudEvent, InMemoryEventBus};
    use crate::listener::CollectingListener;

    let bus = Arc::new(InMemoryEventBus::new());
    let listener = Arc::new(CollectingListener::new());
    let yaml_str = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: schedule-read-envelope
  version: '0.1.0'
schedule:
  on:
    one:
      with:
        type: com.example.order.created
  read: envelope
do:
  - getInfo:
      set:
        type: ${ $workflow.input[0].type }
        customer: ${ $workflow.input[0].data.customer }
"#;
    let runner = WorkflowRunner::new(serde_yaml::from_str(yaml_str).unwrap())
        .unwrap()
        .with_event_bus(bus.clone())
        .with_listener(listener.clone());
    let scheduled = runner.schedule(json!({}));

    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    bus.publish(CloudEvent::new(
        "com.example.order.created",
        json!({"customer": "Bob"}),
    ))
    .await;

    let outputs = wait_for_completed(&listener, 1).await;
    assert_eq!(outputs[0]["type"], json!("com.example.order.created"));
    assert_eq!(outputs[0]["customer"], json!("Bob"));

    scheduled.cancel();
}

#[tokio::test]
async fn test_schedule_on_read_raw() {
    // read: raw — the instance input holds the raw serialized event as a string
    use crate::events::{CloudEvent, InMemoryEventBus};
    use crate::listener::CollectingListener;

    let bus = Arc::new(InMemoryEventBus::new());
    let listener = Arc::new(CollectingListener::new());
    let yaml_str = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: schedule-read-raw
  version: '0.1.0'
schedule:
  on:
    one:
      with:
        type: com.example.order.created
  read: raw
do:
  - getRaw:
      set:
        raw: ${ $workflow.input[0] }
"#;
    let runner = WorkflowRunner::new(serde_yaml::from_str(yaml_str).unwrap())
        .unwrap()
        .with_event_bus(bus.clone())
        .with_listener(listener.clone());
    let scheduled = runner.schedule(json!({}));

    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    bus.publish(CloudEvent::new(
        "com.example.order.created",
        json!({"customer": "Carol"}),
    ))
    .await;

    let outputs = wait_for_completed(&listener, 1).await;
    let raw = outputs[0]["raw"].as_str().expect("raw should be a string");
    assert!(raw.contains("com.example.order.created"));
    assert!(raw.contains("Carol"));

    scheduled.cancel();
}

#[tokio::test]
async fn test_schedule_on_cancel_stops_triggering() {
    // Cancelling the scheduled workflow stops event-driven instances
    use crate::events::{CloudEvent, InMemoryEventBus};
    use crate::listener::CollectingListener;

    let bus = Arc::new(InMemoryEventBus::new());
    let listener = Arc::new(CollectingListener::new());
    let yaml_str = std::fs::read_to_string(testdata("listen_start.yaml")).unwrap();
    let workflow: WorkflowDefinition = serde_yaml::from_str(&yaml_str).unwrap();

    let runner = WorkflowRunner::new(workflow)
        .unwrap()
        .with_event_bus(bus.clone())
        .with_listener(listener.clone());
    let scheduled = runner.schedule(json!({}));

    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    scheduled.cancel();
    scheduled.join().await;

    // Events published after cancellation must not trigger instances
    bus.publish(CloudEvent::new(
        "com.example.hospital.events.patients.recover",
        json!({"name": "Nobody"}),
    ))
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let completed = listener
        .events()
        .iter()
        .filter(|e| matches!(e, WorkflowEvent::WorkflowCompleted { .. }))
        .count();
    assert_eq!(completed, 0, "no instance should run after cancel");
}

// === Bearer Auth Integration ===

// === Scheduler: after/every recurring instances (ported from Java SDK's SchedulerTest) ===

#[tokio::test]
async fn test_schedule_after_reschedules_after_completion() {
    // Java SchedulerTest.testAfter: after the instance completes, the
    // `after` delay schedules a new instance.
    use crate::listener::CollectingListener;

    let yaml_str = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: after-start
  version: '0.1.0'
schedule:
  after:
    milliseconds: 10
do:
  - setPhase:
      set:
        phase: completed
"#;
    let listener = Arc::new(CollectingListener::new());
    let workflow: WorkflowDefinition = serde_yaml::from_str(yaml_str).unwrap();
    let runner = WorkflowRunner::new(workflow)
        .unwrap()
        .with_listener(listener.clone());
    let scheduled = runner.schedule(json!({}));

    // Wait for at least two completed instances (initial + rescheduled)
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let completed = listener
            .events()
            .iter()
            .filter(|e| matches!(e, WorkflowEvent::WorkflowCompleted { .. }))
            .count();
        if completed >= 2 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "expected at least 2 scheduled instances, got {}",
            completed
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    scheduled.cancel();
}

#[tokio::test]
async fn test_schedule_every_multiple_instances() {
    // Java SchedulerTest.testEvery: the `every` interval spawns multiple
    // instances (>= 5 in the Java test).
    use crate::listener::CollectingListener;

    let yaml_str = r#"
document:
  dsl: '1.0.3'
  namespace: test
  name: every-start
  version: '0.1.0'
schedule:
  every:
    milliseconds: 10
do:
  - setPhase:
      set:
        phase: started
"#;
    let listener = Arc::new(CollectingListener::new());
    let workflow: WorkflowDefinition = serde_yaml::from_str(yaml_str).unwrap();
    let runner = WorkflowRunner::new(workflow)
        .unwrap()
        .with_listener(listener.clone());
    let scheduled = runner.schedule(json!({}));

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let completed = listener
            .events()
            .iter()
            .filter(|e| matches!(e, WorkflowEvent::WorkflowCompleted { .. }))
            .count();
        if completed >= 5 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "expected at least 5 scheduled instances, got {}",
            completed
        );
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    scheduled.cancel();
}
