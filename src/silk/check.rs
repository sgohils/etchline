use super::Marking;
use crate::geometry::{Copper, Issue, hole_extent};
use crate::model::{Board, Point, Rect, Side, SilkLine};

pub(super) const MIN_WIDTH: i32 = 150;
const EDGE_GAP: f64 = 250.0;
const MASK_GAP: f64 = 100.0;

pub(crate) struct Opening {
    pub id: String,
    pub shape: Copper,
    drill: Option<i32>,
}

// This list is also used to emit solder mask. Routing vias are tented.
pub(crate) fn mask_openings(board: &Board, side: Side) -> impl Iterator<Item = Opening> {
    board
        .components
        .iter()
        .flat_map(move |(reference, component)| {
            component
                .pads
                .iter()
                .filter(move |(_, pad)| pad.drill.is_some() || pad.side == side)
                .map(move |(pin, pad)| Opening {
                    id: format!("{reference}.{pin}"),
                    shape: Copper {
                        a: pad.a,
                        b: pad.b,
                        radius: f64::from(pad.diameter) / 2.0,
                        side: Some(side),
                    },
                    drill: pad.drill,
                })
        })
        .chain(board.holes.iter().map(|(id, hole)| Opening {
            id: format!("hole/{id}"),
            shape: hole_extent(hole),
            drill: None,
        }))
}

pub(super) fn extent(line: &SilkLine) -> Copper {
    Copper {
        a: line.a,
        b: line.b,
        radius: f64::from(line.width) / 2.0,
        side: Some(line.side),
    }
}

fn beyond_edge(line: &SilkLine, outline: Rect) -> Option<Point> {
    [line.a, line.b].into_iter().find(|point| {
        (0..2).any(|i| {
            f64::from((point[i] - outline.min[i]).min(outline.max[i] - point[i]))
                < f64::from(line.width) / 2.0 + EDGE_GAP
        })
    })
}

fn near_opening(line: Copper, opening: &Opening) -> bool {
    let mut area = opening.shape;
    if let Some(drill) = opening.drill {
        area.radius = area.radius.max(f64::from(drill) / 2.0);
    }
    line.near(area, MASK_GAP) && line.gap(area) < MASK_GAP - 1e-7
}

pub(super) struct Rules {
    outline: Option<Rect>,
    top: Vec<Opening>,
    bottom: Vec<Opening>,
}

impl Rules {
    pub(super) fn new(board: &Board) -> Self {
        Self {
            outline: board.outline,
            top: mask_openings(board, Side::Top).collect(),
            bottom: mask_openings(board, Side::Bottom).collect(),
        }
    }

    fn openings(&self, side: Side) -> &[Opening] {
        match side {
            Side::Top => &self.top,
            Side::Bottom => &self.bottom,
        }
    }

    pub(super) fn allows(&self, line: &SilkLine) -> bool {
        self.outline
            .is_some_and(|outline| beyond_edge(line, outline).is_none())
            && self
                .openings(line.side)
                .iter()
                .all(|opening| !near_opening(extent(line), opening))
    }

    fn masks(&self, side: Side, strokes: &[SilkLine]) -> impl Iterator<Item = (&Opening, Point)> {
        self.openings(side).iter().filter_map(move |opening| {
            strokes
                .iter()
                .find(|line| near_opening(extent(line), opening))
                .map(|line| (opening, line.a))
        })
    }
}

pub(crate) fn issues(board: &Board, artwork: &[Marking<'_>]) -> Vec<Issue> {
    if artwork.is_empty() {
        return Vec::new();
    }
    let rules = Rules::new(board);
    let mut issues = Vec::new();
    for mark in artwork {
        let Some(first) = mark.lines.first() else {
            continue;
        };
        let mut add = |code, at, other: Option<&str>| {
            let items = std::iter::once(mark.id)
                .chain(other)
                .map(str::to_owned)
                .collect();
            issues.push(Issue {
                reason: None,
                code,
                net: None,
                items,
                at_um: Some(at),
                side: Some(first.side),
            });
        };
        if first.width < MIN_WIDTH {
            add("silk_width", first.a, None);
        }
        if let Some(outline) = rules.outline
            && let Some(at) = mark
                .lines
                .iter()
                .find_map(|line| beyond_edge(line, outline))
        {
            add("silk_board_edge", at, None);
        }
        for (opening, at) in rules.masks(first.side, &mark.lines) {
            add("silk_mask_clearance", at, Some(&opening.id));
        }
    }
    issues
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Edit, edit};

    #[test]
    fn checks_only_exposed_openings_on_the_strokes_side() {
        let mut board = Board::default();
        for input in [
            r#"{"op":"outline","min":[0,0],"max":[20,12]}"#,
            r#"{"op":"place","id":"C1","part":"C-0805","library_revision":1,"at":[8,5],"rotation":0,"side":"top"}"#,
            r#"{"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[5,5],"rotation":0,"side":"top"}"#,
            r#"{"op":"hole","id":"H","at":[15,7],"diameter":1}"#,
            r#"{"op":"silk_line","id":"back_clear","side":"bottom","from":[7.05,5],"to":[8.95,5],"width":0.15}"#,
            r#"{"op":"silk_line","id":"front_pad","side":"top","from":[7.05,5],"to":[8.95,5],"width":0.15}"#,
            r#"{"op":"silk_line","id":"back_hole","side":"bottom","from":[15,7],"to":[16,7],"width":0.2}"#,
            r#"{"op":"silk_line","id":"back_plated","side":"bottom","from":[5,5],"to":[5,5],"width":0.23}"#,
            r#"{"op":"silk_text","id":"edge","text":"L","at":[0.25,2],"side":"top","rotation":0,"height":0.7,"width":0.1}"#,
        ] {
            edit(
                &mut board,
                serde_json::from_str::<Edit>(input).unwrap(),
                crate::parts::get,
            )
            .unwrap();
        }
        let issues = issues(&board, &crate::silk::artwork(&board));
        assert_eq!(issues.len(), 6);
        let contains = |code, item, side, at| {
            issues.iter().any(|issue| {
                issue.code == code
                    && issue.items[0] == item
                    && issue.side == Some(side)
                    && issue.at_um == Some(at)
            })
        };
        assert!(contains("silk_width", "edge", Side::Top, [250, 2000]));
        assert!(contains("silk_board_edge", "edge", Side::Top, [250, 2000]));
        assert!(contains(
            "silk_mask_clearance",
            "back_hole",
            Side::Bottom,
            [15000, 7000]
        ));
        assert!(contains(
            "silk_mask_clearance",
            "back_plated",
            Side::Bottom,
            [5000, 5000]
        ));
        assert!(contains(
            "silk_mask_clearance",
            "front_pad",
            Side::Top,
            [7050, 5000]
        ));
        assert!(issues.iter().all(|issue| issue.items[0] != "back_clear"));
    }
}
