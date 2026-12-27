use super::{Frame, drills, preview, publish};
use crate::geometry;
use crate::model::{Board, Point, Result, Side};
use std::fmt::Write;
use std::path::Path;

pub(crate) mod diff;

fn mm(um: f64) -> f64 {
    um / 1000.0
}

pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

fn contour_path(
    path: &mut String,
    contour: &[Point],
    at: impl Fn(Point) -> [f64; 2],
) -> Result<()> {
    for (i, &p) in contour.iter().enumerate() {
        let [x, y] = at(p);
        let verb = if i == 0 { 'M' } else { 'L' };
        write!(path, "{verb} {x} {y} ")?;
    }
    path.push_str("Z ");
    Ok(())
}

fn profile(
    svg: &mut String,
    board: &Board,
    at: impl Fn(Point) -> [f64; 2],
    mirrored: bool,
) -> Result<bool> {
    let Some(profile) = &board.profile else {
        return Ok(false);
    };
    let mut path = String::new();
    if profile.has_arcs() {
        for segments in profile.segment_contours() {
            use crate::profile::{Segment, circular_arc};
            let [x, y] = at(segments[0].start());
            write!(path, "M {x} {y} ")?;
            for segment in segments {
                let [x, y] = at(segment.end());
                match segment {
                    Segment::Line { .. } => write!(path, "L {x} {y} ")?,
                    Segment::Arc { start, mid, end } => {
                        let arc = circular_arc(start, mid, end)?;
                        let radius = mm(arc.radius);
                        let large = u8::from(arc.sweep.abs() > std::f64::consts::PI);
                        let sweep = u8::from((arc.sweep > 0.0) ^ mirrored);
                        write!(path, "A {radius} {radius} 0 {large} {sweep} {x} {y} ")?;
                    }
                }
            }
            path.push_str("Z ");
        }
    } else {
        for contour in profile.contours() {
            contour_path(&mut path, contour, &at)?;
        }
    }
    let background = preview::hex(preview::BOARD);
    let edge = preview::hex(preview::EDGE);
    writeln!(
        svg,
        r#"<path id="outline" d="{path}" fill="{background}" fill-rule="evenodd" stroke="{edge}" stroke-width="0.24"/>"#
    )?;
    writeln!(
        svg,
        r##"<defs><clipPath id="board-clip"><path d="{path}" clip-rule="evenodd"/></clipPath></defs>
<g clip-path="url(#board-clip)">"##
    )?;
    Ok(true)
}

fn keepouts(
    svg: &mut String,
    board: &Board,
    selected_layer: Option<&str>,
    at: impl Fn(Point) -> [f64; 2],
) -> Result<()> {
    let visible = board
        .keepouts
        .iter()
        .filter(|(_, keepout)| selected_layer.is_none_or(|layer| keepout.includes_layer(layer)));
    // Legacy rectangle-only views did not draw a keepout overlay.
    if !visible
        .clone()
        .any(|(_, keepout)| !keepout.is_rectangle() || keepout.layer_names().is_some())
    {
        return Ok(());
    }
    writeln!(
        svg,
        r##"<defs><pattern id="keepout-hatch" width="0.5" height="0.5" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><line x1="0" y1="0" x2="0" y2="0.5" stroke="#956465" stroke-width="0.1"/></pattern></defs>"##
    )?;
    writeln!(
        svg,
        r##"<g id="keepouts" fill="url(#keepout-hatch)" stroke="#956465" stroke-width="0.05">"##
    )?;
    for (id, keepout) in visible {
        let mut d = String::new();
        for contour in keepout.contours() {
            contour_path(&mut d, &contour, &at)?;
        }
        writeln!(
            svg,
            r#"<path data-item="keepout/{}" d="{}" fill-rule="evenodd"/>"#,
            escape(id),
            d.trim_end()
        )?;
    }
    svg.push_str("</g>\n");
    Ok(())
}

