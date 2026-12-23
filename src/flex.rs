//! Authored rigid-flex regions and bend geometry.

use crate::model::{Board, LIMIT, Rect, RectInput, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FlexConstruction {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    regions: BTreeMap<String, FlexRegion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FlexRegion {
    bounds: Rect,
    bend_zone: Rect,
}

fn validate_rect(rect: Rect) -> Result<()> {
    if (0..2).any(|axis| {
        rect.min[axis] < -LIMIT || rect.max[axis] > LIMIT || rect.min[axis] >= rect.max[axis]
    }) {
        return Err(
            "flex rectangle requires ordered coordinates within the board coordinate range".into(),
        );
    }
    Ok(())
}

impl FlexConstruction {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_regions()
    }

    fn region(&self, name: &str) -> Result<&FlexRegion> {
        self.regions
            .get(name)
            .ok_or_else(|| format!("unknown flex region {name:?}").into())
    }

    pub(crate) fn region_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let region = self.region(name)?;
        let inside = (0..2).all(|axis| {
            region.bend_zone.min[axis] >= region.bounds.min[axis]
                && region.bend_zone.max[axis] <= region.bounds.max[axis]
        });
        Ok(serde_json::json!({
            "revision":revision,"region_id":name,"bounds_um":region.bounds,"bend_zone_um":region.bend_zone,
            "outcome":if inside { "bend_inside_flex" } else { "bend_outside_flex" },
        }))
    }

    pub(crate) fn has_regions(&self) -> bool {
        !self.regions.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, region) in &self.regions {
            id(name)?;
            validate_rect(region.bounds)?;
            validate_rect(region.bend_zone)?;
        }
        Ok(())
    }
}

/// Store flexible region bounds and an authored bend zone on the flat board.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFlexRegion {
    id: String,
    bounds_mm: RectInput,
    bend_zone_mm: RectInput,
}

impl SetFlexRegion {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let region = FlexRegion {
            bounds: self.bounds_mm.resolve()?,
            bend_zone: self.bend_zone_mm.resolve()?,
        };
        board.flex_construction.regions.insert(self.id, region);
        Ok(())
    }
}
