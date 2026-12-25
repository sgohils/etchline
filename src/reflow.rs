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
        !self.has_thermocouples() && !self.has_ramp_rate_limits()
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

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, record) in &self.thermocouples {
            id(name)?;
            record.validate(board)?;
        }
        for (name, record) in &self.ramp_limits {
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
