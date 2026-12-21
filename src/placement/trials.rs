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
    congestion: Congestion,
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
            let nets = nets.nets();
            let wirelength = nets
                .values()
                .map(|net| net.estimated_placement_um)
                .sum::<u64>();
            candidates.push(Trial {
                delta_um: delta,
                wirelength_um: wirelength,
                congestion: estimate_congestion(&nets),
                displacement_um: delta[0].abs() + delta[1].abs(),
            });
        }
    }
    candidates.sort_by_key(|trial| {
        (
            trial.wirelength_um,
            trial.congestion.score,
            trial.displacement_um,
            trial.delta_um,
        )
    });
    let frontier: Vec<_> = (0..candidates.len())
        .filter(|&index| {
            !candidates
                .iter()
                .enumerate()
                .any(|(other, trial)| other != index && dominates(trial, &candidates[index]))
        })
        .collect();
    let records = frontier
        .iter()
        .take(16)
        .map(|&index| {
            let trial = &candidates[index];
            let mut result = serde_json::to_value(trial)?;
            result["plan_id"] = json!(plan_id(board, revision, options, trial.delta_um)?);
            Ok(result)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(
        json!({"revision":revision,"group":options.group,"candidate_limit":(2*radius+1).pow(2),
        "frontier_count":frontier.len(),"trials":records}),
    )
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Selection {
    source_revision: u64,
    options: Options,
    delta_um: Point,
    plan_id: String,
}

fn plan_id(board: &Board, revision: u64, options: &Options, delta: Point) -> Result<String> {
    use sha2::{Digest, Sha256};
    let identity = serde_json::to_vec(&(revision, board, options, delta))?;
    Ok(format!("{:x}", Sha256::digest(identity)))
}

impl Selection {
    pub(crate) fn apply(self, board: &mut Board, revision: u64) -> Result<()> {
        if self.source_revision != revision
            || plan_id(board, revision, &self.options, self.delta_um)? != self.plan_id
        {
            return Err("placement trial has a different source revision or board state".into());
        }
        let report = preview(board, revision, &self.options)?;
        let accepted = report["trials"]
            .as_array()
            .is_some_and(|trials| trials.iter().any(|trial| trial["plan_id"] == self.plan_id));
        if !accepted {
            return Err("placement trial is not one of the current accepted alternatives".into());
        }
        super::groups::translate(
            board,
            &self.options.group,
            self.delta_um.map(|axis| f64::from(axis) / 1000.0),
        )
    }
}

fn dominates(a: &Trial, b: &Trial) -> bool {
    a.wirelength_um <= b.wirelength_um
        && a.congestion.score <= b.congestion.score
        && a.displacement_um <= b.displacement_um
        && (a.wirelength_um < b.wirelength_um
            || a.congestion.score < b.congestion.score
            || a.displacement_um < b.displacement_um)
}

#[derive(Debug, Serialize)]
struct Congestion {
    score: u64,
    peak_links: usize,
    tile_um: i32,
}

fn score_tiles(links: impl IntoIterator<Item = (Point, Point)>) -> Congestion {
    use std::collections::{BTreeMap, BTreeSet};
    const TILE: i32 = 4000;
    let mut demand = BTreeMap::<Point, usize>::new();
    for (a, b) in links {
        let vector: [i32; 2] = std::array::from_fn(|axis| b[axis] - a[axis]);
        let steps = (vector[0].abs().max(vector[1].abs()) / (TILE / 2)).max(1);
        let floor = |n: i32| n.div_euclid(TILE);
        let visited: BTreeSet<Point> = (0..=steps)
            .map(|step| {
                std::array::from_fn(|axis| {
                    floor(
                        a[axis]
                            + (i64::from(step) * i64::from(vector[axis]) / i64::from(steps)) as i32,
                    )
                })
            })
            .collect();
        for tile in visited {
            *demand.entry(tile).or_default() += 1;
        }
    }
    let score = demand
        .values()
        .map(|&value| value as u64 * (value.saturating_sub(1) as u64))
        .sum();
    Congestion {
        score,
        peak_links: demand.values().copied().max().unwrap_or(0),
        tile_um: TILE,
    }
}

fn estimate_congestion(
    nets: &std::collections::BTreeMap<&str, crate::ratsnest::Net<'_>>,
) -> Congestion {
    score_tiles(
        nets.values()
            .flat_map(|net| net.links.iter().map(|link| (link.from_um, link.to_um))),
    )
}

#[cfg(test)]
mod congestion_tests {
    #[test]
    fn equal_wirelength_yields_higher_congestion_when_links_share_a_narrow_band() {
        let combined = super::score_tiles([([0, 0], [12000, 0]), ([0, 1000], [12000, 1000])]);
        let divided = super::score_tiles([([0, 0], [12000, 0]), ([0, 8000], [12000, 8000])]);
        assert!(combined.score > divided.score);
        assert_eq!(combined.peak_links, 2);
        assert_eq!(divided.peak_links, 1);
    }
}

#[cfg(test)]
mod frontier_tests {
    use super::*;

    #[test]
    fn mixed_metric_tradeoffs_survive_while_a_strictly_worse_trial_does_not() {
        let trial = |wirelength_um, score, displacement_um| Trial {
            delta_um: [0, 0],
            wirelength_um,
            displacement_um,
            congestion: Congestion {
                score,
                peak_links: 0,
                tile_um: 4000,
            },
        };
        let quiet = trial(100, 1, 8);
        let short = trial(70, 4, 8);
        let worse = trial(105, 5, 10);
        assert!(dominates(&quiet, &worse));
        assert!(dominates(&short, &worse));
        assert!(!dominates(&quiet, &short));
        assert!(!dominates(&short, &quiet));
    }
}
