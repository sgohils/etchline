pub use crate::model::KeepoutClass;
use crate::model::{
    ANNULUS, Board, CLEARANCE, EDGE, Keepout, MIN_DRILL, MechanicalHole, Pad, Point, Rect, Side,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum CopperLayer {
    Top,
    Inner(usize),
    Bottom,
}

impl CopperLayer {
    pub fn face(self) -> Option<Side> {
        match self {
            Self::Top => Some(Side::Top),
            Self::Bottom => Some(Side::Bottom),
            Self::Inner(_) => None,
        }
    }

    pub(crate) fn at(index: usize, count: usize) -> Self {
        if index == 0 {
            Self::Top
        } else if index + 1 == count {
            Self::Bottom
        } else {
            Self::Inner(index - 1)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayerSet {
    All,
    Single(CopperLayer),
    Span { from: CopperLayer, to: CopperLayer },
}

impl LayerSet {
    pub fn on_face(side: Side) -> Self {
        Self::Single(match side {
            Side::Top => CopperLayer::Top,
            Side::Bottom => CopperLayer::Bottom,
        })
    }

    pub fn face(self) -> Option<Side> {
        match self {
            Self::All | Self::Span { .. } | Self::Single(CopperLayer::Inner(_)) => None,
            Self::Single(CopperLayer::Top) => Some(Side::Top),
            Self::Single(CopperLayer::Bottom) => Some(Side::Bottom),
        }
    }

    pub fn includes(self, layer: CopperLayer) -> bool {
        self.intersects(Self::Single(layer))
    }

    pub fn includes_face(self, side: Side) -> bool {
        self.intersects(Self::on_face(side))
    }

    pub(crate) fn intersects(self, other: Self) -> bool {
        let (start, end) = self.bounds();
        let (other_start, other_end) = other.bounds();
        start <= other_end && other_start <= end
    }

    fn bounds(self) -> (CopperLayer, CopperLayer) {
        match self {
            Self::All => (CopperLayer::Top, CopperLayer::Bottom),
            Self::Single(layer) => (layer, layer),
            Self::Span { from, to } => (from, to),
        }
    }
}

#[derive(Clone)]
pub struct Copper {
    pub land: Option<crate::land::Land>,
    pub a: Point,
    pub b: Point,
    pub radius: f64,
    pub layers: LayerSet,
}

impl Copper {
    pub fn layers_overlap(&self, other: &Self) -> bool {
        self.layers.intersects(other.layers)
    }

    pub fn gap(&self, other: &Self) -> f64 {
        if self.land.is_some() || other.land.is_some() {
            return crate::land::core_gap(&self.core(), &other.core()) - self.radius - other.radius;
        }
        segment_distance(self.a, self.b, other.a, other.b) - self.radius - other.radius
    }

    pub fn near(&self, other: &Self, clearance: f64) -> bool {
        let limit = self.radius + other.radius + clearance;
        if self.land.is_some() || other.land.is_some() {
            let (a_min, a_max) = self.core_bounds();
            let (b_min, b_max) = other.core_bounds();
            return (0..2).all(|i| a_min[i] - b_max[i] <= limit && b_min[i] - a_max[i] <= limit);
        }
        (0..2).all(|i| {
            f64::from(self.a[i].min(self.b[i]) - other.a[i].max(other.b[i])) <= limit
                && f64::from(other.a[i].min(other.b[i]) - self.a[i].max(self.b[i])) <= limit
        })
    }

    pub(crate) fn core(&self) -> Vec<[f64; 2]> {
        match &self.land {
            Some(land) => land.core(self.a),
            None => {
                let [a, b] = [self.a, self.b].map(|p| p.map(f64::from));
                vec![a, b]
            }
        }
    }

    pub(crate) fn core_bounds(&self) -> ([f64; 2], [f64; 2]) {
        let core = self.core();
        core.iter()
            .fold((core[0], core[0]), |(mut min, mut max), p| {
                for i in 0..2 {
                    min[i] = min[i].min(p[i]);
                    max[i] = max[i].max(p[i]);
                }
                (min, max)
            })
    }

    pub(crate) fn signed_distance(&self, p: Point) -> f64 {
        self.land.as_ref().map_or_else(
            || point_distance(p, self.a, self.b) - self.radius,
            |land| land.signed_distance(self.a, p),
        )
    }

    pub(crate) fn polygon_path(&self) -> Vec<Point> {
        self.contour().unwrap_or_else(|| {
            let segments = ((std::f64::consts::PI
                / (1.0 - 0.5 / self.radius).clamp(-1.0, 1.0).acos())
            .ceil() as usize)
                .clamp(16, 256)
                .next_multiple_of(4);
            capsule_segments(
                self.a.map(f64::from),
                self.b.map(f64::from),
                self.radius,
                segments,
            )
            .into_iter()
            .map(|point| point.map(|value| value.round() as i32))
            .collect()
        })
    }

    pub(crate) fn contour(&self) -> Option<Vec<Point>> {
        self.land.as_ref().map(|land| land.contour(self.a))
    }
}

pub struct Item<'a> {
    pub id: String,
    pub net: Option<&'a str>,
    pub net_identity: Option<String>,
    pub copper: Copper,
    pub drill: Option<i32>,
    pub drill_offset: Option<crate::model::Point>,
    pub slot: Option<crate::pad_geometry::Slot>,
    layer_copper: BTreeMap<CopperLayer, Option<Copper>>,
}

fn item_keepout_class(item: &Item<'_>) -> KeepoutClass {
    if item.id.starts_with("track/") {
        KeepoutClass::Track
    } else if item.id.starts_with("via/") {
        KeepoutClass::Via
    } else {
        KeepoutClass::Pad
    }
}

impl Item<'_> {
    pub(crate) fn copper_on_layer(&self, layer: CopperLayer) -> Option<&Copper> {
        self.layer_copper.get(&layer).map_or_else(
            || self.copper.layers.includes(layer).then_some(&self.copper),
            Option::as_ref,
        )
    }

    pub(crate) fn has_layer_overrides(&self) -> bool {
        !self.layer_copper.is_empty()
    }

    pub(crate) fn lands(&self) -> impl Iterator<Item = &Copper> {
        self.layer_copper
            .values()
            .filter_map(Option::as_ref)
            .chain((!self.has_layer_overrides()).then_some(&self.copper))
    }

    pub(crate) fn blocks_copper(&self, probe: &Copper, clearance: f64) -> bool {
        let blocks = |land: &Copper| {
            probe.layers_overlap(land)
                && probe.near(land, clearance)
                && probe.gap(land) < clearance - 1e-7
        };
        self.lands().any(blocks)
            || self.layer_copper.iter().any(|(layer, land)| {
                land.is_none()
                    && probe.layers.includes(*layer)
                    && self.bore().as_ref().is_some_and(blocks)
            })
    }

    pub(crate) fn touches(&self, other: &Self) -> bool {
        let contact = |a: &Copper, b: &Copper| a.near(b, 0.0) && a.gap(b) <= 1e-7;
        if !self.has_layer_overrides() && !other.has_layer_overrides() {
            return self.copper.layers_overlap(&other.copper)
                && contact(&self.copper, &other.copper);
        }
        let layers = if self.has_layer_overrides() {
            &self.layer_copper
        } else {
            &other.layer_copper
        };
        layers.keys().copied().any(|layer| {
            match (self.copper_on_layer(layer), other.copper_on_layer(layer)) {
                (Some(a), Some(b)) => contact(a, b),
                (None, Some(b)) if self.has_layer_overrides() => self
                    .bore()
                    .is_some_and(|bore| crate::pad_geometry::copper_touches_wall(&bore, b)),
                (Some(a), None) if other.has_layer_overrides() => other
                    .bore()
                    .is_some_and(|bore| crate::pad_geometry::copper_touches_wall(&bore, a)),
                _ => false,
            }
        })
    }

    pub(crate) fn bore(&self) -> Option<Copper> {
        self.slot.map(crate::pad_geometry::Slot::bore).or_else(|| {
            self.drill.map(|width| Copper {
                land: None,
                a: self.drill_offset.map_or(self.copper.a, |offset| {
                    [self.copper.a[0] + offset[0], self.copper.a[1] + offset[1]]
                }),
                b: self.drill_offset.map_or(self.copper.a, |offset| {
                    [self.copper.a[0] + offset[0], self.copper.a[1] + offset[1]]
                }),
                radius: f64::from(width) / 2.0,
                layers: self.copper.layers,
            })
        })
    }
}

pub(crate) fn pad_copper(pad: &Pad) -> Copper {
    Copper {
        land: pad.shape.clone(),
        a: pad.a,
        b: pad.b,
        radius: pad
            .shape
            .as_ref()
            .map_or(f64::from(pad.diameter) / 2.0, |land| {
                f64::from(land.corner_radius)
            }),
        layers: if pad.drill.is_some() || pad.slot.is_some() {
            LayerSet::All
        } else {
            LayerSet::on_face(pad.side)
        },
    }
}

fn resolve_pad_copper(board: &Board, pad: &Pad) -> BTreeMap<CopperLayer, Option<Copper>> {
    if pad.layer_overrides.is_empty() {
        return BTreeMap::new();
    }
    let count = board.inner_copper_layers.len() + 2;
    board
        .copper_layer_names()
        .enumerate()
        .map(|(index, name)| {
            let layer = CopperLayer::at(index, count);
            let geometry =
                crate::pad_geometry::resolve_pad_layer(board, pad, name, &pad.layer_overrides)
                    .expect("validated pad stack");
            let copper = geometry.land.map(|land| Copper {
                radius: land
                    .shape
                    .as_ref()
                    .map_or(f64::from(land.diameter) / 2.0, |shape| {
                        f64::from(shape.corner_radius)
                    }),
                land: land.shape,
                a: land.a,
                b: land.b,
                layers: LayerSet::Single(layer),
            });
            (layer, copper)
        })
        .collect()
}

fn copper_clearance_gap(board: &Board, a: &Item<'_>, b: &Item<'_>, clearance: f64) -> Option<f64> {
    let gap = |a: &Copper, b: &Copper| a.near(b, clearance).then(|| a.gap(b));
    if a.layer_copper.is_empty() && b.layer_copper.is_empty() {
        return a
            .copper
            .layers_overlap(&b.copper)
            .then(|| gap(&a.copper, &b.copper))
            .flatten();
    }

    // Through plating stays physical even where an annular land was suppressed.
    let a_bore = a.bore();
    let b_bore = b.bore();
    let count = board.inner_copper_layers.len() + 2;
    (0..count)
        .filter_map(|index| {
            let layer = CopperLayer::at(index, count);
            let a = a
                .copper_on_layer(layer)
                .or_else(|| a_bore.as_ref().filter(|bore| bore.layers.includes(layer)))?;
            let b = b
                .copper_on_layer(layer)
                .or_else(|| b_bore.as_ref().filter(|bore| bore.layers.includes(layer)))?;
            gap(a, b)
        })
        .min_by(f64::total_cmp)
}

pub(crate) fn pad_items(board: &Board) -> Vec<Item<'_>> {
    pad_items_with_net_names(board, &board.resolved_net_names())
}

fn pad_items_with_net_names<'a>(
    board: &'a Board,
    resolved: &BTreeMap<String, String>,
) -> Vec<Item<'a>> {
    let assignments: BTreeMap<_, _> = board
        .nets
        .iter()
        .flat_map(|(net, pads)| pads.iter().map(move |pad| (pad.as_str(), net.as_str())))
        .collect();
    let mut result = Vec::new();
    for (component, placed) in &board.components {
        for (pin, pad) in &placed.pads {
            let id = format!("{component}.{pin}");
            result.push(Item {
                net: assignments.get(id.as_str()).copied(),
                net_identity: assignments
                    .get(id.as_str())
                    .and_then(|net| resolved.get(*net))
                    .cloned(),
                id,
                copper: pad_copper(pad),
                layer_copper: resolve_pad_copper(board, pad),
                drill: pad.drill,
                drill_offset: pad.drill_offset,
                slot: pad.slot,
            });
        }
    }
    result
}

