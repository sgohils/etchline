use super::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FixtureProfile {
    fixture_id: String,
    channel_id: String,
    profile_id: String,
    raw_uv: i64,
    profiles: BTreeMap<String, i64>,
}

impl FixtureProfile {
    fn correction_uv(&self) -> Result<i64> {
        self.profiles
            .get(&self.profile_id)
            .copied()
            .ok_or_else(|| format!("unknown calibration profile {:?}", self.profile_id).into())
    }

    fn corrected_uv(&self) -> Result<i64> {
        self.raw_uv
            .checked_add(self.correction_uv()?)
            .ok_or_else(|| "corrected fixture voltage exceeds the signed microvolt range".into())
    }

    pub(super) fn report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":self,"unit":"uV",
            "input_source":{"fixture_id":self.fixture_id,"channel_id":self.channel_id,
                "profile_id":self.profile_id},
            "raw_uv":self.raw_uv,"correction_uv":self.correction_uv()?,
            "corrected_uv":self.corrected_uv()?,
        }))
    }

    pub(super) fn validate(&self) -> Result<()> {
        id(&self.fixture_id)?;
        id(&self.channel_id)?;
        id(&self.profile_id)?;
        if !(1..=32).contains(&self.profiles.len()) {
            return Err("a calibration fixture requires 1 to 32 profiles".into());
        }
        for name in self.profiles.keys() {
            id(name)?;
        }
        self.corrected_uv()?;
        Ok(())
    }
}

/// Record a fixture channel reading and its selected calibration profile.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCalibrationFixtureProfile {
    id: String,
    record: FixtureProfile,
}

impl SetCalibrationFixtureProfile {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .test_results
            .calibration_profiles
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReviewRequest {
    pub id: String,
    pub against: Option<u64>,
    #[serde(default)]
    pub evidence: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReferencePoint {
    reference_id: String,
    reference_voltage_uv: i64,
    measured_voltage_uv: i64,
}

impl ReferencePoint {
    pub(super) fn report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let correction_uv = self.correction_uv()?;
        let corrected_uv = self
            .measured_voltage_uv
            .checked_add(correction_uv)
            .ok_or("corrected reference voltage exceeds the signed microvolt range")?;
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":self,"unit":"uV",
            "input_source":{"reference_id":self.reference_id},
            "rule":"reference_voltage_minus_measured_voltage",
            "correction_uv":correction_uv,"corrected_uv":corrected_uv,
        }))
    }

    fn correction_uv(&self) -> Result<i64> {
        self.reference_voltage_uv
            .checked_sub(self.measured_voltage_uv)
            .ok_or_else(|| "reference correction exceeds the signed microvolt range".into())
    }

    pub(super) fn validate(&self) -> Result<()> {
        id(&self.reference_id)?;
        self.correction_uv()?;
        Ok(())
    }
}

/// Record an authored calibration reference and its measured voltage.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCalibrationReference {
    id: String,
    record: ReferencePoint,
}

impl SetCalibrationReference {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .test_results
            .calibration_references
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UncertaintyBudget {
    range_id: String,
    contributors: BTreeMap<String, UncertaintyContributor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct UncertaintyContributor {
    standard_uncertainty_uv: u32,
}

impl UncertaintyBudget {
    pub(super) fn report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let sum_squares: u128 = self
            .contributors
            .values()
            .map(|contributor| u128::from(contributor.standard_uncertainty_uv).pow(2))
            .sum();
        let floor = sum_squares.isqrt();
        // The nearest-integer cutoff is (floor + 1/2)^2. The squares sum is integral.
        let rounded = floor + u128::from(sum_squares - floor * floor > floor);
        let rounded_uv = u64::try_from(rounded)?;
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":self,
            "input_source":{"range_id":self.range_id,
                "contributors":self.contributors.keys().collect::<Vec<_>>()},
            "rule":"root_sum_square_of_independent_standard_uncertainties",
            "combined_standard_uncertainty_uv":rounded_uv,"precision_uv":1,
        }))
    }

    pub(super) fn validate(&self) -> Result<()> {
        id(&self.range_id)?;
        if !(1..=32).contains(&self.contributors.len()) {
            return Err(
                "a calibration range requires 1 to 32 independent uncertainty contributors".into(),
            );
        }
        for contributor in self.contributors.keys() {
            id(contributor)?;
        }
        Ok(())
    }
}

