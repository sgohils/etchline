//! Board-local assembly line setup inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct LineFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    feeder_slots: BTreeMap<String, FeederSlotAssignment>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    nozzles: BTreeMap<String, NozzleCompatibility>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    reel_offsets: BTreeMap<String, ReelOrientationOffset>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    tray_pockets: BTreeMap<String, TrayPocketIndex>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    changeovers: BTreeMap<String, ChangeoverCount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FeederSlotAssignment {
    reels: BTreeMap<String, String>,
}

impl FeederSlotAssignment {
    fn validate(&self) -> Result<()> {
        if !(1..=32).contains(&self.reels.len()) {
            return Err("a feeder slot assignment requires 1 to 32 reels".into());
        }
        for (reel, slot) in &self.reels {
            id(reel)?;
            id(slot)?;
        }
        Ok(())
    }
}

impl LineFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_feeder_slots()
            && !self.has_nozzles()
            && !self.has_reel_offsets()
            && !self.has_tray_pockets()
            && !self.has_changeovers()
    }

    pub(crate) fn feeder_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let assignment = self
            .feeder_slots
            .get(name)
            .ok_or_else(|| format!("unknown feeder slot assignment {name:?}"))?;
        let mut by_slot: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (reel, slot) in &assignment.reels {
            by_slot.entry(slot).or_default().push(reel);
        }
        let contested: Vec<_> = by_slot
            .iter()
            .filter(|(_, reels)| reels.len() > 1)
            .map(|(slot, _)| *slot)
            .collect();
        let reels: Vec<_> = assignment
            .reels
            .iter()
            .map(|(reel, slot)| serde_json::json!({"reel":reel,"slot":slot}))
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"assignment_id":name,"inputs":assignment,"reels":reels,
            "contested_slots":contested,
            "outcome":if contested.is_empty() { "slots_available" } else { "slot_conflict" },
        }))
    }

    pub(crate) fn has_feeder_slots(&self) -> bool {
        !self.feeder_slots.is_empty()
    }

    pub(crate) fn nozzle_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .nozzles
            .get(name)
            .ok_or_else(|| format!("unknown nozzle compatibility record {name:?}"))?;
        let shortfall = record
            .package_size_mm
            .saturating_sub(record.nozzle_capacity_mm);
        Ok(serde_json::json!({
            "revision":revision,"check_id":name,"inputs":record,
            "package":record.package,"nozzle":record.nozzle,
            "package_size_mm":record.package_size_mm,
            "nozzle_capacity_mm":record.nozzle_capacity_mm,
            "shortfall_mm":shortfall,
            "outcome":if shortfall > 0 { "nozzle_too_small" } else { "nozzle_compatible" },
        }))
    }

    pub(crate) fn has_nozzles(&self) -> bool {
        !self.nozzles.is_empty()
    }

    pub(crate) fn reel_offset_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .reel_offsets
            .get(name)
            .ok_or_else(|| format!("unknown reel orientation offset {name:?}"))?;
        let angle = (record.base_angle_degrees + record.quarter_turns * 90) % 360;
        Ok(serde_json::json!({
            "revision":revision,"offset_id":name,"inputs":record,"reel":record.reel,
            "base_angle_degrees":record.base_angle_degrees,
            "quarter_turns":record.quarter_turns,"angle_degrees":angle,
            "outcome":"pickup_angle_resolved",
        }))
    }

    pub(crate) fn has_reel_offsets(&self) -> bool {
        !self.reel_offsets.is_empty()
    }

    pub(crate) fn tray_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .tray_pockets
            .get(name)
            .ok_or_else(|| format!("unknown tray pocket index {name:?}"))?;
        let advanced = record.requested_index == record.skipped_index;
        let pickup_index = if advanced {
            record.requested_index + 1
        } else {
            record.requested_index
        };
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":record,"tray":record.tray,
            "requested_index":record.requested_index,"skipped_index":record.skipped_index,
            "pickup_index":pickup_index,
            "outcome":if advanced { "pickup_advanced" } else { "pickup_direct" },
        }))
    }

    pub(crate) fn tray_pocket_ids(&self) -> impl Iterator<Item = &str> {
        self.tray_pockets.keys().map(String::as_str)
    }

    pub(crate) fn has_tray_pockets(&self) -> bool {
        !self.tray_pockets.is_empty()
    }

    pub(crate) fn changeover_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .changeovers
            .get(name)
            .ok_or_else(|| format!("unknown changeover count record {name:?}"))?;
        let first: std::collections::BTreeSet<&str> =
            record.first_feeders.iter().map(String::as_str).collect();
        let second: std::collections::BTreeSet<&str> =
            record.second_feeders.iter().map(String::as_str).collect();
        let retained: Vec<_> = first.intersection(&second).copied().collect();
        let added: Vec<_> = second.difference(&first).copied().collect();
        let removed: Vec<_> = first.difference(&second).copied().collect();
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":record,
            "line":record.line,"first_job":record.first_job,"second_job":record.second_job,
            "retained_feeders":retained,"added_feeders":added,"removed_feeders":removed,
            "outcome":if retained.is_empty() { "changeover_required" } else { "shared_feeder_retained" },
        }))
    }

    pub(crate) fn has_changeovers(&self) -> bool {
        !self.changeovers.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, assignment) in &self.feeder_slots {
            id(name)?;
            assignment.validate()?;
        }
        for (name, record) in &self.nozzles {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.reel_offsets {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.tray_pockets {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.changeovers {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Assign reels to feeder slots for an assembly line fixture.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFeederSlotAssignment {
    id: String,
    assignment: FeederSlotAssignment,
}

impl SetFeederSlotAssignment {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.assignment.validate()?;
        board
            .line_fixture
            .feeder_slots
            .insert(self.id, self.assignment);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct NozzleCompatibility {
    package: String,
    nozzle: String,
    package_size_mm: u32,
    nozzle_capacity_mm: u32,
}

impl NozzleCompatibility {
    fn validate(&self) -> Result<()> {
        id(&self.package)?;
        id(&self.nozzle)?;
        if !(1..=1000).contains(&self.package_size_mm) {
            return Err("package size must be 1 to 1000 millimetres".into());
        }
        if !(1..=1000).contains(&self.nozzle_capacity_mm) {
            return Err("nozzle capacity must be 1 to 1000 millimetres".into());
        }
        Ok(())
    }
}

/// Record the package size and nozzle capacity to test for compatibility.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetNozzleCompatibility {
    id: String,
    record: NozzleCompatibility,
}

impl SetNozzleCompatibility {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.line_fixture.nozzles.insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ReelOrientationOffset {
    reel: String,
    base_angle_degrees: u32,
    quarter_turns: u32,
}

impl ReelOrientationOffset {
    fn validate(&self) -> Result<()> {
        id(&self.reel)?;
        if self.base_angle_degrees >= 360 {
            return Err("reel base angle must be below 360 degrees".into());
        }
        if self.quarter_turns > 3 {
            return Err("reel quarter turns must be 0 to 3".into());
        }
        Ok(())
    }
}

/// Record the base angle and quarter-turn offset for one reel.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetReelOrientationOffset {
    id: String,
    record: ReelOrientationOffset,
}

impl SetReelOrientationOffset {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.line_fixture.reel_offsets.insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TrayPocketIndex {
    tray: String,
    requested_index: u32,
    skipped_index: u32,
}

impl TrayPocketIndex {
    fn validate(&self) -> Result<()> {
        id(&self.tray)?;
        if !(1..=1000).contains(&self.requested_index) {
            return Err("tray requested index must be 1 to 1000".into());
        }
        if !(1..=1000).contains(&self.skipped_index) {
            return Err("tray skipped index must be 1 to 1000".into());
        }
        Ok(())
    }
}

/// Record a requested tray pocket and any skipped pocket at that position.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetTrayPocketIndex {
    id: String,
    record: TrayPocketIndex,
}

impl SetTrayPocketIndex {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.line_fixture.tray_pockets.insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ChangeoverCount {
    line: String,
    first_job: String,
    second_job: String,
    first_feeders: Vec<String>,
    second_feeders: Vec<String>,
}

impl ChangeoverCount {
    fn validate(&self) -> Result<()> {
        id(&self.line)?;
        id(&self.first_job)?;
        id(&self.second_job)?;
        Self::validate_feeders("first", &self.first_feeders)?;
        Self::validate_feeders("second", &self.second_feeders)?;
        Ok(())
    }

    fn validate_feeders(label: &str, feeders: &[String]) -> Result<()> {
        if !(1..=32).contains(&feeders.len()) {
            return Err(format!("changeover {label} job requires 1 to 32 feeders").into());
        }
        let mut seen = std::collections::BTreeSet::new();
        for feeder in feeders {
            id(feeder)?;
            if !seen.insert(feeder) {
                return Err("changeover feeder lists must not repeat a feeder".into());
            }
        }
        Ok(())
    }
}

/// Store the feeders loaded before and after a line changeover.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetChangeoverCount {
    id: String,
    record: ChangeoverCount,
}

impl SetChangeoverCount {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.line_fixture.changeovers.insert(self.id, self.record);
        Ok(())
    }
}
