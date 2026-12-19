use crate::model::{LIMIT, Point, Result, size, um};
use crate::pad_geometry::{angle, rotated};
use serde::{Deserialize, Serialize};

type Position = [f64; 2];

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Land {
    pub size: Point,
    pub corner_radius: i32,
    pub rotation_mdeg: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trapezoid_delta: Option<Point>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LandInput {
    pub size: [f64; 2],
    #[serde(default)]
    pub corner_radius: f64,
    #[serde(default)]
    pub rotation: f64,
    #[serde(default)]
    pub trapezoid_delta: Option<[f64; 2]>,
}

impl LandInput {
    pub(crate) fn resolve(self) -> Result<Land> {
        let land = Land {
            size: [size(self.size[0])?, size(self.size[1])?],
            corner_radius: um(self.corner_radius)?,
            rotation_mdeg: angle(self.rotation)?,
            trapezoid_delta: self
                .trapezoid_delta
                .map(|[x, y]| -> Result<Point> { Ok([um(x)?, um(y)?]) })
                .transpose()?,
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
    }

    pub(crate) fn validate(&self) -> Result<()> {
        if !self.size.into_iter().all(|v| (1..=LIMIT).contains(&v))
            || !(0..=self.width() / 2).contains(&self.corner_radius)
            || !(0..360_000).contains(&self.rotation_mdeg)
        {
            return Err("rectangular pad needs positive dimensions and a corner radius between zero and half its smaller dimension".into());
        }
        if let Some([dx, dy]) = self.trapezoid_delta {
            if self.corner_radius != 0 || (dx != 0 && dy != 0) {
                return Err(
                    "trapezoid pads require square corners and at most one nonzero delta".into(),
                );
            }
            let corners = self.local_corners();
            if corners
                .iter()
                .flatten()
                .any(|value| value.abs() > f64::from(LIMIT))
            {
                return Err("trapezoid contour exceeds native local coordinate range".into());
            }
            let closed = corners.map(|[x, y]| [x.round() as i32, y.round() as i32]);
            crate::profile::validate(closed.into_iter().chain([closed[0]]).collect())?;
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
        }
    }

    fn half_core(&self) -> Position {
        self.size
            .map(|v| f64::from(v) / 2.0 - f64::from(self.corner_radius))
    }

    fn local_corners(&self) -> [Position; 4] {
        if let Some([dx, dy]) = self.trapezoid_delta {
            let [half_x, half_y] = self.size.map(|value| f64::from(value) / 2.0);
            return [
                [-half_x + f64::from(dy), -half_y - f64::from(dx)],
                [half_x - f64::from(dy), -half_y + f64::from(dx)],
                [half_x + f64::from(dy), half_y - f64::from(dx)],
                [-half_x - f64::from(dy), half_y + f64::from(dx)],
            ];
        }
        let [x, y] = self.half_core();
        [[-x, -y], [x, -y], [x, y], [-x, y]]
    }

    fn transform(&self, center: Point, p: Position) -> Position {
        let p = rotated(p, self.rotation_mdeg);
        std::array::from_fn(|i| f64::from(center[i]) + p[i])
    }

    pub(crate) fn core(&self, center: Point) -> [Position; 4] {
        self.local_corners().map(|p| self.transform(center, p))
    }

    pub(crate) fn signed_distance(&self, center: Point, p: Point) -> f64 {
        let delta = std::array::from_fn(|i| f64::from(p[i]) - f64::from(center[i]));
        let local = rotated(delta, -self.rotation_mdeg);
        if self.trapezoid_delta.is_some() {
            return polygon_signed_distance(&self.local_corners(), local);
        }
        let half = self.half_core();
        let [x, y] = std::array::from_fn(|i| local[i].abs() - half[i]);
        x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - f64::from(self.corner_radius)
    }

    pub(crate) fn contour(&self, center: Point) -> Vec<Point> {
        let corners = self.local_corners();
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

fn point_gap(p: Position, a: Position, b: Position) -> f64 {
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
    // Positive crossings on all sides mean strictly inside a nondegenerate core.
    path.len() == 4 && edges(path).all(|(a, b)| cross(a, b, p) > 1e-7)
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
    fn trapezoid_delta_changes_land_contour_and_signed_distance() {
        let land = Land {
            size: [2000, 1000],
            corner_radius: 0,
            rotation_mdeg: 0,
            trapezoid_delta: Some([400, 0]),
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
