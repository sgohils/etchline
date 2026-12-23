//! Authored rigid-flex regions and bend geometry.

use crate::model::{Board, LIMIT, Point, Rect, RectInput, Result, Side, id, point};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FlexConstruction {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    regions: BTreeMap<String, FlexRegion>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    layer_availability: BTreeMap<String, LayerAvailability>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    bend_axes: BTreeMap<String, BendAxis>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    bend_radii: BTreeMap<String, BendRadiusCheck>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    stiffeners: BTreeMap<String, Stiffener>,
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
            && !self.has_layer_availability()
            && !self.has_bend_axes()
            && !self.has_bend_radii()
            && !self.has_stiffeners()
    }

    fn region(&self, name: &str) -> Result<&FlexRegion> {
        self.regions
            .get(name)
            .ok_or_else(|| format!("unknown flex region {name:?}").into())
    }

    pub(crate) fn axis_endpoints(&self, name: &str) -> Result<[Point; 2]> {
        Ok(self.axis(name)?.endpoints)
    }

    fn axis(&self, name: &str) -> Result<&BendAxis> {
        self.bend_axes
            .get(name)
            .ok_or_else(|| format!("unknown flex bend axis {name:?}").into())
    }

    pub(crate) fn stiffener_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let stiffener = self
            .stiffeners
            .get(name)
            .ok_or_else(|| format!("unknown flex stiffener {name:?}"))?;
        let bend = self.region(&stiffener.region_id)?.bend_zone;
        let intersection = Rect {
            min: std::array::from_fn(|axis| stiffener.bounds.min[axis].max(bend.min[axis])),
            max: std::array::from_fn(|axis| stiffener.bounds.max[axis].min(bend.max[axis])),
        };
        let overlap = (0..2)
            .all(|axis| intersection.min[axis] < intersection.max[axis])
            .then_some(intersection);
        let area = overlap.map_or(0, |rect| {
            i64::from(rect.max[0] - rect.min[0]) * i64::from(rect.max[1] - rect.min[1])
        });
        Ok(serde_json::json!({
            "revision":revision,"stiffener_id":name,"region_id":stiffener.region_id,"side":stiffener.side,
            "stiffener_um":stiffener.bounds,"bend_zone_um":bend,"overlap_um":overlap,"overlap_area_um2":area,
            "outcome":if overlap.is_some() { "bend_zone_overlap" } else { "clear" },
        }))
    }

    pub(crate) fn bend_radius_reports(&self, revision: u64) -> Result<Vec<serde_json::Value>> {
        self.bend_radii.iter().map(|(name,check)| {
            let axis = self.axis(&check.axis_id)?;
            let shortfall = check.minimum_um.saturating_sub(check.proposed_um);
            Ok(serde_json::json!({
                "revision":revision,"radius_id":name,"axis_id":check.axis_id,"region_id":axis.region_id,
                "minimum_um":check.minimum_um,"proposed_um":check.proposed_um,"shortfall_um":shortfall,
                "outcome":if shortfall > 0 { "below_minimum" } else { "within_limit" },
            }))
        }).collect()
    }

    pub(crate) fn bend_axis_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let axis = self.axis(name)?;
        let mut endpoints = axis.endpoints;
        endpoints.sort();
        Ok(serde_json::json!({
            "revision":revision,"axis_id":name,"region_id":axis.region_id,
            "authored_endpoints_um":axis.endpoints,"location_um":endpoints,
        }))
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

    pub(crate) fn has_stiffeners(&self) -> bool {
        !self.stiffeners.is_empty()
    }

    pub(crate) fn has_bend_radii(&self) -> bool {
        !self.bend_radii.is_empty()
    }

    pub(crate) fn has_bend_axes(&self) -> bool {
        !self.bend_axes.is_empty()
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
        for (name, axis) in &self.bend_axes {
            id(name)?;
            axis.validate(self)?;
        }
        for (name, check) in &self.bend_radii {
            id(name)?;
            check.validate(self)?;
        }
        for (name, stiffener) in &self.stiffeners {
            id(name)?;
            self.region(&stiffener.region_id)?;
            validate_rect(stiffener.bounds)?;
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

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct BendAxis {
    region_id: String,
    endpoints: [Point; 2],
}

impl BendAxis {
    fn validate(&self, flex: &FlexConstruction) -> Result<()> {
        let region = flex.region(&self.region_id)?;
        if self.endpoints[0] == self.endpoints[1] {
            return Err("a flex bend axis requires two distinct endpoints".into());
        }
        for endpoint in self.endpoints {
            if (0..2).any(|axis| {
                !(region.bend_zone.min[axis]..=region.bend_zone.max[axis]).contains(&endpoint[axis])
                    || !(region.bounds.min[axis]..=region.bounds.max[axis])
                        .contains(&endpoint[axis])
            }) {
                return Err(
                    "flex bend axis endpoints must be inside both the bend zone and flex region"
                        .into(),
                );
            }
        }
        Ok(())
    }
}

/// Record two distinct points defining the bend axis on the flat board.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFlexBendAxis {
    id: String,
    region_id: String,
    endpoints_mm: [[f64; 2]; 2],
}

impl SetFlexBendAxis {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let axis = BendAxis {
            region_id: self.region_id,
            endpoints: [point(self.endpoints_mm[0])?, point(self.endpoints_mm[1])?],
        };
        axis.validate(&board.flex_construction)?;
        board.flex_construction.bend_axes.insert(self.id, axis);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct BendRadiusCheck {
    axis_id: String,
    proposed_um: u32,
    minimum_um: u32,
}

impl BendRadiusCheck {
    fn validate(&self, flex: &FlexConstruction) -> Result<()> {
        flex.axis(&self.axis_id)?;
        if self.proposed_um == 0 || self.minimum_um == 0 {
            return Err("flex proposed and minimum radii must both be positive".into());
        }
        Ok(())
    }
}

/// Record a proposed fold radius and the specified minimum for its axis.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFlexBendRadius {
    id: String,
    radius: BendRadiusCheck,
}

impl SetFlexBendRadius {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.radius.validate(&board.flex_construction)?;
        board
            .flex_construction
            .bend_radii
            .insert(self.id, self.radius);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Stiffener {
    region_id: String,
    side: Side,
    bounds: Rect,
}

/// Record the flat footprint and side of a stiffener attached to a flex region.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFlexStiffener {
    id: String,
    region_id: String,
    side: Side,
    bounds_mm: RectInput,
}

impl SetFlexStiffener {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        board.flex_construction.region(&self.region_id)?;
        let stiffener = Stiffener {
            region_id: self.region_id,
            side: self.side,
            bounds: self.bounds_mm.resolve()?,
        };
        board
            .flex_construction
            .stiffeners
            .insert(self.id, stiffener);
        Ok(())
    }
}
