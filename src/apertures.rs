use crate::fab::assembly::{Variant, classification};
use crate::geometry::{Copper, Issue, Item, LayerSet, hole_extent, within_profile};
use crate::model::{Assembly, Board, Pad, Result, Side, Via, um};
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::mesh::int::outline::offset::IntOutlineOffset;
use i_overlay::mesh::int::style::IntOutlineStyle;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(crate) mod stencil_grid;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Settings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mask_expansion: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mask_expansion_top: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mask_expansion_bottom: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) paste_expansion: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) paste_expansion_top: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) paste_expansion_bottom: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) paste_margin_ratio_ppm: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mask_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mask_enabled_top: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mask_enabled_bottom: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) paste_enabled: Option<bool>,
}

impl Settings {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn has_face_mask(self) -> bool {
        self.mask_expansion_top.is_some() || self.mask_expansion_bottom.is_some()
    }

    pub(crate) fn has_face_mask_presence(self) -> bool {
        self.mask_enabled_top.is_some() || self.mask_enabled_bottom.is_some()
    }

    pub(crate) fn mask_enabled_on(self, side: Side) -> bool {
        match side {
            Side::Top => self.mask_enabled_top,
            Side::Bottom => self.mask_enabled_bottom,
        }
        .or(self.mask_enabled)
        .unwrap_or(true)
    }

    pub(crate) fn mask_on(self, side: Side) -> Option<i32> {
        match side {
            Side::Top => self.mask_expansion_top,
            Side::Bottom => self.mask_expansion_bottom,
        }
        .or(self.mask_expansion)
    }

    pub(crate) fn has_face_paste(self) -> bool {
        self.paste_expansion_top.is_some() || self.paste_expansion_bottom.is_some()
    }

    pub(crate) fn paste_on(self, side: Side) -> Option<i32> {
        match side {
            Side::Top => self.paste_expansion_top,
            Side::Bottom => self.paste_expansion_bottom,
        }
        .or(self.paste_expansion)
    }

