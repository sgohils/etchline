use super::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CohortSelection {
    cohort_id: String,
    design_revision: u64,
    profile_id: String,
    runs: BTreeMap<String, CohortRun>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CohortRun {
    design_revision: u64,
    profile_id: String,
    unit_ids: BTreeSet<String>,
}

impl CohortSelection {
    pub(super) fn validate(&self) -> Result<()> {
        id(&self.cohort_id)?;
        id(&self.profile_id)?;
        if self.design_revision == 0 || !(1..=256).contains(&self.runs.len()) {
            return Err("cohort selection requires a positive revision and 1 to 256 runs".into());
        }
        for (name, run) in &self.runs {
            id(name)?;
            id(&run.profile_id)?;
            if run.design_revision == 0 || !(1..=256).contains(&run.unit_ids.len()) {
                return Err(format!(
                    "cohort run {name:?} requires a positive revision and 1 to 256 units"
                )
                .into());
            }
            for unit in &run.unit_ids {
                id(unit)?;
            }
        }
        Ok(())
    }
}

/// Store an owned reliability cohort filter and its observed run inputs.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetReliabilityCohortSelection {
    id: String,
    record: CohortSelection,
}

impl SetReliabilityCohortSelection {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .reliability_fixture
            .cohort_selections
            .insert(self.id, self.record);
        Ok(())
    }
}
