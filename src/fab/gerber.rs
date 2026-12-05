use super::{Frame, mm};
use crate::geometry;
use crate::model::{Board, Point, Rect, Side};
use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Clone, Copy)]
pub struct Stroke {
    pub a: Point,
    pub b: Point,
    pub width: i32,
}

pub fn copper(board: &Board, frame: Frame, side: Side) -> String {
    let strokes: Vec<_> = geometry::items(board)
        .into_iter()
        .map(|item| item.copper)
        .filter(|copper| copper.side.is_none() || copper.side == Some(side))
        .map(|copper| Stroke {
            a: copper.a,
            b: copper.b,
            width: (copper.radius * 2.0) as i32,
        })
        .collect();
    let function = match side {
        Side::Top => "Copper,L1,Top",
        Side::Bottom => "Copper,L2,Bot",
    };
    write(frame, function, "Positive", &strokes)
}

pub fn profile(outline: Rect, frame: Frame) -> String {
    let [left, top] = outline.min;
    let [right, bottom] = outline.max;
    let corners = [
        [left, bottom],
        outline.min,
        [right, top],
        outline.max,
        [left, bottom],
    ];
    let edges: Vec<_> = corners
        .windows(2)
        .map(|ends| Stroke {
            a: ends[0],
            b: ends[1],
            // The centerline defines the finished board edge.
            width: 100,
        })
        .collect();
    write(frame, "Profile,NP", "Positive", &edges)
}

pub fn mask(board: &Board, frame: Frame, side: Side) -> String {
    let openings: Vec<_> = board
        .components
        .values()
        .flat_map(|component| component.pads.values())
        .filter(|pad| pad.drill.is_some() || pad.side == side)
        .map(|pad| Stroke {
            a: pad.a,
            b: pad.b,
            width: pad.diameter,
        })
        .collect();
    let function = match side {
        Side::Top => "Soldermask,Top",
        Side::Bottom => "Soldermask,Bot",
    };
    write(frame, function, "Negative", &openings)
}

pub fn silk(board: &Board, frame: Frame, side: Side) -> Option<String> {
    let strokes: Vec<_> = board
        .silk
        .values()
        .filter(|line| line.side == side)
        .map(|line| Stroke {
            a: line.a,
            b: line.b,
            width: line.width,
        })
        .collect();
    let function = match side {
        Side::Top => "Legend,Top",
        Side::Bottom => "Legend,Bot",
    };
    (!strokes.is_empty()).then(|| write(frame, function, "Positive", &strokes))
}

fn write(frame: Frame, function: &str, polarity: &str, strokes: &[Stroke]) -> String {
    let mut output = format!(
        "%FSLAX43Y43*%\n%MOMM*%\n%TF.FileFunction,{function}*%\n%TF.FilePolarity,{polarity}*%\n%LPD*%\nG01*\n"
    );
    let mut apertures: BTreeMap<_, _> = strokes.iter().map(|stroke| (stroke.width, 0)).collect();
    for (index, (width, aperture)) in apertures.iter_mut().enumerate() {
        *aperture = index + 10;
        writeln!(output, "%ADD{aperture}C,{}*%", mm(i64::from(*width))).unwrap();
    }
    let mut active = None;
    for stroke in strokes {
        let aperture = apertures[&stroke.width];
        if active != Some(aperture) {
            writeln!(output, "D{aperture}*").unwrap();
            active = Some(aperture);
        }
        let [x, y] = frame.point(stroke.a);
        if stroke.a == stroke.b {
            writeln!(output, "X{x}Y{y}D03*").unwrap();
        } else {
            let [end_x, end_y] = frame.point(stroke.b);
            writeln!(output, "X{x}Y{y}D02*\nX{end_x}Y{end_y}D01*").unwrap();
        }
    }
    output.push_str("M02*\n");
    output
}
