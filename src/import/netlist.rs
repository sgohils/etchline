use super::{Plan, Preview};
use crate::model::{Edit, Result, id};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Netlist {
    version: u32,
    nets: Vec<Net>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Net {
    name: String,
    pins: Vec<String>,
}

pub(super) fn parse(source: &str) -> Result<Plan> {
    let input: Netlist = serde_json::from_str(source)?;
    if input.version != 1 || input.nets.is_empty() {
        return Err("expected a version 1 netlist with at least one net".into());
    }
    let mut plan = Plan {
        preview: Preview {
            units: None,
            ..Preview::default()
        },
        ..Plan::default()
    };
    let mut names = BTreeSet::new();
    let mut endpoints = BTreeSet::new();
    for Net { name, pins } in input.nets {
        id(&name)?;
        if !names.insert(name.clone()) || pins.is_empty() {
            return Err(format!("net {name} is repeated or has no pins").into());
        }
        for pin in &pins {
            let (reference, number) = pin.split_once('.').ok_or("use COMPONENT.PIN")?;
            id(reference)?;
            id(number)?;
            if !endpoints.insert(pin.clone()) {
                return Err(format!("pin {pin} is repeated in the netlist").into());
            }
        }
        plan.preview
            .objects
            .push(json!({"kind":"net","name":name,"pins":pins}));
        plan.edits.push(Edit::Connect {
            net: name,
            pads: pins,
        });
    }
    Ok(plan)
}
