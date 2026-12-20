use crate::model::{Board, Pad, Result};
use crate::pad_geometry::{LayerLand, normalize_pad_layer_overrides, resolve_pad_layer};
use std::fmt::Write;

pub(super) struct ExportStack {
    pub front: LayerLand,
    pub sexpr: String,
}

pub(super) fn for_pad(board: &Board, pad: &Pad) -> Result<Option<ExportStack>> {
    let mut overrides = pad.layer_overrides.clone();
    normalize_pad_layer_overrides(board, pad, &mut overrides);
    if overrides.is_empty() {
        return Ok(None);
    }
    if pad.drill.is_none() && pad.slot.is_none() {
        return Err("stack export requires through plating".into());
    }
    let resolve = |layer: &str| -> Result<LayerLand> {
        resolve_pad_layer(board, pad, layer, &overrides)?
            .land
            .ok_or_else(|| format!("suppressed land on {layer} cannot be represented").into())
    };
    let front = resolve("top")?;
    let back = resolve("bottom")?;
    let inner = board
        .inner_copper_layers
        .iter()
        .map(|layer| resolve(layer))
        .collect::<Result<Vec<_>>>()?;
    let anchor = pad.slot.map_or(pad.a, |slot| slot.center);
    if [&front, &back]
        .into_iter()
        .chain(&inner)
        .any(|land| land.a != anchor || land.b != anchor)
    {
        return Err("stack export requires centered lands on the pad anchor".into());
    }
    let angle = front.shape.as_ref().map_or_else(
        || pad.slot.map_or(0, |slot| slot.rotation_mdeg),
        |shape| shape.rotation_mdeg,
    );
    let first = inner.first().unwrap_or(&front);
    let mut sexpr = if inner.iter().all(|land| land == first) {
        let mut grouped = String::from("(padstack (mode front_inner_back)");
        write_layer(&mut grouped, "Inner", first, angle)?;
        grouped
    } else {
        let mut custom = String::from("(padstack (mode custom)");
        for (index, land) in inner.iter().enumerate() {
            write_layer(&mut custom, &format!("In{}.Cu", index + 1), land, angle)?;
        }
        custom
    };
    write_layer(&mut sexpr, "B.Cu", &back, angle)?;
    sexpr.push(')');
    Ok(Some(ExportStack { front, sexpr }))
}

fn write_layer(out: &mut String, layer: &str, land: &LayerLand, angle: i32) -> Result<()> {
    use super::footprint::mm;
    let (kind, size) = match &land.shape {
        None => ("circle", [land.diameter; 2]),
        Some(shape) if shape.rotation_mdeg == angle && shape.polygon.is_none() => {
            let kind = if shape.trapezoid_delta.is_some() {
                "trapezoid"
            } else if shape.corner_radius > 0 {
                "roundrect"
            } else {
                "rect"
            };
            (kind, shape.size)
        }
        Some(_) => {
            return Err(format!(
                "padstack land on {layer} requires a shared angle and supported shape"
            )
            .into());
        }
    };
    write!(
        out,
        " (layer \"{layer}\" (shape {kind}) (size {} {})",
        mm(size[0]),
        mm(size[1])
    )?;
    if let Some(shape) = &land.shape {
        if shape.corner_radius > 0 {
            write!(
                out,
                " (roundrect_rratio {:.9})",
                f64::from(shape.corner_radius) / f64::from(shape.width())
            )?;
        }
        if let Some([dx, dy]) = shape.trapezoid_delta {
            write!(out, " (rect_delta {} {})", mm(dx), mm(dy))?;
        }
    }
    out.push(')');
    Ok(())
}
