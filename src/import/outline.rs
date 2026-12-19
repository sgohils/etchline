use super::{Plan, Preview};
use crate::model::{Edit, Point, Result, point};
use crate::profile::{Profile, Segment as NativeSegment, SegmentInput, area2, tessellate};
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

pub(super) fn segmented_profile(segments: Vec<NativeSegment>) -> Result<Profile> {
    let mut contours = segmented_contours(segments)?;
    // The exterior contains all other contours, so it must have the largest area.
    let exterior = (0..contours.len())
        .max_by_key(|&i| area2(&contours[i].0).abs())
        .ok_or("no outline geometry found")?;
    let (_, outer) = contours.swap_remove(exterior);
    let mut cutouts = Vec::new();
    let mut curved = Vec::new();
    for (mut points, segments) in contours {
        if segments
            .iter()
            .any(|segment| matches!(segment, NativeSegment::Arc { .. }))
        {
            curved.push(segments);
        } else {
            points.push(points[0]);
            cutouts.push(points);
        }
    }
    Profile::from_segments(outer, cutouts)?.with_curved_cutouts(curved)
}

pub(super) fn segmented_contours(
    segments: Vec<NativeSegment>,
) -> Result<Vec<(Vec<Point>, Vec<NativeSegment>)>> {
    let mut links = BTreeMap::<Point, Vec<usize>>::new();
    for (index, segment) in segments.iter().enumerate() {
        if segment.start() == segment.end() {
            return Err("zero-length outline segment".into());
        }
        links.entry(segment.start()).or_default().push(index);
        links.entry(segment.end()).or_default().push(index);
    }
    if segments.is_empty() || links.values().any(|at| at.len() != 2) {
        return Err("open, branched, or touching profile contours".into());
    }

    let mut unused: BTreeSet<_> = (0..segments.len()).collect();
    let mut contours = Vec::new();
    while let Some(first) = unused.pop_first() {
        let start = segments[first].start();
        let mut at = segments[first].end();
        let mut contour = vec![segments[first]];
        while at != start {
            let index = links[&at]
                .iter()
                .find(|index| unused.remove(index))
                .ok_or("outline segments do not form closed contours")?;
            let segment = segments[*index];
            let forward = if segment.start() == at {
                segment
            } else {
                match segment {
                    NativeSegment::Line { start, end } => NativeSegment::Line {
                        start: end,
                        end: start,
                    },
                    NativeSegment::Arc { start, mid, end } => NativeSegment::Arc {
                        start: end,
                        mid,
                        end: start,
                    },
                }
            };
            at = forward.end();
            contour.push(forward);
        }
        contours.push((tessellate(&contour)?, contour));
    }

    Ok(contours)
}

fn plan(units: &'static str, segments: Vec<Segment>, unsupported: Vec<String>) -> Plan {
    plan_profile(units, unsupported, || profile(segments))
}

fn plan_profile(
    units: &'static str,
    unsupported: Vec<String>,
    resolve: impl FnOnce() -> Result<Profile>,
) -> Plan {
    let mut plan = Plan {
        preview: Preview {
            units: Some(units),
            unsupported_geometry: unsupported,
            ..Preview::default()
        },
        ..Plan::default()
    };
    if plan.preview.unsupported_geometry.is_empty() {
        match resolve() {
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
                    let input_segments = |segments: &[NativeSegment]| {
                        segments
                            .iter()
                            .map(|&segment| match segment {
                                NativeSegment::Line { start, end } => SegmentInput::Line {
                                    start: mm(start),
                                    end: mm(end),
                                },
                                NativeSegment::Arc { start, mid, end } => SegmentInput::Arc {
                                    start: mm(start),
                                    mid: mm(mid),
                                    end: mm(end),
                                },
                            })
                            .collect::<Vec<_>>()
                    };
                    let outer_segments = profile.outer_segments.as_deref().map(input_segments);
                    if let Some(segments) = &profile.outer_segments {
                        object["outer_segments_um"] = json!(segments);
                    }
                    if !profile.cutout_segments.is_empty() {
                        object["cutout_segments_um"] = json!(profile.cutout_segments);
                    }
                    plan.edits.push(Edit::BoardProfile {
                        outer: outer_segments.is_none().then_some(outer),
                        cutouts: cutouts
                            .into_iter()
                            .enumerate()
                            .filter(|(i, _)| !profile.cutout_segments.contains_key(i))
                            .map(|(_, cutout)| cutout)
                            .collect(),
                        outer_segments,
                        cutout_segments: profile
                            .cutout_segments
                            .values()
                            .map(|segments| input_segments(segments))
                            .collect(),
                    });
                }
                plan.preview.objects.push(object);
            }
            Err(error) => plan.preview.unsupported_geometry.push(error.to_string()),
        }
    }
    plan
}
