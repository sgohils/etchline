use crate::copper_lock::DetachedPad;
use crate::geometry::Issue;
use crate::model::{
    Board, Component, ComponentLocalGeometry, ComponentTransform, MechanicalHole, Point, Rect,
    Result, Side, SilkLine,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) mod constraints;
pub(crate) mod groups;
pub(crate) mod layout_actions;
mod routed_move;
pub(crate) use routed_move::preview as preview_routed_move;
pub(crate) mod layout_limits;
pub(crate) mod layout_review;
pub use groups::{
    GroupTrackTransform, MirrorConsent, PlacementBoundsPreview, PlacementClientTransformPreview,
    PlacementDatum, PlacementGroupBoundary, PlacementGroupFrame, PlacementGroupManifest,
    PlacementGroupPreview, PlacementGroupRevisionDiff, PlacementKeepoutException,
    align_anchors_to_line, client_transform_preview, compare_group_revisions, coordinate_frame,
    copper_membership, distribute_fixed_spacing,
    external_connections as placement_group_external_connections,
    flip_with_consent as flip_placement_group_with_consent, keepout_geometry_key,
    manifest as placement_group_manifest, placement_review_svg,
    preview_flip as preview_placement_group_flip, preview_group_bounds,
    preview_translate as preview_placement_group_translate, repeat_identifier_mapping,
    repeated_translation_offsets, resolve_datum as resolve_placement_datum, transform_group_track,
    validate_group_locks, validate_keepout_exception,
};
mod measured;
mod metrics;
pub(crate) mod trials;
pub(crate) use metrics::{cost_by_net, edge_distances};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Move {
    pub(crate) id: String,
    at: measured::PointInput,
    #[serde(default)]
    preserve_routing: bool,
    datum: Option<String>,
    rotation: measured::RotationInput,
    side: Side,
}

impl Move {
    pub(crate) fn has_measured_coordinates(&self) -> bool {
        !matches!(self.at, measured::PointInput::Millimeters(_)) || self.datum.is_some()
    }

    pub(crate) fn dimensions(&self, applied: &crate::model::Component) -> serde_json::Value {
        let (units, position) = self.at.dimensions();
        serde_json::json!({
            "units": {"requested_position":units,"applied_position":"um",
                "requested_rotation":"deg","applied_rotation":"mdeg"},
            "datum":self.datum,
            "requested":{"position":position,"rotation":self.rotation.degrees(),"side":self.side},
            "applied":{"position":applied.at,"rotation":applied.pose_rotation_mdeg(),"side":applied.side}
        })
    }

