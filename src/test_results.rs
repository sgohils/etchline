//! Board-local production test result inputs.

use crate::model::{Board, Result, id};
mod calibration;
mod measurement;
pub(crate) use calibration::ReviewRequest as CalibrationReviewRequest;
pub use calibration::{
    SetCalibrationApplicability, SetCalibrationChannelMapping, SetCalibrationFixtureProfile,
    SetCalibrationReference, SetCalibrationUncertainty,
};
pub use measurement::{SetMeasurementBatch, SetMeasurementKeys, SetMeasurementReadings};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct TestResults {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    station_identities: BTreeMap<String, StationIdentity>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    calibration_expiries: BTreeMap<String, CalibrationExpiry>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    calibration_profiles: BTreeMap<String, calibration::FixtureProfile>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    measurement_readings: BTreeMap<String, measurement::ReadingSet>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    measurement_keys: BTreeMap<String, measurement::MeasurementKeys>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    measurement_batches: BTreeMap<String, measurement::MeasurementBatch>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    calibration_applicabilities: BTreeMap<String, calibration::Applicability>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    calibration_channel_mappings: BTreeMap<String, calibration::ChannelMapping>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    calibration_uncertainties: BTreeMap<String, calibration::UncertaintyBudget>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    calibration_references: BTreeMap<String, calibration::ReferencePoint>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    unit_results: BTreeMap<String, UnitResultIngestion>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    failure_localizations: BTreeMap<String, FailureLocalization>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    retest_lineages: BTreeMap<String, RetestLineage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StationIdentity {
    stations: BTreeMap<String, String>,
}

impl StationIdentity {
    fn validate(&self) -> Result<()> {
        if !(1..=32).contains(&self.stations.len()) {
            return Err("a station identity record requires 1 to 32 stations".into());
        }
        for (station, identifier) in &self.stations {
            id(station)?;
            id(identifier)?;
        }
        Ok(())
    }
}

impl IngestOutcome {
    fn label(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
        }
    }
}

