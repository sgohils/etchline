use crate::geometry::Item;
use crate::model::{Board, Point, Result, Track};
use crate::pairs::DifferentialPair;
use crate::route_edit::{adjacent_tracks, interior_attachment};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuningWindow {
    pub track: String,
    pub mate: String,
    pub leg: usize,
    pub endpoints_um: [Point; 2],
    pub outward: Point,
}

pub fn pair_tuning_windows(board: &Board, pair: &DifferentialPair) -> Result<Vec<TuningWindow>> {
    let terminals = pair
        .terminals
        .as_ref()
        .ok_or("pair tuning requires explicit terminals")?;
    terminals.validate(board, &pair.nets)?;
    let items = crate::geometry::items(board);
    let nets = pair.nets.each_ref().map(|net| {
        board
            .tracks
            .iter()
            .filter(|(_, track)| {
                board.same_electrical_net(&track.net, net)
                    && track.arc.is_none()
                    && track.taper_end_width_um.is_none()
            })
            .collect::<Vec<_>>()
    });
    let gap = board
        .copper_clearance(Some(&pair.nets[0]), Some(&pair.nets[1]))
        .max(f64::from(pair.spacing_um));
    let mut windows = Vec::new();
    for (leg, tracks) in nets.iter().enumerate() {
        for &(id, track) in tracks {
            if board.locked_copper.contains(&format!("track/{id}"))
                || anchored(board, &items, id, track)
            {
                continue;
            }
            for &(mate_id, mate) in &nets[1 - leg] {
                if let Some((endpoints_um, outward)) = parallel_window(track, mate, gap) {
                    windows.push(TuningWindow {
                        track: id.clone(),
                        mate: mate_id.clone(),
                        leg,
                        endpoints_um,
                        outward,
                    });
                }
            }
        }
    }
    Ok(windows)
}

