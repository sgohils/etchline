//! Authored rigid-flex regions and bend geometry.

use crate::model::{Board, LIMIT, Rect, RectInput, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FlexConstruction {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    regions: BTreeMap<String, FlexRegion>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    layer_availability: BTreeMap<String, LayerAvailability>,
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
        !self.has_regions() && !self.has_layer_availability()
    }

    fn region(&self, name: &str) -> Result<&FlexRegion> {
        self.regions
            .get(name)
            .ok_or_else(|| format!("unknown flex region {name:?}").into())
    }

    pub(crate) fn layer_availability_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .layer_availability
            .get(name)
            .ok_or_else(|| format!("unknown flex layer availability {name:?}"))?;
        let bounds = self.region(&record.region_id)?.bounds;
        let [left, bottom] = bounds.min;
        let [right, top] = bounds.max;
        let edge = match record.seam {
            RegionSide::Left => [[left, bottom], [left, top]],
            RegionSide::Right => [[right, bottom], [right, top]],
            RegionSide::Bottom => [[left, bottom], [right, bottom]],
            RegionSide::Top => [[left, top], [right, top]],
        };
        let layers: Vec<_> = board
            .copper_layer_names()
            .map(|layer| {
                let continues = record.flex_layers.contains(layer);
                serde_json::json!({
                    "layer":layer,"continues_into_flex":continues,
                    "terminates_at_um":(!continues).then_some(edge),
                })
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"availability_id":name,"region_id":record.region_id,
            "seam_um":edge,"layers":layers,
        }))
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

    pub(crate) fn has_layer_availability(&self) -> bool {
        !self.layer_availability.is_empty()
    }

    pub(crate) fn has_regions(&self) -> bool {
        !self.regions.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, region) in &self.regions {
            id(name)?;
            validate_rect(region.bounds)?;
            validate_rect(region.bend_zone)?;
        }
        for (name, availability) in &self.layer_availability {
            id(name)?;
            availability.validate(board)?;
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

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LayerAvailability {
    region_id: String,
    seam: RegionSide,
    flex_layers: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum RegionSide {
    Left,
    Right,
    Bottom,
    Top,
}

impl LayerAvailability {
    fn validate(&self, board: &Board) -> Result<()> {
        board.flex_construction.region(&self.region_id)?;
        for layer in &self.flex_layers {
            if !board
                .copper_layer_names()
                .any(|candidate| candidate == layer)
            {
                return Err(format!("unknown flex copper layer {layer:?}").into());
            }
        }
        Ok(())
    }
}

/// Declare which board copper layers continue past a seam into the flex region.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFlexLayerAvailability {
    id: String,
    availability: LayerAvailability,
}

impl SetFlexLayerAvailability {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.availability.validate(board)?;
        board
            .flex_construction
            .layer_availability
            .insert(self.id, self.availability);
        Ok(())
    }
}