pub fn items(board: &Board) -> Vec<Item<'_>> {
    let resolved = board.resolved_net_names();
    let mut result = pad_items_with_net_names(board, &resolved);
    for (id, track) in &board.tracks {
        let taper = track.taper_land().expect("validated track taper");
        let centerline = track
            .arc
            .as_ref()
            .map_or_else(
                || Ok(vec![track.a, track.b]),
                |arc| crate::profile::tessellate_arc(track.a, arc.mid, track.b),
            )
            .expect("validated track arc");
        let sagitta = if track.arc.is_some() {
            crate::profile::ARC_TOLERANCE_UM
        } else {
            0.0
        };
        let layers = match &track.layer {
            crate::model::TrackLayer::Outer { side } => LayerSet::on_face(*side),
            crate::model::TrackLayer::Inner { layer } => LayerSet::Single(CopperLayer::Inner(
                board
                    .inner_copper_layers
                    .iter()
                    .position(|name| name == layer)
                    .expect("validated track layer"),
            )),
        };
        for chord in centerline.windows(2) {
            result.push(Item {
                id: format!("track/{id}"),
                net: Some(&track.net),
                net_identity: resolved.get(&track.net).cloned(),
                copper: Copper {
                    land: taper.clone(),
                    a: chord[0],
                    b: chord[1],
                    radius: if taper.is_some() {
                        0.0
                    } else {
                        f64::from(track.width) / 2.0 + sagitta
                    },
                    layers,
                },
                drill: None,
                drill_offset: None,
                slot: None,
                layer_copper: BTreeMap::new(),
            });
        }
    }
    result.extend(board.vias.iter().map(|(id, via)| Item {
        id: format!("via/{id}"),
        net: Some(&via.net),
        net_identity: resolved.get(&via.net).cloned(),
        copper: Copper {
            land: None,
            a: via.at,
            b: via.at,
            radius: f64::from(via.diameter) / 2.0,
            layers: via.span.as_ref().map_or(LayerSet::All, |span| {
                let count = board.inner_copper_layers.len() + 2;
                let (from, to) = span
                    .indices(&board.inner_copper_layers)
                    .expect("validated via span");
                LayerSet::Span {
                    from: CopperLayer::at(from, count),
                    to: CopperLayer::at(to, count),
                }
            }),
        },
        layer_copper: BTreeMap::new(),
        drill: Some(via.drill),
        drill_offset: None,
        slot: None,
    }));
    result
}