    pub(crate) fn anchor_pad(&self) -> Option<&str> {
        match &self.at {
            measured::PointInput::Pivot(pivot) => Some(&pivot.anchor_pad),
            _ => None,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MeasuredGroupTransform {
    #[serde(default)]
    selection: Option<Vec<String>>,
    id: String,
    displacement: measured::PointInput,
}

impl MeasuredGroupTransform {
    pub(crate) fn preview(&self, board: &Board, revision: u64) -> Result<serde_json::Value> {
        let delta = self.displacement.millimeters()?;
        let (preview, geometry_checks) = if let Some(selection) = &self.selection {
            let members: BTreeSet<_> = selection.iter().cloned().collect();
            if selection.len() != members.len() || !(2..=512).contains(&members.len()) {
                return Err("measured selection requires 2 to 512 unique placed footprints".into());
            }
            if let Some(missing) = members
                .iter()
                .find(|id| !board.components.contains_key(*id))
            {
                return Err(format!("unknown placed component {missing}").into());
            }
            crate::model::id(&self.id)?;
            let (preview, checks) = groups::preview_selected(board, &self.id, &members, delta)?;
            (preview, Some(checks))
        } else {
            (
                preview_placement_group_translate(board, &self.id, delta)?,
                None,
            )
        };
        let control_positions: BTreeMap<_, _> = board
            .components
            .iter()
            .filter(|(id, _)| !preview.positions_after_um.contains_key(*id))
            .map(|(id, component)| (id, component.at))
            .collect();
        let mut report = serde_json::json!({"revision":revision,"group":preview,"unselected_positions_um":control_positions});
        if let Some(checks) = geometry_checks {
            report["courtyard_checks"] = serde_json::to_value(checks)?;
        }
        Ok(report)
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct LockedMove(pub Vec<DetachedPad>);

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InitialPlacementOptions {
    #[serde(default = "default_initial_limit")]
    pub max_placements: usize,
    #[serde(default)]
    pub sides: Option<Vec<Side>>,
    #[serde(default)]
    pub rotations: Option<Vec<f64>>,
}

fn default_initial_limit() -> usize {
    8
}

impl InitialPlacementOptions {
    pub(crate) fn defaults(limit: usize) -> Self {
        Self {
            max_placements: limit,
            sides: None,
            rotations: None,
        }
    }

    pub(crate) fn resolve(&self) -> Result<(Vec<Side>, Vec<f64>)> {
        if !(1..=32).contains(&self.max_placements) {
            return Err("max_placements must be between 1 and 32".into());
        }
        let sides = self
            .sides
            .clone()
            .unwrap_or_else(|| vec![Side::Top, Side::Bottom]);
        if sides.is_empty() || sides.iter().copied().collect::<BTreeSet<_>>().len() != sides.len() {
            return Err("sides must be a nonempty list without duplicates".into());
        }
        let rotations = self
            .rotations
            .clone()
            .unwrap_or_else(|| vec![0.0, 90.0, 180.0, 270.0]);
        let mut seen = BTreeSet::new();
        for rotation in &rotations {
            let angle = crate::pad_geometry::orientation(*rotation)?;
            if !seen.insert(angle) {
                return Err("rotations must be unique at millidegree precision".into());
            }
        }
        if rotations.is_empty() {
            return Err("rotations must be a nonempty list".into());
        }
        Ok((sides, rotations))
    }
}

impl std::fmt::Display for LockedMove {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(
            "move would detach pads from locked copper; unlock the affected objects before moving",
        )
    }
}

impl std::error::Error for LockedMove {}

fn local_geometry(
    board: &Board,
    reference: &str,
    component: &Component,
    transform: ComponentTransform,
) -> Result<ComponentLocalGeometry> {
    let mut pads = BTreeMap::new();
    for (pin, pad) in &component.pads {
        let mut pad = pad.clone();
        pad.layer_overrides = crate::pad_geometry::local_layer_overrides(
            &pad.layer_overrides,
            transform,
            component.side,
        )?;
        pad.a = transform.local_point(pad.a)?;
        pad.b = transform.local_point(pad.b)?;
        pad.drill_offset = pad
            .drill_offset
            .map(|offset| transform.local_offset(offset))
            .transpose()?;
        pad.side = if pad.side == component.side {
            Side::Top
        } else {
            Side::Bottom
        };
        if let Some(slot) = &mut pad.slot {
            slot.center = transform.local_point(slot.center)?;
            slot.rotation_mdeg = transform.local_angle(slot.rotation_mdeg);
        }
        if let Some(shape) = &mut pad.shape {
            shape.rotation_mdeg = transform.local_angle(shape.rotation_mdeg);
            if component.side == Side::Bottom {
                shape.mirror_x();
            }
        }
        pads.insert(pin.clone(), pad);
    }
    let hole_prefix = format!("{reference}.hole.");
    let holes = board
        .holes
        .iter()
        .filter(|(id, _)| id.starts_with(&hole_prefix));
    let mut local_holes = BTreeMap::new();
    for (id, hole) in holes {
        let mut hole = hole.clone();
        hole.at = transform.local_point(hole.at)?;
        hole.drill_offset = hole
            .drill_offset
            .map(|offset| transform.local_offset(offset))
            .transpose()?;
        if let Some(slot) = &mut hole.slot {
            slot.center = hole.at;
            slot.rotation_mdeg = transform.local_angle(slot.rotation_mdeg);
        }
        local_holes.insert(id.clone(), hole);
    }
    let silk_prefix = format!("{reference}.silk.");
    let mut local_silk = BTreeMap::new();
    for (id, line) in board
        .silk
        .iter()
        .filter(|(id, _)| id.starts_with(&silk_prefix))
    {
        local_silk.insert(
            id.clone(),
            SilkLine {
                a: transform.local_point(line.a)?,
                b: transform.local_point(line.b)?,
                side: if line.side == component.side {
                    Side::Top
                } else {
                    Side::Bottom
                },
                ..line.clone()
            },
        );
    }
    let text_prefix = format!("{reference}.text.");
    let mut local_text = BTreeMap::new();
    for (id, text) in board
        .silk_text
        .iter()
        .filter(|(id, _)| id.starts_with(&text_prefix))
    {
        let mut text = text.clone();
        text.at = transform.local_point(text.at)?;
        text.side = if text.side == component.side {
            Side::Top
        } else {
            Side::Bottom
        };
        let angle = transform.local_angle(
            text.rotation_mdeg
                .unwrap_or(i32::from(text.rotation) * 1000),
        );
        text.rotation = (angle / 1000) as i16;
        text.rotation_mdeg = (angle % 90_000 != 0).then_some(angle);
        local_text.insert(id.clone(), text);
    }
    Ok(ComponentLocalGeometry {
        pads,
        holes: local_holes,
        silk: local_silk,
        silk_text: local_text,
    })
}

pub(crate) fn pad_center(pad: &crate::model::Pad) -> Point {
    std::array::from_fn(|axis| {
        ((i64::from(pad.a[axis]) + i64::from(pad.b[axis])).div_euclid(2)) as i32
    })
}

fn rotated_anchor_origin(
    board: &Board,
    movement: &Move,
    old: &Component,
    pad: &str,
    angle: i32,
) -> Result<Point> {
    let placed = board.pad(&format!("{}.{pad}", movement.id))?;
    let original = ComponentTransform::from_component(old);
    let rotated = ComponentTransform::from_mdeg([0, 0], angle, movement.side);
    let endpoints = match old
        .local_geometry
        .as_ref()
        .and_then(|geometry| geometry.pads.get(pad))
    {
        Some(local) => [local.a, local.b],
        None => [
            original.local_point(placed.a)?,
            original.local_point(placed.b)?,
        ],
    };
    let a = rotated.checked_point(endpoints[0])?;
    let b = rotated.checked_point(endpoints[1])?;
    let shift = std::array::from_fn(|axis| {
        (-(i64::from(a[axis]) + i64::from(b[axis])).div_euclid(2)) as i32
    });
    measured::offset_point(pad_center(placed), shift)
}

fn fixed_rotation_center_origin(
    old: &Component,
    center: Point,
    rotation: i32,
    side: Side,
) -> Result<Point> {
    let local = ComponentTransform::from_component(old).local_point(center)?;
    let offset = ComponentTransform::from_mdeg([0, 0], rotation, side).checked_point(local)?;
    measured::offset_point(center, offset.map(|coordinate| -coordinate))
}

pub(crate) fn candidate(
    board: &Board,
    movement: &Move,
) -> Result<(Board, BTreeSet<String>, Vec<DetachedPad>)> {
    let old = board
        .components
        .get(&movement.id)
        .ok_or_else(|| format!("unknown placed component {}", movement.id))?;
    let rotation_mdeg = movement.rotation.canonical()?;
    let at = match (&movement.at, movement.datum.as_deref()) {
        (measured::PointInput::Center(pivot), None) => {
            fixed_rotation_center_origin(old, pivot.center()?, rotation_mdeg, movement.side)?
        }
        (measured::PointInput::Pivot(pivot), None) => {
            rotated_anchor_origin(board, movement, old, &pivot.anchor_pad, rotation_mdeg)?
        }
        (measured::PointInput::Offset(_), None) => {
            measured::offset_point(old.at, movement.at.canonical()?)?
        }
        (
            measured::PointInput::Offset(_)
            | measured::PointInput::Pivot(_)
            | measured::PointInput::Center(_),
            Some(_),
        ) => {
            return Err("relative movement already uses the footprint as its reference".into());
        }
        (_, Some(datum)) => measured::from_assembly_datum(board, datum, movement.at.canonical()?)?,
        (_, None) => movement.at.canonical()?,
    };
    let side = movement.side;
    if board.locked_components.contains(&movement.id)
        && (at, rotation_mdeg, side) != (old.at, old.pose_rotation_mdeg(), old.side)
    {
        return Err(format!("placement of component {} is locked", movement.id).into());
    }
    let from = ComponentTransform::from_component(old);
    let to = ComponentTransform::from_mdeg(at, rotation_mdeg, side);
    let mut local = old
        .local_geometry
        .clone()
        .map(Ok)
        .unwrap_or_else(|| local_geometry(board, &movement.id, old, from))?;
    let hole_prefix = format!("{}.hole.", movement.id);
    for (id, hole) in board
        .holes
        .iter()
        .filter(|(id, _)| id.starts_with(&hole_prefix))
    {
        if !local.holes.contains_key(id) {
            let mut hole = hole.clone();
            hole.at = from.local_point(hole.at)?;
            hole.drill_offset = hole
                .drill_offset
                .map(|offset| from.local_offset(offset))
                .transpose()?;
            if let Some(slot) = &mut hole.slot {
                slot.center = hole.at;
                slot.rotation_mdeg = from.local_angle(slot.rotation_mdeg);
            }
            local.holes.insert(id.clone(), hole);
        }
    }
    let silk_prefix = format!("{}.silk.", movement.id);
    for (id, line) in board
        .silk
        .iter()
        .filter(|(id, _)| id.starts_with(&silk_prefix))
    {
        if !local.silk.contains_key(id) {
            local.silk.insert(
                id.clone(),
                SilkLine {
                    a: from.local_point(line.a)?,
                    b: from.local_point(line.b)?,
                    side: if line.side == old.side {
                        Side::Top
                    } else {
                        Side::Bottom
                    },
                    ..line.clone()
                },
            );
        }
    }
    let text_prefix = format!("{}.text.", movement.id);
    for (id, text) in board
        .silk_text
        .iter()
        .filter(|(id, _)| id.starts_with(&text_prefix))
    {
        if !local.silk_text.contains_key(id) {
            let mut text = text.clone();
            text.at = from.local_point(text.at)?;
            text.side = if text.side == old.side {
                Side::Top
            } else {
                Side::Bottom
            };
            let angle = from.local_angle(
                text.rotation_mdeg
                    .unwrap_or(i32::from(text.rotation) * 1000),
            );
            text.rotation = (angle / 1000) as i16;
            text.rotation_mdeg = (angle % 90_000 != 0).then_some(angle);
            local.silk_text.insert(id.clone(), text);
        }
    }
    for (pin, local_pad) in &mut local.pads {
        if let Some(current) = old.pads.get(pin) {
            local_pad.aperture_defaults = current.aperture_defaults;
            local_pad.aperture_overrides = current.aperture_overrides;
        }
    }
    let mut after = board.clone();
    let mut new_pads = BTreeMap::new();
    for (pin, source) in &local.pads {
        let mut pad = source.clone();
        pad.a = to.checked_point(source.a)?;
        pad.b = to.checked_point(source.b)?;
        pad.drill_offset = source
            .drill_offset
            .map(|offset| to.checked_offset(offset))
            .transpose()?;
        pad.side = if source.side == Side::Top {
            side
        } else {
            side.other()
        };
        if let Some(slot) = &mut pad.slot {
            slot.center = to.checked_point(source.slot.expect("slot source").center)?;
            slot.rotation_mdeg = to.placed_angle(source.slot.expect("slot source").rotation_mdeg);
        }
        if let Some(shape) = &mut pad.shape {
            shape.rotation_mdeg =
                to.placed_angle(source.shape.as_ref().expect("shape source").rotation_mdeg);
            if side == Side::Bottom {
                shape.mirror_x();
            }
        }
        pad.layer_overrides = crate::pad_geometry::place_layer_overrides(
            &source.layer_overrides,
            at,
            rotation_mdeg,
            side,
        )?;
        crate::pad_geometry::validate_saved_overrides(
            board,
            &pad,
            &format!("{}.{pin}", movement.id),
        )?;
        new_pads.insert(pin.clone(), pad);
    }
    let component = after
        .components
        .get_mut(&movement.id)
        .expect("component cloned");
    component.at = at;
    component.set_pose_rotation_mdeg(rotation_mdeg);
    component.side = side;
    component.pads = new_pads;
    component.local_geometry = (rotation_mdeg % 90_000 != 0).then_some(local.clone());

    for id in local.holes.keys() {
        after.holes.remove(id);
    }
    for (id, source) in &local.holes {
        let mut hole: MechanicalHole = source.clone();
        hole.at = to.checked_point(source.at)?;
        hole.drill_offset = source
            .drill_offset
            .map(|offset| to.checked_offset(offset))
            .transpose()?;
        if let Some(slot) = &mut hole.slot {
            slot.center = hole.at;
            slot.rotation_mdeg = to.placed_angle(source.slot.expect("slot source").rotation_mdeg);
        }
        after.holes.insert(id.clone(), hole);
    }
    for id in local.silk.keys() {
        after.silk.remove(id);
    }
    for (id, source) in &local.silk {
        after.silk.insert(
            id.clone(),
            SilkLine {
                a: to.checked_point(source.a)?,
                b: to.checked_point(source.b)?,
                side: if source.side == Side::Top {
                    side
                } else {
                    side.other()
                },
                ..source.clone()
            },
        );
    }
    for id in local.silk_text.keys() {
        after.silk_text.remove(id);
    }
    for (id, source) in &local.silk_text {
        let mut text = source.clone();
        text.at = to.checked_point(source.at)?;
        text.side = if source.side == Side::Top {
            side
        } else {
            side.other()
        };
        let angle = to.placed_angle(
            source
                .rotation_mdeg
                .unwrap_or(i32::from(source.rotation) * 1000),
        );
        text.rotation = (angle / 1000) as i16;
        text.rotation_mdeg = (angle % 90_000 != 0).then_some(angle);
        after.silk_text.insert(id.clone(), text);
    }
    let affected: BTreeSet<_> = board
        .nets
        .iter()
        .filter_map(|(net, pads)| {
            pads.iter()
                .any(|pad| {
                    pad.split_once('.').is_some_and(|(id, pin)| {
                        id == movement.id && old.pads.get(pin) != component.pads.get(pin)
                    })
                })
                .then_some(net.clone())
        })
        .collect();
    for net in &affected {
        after.mark_route_stale(net);
    }
    let detached = crate::copper_lock::detached(board, &after);
    Ok((after, affected, detached))
}

pub(crate) fn apply(board: &mut Board, movement: &Move) -> Result<Vec<String>> {
    let (mut after, affected, detached) = candidate(board, movement)?;
    if !detached.is_empty() {
        return Err(LockedMove(detached).into());
    }
    validate_keepout_placement(&after, &movement.id)?;
    let changed = if movement.preserve_routing {
        routed_move::apply(board, &mut after, &movement.id, &affected)?
    } else {
        Vec::new()
    };
    *board = after;
    Ok(changed)
}

#[derive(Debug)]
pub(crate) struct PlacementConstraintBlocked {
    component: String,
    pub(crate) conflicts: serde_json::Value,
}

impl std::fmt::Display for PlacementConstraintBlocked {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "component {} violates a placement constraint",
            self.component
        )
    }
}

impl std::error::Error for PlacementConstraintBlocked {}

pub(crate) fn validate_keepout_placement(board: &Board, id: &str) -> Result<()> {
    let result = courtyards(board);
    validate_placement_findings(&result.issues, id)
}

pub(super) fn validate_placement_findings(issues: &[Issue], id: &str) -> Result<()> {
    if issues.iter().any(|issue| {
        issue.code == "courtyard_keepout" && issue.items.first().is_some_and(|item| item == id)
    }) {
        return Err(format!("component {id} courtyard intersects a restricted keepout").into());
    }
    let conflicts = constraints::conflicts_for_component(issues, id);
    if !conflicts["smallest_conflict"].is_null() {
        return Err(PlacementConstraintBlocked {
            component: id.into(),
            conflicts,
        }
        .into());
    }
    Ok(())
}

#[derive(Serialize)]
struct CourtyardOverlap<'a> {
    first: &'a str,
    second: &'a str,
    side: Side,
    area_um2: f64,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct CourtyardChecks {
    outline_tests: usize,
    cutout_tests: usize,
    pair_bounds_tests: usize,
    pair_intersections: usize,
    keepout_tests: usize,
}

#[derive(Serialize)]
pub(crate) struct Courtyards<'a> {
    pub bounds: BTreeMap<&'a str, Rect>,
    pub outlines: BTreeMap<&'a str, BTreeMap<Side, Vec<Vec<Point>>>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    overlaps: Vec<CourtyardOverlap<'a>>,
    pub missing: Vec<&'a str>,
    #[serde(skip)]
    checks: CourtyardChecks,
    pub issues: Vec<Issue>,
}

pub(super) fn courtyard_board_profile(board: &Board) -> Option<crate::profile::Profile> {
    board.outline.map(|outline| {
        board
            .profile
            .clone()
            .unwrap_or_else(|| crate::profile::Profile {
                outer_id: "outer".into(),
                cutout_ids: Vec::new(),
                outer: crate::pour::polygon::corners(outline).to_vec(),
                cutouts: Vec::new(),
                outer_segments: None,
                cutout_segments: BTreeMap::new(),
            })
    })
}

pub(crate) fn courtyards(board: &Board) -> Courtyards<'_> {
    use crate::pour::polygon::{boolean, bounds, corners, overlaps};
    use crate::profile::{contains, edges};
    use i_overlay::core::overlay_rule::OverlayRule;

