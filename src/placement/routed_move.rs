use crate::model::{Board, Point, Result, Track};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn land_pads(board: &Board, component: &str) -> Vec<(String, Point)> {
    let footprint = &board.components[component];
    footprint
        .pads
        .iter()
        .filter(|(id, _)| !footprint.mechanical_pads.contains(*id))
        .map(|(id, pad)| (format!("{component}.{id}"), super::pad_center(pad)))
        .collect()
}

pub(super) fn adjustment_plan(
    before: &Board,
    after: &Board,
    component: &str,
) -> Result<BTreeMap<String, Track>> {
    let pads = land_pads(before, component);
    let new_pads: BTreeMap<_, _> = land_pads(after, component).into_iter().collect();
    let copper_before = crate::geometry::items(before);
    let copper_after = crate::geometry::items(after);
    let mut adjusted = BTreeMap::new();
    for (id, track) in &before.tracks {
        let layer = crate::route_edit::physical_layer(before, &track.layer);
        let point = |old: Point| -> Result<Point> {
            let mut matches = pads.iter().filter(|(pad, center)| {
                *center == old
                    && copper_before.iter().any(|item| {
                        item.id == *pad
                            && item
                                .net
                                .is_some_and(|net| before.same_electrical_net(net, &track.net))
                            && item
                                .copper_on_layer(layer)
                                .is_some_and(|land| land.signed_distance(old) <= 1e-7)
                    })
            });
            let Some((pad, _)) = matches.next() else {
                return Ok(old);
            };
            let new = new_pads[pad];
            if old == new {
                return Ok(old);
            }
            if matches.next().is_some()
                || crate::route_edit::adjacent_tracks(before, id, track, old)
                    .next()
                    .is_some()
                || copper_before.iter().any(|item| {
                    item.id != *pad
                        && !item.id.starts_with("track/")
                        && item
                            .net
                            .is_some_and(|net| before.same_electrical_net(net, &track.net))
                        && item
                            .copper_on_layer(layer)
                            .is_some_and(|land| land.signed_distance(old) <= 1e-7)
                })
            {
                return Err(
                    format!("track/{id} has more than one contact at its moving endpoint").into(),
                );
            }
            if !copper_after.iter().any(|item| {
                item.id == *pad
                    && item
                        .copper_on_layer(layer)
                        .is_some_and(|land| land.signed_distance(new) <= 1e-7)
            }) {
                return Err(format!("pad {pad} stops reaching the layer of track/{id}").into());
            }
            Ok(new)
        };
        let (a, b) = (point(track.a)?, point(track.b)?);
        if (a, b) == (track.a, track.b) {
            continue;
        }
        if before.locked_copper.contains(&format!("track/{id}"))
            || track.arc.is_some()
            || track.taper_end_width_um.is_some()
            || a == b
        {
            return Err(
                format!("cannot adjust locked, curved, tapered or collapsed track/{id}").into(),
            );
        }
        adjusted.insert(
            id.clone(),
            Track {
                a,
                b,
                ..track.clone()
            },
        );
    }
    Ok(adjusted)
}

pub(super) fn routed_preview(before: &Board, after: &Board, component: &str) -> Result<Board> {
    let mut preview = after.clone();
    preview
        .tracks
        .extend(adjustment_plan(before, after, component)?);
    Ok(preview)
}

pub(crate) fn preview(before: &Board, after: &Board, component: &str) -> Result<Value> {
    let plan = adjustment_plan(before, after, component)?;
    Ok(json!(
        plan.iter()
            .map(|(id, track)| {
                let original = &before.tracks[id];
                json!({"track":id,"net":track.net,"before_um":[original.a,original.b],
            "after_um":[track.a,track.b],"length_before_um":original.centerline_length_um(),
            "length_after_um":track.centerline_length_um()})
            })
            .collect::<Vec<_>>()
    ))
}

pub(super) fn apply(
    before: &Board,
    after: &mut Board,
    component: &str,
    affected: &std::collections::BTreeSet<String>,
) -> Result<Vec<String>> {
    let plan = adjustment_plan(before, after, component)?;
    let changed: Vec<_> = plan.keys().map(|id| format!("track/{id}")).collect();
    for (id, track) in plan {
        after.automatic_copper.remove(&format!("track/{id}"));
        after.tracks.insert(id, track);
    }
    let earlier = crate::ratsnest::Ratsnest::new(before);
    let later = crate::ratsnest::Ratsnest::new(after);
    for net in earlier.nets().keys() {
        let old = earlier.net(net);
        let new = later.net(net);
        if old.groups != new.groups || old.missing_pads != new.missing_pads {
            return Err(format!("measured move would change routed connectivity on {net}").into());
        }
    }
    for net in affected {
        if !before.stale_routes.contains(net) {
            after.stale_routes.remove(net);
        }
    }
    crate::route_edit::routing_edit_check(before, after)?;
    Ok(changed)
}
