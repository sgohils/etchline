use crate::model::{Board, Component, ComponentTransform, Point, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    before: String,
    after: String,
    #[serde(default)]
    pub(crate) evidence: bool,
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
        let record = |reference: &str, component: &Component| {
            component.pads.get(id).map(|pad| {
            json!({"id":format!("{reference}.{id}"),"board_um":crate::placement::pad_center(pad),
                "diameter_um":pad.diameter,"drill_um":pad.drill})
        })
        };
        pads.push(
            json!({"pad":id,"before_um":a.map(|p|p.0),"after_um":b.map(|p|p.0),
            "before_pad":record(&request.before,before),"after_pad":record(&request.after,after),
            "delta_um":delta,"displacement_um":displacement,"changed":a!=b}),
        );
    }
    let mirrored = before.side != after.side;
    let handedness = if mirrored { "mirrored" } else { "same" };
    let findings = if mirrored {
        vec![json!({"code":"footprint_handedness_changed",
            "before_side":before.side,"after_side":after.side})]
    } else {
        Vec::new()
    };
    Ok(
        json!({"revision":revision,"before":request.before,"after":request.after,
        "frame":"component_local","outcome":if equal && !mirrored {"equal"} else {"changed"},
        "handedness":handedness,"findings":findings,"pads":pads,
        "rule":"inverse_native_component_transform",
        "source_poses":{
            "before":{"part":before.part,"library_revision":before.library_revision,
                "origin_um":before.at,"rotation_mdeg":before.pose_rotation_mdeg(),"side":before.side},
            "after":{"part":after.part,"library_revision":after.library_revision,
                "origin_um":after.at,"rotation_mdeg":after.pose_rotation_mdeg(),"side":after.side}
        }}),
    )
}
