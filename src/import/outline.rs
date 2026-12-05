use super::{Plan, Preview};
use crate::model::{Edit, Point, Rect, Result, point};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub(super) mod dxf;
pub(super) mod svg;

type Segment = [[f64; 2]; 2];

fn edges(vertices: &[[f64; 2]], closed: bool, segments: &mut Vec<Segment>) {
    segments.extend(vertices.windows(2).map(|p| [p[0], p[1]]));
    if closed
        && let (Some(first), Some(last)) = (vertices.first(), vertices.last())
        && first != last
    {
        segments.push([*last, *first]);
    }
}

fn profile(segments: Vec<Segment>) -> Result<Rect> {
    let mut links = BTreeMap::<Point, Vec<Point>>::new();
    let mut unique = BTreeSet::new();
    for [a, b] in segments {
        let (a, b) = (point(a)?, point(b)?);
        if a == b || !unique.insert([a.min(b), a.max(b)]) {
            return Err("duplicate or zero-length profile segment".into());
        }
        links.entry(a).or_default().push(b);
        links.entry(b).or_default().push(a);
    }
    let (&start, _) = links.first_key_value().ok_or("no outline geometry found")?;
    if links.values().any(|neighbors| neighbors.len() != 2) {
        return Err("open or branched outline; expected a single closed contour".into());
    }
    let mut visited = BTreeSet::new();
    let (mut previous, mut current) = (start, links[&start][0]);
    visited.insert(start);
    while current != start {
        if !visited.insert(current) {
            return Err("self-intersecting outline".into());
        }
        let neighbors = &links[&current];
        (previous, current) = (
            current,
            if neighbors[0] == previous {
                neighbors[1]
            } else {
                neighbors[0]
            },
        );
    }
    if visited.len() != links.len() {
        return Err("multiple outline contours or cutouts".into());
    }
    let rect = links.keys().fold(
        Rect {
            min: start,
            max: start,
        },
        |mut rect, &p| {
            for (axis, coord) in p.into_iter().enumerate() {
                rect.min[axis] = rect.min[axis].min(coord);
                rect.max[axis] = rect.max[axis].max(coord);
            }
            rect
        },
    );
    if rect.min[0] == rect.max[0]
        || rect.min[1] == rect.max[1]
        || unique.iter().any(|[a, b]| {
            !(0..2).any(|i| a[i] == b[i] && (a[i] == rect.min[i] || a[i] == rect.max[i]))
        })
    {
        return Err("nonrectangular outline; only an axis-aligned rectangle is supported".into());
    }
    // Verify that every perimeter interval is covered once. A connected loop
    // could otherwise reverse direction over a partially overlapping edge.
    for axis in 0..2 {
        for boundary in [rect.min[axis], rect.max[axis]] {
            let other = 1 - axis;
            let mut intervals: Vec<_> = unique
                .iter()
                .filter(|[a, b]| a[axis] == boundary && b[axis] == boundary)
                .map(|[a, b]| (a[other], b[other]))
                .collect();
            intervals.sort_unstable();
            let mut cursor = rect.min[other];
            for (low, high) in intervals {
                if low != cursor {
                    return Err("outline perimeter has overlapping or missing intervals".into());
                }
                cursor = high;
            }
            if cursor != rect.max[other] {
                return Err("incomplete rectangular perimeter".into());
            }
        }
    }
    Ok(rect)
}

fn plan(units: &'static str, segments: Vec<Segment>, unsupported: Vec<String>) -> Plan {
    let mut plan = Plan {
        preview: Preview {
            units: Some(units),
            unsupported_geometry: unsupported,
            ..Preview::default()
        },
        ..Plan::default()
    };
    if plan.preview.unsupported_geometry.is_empty() {
        match profile(segments) {
            Ok(rect) => {
                let mm = |p: Point| p.map(|value| f64::from(value) / 1000.0);
                let (min, max) = (mm(rect.min), mm(rect.max));
                plan.preview
                    .objects
                    .push(json!({"kind":"outline","min_mm":min,"max_mm":max,
                    "width_mm":f64::from(rect.max[0]-rect.min[0])/1000.0,
                    "height_mm":f64::from(rect.max[1]-rect.min[1])/1000.0}));
                plan.edits.push(Edit::Outline { min, max });
            }
            Err(error) => plan.preview.unsupported_geometry.push(error.to_string()),
        }
    }
    plan
}
