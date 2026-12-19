use super::{Expr, Options, atom, field, legend, nets::Nets, number, parse_footprint, sexpr, xy};
use crate::import::{Plan, Preview, outline};
use crate::model::{Board, Edit, Point, Rect, Result, Side, ViaSpan, edit, id, point, size};
use crate::pour::{Connection, Pour};
use crate::{pad_geometry, parts};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub(in crate::import) fn parse(text: &str, path: &Path) -> Result<Plan> {
    let root = sexpr::parse(text)?;
    if root.tag() != Some("kicad_pcb") {
        return Err("expected a KiCad board root (kicad_pcb)".into());
    }
    parse_board(&root, path)
}

fn parse_board(root: &Expr, path: &Path) -> Result<Plan> {
    let mut preview = Preview {
        units: Some("mm"),
        ..Preview::default()
    };
    let nodes = root.list()?;
    let mut copper: Vec<_> = field(root, "layers")?[1..]
        .iter()
        .filter_map(|layer| {
            let values = layer.list().ok()?;
            let name = atom(values, 1).ok()?;
            name.ends_with(".Cu")
                .then(|| {
                    atom(values, 0)
                        .ok()?
                        .parse::<usize>()
                        .ok()
                        .map(|id| (id, name))
                })
                .flatten()
        })
        .collect();
    copper.sort_by_key(|(id, _)| *id);
    let valid_layers = copper.len() >= 2
        && copper.len() <= 32
        && copper.len().is_multiple_of(2)
        && copper.first() == Some(&(0, "F.Cu"))
        && copper.last() == Some(&(31, "B.Cu"))
        && copper
            .iter()
            .skip(1)
            .take(copper.len() - 2)
            .enumerate()
            .all(|(index, (id, name))| *id == index + 1 && *name == format!("In{}.Cu", index + 1));
    if !valid_layers {
        preview
            .unsupported_geometry
            .push("KiCad copper layer IDs must be contiguous from F.Cu through B.Cu".into());
    }
    let nets = Nets::read(nodes)?;
    let setup = nodes.iter().find(|node| node.tag() == Some("setup"));
    let apertures = setup
        .map(super::aperture_margins)
        .transpose()?
        .unwrap_or_default();
    let board_tenting = setup
        .and_then(|node| node.field("tenting"))
        .map(parse_tenting)
        .transpose();
    let board_tenting = match board_tenting {
        Ok(policy) => policy,
        Err(error) => {
            preview
                .unsupported_geometry
                .push(format!("board via tenting: {error}"));
            None
        }
    };
    let mut board = Board::default();
    if valid_layers {
        board.inner_copper_layers = (1..copper.len() - 1)
            .map(|index| {
                let canonical = format!("In{index}.Cu");
                let user_name = field(root, "layers").ok().and_then(|layers| {
                    layers[1..].iter().find_map(|layer| {
                        let values = layer.list().ok()?;
                        (atom(values, 1).ok()? == canonical)
                            .then(|| values.get(3).and_then(|value| value.atom().ok()))
                            .flatten()
                    })
                });
                if let Some(name) = user_name.filter(|name| id(name).is_ok()) {
                    name.to_owned()
                } else {
                    format!("In{index}")
                }
            })
            .collect();
        if Board::validate_copper_layers(&board.inner_copper_layers).is_err() {
            preview
                .unsupported_geometry
                .push("KiCad inner copper user names are invalid or duplicated".into());
            board.inner_copper_layers = (1..copper.len() - 1)
                .map(|index| format!("In{index}"))
                .collect();
        }
    }
    for (original, alias) in nets.mapping() {
        board.nets.insert(alias.into(), BTreeSet::new());
        preview
            .objects
            .push(json!({"kind":"net","source":original,"net":alias}));
        if original != alias {
            preview
                .omissions
                .push(format!("net {original:?} renamed to {alias}"));
        }
    }
    let mut edges = Vec::new();
    let mut arcs = Vec::new();
    let mut copper_objects = 0;
    let mut markings = 0;
    for (index, node) in nodes.iter().enumerate().skip(1) {
        let tag = node.tag().unwrap_or_default();
        let layer = node
            .field("layer")
            .map(|entry| atom(entry, 1))
            .transpose()?;
        let result = match (tag, layer) {
            ("footprint" | "module", _) => component(
                &mut board,
                &mut preview,
                &nets,
                node,
                path,
                index,
                apertures,
            ),
            ("segment" | "arc" | "via", _) => {
                copper_objects += 1;
                routed(&mut board, &nets, node, copper_objects, board_tenting)
            }
            ("zone", _) => zone(&mut board, &mut preview, &nets, node, index),
            ("gr_line" | "gr_rect" | "gr_poly", Some("Edge.Cuts")) => edge(node, &mut edges),
            ("gr_arc", Some("Edge.Cuts")) => outline_arc(node).map(|arc| arcs.push(arc)),
            (_, Some("Edge.Cuts")) => {
                Err(format!("{tag} outline geometry cannot be represented").into())
            }
            (_, Some(layer)) if layer.ends_with(".Cu") => {
                Err(format!("{tag} copper artwork on {layer} cannot be represented").into())
            }
            ("gr_line" | "gr_rect" | "gr_poly" | "gr_circle", Some("F.SilkS" | "B.SilkS")) => {
                let side = if layer == Some("F.SilkS") {
                    Side::Top
                } else {
                    Side::Bottom
                };
                // Board and footprint lines share the same stroke fields.
                let alias = match tag {
                    "gr_rect" => "fp_rect",
                    "gr_poly" => "fp_poly",
                    "gr_circle" => "fp_circle",
                    _ => "fp_line",
                };
                let mut values = node.list()?.to_vec();
                values[0] = Expr::Atom(alias.into());
                legend(&Expr::List(values), side).map(|lines| {
                    for line in lines {
                        markings += 1;
                        board.silk.insert(format!("KiCadSilk{markings}"), line);
                    }
                })
            }
            ("gr_text", Some("F.SilkS" | "B.SilkS")) => {
                let side = if layer == Some("F.SilkS") {
                    Side::Top
                } else {
                    Side::Bottom
                };
                match silk_text(node, side, atom(node.list()?, 1)?) {
                    Ok(Some(text)) => {
                        let id = format!("KiCadText{index}");
                        preview.objects.push(json!({
                            "kind":"silkscreen_text","id":id,"text":&text.text,
                            "side":text.side,"at_um":text.at,"rotation":text.rotation,
                            "height_um":text.height,"width_um":text.width,"align":text.align
                        }));
                        board.silk_text.insert(id, text);
                        Ok(())
                    }
                    Ok(None) => {
                        preview
                            .omissions
                            .push(format!("hidden or unsupported text object {index} omitted"));
                        preview.fallback(
                            format!("KiCadText{index}"),
                            "silkscreen_text",
                            "omitted",
                            "text is hidden",
                        );
                        Ok(())
                    }
                    Err(error) => {
                        preview
                            .unsupported_geometry
                            .push(format!("gr_text object {index}: {error}"));
                        preview.fallback(
                            format!("KiCadText{index}"),
                            "silkscreen_text",
                            "unsupported",
                            error.to_string(),
                        );
                        Ok(())
                    }
                }
            }
            (tag, _) if tag.starts_with("gr_") || tag == "dimension" || tag == "group" => {
                preview
                    .omissions
                    .push(format!("{tag} object {index} was omitted"));
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(error) = result {
            preview
                .unsupported_geometry
                .push(format!("{tag} object {index}: {error}"));
        }
    }
    let profile = if arcs.is_empty() {
        outline::profile(edges)
    } else {
        edges
            .into_iter()
            .try_for_each(|[a, b]| -> Result<()> {
                arcs.push(crate::profile::Segment::Line {
                    start: point(a)?,
                    end: point(b)?,
                });
                Ok(())
            })
            .and_then(|()| outline::segmented_profile(arcs))
    };
    match profile {
        Ok(profile) => {
            board.outline = Some(profile.bounds());
            board.profile = (!profile.rectangle()).then_some(profile);
        }
        Err(error) => preview.unsupported_geometry.push(error.to_string()),
    }
    let mut board_object = json!({"kind":"board","bounds_um":board.outline,
        "components":board.components.len(),"nets":board.nets.len(),"tracks":board.tracks.len(),
        "vias":board.vias.len(),"pours":board.pours.len(),"holes":board.holes.len(),
        "legend_strokes":board.silk.len()});
    if !board.silk_text.is_empty() {
        board_object["legend_text"] = json!(board.silk_text.len());
    }
    preview.objects.insert(0, board_object);
    preview.omissions.push(
        "KiCad project settings, custom rules and stackup metadata are outside board import".into(),
    );
    Ok(Plan {
        preview,
        board: Some(Box::new(board)),
        ..Plan::default()
    })
}

pub(super) fn silk_text(node: &Expr, side: Side, value: &str) -> Result<Option<crate::silk::Text>> {
    let effects = field(node, "effects")?;
    if effects
        .iter()
        .any(|entry| entry.atom().ok() == Some("hide"))
    {
        return Ok(None);
    }
    let font = effects
        .iter()
        .find(|entry| entry.tag() == Some("font"))
        .ok_or("text has no font settings")?;
    let font_items = font.list()?;
    if font_items
        .iter()
        .any(|entry| matches!(entry.atom().ok(), Some("bold" | "italic" | "line_spacing")))
    {
        return Err("bold, italic, or custom line spacing text is unsupported".into());
    }
    if font
        .field("face")
        .is_some_and(|face| atom(face, 1).ok() != Some("KiCad Font"))
    {
        return Err("only KiCad stroke-font text can be mapped".into());
    }
    let font_size = field(font, "size")?;
    let [height, width] = [number(font_size, 1)?, number(font_size, 2)?];
    if (height - width).abs() > 0.0005 {
        return Err("non-square text font dimensions are unsupported".into());
    }
    let thickness = font
        .field("thickness")
        .map(|values| number(values, 1))
        .transpose()?
        .unwrap_or(0.15);
    let at = field(node, "at")?;
    if !(3..=4).contains(&at.len()) {
        return Err("unsupported text position".into());
    }
    let rotation_mdeg = if at.len() == 4 {
        crate::pad_geometry::orientation(number(at, 3)?)?
    } else {
        0
    };
    if rotation_mdeg % 90_000 != 0 {
        return Err("non-quarter-turn text rotation is unsupported".into());
    }
    let justified: BTreeSet<_> =
        if let Some(justify) = effects.iter().find(|entry| entry.tag() == Some("justify")) {
            justify.list()?[1..]
                .iter()
                .filter_map(|item| item.atom().ok())
                .collect()
        } else {
            BTreeSet::new()
        };
    if !justified.contains("top") || justified.contains("bottom") || justified.contains("mirror") {
        return Err("text requires top alignment and cannot be mirrored".into());
    }
    let align = match (justified.contains("left"), justified.contains("right")) {
        (true, false) => crate::silk::Align::Left,
        (false, true) => crate::silk::Align::Right,
        (false, false) => crate::silk::Align::Center,
        (true, true) => return Err("text cannot be left- and right-aligned".into()),
    };
    if value.trim().is_empty()
        || value.len() > crate::silk::MAX_TEXT_BYTES
        || !value.bytes().all(|byte| (b' '..=b'~').contains(&byte))
    {
        return Err("text must contain 1 to 64 printable ASCII characters".into());
    }
    let height = size(height)?;
    let width = size(thickness)?;
    if height > crate::silk::MAX_HEIGHT_MM * 1000 {
        return Err("text height exceeds the supported 50 mm".into());
    }
    Ok(Some(crate::silk::Text {
        text: value.into(),
        at: point(xy(at)?)?,
        side,
        rotation: (rotation_mdeg / 1000) as i16,
        rotation_mdeg: None,
        height,
        width,
        align,
        reference: None,
        automatic: false,
    }))
}

fn outline_arc(node: &Expr) -> Result<crate::profile::Segment> {
    let at = |name| point(xy(field(node, name)?)?);
    Ok(crate::profile::Segment::Arc {
        start: at("start")?,
        mid: at("mid")?,
        end: at("end")?,
    })
}

fn zone(
    board: &mut Board,
    preview: &mut Preview,
    nets: &Nets,
    node: &Expr,
    index: usize,
) -> Result<()> {
    if node.field("keepout").is_some() {
        return Err("KiCad keepout zones are not copper pours".into());
    }
    let net = nets
        .get(node)?
        .ok_or("KiCad copper zone must reference a declared net")?
        .to_owned();
    let layer_names: Vec<_> = if let Some(layer) = node.field("layer") {
        vec![atom(layer, 1)?]
    } else {
        field(node, "layers")?[1..]
            .iter()
            .map(Expr::atom)
            .collect::<Result<_>>()?
    };
    if layer_names.is_empty() {
        return Err("KiCad zone has no copper layers".into());
    }
    let mut layers = Vec::new();
    for layer_name in layer_names {
        let layer = match layer_name {
            "F.Cu" => crate::geometry::CopperLayer::Top,
            "B.Cu" => crate::geometry::CopperLayer::Bottom,
            name => {
                let native = native_inner_layer(name, &board.inner_copper_layers)?;
                let index = board
                    .inner_copper_layers
                    .iter()
                    .position(|item| item == &native)
                    .ok_or_else(|| format!("KiCad zone layer {name} is not configured"))?;
                crate::geometry::CopperLayer::Inner(index)
            }
        };
        if !layers.contains(&layer) {
            layers.push(layer);
        }
    }
    let contours: Vec<_> = node
        .list()?
        .iter()
        .filter(|entry| entry.tag() == Some("polygon"))
        .collect();
    if contours.is_empty() {
        return Err("KiCad zone requires one or more explicit polygon contours".into());
    }
    let contours = contours
        .iter()
        .map(|contour| {
            let pts = field(contour, "pts")?;
            let points = pts[1..]
                .iter()
                .map(|entry| point(xy(entry.list()?)?))
                .collect::<Result<Vec<_>>>()?;
            crate::model::Polygon::new(points)
        })
        .collect::<Result<Vec<_>>>()?;
    let polygon = contours[0].clone();
    let cutouts = if contours.len() > 1 {
        let close = |mut contour: Vec<Point>| {
            if contour.first() != contour.last() {
                contour.push(contour[0]);
            }
            contour
        };
        crate::profile::Profile::new(
            close(polygon.points().to_vec()),
            contours[1..]
                .iter()
                .map(|contour| close(contour.points().to_vec()))
                .collect(),
        )?
        .cutouts
    } else {
        Vec::new()
    };
    let bounds = polygon.points().iter().fold(
        Rect {
            min: polygon.points()[0],
            max: polygon.points()[0],
        },
        |mut bounds, point| {
            for axis in 0..2 {
                bounds.min[axis] = bounds.min[axis].min(point[axis]);
                bounds.max[axis] = bounds.max[axis].max(point[axis]);
            }
            bounds
        },
    );
    let connections = field(node, "connect_pads")?;
    let connection_mode = connections.get(1).and_then(|value| {
        value.atom().ok().or_else(|| {
            value
                .list()
                .ok()
                .and_then(|items| items.first()?.atom().ok())
        })
    });
    let connection = match connection_mode {
        Some("no") => return Err("KiCad zone disables pad connections".into()),
        Some("thru_hole_only") => {
            return Err("KiCad mixed through-hole/SMD zone connections are unsupported".into());
        }
        Some("yes" | "full") => Connection::Solid,
        Some("clearance") | None => Connection::Thermal,
        Some(other) => {
            return Err(format!("KiCad pad connection mode {other} is unsupported").into());
        }
    };
    let fill = field(node, "fill")?;
    if fill.get(1).and_then(|entry| entry.atom().ok()) == Some("no") {
        return Err("unfilled KiCad zones are unsupported".into());
    }
    let dimensions = |name: &str| -> Result<i32> {
        let value = fill
            .iter()
            .find(|entry| entry.tag() == Some(name))
            .ok_or_else(|| format!("KiCad thermal zone requires {name}"))?;
        size(number(value.list()?, 1)?)
    };
    let (thermal_gap, spoke_width) = if connection == Connection::Thermal {
        (
            Some(dimensions("thermal_gap")?),
            Some(dimensions("thermal_bridge_width")?),
        )
    } else {
        (None, None)
    };
    let clearance_um = connections
        .iter()
        .find(|entry| entry.tag() == Some("clearance"))
        .map(|value| -> Result<i32> { size(number(value.list()?, 1)?) })
        .transpose()?;
    let priority = node
        .field("priority")
        .map(|value| -> Result<i32> { Ok(atom(value, 1)?.parse::<i32>()?) })
        .transpose()?;
    for layer in &layers {
        let suffix = match layer {
            crate::geometry::CopperLayer::Top => "top".to_owned(),
            crate::geometry::CopperLayer::Bottom => "bottom".to_owned(),
            crate::geometry::CopperLayer::Inner(index) => board.inner_copper_layers[*index].clone(),
        };
        let id = format!("kicad-zone-{index}-{suffix}");
        board.pours.insert(
            id.clone(),
            Pour {
                id: Some(id),
                net: net.clone(),
                layer: *layer,
                inner_layer_name: match layer {
                    crate::geometry::CopperLayer::Inner(index) => {
                        Some(board.inner_copper_layers[*index].clone())
                    }
                    _ => None,
                },
                bounds,
                polygon: Some(polygon.points().to_vec()),
                cutouts: cutouts.clone(),
                priority: priority.unwrap_or_default(),
                clearance_um,
                connection,
                thermal_gap,
                spoke_width,
                thermal_spokes: None,
            },
        );
    }
    preview
        .objects
        .push(json!({"kind":"copper_zone","source_index":index,
        "net":net,"layers":layers.iter().map(|layer| match layer {
            crate::geometry::CopperLayer::Top => "Top".to_owned(),
            crate::geometry::CopperLayer::Bottom => "Bottom".to_owned(),
            crate::geometry::CopperLayer::Inner(index) => board.inner_copper_layers[*index].clone(),
        }).collect::<Vec<_>>(),"polygon_um":polygon.points(),"cutouts_um":cutouts}));
    preview.omissions.push(format!(
        "KiCad zone {index} fill and island behavior are recalculated by Etchline; vendor-specific fill settings are not imported."
    ));
    Ok(())
}

fn edge(node: &Expr, edges: &mut Vec<outline::Segment>) -> Result<()> {
    if node.tag() == Some("gr_poly") {
        let vertices = field(node, "pts")?[1..]
            .iter()
            .map(|entry| xy(entry.list()?))
            .collect::<Result<Vec<_>>>()?;
        outline::edges(&vertices, true, edges);
    } else {
        let a = xy(field(node, "start")?)?;
        let b = xy(field(node, "end")?)?;
        if node.tag() == Some("gr_rect") {
            outline::edges(&[a, [b[0], a[1]], b, [a[0], b[1]]], true, edges);
        } else {
            edges.push([a, b]);
        }
    }
    Ok(())
}

fn parse_tenting(values: &[Expr]) -> Result<crate::apertures::ViaTenting> {
    let faces = values[1..]
        .iter()
        .map(Expr::atom)
        .collect::<Result<Vec<_>>>()
        .map_err(|_| "via tenting requires the KiCad 9 short form")?;
    let (top, bottom) = match faces.as_slice() {
        ["none"] => (false, false),
        ["front"] => (true, false),
        ["back"] => (false, true),
        ["front", "back"] | ["back", "front"] => (true, true),
        _ => return Err("expected KiCad 9 front, back, front back or none tenting".into()),
    };
    Ok(crate::apertures::ViaTenting { top, bottom })
}

fn routed(
    board: &mut Board,
    nets: &Nets,
    node: &Expr,
    index: usize,
    board_tenting: Option<crate::apertures::ViaTenting>,
) -> Result<()> {
    let name = format!("KiCadCopper{index}");
    let net = nets
        .get(node)?
        .ok_or("unassigned routed copper")?
        .to_owned();
    let (edit_request, object) = if node.tag() == Some("via") {
        let layers = field(node, "layers")?;
        if layers.len() != 3
            || node.field("padstack").is_some()
            || node.field("remove_unused_layers").is_some()
            || node
                .list()?
                .iter()
                .any(|entry| entry.atom().ok() == Some("micro"))
        {
            return Err("KiCad via type or attributes cannot be represented".into());
        }
        let from_layer = atom(layers, 1)?;
        let to_layer = atom(layers, 2)?;
        let from_index = kicad_copper_index(from_layer, board.inner_copper_layers.len())?;
        let to_index = kicad_copper_index(to_layer, board.inner_copper_layers.len())?;
        if from_index >= to_index {
            return Err("KiCad via layers must run in physical top-to-bottom order".into());
        }
        let full_span = from_index == 0 && to_index == board.inner_copper_layers.len() + 1;
        let blind = node
            .list()?
            .iter()
            .any(|entry| entry.atom().ok() == Some("blind"));
        if blind == full_span {
            return Err("KiCad blind via type does not match its layer span".into());
        }
        let span = (!full_span).then(|| ViaSpan {
            from: native_copper_layer(from_index, &board.inner_copper_layers),
            to: native_copper_layer(to_index, &board.inner_copper_layers),
        });
        (
            Edit::Via {
                id: name.clone(),
                net,
                at: xy(field(node, "at")?)?,
                diameter: number(field(node, "size")?, 1)?,
                drill: number(field(node, "drill")?, 1)?,
                span,
            },
            format!("via/{name}"),
        )
    } else if node.tag() == Some("arc") {
        let side = side(atom(field(node, "layer")?, 1)?)?;
        (
            Edit::ArcTrack {
                id: name.clone(),
                net,
                side,
                from: xy(field(node, "start")?)?,
                mid: xy(field(node, "mid")?)?,
                to: xy(field(node, "end")?)?,
                width: number(field(node, "width")?, 1)?,
            },
            format!("track/{name}"),
        )
    } else {
        let kicad_layer = atom(field(node, "layer")?, 1)?;
        let from = xy(field(node, "start")?)?;
        let to = xy(field(node, "end")?)?;
        let width = number(field(node, "width")?, 1)?;
        let edit_request = if node.tag() == Some("arc") {
            let mid = xy(field(node, "mid")?)?;
            match kicad_layer {
                "F.Cu" | "B.Cu" => Edit::ArcTrack {
                    id: name.clone(),
                    net,
                    side: side(kicad_layer)?,
                    from,
                    mid,
                    to,
                    width,
                },
                _ => Edit::InnerArcTrack {
                    id: name.clone(),
                    net,
                    layer: native_inner_layer(kicad_layer, &board.inner_copper_layers)?,
                    from,
                    mid,
                    to,
                    width,
                },
            }
        } else {
            match kicad_layer {
                "F.Cu" | "B.Cu" => Edit::Track {
                    id: name.clone(),
                    net,
                    side: side(kicad_layer)?,
                    from,
                    to,
                    width,
                },
                _ => Edit::InnerTrack {
                    id: name.clone(),
                    net,
                    layer: native_inner_layer(kicad_layer, &board.inner_copper_layers)?,
                    from,
                    to,
                    width,
                },
            }
        };
        (edit_request, format!("track/{name}"))
    };
    let tenting = if matches!(edit_request, Edit::Via { .. }) {
        if ["covering", "plugging", "filling", "capping"]
            .into_iter()
            .any(|key| node.field(key).is_some())
        {
            return Err("via protection other than tenting cannot be represented".into());
        }
        node.field("tenting")
            .map(parse_tenting)
            .transpose()?
            .or(board_tenting)
    } else {
        None
    };
    edit(board, edit_request, parts::get)?;
    if let Some(policy) = tenting.filter(|policy| !policy.top || !policy.bottom) {
        edit(
            board,
            Edit::ViaTenting {
                id: name,
                tenting: crate::apertures::ViaTentingOverride {
                    top: Some(policy.top),
                    bottom: Some(policy.bottom),
                },
            },
            parts::get,
        )?;
    }
    if node
        .field("locked")
        .is_some_and(|values| atom(values, 1).ok() != Some("no"))
        || node
            .list()?
            .iter()
            .any(|entry| entry.atom().ok() == Some("locked"))
    {
        board.locked_copper.insert(object);
    }
    Ok(())
}

fn kicad_copper_index(layer: &str, inner_count: usize) -> Result<usize> {
    match layer {
        "F.Cu" => Ok(0),
        "B.Cu" => Ok(inner_count + 1),
        _ => {
            let index = layer
                .strip_prefix("In")
                .and_then(|name| name.strip_suffix(".Cu"))
                .ok_or_else(|| format!("unsupported KiCad copper layer {layer}"))?
                .parse::<usize>()?;
            if index == 0 || index > inner_count {
                return Err(
                    format!("KiCad copper layer {layer} is not active on this board").into(),
                );
            }
            Ok(index)
        }
    }
}

fn native_copper_layer(index: usize, inner: &[String]) -> String {
    match index {
        0 => "top".to_owned(),
        index if index == inner.len() + 1 => "bottom".to_owned(),
        index => inner[index - 1].clone(),
    }
}

fn native_inner_layer(layer: &str, inner: &[String]) -> Result<String> {
    let index = kicad_copper_index(layer, inner.len())?;
    if index == 0 || index == inner.len() + 1 {
        return Err(format!("expected an inner KiCad copper layer, got {layer}").into());
    }
    Ok(inner[index - 1].clone())
}

fn side(layer: &str) -> Result<Side> {
    match layer {
        "F.Cu" => Ok(Side::Top),
        "B.Cu" => Ok(Side::Bottom),
        _ => Err(format!("unsupported copper layer {layer}").into()),
    }
}

fn component(
    board: &mut Board,
    preview: &mut Preview,
    nets: &Nets,
    node: &Expr,
    path: &Path,
    index: usize,
    apertures: crate::apertures::Settings,
) -> Result<()> {
    let nodes = node.list()?;
    for child in nodes {
        if child.tag().is_some_and(|tag| tag.starts_with("fp_"))
            && let Some(layer) = child.field("layer")
            && matches!(atom(layer, 1)?, "Edge.Cuts" | "F.Cu" | "B.Cu")
        {
            return Err("footprint contains outline or copper drawing geometry".into());
        }
    }
    let source_reference = nodes.iter().find_map(|child| {
        let entry = child.list().ok()?;
        let tag = child.tag()?;
        let name = atom(entry, 1).ok()?;
        matches!(
            (tag, name),
            ("property", "Reference") | ("fp_text", "reference")
        )
        .then(|| atom(entry, 2).ok())
        .flatten()
    });
    let reference = source_reference
        .filter(|name| id(name).is_ok() && !board.components.contains_key(*name))
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let mut reference = format!("KiCadPart{index}");
            while board.components.contains_key(&reference) {
                reference.push('_');
            }
            reference
        });
    if source_reference != Some(&reference) {
        preview.omissions.push(format!(
            "component reference {source_reference:?} mapped to {reference}"
        ));
    }
    for model in nodes.iter().filter(|child| child.tag() == Some("model")) {
        let source = model
            .list()?
            .get(1)
            .and_then(|value| value.atom().ok())
            .unwrap_or("<missing path>");
        preview.fallback(
            reference.clone(),
            "external_3d_model",
            "omitted",
            format!("KiCad model reference {source:?} and its transform are not resolved or copied by board import"),
        );
    }
    let at = field(node, "at")?;
    let placement_angle = if at.len() > 3 { number(at, 3)? } else { 0.0 };
    let angle = pad_geometry::angle(-placement_angle)?;
    let side = side(atom(field(node, "layer")?, 1)?)?;
    let pads: Vec<_> = nodes
        .iter()
        .filter(|child| child.tag() == Some("pad"))
        .collect();
    let mut used = BTreeSet::new();
    let mut aliases = BTreeMap::new();
    for (i, pad) in pads.iter().enumerate() {
        let values = pad.list()?;
        if atom(values, 2)? == "np_thru_hole" {
            continue;
        }
        let number = atom(values, 1)?;
        if id(number).is_ok() {
            used.insert(number.to_owned());
        } else {
            aliases.insert(format!("#{}", i + 1), None);
        }
    }
    let mut seen = BTreeSet::new();
    let mut endpoints = Vec::new();
    for (i, pad) in pads.into_iter().enumerate() {
        let values = pad.list()?;
        if atom(values, 2)? == "np_thru_hole" {
            continue;
        }
        let number = atom(values, 1)?;
        let ordinal = format!("#{}", i + 1);
        let net = nets.get(pad)?;
        if number.is_empty() && net.is_none() && atom(values, 2)? == "thru_hole" {
            aliases.insert(ordinal, None);
            continue;
        }
        let pin = if id(number).is_ok() && seen.insert(number) {
            number.to_owned()
        } else {
            let mut pin = format!("KiCadPad{}", i + 1);
            while !used.insert(pin.clone()) {
                pin.push('_');
            }
            preview.omissions.push(format!(
                "{reference} pad {number:?} ({ordinal}) mapped to {pin}"
            ));
            pin
        };
        aliases.insert(ordinal, Some(pin.clone()));
        if let Some(net) = net {
            endpoints.push((net, format!("{reference}.{pin}")));
        }
    }
    let part = format!("KiCadFootprint{index}");
    let settings = Options {
        id: Some(part.clone()),
        pin_map: aliases,
        ..Options::default()
    };
    let parsed = parse_footprint(node, path, settings, placement_angle, Some(apertures))?;
    preview.omissions.extend(
        parsed
            .preview
            .omissions
            .into_iter()
            .map(|entry| format!("{reference}: {entry}")),
    );
    let issues = parsed
        .preview
        .unsupported_geometry
        .into_iter()
        .chain(parsed.preview.errors)
        .chain(parsed.preview.missing_mappings)
        .collect::<Vec<_>>();
    if !issues.is_empty() {
        return Err(format!("{reference}: {}", issues.join("; ")).into());
    }
    let mut footprint = parsed.footprint.ok_or("no footprint data")?;
    if side == Side::Bottom {
        // KiCad serializes placed backside coordinates already mirrored.
        // Store front-facing local geometry for Etchline's placement transform.
        let mirror = |[x, y]: Point| [-x, y];
        for pad in footprint.pads.values_mut() {
            pad.a = mirror(pad.a);
            pad.b = mirror(pad.b);
            if pad.drill.is_none() && pad.slot.is_none() {
                pad.opposite = (pad.opposite != Some(true)).then_some(true);
            }
            if let Some(shape) = &mut pad.shape {
                shape.rotation_mdeg = pad_geometry::placed_angle(shape.rotation_mdeg, 0, side);
                shape.mirror_x();
            }
            if let Some(slot) = &mut pad.slot {
                slot.center = mirror(slot.center);
                slot.rotation_mdeg = pad_geometry::placed_angle(slot.rotation_mdeg, 0, side);
            }
        }
        for hole in &mut footprint.geometry.holes {
            hole.at = mirror(hole.at);
            hole.drill_offset = hole.drill_offset.map(mirror);
            if let Some(slot) = &mut hole.slot {
                slot.center = hole.at;
                slot.rotation_mdeg = pad_geometry::placed_angle(slot.rotation_mdeg, 0, side);
            }
        }
        for line in &mut footprint.geometry.silk {
            line.a = mirror(line.a);
            line.b = mirror(line.b);
            line.side = line.side.other();
        }
        for text in &mut footprint.geometry.silk_text {
            text.text.at = mirror(text.text.at);
            text.text.side = text.text.side.other();
            let angle = pad_geometry::placed_angle(
                text.text
                    .rotation_mdeg
                    .unwrap_or(i32::from(text.text.rotation) * 1000),
                0,
                side,
            );
            text.text.rotation = (angle / 1000) as i16;
            text.text.rotation_mdeg = (angle % 90_000 != 0).then_some(angle);
        }
        footprint.geometry.courtyards = std::mem::take(&mut footprint.geometry.courtyards)
            .into_iter()
            .map(|(face, contours)| {
                let contours = contours
                    .into_iter()
                    .map(|contour| {
                        crate::profile::validate(
                            contour
                                .iter()
                                .chain(contour.first())
                                .copied()
                                .map(mirror)
                                .collect(),
                        )
                    })
                    .collect::<Result<_>>()?;
                Ok((face.other(), contours))
            })
            .collect::<Result<_>>()?;
    }
    point(xy(at)?)?;
    board.add_footprint(footprint, parts::get)?;
    edit(
        board,
        Edit::Place {
            id: reference.clone(),
            part,
            library_revision: 1,
            at: xy(at)?,
            rotation: f64::from(angle) / 1000.0,
            side,
        },
        parts::get,
    )?;
    for (net, endpoint) in endpoints {
        board
            .nets
            .get_mut(net)
            .ok_or("unknown imported net")?
            .insert(endpoint);
    }
    preview
        .objects
        .push(json!({"kind":"component","reference":reference,"side":side}));
    Ok(())
}
