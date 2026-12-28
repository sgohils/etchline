use crate::model::{Assembly, Footprint, MechanicalHole, PadSpec, Point, Result, Side, SilkLine};
use crate::pad_geometry::rotated;
use std::fmt::Write;

pub(super) fn quoted(value: &str) -> String {
    // JSON and KiCad use the same quote, backslash, and whitespace escapes
    // for portable identifiers. Filter control characters KiCad cannot store.
    let value = value.replace(
        |ch: char| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'),
        " ",
    );
    serde_json::to_string(&value).expect("serializing a string")
}

pub(super) fn mm(value: i32) -> f64 {
    f64::from(value) / 1000.0
}

pub(super) fn coordinates([x, y]: Point) -> String {
    format!("{} {}", mm(x), mm(y))
}

pub(super) fn copper(side: Side) -> &'static str {
    match side {
        Side::Top => "F.Cu",
        Side::Bottom => "B.Cu",
    }
}

pub(super) fn silk(side: Side) -> &'static str {
    match side {
        Side::Top => "F.SilkS",
        Side::Bottom => "B.SilkS",
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Frame {
    pub at: Point,
    pub rotation_mdeg: i32,
}

impl Frame {
    fn local_um(self, p: [f64; 2]) -> [f64; 2] {
        rotated(
            std::array::from_fn(|i| p[i] - f64::from(self.at[i])),
            -self.rotation_mdeg,
        )
    }

    fn local_vector(self, p: [i32; 2]) -> [f64; 2] {
        rotated(p.map(f64::from), (-self.rotation_mdeg).rem_euclid(360_000))
    }

    pub(super) fn rounds_position(self, p: [f64; 2]) -> bool {
        self.local_um(p)
            .into_iter()
            .any(|value| (value - value.round()).abs() > 1e-7)
    }

    fn position(self, p: [f64; 2]) -> String {
        let [x, y] = self.local_um(p);
        format!("{:.6} {:.6}", x.round() / 1000.0, y.round() / 1000.0)
    }
}

pub(super) fn reference(out: &mut String, name: &str, side: Side) -> Result<()> {
    let layer = if side == Side::Bottom {
        "B.Fab"
    } else {
        "F.Fab"
    };
    writeln!(
        out,
        "    (fp_text reference {} (at 0 0) (layer \"{layer}\") hide (effects (font (size 1 1) (thickness 0.15))))",
        quoted(name)
    )?;
    Ok(())
}

pub(super) fn attr(out: &mut String, assembly: Option<Assembly>) -> Result<()> {
    if let Some(kind) = match assembly {
        Some(Assembly::Smd) => Some("smd"),
        Some(Assembly::ThroughHole) => Some("through_hole"),
        _ => None,
    } {
        writeln!(out, "    (attr {kind})")?;
    }
    Ok(())
}

pub(super) fn hole(out: &mut String, hole: &MechanicalHole, frame: Frame) -> Result<()> {
    if hole.slot.is_some() {
        return Err("KiCad export does not support non-plated board slots".into());
    }
    let at = frame.position(hole.at.map(f64::from));
    let drill = mm(hole.diameter);
    let offset = hole
        .drill_offset
        .map_or([0.0; 2], |offset| frame.local_vector(offset));
    let suffix = if offset == [0.0; 2] {
        String::new()
    } else {
        format!(
            " (offset {:.6} {:.6})",
            offset[0] / 1000.0,
            offset[1] / 1000.0
        )
    };
    writeln!(
        out,
        "    (pad \"\" np_thru_hole circle (at {at}) (size {drill} {drill}) (drill {drill}{suffix}) (layers \"*.Cu\" \"*.Mask\"))"
    )?;
    Ok(())
}

pub(super) fn artwork(out: &mut String, tag: &str, layer: &str, line: &SilkLine) -> Result<()> {
    let a = coordinates(line.a);
    let width = mm(line.width);
    if line.a == line.b {
        let prefix = tag.split_once('_').expect("KiCad graphic prefix").0;
        let [x, y] = line.a.map(mm);
        writeln!(
            out,
            "  ({prefix}_circle (center {a}) (end {:.6} {y}) (stroke (width {width}) (type solid)) (fill none) (layer \"{layer}\"))",
            x + width * 0.5
        )?;
    } else {
        let b = coordinates(line.b);
        writeln!(
            out,
            "  ({tag} (start {a}) (end {b}) (stroke (width {width}) (type solid)) (layer \"{layer}\"))"
        )?;
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct PadOutput<'a> {
    pub net: Option<(usize, &'a str)>,
    pub stack: Option<&'a str>,
}

pub(super) fn pad(
    out: &mut String,
    label: &str,
    spec: &PadSpec,
    frame: Frame,
    side: Side,
    paste_default: bool,
    extra: PadOutput<'_>,
) -> Result<()> {
    let polygon = spec
        .shape
        .as_ref()
        .and_then(|land| land.polygon.as_ref().map(|polygon| (land, polygon)));
    if let Some((land, _)) = polygon
        && -land.signed_distance([0, 0], [0, 0]) < 0.5
    {
        return Err(
            "KiCad export of custom polygon pad lands requires a contained circular anchor".into(),
        );
    }
    let [dx, dy] = std::array::from_fn(|i| f64::from(spec.b[i] - spec.a[i]));
    let center: [f64; 2] =
        std::array::from_fn(|i| (f64::from(spec.a[i]) + f64::from(spec.b[i])) / 2.0);
    let diameter = mm(spec.diameter);
    let (shape, width, height, mut angle) = if let Some((land, _)) = polygon {
        ("custom", 0.001, 0.001, land.rotation_mdeg)
    } else if let Some(land) = &spec.shape {
        (
            if land.trapezoid_delta.is_some() {
                "trapezoid"
            } else if land.corner_radius > 0 {
                "roundrect"
            } else {
                "rect"
            },
            mm(land.size[0]),
            mm(land.size[1]),
            land.rotation_mdeg,
        )
    } else if spec.a == spec.b {
        (
            "circle",
            diameter,
            diameter,
            spec.slot.map_or(0, |slot| slot.rotation_mdeg),
        )
    } else {
        let angle = (dy.atan2(dx).to_degrees() * 1000.0).round() as i32;
        ("oval", diameter + dx.hypot(dy) / 1000.0, diameter, angle)
    };
    angle = angle.rem_euclid(360_000);
    let (kind, drill) = if let Some(slot) = spec.slot {
        let relative = (slot.rotation_mdeg - angle).rem_euclid(180_000);
        let (width, height) = match relative {
            0 => (slot.length, slot.width),
            90_000 => (slot.width, slot.length),
            _ => {
                return Err(format!(
                    "KiCad cannot represent pad {label:?} with a slot skew to its copper"
                )
                .into());
            }
        };
        let delta = std::array::from_fn(|i| center[i] - f64::from(slot.center[i]));
        let [x, y] = rotated(delta, -angle).map(|v| v / 1000.0);
        let offset = if delta == [0.0; 2] {
            String::new()
        } else {
            format!(" (offset {x:.9} {y:.9})")
        };
        (
            "thru_hole",
            format!(" (drill oval {} {}{offset})", mm(width), mm(height)),
        )
    } else if let Some(diameter) = spec.drill {
        let offset = spec
            .drill_offset
            .map_or([0.0; 2], |offset| frame.local_vector(offset));
        let suffix = if offset == [0.0; 2] {
            String::new()
        } else {
            format!(
                " (offset {:.6} {:.6})",
                offset[0] / 1000.0,
                offset[1] / 1000.0
            )
        };
        ("thru_hole", format!(" (drill {}{suffix})", mm(diameter)))
    } else {
        ("smd", String::new())
    };
    let at = frame.position(spec.slot.map_or(center, |slot| slot.center.map(f64::from)));
    let front_mask = spec.apertures.mask_enabled_on(Side::Top);
    let back_mask = spec.apertures.mask_enabled_on(Side::Bottom);
    let paste = spec.apertures.paste_enabled.unwrap_or(paste_default);
    let (metal, mask_layer, paste_layer, mask_face) = if kind == "thru_hole" {
        let (layer, mask_face) = match (front_mask, back_mask) {
            (true, true) => {
                if spec.apertures.mask_on(Side::Top).unwrap_or_default()
                    != spec.apertures.mask_on(Side::Bottom).unwrap_or_default()
                {
                    return Err(format!("KiCad export cannot preserve different front and back mask margins on pad {label}").into());
                }
                (Some("*.Mask"), side)
            }
            (true, false) => (Some("F.Mask"), Side::Top),
            (false, true) => (Some("B.Mask"), Side::Bottom),
            (false, false) => (None, side),
        };
        ("*.Cu", layer, None, mask_face)
    } else if side == Side::Top {
        (
            "F.Cu",
            front_mask.then_some("F.Mask"),
            Some("F.Paste"),
            side,
        )
    } else {
        ("B.Cu", back_mask.then_some("B.Mask"), Some("B.Paste"), side)
    };
    write!(
        out,
        "    (pad {} {kind} {shape} (at {at} {}) (size {width:.6} {height:.6}){drill} (layers \"{metal}\"",
        quoted(label),
        -mm(angle)
    )?;
    if let Some(mask_layer) = mask_layer {
        write!(out, " \"{mask_layer}\"")?;
    }
    if let Some(layer) = paste_layer.filter(|_| paste) {
        write!(out, " \"{layer}\"")?;
    }
    write!(out, ")")?;
    if let Some(land) = spec.shape.as_ref().filter(|land| land.corner_radius > 0) {
        write!(
            out,
            " (roundrect_rratio {:.9})",
            f64::from(land.corner_radius) / f64::from(spec.diameter)
        )?;
    }
    if let Some([dx, dy]) = spec.shape.as_ref().and_then(|land| land.trapezoid_delta) {
        write!(out, " (rect_delta {} {})", mm(dx), mm(dy))?;
    }
    if let Some((_, vertices)) = polygon {
        out.push_str(" (options (anchor circle)) (primitives (gr_poly (pts");
        for &[x, y] in vertices {
            write!(out, " (xy {} {})", mm(x), mm(y))?;
        }
        out.push_str(") (width 0) (fill yes)))");
    }
    if let Some(value) = spec.apertures.mask_on(mask_face) {
        write!(out, " (solder_mask_margin {})", mm(value))?;
    }
    if let Some(value) = spec.apertures.paste_on(side) {
        write!(out, " (solder_paste_margin {})", mm(value))?;
    }
    if paste
        && paste_layer.is_some()
        && let Some(ratio) = spec.apertures.paste_margin_ratio_ppm
    {
        write!(
            out,
            " (solder_paste_margin_ratio {:.6})",
            f64::from(ratio) / 1_000_000.0
        )?;
    }
    if let Some((number, name)) = extra.net {
        write!(out, " (net {number} {})", quoted(name))?;
    }
    if let Some(stack) = extra.stack {
        write!(out, " {stack}")?;
    }
    writeln!(out, ")")?;
    Ok(())
}

pub(super) fn courtyards(out: &mut String, footprint: &Footprint, side: Side) -> Result<()> {
    let mut contours = footprint.geometry.courtyards.clone();
    if let Some(rect) = footprint.geometry.courtyard {
        contours
            .entry(Side::Top)
            .or_insert_with(|| vec![crate::pour::polygon::corners(rect).to_vec()]);
    }
    for (face, paths) in contours {
        let layer = match (face, side) {
            (Side::Top, Side::Top) | (Side::Bottom, Side::Bottom) => "F.CrtYd",
            _ => "B.CrtYd",
        };
        for contour in paths {
            for (a, b) in crate::profile::edges(&contour) {
                let local = |[x, y]: Point| {
                    if side == Side::Bottom {
                        [-x, y]
                    } else {
                        [x, y]
                    }
                };
                artwork(
                    out,
                    "fp_line",
                    layer,
                    &SilkLine {
                        a: local(a),
                        b: local(b),
                        width: 50,
                        side,
                    },
                )?;
            }
        }
    }
    Ok(())
}

pub(super) fn library(footprint: &Footprint, name: &str) -> Result<String> {
    if let Some((pin, _)) = footprint
        .pads
        .iter()
        .find(|(_, pad)| !pad.layer_overrides.is_empty())
    {
        return Err(format!(
            "KiCad footprint export cannot preserve per-layer pad stacks: {name}.{pin}"
        )
        .into());
    }
    let mut out = format!(
        "(footprint {} (version 20240108) (generator \"etchline\") (layer \"F.Cu\")\n",
        quoted(name)
    );
    writeln!(out, "    (descr {})", quoted(&footprint.description))?;
    reference(
        &mut out,
        footprint
            .geometry
            .kicad_reference
            .as_deref()
            .unwrap_or("REF**"),
        Side::Top,
    )?;
    if let Some(value) = &footprint.geometry.kicad_value {
        writeln!(
            out,
            "    (fp_text value {} (at 0 0) (layer \"F.Fab\") hide (effects (font (size 1 1) (thickness 0.15))))",
            quoted(value)
        )?;
    }
    attr(&mut out, footprint.assembly)?;
    for (label, spec) in &footprint.pads {
        let label = footprint.geometry.pad_numbers.get(label).unwrap_or(label);
        let side = if spec.opposite == Some(true) {
            Side::Bottom
        } else {
            Side::Top
        };
        let paste = footprint.assembly == Some(Assembly::Smd);
        pad(
            &mut out,
            label,
            spec,
            Frame::default(),
            side,
            paste,
            PadOutput::default(),
        )?;
    }
    for opening in &footprint.geometry.holes {
        hole(&mut out, opening, Frame::default())?;
    }
    for line in &footprint.geometry.silk {
        artwork(&mut out, "fp_line", silk(line.side), line)?;
    }
    courtyards(&mut out, footprint, Side::Top)?;
    out.push_str(")\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_polygon_lands_instead_of_exporting_them_as_rectangles() {
        let spec = PadSpec {
            a: [0, 0],
            b: [0, 0],
            diameter: 1000,
            drill: None,
            drill_offset: None,
            slot: None,
            shape: Some(
                crate::land::LandInput {
                    size: None,
                    corner_radius: 0.0,
                    rotation: 0.0,
                    trapezoid_delta: None,
                    polygon: Some(vec![[0.0, 0.0], [2.0, 0.0], [0.0, 2.0]]),
                }
                .resolve()
                .unwrap(),
            ),
            opposite: None,
            layer_overrides: Default::default(),
            apertures: crate::apertures::Settings::default(),
        };
        let error = pad(
            &mut String::new(),
            "1",
            &spec,
            Frame::default(),
            Side::Top,
            true,
            PadOutput::default(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("custom polygon pad lands"));
    }
}
