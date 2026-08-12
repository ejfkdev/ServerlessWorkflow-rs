use crate::context::{SuspendState, WorkflowContext};
use crate::error::{ErrorKind, WorkflowError, WorkflowResult};
use crate::events::SharedEventBus;
use crate::expression::{evaluate_value_expr, ExpressionEngine, ExpressionEngineRegistry};
use crate::handler::{CallHandler, CustomTaskHandler, HandlerRegistry, RunHandler, TaskHandler};
use crate::json_schema::validate_schema;
use crate::listener::{WorkflowEvent, WorkflowExecutionListener};
use crate::resolver::WorkflowResolver;
use crate::secret::SecretManager;
use crate::status::StatusPhase;
use crate::task_runner::{TaskRunner, TaskSupport};
use crate::tasks::DoTaskRunner;
use serde_json::Value;
use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;
use swf_core::models::task::TaskDefinition;
use swf_core::models::workflow::WorkflowDefinition;

/// The listener and instance id used to emit suspend/resume/cancel
/// lifecycle events; populated by the runner once the workflow starts.
type HandleEventSink = Arc<std::sync::Mutex<Option<(Arc<dyn WorkflowExecutionListener>, String)>>>;

/// A handle to control a running workflow from another task/thread
///
/// Allows suspending and resuming a workflow execution externally.
/// Obtain via `WorkflowRunner::handle()` before calling `run()`.
#[derive(Clone)]
pub struct WorkflowHandle {
    suspend_state: SuspendState,
    cancellation_token: tokio_util::sync::CancellationToken,
    /// Populated by the runner once the workflow starts: the listener and
    /// instance id used to emit suspend/resume/cancel lifecycle events.
    event_sink: HandleEventSink,
}

/// A handle to a scheduled (recurring) workflow execution
///
/// Can be cancelled to stop the recurring schedule.
pub struct ScheduledWorkflow {
    join_handle: tokio::task::JoinHandle<()>,
    cancel_tx: tokio::sync::watch::Sender<bool>,
}

impl ScheduledWorkflow {
    /// Cancels the scheduled workflow execution
    pub fn cancel(&self) {
        let _ = self.cancel_tx.send(true);
    }

    /// Waits for the scheduled workflow to complete (after cancellation)
    pub async fn join(self) {
        let _ = self.join_handle.await;
    }
}

impl WorkflowHandle {
    /// Suspends the workflow. Returns true if suspended, false if already suspended.
    pub fn suspend(&self) -> bool {
        let suspended = self.suspend_state.suspend();
        if suspended {
            self.emit(|instance_id| WorkflowEvent::WorkflowSuspended { instance_id });
        }
        suspended
    }

    /// Resumes a suspended workflow. Returns true if resumed, false if not suspended.
    pub fn resume(&self) -> bool {
        let resumed = self.suspend_state.resume();
        if resumed {
            self.emit(|instance_id| WorkflowEvent::WorkflowResumed { instance_id });
        }
        resumed
    }

    /// Cancels the workflow: all cooperative wait points are aborted and the
    /// workflow completes with a cancellation error.
    pub fn cancel(&self) {
        if !self.cancellation_token.is_cancelled() {
            self.cancellation_token.cancel();
            self.emit(|instance_id| WorkflowEvent::WorkflowCancelled { instance_id });
        }
    }

    /// Checks if the workflow is currently suspended
    pub fn is_suspended(&self) -> bool {
        self.suspend_state.is_suspended()
    }

    fn emit(&self, make_event: impl FnOnce(String) -> WorkflowEvent) {
        let guard = self.event_sink.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((listener, instance_id)) = guard.as_ref() {
            listener.on_event(&make_event(instance_id.clone()));
        }
    }
}