pub(crate) fn capsule_segments(
    a: [f64; 2],
    b: [f64; 2],
    radius: f64,
    segments: usize,
) -> Vec<[f64; 2]> {
    let angle = (b[1] - a[1]).atan2(b[0] - a[0]);
    let sample =
        |p: [f64; 2], theta: f64| [p[0] + theta.cos() * radius, p[1] + theta.sin() * radius];
    let step = std::f64::consts::TAU / segments as f64;
    if a == b {
        return (0..segments).map(|i| sample(a, i as f64 * step)).collect();
    }
    let half = |p, start| (0..=segments / 2).map(move |i| sample(p, start + i as f64 * step));
    half(b, angle - std::f64::consts::FRAC_PI_2)
        .chain(half(a, angle + std::f64::consts::FRAC_PI_2))
        .collect()
}

pub fn point_distance(p: Point, a: Point, b: Point) -> f64 {
    let [x, y] = [f64::from(b[0] - a[0]), f64::from(b[1] - a[1])];
    let [u, v] = [f64::from(p[0] - a[0]), f64::from(p[1] - a[1])];
    let length_squared = x * x + y * y;
    if length_squared == 0.0 {
        return u.hypot(v);
    }
    let t = ((u * x + v * y) / length_squared).clamp(0.0, 1.0);
    (u - t * x).hypot(v - t * y)
}

