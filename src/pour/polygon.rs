use crate::geometry::Copper;
use crate::model::{Point, Rect};
use i_overlay::core::{
    fill_rule::FillRule,
    overlay::{IntOverlayOptions, Overlay},
    overlay_rule::OverlayRule,
};
use i_overlay::i_float::int::point::IntPoint;

pub(crate) type Path = Vec<Point>;
pub(crate) type Shape = Vec<Path>;

pub(crate) fn corners(rect: Rect) -> [Point; 4] {
    [
        rect.min,
        [rect.max[0], rect.min[1]],
        rect.max,
        [rect.min[0], rect.max[1]],
    ]
}

pub(crate) fn bounds(points: &[Point]) -> Rect {
    let mut rect = Rect {
        min: points[0],
        max: points[0],
    };
    for point in points {
        for (i, &value) in point.iter().enumerate() {
            rect.min[i] = rect.min[i].min(value);
            rect.max[i] = rect.max[i].max(value);
        }
    }
    rect
}

pub(crate) fn overlaps(a: Rect, b: Rect) -> bool {
    (0..2).all(|i| a.min[i] < b.max[i] && b.min[i] < a.max[i])
}

pub(super) fn cross(a: Point, b: Point, c: Point) -> i64 {
    (i64::from(b[0]) - i64::from(a[0])) * (i64::from(c[1]) - i64::from(a[1]))
        - (i64::from(b[1]) - i64::from(a[1])) * (i64::from(c[0]) - i64::from(a[0]))
}

pub(super) fn area2(path: &[Point]) -> i64 {
    path.windows(2)
        .skip(1)
        .map(|edge| cross(path[0], edge[0], edge[1]))
        .sum()
}

pub(crate) fn shape_area2(shape: &Shape) -> i64 {
    area2(&shape[0]).abs() - shape[1..].iter().map(|hole| area2(hole).abs()).sum::<i64>()
}

pub(crate) fn boolean<'a>(
    subject: impl IntoIterator<Item = &'a Path>,
    clip: impl IntoIterator<Item = &'a Path>,
    rule: OverlayRule,
) -> Vec<Shape> {
    // Separate interiors that only touch at a vertex.
    let mut overlay = Overlay::<i32>::new_custom(0, IntOverlayOptions::ogc(), Default::default());
    use i_overlay::core::overlay::ShapeType::{Clip, Subject};
    let mut add = |path: &Path, kind| {
        overlay.add_path_iter(path.iter().map(|&[x, y]| IntPoint::new(x, y)), kind);
    };
    for path in subject {
        add(path, Subject);
    }
    for path in clip {
        add(path, Clip);
    }
    overlay
        .overlay(rule, FillRule::NonZero)
        .into_iter()
        .map(|shape| {
            shape
                .into_iter()
                .enumerate()
                .map(|(i, path)| {
                    let mut contour: Path = path.into_iter().map(|p| [p.x, p.y]).collect();
                    if (area2(&contour) > 0) != (i == 0) {
                        contour.reverse();
                    }
                    contour
                })
                .collect()
        })
        .collect()
}

/// Erode and then dilate within the original copper. Offsets run on a grid
/// twice as fine as the board so an odd width can use its exact half-width.
pub(super) fn open_necks(shape: &Shape, width_um: i32) -> Vec<Shape> {
    use i_overlay::mesh::int::{outline::offset::IntOutlineOffset, style::IntOutlineStyle};

    let paths: Vec<Vec<IntPoint<i32>>> = shape
        .iter()
        .map(|path| {
            path.iter()
                .map(|&[x, y]| IntPoint::new(2 * x, 2 * y))
                .collect()
        })
        .collect();
    let eroded = paths
        .outline(&IntOutlineStyle::new(-width_um))
        .unwrap_or_default();
    let expanded: Vec<Path> = eroded
        .into_iter()
        .flat_map(|component| {
            component
                .outline(&IntOutlineStyle::new(width_um))
                .unwrap_or_default()
        })
        .flatten()
        .map(|path| {
            path.into_iter()
                .map(|p| {
                    let to_um = |half_um: i32| (half_um + half_um.signum()) / 2;
                    [to_um(p.x), to_um(p.y)]
                })
                .collect()
        })
        .collect();
    boolean(expanded.iter(), shape.iter(), OverlayRule::Intersect)
}

/// A convex polygon containing the round capsule, with allowance for coordinate
/// rounding in both the vertices and later Boolean intersections.
pub(super) fn obstacle(copper: Copper, clearance: f64) -> Path {
    const STEPS: usize = 32;
    let radius = (copper.radius + clearance + 2.0) / (std::f64::consts::PI / STEPS as f64).cos();
    let core = copper.core();
    let mut points: Vec<_> = (0..STEPS)
        .flat_map(|i| {
            let (sin, cos) = (i as f64 * std::f64::consts::TAU / STEPS as f64).sin_cos();
            core.iter().map(move |p| {
                [
                    p[0].round() as i32 + (cos * radius).round() as i32,
                    p[1].round() as i32 + (sin * radius).round() as i32,
                ]
            })
        })
        .collect();
    points.sort_unstable();
    points.dedup();
    let half = |points: &mut dyn Iterator<Item = Point>| {
        let mut hull = Vec::new();
        for point in points {
            while hull.len() >= 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], point) <= 0 {
                hull.pop();
            }
            hull.push(point);
        }
        hull.pop();
        hull
    };
    let mut hull = half(&mut points.iter().copied());
    hull.extend(half(&mut points.into_iter().rev()));
    hull
}

pub(super) fn contains(contour: &[Point], point: Point) -> bool {
    edges(contour).fold(false, |inside, (a, b)| {
        if (a[1] > point[1]) != (b[1] > point[1]) {
            return inside ^ (cross(a, b, point).signum() == i64::from(b[1] - a[1]).signum());
        }
        inside
    })
}

pub(super) fn edges(path: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    path.iter()
        .copied()
        .zip(path.iter().copied().cycle().skip(1))
}

pub(super) fn gerber_regions(shape: &Shape) -> Result<Vec<Path>, &'static str> {
    if shape.len() == 1 {
        return Ok(shape.clone());
    }
    let mut points = Vec::new();
    let mut holes = Vec::new();
    for contour in shape {
        if !points.is_empty() {
            holes.push(points.len());
        }
        points.extend(contour);
    }
    let coordinates: Vec<_> = points.iter().flatten().map(|&v| f64::from(v)).collect();
    let indices = earcutr::earcut(&coordinates, &holes, 2)
        .map_err(|_| "could not triangulate the fill for Gerber")?;
    let triangles: Vec<Path> = indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|triangle| triangle.iter().map(|&i| points[i]).collect::<Path>())
        .filter(|triangle| area2(triangle) != 0)
        .collect();
    if triangles
        .iter()
        .map(|triangle| area2(triangle).abs())
        .sum::<i64>()
        != shape_area2(shape)
    {
        return Err("Gerber triangulation did not preserve the filled area");
    }
    Ok(triangles)
}
