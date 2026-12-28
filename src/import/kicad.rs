pub(super) mod board;
mod models;
pub(super) mod netlist;
mod nets;
use super::{
    Plan, Preview,
    sexpr::{self, Expr},
};
use crate::model::{
    Assembly, Body, Footprint, FootprintGeometry, MechanicalHole, PadSpec, Rect, RectInput, Result,
    Side, SilkLine, id, point, size, um,
};
use crate::pad_geometry::{Slot, angle, rotated};
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Options {
    id: Option<String>,
    library_revision: Option<u32>,
    source: Option<String>,
    pin_map: BTreeMap<String, Option<String>>,
    assembly: Option<Assembly>,
    body: Option<BodyInput>,
    courtyard: Option<RectInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BodyInput {
    min: [f64; 2],
    max: [f64; 2],
    height: f64,
}

fn atom(values: &[Expr], index: usize) -> Result<&str> {
    values.get(index).ok_or("missing KiCad argument")?.atom()
}

fn number(values: &[Expr], index: usize) -> Result<f64> {
    let value: f64 = atom(values, index)?.parse()?;
    if !value.is_finite() {
        return Err("KiCad dimension or angle must be finite".into());
    }
    Ok(value)
}

fn field<'a>(node: &'a Expr, name: &str) -> Result<&'a [Expr]> {
    node.field(name)
        .ok_or_else(|| format!("missing KiCad {name}").into())
}

fn xy(values: &[Expr]) -> Result<[f64; 2]> {
    Ok([number(values, 1)?, number(values, 2)?])
}

