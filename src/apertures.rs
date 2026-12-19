use crate::fab::assembly::{Variant, classification};
use crate::geometry::{Copper, Issue, Item, LayerSet, hole_extent, within_profile};
use crate::model::{Assembly, Board, Pad, Result, Side, Via, um};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Settings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mask_expansion: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) paste_expansion: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mask_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) paste_enabled: Option<bool>,
}

impl Settings {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn over(self, defaults: Self) -> Self {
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

    pub(crate) fn validate_library(self, width: i32, id: &str) -> Result<()> {
        let bounds = -crate::model::LIMIT..=crate::model::LIMIT;
        if [self.mask_expansion, self.paste_expansion]
            .into_iter()
            .flatten()
            .any(|value| !bounds.contains(&value))
        {
            return Err(format!("aperture expansion is out of bounds for pad {id}").into());
        }
        self.validate_mask(width, id)?;
        if self.paste_enabled != Some(false) && adjusted(width, self.paste_expansion).is_none() {
            return Err(format!("invalid solder-paste aperture dimensions for pad {id}").into());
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
    pub(crate) mask_expansion: Option<f64>,
    pub(crate) paste_expansion: Option<f64>,
    pub(crate) mask_enabled: Option<bool>,
    pub(crate) paste_enabled: Option<bool>,
}

impl Input {
    pub(crate) fn resolve(self, id: &str) -> Result<Settings> {
        let expansion = |value: Option<f64>, layer| {
            value
                .map(um)
                .transpose()
                .map_err(|error| format!("invalid solder-{layer} expansion for pad {id}: {error}"))
        };
        Ok(Settings {
            mask_expansion: expansion(self.mask_expansion, "mask")?,
            paste_expansion: expansion(self.paste_expansion, "paste")?,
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
    let settings = input.resolve(id)?;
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
    pub bore: Option<Copper>,
}

fn opening(id: String, pad: &Pad, side: Side, width: i32) -> Opening {
    let land = pad
        .shape
        .map(|shape| shape.expanded((width - pad.diameter) / 2));
    Opening {
        id,
        bore: pad.slot.map(crate::pad_geometry::Slot::bore).or_else(|| {
            pad.drill.map(|width| Copper {
                land: None,
                a: pad.a,
                b: pad.a,
                radius: f64::from(width) / 2.0,
                layers: crate::geometry::LayerSet::All,
            })
        }),
        shape: Copper {
            land,
            a: pad.a,
            b: pad.b,
            radius: land.map_or(f64::from(width) / 2.0, |shape| {
                f64::from(shape.corner_radius)
            }),
            layers: crate::geometry::LayerSet::on_face(side),
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ViaTenting {
    pub top: bool,
    pub bottom: bool,
}

impl ViaTenting {
    pub(crate) fn on(self, side: Side) -> bool {
        match side {
            Side::Top => self.top,
            Side::Bottom => self.bottom,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ViaTentingOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<bool>,
}

impl ViaTentingOverride {
    pub(crate) fn is_empty(&self) -> bool {
        self.top.is_none() && self.bottom.is_none()
    }

    fn on(self, side: Side) -> Option<bool> {
        match side {
            Side::Top => self.top,
            Side::Bottom => self.bottom,
        }
    }

    pub(crate) fn validate(self, via: &Via, id: &str) -> Result<()> {
        for side in [Side::Top, Side::Bottom] {
            if self.on(side).is_some() && !via.reaches(side) {
                return Err(format!("via/{id} has no {side:?} face for a tenting override").into());
            }
        }
        Ok(())
    }
}

pub(crate) fn has_via_tenting(board: &Board) -> bool {
    !board.net_via_tenting.is_empty() || board.vias.values().any(|via| !via.tenting.is_empty())
}

fn via_mask(board: &Board, side: Side) -> impl Iterator<Item = Opening> {
    board.vias.iter().filter_map(move |(id, via)| {
        let tented = via.tenting.on(side).unwrap_or_else(|| {
            board
                .net_via_tenting
                .get(&via.net)
                .is_none_or(|policy| policy.on(side))
        });
        if tented || !via.reaches(side) {
            return None;
        }
        let shape = Copper {
            land: None,
            a: via.at,
            b: via.at,
            radius: f64::from(via.diameter) / 2.0,
            layers: LayerSet::on_face(side),
        };
        Some(Opening {
            id: format!("via/{id}"),
            shape,
            bore: Some(Copper {
                radius: f64::from(via.drill) / 2.0,
                ..shape
            }),
        })
    })
}

pub(crate) fn via_mask_report(board: &Board) -> Option<Value> {
    has_via_tenting(board).then(|| {
        let openings = |side| {
            via_mask(board, side)
                .map(|opening| opening.id)
                .collect::<Vec<_>>()
        };
        let mut report = json!({
            "default":"tented_both_sides",
            "net_tenting":board.net_via_tenting,
            "openings":{"top":openings(Side::Top),"bottom":openings(Side::Bottom)}
        });
        let overrides: BTreeMap<_, _> = board
            .vias
            .iter()
            .filter(|(_, via)| !via.tenting.is_empty())
            .map(|(id, via)| (id, via.tenting))
            .collect();
        if !overrides.is_empty() {
            report["via_overrides"] = json!(overrides);
        }
        report
    })
}

pub(crate) fn mask(board: &Board, side: Side) -> impl Iterator<Item = Opening> {
    board
        .components
        .iter()
        .flat_map(move |(reference, component)| {
            component
                .pads
                .iter()
                .filter(move |(_, pad)| {
                    pad.drill.is_some() || pad.slot.is_some() || pad.side == side
                })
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
            bore: None,
        }))
        .chain(via_mask(board, side))
}

pub(crate) fn via_mask_issues(board: &Board, items: &[Item<'_>]) -> Vec<Issue> {
    const MIN_WEB_UM: f64 = 100.0;
    if !has_via_tenting(board) {
        return Vec::new();
    }
    let nets: BTreeMap<_, _> = items
        .iter()
        .map(|item| (item.id.as_str(), item.net))
        .collect();
    let mut issues = Vec::new();
    for side in [Side::Top, Side::Bottom] {
        let openings: Vec<_> = mask(board, side).collect();
        for (index, opening) in openings.iter().enumerate() {
            if !opening.id.starts_with("via/") {
                continue;
            }
            let net = nets[opening.id.as_str()].map(str::to_owned);
            let mut add = |code, ids| {
                issues.push(Issue {
                    code,
                    net: net.clone(),
                    items: ids,
                    at_um: Some(opening.shape.a),
                    side: Some(side),
                    layer: None,
                    reason: None,
                })
            };
            if let Some(bounds) = board.outline
                && !within_profile(opening.shape, bounds, board.profile.as_ref())
            {
                add("via_mask_edge", vec![opening.id.clone()]);
            }
            for (other_index, other) in openings.iter().enumerate() {
                if index == other_index
                    || (other_index < index && other.id.starts_with("via/"))
                    || !opening.shape.near(other.shape, MIN_WEB_UM)
                {
                    continue;
                }
                let gap = opening.shape.gap(other.shape);
                let same_net = net.is_some()
                    && net.as_deref() == nets.get(other.id.as_str()).copied().flatten();
                // Copper on a common net can use a shared aperture.
                if gap < MIN_WEB_UM - 1e-7 && !(same_net && gap <= 1e-7) {
                    add("via_mask_web", vec![opening.id.clone(), other.id.clone()]);
                }
            }
        }
    }
    issues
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

pub(crate) struct Stencil {
    pub layers: BTreeMap<Side, Vec<Opening>>,
    pub omitted: Vec<String>,
}

fn paste_candidate(mounting: Option<Assembly>, pad: &Pad, mechanical: bool) -> bool {
    mounting == Some(Assembly::Smd) && pad.drill.is_none() && pad.slot.is_none() && !mechanical
}

impl Stencil {
    pub(crate) fn build(board: &Board, variant: Option<&Variant>) -> Result<Self> {
        let mut layers: BTreeMap<_, Vec<_>> = BTreeMap::new();
        let mut omitted = Vec::new();
        let mut errors = Vec::new();
        for (reference, component) in &board.components {
            if !Variant::populated(variant, reference) {
                continue;
            }
            let (mounting, _) = classification(board, component);
            for (pin, pad) in &component.pads {
                let settings = effective(pad);
                let candidate =
                    paste_candidate(mounting, pad, component.mechanical_pads.contains(pin));
                if !settings.paste_enabled.unwrap_or(candidate) {
                    if candidate && settings.paste_enabled == Some(false) {
                        omitted.push(format!("{reference}.{pin}"));
                    }
                    continue;
                }
                let id = format!("{reference}.{pin}");
                if !candidate || pad.side != component.side {
                    errors.push(format!(
                        "unsupported solder-paste aperture for pad {id}; disable paste explicitly"
                    ));
                } else if let Some(width) = adjusted(pad.diameter, settings.paste_expansion) {
                    layers
                        .entry(pad.side)
                        .or_default()
                        .push(opening(id, pad, pad.side, width));
                } else {
                    errors.push(format!("invalid solder-paste aperture dimensions for pad {id}; adjust expansion or disable paste explicitly"));
                }
            }
        }
        if !errors.is_empty() {
            return Err(errors.join("\n").into());
        }
        Ok(Self { layers, omitted })
    }
}

pub(crate) fn inspect(board: &Board) -> Value {
    let millimeters = |value: Option<i32>| f64::from(value.unwrap_or_default()) / 1000.0;
    let pads: BTreeMap<_, _> = board
        .components
        .iter()
        .flat_map(|(reference, component)| {
            let (mounting, _) = classification(board, component);
            component.pads.iter().map(move |(pin, pad)| {
                let settings = effective(pad);
                let candidate =
                    paste_candidate(mounting, pad, component.mechanical_pads.contains(pin));
                let mut details = json!({
                        "side": pad.side,
                        "mask_expansion_mm": millimeters(settings.mask_expansion),
                        "paste_expansion_mm": millimeters(settings.paste_expansion),
                        "mask_enabled": settings.mask_enabled.unwrap_or(true),
                        "paste_enabled": settings.paste_enabled.unwrap_or(candidate),
                        "paste_eligible": candidate && pad.side == component.side,
                });
                if let Some(shape) = pad.shape {
                    details["land_um"] = json!({"center":pad.a,"shape":shape});
                }
                if let Some(slot) = pad.slot {
                    details["slot_um"] = json!({"geometry":slot,"ends":slot.ends(),"plated":true});
                }
                (format!("{reference}.{pin}"), details)
            })
        })
        .collect();
    json!(pads)
}