    let mut result = Courtyards {
        bounds: BTreeMap::new(),
        outlines: BTreeMap::new(),
        overlaps: Vec::new(),
        checks: CourtyardChecks::default(),
        missing: Vec::new(),
        issues: Vec::new(),
    };
    let boundary = courtyard_board_profile(board);
    for (id, component) in &board.components {
        let Ok(part) = board.footprint(
            &component.part,
            component.library_revision,
            crate::parts::get,
        ) else {
            result.missing.push(id);
            continue;
        };
        let mut local = part.geometry.courtyards;
        if let Some(rect) = part.geometry.courtyard {
            local
                .entry(Side::Top)
                .or_insert_with(|| vec![corners(rect).to_vec()]);
        }
        if local.is_empty() {
            result.missing.push(id);
            continue;
        }
        let mut placed = BTreeMap::new();
        let transform = ComponentTransform::from_component(component);
        for (face, contours) in local {
            let face = if component.side == Side::Top {
                face
            } else {
                face.other()
            };
            let contours: Vec<Vec<Point>> = contours
                .into_iter()
                .map(|contour| contour.into_iter().map(|p| transform.point(p)).collect())
                .collect();
            if let Some(profile) = &boundary {
                let clearance = profile.with_tessellation_margin(crate::model::EDGE);
                let near = |first: &[Point], second: &[Point]| {
                    edges(first).any(|(a, b)| {
                        edges(second)
                            .any(|(c, d)| crate::geometry::segment_distance(a, b, c, d) < clearance)
                    })
                };
                if contours.iter().any(|contour| {
                    result.checks.outline_tests += 1;
                    !contains(&profile.outer, contour[0]) || near(contour, &profile.outer)
                }) {
                    result
                        .issues
                        .push(issue("courtyard_board_edge", vec![id.clone()], face));
                }
                for (index, cutout) in profile.cutouts.iter().enumerate() {
                    if contours.iter().any(|contour| {
                        result.checks.cutout_tests += 1;
                        contains(cutout, contour[0])
                            || contains(contour, cutout[0])
                            || near(contour, cutout)
                    }) {
                        result.issues.push(issue(
                            "courtyard_cutout",
                            vec![id.clone(), format!("cutout/{}", index + 1)],
                            face,
                        ));
                    }
                }
            }
            for (&other, previous) in &result.outlines {
                let Some(previous) = previous.get(&face) else {
                    continue;
                };
                if !contours.iter().any(|a| {
                    previous.iter().any(|b| {
                        result.checks.pair_bounds_tests += 1;
                        overlaps(bounds(a), bounds(b))
                    })
                }) {
                    continue;
                }
                result.checks.pair_intersections += 1;
                let intersection = boolean(&contours, previous, OverlayRule::Intersect);
                let twice_area: i64 = intersection
                    .iter()
                    .map(crate::pour::polygon::shape_area2)
                    .sum();
                if twice_area > 0 {
                    result.issues.push(issue(
                        "courtyard_overlap",
                        vec![other.into(), id.clone()],
                        face,
                    ));
                    result.overlaps.push(CourtyardOverlap {
                        first: other,
                        second: id,
                        side: face,
                        area_um2: twice_area as f64 / 2.0,
                    });
                }
            }
            let layer = match face {
                Side::Top => "top",
                Side::Bottom => "bottom",
            };
            for (name, keepout) in &board.keepouts {
                if !keepout.includes_layer(layer)
                    || !keepout
                        .restrictions()
                        .restricts(crate::model::KeepoutClass::Component)
                {
                    continue;
                }
                let keepout_contours = keepout.contours();
                let intersects = |first: &[Point], second: &[Point]| {
                    crate::profile::contains(first, second[0])
                        || crate::profile::contains(second, first[0])
                        || edges(first).any(|(a, b)| {
                            edges(second)
                                .any(|(c, d)| crate::geometry::segment_distance(a, b, c, d) <= 1e-7)
                        })
                };
                if contours.iter().any(|contour| {
                    keepout_contours.iter().any(|obstacle| {
                        result.checks.keepout_tests += 1;
                        intersects(contour, obstacle)
                    })
                }) {
                    result.issues.push(issue(
                        "courtyard_keepout",
                        vec![id.clone(), format!("keepout/{name}")],
                        face,
                    ));
                }
            }
            placed.insert(face, contours);
        }
        let points: Vec<_> = placed.values().flatten().flatten().copied().collect();
        result.bounds.insert(id, bounds(&points));
        result.outlines.insert(id, placed);
    }
    result
        .issues
        .extend(constraints::findings(board, &result.outlines));
    result
}