/// The main workflow runner that executes workflow definitions
pub struct WorkflowRunner {
    workflow: WorkflowDefinition,
    secret_manager: Option<Arc<dyn SecretManager>>,
    listener: Option<Arc<dyn WorkflowExecutionListener>>,
    event_bus: Option<SharedEventBus>,
    sub_workflows: HashMap<String, WorkflowDefinition>,
    functions: HashMap<String, TaskDefinition>,
    handler_registry: HandlerRegistry,
    expression_engines: ExpressionEngineRegistry,
    custom_vars: HashMap<String, Value>,
    suspend_state: SuspendState,
    workflow_resolver: Option<Arc<dyn WorkflowResolver>>,
    workflow_call_stack: Option<Vec<String>>,
    runtime_metadata: HashMap<String, Value>,
    application_id: Option<String>,
    default_event_source: Option<String>,
    emit_source_resolver: Option<crate::context::EmitSourceResolver>,
    cancellation_token: tokio_util::sync::CancellationToken,
    handle_event_sink: HandleEventSink,
}

impl WorkflowRunner {
    /// Creates a new WorkflowRunner for the given workflow definition
    pub fn new(workflow: WorkflowDefinition) -> WorkflowResult<Self> {
        Ok(Self {
            workflow,
            secret_manager: None,
            listener: None,
            event_bus: None,
            sub_workflows: HashMap::new(),
            functions: HashMap::new(),
            handler_registry: HandlerRegistry::new(),
            expression_engines: ExpressionEngineRegistry::new(),
            custom_vars: HashMap::new(),
            suspend_state: SuspendState::new(),
            workflow_resolver: None,
            workflow_call_stack: None,
            runtime_metadata: HashMap::new(),
            application_id: None,
            default_event_source: None,
            emit_source_resolver: None,
            cancellation_token: tokio_util::sync::CancellationToken::new(),
            handle_event_sink: Arc::new(std::sync::Mutex::new(None)),
        })
    }

    /// Sets the secret manager for $secret expression variable
    pub fn with_secret_manager(mut self, manager: Arc<dyn SecretManager>) -> Self {
        self.secret_manager = Some(manager);
        self
    }

    /// Sets the execution listener for workflow/task events
    pub fn with_listener(mut self, listener: Arc<dyn WorkflowExecutionListener>) -> Self {
        self.listener = Some(listener);
        self
    }

    /// Sets the event bus for emit/listen tasks
    pub fn with_event_bus(mut self, bus: SharedEventBus) -> Self {
        self.event_bus = Some(bus);
        self
    }

    /// Sets the application identifier used in the computed default source of
    /// emitted events (`/{appId}/{namespace}/{name}/{version}`), mirroring
    /// the Java SDK's `WorkflowApplication.withId`.
    pub fn with_application_id(mut self, id: &str) -> Self {
        self.application_id = Some(id.to_string());
        self
    }

    /// Sets a literal default source for emitted events, overriding the
    /// computed default (Java SDK's `withDefaultEventSource(URI)`).
    pub fn with_default_event_source(mut self, source: &str) -> Self {
        self.default_event_source = Some(source.to_string());
        self
    }

    /// Sets a functional default source resolver for emitted events,
    /// overriding both the literal default and the computed default
    /// (Java SDK's `withDefaultEventSource(EmitSourceResolver)`).
    pub fn with_emit_source_resolver(
        mut self,
        resolver: impl Fn(&swf_core::models::workflow::WorkflowDefinitionMetadata) -> String
            + Send
            + Sync
            + 'static,
    ) -> Self {
        self.emit_source_resolver = Some(std::sync::Arc::new(resolver));
        self
    }

    /// Registers a sub-workflow that can be invoked via `run: workflow`
    /// Keyed by "namespace/name/version"
    pub fn with_sub_workflow(mut self, workflow: WorkflowDefinition) -> Self {
        let doc = &workflow.document;
        let key = format!("{}/{}/{}", doc.namespace, doc.name, doc.version);
        self.sub_workflows.insert(key, workflow);
        self
    }

    /// Registers a custom call handler for a specific call type
    /// (e.g., "grpc", "openapi", "asyncapi", "a2a")
    pub fn with_call_handler(mut self, handler: Box<dyn CallHandler>) -> Self {
        self.handler_registry.register_call_handler(handler);
        self
    }

