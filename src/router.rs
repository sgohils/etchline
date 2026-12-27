use crate::geometry::{
    Connectivity, Copper, CopperLayer, Item, KeepoutClass, LayerSet, drill_gap, hole_extent,
    intersects_keepout_on_layers, items, within_profile,
};
use crate::model::{
    Board, CLEARANCE, Keepout, MechanicalHole, Pad, Point, Rect, Result, Side, Track, Via, ViaSpan,
    point,
};
pub(crate) mod completion;
mod coupled;
mod diagnostics;
mod plan;
mod trace;
pub(crate) mod transcript;

pub(crate) use coupled::PairTuningQuery;
pub(crate) use coupled::uncoupled_intervals;
pub use coupled::{
    ApplyPairTuning, CompatiblePairVia, CoupledPlan, PairBlocker, PairBreakout, PairCommonSection,
    PairDiscontinuity, PairDiscontinuityKind, PairGroupPriorityReport, PairGroupTuningOutcome,
    PairGroupTuningReport, PairGroupTuningStatus, PairGroupWorkGrant, PairMoveBlock, PairPadAccess,
    PairPlanScore, PairRoutePreview, PairSearch, PairSearchStop, PairSeparationWindow, PairStation,
    PairTurn, PairViaFanout, RankedPairAccess, RankedTuning, TromboneCandidate, TuningAmplitude,
    TuningSearch, TuningWindow, allocate_pair_group_work, apply_coupled_plan,
    apply_coupled_plan_group, check_pair_straight, check_pair_turn, check_pair_via_fanout,
    compatible_pair_vias, pair_breakouts, pair_center_clearance_um, pair_member_lengths_um,
    pair_pad_accesses, pair_separation_geometry_key, pair_trombone_candidate,
    pair_tuning_alternatives, pair_tuning_amplitude, pair_tuning_windows, pair_via_fanout,
    pair_via_pitch_um, paired_traversal_cost, plan_coupled_pair, preview_coupled_plan,
    rank_pair_accesses, rank_pair_group_priorities, rank_pair_tunings, score_coupled_plan,
    search_coupled_pair, search_pair_tunings, validate_pair_separation_windows,
};
pub use diagnostics::{BlockedConnection, Unresolved};
pub(crate) use plan::{CoupledRouteBlocked, Options, RetryStats, run};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::num::NonZeroU32;
use std::rc::Rc;
pub use trace::pair_review_svg;
pub(crate) use trace::{density_svg, pressure_svg};

const STEP: i32 = 250;
const TILE: i32 = 2000;
const STATIC_CLEARANCE_CACHE_LIMIT: usize = 32_768;
pub(crate) const SEARCH_LIMIT: usize = 12_000;
pub(crate) const SEARCH_PAIRS: usize = 12;
const RETRY_LIMIT: usize = 6;
const RETRY_NETS: usize = 3;
const RETRY_NODES: usize = 144_000;
const RETRY_TRIAL_NODES: usize = RETRY_NODES / RETRY_LIMIT;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OccupancyRequest {
    origin_mm: [f64; 2],
    tile_mm: f64,
    columns: usize,
    rows: usize,
}

pub(crate) fn tile_occupancy(
    board: &Board,
    request: OccupancyRequest,
) -> Result<serde_json::Value> {
    let tile_um = crate::model::size(request.tile_mm)?;
    if !(100..=100_000).contains(&tile_um)
        || request.columns == 0
        || request.rows == 0
        || request.columns.saturating_mul(request.rows) > 1024
    {
        return Err(
            "router occupancy grid requires a 0.1–100 mm tile and 1–1024 total cells".into(),
        );
    }
    let origin = point(request.origin_mm)?;
    let layers = (0..board.inner_copper_layers.len() + 2)
        .map(|index| CopperLayer::at(index, board.inner_copper_layers.len() + 2))
        .collect::<Vec<_>>();
    let mut occupied = BTreeMap::<String, BTreeMap<(usize, usize), BTreeSet<String>>>::new();
    for layer in &layers {
        occupied.insert(
            layer_name(*layer, &board.inner_copper_layers).to_owned(),
            BTreeMap::new(),
        );
    }
    let mut insert_bounds = |layer: CopperLayer, id: String, min: [f64; 2], max: [f64; 2]| {
        let name = layer_name(layer, &board.inner_copper_layers).to_owned();
        let start = [0, 1].map(|axis| {
            ((min[axis] - f64::from(origin[axis])) / f64::from(tile_um)).floor() as i64
        });
        let end = [0, 1].map(|axis| {
            ((max[axis] - f64::from(origin[axis])) / f64::from(tile_um)).floor() as i64
        });
        for column in start[0].max(0)..=end[0].min(request.columns as i64 - 1) {
            for row in start[1].max(0)..=end[1].min(request.rows as i64 - 1) {
                occupied
                    .get_mut(&name)
                    .expect("known copper layer")
                    .entry((column as usize, row as usize))
                    .or_default()
                    .insert(id.clone());
            }
        }
    };
    for item in items(board) {
        for layer in &layers {
            let Some(copper) = item.copper_on_layer(*layer) else {
                continue;
            };
            let (mut min, mut max) = copper.core_bounds();
            for axis in 0..2 {
                min[axis] -= copper.radius;
                max[axis] += copper.radius;
            }
            insert_bounds(*layer, item.id.clone(), min, max);
        }
    }
    for (id, keepout) in &board.keepouts {
        let bounds = keepout.bounds();
        for layer in &layers {
            if keepout.includes_layer(layer_name(*layer, &board.inner_copper_layers)) {
                insert_bounds(
                    *layer,
                    format!("keepout/{id}"),
                    bounds.min.map(f64::from),
                    bounds.max.map(f64::from),
                );
            }
        }
    }
    let mut corridor_pressure = Vec::new();
    let occupied_cells = occupied.into_iter().map(|(layer, cells)| {
        let mut corridors = (0..request.rows).map(|row| {
            let objects: BTreeSet<_> = cells.iter()
                .filter(|((_, cell_row), _)| *cell_row == row)
                .flat_map(|(_, objects)| objects.iter().cloned())
                .collect();
            let existing_copper = objects.iter().filter(|id| id.starts_with("track/") || id.starts_with("via/")).count();
            serde_json::json!({"row":row,"pressure":objects.len(),"existing_copper":existing_copper,
                "placement_obstacles":objects.len()-existing_copper,"objects":objects})
        }).collect::<Vec<_>>();
        corridors.sort_by_key(|corridor| (
            corridor["pressure"].as_u64().unwrap_or(0),
            corridor["row"].as_u64().unwrap_or(0),
        ));
        corridor_pressure.push(serde_json::json!({"layer":layer,"ranked_rows":corridors}));
        let mut existing = BTreeSet::new();
        let mut placement = BTreeSet::new();
        let cells: Vec<_> = cells.into_iter().map(|((column, row), objects)| {
            for id in &objects {
                if id.starts_with("track/") || id.starts_with("via/") { existing.insert(id.clone()); }
                else { placement.insert(id.clone()); }
            }
            let existing_copper = objects.iter().filter(|id| id.starts_with("track/") || id.starts_with("via/")).count();
            serde_json::json!({"column":column,"row":row,"existing_copper":existing_copper,
                "placement_obstacles":objects.len()-existing_copper,"objects":objects})
        }).collect();
        serde_json::json!({"layer":layer,"occupied_cell_count":cells.len(),
            "attribution_totals":{"existing_copper":existing.len(),"placement_obstacles":placement.len()},"cells":cells})
    }).collect::<Vec<_>>();
    Ok(
        serde_json::json!({"coordinate_unit":"um","origin_um":origin,"tile_um":tile_um,
        "columns":request.columns,"rows":request.rows,"occupied_cells":occupied_cells,
        "corridor_pressure":{"method":"distinct obstacle IDs per grid row","ranking":"ascending pressure, then row index","layers":corridor_pressure}}),
    )
}
const DIRECTIONS: [Point; 8] = [
    [1, 0],
    [0, 1],
    [-1, 0],
    [0, -1],
    [1, 1],
    [-1, 1],
    [-1, -1],
    [1, -1],
];
type Node = (Point, CopperLayer);

fn face_layer(side: Side) -> CopperLayer {
    match side {
        Side::Top => CopperLayer::Top,
        Side::Bottom => CopperLayer::Bottom,
    }
}

fn routing_layers(inner_count: usize) -> impl Iterator<Item = CopperLayer> {
    [CopperLayer::Top, CopperLayer::Bottom]
        .into_iter()
        .chain((0..inner_count).map(CopperLayer::Inner))
}

pub(crate) mod via_review;

struct ViaTransitions {
    through: bool,
    partial: BTreeSet<(CopperLayer, CopperLayer)>,
}

impl ViaTransitions {
    fn for_net(board: &Board, net: &str) -> Self {
        let mut transitions = Self {
            through: true,
            partial: BTreeSet::new(),
        };
        if let Some(spans) = board.via_spans.get(net) {
            transitions.through = false;
            for span in spans {
                let count = board.inner_copper_layers.len() + 2;
                let (lo, hi) = span
                    .indices(&board.inner_copper_layers)
                    .expect("validated routing span");
                if lo == 0 && hi + 1 == count {
                    transitions.through = true;
                } else {
                    transitions
                        .partial
                        .insert((CopperLayer::at(lo, count), CopperLayer::at(hi, count)));
                }
            }
        }
        transitions
    }

    fn scope(&self, from: CopperLayer, to: CopperLayer) -> Option<LayerSet> {
        let (from, to) = (from.min(to), from.max(to));
        if from == to {
            None
        } else if self.partial.contains(&(from, to)) {
            Some(LayerSet::Span { from, to })
        } else {
            self.through.then_some(LayerSet::All)
        }
    }
}
type Path = Vec<Node>;

type LabelId = NonZeroU32;

