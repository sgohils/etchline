use crate::model::Result;

pub(super) type Plane = [f64; 2];
pub(super) type Vertex = [f32; 3];
pub(super) type Triangle = [Vertex; 3];
const CIRCLE_SEGMENTS: usize = 32;

fn at([x, z]: Plane, y: f64) -> Vertex {
    [x as f32, y as f32, z as f32]
}

fn cross([ax, az]: Plane, [bx, bz]: Plane, [cx, cz]: Plane) -> f64 {
    (bx - ax) * (cz - az) - (bz - az) * (cx - ax)
}

fn area(points: &[Plane]) -> f64 {
    points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| cross([0.0, 0.0], *a, *b))
        .sum()
}

pub(super) fn capsule(a: Plane, b: Plane, radius: f64) -> Vec<Plane> {
    capsule_segments(a, b, radius, CIRCLE_SEGMENTS)
}

#[derive(Debug, Clone, Copy, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Detail {
    Draft,
    #[default]
    Standard,
    High,
}

impl Detail {
    pub(super) fn segments(self, radius: f64) -> usize {
        let error = match self {
            Self::Draft => 12e-6,
            Self::Standard => 4e-6,
            Self::High => 1e-6,
        };
        let half_angle = (1.0 - error / radius).clamp(-1.0, 1.0).acos();
        let segments = (std::f64::consts::PI / half_angle).ceil() as usize;
        segments.clamp(12, 256).next_multiple_of(4)
    }

    pub(super) fn capsule(self, a: Plane, b: Plane, radius: f64) -> Vec<Plane> {
        capsule_segments(a, b, radius, self.segments(radius))
    }
}

fn capsule_segments(a: Plane, b: Plane, radius: f64, segments: usize) -> Vec<Plane> {
    let angle = (b[1] - a[1]).atan2(b[0] - a[0]);
    let sample = |p: Plane, theta: f64| [p[0] + theta.cos() * radius, p[1] + theta.sin() * radius];
    let step = std::f64::consts::TAU / segments as f64;
    if a == b {
        return (0..segments).map(|i| sample(a, i as f64 * step)).collect();
    }
    let half = |p, start| (0..=segments / 2).map(move |i| sample(p, start + i as f64 * step));
    half(b, angle - std::f64::consts::FRAC_PI_2)
        .chain(half(a, angle + std::f64::consts::FRAC_PI_2))
        .collect()
}

pub(super) fn rectangle([x0, z0]: Plane, [x1, z1]: Plane) -> Vec<Plane> {
    vec![[x0, z0], [x1, z0], [x1, z1], [x0, z1]]
}

pub(super) fn volume(
    mut outer: Vec<Plane>,
    mut holes: Vec<Vec<Plane>>,
    low: f64,
    high: f64,
) -> Result<Vec<Triangle>> {
    if area(&outer) < 0.0 {
        outer.reverse();
    }
    for hole in &mut holes {
        if area(hole) > 0.0 {
            hole.reverse();
        }
    }
    let boundaries: Vec<_> = std::iter::once(outer.as_slice())
        .chain(holes.iter().map(Vec::as_slice))
        .collect();
    let mut offsets = Vec::new();
    let mut points = Vec::new();
    for (i, loop_points) in boundaries.iter().enumerate() {
        if i > 0 {
            offsets.push(points.len());
        }
        points.extend_from_slice(loop_points);
    }
    let flat: Vec<_> = points.iter().flatten().copied().collect();
    let mut triangles = Vec::new();
    for face in earcutr::earcut(&flat, &offsets, 2)?.as_chunks::<3>().0 {
        let [a, mut b, mut c] = [points[face[0]], points[face[1]], points[face[2]]];
        let winding = cross(a, b, c);
        if winding == 0.0 {
            continue;
        }
        if winding > 0.0 {
            std::mem::swap(&mut b, &mut c);
        }
        triangles.push([at(a, high), at(b, high), at(c, high)]);
        triangles.push([at(a, low), at(c, low), at(b, low)]);
    }
    if triangles.is_empty() {
        return Err("could not triangulate visual export geometry".into());
    }
    for boundary in boundaries {
        for (&a, &b) in boundary.iter().zip(boundary.iter().cycle().skip(1)) {
            triangles.push([at(a, low), at(b, high), at(b, low)]);
            triangles.push([at(a, low), at(a, high), at(b, high)]);
        }
    }
    Ok(triangles)
}

pub(super) fn normal([a, b, c]: Triangle) -> Option<Vertex> {
    let [u, v, w]: Vertex = std::array::from_fn(|i| b[i] - a[i]);
    let [x, y, z]: Vertex = std::array::from_fn(|i| c[i] - a[i]);
    let [nx, ny, nz] = [v * z - w * y, w * x - u * z, u * y - v * x];
    let length = nx.hypot(ny).hypot(nz);
    (length > 0.0).then(|| [nx / length, ny / length, nz / length])
}