pub(crate) fn initial_preview(
    board: &Board,
    revision: u64,
    options: InitialPlacementOptions,
) -> Result<serde_json::Value> {
    let (sides, rotations) = options.resolve()?;
    let outline = board
        .outline
        .ok_or("initial placement requires a board outline")?;
    let mut candidate_board = board.clone();
    let mut placements = Vec::new();
    let mut unsatisfied = Vec::new();
    let mut evaluated = 0usize;
    const MAX_CANDIDATES: usize = 2048;
    const GRID_UM: i32 = 5000;
    for (id, part) in &board.unplaced {
        if placements.len() == options.max_placements || evaluated == MAX_CANDIDATES {
            break;
        }
        let mut chosen: Option<(u64, Board, i32, i32, f64, Side)> = None;
        let mut budget_exhausted = false;
        'search: for y in (outline.min[1]..=outline.max[1]).step_by(GRID_UM as usize) {
            for x in (outline.min[0]..=outline.max[0]).step_by(GRID_UM as usize) {
                for side in &sides {
                    for &rotation in &rotations {
                        if evaluated == MAX_CANDIDATES {
                            budget_exhausted = true;
                            break 'search;
                        }
                        evaluated += 1;
                        let mut trial = candidate_board.clone();
                        if crate::model::edit(
                            &mut trial,
                            crate::model::Edit::PlaceComponent {
                                id: id.clone(),
                                at: [f64::from(x) / 1000.0, f64::from(y) / 1000.0],
                                rotation,
                                side: *side,
                            },
                            crate::parts::get,
                        )
                        .is_err()
                        {
                            continue;
                        }
                        let related = |items: &[String]| {
                            items.iter().any(|item| {
                                item == id
                                    || item
                                        .strip_prefix(id.as_str())
                                        .is_some_and(|tail| tail.starts_with('.'))
                            })
                        };
                        let placement_conflict = courtyards(&trial).issues.iter().any(|issue| {
                            matches!(
                                issue.code,
                                "courtyard_board_edge"
                                    | "courtyard_cutout"
                                    | "courtyard_overlap"
                                    | "courtyard_keepout"
                            ) && related(&issue.items)
                        });
                        let physical_conflict =
                            crate::geometry::check(&trial).iter().any(|issue| {
                                matches!(
                                    issue.code,
                                    "board_edge"
                                        | "keepout"
                                        | "clearance"
                                        | "short"
                                        | "drill_clearance"
                                        | "hole_copper_clearance"
                                ) && related(&issue.items)
                            });
                        if placement_conflict || physical_conflict {
                            continue;
                        }
                        let score = net_proximity_score(&trial, id)
                            + constraints::decoupling_penalty(&trial, Some(id));
                        if chosen.as_ref().is_none_or(|best| score < best.0) {
                            chosen = Some((score, trial, x, y, rotation, *side));
                        }
                        if score == 0 {
                            break 'search;
                        }
                    }
                }
            }
        }
        if let Some((score, trial, x, y, rotation, side)) = chosen {
            candidate_board = trial;
            placements.push(serde_json::json!({
                "id":id,"part":part.part,"library_revision":part.library_revision,
                "at_um":[x,y],"rotation":rotation,"side":side,"net_proximity_score_um":score,
                "edit":{"op":"place_component","id":id,"at":[f64::from(x)/1000.0,f64::from(y)/1000.0],"rotation":rotation,"side":side}
            }));
        } else if !budget_exhausted {
            unsatisfied.push(id);
        }
        if budget_exhausted {
            break;
        }
    }
    Ok(serde_json::json!({
        "revision":revision,"dry_run":true,"placements":placements,
        "remaining_unplaced":candidate_board.unplaced.keys().collect::<Vec<_>>(),
        "unsatisfied_restrictions":unsatisfied,
        "unsearched_unplaced":candidate_board.unplaced.keys().filter(|id| !unsatisfied.contains(id)).collect::<Vec<_>>(),
        "evaluated_candidates":evaluated,"candidate_limit":MAX_CANDIDATES,
        "locked_components":board.locked_components,
        "constraints":{"sides":sides,"rotations":rotations}
    }))
}

