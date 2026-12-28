use crate::model::{Board, Component, ComponentTransform, Point, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    before: String,
    after: String,
}

fn contact(component: &Component, pad: &str) -> Result<Option<(Point, i32, Option<i32>)>> {
    component
        .pads
        .get(pad)
        .map(|pad| {
            let transform = ComponentTransform::from_component(component);
            let center = transform.local_point(crate::placement::pad_center(pad))?;
            Ok((center, pad.diameter, pad.drill))
        })
        .transpose()
}

pub(crate) fn report(board: &Board, revision: u64, request: &Request) -> Result<Value> {
    let before = board
        .components
        .get(&request.before)
        .ok_or("unknown baseline footprint reference")?;
    let after = board
        .components
        .get(&request.after)
        .ok_or("unknown candidate footprint reference")?;
    let identifiers: BTreeSet<_> = before.pads.keys().chain(after.pads.keys()).collect();
    let mut pads = Vec::new();
    let mut equal = true;
    for id in identifiers {
        let a = contact(before, id)?;
        let b = contact(after, id)?;
        let delta = a.zip(b).map(|(a, b)| [b.0[0] - a.0[0], b.0[1] - a.0[1]]);
        let displacement = delta.map(|[x, y]| f64::from(x).hypot(f64::from(y)).round() as u64);
        equal &= a == b;
        pads.push(
            json!({"pad":id,"before_um":a.map(|p|p.0),"after_um":b.map(|p|p.0),
            "delta_um":delta,"displacement_um":displacement,"changed":a!=b}),
        );
    }
    Ok(
        json!({"revision":revision,"before":request.before,"after":request.after,
        "frame":"component_local","outcome":if equal {"equal"} else {"changed"},"pads":pads}),
    )
}