pub(crate) fn save_apertures(
    board: &Board,
    path: &Path,
    side: Side,
    layer: &str,
    openings: impl IntoIterator<Item = crate::apertures::Opening>,
) -> Result<()> {
    let frame = Frame::new(board)?;
    let view = preview::View {
        outline: frame.outline,
        side: Some(side),
        inner: None,
    };
    let face = match side {
        Side::Top => "top",
        Side::Bottom => "bottom",
    };
    let [width, height] = frame.size().map(|v| mm(f64::from(v)));
    let at = |p| frame.position(view.position(p)).map(mm);
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}mm" height="{height}mm" viewBox="0 0 {width} {height}" data-view="{face}">
<title>Etchline {face} solder {layer} apertures</title>
"##
    );
    let clipped = profile(&mut svg, board, at, view.side == Some(Side::Bottom))?;
    if !clipped {
        writeln!(
            svg,
            r##"<rect width="{width}" height="{height}" fill="#1a3433" stroke="#6f968c" stroke-width="0.24"/>"##
        )?;
    }
    writeln!(
        svg,
        r##"<g id="{layer}-{face}" fill="#f7d897" stroke-linecap="round">"##
    )?;
    for opening in openings {
        let id = escape(&opening.id);
        if let Some(windows) = opening.window_regions {
            for (index, region) in windows.iter().enumerate() {
                let mut path = String::new();
                for contour in region {
                    contour_path(&mut path, contour, at)?;
                }
                writeln!(
                    svg,
                    r#"<path data-item="{id}" data-aperture="{}" fill-rule="evenodd" d="{path}"/>"#,
                    index + 1
                )?;
            }
            continue;
        }
        let shape = opening.shape;
        let [x, y] = at(shape.a);
        let radius = mm(shape.radius);
        if let Some(contour) = shape.contour() {
            let mut d = String::new();
            contour_path(&mut d, &contour, at)?;
            writeln!(svg, r#"<path data-item="{id}" d="{d}"/>"#)?;
        } else if shape.a == shape.b {
            writeln!(
                svg,
                r#"<circle data-item="{id}" cx="{x}" cy="{y}" r="{radius}"/>"#
            )?;
        } else {
            let [bx, by] = at(shape.b);
            let width = radius * 2.0;
            writeln!(
                svg,
                r##"<line data-item="{id}" x1="{x}" y1="{y}" x2="{bx}" y2="{by}" stroke="#f7d897" stroke-width="{width}"/>"##
            )?;
        }
    }
    svg.push_str("</g>\n");
    if clipped {
        svg.push_str("</g>\n");
    }
    svg.push_str("</svg>\n");
    publish(path, svg.as_bytes())
}

#[derive(Default)]
pub(crate) struct Overlays<'a> {
    pub(crate) movement: Option<(&'a str, Point, Point)>,
    pub(crate) courtyards: Option<&'a crate::placement::Courtyards<'a>>,
    pub(crate) pair: Option<&'a str>,
    pub(crate) probe: Option<&'a str>,
}

pub(crate) fn save(
    board: &Board,
    path: &Path,
    side: Option<Side>,
    inner: Option<usize>,
    ratsnest: bool,
    overlays: Overlays<'_>,
) -> Result<()> {
    let svg = render(board, side, inner, ratsnest, overlays, None)?;
    publish(path, svg.as_bytes())
}

pub(crate) fn render(
    board: &Board,
    side: Option<Side>,
    inner: Option<usize>,
    ratsnest: bool,
    overlays: Overlays<'_>,
    isolated_net: Option<&str>,
) -> Result<String> {
    render_in_frame(board, side, inner, ratsnest, overlays, isolated_net, None)
}