fn custom_polygon(node: &Expr) -> Result<(Vec<[f64; 2]>, bool)> {
    let options = field(node, "options")?;
    let anchor = if options.len() == 2 && options[1].tag() == Some("anchor") {
        atom(options[1].list()?, 1)?
    } else {
        ""
    };
    if !matches!(anchor, "none" | "circle") {
        return Err("pad anchors and other custom options are unsupported unless the sole option is (anchor none) or a contained (anchor circle)".into());
    }
    let primitives = field(node, "primitives")?;
    if primitives.len() != 2 || primitives[1].tag() != Some("gr_poly") {
        return Err("custom polygon pads support exactly one gr_poly primitive; unions and other primitive types are unsupported".into());
    }
    let primitive = &primitives[1];
    let values = primitive.list()?;
    if values
        .iter()
        .skip(1)
        .filter_map(Expr::tag)
        .any(|field| !["pts", "width", "fill"].contains(&field))
    {
        return Err("custom polygon primitive contains unsupported fields".into());
    }
    let width = number(field(primitive, "width")?, 1)?;
    let fill = atom(field(primitive, "fill")?, 1)?;
    if width != 0.0 || fill != "yes" {
        return Err("custom polygon primitive must be filled with zero outline width".into());
    }
    let points = field(primitive, "pts")?;
    if points.len() < 4 {
        return Err("custom polygon primitive needs at least three vertices".into());
    }
    let vertices = points[1..]
        .iter()
        .map(|point| {
            if point.tag() != Some("xy") {
                return Err("custom polygon primitive expects xy vertices".into());
            }
            xy(point.list()?)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((vertices, anchor == "circle"))
}

fn courtyard_curve(node: &Expr, tag: &str) -> Result<Vec<crate::model::Point>> {
    let at = |key| point(xy(field(node, key)?)?);
    if tag == "fp_arc" {
        return crate::profile::tessellate_arc(at("start")?, at("mid")?, at("end")?);
    }
    let [cx, cy] = at("center")?;
    let [x, y] = at("end")?;
    let [dx, dy] = [x - cx, y - cy];
    let opposite = [cx - dx, cy - dy];
    let mut points = crate::profile::tessellate_arc([x, y], [cx - dy, cy + dx], opposite)?;
    points.extend(
        crate::profile::tessellate_arc(opposite, [cx + dy, cy - dx], [x, y])?
            .into_iter()
            .skip(1),
    );
    Ok(points)
}

fn courtyard_vertices(node: &Expr, tag: &str) -> Result<Vec<[f64; 2]>> {
    match tag {
        "fp_poly" => field(node, "pts")?[1..]
            .iter()
            .map(|p| {
                if p.tag() != Some("xy") {
                    return Err("expected a polygon vertex".into());
                }
                xy(p.list()?)
            })
            .collect(),
        "fp_line" | "fp_rect" => {
            let a = xy(field(node, "start")?)?;
            let b = xy(field(node, "end")?)?;
            if tag == "fp_rect" {
                Ok(vec![a, [b[0], a[1]], b, [a[0], b[1]]])
            } else {
                Ok(vec![a, b])
            }
        }
        _ => Err("unsupported courtyard primitive".into()),
    }
}

fn roundrect_radius(node: &Expr, diameter: i32) -> Result<i32> {
    let ratio = number(field(node, "roundrect_rratio")?, 1)?;
    if !(0.0..=0.5).contains(&ratio) {
        return Err("KiCad rounded rectangle corner ratio must be between 0 and 0.5".into());
    }
    Ok(((f64::from(diameter) * ratio).round() as i32).min(diameter / 2))
}

fn read_trapezoid_delta(node: &Expr, shape: &str) -> Result<Option<crate::model::Point>> {
    let trapezoid_delta = node
        .field("rect_delta")
        .map(|values| -> Result<_> {
            if values.len() != 3 {
                return Err("rect_delta requires two coordinates".into());
            }
            Ok([um(number(values, 1)?)?, um(number(values, 2)?)?])
        })
        .transpose()?;
    if (shape == "trapezoid") != trapezoid_delta.is_some() {
        return Err("trapezoid pads require rect_delta; other pad shapes must omit it".into());
    }
    Ok(trapezoid_delta)
}

fn polygon_pad_land(node: &Expr, w: i32, h: i32, rotation: i32) -> Result<crate::land::Land> {
    let (polygon, circular_anchor) = custom_polygon(node)?;
    let land = crate::land::LandInput {
        size: None,
        corner_radius: 0.0,
        rotation: f64::from(rotation) / 1000.0,
        trapezoid_delta: None,
        polygon: Some(polygon),
    }
    .resolve()?;
    if circular_anchor {
        if w != h || -land.signed_distance([0, 0], [0, 0]) < f64::from(w) / 2.0 {
            return Err(
                "custom polygon pad anchor must be a circle contained by its contour".into(),
            );
        }
    } else if land.size != [w, h] {
        return Err("custom polygon pad size does not match its contour bounds".into());
    }
    Ok(land)
}

fn pad_stack(
    stack: &Expr,
    center: crate::model::Point,
    rotation: i32,
    inner: &[String],
) -> Result<BTreeMap<String, crate::pad_geometry::LayerLandOverride>> {
    use crate::pad_geometry::{LayerLand, LayerLandOverride};
    let mode = field(stack, "mode")?;
    if mode.len() != 2
        || stack
            .list()?
            .iter()
            .filter(|entry| entry.tag() == Some("mode"))
            .count()
            != 1
    {
        return Err("expected one KiCad padstack mode".into());
    }
    let mode = atom(mode, 1)?;
    if !matches!(mode, "front_inner_back" | "custom") {
        return Err(format!("unsupported KiCad padstack mode {mode}").into());
    }
    let mut overrides = BTreeMap::new();
    for entry in &stack.list()?[1..] {
        match entry.tag() {
            Some("mode") => continue,
            Some("layer") => {}
            _ => return Err("unsupported KiCad padstack field".into()),
        }
        let values = entry.list()?;
        let name = atom(values, 1)?;
        let targets: Vec<&str> = match (mode, name) {
            ("front_inner_back", "Inner") => inner.iter().map(String::as_str).collect(),
            (_, "B.Cu") => vec!["bottom"],
            ("custom", name) => {
                let mapped = name
                    .strip_prefix("In")
                    .and_then(|value| value.strip_suffix(".Cu"))
                    .and_then(|value| value.parse::<usize>().ok())
                    .filter(|index| format!("In{index}.Cu") == name)
                    .and_then(|index| index.checked_sub(1))
                    .and_then(|index| inner.get(index))
                    .ok_or_else(|| {
                        format!("unconfigured or unsupported custom padstack layer {name}")
                    })?;
                vec![mapped.as_str()]
            }
            _ => return Err(format!("unsupported grouped padstack layer {name}").into()),
        };
        let shape_name = atom(field(entry, "shape")?, 1)?;
        if values[2..].iter().any(|field| match field.tag() {
            Some("shape" | "size") => false,
            Some("roundrect_rratio") if shape_name == "roundrect" => false,
            Some("rect_delta") if shape_name == "trapezoid" => false,
            Some("options" | "primitives") if shape_name == "custom" => false,
            _ => true,
        }) {
            return Err(format!("unsupported padstack layer geometry on {name}").into());
        }
        let [w, h] = xy(field(entry, "size")?)?;
        let [w, h] = [size(w)?, size(h)?];
        let diameter = w.min(h);
        let shape = match shape_name {
            "circle" if w == h => None,
            "oval" => None,
            "rect" | "roundrect" | "trapezoid" => Some(crate::land::Land {
                size: [w, h],
                corner_radius: if shape_name == "roundrect" {
                    roundrect_radius(entry, diameter)?
                } else {
                    0
                },
                rotation_mdeg: rotation,
                trapezoid_delta: read_trapezoid_delta(entry, shape_name)?,
                polygon: None,
            }),
            "custom" => Some(polygon_pad_land(entry, w, h, rotation)?),
            shape => return Err(format!("unsupported padstack shape {shape} on {name}").into()),
        };
        if let Some(land) = &shape {
            land.validate()?;
        }
        let half = if shape.is_none() {
            f64::from((w - h).abs()) / 2.0
        } else {
            0.0
        };
        let delta = rotated(if w >= h { [half, 0.0] } else { [0.0, half] }, rotation)
            .map(|v| v.round() as i32);
        let geometry = LayerLand {
            a: std::array::from_fn(|i| center[i] - delta[i]),
            b: std::array::from_fn(|i| center[i] + delta[i]),
            diameter: shape.as_ref().map_or(diameter, crate::land::Land::width),
            shape,
        };
        for layer in targets {
            if overrides
                .insert(
                    layer.to_owned(),
                    LayerLandOverride::Replace {
                        geometry: geometry.clone(),
                    },
                )
                .is_some()
            {
                return Err(format!("duplicate padstack override for {layer}").into());
            }
        }
    }
    Ok(overrides)
}

fn pad(
    node: &Expr,
    placement_angle: f64,
    copper_stack: Option<&[String]>,
) -> Result<(PadSpec, bool)> {
    let group = node.list()?;
    let kind = atom(group, 2)?;
    let shape = atom(group, 3)?;
    let at = field(node, "at")?;
    let anchor = point(xy(at)?)?;
    if !(3..=4).contains(&at.len()) {
        return Err("unsupported pad position".into());
    }
    // KiCad angles are counterclockwise in the top view; file Y increases downward.
    let rotation = if at.len() == 4 {
        angle(placement_angle - number(at, 3)?)?
    } else {
        0
    };
    let [width, height] = xy(field(node, "size")?)?;
    let [width, height] = [size(width)?, size(height)?];
    let mechanical = kind == "np_thru_hole";
    let layers: Vec<_> = field(node, "layers")?[1..]
        .iter()
        .map(Expr::atom)
        .collect::<Result<_>>()?;
    let copper: Vec<_> = layers
        .into_iter()
        .filter(|layer| layer.ends_with(".Cu"))
        .collect();
    let opposite = match (kind, copper.as_slice()) {
        ("smd", ["F.Cu"]) => None,
        ("smd", ["B.Cu"]) => Some(true),
        (
            "thru_hole" | "np_thru_hole",
            ["*.Cu"] | ["F&B.Cu"] | ["F.Cu", "B.Cu"] | ["B.Cu", "F.Cu"],
        ) => None,
        ("np_thru_hole", []) => None,
        _ => return Err(format!("unsupported {kind} pad copper layers {copper:?}").into()),
    };
    if let Some(stack) = node.field_node("padstack") {
        let mut layers = std::collections::BTreeSet::new();
        for layer in stack
            .list()?
            .iter()
            .filter(|entry| entry.tag() == Some("layer"))
        {
            let location = layer
                .span()
                .map_or_else(String::new, |range| format!(" at byte {}", range.start));
            let name = layer
                .list()?
                .get(1)
                .and_then(|name| name.atom().ok())
                .ok_or_else(|| format!("missing padstack layer name{location}"))?;
            if !layers.insert(name) {
                return Err(format!("duplicate padstack layer {name}{location}").into());
            }
        }
    }
    let legacy_flag = |name: &str| -> Result<bool> {
        let Some(field) = node.field(name) else {
            return Ok(false);
        };
        match field {
            [_] => Ok(true),
            [_, value] => match value.atom()? {
                "yes" => Ok(true),
                "no" => Ok(false),
                _ => Err(format!("expected yes or no for KiCad pad {name}").into()),
            },
            _ => Err(format!("invalid KiCad pad {name} setting").into()),
        }
    };
    let remove_unused = legacy_flag("remove_unused_layers")?;
    let _keep_ends = legacy_flag("keep_end_layers")?;
    if remove_unused || node.field("zone_layer_connections").is_some() {
        return Err("KiCad pad remove_unused_layers and zone_layer_connections depend on connectivity and cannot be mapped to fixed lands".into());
    }
    let unsupported_geometry: Vec<_> = ["offset", "chamfer", "chamfer_ratio"]
        .into_iter()
        .filter(|name| node.field(name).is_some())
        .collect();
    if !unsupported_geometry.is_empty() {
        return Err(format!(
            "unsupported KiCad pad geometry fields: {}",
            unsupported_geometry.join(", ")
        )
        .into());
    }
    if shape != "custom" && node.field("primitives").is_some() {
        return Err("KiCad pad primitives are supported only with the custom shape".into());
    }
    let diameter = width.min(height);
    let trapezoid_delta = read_trapezoid_delta(node, shape)?;
    let land = match shape {
        "circle" if width == height => None,
        "oval" => None,
        "rect" | "roundrect" | "trapezoid" => {
            let corner_radius = if shape == "roundrect" {
                roundrect_radius(node, diameter)?
            } else {
                0
            };
            let land = crate::land::Land {
                size: [width, height],
                corner_radius,
                rotation_mdeg: rotation,
                trapezoid_delta,
                polygon: None,
            };
            land.validate()?;
            Some(land)
        }
        "custom" => Some(polygon_pad_land(node, width, height, rotation)?),
        _ => {
            return Err(format!(
                "unsupported KiCad pad shape {shape}; supported shapes are circle, oval, rect, roundrect, trapezoid, and custom polygons"
            )
            .into());
        }
    };
    let mut slot = None;
    let mut drill_offset = None;
    let mut center = anchor;
    let drill = match (node.field("drill"), kind) {
        (None, "smd") => None,
        (Some(values), "thru_hole") if values.len() == 2 || values.len() == 3 => {
            if let Some(offset) = values.get(2) {
                if offset.tag() != Some("offset") || offset.list()?.len() != 3 {
                    return Err("unsupported KiCad circular drill parameters".into());
                }
                let local = xy(offset.list()?)?.map(|value| value * 1000.0);
                let placed = rotated(local, rotation);
                let offset = placed.map(|value| value.round() as i32);
                if offset
                    .into_iter()
                    .any(|value| value.abs() > crate::model::LIMIT)
                {
                    return Err("drill offset outside native coordinate range".into());
                }
                drill_offset = Some(offset);
            }
            Some(size(number(values, 1)?)?)
        }
        (Some(values), "np_thru_hole") if values.len() == 2 || values.len() == 3 => {
            if let Some(offset) = values.get(2) {
                if offset.tag() != Some("offset") || offset.list()?.len() != 3 {
                    return Err("unsupported KiCad circular drill parameters".into());
                }
                let local = xy(offset.list()?)?.map(|value| value * 1000.0);
                drill_offset = Some(rotated(local, rotation).map(|value| value.round() as i32));
            }
            Some(size(number(values, 1)?)?)
        }
        (Some(values), "thru_hole") if atom(values, 1)? == "oval" => {
            let [dx, dy] = [size(number(values, 2)?)?, size(number(values, 3)?)?];
            if let Some(offset) = values.get(4) {
                if values.len() != 5 || offset.tag() != Some("offset") || offset.list()?.len() != 3
                {
                    return Err("unsupported KiCad oval drill parameters".into());
                }
                // KiCad stores a local copper offset in the drill record. The hole stays at the anchor.
                let offset = xy(offset.list()?)?.map(|value| value * 1000.0);
                if offset
                    .into_iter()
                    .any(|value| value.abs() > f64::from(crate::model::LIMIT))
                {
                    return Err("drill offset outside native coordinate range".into());
                }
                let offset = rotated(offset, rotation);
                center = std::array::from_fn(|i| anchor[i] + offset[i].round() as i32);
            }
            slot = Some(Slot {
                center: anchor,
                width: dx.min(dy),
                length: dx.max(dy),
                rotation_mdeg: (rotation + if dy > dx { 90_000 } else { 0 }).rem_euclid(360_000),
            });
            None
        }
        (Some(values), "np_thru_hole") if atom(values, 1)? == "oval" => {
            let [dx, dy] = [size(number(values, 2)?)?, size(number(values, 3)?)?];
            slot = Some(Slot {
                center: anchor,
                width: dx.min(dy),
                length: dx.max(dy),
                rotation_mdeg: (rotation + if dy > dx { 90_000 } else { 0 }).rem_euclid(360_000),
            });
            None
        }
        _ => return Err("expected a centered circular drill on a through pad".into()),
    };
    if drill.is_some() && land.is_none() && width != height {
        return Err("circular drills require a centered circular or rectangular land".into());
    }
    if mechanical && (land.is_some() || (slot.is_none() && drill != Some(diameter))) {
        return Err("non-plated pad opening differs from its drill".into());
    }
    let half = if land.is_none() {
        f64::from((width - height).abs()) / 2.0
    } else {
        0.0
    };
    let delta = rotated(
        if width >= height {
            [half, 0.0]
        } else {
            [0.0, half]
        },
        rotation,
    )
    .map(|v| v.round() as i32);
    let layer_overrides = if let Some(stack) = node.field_node("padstack") {
        let inner = copper_stack.ok_or("unsupported KiCad padstack without a board stackup")?;
        if kind != "thru_hole" {
            return Err("KiCad padstack requires a plated through-hole pad".into());
        }
        pad_stack(stack, center, rotation, inner)?
    } else {
        BTreeMap::new()
    };
    let spec = PadSpec {
        a: std::array::from_fn(|i| center[i] - delta[i]),
        b: std::array::from_fn(|i| center[i] + delta[i]),
        diameter: land.as_ref().map_or(diameter, crate::land::Land::width),
        drill,
        drill_offset,
        slot,
        shape: land,
        opposite,
        layer_overrides,
        apertures: Default::default(),
    };
    if [spec.a, spec.b]
        .into_iter()
        .flatten()
        .any(|coord| coord.abs() > crate::model::LIMIT)
    {
        return Err("pad outside native footprint coordinate range".into());
    }
    spec.validate_slot()?;
    spec.validate_drill_offset()?;
    Ok((spec, mechanical))
}

fn legend(node: &Expr, side: Side) -> Result<Vec<SilkLine>> {
    let tag = node.tag().unwrap_or_default();
    let width = match node.field("stroke") {
        Some(stroke) => {
            let stroke_type = stroke.iter().find(|node| node.tag() == Some("type"));
            if let Some(kind) = stroke_type
                && !matches!(atom(kind.list()?, 1)?, "solid" | "default")
            {
                return Err("patterned legend stroke".into());
            }
            let width = stroke
                .iter()
                .find(|node| node.tag() == Some("width"))
                .ok_or("missing legend stroke width")?;
            size(number(width.list()?, 1)?)?
        }
        None => size(number(field(node, "width")?, 1)?)?,
    };
    if tag == "fp_circle" {
        let at = xy(field(node, "center")?)?;
        let end = xy(field(node, "end")?)?;
        let diameter = 2.0 * (at[0] - end[0]).hypot(at[1] - end[1]);
        if (diameter * 1000.0 - f64::from(width)).abs() > 0.001 {
            return Err("only circular legend dots with a solid stroke are supported".into());
        }
        let at = point(at)?;
        return Ok(vec![SilkLine {
            a: at,
            b: at,
            side,
            width,
        }]);
    }
    if let Some(fill) = node.field("fill")
        && atom(fill, 1)? != "none"
    {
        return Err("filled legend geometry".into());
    }
    let mut points = if tag == "fp_poly" {
        field(node, "pts")?[1..]
            .iter()
            .map(|vertex| {
                if vertex.tag() != Some("xy") {
                    return Err("unsupported legend polygon vertex".into());
                }
                point(xy(vertex.list()?)?)
            })
            .collect::<Result<Vec<_>>>()?
    } else {
        let a = point(xy(field(node, "start")?)?)?;
        let b = point(xy(field(node, "end")?)?)?;
        if tag == "fp_rect" {
            vec![a, [b[0], a[1]], b, [a[0], b[1]]]
        } else {
            vec![a, b]
        }
    };
    if tag != "fp_line"
        && let Some(first) = points.first().copied()
        && points.last() != Some(&first)
    {
        points.push(first);
    }
    if points.len() < 2 || points.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("empty legend segment".into());
    }
    Ok(points
        .windows(2)
        .map(|p| SilkLine {
            a: p[0],
            b: p[1],
            side,
            width,
        })
        .collect())
}

pub(super) fn parse(
    text: &str,
    path: &std::path::Path,
    options: Option<serde_json::Value>,
    inner_copper: &[String],
) -> Result<Plan> {
    let mut root = sexpr::parse(text)?;
    let quantization = root.quantize_coordinates();
    if let Some(layer) = root.field("layer")
        && atom(layer, 1)? != "F.Cu"
    {
        return Err("import the library footprint in its front-side coordinate frame".into());
    }
    let options = options
        .map(serde_json::from_value)
        .transpose()?
        .unwrap_or_default();
    let mut plan = parse_footprint(
        &root,
        path,
        options,
        0.0,
        None,
        (!inner_copper.is_empty()).then_some(inner_copper),
    )?;
    plan.preview.quantization = quantization;
    Ok(plan)
}

fn unsupported_pad_clearance(node: &Expr, footprint: &Expr) -> Result<Option<String>> {
    let read = |owner: &Expr| {
        owner
            .field("clearance")
            .map(|values| -> Result<i32> {
                if values.len() != 2 {
                    return Err("KiCad clearance requires one value".into());
                }
                let clearance = um(number(values, 1)?)?;
                if clearance < 0 {
                    return Err("KiCad clearance cannot be negative".into());
                }
                Ok(clearance)
            })
            .transpose()
    };
    let pad = read(node)?;
    let inherited = read(footprint)?;
    let show = |value: Option<i32>| value.map_or_else(|| "unset".into(), |um| format!("{um} µm"));
    if let Some(stack) = node.field("padstack") {
        for layer in stack.iter().filter(|entry| entry.tag() == Some("layer")) {
            if let Some(value) = read(layer)? {
                let name = atom(layer.list()?, 1)?;
                return Ok(Some(format!(
                    "clearance override on {name}: layer {}, pad {}, footprint {}; native per-pad clearance is unsupported",
                    show(Some(value)),
                    show(pad),
                    show(inherited)
                )));
            }
        }
    }
    if pad.is_some() || inherited.is_some() {
        return Ok(Some(format!(
            "clearance override: pad {}, footprint {}; native per-pad clearance is unsupported",
            show(pad),
            show(inherited)
        )));
    }
    Ok(None)
}

fn pad_property(node: &Expr) -> Result<Option<&str>> {
    let Some(property) = node.field("property") else {
        return Ok(None);
    };
    if property.len() != 2 {
        return Err("expected exactly one KiCad pad property".into());
    }
    let name = atom(property, 1)?;
    match name {
        "none" => Ok(None),
        "pad_prop_bga"
        | "pad_prop_fiducial_glob"
        | "pad_prop_fiducial_loc"
        | "pad_prop_testpoint" => Ok(Some(name)),
        "pad_prop_castellated" | "pad_prop_heatsink" | "pad_prop_mechanical" => {
            Err(format!("unsupported fabrication or electrical pad function {name}").into())
        }
        _ => Err(format!("unknown KiCad pad function {name}").into()),
    }
}

fn retain_library_properties(
    footprint: &mut Footprint,
    preview: &mut Preview,
    nodes: &[Expr],
) -> Result<()> {
    let mut styles = BTreeMap::new();
    let mut lost_fonts = BTreeMap::new();
    for node in nodes {
        let Some(tag @ ("fp_text" | "property")) = node.tag() else {
            continue;
        };
        let fields = node.list()?;
        let kind = match (tag, atom(fields, 1)?) {
            ("fp_text", "reference") | ("property", "Reference") => "reference",
            ("fp_text", "value") | ("property", "Value") => "value",
            _ => continue,
        };
        let text = atom(fields, 2)?;
        let slot = if kind == "reference" {
            &mut footprint.geometry.kicad_reference
        } else {
            &mut footprint.geometry.kicad_value
        };
        if kind != "reference" || text != "REF**" {
            *slot = Some(text.into());
        }
        preview.property_retention.insert(kind,json!({"status":"preserved","value":text,
            "footprint":footprint.id,"source_byte_range":node.span().map(|range| [range.start,range.end]),
            "rule":"keep_library_property_text"}));
        if let Some(effects) = node.field("effects") {
            let font = effects.iter().find(|entry| entry.tag() == Some("font"));
            if let Some(face) = font.and_then(|font| font.field("face")) {
                lost_fonts.insert(kind, atom(face, 1)?);
            }
            let size = font
                .and_then(|font| font.field("size"))
                .map(xy)
                .transpose()?;
            let stroke = font
                .and_then(|font| font.field("thickness"))
                .map(|values| number(values, 1))
                .transpose()?;
            styles.insert(
                kind,
                json!({"size_mm":size,"stroke_mm":stroke,
                "layer":node.field("layer").map(|values|atom(values,1)).transpose()?}),
            );
        }
    }
    if !preview.property_retention.is_empty() {
        if !footprint.geometry.pad_numbers.is_empty() {
            preview.property_retention.insert(
                "pad_numbers",
                json!({"status":"preserved",
                "values":footprint.geometry.pad_numbers}),
            );
        }
        if footprint.geometry.courtyard.is_some() || !footprint.geometry.courtyards.is_empty() {
            preview
                .property_retention
                .insert("courtyard", json!({"status":"preserved"}));
        }
        if !styles.is_empty() {
            preview.property_retention.insert(
                "text_style",
                json!({"status":if lost_fonts.is_empty() {"normalized"} else {"lost"},
                "footprint":footprint.id,"source_styles":styles,"unsupported_font_faces":lost_fonts,
                "canonical_size_mm":[1.0,1.0],"canonical_stroke_mm":0.15,
                "rule":"canonical_kicad_footprint_property_typography"}),
            );
        }
    }
    Ok(())
}

fn parse_footprint(
    root: &Expr,
    path: &std::path::Path,
    options: Options,
    placement_angle: f64,
    board_apertures: Option<crate::apertures::Settings>,
    copper_stack: Option<&[String]>,
) -> Result<Plan> {
    if !matches!(root.tag(), Some("footprint" | "module")) {
        return Err("expected a KiCad footprint or module".into());
    }
    let nodes = root.list()?;
    let name = atom(nodes, 1)?;
    let description = root
        .field("descr")
        .map(|field| atom(field, 1))
        .transpose()?
        .unwrap_or(name);
    let assembly = options.assembly.or_else(|| {
        let attributes = root.field("attr")?;
        attributes.iter().find_map(|item| match item.atom().ok()? {
            "smd" => Some(Assembly::Smd),
            "through_hole" => Some(Assembly::ThroughHole),
            _ => None,
        })
    });
    let mut footprint = Footprint {
        id: options
            .id
            .unwrap_or_else(|| name.rsplit(':').next().unwrap_or(name).into()),
        revision: options.library_revision.unwrap_or(1),
        description: description.into(),
        source: options
            .source
            .unwrap_or_else(|| format!("KiCad {name} ({})", path.display())),
        pads: BTreeMap::new(),
        assembly,
        metadata: crate::model::AssemblyMetadata::default(),
        geometry: FootprintGeometry {
            kicad_name: Some(name.into()),
            body: options
                .body
                .map(|body| -> Result<_> {
                    Ok(Body {
                        profile: Rect::from_mm(body.min, body.max)?,
                        height: size(body.height)?,
                    })
                })
                .transpose()?,
            courtyard: options.courtyard.map(RectInput::resolve).transpose()?,
            ..FootprintGeometry::default()
        },
    };
    let mut preview = Preview {
        units: Some("mm"),
        ..Preview::default()
    };
    let mut used = BTreeSet::new();
    let pad_nodes: Vec<_> = nodes
        .iter()
        .filter(|node| node.tag() == Some("pad"))
        .collect();
    let mut numbers = BTreeMap::new();
    for node in &pad_nodes {
        *numbers.entry(atom(node.list()?, 1)?).or_insert(0) += 1;
    }
    for (index, node) in pad_nodes.into_iter().enumerate() {
        let number = atom(node.list()?, 1)?;
        let selector = format!("#{}", index + 1);
        match unsupported_pad_clearance(node, root) {
            Ok(None) => {}
            result => {
                let message = match result {
                    Ok(Some(message)) => message,
                    Err(error) => error.to_string(),
                    Ok(None) => unreachable!(),
                };
                preview
                    .unsupported_geometry
                    .push(format!("pad {selector} {number:?}: {message}"));
                continue;
            }
        }
        match pad_property(node) {
            Ok(Some(name)) => preview.omissions.push(format!(
                "pad {selector} {number:?}: pad function metadata {name} omitted"
            )),
            Ok(None) => {}
            Err(error) => {
                preview
                    .unsupported_geometry
                    .push(format!("pad {selector} {number:?}: {error}"));
                continue;
            }
        }
        let (mut spec, mechanical) = match pad(node, placement_angle, copper_stack) {
            Ok(value) => value,
            Err(error) => {
                preview
                    .unsupported_geometry
                    .push(format!("pad {selector} {number:?}: {error}"));
                continue;
            }
        };
        if mechanical {
            let slot = spec.slot;
            let at = slot.map_or(spec.a, |slot| slot.center);
            let diameter = slot.map_or(spec.diameter, |slot| slot.width);
            footprint.geometry.hole_numbers.push(number.into());
            footprint.geometry.holes.push(MechanicalHole {
                at,
                diameter,
                drill_offset: spec.drill_offset,
                slot,
            });
            preview.objects.push(json!({"kind":"mechanical_pad","selector":selector,"number":number,"at_um":at,"drill_um":diameter,"slot_um":slot}));
            continue;
        }
        match placed_apertures(
            node,
            root,
            board_apertures.unwrap_or_default(),
            spec.diameter,
            &selector,
        ) {
            Ok(settings) => {
                if let Err(error) = crate::apertures::validate_land_settings(
                    spec.shape.as_ref(),
                    settings,
                    &selector,
                ) {
                    preview
                        .unsupported_geometry
                        .push(format!("pad {selector}: {error}"));
                    continue;
                }
                spec.apertures = settings;
            }
            Err(error) => {
                preview
                    .unsupported_geometry
                    .push(format!("pad {selector}: {error}"));
                continue;
            }
        }
        let key = if options.pin_map.contains_key(&selector) {
            selector.as_str()
        } else {
            number
        };
        let pin = match options.pin_map.get(key) {
            Some(mapping) => {
                used.insert(key.to_owned());
                if let Some(pin) = mapping {
                    Some(pin.as_str())
                } else {
                    if spec.drill.is_none() && spec.slot.is_none() {
                        preview.errors.push(format!(
                            "pad {selector} needs a plated drill to be mechanical"
                        ));
                        continue;
                    }
                    let internal = format!("mechanical.{}", index + 1);
                    footprint
                        .geometry
                        .pad_numbers
                        .insert(internal.clone(), number.into());
                    footprint.geometry.mechanical_pads.insert(internal.clone());
                    preview.objects.push(json!({"kind":"mechanical_pad","selector":selector,"number":number,"geometry_um":spec}));
                    footprint.pads.insert(internal, spec);
                    continue;
                }
            }
            None if id(number).is_ok() && numbers[number] == 1 => Some(number),
            None => None,
        };
        preview.objects.push(
            json!({"kind":"pad","selector":selector,"number":number,"pin":pin,"geometry_um":spec}),
        );
        let Some(pin) = pin else {
            preview.missing_mappings.push(format!(
                "pad {selector} {number:?} requires an explicit pin"
            ));
            continue;
        };
        if pin != number || numbers[number] > 1 {
            let span = node.span().map(|range| [range.start, range.end]);
            preview
                .endpoint_aliases
                .push(json!({"source_number":number,"source_selector":selector,
                "native_pin":pin,"source_byte_range":span}));
        }
        id(pin)?;
        if footprint.pads.insert(pin.into(), spec).is_some() {
            preview
                .errors
                .push(format!("multiple pads map to pin {pin}"));
        }
        footprint
            .geometry
            .pad_numbers
            .insert(pin.into(), number.into());
    }
    for key in options.pin_map.keys().filter(|key| !used.contains(*key)) {
        preview.errors.push(format!("unused pin mapping {key:?}"));
    }
    let parent_syntax = if board_apertures.is_some() {
        "/kicad_pcb/footprint"
    } else {
        "/footprint"
    };
    let mut courtyard_segments = BTreeMap::new();
    let mut courtyard_errors = BTreeMap::<Side, Vec<String>>::new();
    for (text_index, node) in nodes.iter().enumerate() {
        let Some(tag) = node.tag() else { continue };
        if !(tag.starts_with("fp_") || tag == "property") {
            continue;
        }
        let Some(layer) = node.field("layer") else {
            continue;
        };
        let side = match atom(layer, 1)? {
            face @ ("F.CrtYd" | "B.CrtYd") => {
                let side = if face == "F.CrtYd" {
                    Side::Top
                } else {
                    Side::Bottom
                };
                let segments = courtyard_segments.entry(side).or_insert_with(Vec::new);
                if matches!(tag, "fp_arc" | "fp_circle") {
                    let path = courtyard_curve(node, tag);
                    match path {
                        Ok(path) => {
                            let vertices = path
                                .iter()
                                .map(|point| point.map(|axis| f64::from(axis) / 1000.0))
                                .collect::<Vec<_>>();
                            super::outline::edges(&vertices, false, segments);
                            preview.objects.push(json!({"kind":"courtyard_approximation","side":side,
                                "maximum_error_um":crate::profile::ARC_TOLERANCE_UM+1.0,"segments":vertices.len()-1}));
                        }
                        Err(error) => courtyard_errors
                            .entry(side)
                            .or_default()
                            .push(format!("{tag} on {face}: {error}")),
                    }
                    continue;
                }
                match courtyard_vertices(node, tag) {
                    Ok(vertices) if tag == "fp_line" || vertices.len() >= 3 => {
                        super::outline::edges(&vertices, tag != "fp_line", segments)
                    }
                    Ok(_) => courtyard_errors.entry(side).or_default().push(format!(
                        "{tag} on {face}: polygon requires at least three vertices"
                    )),
                    Err(error) => courtyard_errors
                        .entry(side)
                        .or_default()
                        .push(format!("{tag} on {face}: {error}")),
                }
                continue;
            }
            "F.SilkS" => Side::Top,
            "B.SilkS" => Side::Bottom,
            _ => continue,
        };
        if matches!(tag, "fp_line" | "fp_rect" | "fp_poly" | "fp_circle") {
            match legend(node, side) {
                Ok(strokes) => footprint.geometry.silk.extend(strokes),
                Err(error) => {
                    preview.unsupported_geometry.push(format!("{tag}: {error}"));
                    preview.fallback(
                        format!("KiCadFootprintGeometry{text_index}"),
                        "silkscreen_geometry",
                        "unsupported",
                        error.to_string(),
                    );
                }
            }
        } else if matches!(tag, "fp_text" | "property") {
            let fields = node.list()?;
            let kind = atom(fields, 1)?;
            let value = atom(fields, 2)?;
            if node.field("effects").is_none() {
                preview.omit_syntax(parent_syntax, tag, node.span());
                let reason = "missing text effects";
                preview.omissions.push(format!(
                    "{tag} on {} omitted from legend: missing text effects",
                    atom(layer, 1)?
                ));
                preview.fallback(
                    format!("KiCadFootprintText{text_index}"),
                    "silkscreen_text",
                    "omitted",
                    reason,
                );
                continue;
            }
            match board::silk_text(node, side, value) {
                Ok(Some(text)) => footprint
                    .geometry
                    .silk_text
                    .push(crate::silk::FootprintText {
                        text,
                        reference: kind.eq_ignore_ascii_case("reference"),
                    }),
                Ok(None) => {
                    preview.omit_syntax(parent_syntax, tag, node.span());
                    preview.omissions.push(format!(
                        "hidden {tag} on {} omitted from legend",
                        atom(layer, 1)?
                    ));
                    preview.fallback(
                        format!("KiCadFootprintText{text_index}"),
                        "silkscreen_text",
                        "omitted",
                        "text is hidden",
                    );
                }
                Err(error) => {
                    preview
                        .unsupported_geometry
                        .push(format!("{tag} on {}: {error}", atom(layer, 1)?));
                    preview.fallback(
                        format!("KiCadFootprintText{text_index}"),
                        "silkscreen_text",
                        "unsupported",
                        error.to_string(),
                    );
                }
            }
        } else {
            preview.unsupported_primitive(&footprint.id, tag, atom(layer, 1)?, node.span());
            preview.unsupported_geometry.push(format!(
                "{tag} on {} is not a supported legend stroke",
                atom(layer, 1)?
            ));
        }
    }
    for (side, segments) in courtyard_segments {
        if courtyard_errors.contains_key(&side) {
            continue;
        }
        match super::outline::contours(segments).and_then(|contours| {
            contours
                .into_iter()
                .map(crate::profile::validate)
                .collect::<Result<Vec<_>>>()
        }) {
            Ok(contours) => {
                footprint.geometry.courtyards.insert(side, contours);
            }
            Err(error) => courtyard_errors
                .entry(side)
                .or_default()
                .push(format!("{side:?} courtyard: {error}")),
        }
    }
    let notices = if board_apertures.is_some() {
        &mut preview.omissions
    } else {
        &mut preview.unsupported_geometry
    };
    notices.extend(courtyard_errors.into_values().flatten());
    let mut review = json!({"kind":"footprint","id":footprint.id,"library_revision":footprint.revision,
        "source":footprint.source,"legend_segments":footprint.geometry.silk.len(),"body":footprint.geometry.body});
    if let Some(courtyard) = footprint.geometry.courtyard {
        review["courtyard_um"] = json!(courtyard);
    }
    if !footprint.geometry.courtyards.is_empty() {
        review["courtyard_contours_um"] = json!(footprint.geometry.courtyards);
    } else if footprint.geometry.courtyard.is_none() {
        preview.omissions.push("no footprint courtyard data".into());
    }
    if board_apertures.is_none() {
        retain_library_properties(&mut footprint, &mut preview, nodes)?;
    }
    preview.objects.insert(0, review);
    Ok(Plan {
        preview,
        footprint: Some(footprint),
        ..Plan::default()
    })
}

fn aperture_margins(node: &Expr) -> Result<crate::apertures::Settings> {
    use crate::apertures::Input;
    let margin = |key| node.field(key).map(|field| number(field, 1)).transpose();
    if node.field("solder_paste_ratio").is_some()
        && node.field("solder_paste_margin_ratio").is_some()
    {
        return Err("KiCad has conflicting board and footprint paste-ratio fields".into());
    }
    let paste_margin_ratio = if node.field("solder_paste_ratio").is_some() {
        margin("solder_paste_ratio")?
    } else {
        margin("solder_paste_margin_ratio")?
    };
    Input {
        mask_expansion: margin("solder_mask_margin")?,
        paste_expansion: margin("solder_paste_margin")?,
        paste_margin_ratio,
        ..Input::default()
    }
    .resolve("KiCad")
}

fn placed_apertures(
    node: &Expr,
    footprint: &Expr,
    defaults: crate::apertures::Settings,
    land_diameter: i32,
    id: &str,
) -> Result<crate::apertures::Settings> {
    let layers = field(node, "layers")?[1..]
        .iter()
        .map(Expr::atom)
        .collect::<Result<Vec<_>>>()?;
    let kind = atom(node.list()?, 2)?;
    let mask_layers = layers
        .iter()
        .filter(|layer| layer.ends_with(".Mask"))
        .count();
    let through = kind == "thru_hole";
    let mask_top = layers.contains(&"F.Mask") || layers.contains(&"*.Mask");
    let mask_bottom = layers.contains(&"B.Mask") || layers.contains(&"*.Mask");
    if through
        && layers.iter().any(|layer| {
            layer.ends_with(".Mask") && !matches!(*layer, "F.Mask" | "B.Mask" | "*.Mask")
        })
    {
        return Err("unsupported through-hole mask layer".into());
    }
    if through && layers.iter().any(|layer| layer.ends_with(".Paste")) {
        return Err("through-hole paste apertures are unsupported".into());
    }
    if !through {
        let expected_mask = if layers.contains(&"B.Cu") {
            "B.Mask"
        } else {
            "F.Mask"
        };
        let expected_paste = if layers.contains(&"B.Cu") {
            "B.Paste"
        } else {
            "F.Paste"
        };
        if layers.iter().any(|layer| {
            layer.ends_with(".Mask") && *layer != expected_mask
                || layer.ends_with(".Paste") && *layer != expected_paste
        }) {
            return Err("mask or paste on a different layer from SMD copper is unsupported".into());
        }
    }
    let settings = aperture_margins(node)?.over(aperture_margins(footprint)?.over(defaults));
    let settings = crate::apertures::Settings {
        mask_enabled: (mask_layers == 0).then_some(false),
        mask_enabled_top: (through && mask_top != mask_bottom).then_some(mask_top),
        mask_enabled_bottom: (through && mask_top != mask_bottom).then_some(mask_bottom),
        paste_enabled: (!through).then_some(layers.iter().any(|layer| layer.ends_with(".Paste"))),
        ..settings
    };
    settings.validate_library(land_diameter, id)?;
    Ok(settings)
}
