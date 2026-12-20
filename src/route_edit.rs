use crate::model::{Board, Point, Result, Side, Track, TrackLayer, point};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TrackPoint {
    track: String,
    at: [f64; 2],
}

fn track_on_point(track: &Track, at: Point) -> bool {
    if let Some(arc) = &track.arc {
        at == track.a
            || at == track.b
            || crate::profile::circular_arc(track.a, arc.mid, track.b)
                .is_ok_and(|arc| arc.contains_interior_point(at))
    } else {
        crate::geometry::point_distance(at, track.a, track.b) < 1e-7
    }
}

fn layer_name(layer: &TrackLayer) -> &str {
    match layer {
        TrackLayer::Outer { side: Side::Top } => "top",
        TrackLayer::Outer { side: Side::Bottom } => "bottom",
        TrackLayer::Inner { layer } => layer,
    }
}

fn local_via(board: &Board, first: &Track, second: &Track, at: Point) -> Option<String> {
    let index = |name| board.copper_layer_names().position(|layer| layer == name);
    let first_index = index(layer_name(&first.layer))?;
    let second_index = index(layer_name(&second.layer))?;
    board.vias.iter().find_map(|(id, via)| {
        let covers = via.span.as_ref().is_none_or(|span| {
            span.indices(&board.inner_copper_layers)
                .is_ok_and(|(first, last)| {
                    let range = first..=last;
                    range.contains(&first_index) && range.contains(&second_index)
                })
        });
        (via.at == at && covers && board.same_electrical_net(&first.net, &via.net))
            .then(|| id.clone())
    })
}

pub(crate) fn neighbors(board: &Board, revision: u64, query: TrackPoint) -> Result<Value> {
    let at = point(query.at)?;
    let selected = board
        .tracks
        .get(&query.track)
        .ok_or_else(|| format!("unknown track {}", query.track))?;
    if !track_on_point(selected, at) {
        return Err("selection does not lie on the track centerline".into());
    }
    let neighbors: Vec<_> = board
        .tracks
        .iter()
        .filter(|(id, track)| **id != query.track && track_on_point(track, at))
        .map(|(id, track)| {
            let layer_match = selected.layer == track.layer;
            let same_net = board.same_electrical_net(&selected.net, &track.net);
            let via = if same_net && !layer_match {
                local_via(board, selected, track, at)
            } else {
                None
            };
            let relationship = if same_net && (layer_match || via.is_some()) {
                "junction"
            } else if layer_match {
                "foreign_copper"
            } else {
                "crossing"
            };
            let mut entry = json!({"track":id,"net":track.net,"layer":layer_name(&track.layer),
                "relationship":relationship,"endpoint":at==track.a||at==track.b});
            if let Some(via) = via {
                entry["via"] = json!(via);
            }
            entry
        })
        .collect();
    Ok(
        json!({"revision":revision,"track":query.track,"at_um":at,"layer":layer_name(&selected.layer),
        "neighbors":neighbors}),
    )
}

struct Projection {
    at_um: [f64; 2],
    split_at_um: Point,
    fraction: f64,
    distance_um: f64,
}

fn selection_mm_to_um(at: [f64; 2]) -> Result<[f64; 2]> {
    let native = at.map(|value| value * 1000.0);
    if native
        .into_iter()
        .any(|value| !value.is_finite() || value.abs() > f64::from(crate::model::LIMIT))
    {
        return Err("selection is outside the native coordinate range".into());
    }
    Ok(native)
}

fn project_segment(track: &Track, at: [f64; 2]) -> Result<Projection> {
    let delta = [track.b[0] - track.a[0], track.b[1] - track.a[1]];
    let vector = delta.map(f64::from);
    let relative = std::array::from_fn::<_, 2, _>(|i| at[i] - f64::from(track.a[i]));
    let length2 = vector[0] * vector[0] + vector[1] * vector[1];
    if length2 == 0.0 {
        return Err("cannot project onto a zero-length track".into());
    }
    let fraction = ((vector[0] * relative[0] + vector[1] * relative[1]) / length2).clamp(0.0, 1.0);
    let at_um = std::array::from_fn(|i| f64::from(track.a[i]) + vector[i] * fraction);

    // The GCD is the number of equal intervals with both coordinates on the native grid.
    let [mut steps, mut remainder] = delta.map(i32::abs);
    while remainder != 0 {
        (steps, remainder) = (remainder, steps % remainder);
    }
    let step = (fraction * f64::from(steps)).round() as i32;
    let split_at_um = std::array::from_fn(|i| track.a[i] + delta[i] / steps * step);
    let distance_um = (at_um[0] - at[0]).hypot(at_um[1] - at[1]);
    Ok(Projection {
        at_um,
        split_at_um,
        fraction,
        distance_um,
    })
}

pub(crate) fn pick(board: &Board, revision: u64, query: TrackPoint) -> Result<Value> {
    let at = selection_mm_to_um(query.at)?;
    let track = board
        .tracks
        .get(&query.track)
        .ok_or_else(|| format!("unknown track {}", query.track))?;
    let projected = if let Some(arc) = &track.arc {
        let (projected, fraction) =
            crate::profile::circular_arc(track.a, arc.mid, track.b)?.project(at)?;
        Projection {
            at_um: projected,
            split_at_um: projected.map(|v| v.round() as i32),
            fraction,
            distance_um: (projected[0] - at[0]).hypot(projected[1] - at[1]),
        }
    } else {
        project_segment(track, at)?
    };
    Ok(
        json!({"revision":revision,"track":query.track,"layer":layer_name(&track.layer),
            "projected_um":projected.at_um,"split_at_um":projected.split_at_um,
            "fraction":projected.fraction,"distance_um":projected.distance_um
        }),
    )
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplitTrack {
    track: String,
    new_id: String,
    at: [f64; 2],
}

impl SplitTrack {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        crate::model::id(&self.new_id)?;
        let original = board
            .tracks
            .get(&self.track)
            .ok_or_else(|| format!("unknown track {}", self.track))?;
        if board.tracks.contains_key(&self.new_id) {
            return Err(format!("duplicate track {}", self.new_id).into());
        }
        let object = format!("track/{}", self.track);
        if board.locked_copper.contains(&object) {
            return Err(format!("unlock {object} before splitting it").into());
        }
        if original.arc.is_some() {
            return Err("split_track currently requires a straight track".into());
        }
        let projected = project_segment(original, selection_mm_to_um(self.at)?)?;
        if projected.distance_um > f64::from(original.width) / 2.0 {
            return Err("split selection is outside the track copper".into());
        }
        let split = projected.split_at_um;
        if split == original.a || split == original.b {
            return Err("split requires an interior track grid point".into());
        }
        let first = Track {
            b: split,
            ..original.clone()
        };
        let second = Track {
            a: split,
            ..original.clone()
        };
        board.tracks.insert(self.track, first);
        board.tracks.insert(self.new_id, second);
        // An explicit copper edit is manual from this revision onward.
        board.automatic_copper.remove(&object);
        Ok(())
    }
}
