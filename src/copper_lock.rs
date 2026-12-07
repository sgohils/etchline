use crate::geometry::items;
use crate::model::{Board, Result};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Serialize)]
pub(crate) struct ClearReport {
    pub net: String,
    pub retained: Vec<String>,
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
    Ok(())
}

pub(crate) fn clear(board: &mut Board, net: String) -> Result<ClearReport> {
    if !board.stale_routes.contains(&net) {
        board.require_net(&net)?;
    }
    let mut retained = Vec::new();
    let mut keep = |kind: &str, id: &str, object_net: &str| {
        if object_net != net {
            return true;
        }
        let object = format!("{kind}/{id}");
        if board.locked_copper.contains(&object) {
            retained.push(object);
            return true;
        }
        false
    };
    board
        .tracks
        .retain(|id, track| keep("track", id, &track.net));
    board.vias.retain(|id, via| keep("via", id, &via.net));
    board.stale_routes.remove(&net);
    Ok(ClearReport { net, retained })
}

pub(crate) fn on_net(board: &Board, net: &str) -> BTreeSet<String> {
    items(board)
        .into_iter()
        .filter(|item| item.net == Some(net) && board.locked_copper.contains(&item.id))
        .map(|item| item.id)
        .collect()
}
