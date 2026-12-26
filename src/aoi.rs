//! Board-local automated optical inspection study inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct AoiFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    camera_coverages: BTreeMap<String, CameraFieldCoverage>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    polarity_regions: BTreeMap<String, PolarityInspectionRegion>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    occlusion_masks: BTreeMap<String, OcclusionMask>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    defect_imports: BTreeMap<String, InspectionDefectImport>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    false_positives: BTreeMap<String, FalsePositiveDisposition>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CameraFieldCoverage {
    panel: String,
    panel_width_mm: u32,
    field_width_mm: u32,
    overlap_mm: u32,
}

impl CameraFieldCoverage {
    fn validate(&self) -> Result<()> {
        id(&self.panel)?;
        if !(1..=10_000).contains(&self.panel_width_mm) {
            return Err("camera panel width must be 1 to 10000 millimetres".into());
        }
        if !(1..=1000).contains(&self.field_width_mm) {
            return Err("camera field width must be 1 to 1000 millimetres".into());
        }
        if self.overlap_mm >= self.field_width_mm {
            return Err("camera view overlap must be smaller than the field width".into());
        }
        Ok(())
    }
}

impl AoiFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_camera_coverages()
            && !self.has_polarity_regions()
            && !self.has_occlusion_masks()
            && !self.has_defect_imports()
            && !self.has_false_positives()
    }

    pub(crate) fn camera_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .camera_coverages
            .get(name)
            .ok_or_else(|| format!("unknown camera field coverage {name:?}"))?;
        let usable = record.field_width_mm - record.overlap_mm;
        let span = record.panel_width_mm.saturating_sub(record.overlap_mm);
        let views = span.div_ceil(usable).max(1);
        let total_coverage_mm = views * record.field_width_mm - (views - 1) * record.overlap_mm;
        let outcome = if views == 1 {
            "single_view"
        } else if record.overlap_mm > 0 {
            "overlapping_views"
        } else {
            "adjacent_views"
        };
        Ok(serde_json::json!({
            "revision":revision,"coverage_id":name,"inputs":record,"panel":record.panel,
            "panel_width_mm":record.panel_width_mm,"field_width_mm":record.field_width_mm,
            "overlap_mm":record.overlap_mm,"views_required":views,
            "total_coverage_mm":total_coverage_mm,"outcome":outcome,
        }))
    }

    pub(crate) fn has_camera_coverages(&self) -> bool {
        !self.camera_coverages.is_empty()
    }

    pub(crate) fn polarity_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .polarity_regions
            .get(name)
            .ok_or_else(|| format!("unknown polarity inspection region {name:?}"))?;
        let base_mark = format!("cathode_{}", record.base_side);
        let expected_side = if record.mirrored {
            match record.base_side.as_str() {
                "left" => "right",
                _ => "left",
            }
        } else {
            record.base_side.as_str()
        };
        let expected_mark = format!("cathode_{expected_side}");
        Ok(serde_json::json!({
            "revision":revision,"region_id":name,"inputs":record,
            "region":record.region,"diode":record.diode,
            "base_mark":base_mark,"expected_mark":expected_mark,
            "mirrored":record.mirrored,
            "outcome":if record.mirrored { "mark_flipped" } else { "mark_expected" },
        }))
    }

    pub(crate) fn has_polarity_regions(&self) -> bool {
        !self.polarity_regions.is_empty()
    }

    pub(crate) fn occlusion_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .occlusion_masks
            .get(name)
            .ok_or_else(|| format!("unknown occlusion mask {name:?}"))?;
        let occluded = record.neighbor_height_mm > record.lead_height_mm
            && record.neighbor_distance_mm <= record.occlusion_reach_mm;
        Ok(serde_json::json!({
            "revision":revision,"mask_id":name,"inputs":record,
            "lead":record.lead,"neighbor":record.neighbor,
            "lead_height_mm":record.lead_height_mm,
            "neighbor_height_mm":record.neighbor_height_mm,
            "neighbor_distance_mm":record.neighbor_distance_mm,
            "occlusion_reach_mm":record.occlusion_reach_mm,
            "visible":!occluded,
            "outcome":if occluded { "lead_occluded" } else { "lead_visible" },
        }))
    }

    pub(crate) fn has_occlusion_masks(&self) -> bool {
        !self.occlusion_masks.is_empty()
    }

    pub(crate) fn defect_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .defect_imports
            .get(name)
            .ok_or_else(|| format!("unknown inspection defect import {name:?}"))?;
        let cell_x = (record.machine_x_mm - record.origin_x_mm) / record.cell_size_mm;
        let cell_y = (record.machine_y_mm - record.origin_y_mm) / record.cell_size_mm;
        let cell_id = format!("cell-{cell_x}-{cell_y}");
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":record,
            "inspector":record.inspector,
            "machine_x_mm":record.machine_x_mm,"machine_y_mm":record.machine_y_mm,
            "origin_x_mm":record.origin_x_mm,"origin_y_mm":record.origin_y_mm,
            "cell_size_mm":record.cell_size_mm,"cell_x":cell_x,"cell_y":cell_y,
            "cell_id":cell_id,"outcome":"cell_mapped",
        }))
    }

    pub(crate) fn defect_ids(&self) -> impl Iterator<Item = &str> {
        self.defect_imports.keys().map(String::as_str)
    }

    pub(crate) fn has_defect_imports(&self) -> bool {
        !self.defect_imports.is_empty()
    }

    pub(crate) fn disposition_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .false_positives
            .get(name)
            .ok_or_else(|| format!("unknown false positive disposition {name:?}"))?;
        let expired = record.current_footprint_revision > record.footprint_revision;
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":record,"waiver":record.waiver,
            "footprint_revision":record.footprint_revision,
            "current_footprint_revision":record.current_footprint_revision,
            "active":!expired,
            "outcome":if expired { "exception_expired" } else { "exception_active" },
        }))
    }

    pub(crate) fn has_false_positives(&self) -> bool {
        !self.false_positives.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, record) in &self.camera_coverages {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.polarity_regions {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.occlusion_masks {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.defect_imports {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.false_positives {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Record an AOI panel width, camera field width and required overlap.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCameraFieldCoverage {
    id: String,
    record: CameraFieldCoverage,
}

impl SetCameraFieldCoverage {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .aoi_fixture
            .camera_coverages
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PolarityInspectionRegion {
    region: String,
    diode: String,
    base_side: String,
    mirrored: bool,
}

impl PolarityInspectionRegion {
    fn validate(&self) -> Result<()> {
        id(&self.region)?;
        id(&self.diode)?;
        if self.base_side != "left" && self.base_side != "right" {
            return Err("polarity base side must be left or right".into());
        }
        Ok(())
    }
}

/// Record a polarity inspection region for a diode and its mirror state.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPolarityInspectionRegion {
    id: String,
    record: PolarityInspectionRegion,
}

impl SetPolarityInspectionRegion {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .aoi_fixture
            .polarity_regions
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct OcclusionMask {
    lead: String,
    neighbor: String,
    lead_height_mm: u32,
    neighbor_height_mm: u32,
    neighbor_distance_mm: u32,
    occlusion_reach_mm: u32,
}

impl OcclusionMask {
    fn validate(&self) -> Result<()> {
        id(&self.lead)?;
        id(&self.neighbor)?;
        if !(1..=1000).contains(&self.lead_height_mm)
            || !(1..=1000).contains(&self.neighbor_height_mm)
        {
            return Err("occlusion heights must be 1 to 1000 millimetres".into());
        }
        if self.neighbor_distance_mm > 1000 {
            return Err("neighbor distance must be at most 1000 millimetres".into());
        }
        if !(1..=1000).contains(&self.occlusion_reach_mm) {
            return Err("occlusion reach must be 1 to 1000 millimetres".into());
        }
        Ok(())
    }
}

/// Record a lead visibility check against a neighboring component height.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetOcclusionMask {
    id: String,
    record: OcclusionMask,
}

impl SetOcclusionMask {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .aoi_fixture
            .occlusion_masks
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct InspectionDefectImport {
    inspector: String,
    machine_x_mm: u32,
    machine_y_mm: u32,
    origin_x_mm: u32,
    origin_y_mm: u32,
    cell_size_mm: u32,
}

impl InspectionDefectImport {
    fn validate(&self) -> Result<()> {
        id(&self.inspector)?;
        if self.machine_x_mm < self.origin_x_mm || self.machine_y_mm < self.origin_y_mm {
            return Err("defect coordinate must lie beyond the machine origin".into());
        }
        if self.machine_x_mm > 100_000 || self.machine_y_mm > 100_000 {
            return Err("defect coordinates must be at most 100000 millimetres".into());
        }
        if !(1..=1000).contains(&self.cell_size_mm) {
            return Err("inspection cell size must be 1 to 1000 millimetres".into());
        }
        Ok(())
    }
}

/// Record a machine defect coordinate for cell registration.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetInspectionDefectImport {
    id: String,
    record: InspectionDefectImport,
}

impl SetInspectionDefectImport {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .aoi_fixture
            .defect_imports
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FalsePositiveDisposition {
    waiver: String,
    footprint_revision: u32,
    current_footprint_revision: u32,
}

impl FalsePositiveDisposition {
    fn validate(&self) -> Result<()> {
        id(&self.waiver)?;
        if self.footprint_revision == 0 || self.current_footprint_revision == 0 {
            return Err("footprint revisions must be at least 1".into());
        }
        Ok(())
    }
}

/// Record a false positive waiver and the footprint revision that justified it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFalsePositiveDisposition {
    id: String,
    record: FalsePositiveDisposition,
}

impl SetFalsePositiveDisposition {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .aoi_fixture
            .false_positives
            .insert(self.id, self.record);
        Ok(())
    }
}
