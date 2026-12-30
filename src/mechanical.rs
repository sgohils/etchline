use crate::model::{Board, Rect, Result, Side, id, size};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Rules {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) height_regions: BTreeMap<String, HeightRegion>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) mating_clearances: BTreeMap<String, MatingClearance>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) enclosure_envelopes: BTreeMap<String, EnclosureEnvelope>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) mating_approaches: BTreeMap<String, MatingApproach>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) mounting_features: BTreeMap<String, MountingFeature>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) cable_approaches: BTreeMap<String, CableApproach>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) directional_clearances: BTreeMap<String, DirectionalClearance>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ClearanceDirection {
    PositiveX,
    NegativeX,
    PositiveY,
    NegativeY,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DirectionalClearance {
    enclosure: String,
    direction: ClearanceDirection,
    tolerance_um: [i32; 2],
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectionalClearanceEdit {
    id: String,
    enclosure: String,
    direction: ClearanceDirection,
    board_tolerance_mm: f64,
    enclosure_tolerance_mm: f64,
}

impl DirectionalClearanceEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let tolerance = [self.board_tolerance_mm, self.enclosure_tolerance_mm];
        if tolerance.into_iter().any(|value| value < 0.0) {
            return Err("clearance tolerances must be non-negative".into());
        }
        let mut rules = board.mechanical.clone();
        rules.directional_clearances.insert(
            self.id,
            DirectionalClearance {
                enclosure: self.enclosure,
                direction: self.direction,
                tolerance_um: [
                    crate::model::um(tolerance[0])?,
                    crate::model::um(tolerance[1])?,
                ],
            },
        );
        rules.validate()?;
        board.mechanical = rules;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CableApproach {
    pub(crate) datum: String,
    pub(crate) start_um: [i32; 3],
    pub(crate) end_um: [i32; 3],
    pub(crate) width_um: i32,
    pub(crate) height_um: i32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CableApproachEdit {
    id: String,
    datum: String,
    start: [f64; 3],
    end: [f64; 3],
    width_mm: f64,
    height_mm: f64,
}

impl CableApproachEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        id(&self.datum)?;
        if !board.assembly_datums.contains_key(&self.datum) {
            return Err(format!("unknown cable approach datum {}", self.datum).into());
        }
        let point = |p: [f64; 3]| -> Result<[i32; 3]> {
            Ok([
                crate::model::um(p[0])?,
                crate::model::um(p[1])?,
                crate::model::um(p[2])?,
            ])
        };
        let approach = CableApproach {
            datum: self.datum,
            start_um: point(self.start)?,
            end_um: point(self.end)?,
            width_um: size(self.width_mm)?,
            height_um: size(self.height_mm)?,
        };
        approach.validate(&self.id)?;
        let mut rules = board.mechanical.clone();
        rules.cable_approaches.insert(self.id, approach);
        rules.validate()?;
        board.mechanical = rules;
        Ok(())
    }
}

impl CableApproach {
    fn validate(&self, name: &str) -> Result<()> {
        id(name)?;
        id(&self.datum)?;
        if self.start_um == self.end_um
            || self.width_um <= 0
            || self.height_um <= 0
            || self
                .start_um
                .into_iter()
                .chain(self.end_um)
                .any(|value| !(-crate::model::LIMIT..=crate::model::LIMIT).contains(&value))
            || self.width_um > crate::model::LIMIT
            || self.height_um > crate::model::LIMIT
        {
            return Err(format!("invalid cable approach {name}").into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MountingKind {
    Standoff,
    ThreadedInsert,
    ScrewHead,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MountingFeature {
    pub(crate) datum: String,
    pub(crate) kind: MountingKind,
    pub(crate) at_um: [i32; 3],
    pub(crate) diameter_um: i32,
    pub(crate) height_um: i32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MountingFeatureEdit {
    id: String,
    datum: String,
    kind: MountingKind,
    at: [f64; 3],
    diameter_mm: f64,
    height_mm: f64,
}

impl MountingFeatureEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        id(&self.datum)?;
        if !board.assembly_datums.contains_key(&self.datum) {
            return Err(format!("unknown mounting datum {}", self.datum).into());
        }
        let at_um = [
            crate::model::um(self.at[0])?,
            crate::model::um(self.at[1])?,
            crate::model::um(self.at[2])?,
        ];
        let feature = MountingFeature {
            datum: self.datum,
            kind: self.kind,
            at_um,
            diameter_um: size(self.diameter_mm)?,
            height_um: size(self.height_mm)?,
        };
        feature.validate(&self.id)?;
        let mut rules = board.mechanical.clone();
        rules.mounting_features.insert(self.id, feature);
        rules.validate()?;
        board.mechanical = rules;
        Ok(())
    }
}

impl MountingFeature {
    fn validate(&self, name: &str) -> Result<()> {
        id(name)?;
        id(&self.datum)?;
        if self
            .at_um
            .into_iter()
            .any(|value| !(-crate::model::LIMIT..=crate::model::LIMIT).contains(&value))
            || !(1..=crate::model::LIMIT).contains(&self.diameter_um)
            || !(1..=crate::model::LIMIT).contains(&self.height_um)
        {
            return Err(format!("invalid mounting feature {name}").into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MatingApproach {
    pub(crate) clearance: String,
    pub(crate) offsets_um: Vec<[i32; 3]>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatingApproachEdit {
    id: String,
    clearance: String,
    offsets_mm: Vec<[f64; 3]>,
}

impl MatingApproachEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        id(&self.clearance)?;
        if !board
            .mechanical
            .mating_clearances
            .contains_key(&self.clearance)
        {
            return Err(format!("unknown mating clearance {}", self.clearance).into());
        }
        if self.offsets_mm.is_empty() || self.offsets_mm.len() > 64 {
            return Err("a mating approach requires 1 to 64 ordered offsets".into());
        }
        let offsets_um = self
            .offsets_mm
            .into_iter()
            .map(|offset| {
                Ok([
                    crate::model::um(offset[0])?,
                    crate::model::um(offset[1])?,
                    crate::model::um(offset[2])?,
                ])
            })
            .collect::<Result<Vec<_>>>()?;
        let mut rules = board.mechanical.clone();
        rules.mating_approaches.insert(
            self.id,
            MatingApproach {
                clearance: self.clearance,
                offsets_um,
            },
        );
        rules.validate()?;
        board.mechanical = rules;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EnclosureEnvelope {
    pub(crate) datum: String,
    pub(crate) min_um: [i32; 3],
    pub(crate) max_um: [i32; 3],
    #[serde(default = "default_enabled")]
    pub(crate) enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) polygon: Option<crate::model::Polygon>,
}

fn default_enabled() -> bool {
    true
}

impl EnclosureEnvelope {
    fn validate(&self, name: &str) -> Result<()> {
        id(name)?;
        id(&self.datum)?;
        if (0..3).any(|axis| {
            self.min_um[axis] >= self.max_um[axis]
                || !(-crate::model::LIMIT..=crate::model::LIMIT).contains(&self.min_um[axis])
                || !(-crate::model::LIMIT..=crate::model::LIMIT).contains(&self.max_um[axis])
        }) {
            return Err(format!("invalid enclosure envelope {name}").into());
        }
        if let Some(polygon) = &self.polygon
            && (polygon.points().len() > 128
                || polygon.points().iter().any(|point| {
                    (0..2).any(|axis| {
                        point[axis] < self.min_um[axis] || point[axis] > self.max_um[axis]
                    })
                }))
        {
            return Err(format!(
                "enclosure polygon {name} is outside its bounds or exceeds 128 vertices"
            )
            .into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EnclosureEnvelopeEdit {
    pub(crate) id: String,
    datum: String,
    min: [f64; 3],
    max: [f64; 3],
    #[serde(default = "default_enabled")]
    enabled: bool,
    polygon: Option<Vec<[f64; 2]>>,
}

#[derive(Debug, Serialize)]
pub(crate) struct EnclosurePolygonRejected {
    pub(crate) envelope: String,
    pub(crate) reason: String,
}

impl std::fmt::Display for EnclosurePolygonRejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "enclosure {} polygon: {}", self.envelope, self.reason)
    }
}

impl std::error::Error for EnclosurePolygonRejected {}

impl EnclosureEnvelopeEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        id(&self.datum)?;
        if !board.assembly_datums.contains_key(&self.datum) {
            return Err(format!("unknown enclosure datum {}", self.datum).into());
        }
        let native = |values: [f64; 3]| -> Result<[i32; 3]> {
            Ok([
                crate::model::um(values[0])?,
                crate::model::um(values[1])?,
                crate::model::um(values[2])?,
            ])
        };
        let polygon = self
            .polygon
            .map(|points| {
                if points.len() > 128 {
                    return Err(EnclosurePolygonRejected {
                        envelope: self.id.clone(),
                        reason: "supports at most 128 vertices".to_owned(),
                    });
                }
                crate::model::Polygon::from_mm(points).map_err(|error| EnclosurePolygonRejected {
                    envelope: self.id.clone(),
                    reason: error.to_string(),
                })
            })
            .transpose()?;
        let envelope = EnclosureEnvelope {
            datum: self.datum,
            min_um: native(self.min)?,
            max_um: native(self.max)?,
            enabled: self.enabled,
            polygon,
        };
        envelope.validate(&self.id)?;
        let mut rules = board.mechanical.clone();
        rules.enclosure_envelopes.insert(self.id, envelope);
        rules.validate()?;
        board.mechanical = rules;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HeightRegion {
    pub side: Side,
    pub bounds: Rect,
    pub max_height_um: i32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeightRegionEdit {
    id: String,
    side: Side,
    min: [f64; 2],
    max: [f64; 2],
    max_height_mm: f64,
}

impl HeightRegionEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let region = HeightRegion {
            side: self.side,
            bounds: Rect::from_mm(self.min, self.max)?,
            max_height_um: size(self.max_height_mm)?,
        };
        let mut rules = board.mechanical.clone();
        rules.height_regions.insert(self.id, region);
        rules.validate()?;
        board.mechanical = rules;
        Ok(())
    }
}

impl Rules {
    pub(crate) fn is_empty(&self) -> bool {
        self.height_regions.is_empty()
            && self.mating_clearances.is_empty()
            && self.enclosure_envelopes.is_empty()
            && self.mating_approaches.is_empty()
            && self.mounting_features.is_empty()
            && self.cable_approaches.is_empty()
            && self.directional_clearances.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        if self.height_regions.len() > 128 {
            return Err("a board supports at most 128 height regions".into());
        }
        for (name, region) in &self.height_regions {
            id(name)?;
            if !(1..=crate::model::LIMIT).contains(&region.max_height_um)
                || (0..2).any(|axis| {
                    region.bounds.min[axis] >= region.bounds.max[axis]
                        || !(-crate::model::LIMIT..=crate::model::LIMIT)
                            .contains(&region.bounds.min[axis])
                        || !(-crate::model::LIMIT..=crate::model::LIMIT)
                            .contains(&region.bounds.max[axis])
                })
            {
                return Err(format!("invalid height region {name}").into());
            }
            for (other, existing) in self
                .height_regions
                .range::<String, _>((std::ops::Bound::Excluded(name), std::ops::Bound::Unbounded))
            {
                if existing.side == region.side
                    && existing.max_height_um != region.max_height_um
                    && (0..2).all(|axis| {
                        region.bounds.min[axis] < existing.bounds.max[axis]
                            && existing.bounds.min[axis] < region.bounds.max[axis]
                    })
                {
                    return Err(format!(
                        "height regions {name} and {other} overlap with different limits"
                    )
                    .into());
                }
            }
        }
        if self.mating_clearances.len() > 128 {
            return Err("a board supports at most 128 mating clearances".into());
        }
        for (name, clearance) in &self.mating_clearances {
            id(name)?;
            id(&clearance.component)?;
            if (0..3).any(|axis| {
                clearance.min_um[axis] >= clearance.max_um[axis]
                    || !(-crate::model::LIMIT..=crate::model::LIMIT)
                        .contains(&clearance.min_um[axis])
                    || !(-crate::model::LIMIT..=crate::model::LIMIT)
                        .contains(&clearance.max_um[axis])
            }) {
                return Err(format!("invalid mating clearance {name}").into());
            }
        }
        if self.enclosure_envelopes.len() > 128 {
            return Err("a board supports at most 128 enclosure envelopes".into());
        }
        for (name, envelope) in &self.enclosure_envelopes {
            envelope.validate(name)?;
        }
        if self.mating_approaches.len() > 128 {
            return Err("a board supports at most 128 mating approaches".into());
        }
        for (name, approach) in &self.mating_approaches {
            id(name)?;
            id(&approach.clearance)?;
            if approach.offsets_um.is_empty()
                || approach.offsets_um.len() > 64
                || approach
                    .offsets_um
                    .iter()
                    .flatten()
                    .any(|value| !(-crate::model::LIMIT..=crate::model::LIMIT).contains(value))
            {
                return Err(format!("invalid mating approach {name}").into());
            }
        }
        if self.mounting_features.len() > 256 {
            return Err("a board supports at most 256 localized mounting features".into());
        }
        for (name, feature) in &self.mounting_features {
            feature.validate(name)?;
        }
        if self.directional_clearances.len() > 128 {
            return Err("a board supports at most 128 directional clearance cases".into());
        }
        for (name, case) in &self.directional_clearances {
            id(name)?;
            id(&case.enclosure)?;
            if !self.enclosure_envelopes.contains_key(&case.enclosure)
                || case
                    .tolerance_um
                    .into_iter()
                    .any(|half_width| !(0..=crate::model::LIMIT).contains(&half_width))
            {
                return Err(format!("invalid directional clearance case {name}").into());
            }
        }
        if self.cable_approaches.len() > 128 {
            return Err("a board supports at most 128 cable approaches".into());
        }
        for (name, approach) in &self.cable_approaches {
            approach.validate(name)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MatingClearance {
    pub component: String,
    pub min_um: [i32; 3],
    pub max_um: [i32; 3],
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatingClearanceEdit {
    id: String,
    component: String,
    min: [f64; 3],
    max: [f64; 3],
}

impl MatingClearanceEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        if !board.components.contains_key(&self.component) {
            return Err(format!("unknown mating clearance component {}", self.component).into());
        }
        let native = |[x, y, z]: [f64; 3]| -> Result<[i32; 3]> {
            Ok([
                crate::model::um(x)?,
                crate::model::um(y)?,
                crate::model::um(z)?,
            ])
        };
        let mut rules = board.mechanical.clone();
        rules.mating_clearances.insert(
            self.id,
            MatingClearance {
                component: self.component,
                min_um: native(self.min)?,
                max_um: native(self.max)?,
            },
        );
        rules.validate()?;
        board.mechanical = rules;
        Ok(())
    }
}

#[derive(Serialize)]
struct DatumFrame {
    origin_um: [i32; 2],
    x_axis_deg: u16,
}

impl DatumFrame {
    fn read(board: &Board, name: &str) -> Result<Self> {
        let origin_um = *board
            .assembly_datums
            .get(name)
            .ok_or_else(|| format!("unknown assembly datum {name}"))?;
        let x_axis_deg = board
            .assembly_datum_x_axes_deg
            .get(name)
            .copied()
            .unwrap_or(0);
        Ok(Self {
            origin_um,
            x_axis_deg,
        })
    }

    fn local_to_native(&self, local: [i32; 2]) -> [i32; 2] {
        let [x, y] = Self::rotate(self.x_axis_deg, local);
        [self.origin_um[0] + x, self.origin_um[1] + y]
    }

    fn native_to_local(&self, native: [i32; 2]) -> [i32; 2] {
        let delta = [native[0] - self.origin_um[0], native[1] - self.origin_um[1]];
        Self::rotate((360 - self.x_axis_deg) % 360, delta)
    }

    fn rotate(angle: u16, [x, y]: [i32; 2]) -> [i32; 2] {
        match angle {
            0 => [x, y],
            90 => [-y, x],
            180 => [-x, -y],
            270 => [y, -x],
            _ => unreachable!("saved datum axes are validated"),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DatumTraceRequest {
    source: String,
    destination: String,
    at_mm: [f64; 2],
    tolerance_um: u32,
    #[serde(default)]
    pub(crate) evidence: bool,
}

pub(crate) fn datum_trace(board: &Board, request: &DatumTraceRequest) -> Result<serde_json::Value> {
    use serde_json::json;
    use sha2::Digest;
    let source = DatumFrame::read(board, &request.source)?;
    let destination = DatumFrame::read(board, &request.destination)?;
    let input = crate::model::point(request.at_mm)?;
    let native = source.local_to_native(input);
    let mapped = destination.native_to_local(native);
    let replay = source.native_to_local(destination.local_to_native(mapped));
    let error = input[0]
        .abs_diff(replay[0])
        .max(input[1].abs_diff(replay[1]));
    let frames = json!({"source":source,"destination":destination});
    let frame_identity = format!(
        "{:x}",
        sha2::Sha256::digest(serde_json::to_vec(&json!({
            "source":request.source,"destination":request.destination,"frames":frames,
            "input_um":input,"tolerance_um":request.tolerance_um,
        }))?)
    );
    Ok(
        json!({"source":request.source,"destination":request.destination,"input_um":input,
        "native_um":native,"result_um":mapped,"round_trip_um":replay,"round_trip_error_um":error,
        "tolerance_um":request.tolerance_um,"within_tolerance":error<=request.tolerance_um,
        "frames":frames,"frame_identity":frame_identity,"coordinate_units":"um",
        "rule":"source_local_to_native_to_destination_local"}),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DirectionalClearanceRequest {
    id: String,
    #[serde(default)]
    pub(crate) evidence: bool,
}

pub(crate) fn directional_clearance_report(
    board: &Board,
    request: &DirectionalClearanceRequest,
) -> Result<serde_json::Value> {
    use serde_json::json;
    let case = board
        .mechanical
        .directional_clearances
        .get(&request.id)
        .ok_or_else(|| format!("unknown directional clearance {}", request.id))?;
    let outline = board
        .outline
        .ok_or("directional clearance requires a board outline")?;
    let enclosure = board
        .mechanical
        .enclosure_envelopes
        .get(&case.enclosure)
        .ok_or("missing directional clearance enclosure")?;
    if !enclosure.enabled {
        return Err(format!("enclosure {} is disabled", case.enclosure).into());
    }
    let [wall_min, wall_max] = enclosure_board_bounds(board, enclosure);
    let (axis, board_face, wall_face, sign) = match case.direction {
        ClearanceDirection::PositiveX => ("x", outline.max[0], wall_min[0], 1),
        ClearanceDirection::NegativeX => ("x", outline.min[0], wall_max[0], -1),
        ClearanceDirection::PositiveY => ("y", outline.max[1], wall_min[1], 1),
        ClearanceDirection::NegativeY => ("y", outline.min[1], wall_max[1], -1),
    };
    let nominal = (wall_face - board_face) * sign;
    let total = case.tolerance_um[0] + case.tolerance_um[1];
    let interval = [nominal - total, nominal + total];
    Ok(
        json!({"id":request.id,"enclosure":case.enclosure,"direction":case.direction,
        "nominal_um":nominal,"tolerance_half_width_um":total,"interval_um":interval,
         "interference_possible":interval[0]<0,
        "rule":"worst_case_directional_sum","axis":axis,"sign":sign,
        "board":{"id":"board-outline","face_um":board_face,"tolerance_um":case.tolerance_um[0]},
        "wall":{"id":case.enclosure,"datum":enclosure.datum,"face_um":wall_face,"tolerance_um":case.tolerance_um[1]}}),
    )
}

pub(crate) fn enclosure_board_polygon(
    board: &Board,
    envelope: &EnclosureEnvelope,
) -> Option<Vec<[i32; 2]>> {
    let polygon = envelope.polygon.as_ref()?;
    let frame = DatumFrame::read(board, &envelope.datum).expect("validated enclosure datum");
    Some(
        polygon
            .points()
            .iter()
            .copied()
            .map(|point| frame.local_to_native(point))
            .collect(),
    )
}

pub(crate) fn enclosure_board_bounds(board: &Board, envelope: &EnclosureEnvelope) -> [[i32; 3]; 2] {
    if let Some(polygon) = enclosure_board_polygon(board, envelope) {
        let bounds = crate::pour::polygon::bounds(&polygon);
        return [
            [bounds.min[0], bounds.min[1], envelope.min_um[2]],
            [bounds.max[0], bounds.max[1], envelope.max_um[2]],
        ];
    }
    let frame = DatumFrame::read(board, &envelope.datum).expect("validated enclosure datum");
    let mut points = Vec::with_capacity(8);
    for x in [envelope.min_um[0], envelope.max_um[0]] {
        for y in [envelope.min_um[1], envelope.max_um[1]] {
            for z in [envelope.min_um[2], envelope.max_um[2]] {
                let [x, y] = frame.local_to_native([x, y]);
                points.push([x, y, z]);
            }
        }
    }
    let min_um: [i32; 3] =
        std::array::from_fn(|axis| points.iter().map(|point| point[axis]).min().unwrap());
    let max_um: [i32; 3] =
        std::array::from_fn(|axis| points.iter().map(|point| point[axis]).max().unwrap());
    [min_um, max_um]
}

pub(crate) fn enclosure_report(board: &Board) -> serde_json::Value {
    let envelopes = board
        .mechanical
        .enclosure_envelopes
        .iter()
        .map(|(name, envelope)| {
            let [min_um,max_um]=enclosure_board_bounds(board,envelope);
            serde_json::json!({"id":name,"datum":envelope.datum,"enabled":envelope.enabled,
            "local_min_um":envelope.min_um,"local_max_um":envelope.max_um,"board_min_um":min_um,"board_max_um":max_um})
        })
        .collect::<Vec<_>>();
    serde_json::json!(envelopes)
}

pub(crate) fn mounting_feature_board_position(
    board: &Board,
    feature: &MountingFeature,
) -> [i32; 3] {
    let frame = DatumFrame::read(board, &feature.datum).expect("validated mounting feature datum");
    let [x, y, z] = feature.at_um;
    let [x, y] = frame.local_to_native([x, y]);
    [x, y, z]
}

pub(crate) fn mounting_feature_report(board: &Board) -> serde_json::Value {
    let features = board
        .mechanical
        .mounting_features
        .iter()
        .map(|(name, feature)| {
            let position = mounting_feature_board_position(board, feature);
            serde_json::json!({"id":name,"datum":feature.datum,"kind":feature.kind,
            "local_at_um":feature.at_um,"board_at_um":position,
            "diameter_um":feature.diameter_um,"height_um":feature.height_um})
        })
        .collect::<Vec<_>>();
    serde_json::json!(features)
}

pub(crate) fn selected_datum_fit(
    board: &Board,
    revision: u64,
    datum: &str,
    endpoint: &str,
) -> Result<serde_json::Value> {
    let origin = board
        .assembly_datums
        .get(datum)
        .ok_or_else(|| format!("missing enclosure datum {datum:?}"))?;
    let pad = board.pad(endpoint)?;
    let actual = crate::placement::pad_center(pad);
    if &actual != origin {
        return Err(
            format!("enclosure datum {datum:?} differs from selected pad {endpoint:?}").into(),
        );
    }
    let outline = board
        .outline
        .ok_or("enclosure fit review requires a board outline")?;
    let dimensions = [0, 1].map(|axis| outline.max[axis] - outline.min[axis]);
    Ok(
        serde_json::json!({"revision":revision,"board_bounds_um":dimensions,
        "outline":{"min_um":outline.min,"max_um":outline.max},
        "datum":{"id":datum,"endpoint":endpoint,"origin_um":origin}}),
    )
}