pub(crate) fn segment_distance(a: Point, b: Point, c: Point, d: Point) -> f64 {
    if crate::profile::intersects(a, b, c, d) {
        return 0.0;
    }
    point_distance(a, c, d)
        .min(point_distance(b, c, d))
        .min(point_distance(c, a, b))
        .min(point_distance(d, a, b))
}

pub(crate) fn within_profile(
    copper: &Copper,
    bounds: Rect,
    profile: Option<&crate::profile::Profile>,
) -> bool {
    edge_clearance(copper, bounds, profile) >= EDGE
}

pub(crate) fn edge_clearance(
    copper: &Copper,
    bounds: Rect,
    profile: Option<&crate::profile::Profile>,
) -> f64 {
    let (minimum, maximum) = copper.core_bounds();
    let rectangular = (0..2)
        .map(|axis| {
            (minimum[axis] - f64::from(bounds.min[axis]))
                .min(f64::from(bounds.max[axis]) - maximum[axis])
        })
        .fold(f64::INFINITY, f64::min)
        - copper.radius;
    let Some(profile) = profile else {
        return rectangular;
    };
    if !profile.contains(copper.a) || !profile.contains(copper.b) {
        return -1.0;
    }
    let profile_margin = profile.with_tessellation_margin(0.0);
    let contour = profile
        .contours()
        .flat_map(crate::profile::edges)
        .map(|(start, end)| {
            copper.gap(&Copper {
                land: None,
                a: start,
                b: end,
                radius: 0.0,
                layers: LayerSet::All,
            }) - profile_margin
        })
        .fold(f64::INFINITY, f64::min);
    rectangular.min(contour)
}

pub(crate) fn clear_profile(
    copper: Copper,
    profile: &crate::profile::Profile,
    clearance: f64,
) -> bool {
    let clearance = profile.with_tessellation_margin(clearance);
    profile.contains(copper.a)
        && profile
            .contours()
            .flat_map(crate::profile::edges)
            .all(|(a, b)| {
                copper.gap(&Copper {
                    land: None,
                    a,
                    b,
                    radius: 0.0,
                    layers: LayerSet::All,
                }) >= clearance
            })
}

pub fn within(copper: Copper, rect: Rect) -> bool {
    if copper.land.is_some() {
        let (min, max) = copper.core_bounds();
        return (0..2).all(|i| {
            (min[i] - f64::from(rect.min[i])).min(f64::from(rect.max[i]) - max[i])
                >= copper.radius + EDGE
        });
    }
    [copper.a, copper.b].iter().all(|p| {
        (0..2).all(|i| {
            f64::from(p[i] - rect.min[i]).min(f64::from(rect.max[i] - p[i])) >= copper.radius + EDGE
        })
    })
}

pub fn intersects_keepout(copper: &Copper, keepout: &Keepout) -> bool {
    match keepout {
        Keepout::Rectangle(rect) | Keepout::RestrictedRectangle { rect, .. } => {
            intersects_rectangle_keepout(copper, *rect)
        }
        Keepout::Polygon(polygon) | Keepout::RestrictedPolygon { polygon, .. } => {
            intersects_polygon_keepout(copper, polygon.points())
        }
    }
}

pub fn intersects_keepout_class(copper: &Copper, keepout: &Keepout, class: KeepoutClass) -> bool {
    keepout.restrictions().restricts(class) && intersects_keepout(copper, keepout)
}

fn selected_keepout_layers<'a>(
    layers: &'a [String],
    inner: &'a [String],
) -> impl Iterator<Item = CopperLayer> + 'a {
    layers.iter().filter_map(|layer| match layer.as_str() {
        "top" => Some(CopperLayer::Top),
        "bottom" => Some(CopperLayer::Bottom),
        _ => inner
            .iter()
            .position(|name| name == layer)
            .map(CopperLayer::Inner),
    })
}

pub(crate) fn intersects_keepout_on_layers(
    copper: &Copper,
    keepout: &Keepout,
    class: KeepoutClass,
    inner: &[String],
) -> bool {
    keepout.layer_names().is_none_or(|layers| {
        selected_keepout_layers(layers, inner).any(|layer| copper.layers.includes(layer))
    }) && intersects_keepout_class(copper, keepout, class)
}

fn intersects_rectangle_keepout(copper: &Copper, rect: Rect) -> bool {
    let [x1, y1] = rect.min;
    let [x2, y2] = rect.max;
    let corners = [[x1, y1], [x2, y1], [x2, y2], [x1, y2]];
    if copper.land.is_some() {
        let core = copper.core();
        let corners = corners.map(|p| p.map(f64::from));
        return crate::land::core_gap(&core, &corners) < copper.radius + CLEARANCE;
    }
    let extent = Copper {
        land: None,
        a: rect.min,
        b: rect.max,
        radius: 0.0,
        layers: LayerSet::All,
    };
    copper.near(&extent, CLEARANCE)
        && ([copper.a, copper.b]
            .into_iter()
            .any(|p| (0..2).all(|i| p[i] >= rect.min[i] && p[i] <= rect.max[i]))
            || (0..4).any(|i| {
                segment_distance(copper.a, copper.b, corners[i], corners[(i + 1) % 4])
                    < copper.radius + CLEARANCE
            }))
}