    /// Registers a custom run handler for a specific run type
    /// (e.g., "container", "script")
    pub fn with_run_handler(mut self, handler: Box<dyn RunHandler>) -> Self {
        self.handler_registry.register_run_handler(handler);
        self
    }

    /// Registers a named function definition for call.function resolution
    ///
    /// This allows registering external function definitions that can be
    /// referenced by `call: <functionName>` in workflows, similar to
    /// Java SDK's cataloged function mechanism.
    pub fn with_function(mut self, name: &str, task: TaskDefinition) -> Self {
        self.functions.insert(name.to_string(), task);
        self
    }

    /// Sets the entire handler registry (used for propagating handlers to child runners)
    pub fn with_handler_registry(mut self, registry: HandlerRegistry) -> Self {
        self.handler_registry = registry;
        self
    }

    /// Registers a unified task handler for any handler type
    pub fn with_handler(mut self, handler: std::sync::Arc<dyn TaskHandler>) -> Self {
        self.handler_registry.register_handler(handler);
        self
    }

    /// Registers a custom task handler for a specific custom task type
    pub fn with_custom_task_handler(mut self, handler: Box<dyn CustomTaskHandler>) -> Self {
        self.handler_registry.register_custom_task_handler(handler);
        self
    }

    /// Sets a dynamic workflow resolver for `run: workflow` tasks.
    ///
    /// The resolver is consulted when a sub-workflow is not found in the
    /// pre-registered sub-workflow registry. This enables declarative
    /// workflow references without pre-registering every sub-workflow.
    pub fn with_workflow_resolver(mut self, resolver: Arc<dyn WorkflowResolver>) -> Self {
        self.workflow_resolver = Some(resolver);
        self
    }

    /// Sets the workflow call stack (inherited from parent for cycle detection).
    ///
    /// This is used internally when a sub-workflow runner needs to inherit
    /// the parent's call stack for cycle detection across nested workflows.
    pub fn with_workflow_call_stack(mut self, stack: Vec<String>) -> Self {
        self.workflow_call_stack = Some(stack);
        self
    }

    /// Registers a custom expression engine for a specific prefix (e.g., "cel", "js")
    ///
    /// Expressions prefixed with `engine_prefix:` will be routed to this engine.
    /// Unprefixed expressions default to JQ.
    pub fn with_expression_engine(mut self, engine: Arc<dyn ExpressionEngine>) -> Self {
        self.expression_engines.register(engine);
        self
    }

    /// Sets the expression engine registry (replaces all previously registered engines).
    /// Useful for propagating engines from a parent runner to a child runner.
    pub fn with_expression_engine_registry(mut self, registry: ExpressionEngineRegistry) -> Self {
        self.expression_engines = registry;
        self
    }

    /// Injects a custom variable into the JQ expression context.
    ///
    /// The variable will be available as `$name` in all expressions (input.from,
    /// output.as, switch conditions, etc.). This is useful for passing external
    /// configuration or environment information into the workflow.
    ///
    /// # Example
    ///
    /// ```ignore
    /// use swf_runtime::WorkflowRunner;
    /// use serde_json::json;
    ///
    /// let runner = WorkflowRunner::new(workflow)
    ///     .expect("failed to create runner")
    ///     .with_variable("config", json!({"base_url": "https://api.example.com"}))
    ///     .with_variable("env", json!({"region": "us-east-1"}));
    /// ```
    pub fn with_variable(mut self, name: impl Into<String>, value: Value) -> Self {
        // Store as a sub-workflow-independent variable — we'll inject into context in run()
        // For simplicity, we use a dedicated field on WorkflowRunner
        self.custom_vars.insert(name.into(), value);
        self
    }

    /// Sets custom runtime metadata, exposed as `$runtime.metadata` in JQ expressions
    /// (per the DSL 1.0.0 spec's Runtime Descriptor).
    ///
    /// # Example
    ///
    /// ```ignore
    /// use swf_runtime::WorkflowRunner;
    /// use std::collections::HashMap;
    /// use serde_json::json;
    ///
    /// let mut metadata = HashMap::new();
    /// metadata.insert("build".to_string(), json!("ci-2026-06-04"));
    /// let runner = WorkflowRunner::new(workflow)
    ///     .expect("failed to create runner")
    ///     .with_runtime_metadata(metadata);
    /// ```
    pub fn with_runtime_metadata(mut self, metadata: HashMap<String, Value>) -> Self {
        self.runtime_metadata = metadata;
        self
    }