#[derive(Clone, Copy)]
struct SearchState {
    node: Node,
    cost: i32,
    parent: Option<LabelId>,
    last_via: Option<LabelId>,
}

#[derive(Default)]
struct SearchLabels {
    by_node: HashMap<Node, LabelId>,
    states: Vec<SearchState>,
    vias: Vec<(Point, LayerSet)>,
}

impl SearchLabels {
    fn id(index: usize) -> LabelId {
        LabelId::new(u32::try_from(index + 1).expect("routing search label count fits u32"))
            .expect("routing label is one based")
    }

    fn state(&self, id: LabelId) -> SearchState {
        self.states[id.get() as usize - 1]
    }

    fn assign(&mut self, state: SearchState) {
        if let Some(&index) = self.by_node.get(&state.node) {
            self.states[index.get() as usize - 1] = state;
        } else {
            self.by_node.insert(state.node, Self::id(self.states.len()));
            self.states.push(state);
        }
    }

    fn via(&mut self, transition: (Point, LayerSet)) -> LabelId {
        let id = Self::id(self.vias.len());
        self.vias.push(transition);
        id
    }

    fn transition(&self, id: LabelId) -> (Point, LayerSet) {
        self.vias[id.get() as usize - 1]
    }
}

pub fn parse(command: &str) -> Result<(Option<&str>, Option<Point>)> {
    match command.split_whitespace().collect::<Vec<_>>().as_slice() {
        ["route"] => Ok((None, None)),
        ["route", net] => Ok((Some(net), None)),
        ["route", net, "through", coordinate] => {
            let (x, y) = coordinate
                .split_once(',')
                .ok_or("expected waypoint x,y in mm")?;
            Ok((Some(net), Some(point([x.parse()?, y.parse()?])?)))
        }
        _ => Err("expected route [NET [through X,Y]]".into()),
    }
}

struct Space<'a> {
    outline: Rect,
    profile: Option<&'a crate::profile::Profile>,
    keepouts: KeepoutIndex<'a>,
    holes: &'a BTreeMap<String, MechanicalHole>,
    locked_copper: &'a BTreeSet<String>,
    items: Vec<(Item<'a>, f64)>,

    net_identity: String,
    trace_width: i32,
    permissible_layers: Option<u64>,
    rule_clearance: i32,
    inner_count: usize,
    inner_layers: &'a [String],
    via: [i32; 2],
    transitions: &'a ViaTransitions,
    budget: &'a Budget,
    dense: bool,
}

#[derive(Clone, Copy)]
enum Rejection {
    Outline,
    Keepout,
    Clearance,
    LockedCopper,
}

const REJECTION_NAMES: [&str; 4] = ["outline", "keepout", "clearance", "locked_copper"];
type RejectionCounts = [usize; REJECTION_NAMES.len()];

#[derive(Clone, serde::Serialize)]
struct Frontier {
    at_um: Point,
    layer: String,
    nearest_target_um: Point,
    distance_um: i32,
    stop_reason: &'static str,
}

impl Frontier {
    fn rank(&self) -> (bool, i32, Point, &str, Point) {
        (
            self.stop_reason != "no_path",
            self.distance_um,
            self.at_um,
            &self.layer,
            self.nearest_target_um,
        )
    }
}

#[derive(Clone, serde::Serialize)]
struct TerminalAccess {
    object: String,
    at_um: Point,
    layer: String,
}

