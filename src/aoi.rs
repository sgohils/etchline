//! Board-local automated optical inspection study inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct AoiFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    camera_coverages: BTreeMap<String, CameraFieldCoverage>,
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
    }

    pub(crate) fn has_camera_coverages(&self) -> bool {
        !self.camera_coverages.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, record) in &self.camera_coverages {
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
