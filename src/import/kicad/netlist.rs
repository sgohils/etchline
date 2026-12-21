use super::{atom, field, nets::native_names, sexpr};
use crate::import::Plan;
use crate::model::{Board, Edit, Result, id};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub(in crate::import) fn parse(text: &str, reserved: BTreeSet<String>) -> Result<Plan> {
    let root = sexpr::parse(text)?;
    if root.tag() != Some("export") {
        return Err("expected a KiCad S-expression netlist (export root)".into());
    }
    let mut plan = Plan {
        lookup_pad_numbers: true,
        ..Plan::default()
    };
    let mut source = BTreeMap::new();
    let mut used = BTreeSet::new();
    for net in &field(&root, "nets")?[1..] {
        if net.tag() != Some("net") {
            return Err("unexpected element in KiCad nets".into());
        }
        let name = atom(field(net, "name")?, 1)?;
        if name.is_empty() {
            return Err("KiCad net name must be nonempty".into());
        }
        let mut endpoints = Vec::new();
        for entry in net
            .list()?
            .iter()
            .filter(|entry| entry.tag() == Some("node"))
        {
            let reference = atom(field(entry, "ref")?, 1)?;
            let pin = atom(field(entry, "pin")?, 1)?;
            id(reference)?;
            if pin.is_empty() || pin.len() > 128 {
                return Err(format!("invalid KiCad pin on {reference}").into());
            }
            let endpoint = format!("{reference}.{pin}");
            if !used.insert(endpoint.clone()) {
                return Err(format!("pin {endpoint} is repeated in the KiCad netlist").into());
            }
            endpoints.push(endpoint);
        }
        if endpoints.is_empty() || source.insert(name, endpoints).is_some() {
            return Err(format!("KiCad net {name:?} repeats or has no nodes").into());
        }
    }
    if source.is_empty() {
        return Err("KiCad netlist has no nets".into());
    }
    let aliases = native_names(
        source.keys().map(|name| (*name).to_owned()).collect(),
        reserved,
    );
    plan.preview.net_aliases = aliases.clone();
    for (original, pins) in source {
        let name = aliases[original].clone();
        if name != original {
            plan.preview
                .omissions
                .push(format!("net {original:?} renamed to {name}"));
        }
        plan.preview
            .objects
            .push(json!({"kind":"net","source":original,"name":name,"pins":pins}));
        plan.edits.push(Edit::Connect {
            net: name,
            pads: pins,
        });
    }
    Ok(plan)
}

pub(in crate::import) fn map_pin(board: &Board, endpoint: &str) -> Vec<String> {
    let Some((reference, number)) = endpoint.split_once('.') else {
        return Vec::new();
    };
    let part = board
        .components
        .get(reference)
        .map(|component| (component.part.as_str(), component.library_revision))
        .or_else(|| {
            board
                .unplaced
                .get(reference)
                .map(|part| (part.part.as_str(), part.library_revision))
        });
    let Some(footprint) = part.and_then(|(part, rev)| board.local_footprint(part, rev)) else {
        return Vec::new();
    };
    footprint
        .geometry
        .pad_numbers
        .iter()
        .filter(|(pin, original)| {
            original.as_str() == number && !footprint.geometry.mechanical_pads.contains(*pin)
        })
        .map(|(pin, _)| format!("{reference}.{pin}"))
        .collect()
}
