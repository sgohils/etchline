use super::{Plane, Result, ShadedTriangle, Triangle, Vertex, rectangle, volume};

fn point([x, z]: Plane, y: f64) -> Vertex {
    [x as f32, y as f32, z as f32]
}

fn quad(out: &mut Vec<ShadedTriangle>, [a, b, c, d]: [Vertex; 4]) {
    out.extend([[a, b, c], [a, c, d]].map(Into::into));
}

pub(super) fn box_bevel(
    min: Plane,
    max: Plane,
    low: f64,
    high: f64,
    bevel: f64,
) -> Result<Vec<ShadedTriangle>> {
    let bevel = bevel
        .min((high - low) * 0.30)
        .min((max[0] - min[0]) * 0.23)
        .min((max[1] - min[1]) * 0.23);
    if bevel <= 0.0 {
        return Ok(volume(rectangle(min, max), vec![], low, high)?
            .into_iter()
            .map(Into::into)
            .collect());
    }
    let profile = |inset: f64| {
        let [x, z] = min.map(|v| v + inset);
        let [r, f] = max.map(|v| v - inset);
        let c = bevel * 0.55;
        [
            [x + c, z],
            [r - c, z],
            [r, z + c],
            [r, f - c],
            [r - c, f],
            [x + c, f],
            [x, f - c],
            [x, z + c],
        ]
    };
    let inner = profile(bevel);
    let outer = profile(0.0);
    let mut triangles = Vec::with_capacity(60);
    for i in 1..7 {
        triangles.push(
            [inner[0], inner[i], inner[i + 1]]
                .map(|p| point(p, low))
                .into(),
        );
        triangles.push(
            [inner[0], inner[i + 1], inner[i]]
                .map(|p| point(p, high))
                .into(),
        );
    }
    let rings = [
        (inner, low),
        (outer, low + bevel),
        (outer, high - bevel),
        (inner, high),
    ];
    for window in rings.windows(2) {
        let [(lower, low), (upper, high)] = [window[0], window[1]];
        for i in 0..8 {
            let j = (i + 1) % 8;
            quad(
                &mut triangles,
                [
                    point(lower[i], low),
                    point(upper[i], high),
                    point(upper[j], high),
                    point(lower[j], low),
                ],
            );
        }
    }
    Ok(triangles)
}

pub(super) fn lathe(
    at: Plane,
    profile: &[[f64; 2]],
    segments: usize,
    flat: Option<f64>,
) -> Vec<ShadedTriangle> {
    let directions: Vec<_> = (0..segments)
        .map(|i| {
            let angle = i as f64 * std::f64::consts::TAU / segments as f64;
            [angle.cos(), angle.sin()]
        })
        .collect();
    let vertex = |i: usize, [r, y]: [f64; 2]| {
        let [x, z] = directions[i];
        point(
            [
                at[0] + (x * r).min(flat.unwrap_or(f64::INFINITY)),
                at[1] + z * r,
            ],
            y,
        )
    };
    let mut triangles = Vec::new();
    for (k, pair) in profile.windows(2).enumerate() {
        let [a, b] = [pair[0], pair[1]];
        let delta = |a: [f64; 2], b: [f64; 2]| {
            let [dr, dy] = [b[0] - a[0], b[1] - a[1]];
            let len = dr.hypot(dy);
            [dy / len, -dr / len]
        };
        let edge = delta(a, b);
        let join = |other: [f64; 2]| {
            let [x, y] = [edge[0] + other[0], edge[1] + other[1]];
            let len = x.hypot(y);
            if edge[0] * other[0] + edge[1] * other[1] > 0.62 {
                [x / len, y / len]
            } else {
                edge
            }
        };
        let low = if k == 0 {
            edge
        } else {
            join(delta(profile[k - 1], a))
        };
        let high = if k + 2 == profile.len() {
            edge
        } else {
            join(delta(b, profile[k + 2]))
        };
        let normal = |i: usize, [r, y]: [f64; 2]| {
            let [x, z] = directions[i];
            [(r * x) as f32, y as f32, (r * z) as f32]
        };
        for i in 0..segments {
            let j = (i + 1) % segments;
            let corners = [vertex(i, a), vertex(i, b), vertex(j, b), vertex(j, a)];
            let normals = [
                normal(i, low),
                normal(i, high),
                normal(j, high),
                normal(j, low),
            ];
            for indices in [[0, 1, 2], [0, 2, 3]] {
                let points = indices.map(|index| corners[index]);
                let Some(face) = crate::visual::mesh::normal(points) else {
                    continue;
                };
                let explicit = indices.map(|index| normals[index]);
                let valid = explicit
                    .iter()
                    .all(|normal| (0..3).map(|i| normal[i] * face[i]).sum::<f32>() > 0.25);
                triangles.push(ShadedTriangle {
                    points,
                    normals: valid.then_some(explicit),
                });
            }
        }
    }
    triangles
}

