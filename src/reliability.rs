//! Board-local reliability study records.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReliabilityFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    cohorts: BTreeMap<String, SampleCohort>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SampleCohort {
    units: BTreeSet<String>,
    withdrawn: BTreeSet<String>,
}

impl SampleCohort {
    fn validate(&self) -> Result<()> {
        if !(1..=1024).contains(&self.units.len()) || !self.withdrawn.is_subset(&self.units) {
            return Err(
                "a cohort requires 1 to 1024 units and withdrawals drawn from those units".into(),
            );
        }
        for unit in &self.units {
            id(unit)?;
        }
        Ok(())
    }
}

impl ReliabilityFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_cohorts()
    }

    pub(crate) fn cohort_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let cohort = self
            .cohorts
            .get(name)
            .ok_or_else(|| format!("unknown reliability cohort {name:?}"))?;
        let active: Vec<_> = cohort.units.difference(&cohort.withdrawn).collect();
        Ok(serde_json::json!({
            "revision":revision,"cohort_id":name,"inputs":cohort,
            "active_count":active.len(),"active_units":active,"outcome":"population_resolved",
        }))
    }

    pub(crate) fn has_cohorts(&self) -> bool {
        !self.cohorts.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, record) in &self.cohorts {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Record the members and withdrawals of a reliability cohort.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSampleCohort {
    id: String,
    record: SampleCohort,
}

impl SetSampleCohort {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .reliability_fixture
            .cohorts
            .insert(self.id, self.record);
        Ok(())
    }
}
