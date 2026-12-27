use super::{groups, measured};
use crate::model::{Board, Result};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Axis {
    X,
    Y,
}

impl Axis {
    fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(transparent)]
pub(crate) struct MeasuredLayoutAction(Action);

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    SnapPosition {
        footprint: String,
        requested: measured::PointInput,
        grid: measured::Length,
    },
    AlignCenters {
        footprints: Vec<String>,
        axis: Axis,
        coordinate: measured::Length,
    },
    AlignPads {
        anchor: String,
        target: String,
        axis: Axis,
        tolerance: measured::Length,
    },
}

impl MeasuredLayoutAction {
    pub(crate) fn preview(self, board: &Board, revision: u64) -> Result<Value> {
        match self.0 {
            Action::SnapPosition {
                footprint,
                requested,
                grid,
            } => {
                let before = requested.canonical()?;
                let step = grid.size()?;
                let snapped = [
                    snap_coordinate(before[0], step)?,
                    snap_coordinate(before[1], step)?,
                ];
                let part = board
                    .components
                    .get(&footprint)
                    .ok_or("grid snap requires a placed footprint")?;
                let movement = groups::native_move(&footprint, part, snapped);
                let (candidate, _, detached) = super::candidate(board, &movement)?;
                let delta = std::array::from_fn::<_, 2, _>(|axis| snapped[axis] - before[axis]);
                let max_error_mm = f64::from(delta[0].abs().max(delta[1].abs())) / 1000.0;
                Ok(
                    json!({"revision":revision,"footprint":footprint,"grid_um":step,
                    "quantization_delta_um":delta,"maximum_quantization_error_mm":max_error_mm,
                    "requested_um":before,"snapped_um":candidate.components[&footprint].at,
                    "moves":super::moves(board,&candidate),"lock_conflicts":detached}),
                )
            }
            Action::AlignCenters {
                footprints,
                axis,
                coordinate,
            } => {
                let axis = axis.index();
                let coordinate = coordinate.coordinate()?;
                let requested: std::collections::BTreeSet<_> = footprints.iter().collect();
                if requested.len() != footprints.len() || !(2..=128).contains(&requested.len()) {
                    return Err("axis alignment requires two to 128 distinct footprints".into());
                }
                let before = super::courtyards(board);
                let mut movements = Vec::new();
                let center = |bounds: &crate::model::Rect| {
                    (bounds.min[axis] + bounds.max[axis]).div_euclid(2)
                };
                for id in &requested {
                    let bounds = before
                        .bounds
                        .get(id.as_str())
                        .ok_or_else(|| format!("missing courtyard for {id}"))?;
                    let footprint = &board.components[id.as_str()];
                    let mut delta = [0, 0];
                    delta[axis] = coordinate - center(bounds);
                    let updated = measured::offset_point(footprint.at, delta)?;
                    movements.push(groups::native_move(id, footprint, updated));
                }
                let mut candidate = board.clone();
                groups::apply_moves(&mut candidate, &movements)?;
                let placed = super::courtyards(&candidate);
                let centers: std::collections::BTreeMap<_, _> = requested
                    .iter()
                    .map(|id| (*id, center(&placed.bounds[id.as_str()])))
                    .collect();
                let residual = centers
                    .values()
                    .map(|value| value.abs_diff(coordinate))
                    .max()
                    .unwrap_or(0);
                Ok(
                    json!({"revision":revision,"coordinate_um":coordinate,"centers_um":centers,
                    "maximum_residual_um":residual,"moves":super::moves(board,&candidate)}),
                )
            }
            Action::AlignPads {
                anchor,
                target,
                axis,
                tolerance,
            } => {
                let reference = anchor
                    .split_once('.')
                    .ok_or("anchor requires COMPONENT.PAD")?
                    .0;
                let id = target
                    .split_once('.')
                    .ok_or("target requires COMPONENT.PAD")?
                    .0;
                if reference == id {
                    return Err("pad alignment requires two different footprints".into());
                }
                let axis = axis.index();
                let fixed = super::pad_center(board.pad(&anchor)?);
                let before = super::pad_center(board.pad(&target)?);
                let footprint = &board.components[id];
                let mut delta = [0, 0];
                delta[axis] = fixed[axis] - before[axis];
                let new_origin = measured::offset_point(footprint.at, delta)?;
                let (candidate, _, detached) =
                    super::candidate(board, &groups::native_move(id, footprint, new_origin))?;
                let after = super::pad_center(candidate.pad(&target)?);
                let residual = after[axis].abs_diff(fixed[axis]);
                let tolerance = tolerance.size()?.unsigned_abs();
                Ok(json!({"revision":revision,"anchor":anchor,"target":target,
                    "anchor_um":super::pad_center(candidate.pad(&anchor)?),
                    "target_before_um":before,"target_after_um":after,"residual_um":residual,
                    "tolerance_um":tolerance,"passed":residual <= tolerance && detached.is_empty(),
                    "moves":super::moves(board,&candidate),"lock_conflicts":detached}))
            }
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpaceFootprints {
    #[serde(default)]
    locked_reference: bool,
    reference: String,
    target: String,
    axis: Axis,
    gap: measured::Length,
    tolerance: measured::Length,
}

impl SpaceFootprints {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        if self.locked_reference && !board.locked_components.contains(&self.reference) {
            return Err(format!("spacing reference {} must be locked", self.reference).into());
        }
        if self.reference == self.target {
            return Err("spacing needs different reference and target footprints".into());
        }
        let axis = self.axis.index();
        let gap = self.gap.size()?;
        let tolerance = self.tolerance.size()?.unsigned_abs();
        let before = super::courtyards(board);
        let reference = before
            .bounds
            .get(self.reference.as_str())
            .ok_or("missing reference courtyard")?;
        let target = before
            .bounds
            .get(self.target.as_str())
            .ok_or("missing target courtyard")?;
        let mut delta = [0, 0];
        delta[axis] = reference.max[axis] + gap - target.min[axis];
        let component = &board.components[&self.target];
        let origin = measured::offset_point(component.at, delta)?;
        let movement = groups::native_move(&self.target, component, origin);
        let mut candidate = board.clone();
        groups::apply_moves(&mut candidate, &[movement])?;
        let after = super::courtyards(&candidate);
        let actual = after.bounds[self.target.as_str()].min[axis]
            - after.bounds[self.reference.as_str()].max[axis];
        if actual.abs_diff(gap) > tolerance {
            return Err(format!(
                "footprint {} gap {} um differs from requested {} um",
                self.target, actual, gap
            )
            .into());
        }
        *board = candidate;
        Ok(())
    }
}

fn snap_coordinate(coordinate: i32, step: i32) -> Result<i32> {
    // Round to the nearest grid line, with exact ties away from zero.
    let coordinate = i64::from(coordinate);
    let step = i64::from(step);
    let snapped = coordinate.signum() * ((2 * coordinate.abs() + step) / (2 * step)) * step;
    let limit = i64::from(crate::model::LIMIT);
    if snapped.abs() > limit {
        return Err("grid snap moves coordinate outside the native board range".into());
    }
    Ok(snapped as i32)
}
