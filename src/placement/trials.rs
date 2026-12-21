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
    let records: Vec<_> = candidates.into_iter().take(16).collect();
    Ok(
        json!({"revision":revision,"group":options.group,"candidate_limit":(2*radius+1).pow(2),"trials":records}),
    )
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
