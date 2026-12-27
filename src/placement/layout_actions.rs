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
    reference: String,
    target: String,
    axis: Axis,
    gap: measured::Length,
    tolerance: measured::Length,
}

impl SpaceFootprints {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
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