    /// Runs the workflow with the given input and returns the output
    pub async fn run(&self, input: Value) -> WorkflowResult<Value> {
        let span = tracing::info_span!(
            "workflow",
            name = %self.workflow.document.name,
            version = %self.workflow.document.version,
        );
        let _enter = span.enter();

        let mut context = WorkflowContext::new(&self.workflow)?;

        // Set secret manager if configured
        if let Some(ref mgr) = self.secret_manager {
            context.set_secret_manager(mgr.clone());
        }

        // Set listener if configured
        if let Some(ref listener) = self.listener {
            context.set_listener(listener.clone());
        }

        // Set sub-workflow registry
        if !self.sub_workflows.is_empty() {
            context.set_sub_workflows(self.sub_workflows.clone());
        }

        // Set event bus if configured
        if let Some(ref bus) = self.event_bus {
            context.set_event_bus(bus.clone());
        }

        // Set handler registry
        context.set_handler_registry(self.handler_registry.clone());

        // Set expression engines
        context.set_expression_engines(self.expression_engines.clone());

        // Inject custom variables into the JQ context
        if !self.custom_vars.is_empty() {
            context.add_local_expr_vars(self.custom_vars.clone());
        }

        // Inject custom runtime metadata into $runtime.metadata
        if !self.runtime_metadata.is_empty() {
            context.set_runtime_metadata(self.runtime_metadata.clone());
        }

        // Set registered function definitions
        if !self.functions.is_empty() {
            context.set_functions(self.functions.clone());
        }

        // Share suspend/resume state with context
        context.set_suspend_state(self.suspend_state.clone());

        // Set expression evaluation mode from workflow definition
        if let Some(ref evaluate) = self.workflow.evaluate {
            if let Some(ref mode) = evaluate.mode {
                context.set_evaluate_mode(mode.clone());
            }
        }

        // Set workflow resolver if configured
        if let Some(ref resolver) = self.workflow_resolver {
            context.set_workflow_resolver(resolver.clone());
        }

        // Propagate emit source configuration (application id, default source,
        // functional resolver) for emit tasks
        if let Some(ref id) = self.application_id {
            context.set_application_id(id.clone());
        }
        if let Some(ref source) = self.default_event_source {
            context.set_default_event_source(source.clone());
        }
        if let Some(ref resolver) = self.emit_source_resolver {
            context.set_emit_source_resolver(resolver.clone());
        }

        // Share the runner's cancellation token with the context so that
        // WorkflowHandle::cancel() aborts all cooperative wait points.
        context.set_cancellation_token(self.cancellation_token.clone());

        // Inherit workflow call stack from parent (for cycle detection in nested workflows)
        if let Some(ref stack) = self.workflow_call_stack {
            context.set_workflow_call_stack(stack.clone());
        }

        let instance_id = context.instance_id().to_string();

        // Populate the handle's event sink so suspend/resume/cancel emit
        // workflow lifecycle events (Java SDK LifeCycleEventsTest parity).
        if let Some(ref listener) = self.listener {
            let mut sink = self
                .handle_event_sink
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *sink = Some((listener.clone(), instance_id.clone()));
        }

        tracing::info!(instance_id = %instance_id, "workflow started");

        // Note: `schedule.after` re-runs the workflow after completion with a
        // delay (handled by `schedule()`), so it does not delay this run.

        // Process input
        let processed_input = self.process_input(&input, &context)?;

        context.set_input(processed_input.clone());
        context.set_raw_input(&input);
        context.set_status(StatusPhase::Running);

        context.emit_event(WorkflowEvent::WorkflowStarted {
            instance_id: instance_id.clone(),
            input: processed_input.clone(),
        });

        // Run the top-level do tasks (with optional workflow timeout)
        let do_runner = DoTaskRunner::new_from_workflow(&self.workflow)?;

        // Resolve workflow timeout
        let workflow_timeout = self.resolve_workflow_timeout(&processed_input, &context);

        let mut support = TaskSupport::new(&self.workflow, &mut context);

        let run_result = if let Some(timeout_duration) = workflow_timeout {
            match tokio::time::timeout(
                timeout_duration,
                do_runner.run(processed_input, &mut support),
            )
            .await
            {
                Ok(result) => result,
                Err(_) => {
                    // Cancel the context so any running wait points respond immediately
                    support.context.cancel();
                    support.context.set_status(StatusPhase::Faulted);
                    support.context.emit_event(WorkflowEvent::WorkflowFailed {
                        instance_id: instance_id.clone(),
                        error: "workflow timed out".to_string(),
                    });
                    return Err(WorkflowError::timeout(
                        format!("workflow timed out after {:?}", timeout_duration),
                        &self.workflow.document.name,
                    ));
                }
            }
        } else {
            do_runner.run(processed_input, &mut support).await
        };

        // Handle WorkflowEnd signal (from `then: end`) — treat as normal completion
        let output = match run_result {
            Ok(output) => output,
            Err(ref e) if e.is_workflow_end() => {
                // Use the output captured at the point of 'then: end'
                e.end_output().cloned().unwrap_or(Value::Null)
            }
            Err(e) => {
                support.context.set_status(StatusPhase::Faulted);
                support.context.emit_event(WorkflowEvent::WorkflowFailed {
                    instance_id: instance_id.clone(),
                    error: format!("{}", e),
                });
                tracing::error!(instance_id = %instance_id, error = %e, "workflow failed");
                // Only set instance on Runtime errors, preserve error type for others
                if e.kind() == ErrorKind::Runtime {
                    let reference = support.get_task_reference().unwrap_or("/");
                    return Err(e.with_instance(reference));
                }
                return Err(e);
            }
        };

        support.context.clear_task_context();

        // Process output using TaskSupport (reuses shared output processing logic)
        let processed_output = support.process_task_output(
            self.workflow.output.as_ref(),
            &output,
            &self.workflow.document.name,
        )?;

        support.context.set_output(processed_output.clone());
        support.context.set_status(StatusPhase::Completed);

        support
            .context
            .emit_event(WorkflowEvent::WorkflowCompleted {
                instance_id: instance_id.clone(),
                output: processed_output.clone(),
            });

        tracing::info!(instance_id = %instance_id, "workflow completed");

        Ok(processed_output)
    }