    pub(crate) fn over(self, defaults: Self) -> Self {
        Self {
            mask_expansion: self.mask_expansion.or(defaults.mask_expansion),
            mask_expansion_top: self
                .mask_expansion_top
                .or(if self.mask_expansion.is_none() {
                    defaults.mask_expansion_top
                } else {
                    None
                }),
            mask_expansion_bottom: self.mask_expansion_bottom.or(
                if self.mask_expansion.is_none() {
                    defaults.mask_expansion_bottom
                } else {
                    None
                },
            ),
            paste_expansion: self.paste_expansion.or(defaults.paste_expansion),
            paste_expansion_top: self
                .paste_expansion_top
                .or(if self.paste_expansion.is_none() {
                    defaults.paste_expansion_top
                } else {
                    None
                }),
            paste_expansion_bottom: self.paste_expansion_bottom.or(
                if self.paste_expansion.is_none() {
                    defaults.paste_expansion_bottom
                } else {
                    None
                },
            ),
            paste_margin_ratio_ppm: self
                .paste_margin_ratio_ppm
                .or(defaults.paste_margin_ratio_ppm),
            mask_enabled: self.mask_enabled.or(defaults.mask_enabled),
            mask_enabled_top: self.mask_enabled_top.or(if self.mask_enabled.is_none() {
                defaults.mask_enabled_top
            } else {
                None
            }),
            mask_enabled_bottom: self.mask_enabled_bottom.or(if self.mask_enabled.is_none() {
                defaults.mask_enabled_bottom
            } else {
                None
            }),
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
        if [
            self.mask_expansion,
            self.mask_expansion_top,
            self.mask_expansion_bottom,
            self.paste_expansion,
            self.paste_expansion_top,
            self.paste_expansion_bottom,
        ]
        .into_iter()
        .flatten()
        .any(|value| !bounds.contains(&value))
        {
            return Err(format!("aperture expansion is out of bounds for pad {id}").into());
        }
        self.validate_mask(width, id)?;
        if self
            .paste_margin_ratio_ppm
            .is_some_and(|ratio| !(-500_000..=1_000_000).contains(&ratio))
        {
            return Err(format!("solder-paste margin ratio is out of bounds for pad {id}").into());
        }
        if self.paste_enabled != Some(false)
            && adjusted_ratio(width, self.paste_expansion, self.paste_margin_ratio_ppm).is_none()
        {
            return Err(format!("invalid solder-paste aperture dimensions for pad {id}").into());
        }
        Ok(())
    }
}

fn adjusted(width: i32, expansion: Option<i32>) -> Option<i32> {
    let adjusted = i64::from(width) + 2 * i64::from(expansion.unwrap_or_default());
    i32::try_from(adjusted).ok().filter(|width| *width > 0)
}

fn adjusted_ratio(width: i32, expansion: Option<i32>, ratio_ppm: Option<i32>) -> Option<i32> {
    let factor = 1_000_000_i64 + 2 * i64::from(ratio_ppm.unwrap_or_default());
    let scaled = (i64::from(width) * factor + 500_000) / 1_000_000;
    let adjusted = scaled + 2 * i64::from(expansion.unwrap_or_default());
    i32::try_from(adjusted).ok().filter(|width| *width > 0)
}

fn rounded_div(value: i64, divisor: i64) -> i32 {
    let rounded = if value < 0 {
        (value - divisor / 2) / divisor
    } else {
        (value + divisor / 2) / divisor
    };
    rounded as i32
}

fn offset_land(shape: &crate::land::Land, expansion: i32) -> Result<crate::land::Land> {
    if expansion == 0 {
        return Ok(shape.clone());
    }
    let (contour, rotation_mdeg) = if let Some(polygon) = &shape.polygon {
        (polygon.clone(), shape.rotation_mdeg)
    } else {
        (shape.contour([0, 0]), 0)
    };
    let path: Vec<_> = contour.iter().map(|&[x, y]| IntPoint::new(x, y)).collect();
    let style = IntOutlineStyle::new(expansion);
    path.validate_outline(&style)
        .map_err(|error| format!("polygon aperture offset is out of range: {error}"))?;
    let result = path
        .outline(&style)
        .map_err(|error| format!("polygon aperture offset failed: {error}"))?;
    if result.len() != 1 || result[0].len() != 1 {
        return Err(
            "polygon aperture offset collapses or splits the land into multiple contours".into(),
        );
    }
    let points: Vec<_> = result[0][0]
        .iter()
        .map(|point| [point.x, point.y])
        .collect();
    if points.len() < 3 {
        return Err("polygon aperture offset collapses the land".into());
    }
    let polygon = crate::profile::validate(
        points
            .iter()
            .copied()
            .chain(points.first().copied())
            .collect(),
    )?;
    let min: [i32; 2] =
        std::array::from_fn(|axis| polygon.iter().map(|point| point[axis]).min().unwrap());
    let max: [i32; 2] =
        std::array::from_fn(|axis| polygon.iter().map(|point| point[axis]).max().unwrap());
    let land = crate::land::Land {
        size: [max[0] - min[0], max[1] - min[1]],
        corner_radius: 0,
        rotation_mdeg,
        trapezoid_delta: None,
        polygon: Some(polygon),
    };
    land.validate()?;
    Ok(land)
}

fn scale_pad(pad: &Pad, ratio_ppm: Option<i32>) -> Option<Pad> {
    let factor = 1_000_000_i64 + 2 * i64::from(ratio_ppm.unwrap_or_default());
    let scale = |value: i32| -> Option<i32> {
        let scaled = (i64::from(value) * factor + 500_000) / 1_000_000;
        i32::try_from(scaled).ok().filter(|value| *value > 0)
    };
    let scale_segment = |a: i32, b: i32| {
        let sum = i64::from(a + b) * 1_000_000;
        let a_delta = i64::from(a - b) * factor;
        let b_delta = i64::from(b - a) * factor;
        [
            rounded_div(sum + a_delta, 2_000_000),
            rounded_div(sum + b_delta, 2_000_000),
        ]
    };
    let mut scaled = pad.clone();
    scaled.a = std::array::from_fn(|axis| scale_segment(pad.a[axis], pad.b[axis])[0]);
    scaled.b = std::array::from_fn(|axis| scale_segment(pad.a[axis], pad.b[axis])[1]);
    scaled.diameter = scale(pad.diameter)?;
    if let Some(shape) = &mut scaled.shape
        && shape.polygon.is_none()
        && shape.trapezoid_delta.is_none()
    {
        shape.size = [scale(shape.size[0])?, scale(shape.size[1])?];
        shape.corner_radius = ((i64::from(shape.corner_radius) * factor + 500_000) / 1_000_000)
            .try_into()
            .ok()?;
    }
    Some(scaled)
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub(crate) mask_expansion: Option<f64>,
    pub(crate) mask_expansion_top: Option<f64>,
    pub(crate) mask_expansion_bottom: Option<f64>,
    pub(crate) paste_expansion: Option<f64>,
    pub(crate) paste_expansion_top: Option<f64>,
    pub(crate) paste_expansion_bottom: Option<f64>,
    pub(crate) paste_margin_ratio: Option<f64>,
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
        let paste_margin_ratio_ppm = self
            .paste_margin_ratio
            .map(|ratio| {
                if !ratio.is_finite() || !(-0.5..=1.0).contains(&ratio) {
                    return Err(format!("invalid solder-paste margin ratio for pad {id}"));
                }
                Ok((ratio * 1_000_000.0).round() as i32)
            })
            .transpose()?;
        Ok(Settings {
            mask_expansion: expansion(self.mask_expansion, "mask")?,
            mask_expansion_top: expansion(self.mask_expansion_top, "mask top")?,
            mask_expansion_bottom: expansion(self.mask_expansion_bottom, "mask bottom")?,
            paste_expansion: expansion(self.paste_expansion, "paste")?,
            paste_expansion_top: expansion(self.paste_expansion_top, "paste top")?,
            paste_expansion_bottom: expansion(self.paste_expansion_bottom, "paste bottom")?,
            paste_margin_ratio_ppm,
            mask_enabled: self.mask_enabled,
            mask_enabled_top: None,
            mask_enabled_bottom: None,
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
    let effective = settings.over(pad.aperture_defaults);
    validate_land_settings(pad.shape.as_ref(), effective, id)?;
    effective.validate_mask(pad.diameter, id)?;
    validate_override_apertures(pad, effective, id)?;
    if settings
        .paste_margin_ratio_ppm
        .is_some_and(|ratio| !(-500_000..=1_000_000).contains(&ratio))
    {
        return Err(format!("solder-paste margin ratio is out of bounds for pad {id}").into());
    }
    pad.aperture_overrides = settings;
    Ok(())
}

pub(crate) fn validate_land_settings(
    shape: Option<&crate::land::Land>,
    settings: Settings,
    id: &str,
) -> Result<()> {
    if let Some(shape) =
        shape.filter(|shape| shape.trapezoid_delta.is_some() || shape.polygon.is_some())
    {
        if let Some(width) = adjusted(shape.width(), settings.mask_expansion) {
            offset_land(shape, (width - shape.width()) / 2)
                .map_err(|error| format!("invalid solder-mask aperture for pad {id}: {error}"))?;
        }
        if let Some(width) = adjusted_ratio(
            shape.width(),
            settings.paste_expansion,
            settings.paste_margin_ratio_ppm,
        ) {
            offset_land(shape, (width - shape.width()) / 2)
                .map_err(|error| format!("invalid solder-paste aperture for pad {id}: {error}"))?;
        }
    }
    Ok(())
}

pub(crate) fn validate_override_apertures(pad: &Pad, settings: Settings, id: &str) -> Result<()> {
    if settings.has_face_mask() || settings.has_face_mask_presence() {
        for side in [Side::Top, Side::Bottom] {
            if pad.drill.is_none() && pad.slot.is_none() && pad.side != side {
                continue;
            }
            let face = face_pad(pad, side);
            let key = if side == Side::Top { "top" } else { "bottom" };
            validate_face_mask(
                face.diameter,
                face.shape.as_ref(),
                settings,
                side,
                &format!("{id} on {key}"),
            )?;
        }
    }
    if settings.has_face_paste() && pad.drill.is_none() && pad.slot.is_none() {
        let face = face_pad(pad, pad.side);
        let key = if pad.side == Side::Top {
            "top"
        } else {
            "bottom"
        };
        validate_face_paste(
            face.diameter,
            face.shape.as_ref(),
            settings,
            pad.side,
            &format!("{id} on {key}"),
        )?;
    }
    use crate::pad_geometry::LayerLandOverride;
    for (layer, entry) in &pad.layer_overrides {
        if matches!(layer.as_str(), "top" | "bottom")
            && let LayerLandOverride::Replace { geometry } = entry
        {
            let id = format!("{id} on {layer}");
            let mut layer_settings = settings;
            layer_settings.mask_expansion = settings.mask_on(if layer == "top" {
                Side::Top
            } else {
                Side::Bottom
            });
            validate_land_settings(geometry.shape.as_ref(), layer_settings, &id)?;
            layer_settings.validate_mask(geometry.diameter, &id)?;
        }
    }
    Ok(())
}

pub(crate) fn validate_face_mask(
    diameter: i32,
    shape: Option<&crate::land::Land>,
    settings: Settings,
    side: Side,
    id: &str,
) -> Result<()> {
    let expansion = settings.mask_on(side);
    if expansion.is_some_and(|value| !(-crate::model::LIMIT..=crate::model::LIMIT).contains(&value))
    {
        return Err(format!("solder-mask expansion out of bounds for pad {id}").into());
    }
    let face = Settings {
        mask_expansion: expansion,
        mask_enabled: Some(settings.mask_enabled_on(side)),
        ..settings
    };
    face.validate_mask(diameter, id)?;
    if face.mask_enabled != Some(false) {
        validate_land_settings(
            shape,
            Settings {
                paste_expansion: None,
                paste_margin_ratio_ppm: None,
                ..face
            },
            id,
        )?;
    }
    Ok(())
}

pub(crate) fn validate_face_paste(
    diameter: i32,
    shape: Option<&crate::land::Land>,
    settings: Settings,
    side: Side,
    id: &str,
) -> Result<()> {
    let expansion = settings.paste_on(side);
    if expansion.is_some_and(|value| !(-crate::model::LIMIT..=crate::model::LIMIT).contains(&value))
    {
        return Err(format!("solder-paste expansion out of bounds for pad {id}").into());
    }
    if settings.paste_enabled != Some(false) {
        if adjusted_ratio(diameter, expansion, settings.paste_margin_ratio_ppm).is_none() {
            return Err(format!("invalid solder-paste aperture dimensions for pad {id}").into());
        }
        let face = Settings {
            mask_expansion: None,
            paste_expansion: expansion,
            ..settings
        };
        validate_land_settings(shape, face, id)?;
    }
    Ok(())
}

fn face_pad(pad: &Pad, side: Side) -> std::borrow::Cow<'_, Pad> {
    let key = if side == Side::Top { "top" } else { "bottom" };
    if let Some(crate::pad_geometry::LayerLandOverride::Replace { geometry }) =
        pad.layer_overrides.get(key)
    {
        let mut face = pad.clone();
        face.a = geometry.a;
        face.b = geometry.b;
        face.diameter = geometry.diameter;
        face.shape = geometry.shape.clone();
        std::borrow::Cow::Owned(face)
    } else {
        std::borrow::Cow::Borrowed(pad)
    }
}

pub(crate) fn effective(pad: &Pad) -> Settings {
    pad.aperture_overrides.over(pad.aperture_defaults)
}

pub(crate) struct Opening {
    pub id: String,
    pub shape: Copper,
    pub bore: Option<Copper>,
    pub(crate) window_regions: Option<Vec<crate::pour::polygon::Shape>>,
}

impl Opening {
    pub(crate) fn paste_regions(&self) -> Vec<crate::pour::polygon::Shape> {
        use crate::pour::polygon::boolean;
        use i_overlay::core::overlay_rule::OverlayRule::Difference;
        if let Some(regions) = &self.window_regions {
            return regions.clone();
        }
        let outline = self.shape.polygon_path();
        match &self.bore {
            Some(bore) => boolean([&outline], [&bore.polygon_path()], Difference),
            None => vec![vec![outline]],
        }
    }
}

pub(crate) fn paste_region_metrics(region: &crate::pour::polygon::Shape) -> (f64, f64) {
    let area = crate::pour::polygon::shape_area2(region) as f64 / 2.0;
    let perimeter = region
        .iter()
        .flat_map(|contour| crate::profile::edges(contour))
        .map(|(a, b)| f64::from(b[0] - a[0]).hypot(f64::from(b[1] - a[1])))
        .sum();
    (area, perimeter)
}

fn opening(id: String, pad: &Pad, side: Side, width: i32, bore: Option<Copper>) -> Opening {
    let land = pad.shape.as_ref().map(|shape| {
        let expansion = (width - pad.diameter) / 2;
        if shape.trapezoid_delta.is_some() || shape.polygon.is_some() {
            offset_land(shape, expansion)
                .expect("pad aperture offsets are validated on edit and load")
        } else {
            shape.expanded(expansion)
        }
    });
    let radius = land.as_ref().map_or(f64::from(width) / 2.0, |shape| {
        f64::from(shape.corner_radius)
    });
    Opening {
        id,
        bore,
        window_regions: None,
        shape: Copper {
            land,
            a: pad.a,
            b: pad.b,
            radius,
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

pub(crate) fn via_tented_on(board: &Board, via: &crate::model::Via, side: Side) -> bool {
    via.tenting.on(side).unwrap_or_else(|| {
        board
            .net_via_tenting
            .get(&via.net)
            .is_none_or(|policy| policy.on(side))
    })
}

fn via_mask(board: &Board, side: Side) -> impl Iterator<Item = Opening> {
    board.vias.iter().filter_map(move |(id, via)| {
        if via_tented_on(board, via, side) || !via.reaches(side) {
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
            window_regions: None,
            id: format!("via/{id}"),
            shape: shape.clone(),
            bore: Some(Copper {
                radius: f64::from(via.drill) / 2.0,
                ..shape.clone()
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
                    if !settings.mask_enabled_on(side) {
                        return None;
                    }
                    let face = face_pad(pad, side);
                    let width = adjusted(face.diameter, settings.mask_on(side))?;
                    Some(opening(
                        format!("{reference}.{pin}"),
                        &face,
                        side,
                        width,
                        crate::pad_geometry::plated_bore(pad),
                    ))
                })
        })
        .chain(board.holes.iter().map(|(id, hole)| Opening {
            id: format!("hole/{id}"),
            shape: hole_extent(hole),
            bore: None,
            window_regions: None,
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
                    actual_um: None,
                    limit_um: None,
                })
            };
            if let Some(bounds) = board.outline
                && !within_profile(&opening.shape, bounds, board.profile.as_ref())
            {
                add("via_mask_edge", vec![opening.id.clone()]);
            }
            for (other_index, other) in openings.iter().enumerate() {
                if index == other_index
                    || (other_index < index && other.id.starts_with("via/"))
                    || !opening.shape.near(&other.shape, MIN_WEB_UM)
                {
                    continue;
                }
                let gap = opening.shape.gap(&other.shape);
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
            settings.mask_enabled == Some(false)
                || settings.mask_expansion.unwrap_or_default() != 0
                || settings.has_face_mask()
                || settings.has_face_mask_presence()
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
                } else {
                    let face_layer = if pad.side == Side::Top {
                        "top"
                    } else {
                        "bottom"
                    };
                    let supporting_land = crate::pad_geometry::resolve_pad_layer(
                        board,
                        pad,
                        face_layer,
                        &pad.layer_overrides,
                    )?
                    .land;
                    let Some(supporting_land) = supporting_land else {
                        errors.push(format!(
                            "paste window for pad {reference}.{pin} has no supporting copper on {face_layer}"
                        ));
                        continue;
                    };
                    let face = face_pad(pad, pad.side);
                    let aperture = if face.shape.as_ref().is_some_and(|shape| {
                        shape.trapezoid_delta.is_some() || shape.polygon.is_some()
                    }) {
                        adjusted_ratio(
                            face.diameter,
                            settings.paste_on(pad.side),
                            settings.paste_margin_ratio_ppm,
                        )
                        .map(|width| opening(id.clone(), &face, pad.side, width, None))
                    } else {
                        scale_pad(&face, settings.paste_margin_ratio_ppm).and_then(|scaled| {
                            adjusted(scaled.diameter, settings.paste_on(pad.side))
                                .map(|width| opening(id.clone(), &scaled, pad.side, width, None))
                        })
                    };
                    if let Some(mut aperture) = aperture {
                        if let Some(grid) = board.stencil_grids.get(&aperture.id) {
                            let rotation = face.shape.as_ref().map_or_else(
                                || {
                                    crate::model::ComponentTransform::from_component(component)
                                        .placed_angle(0)
                                },
                                |land| land.rotation_mdeg,
                            );
                            aperture.window_regions = Some(grid.clip(&aperture.shape, rotation)?);
                            let support =
                                crate::geometry::Copper {
                                    land: supporting_land.shape.clone(),
                                    a: supporting_land.a,
                                    b: supporting_land.b,
                                    radius: supporting_land.shape.as_ref().map_or(
                                        f64::from(supporting_land.diameter) / 2.0,
                                        |shape| f64::from(shape.corner_radius),
                                    ),
                                    layers: crate::geometry::LayerSet::Single(
                                        if pad.side == Side::Top {
                                            crate::geometry::CopperLayer::Top
                                        } else {
                                            crate::geometry::CopperLayer::Bottom
                                        },
                                    ),
                                };
                            let support_outline = support.polygon_path();
                            let windows = aperture.paste_regions();
                            let unsupported = crate::pour::polygon::boolean(
                                windows.iter().flatten(),
                                [&support_outline],
                                i_overlay::core::overlay_rule::OverlayRule::Difference,
                            );
                            if !unsupported.is_empty() {
                                errors.push(format!(
                                    "paste window for pad {reference}.{pin} extends beyond supporting copper on {face_layer} in {} region(s)",
                                    unsupported.len()
                                ));
                                continue;
                            }
                        }
                        if let Some(exclusions) = board.paste_exclusions.get(&aperture.id) {
                            let voids =
                                stencil_grid::exclusion_paths(component, &face, exclusions)?;
                            let regions = aperture.paste_regions();
                            let shapes = crate::pour::polygon::boolean(
                                regions.iter().flatten(),
                                &voids,
                                i_overlay::core::overlay_rule::OverlayRule::Difference,
                            );
                            if shapes.is_empty() {
                                return Err(format!(
                                    "paste exclusions remove every aperture for {}",
                                    aperture.id
                                )
                                .into());
                            }
                            aperture.window_regions = Some(shapes);
                        }
                        layers.entry(pad.side).or_default().push(aperture);
                    } else {
                        errors.push(format!("invalid solder-paste aperture dimensions for pad {id}; adjust margin or disable paste explicitly"));
                    }
                }
            }
        }
        if !errors.is_empty() {
            return Err(errors.join("\n").into());
        }
        Ok(Self { layers, omitted })
    }

    pub(crate) fn coverage(&self, board: &Board) -> Value {
        use crate::pour::polygon::shape_area2;
        let lands: BTreeMap<_, _> = self
            .layers
            .iter()
            .flat_map(|(side, openings)| {
                openings.iter().filter_map(move |opening| {
                    let pad = board.pad(&opening.id).ok()?;
                    let land = crate::geometry::pad_copper(&face_pad(pad, *side));
                    let land_area =
                        shape_area2(&vec![land.polygon_path()]).unsigned_abs() as f64 / 2.0;
                    let regions = opening.paste_regions();
                    let area = regions.iter().map(shape_area2).sum::<i64>() as f64 / 2.0;
                    let fraction =
                        (land_area > 0.0).then(|| (area * 1_000_000.0 / land_area).round() as i64);
                    let window_ids = (0..regions.len())
                        .map(|index| format!("{}/window-{:03}", opening.id, index + 1))
                        .collect::<Vec<_>>();
                    Some((
                        &opening.id,
                        json!({"side":side,"paste_area_um2":area,"land_area_um2":land_area,
                    "coverage_ppm":fraction,"contours_um":regions,"window_ids":window_ids}),
                    ))
                })
            })
            .collect();
        let grids: BTreeMap<_, _> = board
            .stencil_grids
            .iter()
            .filter(|(pad, _)| lands.contains_key(pad))
            .collect();
        json!({"lands":lands,"disabled_pads":self.omitted,"window_grids":grids})
    }

    pub(crate) fn paste_volume(&self, thickness_um: i32) -> Value {
        let mut volumes = BTreeMap::<&str, f64>::new();
        for aperture in self.layers.values().flatten() {
            let Some((component, _)) = aperture.id.split_once('.') else {
                continue;
            };
            let area = aperture
                .paste_regions()
                .iter()
                .map(|region| paste_region_metrics(region).0)
                .sum::<f64>();
            *volumes.entry(component).or_default() += area * f64::from(thickness_um);
        }
        json!({"foil_thickness_um":thickness_um,"volume_um3":volumes,
            "model":"resolved aperture area times foil thickness",
            "limitations":"does not estimate paste transfer or process loss"})
    }
}

pub(crate) fn compare_stencils(board: &Board) -> Result<Vec<Value>> {
    use crate::pour::polygon::{Shape, boolean};
    use i_overlay::core::overlay_rule::OverlayRule::Subject;
    type Foil = BTreeMap<Side, Vec<Shape>>;
    let mut groups = BTreeMap::<Foil, Vec<Option<&str>>>::new();
    for (name, variant) in std::iter::once((None, None)).chain(
        board
            .assembly_variants
            .iter()
            .map(|(name, variant)| (Some(name.as_str()), Some(variant))),
    ) {
        let stencil = Stencil::build(board, variant)?;
        let foil = stencil
            .layers
            .into_iter()
            .map(|(side, openings)| {
                let regions: Vec<_> = openings.iter().flat_map(Opening::paste_regions).collect();
                let mut canonical = boolean(regions.iter().flatten(), [], Subject);
                for region in &mut canonical {
                    for contour in region.iter_mut() {
                        if let Some((index, _)) =
                            contour.iter().enumerate().min_by_key(|&(_, point)| point)
                        {
                            contour.rotate_left(index);
                        }
                    }
                    region[1..].sort_unstable();
                }
                canonical.sort_unstable();
                (side, canonical)
            })
            .collect();
        groups.entry(foil).or_default().push(name);
    }
    Ok(groups
        .into_iter()
        .map(|(foil, variants)| {
            let regions = BTreeMap::from([
                (Side::Top, foil.get(&Side::Top).map_or(0, Vec::len)),
                (Side::Bottom, foil.get(&Side::Bottom).map_or(0, Vec::len)),
            ]);
            json!({"variants":variants,"regions_by_face":regions})
        })
        .collect())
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
                if settings.has_face_mask() {
                    details["mask_expansion_by_face_um"] = json!({
                        "top": settings.mask_on(Side::Top).unwrap_or_default(),
                        "bottom": settings.mask_on(Side::Bottom).unwrap_or_default()
                    });
                }
                if settings.has_face_mask_presence() {
                    details["mask_enabled_by_face"] = json!({
                        "top": settings.mask_enabled_on(Side::Top),
                        "bottom": settings.mask_enabled_on(Side::Bottom)
                    });
                }
                if settings.has_face_paste() {
                    details["paste_expansion_by_face_um"] = json!({
                        "top": settings.paste_on(Side::Top).unwrap_or_default(),
                        "bottom": settings.paste_on(Side::Bottom).unwrap_or_default()
                    });
                }
                if let Some(ratio) = settings.paste_margin_ratio_ppm {
                    details["paste_margin_ratio"] = json!(f64::from(ratio) / 1_000_000.0);
                }
                if let Some(shape) = &pad.shape {
                    details["land_um"] = json!({"center":pad.a,"shape":shape});
                }
                if let Some(offset) = pad.drill_offset {
                    details["drill_offset_um"] = json!(offset);
                    details["drill_center_um"] =
                        json!([pad.a[0] + offset[0], pad.a[1] + offset[1]]);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_mask_margins_keep_uniform_fallback_and_reject_a_collapsed_face() {
        let mut board = Board::default();
        let place = serde_json::from_value(serde_json::json!({
            "op":"place","id":"J1","part":"POWER-2","library_revision":1,
            "at":[10,10],"rotation":0,"side":"top"
        }))
        .unwrap();
        crate::model::edit(&mut board, place, crate::parts::get).unwrap();
        let radius = |board: &Board, side| {
            mask(board, side)
                .find(|o| o.id == "J1.POS")
                .unwrap()
                .shape
                .radius
        };
        assert_eq!(radius(&board, Side::Top), radius(&board, Side::Bottom));
        let input = |settings| serde_json::from_value(settings).unwrap();
        set(
            &mut board,
            "J1.POS",
            input(serde_json::json!({
                "mask_expansion":0.04,"mask_expansion_top":0.1,"mask_expansion_bottom":-0.05
            })),
        )
        .unwrap();
        assert_eq!(radius(&board, Side::Top), 900.0);
        assert_eq!(radius(&board, Side::Bottom), 750.0);
        let before = board.clone();
        assert!(
            set(
                &mut board,
                "J1.POS",
                input(serde_json::json!({
                    "mask_expansion_bottom":-0.9
                }))
            )
            .unwrap_err()
            .to_string()
            .contains("bottom")
        );
        assert_eq!(before, board);
        let pad = board
            .components
            .get_mut("J1")
            .unwrap()
            .pads
            .get_mut("POS")
            .unwrap();
        pad.aperture_defaults.mask_expansion_bottom = Some(75);
        set(
            &mut board,
            "J1.POS",
            input(serde_json::json!({"mask_expansion":0.04})),
        )
        .unwrap();
        assert_eq!(radius(&board, Side::Top), 840.0);
        assert_eq!(radius(&board, Side::Bottom), 840.0);
    }

    fn polygon(points: Vec<[f64; 2]>) -> crate::land::Land {
        crate::land::LandInput {
            size: None,
            corner_radius: 0.0,
            rotation: 0.0,
            trapezoid_delta: None,
            polygon: Some(points),
        }
        .resolve()
        .unwrap()
    }

    #[test]
    fn polygon_aperture_offsets_are_integer_and_deterministic() {
        let land = polygon(vec![[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]);
        let first = offset_land(&land, 125).unwrap();
        let second = offset_land(&land, 125).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.size, [2250, 2250]);
        assert_eq!(first.polygon.as_ref().unwrap().len(), 8);
    }

    #[test]
    fn concave_polygon_offsets_preserve_notches_and_reject_collapse() {
        let land = polygon(vec![
            [-2.0, -2.0],
            [2.0, -2.0],
            [2.0, -1.0],
            [-1.0, -1.0],
            [-1.0, 2.0],
            [-2.0, 2.0],
        ]);
        let inset = offset_land(&land, -100).unwrap();
        assert_eq!(inset.size, [3800, 3800]);
        assert!(inset.signed_distance([0, 0], [500, 500]) > 0.0);
        assert!(offset_land(&land, -2100).is_err());
    }
}

#[cfg(test)]
#[test]
fn outer_pad_overrides_resolve_mask_and_paste_without_moving_the_bore() {
    use crate::pad_geometry::{LayerLand, LayerLandOverride};
    let mut board = Board::default();
    for edit in [
        serde_json::json!({"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[10,10],"rotation":0,"side":"top"}),
        serde_json::json!({"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[20,10],"rotation":0,"side":"bottom"}),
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
    let center = pad.a;
    let original = pad.diameter;
    let shifted = [center[0] + 100, center[1]];
    pad.layer_overrides.insert(
        "bottom".into(),
        LayerLandOverride::Replace {
            geometry: LayerLand {
                a: shifted,
                b: shifted,
                diameter: original + 400,
                shape: None,
            },
        },
    );
    let smd = board
        .components
        .get_mut("R1")
        .unwrap()
        .pads
        .get_mut("1")
        .unwrap();
    let landing = smd.a;
    smd.layer_overrides.insert(
        "bottom".into(),
        LayerLandOverride::Replace {
            geometry: LayerLand {
                a: landing,
                b: landing,
                diameter: 1300,
                shape: None,
            },
        },
    );
    let top = mask(&board, Side::Top).find(|o| o.id == "J1.POS").unwrap();
    let bottom = mask(&board, Side::Bottom)
        .find(|o| o.id == "J1.POS")
        .unwrap();
    assert_eq!(top.shape.a, center);
    assert_eq!(bottom.shape.a, shifted);
    assert_eq!(bottom.shape.radius - top.shape.radius, 200.0);
    assert_eq!(top.bore.unwrap().a, center);
    assert_eq!(bottom.bore.unwrap().a, center);
    let stencil = Stencil::build(&board, None).unwrap();
    let paste = stencil.layers[&Side::Bottom]
        .iter()
        .find(|o| o.id == "R1.1")
        .unwrap();
    assert_eq!(paste.shape.radius, 650.0);
}

#[cfg(test)]
#[test]
fn paste_face_margins_select_the_placed_face_and_check_collapse() {
    let mut board = Board::default();
    for (id, side) in [("R1", "top"), ("R2", "bottom")] {
        let place = serde_json::from_value(json!({
            "op":"place","id":id,"part":"R-0805","library_revision":1,
            "at":[10,10],"rotation":0,"side":side
        }))
        .unwrap();
        crate::model::edit(&mut board, place, crate::parts::get).unwrap();
        set(
            &mut board,
            &format!("{id}.1"),
            serde_json::from_value(json!({
                "paste_expansion_top":0.05, "paste_expansion_bottom":-0.1
            }))
            .unwrap(),
        )
        .unwrap();
    }
    let stencil = Stencil::build(&board, None).unwrap();
    for (id, side, expected) in [("R1.1", Side::Top, 600.0), ("R2.1", Side::Bottom, 450.0)] {
        let aperture = stencil.layers[&side].iter().find(|o| o.id == id).unwrap();
        assert_eq!(aperture.shape.radius, expected);
    }
    let before = board.clone();
    let collapsed = set(
        &mut board,
        "R2.1",
        serde_json::from_value(json!({
            "paste_expansion_top":0.05,"paste_expansion_bottom":-0.55
        }))
        .unwrap(),
    )
    .unwrap_err();
    assert!(collapsed.to_string().contains("R2.1 on bottom"));
    assert_eq!(board, before);
}
