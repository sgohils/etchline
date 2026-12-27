use super::{Frame, mm};
use crate::apertures::Opening;
use crate::geometry::{self, Copper, CopperLayer, Item};
use crate::model::{Board, Point, Rect, Result, Side};
use crate::pour::Fill;
use crate::profile::{Profile, Segment, circular_arc};
use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GerberPolarityInventory {
    pub dark_operations: usize,
    pub clear_operations: usize,
}

/// Count drawn and flashed operations by explicit Gerber layer polarity.
/// Drill records are not Gerber drawing operations and are never counted.
pub fn polarity_inventory(source: &str) -> Result<GerberPolarityInventory> {
    let mut polarity = None;
    let mut inventory = GerberPolarityInventory::default();
    for token in source.split(|ch: char| ch.is_whitespace()) {
        match token {
            "%LPD*%" => polarity = Some(true),
            "%LPC*%" => polarity = Some(false),
            _ if token.ends_with("D01*") || token.ends_with("D03*") => match polarity {
                Some(true) => inventory.dark_operations += 1,
                Some(false) => inventory.clear_operations += 1,
                None => return Err("Gerber operation precedes a polarity declaration".into()),
            },
            _ => {}
        }
    }
    Ok(inventory)
}

/// Validate the supported 4.6 X/Y absolute coordinate declaration and metric
/// units before a local artwork comparison begins.
pub fn validate_coordinate_format(source: &str) -> Result<()> {
    let format_count = source.matches("%FSLAX46Y46*%").count();
    let units_count = source.matches("%MOMM*%").count();
    if format_count != 1 {
        return Err(
            "Gerber must declare exactly one supported 4.6 absolute coordinate format".into(),
        );
    }
    if units_count != 1 {
        return Err("Gerber must declare exactly one metric unit mode".into());
    }
    let format_at = source.find("%FSLAX46Y46*%").unwrap();
    let units_at = source.find("%MOMM*%").unwrap();
    let first_operation = source.find("D01*").or_else(|| source.find("D03*"));
    if format_at > units_at || first_operation.is_some_and(|at| format_at > at || units_at > at) {
        return Err("Gerber coordinate declarations must precede artwork operations".into());
    }
    Ok(())
}

pub fn file_function(source: &str) -> Result<String> {
    let values = source
        .lines()
        .filter_map(|line| line.strip_prefix("%TF.FileFunction,")?.strip_suffix("*%"))
        .collect::<Vec<_>>();
    if values.len() != 1 || values[0].trim().is_empty() {
        return Err("Gerber must declare exactly one nonempty file-function attribute".into());
    }
    Ok(values[0].to_owned())
}

pub fn validate_file_function(source: &str, expected: &str) -> Result<()> {
    let actual = file_function(source)?;
    if actual != expected {
        return Err(
            format!("Gerber file-function mismatch: expected {expected}, found {actual}").into(),
        );
    }
    Ok(())
}