fn net_proximity_score(board: &Board, reference: &str) -> u64 {
    let prefix = format!("{reference}.");
    board
        .nets
        .values()
        .map(|endpoints| {
            let candidates: Vec<_> = endpoints
                .iter()
                .filter(|endpoint| endpoint.starts_with(&prefix))
                .filter_map(|endpoint| board.pad(endpoint).ok())
                .collect();
            let peers: Vec<_> = endpoints
                .iter()
                .filter(|endpoint| !endpoint.starts_with(&prefix))
                .filter_map(|endpoint| board.pad(endpoint).ok())
                .collect();
            candidates
                .iter()
                .filter_map(|pad| {
                    peers
                        .iter()
                        .map(|other| {
                            let dx = i64::from(pad.a[0]).abs_diff(i64::from(other.a[0]));
                            let dy = i64::from(pad.a[1]).abs_diff(i64::from(other.a[1]));
                            let (large, small) = (dx.max(dy), dx.min(dy));
                            large + 414 * small / 1000
                        })
                        .min()
                })
                .sum::<u64>()
        })
        .sum()
}

pub(crate) fn initial_edits(
    board: &Board,
    revision: u64,
    options: InitialPlacementOptions,
) -> Result<(serde_json::Value, serde_json::Value)> {
    let preview = initial_preview(board, revision, options)?;
    let placements = preview["placements"]
        .as_array()
        .expect("placement preview array");
    if placements.is_empty() {
        return Err("initial placement found no valid candidates".into());
    }
    let edits: Vec<_> = placements
        .iter()
        .map(|placement| placement["edit"].clone())
        .collect();
    let summary = serde_json::json!({
        "placed":placements.iter().map(|placement| placement["id"].clone()).collect::<Vec<_>>(),
        "remaining_unplaced":preview["remaining_unplaced"],
        "unsatisfied_restrictions":preview["unsatisfied_restrictions"],
        "evaluated_candidates":preview["evaluated_candidates"]
    });
    Ok((serde_json::json!(edits), summary))
}

