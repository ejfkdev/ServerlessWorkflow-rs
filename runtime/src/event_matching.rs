//! Shared event matching utilities used by both `listen` tasks and
//! event-driven workflow scheduling (`schedule.on`, spec 1.0.3).

use crate::events::CloudEvent;
use serde_json::Value;
use std::collections::HashMap;
use swf_core::models::event::{EventConsumptionStrategyDefinition, EventFilterDefinition};

/// Checks if a CloudEvent is a lifecycle event (internal to the runtime)
pub fn is_lifecycle_event(event: &CloudEvent) -> bool {
    event.event_type.starts_with("io.serverlessworkflow.")
}

/// Checks if a CloudEvent matches an EventFilterDefinition
pub fn event_matches_filter(
    event: &CloudEvent,
    filter: &EventFilterDefinition,
    vars: &HashMap<String, Value>,
) -> bool {
    if let Some(ref with) = filter.with {
        for (key, expected) in with {
            let actual = match key.as_str() {
                "type" => Some(Value::String(event.event_type.clone())),
                "source" => event.source.as_ref().map(|s| Value::String(s.clone())),
                "data" => Some(event.data.clone()),
                _ => event.attributes.get(key).cloned(),
            };
            match (actual, expected) {
                (Some(actual_val), expected_val) => {
                    // For "data" key, support JQ expression filtering
                    if key == "data" {
                        if let Some(expr) = expected_val.as_str() {
                            if expr.starts_with("${") && expr.ends_with('}') {
                                if !evaluate_data_filter(expr, &actual_val, vars) {
                                    return false;
                                }
                                continue;
                            }
                        }
                    }
                    if !values_match(&actual_val, expected_val) {
                        return false;
                    }
                }
                (None, _) => return false,
            }
        }
    }
    true
}

/// Checks whether a consumption strategy is satisfied by the consumed events
pub fn is_strategy_satisfied(
    strategy: &EventConsumptionStrategyDefinition,
    consumed_events: &[CloudEvent],
    vars: &HashMap<String, Value>,
) -> bool {
    if let Some(ref any_filters) = strategy.any {
        // "any" means at least one filter must match at least one consumed event
        let any_matched = any_filters.iter().any(|filter| {
            consumed_events
                .iter()
                .any(|e| event_matches_filter(e, filter, vars))
        });
        if !any_matched {
            return false;
        }
    }
    if let Some(ref all_filters) = strategy.all {
        // "all" means every filter must match at least one consumed event
        for filter in all_filters {
            let matched = consumed_events
                .iter()
                .any(|e| event_matches_filter(e, filter, vars));
            if !matched {
                return false;
            }
        }
    }
    if let Some(ref one_filter) = strategy.one {
        // "one" means the single filter must match at least one consumed event
        let matched = consumed_events
            .iter()
            .any(|e| event_matches_filter(e, one_filter, vars));
        if !matched {
            return false;
        }
    }
    true
}

/// Evaluates a JQ expression as a boolean filter against event data
fn evaluate_data_filter(expr: &str, data: &Value, vars: &HashMap<String, Value>) -> bool {
    let sanitized = crate::expression::prepare_expression(expr);
    match crate::expression::evaluate_jq(&sanitized, data, vars) {
        Ok(result) => result.as_bool().unwrap_or(false),
        Err(_) => false,
    }
}

/// Checks if an actual value matches an expected value (supports string and regex matching)
pub(crate) fn values_match(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::String(a), Value::String(b)) => {
            // If expected looks like a regex pattern, try regex matching
            if b.starts_with('^') || b.ends_with('$') || b.contains(".*") || b.contains(".+") {
                if let Ok(re) = regex::Regex::new(b) {
                    return re.is_match(a);
                }
            }
            a == b
        }
        (Value::Number(a), Value::Number(b)) => a == b,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Null, Value::Null) => true,
        _ => actual == expected,
    }
}
