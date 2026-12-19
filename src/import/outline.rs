use super::{Plan, Preview};
use crate::model::{Edit, Point, Result, point};
use crate::profile::{Profile, area2};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub(super) mod dxf;
pub(super) mod svg;

pub(super) type Segment = [[f64; 2]; 2];

pub(super) fn edges(vertices: &[[f64; 2]], closed: bool, segments: &mut Vec<Segment>) {
    segments.extend(vertices.windows(2).map(|p| [p[0], p[1]]));
    if closed
        && let (Some(first), Some(last)) = (vertices.first(), vertices.last())
        && first != last
    {
        segments.push([*last, *first]);
    }
}

pub(super) fn contours(segments: Vec<Segment>) -> Result<Vec<Vec<Point>>> {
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
    if links.is_empty() {
        return Err("no outline geometry found".into());
    }
    if links.values().any(|neighbors| neighbors.len() != 2) {
        return Err("open, branched, or touching profile contours".into());
    }
    let mut remaining: BTreeSet<_> = links.keys().copied().collect();
    let mut contours = Vec::new();
    while let Some(start) = remaining.pop_first() {
        let mut contour = vec![start];
        let (mut previous, mut current) = (start, links[&start][0]);
        while current != start {
            if !remaining.remove(&current) {
                return Err("self-intersecting outline".into());
            }
            contour.push(current);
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
        contour.push(start);
        contours.push(contour);
    }
    Ok(contours)
}

pub(super) fn profile(segments: Vec<Segment>) -> Result<Profile> {
    let mut contours = contours(segments)?;
    // A single enclosing contour necessarily has greater area than any cutout.
    let index = (0..contours.len())
        .max_by_key(|&i| area2(&contours[i]).abs())
        .unwrap();
    let outer = contours.swap_remove(index);
    Profile::new(outer, contours)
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
            Ok(profile) => {
                let rect = profile.bounds();
                let mm = |p: Point| p.map(|value| f64::from(value) / 1000.0);
                let closed_mm = |points: &[Point]| {
                    points
                        .iter()
                        .chain(&points[..1])
                        .copied()
                        .map(mm)
                        .collect::<Vec<_>>()
                };
                let (min, max) = (mm(rect.min), mm(rect.max));
                let mut object = json!({"kind":"outline","min_mm":min,"max_mm":max,
                    "width_mm":max[0]-min[0],"height_mm":max[1]-min[1]});
                if profile.rectangle() {
                    plan.edits.push(Edit::Outline { min, max });
                } else {
                    let outer = closed_mm(&profile.outer);
                    let cutouts: Vec<_> = profile.cutouts.iter().map(|p| closed_mm(p)).collect();
                    object["outer_mm"] = json!(outer);
                    object["cutouts_mm"] = json!(cutouts);
                    plan.edits.push(Edit::BoardProfile {
                        outer: Some(outer),
                        cutouts,
                        outer_segments: None,
                    });
                }
                plan.preview.objects.push(object);
            }
            Err(error) => plan.preview.unsupported_geometry.push(error.to_string()),
        }
    }
    plan
}
