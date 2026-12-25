//! Board-local reflow profile study inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReflowFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    thermocouples: BTreeMap<String, ThermocoupleAssignment>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    ramp_limits: BTreeMap<String, RampRateLimit>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    soaks: BTreeMap<String, SoakDuration>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    liquidus: BTreeMap<String, TimeAboveLiquidus>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    peak_reviews: BTreeMap<String, PeakTemperatureReview>,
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
            && !self.has_ramp_rate_limits()
            && !self.has_soak_durations()
            && !self.has_liquidus_intervals()
            && !self.has_peak_reviews()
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

    pub(crate) fn ramp_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .ramp_limits
            .get(name)
            .ok_or_else(|| format!("unknown ramp rate limit {name:?}"))?;
        let rise_c = record.end_c - record.start_c;
        let rise_c_per_s = rise_c / record.duration_s;
        let exceeds = rise_c_per_s > record.max_rise_c_per_s;
        Ok(serde_json::json!({
            "revision":revision,"limit_id":name,"inputs":record,"zone":record.zone,
            "start_c":record.start_c,"end_c":record.end_c,"duration_s":record.duration_s,
            "max_rise_c_per_s":record.max_rise_c_per_s,"rise_c_per_s":rise_c_per_s,
            "outcome":if exceeds { "ramp_exceeded" } else { "ramp_within_limit" },
        }))
    }

    pub(crate) fn has_ramp_rate_limits(&self) -> bool {
        !self.ramp_limits.is_empty()
    }

    pub(crate) fn soak_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .soaks
            .get(name)
            .ok_or_else(|| format!("unknown soak duration {name:?}"))?;
        let outside =
            record.excursion_c < record.soak_low_c || record.excursion_c > record.soak_high_c;
        let soak_segments_s = if outside {
            serde_json::json!([record.first_segment_s, record.second_segment_s])
        } else {
            serde_json::json!([record.first_segment_s
                + record.excursion_s
                + record.second_segment_s])
        };
        Ok(serde_json::json!({
            "revision":revision,"soak_id":name,"inputs":record,"zone":record.zone,
            "soak_low_c":record.soak_low_c,"soak_high_c":record.soak_high_c,
            "excursion_c":record.excursion_c,"excursion_s":record.excursion_s,
            "soak_segments_s":soak_segments_s,
            "outcome":if outside { "soak_split" } else { "soak_continuous" },
        }))
    }

    pub(crate) fn has_soak_durations(&self) -> bool {
        !self.soaks.is_empty()
    }

    pub(crate) fn liquidus_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .liquidus
            .get(name)
            .ok_or_else(|| format!("unknown time above liquidus {name:?}"))?;
        let (above_ms, outcome) = if record.pre_c >= record.liquidus_c {
            (u64::from(record.interval_ms), "fully_above")
        } else if record.post_c <= record.liquidus_c {
            (0, "below_liquidus")
        } else {
            (
                u64::from(record.interval_ms) * u64::from(record.post_c - record.liquidus_c)
                    / u64::from(record.post_c - record.pre_c),
                "crossing_fractional",
            )
        };
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":record,"zone":record.zone,
            "liquidus_c":record.liquidus_c,"pre_c":record.pre_c,"post_c":record.post_c,
            "interval_ms":record.interval_ms,"time_above_liquidus_ms":above_ms,
            "outcome":outcome,
        }))
    }

    pub(crate) fn liquidus_ids(&self) -> impl Iterator<Item = &str> {
        self.liquidus.keys().map(String::as_str)
    }

    pub(crate) fn has_liquidus_intervals(&self) -> bool {
        !self.liquidus.is_empty()
    }

    pub(crate) fn peak_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .peak_reviews
            .get(name)
            .ok_or_else(|| format!("unknown peak temperature review {name:?}"))?;
        let governing = record
            .ceilings
            .iter()
            .min_by_key(|ceiling| ceiling.ceiling_c)
            .ok_or_else(|| format!("peak temperature review {name:?} has no ceiling"))?;
        let lowest = governing.ceiling_c;
        let exceeded = record.measured_peak_c > lowest;
        Ok(serde_json::json!({
            "revision":revision,"review_id":name,"inputs":record,"profile":record.profile,
            "measured_peak_c":record.measured_peak_c,
            "governing_component":governing.component,"lowest_ceiling_c":lowest,
            "outcome":if exceeded { "ceiling_exceeded" } else { "within_ceiling" },
        }))
    }

    pub(crate) fn has_peak_reviews(&self) -> bool {
        !self.peak_reviews.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, record) in &self.thermocouples {
            id(name)?;
            record.validate(board)?;
        }
        for (name, record) in &self.ramp_limits {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.soaks {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.liquidus {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.peak_reviews {
            id(name)?;
            record.validate()?;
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

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RampRateLimit {
    zone: String,
    start_c: u32,
    end_c: u32,
    duration_s: u32,
    max_rise_c_per_s: u32,
}

impl RampRateLimit {
    fn validate(&self) -> Result<()> {
        id(&self.zone)?;
        if self.start_c >= self.end_c {
            return Err("ramp start temperature must be below its end temperature".into());
        }
        if self.end_c > 1000 {
            return Err("ramp end temperature must be at most 1000 degrees Celsius".into());
        }
        if !(1..=3600).contains(&self.duration_s) {
            return Err("ramp duration must be 1 to 3600 seconds".into());
        }
        if !(1..=1000).contains(&self.max_rise_c_per_s) {
            return Err("ramp limit must be 1 to 1000 degrees per second".into());
        }
        Ok(())
    }
}

/// Record a reflow zone ramp and its maximum allowed slope.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetRampRateLimit {
    id: String,
    record: RampRateLimit,
}

impl SetRampRateLimit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .reflow_fixture
            .ramp_limits
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SoakDuration {
    zone: String,
    soak_low_c: u32,
    soak_high_c: u32,
    first_segment_s: u32,
    excursion_c: u32,
    excursion_s: u32,
    second_segment_s: u32,
}

impl SoakDuration {
    fn validate(&self) -> Result<()> {
        id(&self.zone)?;
        if self.soak_low_c >= self.soak_high_c {
            return Err("soak low temperature must be below its high temperature".into());
        }
        if self.soak_high_c > 1000 || self.excursion_c > 1000 {
            return Err("soak temperatures must be at most 1000 degrees Celsius".into());
        }
        if !(1..=3600).contains(&self.first_segment_s)
            || !(1..=3600).contains(&self.second_segment_s)
        {
            return Err("soak segments must be 1 to 3600 seconds".into());
        }
        if !(1..=3600).contains(&self.excursion_s) {
            return Err("soak excursion must be 1 to 3600 seconds".into());
        }
        Ok(())
    }
}

/// Record a reflow soak interval and its excursion sample.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSoakDuration {
    id: String,
    record: SoakDuration,
}

impl SetSoakDuration {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.reflow_fixture.soaks.insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TimeAboveLiquidus {
    zone: String,
    liquidus_c: u32,
    pre_c: u32,
    post_c: u32,
    interval_ms: u32,
}

impl TimeAboveLiquidus {
    fn validate(&self) -> Result<()> {
        id(&self.zone)?;
        if self.pre_c >= self.post_c {
            return Err("liquidus pre temperature must be below post temperature".into());
        }
        if self.post_c > 1000 || !(1..=1000).contains(&self.liquidus_c) {
            return Err("liquidus temperatures must lie between 1 and 1000 degrees Celsius".into());
        }
        if !(1..=100_000).contains(&self.interval_ms) {
            return Err("liquidus sample interval must be 1 to 100000 milliseconds".into());
        }
        Ok(())
    }
}

/// Record a reflow temperature segment and its liquidus threshold.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetTimeAboveLiquidus {
    id: String,
    record: TimeAboveLiquidus,
}

impl SetTimeAboveLiquidus {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.reflow_fixture.liquidus.insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ComponentCeiling {
    component: String,
    ceiling_c: u32,
}

impl ComponentCeiling {
    fn validate(&self) -> Result<()> {
        id(&self.component)?;
        if !(1..=1000).contains(&self.ceiling_c) {
            return Err("component temperature ceiling must be 1 to 1000 degrees Celsius".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PeakTemperatureReview {
    profile: String,
    measured_peak_c: u32,
    ceilings: Vec<ComponentCeiling>,
}

impl PeakTemperatureReview {
    fn validate(&self) -> Result<()> {
        id(&self.profile)?;
        if !(1..=1000).contains(&self.measured_peak_c) {
            return Err("measured reflow peak must be 1 to 1000 degrees Celsius".into());
        }
        if self.ceilings.is_empty() {
            return Err("peak temperature review requires at least one component ceiling".into());
        }
        for ceiling in &self.ceilings {
            ceiling.validate()?;
        }
        Ok(())
    }
}

/// Record a measured reflow peak and the component temperature ceilings.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPeakTemperatureReview {
    id: String,
    record: PeakTemperatureReview,
}

impl SetPeakTemperatureReview {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .reflow_fixture
            .peak_reviews
            .insert(self.id, self.record);
        Ok(())
    }
}
