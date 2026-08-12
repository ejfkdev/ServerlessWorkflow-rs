//! Task list validation (ported from the TypeScript SDK's
//! `TaskListHooks.postValidation`).
//!
//! Task names must be unique within every task list of a workflow. The
//! check recurses through all task list containers: the workflow's `do`,
//! nested `do` tasks, `for` tasks, `fork` branches, `try` tasks and
//! `catch.do` handlers. Errors are located using RFC 6901 JSON pointers
//! (indexed task item pointers, e.g. `/do/0/outer/do`).

use super::{ValidationResult, ValidationRule};
use crate::models::map::Map;
use crate::models::task::TaskDefinition;
use std::collections::HashMap;

/// Validates a task list (and all task lists nested within it) for
/// duplicated task names.
///
/// `pointer` is the RFC 6901 JSON pointer of the task list within the
/// workflow document (e.g. `/do` for the workflow's top-level task list).
pub fn validate_task_list(
    tasks: &Map<String, TaskDefinition>,
    pointer: &str,
    result: &mut ValidationResult,
) {
    // Detect duplicated names within this list
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for (name, _) in &tasks.entries {
        *counts.entry(name.as_str()).or_insert(0) += 1;
    }
    let mut duplicated: Vec<&str> = counts
        .iter()
        .filter(|(_, count)| **count > 1)
        .map(|(name, _)| *name)
        .collect();
    if !duplicated.is_empty() {
        // Keep the reported order deterministic
        duplicated.sort();
        let names = duplicated
            .iter()
            .map(|n| format!("'{}'", n))
            .collect::<Vec<_>>()
            .join(", ");
        result.add_error_located(
            pointer,
            ValidationRule::DuplicatedTaskNames,
            &format!("The following task names are duplicated: {}", names),
            pointer,
            "TaskList",
        );
    }

    // Recurse into nested task lists
    for (index, (name, task)) in tasks.entries.iter().enumerate() {
        let item_pointer = format!("{}/{}/{}", pointer, index, escape_pointer_segment(name));
        validate_task_nesting(task, &item_pointer, result);
    }
}

/// Recurses into the task lists nested within a single task.
///
/// `item_pointer` is the JSON pointer of the task item
/// (e.g. `/do/0/myTask`).
fn validate_task_nesting(task: &TaskDefinition, item_pointer: &str, result: &mut ValidationResult) {
    match task {
        TaskDefinition::Do(do_task) => {
            validate_task_list(&do_task.do_, &format!("{}/do", item_pointer), result);
        }
        TaskDefinition::For(for_task) => {
            validate_task_list(&for_task.do_, &format!("{}/do", item_pointer), result);
        }
        TaskDefinition::Fork(fork_task) => {
            validate_task_list(
                &fork_task.fork.branches,
                &format!("{}/fork/branches", item_pointer),
                result,
            );
        }
        TaskDefinition::Try(try_task) => {
            validate_task_list(&try_task.try_, &format!("{}/try", item_pointer), result);
            if let Some(ref catch_tasks) = try_task.catch.do_ {
                validate_task_list(catch_tasks, &format!("{}/catch/do", item_pointer), result);
            }
        }
        _ => {}
    }
}

