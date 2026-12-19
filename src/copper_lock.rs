use crate::geometry::{Connectivity, items};
use crate::model::{Board, Result};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Serialize)]
pub(crate) struct ClearReport {
    pub net: String,
    pub retained: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct DetachedPad {
    pub component: String,
    pub pad: String,
    pub net: String,
    pub locked_objects: Vec<String>,
}

fn object(board: &Board, object: &str) -> Result<()> {
    let exists = object.split_once('/').is_some_and(|(kind, id)| match kind {
        "track" => board.tracks.contains_key(id),
        "via" => board.vias.contains_key(id),
        _ => false,
    });
    if exists {
        Ok(())
    } else {
        Err(format!("unknown copper object {object}; use track/ID or via/ID").into())
    }
}

pub(crate) fn set(board: &mut Board, objects: Vec<String>, lock: bool) -> Result<()> {
    if objects.is_empty() {
        return Err("provide at least one copper object".into());
    }
    for id in &objects {
        object(board, id)?;
    }
    if lock {
        board.locked_copper.extend(objects);
    } else {
        for id in objects {
            board.locked_copper.remove(&id);
        }
    }
    Ok(())
}

pub(crate) fn delete(board: &mut Board, id: &str) -> Result<()> {
    object(board, id)?;
    if board.locked_copper.contains(id) {
        return Err(format!("unlock {id} before deleting or replacing it").into());
    }
    if let Some(track) = id.strip_prefix("track/") {
        board.tracks.remove(track);
    } else if let Some(via) = id.strip_prefix("via/") {
        board.vias.remove(via);
    }
    board.automatic_copper.remove(id);
    Ok(())
}

pub(crate) fn clear(board: &mut Board, net: String) -> Result<ClearReport> {
    clear_for_route(board, net, true)
}

pub(crate) fn clear_for_route(board: &mut Board, net: String, manual: bool) -> Result<ClearReport> {
    if !board.stale_routes.contains(&net) {
        board.require_net(&net)?;
    }
    let group = board.resolved_net_group(&net);
    let mut retained = Vec::new();
    let mut keep = |kind: &str, id: &str, object_net: &str| {
        if !group.contains(object_net) {
            return true;
        }
        let object = format!("{kind}/{id}");
        if board.locked_copper.contains(&object)
            || (!manual && !board.automatic_copper.contains(&object))
        {
            retained.push(object);
            return true;
        }
        board.automatic_copper.remove(&object);
        false
    };
    board
        .tracks
        .retain(|id, track| keep("track", id, &track.net));
    board.vias.retain(|id, via| keep("via", id, &via.net));
    for member in group {
        board.stale_routes.remove(&member);
    }
    Ok(ClearReport { net, retained })
}

pub(crate) fn detached(before: &Board, after: &Board) -> Vec<DetachedPad> {
    if before.locked_copper.is_empty() {
        return Vec::new();
    }
    let old = items(before);
    let new = items(after);
    let old_fill = crate::pour::FillSnapshot::evaluate(before, &old);
    let new_fill = crate::pour::FillSnapshot::evaluate(after, &new);
    let old_connectivity = Connectivity::with_fill(&old, old_fill.primary());
    let new_connectivity = Connectivity::with_fill(&new, new_fill.primary());
    // A move preserves the item inventory and ordering (pad names and copper IDs).
    let locked: Vec<_> = old
        .iter()
        .enumerate()
        .filter(|(_, item)| before.locked_copper.contains(&item.id))
        .collect();
    old.iter()
        .enumerate()
        .filter_map(|(index, pad)| {
            let net = pad.net?;
            let (component, _) = pad.id.split_once('.')?;
            let locked_objects: Vec<_> = locked
                .iter()
                .filter(|(i, _)| {
                    old_connectivity.root(*i) == old_connectivity.root(index)
                        && new_connectivity.root(*i) != new_connectivity.root(index)
                })
                .map(|(_, item)| item.id.clone())
                .collect();
            (!locked_objects.is_empty()).then(|| DetachedPad {
                component: component.into(),
                pad: pad.id.clone(),
                net: net.into(),
                locked_objects,
            })
        })
        .collect()
}

pub(crate) fn on_net(board: &Board, net: &str) -> BTreeSet<String> {
    let identity = board.resolved_net_names().get(net).cloned();
    items(board)
        .into_iter()
        .filter(|item| item.net_identity == identity && board.locked_copper.contains(&item.id))
        .map(|item| item.id)
        .collect()
}
