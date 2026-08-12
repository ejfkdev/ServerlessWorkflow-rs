use swf_core::models::duration::Duration;
use swf_core::models::event::{EventConsumptionStrategyDefinition, EventFilterDefinition};
use swf_core::models::workflow::WorkflowScheduleDefinition;

use super::task::EventFilterDefinitionBuilder;

/// Builder for WorkflowScheduleDefinition
///
/// Supports all spec 1.0.3 schedule properties: `every`, `cron`, `after`, `on`
/// and `read`. Note that `read` can only be set when `on` is defined.
pub struct WorkflowScheduleDefinitionBuilder {
    schedule: WorkflowScheduleDefinition,
}

impl WorkflowScheduleDefinitionBuilder {
    pub fn new() -> Self {
        Self {
            schedule: WorkflowScheduleDefinition::default(),
        }
    }

    /// Sets the duration of the interval at which the workflow should be executed
    pub fn every(&mut self, duration: Duration) -> &mut Self {
        self.schedule.every = Some(duration);
        self
    }

    /// Sets the schedule using a CRON expression, e.g., '0 0 * * *' for daily at midnight
    pub fn cron(&mut self, expression: &str) -> &mut Self {
        self.schedule.cron = Some(expression.to_string());
        self
    }

    /// Sets a delay duration the workflow must wait before starting again after it completes
    pub fn after(&mut self, duration: Duration) -> &mut Self {
        self.schedule.after = Some(duration);
        self
    }

    /// Sets the event consumption strategy that triggers the workflow execution
    pub fn on(&mut self, strategy: EventConsumptionStrategyDefinition) -> &mut Self {
        self.schedule.on = Some(strategy);
        self
    }

    /// Configures the workflow to start when the single specified event is consumed
    pub fn on_one(
        &mut self,
        configure: impl FnOnce(&mut EventFilterDefinitionBuilder),
    ) -> &mut Self {
        let mut builder = EventFilterDefinitionBuilder::new();
        configure(&mut builder);
        self.schedule.on = Some(EventConsumptionStrategyDefinition {
            one: Some(builder.build()),
            ..Default::default()
        });
        self
    }

    /// Configures the workflow to start once all of the specified events have been consumed
    pub fn on_all(&mut self, configure: impl FnOnce(&mut EventFilterListBuilder)) -> &mut Self {
        let mut builder = EventFilterListBuilder::new();
        configure(&mut builder);
        self.schedule.on = Some(EventConsumptionStrategyDefinition {
            all: Some(builder.build()),
            ..Default::default()
        });
        self
    }

    /// Configures the workflow to start when any of the specified events is consumed
    pub fn on_any(&mut self, configure: impl FnOnce(&mut EventFilterListBuilder)) -> &mut Self {
        let mut builder = EventFilterListBuilder::new();
        configure(&mut builder);
        self.schedule.on = Some(EventConsumptionStrategyDefinition {
            any: Some(builder.build()),
            ..Default::default()
        });
        self
    }

    /// Sets how consumed events are read when the workflow is triggered by events.
    ///
    /// Supported values are 'data' (default), 'envelope' and 'raw'.
    /// Can only be set when `on` is defined.
    pub fn read(&mut self, mode: &str) -> &mut Self {
        self.schedule.read = Some(mode.to_string());
        self
    }

    pub fn build(self) -> WorkflowScheduleDefinition {
        self.schedule
    }
}

impl Default for WorkflowScheduleDefinitionBuilder {
    fn default() -> Self {
        Self::new()
    }
}

/// Builder for constructing a list of event filters (used by `on_all`/`on_any`)
pub struct EventFilterListBuilder {
    filters: Vec<EventFilterDefinition>,
}

impl EventFilterListBuilder {
    pub fn new() -> Self {
        Self {
            filters: Vec::new(),
        }
    }

    /// Adds an event filter to the list using a builder callback
    pub fn filter(
        &mut self,
        configure: impl FnOnce(&mut EventFilterDefinitionBuilder),
    ) -> &mut Self {
        let mut builder = EventFilterDefinitionBuilder::new();
        configure(&mut builder);
        self.filters.push(builder.build());
        self
    }

    pub fn build(self) -> Vec<EventFilterDefinition> {
        self.filters
    }
}

impl Default for EventFilterListBuilder {
    fn default() -> Self {
        Self::new()
    }
}