/// Reconstruct the swept bounds of a Gerber circular interpolation from its
/// current start, encoded endpoint, I/J center offset, and direction.
pub fn reconstruct_arc_bounds(
    start_um: Point,
    end_um: Point,
    center_offset_um: Point,
    clockwise: bool,
) -> Result<Rect> {
    use std::f64::consts::TAU;
    let center = [
        f64::from(start_um[0]) + f64::from(center_offset_um[0]),
        f64::from(start_um[1]) + f64::from(center_offset_um[1]),
    ];
    let start_angle =
        (f64::from(start_um[1]) - center[1]).atan2(f64::from(start_um[0]) - center[0]);
    let end_angle = (f64::from(end_um[1]) - center[1]).atan2(f64::from(end_um[0]) - center[0]);
    let radius =
        (f64::from(center_offset_um[0]).powi(2) + f64::from(center_offset_um[1]).powi(2)).sqrt();
    if radius == 0.0 {
        return Err("Gerber arc center cannot equal its start point".into());
    }
    let sweep = if start_um == end_um {
        TAU
    } else if clockwise {
        (start_angle - end_angle).rem_euclid(TAU)
    } else {
        (end_angle - start_angle).rem_euclid(TAU)
    };
    let mut points = vec![start_um, end_um];
    for angle in [
        0.0,
        std::f64::consts::FRAC_PI_2,
        std::f64::consts::PI,
        3.0 * std::f64::consts::FRAC_PI_2,
    ] {
        let traveled = if clockwise {
            (start_angle - angle).rem_euclid(TAU)
        } else {
            (angle - start_angle).rem_euclid(TAU)
        };
        if traveled <= sweep + 1e-10 {
            points.push([
                (center[0] + radius * angle.cos()).round() as i32,
                (center[1] + radius * angle.sin()).round() as i32,
            ]);
        }
    }
    Ok(Rect {
        min: [
            points.iter().map(|p| p[0]).min().unwrap(),
            points.iter().map(|p| p[1]).min().unwrap(),
        ],
        max: [
            points.iter().map(|p| p[0]).max().unwrap(),
            points.iter().map(|p| p[1]).max().unwrap(),
        ],
    })
}

#[derive(Clone, Copy)]
struct Stroke {
    a: Point,
    b: Point,
    width: i32,
}

#[derive(Clone, Copy)]
struct ArcStroke {
    start: Point,
    mid: Point,
    end: Point,
    width: i32,
}

pub(crate) fn filled_region_artwork(
    board: &Board,
    frame: Frame,
    layer: CopperLayer,
    fill: &Fill,
) -> String {
    let (ordinal, role) = match layer {
        CopperLayer::Top => (1, "Top"),
        CopperLayer::Bottom => (board.inner_copper_layers.len() + 2, "Bot"),
        CopperLayer::Inner(index) => (index + 2, "Inr"),
    };
    let function = format!("Copper,L{ordinal},{role}");
    let contours = fill
        .regions
        .iter()
        .flat_map(|region| region.gerber_regions.iter().map(Vec::as_slice));
    write_shapes(frame, &function, "Positive", [], contours)
}

pub(crate) fn read_filled_regions(source: &str, frame: Frame) -> Result<Vec<Vec<Point>>> {
    const LIMIT: usize = 1_048_576;
    if source.len() > LIMIT {
        return Err(format!("Gerber region review is limited to {LIMIT} bytes").into());
    }
    validate_coordinate_format(source)?;
    let mut result = Vec::new();
    let mut current: Option<Vec<Point>> = None;
    let mut linear = false;
    let mut dark = false;
    for line in source
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        match line {
            "G36*" if current.is_none() && linear && dark => current = Some(Vec::new()),
            "G37*" => {
                let mut contour = current
                    .take()
                    .ok_or("Gerber closes a region that never opened")?;
                if contour.len() < 4 || contour.pop() != contour.first().copied() {
                    return Err(
                        "Gerber region requires a closed contour of at least three vertices".into(),
                    );
                }
                result.push(contour);
            }
            "G36*" => return Err("expected one active dark linear Gerber region".into()),
            _ if current.is_some() => {
                let contour = current.as_mut().expect("region is active");
                let opcode = if contour.is_empty() { "D02*" } else { "D01*" };
                let (x, y) = line
                    .strip_prefix('X')
                    .and_then(|cmd| cmd.strip_suffix(opcode))
                    .and_then(|coords| coords.split_once('Y'))
                    .ok_or("unsupported coordinate or interpolation in Gerber region")?;
                let [x, y] = [x.parse::<i64>()?, y.parse::<i64>()?];
                if x % 1000 != 0 || y % 1000 != 0 {
                    return Err("Gerber region must align to the native micrometer grid".into());
                }
                let x = i64::from(frame.origin[0])
                    .checked_add(x / 1000)
                    .ok_or("Gerber X coordinate overflow")?;
                let y = i64::from(frame.origin[1])
                    .checked_sub(y / 1000)
                    .ok_or("Gerber Y coordinate overflow")?;
                contour.push([i32::try_from(x)?, i32::try_from(y)?]);
            }
            "G01*" => linear = true,
            "G02*" | "G03*" => linear = false,
            "%LPD*%" => dark = true,
            "%LPC*%" => dark = false,
            _ => {}
        }
    }
    if current.is_some() || result.is_empty() {
        return Err("Gerber region data is empty or has an open region".into());
    }
    Ok(result)
}

