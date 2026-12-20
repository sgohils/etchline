use crate::geometry::Item;
use crate::model::{Board, Point, Result, Track};
use crate::pairs::DifferentialPair;
use crate::route_edit::{adjacent_tracks, interior_attachment};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuningWindow {
    pub track: String,
    pub mate: String,
    pub leg: usize,
    pub endpoints_um: [Point; 2],
    pub outward: Point,
}

pub fn pair_tuning_windows(board: &Board, pair: &DifferentialPair) -> Result<Vec<TuningWindow>> {
    let terminals = pair
        .terminals
        .as_ref()
        .ok_or("pair tuning requires explicit terminals")?;
    terminals.validate(board, &pair.nets)?;
    let items = crate::geometry::items(board);
    let nets = pair.nets.each_ref().map(|net| {
        board
            .tracks
            .iter()
            .filter(|(_, track)| {
                board.same_electrical_net(&track.net, net)
                    && track.arc.is_none()
                    && track.taper_end_width_um.is_none()
            })
            .collect::<Vec<_>>()
    });
    let gap = board
        .copper_clearance(Some(&pair.nets[0]), Some(&pair.nets[1]))
        .max(f64::from(pair.spacing_um));
    let mut windows = Vec::new();
    for (leg, tracks) in nets.iter().enumerate() {
        for &(id, track) in tracks {
            if board.locked_copper.contains(&format!("track/{id}"))
                || anchored(board, &items, id, track)
            {
                continue;
            }
            for &(mate_id, mate) in &nets[1 - leg] {
                if let Some((endpoints_um, outward)) = parallel_window(track, mate, gap) {
                    windows.push(TuningWindow {
                        track: id.clone(),
                        mate: mate_id.clone(),
                        leg,
                        endpoints_um,
                        outward,
                    });
                }
            }
        }
    }
    Ok(windows)
}

fn anchored(board: &Board, items: &[Item<'_>], id: &str, track: &Track) -> bool {
    if [track.a, track.b]
        .into_iter()
        .any(|at| adjacent_tracks(board, id, track, at).nth(1).is_some())
        || interior_attachment(board, items, id, track)
    {
        return true;
    }
    let object = format!("track/{id}");
    items
        .iter()
        .filter(|piece| piece.id == object)
        .any(|piece| {
            items.iter().any(|other| {
                other.net_identity == piece.net_identity
                    && !other.id.starts_with("track/")
                    && piece.touches(other)
            })
        })
}

fn parallel_window(track: &Track, mate: &Track, gap: f64) -> Option<([Point; 2], Point)> {
    if track.layer != mate.layer {
        return None;
    }
    let delta =
        |track: &Track| std::array::from_fn::<_, 2, _>(|axis| track.b[axis] - track.a[axis]);
    let direction = delta(track).map(i32::signum);
    let [dx, dy] = delta(track);
    if (dx == 0 && dy == 0) || (dx != 0 && dy != 0 && dx.abs() != dy.abs()) {
        return None;
    }
    let [mx, my] = delta(mate);
    if i64::from(dx) * i64::from(my) != i64::from(dy) * i64::from(mx) {
        return None;
    }
    let offset: Point = std::array::from_fn(|axis| mate.a[axis] - track.a[axis]);
    let side = super::cross(direction, offset);
    let distance = f64::from(side.abs())
        / f64::from(direction[0] * direction[0] + direction[1] * direction[1]).sqrt();
    let pitch = (f64::from(track.width) + f64::from(mate.width)) / 2.0 + gap;
    if distance < pitch - 1e-7 || distance > pitch + std::f64::consts::SQRT_2 {
        return None;
    }
    let axis = usize::from(dx == 0);
    let low = track.a[axis]
        .min(track.b[axis])
        .max(mate.a[axis].min(mate.b[axis]));
    let high = track.a[axis]
        .max(track.b[axis])
        .min(mate.a[axis].max(mate.b[axis]));
    if high <= low {
        return None;
    }
    let point_at = |coordinate| {
        let step = (coordinate - track.a[axis]) * direction[axis];
        std::array::from_fn(|index| track.a[index] + step * direction[index])
    };
    let normal = [direction[1], -direction[0]].map(|coord| coord * side.signum());
    Some(([point_at(low), point_at(high)], normal))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::edit;
    use serde_json::{Value, json};

    pub(super) fn add(board: &mut Board, change: Value) {
        edit(
            board,
            serde_json::from_value(change).unwrap(),
            crate::parts::get,
        )
        .unwrap();
    }

    pub(super) fn two_parallel_tracks() -> Board {
        let mut board = super::super::tests::board();
        for (id, net, y) in [("p", "DP", 9.0), ("n", "DM", 9.5)] {
            add(
                &mut board,
                json!({"op":"track","id":id,"net":net,"side":"top",
                "from":[7,y],"to":[17,y],"width":0.25}),
            );
        }
        board
    }

    #[test]
    fn windows_exclude_lock_junctions_and_uncoupled_breakouts() {
        let mut board = two_parallel_tracks();
        add(
            &mut board,
            json!({"op":"track","id":"breakout","net":"DP","side":"top","from":[5,7],"to":[7,9],"width":0.25}),
        );
        let windows =
            |board: &Board| pair_tuning_windows(board, &board.differential_pairs["BUS"]).unwrap();
        assert_eq!(
            windows(&board)
                .iter()
                .map(|window| window.track.as_str())
                .collect::<Vec<_>>(),
            ["p", "n"]
        );
        add(
            &mut board,
            json!({"op":"lock_copper","objects":["track/n"]}),
        );
        assert_eq!(windows(&board).len(), 1);
        add(
            &mut board,
            json!({"op":"track","id":"branch","net":"DP","side":"top","from":[7,9],"to":[6,9],"width":0.25}),
        );
        assert!(windows(&board).is_empty());
    }
}
