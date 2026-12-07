use crate::geometry::Issue;
use crate::model::{Board, Component, Rect, Side, placed_point};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Serialize)]
pub(crate) struct Courtyards<'a> {
    pub bounds: BTreeMap<&'a str, Rect>,
    pub missing: Vec<&'a str>,
    pub issues: Vec<Issue>,
}

pub(crate) fn courtyards(board: &Board) -> Courtyards<'_> {
    let mut result = Courtyards {
        bounds: BTreeMap::new(),
        missing: Vec::new(),
        issues: Vec::new(),
    };
    for (id, component) in &board.components {
        let rect = board
            .footprint(
                &component.part,
                component.library_revision,
                crate::parts::get,
            )
            .ok()
            .and_then(|part| part.geometry.courtyard);
        let Some(rect) = rect else {
            result.missing.push(id);
            continue;
        };
        let rect = transform_rect(rect, component);
        if board.outline.is_some_and(|outline| {
            (0..2).any(|axis| {
                rect.min[axis] < outline.min[axis] || rect.max[axis] > outline.max[axis]
            })
        }) {
            result.issues.push(issue(
                "courtyard_board_edge",
                vec![id.clone()],
                component.side,
            ));
        }
        for (&other, previous) in &result.bounds {
            if board.components[other].side == component.side
                && (0..2).all(|axis| {
                    rect.min[axis] < previous.max[axis] && previous.min[axis] < rect.max[axis]
                })
            {
                result.issues.push(issue(
                    "courtyard_overlap",
                    vec![other.into(), id.clone()],
                    component.side,
                ));
            }
        }
        result.bounds.insert(id, rect);
    }
    result
}

fn transform_rect(rect: Rect, component: &Component) -> Rect {
    let transform = |p| placed_point(p, component.at, component.rotation, component.side);
    let (a, b) = (transform(rect.min), transform(rect.max));
    Rect {
        min: std::array::from_fn(|axis| a[axis].min(b[axis])),
        max: std::array::from_fn(|axis| a[axis].max(b[axis])),
    }
}

fn issue(code: &'static str, items: Vec<String>, side: Side) -> Issue {
    Issue {
        code,
        net: None,
        items,
        at_um: None,
        side: Some(side),
        reason: None,
    }
}
