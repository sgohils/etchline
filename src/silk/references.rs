use super::{Align, Text, artwork, check};
use crate::geometry::Copper;
use crate::model::{Board, Component, Point, Rect, Side, SilkLine};
use serde::Serialize;

#[derive(Default, Serialize)]
pub(crate) struct ReferenceReport {
    pub generated: usize,
    pub preserved: usize,
    pub unplaced: Vec<Unplaced>,
}

#[derive(Serialize)]
pub(crate) struct Unplaced {
    reference: String,
    reason: &'static str,
}

pub(super) fn labels(text: &Text, reference: &str, side: Side) -> bool {
    text.side == side && (text.reference.as_deref() == Some(reference) || text.text == reference)
}

fn include(bounds: &mut Rect, a: Point, b: Point, radius: i32) {
    for axis in 0..2 {
        bounds.min[axis] = bounds.min[axis].min(a[axis].min(b[axis]) - radius);
        bounds.max[axis] = bounds.max[axis].max(a[axis].max(b[axis]) + radius);
    }
}

fn footprint_bounds(component: &Component) -> Rect {
    let mut bounds = Rect {
        min: component.at,
        max: component.at,
    };
    for pad in component.pads.values() {
        include(&mut bounds, pad.a, pad.b, (pad.diameter + 1) / 2);
    }
    bounds
}

fn candidates(footprint: Rect, strokes: &[SilkLine]) -> impl Iterator<Item = Point> {
    let mut ink = Rect {
        min: strokes[0].a,
        max: strokes[0].a,
    };
    for line in strokes {
        include(&mut ink, line.a, line.b, (line.width + 1) / 2);
    }
    let center: Point = std::array::from_fn(|i| {
        (footprint.min[i] + footprint.max[i] - ink.min[i] - ink.max[i]) / 2
    });
    [125, 500, 1000, 1800, 2800]
        .into_iter()
        .flat_map(move |gap| {
            [0, 450, -450, 900, -900]
                .into_iter()
                .flat_map(move |shift| {
                    [
                        [center[0] + shift, footprint.min[1] - ink.max[1] - gap],
                        [center[0] + shift, footprint.max[1] - ink.min[1] + gap],
                        [footprint.max[0] - ink.min[0] + gap, center[1] + shift],
                        [footprint.min[0] - ink.max[0] - gap, center[1] + shift],
                    ]
                })
        })
}

fn translated(line: &SilkLine, at: Point) -> SilkLine {
    let offset = |point: Point| std::array::from_fn(|i| point[i] + at[i]);
    SilkLine {
        a: offset(line.a),
        b: offset(line.b),
        ..line.clone()
    }
}

pub(crate) fn generate(board: &mut Board) -> ReferenceReport {
    board.silk_text.retain(|_, text| !text.automatic);
    let mut result = ReferenceReport::default();
    let rules = check::Rules::new(board);
    let mut ink: Vec<Copper> = artwork(board)
        .into_iter()
        .flat_map(|mark| mark.lines.into_iter().map(|line| check::extent(&line)))
        .collect();
    for (name, component) in &board.components {
        if board.silk_text.values().any(|text| {
            !text.automatic
                && (text.reference.as_deref() == Some(name) || labels(text, name, component.side))
        }) {
            result.preserved += 1;
            continue;
        }
        let mut reject = |reason| {
            result.unplaced.push(Unplaced {
                reference: name.clone(),
                reason,
            })
        };
        if board.outline.is_none() {
            reject("missing_outline");
            continue;
        }
        let key = if name.len() <= 60 {
            format!("ref-{name}")
        } else {
            name.clone()
        };
        if board.silk_text.contains_key(&key) || board.silk.contains_key(&key) {
            reject("id_in_use");
            continue;
        }
        let mut label = Text {
            text: name.clone(),
            at: [0, 0],
            side: component.side,
            rotation: component.rotation,
            rotation_mdeg: component.rotation_mdeg,
            height: 900,
            width: check::MIN_WIDTH,
            align: Align::Center,
            reference: Some(name.clone()),
            automatic: true,
        };
        let local = label.strokes();
        if let Some(at) = candidates(footprint_bounds(component), &local).find(|&at| {
            local.iter().all(|line| {
                let line = translated(line, at);
                let shape = check::extent(&line);
                rules.allows(&line)
                    && ink.iter().all(|&other| {
                        !shape.layers_overlap(&other)
                            || !shape.near(&other, 100.0)
                            || shape.gap(&other) >= 100.0 - 1e-7
                    })
            })
        }) {
            ink.extend(
                local
                    .iter()
                    .map(|line| check::extent(&translated(line, at))),
            );
            label.at = at;
            board.silk_text.insert(key, label);
            result.generated += 1;
        } else {
            reject("no_clear_position");
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Edit, edit};

    #[test]
    fn generation_respects_side_rotation_and_manual_replacement() {
        let mut board = Board::default();
        fn apply(board: &mut Board, json: &str) {
            edit(
                board,
                serde_json::from_str::<Edit>(json).unwrap(),
                crate::parts::get,
            )
            .unwrap();
        }
        for data in [
            r#"{"op":"outline","min":[0,0],"max":[20,12]}"#,
            r#"{"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[8,5],"rotation":90,"side":"bottom"}"#,
            r#"{"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[4,5],"rotation":0,"side":"top"}"#,
            r#"{"op":"silk_text","id":"manual","text":"J1","at":[4,1],"side":"top","rotation":0,"height":0.9,"width":0.15}"#,
        ] {
            apply(&mut board, data);
        }
        let report = generate(&mut board);
        assert_eq!(
            (report.generated, report.preserved, report.unplaced.len()),
            (1, 1, 0)
        );
        let label = &board.silk_text["ref-R1"];
        assert_eq!((label.side, label.rotation), (Side::Bottom, 90));
        let before = board.silk_text.clone();
        generate(&mut board);
        assert_eq!(board.silk_text, before);
        apply(
            &mut board,
            r#"{"op":"silk_text","id":"ref-R1","text":"R1","at":[16,3],"side":"bottom","rotation":180,"height":1,"width":0.15}"#,
        );
        let report = generate(&mut board);
        assert_eq!(
            (report.generated, report.preserved, report.unplaced.len()),
            (0, 2, 0)
        );
        let manual = &board.silk_text["ref-R1"];
        assert!(!manual.automatic);
        assert_eq!(manual.at, [16000, 3000]);
        assert_eq!(manual.reference.as_deref(), Some("R1"));
    }
}
