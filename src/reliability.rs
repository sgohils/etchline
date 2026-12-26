//! Board-local reliability study records.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReliabilityFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    cohorts: BTreeMap<String, SampleCohort>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    cycle_exposures: BTreeMap<String, CycleExposure>,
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
        !self.has_cohorts() && !self.has_cycle_exposures()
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

    pub(crate) fn exposure_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let exposure = self
            .cycle_exposures
            .get(name)
            .ok_or_else(|| format!("unknown reliability cycle exposure {name:?}"))?;
        let (completed, interrupted): (Vec<_>, Vec<_>) = exposure
            .cycles
            .iter()
            .map(|(id, status)| (id, *status))
            .partition(|(_, status)| *status == CycleStatus::Completed);
        let completed: Vec<_> = completed.into_iter().map(|(id, _)| id).collect();
        let interrupted: Vec<_> = interrupted.into_iter().map(|(id, _)| id).collect();
        Ok(serde_json::json!({
            "revision":revision,"exposure_id":name,"inputs":exposure,
            "completed_cycles":completed,"interrupted_cycles":interrupted,
            "total_completed":completed.len(),"outcome":"exposure_counted",
        }))
    }

    pub(crate) fn has_cycle_exposures(&self) -> bool {
        !self.cycle_exposures.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, exposure) in &self.cycle_exposures {
            id(name)?;
            exposure.validate(self)?;
        }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum CycleStatus {
    Completed,
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CycleExposure {
    cohort_id: String,
    unit_id: String,
    cycles: BTreeMap<String, CycleStatus>,
}

impl CycleExposure {
    fn validate(&self, fixture: &ReliabilityFixture) -> Result<()> {
        let cohort = fixture
            .cohorts
            .get(&self.cohort_id)
            .ok_or_else(|| format!("unknown cycle exposure cohort {:?}", self.cohort_id))?;
        if !cohort.units.contains(&self.unit_id) {
            return Err(format!(
                "cycle exposure unit {:?} is outside the cohort",
                self.unit_id
            )
            .into());
        }
        if !(1..=1024).contains(&self.cycles.len()) {
            return Err("cycle exposure requires 1 to 1024 recorded attempts".into());
        }
        for name in self.cycles.keys() {
            id(name)?;
        }
        Ok(())
    }
}

/// Record completed and interrupted cycle attempts by cohort, sample and cycle ID.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetReliabilityCycleExposure {
    id: String,
    exposure: CycleExposure,
}

impl SetReliabilityCycleExposure {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.exposure.validate(&board.reliability_fixture)?;
        board
            .reliability_fixture
            .cycle_exposures
            .insert(self.id, self.exposure);
        Ok(())
    }
}
