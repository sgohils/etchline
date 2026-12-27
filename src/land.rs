use crate::model::{LIMIT, Point, Result, size, um};
use crate::pad_geometry::{angle, rotated};
use serde::{Deserialize, Serialize};

type Position = [f64; 2];
const MAX_POLYGON_VERTICES: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Land {
    pub size: Point,
    pub corner_radius: i32,
    pub rotation_mdeg: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trapezoid_delta: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub polygon: Option<Vec<Point>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LandInput {
    #[serde(default)]
    pub size: Option<[f64; 2]>,
    #[serde(default)]
    pub corner_radius: f64,
    #[serde(default)]
    pub rotation: f64,
    #[serde(default)]
    pub trapezoid_delta: Option<[f64; 2]>,
    #[serde(default)]
    pub polygon: Option<Vec<[f64; 2]>>,
}

impl LandInput {
    pub(crate) fn resolve(self) -> Result<Land> {
        let polygon = self
            .polygon
            .map(|contour| -> Result<Vec<Point>> {
                if contour.len() > MAX_POLYGON_VERTICES {
                    return Err("polygon pad contour exceeds 512 vertices".into());
                }
                let mut points = contour
                    .into_iter()
                    .map(|[x, y]| -> Result<Point> { Ok([um(x)?, um(y)?]) })
                    .collect::<Result<Vec<_>>>()?;
                if let Some(first) = points
                    .first()
                    .copied()
                    .filter(|_| points.last() != points.first())
                {
                    points.push(first);
                }
                let normalized = crate::profile::validate(points)?;
                if normalized
                    .iter()
                    .flatten()
                    .any(|coordinate| coordinate.abs() > LIMIT)
                {
                    return Err("polygon pad contour exceeds native local coordinate range".into());
                }
                Ok(normalized)
            })
            .transpose()?;
        let dimensions = match (&polygon, self.size) {
            (Some(_), Some(_)) => {
                return Err("polygon pad shape cannot also specify rectangular size".into());
            }
            (Some(contour), None) => {
                let min: Point =
                    std::array::from_fn(|i| contour.iter().map(|p| p[i]).min().unwrap());
                let max: Point =
                    std::array::from_fn(|i| contour.iter().map(|p| p[i]).max().unwrap());
                [max[0] - min[0], max[1] - min[1]]
            }
            (None, Some(dimensions)) => [size(dimensions[0])?, size(dimensions[1])?],
            (None, None) => return Err("pad shape requires size or polygon".into()),
        };
        let land = Land {
            size: dimensions,
            corner_radius: um(self.corner_radius)?,
            rotation_mdeg: angle(self.rotation)?,
            trapezoid_delta: self
                .trapezoid_delta
                .map(|[x, y]| -> Result<Point> { Ok([um(x)?, um(y)?]) })
                .transpose()?,
            polygon,
        };
        land.validate()?;
        Ok(land)
    }
}

impl Land {
    pub(crate) fn mirror_x(&mut self) {
        if let Some(delta) = &mut self.trapezoid_delta {
            delta[0] = -delta[0];
        }
        if let Some(polygon) = &mut self.polygon {
            polygon.iter_mut().for_each(|point| point[0] = -point[0]);
            if let Ok(normalized) = crate::profile::validate(
                polygon
                    .iter()
                    .copied()
                    .chain(polygon.first().copied())
                    .collect(),
            ) {
                *polygon = normalized;
            }
        }
    }

    pub(crate) fn validate(&self) -> Result<()> {
        if !self.size.into_iter().all(|v| (1..=LIMIT).contains(&v))
            || !(0..=self.width() / 2).contains(&self.corner_radius)
            || !(0..360_000).contains(&self.rotation_mdeg)
        {
            return Err("pad land needs positive dimensions, a valid corner radius, and a rotation below 360 degrees".into());
        }
        if let Some(polygon) = &self.polygon {
            if polygon.len() > MAX_POLYGON_VERTICES {
                return Err(
                    format!("polygon pad contour exceeds {MAX_POLYGON_VERTICES} vertices").into(),
                );
            }
            if self.corner_radius != 0 || self.trapezoid_delta.is_some() {
                return Err(
                    "polygon pad shapes cannot combine with rounded corners or trapezoid deltas"
                        .into(),
                );
            }
            let normalized = crate::profile::validate(
                polygon
                    .iter()
                    .copied()
                    .chain(polygon.first().copied())
                    .collect(),
            )?;
            if normalized != *polygon {
                return Err("polygon pad contour must be normalized".into());
            }
            let min: Point = std::array::from_fn(|i| polygon.iter().map(|p| p[i]).min().unwrap());
            let max: Point = std::array::from_fn(|i| polygon.iter().map(|p| p[i]).max().unwrap());
            if [max[0] - min[0], max[1] - min[1]] != self.size {
                return Err("polygon pad dimensions do not match its contour".into());
            }
        }
        if let Some([dx, dy]) = self.trapezoid_delta {
            if self.corner_radius != 0 || (dx != 0 && dy != 0) {
                return Err(
                    "trapezoid pads require square corners and at most one nonzero delta".into(),
                );
            }
            if self
                .local_contour()
                .iter()
                .flatten()
                .any(|value| value.abs() > f64::from(LIMIT))
            {
                return Err("trapezoid contour exceeds native local coordinate range".into());
            }
            let contour: Vec<_> = self
                .local_contour()
                .into_iter()
                .map(|[x, y]| [x.round() as i32, y.round() as i32])
                .collect();
            crate::profile::validate(contour.iter().copied().chain([contour[0]]).collect())?;
        }
        if self.contour([0, 0]).len() < 3 {
            return Err("pad contour collapses at micrometer precision".into());
        }
        Ok(())
    }

    pub(crate) fn width(&self) -> i32 {
        self.size[0].min(self.size[1])
    }

    pub(crate) fn expanded(&self, expansion: i32) -> Self {
        Self {
            size: self.size.map(|v| v + 2 * expansion),
            corner_radius: if self.corner_radius == 0 {
                0
            } else {
                (self.corner_radius + expansion).max(0)
            },
            rotation_mdeg: self.rotation_mdeg,
            trapezoid_delta: self.trapezoid_delta,
            polygon: self.polygon.clone(),
        }
    }

    fn half_core(&self) -> Position {
        self.size
            .map(|v| f64::from(v) / 2.0 - f64::from(self.corner_radius))
    }

    fn local_contour(&self) -> Vec<Position> {
        if let Some(polygon) = &self.polygon {
            return polygon.iter().map(|point| point.map(f64::from)).collect();
        }
        if let Some([dx, dy]) = self.trapezoid_delta {
            let [half_x, half_y] = self.size.map(|value| f64::from(value) / 2.0);
            return vec![
                [-half_x + f64::from(dy), -half_y - f64::from(dx)],
                [half_x - f64::from(dy), -half_y + f64::from(dx)],
                [half_x + f64::from(dy), half_y - f64::from(dx)],
                [-half_x - f64::from(dy), half_y + f64::from(dx)],
            ];
        }
        let [x, y] = self.half_core();
        vec![[-x, -y], [x, -y], [x, y], [-x, y]]
    }

    fn transform(&self, center: Point, p: Position) -> Position {
        let p = rotated(p, self.rotation_mdeg);
        std::array::from_fn(|i| f64::from(center[i]) + p[i])
    }

    pub(crate) fn core(&self, center: Point) -> Vec<Position> {
        self.local_contour()
            .into_iter()
            .map(|p| self.transform(center, p))
            .collect()
    }

    pub(crate) fn signed_distance(&self, center: Point, p: Point) -> f64 {
        let delta = std::array::from_fn(|i| f64::from(p[i]) - f64::from(center[i]));
        let local = rotated(delta, -self.rotation_mdeg);
        if self.trapezoid_delta.is_some() || self.polygon.is_some() {
            return polygon_signed_distance(&self.local_contour(), local);
        }
        let half = self.half_core();
        let [x, y] = std::array::from_fn(|i| local[i].abs() - half[i]);
        x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - f64::from(self.corner_radius)
    }

    pub(crate) fn contour(&self, center: Point) -> Vec<Point> {
        let corners = self.local_contour();
        let mut points = Vec::new();
        let r = f64::from(self.corner_radius);
        let quarter = std::f64::consts::FRAC_PI_2;
        // Keep arc sagitta below half a micrometer before coordinate rounding.
        let segments = if r == 0.0 {
            0
        } else {
            (quarter / (1.0 - 0.5 / r).acos()).ceil() as usize
        };
        for (i, [x, y]) in corners.into_iter().enumerate() {
            for j in 0..=segments {
                let p = if segments == 0 {
                    [x, y]
                } else {
                    let theta = (2.0 + i as f64 + j as f64 / segments as f64) * quarter;
                    let (sin, cos) = theta.sin_cos();
                    [x + r * cos, y + r * sin]
                };
                let p = rotated(p, self.rotation_mdeg);
                let p = std::array::from_fn(|i| center[i] + p[i].round() as i32);
                if points.last() != Some(&p) {
                    points.push(p);
                }
            }
        }
        if points.first() == points.last() {
            points.pop();
        }
        // The mesh cap triangulator can drop collinear vertices. Use the same
        // simplified boundary for the caps, walls, previews, and Gerber regions.
        let n = points.len();
        (0..n)
            .filter_map(|i| {
                let [a, b, c] = [points[(i + n - 1) % n], points[i], points[(i + 1) % n]];
                let cross = crate::profile::cross(a, b, c);
                (cross != 0).then_some(b)
            })
            .collect()
    }
}

fn polygon_signed_distance(polygon: &[Position], point: Position) -> f64 {
    let mut inside = false;
    let mut distance = f64::INFINITY;
    for (a, b) in edges(polygon) {
        if (a[1] > point[1]) != (b[1] > point[1])
            && point[0] < (b[0] - a[0]) * (point[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
        distance = distance.min(point_gap(point, a, b));
    }
    if inside { -distance } else { distance }
}

fn cross(a: Position, b: Position, c: Position) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

pub(crate) fn point_gap(p: Position, a: Position, b: Position) -> f64 {
    let [x, y] = [b[0] - a[0], b[1] - a[1]];
    let [u, v] = [p[0] - a[0], p[1] - a[1]];
    let length_squared = x * x + y * y;
    if length_squared == 0.0 {
        return u.hypot(v);
    }
    let t = ((u * x + v * y) / length_squared).clamp(0.0, 1.0);
    (u - t * x).hypot(v - t * y)
}

fn edges(path: &[Position]) -> impl Iterator<Item = (Position, Position)> {
    path.iter()
        .copied()
        .zip(path.iter().copied().cycle().skip(1))
}

fn contains(path: &[Position], p: Position) -> bool {
    let mut inside = false;
    for (a, b) in edges(path) {
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
    }
    inside
}

pub(crate) fn core_witness(first: &[Position], second: &[Position]) -> Option<[Position; 2]> {
    let project = |point: Position, a: Position, b: Position| {
        let edge = [b[0] - a[0], b[1] - a[1]];
        let length = edge[0] * edge[0] + edge[1] * edge[1];
        if length == 0.0 {
            return a;
        }
        let fraction =
            (((point[0] - a[0]) * edge[0] + (point[1] - a[1]) * edge[1]) / length).clamp(0.0, 1.0);
        [a[0] + fraction * edge[0], a[1] + fraction * edge[1]]
    };
    let forward = first
        .iter()
        .copied()
        .flat_map(|point| edges(second).map(move |(a, b)| [point, project(point, a, b)]));
    let backward = second
        .iter()
        .copied()
        .flat_map(|point| edges(first).map(move |(a, b)| [project(point, a, b), point]));
    let gap = |pair: &[Position; 2]| (pair[0][0] - pair[1][0]).hypot(pair[0][1] - pair[1][1]);
    forward
        .chain(backward)
        .min_by(|a, b| gap(a).total_cmp(&gap(b)))
}

pub(crate) fn core_gap(first: &[Position], second: &[Position]) -> f64 {
    if first.iter().any(|&p| contains(second, p)) || second.iter().any(|&p| contains(first, p)) {
        return -1e-6;
    }
    let mut minimum = f64::INFINITY;
    for (a, b) in edges(first) {
        for (c, d) in edges(second) {
            let [ab_c, ab_d, cd_a, cd_b] = [
                cross(a, b, c),
                cross(a, b, d),
                cross(c, d, a),
                cross(c, d, b),
            ];
            let opposite = |a: f64, b: f64| a > 1e-7 && b < -1e-7 || a < -1e-7 && b > 1e-7;
            if opposite(ab_c, ab_d) && opposite(cd_a, cd_b) {
                return -1e-6;
            }
            minimum = minimum
                .min(point_gap(a, c, d))
                .min(point_gap(b, c, d))
                .min(point_gap(c, a, b))
                .min(point_gap(d, a, b));
        }
    }
    minimum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polygon_land_input_converts_and_normalizes_its_contour() {
        let input = serde_json::json!({
            "polygon": [[1.0, 1.0], [1.0, -1.0], [-1.0, -1.0], [-1.0, 1.0]]
        });
        let land: Land = serde_json::from_value::<LandInput>(input)
            .unwrap()
            .resolve()
            .unwrap();
        let encoded = serde_json::to_value(&land).unwrap();
        assert_eq!(
            encoded["polygon"],
            serde_json::json!([[-1000, -1000], [1000, -1000], [1000, 1000], [-1000, 1000]])
        );
        assert_eq!(encoded["size"], serde_json::json!([2000, 2000]));
        assert_eq!(
            land.contour([0, 0]),
            vec![[-1000, -1000], [1000, -1000], [1000, 1000], [-1000, 1000]]
        );
    }

    #[test]
    fn polygon_land_rejects_self_intersections_and_degenerate_contours() {
        for polygon in [
            serde_json::json!([[0, 0], [2, 2], [0, 2], [2, 0]]),
            serde_json::json!([[0, 0], [1, 0], [2, 0]]),
            serde_json::json!([[-201, 0], [0, 1], [1, 0]]),
        ] {
            let input = serde_json::json!({"polygon": polygon});
            assert!(
                serde_json::from_value::<LandInput>(input)
                    .unwrap()
                    .resolve()
                    .is_err()
            );
        }
    }

    #[test]
    fn concave_polygon_gap_detects_containment_and_keeps_notches_open() {
        let polygon = LandInput {
            size: None,
            corner_radius: 0.0,
            rotation: 0.0,
            trapezoid_delta: None,
            polygon: Some(vec![
                [0.0, 0.0],
                [3.0, 0.0],
                [3.0, 1.0],
                [1.0, 1.0],
                [1.0, 3.0],
                [0.0, 3.0],
            ]),
        }
        .resolve()
        .unwrap();
        let inside_arm = LandInput {
            size: Some([0.5, 0.5]),
            corner_radius: 0.0,
            rotation: 0.0,
            trapezoid_delta: None,
            polygon: None,
        }
        .resolve()
        .unwrap();
        let notch = LandInput {
            size: Some([0.5, 0.5]),
            corner_radius: 0.0,
            rotation: 0.0,
            trapezoid_delta: None,
            polygon: None,
        }
        .resolve()
        .unwrap();
        assert!(core_gap(&polygon.core([0, 0]), &inside_arm.core([500, 2000])) < 0.0);
        assert!(core_gap(&polygon.core([0, 0]), &notch.core([2000, 2000])) > 0.0);
    }

    #[test]
    fn trapezoid_delta_changes_land_contour_and_signed_distance() {
        let land = Land {
            size: [2000, 1000],
            corner_radius: 0,
            rotation_mdeg: 0,
            trapezoid_delta: Some([400, 0]),
            polygon: None,
        };
        land.validate().unwrap();
        assert_eq!(
            land.contour([0, 0]),
            vec![[-1000, -900], [1000, -100], [1000, 100], [-1000, 900]]
        );
        assert!(land.signed_distance([0, 0], [0, 0]) < 0.0);
        assert!(land.signed_distance([0, 0], [500, 450]) > 0.0);
    }

    #[test]
    fn rejects_trapezoid_contours_outside_native_local_range() {
        let land = Land {
            size: [LIMIT, 1000],
            corner_radius: 0,
            rotation_mdeg: 0,
            trapezoid_delta: Some([LIMIT, 0]),
            polygon: None,
        };
        assert!(
            land.validate()
                .unwrap_err()
                .to_string()
                .contains("native local coordinate range")
        );
    }

    #[test]
    fn land_json_round_trip_keeps_the_legacy_field_representation() {
        let land = Land {
            size: [1800, 900],
            corner_radius: 120,
            rotation_mdeg: 27_500,
            trapezoid_delta: Some([250, 0]),
            polygon: None,
        };
        let value = serde_json::to_value(&land).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "size":[1800,900],
                "corner_radius":120,
                "rotation_mdeg":27500,
                "trapezoid_delta":[250,0]
            })
        );
        assert_eq!(serde_json::from_value::<Land>(value).unwrap(), land);
    }
}
