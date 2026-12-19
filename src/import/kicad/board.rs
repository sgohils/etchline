use super::{Expr, Options, atom, field, legend, nets::Nets, number, parse_footprint, sexpr, xy};
use crate::import::{Plan, Preview, outline};
use crate::model::{Board, Edit, Point, Result, Side, edit, id, point};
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
    let copper = field(root, "layers")?[1..]
        .iter()
        .map(|layer| atom(layer.list()?, 1))
        .collect::<Result<Vec<_>>>()?;
    let layers: BTreeSet<_> = copper
        .into_iter()
        .filter(|name| name.ends_with(".Cu"))
        .collect();
    if layers != BTreeSet::from(["F.Cu", "B.Cu"]) {
        preview
            .unsupported_geometry
            .push("only two copper layers are supported".into());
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
            ("zone", _) => Err(format!("{tag} copper geometry cannot be represented").into()),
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
    preview.objects.insert(
        0,
        json!({"kind":"board","bounds_um":board.outline,
        "components":board.components.len(),"nets":board.nets.len(),"tracks":board.tracks.len(),
        "vias":board.vias.len(),"holes":board.holes.len(),"legend_strokes":board.silk.len()}),
    );
    preview.omissions.push(
        "KiCad project settings, custom rules and stackup metadata are outside board import".into(),
    );
    Ok(Plan {
        preview,
        board: Some(Box::new(board)),
        ..Plan::default()
    })
}

fn outline_arc(node: &Expr) -> Result<crate::profile::Segment> {
    let at = |name| point(xy(field(node, name)?)?);
    Ok(crate::profile::Segment::Arc {
        start: at("start")?,
        mid: at("mid")?,
        end: at("end")?,
    })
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
            || !matches!(
                (atom(layers, 1)?, atom(layers, 2)?),
                ("F.Cu", "B.Cu") | ("B.Cu", "F.Cu")
            )
            || node.field("padstack").is_some()
            || node.field("remove_unused_layers").is_some()
            || node.field("blind").is_some()
            || node.field("micro").is_some()
            || node
                .list()?
                .iter()
                .any(|entry| matches!(entry.atom(), Ok("blind" | "micro")))
        {
            return Err("only uniform through vias are supported".into());
        }
        (
            Edit::Via {
                id: name.clone(),
                net,
                at: xy(field(node, "at")?)?,
                diameter: number(field(node, "size")?, 1)?,
                drill: number(field(node, "drill")?, 1)?,
                span: None,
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
        let side = side(atom(field(node, "layer")?, 1)?)?;
        (
            Edit::Track {
                id: name.clone(),
                net,
                side,
                from: xy(field(node, "start")?)?,
                to: xy(field(node, "end")?)?,
                width: number(field(node, "width")?, 1)?,
            },
            format!("track/{name}"),
        )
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
            }
            if let Some(slot) = &mut pad.slot {
                slot.center = mirror(slot.center);
                slot.rotation_mdeg = pad_geometry::placed_angle(slot.rotation_mdeg, 0, side);
            }
        }
        for hole in &mut footprint.geometry.holes {
            hole.at = mirror(hole.at);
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