#[derive(Clone, serde::Serialize)]
struct ChosenPath {
    terminals: [TerminalAccess; 2],
    cost: CostComponents,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct StaticProbe {
    endpoints: [Point; 2],
    layers: LayerSet,
    radius_bits: u64,
    drill: Option<i32>,
    rule_clearance: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TileBounds {
    min: Point,
    max: Point,
    scope: LayerSet,
}

impl TileBounds {
    fn new(copper: &Copper, margin: f64) -> Self {
        let (min, max) = copper.core_bounds();
        let margin = copper.radius + margin;
        Self {
            min: min.map(|v| ((v - margin).floor() as i32).div_euclid(TILE)),
            max: max.map(|v| ((v + margin).ceil() as i32).div_euclid(TILE)),
            scope: copper.layers,
        }
    }

    fn points(self) -> impl Iterator<Item = Point> {
        (self.min[0]..=self.max[0])
            .flat_map(move |x| (self.min[1]..=self.max[1]).map(move |y| [x, y]))
    }

    fn keys(self, inner_count: usize) -> impl Iterator<Item = (Point, CopperLayer)> {
        self.points()
            .flat_map(move |at| tile_layers(self.scope, inner_count).map(move |layer| (at, layer)))
    }
}

#[derive(Default)]
struct ObstacleIndex {
    by_tile: HashMap<(Point, CopperLayer), Vec<usize>>,
    bounds: Vec<Vec<TileBounds>>,
    inner_count: usize,
    reused_records: usize,
    rebuilt_records: usize,
    updates: usize,
    total_reused_records: usize,
    total_rebuilt_records: usize,
}

impl ObstacleIndex {
    fn update(&mut self, items: &[(Item<'_>, f64)], inner_count: usize) {
        self.reused_records = 0;
        self.rebuilt_records = 0;
        self.updates += 1;
        if inner_count != self.inner_count {
            self.by_tile.clear();
            self.bounds.clear();
            self.inner_count = inner_count;
        }
        let previous = std::mem::take(&mut self.bounds);
        for (index, (item, clearance)) in items.iter().enumerate() {
            let mut next: Vec<_> = item
                .lands()
                .map(|land| TileBounds::new(land, *clearance))
                .collect();
            if let Some(bore) = item.bore() {
                let margin = if item.has_layer_overrides() {
                    CLEARANCE.max(*clearance)
                } else {
                    CLEARANCE
                };
                next.push(TileBounds::new(&bore, margin));
            }
            let old = previous.get(index).map(Vec::as_slice).unwrap_or_default();
            if next != old {
                self.rebuilt_records += 1;
                self.remove(index, old);
                for key in next.iter().flat_map(|bounds| bounds.keys(inner_count)) {
                    let entries = self.by_tile.entry(key).or_default();
                    if let Err(position) = entries.binary_search(&index) {
                        entries.insert(position, index);
                    }
                }
            } else {
                self.reused_records += 1;
            }
            self.bounds.push(next);
        }
        for (index, bounds) in previous.iter().enumerate().skip(items.len()) {
            self.remove(index, bounds);
        }
        self.total_reused_records += self.reused_records;
        self.total_rebuilt_records += self.rebuilt_records;
    }

    fn reuse_stats(&self) -> serde_json::Value {
        serde_json::json!({
            "index_updates":self.updates,
            "records_reused":self.total_reused_records,
            "records_rebuilt":self.total_rebuilt_records
        })
    }

    fn remove(&mut self, index: usize, bounds: &[TileBounds]) {
        for key in bounds
            .iter()
            .flat_map(|bounds| bounds.keys(self.inner_count))
        {
            if let std::collections::hash_map::Entry::Occupied(mut entry) = self.by_tile.entry(key)
            {
                let items = entry.get_mut();
                if let Ok(position) = items.binary_search(&index) {
                    items.remove(position);
                }
                if items.is_empty() {
                    entry.remove();
                }
            }
        }
    }
}

struct Budget {
    per_search: usize,
    remaining: Cell<usize>,
    per_net: RefCell<BTreeMap<String, usize>>,
    rejections: Cell<RejectionCounts>,
    per_net_rejections: RefCell<BTreeMap<String, RejectionCounts>>,
    frontiers: RefCell<BTreeMap<String, Frontier>>,
    chosen_paths: RefCell<BTreeMap<String, Vec<ChosenPath>>>,
    transcript_seed: Option<u64>,
    trace: Option<trace::Capture>,
    static_clearance: RefCell<HashMap<StaticProbe, Option<Rejection>>>,
    obstacle_index: Rc<RefCell<ObstacleIndex>>,
    cleanup_window: Option<Rect>,
    recovery: bool,
    dense: bool,
}

impl Budget {
    fn new(per_search: usize, total: usize, dense: bool) -> Self {
        Self {
            per_search,
            remaining: Cell::new(total),
            per_net: RefCell::new(BTreeMap::new()),
            rejections: Cell::new([0; REJECTION_NAMES.len()]),
            per_net_rejections: RefCell::new(BTreeMap::new()),
            frontiers: RefCell::new(BTreeMap::new()),
            chosen_paths: RefCell::new(BTreeMap::new()),
            transcript_seed: None,
            trace: None,
            static_clearance: RefCell::new(HashMap::new()),
            obstacle_index: Rc::new(RefCell::new(ObstacleIndex::default())),
            cleanup_window: None,
            recovery: total != usize::MAX,
            dense,
        }
    }

    fn with_obstacle_index(mut self, index: Rc<RefCell<ObstacleIndex>>) -> Self {
        self.obstacle_index = index;
        self
    }

    fn with_transcript_seed(mut self, seed: Option<u64>) -> Self {
        self.transcript_seed = seed;
        self
    }

    fn tie_break(&self, ([x, y], layer): Node) -> u64 {
        const MIX_X: u64 = 0x9e3779b185ebca87;
        const MIX_Y: u64 = 0xc2b2ae3d27d4eb4f;
        self.transcript_seed.map_or(0, |seed| {
            let layer = match layer {
                CopperLayer::Top => 0,
                CopperLayer::Inner(i) => i as u64 + 1,
                CopperLayer::Bottom => u64::MAX,
            };
            let combined =
                seed ^ (x as u64).wrapping_mul(MIX_X) ^ (y as u64).wrapping_mul(MIX_Y) ^ layer;
            combined.wrapping_mul(MIX_Y).rotate_left(23)
        })
    }

    fn with_trace(mut self, trace: Option<trace::Capture>) -> Self {
        self.trace = trace;
        self
    }

    fn with_cleanup_window(mut self, window: Option<Rect>) -> Self {
        self.cleanup_window = window;
        self
    }

    fn reject(&self, rejection: Rejection) -> bool {
        let mut counts = self.rejections.get();
        counts[rejection as usize] += 1;
        self.rejections.set(counts);
        false
    }

    fn visit(&self) -> bool {
        let left = self.remaining.get();
        self.remaining.set(left.saturating_sub(1));
        left > 0
    }
}

fn tiles(copper: Copper, margin: f64) -> impl Iterator<Item = Point> {
    TileBounds::new(&copper, margin).points()
}

struct KeepoutIndex<'a> {
    tiles: HashMap<Point, Vec<&'a Keepout>>,
    broad: Vec<&'a Keepout>,
}

impl<'a> KeepoutIndex<'a> {
    fn new(keepouts: &'a BTreeMap<String, Keepout>) -> Self {
        let mut index = Self {
            tiles: HashMap::new(),
            broad: Vec::new(),
        };
        // Very broad regions are cheaper to test once than to post in every tile.
        for keepout in keepouts.values() {
            let bounds = keepout.bounds();
            let min = bounds.min.map(|v| (v - CLEARANCE as i32).div_euclid(TILE));
            let max = bounds.max.map(|v| (v + CLEARANCE as i32).div_euclid(TILE));
            if (max[0] - min[0] + 1) * (max[1] - min[1] + 1) > 512 {
                index.broad.push(keepout);
            } else {
                for x in min[0]..=max[0] {
                    for y in min[1]..=max[1] {
                        index.tiles.entry([x, y]).or_default().push(keepout);
                    }
                }
            }
        }
        index
    }

    fn blocks(&self, copper: &Copper, class: KeepoutClass, inner: &[String]) -> bool {
        let blocks =
            |keepout: &&Keepout| intersects_keepout_on_layers(copper, keepout, class, inner);
        self.broad.iter().any(blocks)
            || tiles(copper.clone(), 0.0)
                .filter_map(|tile| self.tiles.get(&tile))
                .flatten()
                .any(blocks)
    }
}

fn tile_layers(scope: LayerSet, inner_count: usize) -> impl Iterator<Item = CopperLayer> {
    let index = |layer| match layer {
        CopperLayer::Top => 0,
        CopperLayer::Bottom => inner_count + 1,
        CopperLayer::Inner(i) => i + 1,
    };
    let (first, last) = match scope {
        LayerSet::All => (0, inner_count + 1),
        LayerSet::Single(layer) => (index(layer), index(layer)),
        LayerSet::Span { from, to } => (index(from), index(to)),
    };
    (first..=last).map(move |index| CopperLayer::at(index, inner_count + 2))
}

impl<'a> Space<'a> {
    fn for_net(
        board: &'a Board,
        outline: Rect,
        net: &str,
        copper: Vec<Item<'a>>,
        transitions: &'a ViaTransitions,
        budget: &'a Budget,
        dense: bool,
    ) -> Self {
        let rules = board.net_rules(net);
        let outline = budget.cleanup_window.map_or(outline, |window| Rect {
            min: [
                outline.min[0].max(window.min[0]),
                outline.min[1].max(window.min[1]),
            ],
            max: [
                outline.max[0].min(window.max[0]),
                outline.max[1].min(window.max[1]),
            ],
        });
        Self {
            outline,
            profile: board.profile.as_ref(),
            keepouts: KeepoutIndex::new(&board.keepouts),
            holes: &board.holes,
            locked_copper: &board.locked_copper,
            items: copper
                .into_iter()
                .map(|item| {
                    let clearance = board.copper_clearance(Some(net), item.net);
                    (item, clearance)
                })
                .collect(),
            net_identity: board
                .resolved_net_names()
                .get(net)
                .cloned()
                .unwrap_or_else(|| net.to_owned()),
            trace_width: rules.trace_width,
            permissible_layers: rules
                .trace_profile
                .map(|profile| profile.permissible_layers),
            rule_clearance: rules.clearance,
            inner_count: board.inner_copper_layers.len(),
            inner_layers: &board.inner_copper_layers,
            via: board.routing_via(net),
            transitions,
            budget,
            dense,
        }
    }

    fn layer_allowed(&self, layer: CopperLayer) -> bool {
        self.permissible_layers
            .as_ref()
            .is_none_or(|mask| mask & crate::rules::layer_bit(layer, self.inner_count) != 0)
    }

    fn index_items(&self) {
        self.budget
            .obstacle_index
            .borrow_mut()
            .update(&self.items, self.inner_count);
    }

    fn indexed_indices<'q>(
        &'q self,
        index: &'q ObstacleIndex,
        copper: &Copper,
        drill: Option<i32>,
    ) -> impl Iterator<Item = usize> + 'q {
        let margin = drill.map_or(0.0, |d| (f64::from(d) / 2.0 - copper.radius).max(0.0));
        TileBounds::new(copper, margin)
            .keys(self.inner_count)
            .filter_map(move |key| index.by_tile.get(&key))
            .flatten()
            .copied()
    }

    fn item_rejection(
        &self,
        copper: &Copper,
        drill: Option<i32>,
        index: usize,
    ) -> Option<Rejection> {
        let (item, clearance) = &self.items[index];
        let collision = item.slot.is_some_and(|slot| {
            let bore = slot.bore();
            copper.near(&bore, 0.0) && copper.gap(&bore) < -1e-7
        }) || (drill.zip(item.bore()).is_some_and(|(diameter, bore)| {
            bore.layers_overlap(copper)
                && bore.gap(&Copper {
                    land: None,
                    radius: f64::from(diameter) / 2.0,
                    ..copper.clone()
                }) < CLEARANCE - 1e-7
        })) || (item.net_identity.as_deref() != Some(&self.net_identity)
            && item.blocks_copper(copper, *clearance));
        collision.then(|| {
            if self.locked_copper.contains(&item.id) {
                Rejection::LockedCopper
            } else {
                Rejection::Clearance
            }
        })
    }

    fn static_rejection(&self, copper: &Copper, drill: Option<i32>) -> Option<Rejection> {
        if !within_profile(copper, self.outline, self.profile) {
            return Some(Rejection::Outline);
        }
        let class = if drill.is_some() {
            KeepoutClass::Via
        } else {
            KeepoutClass::Track
        };
        if self.keepouts.blocks(copper, class, self.inner_layers) {
            return Some(Rejection::Keepout);
        }
        if self.holes.values().any(|hole| {
            let extent = hole_extent(hole);
            copper.near(&extent, CLEARANCE) && copper.gap(&extent) < CLEARANCE - 1e-7
                || drill.is_some_and(|diameter| {
                    crate::geometry::point_distance(copper.a, extent.a, extent.b)
                        - f64::from(diameter + hole.diameter) / 2.0
                        < CLEARANCE - 1e-7
                })
        }) {
            return Some(Rejection::Clearance);
        }
        None
    }

    fn static_clearance(&self, copper: &Copper, drill: Option<i32>) -> Option<Rejection> {
        if copper.land.is_some() {
            return self.static_rejection(copper, drill);
        }
        let key = StaticProbe {
            endpoints: [copper.a, copper.b],
            layers: copper.layers,
            radius_bits: copper.radius.to_bits(),
            drill,
            rule_clearance: self.rule_clearance,
        };
        let mut cache = self.budget.static_clearance.borrow_mut();
        if let Some(&result) = cache.get(&key) {
            return result;
        }
        let result = self.static_rejection(copper, drill);
        if cache.len() < STATIC_CLEARANCE_CACHE_LIMIT {
            cache.insert(key, result);
        }
        result
    }

    fn allowed(&self, copper: Copper, drill: Option<i32>) -> bool {
        if let Some(rejection) = self.static_clearance(&copper, drill) {
            return self.budget.reject(rejection);
        }
        let index = self.budget.obstacle_index.borrow();
        let blocked = self
            .indexed_indices(&index, &copper, drill)
            .find_map(|index| self.item_rejection(&copper, drill, index));
        blocked.is_none_or(|rejection| self.budget.reject(rejection))
    }

    fn trace(&self, a: Point, b: Point, layer: CopperLayer) -> bool {
        self.allowed(
            Copper {
                land: None,
                a,
                b,
                layers: LayerSet::Single(layer),
                radius: f64::from(self.trace_width) / 2.0,
            },
            None,
        )
    }

    fn via(&self, at: Point, layers: LayerSet) -> bool {
        self.allowed(
            Copper {
                land: None,
                a: at,
                b: at,
                layers,
                radius: f64::from(self.via[0]) / 2.0,
            },
            Some(self.via[1]),
        )
    }

    fn direct(&self, start: Node, end: Node) -> Option<Path> {
        let ((a, side), (b, target_side)) = (start, end);
        if side != target_side {
            return None;
        }
        let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
        let diagonal = dx.abs().min(dy.abs());
        let diagonal_delta = [dx.signum() * diagonal, dy.signum() * diagonal];
        for middle in [
            [a[0] + diagonal_delta[0], a[1] + diagonal_delta[1]],
            [b[0] - diagonal_delta[0], b[1] - diagonal_delta[1]],
        ] {
            if self.trace(a, middle, side) && self.trace(middle, b, side) {
                let mut path = vec![start, (middle, side), end];
                path.dedup();
                return Some(path);
            }
        }
        None
    }

    fn anchors(&self, endpoints: &[Node]) -> BTreeMap<Node, Path> {
        let mut result = BTreeMap::new();
        let step = self.step();
        for &(p, side) in endpoints {
            let grid = p.map(|value| value.div_euclid(step) * step);
            for dx in -2..=3 {
                for dy in -2..=3 {
                    let node = ([grid[0] + dx * step, grid[1] + dy * step], side);
                    if let Some(path) = self.direct((p, side), node) {
                        let current = result.entry(node).or_insert_with(|| path.clone());
                        if path_cost(&path) < path_cost(current) {
                            *current = path;
                        }
                    }
                }
            }
        }
        result
    }

    fn step(&self) -> i32 {
        if self.budget.recovery { STEP / 2 } else { STEP }
    }

    fn report_frontier(
        &self,
        nearest: Option<(i32, Node)>,
        ends: &[Node],
        stop_reason: &'static str,
    ) {
        let Some((distance_um, (at_um, layer))) = nearest else {
            return;
        };
        let Some(nearest_target_um) = ends
            .iter()
            .map(|&(at, _)| at)
            .min_by_key(|&at| (distance(at_um, at), at))
        else {
            return;
        };
        let candidate = Frontier {
            at_um,
            layer: layer_name(layer, self.inner_layers).to_owned(),
            nearest_target_um,
            distance_um,
            stop_reason,
        };
        let mut frontiers = self.budget.frontiers.borrow_mut();
        if frontiers
            .get(&self.net_identity)
            .is_none_or(|before| candidate.rank() < before.rank())
        {
            frontiers.insert(self.net_identity.clone(), candidate);
        }
    }

    fn search(&self, starts: &[Node], ends: &[Node]) -> std::result::Result<Path, &'static str> {
        let starts = self.anchors(starts);
        let goals = self.anchors(ends);
        if starts.is_empty() || goals.is_empty() {
            return Err("pad_access_blocked");
        }
        let step = self.step();
        let heuristic = |p| {
            let estimate = ends
                .iter()
                .map(|&(end, _)| distance(p, end))
                .min()
                .unwrap_or(0);
            if self.budget.recovery {
                estimate * 2
            } else if self.dense {
                estimate + estimate / 2
            } else {
                estimate
            }
        };
        let mut queue = BTreeSet::new();
        let mut best = SearchLabels::default();
        for (&node, path) in &starts {
            let cost = path_cost(path);
            best.assign(SearchState {
                node,
                cost,
                parent: None,
                last_via: None,
            });
            queue.insert((
                cost + heuristic(node.0),
                cost,
                self.budget.tie_break(node),
                node,
            ));
        }
        let mut visited = 0;
        let mut nearest = None;
        while let Some((priority, cost, _, node)) = queue.pop_first() {
            let index = best.by_node[&node];
            let state = best.state(index);
            debug_assert_eq!(state.cost, cost);
            if let Some(tail) = goals.get(&node) {
                let mut path = vec![node];
                let mut root = state;
                while let Some(parent) = root.parent {
                    root = best.state(parent);
                    path.push(root.node);
                }
                path.extend(starts[&root.node].iter().rev().skip(1));
                path.reverse();
                path.extend(tail.iter().rev().skip(1));
                return Ok(path);
            }
            visited += 1;
            if visited >= self.budget.per_search || !self.budget.visit() {
                self.report_frontier(nearest, ends, "search_limit");
                return Err("search_limit");
            }
            let weighted = priority - cost;
            let goal_distance = if self.budget.recovery {
                weighted / 2
            } else if self.dense {
                (2 * weighted + 1) / 3
            } else {
                weighted
            };
            let candidate = (goal_distance, node);
            if nearest.is_none_or(|best| candidate < best) {
                nearest = Some(candidate);
            }
            let (p, side) = node;
            if let Some(trace) = &self.budget.trace {
                trace.borrow_mut().push(trace::Event {
                    net: &self.net_identity,
                    at_um: p,
                    layer: layer_name(side, self.inner_layers),
                    step_um: step,
                    phase: if self.budget.recovery {
                        "recovery"
                    } else {
                        "initial"
                    },
                });
            }
            let last_via = state.last_via.map(|via| best.transition(via));
            let mut add = |next: Node, step_cost, via: Option<(Point, LayerSet)>| {
                let new_cost = cost + step_cost;
                let previous = best.by_node.get(&next).map(|&id| best.state(id).cost);
                if previous.is_some_and(|cost| cost <= new_cost) {
                    return;
                }
                let estimate = heuristic(next.0);
                if let Some(previous) = previous {
                    // A previously expanded state can reopen with a better label.
                    // Removing its old key is harmless when it is already off the frontier.
                    queue.remove(&(
                        previous + estimate,
                        previous,
                        self.budget.tie_break(next),
                        next,
                    ));
                }
                let last_via = via
                    .map(|transition| best.via(transition))
                    .or(state.last_via);
                best.assign(SearchState {
                    node: next,
                    cost: new_cost,
                    parent: Some(index),
                    last_via,
                });
                queue.insert((
                    new_cost + estimate,
                    new_cost,
                    self.budget.tie_break(next),
                    next,
                ));
            };
            for [dx, dy] in DIRECTIONS {
                let q = [p[0] + dx * step, p[1] + dy * step];
                if self.trace(p, q, side) {
                    add((q, side), distance(p, q), None);
                }
            }
            let through = self.transitions.through && self.via(p, LayerSet::All);
            for layer in routing_layers(self.inner_count) {
                if !self.layer_allowed(layer) {
                    continue;
                }
                let Some(scope) = self.transitions.scope(side, layer) else {
                    continue;
                };
                if (self.dense || self.budget.recovery)
                    && last_via.is_some_and(|(prior, prior_scope): (Point, LayerSet)| {
                        scope.intersects(prior_scope)
                            && drill_gap(prior, self.via[1], p, self.via[1]) < CLEARANCE - 1e-7
                    })
                {
                    continue;
                }
                let clear = if scope == LayerSet::All {
                    through
                } else {
                    self.via(p, scope)
                };
                if clear {
                    add((p, layer), VIA_COST, Some((p, scope)));
                }
            }
        }
        self.report_frontier(nearest, ends, "no_path");
        Err("no_path")
    }
}