/// Escapes a JSON pointer segment per RFC 6901 ('~' -> '~0', '/' -> '~1')
fn escape_pointer_segment(segment: &str) -> String {
    segment.replace('~', "~0").replace('/', "~1")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::task::{
        DoTaskDefinition, ErrorCatcherDefinition, ForLoopDefinition, ForTaskDefinition,
        SetTaskDefinition, SetValue, TaskDefinitionFields, TryTaskDefinition,
    };

    fn set_task() -> TaskDefinition {
        let mut values = HashMap::new();
        values.insert("foo".to_string(), serde_json::json!("bar"));
        TaskDefinition::Set(SetTaskDefinition {
            set: SetValue::Map(values),
            common: TaskDefinitionFields::new(),
        })
    }

    #[test]
    fn test_no_duplicates_is_valid() {
        let mut tasks: Map<String, TaskDefinition> = Map::new();
        tasks.add("taskA".to_string(), set_task());
        tasks.add("taskB".to_string(), set_task());
        let mut result = ValidationResult::new();
        validate_task_list(&tasks, "/do", &mut result);
        assert!(result.is_valid());
    }

    #[test]
    fn test_duplicate_names_reported_with_location() {
        let mut tasks: Map<String, TaskDefinition> = Map::new();
        tasks.add("dup".to_string(), set_task());
        tasks.add("other".to_string(), set_task());
        tasks.add("dup".to_string(), set_task());
        let mut result = ValidationResult::new();
        validate_task_list(&tasks, "/do", &mut result);
        assert!(!result.is_valid());
        let error = &result.errors[0];
        assert_eq!(error.rule, ValidationRule::DuplicatedTaskNames);
        assert_eq!(error.path, "/do");
        assert_eq!(error.type_name, "TaskList");
        assert!(error.message.contains("'dup'"));
    }

    #[test]
    fn test_nested_duplicates_in_do_task() {
        // Mirrors the TS SDK test: duplicate nested inside a do task is
        // located at /do/0/outer/do
        let mut inner: Map<String, TaskDefinition> = Map::new();
        inner.add("inner".to_string(), set_task());
        inner.add("inner".to_string(), set_task());
        let outer = TaskDefinition::Do(DoTaskDefinition {
            do_: inner,
            common: TaskDefinitionFields::new(),
        });
        let mut tasks: Map<String, TaskDefinition> = Map::new();
        tasks.add("outer".to_string(), outer);
        let mut result = ValidationResult::new();
        validate_task_list(&tasks, "/do", &mut result);
        assert!(!result.is_valid());
        assert_eq!(result.errors[0].path, "/do/0/outer/do");
    }

    #[test]
    fn test_nested_duplicates_in_for_task() {
        let mut inner: Map<String, TaskDefinition> = Map::new();
        inner.add("step".to_string(), set_task());
        inner.add("step".to_string(), set_task());
        let for_task = TaskDefinition::For(ForTaskDefinition {
            for_: ForLoopDefinition {
                each: "item".to_string(),
                in_: "items".to_string(),
                ..Default::default()
            },
            while_: None,
            do_: inner,
            common: TaskDefinitionFields::new(),
        });
        let mut tasks: Map<String, TaskDefinition> = Map::new();
        tasks.add("loop".to_string(), for_task);
        let mut result = ValidationResult::new();
        validate_task_list(&tasks, "/do", &mut result);
        assert!(!result.is_valid());
        assert_eq!(result.errors[0].path, "/do/0/loop/do");
    }

    #[test]
    fn test_nested_duplicates_in_try_and_catch() {
        let mut try_tasks: Map<String, TaskDefinition> = Map::new();
        try_tasks.add("t".to_string(), set_task());
        try_tasks.add("t".to_string(), set_task());
        let mut catch_tasks: Map<String, TaskDefinition> = Map::new();
        catch_tasks.add("c".to_string(), set_task());
        catch_tasks.add("c".to_string(), set_task());
        let try_task = TaskDefinition::Try(TryTaskDefinition {
            try_: try_tasks,
            catch: ErrorCatcherDefinition {
                do_: Some(catch_tasks),
                ..Default::default()
            },
            common: TaskDefinitionFields::new(),
        });
        let mut tasks: Map<String, TaskDefinition> = Map::new();
        tasks.add("guarded".to_string(), try_task);
        let mut result = ValidationResult::new();
        validate_task_list(&tasks, "/do", &mut result);
        assert_eq!(result.errors.len(), 2);
        assert_eq!(result.errors[0].path, "/do/0/guarded/try");
        assert_eq!(result.errors[1].path, "/do/0/guarded/catch/do");
    }

    #[test]
    fn test_task_name_with_slash_is_escaped() {
        let mut inner: Map<String, TaskDefinition> = Map::new();
        inner.add("x".to_string(), set_task());
        inner.add("x".to_string(), set_task());
        let outer = TaskDefinition::Do(DoTaskDefinition {
            do_: inner,
            common: TaskDefinitionFields::new(),
        });
        let mut tasks: Map<String, TaskDefinition> = Map::new();
        tasks.add("a/b".to_string(), outer);
        let mut result = ValidationResult::new();
        validate_task_list(&tasks, "/do", &mut result);
        assert!(!result.is_valid());
        assert_eq!(result.errors[0].path, "/do/0/a~1b/do");
    }
}