    /// Returns a reference to the workflow definition
    pub fn workflow(&self) -> &WorkflowDefinition {
        &self.workflow
    }

    /// Returns a WorkflowHandle that can suspend/resume the running workflow
    ///
    /// Must be called before `run()`. The handle shares suspend/resume state
    /// with the workflow context via Arc.
    pub fn handle(&self) -> WorkflowHandle {
        WorkflowHandle {
            suspend_state: self.suspend_state.clone(),
            cancellation_token: self.cancellation_token.clone(),
            event_sink: self.handle_event_sink.clone(),
        }
    }

    /// Runs the workflow on a recurring schedule based on the workflow's
    /// `schedule` definition.
    ///
    /// For `every`: runs the workflow at fixed intervals.
    /// For `cron`: runs the workflow according to the cron expression schedule.
    /// For `on`: starts a workflow instance when the configured events are consumed
    /// (spec 1.0.3). The instance input is built from the consumed events according
    /// to `schedule.read` ('data' by default, 'envelope' or 'raw').
    ///
    /// Returns a `ScheduledWorkflow` that can be cancelled to stop the schedule.
    /// If no schedule is defined, runs once and returns a completed handle.
    pub fn schedule(self, input: Value) -> ScheduledWorkflow {
        if let Some(ref schedule) = self.workflow.schedule {
            if let Some(ref after_duration) = schedule.after {
                // `after`: when the workflow completes, run it again after the
                // specified delay (spec 1.0.3, Java SDK SchedulerListener.addAfter)
                let delay = crate::utils::duration_to_std(after_duration);
                let (cancel_tx, mut cancel_rx) = tokio::sync::watch::channel(false);
                let join_handle = tokio::spawn(async move {
                    loop {
                        tokio::select! {
                            _ = cancel_rx.changed() => break,
                            result = self.run(input.clone()) => {
                                let _ = result;
                            }
                        }
                        tokio::select! {
                            _ = cancel_rx.changed() => break,
                            _ = tokio::time::sleep(delay) => {}
                        }
                    }
                });
                return ScheduledWorkflow {
                    join_handle,
                    cancel_tx,
                };
            }
            if let Some(ref strategy) = schedule.on {
                // Event-driven scheduling (spec 1.0.3 schedule.on)
                let Some(bus) = self.event_bus.clone() else {
                    eprintln!(
                        "schedule.on requires an event bus, but none was configured; \
                         the workflow will not be triggered by events"
                    );
                    let (cancel_tx, _) = tokio::sync::watch::channel(false);
                    return ScheduledWorkflow {
                        join_handle: tokio::spawn(async {}),
                        cancel_tx,
                    };
                };
                let strategy = strategy.clone();
                let read_mode = schedule.read.clone().unwrap_or_else(|| {
                    swf_core::models::task::constants::EventReadMode::DATA.to_string()
                });
                let (cancel_tx, mut cancel_rx) = tokio::sync::watch::channel(false);
                let join_handle = tokio::spawn(async move {
                    Self::run_event_driven_schedule(self, strategy, read_mode, bus, &mut cancel_rx)
                        .await;
                });
                return ScheduledWorkflow {
                    join_handle,
                    cancel_tx,
                };
            }
            if let Some(ref every_duration) = schedule.every {
                let interval = crate::utils::duration_to_std(every_duration);
                let (cancel_tx, mut cancel_rx) = tokio::sync::watch::channel(false);
                let join_handle = tokio::spawn(async move {
                    let mut interval_timer = tokio::time::interval(interval);
                    loop {
                        tokio::select! {
                            _ = interval_timer.tick() => {
                                let _ = self.run(input.clone()).await;
                            }
                            _ = cancel_rx.changed() => {
                                break;
                            }
                        }
                    }
                });
                return ScheduledWorkflow {
                    join_handle,
                    cancel_tx,
                };
            }
            if let Some(ref cron_expr) = schedule.cron {
                let (cancel_tx, mut cancel_rx) = tokio::sync::watch::channel(false);
                let cron_expr = cron_expr.clone();
                let join_handle = tokio::spawn(async move {
                    // Parse the cron expression (standard 5-field: min hour dom month dow)
                    let schedule = match cron::Schedule::from_str(&cron_expr) {
                        Ok(s) => s,
                        Err(e) => {
                            eprintln!("invalid cron expression '{}': {}", cron_expr, e);
                            return;
                        }
                    };
                    loop {
                        let next = schedule.upcoming(chrono::Utc).next();
                        let next = match next {
                            Some(t) => t,
                            None => break,
                        };
                        let delay = next - chrono::Utc::now();
                        let delay_std = delay.to_std().unwrap_or(Duration::ZERO);
                        if delay_std.is_zero() {
                            let _ = self.run(input.clone()).await;
                            // Prevent busy loop: yield to the runtime before checking next cron time
                            tokio::time::sleep(Duration::from_millis(100)).await;
                            continue;
                        }
                        tokio::select! {
                            _ = tokio::time::sleep(delay_std) => {
                                let _ = self.run(input.clone()).await;
                            }
                            _ = cancel_rx.changed() => {
                                break;
                            }
                        }
                    }
                });
                return ScheduledWorkflow {
                    join_handle,
                    cancel_tx,
                };
            }
            // (every, cron, on and after are all handled above)
        }

        // No schedule or non-recurring: run once
        let (cancel_tx, _) = tokio::sync::watch::channel(false);
        let join_handle = tokio::spawn(async move {
            let _ = self.run(input).await;
        });
        ScheduledWorkflow {
            join_handle,
            cancel_tx,
        }
    }

