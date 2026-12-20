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
    let Some(minimum) = board.dfm_rules.minimum_hole_web_um else {
        return;
    };
    let drilled = drills(board, items);
    for (index, first) in drilled.iter().enumerate() {
        for second in &drilled[..index] {
            if first.slot
                || second.slot
                || !first.shape.layers_overlap(&second.shape)
                || !first.shape.near(&second.shape, f64::from(minimum))
            {
                continue;
            }
            let actual = first.shape.gap(&second.shape);
            if actual < f64::from(minimum) {
                issues.push(Issue {
                    code: "hole_web",
                    items: super::ordered_openings(&first.id, &second.id),
                    actual_um: actual.round() as i32,
                    minimum_um: minimum,
                });
            }
        }
    }
}
