mod tuning;

pub(crate) use tuning::PairTuningQuery;
pub(crate) use tuning::uncoupled_intervals;
pub use tuning::{
    ApplyPairTuning, PairGroupPriorityReport, PairGroupTuningOutcome, PairGroupTuningReport,
    PairGroupTuningStatus, PairGroupWorkGrant, RankedTuning, TromboneCandidate, TuningAmplitude,
    TuningSearch, TuningWindow, allocate_pair_group_work, pair_member_lengths_um,
    pair_trombone_candidate, pair_tuning_alternatives, pair_tuning_amplitude, pair_tuning_windows,
    rank_pair_group_priorities, rank_pair_tunings, search_pair_tunings,
};

use super::{Budget, DIRECTIONS, SEARCH_LIMIT, STEP, Space, ViaTransitions, items, pad_access};
use crate::geometry::{Copper, CopperLayer, KeepoutClass, LayerSet};
use crate::model::{Board, LIMIT, Point, Result};
use crate::pairs::{DifferentialPair, PairEnd, PairTerminals};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairPadAccess {
    pub layer: CopperLayer,
    pub points_um: [Vec<Point>; 2],
    pub centers_um: [Point; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RankedPairAccess {
    pub displacement_score: u64,
    pub layer: CopperLayer,
    pub contacts_um: [Point; 2],
}

pub fn rank_pair_accesses(accesses: &[PairPadAccess], limit: usize) -> Vec<RankedPairAccess> {
    let mut best = std::collections::BinaryHeap::new();
    for access in accesses {
        let cost = |at: Point, leg: usize| -> u64 {
            let center = access.centers_um[leg];
            u64::from(at[0].abs_diff(center[0]))
                .pow(2)
                .saturating_add(u64::from(at[1].abs_diff(center[1])).pow(2))
        };
        for &positive in &access.points_um[0] {
            for &negative in &access.points_um[1] {
                let candidate = RankedPairAccess {
                    displacement_score: cost(positive, 0).saturating_add(cost(negative, 1)),
                    layer: access.layer,
                    contacts_um: [positive, negative],
                };
                if best.len() < limit {
                    best.push(candidate);
                } else if let Some(mut worst) = best.peek_mut()
                    && candidate < *worst
                {
                    *worst = candidate;
                }
            }
        }
    }
    best.into_sorted_vec()
}

fn pair_widths(board: &Board, pair: &DifferentialPair) -> [i32; 2] {
    pair.nets
        .each_ref()
        .map(|net| board.net_rules(net).trace_width.max(pair.width_um))
}

pub fn pair_center_clearance_um(board: &Board, pair: &DifferentialPair) -> f64 {
    let [positive, negative] = pair_widths(board, pair).map(f64::from);
    let edge_gap = board
        .copper_clearance(Some(&pair.nets[0]), Some(&pair.nets[1]))
        .max(f64::from(pair.spacing_um));
    (positive + negative) / 2.0 + edge_gap
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairMoveBlock {
    InvalidGeometry,
    InsufficientGap,
    PolarityInversion,
    ObstructedLeg(usize),
    ObstructedVia(usize),
    IncompatibleViaReuse,
}

#[derive(Debug, Clone, Copy)]
pub struct PairTurn {
    pub layer: CopperLayer,
    pub start: [Point; 2],
    pub end: [Point; 2],
    pub incoming: Point,
    pub outgoing: Point,
}

fn cross([ax, ay]: Point, [bx, by]: Point) -> i32 {
    ax * by - ay * bx
}

fn lane_order(heading: Point, [positive, negative]: [Point; 2]) -> i32 {
    cross(
        heading,
        std::array::from_fn(|axis| negative[axis] - positive[axis]),
    )
    .signum()
}

impl PairTurn {
    fn points(self) -> Option<[[Point; 3]; 2]> {
        if !DIRECTIONS.contains(&self.incoming) || !DIRECTIONS.contains(&self.outgoing) {
            return None;
        }
        let denominator = cross(self.incoming, self.outgoing);
        let dot = self.incoming[0] * self.outgoing[0] + self.incoming[1] * self.outgoing[1];
        if denominator == 0 || dot < 0 {
            return None;
        }
        let mut path = [[[0; 2]; 3]; 2];
        for (leg, points) in path.iter_mut().enumerate() {
            let [start, end] = [self.start[leg], self.end[leg]];
            let between = std::array::from_fn(|axis| end[axis] - start[axis]);
            let approach = cross(between, self.outgoing);
            let escape = cross(self.incoming, between);
            if approach.signum() != denominator.signum() || escape.signum() != denominator.signum()
            {
                return None;
            }
            // Determinants of octilinear headings have magnitude one or two.
            // Use an exact doubled vertex and round down both coordinates.
            let bend = std::array::from_fn(|axis| {
                (2 * start[axis] + self.incoming[axis] * (2 * approach / denominator)).div_euclid(2)
            });
            if bend == start || bend == end {
                return None;
            }
            *points = [start, bend, end];
        }
        Some(path)
    }

    pub fn member_lengths_um(self) -> Option<[f64; 2]> {
        let paths = self.points()?;
        Some(std::array::from_fn(|leg| {
            paths[leg]
                .windows(2)
                .map(|segment| {
                    let dx = f64::from(segment[1][0] - segment[0][0]);
                    let dy = f64::from(segment[1][1] - segment[0][1]);
                    dx.hypot(dy)
                })
                .sum()
        }))
    }
}

struct CoupledSpace<'a> {
    legs: [Space<'a>; 2],
    min_clearance_um: f64,
    board: &'a Board,
    blocker: RefCell<Option<PairBlocker>>,
}

impl<'a> CoupledSpace<'a> {
    fn new(
        board: &'a Board,
        pair: &DifferentialPair,
        budgets: &'a [Budget; 2],
        transitions: &'a ViaTransitions,
    ) -> Result<Self> {
        let outline = board.outline.ok_or("coupled routing requires an outline")?;
        let mut legs = std::array::from_fn(|leg| {
            Space::for_net(
                board,
                outline,
                &pair.nets[leg],
                items(board),
                transitions,
                &budgets[leg],
                false,
            )
        });
        for (space, width) in legs.iter_mut().zip(pair_widths(board, pair)) {
            space.trace_width = width;
            space.index_items();
        }
        Ok(Self {
            legs,
            min_clearance_um: pair_center_clearance_um(board, pair),
            board,
            blocker: RefCell::new(None),
        })
    }

    fn legal_straight(
        &self,
        layer: CopperLayer,
        start: [Point; 2],
        end: [Point; 2],
    ) -> std::result::Result<(), PairMoveBlock> {
        let delta =
            |leg: usize| std::array::from_fn::<_, 2, _>(|axis| end[leg][axis] - start[leg][axis]);
        let [dx, dy] = delta(0);
        if delta(0) != delta(1)
            || (dx == 0 && dy == 0)
            || (dx != 0 && dy != 0 && dx.abs() != dy.abs())
        {
            return Err(PairMoveBlock::InvalidGeometry);
        }
        if lane_order([dx.signum(), dy.signum()], start) == 0 {
            return Err(PairMoveBlock::PolarityInversion);
        }
        self.legal_paths(layer, [&[start[0], end[0]], &[start[1], end[1]]])
    }

    fn legal_paths(
        &self,
        layer: CopperLayer,
        paths: [&[Point]; 2],
    ) -> std::result::Result<(), PairMoveBlock> {
        for a in paths[0].windows(2) {
            for b in paths[1].windows(2) {
                let distance = crate::geometry::segment_distance(a[0], a[1], b[0], b[1]);
                if distance <= 1e-7 {
                    return Err(PairMoveBlock::PolarityInversion);
                }
                if distance < self.min_clearance_um - 1e-7 {
                    return Err(PairMoveBlock::InsufficientGap);
                }
            }
        }
        for (leg, space) in self.legs.iter().enumerate() {
            for segment in paths[leg].windows(2) {
                if !space.trace(segment[0], segment[1], layer) {
                    self.record_blocker(
                        leg,
                        [segment[0], segment[1]],
                        layer,
                        paths[1 - leg][paths[1 - leg].len() - 1],
                    );
                    return Err(PairMoveBlock::ObstructedLeg(leg));
                }
            }
        }
        Ok(())
    }

    fn record_blocker(
        &self,
        leg: usize,
        [a, b]: [Point; 2],
        layer: CopperLayer,
        mate_at_um: Point,
    ) {
        if self.blocker.borrow().is_some() {
            return;
        }
        let space = &self.legs[leg];
        let trace = Copper {
            land: None,
            a,
            b,
            layers: LayerSet::Single(layer),
            radius: f64::from(space.trace_width) / 2.0,
        };
        let object = self
            .board
            .keepouts
            .iter()
            .find_map(|(id, keepout)| {
                crate::geometry::intersects_keepout_on_layers(
                    &trace,
                    keepout,
                    KeepoutClass::Track,
                    &self.board.inner_copper_layers,
                )
                .then(|| format!("keepout/{id}"))
            })
            .or_else(|| {
                space
                    .items
                    .iter()
                    .enumerate()
                    .find_map(|(index, (item, _))| {
                        space
                            .item_rejection(&trace, None, index)
                            .map(|_| item.id.clone())
                    })
            });
        if let Some(object) = object {
            self.blocker.replace(Some(PairBlocker {
                object,
                obstructed_leg: ["positive", "negative"][leg],
                rejected_at_um: b,
                mate_at_um,
            }));
        }
    }
}

pub fn check_pair_straight(
    board: &Board,
    pair: &DifferentialPair,
    layer: CopperLayer,
    start: [Point; 2],
    end: [Point; 2],
) -> Result<std::result::Result<(), PairMoveBlock>> {
    if matches!(layer, CopperLayer::Inner(index) if index >= board.inner_copper_layers.len()) {
        return Err("undeclared copper layer for coupled routing".into());
    }
    if start
        .into_iter()
        .chain(end)
        .flatten()
        .any(|coordinate| !(-LIMIT..=LIMIT).contains(&coordinate))
    {
        return Ok(Err(PairMoveBlock::InvalidGeometry));
    }
    let budgets = std::array::from_fn(|_| Budget::new(0, 0, false));
    let transitions = ViaTransitions {
        through: false,
        partial: Default::default(),
    };
    Ok(CoupledSpace::new(board, pair, &budgets, &transitions)?.legal_straight(layer, start, end))
}

pub fn check_pair_turn(
    board: &Board,
    pair: &DifferentialPair,
    turn: PairTurn,
) -> Result<std::result::Result<[[Point; 3]; 2], PairMoveBlock>> {
    if matches!(turn.layer, CopperLayer::Inner(index) if index >= board.inner_copper_layers.len()) {
        return Err("undeclared copper layer for coupled routing".into());
    }
    if turn
        .start
        .into_iter()
        .chain(turn.end)
        .flatten()
        .any(|coordinate| !(-LIMIT..=LIMIT).contains(&coordinate))
    {
        return Ok(Err(PairMoveBlock::InvalidGeometry));
    }
    let Some(path) = turn.points() else {
        return Ok(Err(PairMoveBlock::InvalidGeometry));
    };
    let order = lane_order(turn.incoming, turn.start);
    if order == 0 || order != lane_order(turn.outgoing, turn.end) {
        return Ok(Err(PairMoveBlock::PolarityInversion));
    }
    let budgets = std::array::from_fn(|_| Budget::new(0, 0, false));
    let transitions = ViaTransitions {
        through: false,
        partial: Default::default(),
    };
    Ok(CoupledSpace::new(board, pair, &budgets, &transitions)?
        .legal_paths(turn.layer, [&path[0], &path[1]])
        .map(|()| path))
}

const CONTACT_PAIRS_PER_LAYER: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PairStation {
    pub layer: CopperLayer,
    pub points_um: [Point; 2],
    pub heading: Point,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PairBreakout {
    pub station: PairStation,
    pub contacts_um: [Point; 2],
    pub lengths_um: [i32; 2],
}

fn station_offset(heading: Point, order: i32, clearance: f64) -> Point {
    let [x, y] = heading;
    let normal = [-y, x];
    let units = (clearance / f64::from(x * x + y * y).sqrt()).ceil() as i32;
    normal.map(|axis| axis * units * order)
}

fn native_points(points: [Point; 2]) -> bool {
    points
        .into_iter()
        .flatten()
        .all(|coordinate| (-LIMIT..=LIMIT).contains(&coordinate))
}

impl CoupledSpace<'_> {
    fn breakouts(
        &self,
        accesses: &[PairPadAccess],
        direction: i32,
        max_length_um: i32,
    ) -> Vec<PairBreakout> {
        let mut candidates = Vec::new();
        for access in accesses {
            for contact in rank_pair_accesses(std::slice::from_ref(access), CONTACT_PAIRS_PER_LAYER)
            {
                let [p, n] = contact.contacts_um;
                for heading in DIRECTIONS {
                    let order = lane_order(heading, contact.contacts_um);
                    if order == 0 {
                        continue;
                    }
                    let offset = station_offset(heading, order, self.min_clearance_um);
                    let origin: Point = std::array::from_fn(|axis| {
                        (p[axis] + n[axis] - offset[axis]).div_euclid(2)
                    });
                    let grid = origin.map(|axis| (axis + STEP / 2).div_euclid(STEP) * STEP);
                    for base in [origin, grid] {
                        for step in [0, STEP, 2 * STEP] {
                            let positive = std::array::from_fn(|axis| {
                                base[axis] + step * direction * heading[axis]
                            });
                            let negative =
                                std::array::from_fn(|axis| positive[axis] + offset[axis]);
                            let points_um = [positive, negative];
                            let lengths_um = std::array::from_fn(|leg| {
                                let [x, y] = std::array::from_fn(|axis| {
                                    f64::from(points_um[leg][axis] - contact.contacts_um[leg][axis])
                                });
                                x.hypot(y).ceil() as i32
                            });
                            if lengths_um.iter().any(|&length| length > max_length_um)
                                || !native_points(points_um)
                                || self
                                    .legal_paths(access.layer, [&[p, positive], &[n, negative]])
                                    .is_err()
                            {
                                continue;
                            }
                            candidates.push(PairBreakout {
                                station: PairStation {
                                    layer: access.layer,
                                    points_um,
                                    heading,
                                },
                                contacts_um: contact.contacts_um,
                                lengths_um,
                            });
                        }
                    }
                }
            }
        }
        candidates.sort_unstable_by_key(|entry| {
            (
                entry.lengths_um[0].max(entry.lengths_um[1]),
                i64::from(entry.lengths_um[0]) + i64::from(entry.lengths_um[1]),
                entry.station,
                entry.contacts_um,
            )
        });
        candidates.dedup();
        candidates
    }
}

pub fn pair_breakouts(board: &Board, pair: &DifferentialPair) -> Result<[Vec<PairBreakout>; 2]> {
    let [start, goal] = pair_pad_accesses(board, pair)?;
    let budgets = std::array::from_fn(|_| Budget::new(0, 0, false));
    let transitions = ViaTransitions {
        through: false,
        partial: Default::default(),
    };
    let space = CoupledSpace::new(board, pair, &budgets, &transitions)?;
    Ok([
        space.breakouts(&start, 1, pair.max_breakout_um()),
        space.breakouts(&goal, -1, pair.max_breakout_um()),
    ])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoupledPlan {
    pub layer: CopperLayer,
    pub paths_um: [Vec<Point>; 2],
    pub via_moves: Vec<PairViaFanout>,
    pub common_sections: Vec<PairCommonSection>,
    pub start_breakout_um: [Vec<Point>; 2],
    pub goal_breakout_um: [Vec<Point>; 2],
    pub discontinuities: Vec<PairDiscontinuity>,
    pub matched_terminals: PairTerminals,
    runs: Vec<PairRun>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct PairRoutePreview {
    pub tracks_before: usize,
    pub tracks_after: usize,
    pub vias_before: usize,
    pub vias_after: usize,
    pub members_checked: usize,
    pub accepted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct PairPlanScore {
    pub coupling_length_um: [f64; 2],
    pub added_pair_vias: usize,
    pub breakout_length_um: [f64; 2],
}

fn polyline_length_um(path: &[Point]) -> f64 {
    path.windows(2)
        .map(|segment| {
            f64::from(segment[1][0] - segment[0][0]).hypot(f64::from(segment[1][1] - segment[0][1]))
        })
        .sum()
}

pub fn score_coupled_plan(plan: &CoupledPlan) -> PairPlanScore {
    let coupling_length_um = std::array::from_fn(|leg| {
        plan.common_sections
            .iter()
            .map(|section| polyline_length_um(&section.paths_um[leg]))
            .sum()
    });
    let breakout_length_um = std::array::from_fn(|leg| {
        polyline_length_um(&plan.start_breakout_um[leg])
            + polyline_length_um(&plan.goal_breakout_um[leg])
    });
    PairPlanScore {
        coupling_length_um,
        added_pair_vias: plan.via_moves.len(),
        breakout_length_um,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairCommonSection {
    pub layer: CopperLayer,
    pub paths_um: [Vec<Point>; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PairDiscontinuityKind {
    LayerChange,
    GeometryGap,
    PermittedBreakout,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PairDiscontinuity {
    pub kind: PairDiscontinuityKind,
    pub from_layer: CopperLayer,
    pub to_layer: CopperLayer,
    pub from_um: [Point; 2],
    pub to_um: [Point; 2],
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairSeparationWindow {
    pub id: String,
    pub from_um: [Point; 2],
    pub to_um: [Point; 2],
    pub geometry_key: String,
    pub review: String,
}

pub fn pair_separation_geometry_key(from_um: [Point; 2], to_um: [Point; 2]) -> String {
    format!(
        "{}:{};{}:{}",
        from_um[0][0], from_um[0][1], from_um[1][0], from_um[1][1]
    ) + &format!(
        ">{}:{};{}:{}",
        to_um[0][0], to_um[0][1], to_um[1][0], to_um[1][1]
    )
}

pub fn validate_pair_separation_windows(
    discontinuities: &[PairDiscontinuity],
    windows: &[PairSeparationWindow],
) -> Result<()> {
    let mut ids = BTreeSet::new();
    for window in windows {
        if window.id.trim().is_empty()
            || window.review.trim().is_empty()
            || !ids.insert(window.id.as_str())
            || window.from_um == window.to_um
        {
            return Err(
                "pair separation windows require unique IDs, review notes, and nonzero geometry"
                    .into(),
            );
        }
    }
    for gap in discontinuities
        .iter()
        .filter(|entry| entry.kind == PairDiscontinuityKind::GeometryGap)
    {
        if !windows.iter().any(|window| {
            let direct = window.from_um == gap.from_um && window.to_um == gap.to_um;
            let reversed = window.from_um == gap.to_um && window.to_um == gap.from_um;
            (direct || reversed)
                && window.geometry_key == pair_separation_geometry_key(gap.from_um, gap.to_um)
        }) {
            return Err("unreviewed differential-pair separation".into());
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PairRun {
    layer: CopperLayer,
    paths: [Vec<Point>; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PairSearchStop {
    BreakoutUnavailable,
    NoCommonLayer,
    SearchLimit,
    NoPath,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PairBlocker {
    pub object: String,
    pub obstructed_leg: &'static str,
    pub rejected_at_um: Point,
    pub mate_at_um: Point,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairSearch {
    pub plan: Option<CoupledPlan>,
    pub expanded_states: usize,
    pub via_candidates_considered: usize,
    pub stop: Option<PairSearchStop>,
    pub nearest_remaining_um: Option<u64>,
    pub blocker: Option<PairBlocker>,
}

#[derive(Debug, Clone, Copy)]
enum Previous {
    Pad(PairBreakout),
    Station {
        from: PairStation,
        bends: Option<[Point; 2]>,
        via: Option<(CompatiblePairVia, [Point; 2])>,
    },
}

#[derive(Debug, Clone, Copy)]
struct Label {
    cost: u64,
    previous: Previous,
}

fn paired_distance(start: [Point; 2], end: [Point; 2]) -> u64 {
    start
        .into_iter()
        .zip(end)
        .map(|(a, b)| super::distance(a, b) as u64)
        .sum()
}

impl CoupledSpace<'_> {
    fn successors(
        &self,
        from: PairStation,
    ) -> impl Iterator<Item = (PairStation, Option<[Point; 2]>, u64)> + '_ {
        let straight = from
            .points_um
            .map(|point| std::array::from_fn(|axis| point[axis] + STEP * from.heading[axis]));
        let direct = (native_points(straight)
            && self
                .legal_straight(from.layer, from.points_um, straight)
                .is_ok())
        .then(|| {
            (
                PairStation {
                    points_um: straight,
                    ..from
                },
                None,
                paired_distance(from.points_um, straight),
            )
        });
        let order = lane_order(from.heading, from.points_um);
        let stride = ((self.min_clearance_um / f64::from(STEP)).ceil() as i32 + 1) * STEP;
        let turns = DIRECTIONS.into_iter().filter_map(move |heading| {
            if cross(from.heading, heading) == 0
                || from.heading[0] * heading[0] + from.heading[1] * heading[1] < 0
            {
                return None;
            }
            let positive = std::array::from_fn(|axis| {
                from.points_um[0][axis] + stride * (from.heading[axis] + heading[axis])
            });
            let offset = station_offset(heading, order, self.min_clearance_um);
            let end = [
                positive,
                std::array::from_fn(|axis| positive[axis] + offset[axis]),
            ];
            if !native_points(end) {
                return None;
            }
            let turn = PairTurn {
                layer: from.layer,
                start: from.points_um,
                end,
                incoming: from.heading,
                outgoing: heading,
            };
            let paths = turn.points()?;
            self.legal_paths(from.layer, [&paths[0], &paths[1]]).ok()?;
            let bends = paths.map(|points| points[1]);
            Some((
                PairStation {
                    layer: from.layer,
                    points_um: end,
                    heading,
                },
                Some(bends),
                paired_distance(from.points_um, bends) + paired_distance(bends, end),
            ))
        });
        direct.into_iter().chain(turns)
    }

    fn search_corridor(
        &self,
        pair: &DifferentialPair,
        starts: &[PairBreakout],
        targets: &[PairBreakout],
        max_nodes: usize,
    ) -> PairSearch {
        let spans = compatible_pair_vias(self.board, pair);
        let mut goals = BTreeMap::new();
        let mut layers = BTreeMap::<_, Vec<_>>::new();
        for terminal in targets {
            if let std::collections::btree_map::Entry::Vacant(entry) = goals.entry(terminal.station)
            {
                entry.insert(*terminal);
                layers
                    .entry(terminal.station.layer)
                    .or_default()
                    .push(terminal.station.points_um);
            }
        }
        let mut frontier = BTreeSet::new();
        let mut labels = BTreeMap::new();
        let heuristic = |station: PairStation| {
            if spans.is_empty() {
                return layers
                    .get(&station.layer)?
                    .iter()
                    .map(|&end| paired_distance(station.points_um, end))
                    .min();
            }
            layers
                .iter()
                .flat_map(|(&layer, goals)| {
                    goals.iter().map(move |&end| {
                        paired_traversal_cost(
                            paired_distance(station.points_um, end),
                            usize::from(layer != station.layer),
                        )
                    })
                })
                .min()
        };
        for terminal in starts {
            let station = terminal.station;
            if let Some(distance) = heuristic(station)
                && let std::collections::btree_map::Entry::Vacant(label) = labels.entry(station)
            {
                let cost = terminal
                    .lengths_um
                    .into_iter()
                    .map(|length| length as u64)
                    .sum::<u64>();
                label.insert(Label {
                    cost,
                    previous: Previous::Pad(*terminal),
                });
                frontier.insert((cost + distance, distance, station));
            }
        }
        let mut search = PairSearch {
            plan: None,
            expanded_states: 0,
            via_candidates_considered: 0,
            stop: Some(PairSearchStop::NoPath),
            nearest_remaining_um: None,
            blocker: None,
        };
        if starts.is_empty() || targets.is_empty() {
            search.stop = Some(PairSearchStop::BreakoutUnavailable);
            search.blocker = self.blocker.take();
            return search;
        }
        if frontier.is_empty() {
            search.stop = Some(PairSearchStop::NoCommonLayer);
            return search;
        }
        self.blocker.take();
        while let Some((score, remaining, at)) = frontier.pop_first() {
            let cost = score - remaining;
            if labels[&at].cost != cost {
                continue;
            }
            search.nearest_remaining_um = Some(
                search
                    .nearest_remaining_um
                    .map_or(remaining, |best| best.min(remaining)),
            );
            if let Some(&end) = goals.get(&at) {
                let plan = rebuild_plan(at, end, &labels, pair.terminals.clone());
                if plan.runs.iter().all(|run| {
                    self.legal_paths(run.layer, [&run.paths[0], &run.paths[1]])
                        .is_ok()
                }) {
                    search.plan = Some(plan);
                    search.stop = None;
                    return search;
                }
            }
            if search.expanded_states == max_nodes {
                search.stop = Some(PairSearchStop::SearchLimit);
                break;
            }
            search.expanded_states += 1;
            let same_layer = self
                .successors(at)
                .map(|(next, bends, cost)| (next, bends, None, cost));
            let mut via_considered = 0;
            let layers = spans.iter().filter_map(|&span| {
                if at.layer != span.from && at.layer != span.to {
                    return None;
                }
                via_considered += 1;
                let fanout = pair_via_fanout_for_pitch(
                    at,
                    span,
                    pair_via_pitch_um(self.board, pair)
                        .ok()?
                        .max(self.min_clearance_um),
                )
                .ok()?;
                self.legal_via_fanout(pair, fanout).ok()?;
                Some((fanout.exit, None, Some(fanout), fanout.traversal_cost()))
            });
            for (next, bends, via, length) in same_layer.chain(layers) {
                let cost = cost + length;
                if labels.get(&next).is_some_and(|label| label.cost <= cost) {
                    continue;
                }
                labels.insert(
                    next,
                    Label {
                        cost,
                        previous: Previous::Station {
                            from: at,
                            bends,
                            via: via.map(|fanout| (fanout.transition, fanout.via_centers_um)),
                        },
                    },
                );
                if let Some(distance) = heuristic(next) {
                    frontier.insert((cost + distance, distance, next));
                }
            }
            search.via_candidates_considered += via_considered;
        }
        search.blocker = self.blocker.take();
        search
    }
}

fn simplify_collinear(path: &mut Vec<Point>) {
    let mut compact = Vec::<Point>::with_capacity(path.len());
    for point in path.drain(..) {
        if let [.., before, last] = compact.as_slice() {
            let a: [i64; 2] = std::array::from_fn(|axis| i64::from(last[axis] - before[axis]));
            let b: [i64; 2] = std::array::from_fn(|axis| i64::from(point[axis] - last[axis]));
            if a[0] * b[1] == a[1] * b[0] && a[0] * b[0] + a[1] * b[1] > 0 {
                *compact.last_mut().expect("at least two points") = point;
                continue;
            }
        }
        compact.push(point);
    }
    *path = compact;
}

fn rebuild_plan(
    mut at: PairStation,
    goal: PairBreakout,
    labels: &BTreeMap<PairStation, Label>,
    matched_terminals: Option<PairTerminals>,
) -> CoupledPlan {
    let mut steps = Vec::new();
    let start = loop {
        match labels[&at].previous {
            Previous::Pad(breakout) => break breakout,
            Previous::Station { from, bends, via } => {
                let fanout = via.map(|(transition, via_centers_um)| PairViaFanout {
                    entry: from,
                    exit: at,
                    via_centers_um,
                    transition,
                });
                steps.push((at, bends, fanout));
                at = from;
            }
        }
    };
    let pair_paths =
        |start: [Point; 2], end: [Point; 2]| std::array::from_fn(|leg| vec![start[leg], end[leg]]);
    let mut runs = Vec::new();
    let mut via_moves = Vec::new();
    let mut current = PairRun {
        layer: at.layer,
        paths: pair_paths(start.contacts_um, at.points_um),
    };
    for (station, bends, via) in steps.into_iter().rev() {
        if let Some(via) = via {
            for (path, center) in current.paths.iter_mut().zip(via.via_centers_um) {
                path.push(center);
            }
            runs.push(current);
            via_moves.push(via);
            current = PairRun {
                layer: station.layer,
                paths: pair_paths(via.via_centers_um, station.points_um),
            };
            continue;
        }
        for (leg, path) in current.paths.iter_mut().enumerate() {
            if let Some(bends) = bends {
                path.push(bends[leg]);
            }
            path.push(station.points_um[leg]);
        }
    }
    for (path, contact) in current.paths.iter_mut().zip(goal.contacts_um) {
        path.push(contact);
    }
    runs.push(current);
    for run in &mut runs {
        for path in &mut run.paths {
            path.dedup();
            simplify_collinear(path);
        }
    }
    let paths_um = std::array::from_fn(|leg| {
        let mut path = runs
            .iter()
            .flat_map(|run| run.paths[leg].iter().copied())
            .collect::<Vec<_>>();
        path.dedup();
        path
    });
    let start_breakout_um =
        std::array::from_fn(|leg| vec![start.contacts_um[leg], start.station.points_um[leg]]);
    let goal_breakout_um =
        std::array::from_fn(|leg| vec![goal.station.points_um[leg], goal.contacts_um[leg]]);
    let mut common_sections: Vec<_> = runs
        .iter()
        .map(|run| PairCommonSection {
            layer: run.layer,
            paths_um: run.paths.clone(),
        })
        .collect();
    if let Some(first) = common_sections.first_mut() {
        for (leg, path) in first.paths_um.iter_mut().enumerate() {
            if path.first() == Some(&start.contacts_um[leg]) {
                path.remove(0);
            }
        }
    }
    if let Some(last) = common_sections.last_mut() {
        for (leg, path) in last.paths_um.iter_mut().enumerate() {
            if path.last() == Some(&goal.contacts_um[leg]) {
                path.pop();
            }
        }
    }
    let discontinuities = pair_discontinuities(
        &common_sections,
        start.station.layer,
        start.station.points_um,
        start.contacts_um,
        goal.station.layer,
        goal.station.points_um,
        goal.contacts_um,
    );
    CoupledPlan {
        layer: at.layer,
        paths_um,
        via_moves,
        common_sections,
        start_breakout_um,
        goal_breakout_um,
        discontinuities,
        matched_terminals: matched_terminals.expect("pair search requires explicit terminals"),
        runs,
    }
}

fn pair_discontinuities(
    sections: &[PairCommonSection],
    start_layer: CopperLayer,
    start_station: [Point; 2],
    start_contacts: [Point; 2],
    goal_layer: CopperLayer,
    goal_station: [Point; 2],
    goal_contacts: [Point; 2],
) -> Vec<PairDiscontinuity> {
    let mut result = Vec::new();
    if start_station != start_contacts {
        result.push(PairDiscontinuity {
            kind: PairDiscontinuityKind::PermittedBreakout,
            from_layer: start_layer,
            to_layer: start_layer,
            from_um: start_contacts,
            to_um: start_station,
        });
    }
    for sections in sections.windows(2) {
        let from = &sections[0];
        let to = &sections[1];
        let from_um = std::array::from_fn(|leg| *from.paths_um[leg].last().unwrap());
        let to_um = std::array::from_fn(|leg| to.paths_um[leg][0]);
        let kind = if from.layer != to.layer {
            Some(PairDiscontinuityKind::LayerChange)
        } else if from_um != to_um {
            Some(PairDiscontinuityKind::GeometryGap)
        } else {
            None
        };
        if let Some(kind) = kind {
            result.push(PairDiscontinuity {
                kind,
                from_layer: from.layer,
                to_layer: to.layer,
                from_um,
                to_um,
            });
        }
    }
    if goal_station != goal_contacts {
        result.push(PairDiscontinuity {
            kind: PairDiscontinuityKind::PermittedBreakout,
            from_layer: goal_layer,
            to_layer: goal_layer,
            from_um: goal_station,
            to_um: goal_contacts,
        });
    }
    result
}

pub fn plan_coupled_pair(board: &Board, pair: &DifferentialPair) -> Result<Option<CoupledPlan>> {
    Ok(search_coupled_pair(board, pair, SEARCH_LIMIT)?.plan)
}

pub fn search_coupled_pair(
    board: &Board,
    pair: &DifferentialPair,
    max_nodes: usize,
) -> Result<PairSearch> {
    if !(1..=SEARCH_LIMIT).contains(&max_nodes) {
        return Err(format!("pair search nodes must be between 1 and {SEARCH_LIMIT}").into());
    }
    let [start, goal] = pair_pad_accesses(board, pair)?;
    let budgets = std::array::from_fn(|_| Budget::new(0, 0, false));
    let transitions = ViaTransitions {
        through: false,
        partial: Default::default(),
    };
    let space = CoupledSpace::new(board, pair, &budgets, &transitions)?;
    let starts = space.breakouts(&start, 1, pair.max_breakout_um());
    let goals = space.breakouts(&goal, -1, pair.max_breakout_um());
    Ok(space.search_corridor(pair, &starts, &goals, max_nodes))
}

pub fn apply_coupled_plan(board: &mut Board, pair_id: &str, plan: &CoupledPlan) -> Result<()> {
    let pair = board
        .differential_pairs
        .get(pair_id)
        .ok_or_else(|| format!("unknown differential pair {pair_id}"))?;
    let terminals = pair
        .terminals
        .as_ref()
        .ok_or("coupled routing requires explicit pair terminals")?;
    if terminals != &plan.matched_terminals {
        return Err("coupled plan matched endpoints changed after planning".into());
    }
    terminals.validate(board, &pair.nets)?;
    if matches!(plan.layer, CopperLayer::Inner(index) if index >= board.inner_copper_layers.len()) {
        return Err("undeclared copper layer for coupled routing".into());
    }
    if plan.paths_um.iter().any(|path| {
        path.len() < 2
            || path
                .iter()
                .flatten()
                .any(|coordinate| !(-LIMIT..=LIMIT).contains(coordinate))
    }) {
        return Err(
            "a coupled plan requires two nonempty paths in the native coordinate range".into(),
        );
    }
    let access = pair_pad_accesses(board, pair)?;
    for (end, groups) in access.iter().enumerate() {
        let run = if end == 0 {
            plan.runs.first()
        } else {
            plan.runs.last()
        }
        .ok_or("empty pair plan")?;
        let pads = groups
            .iter()
            .find(|group| group.layer == run.layer)
            .ok_or("coupled plan layer has no common pad access")?;
        for (path, points) in run.paths.iter().zip(&pads.points_um) {
            let pad_point =
                if end == 0 { path.first() } else { path.last() }.expect("nonempty pair path");
            if !points.contains(pad_point) {
                return Err("coupled plan endpoint is not on its matched pad access".into());
            }
        }
    }
    let baseline = super::plan::physical_issues(board);
    let mut candidate = board.clone();
    let transitions = ViaTransitions {
        through: false,
        partial: Default::default(),
    };
    for (after, run) in plan.runs.iter().enumerate() {
        for (net, path) in pair.nets.iter().zip(&run.paths) {
            let nodes = path
                .iter()
                .map(|&point| (point, run.layer))
                .collect::<Vec<_>>();
            super::append_path_geometry(&mut candidate, net, &nodes, &transitions);
        }
        if let Some(fanout) = plan.via_moves.get(after) {
            let expected = pair_via_fanout(board, pair, fanout.entry, fanout.transition)?;
            if &expected != fanout {
                return Err("coupled plan contains an invalid via transition".into());
            }
            if reuse_locked_pair_vias(board, pair, *fanout)
                .map_err(|_| "incompatible or incomplete locked via pair")?
            {
                continue;
            }
            let exact = match fanout.transition.scope {
                LayerSet::All => ViaTransitions {
                    through: true,
                    partial: Default::default(),
                },
                LayerSet::Span { from, to } => ViaTransitions {
                    through: false,
                    partial: BTreeSet::from([(from, to)]),
                },
                LayerSet::Single(_) => return Err("coupled via cannot span one layer".into()),
            };
            for (leg, net) in pair.nets.iter().enumerate() {
                let at = fanout.via_centers_um[leg];
                super::append_path_geometry(
                    &mut candidate,
                    net,
                    &[(at, fanout.entry.layer), (at, fanout.exit.layer)],
                    &exact,
                );
            }
        }
    }
    let violations = super::plan::physical_issues(&candidate);
    if let Some(issue) = violations.difference(&baseline).next() {
        let issue: serde_json::Value = serde_json::from_str(issue)?;
        return Err(format!(
            "coupled pair {pair_id} introduces {} on {}",
            issue["code"], issue["items"]
        )
        .into());
    }
    let nest = crate::ratsnest::Ratsnest::new(&candidate);
    for net in &pair.nets {
        let detail = nest.net(net);
        if !detail.links.is_empty() || !detail.missing_pads.is_empty() {
            return Err(format!("coupled pair {pair_id} leaves net {net} incomplete").into());
        }
    }
    *board = candidate;
    Ok(())
}

pub fn preview_coupled_plan(
    board: &Board,
    pair_id: &str,
    plan: &CoupledPlan,
) -> Result<PairRoutePreview> {
    let mut candidate = board.clone();
    let tracks_before = candidate.tracks.len();
    let vias_before = candidate.vias.len();
    apply_coupled_plan(&mut candidate, pair_id, plan)?;
    Ok(PairRoutePreview {
        tracks_before,
        tracks_after: candidate.tracks.len(),
        vias_before,
        vias_after: candidate.vias.len(),
        members_checked: 2,
        accepted: true,
    })
}

pub fn apply_coupled_plan_group(board: &mut Board, plans: &[(String, CoupledPlan)]) -> Result<()> {
    let mut candidate = board.clone();
    for (pair_id, plan) in plans {
        apply_coupled_plan(&mut candidate, pair_id, plan)?;
    }
    *board = candidate;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompatiblePairVia {
    pub from: CopperLayer,
    pub to: CopperLayer,
    pub scope: LayerSet,
}

pub fn compatible_pair_vias(board: &Board, pair: &DifferentialPair) -> Vec<CompatiblePairVia> {
    let [positive, negative] = pair
        .nets
        .each_ref()
        .map(|net| ViaTransitions::for_net(board, net));
    let count = board.inner_copper_layers.len() + 2;
    let mut common = Vec::new();
    for i in 0..count {
        for j in i + 1..count {
            let (from, to) = (CopperLayer::at(i, count), CopperLayer::at(j, count));
            if positive.partial.contains(&(from, to)) && negative.partial.contains(&(from, to)) {
                common.push(CompatiblePairVia {
                    from,
                    to,
                    scope: LayerSet::Span { from, to },
                });
            }
            if positive.through && negative.through {
                common.push(CompatiblePairVia {
                    from,
                    to,
                    scope: LayerSet::All,
                });
            }
        }
    }
    common
}

pub fn pair_via_pitch_um(board: &Board, pair: &DifferentialPair) -> Result<f64> {
    use crate::model::{ANNULUS, CLEARANCE, MIN_DRILL};
    for net in &pair.nets {
        board.require_net(net)?;
    }
    let dimensions = pair.nets.each_ref().map(|net| board.routing_via(net));
    for (net, [land, drill]) in pair.nets.iter().zip(dimensions) {
        if drill < MIN_DRILL || land - drill < 2 * ANNULUS {
            return Err(format!("invalid coupled via drill or annulus on {net}").into());
        }
    }
    let [[land_p, drill_p], [land_n, drill_n]] = dimensions;
    let edge_gap = board
        .copper_clearance(Some(&pair.nets[0]), Some(&pair.nets[1]))
        .max(f64::from(pair.spacing_um));
    let copper_pitch = (f64::from(land_p) + f64::from(land_n)) / 2.0 + edge_gap;
    let drill_pitch = (f64::from(drill_p) + f64::from(drill_n)) / 2.0 + CLEARANCE;
    Ok(copper_pitch.max(drill_pitch))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PairViaFanout {
    pub entry: PairStation,
    pub exit: PairStation,
    pub via_centers_um: [Point; 2],
    pub transition: CompatiblePairVia,
}

pub fn pair_via_fanout(
    board: &Board,
    pair: &DifferentialPair,
    entry: PairStation,
    transition: CompatiblePairVia,
) -> Result<PairViaFanout> {
    if !native_points(entry.points_um) || !DIRECTIONS.contains(&entry.heading) {
        return Err("invalid pair station at via transition".into());
    }
    if !compatible_pair_vias(board, pair).contains(&transition) {
        return Err("via transition does not have a compatible scope".into());
    }
    pair_via_fanout_for_pitch(
        entry,
        transition,
        pair_via_pitch_um(board, pair)?.max(pair_center_clearance_um(board, pair)),
    )
}

fn pair_via_fanout_for_pitch(
    entry: PairStation,
    transition: CompatiblePairVia,
    pitch: f64,
) -> Result<PairViaFanout> {
    let order = lane_order(entry.heading, entry.points_um);
    if order == 0 {
        return Err("via transition does not preserve pair polarity".into());
    }
    let target = if entry.layer == transition.from {
        transition.to
    } else if entry.layer == transition.to {
        transition.from
    } else {
        return Err("pair station layer is outside via transition".into());
    };
    let old_offset: Point =
        std::array::from_fn(|axis| entry.points_um[1][axis] - entry.points_um[0][axis]);
    let offset = station_offset(entry.heading, order, pitch);
    // Keep the widened station centered within half a micrometer per axis.
    let widen: Point = std::array::from_fn(|axis| (old_offset[axis] - offset[axis]).div_euclid(2));
    let run = STEP * (widen[0].abs().max(widen[1].abs()).div_euclid(STEP) + 1);
    let first: Point = std::array::from_fn(|axis| {
        entry.points_um[0][axis] + widen[axis] + run * entry.heading[axis]
    });
    let second = std::array::from_fn(|axis| first[axis] + offset[axis]);
    let via_centers_um = [first, second];
    let exit = PairStation {
        layer: target,
        points_um: entry
            .points_um
            .map(|point| std::array::from_fn(|axis| point[axis] + 2 * run * entry.heading[axis])),
        heading: entry.heading,
    };
    if !native_points(via_centers_um) || !native_points(exit.points_um) {
        return Err("via fanout exceeds native board coordinates".into());
    }
    Ok(PairViaFanout {
        entry,
        exit,
        via_centers_um,
        transition,
    })
}

fn reuse_locked_pair_vias(
    board: &Board,
    pair: &DifferentialPair,
    fanout: PairViaFanout,
) -> std::result::Result<bool, PairMoveBlock> {
    let mut matched = [false; 2];
    for (leg, net) in pair.nets.iter().enumerate() {
        for (id, via) in &board.vias {
            if via.at != fanout.via_centers_um[leg]
                || !board.same_electrical_net(&via.net, net)
                || !board.locked_copper.contains(&format!("via/{id}"))
            {
                continue;
            }
            let compatible = match (&via.span, fanout.transition.scope) {
                (None, LayerSet::All) => true,
                (Some(span), LayerSet::Span { from, to }) => {
                    let count = board.inner_copper_layers.len() + 2;
                    span.indices(&board.inner_copper_layers)
                        .is_ok_and(|(lo, hi)| {
                            (CopperLayer::at(lo, count), CopperLayer::at(hi, count)) == (from, to)
                        })
                }
                _ => false,
            };
            if !compatible || [via.diameter, via.drill] != board.routing_via(net) || matched[leg] {
                return Err(PairMoveBlock::IncompatibleViaReuse);
            }
            matched[leg] = true;
        }
    }
    match matched {
        [true, true] => Ok(true),
        [false, false] => Ok(false),
        _ => Err(PairMoveBlock::IncompatibleViaReuse),
    }
}

impl CoupledSpace<'_> {
    fn legal_via_fanout(
        &self,
        pair: &DifferentialPair,
        fanout: PairViaFanout,
    ) -> std::result::Result<(), PairMoveBlock> {
        let [positive, negative] = fanout.via_centers_um;
        let gap = self
            .board
            .copper_clearance(Some(&pair.nets[0]), Some(&pair.nets[1]))
            .max(f64::from(pair.spacing_um));
        let vias: [Copper; 2] = std::array::from_fn(|leg| Copper {
            land: None,
            a: fanout.via_centers_um[leg],
            b: fanout.via_centers_um[leg],
            radius: f64::from(self.legs[leg].via[0]) / 2.0,
            layers: fanout.transition.scope,
        });
        if vias[0].gap(&vias[1]) < gap - 1e-7
            || crate::geometry::drill_gap(
                positive,
                self.legs[0].via[1],
                negative,
                self.legs[1].via[1],
            ) < super::CLEARANCE - 1e-7
        {
            return Err(PairMoveBlock::InsufficientGap);
        }
        if !reuse_locked_pair_vias(self.board, pair, fanout)? {
            for (leg, space) in self.legs.iter().enumerate() {
                if !space.via(fanout.via_centers_um[leg], fanout.transition.scope) {
                    return Err(PairMoveBlock::ObstructedVia(leg));
                }
            }
        }
        for station in [fanout.entry, fanout.exit] {
            let paths: [[Point; 2]; 2] =
                std::array::from_fn(|leg| [station.points_um[leg], fanout.via_centers_um[leg]]);
            self.legal_paths(station.layer, [&paths[0], &paths[1]])?;
            for (leg, [a, b]) in paths.into_iter().enumerate() {
                let trace = Copper {
                    land: None,
                    a,
                    b,
                    layers: LayerSet::Single(station.layer),
                    radius: f64::from(self.legs[leg].trace_width) / 2.0,
                };
                if trace.gap(&vias[1 - leg]) < gap - 1e-7 {
                    return Err(PairMoveBlock::InsufficientGap);
                }
            }
        }
        Ok(())
    }
}

pub fn check_pair_via_fanout(
    board: &Board,
    pair: &DifferentialPair,
    fanout: PairViaFanout,
) -> Result<std::result::Result<(), PairMoveBlock>> {
    if fanout != pair_via_fanout(board, pair, fanout.entry, fanout.transition)? {
        return Ok(Err(PairMoveBlock::InvalidGeometry));
    }
    let budgets = std::array::from_fn(|_| Budget::new(0, 0, false));
    let transitions = ViaTransitions {
        through: false,
        partial: Default::default(),
    };
    Ok(CoupledSpace::new(board, pair, &budgets, &transitions)?.legal_via_fanout(pair, fanout))
}

pub fn paired_traversal_cost(planar_um: u64, transitions: usize) -> u64 {
    planar_um.saturating_add((transitions as u64).saturating_mul(2 * super::VIA_COST as u64))
}

impl PairViaFanout {
    pub fn traversal_cost(&self) -> u64 {
        let planar = paired_distance(self.entry.points_um, self.via_centers_um)
            + paired_distance(self.via_centers_um, self.exit.points_um);
        paired_traversal_cost(planar, 1)
    }
}

pub fn pair_pad_accesses(
    board: &Board,
    pair: &DifferentialPair,
) -> Result<[Vec<PairPadAccess>; 2]> {
    let terminals = pair
        .terminals
        .as_ref()
        .ok_or("coupled routing requires explicit pair terminals")?;
    if let Some((pair_id, _)) = board
        .differential_pairs
        .iter()
        .find(|(_, candidate)| *candidate == pair)
        && let Some(conflict) = crate::pairs::terminal_conflicts(&board.differential_pairs)
            .into_iter()
            .find(|conflict| {
                conflict.first_pair_id == *pair_id || conflict.second_pair_id == *pair_id
            })
    {
        return Err(format!(
            "differential pairs {} and {} both claim contact {}",
            conflict.first_pair_id, conflict.second_pair_id, conflict.shared_contact
        )
        .into());
    }
    terminals.validate(board, &pair.nets)?;
    let copper = items(board);
    let widths = pair_widths(board, pair);
    let end_accesses = |end: &PairEnd| -> Result<Vec<PairPadAccess>> {
        let mut layers = BTreeMap::<_, [Vec<_>; 2]>::new();
        let mut centers_um = [[0; 2]; 2];
        for (leg, name) in [&end.positive, &end.negative].into_iter().enumerate() {
            let pad = board
                .pad(name)
                .map_err(|_| format!("place matched pad {name} before routing the pair"))?;
            let item = copper
                .iter()
                .find(|item| &item.id == name)
                .expect("placed pad is a copper item");
            centers_um[leg] = std::array::from_fn(|axis| (pad.a[axis] + pad.b[axis]) / 2);
            for (point, layer) in
                pad_access(pad, item, widths[leg], board.inner_copper_layers.len())
            {
                layers.entry(layer).or_default()[leg].push(point);
            }
        }
        Ok(layers
            .into_iter()
            .filter_map(|(layer, points_um)| {
                points_um
                    .iter()
                    .all(|points| !points.is_empty())
                    .then_some(PairPadAccess {
                        layer,
                        points_um,
                        centers_um,
                    })
            })
            .collect())
    };
    Ok([
        end_accesses(&terminals.start)?,
        end_accesses(&terminals.goal)?,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Edit, edit};
    use serde_json::json;

    pub(super) fn board() -> Board {
        let edits = json!([
            {"op":"outline","min":[0,0],"max":[30,20]},
            {"op":"footprint","id":"EDGE","revision":1,"description":"Pair terminal","source":"test",
                "pads":{"P":{"at":[0,0],"diameter":0.6},"N":{"at":[0,1],"diameter":0.6}}},
            {"op":"place","id":"J1","part":"EDGE","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
            {"op":"place","id":"J2","part":"EDGE","library_revision":1,"at":[24,4],"rotation":0,"side":"top"},
            {"op":"connect","net":"DP","pads":["J1.P","J2.P"]},
            {"op":"connect","net":"DM","pads":["J1.N","J2.N"]},
            {"op":"differential_pair","id":"BUS","nets":["DP","DM"],"width_mm":0.25,"spacing_mm":0.25,
                "terminals":{"start":{"positive":"J1.P","negative":"J1.N"},
                             "goal":{"positive":"J2.P","negative":"J2.N"}}}
        ]);
        let mut board = Board::default();
        for change in serde_json::from_value::<Vec<Edit>>(edits).unwrap() {
            edit(&mut board, change, crate::parts::get).unwrap();
        }
        board
    }

    #[test]
    fn paired_access_uses_existing_pad_access_and_preserves_each_polarity() {
        let board = board();
        let ends = pair_pad_accesses(&board, &board.differential_pairs["BUS"]).unwrap();
        for (x, layers) in [4000, 24000].into_iter().zip(ends) {
            assert_eq!(
                layers,
                [PairPadAccess {
                    layer: CopperLayer::Top,
                    points_um: [vec![[x, 4000]], vec![[x, 5000]]],
                    centers_um: [[x, 4000], [x, 5000]],
                }]
            );
        }
        assert!(board.tracks.is_empty());
    }

    #[test]
    fn equal_cost_pair_accesses_use_layer_then_labeled_pad_coordinates() {
        let first = PairPadAccess {
            layer: CopperLayer::Top,
            points_um: [vec![[1, 0], [-1, 0]], vec![[0, 11], [0, 9]]],
            centers_um: [[0, 0], [0, 10]],
        };
        let later = PairPadAccess {
            layer: CopperLayer::Bottom,
            ..first.clone()
        };
        let ranked = rank_pair_accesses(&[later, first], 3);
        assert_eq!(
            ranked
                .iter()
                .map(|access| (access.layer, access.contacts_um))
                .collect::<Vec<_>>(),
            [
                (CopperLayer::Top, [[-1, 0], [0, 9]]),
                (CopperLayer::Top, [[-1, 0], [0, 11]]),
                (CopperLayer::Top, [[1, 0], [0, 9]]),
            ]
        );
    }

    #[test]
    fn minimum_center_clearance_uses_both_trace_widths_and_the_largest_gap_rule() {
        let mut board = board();
        assert_eq!(
            pair_center_clearance_um(&board, &board.differential_pairs["BUS"]),
            500.0
        );
        for change in [
            json!({"op":"net_class","name":"wide","revision":1,"trace_width":0.451,"clearance":0.3,
                   "via_land":0.6,"via_drill":0.3}),
            json!({"op":"assign_net_class","net":"DM","class":"wide"}),
        ] {
            edit(
                &mut board,
                serde_json::from_value(change).unwrap(),
                crate::parts::get,
            )
            .unwrap();
        }
        assert_eq!(
            pair_center_clearance_um(&board, &board.differential_pairs["BUS"]),
            650.5
        );
    }

    #[test]
    fn straight_pair_move_checks_a_legal_first_leg_and_blocked_mate() {
        let mut board = board();
        let movement = |board: &Board, inner_y| {
            check_pair_straight(
                board,
                &board.differential_pairs["BUS"],
                CopperLayer::Top,
                [[6000, 8000], [6000, inner_y]],
                [[12000, 8000], [12000, inner_y]],
            )
            .unwrap()
        };
        assert_eq!(movement(&board, 9000), Ok(()));
        assert_eq!(movement(&board, 8400), Err(PairMoveBlock::InsufficientGap));
        let change = serde_json::from_value(json!({
            "op":"keepout","id":"mate","min":[8,8.9],"max":[10,9.1]
        }))
        .unwrap();
        edit(&mut board, change, crate::parts::get).unwrap();
        assert_eq!(movement(&board, 9000), Err(PairMoveBlock::ObstructedLeg(1)));
    }

    #[test]
    fn synchronized_turn_checks_the_inside_corner_and_mutual_spacing() {
        let mut board = board();
        let mut turn = PairTurn {
            layer: CopperLayer::Top,
            start: [[6000, 4000], [6000, 5000]],
            end: [[12000, 9000], [11000, 9000]],
            incoming: [1, 0],
            outgoing: [0, 1],
        };
        let movement = |board: &Board, turn| {
            check_pair_turn(board, &board.differential_pairs["BUS"], turn).unwrap()
        };
        assert_eq!(
            movement(&board, turn),
            Ok([
                [[6000, 4000], [12000, 4000], [12000, 9000]],
                [[6000, 5000], [11000, 5000], [11000, 9000]],
            ])
        );
        assert_eq!(turn.member_lengths_um(), Some([11000.0, 9000.0]));
        turn.end[1][0] = 11600;
        assert_eq!(movement(&board, turn), Err(PairMoveBlock::InsufficientGap));
        turn.end[1][0] = 11000;
        let change = serde_json::from_value(json!({
            "op":"keepout","id":"inside","min":[10.95,4.95],"max":[11.05,5.05]
        }))
        .unwrap();
        edit(&mut board, change, crate::parts::get).unwrap();
        assert_eq!(movement(&board, turn), Err(PairMoveBlock::ObstructedLeg(1)));
    }

    #[test]
    fn diagonal_turn_intersections_are_exact_or_within_half_a_grid_unit_per_axis() {
        let turn = PairTurn {
            layer: CopperLayer::Top,
            start: [[6000, 4000], [6000, 5000]],
            end: [[12000, 7000], [11500, 7900]],
            incoming: [1, 0],
            outgoing: [1, 1],
        };
        assert_eq!(
            turn.points().unwrap().map(|leg| leg[1]),
            [[9000, 4000], [8600, 5000]]
        );
        let half = PairTurn {
            start: [[6000, 4000], [6000, 3000]],
            end: [[9001, 4000], [9001, 3000]],
            incoming: [1, 1],
            outgoing: [1, -1],
            ..turn
        };
        let corners = half.points().unwrap().map(|leg| leg[1]);
        assert_eq!(corners, [[7500, 5500], [7500, 4500]]);
        for (at, ideal) in corners
            .into_iter()
            .zip([[7500.5, 5500.5], [7500.5, 4500.5]])
        {
            for axis in 0..2 {
                assert!((f64::from(at[axis]) - ideal[axis]).abs() <= 0.5);
            }
        }
        let board = board();
        for turn in [turn, half] {
            assert!(
                check_pair_turn(&board, &board.differential_pairs["BUS"], turn)
                    .unwrap()
                    .is_ok()
            );
        }
    }

    #[test]
    fn pair_moves_reject_a_polarity_swap_in_a_narrow_exit() {
        let board = board();
        let pair = &board.differential_pairs["BUS"];
        let turn = PairTurn {
            layer: CopperLayer::Top,
            start: [[6000, 4000], [6000, 5000]],
            end: [[11000, 9000], [12000, 9000]],
            incoming: [1, 0],
            outgoing: [0, 1],
        };
        assert_eq!(
            check_pair_turn(&board, pair, turn).unwrap(),
            Err(PairMoveBlock::PolarityInversion)
        );
        let budgets = std::array::from_fn(|_| Budget::new(0, 0, false));
        let transitions = ViaTransitions {
            through: false,
            partial: Default::default(),
        };
        let space = CoupledSpace::new(&board, pair, &budgets, &transitions).unwrap();
        assert_eq!(
            space.legal_paths(
                CopperLayer::Top,
                [&[[7000, 7000], [9000, 9000]], &[[7000, 9000], [9000, 7000]]]
            ),
            Err(PairMoveBlock::PolarityInversion)
        );
    }

    #[test]
    fn breakout_limit_covers_the_two_jogs_and_not_the_pad_separation() {
        let board = board();
        let pair = &board.differential_pairs["BUS"];
        let [starts, goals] = pair_breakouts(&board, pair).unwrap();
        for end in [starts, goals] {
            let east = end
                .iter()
                .find(|candidate| candidate.station.heading == [1, 0])
                .unwrap();
            assert_eq!(east.lengths_um, [250, 250]);
            assert!(
                end.iter()
                    .flat_map(|candidate| candidate.lengths_um)
                    .all(|length| length <= 500)
            );
        }
        let restricted = DifferentialPair {
            max_breakout_um: Some(249),
            ..pair.clone()
        };
        assert!(
            pair_breakouts(&board, &restricted)
                .unwrap()
                .into_iter()
                .all(|end| end.is_empty())
        );
    }

    #[test]
    fn coupled_search_takes_both_legs_around_a_rectangular_obstruction() {
        let mut board = board();
        let change = serde_json::from_value(json!({
            "op":"keepout","id":"block","min":[10,2.5],"max":[14,6]
        }))
        .unwrap();
        edit(&mut board, change, crate::parts::get).unwrap();
        let pair = &board.differential_pairs["BUS"];
        let plan = plan_coupled_pair(&board, pair)
            .unwrap()
            .expect("common-layer route around keepout");
        assert_eq!(plan.layer, CopperLayer::Top);
        assert_eq!(plan.common_sections.len(), 1);
        assert_eq!(plan.common_sections[0].layer, CopperLayer::Top);
        assert_eq!(
            plan.discontinuities
                .iter()
                .filter(|item| item.kind == PairDiscontinuityKind::PermittedBreakout)
                .count(),
            2
        );
        for (leg, path) in plan.paths_um.iter().enumerate() {
            assert_eq!(path[0], [4000, 4000 + 1000 * leg as i32]);
            assert_eq!(path[path.len() - 1], [24000, 4000 + 1000 * leg as i32]);
            assert!(path.iter().any(|point| point[1] < 2375 || point[1] > 6125));
            assert_eq!(plan.start_breakout_um[leg][0], path[0]);
            assert_eq!(
                plan.start_breakout_um[leg][1],
                plan.common_sections[0].paths_um[leg][0]
            );
            assert_eq!(
                plan.goal_breakout_um[leg][0],
                plan.common_sections[0].paths_um[leg]
                    .last()
                    .copied()
                    .unwrap()
            );
            assert_eq!(plan.goal_breakout_um[leg][1], *path.last().unwrap());
        }
        assert_eq!(plan_coupled_pair(&board, pair).unwrap(), Some(plan));
        assert!(board.tracks.is_empty());
    }

    #[test]
    fn apply_rejects_a_plan_when_explicit_pair_polarity_changes() {
        let mut board = board();
        let plan = plan_coupled_pair(&board, &board.differential_pairs["BUS"])
            .unwrap()
            .unwrap();
        let terminals = board
            .differential_pairs
            .get_mut("BUS")
            .unwrap()
            .terminals
            .as_mut()
            .unwrap();
        std::mem::swap(&mut terminals.start.positive, &mut terminals.start.negative);
        assert!(
            apply_coupled_plan(&mut board, "BUS", &plan)
                .unwrap_err()
                .to_string()
                .contains("matched endpoints changed")
        );
        assert!(board.tracks.is_empty());
        assert!(board.vias.is_empty());
    }

    #[test]
    fn pair_preview_checks_both_members_without_mutating_the_board() {
        let board = board();
        let plan = plan_coupled_pair(&board, &board.differential_pairs["BUS"])
            .unwrap()
            .unwrap();
        let tracks = board.tracks.clone();
        let vias = board.vias.clone();
        let preview = preview_coupled_plan(&board, "BUS", &plan).unwrap();
        assert_eq!(preview.members_checked, 2);
        assert!(preview.accepted);
        assert!(preview.tracks_after > preview.tracks_before);
        assert_eq!(board.tracks, tracks);
        assert_eq!(board.vias, vias);
    }

    #[test]
    fn schematic_pair_manifest_preserves_explicit_terminal_polarity() {
        let board = board();
        let manifest = crate::schematic::Schematic::pair_terminal_manifest(&board).unwrap();
        let pair = manifest
            .iter()
            .find(|entry| entry.pair_id == "BUS")
            .unwrap();
        assert_eq!(pair.positive_net, "DP");
        assert_eq!(pair.negative_net, "DM");
        assert_eq!(pair.start_positive, "J1.P");
        assert_eq!(pair.start_negative, "J1.N");
        assert_eq!(pair.goal_positive, "J2.P");
        assert_eq!(pair.goal_negative, "J2.N");
    }

    #[test]
    fn pair_routing_reports_both_ids_and_shared_terminal_before_search() {
        let mut board = board();
        let duplicate = board.differential_pairs["BUS"].clone();
        board.differential_pairs.insert("AUX".into(), duplicate);
        let error = pair_pad_accesses(&board, &board.differential_pairs["BUS"]).unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains("BUS") && message.contains("AUX"),
            "{message}"
        );
        assert!(message.contains("J1.P"), "{message}");
    }

    #[test]
    fn physical_pair_spacing_uses_the_declared_measurement_tolerance() {
        let measurement = crate::pairs::PairSpacingMeasurement {
            expected_um: 500.0,
            measured_um: 500.08,
            tolerance_um: 0.1,
        };
        assert!((measurement.validate().unwrap() - 0.08).abs() < 1e-9);
        assert!(
            crate::pairs::PairSpacingMeasurement {
                measured_um: 500.11,
                ..measurement
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn reference_support_profile_locates_member_specific_gaps() {
        let gaps = crate::pairs::pair_reference_gaps(&[
            crate::pairs::PairReferenceSample {
                position_um: 0.0,
                supported: [true, true],
            },
            crate::pairs::PairReferenceSample {
                position_um: 100.0,
                supported: [true, false],
            },
            crate::pairs::PairReferenceSample {
                position_um: 200.0,
                supported: [true, false],
            },
            crate::pairs::PairReferenceSample {
                position_um: 300.0,
                supported: [true, true],
            },
        ])
        .unwrap();
        assert_eq!(
            gaps,
            [crate::pairs::PairReferenceGap {
                leg: 1,
                start_um: 100.0,
                end_um: 300.0
            }]
        );
    }

    #[test]
    fn pair_review_svg_shows_order_layers_and_named_separation_windows() {
        let board = board();
        let plan = plan_coupled_pair(&board, &board.differential_pairs["BUS"])
            .unwrap()
            .unwrap();
        let window = PairSeparationWindow {
            id: "review & approved".into(),
            from_um: [[10000, 5000], [10000, 6000]],
            to_um: [[11000, 5000], [11000, 6000]],
            geometry_key: "reviewed-geometry".into(),
            review: "approved escape".into(),
        };
        let svg = crate::router::pair_review_svg(
            &plan,
            &[window],
            crate::model::Rect {
                min: [0, 0],
                max: [30000, 20000],
            },
        )
        .unwrap();
        assert!(svg.contains("data-order=\"positive-first\""));
        assert!(svg.contains("data-layer=\"Top\""));
        assert!(svg.contains("review &amp; approved"));
    }

    #[test]
    fn dense_pair_bundle_preserves_distinct_connector_polarity_mappings() {
        let mut board = board();
        for change in [
            json!({"op":"place","id":"J3","part":"EDGE","library_revision":1,"at":[4,12],"rotation":0,"side":"top"}),
            json!({"op":"place","id":"J4","part":"EDGE","library_revision":1,"at":[24,12],"rotation":0,"side":"top"}),
            json!({"op":"connect","net":"CP","pads":["J3.N","J4.N"]}),
            json!({"op":"connect","net":"CN","pads":["J3.P","J4.P"]}),
            json!({"op":"differential_pair","id":"AUX","nets":["CP","CN"],"width_mm":0.25,"spacing_mm":0.25,
                "terminals":{"start":{"positive":"J3.N","negative":"J3.P"},"goal":{"positive":"J4.N","negative":"J4.P"}}}),
        ] {
            edit(
                &mut board,
                serde_json::from_value(change).unwrap(),
                crate::parts::get,
            )
            .unwrap();
        }
        for id in ["BUS", "AUX"] {
            let plan = plan_coupled_pair(&board, &board.differential_pairs[id])
                .unwrap()
                .unwrap();
            let terminals = board.differential_pairs[id].terminals.as_ref().unwrap();
            assert_eq!(plan.matched_terminals, *terminals);
            assert_eq!(plan.paths_um[0][0], plan.start_breakout_um[0][0]);
        }
        assert!(board.tracks.is_empty());
    }

    #[test]
    fn pair_group_rolls_back_when_a_later_plan_fails() {
        let mut board = board();
        let plan = plan_coupled_pair(&board, &board.differential_pairs["BUS"])
            .unwrap()
            .unwrap();
        let tracks = board.tracks.clone();
        let vias = board.vias.clone();
        let plans = [("BUS".into(), plan.clone()), ("BUS".into(), plan)];
        assert!(apply_coupled_plan_group(&mut board, &plans).is_err());
        assert_eq!(board.tracks, tracks);
        assert_eq!(board.vias, vias);
    }

    #[test]
    fn paired_search_reports_one_expansion_at_a_one_node_limit() {
        let board = board();
        let pair = &board.differential_pairs["BUS"];
        let stalled = search_coupled_pair(&board, pair, 1).unwrap();
        assert_eq!(stalled.expanded_states, 1);
        assert_eq!(stalled.stop, Some(PairSearchStop::SearchLimit));
        assert!(
            stalled
                .nearest_remaining_um
                .is_some_and(|distance| distance > 0)
        );
        assert!(stalled.plan.is_none());
        assert_eq!(search_coupled_pair(&board, pair, 1).unwrap(), stalled);
        let complete = search_coupled_pair(&board, pair, 1000).unwrap();
        assert!(complete.plan.is_some());
        assert!(complete.expanded_states <= 1000);
        assert!(board.tracks.is_empty());
    }

    #[test]
    fn pair_simplification_merges_only_collinear_forward_segments() {
        let mut path = vec![
            [0, 0],
            [250, 0],
            [500, 0],
            [500, 250],
            [500, 500],
            [500, 250],
            [750, 500],
        ];
        simplify_collinear(&mut path);
        assert_eq!(path, [[0, 0], [500, 0], [500, 500], [500, 250], [750, 500]]);
        let board = board();
        let plan = plan_coupled_pair(&board, &board.differential_pairs["BUS"])
            .unwrap()
            .unwrap();
        assert!(plan.paths_um.iter().all(|path| path.len() <= 4));
    }

    #[test]
    fn final_pair_plan_validation_rolls_back_both_legs_when_the_board_changes() {
        let mut board = board();
        let plan = plan_coupled_pair(&board, &board.differential_pairs["BUS"])
            .unwrap()
            .unwrap();
        let mut clear = board.clone();
        apply_coupled_plan(&mut clear, "BUS", &plan).unwrap();
        assert!(clear.tracks.values().any(|track| track.net == "DP"));
        assert!(clear.tracks.values().any(|track| track.net == "DM"));
        let change = serde_json::from_value(json!({
            "op":"keepout","id":"new-constraint","min":[10,4],"max":[12,5]
        }))
        .unwrap();
        edit(&mut board, change, crate::parts::get).unwrap();
        let before = board.clone();
        let error = apply_coupled_plan(&mut board, "BUS", &plan).unwrap_err();
        assert!(error.to_string().contains("keepout"), "{error}");
        assert_eq!(board, before);
    }

    #[test]
    fn paired_via_scopes_must_be_allowed_by_both_members() {
        let mut board = board();
        board.inner_copper_layers = vec!["L2".into(), "L3".into()];
        for (net, last) in [("DP", "L3"), ("DM", "bottom")] {
            let change = serde_json::from_value(json!({
                "op":"set_via_spans","net":net,"spans":[
                    {"from":"top","to":"L2"},{"from":"L2","to":last}
                ]
            }))
            .unwrap();
            edit(&mut board, change, crate::parts::get).unwrap();
        }
        let pair = &board.differential_pairs["BUS"];
        let [common]: [CompatiblePairVia; 1] =
            compatible_pair_vias(&board, pair).try_into().unwrap();
        assert_eq!(common.from, CopperLayer::Top);
        assert_eq!(common.to, CopperLayer::Inner(0));
        assert_eq!(
            common.scope,
            LayerSet::Span {
                from: CopperLayer::Top,
                to: CopperLayer::Inner(0)
            }
        );
        board.via_spans.clear();
        assert_eq!(
            compatible_pair_vias(&board, &board.differential_pairs["BUS"]).len(),
            6
        );
    }

    #[test]
    fn pair_via_pitch_preserves_clearance_between_lands_and_validates_annuli() {
        let mut board = board();
        assert_eq!(
            pair_via_pitch_um(&board, &board.differential_pairs["BUS"]).unwrap(),
            850.0
        );
        for change in [
            json!({"op":"net_class","name":"wide","revision":1,"trace_width":0.25,"clearance":0.4,
                   "via_land":0.901,"via_drill":0.5}),
            json!({"op":"assign_net_class","net":"DM","class":"wide"}),
        ] {
            edit(
                &mut board,
                serde_json::from_value(change).unwrap(),
                crate::parts::get,
            )
            .unwrap();
        }
        assert_eq!(
            pair_via_pitch_um(&board, &board.differential_pairs["BUS"]).unwrap(),
            1150.5
        );
        board.net_classes.get_mut("wide").unwrap().via_land = 600;
        assert!(
            pair_via_pitch_um(&board, &board.differential_pairs["BUS"])
                .unwrap_err()
                .to_string()
                .contains("annulus on DM")
        );
    }

    #[test]
    fn via_fanout_widens_both_legs_then_restores_the_entry_lane_order() {
        let board = board();
        let pair = &board.differential_pairs["BUS"];
        let entry = PairStation {
            layer: CopperLayer::Top,
            points_um: [[8500, 7000], [8500, 7500]],
            heading: [1, 0],
        };
        let transition = compatible_pair_vias(&board, pair)[0];
        let forward = pair_via_fanout(&board, pair, entry, transition).unwrap();
        assert_eq!(forward.via_centers_um, [[8750, 6825], [8750, 7675]]);
        assert_eq!(forward.exit.points_um, [[9000, 7000], [9000, 7500]]);
        let backwards = PairStation {
            heading: [-1, 0],
            ..forward.exit
        };
        let reverse = pair_via_fanout(&board, pair, backwards, transition).unwrap();
        assert_eq!(reverse.via_centers_um, forward.via_centers_um);
        assert_eq!(reverse.exit.points_um, entry.points_um);
        assert_eq!(reverse.exit.layer, entry.layer);
    }

    #[test]
    fn paired_via_checks_both_barrels_against_a_via_only_keepout() {
        let mut board = board();
        let pair = &board.differential_pairs["BUS"];
        let entry = PairStation {
            layer: CopperLayer::Top,
            points_um: [[8500, 7000], [8500, 7500]],
            heading: [1, 0],
        };
        let fanout =
            pair_via_fanout(&board, pair, entry, compatible_pair_vias(&board, pair)[0]).unwrap();
        assert_eq!(check_pair_via_fanout(&board, pair, fanout).unwrap(), Ok(()));
        let change = serde_json::from_value(json!({
            "op":"keepout","id":"barrel","min":[8.7,7.62],"max":[8.8,7.72],
            "restrictions":{"tracks":false,"vias":true}
        }))
        .unwrap();
        edit(&mut board, change, crate::parts::get).unwrap();
        assert_eq!(
            check_pair_via_fanout(&board, &board.differential_pairs["BUS"], fanout).unwrap(),
            Err(PairMoveBlock::ObstructedVia(1))
        );
        assert!(board.vias.is_empty());
    }

    #[test]
    fn paired_moves_with_equal_planar_length_prefer_fewer_transitions() {
        let board = board();
        let pair = &board.differential_pairs["BUS"];
        let entry = PairStation {
            layer: CopperLayer::Top,
            points_um: [[8500, 7000], [8500, 7500]],
            heading: [1, 0],
        };
        let fanout =
            pair_via_fanout(&board, pair, entry, compatible_pair_vias(&board, pair)[0]).unwrap();
        let planar = paired_distance(entry.points_um, fanout.via_centers_um)
            + paired_distance(fanout.via_centers_um, fanout.exit.points_um);
        assert_eq!(paired_traversal_cost(planar, 0), planar);
        assert_eq!(paired_traversal_cost(planar, 1), fanout.traversal_cost());
        assert!(paired_traversal_cost(planar, 0) < paired_traversal_cost(planar, 1));
        assert!(paired_traversal_cost(planar, 1) < paired_traversal_cost(planar, 2));
    }

    #[test]
    fn coupled_vias_carry_both_legs_around_a_top_only_wall() {
        let mut board = board();
        let change = serde_json::from_value(json!({
            "op":"keepout","id":"wall","min":[10,0],"max":[13,20],"layers":["top"]
        }))
        .unwrap();
        edit(&mut board, change, crate::parts::get).unwrap();
        let plan = plan_coupled_pair(&board, &board.differential_pairs["BUS"])
            .unwrap()
            .unwrap();
        assert_eq!(plan.via_moves.len(), 2);
        assert_eq!(
            plan.runs.iter().map(|run| run.layer).collect::<Vec<_>>(),
            [CopperLayer::Top, CopperLayer::Bottom, CopperLayer::Top]
        );
        let score = score_coupled_plan(&plan);
        assert_eq!(score.added_pair_vias, 2);
        assert!(score.coupling_length_um.iter().all(|length| *length > 0.0));
        assert!(score.breakout_length_um.iter().all(|length| *length > 0.0));
        assert!(
            plan.discontinuities
                .iter()
                .any(|item| item.kind == PairDiscontinuityKind::LayerChange)
        );
        apply_coupled_plan(&mut board, "BUS", &plan).unwrap();
        assert_eq!(board.vias.len(), 4);
        assert!(crate::geometry::check(&board).is_empty());
    }

    #[test]
    fn pair_discontinuities_identify_same_layer_geometry_gaps() {
        let sections = [
            PairCommonSection {
                layer: CopperLayer::Top,
                paths_um: [vec![[0, 0], [10, 0]], vec![[0, 1], [10, 1]]],
            },
            PairCommonSection {
                layer: CopperLayer::Top,
                paths_um: [vec![[12, 0], [20, 0]], vec![[12, 1], [20, 1]]],
            },
        ];
        let found = pair_discontinuities(
            &sections,
            CopperLayer::Top,
            [[0, 0], [0, 1]],
            [[0, 0], [0, 1]],
            CopperLayer::Top,
            [[20, 0], [20, 1]],
            [[20, 0], [20, 1]],
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, PairDiscontinuityKind::GeometryGap);
    }

    #[test]
    fn separation_windows_require_and_preserve_a_named_review() {
        let discontinuity = PairDiscontinuity {
            kind: PairDiscontinuityKind::GeometryGap,
            from_layer: CopperLayer::Top,
            to_layer: CopperLayer::Top,
            from_um: [[10, 0], [10, 1]],
            to_um: [[12, 0], [12, 1]],
        };
        assert!(
            validate_pair_separation_windows(std::slice::from_ref(&discontinuity), &[]).is_err()
        );
        let windows = [PairSeparationWindow {
            id: "connector-escape".into(),
            from_um: discontinuity.from_um,
            to_um: discontinuity.to_um,
            geometry_key: pair_separation_geometry_key(discontinuity.from_um, discontinuity.to_um),
            review: "approved connector fanout exception".into(),
        }];
        validate_pair_separation_windows(&[discontinuity], &windows).unwrap();
        assert_eq!(windows[0].id, "connector-escape");
        assert_eq!(windows[0].review, "approved connector fanout exception");
    }

    #[test]
    fn separation_window_expires_when_copper_endpoints_move() {
        let window = PairSeparationWindow {
            id: "review-1".into(),
            from_um: [[10, 0], [10, 1]],
            to_um: [[12, 0], [12, 1]],
            geometry_key: pair_separation_geometry_key([[10, 0], [10, 1]], [[12, 0], [12, 1]]),
            review: "accepted".into(),
        };
        let moved = PairDiscontinuity {
            kind: PairDiscontinuityKind::GeometryGap,
            from_layer: CopperLayer::Top,
            to_layer: CopperLayer::Top,
            from_um: [[10, 0], [10, 1]],
            to_um: [[13, 0], [13, 1]],
        };
        assert!(validate_pair_separation_windows(&[moved], &[window]).is_err());
    }

    #[test]
    fn reuse_requires_both_locked_vias_and_keeps_their_existing_ids() {
        let mut board = board();
        let add = |board: &mut Board, change| {
            edit(
                board,
                serde_json::from_value(change).unwrap(),
                crate::parts::get,
            )
            .unwrap()
        };
        add(
            &mut board,
            json!({"op":"keepout","id":"wall","min":[10,0],"max":[13,20],"layers":["top"]}),
        );
        let plan = plan_coupled_pair(&board, &board.differential_pairs["BUS"])
            .unwrap()
            .unwrap();
        for (number, fanout) in plan.via_moves.iter().enumerate() {
            for (leg, net) in ["DP", "DM"].into_iter().enumerate() {
                let id = format!("locked-{number}-{leg}");
                let at = fanout.via_centers_um[leg].map(|value| f64::from(value) / 1000.0);
                add(
                    &mut board,
                    json!({"op":"via","id":id,"net":net,"at":at,"diameter":0.6,"drill":0.3}),
                );
                add(
                    &mut board,
                    json!({"op":"lock_copper","objects":[format!("via/{id}")]}),
                );
                let expected = if leg == 0 {
                    Err(PairMoveBlock::IncompatibleViaReuse)
                } else {
                    Ok(())
                };
                assert_eq!(
                    check_pair_via_fanout(&board, &board.differential_pairs["BUS"], *fanout)
                        .unwrap(),
                    expected
                );
            }
        }
        let vias = board.vias.clone();
        let locks = board.locked_copper.clone();
        apply_coupled_plan(&mut board, "BUS", &plan).unwrap();
        assert_eq!(board.vias, vias);
        assert_eq!(board.locked_copper, locks);
        assert!(crate::geometry::check(&board).is_empty());
    }
}