fn issue(code: &'static str, items: Vec<String>, side: Side) -> Issue {
    Issue {
        code,
        net: None,
        items,
        at_um: None,
        side: Some(side),
        layer: None,
        reason: None,
        actual_um: None,
        limit_um: None,
    }
}

#[derive(Eq, PartialEq, Serialize)]
struct Position<'a> {
    part: &'a str,
    library_revision: u32,
    at_um: Point,
    rotation: i16,
    #[serde(skip_serializing_if = "Option::is_none")]
    rotation_mdeg: Option<i32>,
    side: Side,
}

impl<'a> From<&'a Component> for Position<'a> {
    fn from(component: &'a Component) -> Self {
        Self {
            part: &component.part,
            library_revision: component.library_revision,
            at_um: component.at,
            rotation: component.rotation,
            rotation_mdeg: component.rotation_mdeg,
            side: component.side,
        }
    }
}

pub(crate) fn moves<'a>(
    before: &'a Board,
    after: &'a Board,
) -> BTreeMap<&'a str, serde_json::Value> {
    let ids: BTreeSet<_> = before
        .components
        .keys()
        .chain(after.components.keys())
        .collect();
    ids.into_iter()
        .filter_map(|id| {
            let from = before.components.get(id).map(Position::from);
            let to = after.components.get(id).map(Position::from);
            (from != to).then(|| (id.as_str(), serde_json::json!({"before":from,"after":to})))
        })
        .collect()
}