fn anchored(board: &Board, items: &[Item<'_>], id: &str, track: &Track) -> bool {
    if [track.a, track.b]
        .into_iter()
        .any(|at| adjacent_tracks(board, id, track, at).nth(1).is_some())
        || interior_attachment(board, items, id, track)
    {
        return true;
    }
    let object = format!("track/{id}");
    items
        .iter()
        .filter(|piece| piece.id == object)
        .any(|piece| {
            items.iter().any(|other| {
                other.net_identity == piece.net_identity
                    && !other.id.starts_with("track/")
                    && piece.touches(other)
            })
        })
}

fn parallel_window(track: &Track, mate: &Track, gap: f64) -> Option<([Point; 2], Point)> {
    if track.layer != mate.layer {
        return None;
    }
    let delta =
        |track: &Track| std::array::from_fn::<_, 2, _>(|axis| track.b[axis] - track.a[axis]);
    let direction = delta(track).map(i32::signum);
    let [dx, dy] = delta(track);
    if (dx == 0 && dy == 0) || (dx != 0 && dy != 0 && dx.abs() != dy.abs()) {
        return None;
    }
    let [mx, my] = delta(mate);
    if i64::from(dx) * i64::from(my) != i64::from(dy) * i64::from(mx) {
        return None;
    }
    let offset: Point = std::array::from_fn(|axis| mate.a[axis] - track.a[axis]);
    let side = super::cross(direction, offset);
    let distance = f64::from(side.abs())
        / f64::from(direction[0] * direction[0] + direction[1] * direction[1]).sqrt();
    let pitch = (f64::from(track.width) + f64::from(mate.width)) / 2.0 + gap;
    if distance < pitch - 1e-7 || distance > pitch + std::f64::consts::SQRT_2 {
        return None;
    }
    let axis = usize::from(dx == 0);
    let low = track.a[axis]
        .min(track.b[axis])
        .max(mate.a[axis].min(mate.b[axis]));
    let high = track.a[axis]
        .max(track.b[axis])
        .min(mate.a[axis].max(mate.b[axis]));
    if high <= low {
        return None;
    }
    let point_at = |coordinate| {
        let step = (coordinate - track.a[axis]) * direction[axis];
        std::array::from_fn(|index| track.a[index] + step * direction[index])
    };
    let normal = [direction[1], -direction[0]].map(|coord| coord * side.signum());
    Some(([point_at(low), point_at(high)], normal))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TuningAmplitude {
    pub normal_steps_um: i32,
    pub offset_um: Point,
}

pub fn pair_tuning_amplitude(
    board: &Board,
    pair: &DifferentialPair,
    window: &TuningWindow,
    max_radius_um: i32,
) -> Result<TuningAmplitude> {
    if !(0..=crate::model::LIMIT).contains(&max_radius_um) {
        return Err("tuning amplitude must be in the native dimension range".into());
    }
    if !pair_tuning_windows(board, pair)?.contains(window) {
        return Err("tuning window is no longer available".into());
    }
    let budgets = std::array::from_fn(|_| super::Budget::new(0, 0, false));
    let transitions = super::ViaTransitions {
        through: false,
        partial: Default::default(),
    };
    let space = super::CoupledSpace::new(board, pair, &budgets, &transitions)?;
    let amplitude = measure_amplitude(
        board,
        &space,
        window,
        max_radius_um,
        &mut ProbeBudget {
            limit: super::SEARCH_LIMIT,
            used: 0,
            exhausted: false,
        },
    );
    Ok(amplitude)
}

struct ProbeBudget {
    limit: usize,
    used: usize,
    exhausted: bool,
}

fn measure_amplitude(
    board: &Board,
    space: &super::CoupledSpace<'_>,
    window: &TuningWindow,
    max_radius_um: i32,
    budget: &mut ProbeBudget,
) -> TuningAmplitude {
    let mut low = 0;
    let mut high = (f64::from(max_radius_um) / normal_length(window.outward)).floor() as i32;
    while low < high {
        if budget.used == budget.limit {
            budget.exhausted = true;
            break;
        }
        budget.used += 1;
        let steps = low + (high - low + 1) / 2;
        if swept_window_clear(board, &space.legs[window.leg], window, steps) {
            low = steps;
        } else {
            high = steps - 1;
        }
    }
    TuningAmplitude {
        normal_steps_um: low,
        offset_um: window.outward.map(|axis| axis * low),
    }
}

fn swept_window_clear(
    board: &Board,
    space: &super::Space<'_>,
    window: &TuningWindow,
    steps: i32,
) -> bool {
    let track = &board.tracks[&window.track];
    let [a, b] = window.endpoints_um;
    let translation = window.outward.map(|axis| axis * steps);
    let tip = [a, b].map(|point| std::array::from_fn(|axis| point[axis] + translation[axis]));
    if !super::native_points(tip) {
        return false;
    }
    let points =
        [a, b, tip[1], tip[0]].map(|point| std::array::from_fn(|axis| point[axis] - a[axis]));
    let size = std::array::from_fn(|axis| {
        points.iter().map(|point| point[axis]).max().unwrap()
            - points.iter().map(|point| point[axis]).min().unwrap()
    });
    let layer = crate::route_edit::physical_layer(board, &track.layer);
    space.allowed(
        crate::geometry::Copper {
            land: Some(crate::land::Land {
                size,
                corner_radius: 0,
                rotation_mdeg: 0,
                trapezoid_delta: None,
                polygon: Some(points.to_vec()),
            }),
            a,
            b,
            radius: f64::from(track.width) / 2.0,
            layers: crate::geometry::LayerSet::Single(layer),
        },
        None,
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TromboneCandidate {
    pub window: TuningWindow,
    pub path_um: [Point; 4],
    pub added_length_um: i64,
    pub normal_steps_um: i32,
}

fn normal_length(normal: Point) -> f64 {
    f64::from(normal[0]).hypot(f64::from(normal[1]))
}

pub fn pair_trombone_candidate(
    board: &Board,
    pair: &DifferentialPair,
    window: &TuningWindow,
    normal_steps_um: i32,
) -> Result<TromboneCandidate> {
    if !(1..=crate::model::LIMIT).contains(&normal_steps_um) {
        return Err("trombone offset must be a positive native dimension".into());
    }
    let length = f64::from(normal_steps_um) * normal_length(window.outward);
    let maximum = pair_tuning_amplitude(board, pair, window, length.ceil() as i32)?;
    if maximum.normal_steps_um < normal_steps_um {
        return Err("trombone exceeds available tuning amplitude".into());
    }
    trombone_geometry(board, window, normal_steps_um)
}

fn trombone_geometry(
    board: &Board,
    window: &TuningWindow,
    normal_steps_um: i32,
) -> Result<TromboneCandidate> {
    let length = f64::from(normal_steps_um) * normal_length(window.outward);
    let offset = window.outward.map(|axis| axis * normal_steps_um);
    let [a, b] = window.endpoints_um;
    let [out_a, out_b] = [a, b].map(|point| std::array::from_fn(|axis| point[axis] + offset[axis]));
    let track = &board.tracks[&window.track];
    let min_gap = f64::from(board.net_rules(&track.net).clearance);
    let arm_gap = crate::geometry::segment_distance(a, out_a, out_b, b) - f64::from(track.width);
    if arm_gap < min_gap - 1e-7 {
        return Err("trombone return legs violate minimum self-clearance".into());
    }
    Ok(TromboneCandidate {
        window: window.clone(),
        path_um: [a, out_a, out_b, b],
        added_length_um: (2.0 * length).round() as i64,
        normal_steps_um,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankedTuning {
    pub candidate: TromboneCandidate,
    pub residual_skew_um: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairGroupPriorityReport {
    pub ordered_pair_ids: Vec<String>,
    pub skipped_pair_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairGroupWorkGrant {
    pub pair_id: String,
    pub requested_nodes: usize,
    pub granted_nodes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PairGroupTuningStatus {
    Accepted,
    Rejected,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PairGroupTuningOutcome {
    pub pair_id: String,
    pub status: PairGroupTuningStatus,
    pub reason: Option<String>,
    pub rollback_order: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PairGroupTuningReport {
    pub outcomes: Vec<PairGroupTuningOutcome>,
}

impl PairGroupTuningReport {
    pub fn validate(&self) -> crate::model::Result<()> {
        let mut ids = std::collections::BTreeSet::new();
        let mut rollback = std::collections::BTreeSet::new();
        for outcome in &self.outcomes {
            if outcome.pair_id.trim().is_empty() || !ids.insert(&outcome.pair_id) {
                return Err("pair tuning reports require unique nonempty pair IDs".into());
            }
            if (outcome.status == PairGroupTuningStatus::Rejected) != outcome.reason.is_some() {
                return Err("only rejected pair tuning outcomes require a reason".into());
            }
            if let Some(order) = outcome.rollback_order
                && !rollback.insert(order)
            {
                return Err("pair tuning rollback order must be unique".into());
            }
        }
        Ok(())
    }
}

pub fn allocate_pair_group_work(
    ordered_pair_ids: &[String],
    requested_nodes: &std::collections::BTreeMap<String, usize>,
    shared_budget: usize,
) -> Vec<PairGroupWorkGrant> {
    let mut remaining = shared_budget;
    ordered_pair_ids
        .iter()
        .map(|pair_id| {
            let requested = requested_nodes.get(pair_id).copied().unwrap_or(0);
            let granted = requested.min(remaining);
            remaining -= granted;
            PairGroupWorkGrant {
                pair_id: pair_id.clone(),
                requested_nodes: requested,
                granted_nodes: granted,
            }
        })
        .collect()
}

pub fn rank_pair_group_priorities(
    priorities: &std::collections::BTreeMap<String, i32>,
    eligible_pair_ids: &std::collections::BTreeSet<String>,
) -> PairGroupPriorityReport {
    let mut eligible = priorities
        .iter()
        .filter(|(id, _)| eligible_pair_ids.contains(*id))
        .map(|(id, priority)| (id.clone(), *priority))
        .collect::<Vec<_>>();
    eligible.sort_by(|(a_id, a_priority), (b_id, b_priority)| {
        b_priority.cmp(a_priority).then_with(|| a_id.cmp(b_id))
    });
    let skipped_pair_ids = priorities
        .keys()
        .filter(|id| !eligible_pair_ids.contains(*id))
        .cloned()
        .collect();
    PairGroupPriorityReport {
        ordered_pair_ids: eligible.into_iter().map(|(id, _)| id).collect(),
        skipped_pair_ids,
    }
}

fn pair_lengths(board: &Board, pair: &DifferentialPair) -> [f64; 2] {
    let lengths = crate::route_edit::centerline_lengths(board);
    pair.nets.each_ref().map(|net| {
        board
            .resolved_net_group(net)
            .iter()
            .filter_map(|alias| lengths.get(alias.as_str()))
            .sum()
    })
}

pub fn pair_member_lengths_um(board: &Board, pair: &DifferentialPair) -> [f64; 2] {
    pair_lengths(board, pair)
}

pub fn rank_pair_tunings(
    board: &Board,
    pair: &DifferentialPair,
    candidates: Vec<TromboneCandidate>,
) -> Result<Vec<RankedTuning>> {
    let original = pair_lengths(board, pair);
    let mut results = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let mut tuned = original;
        let length = tuned
            .get_mut(candidate.window.leg)
            .ok_or("invalid tuning candidate polarity")?;
        *length += candidate.added_length_um as f64;
        results.push(RankedTuning {
            residual_skew_um: (tuned[0] - tuned[1]).abs().round() as i64,
            candidate,
        });
    }
    results.sort_by(|a, b| {
        let x = &a.candidate;
        let y = &b.candidate;
        (
            a.residual_skew_um,
            x.added_length_um,
            &x.window.track,
            &x.window.mate,
            x.path_um,
        )
            .cmp(&(
                b.residual_skew_um,
                y.added_length_um,
                &y.window.track,
                &y.window.mate,
                y.path_um,
            ))
    });
    Ok(results)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuningSearch {
    pub alternatives: Vec<RankedTuning>,
    pub probes: usize,
    pub exhausted: bool,
}

pub fn pair_tuning_alternatives(
    board: &Board,
    pair: &DifferentialPair,
    max_added_length_um: i32,
) -> Result<Vec<RankedTuning>> {
    Ok(search_pair_tunings(board, pair, max_added_length_um, super::SEARCH_LIMIT)?.alternatives)
}

pub fn search_pair_tunings(
    board: &Board,
    pair: &DifferentialPair,
    max_added_length_um: i32,
    max_probes: usize,
) -> Result<TuningSearch> {
    if !(1..=super::SEARCH_LIMIT).contains(&max_probes) {
        return Err(format!(
            "tuning probe limit must be between 1 and {}",
            super::SEARCH_LIMIT
        )
        .into());
    }
    if !(0..=crate::model::LIMIT * 2).contains(&max_added_length_um) {
        return Err("added tuning length must be in the native dimension range".into());
    }
    let [positive, negative] = pair_lengths(board, pair);
    let target_leg = usize::from(negative < positive);
    let cap = ((positive - negative).abs().floor() as i32).min(max_added_length_um);
    let mut budget = ProbeBudget {
        limit: max_probes,
        used: 0,
        exhausted: false,
    };
    let budgets = std::array::from_fn(|_| super::Budget::new(0, 0, false));
    let transitions = super::ViaTransitions {
        through: false,
        partial: Default::default(),
    };
    let space = super::CoupledSpace::new(board, pair, &budgets, &transitions)?;
    let mut candidates = Vec::new();
    for window in pair_tuning_windows(board, pair)?
        .into_iter()
        .filter(|window| window.leg == target_leg)
    {
        let amplitude = measure_amplitude(board, &space, &window, cap / 2, &mut budget);
        if amplitude.normal_steps_um > 0
            && let Ok(candidate) = trombone_geometry(board, &window, amplitude.normal_steps_um)
        {
            candidates.push(candidate);
        }
        if budget.exhausted {
            break;
        }
    }
    Ok(TuningSearch {
        alternatives: rank_pair_tunings(board, pair, candidates)?,
        probes: budget.used,
        exhausted: budget.exhausted,
    })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PairTuningQuery {
    pair: String,
    max_added_mm: f64,
    search_nodes: Option<usize>,
}

impl PairTuningQuery {
    pub(crate) fn preview(self, board: &Board, revision: u64) -> Result<serde_json::Value> {
        use serde_json::json;
        let pair = board
            .differential_pairs
            .get(&self.pair)
            .ok_or_else(|| format!("unknown differential pair {}", self.pair))?;
        let max_added_um = crate::model::um(self.max_added_mm)?;
        let result = search_pair_tunings(
            board,
            pair,
            max_added_um,
            self.search_nodes.unwrap_or(super::SEARCH_LIMIT),
        )?;
        let lengths = pair_lengths(board, pair);
        let alternatives = result
            .alternatives
            .iter()
            .map(|ranked| {
                let candidate = &ranked.candidate;
                json!({
                    "track":candidate.window.track,
                    "mate":candidate.window.mate,
                    "path_um":candidate.path_um,
                    "normal_steps_um":candidate.normal_steps_um,
                    "added_length_um":candidate.added_length_um,
                    "residual_skew_um":ranked.residual_skew_um,
                "edit":{
                    "op":"apply_pair_tuning","pair":self.pair,"track":candidate.window.track,
                    "mate":candidate.window.mate,"normal_steps_um":candidate.normal_steps_um,
                    "expected_path_um":candidate.path_um,
                },
                })
            })
            .collect::<Vec<_>>();
        Ok(json!({
            "revision":revision,"pair":self.pair,"baseline_skew_um":(lengths[0]-lengths[1]).abs().round() as i64,
            "probes":result.probes,"exhausted":result.exhausted,"alternatives":alternatives
        }))
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyPairTuning {
    pair: String,
    track: String,
    mate: String,
    normal_steps_um: i32,
    expected_path_um: [Point; 4],
}

impl ApplyPairTuning {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let pair = board
            .differential_pairs
            .get(&self.pair)
            .ok_or_else(|| format!("unknown differential pair {}", self.pair))?;
        let window = pair_tuning_windows(board, pair)?
            .into_iter()
            .find(|window| window.track == self.track && window.mate == self.mate)
            .ok_or("selected tuning window is stale or locked")?;
        let candidate = pair_trombone_candidate(board, pair, &window, self.normal_steps_um)?;
        if self.expected_path_um != candidate.path_um {
            return Err("selected tuning geometry is stale".into());
        }
        let before = pair_lengths(board, pair);
        let original = &board.tracks[&self.track];
        let mut path = candidate.path_um;
        let distance = |at: Point| crate::geometry::point_distance(at, original.a, original.a);
        if distance(path[0]) > distance(path[3]) {
            path.reverse();
        }
        let mut points = std::iter::once(original.a)
            .chain(path)
            .chain([original.b])
            .collect::<Vec<_>>();
        points.dedup();
        let mut trial = board.clone();
        trial
            .automatic_copper
            .remove(&format!("track/{}", self.track));
        let mut next = trial.tracks.len() + 1;
        for (index, ends) in points.windows(2).enumerate() {
            let id = if index == 0 {
                self.track.clone()
            } else {
                super::super::unique_id(&trial.tracks, &mut next)
            };
            trial.tracks.insert(
                id,
                Track {
                    a: ends[0],
                    b: ends[1],
                    ..original.clone()
                },
            );
        }
        let after = pair_lengths(&trial, pair);
        if (after[0] - after[1]).abs() >= (before[0] - before[1]).abs() - 1e-7 {
            return Err("selected tuning must reduce pair skew".into());
        }
        crate::route_edit::routing_edit_check(board, &trial)?;
        *board = trial;
        Ok(())
    }
}

pub(crate) struct UncoupledInterval {
    pub(crate) track: String,
    pub(crate) layer: crate::model::TrackLayer,
    pub(crate) endpoints_um: [Point; 2],
}

pub(crate) fn uncoupled_intervals(
    board: &Board,
    pair: &DifferentialPair,
) -> Vec<UncoupledInterval> {
    let gap = board
        .copper_clearance(Some(&pair.nets[0]), Some(&pair.nets[1]))
        .max(f64::from(pair.spacing_um));
    let legs = pair.nets.each_ref().map(|net| {
        board
            .tracks
            .iter()
            .filter(|(_, track)| {
                board.same_electrical_net(&track.net, net)
                    && track.arc.is_none()
                    && track.taper_end_width_um.is_none()
            })
            .collect::<Vec<_>>()
    });
    let mut features = Vec::new();
    for (leg, tracks) in legs.iter().enumerate() {
        for &(id, track) in tracks {
            let axis = usize::from(track.a[0] == track.b[0]);
            let mut covered = legs[1 - leg]
                .iter()
                .filter_map(|(_, mate)| {
                    let ([a, b], _) = parallel_window(track, mate, gap)?;
                    Some((a[axis], b[axis]))
                })
                .collect::<Vec<_>>();
            let mut cursor = track.a[axis].min(track.b[axis]);
            let end = track.a[axis].max(track.b[axis]);
            covered.sort_unstable();
            covered.push((end, end));
            let at = |coordinate: i32| {
                let n = i64::from(coordinate - track.a[axis]);
                let d = i64::from(track.b[axis] - track.a[axis]);
                std::array::from_fn(|i| {
                    track.a[i] + (i64::from(track.b[i] - track.a[i]) * n / d) as i32
                })
            };
            for (start, stop) in covered {
                if start > cursor {
                    features.push(UncoupledInterval {
                        track: id.clone(),
                        layer: track.layer.clone(),
                        endpoints_um: [at(cursor), at(start)],
                    });
                }
                cursor = cursor.max(stop);
            }
        }
    }
    features
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::edit;
    use serde_json::{Value, json};

    pub(super) fn add(board: &mut Board, change: Value) {
        edit(
            board,
            serde_json::from_value(change).unwrap(),
            crate::parts::get,
        )
        .unwrap();
    }

    pub(super) fn two_parallel_tracks() -> Board {
        let mut board = super::super::tests::board();
        for (id, net, y) in [("p", "DP", 9.0), ("n", "DM", 9.5)] {
            add(
                &mut board,
                json!({"op":"track","id":id,"net":net,"side":"top",
                "from":[7,y],"to":[17,y],"width":0.25}),
            );
        }
        board
    }

    #[test]
    fn windows_exclude_lock_junctions_and_uncoupled_breakouts() {
        let mut board = two_parallel_tracks();
        add(
            &mut board,
            json!({"op":"track","id":"breakout","net":"DP","side":"top","from":[5,7],"to":[7,9],"width":0.25}),
        );
        let windows =
            |board: &Board| pair_tuning_windows(board, &board.differential_pairs["BUS"]).unwrap();
        assert_eq!(
            windows(&board)
                .iter()
                .map(|window| window.track.as_str())
                .collect::<Vec<_>>(),
            ["p", "n"]
        );
        add(
            &mut board,
            json!({"op":"lock_copper","objects":["track/n"]}),
        );
        assert_eq!(windows(&board).len(), 1);
        add(
            &mut board,
            json!({"op":"track","id":"branch","net":"DP","side":"top","from":[7,9],"to":[6,9],"width":0.25}),
        );
        assert!(windows(&board).is_empty());
    }

    #[test]
    fn member_lengths_include_locked_and_generated_segments_per_net() {
        let mut board = two_parallel_tracks();
        add(
            &mut board,
            json!({"op":"lock_copper","objects":["track/p"]}),
        );
        add(
            &mut board,
            json!({"op":"track","id":"p-tail","net":"DP","side":"top","from":[17,9],"to":[18,9],"width":0.25}),
        );
        assert_eq!(
            pair_member_lengths_um(&board, &board.differential_pairs["BUS"]),
            [11000.0, 10000.0]
        );
    }

    #[test]
    fn pair_groups_follow_priority_then_stable_id_and_report_ineligible() {
        let priorities = [("video".into(), 2), ("clock".into(), 5), ("usb".into(), 5)]
            .into_iter()
            .collect();
        let eligible = ["video".into(), "clock".into()].into_iter().collect();
        let report = rank_pair_group_priorities(&priorities, &eligible);
        assert_eq!(report.ordered_pair_ids, ["clock", "video"]);
        assert_eq!(report.skipped_pair_ids, ["usb"]);
    }

    #[test]
    fn shared_pair_group_budget_bounds_cumulative_node_grants() {
        let order = ["clock".into(), "usb".into(), "video".into()];
        let requested = [("clock".into(), 4), ("usb".into(), 9), ("video".into(), 8)]
            .into_iter()
            .collect();
        let grants = allocate_pair_group_work(&order, &requested, 10);
        assert_eq!(
            grants
                .iter()
                .map(|grant| grant.granted_nodes)
                .collect::<Vec<_>>(),
            [4, 6, 0]
        );
        assert!(
            grants
                .iter()
                .map(|grant| grant.granted_nodes)
                .sum::<usize>()
                <= 10
        );
    }

    #[test]
    fn pair_tuning_report_preserves_rejection_and_rollback_order() {
        let report = PairGroupTuningReport {
            outcomes: vec![
                PairGroupTuningOutcome {
                    pair_id: "clock".into(),
                    status: PairGroupTuningStatus::Accepted,
                    reason: None,
                    rollback_order: Some(1),
                },
                PairGroupTuningOutcome {
                    pair_id: "usb".into(),
                    status: PairGroupTuningStatus::Rejected,
                    reason: Some("no legal window".into()),
                    rollback_order: Some(0),
                },
            ],
        };
        report.validate().unwrap();
        let json = serde_json::to_value(report).unwrap();
        assert_eq!(json["outcomes"][1]["status"], "rejected");
        assert_eq!(json["outcomes"][1]["rollback_order"], 0);
    }

    #[test]
    fn maximum_amplitude_clips_against_the_edge_and_a_nearby_keepout() {
        let mut board = two_parallel_tracks();
        let first = |board: &Board| {
            let pair = &board.differential_pairs["BUS"];
            let window = pair_tuning_windows(board, pair)
                .unwrap()
                .into_iter()
                .find(|window| window.track == "p")
                .unwrap();
            pair_tuning_amplitude(board, pair, &window, 10000).unwrap()
        };
        let edge = first(&board);
        assert_eq!(edge.offset_um, [0, -8625]);
        add(
            &mut board,
            json!({"op":"keepout","id":"neighbor","min":[8,7],"max":[16,7.4]}),
        );
        assert_eq!(first(&board).offset_um, [0, -1325]);
    }

    #[test]
    fn a_trombone_adds_exactly_two_normal_offsets_to_the_centerline() {
        let board = two_parallel_tracks();
        let pair = &board.differential_pairs["BUS"];
        let windows = pair_tuning_windows(&board, pair).unwrap();
        let candidate = pair_trombone_candidate(&board, pair, &windows[0], 600).unwrap();
        assert_eq!(
            candidate.path_um,
            [[7000, 9000], [7000, 8400], [17000, 8400], [17000, 9000]]
        );
        assert_eq!(candidate.added_length_um, 1200);
        assert!(pair_trombone_candidate(&board, pair, &windows[0], 10000).is_err());
    }

    #[test]
    fn a_trombone_requires_clearance_between_its_return_legs() {
        let mut board = two_parallel_tracks();
        for track in board.tracks.values_mut() {
            track.b[0] = 7350;
        }
        let pair = &board.differential_pairs["BUS"];
        let windows = pair_tuning_windows(&board, pair).unwrap();
        let error = pair_trombone_candidate(&board, pair, &windows[0], 600).unwrap_err();
        assert!(error.to_string().contains("self-clearance"), "{error}");
    }

    #[test]
    fn equal_skew_improvement_uses_stable_copper_identity_order() {
        let mut board = two_parallel_tracks();
        board.tracks.get_mut("n").unwrap().b[0] += 1000;
        let pair = &board.differential_pairs["BUS"];
        let window = pair_tuning_windows(&board, pair).unwrap().remove(0);
        let best = pair_trombone_candidate(&board, pair, &window, 500).unwrap();
        let mut another = best.clone();
        another.window.mate = "other".into();
        let poor = pair_trombone_candidate(&board, pair, &window, 200).unwrap();
        let ranked = rank_pair_tunings(&board, pair, vec![poor, another, best.clone()]).unwrap();
        assert_eq!(ranked[0].candidate, best);
        assert_eq!(ranked[0].residual_skew_um, 0);
        assert_eq!(ranked[1].residual_skew_um, 0);
        assert_eq!(ranked[2].residual_skew_um, 600);
    }

    #[test]
    fn added_copper_limit_leaves_a_known_residual_when_the_target_is_infeasible() {
        let mut board = two_parallel_tracks();
        board.tracks.get_mut("n").unwrap().b[0] += 1000;
        let pair = &board.differential_pairs["BUS"];
        let alternatives = pair_tuning_alternatives(&board, pair, 400).unwrap();
        assert_eq!(alternatives[0].candidate.added_length_um, 400);
        assert_eq!(alternatives[0].residual_skew_um, 600);
        assert!(
            pair_tuning_alternatives(&board, pair, 0)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn one_probe_limit_is_shared_by_all_tuning_windows() {
        let mut board = two_parallel_tracks();
        board.tracks.get_mut("n").unwrap().b[0] += 3000;
        for i in 0..6 {
            add(
                &mut board,
                json!({"op":"keepout","id":format!("obstacle-{i}"),
                "min":[7+i,6.5],"max":[8+i,6.9]}),
            );
        }
        for i in 0..2 {
            for (prefix, net, offset) in [("p", "DP", 0.0), ("n", "DM", 0.5)] {
                let y = 12.0 + 3.0 * f64::from(i) + offset;
                add(
                    &mut board,
                    json!({"op":"track","id":format!("{prefix}-{i}"),
                    "net":net,"side":"top","from":[7,y],"to":[17,y],"width":0.25}),
                );
            }
        }
        let pair = &board.differential_pairs["BUS"];
        let result = search_pair_tunings(&board, pair, 2000, 1).unwrap();
        assert_eq!(result.probes, 1);
        assert!(result.exhausted);
        assert_eq!(search_pair_tunings(&board, pair, 2000, 1).unwrap(), result);
        let complete = search_pair_tunings(&board, pair, 2000, 60).unwrap();
        assert!(!complete.exhausted);
        assert!(complete.alternatives.len() > 1);
    }
}