    /// Event-driven schedule loop (spec 1.0.3 `schedule.on`).
    ///
    /// - `one`/`any` strategies: every matching event starts a new workflow instance.
    /// - `all` strategy: once every filter has been satisfied, one workflow instance
    ///   is started with all the consumed events, then consumption resumes.
    ///
    /// The instance input is an array with one entry per consumed event, each read
    /// according to the configured read mode (default 'data').
    async fn run_event_driven_schedule(
        self,
        strategy: swf_core::models::event::EventConsumptionStrategyDefinition,
        read_mode: String,
        bus: crate::events::SharedEventBus,
        cancel_rx: &mut tokio::sync::watch::Receiver<bool>,
    ) {
        use crate::event_matching::{event_matches_filter, is_lifecycle_event};

        let mut subscription = bus.subscribe_all().await;
        let is_all = strategy.all.is_some();
        let mut consumed: Vec<crate::events::CloudEvent> = Vec::new();
        // No workflow context exists at schedule level, so no variables are available
        let vars: HashMap<String, Value> = HashMap::new();

        loop {
            tokio::select! {
                event = bus.recv(&mut subscription) => {
                    let Some(event) = event else {
                        break; // event bus closed
                    };
                    if is_lifecycle_event(&event) {
                        continue;
                    }
                    if is_all {
                        // Accumulate events matching any of the filters; trigger once
                        // every filter in `all` has been satisfied at least once.
                        let filters = strategy.all.as_ref().expect("checked above");
                        if filters.iter().any(|f| event_matches_filter(&event, f, &vars)) {
                            consumed.push(event);
                        }
                        if crate::event_matching::is_strategy_satisfied(&strategy, &consumed, &vars) {
                            let input = Self::events_to_schedule_input(&consumed, &read_mode);
                            consumed.clear();
                            let _ = self.run(input).await;
                        }
                    } else {
                        // one/any: each matching event starts its own instance
                        let matches = match (&strategy.one, &strategy.any) {
                            (Some(filter), _) => event_matches_filter(&event, filter, &vars),
                            (None, Some(filters)) => filters
                                .iter()
                                .any(|f| event_matches_filter(&event, f, &vars)),
                            (None, None) => true,
                        };
                        if matches {
                            let input =
                                Self::events_to_schedule_input(std::slice::from_ref(&event), &read_mode);
                            let _ = self.run(input).await;
                        }
                    }
                }
                _ = cancel_rx.changed() => {
                    break;
                }
            }
        }
    }