pub(crate) fn estimate_delta(
    before: &BTreeMap<&str, crate::ratsnest::Net<'_>>,
    after: &BTreeMap<&str, crate::ratsnest::Net<'_>>,
) -> BTreeMap<String, serde_json::Value> {
    let ids: BTreeSet<_> = before.keys().chain(after.keys()).copied().collect();
    ids.into_iter()
        .map(|id| {
            let summary = |net: Option<&crate::ratsnest::Net<'_>>| {
                net.map(|net| {
                    serde_json::json!({
                        "connections":net.links.len(), "missing_pads":net.missing_pads.len(),
                        "estimated_placement_um":net.estimated_placement_um,
                        "estimated_remaining_um":net.estimated_remaining_um
                    })
                })
            };
            let old = before.get(id);
            let new = after.get(id);
            let delta = |measure: fn(&crate::ratsnest::Net<'_>) -> u64| {
                new.zip(old)
                    .map(|(b, a)| measure(b) as i64 - measure(a) as i64)
            };
            (
                id.into(),
                serde_json::json!({
                    "before":summary(old),"after":summary(new),
                    "connections_delta":delta(|net| net.links.len() as u64),
                    "placement_delta_um":delta(|net| net.estimated_placement_um),
                    "remaining_delta_um":delta(|net| net.estimated_remaining_um)
                }),
            )
        })
        .collect()
}

