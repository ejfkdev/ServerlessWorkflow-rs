# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.0.0-alpha14] - 2026-08-12

### Added (spec 1.0.3 sync + Java/TypeScript SDK parity)

- **Schedule `read` property** (spec 1.0.3): added `read` (data/envelope/raw) to the
  schedule model, validation (`read` requires `on`, enum checked), builder support, and
  runtime event-driven scheduling — `schedule.on` now starts workflow instances from
  consumed events (one/any/all strategies), with the instance input built from the events
  according to `read`.
- **Graph builder** (ported from the TypeScript SDK): `build_graph`, `build_flat_graph`,
  `flatten_graph`, `flatten_edges`, `flatten_nodes`, `remap_edges`,
  `get_node_by_task_reference`, `get_node_at_pointer`, plus custom task-id factories
  (`GraphBuildOptions`).
- **Mermaid converter** (ported from the TypeScript SDK): `convert_to_mermaid_code` and
  `MermaidDiagram`.
- **Validation parity** (ported from the TypeScript SDK): DSL version range check and
  duplicate task-name detection across all nested task lists, with errors located by
  RFC 6901 JSON pointer (`ValidationError.path`/`type_name`).
- **Builder API**: `WorkflowBuilder::from_definition`/`try_build`, schedule builder,
  call builders for HTTP/gRPC/OpenAPI/AsyncAPI/A2A, listen `read` setter.
- **Listen task correlation**: `correlate.from`/`expect` matching (envelope-evaluated
  extraction, expect evaluated against the task input, learned expectations shared
  across filters).
- **Emit task** (Java SDK parity): required event type, default source resolution
  (`/{appId}/{ns}/{name}/{version}`), app-level default source, functional source
  resolver, explicit source precedence, `with` map merged into event properties.
- **Retry policy limits**: per-attempt duration (`limit.attempt.duration`) and overall
  retry window (`limit.duration`).
- **Lifecycle events**: workflow suspended/resumed/cancelled events via
  `WorkflowHandle::suspend/resume/cancel`; shared cancellation token between runner,
  handle and context.
- **ULID instance ids** (Java SDK parity): workflow instance ids are now 26-character
  Crockford base32 ULIDs.
- OAuth2/OIDC runtime: `client_secret_jwt`/`private_key_jwt` client authentication
  (client_assertion), token-exchange grant parameters, scopes.

### Changed

- **Listen output** is now always an array of the consumed events (spec 1.0.3 / Java SDK
  behavior), including for a single event; `until` expressions are evaluated against that
  array.
- **Set expressions** may produce any JSON value (not only maps), per the DSL reference.
- **`schedule.after`** now re-runs the workflow after completion with the configured
  delay (spec semantics) instead of delaying the first run.
- Workflow error `Display` falls back to the error title when no detail message is set.

### Tests

- Ported test suites: TypeScript graph (48), Mermaid (7), builder and validation tests;
  Java SDK CorrelationTest, EmitExecutorTest, SchedulerTest, SubWorkflowTest,
  WaitExecutorTest, ForkWaitTest, LifeCycleEventsTest, RetryTimeoutTest
  (attempt/overall duration), WorkflowInstanceIdTest, DateTimeDescriptorTest, and the
  OAuth2/OIDC token-flow tests.
- Total: 1987 tests, all passing.

## [1.0.0-alpha7] - 2026-04-17

### Changed

- Improved public API encapsulation: internal modules (expression, json_pointer, json_schema, task_runner, tasks, utils) are now `pub(crate)`
- Added `EventSubscription` and `ErrorFields` re-exports to runtime crate
- `WorkflowError` now implements `Clone`
- Removed macOS-incompatible mold linker configuration
- Fixed builder API: `OIDC` variant renamed to `Oidc` per Rust naming conventions
- Replaced `ErrorType` enum with newtype struct for simpler serialization
- Added doc comments to all builder public API items
- Added code examples to `CallHandler`, `RunHandler`, `CustomTaskHandler` trait docs
- Fixed `README.md` custom handler registration example
- Various clippy warning fixes and code quality improvements

## [1.0.0-alpha6.3] - 2025-04-13

### Added

- Rust SDK for the Serverless Workflow DSL specification v1.0.0
- `serverless_workflow_core` — Data models, serialization (JSON/YAML), and validation
- `serverless_workflow_builders` — Fluent builder API for constructing workflow definitions
- `serverless_workflow_runtime` — Workflow execution engine
- All 12 DSL task types: set, do, for, fork, switch, try, raise, wait, call, run, emit, listen, custom
- JQ-based expression engine with built-in variables ($context, $secret, $workflow, $task, $runtime)
- HTTP call support (GET/POST/PUT/DELETE/HEAD/PATCH/OPTIONS) with headers, query, body
- Shell execution with arguments, environment, and return modes
- Authentication: Basic, Bearer, Digest, OAuth2, OIDC
- Secret manager trait with MapSecretManager and EnvSecretManager implementations
- Execution listener (WorkflowEvent) for workflow/task lifecycle monitoring
- JSON Schema validation for workflow input/output
- Sub-workflow execution (run: workflow)
- Custom task types via CustomTaskHandler trait
- Custom call/run handlers via CallHandler and RunHandler traits
- Try/catch with retry: constant, linear, exponential backoff + jitter
- Export.as context passing ($context variable)
- Input.from/output.as expression transformation
- Schedule support (after/cron/every)
- Workflow-level and task-level timeouts
- Fork compete/non-compete mode with concurrent execution
- Full validation matching Go SDK struct tag rules
- 1754 tests across 7 test suites
- 3 example programs (hello_workflow, custom_handler, secret_workflow)