fn intersects_polygon_keepout(copper: &Copper, polygon: &[Point]) -> bool {
    let limit = copper.radius + CLEARANCE;
    if copper.land.is_some() {
        let core = copper.core();
        let core_inside = core
            .iter()
            .any(|&p| crate::profile::contains(polygon, p.map(|value| value.round() as i32)));
        if core_inside {
            return true;
        }
        let shape: Vec<_> = polygon.iter().map(|p| p.map(f64::from)).collect();
        return crate::land::core_gap(&core, &shape) < limit;
    }
    if [copper.a, copper.b]
        .into_iter()
        .any(|p| crate::profile::contains(polygon, p))
    {
        return true;
    }
    (0..polygon.len()).any(|i| {
        segment_distance(
            copper.a,
            copper.b,
            polygon[i],
            polygon[(i + 1) % polygon.len()],
        ) < limit
    })
}

pub fn drill_gap(a: Point, a_drill: i32, b: Point, b_drill: i32) -> f64 {
    point_distance(a, b, b) - f64::from(a_drill + b_drill) / 2.0
}

pub fn hole_extent(hole: &MechanicalHole) -> Copper {
    if let Some(slot) = hole.slot {
        return slot.bore();
    }
    Copper {
        land: None,
        a: hole.center(),
        b: hole.center(),
        radius: f64::from(hole.diameter) / 2.0,
        layers: LayerSet::All,
    }
}

pub struct Connectivity {
    parents: Vec<usize>,
}

