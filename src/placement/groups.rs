use crate::model::{Board, Result, id};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupTrackTransform {
    pub track: crate::model::Track,
    pub external_endpoints: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PlacementGroupBoundary {
    pub group_id: String,
    pub pads: Vec<String>,
    pub external_tracks: Vec<String>,
    pub external_vias: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PlacementGroupPreview {
    pub id: String,
    pub positions_before_um: std::collections::BTreeMap<String, crate::model::Point>,
    pub positions_after_um: std::collections::BTreeMap<String, crate::model::Point>,
    pub boundary_before: PlacementGroupBoundary,
    pub boundary_after: PlacementGroupBoundary,
    pub detached_pads: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PlacementClientTransformPreview {
    pub group_id: String,
    pub inputs_um: std::collections::BTreeMap<String, crate::model::Point>,
    pub calculated_um: std::collections::BTreeMap<String, crate::model::Point>,
    pub rejected_members: Vec<String>,
    pub result_ids: Vec<String>,
}

pub fn client_transform_preview(
    preview: &PlacementGroupPreview,
    rejected_members: Vec<String>,
) -> PlacementClientTransformPreview {
    PlacementClientTransformPreview {
        group_id: preview.id.clone(),
        inputs_um: preview.positions_before_um.clone(),
        calculated_um: preview.positions_after_um.clone(),
        rejected_members,
        result_ids: preview.positions_after_um.keys().cloned().collect(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PlacementDatum {
    pub key: String,
    pub at_um: crate::model::Point,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PlacementBoundsPreview {
    pub moved_bounds: std::collections::BTreeMap<String, crate::model::Rect>,
    pub outside_region: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacementKeepoutException {
    pub id: String,
    pub keepout_id: String,
    pub geometry_key: String,
    pub review: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PlacementGroupRevisionDiff {
    pub group_id: String,
    pub added_members: Vec<String>,
    pub removed_members: Vec<String>,
    pub moved_frame: bool,
    pub overridden_member_offsets: Vec<String>,
}

pub fn placement_review_svg(
    pivot_um: crate::model::Point,
    bounds: crate::model::Rect,
    members_um: &std::collections::BTreeMap<String, crate::model::Point>,
    conflicts: &[String],
) -> Result<String> {
    if members_um.is_empty() || bounds.min[0] >= bounds.max[0] || bounds.min[1] >= bounds.max[1] {
        return Err("placement review diagram requires members and nonempty bounds".into());
    }
    let width = f64::from(bounds.max[0] - bounds.min[0]) / 1000.0;
    let height = f64::from(bounds.max[1] - bounds.min[1]) / 1000.0;
    let point = |at: crate::model::Point| {
        (
            f64::from(at[0] - bounds.min[0]) / 1000.0,
            height - f64::from(at[1] - bounds.min[1]) / 1000.0,
        )
    };
    let escape = |text: &str| {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('"', "&quot;")
    };
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}"><title>Placement constraint review</title><rect data-bounds="group" x="0" y="0" width="{width}" height="{height}" fill="none" stroke="#49c8e8"/>"##
    );
    let (pivot_x, pivot_y) = point(pivot_um);
    use std::fmt::Write;
    writeln!(
        svg,
        r##"<path data-pivot="true" d="M {} {} h 1 v -1" stroke="#f6b44b"/>"##,
        pivot_x - 0.5,
        pivot_y + 0.5
    )?;
    for (id, at) in members_um {
        let (x, y) = point(*at);
        writeln!(
            svg,
            r#"<circle data-member="{}" cx="{x}" cy="{y}" r="0.3"/>"#,
            escape(id)
        )?;
    }
    for conflict in conflicts {
        writeln!(
            svg,
            r#"<text data-conflict="{}">{}</text>"#,
            escape(conflict),
            escape(conflict)
        )?;
    }
    svg.push_str("</svg>\n");
    Ok(svg)
}

pub fn compare_group_revisions(
    before: &PlacementGroupManifest,
    before_frame: &PlacementGroupFrame,
    after: &PlacementGroupManifest,
    after_frame: &PlacementGroupFrame,
) -> PlacementGroupRevisionDiff {
    let added_members = after
        .components
        .difference(&before.components)
        .cloned()
        .collect();
    let removed_members = before
        .components
        .difference(&after.components)
        .cloned()
        .collect();
    let overridden_member_offsets = before_frame
        .local_positions_um
        .iter()
        .filter(|(id, old)| {
            after_frame
                .local_positions_um
                .get(*id)
                .is_some_and(|new| new != *old)
        })
        .map(|(id, _)| id.clone())
        .collect();
    PlacementGroupRevisionDiff {
        group_id: after.id.clone(),
        added_members,
        removed_members,
        moved_frame: before_frame.origin_um != after_frame.origin_um,
        overridden_member_offsets,
    }
}

pub fn keepout_geometry_key(id: &str, bounds: crate::model::Rect) -> String {
    format!(
        "{id}:{}:{}:{}:{}",
        bounds.min[0], bounds.min[1], bounds.max[0], bounds.max[1]
    )
}

pub fn validate_keepout_exception(
    exception: &PlacementKeepoutException,
    keepout_id: &str,
    current_bounds: crate::model::Rect,
) -> Result<()> {
    if exception.id.trim().is_empty() || exception.review.trim().is_empty() {
        return Err("placement keepout exceptions require an ID and review note".into());
    }
    if exception.keepout_id != keepout_id
        || exception.geometry_key != keepout_geometry_key(keepout_id, current_bounds)
    {
        return Err("placement keepout exception is stale for the current geometry".into());
    }
    Ok(())
}

pub fn preview_group_bounds(
    body_bounds: &std::collections::BTreeMap<String, crate::model::Rect>,
    delta_um: crate::model::Point,
    allowed_region: crate::model::Rect,
) -> Result<PlacementBoundsPreview> {
    if body_bounds.is_empty() {
        return Err("placement bounds preview requires at least one body".into());
    }
    let moved_bounds = body_bounds
        .iter()
        .map(|(id, bounds)| {
            let shift = |point: crate::model::Point| -> Result<crate::model::Point> {
                Ok([
                    point[0]
                        .checked_add(delta_um[0])
                        .ok_or("placement exceeds native range")?,
                    point[1]
                        .checked_add(delta_um[1])
                        .ok_or("placement exceeds native range")?,
                ])
            };
            Ok((
                id.clone(),
                crate::model::Rect {
                    min: shift(bounds.min)?,
                    max: shift(bounds.max)?,
                },
            ))
        })
        .collect::<Result<std::collections::BTreeMap<_, _>>>()?;
    let outside_region = moved_bounds
        .iter()
        .filter(|(_, bounds)| {
            bounds.min[0] < allowed_region.min[0]
                || bounds.min[1] < allowed_region.min[1]
                || bounds.max[0] > allowed_region.max[0]
                || bounds.max[1] > allowed_region.max[1]
        })
        .map(|(id, _)| id.clone())
        .collect();
    Ok(PlacementBoundsPreview {
        moved_bounds,
        outside_region,
    })
}

pub fn resolve_datum(board: &Board, key: &str) -> Result<PlacementDatum> {
    let at_um = if let Some(edge) = key.strip_prefix("edge:") {
        let bounds = board
            .outline
            .ok_or("board outline is required for an edge datum")?;
        match edge {
            "left" => [bounds.min[0], (bounds.min[1] + bounds.max[1]) / 2],
            "right" => [bounds.max[0], (bounds.min[1] + bounds.max[1]) / 2],
            "bottom" => [(bounds.min[0] + bounds.max[0]) / 2, bounds.min[1]],
            "top" => [(bounds.min[0] + bounds.max[0]) / 2, bounds.max[1]],
            _ => return Err(format!("unknown board edge datum {edge}").into()),
        }
    } else if let Some(id) = key.strip_prefix("screw:") {
        board
            .holes
            .get(id)
            .ok_or_else(|| format!("unknown screw datum {id}"))?
            .center()
    } else {
        return Err("placement datum must use edge:NAME or screw:ID".into());
    };
    Ok(PlacementDatum {
        key: key.into(),
        at_um,
    })
}

pub fn align_anchors_to_line(
    anchors_um: &std::collections::BTreeMap<String, crate::model::Point>,
    line_start_um: crate::model::Point,
    line_end_um: crate::model::Point,
) -> Result<std::collections::BTreeMap<String, crate::model::Point>> {
    let direction = [
        f64::from(line_end_um[0] - line_start_um[0]),
        f64::from(line_end_um[1] - line_start_um[1]),
    ];
    let length_squared = direction[0] * direction[0] + direction[1] * direction[1];
    if anchors_um.is_empty() || length_squared == 0.0 {
        return Err("anchor alignment requires members and a nonzero line".into());
    }
    anchors_um
        .iter()
        .map(|(id, point)| {
            let offset = [
                f64::from(point[0] - line_start_um[0]),
                f64::from(point[1] - line_start_um[1]),
            ];
            let projection = (offset[0] * direction[0] + offset[1] * direction[1]) / length_squared;
            let aligned = [
                (f64::from(line_start_um[0]) + projection * direction[0]).round() as i32,
                (f64::from(line_start_um[1]) + projection * direction[1]).round() as i32,
            ];
            Ok((id.clone(), aligned))
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorConsent {
    NotGranted,
    Approved,
}

pub fn preview_flip(
    board: &Board,
    group_id: &str,
    pivot_x_mm: f64,
    consent: MirrorConsent,
) -> Result<PlacementGroupPreview> {
    if consent != MirrorConsent::Approved {
        return Err("mirroring a placement group requires explicit consent".into());
    }
    let group = members(board, group_id)?;
    let positions_before_um = group
        .iter()
        .map(|id| (id.clone(), board.components[id].at))
        .collect();
    let boundary_before = external_connections(board, group_id)?;
    let mut candidate = board.clone();
    flip(&mut candidate, group_id, pivot_x_mm)?;
    let positions_after_um = group
        .iter()
        .map(|id| (id.clone(), candidate.components[id].at))
        .collect();
    let boundary_after = external_connections(&candidate, group_id)?;
    let detached_pads = crate::copper_lock::detached(board, &candidate)
        .into_iter()
        .map(|pad| pad.pad)
        .collect();
    Ok(PlacementGroupPreview {
        id: group_id.into(),
        positions_before_um,
        positions_after_um,
        boundary_before,
        boundary_after,
        detached_pads,
    })
}

pub fn flip_with_consent(
    board: &mut Board,
    group_id: &str,
    pivot_x_mm: f64,
    consent: MirrorConsent,
) -> Result<()> {
    if consent != MirrorConsent::Approved {
        return Err("mirroring a placement group requires explicit consent".into());
    }
    flip(board, group_id, pivot_x_mm)
}

pub fn repeated_translation_offsets(
    delta_mm: [f64; 2],
    repetitions: usize,
    grid_um: i32,
) -> Result<Vec<crate::model::Point>> {
    if repetitions == 0 || repetitions > 10_000 || grid_um <= 0 {
        return Err(
            "repeated group translations require 1 to 10000 steps and a positive grid".into(),
        );
    }
    let delta = crate::model::point(delta_mm)?;
    if delta.iter().any(|value| value.rem_euclid(grid_um) != 0) {
        return Err("group translation delta must lie on the selected placement grid".into());
    }
    (1..=repetitions)
        .map(|step| {
            let step = i32::try_from(step).map_err(|_| "translation step outside native range")?;
            Ok([
                delta[0]
                    .checked_mul(step)
                    .ok_or("translation exceeds native range")?,
                delta[1]
                    .checked_mul(step)
                    .ok_or("translation exceeds native range")?,
            ])
        })
        .collect()
}

pub fn preview_translate(
    board: &Board,
    group_id: &str,
    delta_mm: [f64; 2],
) -> Result<PlacementGroupPreview> {
    let group = members(board, group_id)?;
    let delta = crate::model::point(delta_mm)?;
    let positions_before_um = group
        .iter()
        .map(|id| (id.clone(), board.components[id].at))
        .collect();
    let boundary_before = external_connections(board, group_id)?;
    let mut candidate_board = board.clone();
    let movements = group
        .iter()
        .map(|id| {
            let component = &board.components[id];
            let position = super::measured::offset_point(component.at, delta)?;
            Ok(native_move(id, component, position))
        })
        .collect::<Result<Vec<_>>>()?;
    for movement in &movements {
        (candidate_board, _, _) = super::candidate(&candidate_board, movement)?;
        super::validate_keepout_placement(&candidate_board, &movement.id)?;
    }
    let detached_pads = crate::copper_lock::detached(board, &candidate_board)
        .into_iter()
        .map(|pad| pad.pad)
        .collect();
    let positions_after_um = group
        .iter()
        .map(|id| (id.clone(), candidate_board.components[id].at))
        .collect();
    let boundary_after = external_connections(&candidate_board, group_id)?;
    Ok(PlacementGroupPreview {
        id: group_id.into(),
        positions_before_um,
        positions_after_um,
        boundary_before,
        boundary_after,
        detached_pads,
    })
}

pub(super) fn preview_selected(
    board: &Board,
    id: &str,
    members: &BTreeSet<String>,
    delta_mm: [f64; 2],
) -> Result<(PlacementGroupPreview, super::CourtyardChecks)> {
    let delta = crate::model::point(delta_mm)?;
    let mut candidate = board.clone();
    for member in members {
        let component = &board.components[member];
        let target = super::measured::offset_point(component.at, delta)?;
        let movement = native_move(member, component, target);
        (candidate, _, _) = super::candidate(&candidate, &movement)?;
    }
    let geometry = super::courtyards(&candidate);
    for member in members {
        super::validate_placement_findings(&geometry.issues, member)?;
    }
    let positions = |board: &Board| {
        members
            .iter()
            .map(|id| (id.clone(), board.components[id].at))
            .collect()
    };
    let preview = PlacementGroupPreview {
        id: id.into(),
        positions_before_um: positions(board),
        positions_after_um: positions(&candidate),
        boundary_before: selection_boundary(board, id, members),
        boundary_after: selection_boundary(&candidate, id, members),
        detached_pads: crate::copper_lock::detached(board, &candidate)
            .into_iter()
            .map(|pad| pad.pad)
            .collect(),
    };
    Ok((preview, geometry.checks))
}

pub fn external_connections(board: &Board, group_id: &str) -> Result<PlacementGroupBoundary> {
    Ok(selection_boundary(
        board,
        group_id,
        members(board, group_id)?,
    ))
}

fn selection_boundary(
    board: &Board,
    group_id: &str,
    components: &BTreeSet<String>,
) -> PlacementGroupBoundary {
    let items = crate::geometry::items(board);
    let connectivity = crate::geometry::Connectivity::new(&items);
    let pad_indices = items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            !item.id.starts_with("track/")
                && !item.id.starts_with("via/")
                && item
                    .id
                    .split_once('.')
                    .is_some_and(|(component, _)| components.contains(component))
        })
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    let roots = pad_indices
        .iter()
        .map(|index| connectivity.root(*index))
        .collect::<BTreeSet<_>>();
    let pads = pad_indices
        .iter()
        .map(|index| items[*index].id.clone())
        .collect();
    let mut external_tracks = Vec::new();
    let mut external_vias = Vec::new();
    for (index, item) in items.iter().enumerate() {
        if !roots.contains(&connectivity.root(index)) {
            continue;
        }
        if item.id.starts_with("track/") {
            external_tracks.push(item.id.clone());
        } else if item.id.starts_with("via/") {
            external_vias.push(item.id.clone());
        }
    }
    PlacementGroupBoundary {
        group_id: group_id.into(),
        pads,
        external_tracks,
        external_vias,
    }
}

pub fn transform_group_track(
    track: &crate::model::Track,
    before: &crate::model::Component,
    after: &crate::model::Component,
    attached_endpoints: [bool; 2],
) -> Result<GroupTrackTransform> {
    let old = crate::model::ComponentTransform::from_component(before);
    let new = crate::model::ComponentTransform::from_component(after);
    let mut transformed = track.clone();
    let mut external_endpoints = Vec::new();
    for (index, point) in [&mut transformed.a, &mut transformed.b]
        .into_iter()
        .enumerate()
    {
        if attached_endpoints[index] {
            *point = new.checked_point(old.local_point(*point)?)?;
        } else {
            external_endpoints.push(index);
        }
    }
    if let Some(arc) = &mut transformed.arc {
        if attached_endpoints != [true, true] {
            return Err(
                "arc track with an external endpoint requires manual review before group motion"
                    .into(),
            );
        }
        arc.mid = new.checked_point(old.local_point(arc.mid)?)?;
    }
    Ok(GroupTrackTransform {
        track: transformed,
        external_endpoints,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PlacementGroupManifest {
    pub id: String,
    pub components: BTreeSet<String>,
    pub moving_copper: BTreeSet<String>,
    pub fixed_copper: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PlacementGroupFrame {
    pub origin_um: crate::model::Point,
    pub local_positions_um: std::collections::BTreeMap<String, crate::model::Point>,
}

pub fn coordinate_frame(
    members: &std::collections::BTreeMap<String, crate::model::Point>,
) -> Result<PlacementGroupFrame> {
    if !(2..=128).contains(&members.len()) {
        return Err("placement group frames require 2 to 128 members".into());
    }
    let origin_um = *members.values().next().expect("validated nonempty group");
    let local_positions_um = members
        .iter()
        .map(|(id, point)| {
            (
                id.clone(),
                [point[0] - origin_um[0], point[1] - origin_um[1]],
            )
        })
        .collect();
    Ok(PlacementGroupFrame {
        origin_um,
        local_positions_um,
    })
}

pub fn validate_group_locks(
    locked_components: &BTreeSet<String>,
    selected_members: &BTreeSet<String>,
) -> Result<()> {
    if let Some(locked) = selected_members.intersection(locked_components).next() {
        return Err(
            format!("placement group contains individually locked component {locked}").into(),
        );
    }
    Ok(())
}

pub fn copper_membership(
    moving_copper: BTreeSet<String>,
    fixed_copper: BTreeSet<String>,
) -> Result<(BTreeSet<String>, BTreeSet<String>)> {
    if moving_copper.iter().any(|item| item.trim().is_empty())
        || fixed_copper.iter().any(|item| item.trim().is_empty())
        || moving_copper.intersection(&fixed_copper).next().is_some()
    {
        return Err("placement group copper must be named once as moving or fixed".into());
    }
    Ok((moving_copper, fixed_copper))
}

pub fn manifest(
    board: &Board,
    group_id: &str,
    moving_copper: BTreeSet<String>,
    fixed_copper: BTreeSet<String>,
) -> Result<PlacementGroupManifest> {
    let (moving_copper, fixed_copper) = copper_membership(moving_copper, fixed_copper)?;
    let components = members(board, group_id)?.clone();
    for object in moving_copper.iter().chain(&fixed_copper) {
        let exists = object
            .strip_prefix("track/")
            .is_some_and(|id| board.tracks.contains_key(id))
            || object
                .strip_prefix("via/")
                .is_some_and(|id| board.vias.contains_key(id));
        if !exists {
            return Err(format!("unknown placement group copper object {object}").into());
        }
    }
    Ok(PlacementGroupManifest {
        id: group_id.into(),
        components,
        moving_copper,
        fixed_copper,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_copper_has_one_explicit_motion_policy() {
        let moving = ["track/inside".into()].into_iter().collect();
        let fixed = ["via/anchor".into()].into_iter().collect();
        let (moving, fixed) = copper_membership(moving, fixed).unwrap();
        assert!(moving.contains("track/inside"));
        assert!(fixed.contains("via/anchor"));
        let overlap: BTreeSet<String> = ["track/shared".into()].into_iter().collect();
        assert!(copper_membership(overlap.clone(), overlap).is_err());
    }

    #[test]
    fn coordinate_frame_is_stable_and_keeps_world_positions_reconstructible() {
        let members = [("A".into(), [1200, 800]), ("B".into(), [5200, 9800])]
            .into_iter()
            .collect();
        let frame = coordinate_frame(&members).unwrap();
        assert_eq!(frame.origin_um, [1200, 800]);
        assert_eq!(frame.local_positions_um["B"], [4000, 9000]);
        for (id, local) in &frame.local_positions_um {
            assert_eq!(
                [frame.origin_um[0] + local[0], frame.origin_um[1] + local[1]],
                members[id]
            );
        }
    }

    #[test]
    fn group_transform_rejects_locked_component_members_before_mutation() {
        let selected: BTreeSet<String> = ["U1".into(), "U2".into()].into_iter().collect();
        let locked: BTreeSet<String> = ["U2".into()].into_iter().collect();
        assert!(
            validate_group_locks(&locked, &selected)
                .unwrap_err()
                .to_string()
                .contains("U2")
        );
        assert!(validate_group_locks(&BTreeSet::new(), &selected).is_ok());
    }

    #[test]
    fn repeated_translation_offsets_stay_on_the_requested_grid() {
        assert_eq!(
            repeated_translation_offsets([1.0, -0.5], 3, 250).unwrap(),
            [[1000, -500], [2000, -1000], [3000, -1500]]
        );
        assert!(repeated_translation_offsets([0.3, 0.0], 2, 250).is_err());
    }

    #[test]
    fn edge_and_screw_center_datums_keep_distinct_keys_and_positions() {
        let mut board = Board {
            outline: Some(crate::model::Rect {
                min: [0, 0],
                max: [20000, 10000],
            }),
            ..Board::default()
        };
        board.holes.insert(
            "H1".into(),
            crate::model::MechanicalHole {
                at: [3000, 4000],
                diameter: 1000,
                drill_offset: Some([500, 0]),
                slot: None,
            },
        );
        let edge = resolve_datum(&board, "edge:left").unwrap();
        let screw = resolve_datum(&board, "screw:H1").unwrap();
        assert_eq!(edge.key, "edge:left");
        assert_eq!(edge.at_um, [0, 5000]);
        assert_eq!(screw.key, "screw:H1");
        assert_eq!(screw.at_um, [3500, 4000]);
    }

    #[test]
    fn arbitrary_line_alignment_projects_three_anchors_without_mutating_input() {
        let anchors = [
            ("A".into(), [0, 100]),
            ("B".into(), [1000, 0]),
            ("C".into(), [2000, -100]),
        ]
        .into_iter()
        .collect::<std::collections::BTreeMap<_, _>>();
        let aligned = align_anchors_to_line(&anchors, [0, 0], [2000, 2000]).unwrap();
        assert_eq!(aligned["A"], [50, 50]);
        assert_eq!(aligned["B"], [500, 500]);
        assert_eq!(aligned["C"], [950, 950]);
        assert_eq!(anchors["A"], [0, 100]);
    }

    #[test]
    fn repeated_pattern_mapping_is_stable_and_does_not_reuse_references() {
        let references: BTreeSet<String> = ["J1".into(), "R4".into()].into_iter().collect();
        let existing: BTreeSet<String> = ["J1-2".into()].into_iter().collect();
        assert!(repeat_identifier_mapping(&references, 2, &existing).is_err());
        let mapping = repeat_identifier_mapping(&references, 3, &existing).unwrap();
        assert_eq!(mapping["J1"], "J1-3");
        assert_eq!(mapping["R4"], "R4-3");
    }

    #[test]
    fn placement_bounds_preview_distinguishes_outside_and_inside_bodies() {
        let bodies = [(
            "U1".into(),
            crate::model::Rect {
                min: [100, 100],
                max: [900, 900],
            },
        )]
        .into_iter()
        .collect();
        let allowed = crate::model::Rect {
            min: [0, 0],
            max: [1000, 1000],
        };
        assert!(
            preview_group_bounds(&bodies, [50, 0], allowed)
                .unwrap()
                .outside_region
                .is_empty()
        );
        assert_eq!(
            preview_group_bounds(&bodies, [200, 0], allowed)
                .unwrap()
                .outside_region,
            ["U1"]
        );
    }

    #[test]
    fn keepout_exception_expires_when_its_geometry_changes() {
        let bounds = crate::model::Rect {
            min: [100, 200],
            max: [500, 700],
        };
        let exception = PlacementKeepoutException {
            id: "review-1".into(),
            keepout_id: "connector-zone".into(),
            geometry_key: keepout_geometry_key("connector-zone", bounds),
            review: "approved overlap".into(),
        };
        validate_keepout_exception(&exception, "connector-zone", bounds).unwrap();
        assert!(
            validate_keepout_exception(
                &exception,
                "connector-zone",
                crate::model::Rect {
                    max: [501, 700],
                    ..bounds
                }
            )
            .is_err()
        );
    }

    #[test]
    fn group_revision_diff_reports_frame_membership_and_offset_changes() {
        let manifest = |names: &[&str]| PlacementGroupManifest {
            id: "power".into(),
            components: names.iter().map(|name| (*name).into()).collect(),
            moving_copper: BTreeSet::new(),
            fixed_copper: BTreeSet::new(),
        };
        let frame = |origin, positions: &[(&str, crate::model::Point)]| PlacementGroupFrame {
            origin_um: origin,
            local_positions_um: positions
                .iter()
                .map(|(id, point)| ((*id).into(), *point))
                .collect(),
        };
        let diff = compare_group_revisions(
            &manifest(&["U1", "U2"]),
            &frame([0, 0], &[("U1", [0, 0]), ("U2", [100, 0])]),
            &manifest(&["U1", "U3"]),
            &frame([50, 0], &[("U1", [0, 0]), ("U3", [150, 0])]),
        );
        assert!(diff.moved_frame);
        assert_eq!(diff.added_members, ["U3"]);
        assert_eq!(diff.removed_members, ["U2"]);
    }

    #[test]
    fn placement_review_diagram_marks_pivot_bounds_members_and_conflicts() {
        let members = [("U1".into(), [1000, 1000])].into_iter().collect();
        let svg = placement_review_svg(
            [500, 500],
            crate::model::Rect {
                min: [0, 0],
                max: [5000, 4000],
            },
            &members,
            &["keepout:edge".into()],
        )
        .unwrap();
        assert!(svg.contains("data-pivot=\"true\""));
        assert!(svg.contains("data-member=\"U1\""));
        assert!(svg.contains("data-conflict=\"keepout:edge\""));
        assert!(svg.contains("data-bounds=\"group\""));
    }

    #[test]
    fn native_client_transform_preview_keeps_inputs_rejections_and_result_ids() {
        let before: std::collections::BTreeMap<String, crate::model::Point> =
            [("U1".into(), [100, 200])].into_iter().collect();
        let preview = PlacementGroupPreview {
            id: "power".into(),
            positions_before_um: before.clone(),
            positions_after_um: [("U1".into(), [1100, 200])].into_iter().collect(),
            boundary_before: PlacementGroupBoundary {
                group_id: "power".into(),
                pads: vec![],
                external_tracks: vec![],
                external_vias: vec![],
            },
            boundary_after: PlacementGroupBoundary {
                group_id: "power".into(),
                pads: vec![],
                external_tracks: vec![],
                external_vias: vec![],
            },
            detached_pads: vec![],
        };
        let report = client_transform_preview(&preview, vec!["U2".into()]);
        assert_eq!(report.inputs_um, before);
        assert_eq!(report.calculated_um["U1"], [1100, 200]);
        assert_eq!(report.rejected_members, ["U2"]);
        assert_eq!(report.result_ids, ["U1"]);
    }
}

pub(crate) fn set(board: &mut Board, name: String, members: BTreeSet<String>) -> Result<()> {
    id(&name)?;
    let mut candidate = board.clone();
    if members.is_empty() {
        candidate.placement_groups.remove(&name);
    } else {
        candidate.placement_groups.insert(name, members);
    }
    validate(&candidate)?;
    *board = candidate;
    Ok(())
}

pub(crate) fn validate(board: &Board) -> Result<()> {
    let mut owned = BTreeSet::new();
    for (name, members) in &board.placement_groups {
        id(name)?;
        if !(2..=128).contains(&members.len()) {
            return Err("placement groups require 2 to 128 placed components".into());
        }
        for component in members {
            if !board.components.contains_key(component) {
                return Err(format!("unknown placed component {component} in group {name}").into());
            }
            if !owned.insert(component) {
                return Err(format!(
                    "component {component} is already assigned to a placement group"
                )
                .into());
            }
        }
    }
    Ok(())
}

pub(super) fn members<'a>(board: &'a Board, id: &str) -> Result<&'a BTreeSet<String>> {
    board
        .placement_groups
        .get(id)
        .ok_or_else(|| format!("unknown placement group {id}").into())
}

pub(super) fn native_move(
    id: &str,
    component: &crate::model::Component,
    at: crate::model::Point,
) -> super::Move {
    super::Move {
        id: id.into(),
        at: super::measured::PointInput::Millimeters(at.map(|value| f64::from(value) / 1000.0)),
        preserve_routing: false,
        datum: None,
        rotation: super::measured::RotationInput::Legacy(
            f64::from(component.pose_rotation_mdeg()) / 1000.0,
        ),
        side: component.side,
    }
}

pub(super) fn apply_moves(board: &mut Board, movements: &[super::Move]) -> Result<()> {
    let selected = movements
        .iter()
        .map(|movement| movement.id.clone())
        .collect();
    validate_group_locks(&board.locked_components, &selected)?;
    let mut revised = board.clone();
    for movement in movements {
        (revised, _, _) = super::candidate(&revised, movement)?;
    }
    let detached = crate::copper_lock::detached(board, &revised);
    if !detached.is_empty() {
        return Err(super::LockedMove(detached).into());
    }
    for movement in movements {
        super::validate_keepout_placement(&revised, &movement.id)?;
    }
    *board = revised;
    Ok(())
}

pub(crate) fn translate(board: &mut Board, id: &str, delta: [f64; 2]) -> Result<()> {
    let delta = crate::model::point(delta)?;
    let movements: Vec<_> = members(board, id)?
        .iter()
        .map(|reference| {
            let component = &board.components[reference];
            native_move(
                reference,
                component,
                std::array::from_fn(|i| component.at[i] + delta[i]),
            )
        })
        .collect();
    apply_moves(board, &movements)
}

pub(crate) fn rotate(board: &mut Board, id: &str, pivot: [f64; 2], rotation: f64) -> Result<()> {
    let center = crate::model::point(pivot)?;
    let angle = crate::pad_geometry::orientation(rotation)?;
    let transform =
        crate::model::ComponentTransform::from_mdeg(center, angle, crate::model::Side::Top);
    let motions = members(board, id)?
        .iter()
        .map(|reference| {
            let component = &board.components[reference];
            let vector = std::array::from_fn(|i| component.at[i] - center[i]);
            let at = transform.checked_point(vector)?;
            let mut move_to = native_move(reference, component, at);
            move_to.rotation = super::measured::RotationInput::Legacy(
                f64::from((component.pose_rotation_mdeg() + angle).rem_euclid(360_000)) / 1000.0,
            );
            Ok(move_to)
        })
        .collect::<Result<Vec<_>>>()?;
    apply_moves(board, &motions)
}

pub(crate) fn flip(board: &mut Board, id: &str, pivot_x_mm: f64) -> Result<()> {
    let x = crate::model::um(pivot_x_mm)?;
    let moves: Vec<_> = members(board, id)?
        .iter()
        .map(|reference| {
            let component = &board.components[reference];
            let mut movement = native_move(
                reference,
                component,
                [2 * x - component.at[0], component.at[1]],
            );
            movement.rotation = super::measured::RotationInput::Legacy(
                f64::from((-component.pose_rotation_mdeg()).rem_euclid(360_000)) / 1000.0,
            );
            movement.side = component.side.other();
            movement
        })
        .collect();
    apply_moves(board, &moves)
}

#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    fn axis(self) -> usize {
        usize::from(matches!(self, Self::Top | Self::Bottom))
    }

    fn coordinate(self, bounds: crate::model::Rect) -> i32 {
        if matches!(self, Self::Left | Self::Top) {
            bounds.min[self.axis()]
        } else {
            bounds.max[self.axis()]
        }
    }
}

pub(crate) fn align(
    board: &mut Board,
    members: &BTreeSet<String>,
    anchor: &str,
    edge: Edge,
) -> Result<()> {
    if !members.contains(anchor) || !(2..=128).contains(&members.len()) {
        return Err("courtyard alignment requires a listed anchor and 2 to 128 members".into());
    }
    let courtyards = super::courtyards(board);
    let bounds = |name: &str| {
        courtyards
            .bounds
            .get(name)
            .copied()
            .ok_or_else(|| format!("missing placed courtyard for {name}"))
    };
    let at = edge.coordinate(bounds(anchor)?);
    let movements = members
        .iter()
        .filter(|name| name.as_str() != anchor)
        .map(|name| {
            let delta = at - edge.coordinate(bounds(name)?);
            let component = &board.components[name];
            let mut point = component.at;
            point[edge.axis()] += delta;
            Ok(native_move(name, component, point))
        })
        .collect::<Result<Vec<_>>>()?;
    apply_moves(board, &movements)
}

#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
}

pub(crate) fn distribute(board: &mut Board, members: &BTreeSet<String>, axis: Axis) -> Result<()> {
    if !(3..=128).contains(&members.len()) {
        return Err("courtyard distribution requires 3 to 128 members".into());
    }
    let axis = usize::from(matches!(axis, Axis::Y));
    let courtyards = super::courtyards(board);
    let mut bounds = members
        .iter()
        .map(|name| {
            courtyards
                .bounds
                .get(name.as_str())
                .copied()
                .map(|bounds| (name, bounds))
                .ok_or_else(|| format!("missing placed courtyard for {name}"))
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    bounds.sort_by_key(|(name, bounds)| (bounds.min[axis], name.as_str()));
    let (_, first) = bounds[0];
    let (_, last) = bounds[bounds.len() - 1];
    let sizes: i32 = bounds[1..bounds.len() - 1]
        .iter()
        .map(|(_, rect)| rect.max[axis] - rect.min[axis])
        .sum();
    let free = last.min[axis] - first.max[axis] - sizes;
    if free < 0 {
        return Err("fixed courtyard anchors leave insufficient space for nonnegative gaps".into());
    }
    let gaps = (bounds.len() - 1) as i32;
    let mut occupied = 0;
    let motions: Vec<_> = bounds[1..bounds.len() - 1]
        .iter()
        .enumerate()
        .map(|(index, (name, bounds))| {
            let position =
                first.max[axis] + occupied + ((index as i32 + 1) * free + gaps / 2) / gaps;
            occupied += bounds.max[axis] - bounds.min[axis];
            let component = &board.components[*name];
            let mut at = component.at;
            at[axis] += position - bounds.min[axis];
            native_move(name, component, at)
        })
        .collect();
    apply_moves(board, &motions)
}

pub fn distribute_fixed_spacing(
    board: &mut Board,
    group_id: &str,
    axis: Axis,
    spacing_um: i32,
) -> Result<()> {
    if spacing_um <= 0 {
        return Err("fixed placement spacing must be positive".into());
    }
    let axis = usize::from(matches!(axis, Axis::Y));
    let mut ordered = members(board, group_id)?
        .iter()
        .map(|id| (id, board.components[id].at[axis]))
        .collect::<Vec<_>>();
    ordered.sort_by_key(|(id, coordinate)| (*coordinate, id.as_str()));
    let Some((_, first)) = ordered.first() else {
        return Err("fixed spacing requires a placement group".into());
    };
    let mut motions = Vec::new();
    for (index, (id, current)) in ordered.iter().enumerate().skip(1) {
        let index = i32::try_from(index).map_err(|_| "placement group is too large")?;
        let offset = index
            .checked_mul(spacing_um)
            .ok_or("fixed spacing exceeds native range")?;
        let target = first
            .checked_add(offset)
            .ok_or("fixed spacing exceeds native range")?;
        let component = &board.components[*id];
        let mut at = component.at;
        at[axis] = target;
        if target != *current {
            motions.push(native_move(id, component, at));
        }
    }
    apply_moves(board, &motions)
}

pub fn repeat_identifier_mapping(
    references: &BTreeSet<String>,
    copy_index: usize,
    existing: &BTreeSet<String>,
) -> Result<std::collections::BTreeMap<String, String>> {
    if references.is_empty() || !(2..=10_000).contains(&copy_index) {
        return Err("pattern copies require references and an index from 2 to 10000".into());
    }
    let mut generated = BTreeSet::new();
    let mut mapping = std::collections::BTreeMap::new();
    for reference in references {
        let target = format!("{reference}-{copy_index}");
        id(&target)?;
        if existing.contains(&target) || !generated.insert(target.clone()) {
            return Err(format!("repeated pattern reference {target} already exists").into());
        }
        mapping.insert(reference.clone(), target);
    }
    Ok(mapping)
}

pub(crate) fn seed_template(
    board: &mut Board,
    source: &str,
    target: &str,
    delta: [f64; 2],
) -> Result<()> {
    if source == target {
        return Err("source and target sheet instances must differ".into());
    }
    let delta = crate::model::point(delta)?;
    let source_prefix = format!("{source}/");
    let target_prefix = format!("{target}/");
    let symbols = board.schematic.expanded_template_symbols()?;
    let mut destination = std::collections::BTreeMap::new();
    for symbol in &symbols {
        if symbol.path == target || symbol.path.starts_with(&target_prefix) {
            let relative = &symbol.path[target.len()..];
            destination.insert((relative, symbol.local_ref.as_str()), symbol);
        }
    }
    let mut draft = board.clone();
    let mut moves = Vec::new();
    let mut matched = 0;
    for symbol in symbols
        .iter()
        .filter(|symbol| symbol.path == source || symbol.path.starts_with(&source_prefix))
    {
        let relative = &symbol.path[source.len()..];
        let peer = destination
            .get(&(relative, symbol.local_ref.as_str()))
            .ok_or("target template has no matching local symbol")?;
        if (symbol.part.as_str(), symbol.library_revision)
            != (peer.part.as_str(), peer.library_revision)
        {
            return Err("source and target template symbols use different part revisions".into());
        }
        let reference = board
            .schematic
            .template_reference(&symbol.path, &symbol.local_ref)
            .ok_or("source template is not projected")?;
        let target = board
            .schematic
            .template_reference(&peer.path, &peer.local_ref)
            .ok_or("target template is not projected")?;
        let component = board
            .components
            .get(reference)
            .ok_or("place every source template component before seeding")?;
        let point = std::array::from_fn(|i| component.at[i] + delta[i]);
        let movement = native_move(target, component, point);
        if draft.unplaced.contains_key(target) {
            crate::model::edit(
                &mut draft,
                crate::model::Edit::PlaceComponent {
                    id: movement.id,
                    at: movement.at.millimeters()?,
                    rotation: f64::from(movement.rotation.canonical()?) / 1000.0,
                    side: movement.side,
                },
                crate::parts::get,
            )?;
        } else {
            moves.push(movement);
        }
        matched += 1;
    }
    if matched == 0 || matched != destination.len() {
        return Err("template instances do not have matching local symbol inventories".into());
    }
    apply_moves(&mut draft, &moves)?;
    *board = draft;
    Ok(())
}