fn layer_name(layer: CopperLayer, inner: &[String]) -> &str {
    match layer {
        CopperLayer::Top => "top",
        CopperLayer::Bottom => "bottom",
        CopperLayer::Inner(index) => &inner[index],
    }
}

fn distance(a: Point, b: Point) -> i32 {
    let [x, y] = [(a[0] - b[0]).abs(), (a[1] - b[1]).abs()];
    x.max(y) + x.min(y) * 414 / 1000
}

const VIA_COST: i32 = 2500;

#[derive(Clone, serde::Serialize)]
struct CostComponents {
    octile_length_um: i32,
    bends: usize,
    vias: usize,
    bend_cost: i32,
    via_cost: i32,
    total: i32,
}

impl CostComponents {
    fn for_path(path: &[Node]) -> Self {
        let mut octile_length_um = 0;
        let mut bends = 0;
        let mut vias = 0;
        let mut previous = None;
        for pair in path.windows(2) {
            let [(from, a), (to, b)] = [pair[0], pair[1]];
            if a != b {
                vias += 1;
                previous = None;
            } else if from != to {
                octile_length_um += distance(from, to);
                let direction = [to[0] - from[0], to[1] - from[1]].map(i64::from);
                if previous.is_some_and(|[x, y]: [i64; 2]| {
                    x * direction[1] != y * direction[0] || x * direction[0] + y * direction[1] < 0
                }) {
                    bends += 1;
                }
                previous = Some(direction);
            }
        }
        let via_cost = vias as i32 * VIA_COST;
        Self {
            octile_length_um,
            bends,
            vias,
            bend_cost: 0,
            via_cost,
            total: octile_length_um + via_cost,
        }
    }
}

fn path_cost(path: &[Node]) -> i32 {
    path.windows(2)
        .map(|w| {
            if w[0].1 == w[1].1 {
                distance(w[0].0, w[1].0)
            } else {
                VIA_COST
            }
        })
        .sum()
}

fn access(pad: &Pad, trace_width: i32, layers: LayerSet, inner_count: usize) -> Vec<Node> {
    let geometry = crate::geometry::pad_copper(pad);
    let points = access_points(pad, &geometry, trace_width);
    points
        .into_iter()
        .flat_map(|point| {
            access_layers(pad.side, inner_count)
                .filter(move |&layer| layers.includes(layer))
                .map(move |layer| (point, layer))
        })
        .collect()
}

fn access_layers(side: Side, inner_count: usize) -> impl Iterator<Item = CopperLayer> {
    [face_layer(side), face_layer(side.other())]
        .into_iter()
        .chain((0..inner_count).map(CopperLayer::Inner))
}

fn pad_access(pad: &Pad, item: &Item<'_>, trace_width: i32, inner_count: usize) -> Vec<Node> {
    if !item.has_layer_overrides() {
        return access(pad, trace_width, item.copper.layers, inner_count);
    }
    let mut candidates = Vec::new();
    for (order, layer) in access_layers(pad.side, inner_count).enumerate() {
        if let Some(land) = item.copper_on_layer(layer) {
            candidates.extend(
                access_points(pad, land, trace_width)
                    .into_iter()
                    .map(|p| (p, order, layer)),
            );
        }
    }
    candidates.sort_unstable();
    candidates
        .into_iter()
        .map(|(p, _, layer)| (p, layer))
        .collect()
}

fn access_points(pad: &Pad, geometry: &Copper, trace_width: i32) -> Vec<Point> {
    let mut points = vec![
        geometry.a,
        geometry.b,
        [
            (geometry.a[0] + geometry.b[0]) / 2,
            (geometry.a[1] + geometry.b[1]) / 2,
        ],
    ];
    if let Some(land) = &geometry.land
        && land.polygon.is_some()
        && let contour = land.contour(geometry.a)
    {
        points.extend(contour.windows(2).filter_map(|edge| {
            let midpoint = [
                (i64::from(edge[0][0]) + i64::from(edge[1][0])).div_euclid(2) as i32,
                (i64::from(edge[0][1]) + i64::from(edge[1][1])).div_euclid(2) as i32,
            ];
            (land.signed_distance(geometry.a, midpoint) <= 0.0).then_some(midpoint)
        }));
    }
    if let Some(slot) = pad.slot {
        let bore = slot.bore();
        let radius = f64::from(trace_width) / 2.0;
        // Account for rounding the final trace position to the micrometer grid.
        let reach = bore.radius + radius + 2.0;
        points.clear();
        for origin in [bore.a, slot.center, bore.b] {
            for i in 0..12 {
                let delta =
                    crate::pad_geometry::rotated([reach, 0.0], slot.rotation_mdeg + i * 30_000);
                let at = std::array::from_fn(|axis| origin[axis] + delta[axis].round() as i32);
                let trace = Copper {
                    land: None,
                    a: at,
                    b: at,
                    radius,
                    layers: crate::geometry::LayerSet::on_face(pad.side),
                };
                if trace.gap(&bore) >= 0.0 && trace.gap(geometry) < 0.0 {
                    points.push(at);
                }
            }
        }
    }
    points.sort_unstable();
    points.dedup();
    points
}

