use super::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DemandScenario {
    scenario_id: String,
    demand_rows: BTreeMap<String, DemandRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DemandRow {
    job_id: String,
    units: u32,
    active: bool,
}

impl DemandScenario {
    pub(super) fn validate(&self) -> Result<()> {
        id(&self.scenario_id)?;
        if !(1..=256).contains(&self.demand_rows.len()) {
            return Err("a procurement scenario requires 1 to 256 demand rows".into());
        }
        for (name, row) in &self.demand_rows {
            id(name)?;
            id(&row.job_id)?;
            if !(1..=1_000_000).contains(&row.units) {
                return Err(format!("demand row {name:?} requires 1 to 1000000 units").into());
            }
        }
        Ok(())
    }
}

/// Record authored demand rows in a local procurement scenario.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetProcurementDemand {
    id: String,
    record: DemandScenario,
}

impl SetProcurementDemand {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .inventory_fixture
            .demand_scenarios
            .insert(self.id, self.record);
        Ok(())
    }
}
