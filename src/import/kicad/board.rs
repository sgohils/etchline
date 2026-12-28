use super::{Expr, Options, atom, field, legend, nets::Nets, number, parse_footprint, sexpr, xy};
use crate::import::{Plan, Preview, outline};
use crate::model::{Board, Edit, Point, Rect, Result, Side, ViaSpan, edit, id, point, size};
use crate::pour::{Connection, Pour};
use crate::{pad_geometry, parts};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

struct ImportedKeepout {
    source_index: usize,
    layers: BTreeSet<String>,
    polygon: crate::model::Polygon,
    restrictions: crate::model::KeepoutRestrictions,
}

pub(in crate::import) fn parse(
    text: &str,
    path: &Path,
    options: Option<serde_json::Value>,
) -> Result<Plan> {
    let models = super::models::ModelRoots::new(options)?;
    let mut root = sexpr::parse(text)?;
    let quantization = root.quantize_coordinates();
    if root.tag() != Some("kicad_pcb") {
        return Err("expected a KiCad board root (kicad_pcb)".into());
    }
    let mut plan = parse_board(&root, path, &models)?;
    plan.preview.quantization = quantization;
    Ok(plan)
}

fn parse_board(root: &Expr, path: &Path, models: &super::models::ModelRoots) -> Result<Plan> {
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
    let nets = Nets::read(nodes, models.net_aliases())?;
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
    if let Some(thickness) = root
        .field_node("general")
        .and_then(|general| general.field("thickness"))
    {
        let thickness_mm = number(thickness, 1)?;
        crate::model::edit(
            &mut board,
            Edit::SetBoardThickness { thickness_mm },
            parts::get,
        )?;
    }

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
        preview
            .net_aliases
            .insert(original.to_owned(), alias.to_owned());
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
    let mut imported_keepouts = Vec::new();
    let source_file = models
        .identity_source()
        .or_else(|| path.file_name()?.to_str())
        .unwrap_or("board.kicad_pcb");
    let mut source_uuids = BTreeSet::new();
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
                (path, models),
                index,
                apertures,
            ),
            ("segment" | "arc" | "via", _) => {
                copper_objects += 1;
                (|| {
                    let uuid = source_uuid(node)?;
                    let name = if let Some(uuid) = &uuid {
                        if !source_uuids.insert(uuid.clone()) {
                            return Err(format!(
                                "duplicate routed copper UUID {uuid} in {source_file}"
                            )
                            .into());
                        }
                        let digest = Sha256::digest(format!("{source_file}\0{uuid}").as_bytes());
                        format!("KiCadCopper{}", &format!("{digest:x}")[..40])
                    } else {
                        format!("KiCadCopper{copper_objects}")
                    };
                    let local_id = routed(&mut board, &nets, node, &name, board_tenting)?;
                    if let Some(uuid) = uuid {
                        let measurement = if let Some(track) = board.tracks.get(&name) {
                            json!({"start_um":track.a,"end_um":track.b,"width_um":track.width,
                                "length_um":track.centerline_length_um(),"net":track.net})
                        } else {
                            let via = &board.vias[&name];
                            json!({"at_um":via.at,"diameter_um":via.diameter,"drill_um":via.drill,"net":via.net})
                        };
                        preview.source_identities.push(json!({"source_uuid":uuid,
                            "source_file":source_file,"local_id":local_id,
                            "rule":"source_file_and_uuid","geometry":measurement}));
                    }
                    Ok(())
                })()
            }
            ("zone", _) => zone(
                &mut board,
                &mut preview,
                &nets,
                node,
                index,
                &mut imported_keepouts,
            ),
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
                values[0] = Expr::synthetic_atom(alias.into());
                legend(&Expr::synthetic_list(values), side).map(|lines| {
                    let end_shape = if tag == "gr_line" {
                        "round"
                    } else {
                        "closed_path"
                    };
                    preview
                        .objects
                        .push(json!({"kind":"silkscreen_stroke","source_tag":tag,
                        "side":side,"end_shape":end_shape,
                        "width_um":lines.first().map(|line| line.width),
                        "source_byte_range":node.span().map(|span| [span.start,span.end])}));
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
                        preview.omit_syntax("/kicad_pcb", tag, node.span());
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
                preview.omit_syntax("/kicad_pcb", tag, node.span());
                preview
                    .objects
                    .push(json!({"kind":"source_geometry","role":"unrelated_drawing",
                    "tag":tag,"layer":layer,"source_index":index,
                    "source_byte_range":node.span().map(|span| [span.start,span.end])}));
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
    finalize_keepouts(&mut board, &mut preview, imported_keepouts);
    for [a, b] in edges {
        arcs.push(crate::profile::Segment::Line {
            start: point(a)?,
            end: point(b)?,
        });
    }
    preview
        .source_identities
        .sort_by(|a, b| a["source_uuid"].as_str().cmp(&b["source_uuid"].as_str()));
    let profile = outline::segmented_contours(arcs).and_then(|contours| {
        let exterior = (0..contours.len())
            .max_by_key(|&i| crate::profile::area2(&contours[i].0).abs())
            .ok_or("no outline geometry found")?;
        let outer = contours[exterior].1.clone();
        preview.objects.push(json!({"kind":"source_contour","role":"board_edge",
            "source_layer":"Edge.Cuts","contour_index":exterior,"point_count":contours[exterior].0.len()}));
        let mut cutouts = Vec::new();
        let mut curved = Vec::new();
        let mut slot_count = 0;
        for (contour_index, (mut points, segments)) in contours.into_iter().enumerate() {
            if contour_index == exterior {
                continue;
            }
            if is_board_slot_contour(&segments) {
                let slot = board_slot_from_contour(&segments)
                    .ok_or("Edge.Cuts capsule contour does not match supported slot geometry")?;
                slot_count += 1;
                let id = format!("kicad-board-slot-{slot_count}");
                preview.objects.push(json!({"kind":"source_contour","role":"slot",
                    "source_layer":"Edge.Cuts","contour_index":contour_index}));
                board.holes.insert(
                    id,
                    crate::model::MechanicalHole {
                        at: slot.center,
                        diameter: slot.width,
                        drill_offset: None,
                        slot: Some(slot),
                    },
                );
                preview
                    .objects
                    .push(json!({"kind":"board_slot","slot_um":slot}));
            } else if segments
                .iter()
                .any(|segment| matches!(segment, crate::profile::Segment::Arc { .. }))
            {
                preview.objects.push(json!({"kind":"source_contour","role":"curved_cutout",
                    "source_layer":"Edge.Cuts","contour_index":contour_index,"point_count":points.len()}));
                curved.push(segments);
            } else {
                preview.objects.push(json!({"kind":"source_contour","role":"cutout",
                    "source_layer":"Edge.Cuts","contour_index":contour_index,"point_count":points.len()}));
                points.push(points[0]);
                cutouts.push(points);
            }
        }
        crate::profile::Profile::from_segments(outer, cutouts)?.with_curved_cutouts(curved)
    });
    match profile {
        Ok(profile) => {
            board.outline = Some(profile.bounds());
            board.profile = (!profile.rectangle()).then_some(profile);
        }
        Err(error) => preview.unsupported_geometry.push(error.to_string()),
    }
    let mut board_object = json!({"kind":"board","bounds_um":board.outline,
        "components":board.components.len(),"nets":board.nets.len(),"tracks":board.tracks.len(),
        "vias":board.vias.len(),"pours":board.pours.len(),"keepouts":board.keepouts.len(),"holes":board.holes.len(),
        "legend_strokes":board.silk.len()});
    if !board.silk_text.is_empty() {
        board_object["legend_text"] = json!(board.silk_text.len());
    }
    preview.objects.insert(0, board_object);
    preview.omissions.push(
        "KiCad project settings, custom rules and stackup metadata are outside board import".into(),
    );
    if !preview.source_graph.is_empty() || board.nets.values().any(|pads| !pads.is_empty()) {
        let connectivity = compare_connectivity(&preview.source_graph, &board.nets);
        if connectivity["matches"] == false {
            preview
                .errors
                .push("Imported connectivity does not match KiCad pad assignments".into());
        }
        preview.connectivity = Some(connectivity);
    }
    let net_conflicts =
        nets.conflicts()
            .iter()
            .map(|(destination, sources)| {
                let sources=sources.iter().map(|source| {
            let original=&preview.net_aliases[source];
            json!({"source_net":source,"stable_pad_ids":preview.source_graph.get(original)
                .cloned().unwrap_or_default()})
        }).collect::<Vec<_>>();
                (destination, sources)
            })
            .collect::<Vec<_>>();
    let nets = preview
        .net_aliases
        .iter()
        .map(|(logical_label, native_id)| {
            json!({"logical_label":logical_label,"native_id":native_id,
                "contacts":board.nets.get(native_id).cloned().unwrap_or_default()})
        })
        .collect::<Vec<_>>();
    for (destination, sources) in net_conflicts {
        preview.errors.push(format!(
            "net aliases for {} both resolve to {destination:?}",
            sources
                .iter()
                .map(|row| format!("{:?}", row["source_net"].as_str().expect("source net")))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        let pads = sources
            .iter()
            .flat_map(|row| row["stable_pad_ids"].as_array().into_iter().flatten())
            .filter_map(|value| {
                let id = value.as_str()?;
                let pad = board.pad(id).ok()?;
                Some(
                    json!({"pad_id":id,"center_um":crate::placement::pad_center(pad),
                "diameter_um":pad.diameter}),
                )
            })
            .collect::<Vec<_>>();
        preview.net_alias_conflicts.push(json!({"destination_net":destination,"sources":sources,
            "pads":pads,"source_file":source_file,"rule":"distinct_source_nets_require_distinct_destinations",
            "decision":"blocked"}));
    }
    preview.conversion_manifest = Some(json!({
        "format":1,
        "source_format":"kicad_pcb",
        "nets":nets,
        "endpoint_aliases":preview.endpoint_aliases
    }));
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
    let justified: BTreeSet<_> =
        if let Some(justify) = effects.iter().find(|entry| entry.tag() == Some("justify")) {
            justify.list()?[1..]
                .iter()
                .filter_map(|item| item.atom().ok())
                .collect()
        } else {
            BTreeSet::new()
        };
    if !justified.contains("top") || justified.contains("bottom") {
        return Err("text requires top alignment".into());
    }
    if justified.contains("mirror") && side != Side::Bottom {
        return Err("mirrored text requires backside silkscreen".into());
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
        rotation_mdeg: (rotation_mdeg % 90_000 != 0).then_some(rotation_mdeg),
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

fn board_slot_from_contour(
    segments: &[crate::profile::Segment],
) -> Option<crate::pad_geometry::Slot> {
    // KiCad rounds geometry to a 1 µm grid; allow bounded arc/line fit error.
    const GEOMETRY_TOLERANCE_UM: f64 = 5.0;
    use crate::profile::Segment;
    if segments.len() != 4
        || segments
            .iter()
            .filter(|segment| matches!(segment, Segment::Line { .. }))
            .count()
            != 2
        || segments
            .iter()
            .filter(|segment| matches!(segment, Segment::Arc { .. }))
            .count()
            != 2
    {
        return None;
    }
    let circles: Vec<_> = segments
        .iter()
        .filter_map(|segment| match segment {
            Segment::Arc { start, mid, end } => {
                let geometry = circle(*start, *mid, *end)?;
                let antipodal = (f64::from(start[0] + end[0]) - 2.0 * geometry.0[0])
                    .hypot(f64::from(start[1] + end[1]) - 2.0 * geometry.0[1]);
                (antipodal <= 2.0).then_some(geometry)
            }
            Segment::Line { .. } => None,
        })
        .collect();
    let [first, second] = circles.as_slice() else {
        return None;
    };
    let center_gap = (second.0[0] - first.0[0]).hypot(second.0[1] - first.0[1]);
    if center_gap <= 0.0 || (first.1 - second.1).abs() > GEOMETRY_TOLERANCE_UM {
        return None;
    }
    for segment in segments {
        if let Segment::Line { start, end } = segment {
            let length = f64::from(end[0] - start[0]).hypot(f64::from(end[1] - start[1]));
            if (length - center_gap).abs() > GEOMETRY_TOLERANCE_UM {
                return None;
            }
            let distance = |point: Point, center: [f64; 2]| {
                (f64::from(point[0]) - center[0]).hypot(f64::from(point[1]) - center[1])
            };
            let expected_far = center_gap.hypot(first.1);
            if [*start, *end].iter().any(|point| {
                let distances = [distance(*point, first.0), distance(*point, second.0)];
                let (near, far) = if distances[0] <= distances[1] {
                    (distances[0], distances[1])
                } else {
                    (distances[1], distances[0])
                };
                (near - first.1).abs() > GEOMETRY_TOLERANCE_UM
                    || (far - expected_far).abs() > GEOMETRY_TOLERANCE_UM
            }) {
                return None;
            }
        }
    }
    let centers = [first.0, second.0];
    let axis = [centers[1][0] - centers[0][0], centers[1][1] - centers[0][1]];
    let line_sides: Vec<_> = segments
        .iter()
        .filter_map(|segment| match segment {
            Segment::Line { start, end } => {
                let midpoint = [
                    (f64::from(start[0]) + f64::from(end[0])) / 2.0,
                    (f64::from(start[1]) + f64::from(end[1])) / 2.0,
                ];
                Some(
                    axis[0] * (midpoint[1] - centers[0][1])
                        - axis[1] * (midpoint[0] - centers[0][0]),
                )
            }
            Segment::Arc { .. } => None,
        })
        .collect();
    if line_sides.len() != 2
        || line_sides[0] * line_sides[1] >= 0.0
        || (line_sides[0].abs() / center_gap - first.1).abs() > GEOMETRY_TOLERANCE_UM
        || (line_sides[1].abs() / center_gap - first.1).abs() > GEOMETRY_TOLERANCE_UM
    {
        return None;
    }
    let width = (first.1 * 2.0).round() as i32;
    let length = (center_gap + f64::from(width)).round() as i32;
    let center = [
        ((first.0[0] + second.0[0]) / 2.0).round() as i32,
        ((first.0[1] + second.0[1]) / 2.0).round() as i32,
    ];
    let degrees = (second.0[1] - first.0[1])
        .atan2(second.0[0] - first.0[0])
        .to_degrees();
    let rotation_mdeg = crate::pad_geometry::angle((degrees * 1000.0).round() / 1000.0)
        .ok()?
        .rem_euclid(180_000);
    let slot = crate::pad_geometry::Slot {
        center,
        width,
        length,
        rotation_mdeg,
    };
    slot.validate().ok()?;
    Some(slot)
}

fn is_board_slot_contour(segments: &[crate::profile::Segment]) -> bool {
    segments.len() == 4
        && segments
            .iter()
            .filter(|segment| matches!(segment, crate::profile::Segment::Line { .. }))
            .count()
            == 2
        && segments
            .iter()
            .filter(|segment| matches!(segment, crate::profile::Segment::Arc { .. }))
            .count()
            == 2
}

fn circle(start: Point, mid: Point, end: Point) -> Option<([f64; 2], f64)> {
    let [ax, ay] = start.map(f64::from);
    let [bx, by] = mid.map(f64::from);
    let [cx, cy] = end.map(f64::from);
    let determinant = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if determinant.abs() < 1e-9 {
        return None;
    }
    let aa = ax * ax + ay * ay;
    let bb = bx * bx + by * by;
    let cc = cx * cx + cy * cy;
    let center = [
        (aa * (by - cy) + bb * (cy - ay) + cc * (ay - by)) / determinant,
        (aa * (cx - bx) + bb * (ax - cx) + cc * (bx - ax)) / determinant,
    ];
    let radius = (ax - center[0]).hypot(ay - center[1]);
    if ((bx - center[0]).hypot(by - center[1]) - radius).abs() > 1.0
        || ((cx - center[0]).hypot(cy - center[1]) - radius).abs() > 1.0
    {
        return None;
    }
    Some((center, radius))
}

fn keepout_zone(
    board: &Board,
    nets: &Nets,
    node: &Expr,
    index: usize,
    imported_keepouts: &mut Vec<ImportedKeepout>,
) -> Result<()> {
    if node.field("net").is_none() || nets.get(node)?.is_some() {
        return Err("KiCad keepout zones must be unassigned to a net".into());
    }
    if node
        .field("net_name")
        .is_some_and(|name| atom(name, 1).ok() != Some(""))
    {
        return Err("KiCad keepout zones must have an empty net name".into());
    }
    let layer_names: Vec<_> = if let Some(layer) = node.field("layer") {
        vec![atom(layer, 1)?]
    } else {
        field(node, "layers")?[1..]
            .iter()
            .map(Expr::atom)
            .collect::<Result<_>>()?
    };
    if layer_names.is_empty() {
        return Err("KiCad keepout zone has no copper layers".into());
    }
    let mut layers = BTreeSet::new();
    for name in layer_names {
        let key = match name {
            "F.Cu" => "Top".to_owned(),
            "B.Cu" => "Bottom".to_owned(),
            other => native_inner_layer(other, &board.inner_copper_layers)?,
        };
        layers.insert(key);
    }
    let settings = field(node, "keepout")?;
    let restriction = |name: &str| -> Result<bool> {
        let entry = settings
            .iter()
            .find(|entry| entry.tag() == Some(name))
            .ok_or_else(|| format!("KiCad keepout is missing {name}"))?;
        match atom(entry.list()?, 1)? {
            "allowed" => Ok(false),
            "not_allowed" => Ok(true),
            value => Err(format!("KiCad keepout {name} value {value} is unsupported").into()),
        }
    };
    let restrictions = crate::model::KeepoutRestrictions {
        tracks: restriction("tracks")?,
        vias: restriction("vias")?,
        pads: restriction("pads")?,
        pours: restriction("copperpour")?,
        components: restriction("footprints")?,
    };
    let contours: Vec<_> = node
        .list()?
        .iter()
        .filter(|entry| entry.tag() == Some("polygon"))
        .collect();
    if contours.len() != 1 {
        return Err(
            "KiCad keepout requires exactly one polygon outline; holes are unsupported".into(),
        );
    }
    let points = field(contours[0], "pts")?[1..]
        .iter()
        .map(|entry| point(xy(entry.list()?)?))
        .collect::<Result<Vec<_>>>()?;
    let polygon = crate::model::Polygon::new(points)?;
    imported_keepouts.push(ImportedKeepout {
        source_index: index,
        layers,
        polygon,
        restrictions,
    });
    Ok(())
}

fn finalize_keepouts(board: &mut Board, preview: &mut Preview, imported: Vec<ImportedKeepout>) {
    let mut all_layers = BTreeSet::from(["Top".to_owned(), "Bottom".to_owned()]);
    all_layers.extend(board.inner_copper_layers.iter().cloned());
    let mut groups = BTreeMap::<
        (Vec<Point>, [bool; 5]),
        (
            BTreeSet<String>,
            Vec<usize>,
            crate::model::KeepoutRestrictions,
        ),
    >::new();
    for keepout in imported {
        let restrictions = keepout.restrictions;
        let flags = [
            restrictions.tracks,
            restrictions.vias,
            restrictions.pads,
            restrictions.pours,
            restrictions.components,
        ];
        let group = groups
            .entry((canonical_polygon(keepout.polygon.points()), flags))
            .or_insert_with(|| (BTreeSet::new(), Vec::new(), restrictions));
        group.0.extend(keepout.layers);
        group.1.push(keepout.source_index);
    }
    for ((points, _), (layers, mut source_indices, restrictions)) in groups {
        source_indices.sort_unstable();
        let first = source_indices[0];
        let scoped_layers = (layers != all_layers).then(|| {
            let mut selected: Vec<_> = layers
                .iter()
                .map(|layer| match layer.as_str() {
                    "Top" => "top".to_owned(),
                    "Bottom" => "bottom".to_owned(),
                    _ => layer.clone(),
                })
                .collect();
            selected.sort_unstable();
            selected
        });
        if let Some(selected) = &scoped_layers
            && let Err(error) = crate::model::Keepout::validate_layers(
                selected,
                &board.inner_copper_layers,
                &restrictions,
            )
        {
            let message = format!("KiCad keepout zone {first}: {error}");
            preview.unsupported_geometry.push(message.clone());
            preview.fallback(
                format!("KiCadKeepout{first}"),
                "copper_keepout",
                "unsupported",
                message,
            );
            continue;
        }
        let id = format!("kicad-keepout-{first}");
        let polygon = match crate::model::Polygon::new(points) {
            Ok(polygon) => polygon,
            Err(error) => {
                preview
                    .unsupported_geometry
                    .push(format!("KiCad keepout zone {first}: {error}"));
                continue;
            }
        };
        board.keepouts.insert(
            id.clone(),
            crate::model::Keepout::RestrictedPolygon {
                polygon: polygon.clone(),
                restrictions: restrictions.clone(),
                layers: scoped_layers,
            },
        );
        preview.objects.push(json!({
            "kind":"copper_keepout", "id":id, "source_indices":source_indices,
            "layers":layers, "polygon_um":polygon.points(), "restrictions":restrictions
        }));
    }
}

fn canonical_polygon(points: &[Point]) -> Vec<Point> {
    let open = if points.first() == points.last() {
        &points[..points.len() - 1]
    } else {
        points
    };
    let mut candidates = Vec::with_capacity(open.len() * 2);
    for sequence in [open.to_vec(), open.iter().rev().copied().collect()] {
        for offset in 0..sequence.len() {
            candidates.push(
                sequence[offset..]
                    .iter()
                    .chain(&sequence[..offset])
                    .copied()
                    .collect::<Vec<_>>(),
            );
        }
    }
    candidates.into_iter().min().unwrap_or_default()
}

fn zone(
    board: &mut Board,
    preview: &mut Preview,
    nets: &Nets,
    node: &Expr,
    index: usize,
    imported_keepouts: &mut Vec<ImportedKeepout>,
) -> Result<()> {
    if node.field("keepout").is_some() {
        return keepout_zone(board, nets, node, index, imported_keepouts);
    }
    let net = nets
        .get(node)?
        .ok_or("KiCad copper zone must reference a declared net")?
        .to_owned();
    if node.field("layer").is_some() && node.field("layers").is_some() {
        return Err(
            "KiCad copper zones must use either one layer or an explicit layer list".into(),
        );
    }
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
    if layers.len() > 1
        && node
            .list()?
            .iter()
            .filter(|entry| entry.tag() == Some("filled_polygon"))
            .any(|polygon| polygon.field("layer").is_none())
    {
        return Err("multilayer KiCad zones with shared fill contours are unsupported".into());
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
    let mut copy_ids = Vec::new();
    for layer in &layers {
        let suffix = match layer {
            crate::geometry::CopperLayer::Top => "top".to_owned(),
            crate::geometry::CopperLayer::Bottom => "bottom".to_owned(),
            crate::geometry::CopperLayer::Inner(index) => board.inner_copper_layers[*index].clone(),
        };
        let id = format!("kicad-zone-{index}-{suffix}");
        copy_ids.push(id.clone());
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
                island_retention: None,
                minimum_width_um: None,
                connection,
                pad_overrides: BTreeMap::new(),
                via_connection: None,
                thermal_fallback: None,
                thermal_gap,
                spoke_width,
                thermal_spokes: None,
            },
        );
    }
    preview
        .objects
        .push(json!({"kind":"copper_zone","source_index":index,
        "net":net,"copies":copy_ids,"layers":layers.iter().map(|layer| match layer {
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

fn source_uuid(node: &Expr) -> Result<Option<String>> {
    node.field("uuid")
        .or_else(|| node.field("tstamp"))
        .map(|field| {
            let value = atom(field, 1)?;
            let canonical = value.len() == 36
                && value.bytes().enumerate().all(|(i, b)| {
                    if matches!(i, 8 | 13 | 18 | 23) {
                        b == b'-'
                    } else {
                        b.is_ascii_hexdigit()
                    }
                });
            if canonical {
                Ok(Some(value.to_ascii_lowercase()))
            } else if node.field("uuid").is_some() {
                Err(format!("invalid routed copper UUID {value:?}").into())
            } else {
                Ok(None)
            }
        })
        .transpose()
        .map(Option::flatten)
}

fn routed(
    board: &mut Board,
    nets: &Nets,
    node: &Expr,
    name: &str,
    board_tenting: Option<crate::apertures::ViaTenting>,
) -> Result<String> {
    let name = name.to_owned();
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
        board.locked_copper.insert(object.clone());
    }
    Ok(object)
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
    (path, models): (&Path, &super::models::ModelRoots),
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
    let model_origin = point(xy(at)?)?;
    for model in nodes.iter().filter(|child| child.tag() == Some("model")) {
        let source = model
            .list()?
            .get(1)
            .and_then(|value| value.atom().ok())
            .unwrap_or("<missing path>");
        if let Some(result) = models.probe(source) {
            match result.and_then(|asset| Ok((asset, super::models::attachment_transform(model)?)))
            {
                Ok((asset, transform)) => {
                    let text = models.text(&asset.sha256);
                    preview
                        .objects
                        .push(json!({"kind":"component_model","reference":reference,
                        "source":source,"sha256":asset.sha256,"bytes":asset.bytes,"transform":transform,"origin_um":transform.board_point([0;3],model_origin,angle,side,board.thickness_um())}));
                    preview.component_models.push(json!({"reference":reference,"source":source,
                        "status":"usable","sha256":asset.sha256,"bytes":asset.bytes,"transform":transform}));
                    board
                        .imported_models
                        .attach(&reference, asset, text, transform);
                }
                Err(error) => {
                    let status = if error
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound)
                    {
                        "missing"
                    } else if error.to_string().starts_with("unsupported model file type")
                        || error.to_string().starts_with("remote model reference")
                    {
                        "unsupported"
                    } else {
                        "invalid"
                    };
                    preview
                        .component_models
                        .push(json!({"reference":reference,"source":source,
                        "status":status,"reason":error.to_string()}));
                    board.imported_models.omit(&reference, status);
                    let reason = if error.to_string().starts_with("remote model reference") {
                        format!("remote model reference {source:?} is not supported")
                    } else {
                        format!("invalid model reference {source:?}: {error}")
                    };
                    preview.fallback(reference.clone(), "external_3d_model", "omitted", reason);
                }
            }
            continue;
        }
        preview.fallback(
            reference.clone(),
            "external_3d_model",
            "omitted",
            format!("KiCad model reference {source:?} and its transform are not resolved or copied by board import"),
        );
    }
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
            if id(number).is_ok() {
                preview
                    .endpoint_aliases
                    .push(json!({"kind":"pin_id_conflict",
                    "reference":reference,"source_number":number,"source_selector":ordinal,
                    "source_byte_range":pad.span().map(|range| [range.start,range.end])}));
            }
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
            let endpoint = format!("{reference}.{pin}");
            preview
                .source_graph
                .entry(net.to_owned())
                .or_default()
                .insert(endpoint.clone());
            endpoints.push((net, endpoint));
        }
    }
    let part = format!("KiCadFootprint{index}");
    let settings = Options {
        id: Some(part.clone()),
        pin_map: aliases,
        source: models.enabled().then(|| {
            let filename = path
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
                .unwrap_or("board");
            format!(
                "KiCad {} ({filename})",
                atom(nodes, 1).unwrap_or("footprint")
            )
        }),
        ..Options::default()
    };
    let parsed = parse_footprint(
        node,
        path,
        settings,
        placement_angle,
        Some(apertures),
        Some(&board.inner_copper_layers),
    )?;
    for mut approximation in parsed
        .preview
        .objects
        .into_iter()
        .filter(|entry| entry["kind"] == "courtyard_approximation")
    {
        approximation["reference"] = json!(reference);
        preview.objects.push(approximation);
    }
    preview
        .unsupported_primitives
        .extend(parsed.preview.unsupported_primitives);
    for mut mapping in parsed.preview.endpoint_aliases {
        mapping["reference"] = json!(reference);
        if let Some(pin) = mapping["native_pin"].as_str() {
            mapping["native_endpoint"] = json!(format!("{reference}.{pin}"));
        }
        preview.endpoint_aliases.push(mapping);
    }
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
            pad.layer_overrides = pad_geometry::local_layer_overrides(
                &pad.layer_overrides,
                crate::model::ComponentTransform::from_mdeg([0, 0], 0, Side::Bottom),
                Side::Bottom,
            )?;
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
        .push(json!({"kind":"component","reference":reference,"side":side,
            "source_transform":{"at_um":model_origin,"rotation_deg":placement_angle,"side":side},
            "native_transform":{"at_um":model_origin,"rotation_mdeg":angle,"side":side}}));
    Ok(())
}

fn compare_connectivity(
    source: &BTreeMap<String, BTreeSet<String>>,
    native: &BTreeMap<String, BTreeSet<String>>,
) -> serde_json::Value {
    fn edges(graph: &BTreeMap<String, BTreeSet<String>>) -> BTreeSet<(&str, &str)> {
        graph
            .iter()
            .flat_map(|(net, pads)| pads.iter().map(move |pad| (net.as_str(), pad.as_str())))
            .collect()
    }
    let source = edges(source);
    let native = edges(native);
    let missing = source.difference(&native).collect::<Vec<_>>();
    let unexpected = native.difference(&source).collect::<Vec<_>>();
    json!({"matches":missing.is_empty()&&unexpected.is_empty(),
        "source_connection_count":source.len(),"native_connection_count":native.len(),
        "missing":missing,"unexpected":unexpected})
}

#[cfg(test)]
#[test]
fn connectivity_import_detects_a_missing_pin_with_equal_net_counts() {
    let source = BTreeMap::from([("A".into(), BTreeSet::from(["R1.1".into(), "R2.1".into()]))]);
    let native = BTreeMap::from([("A".into(), BTreeSet::from(["R1.1".into()]))]);
    let report = compare_connectivity(&source, &native);
    assert_eq!(report["matches"], false);
    assert_eq!(report["missing"], json!([["A", "R2.1"]]));
}

#[cfg(test)]
#[test]
fn mirrored_backside_text_uses_back_face_strokes() {
    let source = r#"(gr_text "R" (at 4 5) (effects (font (size 1 1) (thickness 0.15)) (justify top left mirror)))"#;
    let node = sexpr::parse(source).unwrap();
    let text = silk_text(&node, Side::Bottom, "R").unwrap().unwrap();
    assert!(
        text.strokes()
            .iter()
            .all(|stroke| stroke.side == Side::Bottom
                && stroke.a[0] <= 4000
                && stroke.b[0] <= 4000)
    );
    assert!(silk_text(&node, Side::Top, "R").is_err());
}

#[cfg(test)]
#[test]
fn silk_import_retains_fractional_rotation_in_the_strokes() {
    let source = r#"(gr_text "L" (at 4 5 22.5) (effects (font (size 1 1) (thickness 0.15)) (justify top left)))"#;
    let text = silk_text(&sexpr::parse(source).unwrap(), Side::Top, "L")
        .unwrap()
        .unwrap();
    assert_eq!(text.rotation_mdeg, Some(22500));
    let strokes = text.strokes();
    assert!(
        strokes
            .iter()
            .any(|stroke| stroke.a[0] != stroke.b[0] && stroke.a[1] != stroke.b[1])
    );
}