pub fn copper(board: &Board, frame: Frame, side: Side) -> Result<String> {
    let items = geometry::items(board);
    let fills = crate::pour::FillSnapshot::evaluate(board, &items);
    let (layer, ordinal) = match side {
        Side::Top => (CopperLayer::Top, 1),
        Side::Bottom => (CopperLayer::Bottom, board.inner_copper_layers.len() + 2),
    };
    copper_layer(
        board,
        &items,
        frame,
        layer,
        ordinal,
        fills.on_copper_layer(layer),
    )
}

pub(crate) fn copper_layer(
    board: &Board,
    items: &[Item<'_>],
    frame: Frame,
    layer: CopperLayer,
    ordinal: usize,
    fill: Option<&Fill>,
) -> Result<String> {
    let arcs: Vec<_> = board
        .tracks
        .iter()
        .filter_map(|(id, track)| {
            let belongs = match &track.layer {
                crate::model::TrackLayer::Outer { side } => match layer {
                    CopperLayer::Top => *side == Side::Top,
                    CopperLayer::Bottom => *side == Side::Bottom,
                    CopperLayer::Inner(_) => false,
                },
                crate::model::TrackLayer::Inner { layer: name } => {
                    matches!(layer, CopperLayer::Inner(index) if board.inner_copper_layers.get(index) == Some(name))
                }
            };
            let arc = track.arc.as_ref()?;
            belongs.then_some((id, ArcStroke {
                start: track.a,
                mid: arc.mid,
                end: track.b,
                width: track.width,
            }))
        })
        .collect();
    for (_, arc) in &arcs {
        circular_arc(arc.start, arc.mid, arc.end)?;
        let [i, j] = center_offset_nm(arc.start, arc.mid, arc.end).ok_or(ARC_CENTER_ERROR)?;
        if i.unsigned_abs() > GERBER_FIXED_MAX || j.unsigned_abs() > GERBER_FIXED_MAX {
            return Err(ARC_CENTER_ERROR.into());
        }
    }
    let shapes = items
        .iter()
        .filter(|item| !arcs.iter().any(|(id, _)| item.id == format!("track/{id}")))
        .filter_map(|item| item.copper_on_layer(layer))
        .cloned();
    let role = match layer {
        CopperLayer::Top => "Top",
        CopperLayer::Bottom => "Bot",
        CopperLayer::Inner(_) => "Inr",
    };
    let function = format!("Copper,L{ordinal},{role}");
    let fill = fill
        .into_iter()
        .flat_map(|fill| &fill.regions)
        .flat_map(|region| region.gerber_regions.iter().map(Vec::as_slice));
    Ok(write_shapes_with_arcs(
        frame,
        &function,
        "Positive",
        shapes,
        fill,
        arcs.iter().map(|(_, arc)| *arc),
    ))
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

pub(super) fn panel_profile(outline: Rect, channels: &[[Point; 2]], tool_um: i32) -> String {
    let mut strokes: Vec<_> = crate::profile::edges(&crate::pour::polygon::corners(outline))
        .map(|(a, b)| Stroke { a, b, width: 100 })
        .collect();
    strokes.extend(channels.iter().map(|&[a, b]| Stroke {
        a,
        b,
        width: tool_um,
    }));
    write(Frame { origin: [0, 0] }, "Profile,NP", "Positive", &strokes)
}

pub(super) fn polygonal_profile(profile: &Profile, frame: Frame) -> String {
    let edges: Vec<_> = profile
        .contours()
        .flat_map(crate::profile::edges)
        .map(|(a, b)| Stroke { a, b, width: 100 })
        .collect();
    write(frame, "Profile,NP", "Positive", &edges)
}

const GERBER_FIXED_MAX: u64 = 9_999_999_999;
const ARC_CENTER_ERROR: &str =
    "Gerber circular arc center cannot be faithfully quantized to the 4.6 coordinate format";

// The native arc parameters are grid integers. Check center representability
// separately so writing an artifact cannot change the persisted tessellation.
fn center_offset_nm(start: Point, mid: Point, end: Point) -> Option<[i64; 2]> {
    let offset = |point: Point| {
        std::array::from_fn::<_, 2, _>(|i| i128::from(point[i]) - i128::from(start[i]))
    };
    let [mx, my] = offset(mid);
    let [ex, ey] = offset(end);
    let denominator = 2 * (mx * ey - my * ex);
    if denominator == 0 {
        return None;
    }
    let m2 = mx * mx + my * my;
    let e2 = ex * ex + ey * ey;
    let numerators = [m2 * ey - my * e2, mx * e2 - m2 * ex];
    let mut center = [0; 2];
    for (value, numerator) in center.iter_mut().zip(numerators) {
        let numerator = numerator * 1000;
        if numerator % denominator != 0 {
            return None;
        }
        *value = i64::try_from(numerator / denominator).ok()?;
    }
    Some(center)
}

fn fixed_point(frame: Frame, point: Point) -> [i64; 2] {
    frame.point(point).map(|um| um * 1000)
}

fn emit_move(output: &mut String, linear: &mut bool, frame: Frame, point: Point) {
    if !*linear {
        output.push_str("G01*\n");
        *linear = true;
    }
    let [x, y] = fixed_point(frame, point);
    writeln!(output, "X{x}Y{y}D02*").unwrap();
}

pub(super) fn arc_profile(profile: &Profile, frame: Frame) -> Result<String> {
    let mut output = String::from(
        "%FSLAX46Y46*%\n%MOMM*%\n%TF.FileFunction,Profile,NP*%\n%TF.FilePolarity,Positive*%\n%LPD*%\nG01*\n",
    );
    writeln!(output, "%ADD10C,{}*%", mm(100)).unwrap();
    output.push_str("D10*\nG75*\n");
    let mut linear = true;
    for segments in profile.segment_contours() {
        for segment in segments {
            match segment {
                Segment::Line { start, end } => {
                    emit_move(&mut output, &mut linear, frame, start);
                    let [end_x, end_y] = fixed_point(frame, end);
                    writeln!(output, "X{end_x}Y{end_y}D01*").unwrap();
                }
                Segment::Arc { start, mid, end } => {
                    let arc = circular_arc(start, mid, end)?;
                    let offset = center_offset_nm(start, mid, end).ok_or(ARC_CENTER_ERROR)?;
                    let i = offset[0];
                    let j = offset[1].checked_neg().ok_or(ARC_CENTER_ERROR)?;
                    if i.unsigned_abs() > GERBER_FIXED_MAX || j.unsigned_abs() > GERBER_FIXED_MAX {
                        return Err(ARC_CENTER_ERROR.into());
                    }
                    emit_move(&mut output, &mut linear, frame, start);
                    output.push_str(if arc.sweep > 0.0 { "G02*\n" } else { "G03*\n" });
                    linear = false;
                    let [end_x, end_y] = fixed_point(frame, end);
                    writeln!(output, "X{end_x}Y{end_y}I{i}J{j}D01*").unwrap();
                }
            }
        }
    }
    output.push_str("M02*\n");
    Ok(output)
}

pub fn mask(board: &Board, frame: Frame, side: Side) -> String {
    let function = match side {
        Side::Top => "Soldermask,Top",
        Side::Bottom => "Soldermask,Bot",
    };
    let openings = crate::apertures::mask(board, side).map(|opening| opening.shape);
    write_shapes(frame, function, "Negative", openings, [])
}

pub(super) fn paste(
    openings: &[Opening],
    frame: Frame,
    side: Side,
) -> crate::model::Result<String> {
    let function = match side {
        Side::Top => "Paste,Top",
        Side::Bottom => "Paste,Bot",
    };
    let mut plotted = Vec::new();
    for shape in openings
        .iter()
        .filter_map(|opening| opening.window_regions.as_ref())
        .flatten()
    {
        plotted.extend(crate::pour::polygon::gerber_regions(shape)?);
    }
    Ok(write_shapes(
        frame,
        function,
        "Positive",
        openings
            .iter()
            .filter(|opening| opening.window_regions.is_none())
            .map(|opening| opening.shape.clone()),
        plotted.iter().map(Vec::as_slice),
    ))
}

fn write_shapes<'a>(
    frame: Frame,
    function: &str,
    polarity: &str,
    shapes: impl IntoIterator<Item = Copper>,
    extra: impl IntoIterator<Item = &'a [Point]>,
) -> String {
    write_shapes_with_arcs(frame, function, polarity, shapes, extra, [])
}

fn write_shapes_with_arcs<'a>(
    frame: Frame,
    function: &str,
    polarity: &str,
    shapes: impl IntoIterator<Item = Copper>,
    extra: impl IntoIterator<Item = &'a [Point]>,
    arcs: impl IntoIterator<Item = ArcStroke>,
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
    let arcs: Vec<_> = arcs.into_iter().collect();
    if arcs.is_empty() {
        let mut output = write(frame, function, polarity, &strokes);
        append_regions(&mut output, frame, regions, extra, strokes.is_empty());
        return output;
    }
    let mut widths: BTreeMap<i32, usize> = strokes
        .iter()
        .map(|stroke| (stroke.width, 0))
        .chain(arcs.iter().map(|arc| (arc.width, 0)))
        .collect();
    let mut output = format!(
        "%FSLAX46Y46*%\n%MOMM*%\n%TF.FileFunction,{function}*%\n%TF.FilePolarity,{polarity}*%\n%LPD*%\nG01*\n"
    );
    for (index, (width, aperture)) in widths.iter_mut().enumerate() {
        *aperture = index + 10;
        writeln!(output, "%ADD{aperture}C,{}*%", mm(i64::from(*width))).unwrap();
    }
    let mut active = None;
    for stroke in &strokes {
        let aperture = widths[&stroke.width];
        if active != Some(aperture) {
            writeln!(output, "D{aperture}*").unwrap();
            active = Some(aperture);
        }
        let [x, y] = fixed_point(frame, stroke.a);
        if stroke.a == stroke.b {
            writeln!(output, "X{x}Y{y}D03*").unwrap();
        } else {
            let [end_x, end_y] = fixed_point(frame, stroke.b);
            writeln!(output, "X{x}Y{y}D02*\nX{end_x}Y{end_y}D01*").unwrap();
        }
    }
    output.push_str("G75*\n");
    for arc in arcs {
        let geometry = circular_arc(arc.start, arc.mid, arc.end)
            .expect("saved arc track geometry is validated");
        let [i, j] = center_offset_nm(arc.start, arc.mid, arc.end)
            .expect("arc center was checked before serialization");
        let j = j
            .checked_neg()
            .expect("arc center offset was range checked");
        let aperture = widths[&arc.width];
        if active != Some(aperture) {
            writeln!(output, "D{aperture}*").unwrap();
            active = Some(aperture);
        }
        let [x, y] = fixed_point(frame, arc.start);
        writeln!(output, "X{x}Y{y}D02*").unwrap();
        output.push_str(if geometry.sweep < 0.0 {
            "G02*\n"
        } else {
            "G03*\n"
        });
        let [end_x, end_y] = fixed_point(frame, arc.end);
        writeln!(output, "X{end_x}Y{end_y}I{i}J{j}D01*").unwrap();
    }
    output.push_str("G01*\nM02*\n");
    append_regions(&mut output, frame, regions, extra, false);
    output
}

