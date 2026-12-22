use crate::model::{LIMIT, Point, Rect, Result, point};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Target maximum chord sagitta for native arc tessellation, in micrometers.
pub const ARC_TOLERANCE_UM: f64 = 10.0;
/// Deterministic cap on chords emitted for one arc segment.
pub const MAX_ARC_CHORDS: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Segment {
    Line {
        start: Point,
        end: Point,
    },
    Arc {
        start: Point,
        mid: Point,
        end: Point,
    },
}

impl Segment {
    pub fn start(self) -> Point {
        match self {
            Self::Line { start, .. } | Self::Arc { start, .. } => start,
        }
    }

    pub fn end(self) -> Point {
        match self {
            Self::Line { end, .. } | Self::Arc { end, .. } => end,
        }
    }
}

/// Apply input for one outer contour segment, in millimeters.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum SegmentInput {
    Line {
        start: [f64; 2],
        end: [f64; 2],
    },
    Arc {
        start: [f64; 2],
        mid: [f64; 2],
        end: [f64; 2],
    },
}

impl SegmentInput {
    pub(crate) fn resolve(self) -> Result<Segment> {
        Ok(match self {
            Self::Line { start, end } => Segment::Line {
                start: point(start)?,
                end: point(end)?,
            },
            Self::Arc { start, mid, end } => Segment::Arc {
                start: point(start)?,
                mid: point(mid)?,
                end: point(end)?,
            },
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Profile {
    #[serde(default = "default_outer_contour_id")]
    pub outer_id: String,
    #[serde(default)]
    pub cutout_ids: Vec<String>,
    pub outer: Vec<Point>,
    pub cutouts: Vec<Vec<Point>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outer_segments: Option<Vec<Segment>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cutout_segments: BTreeMap<usize, Vec<Segment>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CutoutManufacturingRole {
    pub identity: String,
    pub role: &'static str,
    pub conventional_drill: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ProfileAreaCentroid {
    pub area_um2: f64,
    pub centroid_um: [f64; 2],
    pub tolerance_um: f64,
}

fn default_outer_contour_id() -> String {
    "outer".into()
}

impl Profile {
    /// Compute area and centroid from the profile's deterministic arc
    /// tessellation, subtracting interior contours. Area error follows the
    /// published chord tolerance used by the saved profile geometry.
    pub fn area_centroid(&self) -> Result<ProfileAreaCentroid> {
        let moments = |points: &[Point]| -> Result<(f64, [f64; 2])> {
            if points.len() < 3 {
                return Err("profile contour needs at least three points".into());
            }
            let mut twice_area = 0.0;
            let mut cx = 0.0;
            let mut cy = 0.0;
            for index in 0..points.len() {
                let a = points[index];
                let b = points[(index + 1) % points.len()];
                let cross = f64::from(a[0]) * f64::from(b[1]) - f64::from(b[0]) * f64::from(a[1]);
                twice_area += cross;
                cx += (f64::from(a[0]) + f64::from(b[0])) * cross;
                cy += (f64::from(a[1]) + f64::from(b[1])) * cross;
            }
            if twice_area.abs() < 1.0 {
                return Err("profile contour has zero area".into());
            }
            Ok((
                twice_area.abs() / 2.0,
                [cx / (3.0 * twice_area), cy / (3.0 * twice_area)],
            ))
        };
        let (outer_area, outer_centroid) = moments(&self.outer)?;
        let mut area = outer_area;
        let mut weighted = [
            outer_centroid[0] * outer_area,
            outer_centroid[1] * outer_area,
        ];
        for cutout in &self.cutouts {
            let (cutout_area, centroid) = moments(cutout)?;
            area -= cutout_area;
            weighted[0] -= centroid[0] * cutout_area;
            weighted[1] -= centroid[1] * cutout_area;
        }
        if area <= 0.0 {
            return Err("profile interior area must be positive".into());
        }
        Ok(ProfileAreaCentroid {
            area_um2: area,
            centroid_um: [weighted[0] / area, weighted[1] / area],
            tolerance_um: ARC_TOLERANCE_UM,
        })
    }

    pub fn cutout_manufacturing_roles(&self) -> Vec<CutoutManufacturingRole> {
        self.cutouts
            .iter()
            .enumerate()
            .map(|(index, _)| CutoutManufacturingRole {
                identity: self
                    .cutout_ids
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| format!("cutout-{}", index + 1)),
                role: "routed_profile_contour",
                conventional_drill: false,
            })
            .collect()
    }

    pub fn set_contour_ids(&mut self, outer_id: String, cutout_ids: Vec<String>) -> Result<()> {
        let mut ids = std::collections::BTreeSet::new();
        if outer_id.trim().is_empty()
            || !ids.insert(outer_id.clone())
            || cutout_ids.len() != self.cutouts.len()
            || cutout_ids
                .iter()
                .any(|id| id.trim().is_empty() || !ids.insert(id.clone()))
        {
            return Err(
                "contour identities must be nonempty, unique, and match the cutout count".into(),
            );
        }
        self.outer_id = outer_id;
        self.cutout_ids = cutout_ids;
        Ok(())
    }

    /// Construct a rectangular contour with four explicit native-radius arcs.
    pub fn rounded_rectangle(bounds: Rect, radius_um: i32) -> Result<Self> {
        let width = i64::from(bounds.max[0]) - i64::from(bounds.min[0]);
        let height = i64::from(bounds.max[1]) - i64::from(bounds.min[1]);
        if radius_um <= 0 || i64::from(radius_um) * 2 >= width.min(height) {
            return Err("rounded corner radius must be positive and fit adjacent edges".into());
        }
        let r = radius_um;
        let [x0, y0] = bounds.min;
        let [x1, y1] = bounds.max;
        let diagonal = (f64::from(r) / std::f64::consts::SQRT_2).round() as i32;
        let segments = vec![
            Segment::Line {
                start: [x0 + r, y0],
                end: [x1 - r, y0],
            },
            Segment::Arc {
                start: [x1 - r, y0],
                mid: [x1 - r + diagonal, y0 + r - diagonal],
                end: [x1, y0 + r],
            },
            Segment::Line {
                start: [x1, y0 + r],
                end: [x1, y1 - r],
            },
            Segment::Arc {
                start: [x1, y1 - r],
                mid: [x1 - r + diagonal, y1 - r + diagonal],
                end: [x1 - r, y1],
            },
            Segment::Line {
                start: [x1 - r, y1],
                end: [x0 + r, y1],
            },
            Segment::Arc {
                start: [x0 + r, y1],
                mid: [x0 + r - diagonal, y1 - r + diagonal],
                end: [x0, y1 - r],
            },
            Segment::Line {
                start: [x0, y1 - r],
                end: [x0, y0 + r],
            },
            Segment::Arc {
                start: [x0, y0 + r],
                mid: [x0 + r - diagonal, y0 + r - diagonal],
                end: [x0 + r, y0],
            },
        ];
        Self::from_segments(segments, Vec::new())
    }

    pub(crate) fn check_saved(&self, bounds: Option<Rect>) -> Result<()> {
        let close = |points: &[Point]| points.iter().chain(points.first()).copied().collect();
        let outside = |coord: i32| !(-LIMIT..=LIMIT).contains(&coord);
        if self.outer.iter().flatten().copied().any(outside)
            || self
                .cutouts
                .iter()
                .flatten()
                .flatten()
                .copied()
                .any(outside)
            || self
                .outer_segments
                .iter()
                .flatten()
                .any(|segment| match segment {
                    Segment::Line { start, end } => {
                        start.iter().copied().any(outside) || end.iter().copied().any(outside)
                    }
                    Segment::Arc { start, mid, end } => {
                        start.iter().copied().any(outside)
                            || mid.iter().copied().any(outside)
                            || end.iter().copied().any(outside)
                    }
                })
        {
            return Err("saved profile coordinate outside native range".into());
        }
        let rebuilt = Self::new(
            close(&self.outer),
            self.cutouts.iter().map(|p| close(p)).collect(),
        )?;
        if let Some(segments) = &self.outer_segments {
            let derived = tessellate(segments)?;
            let derived = validate(close(&derived))?;
            if derived != self.outer {
                return Err("saved profile segments do not match its outer contour".into());
            }
        }
        for (&index, segments) in &self.cutout_segments {
            let derived = tessellate(segments)?;
            let derived = validate(close(&derived))?;
            if self.cutouts.get(index) != Some(&derived) {
                return Err("saved cutout segments do not match the cutout contour".into());
            }
        }
        if bounds != Some(rebuilt.bounds()) {
            return Err("saved profile does not match its outline bounds".into());
        }
        if !self.cutout_ids.is_empty() && self.cutout_ids.len() != self.cutouts.len() {
            return Err("saved contour identities do not match the cutout count".into());
        }
        Ok(())
    }

    pub(crate) fn from_mm(outer: Vec<[f64; 2]>, cutouts: Vec<Vec<[f64; 2]>>) -> Result<Self> {
        let convert = |contour: Vec<_>| contour.into_iter().map(point).collect::<Result<Vec<_>>>();
        Self::new(
            convert(outer)?,
            cutouts.into_iter().map(convert).collect::<Result<_>>()?,
        )
    }

    pub(crate) fn from_mm_segments(
        segments: Vec<SegmentInput>,
        cutouts: Vec<Vec<[f64; 2]>>,
    ) -> Result<Self> {
        let segments = segments
            .into_iter()
            .map(SegmentInput::resolve)
            .collect::<Result<Vec<_>>>()?;
        let cutouts = cutouts
            .into_iter()
            .map(|contour| contour.into_iter().map(point).collect::<Result<Vec<_>>>())
            .collect::<Result<Vec<_>>>()?;
        Self::from_segments(segments, cutouts)
    }

    pub(crate) fn from_segments(segments: Vec<Segment>, cutouts: Vec<Vec<Point>>) -> Result<Self> {
        let derived = tessellate(&segments)?;
        let mut closed = derived;
        closed.push(closed[0]);
        let mut profile = Self::new(closed, cutouts)?;
        profile.outer_segments = Some(segments);
        Ok(profile)
    }

    pub(crate) fn new(outer: Vec<Point>, cutouts: Vec<Vec<Point>>) -> Result<Self> {
        let outer = validate(outer)?;
        let mut cutouts = cutouts
            .into_iter()
            .map(validate)
            .collect::<Result<Vec<_>>>()?;
        for (i, cutout) in cutouts.iter().enumerate() {
            if !contains(&outer, cutout[0]) || touches(&outer, cutout) {
                return Err(
                    "cutout must be strictly inside the outer contour without touching it".into(),
                );
            }
            for other in &cutouts[..i] {
                if touches(other, cutout)
                    || contains(other, cutout[0])
                    || contains(cutout, other[0])
                {
                    return Err("cutouts must not touch or overlap".into());
                }
            }
        }
        cutouts.sort_unstable();
        Ok(Self {
            outer_id: default_outer_contour_id(),
            cutout_ids: (0..cutouts.len())
                .map(|index| format!("cutout-{}", index + 1))
                .collect(),
            outer,
            cutouts,
            outer_segments: None,
            cutout_segments: BTreeMap::new(),
        })
    }

    pub(crate) fn with_curved_cutouts(self, curved: Vec<Vec<Segment>>) -> Result<Self> {
        if curved.is_empty() {
            return Ok(self);
        }
        let close = |mut contour: Vec<Point>| {
            contour.push(contour[0]);
            contour
        };
        let mut exact: BTreeMap<_, _> = self
            .cutout_segments
            .into_iter()
            .map(|(index, segments)| (self.cutouts[index].clone(), segments))
            .collect();
        let mut cutouts: Vec<_> = self.cutouts.into_iter().map(close).collect();
        for segments in curved {
            let derived = close(tessellate(&segments)?);
            exact.insert(validate(derived.clone())?, segments);
            cutouts.push(derived);
        }

        let mut profile = Self::new(close(self.outer), cutouts)?;
        profile.outer_segments = self.outer_segments;
        for (index, cutout) in profile.cutouts.iter().enumerate() {
            if let Some(segments) = exact.remove(cutout) {
                profile.cutout_segments.insert(index, segments);
            }
        }
        Ok(profile)
    }

    pub(crate) fn with_rounded_cutout(
        self,
        center: [f64; 2],
        width: f64,
        length: Option<f64>,
        rotation: f64,
    ) -> Result<Self> {
        let center = point(center)?;
        let angle = crate::pad_geometry::angle(rotation)?;
        let width = crate::model::size(width)?;
        let length = length.map(crate::model::size).transpose()?.unwrap_or(width);
        if length < width {
            return Err("rounded cutout length must be at least its width".into());
        }
        let radius = f64::from(width) / 2.0;
        let half_run = f64::from(length - width) / 2.0;
        let at = |local| -> Result<Point> {
            let rotated = crate::pad_geometry::rotated(local, angle);
            point(std::array::from_fn(|i| {
                (rotated[i] + f64::from(center[i])) / 1000.0
            }))
            .map_err(|error| format!("rounded cutout control point: {error}").into())
        };
        let segments = if length == width {
            // A circle has no preferred orientation. Cardinal control points
            // keep its representation independent of the rotation.
            let circle_point = |delta: [f64; 2]| {
                point(std::array::from_fn(|i| {
                    (delta[i] + f64::from(center[i])) / 1000.0
                }))
            };
            let left = circle_point([-radius, 0.0])?;
            let right = circle_point([radius, 0.0])?;
            vec![
                Segment::Arc {
                    start: left,
                    mid: circle_point([0.0, -radius])?,
                    end: right,
                },
                Segment::Arc {
                    start: right,
                    mid: circle_point([0.0, radius])?,
                    end: left,
                },
            ]
        } else {
            let upper_left = at([-half_run, -radius])?;
            let upper_right = at([half_run, -radius])?;
            let lower_left = at([-half_run, radius])?;
            let lower_right = at([half_run, radius])?;
            vec![
                Segment::Line {
                    start: upper_left,
                    end: upper_right,
                },
                Segment::Arc {
                    start: upper_right,
                    mid: at([half_run + radius, 0.0])?,
                    end: lower_right,
                },
                Segment::Line {
                    start: lower_right,
                    end: lower_left,
                },
                Segment::Arc {
                    start: lower_left,
                    mid: at([-half_run - radius, 0.0])?,
                    end: upper_left,
                },
            ]
        };
        self.with_curved_cutouts(vec![segments])
    }

    pub fn contours(&self) -> impl Iterator<Item = &[Point]> {
        std::iter::once(self.outer.as_slice()).chain(self.cutouts.iter().map(Vec::as_slice))
    }

    /// Exact outer segments in input order, or legacy polygon edges for linear profiles.
    pub fn segments(&self) -> Vec<Segment> {
        self.outer_segments.clone().unwrap_or_else(|| {
            edges(&self.outer)
                .map(|(start, end)| Segment::Line { start, end })
                .collect()
        })
    }

    pub(crate) fn segment_contours(&self) -> impl Iterator<Item = Vec<Segment>> + '_ {
        std::iter::once(self.segments()).chain(self.cutouts.iter().enumerate().map(
            |(i, cutout)| {
                self.cutout_segments.get(&i).cloned().unwrap_or_else(|| {
                    edges(cutout)
                        .map(|(start, end)| Segment::Line { start, end })
                        .collect()
                })
            },
        ))
    }

    pub fn has_arcs(&self) -> bool {
        self.arc_count() > 0
    }

    pub(crate) fn with_tessellation_margin(&self, clearance: f64) -> f64 {
        if self.has_arcs() {
            clearance + ARC_TOLERANCE_UM + 1.0
        } else {
            clearance
        }
    }

    pub fn arc_count(&self) -> usize {
        self.outer_segments
            .iter()
            .chain(self.cutout_segments.values())
            .flatten()
            .filter(|segment| matches!(segment, Segment::Arc { .. }))
            .count()
    }

    pub fn bounds(&self) -> Rect {
        self.outer.iter().fold(
            Rect {
                min: self.outer[0],
                max: self.outer[0],
            },
            |mut rect, p| {
                for (i, &coord) in p.iter().enumerate() {
                    rect.min[i] = rect.min[i].min(coord);
                    rect.max[i] = rect.max[i].max(coord);
                }
                rect
            },
        )
    }

    pub(crate) fn rectangle(&self) -> bool {
        let rect = self.bounds();
        self.cutouts.is_empty()
            && self.outer_segments.is_none()
            && edges(&self.outer).all(|(a, b)| {
                (0..2).any(|i| a[i] == b[i] && (a[i] == rect.min[i] || a[i] == rect.max[i]))
            })
    }

    pub(crate) fn contains(&self, p: Point) -> bool {
        contains(&self.outer, p) && !self.cutouts.iter().any(|hole| contains(hole, p))
    }
}

/// Deterministic tessellation of an exact closed outer segment loop.
pub fn tessellate(segments: &[Segment]) -> Result<Vec<Point>> {
    tessellate_with_tolerance(segments, ARC_TOLERANCE_UM)
}

pub fn tessellate_with_tolerance(segments: &[Segment], tolerance_um: f64) -> Result<Vec<Point>> {
    if !tolerance_um.is_finite() || tolerance_um <= 0.0 || tolerance_um > f64::from(LIMIT) {
        return Err("profile tessellation tolerance must be finite and within native range".into());
    }
    if segments.is_empty() {
        return Err("profile outer segments must not be empty".into());
    }
    if segments[0].start() != segments[segments.len() - 1].end() {
        return Err("profile outer segments must form a closed contour".into());
    }
    let mut polygon = Vec::new();
    for (index, &segment) in segments.iter().enumerate() {
        let next = segments[(index + 1) % segments.len()];
        if segment.end() != next.start() {
            return Err("profile outer segments must connect end to start".into());
        }
        let points = match segment {
            Segment::Line { start, end } => {
                if start == end {
                    return Err("profile line segment has zero length".into());
                }
                if !(-LIMIT..=LIMIT).contains(&start[0])
                    || !(-LIMIT..=LIMIT).contains(&start[1])
                    || !(-LIMIT..=LIMIT).contains(&end[0])
                    || !(-LIMIT..=LIMIT).contains(&end[1])
                {
                    return Err("profile coordinate outside native range".into());
                }
                vec![start, end]
            }
            Segment::Arc { start, mid, end } => {
                arc_points_with_tolerance(start, mid, end, tolerance_um)?
            }
        };
        for point in points {
            if polygon.last() != Some(&point) {
                polygon.push(point);
            }
        }
    }
    if polygon.len() > 1 && polygon.last() == polygon.first() {
        polygon.pop();
    }
    if polygon.len() < 3 {
        return Err("profile outer segments must enclose an area".into());
    }
    Ok(polygon)
}

pub fn validate_tangent_join(
    first_id: &str,
    first: Segment,
    second_id: &str,
    second: Segment,
) -> Result<()> {
    if first.end() != second.start() {
        return Err(
            format!("outline edges {first_id} and {second_id} have a discontinuous join").into(),
        );
    }
    let tangent = |segment: Segment, at_end: bool| -> Result<[f64; 2]> {
        let (point, direction) = match segment {
            Segment::Line { start, end } => {
                return Ok([f64::from(end[0] - start[0]), f64::from(end[1] - start[1])]);
            }
            Segment::Arc { start, mid, end } => {
                let arc = circular_arc(start, mid, end)?;
                let point = if at_end { end } else { start };
                (
                    [
                        f64::from(point[0]) - arc.center()[0],
                        f64::from(point[1]) - arc.center()[1],
                    ],
                    arc.sweep.signum(),
                )
            }
        };
        Ok([-point[1] * direction, point[0] * direction])
    };
    let a = tangent(first, true)?;
    let b = tangent(second, false)?;
    let cross = a[0] * b[1] - a[1] * b[0];
    let dot = a[0] * b[0] + a[1] * b[1];
    if cross.abs() > 1e-6 * a[0].hypot(a[1]) * b[0].hypot(b[1]) || dot <= 0.0 {
        return Err(
            format!("outline edges {first_id} and {second_id} do not meet tangentially").into(),
        );
    }
    Ok(())
}

pub fn arc_bounds_violation(segment: Segment, bounds: Rect) -> Result<Option<Point>> {
    let Segment::Arc { start, mid, end } = segment else {
        return Err("curve-bound validation requires an arc segment".into());
    };
    let arc = circular_arc(start, mid, end)?;
    let mut candidates = vec![start, end];
    for angle in [
        0.0,
        std::f64::consts::FRAC_PI_2,
        std::f64::consts::PI,
        3.0 * std::f64::consts::FRAC_PI_2,
    ] {
        let traveled = if arc.sweep > 0.0 {
            (angle - arc.start_angle).rem_euclid(std::f64::consts::TAU)
        } else {
            (arc.start_angle - angle).rem_euclid(std::f64::consts::TAU)
        };
        if traveled <= arc.sweep.abs() + 1e-10 {
            let point = arc.sample(traveled / arc.sweep.abs());
            candidates.push([point[0].round() as i32, point[1].round() as i32]);
        }
    }
    let distance = |point: Point| {
        let dx = (i64::from(bounds.min[0]) - i64::from(point[0])).max(0)
            + (i64::from(point[0]) - i64::from(bounds.max[0])).max(0);
        let dy = (i64::from(bounds.min[1]) - i64::from(point[1])).max(0)
            + (i64::from(point[1]) - i64::from(bounds.max[1])).max(0);
        (dx as f64).hypot(dy as f64)
    };
    Ok(candidates
        .into_iter()
        .filter(|point| distance(*point) > 0.0)
        .max_by(|a, b| distance(*a).total_cmp(&distance(*b))))
}

pub fn distance_to_segment_um(point: Point, segment: Segment) -> Result<f64> {
    let p = [f64::from(point[0]), f64::from(point[1])];
    let closest = match segment {
        Segment::Line { start, end } => {
            let a = [f64::from(start[0]), f64::from(start[1])];
            let b = [f64::from(end[0]), f64::from(end[1])];
            let delta = [b[0] - a[0], b[1] - a[1]];
            let length2 = delta[0] * delta[0] + delta[1] * delta[1];
            if length2 == 0.0 {
                return Err("profile line must have nonzero length".into());
            }
            let t =
                (((p[0] - a[0]) * delta[0] + (p[1] - a[1]) * delta[1]) / length2).clamp(0.0, 1.0);
            [a[0] + t * delta[0], a[1] + t * delta[1]]
        }
        Segment::Arc { start, mid, end } => {
            let arc = circular_arc(start, mid, end)?;
            let (projected, _) = arc.project(p)?;
            projected
        }
    };
    Ok((p[0] - closest[0]).hypot(p[1] - closest[1]))
}

pub fn routed_contour_toolability(
    segments: &[Segment],
    tool_diameter_um: i32,
) -> Result<Vec<usize>> {
    if tool_diameter_um <= 0 {
        return Err("routed contour tool diameter must be positive".into());
    }
    tessellate(segments)?;
    let radius = f64::from(tool_diameter_um) / 2.0;
    segments
        .iter()
        .enumerate()
        .filter_map(|(index, segment)| match *segment {
            Segment::Arc { start, mid, end } => match circular_arc(start, mid, end) {
                Ok(arc) if arc.radius + 1e-9 < radius => Some(Ok(index)),
                Ok(_) => None,
                Err(error) => Some(Err(error)),
            },
            Segment::Line { .. } => None,
        })
        .collect()
}

pub(crate) struct CircularArc {
    center: [f64; 2],
    pub radius: f64,
    start_angle: f64,
    mid_angle: f64,
    pub sweep: f64,
}

impl CircularArc {
    pub(crate) fn center(&self) -> [f64; 2] {
        self.center
    }

    pub(crate) fn sample(&self, fraction: f64) -> [f64; 2] {
        let angle = self.start_angle + self.sweep * fraction;
        let (sin, cos) = angle.sin_cos();
        [
            self.center[0] + self.radius * cos,
            self.center[1] + self.radius * sin,
        ]
    }

    pub(crate) fn project(&self, at: [f64; 2]) -> Result<([f64; 2], f64)> {
        let [x, y] = std::array::from_fn(|i| at[i] - self.center[i]);
        if x.hypot(y) < 1e-9 {
            return Err("arc projection is undefined at the center".into());
        }
        use std::f64::consts::TAU;
        let mut delta = ((y.atan2(x) - self.start_angle) * self.sweep.signum()).rem_euclid(TAU);
        if TAU - delta < 1e-9 {
            delta = 0.0;
        }
        if delta > self.sweep.abs() + 1e-9 {
            return Err("selection projects outside the track arc sweep".into());
        }
        let fraction = (delta / self.sweep.abs()).clamp(0.0, 1.0);
        Ok((self.sample(fraction), fraction))
    }

    pub(crate) fn contains_interior_point(&self, point: Point) -> bool {
        let dx = f64::from(point[0]) - self.center[0];
        let dy = f64::from(point[1]) - self.center[1];
        if (dx.hypot(dy) - self.radius).abs() > 1e-6 {
            return false;
        }
        let angle = dy.atan2(dx);
        let distance = if self.sweep > 0.0 {
            (angle - self.start_angle).rem_euclid(std::f64::consts::TAU)
        } else {
            (self.start_angle - angle).rem_euclid(std::f64::consts::TAU)
        };
        distance > 1e-9 && distance < self.sweep.abs() - 1e-9
    }
}

pub(crate) fn circular_arc(start: Point, mid: Point, end: Point) -> Result<CircularArc> {
    for point in [start, mid, end] {
        if !(-LIMIT..=LIMIT).contains(&point[0]) || !(-LIMIT..=LIMIT).contains(&point[1]) {
            return Err("profile coordinate outside native range".into());
        }
    }
    let mx = f64::from(mid[0] - start[0]);
    let my = f64::from(mid[1] - start[1]);
    let ex = f64::from(end[0] - start[0]);
    let ey = f64::from(end[1] - start[1]);
    let cross = mx * ey - my * ex;
    if cross == 0.0 {
        return Err("profile arc requires three distinct non-collinear points".into());
    }
    let m2 = mx * mx + my * my;
    let e2 = ex * ex + ey * ey;
    let cx_offset = (m2 * ey - my * e2) / (2.0 * cross);
    let cy_offset = (mx * e2 - m2 * ex) / (2.0 * cross);
    let radius = cx_offset.hypot(cy_offset);
    if !cx_offset.is_finite()
        || !cy_offset.is_finite()
        || !radius.is_finite()
        || radius <= 0.0
        || radius > 1.0e9
    {
        return Err("profile arc does not define a supported circle".into());
    }
    let center = [
        f64::from(start[0]) + cx_offset,
        f64::from(start[1]) + cy_offset,
    ];
    let angle =
        |point: Point| (f64::from(point[1]) - center[1]).atan2(f64::from(point[0]) - center[0]);
    let start_angle = angle(start);
    let mid_delta = (angle(mid) - start_angle).rem_euclid(std::f64::consts::TAU);
    let end_delta = (angle(end) - start_angle).rem_euclid(std::f64::consts::TAU);
    let sweep = if mid_delta > 0.0 && mid_delta < end_delta {
        end_delta
    } else {
        end_delta - std::f64::consts::TAU
    };
    Ok(CircularArc {
        center,
        radius,
        start_angle,
        mid_angle: angle(mid),
        sweep,
    })
}

pub(crate) fn arc_points(start: Point, mid: Point, end: Point) -> Result<Vec<Point>> {
    arc_points_with_tolerance(start, mid, end, ARC_TOLERANCE_UM)
}

fn arc_points_with_tolerance(
    start: Point,
    mid: Point,
    end: Point,
    tolerance_um: f64,
) -> Result<Vec<Point>> {
    let CircularArc {
        center,
        radius,
        start_angle,
        mid_angle,
        sweep,
    } = circular_arc(start, mid, end)?;
    let direction = sweep.signum();
    let distance =
        |theta: f64| ((theta - start_angle) * direction).rem_euclid(std::f64::consts::TAU);
    let mut joints = vec![
        (0.0, Some(start)),
        (distance(mid_angle), Some(mid)),
        (sweep.abs(), Some(end)),
    ];
    // Include extrema so even a short arc has accurate grid bounds.
    for quadrant in 0..4 {
        let delta = distance(f64::from(quadrant) * std::f64::consts::FRAC_PI_2);
        if delta > 1e-10
            && delta < sweep.abs() - 1e-10
            && joints
                .iter()
                .all(|&(existing, _)| (existing - delta).abs() > 1e-10)
        {
            joints.push((delta, None));
        }
    }
    joints.sort_by(|left, right| left.0.total_cmp(&right.0));
    let max_step = if radius <= tolerance_um {
        std::f64::consts::PI
    } else {
        2.0 * (1.0 - tolerance_um / radius).acos()
    };
    let mut points = vec![start];
    let mut total_chords = 0;
    for pair in joints.windows(2) {
        let (from, (to, end_point)) = (pair[0].0, pair[1]);
        let chords = (((to - from) / max_step).ceil() as usize).max(1);
        total_chords += chords;
        if total_chords > MAX_ARC_CHORDS {
            return Err("profile arc exceeds supported tessellation size".into());
        }
        for index in 1..=chords {
            let theta =
                start_angle + direction * (from + (to - from) * index as f64 / chords as f64);
            let x = center[0] + radius * theta.cos();
            let y = center[1] + radius * theta.sin();
            if x.abs() > f64::from(LIMIT) + 1e-7 || y.abs() > f64::from(LIMIT) + 1e-7 {
                return Err("profile arc leaves native coordinate range".into());
            }
            let point = (index == chords)
                .then_some(end_point)
                .flatten()
                .unwrap_or([x.round() as i32, y.round() as i32]);
            if points.last() != Some(&point) {
                points.push(point);
            }
        }
    }
    Ok(points)
}

pub(crate) fn tessellate_arc(start: Point, mid: Point, end: Point) -> Result<Vec<Point>> {
    arc_points(start, mid, end)
}

/// Contours include their closing vertex when supplied by callers.
pub(crate) fn validate(mut contour: Vec<Point>) -> Result<Vec<Point>> {
    if contour.len() < 4 || contour.first() != contour.last() {
        return Err("profile contour must be closed with at least three vertices".into());
    }
    contour.pop();
    let n = contour.len();
    let segments: Vec<_> = edges(&contour).collect();
    for (i, &(a, b)) in segments.iter().enumerate() {
        let c = contour[(i + 2) % n];
        if a == b || (cross(a, b, c) == 0 && (on_box(a, b, c) || on_box(b, c, a))) {
            return Err("profile contour has a zero-length or overlapping edge".into());
        }
        for (j, &(c, d)) in segments[..i].iter().enumerate() {
            if j + 1 != i && !(j == 0 && i + 1 == n) && intersects(a, b, c, d) {
                return Err("self-intersecting profile contour".into());
            }
        }
    }
    let area = area2(&contour);
    if area == 0 {
        return Err("profile contour has zero area".into());
    }
    if area < 0 {
        contour.reverse();
    }
    let mut corners = Vec::with_capacity(n);
    for (i, &p) in contour.iter().enumerate() {
        if cross(contour[(i + n - 1) % n], p, contour[(i + 1) % n]) != 0 {
            corners.push(p);
        }
    }
    let mut contour = corners;
    let first = (0..contour.len()).min_by_key(|&i| contour[i]).unwrap();
    contour.rotate_left(first);
    Ok(contour)
}

pub(crate) fn edges(points: &[Point]) -> impl Iterator<Item = (Point, Point)> {
    points
        .iter()
        .copied()
        .zip(points.iter().copied().cycle().skip(1))
}

pub(crate) fn area2(points: &[Point]) -> i64 {
    edges(points).map(|(a, b)| cross([0, 0], a, b)).sum()
}

pub(crate) fn cross(a: Point, b: Point, c: Point) -> i64 {
    (i64::from(b[0]) - i64::from(a[0])) * (i64::from(c[1]) - i64::from(a[1]))
        - (i64::from(b[1]) - i64::from(a[1])) * (i64::from(c[0]) - i64::from(a[0]))
}

fn on_box(a: Point, b: Point, p: Point) -> bool {
    (0..2).all(|i| (a[i].min(b[i])..=a[i].max(b[i])).contains(&p[i]))
}

pub(crate) fn intersects(a: Point, b: Point, c: Point, d: Point) -> bool {
    (0..2).all(|i| a[i].min(b[i]) <= c[i].max(d[i]) && c[i].min(d[i]) <= a[i].max(b[i]))
        && cross(a, b, c).signum() * cross(a, b, d).signum() <= 0
        && cross(c, d, a).signum() * cross(c, d, b).signum() <= 0
}

fn touches(first: &[Point], second: &[Point]) -> bool {
    edges(first).any(|(a, b)| edges(second).any(|(c, d)| intersects(a, b, c, d)))
}

pub(crate) fn contains(contour: &[Point], point: Point) -> bool {
    edges(contour).fold(false, |inside, (a, b)| {
        if (a[1] > point[1]) != (b[1] > point[1]) {
            inside ^ (cross(a, b, point).signum() == i64::from(b[1] - a[1]).signum())
        } else {
            inside
        }
    })
}