impl Connectivity {
    pub(crate) fn with_fill(items: &[Item<'_>], fill: Option<&crate::pour::Fill>) -> Self {
        let mut connectivity = Self::new(items);
        if let Some(fill) = fill.filter(|fill| fill.failure.is_none()) {
            for region in &fill.regions {
                connectivity.join_contacts(&region.contacts);
            }
        }
        connectivity
    }

    pub fn new(items: &[Item<'_>]) -> Self {
        let mut connectivity = Self {
            parents: (0..items.len()).collect(),
        };
        for (i, first) in items.iter().enumerate() {
            for (j, second) in items[..i].iter().enumerate() {
                if first.net_identity.is_some()
                    && first.net_identity == second.net_identity
                    && first.touches(second)
                {
                    connectivity.join(i, j);
                }
            }
        }
        connectivity
    }

    pub fn root(&self, mut index: usize) -> usize {
        while self.parents[index] != index {
            index = self.parents[index];
        }
        index
    }

    pub(crate) fn pad_groups(
        &self,
        items: &[Item<'_>],
        pads: &std::collections::BTreeSet<String>,
    ) -> BTreeMap<usize, Vec<usize>> {
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for (index, item) in items.iter().enumerate() {
            if pads.contains(&item.id) {
                groups.entry(self.root(index)).or_default().push(index);
            }
        }
        groups
    }

    fn join(&mut self, first: usize, second: usize) {
        let root = self.root(first);
        self.parents[root] = self.root(second);
    }

    pub(crate) fn join_contacts(&mut self, contacts: &[usize]) {
        if let Some((&first, rest)) = contacts.split_first() {
            for &other in rest {
                self.join(other, first);
            }
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Issue {
    pub code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub net: Option<String>,
    pub items: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_um: Option<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual_um: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit_um: Option<i64>,
}

pub(crate) fn identify_findings(issues: &[Issue]) -> crate::model::Result<Vec<(String, &Issue)>> {
    use sha2::{Digest, Sha256};
    let mut identities = issues
        .iter()
        .map(|issue| {
            let bytes = serde_json::to_vec(issue)?;
            Ok((format!("{:x}", Sha256::digest(bytes)), issue))
        })
        .collect::<crate::model::Result<Vec<_>>>()?;
    identities.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(identities
        .iter()
        .enumerate()
        .map(|(index, (digest, issue))| {
            let first = identities.partition_point(|(other, _)| other < digest);
            (format!("{digest}/{:08}", index - first), *issue)
        })
        .collect())
}

pub fn check(board: &Board) -> Vec<Issue> {
    let items = items(board);
    let fills = crate::pour::FillSnapshot::evaluate(board, &items);
    check_snapshot(board, &crate::silk::artwork(board), &items, fills.primary())
}

pub(crate) fn check_snapshot(
    board: &Board,
    artwork: &[crate::silk::Marking<'_>],
    items: &[Item<'_>],
    fill: Option<&crate::pour::Fill>,
) -> Vec<Issue> {
    let connectivity = Connectivity::with_fill(items, fill);
    let resolved_names = board.resolved_net_names();
    let net_rules: BTreeMap<_, _> = board
        .nets
        .keys()
        .map(|net| (net.as_str(), board.net_rules_resolved(net, &resolved_names)))
        .collect();
    let mut issues = Vec::new();
    let mut pair_spacing_issues = Vec::new();
    let failed_pour = fill
        .and_then(|fill| fill.failing_pour.as_ref())
        .and_then(|id| board.pours.get(id))
        .or(board.pour.as_ref());
    if let Some(reason) = fill.and_then(|fill| fill.failure)
        && let Some(pour) = failed_pour
    {
        issues.push(Issue {
            code: "pour_fill_failed",
            net: Some(pour.net.clone()),
            items: vec![
                pour.id
                    .as_ref()
                    .map_or_else(|| "pour".to_owned(), |id| format!("pour/{id}")),
            ],
            at_um: None,
            side: pour.layer.face(),
            layer: match pour.layer {
                CopperLayer::Inner(index) => {
                    Some(pour.inner_layer_name.clone().unwrap_or_else(|| {
                        board
                            .inner_copper_layers
                            .get(index)
                            .cloned()
                            .unwrap_or_else(|| format!("inner:{index}"))
                    }))
                }
                CopperLayer::Top | CopperLayer::Bottom => None,
            },
            reason: Some(reason),
            actual_um: None,
            limit_um: None,
        });
    }
    let mut add = |code, net: Option<&str>, issue_items: Vec<String>| {
        let layer = issue_items
            .iter()
            .find_map(|id| {
                let track = board.tracks.get(id.strip_prefix("track/")?)?;
                match &track.layer {
                    crate::model::TrackLayer::Inner { layer } => Some(layer.clone()),
                    crate::model::TrackLayer::Outer { .. } => None,
                }
            })
            .or_else(|| {
                for (index, first_id) in issue_items.iter().enumerate() {
                    let Some(first) = items.iter().find(|item| item.id == *first_id) else {
                        continue;
                    };
                    for second_id in &issue_items[index + 1..] {
                        let Some(second) = items.iter().find(|item| item.id == *second_id) else {
                            continue;
                        };
                        for (layer, a) in &first.layer_copper {
                            let CopperLayer::Inner(inner) = layer else {
                                continue;
                            };
                            let Some(b) = second.layer_copper.get(layer) else {
                                continue;
                            };
                            if a.as_ref()
                                .zip(b.as_ref())
                                .is_some_and(|(a, b)| a.near(b, CLEARANCE))
                            {
                                return board
                                    .inner_copper_layers
                                    .get(*inner)
                                    .cloned()
                                    .or_else(|| Some(format!("inner:{}", inner + 1)));
                            }
                        }
                    }
                }
                None
            });
        issues.push(Issue {
            code,
            net: net.map(str::to_owned),
            items: issue_items,
            at_um: None,
            side: None,
            layer,
            reason: None,
            actual_um: None,
            limit_um: None,
        })
    };
    if board.outline.is_none() {
        add("missing_outline", None, vec![]);
    }
    for (name, hole) in &board.holes {
        let id = format!("hole/{name}");
        let extent = hole_extent(hole);
        if board
            .outline
            .is_some_and(|rect| !within_profile(&extent, rect, board.profile.as_ref()))
        {
            add("board_edge", None, vec![id.clone()]);
        }
        for (name, keepout) in &board.keepouts {
            if intersects_keepout(&extent, keepout) {
                add("keepout", None, vec![id.clone(), name.clone()]);
            }
        }
        if hole.diameter < MIN_DRILL {
            add("drill_rule", None, vec![id.clone()]);
        }
        for (other, previous) in board.holes.range::<String, _>(..name) {
            if extent.gap(&hole_extent(previous)) < CLEARANCE - 1e-7 {
                add(
                    "drill_clearance",
                    None,
                    vec![id.clone(), format!("hole/{other}")],
                );
            }
        }
        for item in items {
            if extent.near(&item.copper, CLEARANCE) && extent.gap(&item.copper) < CLEARANCE - 1e-7 {
                add(
                    "hole_copper_clearance",
                    item.net,
                    vec![id.clone(), item.id.clone()],
                );
            }
            if item
                .bore()
                .is_some_and(|bore| extent.gap(&bore) < CLEARANCE - 1e-7)
            {
                add("drill_clearance", None, vec![id.clone(), item.id.clone()]);
            }
        }
    }
    for (i, first) in items.iter().enumerate() {
        let copper = &first.copper;
        if board
            .outline
            .is_some_and(|rect| !within_profile(copper, rect, board.profile.as_ref()))
        {
            add("board_edge", first.net, vec![first.id.clone()]);
        }
        let keepout_class = item_keepout_class(first);
        for (name, keepout) in &board.keepouts {
            let blocked = match (keepout_class, keepout.layer_names()) {
                (KeepoutClass::Pad, Some(layers)) => {
                    keepout.restrictions().restricts(KeepoutClass::Pad)
                        && selected_keepout_layers(layers, &board.inner_copper_layers).any(
                            |layer| {
                                first
                                    .copper_on_layer(layer)
                                    .is_some_and(|land| intersects_keepout(land, keepout))
                            },
                        )
                }
                _ => intersects_keepout_on_layers(
                    copper,
                    keepout,
                    keepout_class,
                    &board.inner_copper_layers,
                ),
            };
            if blocked {
                add("keepout", first.net, vec![first.id.clone(), name.clone()]);
            }
        }
        let rules = first
            .net
            .and_then(|net| net_rules.get(net).copied())
            .unwrap_or(crate::rules::DEFAULT_CLASS);
        if first.id.starts_with("track/")
            && board
                .tracks
                .get(first.id.trim_start_matches("track/"))
                .is_some_and(|track| track.minimum_width() < rules.trace_width)
        {
            add("trace_width", first.net, vec![first.id.clone()]);
        }
        if first
            .slot
            .is_some_and(|slot| !crate::pad_geometry::slot_surrounded(slot, copper))
        {
            add("slot_annular_ring", first.net, vec![first.id.clone()]);
        }
        let bore = first.bore();
        if first.drill.is_some_and(|d| {
            d < MIN_DRILL
                || -copper.signed_distance(copper.a) * 2.0 - f64::from(d) < f64::from(2 * ANNULUS)
        }) {
            add("drill_rule", first.net, vec![first.id.clone()]);
        } else if first.id.starts_with("via/")
            && (copper.radius * 2.0 < f64::from(rules.via_land)
                || first.drill.is_some_and(|d| d < rules.via_drill))
        {
            add("via_size", first.net, vec![first.id.clone()]);
        }
        if let Some(via) = first
            .id
            .strip_prefix("via/")
            .and_then(|id| board.vias.get(id))
            && board
                .rule_regions
                .values()
                .any(|region| region.adjacent_vias_only)
        {
            let policy = crate::rules::adjacent_via_policy(board, via).expect("validated via span");
            if policy.steps > 1 {
                for region in policy.regions {
                    add(
                        "regional_via_span",
                        first.net,
                        vec![first.id.clone(), format!("rule_region/{region}")],
                    );
                }
            }
        }
        for second in &items[..i] {
            // Pads are collected before tracks. A track can join a plated land
            // on either face, but its copper should stop at the slot wall.
            if let Some(slot) = second.slot.filter(|_| first.id.starts_with("track/")) {
                let bore = slot.bore();
                if copper.near(&bore, 0.0) && copper.gap(&bore) < -1e-7 {
                    add(
                        "slot_track_overlap",
                        first.net,
                        vec![first.id.clone(), second.id.clone()],
                    );
                }
            }
            if let (Some(a), Some(b)) = (bore.as_ref(), second.bore())
                && a.layers_overlap(&b)
                && a.near(&b, CLEARANCE)
                && a.gap(&b) < CLEARANCE - 1e-7
            {
                add(
                    "drill_clearance",
                    None,
                    vec![first.id.clone(), second.id.clone()],
                );
            }
            let clearance = board.copper_clearance_resolved(first.net, second.net, &resolved_names);
            if (first.net_identity.is_none() || first.net_identity != second.net_identity)
                && let Some(gap) = copper_clearance_gap(board, first, second, clearance)
            {
                if let (Some(first_net), Some(second_net)) = (first.net, second.net)
                    && let Some((pair_id, spacing)) =
                        board.paired_spacing_resolved(first_net, second_net, &resolved_names)
                    && gap < f64::from(spacing) - 1e-7
                {
                    pair_spacing_issues.push(Issue {
                        code: "differential_pair_spacing",
                        net: None,
                        items: vec![
                            format!("pair/{pair_id}"),
                            first.id.clone(),
                            second.id.clone(),
                        ],
                        at_um: None,
                        side: None,
                        layer: None,
                        reason: None,
                        actual_um: Some(gap.round() as i64),
                        limit_um: Some(i64::from(spacing)),
                    });
                }
                if gap <= 1e-7 {
                    add("short", None, vec![first.id.clone(), second.id.clone()]);
                } else if gap < clearance - 1e-7 {
                    add("clearance", None, vec![first.id.clone(), second.id.clone()]);
                }
            }
        }
    }
    for (net, pads) in &board.resolved_nets() {
        let unavailable: Vec<_> = board.unavailable_pads(pads).cloned().collect();
        if !unavailable.is_empty() {
            add("missing_board_pad", Some(net), unavailable);
        }
        let groups = connectivity.pad_groups(items, pads);
        if groups.len() > 1 {
            add(
                "unconnected",
                Some(net),
                groups
                    .into_values()
                    .map(|group| items[group[0]].id.clone())
                    .collect(),
            );
        }
    }
    for net in &board.stale_routes {
        add("stale_route", Some(net), vec![]);
    }
    for reference in board.unplaced.keys() {
        add("unplaced_component", None, vec![reference.clone()]);
    }
    issues.extend(pair_spacing_issues);
    issues.extend(crate::apertures::via_mask_issues(board, items));
    issues.extend(crate::silk::issues(board, artwork));
    issues.extend(crate::placement::courtyards(board).issues);
    issues.extend(crate::pairs::drc_issues(board, items, &connectivity));
    let arc_ids: BTreeSet<_> = board
        .tracks
        .iter()
        .filter(|(_, track)| track.arc.is_some())
        .map(|(id, _)| format!("track/{id}"))
        .collect();
    let mut seen_arc_issues = BTreeSet::new();
    issues.retain(|issue| {
        if issue.code == "differential_pair_spacing" {
            return serde_json::to_string(issue)
                .is_ok_and(|serialized| seen_arc_issues.insert(serialized));
        }
        if issue.items.iter().any(|item| arc_ids.contains(item)) {
            serde_json::to_string(issue).is_ok_and(|serialized| seen_arc_issues.insert(serialized))
        } else {
            true
        }
    });
    issues
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearance_uses_oversized_land_only_on_its_inner_layer() {
        use crate::model::{Track, TrackLayer, edit};
        use crate::pad_geometry::{LayerLand, LayerLandOverride, validate_pad_layer_rings};
        let mut board = Board {
            inner_copper_layers: vec!["alarm".into(), "spare".into()],
            ..Default::default()
        };
        let placement = serde_json::from_str(
            r#"{"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[10,10],"rotation":0,"side":"top"}"#,
        ).unwrap();
        edit(&mut board, placement, crate::parts::get).unwrap();
        let pad = &board.components["J1"].pads["POS"];
        let [x, y] = pad.a;
        let mut track = Track {
            taper_end_width_um: None,
            a: [x - 2100, y - 600],
            b: [x - 2100, y + 600],
            arc: None,
            layer: TrackLayer::Inner {
                layer: "alarm".into(),
            },
            width: 100,
            net: "N".into(),
        };
        board.nets.insert("N".into(), Default::default());
        board.tracks.insert("T1".into(), track.clone());
        let collision = |board: &Board| {
            let items = items(board);
            check_snapshot(board, &[], &items, None)
                .into_iter()
                .find(|issue| {
                    issue.code == "clearance"
                        && issue.items.iter().any(|id| id == "J1.POS")
                        && issue.items.iter().any(|id| id == "track/T1")
                })
        };
        assert!(collision(&board).is_none());
        let pad = &board.components["J1"].pads["POS"];
        let overrides = BTreeMap::from([(
            "alarm".into(),
            LayerLandOverride::Replace {
                geometry: LayerLand {
                    diameter: 4000,
                    ..LayerLand::from(pad)
                },
            },
        )]);
        validate_pad_layer_rings(&board, pad, &overrides).unwrap();
        board
            .components
            .get_mut("J1")
            .unwrap()
            .pads
            .get_mut("POS")
            .unwrap()
            .layer_overrides = overrides;
        assert_eq!(collision(&board).unwrap().layer.as_deref(), Some("alarm"));
        track.layer = TrackLayer::Inner {
            layer: "spare".into(),
        };
        board.tracks.insert("T1".into(), track);
        assert!(collision(&board).is_none());
    }

    #[test]
    fn overlapping_pad_stacks_report_the_inner_layer_where_the_collision_occurs() {
        use crate::model::edit;
        use crate::pad_geometry::{LayerLand, LayerLandOverride, validate_pad_layer_rings};
        let mut board = Board {
            inner_copper_layers: vec!["alarm".into()],
            ..Default::default()
        };
        for (reference, x, net) in [("J1", 10.0, "A"), ("J2", 16.0, "B")] {
            let placement = serde_json::json!({"op":"place","id":reference,"part":"POWER-2",
                "library_revision":1,"at":[x,10.0],"rotation":0,"side":"top"});
            edit(
                &mut board,
                serde_json::from_value(placement).unwrap(),
                crate::parts::get,
            )
            .unwrap();
            board
                .nets
                .insert(net.into(), BTreeSet::from([format!("{reference}.POS")]));
            let pad = &board.components[reference].pads["POS"];
            let overrides = BTreeMap::from([(
                "alarm".into(),
                LayerLandOverride::Replace {
                    geometry: LayerLand {
                        diameter: 14_000,
                        ..LayerLand::from(pad)
                    },
                },
            )]);
            validate_pad_layer_rings(&board, pad, &overrides).unwrap();
            board
                .components
                .get_mut(reference)
                .unwrap()
                .pads
                .get_mut("POS")
                .unwrap()
                .layer_overrides = overrides;
        }
        let items = items(&board);
        let issue = check_snapshot(&board, &[], &items, None)
            .into_iter()
            .find(|issue| {
                (issue.code == "short" || issue.code == "clearance")
                    && issue.items.iter().any(|item| item == "J1.POS")
                    && issue.items.iter().any(|item| item == "J2.POS")
            })
            .unwrap();
        assert_eq!(issue.layer.as_deref(), Some("alarm"));
    }

    #[test]
    fn unassigned_copper_on_disjoint_layers_skips_clearance_check() {
        let board = Board::default();
        let items = [
            Item {
                id: "unassigned-pad".into(),
                net: None,
                net_identity: None,
                copper: Copper {
                    land: None,
                    a: [10_000, 10_000],
                    b: [10_000, 10_000],
                    radius: 500.0,
                    layers: LayerSet::Single(CopperLayer::Top),
                },
                drill: None,
                drill_offset: None,
                slot: None,
                layer_copper: BTreeMap::new(),
            },
            Item {
                id: "inner-track".into(),
                net: Some("SIGNAL"),
                net_identity: Some("SIGNAL".into()),
                copper: Copper {
                    land: None,
                    a: [10_000, 10_000],
                    b: [11_000, 10_000],
                    radius: 100.0,
                    layers: LayerSet::Single(CopperLayer::Inner(0)),
                },
                drill: None,
                drill_offset: None,
                slot: None,
                layer_copper: BTreeMap::new(),
            },
        ];
        let issues = check_snapshot(&board, &[], &items, None);
        assert!(
            !issues
                .iter()
                .any(|issue| { issue.code == "clearance" || issue.code == "short" })
        );
    }
}