impl TestResults {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_station_identities()
            && !self.has_calibration_expiries()
            && !self.has_calibration_profiles()
            && !self.has_measurement_readings()
            && !self.has_measurement_keys()
            && !self.has_measurement_batches()
            && !self.has_calibration_applicabilities()
            && !self.has_calibration_channel_mappings()
            && !self.has_calibration_uncertainties()
            && !self.has_calibration_references()
            && !self.has_unit_results()
            && !self.has_failure_localizations()
            && !self.has_retest_lineages()
    }

    pub(crate) fn station_identity_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .station_identities
            .get(name)
            .ok_or_else(|| format!("unknown station identity record {name:?}"))?;
        let mut by_identifier: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (station, identifier) in &record.stations {
            by_identifier.entry(identifier).or_default().push(station);
        }
        let duplicate_identifiers: Vec<_> = by_identifier
            .iter()
            .filter(|(_, stations)| stations.len() > 1)
            .map(|(identifier, _)| *identifier)
            .collect();
        let stations: Vec<_> = record
            .stations
            .iter()
            .map(|(station, identifier)| {
                serde_json::json!({"station":station,"identifier":identifier})
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":record,"stations":stations,
            "duplicate_identifiers":duplicate_identifiers,
            "outcome":if duplicate_identifiers.is_empty() { "identifiers_distinct" } else { "identifier_conflict" },
        }))
    }

    pub(crate) fn has_station_identities(&self) -> bool {
        !self.station_identities.is_empty()
    }

    pub(crate) fn calibration_expiry_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .calibration_expiries
            .get(name)
            .ok_or_else(|| format!("unknown calibration expiry record {name:?}"))?;
        let expires_day = u64::from(record.calibration_day) + u64::from(record.valid_days);
        let measurement_day = u64::from(record.measurement_day);
        let days_late = measurement_day.saturating_sub(expires_day);
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":record,
            "calibration_day":record.calibration_day,"valid_days":record.valid_days,
            "expires_day":expires_day,"measurement_day":measurement_day,
            "days_late":days_late,
            "outcome":if measurement_day > expires_day { "marked_for_review" } else { "calibration_current" },
        }))
    }

    pub(crate) fn calibration_profile_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.calibration_profiles
            .get(name)
            .ok_or_else(|| format!("unknown calibration fixture record {name:?}"))?
            .report(revision, name)
    }

    pub(crate) fn calibration_reference_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.calibration_references
            .get(name)
            .ok_or_else(|| format!("unknown calibration reference record {name:?}"))?
            .report(revision, name)
    }

    pub(crate) fn has_calibration_references(&self) -> bool {
        !self.calibration_references.is_empty()
    }

    pub(crate) fn has_calibration_uncertainties(&self) -> bool {
        !self.calibration_uncertainties.is_empty()
    }

    pub(crate) fn calibration_uncertainty_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.calibration_uncertainties
            .get(name)
            .ok_or_else(|| format!("unknown calibration uncertainties record {name:?}"))?
            .report(revision, name)
    }

    pub(crate) fn has_calibration_channel_mappings(&self) -> bool {
        !self.calibration_channel_mappings.is_empty()
    }

    pub(crate) fn calibration_channel_mapping_report(
        &self,
        revision: u64,
        name: &str,
        board: &Board,
    ) -> Result<serde_json::Value> {
        self.calibration_channel_mappings
            .get(name)
            .ok_or_else(|| format!("unknown calibration channel mappings record {name:?}"))?
            .report(revision, name, board)
    }

    pub(crate) fn has_calibration_applicabilities(&self) -> bool {
        !self.calibration_applicabilities.is_empty()
    }

    pub(crate) fn calibration_applicability_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.calibration_applicabilities
            .get(name)
            .ok_or_else(|| format!("unknown calibration applicabilities record {name:?}"))?
            .report(revision, name)
    }

    pub(crate) fn has_measurement_presentation(&self) -> bool {
        self.measurement_readings
            .values()
            .any(measurement::ReadingSet::has_presentation)
    }

    pub(crate) fn has_measurement_unit_conversions(&self) -> bool {
        self.measurement_readings
            .values()
            .any(measurement::ReadingSet::has_unit_conversions)
    }

    pub(crate) fn has_measurement_keys(&self) -> bool {
        !self.measurement_keys.is_empty()
    }

    pub(crate) fn has_measurement_batches(&self) -> bool {
        !self.measurement_batches.is_empty()
    }

    pub(crate) fn has_measurement_readings(&self) -> bool {
        !self.measurement_readings.is_empty()
    }

    pub(crate) fn measurement_readings_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.measurement_readings
            .get(name)
            .ok_or_else(|| format!("unknown measurement readings record {name:?}"))?
            .report(revision, name)
    }

    pub(crate) fn measurement_keys_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.measurement_keys
            .get(name)
            .ok_or_else(|| format!("unknown measurement keys record {name:?}"))?
            .report(revision, name)
    }

    pub(crate) fn measurement_batch_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.measurement_batches
            .get(name)
            .ok_or_else(|| format!("unknown measurement batches record {name:?}"))?
            .report(revision, name)
    }

    pub(crate) fn has_calibration_profiles(&self) -> bool {
        !self.calibration_profiles.is_empty()
    }

    pub(crate) fn has_calibration_expiries(&self) -> bool {
        !self.calibration_expiries.is_empty()
    }

    pub(crate) fn unit_result_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .unit_results
            .get(name)
            .ok_or_else(|| format!("unknown unit result ingestion record {name:?}"))?;
        let mut unique: BTreeMap<&str, IngestOutcome> = BTreeMap::new();
        let mut duplicates_ignored = 0usize;
        for receipt in &record.receipts {
            if unique.contains_key(receipt.receipt_id.as_str()) {
                duplicates_ignored += 1;
            } else {
                unique.insert(&receipt.receipt_id, receipt.outcome);
            }
        }
        let receipts: Vec<_> = unique
            .iter()
            .map(|(receipt, outcome)| {
                serde_json::json!({"receipt_id":receipt,"outcome":outcome.label()})
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":record,"unit_serial":record.unit_serial,
            "receipts":receipts,"ingested_count":receipts.len(),
            "duplicates_ignored":duplicates_ignored,"outcome":"receipts_ingested",
        }))
    }

    pub(crate) fn has_unit_results(&self) -> bool {
        !self.unit_results.is_empty()
    }

    pub(crate) fn failure_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .failure_localizations
            .get(name)
            .ok_or_else(|| format!("unknown failure localization record {name:?}"))?;
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":record,
            "probe":record.probe,"pad":record.pad,"outcome":"pad_resolved",
        }))
    }

    pub(crate) fn failure_localization_ids(&self) -> impl Iterator<Item = &str> {
        self.failure_localizations.keys().map(String::as_str)
    }

    pub(crate) fn has_failure_localizations(&self) -> bool {
        !self.failure_localizations.is_empty()
    }

    pub(crate) fn retest_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .retest_lineages
            .get(name)
            .ok_or_else(|| format!("unknown retest lineage record {name:?}"))?;
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":record,
            "unit_serial":record.unit_serial,
            "runs":[{"role":"original","run_id":record.original_run},
                    {"role":"retest","run_id":record.retest_run}],
            "outcome":"runs_linked",
        }))
    }

    pub(crate) fn has_retest_lineages(&self) -> bool {
        !self.retest_lineages.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, record) in &self.station_identities {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.calibration_references {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.calibration_uncertainties {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.calibration_channel_mappings {
            id(name)?;
            record.validate(board)?;
        }
        for (name, record) in &self.calibration_applicabilities {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.measurement_batches {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.measurement_keys {
            id(name)?;
            record.validate(board)?;
        }
        for (name, record) in &self.measurement_readings {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.calibration_profiles {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.calibration_expiries {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.unit_results {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.failure_localizations {
            id(name)?;
            record.validate(board)?;
        }
        for (name, record) in &self.retest_lineages {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Record the station identifiers used by a production test result fixture.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetStationIdentity {
    id: String,
    record: StationIdentity,
}

impl SetStationIdentity {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .test_results
            .station_identities
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CalibrationExpiry {
    calibration_day: u32,
    valid_days: u32,
    measurement_day: u32,
}

impl CalibrationExpiry {
    fn validate(&self) -> Result<()> {
        if !(1..=3650).contains(&self.valid_days) {
            return Err("calibration valid_days must be 1 to 3650 days".into());
        }
        if self.calibration_day > 1_000_000 || self.measurement_day > 1_000_000 {
            return Err("calibration days must not exceed 1000000".into());
        }
        if self.measurement_day < self.calibration_day {
            return Err("calibration measurement day cannot precede calibration".into());
        }
        Ok(())
    }
}

/// Record the calibration date, validity period and measurement day.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCalibrationExpiry {
    id: String,
    record: CalibrationExpiry,
}

impl SetCalibrationExpiry {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .test_results
            .calibration_expiries
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum IngestOutcome {
    Passed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct UnitReceipt {
    receipt_id: String,
    outcome: IngestOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct UnitResultIngestion {
    unit_serial: String,
    receipts: Vec<UnitReceipt>,
}

impl UnitResultIngestion {
    fn validate(&self) -> Result<()> {
        id(&self.unit_serial)?;
        if !(1..=1000).contains(&self.receipts.len()) {
            return Err("a unit result ingestion record requires 1 to 1000 receipts".into());
        }
        for receipt in &self.receipts {
            id(&receipt.receipt_id)?;
        }
        Ok(())
    }
}

/// Store the ordered result receipts presented for one unit serial.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetUnitResultIngestion {
    id: String,
    record: UnitResultIngestion,
}

impl SetUnitResultIngestion {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.test_results.unit_results.insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FailureLocalization {
    probe: String,
    pad: String,
}

impl FailureLocalization {
    fn validate(&self, board: &Board) -> Result<()> {
        id(&self.probe)?;
        board.pad(&self.pad)?;
        Ok(())
    }
}

/// Record the pad where a failed production probe was localized.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFailureLocalization {
    id: String,
    record: FailureLocalization,
}

impl SetFailureLocalization {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate(board)?;
        board
            .test_results
            .failure_localizations
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RetestLineage {
    unit_serial: String,
    original_run: String,
    retest_run: String,
}

impl RetestLineage {
    fn validate(&self) -> Result<()> {
        id(&self.unit_serial)?;
        id(&self.original_run)?;
        id(&self.retest_run)?;
        Ok(())
    }
}

/// Link the original and retest runs recorded for one repaired unit.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetRetestLineage {
    id: String,
    record: RetestLineage,
}

impl SetRetestLineage {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .test_results
            .retest_lineages
            .insert(self.id, self.record);
        Ok(())
    }
}