/// Record the board-local calibration uncertainties inputs.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCalibrationUncertainty {
    id: String,
    record: UncertaintyBudget,
}

impl SetCalibrationUncertainty {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .test_results
            .calibration_uncertainties
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ChannelMapping {
    fixture_id: String,
    channel_id: String,
    channels: BTreeMap<String, ChannelEndpoint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ChannelEndpoint {
    endpoint_id: String,
}

impl ChannelMapping {
    pub(super) fn report(
        &self,
        revision: u64,
        name: &str,
        board: &Board,
    ) -> Result<serde_json::Value> {
        let endpoint = self.selected_endpoint()?;
        let pad = board.pad(endpoint)?;
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":self,
            "input_source":{"fixture_id":self.fixture_id,"channel_id":self.channel_id,"endpoint_id":endpoint},
            "channel_id":self.channel_id,"endpoint_id":endpoint,"endpoint_center_um":crate::placement::pad_center(pad),
        }))
    }

    fn selected_endpoint(&self) -> Result<&str> {
        self.channels
            .get(&self.channel_id)
            .map(|target| target.endpoint_id.as_str())
            .ok_or_else(|| {
                format!(
                    "fixture {:?} has no channel {:?}",
                    self.fixture_id, self.channel_id
                )
                .into()
            })
    }

    pub(super) fn validate(&self, board: &Board) -> Result<()> {
        id(&self.fixture_id)?;
        id(&self.channel_id)?;
        if !(1..=32).contains(&self.channels.len()) {
            return Err("a calibration fixture mapping requires 1 to 32 channels".into());
        }
        for (channel, target) in &self.channels {
            id(channel)?;
            board.pad(&target.endpoint_id)?;
        }
        self.selected_endpoint()?;
        Ok(())
    }
}

/// Record the board-local calibration channel mappings inputs.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCalibrationChannelMapping {
    id: String,
    record: ChannelMapping,
}

impl SetCalibrationChannelMapping {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate(board)?;
        board
            .test_results
            .calibration_channel_mappings
            .insert(self.id, self.record);
        Ok(())
    }
}

const ABSOLUTE_ZERO_MILLICELSIUS: i32 = -273_150;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Applicability {
    channel_id: String,
    range_id: String,
    min_temperature_millicelsius: i32,
    max_temperature_millicelsius: i32,
    run_temperatures_millicelsius: BTreeMap<String, i32>,
}

impl Applicability {
    pub(super) fn report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let range = self.min_temperature_millicelsius..=self.max_temperature_millicelsius;
        let runs = self
            .run_temperatures_millicelsius
            .iter()
            .map(|(id, temperature)| {
                let within_range = range.contains(temperature);
                (
                    id,
                    serde_json::json!({
                        "temperature_millicelsius":temperature,"can_evaluate":within_range,
                        "outcome":if within_range {"within_range"} else {"outside_range"}
                    }),
                )
            })
            .collect::<BTreeMap<_, _>>();
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":self,"runs":runs,
            "input_source":{"channel_id":self.channel_id,"range_id":self.range_id,
                "run_temperatures_millicelsius":self.run_temperatures_millicelsius},
            "rule":"inclusive_temperature_interval",
        }))
    }

    pub(super) fn validate(&self) -> Result<()> {
        id(&self.channel_id)?;
        id(&self.range_id)?;
        if self.min_temperature_millicelsius < ABSOLUTE_ZERO_MILLICELSIUS
            || self.min_temperature_millicelsius > self.max_temperature_millicelsius
        {
            return Err("invalid calibration temperature interval".into());
        }
        if !(1..=32).contains(&self.run_temperatures_millicelsius.len()) {
            return Err("calibration applicability requires 1 to 32 run temperatures".into());
        }
        for (name, temperature) in &self.run_temperatures_millicelsius {
            id(name)?;
            if *temperature < ABSOLUTE_ZERO_MILLICELSIUS {
                return Err(
                    format!("run {name:?} records a temperature below absolute zero").into(),
                );
            }
        }
        Ok(())
    }
}

/// Record the board-local calibration applicabilities inputs.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCalibrationApplicability {
    id: String,
    record: Applicability,
}

impl SetCalibrationApplicability {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .test_results
            .calibration_applicabilities
            .insert(self.id, self.record);
        Ok(())
    }
}
