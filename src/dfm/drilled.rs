use super::Issue;
use crate::geometry::{self, Copper, Item};
use crate::model::Board;

struct Drill {
    id: String,
    shape: Copper,
    slot: bool,
}

fn drills(board: &Board, items: &[Item<'_>]) -> Vec<Drill> {
    let plated = items.iter().filter_map(|item| {
        Some(Drill {
            id: item.id.clone(),
            shape: item.bore()?,
            slot: item.slot.is_some(),
        })
    });
    plated
        .chain(board.holes.iter().map(|(id, hole)| Drill {
            id: format!("hole/{id}"),
            shape: geometry::hole_extent(hole),
            slot: hole.slot.is_some(),
        }))
        .collect()
}

pub(super) fn evaluate(board: &Board, items: &[Item<'_>], issues: &mut Vec<Issue>) {
    let rules = &board.dfm_rules;
    let check_webs = rules.minimum_hole_web_um.is_some()
        || rules.minimum_slot_to_hole_web_um.is_some()
        || rules.minimum_slot_web_um.is_some();
    let setback = rules.minimum_drill_profile_setback_um.zip(board.outline);
    if !check_webs && setback.is_none() {
        return;
    }
    let drilled = drills(board, items);
    if let Some((minimum, bounds)) = setback {
        for drill in &drilled {
            let actual = geometry::edge_clearance(&drill.shape, bounds, board.profile.as_ref());
            if actual < f64::from(minimum) {
                issues.push(Issue {
                    code: "drill_to_profile",
                    items: vec![drill.id.clone()],
                    actual_um: actual.floor() as i32,
                    minimum_um: minimum,
                });
            }
        }
    }
    if !check_webs {
        return;
    }
    for (index, first) in drilled.iter().enumerate() {
        for second in &drilled[..index] {
            let (rule, code) = match (first.slot, second.slot) {
                (false, false) => (rules.minimum_hole_web_um, "hole_web"),
                (true, true) => (rules.minimum_slot_web_um, "slot_web"),
                _ => (rules.minimum_slot_to_hole_web_um, "slot_to_hole_web"),
            };
            let Some(minimum) = rule else {
                continue;
            };
            if !first.shape.layers_overlap(&second.shape)
                || !first.shape.near(&second.shape, f64::from(minimum))
            {
                continue;
            }
            let actual = first.shape.gap(&second.shape);
            if actual < f64::from(minimum) {
                issues.push(Issue {
                    code,
                    items: super::ordered_openings(&first.id, &second.id),
                    actual_um: actual.round() as i32,
                    minimum_um: minimum,
                });
            }
        }
    }
}
