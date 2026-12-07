use crate::geometry::{Copper, hole_extent};
use crate::model::{Board, Pad, Result, Side, um};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Settings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mask_expansion: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    paste_expansion: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mask_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    paste_enabled: Option<bool>,
}

impl Settings {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn over(self, defaults: Self) -> Self {
        Self {
            mask_expansion: self.mask_expansion.or(defaults.mask_expansion),
            paste_expansion: self.paste_expansion.or(defaults.paste_expansion),
            mask_enabled: self.mask_enabled.or(defaults.mask_enabled),
            paste_enabled: self.paste_enabled.or(defaults.paste_enabled),
        }
    }

    pub(crate) fn validate_mask(self, width: i32, id: &str) -> Result<()> {
        if self.mask_enabled != Some(false) && adjusted(width, self.mask_expansion).is_none() {
            return Err(format!("invalid solder-mask aperture dimensions for pad {id}").into());
        }
        Ok(())
    }
}

fn adjusted(width: i32, expansion: Option<i32>) -> Option<i32> {
    let adjusted = i64::from(width) + 2 * i64::from(expansion.unwrap_or_default());
    i32::try_from(adjusted).ok().filter(|width| *width > 0)
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    mask_expansion: Option<f64>,
    paste_expansion: Option<f64>,
    mask_enabled: Option<bool>,
    paste_enabled: Option<bool>,
}

impl Input {
    pub(crate) fn resolve(self) -> Result<Settings> {
        Ok(Settings {
            mask_expansion: self.mask_expansion.map(um).transpose()?,
            paste_expansion: self.paste_expansion.map(um).transpose()?,
            mask_enabled: self.mask_enabled,
            paste_enabled: self.paste_enabled,
        })
    }
}

pub(crate) fn set(board: &mut Board, id: &str, input: Input) -> Result<()> {
    let (reference, pin) = id.split_once('.').ok_or("use COMPONENT.PAD")?;
    let pad = board
        .components
        .get_mut(reference)
        .and_then(|component| component.pads.get_mut(pin))
        .ok_or_else(|| format!("unknown pad {id}"))?;
    let settings = input.resolve()?;
    settings
        .over(pad.aperture_defaults)
        .validate_mask(pad.diameter, id)?;
    pad.aperture_overrides = settings;
    Ok(())
}

fn effective(pad: &Pad) -> Settings {
    pad.aperture_overrides.over(pad.aperture_defaults)
}

pub(crate) struct Opening {
    pub id: String,
    pub shape: Copper,
}

fn opening(id: String, pad: &Pad, side: Side, width: i32) -> Opening {
    Opening {
        id,
        shape: Copper {
            a: pad.a,
            b: pad.b,
            radius: f64::from(width) / 2.0,
            side: Some(side),
        },
    }
}

// Routing vias are tented. Mechanical holes retain their nominal opening.
pub(crate) fn mask(board: &Board, side: Side) -> impl Iterator<Item = Opening> {
    board
        .components
        .iter()
        .flat_map(move |(reference, component)| {
            component
                .pads
                .iter()
                .filter(move |(_, pad)| pad.drill.is_some() || pad.side == side)
                .filter_map(move |(pin, pad)| {
                    let settings = effective(pad);
                    if settings.mask_enabled == Some(false) {
                        return None;
                    }
                    let width = adjusted(pad.diameter, settings.mask_expansion)?;
                    Some(opening(format!("{reference}.{pin}"), pad, side, width))
                })
        })
        .chain(board.holes.iter().map(|(id, hole)| Opening {
            id: format!("hole/{id}"),
            shape: hole_extent(hole),
        }))
}

pub(crate) fn has_mask_settings(board: &Board) -> bool {
    board
        .components
        .values()
        .flat_map(|component| component.pads.values())
        .any(|pad| {
            let settings = effective(pad);
            settings.mask_enabled == Some(false) || settings.mask_expansion.unwrap_or_default() != 0
        })
}

pub(crate) fn inspect(board: &Board) -> Value {
    let millimeters = |value: Option<i32>| f64::from(value.unwrap_or_default()) / 1000.0;
    let pads: BTreeMap<_, _> = board
        .components
        .iter()
        .flat_map(|(reference, component)| {
            component.pads.iter().map(move |(pin, pad)| {
                let settings = effective(pad);
                (
                    format!("{reference}.{pin}"),
                    json!({
                        "side": pad.side,
                        "mask_expansion_mm": millimeters(settings.mask_expansion),
                        "paste_expansion_mm": millimeters(settings.paste_expansion),
                        "mask_enabled": settings.mask_enabled.unwrap_or(true),
                        "paste_enabled": settings.paste_enabled,
                    }),
                )
            })
        })
        .collect();
    json!(pads)
}