    /// Builds the input for an event-triggered workflow instance: an array with one
    /// entry per consumed event, each read according to the schedule's read mode.
    fn events_to_schedule_input(events: &[crate::events::CloudEvent], read_mode: &str) -> Value {
        Value::Array(events.iter().map(|e| e.read_as(read_mode)).collect())
    }

    /// Resolves the workflow-level timeout duration, if configured
    fn resolve_workflow_timeout(
        &self,
        input: &Value,
        context: &WorkflowContext,
    ) -> Option<Duration> {
        let timeout_def = self.workflow.timeout.as_ref()?;
        let vars = context.get_vars();
        crate::utils::parse_duration_with_context(
            timeout_def,
            input,
            &vars,
            &self.workflow.document.name,
            Some(&self.workflow),
        )
        .ok()
    }

    /// Processes workflow input: schema validation and expression transformation
    fn process_input(&self, input: &Value, context: &WorkflowContext) -> WorkflowResult<Value> {
        let input_def = match &self.workflow.input {
            Some(def) => def,
            None => return Ok(input.clone()),
        };

        // Validate input schema
        if let Some(ref schema) = input_def.schema {
            validate_schema(input, schema, "/")?;
        }

        // Transform input via from expression
        let vars = context.get_vars();
        match input_def.from {
            Some(ref from_val) => evaluate_value_expr(from_val, input, &vars, "/"),
            None => Ok(input.clone()),
        }
    }
}

#[cfg(test)]
#[allow(clippy::needless_borrow, clippy::unnecessary_to_owned, clippy::ptr_arg)]
mod runner_tests;
