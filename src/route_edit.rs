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