fn direct(space: &Space<'_>, starts: &[Node], ends: &[Node]) -> Option<Path> {
    starts
        .iter()
        .flat_map(|&a| ends.iter().filter_map(move |&b| space.direct(a, b)))
        .min_by_key(|p| path_cost(p))
}

fn follow_waypoint(
    space: &Space<'_>,
    starts: &[Node],
    ends: &[Node],
    waypoint: Point,
    search: bool,
) -> std::result::Result<Path, &'static str> {
    let leg = |a: &[Node], b: &[Node]| {
        direct(space, a, b).map_or_else(
            || {
                if search {
                    space.search(a, b)
                } else {
                    Err("waypoint_blocked")
                }
            },
            Ok,
        )
    };
    let mut reason = "waypoint_blocked";
    let mut paths = Vec::new();
    for side in routing_layers(space.inner_count) {
        if !space.layer_allowed(side) {
            continue;
        }
        let through = &[(waypoint, side)];
        match leg(starts, through).and_then(|mut first| {
            first.extend(leg(through, ends)?.into_iter().skip(1));
            Ok(first)
        }) {
            Ok(path) => paths.push(path),
            Err("search_limit") => reason = "search_limit",
            Err(_) => {}
        }
    }
    paths
        .into_iter()
        .min_by_key(|path| path_cost(path))
        .ok_or(reason)
}

fn unique_id<T>(items: &BTreeMap<String, T>, next: &mut usize) -> String {
    loop {
        let id = format!("auto-{}", *next);
        *next += 1;
        if !items.contains_key(&id) {
            return id;
        }
    }
}

fn add_path(board: &mut Board, net: &str, mut path: Path, transitions: &ViaTransitions) {
    let mut index = 1;
    while index + 1 < path.len() {
        let [(a, s), (b, t), (c, u)] = [path[index - 1], path[index], path[index + 1]];
        if s == t
            && t == u
            && (0..2).all(|axis| (b[axis] - a[axis]).signum() == (c[axis] - b[axis]).signum())
        {
            path.remove(index);
        } else {
            index += 1;
        }
    }
    append_path_geometry(board, net, &path, transitions);
}

fn append_path_geometry(board: &mut Board, net: &str, path: &[Node], transitions: &ViaTransitions) {
    let [diameter, drill] = board.routing_via(net);
    let (mut track_id, mut via_id) = (board.tracks.len() + 1, board.vias.len() + 1);
    for pair in path.windows(2) {
        let [(a, side), (b, next_side)] = [pair[0], pair[1]];
        let width = crate::rules::route_trace_width_on_layer(board, net, side);
        if let Some(scope) = transitions.scope(side, next_side) {
            let name = |layer| match layer {
                CopperLayer::Top => "top",
                CopperLayer::Bottom => "bottom",
                CopperLayer::Inner(i) => board.inner_copper_layers[i].as_str(),
            };
            let span = match scope {
                LayerSet::Span { from, to } => Some(ViaSpan {
                    from: name(from).into(),
                    to: name(to).into(),
                }),
                _ => None,
            };
            if !board
                .vias
                .values()
                .any(|v| v.at == a && v.net == net && v.span == span)
            {
                let id = unique_id(&board.vias, &mut via_id);
                board.automatic_copper.insert(format!("via/{id}"));
                board.vias.insert(
                    id,
                    Via {
                        at: a,
                        net: net.into(),
                        diameter,
                        drill,
                        span,
                        tenting: Default::default(),
                    },
                );
            }
        } else if a != b {
            let id = unique_id(&board.tracks, &mut track_id);
            board.automatic_copper.insert(format!("track/{id}"));
            board.tracks.insert(
                id,
                Track {
                    taper_end_width_um: None,
                    a,
                    b,
                    arc: None,
                    layer: match side {
                        CopperLayer::Top => crate::model::TrackLayer::Outer { side: Side::Top },
                        CopperLayer::Bottom => {
                            crate::model::TrackLayer::Outer { side: Side::Bottom }
                        }
                        CopperLayer::Inner(index) => crate::model::TrackLayer::Inner {
                            layer: board.inner_copper_layers[index].clone(),
                        },
                    },
                    width,
                    net: net.into(),
                },
            );
        }
    }
}

fn route_net(
    board: &mut Board,
    outline: Rect,
    net: &str,
    mut waypoint: Option<Point>,
    rerouting: bool,
    budget: &Budget,
) -> Option<&'static str> {
    let pads = board.resolved_net_endpoints(net);
    let identity = board.resolved_net_names().get(net).cloned();
    let dense = budget.dense && pads.len() <= 8;
    let inner_count = board.inner_copper_layers.len();
    let trace_width = crate::rules::route_trace_width(board, net);
    let trace_profile = board.net_rules(net).trace_profile;
    // This net invocation only changes tracks and vias. The next invocation
    // starts fresh so component poses, copper stacks and routing rules can change.
    let mut pad_candidates = BTreeMap::new();
    loop {
        let copper = items(board);
        let fills = crate::pour::FillSnapshot::evaluate(board, &copper);
        let connectivity = Connectivity::with_fill(&copper, fills.primary());
        let mut endpoints: Vec<_> = copper
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                if pads.contains(&item.id) {
                    let access = pad_candidates
                        .entry(item.id.clone())
                        .or_insert_with(|| {
                            let mut nodes = pad_access(
                                board.pad(&item.id).expect("assigned pad exists"),
                                item,
                                trace_width,
                                inner_count,
                            );
                            if let Some(profile) = trace_profile {
                                nodes.retain(|(_, layer)| {
                                    crate::rules::trace_profile_allows(profile, *layer, inner_count)
                                });
                            }
                            nodes
                        })
                        .clone();
                    Some((connectivity.root(i), item.id.clone(), access))
                } else {
                    None
                }
            })
            .collect();
        if rerouting {
            let pad_roots: std::collections::BTreeSet<_> =
                endpoints.iter().map(|(root, _, _)| *root).collect();
            for (i, item) in copper.iter().enumerate() {
                let root = connectivity.root(i);
                if item.net_identity == identity
                    && pad_roots.contains(&root)
                    && item.id.contains('/')
                    && (budget.recovery || board.locked_copper.contains(&item.id))
                {
                    let mut nodes = access(
                        &Pad {
                            a: item.copper.a,
                            b: item.copper.b,
                            diameter: (item.copper.radius * 2.0) as i32,
                            drill: item.drill,
                            drill_offset: item.drill_offset,
                            slot: item.slot,
                            shape: item.copper.land.clone(),
                            side: item.copper.layers.face().unwrap_or(Side::Top),
                            aperture_defaults: Default::default(),
                            layer_overrides: Default::default(),
                            aperture_overrides: Default::default(),
                        },
                        trace_width,
                        item.copper.layers,
                        inner_count,
                    );
                    if let Some(profile) = trace_profile {
                        nodes.retain(|(_, layer)| {
                            crate::rules::trace_profile_allows(profile, *layer, inner_count)
                        });
                    }
                    endpoints.push((root, item.id.clone(), nodes));
                }
            }
        }
        let roots: BTreeSet<_> = endpoints.iter().map(|(root, _, _)| *root).collect();
        endpoints.retain(|(_, _, pads)| !pads.is_empty());
        if roots.len()
            != endpoints
                .iter()
                .map(|(root, _, _)| *root)
                .collect::<BTreeSet<_>>()
                .len()
        {
            return Some("pad_access_blocked");
        }
        let mut pairs = Vec::new();
        for (i, (root, _, a)) in endpoints.iter().enumerate() {
            for (j, (other, _, b)) in endpoints[..i].iter().enumerate() {
                if root != other {
                    pairs.push((distance(a[0].0, b[0].0), i, j));
                }
            }
        }
        if pairs.is_empty() {
            return None;
        }
        pairs.sort_unstable();
        let transitions = ViaTransitions::for_net(board, net);
        let space = Space::for_net(board, outline, net, copper, &transitions, budget, dense);
        space.index_items();
        let mut path = None;
        let mut reason = "no_path";
        let mut searched = Vec::new();
        if budget.dense && roots.len() > 2 {
            // Reserve part of the search budget for different connected groups
            // so one difficult fanout cannot starve the rest of a distribution net.
            let mut group_pairs = BTreeSet::new();
            searched.extend(pairs.iter().take(SEARCH_PAIRS / 2));
            for &(_, i, j) in &searched {
                let (a, b) = (endpoints[i].0, endpoints[j].0);
                group_pairs.insert((a.min(b), a.max(b)));
            }
            for pair @ &(_, i, j) in pairs.iter().skip(SEARCH_PAIRS / 2) {
                let (a, b) = (endpoints[i].0, endpoints[j].0);
                if group_pairs.insert((a.min(b), a.max(b))) {
                    searched.push(*pair);
                }
                if searched.len() == SEARCH_PAIRS {
                    break;
                }
            }
            if searched.len() < SEARCH_PAIRS {
                for pair in pairs.iter().skip(SEARCH_PAIRS / 2) {
                    if !searched.contains(pair) {
                        searched.push(*pair);
                    }
                    if searched.len() == SEARCH_PAIRS {
                        break;
                    }
                }
            }
        } else {
            searched.extend(pairs.iter().take(SEARCH_PAIRS));
        }
        'attempt: for search in [false, true] {
            let count = if search {
                searched.len()
            } else if dense {
                pairs.len().min(192)
            } else {
                pairs.len()
            };
            for (index, &pair) in pairs.iter().take(count).enumerate() {
                let (_, i, j) = if search { searched[index] } else { pair };
                let (starts, ends) = (&endpoints[i].2, &endpoints[j].2);
                let attempt = if let Some(p) = waypoint {
                    follow_waypoint(&space, starts, ends, p, search)
                } else if search {
                    space.search(starts, ends)
                } else {
                    direct(&space, starts, ends).ok_or("no_path")
                };
                match attempt {
                    Ok(candidate)
                        if valid_drill_spacing(&candidate, space.via[1], &transitions) =>
                    {
                        path = Some((
                            candidate,
                            [endpoints[i].1.as_str(), endpoints[j].1.as_str()],
                        ));
                        break 'attempt;
                    }
                    Ok(_) | Err("no_path") => {}
                    Err(code) if reason != "search_limit" => reason = code,
                    Err(_) => {}
                }
            }
        }
        let Some((path, objects)) = path else {
            return Some(reason);
        };
        let terminal_nodes = [path[0], path[path.len() - 1]];
        let terminals = std::array::from_fn(|index| {
            let (at_um, layer) = terminal_nodes[index];
            TerminalAccess {
                object: objects[index].to_owned(),
                at_um,
                layer: layer_name(layer, &board.inner_copper_layers).to_owned(),
            }
        });
        budget
            .chosen_paths
            .borrow_mut()
            .entry(net.to_owned())
            .or_default()
            .push(ChosenPath {
                terminals,
                cost: CostComponents::for_path(&path),
            });
        add_path(board, net, path, &transitions);
        waypoint = None;
    }
}

