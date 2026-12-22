mod footprint;
mod padstack;

use crate::model::{Assembly, Board, Footprint, PadSpec, Result, Side, SilkLine, TrackLayer};
use crate::parts;
use crate::pour::{Connection, Pour, ThermalSpokes};
use crate::project::publish_atomic;
use footprint::{Frame, artwork, coordinates, copper, mm, quoted, silk};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::{Cursor, Write as _};
use std::path::Path;
use zip::{ZipWriter, write::SimpleFileOptions};

fn zone_uuid(id: &str, identity: &str) -> String {
    let digest = Sha256::digest(format!("etchline-kicad-zone:{id}:{identity}"));
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x50;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

fn write_zone(
    out: &mut String,
    id: &str,
    pour: &Pour,
    board: &Board,
    nets: &BTreeMap<&str, usize>,
) -> Result<()> {
    let resolved_name = board
        .resolved_net_names()
        .get(&pour.net)
        .cloned()
        .unwrap_or_else(|| pour.net.clone());
    let net = nets
        .get(resolved_name.as_str())
        .ok_or("copper zone net is not declared")?;
    let (layer, identity) = match pour.layer {
        crate::geometry::CopperLayer::Top => (copper(Side::Top).to_owned(), "Top".to_owned()),
        crate::geometry::CopperLayer::Bottom => {
            (copper(Side::Bottom).to_owned(), "Bottom".to_owned())
        }
        crate::geometry::CopperLayer::Inner(index) => {
            let name = pour
                .inner_layer_name
                .as_deref()
                .ok_or("inner copper zone has no stable layer name")?;
            let resolved = board
                .inner_copper_layers
                .get(index)
                .ok_or("inner copper zone layer is outside stackup")?;
            if name != resolved {
                return Err("inner copper zone layer name does not match stackup".into());
            }
            (format!("In{}.Cu", index + 1), format!("Inner({index})"))
        }
    };
    let clearance = pour
        .clearance_um
        .unwrap_or(0)
        .max(board.copper_clearance(Some(&pour.net), None) as i32);
    let mut points = pour.polygon.clone().unwrap_or_else(|| {
        [
            pour.bounds.min,
            [pour.bounds.max[0], pour.bounds.min[1]],
            pour.bounds.max,
            [pour.bounds.min[0], pour.bounds.max[1]],
        ]
        .to_vec()
    });
    if points.first() == points.last() {
        points.pop();
    }
    write!(
        out,
        "  (zone (net {net}) (net_name {}) (layer \"{layer}\") (uuid {}) (name {}) (hatch edge 0.5) (priority {})",
        quoted(&pour.net),
        zone_uuid(id, &identity),
        quoted(id),
        pour.priority
    )?;
    match pour.connection {
        Connection::Solid => {
            write!(out, " (connect_pads yes (clearance {}))", mm(clearance))?;
            out.push_str(" (fill yes)");
        }
        Connection::Thermal => {
            let gap = pour.thermal_gap.ok_or("thermal pour has no thermal gap")?;
            let width = pour.spoke_width.ok_or("thermal pour has no spoke width")?;
            write!(out, " (connect_pads (clearance {}))", mm(clearance))?;
            write!(
                out,
                " (min_thickness {}) (fill yes (thermal_gap {}) (thermal_bridge_width {}))",
                mm(board.net_rules(&pour.net).trace_width),
                mm(gap),
                mm(width)
            )?;
        }
    }
    let mut contours = vec![points];
    contours.extend(pour.cutouts.iter().cloned());
    for mut contour in contours {
        if contour.first() == contour.last() {
            contour.pop();
        }
        out.push_str(" (polygon (pts");
        for point in contour {
            write!(out, " (xy {})", coordinates(point))?;
        }
        out.push_str("))");
    }
    out.push_str(")\n");
    Ok(())
}

fn write_keepout_zone(
    out: &mut String,
    id: &str,
    keepout: &crate::model::Keepout,
    board: &Board,
) -> Result<()> {
    let restrictions = keepout.restrictions();
    let options = [
        ("tracks", restrictions.tracks),
        ("vias", restrictions.vias),
        ("pads", restrictions.pads),
        ("copperpour", restrictions.pours),
        ("footprints", restrictions.components),
    ];
    for (layer_index, name) in board.copper_layer_names().enumerate() {
        if !keepout.includes_layer(name) {
            continue;
        }
        let layer = kicad_copper_layer(layer_index, board.inner_copper_layers.len());
        let identity = match layer_index {
            0 => "Top".to_owned(),
            index if index == board.inner_copper_layers.len() + 1 => "Bottom".to_owned(),
            index => format!("Inner({})", index - 1),
        };
        write!(
            out,
            "  (zone (net 0) (net_name \"\") (layer \"{layer}\") (uuid {}) (name {}) (keepout",
            zone_uuid(id, &format!("Keepout({identity})")),
            quoted(id)
        )?;
        for (name, blocked) in options {
            write!(
                out,
                " ({name} {})",
                if blocked { "not_allowed" } else { "allowed" }
            )?;
        }
        out.push_str(") (fill yes (thermal_gap 0.25) (thermal_bridge_width 0.25))");
        for mut contour in keepout.contours() {
            if contour.first() == contour.last() {
                contour.pop();
            }
            out.push_str(" (polygon (pts");
            for point in contour {
                write!(out, " (xy {})", coordinates(point))?;
            }
            out.push_str("))");
        }
        out.push_str(")\n");
    }
    Ok(())
}

fn write_net_classes(out: &mut String, board: &Board, nets: &BTreeMap<&str, usize>) -> Result<()> {
    let resolved_names = board.resolved_net_names();
    let classes = std::iter::once(("Default", &crate::rules::DEFAULT_CLASS)).chain(
        board
            .net_classes
            .iter()
            .filter(|(name, _)| name.as_str() != crate::rules::DEFAULT)
            .map(|(name, class)| (name.as_str(), class)),
    );
    for (name, class) in classes {
        let (via_land, via_drill) = if name == "Default" {
            (crate::model::VIA[0], crate::model::VIA[1])
        } else {
            (class.via_land, class.via_drill)
        };
        let members = nets.keys().filter(|net| {
            let assigned = board.class_name(net);
            if name == "Default" {
                assigned == crate::rules::DEFAULT
            } else {
                assigned == name
            }
        });
        writeln!(
            out,
            "  (net_class {} \"\" (clearance {}) (trace_width {}) (via_dia {}) (via_drill {})",
            quoted(name),
            mm(class.clearance),
            mm(class.trace_width),
            mm(via_land),
            mm(via_drill)
        )?;
        for member in members {
            if resolved_names
                .get(*member)
                .is_some_and(|root| root == *member)
                && nets.contains_key(member)
            {
                writeln!(out, "    (add_net {})", quoted(member))?;
            }
        }
        out.push_str("  )\n");
    }
    Ok(())
}

fn reject_stack_loss(board: &Board) -> Result<()> {
    let mut unsupported = Vec::new();
    for (reference, component) in &board.components {
        for (pin, pad) in &component.pads {
            let mut overrides = pad.layer_overrides.clone();
            crate::pad_geometry::normalize_pad_layer_overrides(board, pad, &mut overrides);
            if !overrides.is_empty() {
                unsupported.push(format!("{reference}.{pin}"));
            }
        }
    }
    if unsupported.is_empty() {
        return Ok(());
    }
    Err(format!(
        "KiCad export cannot preserve per-layer pad stacks: {}",
        unsupported.join(", ")
    )
    .into())
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BoardVersion {
    Legacy,
    Modern,
}

pub(crate) const MODERN_BOARD_VERSION: u32 = 20241229;

pub(crate) fn board(
    board: &Board,
    revision: u64,
    path: &Path,
    mode: Option<BoardVersion>,
) -> Result<Value> {
    let mut stacks = BTreeMap::new();
    for (reference, component) in &board.components {
        for (pin, pad) in &component.pads {
            let id = format!("{reference}.{pin}");
            if let Some(stack) = padstack::for_pad(board, pad).map_err(|error| {
                format!("KiCad export cannot preserve per-layer pad stacks: {id}: {error}")
            })? {
                stacks.insert(id, stack);
            }
        }
    }
    let via_overrides = crate::apertures::has_via_tenting(board);
    if via_overrides && !matches!(mode, Some(BoardVersion::Modern)) {
        return Err(
            "KiCad export cannot preserve Etchline via tenting settings in legacy mode".into(),
        );
    }
    let version = match mode {
        Some(BoardVersion::Legacy) if !stacks.is_empty() => {
            return Err("Legacy KiCad export cannot preserve per-layer pad stacks".into());
        }
        Some(BoardVersion::Modern) => MODERN_BOARD_VERSION,
        _ if !stacks.is_empty() => MODERN_BOARD_VERSION,
        _ => 20240108,
    };
    if !board.stale_routes.is_empty() {
        return Err("resolve stale routes before exporting a KiCad board".into());
    }
    let rect = board.outline.ok_or("KiCad export requires an outline")?;
    let thickness = mm(board.thickness_um());
    let mut layer_definitions = String::from("(0 \"F.Cu\" signal)");
    for (index, name) in board.inner_copper_layers.iter().enumerate() {
        if name == &format!("In{}", index + 1) {
            write!(
                layer_definitions,
                " ({} \"In{}.Cu\" signal)",
                index + 1,
                index + 1
            )?;
        } else {
            write!(
                layer_definitions,
                " ({} \"In{}.Cu\" signal {})",
                index + 1,
                index + 1,
                quoted(name)
            )?;
        }
    }
    layer_definitions.push_str(" (31 \"B.Cu\" signal)");
    let mut out = format!(
        "(kicad_pcb (version {version}) (generator \"etchline\")
  (general (thickness {thickness}))
  (paper \"A4\")
  (layers {layer_definitions}
    (34 \"B.Paste\" user) (35 \"F.Paste\" user)
    (36 \"B.SilkS\" user \"B.Silkscreen\") (37 \"F.SilkS\" user \"F.Silkscreen\")
    (38 \"B.Mask\" user) (39 \"F.Mask\" user)
    (44 \"Edge.Cuts\" user) (46 \"B.CrtYd\" user \"B.Courtyard\") (47 \"F.CrtYd\" user \"F.Courtyard\")
    (48 \"B.Fab\" user) (49 \"F.Fab\" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 \"\")
",
    );
    let resolved_names = board.resolved_net_names();
    let electrical_nets = resolved_names.values().cloned().collect::<BTreeSet<_>>();
    let nets: BTreeMap<_, _> = electrical_nets
        .iter()
        .enumerate()
        .map(|(index, name)| (name.as_str(), index + 1))
        .collect();
    let endpoints: BTreeMap<_, _> = board
        .nets
        .iter()
        .flat_map(|(name, endpoints)| {
            let canonical = resolved_names
                .get(name)
                .map_or(name.as_str(), String::as_str);
            let net = (nets[canonical], canonical);
            endpoints
                .iter()
                .map(move |endpoint| (endpoint.as_str(), net))
        })
        .collect();
    for (name, index) in &nets {
        writeln!(out, "  (net {index} {})", quoted(name))?;
    }
    write_net_classes(&mut out, board, &nets)?;
    let mut omissions = vec![
        "Native schematics, differential-pair constraints, custom design rules, and assembly variants are outside KiCad board export.".to_owned(),
        "Copper and dielectric layer thicknesses and materials are not modeled; only layer order and nominal board thickness are exported.".to_owned(),
    ];
    let pours = board
        .pour
        .iter()
        .map(|pour| ("legacy", pour))
        .chain(board.pours.iter().map(|(id, pour)| (id.as_str(), pour)));
    for (id, pour) in pours {
        write_zone(&mut out, id, pour, board, &nets)?;
        if pour.via_connection.is_some() {
            omissions.push(format!("Copper zone {id} explicit via relief is omitted."));
        }
        if !pour.pad_overrides.is_empty() {
            omissions.push(format!(
                "Copper zone {id} per-pad connection overrides are omitted."
            ));
        }
        if pour.minimum_width_um.is_some() {
            omissions.push(format!(
                "Copper zone {id} minimum width opening is an Etchline fill option."
            ));
        }
        omissions.push(format!(
            "Copper zone {id} fill is recalculated by KiCad and may differ from Etchline's resolved fill."
        ));
        if pour
            .thermal_spokes
            .is_some_and(|mode| mode != ThermalSpokes::AxisAligned)
        {
            omissions.push(format!(
                "Copper zone {id} thermal spoke orientation is not preserved by KiCad."
            ));
        }
    }
    for (id, keepout) in &board.keepouts {
        write_keepout_zone(&mut out, id, keepout, board)?;
    }
    let mut consumed_holes = BTreeSet::new();
    for (reference, component) in &board.components {
        let frame = Frame {
            at: component.at,
            rotation_mdeg: component.pose_rotation_mdeg(),
        };
        let source = board.footprint(&component.part, component.library_revision, parts::get)?;
        let name = source
            .geometry
            .kicad_name
            .as_deref()
            .unwrap_or(&component.part);
        let layer = copper(component.side);
        let at = coordinates(component.at);
        if component.rotation_mdeg.is_some()
            && component.pads.values().any(|pad| {
                frame.rounds_position(pad.a.map(f64::from))
                    || frame.rounds_position(pad.b.map(f64::from))
                    || pad
                        .slot
                        .is_some_and(|slot| frame.rounds_position(slot.center.map(f64::from)))
            })
        {
            omissions.push(format!(
                "Component {reference} local pad coordinates were rounded to KiCad's 1 µm grid."
            ));
        }
        let angle = component.rotation_mdeg.map_or_else(
            || (-component.rotation).to_string(),
            |rotation| format!("{:.3}", -f64::from(rotation) / 1000.0),
        );
        writeln!(
            out,
            "  (footprint {} (layer \"{layer}\") (at {at} {angle})",
            quoted(name),
        )?;
        footprint::reference(&mut out, reference, component.side)?;
        let (assembly, _) = crate::fab::assembly::classification(board, component);
        footprint::attr(&mut out, assembly)?;
        footprint::courtyards(&mut out, &source, component.side)?;
        for (pin, pad) in &component.pads {
            let label = source.geometry.pad_numbers.get(pin).unwrap_or(pin);
            let mut spec = PadSpec {
                a: pad.a,
                b: pad.b,
                diameter: pad.diameter,
                drill: pad.drill,
                drill_offset: pad.drill_offset,
                slot: pad.slot,
                shape: pad.shape.clone(),
                opposite: None,
                layer_overrides: Default::default(),
                apertures: pad.aperture_overrides.over(pad.aperture_defaults),
            };
            let endpoint = format!("{reference}.{pin}");
            let stack = stacks.get(&endpoint);
            if let Some(stack) = stack {
                spec.a = stack.front.a;
                spec.b = stack.front.b;
                spec.diameter = stack.front.diameter;
                spec.shape = stack.front.shape.clone();
            }
            let to_paste =
                assembly == Some(Assembly::Smd) && !component.mechanical_pads.contains(pin);
            footprint::pad(
                &mut out,
                label,
                &spec,
                frame,
                pad.side,
                to_paste,
                footprint::PadOutput {
                    net: endpoints.get(endpoint.as_str()).copied(),
                    stack: stack.map(|stack| stack.sexpr.as_str()),
                },
            )
            .map_err(|error| format!("{endpoint}: {error}"))?;
        }
        let prefix = format!("{reference}.hole.");
        for (name, hole) in board
            .holes
            .range(prefix.clone()..)
            .take_while(|(name, _)| name.starts_with(&prefix))
        {
            footprint::hole(&mut out, hole, frame)?;
            consumed_holes.insert(name.as_str());
        }
        out.push_str("  )\n");
    }
    if board
        .holes
        .iter()
        .any(|(name, hole)| !consumed_holes.contains(name.as_str()) && hole.slot.is_none())
    {
        out.push_str("  (footprint \"Etchline:BoardHoles\" (layer \"F.Cu\") (at 0 0)\n");
        let mut name = "EtchlineHoles".to_owned();
        while board.components.contains_key(&name) {
            name.push('_');
        }
        footprint::reference(&mut out, &name, Side::Top)?;
        for (name, hole) in &board.holes {
            if !consumed_holes.contains(name.as_str()) && hole.slot.is_none() {
                footprint::hole(&mut out, hole, Frame::default())?;
                consumed_holes.insert(name.as_str());
            }
        }
        out.push_str("  )\n");
    }
    for (name, track) in &board.tracks {
        if track.taper_end_width_um.is_some() {
            return Err(format!("KiCad board export cannot represent tapered track {name}").into());
        }
        let layer = match &track.layer {
            TrackLayer::Outer { side } => copper(*side).to_owned(),
            TrackLayer::Inner { layer } => {
                let index = board
                    .inner_copper_layers
                    .iter()
                    .position(|candidate| candidate == layer)
                    .ok_or_else(|| format!("unknown inner track layer {layer}"))?;
                format!("In{}.Cu", index + 1)
            }
        };
        let canonical = resolved_names
            .get(&track.net)
            .map_or(track.net.as_str(), String::as_str);
        let net = nets.get(canonical).ok_or("track net is not declared")?;
        let a = coordinates(track.a);
        let b = coordinates(track.b);
        let width = mm(track.width);
        let locked = if board.locked_copper.contains(&format!("track/{name}")) {
            " (locked yes)"
        } else {
            ""
        };
        if let Some(arc) = &track.arc {
            let mid = coordinates(arc.mid);
            let locked = if locked.is_empty() { "" } else { " (locked)" };
            writeln!(
                out,
                "  (arc (start {a}) (mid {mid}) (end {b}) (width {width}) (layer \"{layer}\") (net {net}){locked})"
            )?;
        } else {
            writeln!(
                out,
                "  (segment (start {a}) (end {b}) (width {width}) (layer \"{layer}\") (net {net}){locked})"
            )?;
        }
    }
    for (name, via) in &board.vias {
        let canonical = resolved_names
            .get(&via.net)
            .map_or(via.net.as_str(), String::as_str);
        let net = nets.get(canonical).ok_or("via net is not declared")?;
        let at = coordinates(via.at);
        let size = mm(via.diameter);
        let drill = mm(via.drill);
        let (from, to, partial) = if let Some(span) = &via.span {
            let (from, to) = span.indices(&board.inner_copper_layers)?;
            (
                kicad_copper_layer(from, board.inner_copper_layers.len()),
                kicad_copper_layer(to, board.inner_copper_layers.len()),
                from != 0 || to != board.inner_copper_layers.len() + 1,
            )
        } else {
            ("F.Cu".to_owned(), "B.Cu".to_owned(), false)
        };
        let via_type = if partial { "blind " } else { "" };
        let locked = if board.locked_copper.contains(&format!("via/{name}")) {
            " (locked yes)"
        } else {
            ""
        };
        let tenting = match (
            crate::apertures::via_tented_on(board, via, Side::Top),
            crate::apertures::via_tented_on(board, via, Side::Bottom),
        ) {
            (true, true) => "front back",
            (true, false) => "front",
            (false, true) => "back",
            (false, false) => "none",
        };
        writeln!(
            out,
            "  (via {via_type}(at {at}) (size {size}) (drill {drill}) (layers \"{from}\" \"{to}\") (net {net}) (tenting {tenting}){locked})"
        )?;
    }
    let [[x, y], [u, v]] = [rect.min, rect.max];
    let rectangle = [[x, y], [u, y], [u, v], [x, v]];
    let line = |out: &mut String, a, b| {
        artwork(
            out,
            "gr_line",
            "Edge.Cuts",
            &SilkLine {
                a,
                b,
                width: 50,
                side: Side::Top,
            },
        )
    };
    if let Some(profile) = &board.profile {
        for segments in profile.segment_contours() {
            for segment in segments {
                match segment {
                    crate::profile::Segment::Line { start, end } => line(&mut out, start, end)?,
                    crate::profile::Segment::Arc { start, mid, end } => {
                        writeln!(
                            out,
                            "  (gr_arc (start {}) (mid {}) (end {}) (stroke (width 0.05) (type default)) (layer \"Edge.Cuts\"))",
                            coordinates(start),
                            coordinates(mid),
                            coordinates(end),
                        )?;
                    }
                }
            }
        }
    } else {
        for (a, b) in crate::profile::edges(&rectangle) {
            line(&mut out, a, b)?;
        }
    }
    for (name, hole) in &board.holes {
        if consumed_holes.contains(name.as_str()) {
            continue;
        }
        let Some(slot) = hole.slot else {
            continue;
        };
        let [a, b] = slot.ends();
        let radius = f64::from(slot.width) / 2.0;
        let normal = crate::pad_geometry::rotated([0.0, radius], slot.rotation_mdeg)
            .map(|value| value.round() as i32);
        let tangent = crate::pad_geometry::rotated([radius, 0.0], slot.rotation_mdeg)
            .map(|value| value.round() as i32);
        let plus_a = [a[0] + normal[0], a[1] + normal[1]];
        let plus_b = [b[0] + normal[0], b[1] + normal[1]];
        let minus_b = [b[0] - normal[0], b[1] - normal[1]];
        let minus_a = [a[0] - normal[0], a[1] - normal[1]];
        line(&mut out, plus_a, plus_b)?;
        writeln!(
            out,
            "  (gr_arc (start {}) (mid {}) (end {}) (stroke (width 0.05) (type default)) (layer \"Edge.Cuts\"))",
            coordinates(plus_b),
            coordinates([b[0] + tangent[0], b[1] + tangent[1]]),
            coordinates(minus_b)
        )?;
        line(&mut out, minus_b, minus_a)?;
        writeln!(
            out,
            "  (gr_arc (start {}) (mid {}) (end {}) (stroke (width 0.05) (type default)) (layer \"Edge.Cuts\"))",
            coordinates(minus_a),
            coordinates([a[0] - tangent[0], a[1] - tangent[1]]),
            coordinates(plus_a)
        )?;
        omissions.push(format!("Board slot {name} is exported as Edge.Cuts geometry; import does not yet reconstruct board-level slots."));
    }
    for marking in crate::silk::artwork(board) {
        for line in marking.lines {
            artwork(&mut out, "gr_line", silk(line.side), &line)?;
        }
    }
    out.push_str(")\n");
    publish_atomic(path, |writer| Ok(writer.write_all(out.as_bytes())?))?;
    let sidecar = if let Some(stackup) = &board.physical_stackup {
        let path = path.with_extension("etchline-stackup.json");
        let data = serde_json::to_vec_pretty(&json!({"format":1,"physical_stackup":stackup}))?;
        publish_atomic(&path, |writer| {
            writer.write_all(&data)?;
            writer.write_all(b"\n")?;
            Ok(())
        })?;
        Some(crate::native_path::encode(&path))
    } else {
        None
    };
    let rule_regions_sidecar = if board.rule_regions.is_empty() {
        None
    } else {
        let path = path.with_extension("etchline-rules.json");
        let data = serde_json::to_vec_pretty(&json!({
            "format": 1,
            "rule_regions": board.rule_regions,
        }))?;
        publish_atomic(&path, |writer| {
            writer.write_all(&data)?;
            writer.write_all(b"\n")?;
            Ok(())
        })?;
        Some(crate::native_path::encode(&path))
    };
    if !board.locked_components.is_empty() {
        omissions
            .push("Etchline component placement locks are absent from the KiCad board.".to_owned());
    }
    Ok(
        json!({"revision":revision,"kicad_pcb":crate::native_path::encode(path),"stackup_sidecar":sidecar,"rule_regions_sidecar":rule_regions_sidecar,"omissions":omissions}),
    )
}

fn kicad_copper_layer(index: usize, inner_count: usize) -> String {
    match index {
        0 => "F.Cu".to_owned(),
        index if index == inner_count + 1 => "B.Cu".to_owned(),
        index => format!("In{index}.Cu"),
    }
}

pub(crate) fn library(board: &Board, revision: u64, path: &Path) -> Result<Value> {
    reject_stack_loss(board)?;
    let mut footprints: BTreeMap<(&str, u32), Footprint> = BTreeMap::new();
    for item in board
        .components
        .values()
        .map(|c| (c.part.as_str(), c.library_revision))
        .chain(
            board
                .unplaced
                .values()
                .map(|c| (c.part.as_str(), c.library_revision)),
        )
    {
        if let std::collections::btree_map::Entry::Vacant(slot) = footprints.entry(item) {
            slot.insert(board.footprint(item.0, item.1, parts::get)?);
        }
    }
    for (part, revisions) in &board.custom {
        for (rev, footprint) in revisions {
            footprints
                .entry((part, *rev))
                .or_insert_with(|| footprint.clone());
        }
    }
    for (part, revisions) in &board.library {
        for (rev, record) in revisions {
            footprints
                .entry((part, *rev))
                .or_insert_with(|| record.footprint.clone());
        }
    }
    if footprints.is_empty() {
        return Err("the selected revision contains no footprints".into());
    }
    let mut used = BTreeSet::new();
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for ((part, rev), asset) in &footprints {
        let mut name = format!("{}-r{rev}", part.replace(':', "__"));
        while !used.insert(name.to_ascii_lowercase()) {
            name.push('_');
        }
        let data =
            footprint::library(asset, &name).map_err(|error| format!("{part}@{rev}: {error}"))?;
        archive.start_file(
            format!("Etchline.pretty/{name}.kicad_mod"),
            SimpleFileOptions::default(),
        )?;
        archive.write_all(data.as_bytes())?;
    }
    let contents = archive.finish()?.into_inner();
    publish_atomic(path, |out| Ok(out.write_all(&contents)?))?;
    Ok(
        json!({"revision":revision,"zip":crate::native_path::encode(path),"footprint_count":footprints.len()}),
    )
}

#[cfg(test)]
#[test]
fn unsupported_pad_stack_preserves_existing_kicad_artifacts() {
    let mut design = Board {
        inner_copper_layers: vec!["plane".into()],
        ..Default::default()
    };
    for edit in [
        json!({"op":"outline","min":[0,0],"max":[25,20]}),
        json!({"op":"place","id":"J1","part":"POWER-2","library_revision":1,
               "at":[10,10],"rotation":0,"side":"top"}),
    ] {
        crate::model::edit(
            &mut design,
            serde_json::from_value(edit).unwrap(),
            parts::get,
        )
        .unwrap();
    }
    design
        .components
        .get_mut("J1")
        .unwrap()
        .pads
        .get_mut("POS")
        .unwrap()
        .layer_overrides
        .insert(
            "plane".into(),
            crate::pad_geometry::LayerLandOverride::Suppress,
        );

    let dir = std::env::temp_dir().join(format!("etchline-kicad-stacks-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let board_file = dir.join("output.kicad_pcb");
    let library_file = dir.join("footprints.zip");
    for file in [&board_file, &library_file] {
        std::fs::write(file, b"existing artifact").unwrap();
    }
    let board_error = board(&design, 0, &board_file, None).unwrap_err();
    let library_error = library(&design, 0, &library_file).unwrap_err();
    for (error, file) in [(board_error, board_file), (library_error, library_file)] {
        assert!(error.to_string().contains("per-layer pad stacks: J1.POS"));
        assert_eq!(std::fs::read(file).unwrap(), b"existing artifact");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
