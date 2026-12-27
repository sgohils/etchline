use super::{editable_track, routing_edit_check};
use crate::geometry::{Item, items};
use crate::model::{Board, Point, Result, Track, size, um};
use serde::Deserialize;

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Axis {
    X,
    Y,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShoveTrack {
    track: String,
    axis: Axis,
    coordinate_mm: f64,
    displacement_budget_mm: f64,
}

fn candidates(
    board: &Board,
    all: &[Item<'_>],
    track: &Track,
    id: &str,
    axis: usize,
    target: i32,
    ignore: Option<&str>,
) -> Vec<String> {
    let across = 1 - axis;
    let (minimum, maximum) = (
        track.a[across].min(track.b[across]),
        track.a[across].max(track.b[across]),
    );
    let (start, end) = (track.a[axis].min(target), track.a[axis].max(target));
    let point = |along: i32, other: i32| -> [f64; 2] {
        if axis == 0 {
            [f64::from(along), f64::from(other)]
        } else {
            [f64::from(other), f64::from(along)]
        }
    };
    let sweep = [
        point(start, minimum),
        point(end, minimum),
        point(end, maximum),
        point(start, maximum),
    ];
    let layer = board
        .copper_layer_names()
        .position(|layer| layer == track.layer.conductor_name())
        .expect("validated track layer");
    let layer = crate::geometry::CopperLayer::at(layer, board.inner_copper_layers.len() + 2);
    let mut blockers = all
        .iter()
        .filter_map(|item| {
            if item.id == id || ignore == Some(item.id.as_str()) {
                return None;
            }
            let land = item.copper_on_layer(layer)?;
            let same = item
                .net
                .is_some_and(|net| board.same_electrical_net(&track.net, net));
            let gap = crate::land::core_gap(&sweep, &land.core())
                - f64::from(track.width) / 2.0
                - land.radius;
            let required = board.copper_clearance(Some(&track.net), item.net);
            let blocks = if same {
                gap <= 1e-7
            } else {
                gap + 1e-7 < required
            };
            blocks.then(|| item.id.clone())
        })
        .collect::<Vec<_>>();
    blockers.sort();
    blockers.dedup();
    blockers
}

fn translated(track: &Track, axis: usize, coordinate: i32) -> Result<Track> {
    if coordinate.abs() > crate::model::LIMIT
        || track.arc.is_some()
        || track.a[axis] != track.b[axis]
    {
        return Err(
            "shove requires an axis-aligned straight track within the native board range".into(),
        );
    }
    let set = |mut point: Point| {
        point[axis] = coordinate;
        point
    };
    Ok(Track {
        a: set(track.a),
        b: set(track.b),
        ..track.clone()
    })
}

#[derive(serde::Serialize)]
pub(crate) struct Preview {
    pub(crate) moving: SegmentMove,
    pub(crate) displaced: SegmentMove,
    pub(crate) displacement_um: i32,
    pub(crate) budget_um: i32,
    pub(crate) required_clearance_um: f64,
}

#[derive(serde::Serialize)]
pub(crate) struct SegmentMove {
    track: String,
    before_um: [Point; 2],
    after_um: [Point; 2],
    width_um: i32,
}

impl SegmentMove {
    fn new(id: &str, before: &Track, after: &Track) -> Self {
        Self {
            track: id.into(),
            before_um: [before.a, before.b],
            after_um: [after.a, after.b],
            width_um: before.width,
        }
    }
}

impl ShoveTrack {
    fn candidate(&self, board: &Board) -> Result<(Board, Preview)> {
        let axis = match self.axis {
            Axis::X => 0,
            Axis::Y => 1,
        };
        let target = um(self.coordinate_mm)?;
        let limit = size(self.displacement_budget_mm)?;
        let driver = editable_track(board, &self.track)?;
        let track_id = format!("track/{}", self.track);
        let sign = (target - driver.a[axis]).signum();
        if sign == 0 {
            return Err(
                "shove requires a requested position different from the current track".into(),
            );
        }
        let translated_driver = translated(driver, axis, target)?;
        let all = items(board);
        let blocking = candidates(board, &all, driver, &track_id, axis, target, None);
        let [object] = blocking.as_slice() else {
            return Err("single-track shove requires exactly one blocking copper segment".into());
        };
        let key = object
            .strip_prefix("track/")
            .ok_or("the blocking copper is not a movable track")?;
        let obstacle = editable_track(board, key)?;
        if obstacle.layer != driver.layer
            || (obstacle.a[axis] - driver.a[axis]) * sign <= 0
            || board.same_electrical_net(&driver.net, &obstacle.net)
        {
            return Err(
                "the shove target must be forward on another net and the same conductor layer"
                    .into(),
            );
        }
        let clearance = board.copper_clearance(Some(&driver.net), Some(&obstacle.net));
        let offset = (clearance + f64::from(driver.width + obstacle.width) / 2.0).ceil() as i32;
        let destination = target + sign * offset;
        let displacement = (destination - obstacle.a[axis]) * sign;
        if displacement <= 0 {
            return Err("blocking segment cannot be displaced forward by this move".into());
        }
        if displacement > limit {
            return Err(format!(
                "shove of {object} requires {displacement} um, exceeding the {limit} um budget"
            )
            .into());
        }
        let translated_obstacle = translated(obstacle, axis, destination)?;
        let remaining = candidates(
            board,
            &all,
            obstacle,
            object,
            axis,
            destination,
            Some(&track_id),
        );
        if let Some(blocker) = remaining.first() {
            return Err(format!("shove of {object} would encounter {blocker}").into());
        }
        let preview = Preview {
            moving: SegmentMove::new(&self.track, driver, &translated_driver),
            displaced: SegmentMove::new(key, obstacle, &translated_obstacle),
            displacement_um: displacement,
            budget_um: limit,
            required_clearance_um: clearance,
        };
        let mut pending = board.clone();
        pending.tracks.insert(self.track.clone(), translated_driver);
        pending.tracks.insert(key.into(), translated_obstacle);
        pending.automatic_copper.remove(&track_id);
        pending.automatic_copper.remove(object);
        routing_edit_check(board, &pending)?;
        Ok((pending, preview))
    }

    pub(crate) fn preview(&self, board: &Board) -> Result<Preview> {
        self.candidate(board).map(|(_, preview)| preview)
    }

    pub(crate) fn put(&self, board: &mut Board) -> Result<()> {
        *board = self.candidate(board)?.0;
        Ok(())
    }
}
