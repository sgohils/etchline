//! Board-local functional test plan inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FunctionalFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    resource_bindings: BTreeMap<String, ResourceBinding>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    stimulus_limits: BTreeMap<String, StimulusLimits>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    measurement_windows: BTreeMap<String, MeasurementWindow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ResourceBinding {
    steps: BTreeMap<String, String>,
}

impl ResourceBinding {
    fn validate(&self) -> Result<()> {
        if !(1..=1024).contains(&self.steps.len()) {
            return Err("a functional resource binding requires 1 to 1024 steps".into());
        }
        for (step, resource) in &self.steps {
            id(step)?;
            id(resource)?;
        }
        Ok(())
    }
}

impl FunctionalFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_resource_bindings()
            && !self.has_stimulus_limits()
            && !self.has_measurement_windows()
    }

    pub(crate) fn resource_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let binding = self
            .resource_bindings
            .get(name)
            .ok_or_else(|| format!("unknown functional resource binding {name:?}"))?;
        let mut contenders: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (step, resource) in &binding.steps {
            contenders.entry(resource).or_default().push(step);
        }
        let contested: Vec<_> = contenders
            .iter()
            .filter(|(_, steps)| steps.len() > 1)
            .map(|(resource, _)| *resource)
            .collect();
        let steps: Vec<_> = binding
            .steps
            .iter()
            .map(|(step, resource)| serde_json::json!({"step":step,"resource":resource}))
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"binding_id":name,"inputs":binding,"steps":steps,
            "contested_resources":contested,
            "outcome":if contested.is_empty() { "resources_available" } else { "resource_conflict" },
        }))
    }

    pub(crate) fn has_resource_bindings(&self) -> bool {
        !self.resource_bindings.is_empty()
    }

    pub(crate) fn stimulus_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let limits = self
            .stimulus_limits
            .get(name)
            .ok_or_else(|| format!("unknown functional stimulus limit {name:?}"))?;
        let excess = i64::from(limits.requested_mv) - i64::from(limits.maximum_mv);
        Ok(serde_json::json!({
            "revision":revision,"limit_id":name,"inputs":limits,"pad":limits.pad,
            "maximum_mv":limits.maximum_mv,"requested_mv":limits.requested_mv,
            "excess_mv":excess.max(0),
            "outcome":if excess > 0 { "stimulus_blocked" } else { "stimulus_allowed" },
        }))
    }

    pub(crate) fn has_stimulus_limits(&self) -> bool {
        !self.stimulus_limits.is_empty()
    }

    pub(crate) fn window_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let window = self
            .measurement_windows
            .get(name)
            .ok_or_else(|| format!("unknown functional measurement window {name:?}"))?;
        let outcome = if window.reading_mv < window.minimum_mv {
            "below_window"
        } else if window.reading_mv > window.maximum_mv {
            "above_window"
        } else {
            "within_window"
        };
        Ok(serde_json::json!({
            "revision":revision,"window_id":name,"inputs":window,"channel":window.channel,
            "minimum_mv":window.minimum_mv,"maximum_mv":window.maximum_mv,
            "reading_mv":window.reading_mv,"outcome":outcome,
        }))
    }

    pub(crate) fn has_measurement_windows(&self) -> bool {
        !self.measurement_windows.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, binding) in &self.resource_bindings {
            id(name)?;
            binding.validate()?;
        }
        for (name, limits) in &self.stimulus_limits {
            id(name)?;
            limits.validate(board)?;
        }
        for (name, window) in &self.measurement_windows {
            id(name)?;
            window.validate()?;
        }
        Ok(())
    }
}

/// Bind functional steps to the instrument resources they use.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFunctionalResourceBinding {
    id: String,
    binding: ResourceBinding,
}

impl SetFunctionalResourceBinding {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.binding.validate()?;
        board
            .functional_fixture
            .resource_bindings
            .insert(self.id, self.binding);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StimulusLimits {
    pad: String,
    maximum_mv: u32,
    requested_mv: u32,
}

impl StimulusLimits {
    fn validate(&self, board: &Board) -> Result<()> {
        board.pad(&self.pad)?;
        if !(1..=100_000).contains(&self.maximum_mv) {
            return Err("functional stimulus limit must be 1 to 100000 millivolts".into());
        }
        if !(1..=100_000).contains(&self.requested_mv) {
            return Err("requested functional stimulus must be 1 to 100000 millivolts".into());
        }
        Ok(())
    }
}

/// Store the permitted stimulus ceiling and requested level at a functional pad.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFunctionalStimulusLimit {
    id: String,
    limits: StimulusLimits,
}

impl SetFunctionalStimulusLimit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.limits.validate(board)?;
        board
            .functional_fixture
            .stimulus_limits
            .insert(self.id, self.limits);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MeasurementWindow {
    channel: String,
    minimum_mv: u32,
    maximum_mv: u32,
    reading_mv: u32,
}

impl MeasurementWindow {
    fn validate(&self) -> Result<()> {
        id(&self.channel)?;
        if self.minimum_mv > self.maximum_mv {
            return Err("functional measurement window minimum exceeds maximum".into());
        }
        Ok(())
    }
}

/// Store a functional measurement window and the reading to judge against it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFunctionalMeasurementWindow {
    id: String,
    window: MeasurementWindow,
}

impl SetFunctionalMeasurementWindow {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.window.validate()?;
        board
            .functional_fixture
            .measurement_windows
            .insert(self.id, self.window);
        Ok(())
    }
}