pub(crate) fn trial(board: &Board, options: crate::router::Options) -> Result<serde_json::Value> {
    let mut copy = board.clone();
    let (unresolved, _, retry) = crate::router::run(&mut copy, "reroute --all", options)?;
    let remaining = crate::ratsnest::Ratsnest::new(&copy);
    let net_details = remaining.nets();
    let mut added = BTreeMap::<&str, (usize, usize)>::new();
    for (id, track) in &copy.tracks {
        if board.tracks.get(id) != Some(track) && copy.nets.contains_key(&track.net) {
            added.entry(&track.net).or_default().0 += 1;
        }
    }
    for (id, via) in &copy.vias {
        if board.vias.get(id) != Some(via) && copy.nets.contains_key(&via.net) {
            added.entry(&via.net).or_default().1 += 1;
        }
    }
    let routed: Vec<_> = added
        .keys()
        .copied()
        .filter(|net| {
            net_details[*net].links.is_empty() && net_details[*net].missing_pads.is_empty()
        })
        .collect();
    let via_count: usize = added.values().map(|(_, vias)| vias).sum();
    let physical_findings: Vec<_> = crate::geometry::check(&copy)
        .into_iter()
        .filter(|issue| issue.code != "unconnected")
        .collect();
    Ok(serde_json::json!({
        "routed_nets":routed,"added_vias":via_count,"unresolved":unresolved,"retry":retry,
        "retry_trials":retry.trials,
        "physical_drc_count":physical_findings.len(),"physical_drc":physical_findings,
        "remaining":crate::ratsnest::metrics(&net_details),
        "added_by_net":added.into_iter().map(|(id,(tracks,vias))|
            (id,serde_json::json!({"tracks":tracks,"vias":vias}))).collect::<BTreeMap<_,_>>()
    }))
}
