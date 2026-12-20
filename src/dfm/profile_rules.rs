use super::Issue;
use crate::model::Board;
use crate::profile::{self, Segment};

pub(super) fn evaluate(board: &Board, issues: &mut Vec<Issue>) {
    let Some(profile) = &board.profile else {
        return;
    };
    if let Some(minimum) = board.dfm_rules.minimum_inside_route_radius_um {
        inside_route_radius(profile, minimum, issues);
    }
    if let Some(minimum) = board.dfm_rules.minimum_board_ligament_um {
        ligaments(profile, minimum, issues);
    }
}

fn inside_route_radius(profile: &profile::Profile, minimum: i32, issues: &mut Vec<Issue>) {
    for (index, (points, segments)) in profile
        .contours()
        .zip(profile.segment_contours())
        .enumerate()
    {
        let orientation = profile::area2(points).signum() as f64;
        let material = if index == 0 {
            orientation
        } else {
            -orientation
        };
        let name = if index == 0 {
            "profile/outer".to_owned()
        } else {
            format!("profile/cutout/{index}")
        };
        for (i, (&segment, &next)) in segments
            .iter()
            .zip(segments.iter().cycle().skip(1))
            .enumerate()
        {
            if let Segment::Arc { start, mid, end } = segment
                && let Ok(curve) = profile::circular_arc(start, mid, end)
                && curve.sweep.signum() != material
                && curve.radius < f64::from(minimum)
            {
                issues.push(Issue {
                    code: "inside_route_radius",
                    items: vec![format!("{name}/arc/{i}")],
                    actual_um: curve.radius.round() as i32,
                    minimum_um: minimum,
                });
            }
            let incoming = tangent(segment, false);
            let outgoing = tangent(next, true);
            let turn = incoming[0] * outgoing[1] - incoming[1] * outgoing[0];
            if turn * material < -1e-8 {
                issues.push(Issue {
                    code: "inside_route_radius",
                    items: vec![format!("{name}/corner/{}", (i + 1) % segments.len())],
                    actual_um: 0,
                    minimum_um: minimum,
                });
            }
        }
    }
}

fn tangent(segment: Segment, at_start: bool) -> [f64; 2] {
    let [x, y] = match segment {
        Segment::Line { start, end } => {
            [f64::from(end[0] - start[0]), f64::from(end[1] - start[1])]
        }
        Segment::Arc { start, mid, end } => {
            let curve = profile::circular_arc(start, mid, end).expect("validated profile arc");
            let center = curve.center();
            let point = if at_start { start } else { end };
            let [dx, dy] = std::array::from_fn(|i| f64::from(point[i]) - center[i]);
            [-dy * curve.sweep.signum(), dx * curve.sweep.signum()]
        }
    };
    let length = x.hypot(y);
    [x / length, y / length]
}

fn ligaments(profile: &profile::Profile, minimum: i32, issues: &mut Vec<Issue>) {
    let contours: Vec<_> = profile.contours().collect();
    let margin = |index| {
        if (index == 0 && profile.outer_segments.is_some())
            || (index > 0 && profile.cutout_segments.contains_key(&(index - 1)))
        {
            profile.with_tessellation_margin(0.0)
        } else {
            0.0
        }
    };
    for (index, cutout) in contours.iter().enumerate().skip(1) {
        for (prior, other) in contours[..index].iter().enumerate() {
            let actual = profile::edges(cutout)
                .flat_map(|(a, b)| {
                    profile::edges(other)
                        .map(move |(c, d)| crate::geometry::segment_distance(a, b, c, d))
                })
                .fold(f64::INFINITY, f64::min)
                - margin(index)
                - margin(prior);
            if actual < f64::from(minimum) {
                let from = if prior == 0 {
                    "profile/outer".to_owned()
                } else {
                    format!("profile/cutout/{prior}")
                };
                issues.push(Issue {
                    code: "board_ligament",
                    items: vec![from, format!("profile/cutout/{index}")],
                    actual_um: actual.max(0.0).floor() as i32,
                    minimum_um: minimum,
                });
            }
        }
    }
}
