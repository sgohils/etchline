use crate::model::{Board, Result, id};
use std::collections::BTreeSet;

pub(crate) fn set(board: &mut Board, name: String, members: BTreeSet<String>) -> Result<()> {
    id(&name)?;
    let mut candidate = board.clone();
    if members.is_empty() {
        candidate.placement_groups.remove(&name);
    } else {
        candidate.placement_groups.insert(name, members);
    }
    validate(&candidate)?;
    *board = candidate;
    Ok(())
}

pub(crate) fn validate(board: &Board) -> Result<()> {
    let mut owned = BTreeSet::new();
    for (name, members) in &board.placement_groups {
        id(name)?;
        if !(2..=128).contains(&members.len()) {
            return Err("placement groups require 2 to 128 placed components".into());
        }
        for component in members {
            if !board.components.contains_key(component) {
                return Err(format!("unknown placed component {component} in group {name}").into());
            }
            if !owned.insert(component) {
                return Err(format!(
                    "component {component} is already assigned to a placement group"
                )
                .into());
            }
        }
    }
    Ok(())
}