pub(super) fn ring(
    centre: Plane,
    bore: f64,
    outer: f64,
    y: f64,
    height: f64,
    segments: usize,
) -> Vec<ShadedTriangle> {
    lathe(
        centre,
        &[
            [bore, y],
            [outer, y],
            [outer * 0.92, y + height * 0.12],
            [bore + (outer - bore) * 0.45, y + height * 0.42],
            [bore, y + height],
            [bore, y],
        ],
        segments,
        None,
    )
}

// Extrude a gull-wing profile along the row axis of its footprint.
pub(super) fn lead(
    foot: Plane,
    axis: usize,
    dir: f64,
    reach: f64,
    width: f64,
    shoulder: f64,
    thickness: f64,
) -> Vec<ShadedTriangle> {
    let land = reach.min(width * 1.8);
    let profile = [
        [land * 0.5, 0.0],
        [-land * 0.52, 0.0],
        [-land * 0.80, thickness * 0.55],
        [-reach * 0.82, shoulder - thickness * 0.24],
        [-reach, shoulder - thickness * 0.40],
        [-reach, shoulder + thickness * 0.56],
        [-reach * 0.78, shoulder + thickness * 0.48],
        [-reach * 0.61, shoulder + thickness * 0.03],
        [-land * 0.50, thickness * 1.15],
        [land * 0.5, thickness * 0.92],
    ];
    let mut triangles = Vec::new();
    let points = profile.map(|[x, y]| [x, y]);
    let flat: Vec<_> = points.into_iter().flatten().collect();
    let indices = earcutr::earcut(&flat, &[], 2).expect("gull-wing profile");
    let axis_is_z = axis == 1;
    let transform = |[x, y]: Plane, z: f64| {
        let mut p = foot;
        p[axis] += x * dir;
        p[1 - axis] += z * dir * if axis_is_z { -1.0 } else { 1.0 };
        point(p, y)
    };
    let low = profile.map(|p| transform(p, -width / 2.0));
    let high = profile.map(|p| transform(p, width / 2.0));
    for i in 0..profile.len() {
        let j = (i + 1) % profile.len();
        quad(&mut triangles, [low[i], low[j], high[j], high[i]]);
    }
    for [a, b, c] in indices.as_chunks::<3>().0 {
        let [a, b, c] = [*a, *b, *c];
        let order = |points: [Vertex; 10], positive: bool| -> Triangle {
            let mut result = [points[a], points[b], points[c]];
            let n = crate::visual::mesh::normal(result).unwrap_or([0.0; 3]);
            let tangent = dir * if axis_is_z { -1.0 } else { 1.0 };
            if (n[if axis_is_z { 0 } else { 2 }] * tangent as f32 > 0.0) != positive {
                result.swap(1, 2);
            }
            result
        };
        for face in [order(low, false), order(high, true)] {
            if crate::visual::mesh::normal(face).is_some() {
                triangles.push(face.into());
            }
        }
    }
    triangles
}
