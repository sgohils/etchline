pub(crate) mod polygon;

use crate::geometry::CopperLayer;
use crate::geometry::{self, Connectivity, Copper, Item, hole_extent};
use crate::model::{Board, CLEARANCE, EDGE, Keepout, Point, Rect, Result, Side, size};
use i_overlay::core::overlay_rule::OverlayRule;
use polygon::{Path as Contour, Shape, boolean, bounds, corners, edges, obstacle, overlaps};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Connection {
    Solid,
    Thermal,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThermalSpokes {
    #[default]
    AxisAligned,
    Diagonal,
    Both,
    PadRelative,
}

fn default_spokes() -> Option<ThermalSpokes> {
    None
}

fn is_zero_priority(priority: &i32) -> bool {
    *priority == 0
}

fn close_contour(mut contour: Contour) -> Contour {
    if contour.first() != contour.last()
        && let Some(&first) = contour.first()
    {
        contour.push(first);
    }
    contour
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IslandRetention {
    minimum_area_um2: i64,
    exceptions: BTreeMap<String, Point>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IslandRetentionEdit {
    minimum_area_um2: i64,
    #[serde(default)]
    exceptions: Vec<IslandExceptionEdit>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IslandExceptionEdit {
    id: String,
    at: [f64; 2],
}

impl IslandRetention {
    fn from_edit(edit: IslandRetentionEdit) -> Result<Self> {
        let mut exceptions = BTreeMap::new();
        for exception in edit.exceptions {
            crate::model::id(&exception.id)?;
            let at = crate::model::point(exception.at)?;
            if exceptions.insert(exception.id.clone(), at).is_some() {
                return Err(
                    format!("duplicate island retention exception {}", exception.id).into(),
                );
            }
        }
        Ok(Self {
            minimum_area_um2: edit.minimum_area_um2,
            exceptions,
        })
    }

    fn validate(&self, bounds: Rect) -> Result<()> {
        let maximum_area = (2 * i64::from(crate::model::LIMIT)).pow(2);
        if !(1..=maximum_area).contains(&self.minimum_area_um2) || self.exceptions.len() > 64 {
            return Err(
                "island retention requires a positive board-scale area and at most 64 exceptions"
                    .into(),
            );
        }
        for (id, point) in &self.exceptions {
            crate::model::id(id)?;
            if (0..2).any(|axis| point[axis] <= bounds.min[axis] || point[axis] >= bounds.max[axis])
            {
                return Err(format!(
                    "island retention exception {id} lies outside the pour interior"
                )
                .into());
            }
        }
        Ok(())
    }

    fn classify(&self, shape: &Shape, bounds: Rect, area2: i64) -> IslandRetentionDecision {
        let above_threshold = area2 >= self.minimum_area_um2 * 2;
        let exception = if above_threshold {
            None
        } else {
            self.exceptions.iter().find(|&(_, point)| {
                polygon::contains(&shape[0], *point)
                    && !shape[1..]
                        .iter()
                        .any(|hole| polygon::contains(hole, *point))
            })
        };
        let reason = if above_threshold {
            "minimum_area_met"
        } else if exception.is_some() {
            "named_exception"
        } else {
            "below_minimum_area"
        };
        IslandRetentionDecision {
            bounds_um: bounds,
            area_um2: area2 as f64 / 2.0,
            minimum_area_um2: self.minimum_area_um2,
            retained: above_threshold || exception.is_some(),
            reason,
            exception: exception.map(|(id, at)| (id.clone(), *at)),
        }
    }
}

pub(crate) fn has_island_retention(board: &Board) -> bool {
    board
        .pours
        .values()
        .any(|pour| pour.island_retention.is_some())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThermalFallbackDisposition {
    AllowSolid,
    LeaveUnresolved,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThermalFallbackPolicy {
    minimum_spokes: u8,
    pad_decisions: BTreeMap<String, ThermalFallbackDisposition>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ThermalFallbackDecision {
    pad: String,
    minimum_spokes: u8,
    viable_spokes: usize,
    outcome: &'static str,
    failed_targets: Vec<ClippedThermalSpoke>,
}

pub(crate) fn has_thermal_fallback(board: &Board) -> bool {
    board
        .pours
        .values()
        .any(|pour| pour.thermal_fallback.is_some())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pour {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub net: String,
    #[serde(with = "pour_layer")]
    pub layer: CopperLayer,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inner_layer_name: Option<String>,
    pub bounds: Rect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub polygon: Option<Vec<Point>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cutouts: Vec<Vec<Point>>,
    #[serde(default, skip_serializing_if = "is_zero_priority")]
    pub priority: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearance_um: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_width_um: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub island_retention: Option<IslandRetention>,
    pub connection: Connection,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pad_overrides: BTreeMap<String, Connection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_connection: Option<Connection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thermal_fallback: Option<ThermalFallbackPolicy>,
    pub thermal_gap: Option<i32>,
    pub spoke_width: Option<i32>,
    #[serde(default = "default_spokes", skip_serializing_if = "Option::is_none")]
    pub thermal_spokes: Option<ThermalSpokes>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PourEdit {
    id: Option<String>,
    net: String,
    layer: String,
    min: Option<[f64; 2]>,
    max: Option<[f64; 2]>,
    polygon: Option<Vec<[f64; 2]>>,
    #[serde(default)]
    cutouts: Vec<Vec<[f64; 2]>>,
    #[serde(default)]
    priority: i32,
    clearance: Option<f64>,
    minimum_width: Option<f64>,
    island_retention: Option<IslandRetentionEdit>,
    connection: Connection,
    #[serde(default)]
    pad_overrides: BTreeMap<String, Connection>,
    via_connection: Option<Connection>,
    thermal_fallback: Option<ThermalFallbackPolicy>,
    thermal_gap: Option<f64>,
    spoke_width: Option<f64>,
    thermal_spokes: Option<ThermalSpokes>,
}

impl PourEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        board.require_net(&self.net)?;
        let (layer, inner_layer_name) = pour_layer::from_name(&self.layer, board)?;
        let (bounds, polygon) = match (self.min, self.max, self.polygon) {
            (Some(min), Some(max), None) => (Rect::from_mm(min, max)?, None),
            (None, None, Some(vertices)) => {
                let polygon = crate::model::Polygon::from_mm(vertices)?;
                let points = polygon.points().to_vec();
                let bounds = points.iter().fold(
                    Rect {
                        min: [i32::MAX; 2],
                        max: [i32::MIN; 2],
                    },
                    |mut bounds, point| {
                        for axis in 0..2 {
                            bounds.min[axis] = bounds.min[axis].min(point[axis]);
                            bounds.max[axis] = bounds.max[axis].max(point[axis]);
                        }
                        bounds
                    },
                );
                if self.id.is_none() {
                    return Err("polygonal copper pours require an id".into());
                }
                (bounds, Some(points))
            }
            _ => return Err("set either min/max bounds or a polygon contour".into()),
        };
        let cutouts = self
            .cutouts
            .into_iter()
            .map(|contour| {
                crate::model::Polygon::from_mm(contour)
                    .map(|polygon| close_contour(polygon.points().to_vec()))
            })
            .collect::<Result<Vec<_>>>()?;
        let cutouts = if cutouts.is_empty() {
            cutouts
        } else {
            if self.id.is_none() {
                return Err("copper pour cutouts require a named pour id".into());
            }
            let outer = polygon.clone().unwrap_or_else(|| corners(bounds).to_vec());
            crate::profile::Profile::new(close_contour(outer), cutouts)?.cutouts
        };
        if let Some(id) = &self.id {
            crate::model::id(id)?;
        }
        for endpoint in self.pad_overrides.keys() {
            if !endpoint.split_once('.').is_some_and(|(reference, pad)| {
                board
                    .components
                    .get(reference)
                    .is_some_and(|component| component.pads.contains_key(pad))
            }) {
                return Err(
                    format!("unknown placed pad {endpoint} in copper pour overrides").into(),
                );
            }
        }
        let config = Pour {
            id: self.id,
            net: self.net,
            layer,
            inner_layer_name,
            bounds,
            polygon,
            cutouts,
            priority: self.priority,
            clearance_um: self.clearance.map(size).transpose()?,
            minimum_width_um: self.minimum_width.map(size).transpose()?,
            island_retention: self
                .island_retention
                .map(IslandRetention::from_edit)
                .transpose()?,
            connection: self.connection,
            pad_overrides: self.pad_overrides,
            via_connection: self
                .via_connection
                .filter(|&mode| mode != Connection::Solid),
            thermal_fallback: self.thermal_fallback,
            thermal_gap: self.thermal_gap.map(size).transpose()?,
            spoke_width: self.spoke_width.map(size).transpose()?,
            thermal_spokes: self.thermal_spokes,
        };
        config.check_thermal_fallback(board)?;
        config.check_island_retention()?;
        config.dimensions(board)?;
        if let Some(id) = config.id.as_ref() {
            if board.pour.is_some() {
                return Err("named and legacy copper pours cannot coexist".into());
            }
            board.pours.insert(id.clone(), config);
        } else {
            if !board.pours.is_empty() {
                return Err("named and legacy copper pours cannot coexist".into());
            }
            board.pour = Some(config);
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriorityChange {
    id: String,
    priority: i32,
}

pub(crate) fn set_priorities(board: &mut Board, changes: Vec<PriorityChange>) -> Result<()> {
    if changes.is_empty() {
        return Err("set_pour_priorities requires at least one named pour".into());
    }
    let mut seen = BTreeSet::new();
    for change in &changes {
        if !seen.insert(&change.id) {
            return Err(format!("repeated copper pour {}", change.id).into());
        }
        if !board.pours.contains_key(&change.id) {
            return Err(format!("unknown named copper pour {}", change.id).into());
        }
    }
    for change in changes {
        board
            .pours
            .get_mut(&change.id)
            .expect("validated pour id")
            .priority = change.priority;
    }
    Ok(())
}

impl Pour {
    fn check_island_retention(&self) -> Result<()> {
        if let Some(policy) = &self.island_retention {
            if self.id.is_none() {
                return Err("island retention requires a named pour".into());
            }
            policy.validate(self.bounds)?;
        }
        Ok(())
    }

    fn check_thermal_fallback(&self, board: &Board) -> Result<()> {
        if let Some(policy) = &self.thermal_fallback {
            if self.id.is_none()
                || !(1..=8).contains(&policy.minimum_spokes)
                || !(1..=64).contains(&policy.pad_decisions.len())
            {
                return Err("thermal fallback requires a named pour, 1 to 8 spokes and 1 to 64 scoped pad decisions".into());
            }
            let endpoints = board.resolved_net_endpoints(&self.net);
            for pad in policy.pad_decisions.keys() {
                board.pad(pad)?;
                if !endpoints.contains(pad)
                    || self
                        .pad_overrides
                        .get(pad)
                        .copied()
                        .unwrap_or(self.connection)
                        != Connection::Thermal
                {
                    return Err(format!(
                        "thermal fallback pad {pad} must use thermal relief on the pour net"
                    )
                    .into());
                }
            }
        }
        Ok(())
    }

    pub(crate) fn check_saved(&self, board: &Board) -> Result<()> {
        self.check_thermal_fallback(board)?;
        self.check_island_retention()?;
        if self
            .minimum_width_um
            .is_some_and(|width| !(1..=crate::model::LIMIT).contains(&width))
        {
            return Err("saved pour minimum width is out of range".into());
        }
        if let Some(name) = &self.inner_layer_name {
            if !matches!(self.layer, CopperLayer::Inner(_)) {
                return Err("saved inner pour has an invalid layer index".into());
            }
            let index = board
                .inner_copper_layers
                .iter()
                .position(|layer| layer == name)
                .ok_or("saved pour references an unconfigured inner copper layer")?;
            if self.layer != CopperLayer::Inner(index) {
                return Err(
                    "saved pour layer index does not match its configured layer name".into(),
                );
            }
        } else if matches!(self.layer, CopperLayer::Inner(_)) {
            return Err("saved inner pour has no stable layer name".into());
        }
        board.require_net(&self.net)?;
        if let Some(id) = &self.id {
            crate::model::id(id)?;
        }
        if let Some(points) = &self.polygon {
            let polygon = crate::model::Polygon::new(points.clone())?;
            if polygon.points() != points {
                return Err("saved polygonal pour contour is not normalized".into());
            }
            let bounds = points.iter().fold(
                Rect {
                    min: points[0],
                    max: points[0],
                },
                |mut bounds, point| {
                    for axis in 0..2 {
                        bounds.min[axis] = bounds.min[axis].min(point[axis]);
                        bounds.max[axis] = bounds.max[axis].max(point[axis]);
                    }
                    bounds
                },
            );
            if bounds != self.bounds || self.id.is_none() {
                return Err("saved polygonal pour has inconsistent bounds or no id".into());
            }
        }
        if !self.cutouts.is_empty() {
            if self.id.is_none() {
                return Err("saved copper pour cutouts have no named pour id".into());
            }
            let outer = self
                .polygon
                .clone()
                .unwrap_or_else(|| corners(self.bounds).to_vec());
            let profile = crate::profile::Profile::new(
                close_contour(outer),
                self.cutouts.iter().cloned().map(close_contour).collect(),
            )?;
            if profile.cutouts != self.cutouts {
                return Err("saved copper pour cutouts are not normalized".into());
            }
        }
        self.dimensions(board)?;
        Ok(())
    }

    fn clearance_report(&self, board: &Board) -> Value {
        let net_class = board.copper_clearance(Some(&self.net), None) as i32;
        let requested = self.clearance_um;
        json!({"requested_um":requested,"rules_minimum_um":net_class,
            "effective_minimum_um":requested.unwrap_or(0).max(net_class),
            "source":if requested.is_some_and(|value| value > net_class) {"pour"} else {"rules"}})
    }

    fn uses_thermal_relief(&self) -> bool {
        self.connection == Connection::Thermal
            || self.via_connection == Some(Connection::Thermal)
            || self
                .pad_overrides
                .values()
                .any(|&connection| connection == Connection::Thermal)
    }

    fn dimensions(&self, board: &Board) -> std::result::Result<Option<[i32; 2]>, &'static str> {
        match (
            self.uses_thermal_relief(),
            self.thermal_gap,
            self.spoke_width,
            self.thermal_spokes,
        ) {
            (false, None, None, None) => Ok(None),
            (true, Some(gap), Some(width), _) => {
                let rules = board.net_rules(&self.net);
                if gap < rules.clearance || width < rules.trace_width {
                    return Err(
                        "thermal gap and spoke width must meet the net clearance and trace width",
                    );
                }
                Ok(Some([gap, width]))
            }
            _ => {
                Err("thermal connections require thermal_gap and spoke_width; omit them for solid")
            }
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Region {
    pub id: String,
    pub contours_um: Shape,
    pub contact_ids: Vec<String>,
    #[serde(skip)]
    pub(crate) gerber_regions: Vec<Contour>,
    #[serde(skip)]
    pub(crate) contacts: Vec<usize>,
}

impl Region {
    pub(crate) fn copper_gap(&self, copper: &Copper) -> f64 {
        gap(
            &self.contours_um,
            bounds(&self.contours_um[0]),
            copper.clone(),
            f64::from(crate::model::LIMIT) * 4.0,
        )
    }

    pub(crate) fn region_gap(&self, other: &Self) -> f64 {
        if self.contains(other.contours_um[0][0]) || other.contains(self.contours_um[0][0]) {
            return 0.0;
        }
        self.contours_um
            .iter()
            .flat_map(|path| edges(path))
            .map(|(a, b)| {
                other
                    .contours_um
                    .iter()
                    .flat_map(|path| edges(path))
                    .map(|(c, d)| crate::geometry::segment_distance(a, b, c, d))
                    .fold(f64::INFINITY, f64::min)
            })
            .fold(f64::INFINITY, f64::min)
    }

    pub(crate) fn contains(&self, point: Point) -> bool {
        self.contours_um
            .split_first()
            .is_some_and(|(outer, holes)| {
                polygon::contains(outer, point)
                    && !holes.iter().any(|hole| polygon::contains(hole, point))
            })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct IslandRetentionDecision {
    bounds_um: Rect,
    area_um2: f64,
    minimum_area_um2: i64,
    retained: bool,
    reason: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    exception: Option<(String, Point)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Island {
    pub id: String,
    pub bounds_um: Rect,
    pub area_um2: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct DiscardedArea {
    pub pour_cutouts: f64,
    pub other_clipping: f64,
    pub disconnected_islands: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ThermalSpoke {
    pub pad: String,
    pub layer: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round_contact: Option<RoundThermalContact>,
    pub contours_um: Vec<Shape>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoundThermalContact {
    pub id: String,
    pub pad_center_um: Point,
    pub pad_diameter_um: i32,
    pub pad_contact_um: Point,
    pub relief_edge_um: Point,
    pub clearance_gap_um: i32,
    pub spoke_width_um: i32,
}

impl RoundThermalContact {
    fn measure(
        pad: &str,
        ordinal: usize,
        relief: &ThermalRelief,
        spoke: &Contour,
        pieces: &[Shape],
        gap: i32,
    ) -> Option<Self> {
        let copper = &relief.copper;
        if copper.land.is_some() || copper.a != copper.b {
            return None;
        }
        let center = copper.a;
        let delta: [f64; 2] = std::array::from_fn(|axis| {
            spoke
                .iter()
                .map(|point| f64::from(point[axis] - center[axis]))
                .sum::<f64>()
        });
        let length = delta[0].hypot(delta[1]);
        if length == 0.0 {
            return None;
        }
        let at = |distance: f64| {
            std::array::from_fn(|axis| {
                (f64::from(center[axis]) + delta[axis] * distance / length).round() as i32
            })
        };
        let contact = at(copper.radius);
        let edge = at(copper.radius + f64::from(gap));
        let on_spoke = |point| {
            pieces.iter().any(|shape| {
                polygon::contains(&shape[0], point)
                    && !shape[1..].iter().any(|hole| polygon::contains(hole, point))
            })
        };
        if !on_spoke(contact) || !on_spoke(edge) {
            return None;
        }
        Some(Self {
            id: format!("{pad}/spoke/{}", ordinal + 1),
            pad_center_um: center,
            pad_diameter_um: (copper.radius * 2.0).round() as i32,
            pad_contact_um: contact,
            relief_edge_um: edge,
            clearance_gap_um: gap,
            spoke_width_um: relief.width,
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ClippedThermalSpoke {
    pub pad: String,
    pub candidate_um: Contour,
    pub blockers: BTreeSet<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct KeepoutSubtraction {
    source_id: String,
    clearance_um: i32,
    clipped_area_um2: f64,
    clipped_bounds_um: Vec<Rect>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Fill {
    pub discarded_area_um2: DiscardedArea,
    pub regions: Vec<Region>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub island_retention_decisions: Vec<IslandRetentionDecision>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keepout_subtractions: Vec<KeepoutSubtraction>,
    pub removed_islands: Vec<Island>,
    pub connected_pads: BTreeSet<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub thermal_fallback_decisions: Vec<ThermalFallbackDecision>,
    pub thermal_spokes: BTreeMap<String, usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub thermal_spoke_geometry: Vec<ThermalSpoke>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clipped_thermal_spokes: Vec<ClippedThermalSpoke>,
    pub failure: Option<&'static str>,
    #[serde(skip)]
    pub(crate) failing_pour: Option<String>,
}

/// Derived copper fills for one board evaluation. The saved board keeps its
/// singular legacy pour field; this collection gives consumers a stable
/// layer-indexed view that can hold multiple resolved pours.
type ResolvedPour = (Option<String>, CopperLayer, String, i32, Option<i32>, Fill);

#[derive(Debug, Default)]
pub(crate) struct FillSnapshot {
    layers: Vec<ResolvedPour>,
    by_layer: BTreeMap<CopperLayer, Fill>,
    combined: Option<Fill>,
}

mod pour_layer {
    use crate::geometry::CopperLayer;
    use crate::model::Side;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S>(layer: &CopperLayer, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match layer {
            CopperLayer::Top => serializer.serialize_str("top"),
            CopperLayer::Bottom => serializer.serialize_str("bottom"),
            CopperLayer::Inner(index) => serializer.serialize_str(&format!("inner:{index}")),
        }
    }

    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<CopperLayer, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        match value.as_str() {
            "top" => Ok(CopperLayer::Top),
            "bottom" => Ok(CopperLayer::Bottom),
            _ => value
                .strip_prefix("inner:")
                .and_then(|index| index.parse::<usize>().ok())
                .map(CopperLayer::Inner)
                .ok_or_else(|| serde::de::Error::custom(format!("invalid pour layer {value}"))),
        }
    }

    pub(super) fn from_side(side: Side) -> CopperLayer {
        match side {
            Side::Top => CopperLayer::Top,
            Side::Bottom => CopperLayer::Bottom,
        }
    }

    pub(super) fn from_name(
        name: &str,
        board: &crate::model::Board,
    ) -> crate::model::Result<(CopperLayer, Option<String>)> {
        match name {
            "top" => Ok((CopperLayer::Top, None)),
            "bottom" => Ok((CopperLayer::Bottom, None)),
            _ => board
                .inner_copper_layers
                .iter()
                .position(|layer| layer == name)
                .map(|index| (CopperLayer::Inner(index), Some(name.to_owned())))
                .ok_or_else(|| format!("unknown copper pour layer {name}").into()),
        }
    }

    pub(super) fn resolved(pour: &super::Pour, board: &crate::model::Board) -> Option<CopperLayer> {
        pour.inner_layer_name.as_ref().map_or_else(
            || Some(pour.layer),
            |name| {
                board
                    .inner_copper_layers
                    .iter()
                    .position(|candidate| candidate == name)
                    .map(CopperLayer::Inner)
            },
        )
    }
}

#[cfg(test)]
thread_local! {
    static EVALUATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn evaluation_count() -> usize {
    EVALUATIONS.get()
}

impl FillSnapshot {
    pub(crate) fn evaluate(board: &Board, items: &[Item<'_>]) -> Self {
        Self::evaluate_with_refill(board, items, None)
    }

    fn evaluate_with_refill(
        board: &Board,
        items: &[Item<'_>],
        mut refill: Option<&mut refill::Refill<'_>>,
    ) -> Self {
        #[cfg(test)]
        EVALUATIONS.set(EVALUATIONS.get() + 1);
        let mut snapshot = Self::default();
        let resolved_names = board.resolved_net_names();
        let mut configurations = Vec::new();
        if let Some(config) = board.pour.as_ref() {
            configurations.push((config.id.clone(), config));
        }
        for (id, config) in &board.pours {
            configurations.push((Some(id.clone()), config));
        }
        configurations.sort_by(|(left_id, left), (right_id, right)| {
            pour_layer::resolved(left, board)
                .cmp(&pour_layer::resolved(right, board))
                .then_with(|| right.priority.cmp(&left.priority))
                .then_with(|| left_id.cmp(right_id))
        });
        for (id, config) in configurations {
            let Some(layer) = pour_layer::resolved(config, board) else {
                continue;
            };
            let higher: Vec<_> = snapshot
                .layers
                .iter()
                .filter(|(_, fill_layer, net, _, _, _)| {
                    *fill_layer == layer
                        && resolved_names.get(net) != resolved_names.get(&config.net)
                })
                .map(|(_, _, net, _, clearance, fill)| (net.as_str(), *clearance, fill))
                .collect();
            let cached = refill.as_deref_mut().and_then(|reuse| {
                reuse.restore(id.as_deref(), config, layer, &snapshot, &resolved_names)
            });
            let fill = cached.unwrap_or_else(|| {
                let mut resolved_config = config.clone();
                resolved_config.layer = layer;
                fill_config_items(board, &resolved_config, items, &higher, &resolved_names)
            });
            snapshot.layers.push((
                id,
                layer,
                resolved_names
                    .get(&config.net)
                    .cloned()
                    .unwrap_or_else(|| config.net.clone()),
                config.priority,
                config.clearance_um,
                fill,
            ));
        }
        for (_, layer, _, _, _, fill) in &snapshot.layers {
            snapshot
                .by_layer
                .entry(*layer)
                .and_modify(|combined| combined.append(fill.clone()))
                .or_insert_with(|| fill.clone());
            if let Some(combined) = snapshot.combined.as_mut() {
                combined.append(fill.clone());
            } else {
                snapshot.combined = Some(fill.clone());
            }
        }
        snapshot
    }

    pub(crate) fn on_layer(&self, layer: Side) -> Option<&Fill> {
        self.on_copper_layer(pour_layer::from_side(layer))
    }

    pub(crate) fn on_copper_layer(&self, layer: CopperLayer) -> Option<&Fill> {
        self.by_layer.get(&layer)
    }

    pub(crate) fn contains_net(&self, net_identity: &str, layer: Side, point: Point) -> bool {
        self.layers
            .iter()
            .any(|(_, fill_layer, fill_net, _, _, fill)| {
                *fill_layer == pour_layer::from_side(layer)
                    && fill_net == net_identity
                    && fill.regions.iter().any(|region| region.contains(point))
            })
    }

    pub(crate) fn named_plane_route_support(
        &self,
        id: &str,
        track: &crate::model::Track,
    ) -> (Vec<String>, Vec<Value>) {
        let candidates: Vec<_> = self
            .layers
            .iter()
            .filter(|(name, _, _, _, _, fill)| {
                name.as_deref() == Some(id) && fill.failure.is_none()
            })
            .flat_map(|(_, _, _, _, _, fill)| fill.regions.iter())
            .collect();
        let cross = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
        let start = track.a.map(f64::from);
        let end = track.b.map(f64::from);
        let direction = [end[0] - start[0], end[1] - start[1]];
        let circle = track
            .arc
            .as_ref()
            .and_then(|arc| crate::profile::circular_arc(track.a, arc.mid, track.b).ok());
        let mut parameters = vec![0.0, 1.0];
        for region in &candidates {
            for contour in &region.contours_um {
                for (from, to) in crate::profile::edges(contour) {
                    let edge_start = from.map(f64::from);
                    let edge = [f64::from(to[0] - from[0]), f64::from(to[1] - from[1])];
                    if let Some(circle) = &circle {
                        let center = circle.center();
                        let offset = [edge_start[0] - center[0], edge_start[1] - center[1]];
                        let a = edge[0] * edge[0] + edge[1] * edge[1];
                        let b = 2.0 * (offset[0] * edge[0] + offset[1] * edge[1]);
                        let c = offset[0] * offset[0] + offset[1] * offset[1]
                            - circle.radius * circle.radius;
                        let discriminant = b * b - 4.0 * a * c;
                        if discriminant >= 0.0 && a > 0.0 {
                            let root = discriminant.sqrt();
                            for along_edge in [(-b - root) / (2.0 * a), (-b + root) / (2.0 * a)] {
                                if (0.0..=1.0).contains(&along_edge) {
                                    let point = [
                                        edge_start[0] + edge[0] * along_edge,
                                        edge_start[1] + edge[1] * along_edge,
                                    ];
                                    if let Ok((_, along_arc)) = circle.project(point) {
                                        parameters.push(along_arc);
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    let denominator = cross(direction, edge);
                    if denominator.abs() < f64::EPSILON {
                        continue;
                    }
                    let offset = [edge_start[0] - start[0], edge_start[1] - start[1]];
                    let along_track = cross(offset, edge) / denominator;
                    let along_edge = cross(offset, direction) / denominator;
                    if (0.0..=1.0).contains(&along_track) && (0.0..=1.0).contains(&along_edge) {
                        parameters.push(along_track);
                    }
                }
            }
        }
        parameters.sort_by(f64::total_cmp);
        parameters.dedup_by(|left, right| (*left - *right).abs() < 1e-10);
        let point_at = |parameter: f64| {
            circle.as_ref().map_or_else(
                || {
                    [
                        start[0] + direction[0] * parameter,
                        start[1] + direction[1] * parameter,
                    ]
                },
                |circle| circle.sample(parameter),
            )
        };
        let length = track.centerline_length_um();
        let mut islands = BTreeSet::new();
        let mut unsupported = Vec::<Value>::new();
        for pair in parameters.windows(2) {
            let from = pair[0];
            let to = pair[1];
            if to - from < 1e-10 {
                continue;
            }
            let midpoint = point_at((from + to) / 2.0).map(|value| value.round() as i32);
            let region = candidates.iter().find(|region| region.contains(midpoint));
            if let Some(region) = region {
                islands.insert(region.id.clone());
                continue;
            }
            let start_point = point_at(from);
            let end_point = point_at(to);
            unsupported.push(json!({
                "from_um":start_point,"to_um":end_point,
                "start_distance_um":from * length,"end_distance_um":to * length,
            }));
        }
        (islands.into_iter().collect(), unsupported)
    }

    pub(crate) fn named_plane_near_regions(
        &self,
        id: &str,
        point: Point,
        maximum_distance_um: f64,
    ) -> Vec<String> {
        self.layers
            .iter()
            .filter(|(name, _, _, _, _, fill)| {
                name.as_deref() == Some(id) && fill.failure.is_none()
            })
            .flat_map(|(_, _, _, _, _, fill)| {
                fill.regions.iter().filter_map(move |region| {
                    let distance = region
                        .contours_um
                        .iter()
                        .flat_map(|contour| crate::profile::edges(contour))
                        .map(|(a, b)| crate::geometry::segment_distance(point, point, a, b))
                        .fold(f64::INFINITY, f64::min);
                    (region.contains(point) || distance <= maximum_distance_um)
                        .then(|| region.id.clone())
                })
            })
            .collect()
    }

    pub(crate) fn named_plane_contact_regions(&self, id: &str, contact: &str) -> Vec<String> {
        self.layers
            .iter()
            .filter(|(name, _, _, _, _, fill)| {
                name.as_deref() == Some(id) && fill.failure.is_none()
            })
            .flat_map(|(_, _, _, _, _, fill)| {
                fill.regions
                    .iter()
                    .filter(move |region| {
                        region
                            .contact_ids
                            .iter()
                            .any(|candidate| candidate == contact)
                    })
                    .map(|region| region.id.clone())
            })
            .collect()
    }

    pub(crate) fn thermal_spoke_findings(&self, minimum: u8) -> Vec<Value> {
        let mut findings = Vec::new();
        for (id, _, _, _, _, fill) in &self.layers {
            if fill.failure.is_some() {
                continue;
            }
            let mut actual = BTreeMap::<&str, usize>::new();
            for spoke in &fill.thermal_spoke_geometry {
                *actual.entry(&spoke.pad).or_default() += 1;
            }
            for pad in fill.thermal_spokes.keys() {
                let count = actual.get(pad.as_str()).copied().unwrap_or(0);
                if count < usize::from(minimum) {
                    findings.push(json!({"pour":id,"pad":pad,"actual":count}));
                }
            }
        }
        findings
    }

    pub(crate) fn named_layer_fills(
        &self,
        layer: CopperLayer,
    ) -> impl Iterator<Item = (Option<&str>, &str, &Fill)> {
        self.layers
            .iter()
            .filter(move |(_, copper, _, _, _, _)| *copper == layer)
            .filter(|(_, _, _, _, _, fill)| fill.failure.is_none())
            .map(|(id, _, net, _, _, fill)| (id.as_deref(), net.as_str(), fill))
    }

    pub(crate) fn named_fills(&self) -> BTreeMap<String, &Fill> {
        self.layers
            .iter()
            .filter_map(|(id, _, _, _, _, fill)| id.as_ref().map(|id| (id.clone(), fill)))
            .collect()
    }

    pub(crate) fn primary(&self) -> Option<&Fill> {
        self.combined.as_ref()
    }

    fn into_primary(self) -> Option<Fill> {
        self.combined
    }
}

impl Fill {
    fn append(&mut self, other: Self) {
        self.regions.extend(other.regions);

        self.island_retention_decisions
            .extend(other.island_retention_decisions);

        self.keepout_subtractions.extend(other.keepout_subtractions);
        self.removed_islands.extend(other.removed_islands);
        self.thermal_spoke_geometry
            .extend(other.thermal_spoke_geometry);
        self.thermal_fallback_decisions
            .extend(other.thermal_fallback_decisions);
        self.clipped_thermal_spokes
            .extend(other.clipped_thermal_spokes);
        self.discarded_area_um2.pour_cutouts += other.discarded_area_um2.pour_cutouts;
        self.discarded_area_um2.other_clipping += other.discarded_area_um2.other_clipping;
        self.discarded_area_um2.disconnected_islands +=
            other.discarded_area_um2.disconnected_islands;
        self.connected_pads.extend(other.connected_pads);
        for (pad, count) in other.thermal_spokes {
            *self.thermal_spokes.entry(pad).or_default() += count;
        }
        if self.failure.is_none() {
            self.failure = other.failure;
            self.failing_pour = other.failing_pour;
        }
    }
}

struct Obstacle {
    path: Contour,
    bounds: Rect,
    source: Option<String>,
}

impl Obstacle {
    fn new(path: Contour) -> Self {
        Self {
            bounds: bounds(&path),
            path,
            source: None,
        }
    }
}

fn clipped_bounds(config: &Pour, board: &Board) -> std::result::Result<Rect, &'static str> {
    let outline = board.outline.ok_or("pour requires a board outline")?;
    let area = Rect {
        min: std::array::from_fn(|i| config.bounds.min[i].max(outline.min[i] + EDGE as i32)),
        max: std::array::from_fn(|i| config.bounds.max[i].min(outline.max[i] - EDGE as i32)),
    };
    if (0..2).any(|i| area.min[i] >= area.max[i]) {
        return Err("pour bounds have no area inside the board edge setback");
    }
    Ok(area)
}

fn contains_rect(outer: Rect, inner: Rect) -> bool {
    (0..2).all(|i| outer.min[i] <= inner.min[i] && outer.max[i] >= inner.max[i])
}

fn item_on_identity(item: &Item<'_>, identity: &str) -> bool {
    item.net_identity.as_deref() == Some(identity)
}

fn pad_on_net(item: &Item<'_>, identity: &str) -> bool {
    item_on_identity(item, identity) && !item.id.contains('/')
}

fn bore(config: &Pour, item: &Item<'_>) -> Option<Copper> {
    item.bore()
        .filter(|hole| hole.layers.includes(config.layer))
}

fn foreign_land(config: &Pour, item: &Item<'_>) -> Option<Copper> {
    item.copper_on_layer(config.layer).cloned().or_else(|| {
        if item.has_layer_overrides() {
            bore(config, item)
        } else {
            None
        }
    })
}

fn touches_region(shape: &Shape, extent: Rect, item: &Item<'_>, layer: CopperLayer) -> bool {
    match item.copper_on_layer(layer) {
        Some(land) => gap(shape, extent, land.clone(), 0.0) < -1e-7,
        None => {
            item.has_layer_overrides()
                && item
                    .bore()
                    .filter(|hole| hole.layers.includes(layer))
                    .is_some_and(|hole| touches_clipped_barrel(shape, hole))
        }
    }
}

fn touches_clipped_barrel(shape: &Shape, hole: Copper) -> bool {
    let rim = obstacle(hole, 0.0);
    let aligned = |a: Point, b: Point, c: Point, d: Point| {
        let cross = |p: Point| {
            let ax = i64::from(b[0]) - i64::from(a[0]);
            let ay = i64::from(b[1]) - i64::from(a[1]);
            ax * (i64::from(p[1]) - i64::from(a[1])) - ay * (i64::from(p[0]) - i64::from(a[0]))
        };
        let axis = usize::from(a[0] == b[0]);
        cross(c) == 0
            && cross(d) == 0
            && a[axis].max(b[axis]).min(c[axis].max(d[axis]))
                > a[axis].min(b[axis]).max(c[axis].min(d[axis]))
    };
    shape
        .iter()
        .flat_map(|path| edges(path))
        .any(|(a, b)| edges(&rim).any(|(c, d)| aligned(a, b, c, d)))
}

fn rules<'a>(
    board: &'a Board,
    config: &'a Pour,
    items: &'a [Item<'a>],
    config_identity: &'a str,
    resolved_names: &'a BTreeMap<String, String>,
) -> impl Iterator<Item = (Copper, f64)> + 'a {
    board
        .holes
        .values()
        .map(|hole| (hole_extent(hole), CLEARANCE))
        .chain(
            items
                .iter()
                .filter(|item| !item_on_identity(item, config_identity))
                .filter_map(|item| Some((item, foreign_land(config, item)?)))
                .map(|(item, land)| {
                    (
                        land,
                        copper_clearance(config, board, item.net, resolved_names),
                    )
                }),
        )
        .chain(
            items
                .iter()
                .filter_map(|item| bore(config, item))
                .map(|hole| (hole, 0.0)),
        )
}

fn copper_clearance(
    config: &Pour,
    board: &Board,
    other_net: Option<&str>,
    resolved_names: &BTreeMap<String, String>,
) -> f64 {
    board
        .copper_clearance_resolved(Some(&config.net), other_net, resolved_names)
        .max(f64::from(config.clearance_um.unwrap_or(0)))
}

fn gap(shape: &Shape, extent: Rect, copper: Copper, limit: f64) -> f64 {
    let box_extent = |rect: Rect| Copper {
        land: None,
        a: rect.min,
        b: rect.max,
        radius: 0.0,
        layers: crate::geometry::LayerSet::All,
    };
    if !copper.near(&box_extent(extent), limit) {
        return f64::INFINITY;
    }
    if [copper.a, copper.b].into_iter().any(|point| {
        polygon::contains(&shape[0], point)
            && !shape[1..].iter().any(|hole| polygon::contains(hole, point))
    }) {
        return -if copper.land.is_some() {
            copper.radius.max(1e-6)
        } else {
            copper.radius
        };
    }
    shape
        .iter()
        .flat_map(|path| edges(path))
        .map(|(a, b)| Copper {
            land: None,
            a,
            b,
            radius: 0.0,
            layers: crate::geometry::LayerSet::All,
        })
        .filter(|edge| copper.near(edge, limit))
        .map(|edge| copper.gap(&edge))
        .fold(f64::INFINITY, f64::min)
}

fn spoke_rects(copper: Copper, relief: Rect, width: i32) -> impl Iterator<Item = Rect> {
    let center = std::array::from_fn(|i| (copper.a[i] + copper.b[i]) / 2);
    (0..2).flat_map(move |axis| {
        let across = 1 - axis;
        [relief.min[axis] - width, relief.max[axis] + width].map(move |end| {
            let mut rect = Rect {
                min: center,
                max: center,
            };
            rect.min[axis] = end.min(center[axis]);
            rect.max[axis] = end.max(center[axis]);
            rect.min[across] -= width / 2;
            rect.max[across] = rect.min[across] + width;
            rect
        })
    })
}

fn round_div(value: i64, divisor: i64) -> i64 {
    if value >= 0 {
        (value + divisor / 2) / divisor
    } else {
        (value - divisor / 2) / divisor
    }
}

fn angled_spoke_paths(
    copper: &Copper,
    relief: Rect,
    width: i32,
    directions: [(i64, i64); 4],
) -> Vec<Contour> {
    const SCALE: i64 = 1_000_000;
    let center = [
        (i64::from(copper.a[0]) + i64::from(copper.b[0])) / 2,
        (i64::from(copper.a[1]) + i64::from(copper.b[1])) / 2,
    ];
    let radius = corners(relief)
        .iter()
        .map(|point| {
            let dx = i64::from(point[0]) - center[0];
            let dy = i64::from(point[1]) - center[1];
            ((dx * dx + dy * dy) as f64).sqrt().ceil() as i64
        })
        .max()
        .unwrap_or(0)
        + i64::from(width);
    directions
        .into_iter()
        .map(|(dx, dy)| {
            let half = i64::from(width) / 2;
            let px = -dy;
            let py = dx;
            let offset = |center: i64, along: i64, across: i64| {
                center + round_div(along + across * half, SCALE)
            };
            let start = [
                [offset(center[0], 0, -px), offset(center[1], 0, -py)],
                [
                    offset(center[0], dx * radius, -px),
                    offset(center[1], dy * radius, -py),
                ],
                [
                    offset(center[0], dx * radius, px),
                    offset(center[1], dy * radius, py),
                ],
                [offset(center[0], 0, px), offset(center[1], 0, py)],
            ];
            start
                .into_iter()
                .map(|point| [point[0] as i32, point[1] as i32])
                .collect()
        })
        .collect()
}

struct ThermalRelief {
    owner: usize,
    copper: Copper,
    obstacle: Obstacle,
    width: i32,
    orientation: ThermalSpokes,
    axis_mdeg: i32,
}

fn thermals(
    items: &[Item<'_>],
    area: Rect,
    hard: &[(Option<usize>, Obstacle)],
    reliefs: &[ThermalRelief],
    fallback: Option<&ThermalFallbackPolicy>,
    report: &mut Fill,
) -> Vec<(usize, usize, Contour)> {
    let mut spokes = Vec::new();
    for ThermalRelief {
        owner: index,
        copper,
        obstacle: relief,
        width,
        orientation,
        axis_mdeg,
    } in reliefs
    {
        let item = &items[*index];
        let width = *width;
        let mut count = 0;
        const UNIT: i64 = 707_107;
        let mut candidates: Vec<_> = match orientation {
            ThermalSpokes::AxisAligned => Vec::new(),
            ThermalSpokes::Diagonal | ThermalSpokes::Both => angled_spoke_paths(
                copper,
                relief.bounds,
                width,
                [(UNIT, UNIT), (-UNIT, UNIT), (-UNIT, -UNIT), (UNIT, -UNIT)],
            ),
            ThermalSpokes::PadRelative => {
                let angle = f64::from(*axis_mdeg).to_radians() / 1000.0;
                let (sin, cos) = angle.sin_cos();
                let x = (cos * 1_000_000.0).round() as i64;
                let y = (sin * 1_000_000.0).round() as i64;
                angled_spoke_paths(
                    copper,
                    relief.bounds,
                    width,
                    [(x, y), (-y, x), (-x, -y), (y, -x)],
                )
            }
        };
        if matches!(
            orientation,
            ThermalSpokes::AxisAligned | ThermalSpokes::Both
        ) {
            candidates.extend(
                spoke_rects(copper.clone(), relief.bounds, width)
                    .map(|rect| corners(rect).to_vec()),
            );
        }
        for (ordinal, candidate) in candidates.into_iter().enumerate() {
            let candidate_bounds = bounds(&candidate);
            if (0..2).any(|axis| {
                candidate_bounds.min[axis] < area.min[axis]
                    || candidate_bounds.max[axis] > area.max[axis]
            }) {
                if fallback.is_some_and(|policy| policy.pad_decisions.contains_key(&item.id)) {
                    report.clipped_thermal_spokes.push(ClippedThermalSpoke {
                        pad: item.id.clone(),
                        candidate_um: candidate,
                        blockers: BTreeSet::from(["pour_boundary".to_owned()]),
                    });
                }
                continue;
            }
            let clips: Vec<_> = hard
                .iter()
                .filter(|(owner, _)| *owner != Some(*index))
                .map(|(owner, obstacle)| (*owner, obstacle))
                .chain(
                    reliefs
                        .iter()
                        .filter(|relief| relief.owner != *index)
                        .map(|relief| (Some(relief.owner), &relief.obstacle)),
                )
                .filter(|(_, obstacle)| overlaps(obstacle.bounds, candidate_bounds))
                .collect();
            if boolean(
                [&candidate],
                clips.iter().map(|(_, obstacle)| &obstacle.path),
                OverlayRule::Intersect,
            )
            .is_empty()
            {
                spokes.push((*index, ordinal, candidate));
                count += 1;
            } else {
                let blockers = clips
                    .into_iter()
                    .filter(|(_, obstacle)| {
                        !boolean([&candidate], [&obstacle.path], OverlayRule::Intersect).is_empty()
                    })
                    .map(|(owner, obstacle)| {
                        obstacle
                            .source
                            .clone()
                            .or_else(|| owner.map(|i| items[i].id.clone()))
                            .unwrap_or_else(|| "pour obstruction".to_owned())
                    })
                    .collect();
                report.clipped_thermal_spokes.push(ClippedThermalSpoke {
                    pad: item.id.clone(),
                    candidate_um: candidate,
                    blockers,
                });
            }
        }
        report.thermal_spokes.insert(item.id.clone(), count);
    }
    spokes
}

fn fill_config_items(
    board: &Board,
    config: &Pour,
    items: &[Item<'_>],
    higher: &[(&str, Option<i32>, &Fill)],
    resolved_names: &BTreeMap<String, String>,
) -> Fill {
    let mut report = Fill::default();
    if let Err(reason) = compute(board, config, items, higher, resolved_names, &mut report) {
        report.failure = Some(reason);
        report.failing_pour = config.id.clone();
        report.regions.clear();
        report.connected_pads.clear();
    }
    report
}

pub fn fill(board: &Board) -> Option<Fill> {
    FillSnapshot::evaluate(board, &geometry::items(board)).into_primary()
}

pub(crate) fn plane_continuity(
    board: &Board,
    pour_id: &str,
    layer_name: &str,
    net_name: &str,
    terminals: &[String],
) -> crate::model::Result<Value> {
    if terminals.len() < 2 || terminals.iter().collect::<BTreeSet<_>>().len() != terminals.len() {
        return Err("plane continuity requires at least two unique terminal IDs".into());
    }
    let pour = board
        .pours
        .get(pour_id)
        .ok_or_else(|| format!("unknown named plane pour {pour_id}"))?;
    let (layer, _) = pour_layer::from_name(layer_name, board)?;
    if pour_layer::resolved(pour, board) != Some(layer) {
        return Err("selected plane pour is not on the requested copper layer".into());
    }
    let resolved_names = board.resolved_net_names();
    let plane_net = resolved_names
        .get(&pour.net)
        .map_or(pour.net.as_str(), String::as_str);
    let requested_net = resolved_names
        .get(net_name)
        .map_or(net_name, String::as_str);
    if plane_net != requested_net {
        return Err("selected plane pour is not assigned to the requested reference net".into());
    }
    let items = geometry::items(board);
    for terminal in terminals {
        if !items
            .iter()
            .any(|item| item.id == *terminal && item.net.is_some())
        {
            return Err(format!("unknown terminal {terminal}").into());
        }
    }
    let snapshot = FillSnapshot::evaluate(board, &items);
    let fill = snapshot
        .layers
        .iter()
        .find(|(id, candidate_layer, candidate_net, _, _, _)| {
            id.as_deref() == Some(pour_id)
                && *candidate_layer == layer
                && *candidate_net == requested_net
        })
        .map(|(_, _, _, _, _, fill)| fill)
        .ok_or("selected plane did not produce a fill")?;
    if let Some(failure) = fill.failure {
        return Err(format!("selected plane fill failed: {failure}").into());
    }
    let mut terminal_regions = BTreeMap::<String, Vec<String>>::new();
    let mut groups = BTreeMap::<String, Vec<String>>::new();
    for terminal in terminals {
        let regions: Vec<_> = fill
            .regions
            .iter()
            .filter(|region| region.contact_ids.contains(terminal))
            .map(|region| region.id.clone())
            .collect();
        if let Some(region) = regions.first() {
            groups
                .entry(region.clone())
                .or_default()
                .push(terminal.clone());
        }
        terminal_regions.insert(terminal.clone(), regions);
    }
    let mut common_regions: Option<BTreeSet<String>> = None;
    for terminal in terminals {
        let regions: BTreeSet<_> = terminal_regions[terminal].iter().cloned().collect();
        common_regions = Some(common_regions.map_or(regions.clone(), |current| {
            current.intersection(&regions).cloned().collect()
        }));
    }
    let common_region = common_regions.and_then(|regions| regions.into_iter().next());
    let on_net = terminals.iter().all(|terminal| {
        items
            .iter()
            .find(|item| item.id == *terminal)
            .and_then(|item| item.net_identity.as_deref())
            == Some(requested_net)
    });
    Ok(serde_json::json!({
        "pour":pour_id,"layer":layer_name,"net":requested_net,
        "continuous":on_net && common_region.is_some(),
        "common_island":common_region,
        "terminal_islands":terminal_regions,
        "separated_groups":groups,
        "unattached_terminals":terminals.iter().filter(|terminal| terminal_regions[*terminal].is_empty()).collect::<Vec<_>>(),
        "isolated_islands":fill.removed_islands,
    }))
}

fn keepout_paths(keepout: &Keepout) -> Vec<Contour> {
    match keepout {
        Keepout::Rectangle(rect) | Keepout::RestrictedRectangle { rect, .. } => vec![
            corners(Rect {
                min: rect.min.map(|v| v - CLEARANCE as i32),
                max: rect.max.map(|v| v + CLEARANCE as i32),
            })
            .to_vec(),
        ],
        Keepout::Polygon(polygon) | Keepout::RestrictedPolygon { polygon, .. } => {
            let points = polygon.points();
            let mut paths = Vec::with_capacity(points.len() + 1);
            paths.push(points.to_vec());
            for i in 0..points.len() {
                paths.push(obstacle(
                    Copper {
                        land: None,
                        a: points[i],
                        b: points[(i + 1) % points.len()],
                        radius: 0.0,
                        layers: crate::geometry::LayerSet::All,
                    },
                    CLEARANCE,
                ));
            }
            paths
        }
    }
}

fn compute(
    board: &Board,
    config: &Pour,
    items: &[Item<'_>],
    higher: &[(&str, Option<i32>, &Fill)],
    resolved_names: &BTreeMap<String, String>,
    report: &mut Fill,
) -> std::result::Result<(), &'static str> {
    if !board.nets.contains_key(&config.net) {
        return Err("pour net is absent from this board revision");
    }
    let config_identity = resolved_names
        .get(&config.net)
        .map_or(config.net.as_str(), String::as_str);
    let area = clipped_bounds(config, board)?;
    let thermal = config.dimensions(board)?;
    let area_path = corners(area).to_vec();
    let outer = config.polygon.clone().unwrap_or_else(|| area_path.clone());
    let mut contours = vec![outer];
    contours.extend(
        config
            .cutouts
            .iter()
            .map(|cutout| close_contour(cutout.iter().rev().copied().collect())),
    );
    let domains = boolean(contours.iter(), [&area_path], OverlayRule::Intersect);
    let shape_area =
        |shapes: &[Shape]| shapes.iter().map(polygon::shape_area2).sum::<i64>() as f64 / 2.0;
    let domain_area = shape_area(&domains);
    if !config.cutouts.is_empty() {
        let without_cutouts = boolean([&contours[0]], [&area_path], OverlayRule::Intersect);
        report.discarded_area_um2.pour_cutouts =
            (shape_area(&without_cutouts) - domain_area).max(0.0);
    }
    if domains.is_empty() {
        return Err("polygonal pour does not intersect the board edge setback");
    }
    let profile_paths = board.profile.as_ref().map(|profile| {
        let mut paths = vec![profile.outer.clone()];
        paths.extend(
            profile
                .cutouts
                .iter()
                .map(|cutout| cutout.iter().rev().copied().collect()),
        );
        paths
    });
    let layer_name = match config.layer {
        CopperLayer::Top => Some("top"),
        CopperLayer::Bottom => Some("bottom"),
        CopperLayer::Inner(index) => board.inner_copper_layers.get(index).map(String::as_str),
    };
    let keepouts = board.keepouts.iter().filter(|(_, keepout)| {
        layer_name.is_none_or(|name| keepout.includes_layer(name))
            && keepout
                .restrictions()
                .restricts(crate::model::KeepoutClass::Pour)
    });
    let mut hard: Vec<_> = board
        .holes
        .values()
        .map(|hole| (None, Obstacle::new(obstacle(hole_extent(hole), CLEARANCE))))
        .collect();
    for (id, keepout) in keepouts {
        let paths = keepout_paths(keepout);
        if paths
            .iter()
            .any(|path| overlaps(bounds(path), config.bounds))
        {
            let clipped = boolean(domains.iter().flatten(), &paths, OverlayRule::Intersect);
            let clipped_area_um2 = shape_area(&clipped);
            if clipped_area_um2 > 0.0 {
                let mut clipped_bounds_um = clipped
                    .iter()
                    .map(|shape| bounds(&shape[0]))
                    .collect::<Vec<_>>();
                clipped_bounds_um.sort_by_key(|rect| (rect.min, rect.max));
                report.keepout_subtractions.push(KeepoutSubtraction {
                    source_id: id.clone(),
                    clearance_um: CLEARANCE as i32,
                    clipped_area_um2,
                    clipped_bounds_um,
                });
            }
        }
        hard.extend(paths.into_iter().map(|path| {
            let mut shape = Obstacle::new(path);
            shape.source = Some(format!("keepout/{id}"));
            (None, shape)
        }));
    }
    hard.extend(
        items
            .iter()
            .filter(|item| !item_on_identity(item, config_identity))
            .filter_map(|item| {
                let land = foreign_land(config, item)?;
                let mut blocker = Obstacle::new(obstacle(
                    land,
                    copper_clearance(config, board, item.net, resolved_names),
                ));
                blocker.source = Some(item.id.clone());
                Some((None, blocker))
            }),
    );
    hard.extend(
        config
            .cutouts
            .iter()
            .map(|cutout| (None, Obstacle::new(close_contour(cutout.clone())))),
    );
    hard.extend(items.iter().enumerate().filter_map(|(i, item)| {
        bore(config, item).map(|hole| (Some(i), Obstacle::new(obstacle(hole, 0.0))))
    }));
    for (higher_net, higher_clearance, fill) in higher {
        let clearance = copper_clearance(config, board, Some(higher_net), resolved_names)
            .max(f64::from(higher_clearance.unwrap_or(0)));
        for region in &fill.regions {
            for contour in &region.contours_um {
                hard.push((None, Obstacle::new(contour.clone())));
                for (a, b) in edges(contour) {
                    hard.push((
                        None,
                        Obstacle::new(obstacle(
                            Copper {
                                land: None,
                                a,
                                b,
                                radius: 0.0,
                                layers: crate::geometry::LayerSet::All,
                            },
                            clearance,
                        )),
                    ));
                }
            }
        }
    }
    if let Some(profile) = &board.profile {
        let clearance = profile.with_tessellation_margin(EDGE);
        hard.extend(
            profile
                .contours()
                .flat_map(crate::profile::edges)
                .map(|(a, b)| {
                    let edge = Copper {
                        land: None,
                        a,
                        b,
                        radius: 0.0,
                        layers: crate::geometry::LayerSet::All,
                    };
                    (None, Obstacle::new(obstacle(edge, clearance)))
                }),
        );
    }
    let mut reliefs: Vec<_> = if let Some([gap, width]) = thermal {
        items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                if item.id.starts_with("via/") {
                    item_on_identity(item, config_identity)
                        && config.via_connection == Some(Connection::Thermal)
                } else {
                    pad_on_net(item, config_identity)
                        && config
                            .pad_overrides
                            .get(&item.id)
                            .copied()
                            .unwrap_or(config.connection)
                            == Connection::Thermal
                }
            })
            .filter_map(|(i, item)| {
                let copper = item.copper_on_layer(config.layer)?.clone();
                let obstacle = Obstacle::new(obstacle(copper.clone(), f64::from(gap)));
                let axis_mdeg = copper.land.as_ref().map_or_else(
                    || {
                        item.id
                            .split_once('.')
                            .and_then(|(reference, _)| board.components.get(reference))
                            .map_or(0, |component| component.pose_rotation_mdeg())
                    },
                    |land| land.rotation_mdeg,
                );
                Some(ThermalRelief {
                    owner: i,
                    copper,
                    obstacle,
                    width,
                    axis_mdeg,
                    orientation: config.thermal_spokes.unwrap_or_default(),
                })
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut spokes = thermals(
        items,
        area,
        &hard,
        &reliefs,
        config.thermal_fallback.as_ref(),
        report,
    );
    if let Some(policy) = &config.thermal_fallback {
        let mut solid = BTreeSet::new();
        let mut suppressed = BTreeSet::new();
        for relief in &reliefs {
            let pad = &items[relief.owner].id;
            let Some(decision) = policy.pad_decisions.get(pad) else {
                continue;
            };
            let viable_spokes = report.thermal_spokes[pad];
            if viable_spokes >= usize::from(policy.minimum_spokes) {
                continue;
            }
            suppressed.insert(relief.owner);
            let outcome = match decision {
                ThermalFallbackDisposition::AllowSolid => {
                    solid.insert(relief.owner);
                    "solid_fallback"
                }
                ThermalFallbackDisposition::LeaveUnresolved => "unresolved",
            };
            let failed_targets = report
                .clipped_thermal_spokes
                .iter()
                .filter(|target| target.pad == *pad)
                .cloned()
                .collect();
            report
                .thermal_fallback_decisions
                .push(ThermalFallbackDecision {
                    pad: pad.clone(),
                    minimum_spokes: policy.minimum_spokes,
                    viable_spokes,
                    outcome,
                    failed_targets,
                });
            report.thermal_spokes.insert(pad.clone(), 0);
        }
        spokes.retain(|(owner, _, _)| !suppressed.contains(owner));
        reliefs.retain(|relief| !solid.contains(&relief.owner));
    }
    let hard_paths = || hard.iter().map(|(_, obstacle)| &obstacle.path);
    let base = boolean(
        domains.iter().flat_map(|shape| shape.iter()),
        hard_paths().chain(reliefs.iter().map(|relief| &relief.obstacle.path)),
        OverlayRule::Difference,
    );
    let mut shapes = if thermal.is_some() {
        boolean(
            base.iter()
                .flatten()
                .chain(spokes.iter().map(|(_, _, contour)| contour)),
            hard_paths(),
            OverlayRule::Difference,
        )
    } else {
        base
    };
    if config.polygon.is_some() && thermal.is_some() {
        shapes = boolean(
            shapes.iter().flat_map(|shape| shape.iter()),
            domains.iter().flat_map(|shape| shape.iter()),
            OverlayRule::Intersect,
        );
    }
    let shapes = if let Some(paths) = &profile_paths {
        boolean(shapes.iter().flatten(), paths, OverlayRule::Intersect)
    } else {
        shapes
    };
    let shapes = if let Some(width_um) = config.minimum_width_um {
        shapes
            .iter()
            .flat_map(|shape| polygon::open_necks(shape, width_um))
            .collect()
    } else {
        shapes
    };
    report.discarded_area_um2.other_clipping = (domain_area - shape_area(&shapes)).max(0.0);
    let mut connectivity = Connectivity::new(items);
    let mut candidates = Vec::new();
    for shape in shapes {
        let extent = bounds(&shape[0]);
        let contacts: Vec<_> = items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                item_on_identity(item, config_identity)
                    && touches_region(&shape, extent, item, config.layer)
            })
            .map(|(index, _)| index)
            .collect();
        connectivity.join_contacts(&contacts);
        candidates.push((shape, extent, contacts));
    }
    let anchors: BTreeSet<_> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| pad_on_net(item, config_identity))
        .map(|(i, _)| connectivity.root(i))
        .collect();
    let mut connected_roots = BTreeSet::new();
    for (shape, extent, contacts) in candidates {
        let root = contacts
            .first()
            .map(|&i| connectivity.root(i))
            .filter(|root| anchors.contains(root));
        let area2 = polygon::shape_area2(&shape);
        let decision = root
            .is_none()
            .then(|| {
                config
                    .island_retention
                    .as_ref()
                    .map(|policy| policy.classify(&shape, extent, area2))
            })
            .flatten();
        let retain = root.is_some() || decision.as_ref().is_some_and(|value| value.retained);
        if let Some(decision) = decision {
            report.island_retention_decisions.push(decision);
        }
        if !retain {
            let area_um2 = area2 as f64 / 2.0;
            report.discarded_area_um2.disconnected_islands += area_um2;
            report.removed_islands.push(Island {
                id: String::new(),
                bounds_um: extent,
                area_um2,
            });
            continue;
        }
        if !contains_rect(area, extent)
            || rules(board, config, items, config_identity, resolved_names).any(
                |(copper, clearance)| gap(&shape, extent, copper, clearance) < clearance - 1e-7,
            )
        {
            return Err("computed copper violates an edge, drill, or copper clearance");
        }
        if let Some(root) = root {
            connected_roots.insert(root);
        }
        let gerber_regions = polygon::gerber_regions(&shape)?;
        report.regions.push(Region {
            id: String::new(),
            contact_ids: contacts
                .iter()
                .map(|index| items[*index].id.clone())
                .collect(),
            contours_um: shape,
            gerber_regions,
            contacts,
        });
    }
    if report.regions.is_empty() {
        return Err("no filled copper connects to a pad on the selected net");
    }
    if let Some(layer_name) = layer_name {
        for (owner, ordinal, candidate) in spokes {
            let Some(relief) = reliefs.iter().find(|relief| relief.owner == owner) else {
                continue;
            };
            let item = &items[owner];
            let pieces: Vec<_> = report
                .regions
                .iter()
                .filter(|region| region.contacts.contains(&owner))
                .flat_map(|region| {
                    boolean([&candidate], &region.contours_um, OverlayRule::Intersect)
                })
                .filter(|shape| {
                    let extent = bounds(&shape[0]);
                    touches_region(shape, extent, item, config.layer)
                        && !boolean(shape, [&relief.obstacle.path], OverlayRule::Difference)
                            .is_empty()
                })
                .collect();
            if !pieces.is_empty() {
                report.thermal_spoke_geometry.push(ThermalSpoke {
                    pad: item.id.clone(),
                    layer: layer_name.to_owned(),
                    round_contact: thermal.and_then(|[gap, _]| {
                        RoundThermalContact::measure(
                            &item.id, ordinal, relief, &candidate, &pieces, gap,
                        )
                    }),
                    contours_um: pieces,
                });
            }
        }
    }
    index_regions(&mut report.regions, config.id.as_deref());

    report.island_retention_decisions.sort_by_key(|value| {
        (
            value.bounds_um.min,
            value.bounds_um.max,
            value.area_um2.to_bits(),
        )
    });
    index_islands(&mut report.removed_islands, config.id.as_deref());
    report.connected_pads = items
        .iter()
        .enumerate()
        .filter(|(i, item)| {
            pad_on_net(item, config_identity) && connected_roots.contains(&connectivity.root(*i))
        })
        .map(|(_, item)| item.id.clone())
        .collect();
    Ok(())
}

fn index_regions(regions: &mut [Region], pour_id: Option<&str>) {
    // Sort indices so assigning stable IDs leaves contour and render order intact.
    let mut indices: Vec<_> = (0..regions.len()).collect();
    indices.sort_by_cached_key(|&index| {
        let outer = &regions[index].contours_um[0];
        let start = outer
            .iter()
            .enumerate()
            .min_by_key(|(_, point)| *point)
            .map(|(index, _)| index)
            .expect("a filled region has an outer contour");
        outer[start..]
            .iter()
            .chain(&outer[..start])
            .copied()
            .collect::<Vec<_>>()
    });
    let prefix = pour_id.map_or_else(|| "legacy-pour".to_owned(), |id| format!("pour/{id}"));
    for (number, index) in indices.into_iter().enumerate() {
        regions[index].id = format!("{prefix}/region/{}", number + 1);
    }
}

fn index_islands(islands: &mut [Island], pour_id: Option<&str>) {
    islands.sort_by_key(|island| {
        (
            island.bounds_um.min,
            island.bounds_um.max,
            island.area_um2.to_bits(),
        )
    });
    let prefix = pour_id.map_or_else(|| "legacy-pour".to_owned(), |id| format!("pour/{id}"));
    for (number, island) in islands.iter_mut().enumerate() {
        island.id = format!("{prefix}/island/{}", number + 1);
    }
}

fn region_contact_paths<'a>(
    items: &'a [Item<'_>],
    fill: &'a Fill,
) -> BTreeMap<&'a str, Vec<&'a str>> {
    let mut neighbors = vec![Vec::new(); items.len() + fill.regions.len()];
    for (i, item) in items.iter().enumerate() {
        let Some(net) = &item.net_identity else {
            continue;
        };
        for (j, other) in items[..i].iter().enumerate() {
            if other.net_identity.as_ref() == Some(net) && item.touches(other) {
                neighbors[i].push(j);
                neighbors[j].push(i);
            }
        }
    }
    for (index, region) in fill.regions.iter().enumerate() {
        let node = items.len() + index;
        for &contact in &region.contacts {
            neighbors[node].push(contact);
            neighbors[contact].push(node);
        }
    }

    let mut previous = vec![None; neighbors.len()];
    let mut frontier = std::collections::VecDeque::new();
    for (index, item) in items.iter().enumerate() {
        if item.net_identity.is_some() && !item.id.contains('/') {
            previous[index] = Some(index);
            frontier.push_back(index);
        }
    }
    while let Some(node) = frontier.pop_front() {
        for &next in &neighbors[node] {
            if previous[next].is_none() {
                previous[next] = Some(node);
                frontier.push_back(next);
            }
        }
    }

    let id = |node: usize| {
        if node < items.len() {
            items[node].id.as_str()
        } else {
            fill.regions[node - items.len()].id.as_str()
        }
    };
    let mut paths = BTreeMap::new();
    for index in 0..fill.regions.len() {
        let node = items.len() + index;
        let Some(mut parent) = previous[node] else {
            continue;
        };
        let mut path = vec![id(node)];
        loop {
            path.push(id(parent));
            let next = previous[parent].expect("visited contact has a parent");
            if next == parent {
                break;
            }
            parent = next;
        }
        path.reverse();
        paths.insert(id(node), path);
    }
    paths
}

#[derive(Debug, Serialize)]
pub(crate) struct SmallRegion {
    pub region: String,
    pub area_um2: f64,
    pub pins: BTreeSet<String>,
}

pub(crate) fn small_regions(
    items: &[Item<'_>],
    fill: Option<&Fill>,
    minimum_area_um2: u64,
) -> Vec<SmallRegion> {
    let Some(fill) = fill.filter(|fill| !fill.regions.is_empty()) else {
        return Vec::new();
    };
    let connectivity = Connectivity::with_fill(items, Some(fill));
    let mut small: Vec<_> = fill
        .regions
        .iter()
        .filter_map(|region| {
            let area_um2 = polygon::shape_area2(&region.contours_um) as f64 / 2.0;
            if area_um2 >= minimum_area_um2 as f64 {
                return None;
            }
            let root = connectivity.root(*region.contacts.first()?);
            let pins = items
                .iter()
                .enumerate()
                .filter(|(index, item)| !item.id.contains('/') && connectivity.root(*index) == root)
                .map(|(_, item)| item.id.clone())
                .collect();
            Some(SmallRegion {
                region: region.id.clone(),
                area_um2,
                pins,
            })
        })
        .collect();
    small.sort_by(|left, right| left.region.cmp(&right.region));
    small
}

fn preview_opening(snapshot: &FillSnapshot, items: &[Item<'_>], width_um: i32) -> Value {
    let regions: Vec<_> = snapshot
        .layers
        .iter()
        .flat_map(|(_, layer, _, _, _, fill)| fill.regions.iter().map(|region| (*layer, region)))
        .map(|(layer, region)| {
            let mut retained = BTreeSet::new();
            let parts: Vec<_> = polygon::open_necks(&region.contours_um, width_um)
                .into_iter()
                .map(|shape| {
                    let extent = bounds(&shape[0]);
                    let contacts: BTreeSet<_> = region
                        .contacts
                        .iter()
                        .map(|&index| &items[index])
                        .filter(|item| touches_region(&shape, extent, item, layer))
                        .map(|item| item.id.as_str())
                        .collect();
                    retained.extend(contacts.iter().copied());
                    json!({"bounds_um":extent,"contours_um":shape,"contacts":contacts})
                })
                .collect();
            let lost: BTreeSet<_> = region
                .contacts
                .iter()
                .map(|&index| items[index].id.as_str())
                .filter(|id| !retained.contains(id))
                .collect();
            json!({"region":region.id,"parts":parts,"lost_contacts":lost})
        })
        .collect();
    json!({"width_um":width_um,"regions":regions})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OwnershipQuery {
    at: [f64; 2],
    layer: String,
}

mod neck_width;
pub(crate) mod reader_parity;
mod refill;

pub(crate) struct ReportOptions<'a> {
    pub gerber_replay: Option<reader_parity::Request>,
    pub baseline: Option<(u64, &'a Board)>,
    pub neck_width_pour: Option<String>,
    pub minimum_region_area_um2: Option<u64>,
    pub opening_width_um: Option<i32>,
    pub ownership: Option<OwnershipQuery>,
    pub priority_swap: Option<[String; 2]>,
}

fn ownership_report(
    board: &Board,
    snapshot: &FillSnapshot,
    query: OwnershipQuery,
) -> Result<Value> {
    let point = crate::model::point(query.at)?;
    let (layer, _) = pour_layer::from_name(&query.layer, board)?;
    let mut candidates = Vec::new();
    let mut owners = Vec::new();
    let mut owning_net: Option<&str> = None;
    for (id, _, identity, priority, _, fill) in snapshot
        .layers
        .iter()
        .filter(|(_, candidate_layer, _, _, _, _)| *candidate_layer == layer)
    {
        let config = id
            .as_ref()
            .and_then(|id| board.pours.get(id))
            .or(board.pour.as_ref());
        let Some(config) = config else {
            continue;
        };
        let outer = config
            .polygon
            .clone()
            .unwrap_or_else(|| corners(config.bounds).to_vec());
        if !polygon::contains(&outer, point)
            || config
                .cutouts
                .iter()
                .any(|hole| polygon::contains(hole, point))
        {
            continue;
        }
        let region = fill.regions.iter().find(|region| {
            polygon::contains(&region.contours_um[0], point)
                && !region.contours_um[1..]
                    .iter()
                    .any(|hole| polygon::contains(hole, point))
        });
        let name = id.as_deref().unwrap_or("legacy");
        let status = if let Some(region) = region {
            owners.push(json!({"pour":name,"region":region.id}));
            owning_net.get_or_insert(identity.as_str());
            "filled"
        } else if fill.failure.is_some() {
            "failed"
        } else if owning_net.is_some_and(|net| net != identity) {
            "higher_priority_fill"
        } else {
            "unfilled"
        };
        candidates.push(json!({"pour":name,"net":config.net,"priority":priority,
            "status":status,"region":region.map(|region| &region.id),"failure":fill.failure}));
    }
    Ok(json!({"at_um":point,"layer":query.layer,"owners":owners,"candidates":candidates}))
}

fn preview_priority_swap(
    board: &Board,
    snapshot: &FillSnapshot,
    items: &[Item<'_>],
    [first, second]: [String; 2],
) -> Result<Value> {
    if first == second {
        return Err("priority swap requires two different named pours".into());
    }
    let priority = |id: &str| {
        board
            .pours
            .get(id)
            .map(|pour| pour.priority)
            .ok_or_else(|| format!("unknown named copper pour {id}"))
    };
    let first_priority = priority(&first)?;
    let second_priority = priority(&second)?;
    let mut candidate = board.clone();
    candidate
        .pours
        .get_mut(&first)
        .expect("validated pour")
        .priority = second_priority;
    candidate
        .pours
        .get_mut(&second)
        .expect("validated pour")
        .priority = first_priority;
    let after = FillSnapshot::evaluate(&candidate, items);
    let before_fills = snapshot.named_fills();
    let after_fills = after.named_fills();
    let area = |fill: &Fill| {
        fill.regions
            .iter()
            .map(|region| polygon::shape_area2(&region.contours_um))
            .sum::<i64>() as f64
            / 2.0
    };
    let mut changes = BTreeMap::new();
    for (id, before) in before_fills {
        let Some(after) = after_fills.get(&id) else {
            continue;
        };
        let before_area = area(before);
        let after_area = area(after);
        let gained: Vec<_> = after
            .connected_pads
            .difference(&before.connected_pads)
            .collect();
        let lost: Vec<_> = before
            .connected_pads
            .difference(&after.connected_pads)
            .collect();
        if id == first
            || id == second
            || before_area != after_area
            || !gained.is_empty()
            || !lost.is_empty()
            || before.failure != after.failure
        {
            changes.insert(id,json!({
                "before_area_um2":before_area,"after_area_um2":after_area,
                "area_change_um2":after_area-before_area,
                "before_connected_pads":before.connected_pads,"after_connected_pads":after.connected_pads,
                "gained_pads":gained,"lost_pads":lost,"before_failure":before.failure,"after_failure":after.failure
            }));
        }
    }
    Ok(json!({"swap":[first,second],"pours":changes}))
}

fn cutout_changes(before: &Board, after: &Board) -> Value {
    let old = before
        .profile
        .as_ref()
        .map_or(&[][..], |profile| profile.cutouts.as_slice());
    let new = after
        .profile
        .as_ref()
        .map_or(&[][..], |profile| profile.cutouts.as_slice());
    let rows=(0..old.len().max(new.len())).filter_map(|index|{
        let previous=old.get(index);
        let selected=new.get(index);
        (previous!=selected).then(||json!({
            "id":format!("profile/cutout/{}",index+1),
            "before_bounds_um":previous.map(|contour|bounds(contour)),
            "after_bounds_um":selected.map(|contour|bounds(contour)),
            "before_edge_clearance_um":before.profile.as_ref().map(|profile|profile.with_tessellation_margin(EDGE)),
            "after_edge_clearance_um":after.profile.as_ref().map(|profile|profile.with_tessellation_margin(EDGE))
        }))
    }).collect::<Vec<_>>();
    json!(rows)
}

fn connectivity_delta(
    baseline_revision: u64,
    before: &FillSnapshot,
    after: &FillSnapshot,
) -> Value {
    let before = before.named_fills();
    let after = after.named_fills();
    let names = before
        .keys()
        .chain(after.keys())
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let regions = |fill: Option<&&Fill>| {
        fill.map(|fill| {
            fill.regions
                .iter()
                .map(|row| json!({"id":row.id,"contact_ids":row.contact_ids}))
                .collect::<Vec<_>>()
        })
    };
    let pours = names
        .into_iter()
        .filter_map(|name| {
            let previous = regions(before.get(name));
            let selected = regions(after.get(name));
            (previous != selected).then(|| {
                (
                    name,
                    json!({
                        "before_count":previous.as_ref().map(Vec::len),
                        "after_count":selected.as_ref().map(Vec::len),
                        "before":previous,"after":selected,
                    }),
                )
            })
        })
        .collect::<BTreeMap<_, _>>();
    json!({"baseline_revision":baseline_revision,"pours":pours})
}

pub(crate) fn report(
    board: &Board,
    revision: u64,
    path: &Path,
    options: ReportOptions<'_>,
) -> Result<Value> {
    let ReportOptions {
        gerber_replay,
        baseline,
        neck_width_pour,
        minimum_region_area_um2,
        opening_width_um,
        ownership,
        priority_swap,
    } = options;
    if minimum_region_area_um2 == Some(0) {
        return Err("minimum connected region area must be positive".into());
    }
    if opening_width_um.is_some_and(|width| !(1..=crate::model::LIMIT).contains(&width)) {
        return Err("opening width must be between 1 and 200000 micrometers".into());
    }
    let items = geometry::items(board);
    let mut refill = baseline.map(|(_, previous)| refill::Refill::new(previous, board));
    let snapshot = FillSnapshot::evaluate_with_refill(board, &items, refill.as_mut());
    let ownership = ownership
        .map(|query| ownership_report(board, &snapshot, query))
        .transpose()?;
    let priority_swap = priority_swap
        .map(|ids| preview_priority_swap(board, &snapshot, &items, ids))
        .transpose()?;
    let fill = snapshot.primary();

    let connectivity_delta =
        baseline
            .zip(refill.as_ref())
            .map(|((baseline_revision, baseline), refill)| {
                let mut report = connectivity_delta(baseline_revision, &refill.before, &snapshot);
                report["cutout_changes"] = cutout_changes(baseline, board);
                report
            });
    let neck_width = neck_width_pour
        .as_deref()
        .map(|id| {
            let pour_fill = snapshot
                .named_fills()
                .get(id)
                .copied()
                .ok_or("unknown pour for neck width measurement")?;
            neck_width::measure(pour_fill, id)
        })
        .transpose()?;
    let named_fills = snapshot.named_fills();
    let gerber_replay = gerber_replay
        .map(|request| {
            let config = board
                .pours
                .get(&request.pour)
                .ok_or("unknown named pour for Gerber parity")?;
            let fill = named_fills
                .get(&request.pour)
                .ok_or("named pour has no resolved fill")?;
            reader_parity::report(board, config, fill, request)
        })
        .transpose()?;
    let mut clearance_rules = BTreeMap::new();
    if let Some(pour) = board
        .pour
        .as_ref()
        .filter(|pour| pour.clearance_um.is_some())
    {
        clearance_rules.insert("legacy".to_owned(), pour.clearance_report(board));
    }
    for (id, pour) in board
        .pours
        .iter()
        .filter(|(_, pour)| pour.clearance_um.is_some())
    {
        clearance_rules.insert(id.clone(), pour.clearance_report(board));
    }
    crate::project::publish_atomic(path, |out| {
        let mut pours = serde_json::to_value(&board.pours)?;
        if let Some(pours) = pours.as_object_mut() {
            for pour in pours.values_mut() {
                let saved_name = pour
                    .get("inner_layer_name")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let index = pour
                    .get("layer")
                    .and_then(Value::as_str)
                    .and_then(|value| value.strip_prefix("inner:"))
                    .and_then(|index| index.parse::<usize>().ok());
                if let Some(name) = saved_name.or_else(|| {
                    index.and_then(|index| board.inner_copper_layers.get(index).cloned())
                }) {
                    pour["layer"] = json!(name);
                }
            }
        }
        let mut legacy_pour = serde_json::to_value(&board.pour)?;
        if legacy_pour.is_null() {
            legacy_pour = Value::Null;
        }
        let mut result =
            json!({"revision":revision,"pour_um":legacy_pour,"pours_um":pours,"fill":fill});
        if !named_fills.is_empty() {
            result["fills"] = json!(named_fills);
        }
        let mut thermal_review = BTreeMap::<&str, BTreeMap<&str, Vec<&RoundThermalContact>>>::new();
        for (id, fill) in &named_fills {
            for spoke in &fill.thermal_spoke_geometry {
                if let Some(contact) = &spoke.round_contact {
                    thermal_review
                        .entry(id)
                        .or_default()
                        .entry(&spoke.pad)
                        .or_default()
                        .push(contact);
                }
            }
        }
        if !thermal_review.is_empty() {
            result["thermal_contact_review"] = json!(thermal_review);
        }
        let mut by_void = BTreeMap::<&str, BTreeMap<&str, &KeepoutSubtraction>>::new();
        for (pour, fill) in &named_fills {
            for source in &fill.keepout_subtractions {
                by_void
                    .entry(&source.source_id)
                    .or_default()
                    .insert(pour, source);
            }
        }
        if !by_void.is_empty() {
            result["void_ownership"] = json!(
                by_void
                    .into_iter()
                    .map(|(id, pours)| {
                        let keepout = &board.keepouts[id];
                        let dimensions_um = keepout
                            .rectangle()
                            .map(|rect| [rect.max[0] - rect.min[0], rect.max[1] - rect.min[1]]);
                        (
                            id,
                            json!({"source":keepout,"rectangle_size_um":dimensions_um,
                    "basis":"expanded_keepout_intersection_with_pour_domain","pours":pours}),
                        )
                    })
                    .collect::<BTreeMap<_, _>>()
            );
        }
        let fallback_review = named_fills
            .iter()
            .filter_map(|(id, fill)| {
                let authored = board.pours.get(id)?.thermal_fallback.as_ref()?;
                Some((
                    id,
                    json!({"policy":authored,"decisions":fill.thermal_fallback_decisions}),
                ))
            })
            .collect::<BTreeMap<_, _>>();
        if !fallback_review.is_empty() {
            result["thermal_fallback_review"] = json!(fallback_review);
        }
        if let Some(fill) = fill.filter(|fill| !fill.regions.is_empty()) {
            result["contact_paths"] = json!(region_contact_paths(&items, fill));
        }
        if let Some(minimum) = minimum_region_area_um2 {
            result["minimum_region_area_um2"] = json!(minimum);
            result["undersized_regions"] = json!(small_regions(&items, fill, minimum));
        }
        if let Some(preview) = priority_swap {
            result["priority_swap"] = preview;
        }
        if let Some(ownership) = ownership {
            result["ownership"] = ownership;
        }

        if let Some(refill) = &refill {
            result["incremental_refill"] = json!(refill.decisions);
            result["incremental_refill_sources"]=json!(refill.decisions.keys().filter_map(|id|{
                let configuration=board.pours.get(id)?;
                Some((id,json!({"bounds_um":configuration.bounds,"priority":configuration.priority,
                    "net":configuration.net,"region_count":named_fills.get(id).map(|fill|fill.regions.len())})))
            }).collect::<BTreeMap<_,_>>());
        }
        if let Some(delta) = &connectivity_delta {
            result["pour_connectivity_delta"] = delta.clone();
        }
        if let Some(parity) = &gerber_replay {
            result["filled_copper_parity"] = parity.clone();
        }
        if let Some(neck_width) = &neck_width {
            result["neck_width"] = neck_width.clone();
        }
        if let Some(width) = opening_width_um {
            result["neck_opening"] = preview_opening(&snapshot, &items, width);
        }
        if !clearance_rules.is_empty() {
            result["clearance_rules"] = json!(clearance_rules);
        }
        serde_json::to_writer_pretty(out, &result)?;
        Ok(())
    })?;
    let mut result =
        json!({"revision":revision,"report":crate::native_path::encode(path),"pour":summary(fill)});
    if !named_fills.is_empty() {
        result["pours"] = json!(
            named_fills
                .iter()
                .map(|(id, fill)| (id, summary(Some(fill))))
                .collect::<BTreeMap<_, _>>()
        );
    }
    Ok(result)
}

pub(crate) fn summary(fill: Option<&Fill>) -> Value {
    fill.map_or(Value::Null, |f| {
        json!({
            "regions":f.regions.len(),"removed_islands":f.removed_islands.len(),
            "connected_pads":f.connected_pads.len(),"failure":f.failure
        })
    })
}

#[cfg(test)]
mod layer_identity_tests {
    use super::*;
    use crate::geometry::CopperLayer;

    #[test]
    fn inner_pour_keeps_foreign_barrel_antipad_and_contacts_same_net_wall() {
        let mut board = Board {
            inner_copper_layers: vec!["plane".into()],
            ..Default::default()
        };
        let batch = serde_json::from_value::<Vec<crate::model::Edit>>(json!([
            {"op":"outline","min":[0,0],"max":[26,20]},
            {"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[10,10],"rotation":0,"side":"top"},
            {"op":"connect","net":"GND","pads":["J1.POS"]},
            {"op":"copper_pour","id":"plane","layer":"plane","net":"GND","min":[1,1],"max":[25,19],"connection":"solid"}
        ])).unwrap();
        for edit in batch {
            crate::model::edit(&mut board, edit, crate::parts::get).unwrap();
        }
        let pads = &mut board.components.get_mut("J1").unwrap().pads;
        for pad in pads.values_mut() {
            pad.layer_overrides.insert(
                "plane".into(),
                crate::pad_geometry::LayerLandOverride::Suppress,
            );
        }
        let foreign = pads["GND"].a;
        let radius = pads["GND"].drill.unwrap() / 2;
        let result = fill(&board).unwrap();
        assert!(result.failure.is_none(), "{:?}", result.failure);
        assert!(result.connected_pads.iter().any(|pad| pad == "J1.POS"));
        let filled = |p| {
            result.regions.iter().any(|region| {
                polygon::contains(&region.contours_um[0], p)
                    && !region.contours_um[1..]
                        .iter()
                        .any(|hole| polygon::contains(hole, p))
            })
        };
        assert!(!filled([foreign[0] + radius + 50, foreign[1]]));
        assert!(filled([foreign[0] + radius + 220, foreign[1]]));
    }

    #[test]
    fn legacy_outer_layer_json_remains_unchanged() {
        let pour: Pour = serde_json::from_value(json!({
            "net":"GND","layer":"top","bounds":{"min":[0,0],"max":[1000,1000]},
            "connection":"solid","thermal_gap":null,"spoke_width":null
        }))
        .unwrap();
        assert_eq!(pour.layer, CopperLayer::Top);
        assert_eq!(serde_json::to_value(pour).unwrap()["layer"], "top");
    }

    #[test]
    fn projects_reject_inner_pours_without_stable_layer_names() {
        let pour: Pour = serde_json::from_value(json!({
            "net":"GND","layer":"inner:0","bounds":{"min":[0,0],"max":[1000,1000]},
            "connection":"solid","thermal_gap":null,"spoke_width":null
        }))
        .unwrap();
        let error = pour.check_saved(&Board::default()).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("saved inner pour has no stable layer name")
        );
    }

    #[test]
    fn fill_snapshot_keeps_same_geometry_separate_by_ordered_layer() {
        let mut snapshot = FillSnapshot::default();
        let region = Region {
            id: "pour/test/region/1".to_owned(),
            contact_ids: Vec::new(),
            contours_um: vec![vec![[0, 0], [1000, 0], [1000, 1000], [0, 1000]]],
            gerber_regions: Vec::new(),
            contacts: Vec::new(),
        };
        for layer in [CopperLayer::Top, CopperLayer::Inner(0)] {
            snapshot.by_layer.insert(
                layer,
                Fill {
                    regions: vec![region.clone()],
                    ..Fill::default()
                },
            );
        }
        assert_eq!(snapshot.by_layer.len(), 2);
        assert!(snapshot.by_layer.contains_key(&CopperLayer::Top));
        assert!(snapshot.by_layer.contains_key(&CopperLayer::Inner(0)));
        assert_eq!(
            snapshot.by_layer[&CopperLayer::Top].regions[0].contours_um,
            snapshot.by_layer[&CopperLayer::Inner(0)].regions[0].contours_um
        );
    }
}
