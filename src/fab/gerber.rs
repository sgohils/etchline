use super::{Frame, mm};
use crate::apertures::Opening;
use crate::geometry::{self, Copper, Item};
use crate::model::{Board, Point, Rect, Side};
use crate::pour::Fill;
use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Clone, Copy)]
struct Stroke {
    a: Point,
    b: Point,
    width: i32,
}

pub fn copper(board: &Board, frame: Frame, side: Side) -> String {
    let items = geometry::items(board);
    let fill = board
        .pour
        .as_ref()
        .filter(|pour| pour.layer == side)
        .and_then(|_| crate::pour::fill_items(board, &items));
    copper_layer(&items, frame, side, fill.as_ref())
}

pub(crate) fn copper_layer(
    items: &[Item<'_>],
    frame: Frame,
    side: Side,
    fill: Option<&Fill>,
) -> String {
    let shapes = items
        .iter()
        .map(|item| item.copper)
        .filter(|copper| copper.side.is_none() || copper.side == Some(side));
    let function = match side {
        Side::Top => "Copper,L1,Top",
        Side::Bottom => "Copper,L2,Bot",
    };
    let fill = fill
        .into_iter()
        .flat_map(|fill| &fill.regions)
        .flat_map(|region| region.gerber_regions.iter().map(Vec::as_slice));
    write_shapes(frame, function, "Positive", shapes, fill)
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

pub(super) fn polygonal_profile(profile: &crate::profile::Profile, frame: Frame) -> String {
    let edges: Vec<_> = profile
        .contours()
        .flat_map(crate::profile::edges)
        .map(|(a, b)| Stroke { a, b, width: 100 })
        .collect();
    write(frame, "Profile,NP", "Positive", &edges)
}

pub fn mask(board: &Board, frame: Frame, side: Side) -> String {
    let function = match side {
        Side::Top => "Soldermask,Top",
        Side::Bottom => "Soldermask,Bot",
    };
    let openings = crate::apertures::mask(board, side).map(|opening| opening.shape);
    write_shapes(frame, function, "Negative", openings, [])
}

pub(super) fn paste(openings: &[Opening], frame: Frame, side: Side) -> String {
    let function = match side {
        Side::Top => "Paste,Top",
        Side::Bottom => "Paste,Bot",
    };
    write_shapes(
        frame,
        function,
        "Positive",
        openings.iter().map(|opening| opening.shape),
        [],
    )
}

fn write_shapes<'a>(
    frame: Frame,
    function: &str,
    polarity: &str,
    shapes: impl IntoIterator<Item = Copper>,
    extra: impl IntoIterator<Item = &'a [Point]>,
) -> String {
    let mut strokes = Vec::new();
    let mut regions = Vec::new();
    for shape in shapes {
        if let Some(contour) = shape.contour() {
            regions.push(contour);
        } else {
            strokes.push(Stroke {
                a: shape.a,
                b: shape.b,
                width: (shape.radius * 2.0) as i32,
            });
        }
    }
    let mut output = write(frame, function, polarity, &strokes);
    let mut extra = extra.into_iter().peekable();
    if !regions.is_empty() || extra.peek().is_some() {
        output.truncate(output.len() - "M02*\n".len());
        if strokes.is_empty() {
            // Region edges ignore the aperture diameter, but the file still selects a tool.
            output.push_str("%ADD10C,0.100*%\nD10*\n");
        }
        let mut append = |contour: &[Point]| {
            let [x, y] = frame.point(contour[0]).map(|um| um * 1000);
            writeln!(output, "G36*\nX{x}Y{y}D02*").unwrap();
            for &point in contour.iter().skip(1).chain(&contour[..1]) {
                let [x, y] = frame.point(point).map(|um| um * 1000);
                writeln!(output, "X{x}Y{y}D01*").unwrap();
            }
            output.push_str("G37*\n");
        };
        regions.iter().map(Vec::as_slice).for_each(&mut append);
        extra.for_each(append);
        output.push_str("M02*\n");
    }
    output
}

pub fn silk(board: &Board, frame: Frame, side: Side) -> Option<String> {
    silk_layer(&crate::silk::artwork(board), frame, side)
}

pub(crate) fn silk_layer(
    artwork: &[crate::silk::Marking<'_>],
    frame: Frame,
    side: Side,
) -> Option<String> {
    let strokes: Vec<_> = artwork
        .iter()
        .flat_map(|mark| &mark.lines)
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
        "%FSLAX46Y46*%\n%MOMM*%\n%TF.FileFunction,{function}*%\n%TF.FilePolarity,{polarity}*%\n%LPD*%\nG01*\n"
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
        let [x, y] = frame.point(stroke.a).map(|um| um * 1000);
        if stroke.a == stroke.b {
            writeln!(output, "X{x}Y{y}D03*").unwrap();
        } else {
            let [end_x, end_y] = frame.point(stroke.b).map(|um| um * 1000);
            writeln!(output, "X{x}Y{y}D02*\nX{end_x}Y{end_y}D01*").unwrap();
        }
    }
    output.push_str("M02*\n");
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Edit, edit};
    use crate::parts;

    #[test]
    fn x2_emits_exact_strokes_and_flashes_with_sorted_apertures() {
        let output = write(
            Frame {
                origin: [-100, 400],
            },
            "Copper,L1,Top",
            "Positive",
            &[
                Stroke {
                    a: [-101, 401],
                    b: [1000, 0],
                    width: 601,
                },
                Stroke {
                    a: [5, 7],
                    b: [5, 7],
                    width: 350,
                },
            ],
        );
        assert!(output.starts_with("%FSLAX46Y46*%\n%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%"));
        assert!(output.contains("%ADD10C,0.350*%\n%ADD11C,0.601*%"));
        assert!(output.ends_with(
            "D11*\nX-1000Y-1000D02*\nX1100000Y400000D01*\nD10*\nX105000Y393000D03*\nM02*\n"
        ));
    }

    #[test]
    fn profile_and_silk_share_the_same_unmirrored_frame() {
        let mut board = Board::default();
        for data in [
            r#"{"op":"outline","min":[-1,2],"max":[5,6]}"#,
            r#"{"op":"silk_line","id":"mark","side":"bottom","from":[0,4],"to":[1,4],"width":0.2}"#,
        ] {
            edit(
                &mut board,
                serde_json::from_str::<Edit>(data).unwrap(),
                parts::get,
            )
            .unwrap();
        }
        let frame = Frame::new(board.outline);
        assert!(profile(board.outline.unwrap(), frame).contains(
            "X0Y0D02*\nX0Y4000000D01*\nX0Y4000000D02*\nX6000000Y4000000D01*\nX6000000Y4000000D02*\nX6000000Y0D01*\nX6000000Y0D02*\nX0Y0D01*"
        ));
        assert!(silk(&board, frame, Side::Top).is_none());
        let bottom = silk(&board, frame, Side::Bottom).unwrap();
        assert!(bottom.contains("%TF.FileFunction,Legend,Bot*%"));
        assert!(bottom.contains("X1000000Y2000000D02*\nX2000000Y2000000D01*"));
    }
}
