//! Board-local reflow profile study inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReflowFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    thermocouples: BTreeMap<String, ThermocoupleAssignment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ThermocoupleAssignment {
    sensor: String,
    site: String,
    channel: u32,
}

impl ThermocoupleAssignment {
    fn validate(&self, board: &Board) -> Result<()> {
        id(&self.sensor)?;
        board.pad(&self.site)?;
        if !(1..=16).contains(&self.channel) {
            return Err("thermocouple channel must be 1 to 16".into());
        }
        Ok(())
    }
}

impl ReflowFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_thermocouples()
    }

    pub(crate) fn thermocouple_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .thermocouples
            .get(name)
            .ok_or_else(|| format!("unknown thermocouple assignment {name:?}"))?;
        Ok(serde_json::json!({
            "revision":revision,"assignment_id":name,"inputs":record,
            "sensor":record.sensor,"site":record.site,"channel":record.channel,
            "outcome":"site_assigned",
        }))
    }

    pub(crate) fn has_thermocouples(&self) -> bool {
        !self.thermocouples.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, record) in &self.thermocouples {
            id(name)?;
            record.validate(board)?;
        }
        Ok(())
    }
}

/// Record a thermocouple sensor and the board site it monitors.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetThermocoupleAssignment {
    id: String,
    record: ThermocoupleAssignment,
}

impl SetThermocoupleAssignment {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate(board)?;
        board
            .reflow_fixture
            .thermocouples
            .insert(self.id, self.record);
        Ok(())
    }
}