pub(crate) fn render_in_frame(
    board: &Board,
    side: Option<Side>,
    inner: Option<usize>,
    ratsnest: bool,
    overlays: Overlays<'_>,
    isolated_net: Option<&str>,
    shared: Option<crate::model::Rect>,
) -> Result<String> {
    let Overlays {
        movement,
        courtyards,
        pair,
        probe,
    } = overlays;
    let own_frame = Frame::new(board)?;
    let frame = shared.map_or(own_frame, |outline| Frame { outline });
    let view = preview::View {
        outline: frame.outline,
        side,
        inner,
    };
    let selected_layer = view.layer_name(&board.inner_copper_layers);
    let face = selected_layer.unwrap_or("combined");
    let [width, height] = frame.size().map(|v| mm(f64::from(v)));
    let background = preview::hex(preview::BOARD);
    let edge = preview::hex(preview::EDGE);
    let description = if inner.is_some() {
        "Selected inner copper layer and board drills."
    } else {
        "Top copper is amber and bottom copper is blue. Silkscreen is stroke artwork. The separate references group contains screen-only labels."
    };
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}mm" height="{height}mm" viewBox="0 0 {width} {height}" data-view="{face}">
<title>Etchline board {face} view</title>
<desc>{description}</desc>
"##
    );
    let at = |p| frame.position(view.position(p)).map(mm);
    let clipped = profile(&mut svg, board, at, view.side == Some(Side::Bottom))?;
    if !clipped && shared.is_none() {
        writeln!(
            svg,
            r#"<rect id="outline" width="{width}" height="{height}" fill="{background}" stroke="{edge}" stroke-width="0.24"/>"#
        )?;
    } else if !clipped {
        let outline = board.outline.expect("validated outline");
        let [ax, ay] = at(outline.min);
        let [bx, by] = at(outline.max);
        writeln!(
            svg,
            r#"<rect id="outline" x="{}" y="{ay}" width="{}" height="{}" fill="{background}" stroke="{edge}" stroke-width="0.24"/>"#,
            ax.min(bx),
            (ax - bx).abs(),
            by - ay
        )?;
    }
    keepouts(&mut svg, board, selected_layer, at)?;
    let items = geometry::items(board);
    let fills = crate::pour::FillSnapshot::evaluate(board, &items);
    let faces = [(Side::Bottom, "bottom"), (Side::Top, "top")]
        .into_iter()
        .filter(|&(side, _)| view.includes(side));
    for (side, name) in faces.clone().chain(inner.map(|_| (Side::Top, face))) {
        writeln!(svg, r#"<g id="copper-{name}" stroke-linecap="round">"#)?;
        let layer = match (inner, side) {
            (Some(index), _) => geometry::CopperLayer::Inner(index),
            (None, Side::Top) => geometry::CopperLayer::Top,
            (None, Side::Bottom) => geometry::CopperLayer::Bottom,
        };
        let regions = if let Some(net) = isolated_net {
            fills
                .named_layer_fills(layer)
                .filter(|(_, name, _)| *name == net)
                .flat_map(|(_, _, fill)| &fill.regions)
                .collect::<Vec<_>>()
        } else {
            fills
                .on_copper_layer(layer)
                .into_iter()
                .flat_map(|fill| &fill.regions)
                .collect()
        };
        let color = preview::hex(preview::pour_color(side));
        for region in regions {
            write!(
                svg,
                r#"<path data-item="pour" fill="{color}" fill-rule="evenodd" d=""#
            )?;
            for contour in &region.contours_um {
                let [x, y] = at(contour[0]);
                write!(svg, " M {x} {y}")?;
                for &point in &contour[1..] {
                    let [x, y] = at(point);
                    write!(svg, " L {x} {y}")?;
                }
                svg.push_str(" Z");
            }
            svg.push_str("\"/>\n");
        }
        for (item, c) in items
            .iter()
            .filter(|item| isolated_net.is_none_or(|net| item.net_identity.as_deref() == Some(net)))
            .filter_map(|item| item.copper_on_layer(layer).map(|copper| (item, copper)))
        {
            let [x, y] = at(c.a);
            let radius = mm(c.radius);
            let id = escape(&item.id);
            let color = preview::hex(preview::copper(item, side));
            if let Some(contour) = c.contour() {
                let mut d = String::new();
                contour_path(&mut d, &contour, at)?;
                writeln!(svg, r#"<path data-item="{id}" d="{d}" fill="{color}"/>"#)?;
            } else if c.a == c.b {
                writeln!(
                    svg,
                    r#"<circle data-item="{id}" cx="{x}" cy="{y}" r="{radius}" fill="{color}"/>"#
                )?;
            } else {
                let [bx, by] = at(c.b);
                let width = radius * 2.0;
                writeln!(
                    svg,
                    r#"<line data-item="{id}" x1="{x}" y1="{y}" x2="{bx}" y2="{by}" stroke="{color}" stroke-width="{width}"/>"#
                )?;
            }
        }
        svg.push_str("</g>\n");
    }
    writeln!(
        svg,
        r#"<g id="drills" fill="{}">"#,
        preview::hex(preview::DRILL)
    )?;
    let isolated_items = isolated_net.map(|net| {
        items
            .iter()
            .filter(|item| item.net_identity.as_deref() == Some(net))
            .map(|item| item.id.as_str())
            .collect::<std::collections::BTreeSet<_>>()
    });
    for drill in drills(board, &items)
        .into_iter()
        .filter(|drill| view.includes_layers(drill.shape.layers))
        .filter(|drill| {
            isolated_items
                .as_ref()
                .is_none_or(|ids| drill.plated && ids.contains(drill.id.as_str()))
        })
    {
        let [x, y] = at(drill.shape.a);
        let radius = mm(f64::from(drill.diameter) / 2.0);
        let id = escape(&drill.id);
        let plated = drill.plated;
        let rim = if plated {
            String::new()
        } else {
            format!(
                r#" stroke="{}" stroke-width="0.09""#,
                preview::hex(preview::NON_PLATED)
            )
        };
        if drill.shape.a == drill.shape.b {
            writeln!(
                svg,
                r#"<circle data-item="{id}" data-plated="{plated}" cx="{x}" cy="{y}" r="{radius}"{rim}/>"#
            )?;
        } else {
            let [bx, by] = at(drill.shape.b);
            let width = radius * 2.0;
            let color = preview::hex(preview::DRILL);
            writeln!(
                svg,
                r#"<line data-item="{id}" data-plated="{plated}" x1="{x}" y1="{y}" x2="{bx}" y2="{by}" stroke-width="{width}" stroke="{color}" stroke-linecap="round"/>"#
            )?;
        }
    }
    svg.push_str("</g>\n");
    let artwork = crate::silk::artwork(board);
    for (side, name) in faces {
        let color = preview::hex(view.silk_color(side));
        writeln!(
            svg,
            r#"<g id="silk-{name}" stroke="{color}" stroke-linecap="round">"#
        )?;
        for mark in &artwork {
            let id = escape(mark.id);
            for line in mark.lines.iter().filter(|line| line.side == side) {
                let [x1, y1] = at(line.a);
                let width = mm(f64::from(line.width));
                if line.a == line.b {
                    let radius = width / 2.0;
                    writeln!(
                        svg,
                        r#"<circle data-item="{id}" cx="{x1}" cy="{y1}" r="{radius}" stroke="none" fill="{color}"/>"#
                    )?;
                } else {
                    let [x2, y2] = at(line.b);
                    writeln!(
                        svg,
                        r#"<line data-item="{id}" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke-width="{width}"/>"#
                    )?;
                }
            }
        }
        svg.push_str("</g>\n");
    }
    svg.push_str("<g id=\"references\" font-family=\"Consolas,monospace\" font-weight=\"600\">\n");
    for reference in preview::references(board, view, &items, &artwork) {
        let [x, y] = at(reference.at);
        let size = mm(f64::from(reference.height));
        let y = y + 0.8 * size;
        let color = preview::hex(preview::reference_color(reference.side));
        let side = if reference.side == Side::Top {
            "top"
        } else {
            "bottom"
        };
        writeln!(
            svg,
            r#"<text data-side="{side}" x="{x}" y="{y}" font-size="{size}" fill="{color}">{}</text>"#,
            escape(reference.text)
        )?;
    }
    svg.push_str("</g>\n");
    if let Some(courtyards) = courtyards {
        svg.push_str("<g id=\"courtyards\" fill=\"none\" stroke-width=\"0.14\">\n");
        for (&id, faces) in &courtyards.outlines {
            for (&face, contours) in faces {
                if side.is_some_and(|selected| selected != face) {
                    continue;
                }
                let color = if courtyards.issues.iter().any(|issue| {
                    issue.side == Some(face) && issue.items.iter().any(|item| item == id)
                }) {
                    "#ff7373"
                } else {
                    "#a8e6c1"
                };
                let id = escape(id);
                for contour in contours {
                    let points = contour
                        .iter()
                        .map(|&p| {
                            let [x, y] = at(p);
                            format!("{x},{y}")
                        })
                        .collect::<Vec<_>>()
                        .join(" ");
                    writeln!(
                        svg,
                        r#"<polygon data-component="{id}" points="{points}" stroke="{color}"/>"#
                    )?;
                }
            }
        }
        svg.push_str("</g>\n");
    }
    if let Some((reference, start, end)) = movement {
        let id = escape(reference);
        let [a, b] = at(start);
        let [c, d] = at(end);
        let [x, y] = [(a + c) / 2.0, (b + d) / 2.0 - 0.35];
        let length = (c - a).hypot(d - b);
        writeln!(
            svg,
            r##"<g data-measurement="{id}" fill="#ffd580">
<line x1="{a}" y1="{b}" x2="{c}" y2="{d}" stroke="#ffd580" stroke-width="0.12"/>
<circle data-endpoint="start" cx="{a}" cy="{b}" r="0.18"/>
<circle data-endpoint="end" cx="{c}" cy="{d}" r="0.18"/>
<text x="{x}" y="{y}" font-size="0.65" text-anchor="middle">{length:.3} mm</text>
</g>"##
        )?;
    }
    if let Some(endpoint) = probe {
        let pad = board.pad(endpoint)?;
        let item = items
            .iter()
            .find(|item| item.id == endpoint)
            .expect("placed pad has copper");
        let layer = inner.map_or_else(
            || {
                if side.unwrap_or(pad.side) == Side::Top {
                    geometry::CopperLayer::Top
                } else {
                    geometry::CopperLayer::Bottom
                }
            },
            geometry::CopperLayer::Inner,
        );
        if let Some(copper) = item.copper_on_layer(layer) {
            let [x, y] = at(std::array::from_fn(|axis| {
                (copper.a[axis] + copper.b[axis]) / 2
            }));
            let radius = mm(copper.radius.max(180.0) + 135.0);
            let id = escape(endpoint);
            writeln!(
                svg,
                r##"<circle data-probed-pad="{id}" cx="{x}" cy="{y}" r="{radius}" fill="none" stroke="#ff468c" stroke-width="0.16"><title>{id}</title></circle>"##
            )?;
        }
    }
    if let Some(id) = pair {
        let pair = board
            .differential_pairs
            .get(id)
            .ok_or_else(|| format!("unknown differential pair {id}"))?;
        writeln!(
            svg,
            r##"<g id="pair-uncoupled" data-pair="{}" fill="none" stroke="#f08aff"
            stroke-width="0.13" stroke-dasharray="0.28 0.16">"##,
            escape(id)
        )?;
        for interval in crate::router::uncoupled_intervals(board, pair) {
            let shown = match interval.layer {
                crate::model::TrackLayer::Outer { side } => view.includes(side),
                crate::model::TrackLayer::Inner { ref layer } => {
                    inner.is_some_and(|index| board.inner_copper_layers[index] == *layer)
                }
            };
            if shown {
                let [[x1, y1], [x2, y2]] = interval.endpoints_um.map(at);
                let id = escape(&interval.track);
                writeln!(
                    svg,
                    r#"<line data-track="{id}" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}"><title>Uncoupled interval on {id}</title></line>"#
                )?;
            }
        }
        svg.push_str("</g>\n");
    }
    if ratsnest {
        svg.push_str("<g id=\"ratsnest\" stroke=\"#f0a9ff\" stroke-width=\"0.12\" stroke-dasharray=\"0.5 0.3\" pointer-events=\"none\">\n");
        for (net, detail) in crate::ratsnest::Ratsnest::new(board).nets() {
            for link in detail.links {
                let (from, to) = (at(link.from_um), at(link.to_um));
                let net = escape(net);
                writeln!(
                    svg,
                    r#"<line data-net="{net}" x1="{}" y1="{}" x2="{}" y2="{}"/>"#,
                    from[0], from[1], to[0], to[1]
                )?;
            }
        }
        svg.push_str("</g>\n");
    }
    if clipped {
        svg.push_str("</g>\n");
    }
    svg.push_str("</svg>\n");
    Ok(svg)
}

#[cfg(test)]
#[test]
fn selected_copper_svg_matches_stack_lands_plotted_to_gerber() {
    use crate::geometry::CopperLayer;
    use crate::pad_geometry::{LayerLand, LayerLandOverride};
    use gerber_parser::gerber_types::Aperture;
    let mut board = Board {
        inner_copper_layers: vec!["plane".into(), "signal".into()],
        ..Default::default()
    };
    for edit in [
        serde_json::json!({"op":"outline","min":[0,0],"max":[25,20]}),
        serde_json::json!({"op":"place","id":"J1","part":"POWER-2","library_revision":1,
                           "at":[10,10],"rotation":0,"side":"top"}),
    ] {
        crate::model::edit(
            &mut board,
            serde_json::from_value(edit).unwrap(),
            crate::parts::get,
        )
        .unwrap();
    }
    let pad = board
        .components
        .get_mut("J1")
        .unwrap()
        .pads
        .get_mut("POS")
        .unwrap();
    pad.layer_overrides.insert(
        "plane".into(),
        LayerLandOverride::Replace {
            geometry: LayerLand {
                diameter: 2600,
                ..LayerLand::from(&*pad)
            },
        },
    );
    pad.layer_overrides
        .insert("signal".into(), LayerLandOverride::Suppress);
    let path = std::env::temp_dir().join(format!("etchline-stack-svg-{}.svg", std::process::id()));
    let render = |side, inner| {
        save(&board, &path, side, inner, false, Overlays::default()).unwrap();
        let output = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        output
    };
    let plane = render(None, Some(0));
    let doc = roxmltree::Document::parse(&plane).unwrap();
    let land = doc
        .descendants()
        .find(|node| node.attribute("data-item") == Some("J1.POS"))
        .unwrap();
    let radius: f64 = land.attribute("r").unwrap().parse().unwrap();
    let plot = crate::fab::gerber::copper_layer(
        &board,
        &geometry::items(&board),
        crate::fab::Frame::new(board.outline),
        CopperLayer::Inner(0),
        2,
        None,
    )
    .unwrap();
    let parsed = gerber_parser::parse(std::io::BufReader::new(plot.as_bytes())).unwrap();
    let largest = parsed
        .apertures
        .values()
        .filter_map(|shape| match shape {
            Aperture::Circle(circle) => Some(circle.diameter),
            _ => None,
        })
        .fold(0.0, f64::max);
    assert_eq!(largest, 2.6);
    assert_eq!(radius * 2.0, largest);
    let signal = render(None, Some(1));
    let doc = roxmltree::Document::parse(&signal).unwrap();
    let copper = doc
        .descendants()
        .find(|node| node.attribute("id") == Some("copper-signal"))
        .unwrap();
    assert!(
        !copper
            .descendants()
            .any(|node| node.attribute("data-item") == Some("J1.POS"))
    );
    let drills = doc
        .descendants()
        .find(|node| node.attribute("id") == Some("drills"))
        .unwrap();
    assert!(
        drills
            .descendants()
            .any(|node| node.attribute("data-item") == Some("J1.POS"))
    );
    let top = render(Some(Side::Top), None);
    let doc = roxmltree::Document::parse(&top).unwrap();
    let radius: f64 = doc
        .descendants()
        .find(|node| node.attribute("data-item") == Some("J1.POS"))
        .unwrap()
        .attribute("r")
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(radius, 0.8);
}
