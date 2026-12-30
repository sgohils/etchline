use super::{Board, ReliabilityFixture, Result, id};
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
    pub(super) fn report(&self, revision: u64, name: &str) -> serde_json::Value {
        let mut included_runs = Vec::new();
        let mut unit_sources: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (id, run) in &self.runs {
            if run.design_revision == self.design_revision && run.profile_id == self.profile_id {
                included_runs.push(id);
                for unit in &run.unit_ids {
                    unit_sources.entry(unit).or_default().push(id);
                }
            }
        }
        let unit_ids: Vec<_> = unit_sources.keys().collect();
        serde_json::json!({"revision":revision,"record_id":name,"cohort_id":self.cohort_id,
            "filters":{"design_revision":self.design_revision,"profile_id":self.profile_id},
            "included_unit_count":unit_ids.len(),"included_unit_ids":unit_ids,
            "included_run_ids":included_runs,"unit_sources":unit_sources,
            "input_source":{"cohort_id":self.cohort_id,"design_revision":self.design_revision,"profile_id":self.profile_id}})
    }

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

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ExposureIntervals {
    campaign_id: String,
    intervals: BTreeMap<String, ExposureInterval>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ExposureInterval {
    exposure_unit_hours: u32,
    completion_state: IntervalCompletionState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum IntervalCompletionState {
    Completed,
    Interrupted,
    Canceled,
}

impl ExposureInterval {
    fn eligible(&self) -> bool {
        self.completion_state == IntervalCompletionState::Completed
    }
}

impl ExposureIntervals {
    fn eligible_unit_hours(&self) -> u64 {
        self.intervals
            .values()
            .filter(|interval| interval.eligible())
            .map(|interval| u64::from(interval.exposure_unit_hours))
            .sum()
    }

    pub(super) fn report(&self, revision: u64, name: &str) -> serde_json::Value {
        let mut eligible = Vec::new();
        let mut excluded = Vec::new();
        let mut excluded_hours = 0u64;
        let mut sources = BTreeMap::new();
        for (id, interval) in &self.intervals {
            sources.insert(id,serde_json::json!({"campaign_id":self.campaign_id,"interval_id":id,
                "completion_state":interval.completion_state,"exposure_unit_hours":interval.exposure_unit_hours,
                "eligible":interval.eligible()}));
            if interval.eligible() {
                eligible.push(id);
            } else {
                excluded.push(id);
                excluded_hours += u64::from(interval.exposure_unit_hours);
            }
        }
        serde_json::json!({"revision":revision,"record_id":name,"campaign_id":self.campaign_id,
            "eligible_unit_hours":self.eligible_unit_hours(),"excluded_unit_hours":excluded_hours,
            "eligible_interval_ids":eligible,"excluded_interval_ids":excluded,
            "intervals":self.intervals,"interval_sources":sources})
    }

    pub(super) fn validate(&self) -> Result<()> {
        id(&self.campaign_id)?;
        if !(1..=1024).contains(&self.intervals.len()) {
            return Err("exposure aggregation requires 1 to 1024 recorded intervals".into());
        }
        for (name, interval) in &self.intervals {
            id(name)?;
            if interval.exposure_unit_hours == 0 {
                return Err(
                    format!("interval {name:?} requires positive exposure_unit_hours").into(),
                );
            }
        }
        Ok(())
    }
}

/// Store the local exposure intervals record and its authored identifiers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetReliabilityExposureIntervals {
    id: String,
    record: ExposureIntervals,
}

impl SetReliabilityExposureIntervals {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .reliability_fixture
            .exposure_intervals
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RateEstimate {
    exposure_id: String,
    classifications: BTreeMap<String, EventClassification>,
    events: BTreeMap<String, ObservedEvent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum EventClassification {
    Qualifying,
    NonProduct,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ObservedEvent {
    unit_id: String,
    classification_id: String,
}

fn rate_per_unit_hour(events: u64, exposure: u64) -> Option<f64> {
    (exposure > 0).then(|| events as f64 / exposure as f64)
}

impl RateEstimate {
    pub(super) fn report(
        &self,
        revision: u64,
        name: &str,
        reliability: &ReliabilityFixture,
    ) -> serde_json::Value {
        let exposure = &reliability.exposure_intervals[&self.exposure_id];
        let unit_hours = exposure.eligible_unit_hours();
        let mut included = Vec::new();
        let mut excluded = Vec::new();
        let mut event_sources = BTreeMap::new();
        for (id, event) in &self.events {
            event_sources.insert(id,serde_json::json!({"event_id":id,"unit_id":event.unit_id,
                "classification_id":event.classification_id,"classification":self.classifications[&event.classification_id]}));
            if self.classifications.get(&event.classification_id)
                == Some(&EventClassification::Qualifying)
            {
                included.push(id);
            } else {
                excluded.push(id);
            }
        }
        serde_json::json!({"revision":revision,"record_id":name,"exposure_id":self.exposure_id,
            "qualifying_event_count":included.len(),"eligible_unit_hours":unit_hours,
            "qualifying_event_ids":included,"excluded_event_ids":excluded,
            "rate_per_unit_hour":rate_per_unit_hour(included.len() as u64,unit_hours),
            "rate_unit":"qualifying_events_per_unit_hour","event_sources":event_sources,
            "denominator_source":{"exposure_id":self.exposure_id,"campaign_id":exposure.campaign_id,
                "eligible_unit_hours":unit_hours,"interval_ids":exposure.intervals.iter().filter_map(|(id,row)|
                    row.eligible().then_some(id)).collect::<Vec<_>>()}})
    }

    pub(super) fn validate(&self, reliability: &ReliabilityFixture) -> Result<()> {
        id(&self.exposure_id)?;
        if !reliability
            .exposure_intervals
            .contains_key(&self.exposure_id)
        {
            return Err(format!("unknown exposure record {:?}", self.exposure_id).into());
        }
        if !(1..=128).contains(&self.classifications.len()) || self.events.len() > 1024 {
            return Err(
                "rate estimate requires 1 to 128 classifications and at most 1024 events".into(),
            );
        }
        for classification in self.classifications.keys() {
            id(classification)?;
        }
        for (name, event) in &self.events {
            id(name)?;
            id(&event.unit_id)?;
            if !self.classifications.contains_key(&event.classification_id) {
                return Err(format!(
                    "event {name:?} references unknown classification {:?}",
                    event.classification_id
                )
                .into());
            }
        }
        Ok(())
    }
}

/// Store the local rate estimates record and its authored identifiers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetReliabilityRateEstimate {
    id: String,
    record: RateEstimate,
}

impl SetReliabilityRateEstimate {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate(&board.reliability_fixture)?;
        board
            .reliability_fixture
            .rate_estimates
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ConfidenceBound {
    exposure_id: String,
    observed_events: u32,
    confidence_level_ppm: u32,
    method: BoundMethod,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum BoundMethod {
    PoissonZeroEventsOneSided,
}

impl ConfidenceBound {
    pub(super) fn report(
        &self,
        revision: u64,
        name: &str,
        reliability: &ReliabilityFixture,
    ) -> serde_json::Value {
        let exposure = &reliability.exposure_intervals[&self.exposure_id];
        let unit_hours = exposure.eligible_unit_hours();
        let confidence = f64::from(self.confidence_level_ppm) / 1_000_000.0;
        // With zero events, exp(-rate * exposure) equals the upper-tail
        // error probability 1 - confidence at the one-sided upper bound.
        let upper = (unit_hours > 0).then(|| -(-confidence).ln_1p() / unit_hours as f64);
        serde_json::json!({"revision":revision,"record_id":name,"exposure_id":self.exposure_id,
            "method":self.method,"confidence_level_ppm":self.confidence_level_ppm,
            "observed_events":self.observed_events,"eligible_unit_hours":unit_hours,
            "lower_per_unit_hour":upper.map(|_|0.0),"upper_per_unit_hour":upper,
            "input_source":{"method":self.method,"confidence_level_ppm":self.confidence_level_ppm,
                "exposure_id":self.exposure_id,"campaign_id":exposure.campaign_id,
                "eligible_interval_ids":exposure.intervals.iter().filter_map(|(id,row)|row.eligible().then_some(id)).collect::<Vec<_>>()}})
    }

    pub(super) fn validate(&self, reliability: &ReliabilityFixture) -> Result<()> {
        id(&self.exposure_id)?;
        if !reliability
            .exposure_intervals
            .contains_key(&self.exposure_id)
        {
            return Err(
                format!("unknown confidence exposure record {:?}", self.exposure_id).into(),
            );
        }
        if self.observed_events != 0 {
            return Err("the zero-event Poisson bound requires zero observed_events".into());
        }
        if !(1..1_000_000).contains(&self.confidence_level_ppm) {
            return Err(
                "confidence_level_ppm must be greater than zero and less than 1000000".into(),
            );
        }
        Ok(())
    }
}

/// Store the local confidence bounds record and its authored identifiers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetReliabilityConfidenceBound {
    id: String,
    record: ConfidenceBound,
}

impl SetReliabilityConfidenceBound {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate(&board.reliability_fixture)?;
        board
            .reliability_fixture
            .confidence_bounds
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StratifiedComparison {
    comparison_id: String,
    excluded_strata: BTreeSet<String>,
    observations: BTreeMap<String, StratifiedObservation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StratifiedObservation {
    temperature_stratum: String,
    temperature_millicelsius: i32,
    design_revision: u64,
    exposure_unit_hours: u32,
    qualifying_events: u32,
}

#[derive(Default)]
struct StratumTotal<'a> {
    exposure_unit_hours: u64,
    qualifying_events: u64,
    observation_ids: Vec<&'a str>,
}

struct TemperatureTotals<'a> {
    temperature_millicelsius: i32,
    revisions: BTreeMap<u64, StratumTotal<'a>>,
}

impl StratifiedComparison {
    pub(super) fn report(&self, revision: u64, name: &str) -> serde_json::Value {
        let mut totals: BTreeMap<&str, TemperatureTotals<'_>> = BTreeMap::new();
        for (id, observation) in &self.observations {
            if self
                .excluded_strata
                .contains(&observation.temperature_stratum)
            {
                continue;
            }
            let temperature = totals
                .entry(&observation.temperature_stratum)
                .or_insert_with(|| TemperatureTotals {
                    temperature_millicelsius: observation.temperature_millicelsius,
                    revisions: BTreeMap::new(),
                });
            let cell = temperature
                .revisions
                .entry(observation.design_revision)
                .or_default();
            cell.exposure_unit_hours += u64::from(observation.exposure_unit_hours);
            cell.qualifying_events += u64::from(observation.qualifying_events);
            cell.observation_ids.push(id);
        }
        let strata:BTreeMap<_,_>=totals.into_iter().map(|(label,temperature)| {
            let revisions:BTreeMap<_,_>=temperature.revisions.into_iter().map(|(rev,cell)|{
                (rev,serde_json::json!({"qualifying_events":cell.qualifying_events,
                    "exposure_unit_hours":cell.exposure_unit_hours,"observation_ids":cell.observation_ids,
                    "rate_per_unit_hour":rate_per_unit_hour(cell.qualifying_events,cell.exposure_unit_hours)}))
            }).collect();
            (label,serde_json::json!({"temperature_millicelsius":temperature.temperature_millicelsius,
                "input_source":{"temperature_stratum":label,
                    "design_revision_ids":revisions.keys().collect::<Vec<_>>()},
                "revisions":revisions}))
        }).collect();
        serde_json::json!({"revision":revision,"record_id":name,"comparison_id":self.comparison_id,
            "excluded_temperature_strata":self.excluded_strata,"strata":strata})
    }

    pub(super) fn validate(&self) -> Result<()> {
        id(&self.comparison_id)?;
        if !(1..=1024).contains(&self.observations.len()) {
            return Err("stratified comparison requires 1 to 1024 observations".into());
        }
        let mut temperatures = BTreeMap::new();
        for (id_value, observation) in &self.observations {
            id(id_value)?;
            id(&observation.temperature_stratum)?;
            if observation.design_revision == 0
                || observation.exposure_unit_hours == 0
                || observation.temperature_millicelsius < -273_150
            {
                return Err(format!("observation {id_value:?} requires a positive revision and exposure and a valid temperature").into());
            }
            if temperatures
                .insert(
                    observation.temperature_stratum.as_str(),
                    observation.temperature_millicelsius,
                )
                .is_some_and(|prior| prior != observation.temperature_millicelsius)
            {
                return Err(format!(
                    "stratum {:?} has inconsistent recorded temperatures",
                    observation.temperature_stratum
                )
                .into());
            }
        }
        for excluded in &self.excluded_strata {
            if !temperatures.contains_key(excluded.as_str()) {
                return Err(format!("unknown excluded temperature stratum {excluded:?}").into());
            }
        }
        Ok(())
    }
}

/// Store the local stratified comparisons record and its authored identifiers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetReliabilityStratifiedComparison {
    id: String,
    record: StratifiedComparison,
}

impl SetReliabilityStratifiedComparison {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .reliability_fixture
            .stratified_comparisons
            .insert(self.id, self.record);
        Ok(())
    }
}
