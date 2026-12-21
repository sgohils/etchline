use crate::model::{Board, Point, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    group: String,
    step_mm: f64,
    radius_steps: i32,
}

#[derive(Debug, Serialize)]
struct Trial {
    delta_um: Point,
    wirelength_um: u64,
    displacement_um: i32,
}

pub(crate) fn preview(board: &Board, revision: u64, options: &Options) -> Result<Value> {
    let members = super::groups::members(board, &options.group)?;
    let outline = board.outline.ok_or("placement trials require an outline")?;
    let step = crate::model::size(options.step_mm)?;
    let radius = options.radius_steps;
    if !(1..=4).contains(&radius) {
        return Err("placement trial radius must be between one and four steps".into());
    }
    let mut candidates = Vec::new();
    for y in -radius..=radius {
        for x in -radius..=radius {
            let delta = [x * step, y * step];
            if members.iter().any(|id| {
                let at = board.components[id].at;
                (0..2).any(|i| !(outline.min[i]..=outline.max[i]).contains(&(at[i] + delta[i])))
            }) {
                continue;
            }
            let mut moved = board.clone();
            if super::groups::translate(
                &mut moved,
                &options.group,
                delta.map(|v| f64::from(v) / 1000.0),
            )
            .is_err()
            {
                continue;
            }
            if super::courtyards(&moved).issues.iter().any(|issue| {
                issue.items.iter().any(|id| members.contains(id))
                    && matches!(
                        issue.code,
                        "courtyard_board_edge" | "courtyard_cutout" | "courtyard_overlap"
                    )
            }) {
                continue;
            }
            let nets = crate::ratsnest::Ratsnest::new(&moved);
            let wirelength = nets
                .nets()
                .values()
                .map(|net| net.estimated_placement_um)
                .sum::<u64>();
            candidates.push(Trial {
                delta_um: delta,
                wirelength_um: wirelength,
                displacement_um: delta[0].abs() + delta[1].abs(),
            });
        }
    }
    candidates.sort_by_key(|trial| (trial.wirelength_um, trial.displacement_um, trial.delta_um));
    let records: Vec<_> = candidates.into_iter().take(16).collect();
    Ok(
        json!({"revision":revision,"group":options.group,"candidate_limit":(2*radius+1).pow(2),"trials":records}),
    )
}
