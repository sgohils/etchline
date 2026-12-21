use super::Courtyards;
use crate::model::{Board, Point};
use crate::profile::{self, Segment};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn project(point: Point, a: Point, b: Point) -> [f64; 2] {
    let delta: [f64; 2] = std::array::from_fn(|i| f64::from(b[i] - a[i]));
    let relative: [f64; 2] = std::array::from_fn(|i| f64::from(point[i] - a[i]));
    let length = delta[0] * delta[0] + delta[1] * delta[1];
    let t = if length == 0.0 {
        0.0
    } else {
        ((relative[0] * delta[0] + relative[1] * delta[1]) / length).clamp(0.0, 1.0)
    };
    std::array::from_fn(|i| f64::from(a[i]) + t * delta[i])
}

fn closest(a: Point, b: Point, c: Point, d: Point) -> (f64, [f64; 2], [f64; 2]) {
    let vector = |a: Point, b: Point| [f64::from(b[0] - a[0]), f64::from(b[1] - a[1])];
    let cross = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
    let u = vector(a, b);
    let v = vector(c, d);
    let origin = vector(a, c);
    let denominator = cross(u, v);
    if denominator != 0.0 {
        let t = cross(origin, v) / denominator;
        let other = cross(origin, u) / denominator;
        if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&other) {
            let at = std::array::from_fn(|i| f64::from(a[i]) + u[i] * t);
            return (0.0, at, at);
        }
    }
    [
        (a.map(f64::from), project(a, c, d)),
        (b.map(f64::from), project(b, c, d)),
        (project(c, a, b), c.map(f64::from)),
        (project(d, a, b), d.map(f64::from)),
    ]
    .into_iter()
    .map(|(p, q)| ((p[0] - q[0]).hypot(p[1] - q[1]), p, q))
    .min_by(|a, b| a.0.total_cmp(&b.0))
    .expect("four endpoint projections")
}

pub(crate) fn edge_distances(board: &Board, courtyards: &Courtyards<'_>) -> Value {
    let Some(outline) = board.outline else {
        return json!({});
    };
    let contours = board.profile.as_ref().map_or_else(
        || {
            vec![
                profile::edges(&crate::pour::polygon::corners(outline))
                    .map(|(start, end)| Segment::Line { start, end })
                    .collect(),
            ]
        },
        |profile| profile.segment_contours().collect(),
    );
    let boundary: Vec<_> = contours
        .iter()
        .enumerate()
        .flat_map(|(loop_index, segments)| {
            segments
                .iter()
                .enumerate()
                .flat_map(move |(index, segment)| {
                    let points = match *segment {
                        Segment::Line { start, end } => vec![start, end],
                        Segment::Arc { start, mid, end } => profile::arc_points(start, mid, end)
                            .unwrap_or_else(|_| vec![start, end]),
                    };
                    points
                        .windows(2)
                        .map(|p| (loop_index, index, p[0], p[1]))
                        .collect::<Vec<_>>()
                })
        })
        .collect();
    let mut positions = BTreeMap::new();
    for (id, faces) in &courtyards.outlines {
        let mut nearest = None::<(f64, &crate::model::Side, usize, usize, [f64; 2], [f64; 2])>;
        for (side, contours) in faces {
            for contour in contours {
                for (a, b) in profile::edges(contour) {
                    for &(loop_index, index, c, d) in &boundary {
                        let (distance, courtyard_point, profile_point) = closest(a, b, c, d);
                        if nearest.as_ref().is_none_or(|witness| distance < witness.0) {
                            nearest = Some((
                                distance,
                                side,
                                loop_index,
                                index,
                                courtyard_point,
                                profile_point,
                            ));
                        }
                    }
                }
            }
        }
        if let Some((distance, side, contour, index, courtyard_point, profile_point)) = nearest {
            positions.insert(id,json!({"distance_um":distance.round() as i64,"side":side,"profile_contour":contour,
                "profile_segment":index,"courtyard_point_um":courtyard_point,"profile_point_um":profile_point}));
        }
    }
    json!(positions)
}

pub(crate) fn cost_by_net(nets: &BTreeMap<&str, crate::ratsnest::Net<'_>>) -> Value {
    let mut total = 0u64;
    let contributions:BTreeMap<_,_>=nets.iter().map(|(name,net)|{
        total+=net.estimated_placement_um;
        (name,json!({"cost_um":net.estimated_placement_um,"remaining_um":net.estimated_remaining_um}))
    }).collect();
    json!({"total_um":total,"nets":contributions,"metric":"minimum spanning tree of pad centers"})
}