fn append_regions<'a>(
    output: &mut String,
    frame: Frame,
    regions: Vec<Vec<Point>>,
    extra: impl IntoIterator<Item = &'a [Point]>,
    needs_tool: bool,
) {
    let mut extra = extra.into_iter().peekable();
    if !regions.is_empty() || extra.peek().is_some() {
        output.truncate(output.len() - "M02*\n".len());
        if needs_tool {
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
    use crate::model::{Edit, Track, TrackArc, TrackLayer, edit};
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

    #[test]
    fn copper_arc_uses_native_gerber_interpolation_with_exact_center() {
        use gerber_parser::gerber_types::{
            Command, Coordinates, DCode, FunctionCode, GCode, InterpolationMode, Operation,
        };
        use std::io::BufReader;

        let mut board = Board {
            outline: Some(Rect {
                min: [0, 0],
                max: [20_000, 20_000],
            }),
            ..Board::default()
        };
        board.tracks.insert(
            "arc".into(),
            Track {
                taper_end_width_um: None,
                a: [5_000, 10_000],
                b: [15_000, 10_000],
                arc: Some(TrackArc {
                    mid: [10_000, 15_000],
                }),
                layer: TrackLayer::Outer { side: Side::Top },
                width: 200,
                net: "N".into(),
            },
        );
        board.tracks.insert(
            "reverse".into(),
            Track {
                taper_end_width_um: None,
                a: [5_000, 10_000],
                b: [15_000, 10_000],
                arc: Some(TrackArc {
                    mid: [10_000, 5_000],
                }),
                layer: TrackLayer::Outer { side: Side::Top },
                width: 300,
                net: "N".into(),
            },
        );
        let bytes = copper(&board, Frame::new(board.outline), Side::Top).unwrap();
        let parsed = gerber_parser::parse(BufReader::new(bytes.as_bytes())).unwrap();
        assert!(parsed.errors().is_empty(), "{:?}", parsed.errors());
        assert!(
            parsed.commands().iter().any(|command| matches!(
                command,
                Command::FunctionCode(FunctionCode::GCode(GCode::InterpolationMode(
                    InterpolationMode::ClockwiseCircular
                )))
            )),
            "{}\n{:?}",
            bytes,
            parsed.commands()
        );
        assert!(
            parsed.commands().iter().any(|command| matches!(
                command,
                Command::FunctionCode(FunctionCode::GCode(GCode::InterpolationMode(
                    InterpolationMode::CounterclockwiseCircular
                )))
            )),
            "{}\n{:?}",
            bytes,
            parsed.commands()
        );
        assert!(parsed.commands().iter().any(|command| matches!(
            command,
            Command::FunctionCode(FunctionCode::DCode(DCode::Operation(
                Operation::Interpolate(Some(Coordinates { .. }), Some(_offset))
            )))
        )));
        assert!(bytes.contains("%ADD10C,0.200*%"));
        assert!(bytes.contains("X15000000Y10000000I5000000J0D01*"));

        let unrepresentable = Track {
            taper_end_width_um: None,
            a: [0, 0],
            b: [1_000, 3_000],
            arc: Some(TrackArc { mid: [2_000, 0] }),
            layer: TrackLayer::Outer { side: Side::Top },
            width: 200,
            net: "N".into(),
        };
        board.tracks.insert("bad-center".into(), unrepresentable);
        assert!(
            copper(&board, Frame::new(board.outline), Side::Top)
                .unwrap_err()
                .to_string()
                .contains("cannot be faithfully quantized")
        );
    }
}
