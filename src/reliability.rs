//! Board-local reliability study records.

use crate::model::{Board, Result, id};
mod statistics;
use serde::{Deserialize, Serialize};
pub use statistics::{
    SetReliabilityCohortSelection, SetReliabilityConfidenceBound, SetReliabilityExposureIntervals,
    SetReliabilityRateEstimate, SetReliabilityStratifiedComparison,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReliabilityFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    campaign_comparisons: BTreeMap<String, CampaignComparison>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    cohorts: BTreeMap<String, SampleCohort>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    cohort_selections: BTreeMap<String, statistics::CohortSelection>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    stratified_comparisons: BTreeMap<String, statistics::StratifiedComparison>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    confidence_bounds: BTreeMap<String, statistics::ConfidenceBound>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    rate_estimates: BTreeMap<String, statistics::RateEstimate>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    exposure_intervals: BTreeMap<String, statistics::ExposureIntervals>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    cycle_exposures: BTreeMap<String, CycleExposure>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    rate_denominators: BTreeMap<String, RateDenominator>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    observations: BTreeMap<String, ObservationSet>,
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
    pub(crate) fn campaign_comparison_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let comparison = self
            .campaign_comparisons
            .get(name)
            .ok_or_else(|| format!("unknown reliability campaign comparison {name:?}"))?;
        let rate =
            |input: &CampaignRateInput| input.failures as f64 / input.exposure_unit_hours as f64;
        Ok(serde_json::json!({
            "revision":revision,"comparison_id":name,"inputs":comparison,
            "baseline":{"campaign_id":comparison.baseline_campaign_id,
                "raw_failures":comparison.baseline.failures,
                "exposure_unit_hours":comparison.baseline.exposure_unit_hours,
                "failures_per_unit_hour":rate(&comparison.baseline)},
            "candidate":{"campaign_id":comparison.candidate_campaign_id,
                "raw_failures":comparison.candidate.failures,
                "exposure_unit_hours":comparison.candidate.exposure_unit_hours,
                "failures_per_unit_hour":rate(&comparison.candidate)},
            "exposure_equal":comparison.baseline.exposure_unit_hours == comparison.candidate.exposure_unit_hours,
            "outcome":"campaigns_compared",
        }))
    }

    pub(crate) fn has_campaign_comparisons(&self) -> bool {
        !self.campaign_comparisons.is_empty()
    }

    pub(crate) fn is_empty(&self) -> bool {
        !self.has_cohorts()
            && !self.has_cohort_selections()
            && !self.has_stratified_comparisons()
            && !self.has_confidence_bounds()
            && !self.has_rate_estimates()
            && !self.has_exposure_intervals()
            && !self.has_cycle_exposures()
            && !self.has_observations()
            && !self.has_rate_denominators()
            && !self.has_campaign_comparisons()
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

    pub(crate) fn reliability_cohort_selection_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .cohort_selections
            .get(name)
            .ok_or_else(|| format!("unknown reliability cohort selection {name:?}"))?;
        Ok(record.report(revision, name))
    }

    pub(crate) fn has_exposure_intervals(&self) -> bool {
        !self.exposure_intervals.is_empty()
    }

    pub(crate) fn reliability_exposure_intervals_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .exposure_intervals
            .get(name)
            .ok_or_else(|| format!("unknown exposure intervals record {name:?}"))?;
        Ok(record.report(revision, name))
    }

    pub(crate) fn has_rate_estimates(&self) -> bool {
        !self.rate_estimates.is_empty()
    }

    pub(crate) fn reliability_rate_estimate_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .rate_estimates
            .get(name)
            .ok_or_else(|| format!("unknown rate estimates record {name:?}"))?;
        Ok(record.report(revision, name, self))
    }

    pub(crate) fn has_confidence_bounds(&self) -> bool {
        !self.confidence_bounds.is_empty()
    }

    pub(crate) fn reliability_confidence_bound_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .confidence_bounds
            .get(name)
            .ok_or_else(|| format!("unknown confidence bounds record {name:?}"))?;
        Ok(record.report(revision, name, self))
    }

    pub(crate) fn has_stratified_comparisons(&self) -> bool {
        !self.stratified_comparisons.is_empty()
    }

    pub(crate) fn reliability_stratified_comparison_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .stratified_comparisons
            .get(name)
            .ok_or_else(|| format!("unknown stratified comparisons record {name:?}"))?;
        Ok(record.report(revision, name))
    }

    pub(crate) fn has_cohort_selections(&self) -> bool {
        !self.cohort_selections.is_empty()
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

    pub(crate) fn observation_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let study = self
            .observations
            .get(name)
            .ok_or_else(|| format!("unknown reliability observations {name:?}"))?;
        let hour = study.evaluation_hour;
        let at_risk: Vec<_> = study
            .units
            .iter()
            .filter_map(|(unit, observation)| {
                (observation.entry_hour..=observation.end_hour)
                    .contains(&hour)
                    .then_some(unit)
            })
            .collect();
        let ending: BTreeMap<_, _> = study
            .units
            .iter()
            .filter_map(|(unit, observation)| {
                (observation.end_hour == hour).then_some((unit, observation.outcome))
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"observation_id":name,"inputs":study,"at_risk":at_risk,
            "at_risk_count":at_risk.len(),"ending_this_hour":ending,
            "risk_set_timing":"before_exits","outcome":"risk_set_resolved",
        }))
    }

    pub(crate) fn has_observations(&self) -> bool {
        !self.observations.is_empty()
    }

    pub(crate) fn offline_review(
        &self,
        revision: u64,
        denominator_id: &str,
    ) -> Result<serde_json::Value> {
        let report = self.rate_report(revision, denominator_id)?;
        let failures = report["failure_count"].as_u64().unwrap_or(0);
        let unit_hours = report["unit_hours"].as_u64().unwrap_or(0);
        let finding = serde_json::json!({
            "denominator_id":denominator_id,
            "kind":"observed_failures_over_unit_hours",
            "failure_count":failures,
            "failure_count_unit":"failures",
            "unit_hours":unit_hours,
            "explanation":format!("{} failures were observed over {} unit-hours for denominator {}",failures,unit_hours,denominator_id),
        });
        Ok(
            serde_json::json!({"revision":revision,"review":"offline","finding":finding,"source":report}),
        )
    }

    pub(crate) fn rate_report(
        &self,
        revision: u64,
        denominator_id: &str,
    ) -> Result<serde_json::Value> {
        let denominator = self
            .rate_denominators
            .get(denominator_id)
            .ok_or_else(|| format!("unknown reliability rate denominator {denominator_id:?}"))?;
        Ok(serde_json::json!({
            "revision":revision,"denominator_id":denominator_id,"denominator":denominator,
            "failure_count":denominator.failures,"failure_count_unit":"failures",
            "unit_hours":denominator.unit_hours,"denominator_unit":"unit_hours",
            "owner":denominator.owner,"outcome":"rate_inputs_reported",
        }))
    }

    pub(crate) fn has_rate_denominators(&self) -> bool {
        !self.rate_denominators.is_empty()
    }

    pub(crate) fn validate_campaign_comparisons(&self) -> Result<()> {
        for (name, comparison) in &self.campaign_comparisons {
            id(name)?;
            comparison.validate()?;
        }
        Ok(())
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, record) in &self.exposure_intervals {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.rate_estimates {
            id(name)?;
            record.validate(self)?;
        }
        for (name, record) in &self.confidence_bounds {
            id(name)?;
            record.validate(self)?;
        }
        for (name, record) in &self.stratified_comparisons {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.cohort_selections {
            id(name)?;
            record.validate()?;
        }
        for (name, denominator) in &self.rate_denominators {
            id(name)?;
            denominator.validate(self)?;
        }
        for (name, exposure) in &self.cycle_exposures {
            id(name)?;
            exposure.validate(self)?;
        }
        for (name, observations) in &self.observations {
            id(name)?;
            observations.validate(self)?;
        }
        for (name, record) in &self.cohorts {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CampaignRateInput {
    failures: u64,
    exposure_unit_hours: u64,
}

impl CampaignRateInput {
    fn validate(&self) -> Result<()> {
        if self.exposure_unit_hours == 0 {
            return Err("campaign exposure must be greater than zero unit-hours".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CampaignComparison {
    baseline_campaign_id: String,
    candidate_campaign_id: String,
    baseline: CampaignRateInput,
    candidate: CampaignRateInput,
}

impl CampaignComparison {
    fn validate(&self) -> Result<()> {
        id(&self.baseline_campaign_id)?;
        id(&self.candidate_campaign_id)?;
        if self.baseline_campaign_id == self.candidate_campaign_id {
            return Err("campaign comparison requires two distinct campaign IDs".into());
        }
        self.baseline.validate()?;
        self.candidate.validate()?;
        Ok(())
    }
}

/// Store the raw failures and exposure for two reliability campaigns.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCampaignComparison {
    id: String,
    comparison: CampaignComparison,
}

impl SetCampaignComparison {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.comparison.validate()?;
        board
            .reliability_fixture
            .campaign_comparisons
            .insert(self.id, self.comparison);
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ObservationOutcome {
    Failed,
    Withdrawn,
    Survived,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct UnitObservation {
    entry_hour: u32,
    end_hour: u32,
    outcome: ObservationOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ObservationSet {
    cohort_id: String,
    evaluation_hour: u32,
    units: BTreeMap<String, UnitObservation>,
}

impl ObservationSet {
    fn validate(&self, fixture: &ReliabilityFixture) -> Result<()> {
        let cohort = fixture
            .cohorts
            .get(&self.cohort_id)
            .ok_or_else(|| format!("unknown observation cohort {:?}", self.cohort_id))?;
        if self.units.is_empty() {
            return Err("an observation set requires at least one unit".into());
        }
        for (unit, observation) in &self.units {
            if !cohort.units.contains(unit) {
                return Err(format!("observation unit {unit:?} is outside the cohort").into());
            }
            if observation.entry_hour > observation.end_hour {
                return Err(format!("observation for unit {unit:?} ends before entry").into());
            }
        }
        Ok(())
    }
}

/// Record entry, terminal observation and evaluation hours for a reliability cohort.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetReliabilityObservations {
    id: String,
    observations: ObservationSet,
}

impl SetReliabilityObservations {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.observations.validate(&board.reliability_fixture)?;
        board
            .reliability_fixture
            .observations
            .insert(self.id, self.observations);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RateDenominator {
    cohort_id: String,
    owner: String,
    unit_hours: u64,
    failures: u64,
}

impl RateDenominator {
    fn validate(&self, fixture: &ReliabilityFixture) -> Result<()> {
        if !fixture.cohorts.contains_key(&self.cohort_id) {
            return Err(format!("unknown rate denominator cohort {:?}", self.cohort_id).into());
        }
        id(&self.owner)?;
        if self.unit_hours == 0 {
            return Err("a failure-rate denominator requires positive unit-hours".into());
        }
        Ok(())
    }
}

/// Record the owner and exposure denominator used by a failure-rate review.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetReliabilityRateDenominator {
    id: String,
    denominator: RateDenominator,
}

impl SetReliabilityRateDenominator {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.denominator.validate(&board.reliability_fixture)?;
        board
            .reliability_fixture
            .rate_denominators
            .insert(self.id, self.denominator);
        Ok(())
    }
}
