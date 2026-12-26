//! Board-local X-ray inspection study inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct XrayFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    joint_inventories: BTreeMap<String, HiddenJointInventory>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    view_angles: BTreeMap<String, ViewAngleAssignment>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    void_fractions: BTreeMap<String, VoidFractionMeasurement>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    bridges: BTreeMap<String, BridgeAnnotation>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    sampling_rules: BTreeMap<String, InspectionSamplingRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct HiddenJointInventory {
    package: String,
    package_type: String,
    declared_balls: u32,
    visible_balls: u32,
}

impl HiddenJointInventory {
    fn validate(&self) -> Result<()> {
        id(&self.package)?;
        match self.package_type.as_str() {
            "bga" | "qfn" | "lga" | "pop" => {}
            _ => return Err("unknown hidden joint package type".into()),
        }
        if !(1..=10_000).contains(&self.declared_balls) {
            return Err("declared joint count must be 1 to 10000".into());
        }
        if self.visible_balls > self.declared_balls {
            return Err("visible joint count must not exceed declared joints".into());
        }
        Ok(())
    }
}

impl XrayFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_joint_inventories()
            && !self.has_view_angles()
            && !self.has_void_fractions()
            && !self.has_bridges()
            && !self.has_sampling_rules()
    }

    pub(crate) fn joint_inventory_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .joint_inventories
            .get(name)
            .ok_or_else(|| format!("unknown hidden joint inventory {name:?}"))?;
        let hidden = record.declared_balls - record.visible_balls;
        let balls: Vec<String> = (1..=record.declared_balls)
            .map(|ball| format!("{}-{ball}", record.package))
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"inventory_id":name,"inputs":record,
            "package":record.package,"package_type":record.package_type,
            "declared_balls":record.declared_balls,"visible_balls":record.visible_balls,
            "hidden_balls":hidden,"balls":balls,
            "outcome":if hidden > 0 { "hidden_joints_inventoried" } else { "all_joints_visible" },
        }))
    }

    pub(crate) fn has_joint_inventories(&self) -> bool {
        !self.joint_inventories.is_empty()
    }

    pub(crate) fn view_angle_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .view_angles
            .get(name)
            .ok_or_else(|| format!("unknown view angle assignment {name:?}"))?;
        let projection_key = format!(
            "{}:oblique={}:azimuth={}",
            record.projection, record.oblique_deg, record.azimuth_deg
        );
        Ok(serde_json::json!({
            "revision":revision,"projection_id":name,"inputs":record,
            "projection":record.projection,"oblique_deg":record.oblique_deg,
            "azimuth_deg":record.azimuth_deg,"projection_key":projection_key,
            "outcome":"angle_assigned",
        }))
    }

    pub(crate) fn has_view_angles(&self) -> bool {
        !self.view_angles.is_empty()
    }

    pub(crate) fn void_fraction_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .void_fractions
            .get(name)
            .ok_or_else(|| format!("unknown void fraction measurement {name:?}"))?;
        let void_percent = record.void_area_mm2 * 100 / record.measured_area_mm2;
        let outcome = if void_percent == 0 {
            "no_void"
        } else if void_percent >= 25 {
            "void_limit_exceeded"
        } else {
            "within_void_limit"
        };
        Ok(serde_json::json!({
            "revision":revision,"measurement_id":name,"inputs":record,
            "joint":record.joint,"measured_area_mm2":record.measured_area_mm2,
            "void_area_mm2":record.void_area_mm2,"void_percent":void_percent,
            "outcome":outcome,
        }))
    }

    pub(crate) fn has_void_fractions(&self) -> bool {
        !self.void_fractions.is_empty()
    }

    pub(crate) fn bridge_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .bridges
            .get(name)
            .ok_or_else(|| format!("unknown bridge annotation {name:?}"))?;
        Ok(serde_json::json!({
            "revision":revision,"annotation_id":name,"inputs":record,
            "package":record.package,"first_ball":record.first_ball,
            "second_ball":record.second_ball,
            "neighboring_balls":[record.first_ball, record.second_ball],
            "resistance_m_ohm":record.resistance_m_ohm,"outcome":"bridge_identified",
        }))
    }

    pub(crate) fn bridge_ids(&self) -> impl Iterator<Item = &str> {
        self.bridges.keys().map(String::as_str)
    }

    pub(crate) fn has_bridges(&self) -> bool {
        !self.bridges.is_empty()
    }

    pub(crate) fn sampling_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .sampling_rules
            .get(name)
            .ok_or_else(|| format!("unknown inspection sampling rule {name:?}"))?;
        let sample_count = (u64::from(record.lot_size) * u64::from(record.sampling_percent))
            .div_ceil(100)
            .max(1);
        let outcome = if sample_count == u64::from(record.lot_size) {
            "full_lot_sample"
        } else {
            "partial_lot_sample"
        };
        Ok(serde_json::json!({
            "revision":revision,"rule_id":name,"inputs":record,"lot":record.lot,
            "lot_size":record.lot_size,"sampling_percent":record.sampling_percent,
            "defect_limit":record.defect_limit,"sample_count":sample_count,
            "outcome":outcome,
        }))
    }

    pub(crate) fn has_sampling_rules(&self) -> bool {
        !self.sampling_rules.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, record) in &self.joint_inventories {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.view_angles {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.void_fractions {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.bridges {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.sampling_rules {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Record a package's declared and visible joints for X-ray inspection.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetHiddenJointInventory {
    id: String,
    record: HiddenJointInventory,
}

impl SetHiddenJointInventory {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .xray_fixture
            .joint_inventories
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ViewAngleAssignment {
    projection: String,
    oblique_deg: u32,
    azimuth_deg: u32,
}

impl ViewAngleAssignment {
    fn validate(&self) -> Result<()> {
        id(&self.projection)?;
        if self.oblique_deg > 90 {
            return Err("x-ray oblique angle must be at most 90 degrees".into());
        }
        if self.azimuth_deg > 359 {
            return Err("x-ray azimuth must be at most 359 degrees".into());
        }
        Ok(())
    }
}

/// Record an X-ray projection's view angle assignment.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetViewAngleAssignment {
    id: String,
    record: ViewAngleAssignment,
}

impl SetViewAngleAssignment {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.xray_fixture.view_angles.insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct VoidFractionMeasurement {
    joint: String,
    measured_area_mm2: u32,
    void_area_mm2: u32,
}

impl VoidFractionMeasurement {
    fn validate(&self) -> Result<()> {
        id(&self.joint)?;
        if !(1..=100_000).contains(&self.measured_area_mm2) {
            return Err("void measured area must be 1 to 100000 square millimetres".into());
        }
        if self.void_area_mm2 > self.measured_area_mm2 {
            return Err("void area must not exceed the measured area".into());
        }
        Ok(())
    }
}

/// Record a joint's measured and void areas for X-ray void fraction review.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetVoidFractionMeasurement {
    id: String,
    record: VoidFractionMeasurement,
}

impl SetVoidFractionMeasurement {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .xray_fixture
            .void_fractions
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct BridgeAnnotation {
    package: String,
    first_ball: String,
    second_ball: String,
    resistance_m_ohm: u32,
}

impl BridgeAnnotation {
    fn validate(&self) -> Result<()> {
        id(&self.package)?;
        id(&self.first_ball)?;
        id(&self.second_ball)?;
        if self.first_ball == self.second_ball {
            return Err("bridge annotation must name two distinct balls".into());
        }
        if !(1..=100_000).contains(&self.resistance_m_ohm) {
            return Err("bridge resistance must be 1 to 100000 milliohms".into());
        }
        Ok(())
    }
}

/// Record a solder bridge between two neighboring package balls.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBridgeAnnotation {
    id: String,
    record: BridgeAnnotation,
}

impl SetBridgeAnnotation {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.xray_fixture.bridges.insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct InspectionSamplingRule {
    lot: String,
    lot_size: u32,
    sampling_percent: u32,
    defect_limit: u32,
}

impl InspectionSamplingRule {
    fn validate(&self) -> Result<()> {
        id(&self.lot)?;
        if !(1..=1_000_000).contains(&self.lot_size) {
            return Err("inspection lot size must be 1 to 1000000".into());
        }
        if !(1..=100).contains(&self.sampling_percent) {
            return Err("inspection sampling percent must be 1 to 100".into());
        }
        if self.defect_limit > self.lot_size {
            return Err("inspection defect limit must not exceed the lot size".into());
        }
        Ok(())
    }
}

/// Record an X-ray inspection sampling rule for a production lot.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetInspectionSamplingRule {
    id: String,
    record: InspectionSamplingRule,
}

impl SetInspectionSamplingRule {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .xray_fixture
            .sampling_rules
            .insert(self.id, self.record);
        Ok(())
    }
}