fn valid_drill_spacing(path: &[Node], drill: i32, transitions: &ViaTransitions) -> bool {
    let mut vias = Vec::new();
    for pair in path.windows(2) {
        if let Some(scope) = transitions.scope(pair[0].1, pair[1].1) {
            let at = pair[0].0;
            if vias.contains(&(at, scope)) {
                continue;
            }
            if vias.iter().any(|&(other, layers)| {
                scope.intersects(layers) && drill_gap(other, drill, at, drill) < CLEARANCE - 1e-7
            }) {
                return false;
            }
            vias.push((at, scope));
        }
    }
    true
}

pub fn route(board: &mut Board, command: &str) -> Result<Vec<Unresolved>> {
    let (command, options) = Options::parse(command)?;
    Ok(run(board, &command, options)?.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routing_probes_distinguish_outline_keepout_clearance_and_lock_rejections() {
        use serde_json::json;

        let mut board = Board::default();
        let edits: Vec<crate::model::Edit> = serde_json::from_value(json!([
            {"op":"outline","min":[0,0],"max":[20,20]},
            {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,12],"rotation":0,"side":"top"},
            {"op":"connect","net":"FIXED","pads":["P.POS"]},
            {"op":"track","id":"locked","net":"FIXED","side":"top","from":[10,4],"to":[11,4],"width":0.25},
            {"op":"track","id":"ordinary","net":"FIXED","side":"top","from":[10,9],"to":[11,9],"width":0.25},
            {"op":"lock_copper","objects":["track/locked"]},
            {"op":"keepout","id":"zone","min":[8,14],"max":[12,17]},
            {"op":"rule_region","id":"regional-clearance","polygon":[[14,7],[17,7],[17,9],[14,9]],"layers":["top"],"clearance_mm":0.75}
        ])).unwrap();
        for change in edits {
            crate::model::edit(&mut board, change, crate::parts::get).unwrap();
        }
        let transitions = ViaTransitions {
            through: true,
            partial: BTreeSet::new(),
        };
        let budget = Budget::new(100, usize::MAX, false);
        let mut space = Space {
            outline: board.outline.unwrap(),
            profile: None,
            keepouts: KeepoutIndex::new(&board.keepouts),
            holes: &board.holes,
            locked_copper: &board.locked_copper,
            items: items(&board)
                .into_iter()
                .map(|item| (item, CLEARANCE))
                .collect(),
            net_identity: "PROBE".to_owned(),
            trace_width: 200,
            permissible_layers: None,
            rule_clearance: CLEARANCE as i32,
            inner_count: 0,
            inner_layers: &[],
            via: [600, 300],
            transitions: &transitions,
            budget: &budget,
            dense: false,
        };
        space.index_items();
        for at in [[0, 4000], [10000, 15000], [10000, 9000], [10000, 4000]] {
            assert!(!space.trace(at, at, CopperLayer::Top), "{at:?}");
        }
        assert_eq!(budget.rejections.get(), [1, 1, 1, 1]);
        let cached = budget.static_clearance.borrow().len();
        let mut probe = Copper {
            land: None,
            a: [10000, 15000],
            b: [10000, 15000],
            radius: 100.0,
            layers: LayerSet::Single(CopperLayer::Top),
        };
        assert!(matches!(
            space.static_clearance(&probe, None),
            Some(Rejection::Keepout)
        ));
        assert_eq!(budget.static_clearance.borrow().len(), cached);
        probe.radius = 125.0;
        space.static_clearance(&probe, None);
        assert_eq!(budget.static_clearance.borrow().len(), cached + 1);
        space.rule_clearance += 25;
        space.static_clearance(&probe, None);
        assert_eq!(budget.static_clearance.borrow().len(), cached + 2);
        let regional = crate::rules::regional_clearance(
            &board,
            [15500, 8000],
            Some("top"),
            None,
            Some("PROBE"),
        );
        assert_eq!(regional.clearance_um, Some(750));
        let regional_probe = Copper {
            land: None,
            a: [15000, 8000],
            b: [16000, 8000],
            radius: 100.0,
            layers: LayerSet::Single(CopperLayer::Top),
        };
        let before_region_probe = budget.static_clearance.borrow().len();
        space.rule_clearance = regional.clearance_um.unwrap();
        assert_eq!(
            space.static_rejection(&regional_probe, None).is_none(),
            space.static_clearance(&regional_probe, None).is_none()
        );
        assert_eq!(
            budget.static_clearance.borrow().len(),
            before_region_probe + 1
        );
        assert!(space.trace([15000, 8000], [16000, 8000], CopperLayer::Top));
        assert_eq!(budget.rejections.get(), [1, 1, 1, 1]);
    }

    #[test]
    fn route_cost_breakdown_recomputes_search_cost_for_bends_and_vias() {
        let path = [
            ([0, 0], CopperLayer::Top),
            ([2000, 0], CopperLayer::Top),
            ([3000, 1000], CopperLayer::Top),
            ([3000, 1000], CopperLayer::Bottom),
            ([3000, 4000], CopperLayer::Bottom),
        ];
        let cost = CostComponents::for_path(&path);
        assert_eq!(cost.bends, 1);
        assert_eq!(cost.bend_cost, 0);
        assert_eq!(cost.vias, 1);
        assert_eq!(cost.via_cost, 2500);
        assert_eq!(cost.octile_length_um, 6414);
        assert_eq!(cost.total, path_cost(&path));
        assert_eq!(cost.total, 8914);
    }

    #[test]
    #[ignore = "portable routing density benchmark"]
    fn benchmark_route_density() {
        use serde_json::{Value, json};
        use std::time::Instant;

        let fixture: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/congested-routing.json")).unwrap();
        let (_, options) = Options::parse("route --no-retry --search-nodes 12000").unwrap();
        let blockers = [5, 8, 14, 17];
        for extra in [0, 2, 4] {
            let mut board = Board::default();
            let additional = blockers[..extra].iter().map(|&x| {
                json!({"op":"keepout","id":format!("density-{x}"),"min":[x,11],"max":[x+1,15]})
            });
            for edit in fixture.iter().cloned().chain(additional) {
                let edit = serde_json::from_value(edit).unwrap();
                crate::model::edit(&mut board, edit, crate::parts::get).unwrap();
            }
            let locked = board.tracks["manual-left"].clone();
            let saved_locks = board.locked_copper.clone();
            let mut repeat = board.clone();
            let start = Instant::now();
            let (open, _, stats) = run(&mut board, "route", options).unwrap();
            let elapsed = start.elapsed();
            let expanded = stats.search_stats()["expanded_states"].as_u64().unwrap();
            let links = open.iter().map(|net| net.connections.len()).sum::<usize>();
            assert!(
                (1..=6_000).contains(&expanded),
                "{extra} blockers expanded {expanded}"
            );
            assert_eq!(links, 1, "{extra} blockers affected a routable connection");
            assert_eq!(open[0].net, "CROSS");
            assert_eq!(board.locked_copper, saved_locks);
            let (repeat_open, _, repeat_stats) = run(&mut repeat, "route", options).unwrap();
            assert_eq!(
                repeat_open
                    .iter()
                    .map(|link| link.connections.len())
                    .sum::<usize>(),
                links
            );
            assert_eq!(repeat_stats.search_stats()["expanded_states"], expanded);
            assert_eq!(repeat, board);
            assert_eq!(board.tracks["manual-left"], locked);
            println!(
                "{}",
                json!({"extra_blockers":extra,"expanded_states":expanded,
                "open_links":links,"elapsed_ms":elapsed.as_secs_f64()*1000.0})
            );
        }
    }

    #[test]
    fn layer_index_preserves_arc_bulges_and_suppressed_plated_bores() {
        use serde_json::json;

        let mut board = Board::default();
        let edits: Vec<crate::model::Edit> = serde_json::from_value(json!([
            {"op":"outline","min":[0,0],"max":[20,20]},
            {"op":"set_copper_layers","inner":["signal","plane"]},
            {"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
            {"op":"connect","net":"N","pads":["J1.POS"]},
            {"op":"set_pad_stack","pad":"J1.POS","overrides":[{"layer":"signal","land":{"mode":"suppress"}}]},
            {"op":"arc_track","id":"curve","net":"N","side":"top","from":[3,10],"mid":[8,15],"to":[13,10],"width":0.25},
            {"op":"via","id":"blind","net":"N","at":[8,10],"diameter":0.6,"drill":0.3,
             "span":{"from":"top","to":"signal"}}
        ])).unwrap();
        for edit in edits {
            crate::model::edit(&mut board, edit, crate::parts::get).unwrap();
        }
        let transitions = ViaTransitions {
            through: true,
            partial: BTreeSet::new(),
        };
        let budget = Budget::new(100, usize::MAX, false);
        let space = Space {
            outline: board.outline.unwrap(),
            profile: None,
            keepouts: KeepoutIndex::new(&board.keepouts),
            holes: &board.holes,
            locked_copper: &board.locked_copper,
            items: items(&board)
                .into_iter()
                .map(|item| (item, CLEARANCE))
                .collect(),
            net_identity: "PROBE".to_owned(),
            trace_width: 200,
            permissible_layers: None,
            rule_clearance: CLEARANCE as i32,
            inner_count: 2,
            inner_layers: &board.inner_copper_layers,
            via: [600, 300],
            transitions: &transitions,
            budget: &budget,
            dense: false,
        };
        space.index_items();
        for (scope, drill) in [
            (LayerSet::Single(CopperLayer::Top), None),
            (LayerSet::Single(CopperLayer::Inner(0)), None),
            (LayerSet::Single(CopperLayer::Bottom), None),
            (
                LayerSet::Span {
                    from: CopperLayer::Inner(1),
                    to: CopperLayer::Bottom,
                },
                Some(300),
            ),
            (LayerSet::All, Some(300)),
        ] {
            for at in [
                [4000, 4000],
                [8000, 10000],
                [8000, 15000],
                [8100, 14800],
                [12000, 14000],
            ] {
                let copper = Copper {
                    land: None,
                    a: at,
                    b: at,
                    radius: 100.0,
                    layers: scope,
                };
                let overlaps = |i| space.item_rejection(&copper, drill, i).is_some();
                let expected: BTreeSet<_> =
                    (0..space.items.len()).filter(|i| overlaps(*i)).collect();
                let actual: BTreeSet<_> = space
                    .indexed_indices(&budget.obstacle_index.borrow(), &copper, drill)
                    .filter(|i| overlaps(*i))
                    .collect();
                assert_eq!(actual, expected, "{scope:?} at {at:?}");
                if matches!(scope, LayerSet::Single(CopperLayer::Top)) && at == [8000, 15000] {
                    assert!(actual.iter().any(|&i| space.items[i].0.id == "track/curve"));
                }
                if matches!(scope, LayerSet::Single(CopperLayer::Inner(0))) && at == [4000, 4000] {
                    assert!(actual.iter().any(|&i| space.items[i].0.id == "J1.POS"));
                }
            }
        }
    }

    #[test]
    fn keepout_index_preserves_concave_openings_and_clearance_near_tiles() {
        use serde_json::json;

        let polygon: Keepout = serde_json::from_value(json!({
            "polygon":[[2000,2000],[6000,2000],[6000,4000],[4000,4000],[4000,6000],[2000,6000]],
            "layers":["top"]
        }))
        .unwrap();
        let broad: Keepout = serde_json::from_value(json!({
            "min":[10000,10000],"max":[180000,180000]
        }))
        .unwrap();
        let keepouts = BTreeMap::from([("notch".into(), polygon), ("broad".into(), broad)]);
        let indexed = KeepoutIndex::new(&keepouts);
        assert_eq!(indexed.broad.len(), 1);
        for (at, layer, blocked) in [
            ([5000, 5000], CopperLayer::Top, false),
            ([3000, 5000], CopperLayer::Top, true),
            ([3000, 5000], CopperLayer::Bottom, false),
            ([1800, 5000], CopperLayer::Top, true),
            ([1700, 5000], CopperLayer::Top, false),
            ([11000, 11000], CopperLayer::Bottom, true),
        ] {
            let copper = Copper {
                land: None,
                a: at,
                b: at,
                radius: 100.0,
                layers: LayerSet::Single(layer),
            };
            assert_eq!(
                indexed.blocks(&copper, KeepoutClass::Track, &[]),
                blocked,
                "{at:?}"
            );
            assert_eq!(
                indexed.blocks(&copper, KeepoutClass::Track, &[]),
                keepouts
                    .values()
                    .any(|keepout| intersects_keepout_on_layers(
                        &copper,
                        keepout,
                        KeepoutClass::Track,
                        &[]
                    ))
            );
        }
    }

    #[test]
    fn a_new_routing_request_uses_rotated_and_mirrored_pad_accesses() {
        use serde_json::json;

        let mut samples = Vec::new();
        for (side, rotation) in [("top", 0), ("bottom", 90)] {
            let commands: Vec<crate::model::Edit> = serde_json::from_value(json!([
                {"op":"outline","min":[0,0],"max":[20,20]},
                {"op":"footprint","id":"PAD","revision":1,"description":"Offset routing pad","source":"test",
                 "pads":{"1":{"at":[1,0],"diameter":0.8}}},
                {"op":"place","id":"A","part":"PAD","library_revision":1,"at":[4,5],"rotation":rotation,"side":side},
                {"op":"place","id":"B","part":"PAD","library_revision":1,"at":[16,5],"rotation":0,"side":side},
                {"op":"connect","net":"N","pads":["A.1","B.1"]}
            ])).unwrap();
            let mut board = Board::default();
            for change in commands {
                crate::model::edit(&mut board, change, crate::parts::get).unwrap();
            }
            let expected = board.pad("A.1").unwrap().a;
            let (unresolved, _, stats) = run(&mut board, "route", Options::default()).unwrap();
            assert!(unresolved.is_empty());
            let result = stats.search_stats();
            let terminals = result["by_net"]["N"]["paths"][0]["terminals"]
                .as_array()
                .unwrap();
            let from = terminals
                .iter()
                .find(|terminal| terminal["object"] == "A.1")
                .unwrap();
            assert_eq!(from["layer"], side);
            assert_eq!(from["at_um"], json!(expected));
            samples.push(expected);
        }
        assert_ne!(samples[0], samples[1]);
    }

    #[test]
    fn compact_search_state_uses_less_storage_for_replay_labels() {
        type PriorEntry = (Node, (i32, Option<Node>, Option<(Point, LayerSet)>));
        let packed = std::mem::size_of::<(Node, LabelId)>() + std::mem::size_of::<SearchState>();
        let prior = std::mem::size_of::<PriorEntry>();
        assert!(
            packed < prior,
            "{packed} bytes per packed label vs {prior} previously"
        );
        let mut labels = SearchLabels::default();
        let a = ([1000, 1000], CopperLayer::Top);
        let b = ([1100, 1000], CopperLayer::Bottom);
        labels.assign(SearchState {
            node: a,
            cost: 0,
            parent: None,
            last_via: None,
        });
        let via = labels.via((b.0, LayerSet::All));
        labels.assign(SearchState {
            node: b,
            cost: 2600,
            parent: Some(labels.by_node[&a]),
            last_via: Some(via),
        });
        let current = labels.state(labels.by_node[&b]);
        assert_eq!(labels.state(current.parent.unwrap()).node, a);
        assert_eq!(
            labels.transition(current.last_via.unwrap()),
            (b.0, LayerSet::All)
        );
    }

    #[test]
    fn obstacle_index_matches_a_full_rebuild_after_rip_up_and_rollback() {
        let changes: Vec<crate::model::Edit> =
            serde_json::from_str(include_str!("../fixtures/congested-routing.json")).unwrap();
        let mut original = Board::default();
        for change in changes {
            crate::model::edit(&mut original, change, crate::parts::get).unwrap();
        }
        original
            .tracks
            .insert("auto-retry".into(), original.tracks["manual-left"].clone());
        let mut trial = original.clone();
        trial.tracks.remove("auto-retry").unwrap();
        let mut moved = trial.tracks["manual-left"].clone();
        moved.a = [4000, 11000];
        moved.b = [9000, 11000];
        trial.tracks.insert("rerouted".into(), moved);
        let mut placed = original.clone();
        let reference = placed.components.keys().next().unwrap().clone();
        placed.components.get_mut(&reference).unwrap().at[0] += 1200;

        let mut index = ObstacleIndex::default();
        for board in [&original, &trial, &placed, &original, &trial] {
            let items: Vec<_> = items(board)
                .into_iter()
                .map(|item| (item, CLEARANCE))
                .collect();
            index.update(&items, 0);
            if std::ptr::eq(board, &placed) {
                assert!(index.reused_records > 0);
                assert!(index.rebuilt_records > 0);
            }
            let mut rebuilt = ObstacleIndex::default();
            rebuilt.update(&items, 0);
            assert_eq!(index.by_tile, rebuilt.by_tile);
            assert!(board.locked_copper.contains("track/manual-left"));
            assert_eq!(board.tracks["manual-left"], original.tracks["manual-left"]);
        }
        let reuse = index.reuse_stats();
        assert_eq!(reuse["index_updates"], 5);
        assert!(reuse["records_reused"].as_u64().unwrap() > 0);
        assert!(reuse["records_rebuilt"].as_u64().unwrap() > 0);
    }

    #[test]
    fn obstacle_index_repair_preserves_untouched_tiles() {
        use crate::model::{Rect, TrackLayer};

        let mut board = Board {
            outline: Some(Rect {
                min: [0, 0],
                max: [20_000, 20_000],
            }),
            ..Board::default()
        };
        for (id, a, b) in [
            ("local", [2_000, 2_000], [3_000, 2_000]),
            ("remote", [15_000, 15_000], [16_000, 15_000]),
        ] {
            board.tracks.insert(
                id.to_owned(),
                Track {
                    a,
                    b,
                    arc: None,
                    taper_end_width_um: None,
                    layer: TrackLayer::Outer { side: Side::Top },
                    width: 200,
                    net: id.to_owned(),
                },
            );
        }

        fn indexed(board: &Board) -> (Vec<(Item<'_>, f64)>, usize) {
            let source: Vec<_> = items(board)
                .into_iter()
                .map(|item| (item, CLEARANCE))
                .collect();
            let remote = source
                .iter()
                .position(|(item, _)| item.id == "track/remote")
                .unwrap();
            (source, remote)
        }
        let mut index = ObstacleIndex::default();
        let (before_items, remote) = indexed(&board);
        index.update(&before_items, 0);
        let untouched_before: BTreeSet<_> = index
            .by_tile
            .iter()
            .filter(|(_, entries)| entries.contains(&remote))
            .map(|(key, _)| *key)
            .collect();

        board.tracks.get_mut("local").unwrap().a = [2_000, 5_000];
        board.tracks.get_mut("local").unwrap().b = [3_000, 5_000];
        let (after_items, remote) = indexed(&board);
        index.update(&after_items, 0);
        let untouched_after: BTreeSet<_> = index
            .by_tile
            .iter()
            .filter(|(_, entries)| entries.contains(&remote))
            .map(|(key, _)| *key)
            .collect();

        assert_eq!(untouched_after, untouched_before);
        assert_eq!(index.rebuilt_records, 1);
        assert_eq!(index.reused_records, 1);
    }

    #[test]
    fn indexed_and_exhaustive_routing_agree_on_seeded_probes() {
        use serde_json::json;

        let commands:Vec<crate::model::Edit> = serde_json::from_value(json!([
            {"op":"outline","min":[0,0],"max":[16,12]},
            {"op":"set_copper_layers","inner":["signal"]},
            {"op":"place","id":"J","part":"POWER-2","library_revision":1,"at":[3,4],"rotation":0,"side":"top"},
            {"op":"connect","net":"N","pads":["J.POS"]},
            {"op":"arc_track","id":"curve","net":"N","side":"top","from":[6,3],"mid":[10,7],"to":[14,3],"width":0.25},
            {"op":"via","id":"blind","net":"N","at":[12,8],"diameter":0.6,"drill":0.3,
             "span":{"from":"signal","to":"bottom"}},
            {"op":"keepout","id":"concave","layers":["top"],"polygon":[[2,7],[6,7],[6,9],[4,9],[4,11],[2,11]]}
        ])).unwrap();
        let mut board = Board::default();
        for command in commands {
            crate::model::edit(&mut board, command, crate::parts::get).unwrap();
        }
        let transitions = ViaTransitions {
            through: true,
            partial: BTreeSet::new(),
        };
        let budget = Budget::new(100, usize::MAX, false);
        let space = Space {
            outline: board.outline.unwrap(),
            profile: None,
            keepouts: KeepoutIndex::new(&board.keepouts),
            holes: &board.holes,
            locked_copper: &board.locked_copper,
            items: items(&board)
                .into_iter()
                .map(|item| (item, 250.0))
                .collect(),
            net_identity: "OTHER".into(),
            trace_width: 200,
            permissible_layers: None,
            rule_clearance: 250,
            inner_count: 1,
            inner_layers: &board.inner_copper_layers,
            via: [600, 300],
            transitions: &transitions,
            budget: &budget,
            dense: false,
        };
        space.index_items();
        let mut hits = [0usize; 2];
        for seed in [1u32, 42, 15485863] {
            let mut state = seed;
            let mut next = |limit| {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                (state >> 8) as i32 % limit
            };
            for _ in 0..128 {
                let a = [next(18000) - 1000, next(14000) - 1000];
                let (layers, drill) = match next(4) {
                    0 => (LayerSet::Single(CopperLayer::Top), None),
                    1 => (LayerSet::Single(CopperLayer::Inner(0)), None),
                    2 => (LayerSet::Single(CopperLayer::Bottom), None),
                    _ => (LayerSet::All, Some(300)),
                };
                let b = if drill.is_some() {
                    a
                } else {
                    [a[0] + next(2000) - 1000, a[1] + next(2000) - 1000]
                };
                let probe = Copper {
                    land: None,
                    a,
                    b,
                    radius: f64::from(100 + next(300)),
                    layers,
                };
                let class = if drill.is_some() {
                    KeepoutClass::Via
                } else {
                    KeepoutClass::Track
                };
                let expected = within_profile(&probe, space.outline, None)
                    && !board.keepouts.values().any(|keepout| {
                        intersects_keepout_on_layers(
                            &probe,
                            keepout,
                            class,
                            &board.inner_copper_layers,
                        )
                    })
                    && !(0..space.items.len())
                        .any(|index| space.item_rejection(&probe, drill, index).is_some());
                assert_eq!(
                    space.allowed(probe, drill),
                    expected,
                    "seed={seed} {a:?} {b:?} {layers:?}"
                );
                hits[usize::from(expected)] += 1;
            }
        }
        assert!(hits.into_iter().all(|count| count >= 20), "{hits:?}");
    }

    #[test]
    fn drill_spacing_respects_the_intersection_of_spans() {
        use CopperLayer::{Bottom, Inner, Top};
        let transitions = ViaTransitions {
            through: false,
            partial: [(Top, Inner(0)), (Inner(0), Inner(1)), (Inner(1), Bottom)]
                .into_iter()
                .collect(),
        };
        let a = [5000, 5000];
        let b = [9000, 5000];
        let disjoint = [
            (a, Top),
            (a, Inner(0)),
            (b, Inner(0)),
            (b, Inner(1)),
            (a, Inner(1)),
            (a, Bottom),
        ];
        assert!(valid_drill_spacing(&disjoint, 300, &transitions));
        let near = [5200, 5000];
        let intersecting = [(a, Top), (a, Inner(0)), (near, Inner(0)), (near, Inner(1))];
        assert!(!valid_drill_spacing(&intersecting, 300, &transitions));
    }

    #[test]
    fn static_clearance_cache_stays_bounded_across_repeated_trial_probes() {
        let board = Board::default();
        let transitions = ViaTransitions {
            through: true,
            partial: BTreeSet::new(),
        };
        let budget = Budget::new(100, usize::MAX, false);
        let space = Space {
            outline: Rect {
                min: [0, 0],
                max: [20_000, 20_000],
            },
            profile: None,
            keepouts: KeepoutIndex::new(&board.keepouts),
            holes: &board.holes,
            locked_copper: &board.locked_copper,
            items: Vec::new(),
            net_identity: "N".into(),
            trace_width: 200,
            permissible_layers: None,
            rule_clearance: CLEARANCE as i32,
            inner_count: 0,
            inner_layers: &[],
            via: [600, 300],
            transitions: &transitions,
            budget: &budget,
            dense: false,
        };
        for index in 0..(STATIC_CLEARANCE_CACHE_LIMIT + 128) {
            let coordinate = index as i32;
            let probe = Copper {
                land: None,
                a: [coordinate, coordinate * 2],
                b: [coordinate, coordinate * 2],
                radius: 100.0,
                layers: LayerSet::Single(CopperLayer::Top),
            };
            space.static_clearance(&probe, None);
        }
        assert_eq!(
            budget.static_clearance.borrow().len(),
            STATIC_CLEARANCE_CACHE_LIMIT
        );
        for _ in 0..4 {
            for index in 0..128 {
                let coordinate = index + 40_000;
                let probe = Copper {
                    land: None,
                    a: [coordinate, coordinate * 2],
                    b: [coordinate, coordinate * 2],
                    radius: 100.0,
                    layers: LayerSet::Single(CopperLayer::Top),
                };
                space.static_clearance(&probe, None);
            }
            assert_eq!(
                budget.static_clearance.borrow().len(),
                STATIC_CLEARANCE_CACHE_LIMIT
            );
        }
    }
}

#[cfg(test)]
#[test]
fn suppressed_pad_land_has_no_routing_access_but_barrel_connects() {
    let mut board = Board {
        inner_copper_layers: vec!["blocked".into(), "open".into()],
        ..Default::default()
    };
    let placement = serde_json::from_str(
        r#"{"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[10,10],"rotation":0,"side":"top"}"#,
    ).unwrap();
    crate::model::edit(&mut board, placement, crate::parts::get).unwrap();
    let pad = board
        .components
        .get_mut("J1")
        .unwrap()
        .pads
        .get_mut("POS")
        .unwrap();
    pad.layer_overrides.insert(
        "blocked".into(),
        crate::pad_geometry::LayerLandOverride::Suppress,
    );
    let [x, y] = pad.a;
    let radius = pad.drill.unwrap() / 2;
    board
        .nets
        .insert("N".into(), BTreeSet::from(["J1.POS".into()]));
    board.tracks.insert(
        "T1".into(),
        Track {
            taper_end_width_um: None,
            a: [x - radius - 100, y],
            b: [x - radius - 700, y],
            arc: None,
            width: 200,
            layer: crate::model::TrackLayer::Inner {
                layer: "blocked".into(),
            },
            net: "N".into(),
        },
    );
    let geometry = items(&board);
    let pad_index = geometry
        .iter()
        .position(|item| item.id == "J1.POS")
        .unwrap();
    let track_index = geometry
        .iter()
        .position(|item| item.id == "track/T1")
        .unwrap();
    let pad = board.pad("J1.POS").unwrap();
    let access = pad_access(pad, &geometry[pad_index], 200, 2);
    assert!(
        !access
            .iter()
            .any(|(_, layer)| *layer == CopperLayer::Inner(0))
    );
    assert!(access.contains(&(pad.a, CopperLayer::Inner(1))));
    assert!(access.contains(&(pad.a, CopperLayer::Top)));
    let connected = Connectivity::new(&geometry);
    assert_eq!(connected.root(pad_index), connected.root(track_index));
}
