use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub type Point = [i32; 2];

pub const LIMIT: i32 = 200_000;
pub const CLEARANCE: f64 = 150.0;
pub const EDGE: f64 = 250.0;
pub const TRACK: i32 = 200;
pub const VIA: [i32; 2] = [600, 300];
pub const MIN_DRILL: i32 = 250;
pub const ANNULUS: i32 = 125;
const BOARD_THICKNESS_UM_DEFAULT: i32 = 1600;
pub(crate) const BOARD_THICKNESS_UM_RANGE: std::ops::RangeInclusive<i32> = 100..=10_000;

pub fn um(value: f64) -> Result<i32> {
    let scaled = value * 1000.0;
    if !scaled.is_finite() || scaled.abs() > f64::from(LIMIT) {
        return Err("coordinate or dimension outside Â±200 mm".into());
    }
    if (scaled - scaled.round()).abs() > 1e-7 {
        return Err("use millimeters with micrometer precision".into());
    }
    Ok(scaled.round() as i32)
}

pub fn point(mm: [f64; 2]) -> Result<Point> {
    Ok([um(mm[0])?, um(mm[1])?])
}

pub fn size(mm: f64) -> Result<i32> {
    match um(mm)? {
        value if value > 0 => Ok(value),
        _ => Err("dimension must be positive".into()),
    }
}

pub fn id(value: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    {
        return Err(format!("invalid identifier {value:?}").into());
    }
    Ok(())
}

pub(crate) fn net_id(value: &str) -> Result<()> {
    if value.len() > 64 {
        return Err(format!("invalid net identifier {value:?}").into());
    }
    id(value.strip_suffix('+').unwrap_or(value))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Top,
    Bottom,
}

impl Side {
    pub fn other(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub struct Rect {
    pub min: Point,
    pub max: Point,
}

impl Rect {
    pub fn from_mm(min: [f64; 2], max: [f64; 2]) -> Result<Self> {
        let rect = Self {
            min: point(min)?,
            max: point(max)?,
        };
        if (0..2).any(|axis| rect.min[axis] >= rect.max[axis]) {
            return Err("rectangle min must be below max on both axes".into());
        }
        Ok(rect)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RectInput {
    pub min: [f64; 2],
    pub max: [f64; 2],
}

impl RectInput {
    pub(crate) fn resolve(self) -> Result<Rect> {
        Rect::from_mm(self.min, self.max)
    }
}

/// A routing keepout. Rectangles retain the original serialized shape while
/// polygons store a simple contour in native micrometers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Keepout {
    Rectangle(Rect),
    Polygon(Polygon),
    RestrictedRectangle {
        rect: Rect,
        restrictions: KeepoutRestrictions,
        layers: Option<Vec<String>>,
    },
    RestrictedPolygon {
        polygon: Polygon,
        restrictions: KeepoutRestrictions,
        layers: Option<Vec<String>>,
    },
}

/// Object category used when applying keepout restrictions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeepoutClass {
    Pad,
    Track,
    Via,
    Pour,
    Component,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeepoutRestrictions {
    #[serde(default = "enabled")]
    pub tracks: bool,
    #[serde(default = "enabled")]
    pub vias: bool,
    #[serde(default = "enabled")]
    pub pads: bool,
    #[serde(default = "enabled")]
    pub pours: bool,
    #[serde(default = "enabled")]
    pub components: bool,
}

fn enabled() -> bool {
    true
}

impl Default for KeepoutRestrictions {
    fn default() -> Self {
        Self {
            tracks: true,
            vias: true,
            pads: true,
            pours: true,
            components: true,
        }
    }
}

impl KeepoutRestrictions {
    pub fn restricts(&self, class: KeepoutClass) -> bool {
        match class {
            KeepoutClass::Pad => self.pads,
            KeepoutClass::Track => self.tracks,
            KeepoutClass::Via => self.vias,
            KeepoutClass::Pour => self.pours,
            KeepoutClass::Component => self.components,
        }
    }

    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

impl Serialize for Keepout {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(None)?;
        match self {
            Self::Rectangle(rect) | Self::RestrictedRectangle { rect, .. } => {
                map.serialize_entry("min", &rect.min)?;
                map.serialize_entry("max", &rect.max)?;
            }
            Self::Polygon(polygon) | Self::RestrictedPolygon { polygon, .. } => {
                map.serialize_entry("polygon", polygon.points())?;
            }
        }
        if let Some(restrictions) = self.restrictions_override() {
            map.serialize_entry("restrictions", restrictions)?;
        }
        if let Some(layers) = self.layer_names() {
            map.serialize_entry("layers", layers)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Keepout {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            #[serde(default)]
            min: KeepoutField<Point>,
            #[serde(default)]
            max: KeepoutField<Point>,
            #[serde(default)]
            polygon: KeepoutField<Vec<Point>>,
            #[serde(default)]
            restrictions: KeepoutRestrictions,
            #[serde(default)]
            layers: KeepoutField<Vec<String>>,
        }
        let raw = Raw::deserialize(deserializer)?;
        let layers = canonical_keepout_layers(raw.layers.0);
        if layers.as_ref().is_some_and(Vec::is_empty) {
            return Err(serde::de::Error::custom("keepout layers must be nonempty"));
        }
        let is_default = raw.restrictions.is_default() && layers.is_none();
        match (raw.min.0, raw.max.0, raw.polygon.0) {
            (Some(min), Some(max), None) => {
                let rect = Rect { min, max };
                if is_default {
                    Ok(Self::Rectangle(rect))
                } else {
                    Ok(Self::RestrictedRectangle {
                        rect,
                        restrictions: raw.restrictions,
                        layers,
                    })
                }
            }
            (None, None, Some(points)) => {
                let polygon = Polygon::new(points).map_err(serde::de::Error::custom)?;
                if is_default {
                    Ok(Self::Polygon(polygon))
                } else {
                    Ok(Self::RestrictedPolygon {
                        polygon,
                        restrictions: raw.restrictions,
                        layers,
                    })
                }
            }
            _ => Err(serde::de::Error::custom(
                "keepout requires either min and max or a polygon outline",
            )),
        }
    }
}

#[derive(Default)]
struct KeepoutField<T>(Option<T>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for KeepoutField<T> {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        T::deserialize(deserializer).map(|value| Self(Some(value)))
    }
}

fn canonical_keepout_layers(mut layers: Option<Vec<String>>) -> Option<Vec<String>> {
    if let Some(layers) = &mut layers {
        layers.sort_unstable();
        layers.dedup();
    }
    layers
}

fn deserialize_keepout_layer_names<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<Vec<String>>, D::Error> {
    KeepoutField::deserialize(deserializer).map(|field| canonical_keepout_layers(field.0))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Polygon {
    polygon: Vec<Point>,
}

impl<'de> Deserialize<'de> for Polygon {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            polygon: Vec<Point>,
        }
        let raw = Raw::deserialize(deserializer)?;
        Self::new(raw.polygon).map_err(serde::de::Error::custom)
    }
}

impl Polygon {
    pub fn new(mut points: Vec<Point>) -> Result<Self> {
        if points
            .iter()
            .flatten()
            .any(|&value| !(-LIMIT..=LIMIT).contains(&value))
        {
            return Err("keepout polygon coordinate outside native range".into());
        }
        if points.first() != points.last()
            && let Some(&first) = points.first()
        {
            points.push(first);
        }
        Ok(Self {
            polygon: crate::profile::validate(points)?,
        })
    }

    pub(crate) fn from_mm(points: Vec<[f64; 2]>) -> Result<Self> {
        Self::new(points.into_iter().map(point).collect::<Result<_>>()?)
    }

    pub fn points(&self) -> &[Point] {
        &self.polygon
    }
}

impl Keepout {
    pub fn restrictions(&self) -> &KeepoutRestrictions {
        match self {
            Self::Rectangle(_) | Self::Polygon(_) => {
                static DEFAULTS: KeepoutRestrictions = KeepoutRestrictions {
                    tracks: true,
                    vias: true,
                    pads: true,
                    pours: true,
                    components: true,
                };
                &DEFAULTS
            }
            Self::RestrictedRectangle { restrictions, .. }
            | Self::RestrictedPolygon { restrictions, .. } => restrictions,
        }
    }

    fn restrictions_override(&self) -> Option<&KeepoutRestrictions> {
        match self {
            Self::Rectangle(_) | Self::Polygon(_) => None,
            Self::RestrictedRectangle { restrictions, .. }
            | Self::RestrictedPolygon { restrictions, .. } => Some(restrictions),
        }
    }

    pub fn layer_names(&self) -> Option<&[String]> {
        match self {
            Self::Rectangle(_) | Self::Polygon(_) => None,
            Self::RestrictedRectangle { layers, .. } | Self::RestrictedPolygon { layers, .. } => {
                layers.as_deref()
            }
        }
    }

    pub fn includes_layer(&self, name: &str) -> bool {
        self.layer_names()
            .is_none_or(|names| names.iter().any(|layer| layer == name))
    }

    pub(crate) fn validate_layers(
        layers: &[String],
        inner: &[String],
        restrictions: &KeepoutRestrictions,
    ) -> Result<()> {
        if layers.is_empty() {
            return Err("keepout layers must be nonempty".into());
        }
        for layer in layers {
            if !matches!(layer.as_str(), "top" | "bottom") && !inner.contains(layer) {
                return Err(format!("unknown keepout copper layer {layer}").into());
            }
        }
        if restrictions.restricts(KeepoutClass::Component)
            && !layers
                .iter()
                .any(|layer| matches!(layer.as_str(), "top" | "bottom"))
        {
            return Err("component keepout layers must include top or bottom".into());
        }
        Ok(())
    }

    pub fn is_rectangle(&self) -> bool {
        matches!(self, Self::Rectangle(_) | Self::RestrictedRectangle { .. })
    }

    pub fn rectangle(&self) -> Option<Rect> {
        match self {
            Self::Rectangle(rect) | Self::RestrictedRectangle { rect, .. } => Some(*rect),
            Self::Polygon(_) | Self::RestrictedPolygon { .. } => None,
        }
    }

    pub fn bounds(&self) -> Rect {
        match self {
            Self::Rectangle(rect) | Self::RestrictedRectangle { rect, .. } => *rect,
            Self::Polygon(polygon) | Self::RestrictedPolygon { polygon, .. } => {
                polygon.points().iter().fold(
                    Rect {
                        min: polygon.points()[0],
                        max: polygon.points()[0],
                    },
                    |mut rect, point| {
                        for (axis, &value) in point.iter().enumerate() {
                            rect.min[axis] = rect.min[axis].min(value);
                            rect.max[axis] = rect.max[axis].max(value);
                        }
                        rect
                    },
                )
            }
        }
    }

    pub fn contains(&self, point: Point) -> bool {
        match self {
            Self::Rectangle(rect) | Self::RestrictedRectangle { rect, .. } => {
                (0..2).all(|axis| (rect.min[axis]..=rect.max[axis]).contains(&point[axis]))
            }
            Self::Polygon(polygon) | Self::RestrictedPolygon { polygon, .. } => {
                crate::profile::contains(polygon.points(), point)
            }
        }
    }

    pub fn contours(&self) -> Vec<Vec<Point>> {
        match self {
            Self::Rectangle(rect) | Self::RestrictedRectangle { rect, .. } => vec![vec![
                rect.min,
                [rect.max[0], rect.min[1]],
                rect.max,
                [rect.min[0], rect.max[1]],
            ]],
            Self::Polygon(polygon) | Self::RestrictedPolygon { polygon, .. } => {
                vec![polygon.points().to_vec()]
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Pad {
    pub a: Point,
    pub b: Point,
    pub diameter: i32,
    pub drill: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drill_offset: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<crate::pad_geometry::Slot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<crate::land::Land>,
    pub side: Side,
    #[serde(default, skip_serializing_if = "crate::apertures::Settings::is_empty")]
    pub aperture_defaults: crate::apertures::Settings,
    #[serde(default, skip_serializing_if = "crate::apertures::Settings::is_empty")]
    pub aperture_overrides: crate::apertures::Settings,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "crate::pad_geometry::deserialize_named_overrides"
    )]
    pub(crate) layer_overrides: BTreeMap<String, crate::pad_geometry::LayerLandOverride>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct PadSpec {
    pub a: Point,
    pub b: Point,
    pub diameter: i32,
    pub drill: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drill_offset: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<crate::pad_geometry::Slot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<crate::land::Land>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opposite: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "crate::pad_geometry::deserialize_named_overrides"
    )]
    pub layer_overrides: BTreeMap<String, crate::pad_geometry::LayerLandOverride>,
    #[serde(default, skip_serializing_if = "crate::apertures::Settings::is_empty")]
    pub apertures: crate::apertures::Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Assembly {
    Smd,
    ThroughHole,
    BareLand,
    WireTermination,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Body {
    pub profile: Rect,
    pub height: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct FootprintGeometry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kicad_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kicad_reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kicad_value: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hole_numbers: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub mechanical_pads: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pad_numbers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub logical_pin_contacts: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub internal_short_groups: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub contact_testability: BTreeMap<String, ContactTestability>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<MechanicalHole>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub silk: Vec<SilkLine>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub silk_text: Vec<crate::silk::FootprintText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Body>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub courtyard: Option<Rect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub courtyard_review_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_one_marker: Option<Point>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub review_dimensions: BTreeMap<String, FootprintDimension>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mechanical_datum: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insertion_vector: Option<Point>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub certificate_evidence: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub courtyards: BTreeMap<Side, Vec<Vec<Point>>>,
}

impl FootprintGeometry {
    fn is_empty(&self) -> bool {
        self.kicad_name.is_none()
            && self.kicad_reference.is_none()
            && self.kicad_value.is_none()
            && self.hole_numbers.is_empty()
            && self.mechanical_pads.is_empty()
            && self.pad_numbers.is_empty()
            && self.logical_pin_contacts.is_empty()
            && self.internal_short_groups.is_empty()
            && self.contact_testability.is_empty()
            && self.holes.is_empty()
            && self.silk.is_empty()
            && self.silk_text.is_empty()
            && self.body.is_none()
            && self.courtyard.is_none()
            && self.courtyard_review_note.is_none()
            && self.pin_one_marker.is_none()
            && self.review_dimensions.is_empty()
            && self.mechanical_datum.is_none()
            && self.insertion_vector.is_none()
            && self.certificate_evidence.is_empty()
            && self.courtyards.is_empty()
    }
}

/// Manufacturing test access guidance for one physical footprint contact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContactTestability {
    Probeable,
    Inaccessible,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct FootprintDimension {
    pub from: Point,
    pub to: Point,
    pub label: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FootprintDimensionInput {
    from: [f64; 2],
    to: [f64; 2],
    label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Footprint {
    pub id: String,
    pub revision: u32,
    pub description: String,
    pub source: String,
    pub pads: BTreeMap<String, PadSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assembly: Option<Assembly>,
    #[serde(default, skip_serializing_if = "FootprintGeometry::is_empty")]
    pub geometry: FootprintGeometry,
    #[serde(default, skip_serializing_if = "AssemblyMetadata::is_empty")]
    pub metadata: AssemblyMetadata,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
pub struct AssemblyMetadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer_part_number: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supplier_sku: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_height_um: Option<i32>,
}

impl AssemblyMetadata {
    fn is_empty(&self) -> bool {
        self.manufacturer.is_none()
            && self.manufacturer_part_number.is_none()
            && self.supplier_sku.is_none()
            && self.package_height_um.is_none()
    }

    pub(crate) fn overlay(&self, base: &Self) -> Self {
        Self {
            manufacturer: self
                .manufacturer
                .clone()
                .or_else(|| base.manufacturer.clone()),
            manufacturer_part_number: self
                .manufacturer_part_number
                .clone()
                .or_else(|| base.manufacturer_part_number.clone()),
            supplier_sku: self
                .supplier_sku
                .clone()
                .or_else(|| base.supplier_sku.clone()),
            package_height_um: self.package_height_um.or(base.package_height_um),
        }
    }

    pub(crate) fn has(&self, field: AssemblyMetadataField) -> bool {
        match field {
            AssemblyMetadataField::Manufacturer => self.manufacturer.is_some(),
            AssemblyMetadataField::ManufacturerPartNumber => {
                self.manufacturer_part_number.is_some()
            }
            AssemblyMetadataField::SupplierSku => self.supplier_sku.is_some(),
            AssemblyMetadataField::PackageHeight => self.package_height_um.is_some(),
        }
    }

    pub(crate) fn clear(&mut self, field: AssemblyMetadataField) {
        match field {
            AssemblyMetadataField::Manufacturer => self.manufacturer = None,
            AssemblyMetadataField::ManufacturerPartNumber => self.manufacturer_part_number = None,
            AssemblyMetadataField::SupplierSku => self.supplier_sku = None,
            AssemblyMetadataField::PackageHeight => self.package_height_um = None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AssemblyMetadataField {
    Manufacturer,
    ManufacturerPartNumber,
    SupplierSku,
    PackageHeight,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AssemblyMetadataInput {
    manufacturer: Option<String>,
    manufacturer_part_number: Option<String>,
    supplier_sku: Option<String>,
    package_height_mm: Option<f64>,
}

impl AssemblyMetadataInput {
    pub(crate) fn native(self) -> Result<AssemblyMetadata> {
        let text = |value: Option<String>| -> Result<Option<String>> {
            value
                .map(|value| {
                    let value = value.trim();
                    if value.is_empty() || value.chars().any(char::is_control) {
                        return Err("assembly metadata text must be nonempty and contain no control characters".into());
                    }
                    if value.len() > 256 {
                        return Err("assembly metadata text exceeds 256 bytes".into());
                    }
                    Ok(value.to_owned())
                })
                .transpose()
        };
        let package_height_um = self.package_height_mm.map(size).transpose()?;
        if package_height_um.is_some_and(|height| height <= 0) {
            return Err("package height must be positive".into());
        }
        Ok(AssemblyMetadata {
            manufacturer: text(self.manufacturer)?,
            manufacturer_part_number: text(self.manufacturer_part_number)?,
            supplier_sku: text(self.supplier_sku)?,
            package_height_um,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct ComponentLocalGeometry {
    pub pads: BTreeMap<String, Pad>,
    pub holes: BTreeMap<String, MechanicalHole>,
    pub silk: BTreeMap<String, SilkLine>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub silk_text: BTreeMap<String, crate::silk::Text>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Component {
    pub part: String,
    pub library_revision: u32,
    pub source: String,
    pub at: Point,
    pub rotation: i16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation_mdeg: Option<i32>,
    pub side: Side,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_geometry: Option<ComponentLocalGeometry>,
    pub pads: BTreeMap<String, Pad>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub mechanical_pads: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "AssemblyMetadata::is_empty")]
    pub metadata: AssemblyMetadata,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub metadata_cleared: BTreeSet<AssemblyMetadataField>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub substitution_decision: Option<SubstitutionDecision>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SubstitutionDecision {
    pub original: crate::library::Key,
    pub selected: crate::library::Key,
    pub reason: String,
    pub sources: Vec<crate::library::Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct PartRef {
    pub part: String,
    pub library_revision: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum TrackLayer {
    Outer { side: Side },
    Inner { layer: String },
}

impl TrackLayer {
    pub(crate) fn conductor_name(&self) -> &str {
        match self {
            Self::Outer { side: Side::Top } => "top",
            Self::Outer { side: Side::Bottom } => "bottom",
            Self::Inner { layer } => layer,
        }
    }

    pub fn face(&self) -> Option<Side> {
        match self {
            Self::Outer { side } => Some(*side),
            Self::Inner { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Track {
    pub a: Point,
    pub b: Point,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arc: Option<TrackArc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taper_end_width_um: Option<i32>,
    #[serde(flatten)]
    pub layer: TrackLayer,
    pub width: i32,
    pub net: String,
}

impl Track {
    pub(crate) fn centerline_length_um(&self) -> f64 {
        self.arc.as_ref().map_or_else(
            || f64::from(self.a[0] - self.b[0]).hypot(f64::from(self.a[1] - self.b[1])),
            |arc| {
                crate::profile::circular_arc(self.a, arc.mid, self.b)
                    .map_or(0.0, |circle| circle.radius * circle.sweep.abs())
            },
        )
    }

    pub(crate) fn minimum_width(&self) -> i32 {
        self.taper_end_width_um
            .map_or(self.width, |end| self.width.min(end))
    }

    pub(crate) fn taper_land(&self) -> Result<Option<crate::land::Land>> {
        let Some(end) = self.taper_end_width_um else {
            return Ok(None);
        };
        let [dx, dy] = std::array::from_fn(|axis| f64::from(self.b[axis] - self.a[axis]));
        let length = dx.hypot(dy);
        if self.arc.is_some()
            || length == 0.0
            || !(1..=LIMIT).contains(&self.width)
            || !(1..=LIMIT).contains(&end)
        {
            return Err(
                "a taper requires a straight track and positive widths in the native range".into(),
            );
        }
        let normal = [-dy / length, dx / length];
        let corner = |center: Point, width: i32, side: f64| {
            std::array::from_fn(|axis| {
                (f64::from(center[axis]) + side * normal[axis] * f64::from(width) / 2.0).round()
                    as i32
            })
        };
        let polygon = Polygon::new(vec![
            corner(self.a, self.width, -1.0),
            corner(self.b, end, -1.0),
            corner(self.b, end, 1.0),
            corner(self.a, self.width, 1.0),
        ])?;
        let points: Vec<Point> = polygon
            .points()
            .iter()
            .map(|point| [point[0] - self.a[0], point[1] - self.a[1]])
            .collect();
        let dimensions = std::array::from_fn(|axis| {
            let (min, max) = points
                .iter()
                .fold((i32::MAX, i32::MIN), |(min, max), point| {
                    (min.min(point[axis]), max.max(point[axis]))
                });
            max - min
        });
        Ok(Some(crate::land::Land {
            size: dimensions,
            corner_radius: 0,
            rotation_mdeg: 0,
            trapezoid_delta: None,
            polygon: Some(points),
        }))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TrackArc {
    pub mid: Point,
}

struct TrackInput {
    from: [f64; 2],
    to: [f64; 2],
    width: f64,
    arc_mid: Option<[f64; 2]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ViaSpan {
    pub from: String,
    pub to: String,
}

impl ViaSpan {
    pub(crate) fn indices(&self, inner: &[String]) -> Result<(usize, usize)> {
        let index = |name: &str| match name {
            "top" => Some(0),
            "bottom" => Some(inner.len() + 1),
            _ => inner.iter().position(|item| item == name).map(|i| i + 1),
        };
        let from =
            index(&self.from).ok_or_else(|| format!("unknown via span layer {}", self.from))?;
        let to = index(&self.to).ok_or_else(|| format!("unknown via span layer {}", self.to))?;
        if from >= to {
            return Err("via span must run from an earlier to a later copper layer".into());
        }
        Ok((from, to))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Via {
    pub at: Point,
    pub diameter: i32,
    pub drill: i32,
    pub net: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<ViaSpan>,
    #[serde(
        default,
        skip_serializing_if = "crate::apertures::ViaTentingOverride::is_empty"
    )]
    pub tenting: crate::apertures::ViaTentingOverride,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct SilkLine {
    pub a: Point,
    pub b: Point,
    pub width: i32,
    pub side: Side,
}

impl Via {
    pub(crate) fn reaches(&self, side: Side) -> bool {
        self.span.as_ref().is_none_or(|span| match side {
            Side::Top => span.from == "top",
            Side::Bottom => span.to == "bottom",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct MechanicalHole {
    pub at: Point,
    pub diameter: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drill_offset: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<crate::pad_geometry::Slot>,
}

impl MechanicalHole {
    pub(crate) fn center(&self) -> Point {
        self.drill_offset.map_or(self.at, |offset| {
            [self.at[0] + offset[0], self.at[1] + offset[1]]
        })
    }

    pub(crate) fn validate_slot(&self) -> Result<()> {
        if let Some(offset) = self.drill_offset {
            if self.slot.is_some() {
                return Err("offset drill center is not supported for mechanical slots".into());
            }
            if offset
                .into_iter()
                .any(|value| !(-LIMIT..=LIMIT).contains(&value))
                || offset.into_iter().zip(self.at).any(|(delta, anchor)| {
                    anchor
                        .checked_add(delta)
                        .is_none_or(|value| !(-LIMIT..=LIMIT).contains(&value))
                })
            {
                return Err("offset drill center outside native coordinate range".into());
            }
        }
        if let Some(slot) = self.slot {
            slot.validate()?;
            if slot.center != self.at || slot.width != self.diameter {
                return Err("mechanical slot center and width must match its hole metadata".into());
            }
        }
        Ok(())
    }
}

/// An engineering change request key scoped to a project-local board.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
pub struct ChangeRequestIdentity {
    pub board_id: String,
    pub request_key: String,
}

/// A stable reference to an object in the affected board.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "id")]
pub enum ChangeRequestObject {
    Net(String),
    Component(String),
    Track(String),
    Via(String),
}

/// The objects named by a change request in this board snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct ChangeRequestAffectedObjects {
    pub owner: ChangeRequestIdentity,
    pub objects: BTreeSet<ChangeRequestObject>,
}

/// One explanation in the request's rationale history.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeRationaleEntry {
    pub author: String,
    pub reason: String,
}

/// Rationale entries in chronological order. The final entry is current.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeRequestRationale {
    pub owner: ChangeRequestIdentity,
    pub entries: Vec<ChangeRationaleEntry>,
}

/// A timezone-independent Gregorian date for an engineering review.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct ReviewDate(String);

impl TryFrom<String> for ReviewDate {
    type Error = &'static str;

    fn try_from(value: String) -> std::result::Result<Self, Self::Error> {
        const ERROR: &str = "review date must be a valid YYYY-MM-DD date";
        let (year, rest) = value.split_once('-').ok_or(ERROR)?;
        let (month, day) = rest.split_once('-').ok_or(ERROR)?;
        if year.len() != 4
            || month.len() != 2
            || day.len() != 2
            || ![year, month, day]
                .iter()
                .all(|field| field.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(ERROR);
        }
        let year: u16 = year.parse().map_err(|_| ERROR)?;
        let month: u8 = month.parse().map_err(|_| ERROR)?;
        let day: u8 = day.parse().map_err(|_| ERROR)?;
        let last_day = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if year.is_multiple_of(4)
                && (!year.is_multiple_of(100) || year.is_multiple_of(400)) =>
            {
                29
            }
            2 => 28,
            _ => return Err(ERROR),
        };
        if year == 0 || !(1..=last_day).contains(&day) {
            return Err(ERROR);
        }
        Ok(Self(value))
    }
}

impl From<ReviewDate> for String {
    fn from(date: ReviewDate) -> Self {
        date.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeRequestReviewDeadline {
    pub owner: ChangeRequestIdentity,
    pub due_on: ReviewDate,
}

/// Prerequisite requests that must be reviewed before their owner.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeRequestDependencies {
    pub owner: ChangeRequestIdentity,
    pub prerequisites: BTreeSet<ChangeRequestIdentity>,
}

/// A project-local assembly baseline with its originally captured BOM.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FrozenAssemblySnapshot {
    pub baseline_id: String,
    pub source_revision: u64,
    pub source_snapshot_sha256: String,
    pub bom_csv: String,
}

/// Recorded source of a named design branch within its project history.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BranchOrigin {
    pub branch_id: String,
    pub origin_revision: u64,
    pub origin_snapshot_sha256: String,
}

/// A human-selected label pointing to a project-local frozen baseline.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BaselineLabel {
    pub label: String,
    pub baseline_id: String,
}

/// An artifact deliberately excluded from a frozen baseline.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BaselineExclusion {
    pub baseline_id: String,
    pub artifact_id: String,
    pub reason: String,
}

/// A retirement request and the active change requests that depend on the baseline.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BaselineRetirement {
    pub baseline_id: String,
    pub reason: String,
    pub active_requests: BTreeSet<ChangeRequestIdentity>,
}

/// Declared correspondence of one symbol across three project revisions.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SymbolRenameMatch {
    pub match_id: String,
    pub ancestor_revision: u64,
    pub left_revision: u64,
    pub right_revision: u64,
    pub ancestor_reference: String,
    pub left_reference: String,
    pub right_reference: String,
}

/// Scoped schematic pins to compare across one ancestor and two branches.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PinReconnectMatch {
    pub match_id: String,
    pub ancestor_revision: u64,
    pub left_revision: u64,
    pub right_revision: u64,
    pub ancestor_pin: String,
    pub left_pin: String,
    pub right_pin: String,
}

/// One schematic sheet to compare across an ancestor and two branch snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SheetDeletionMatch {
    pub match_id: String,
    pub sheet_id: String,
    pub ancestor_revision: u64,
    pub left_revision: u64,
    pub right_revision: u64,
}

/// Property values supplied from the three snapshots of a reconciliation.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ParallelPropertyMatch {
    pub match_id: String,
    pub symbol_reference: String,
    pub ancestor: BTreeMap<String, String>,
    pub left: BTreeMap<String, String>,
    pub right: BTreeMap<String, String>,
}

/// A reviewed symbol-rename decision bound to the ancestor it was made against.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SymbolResolutionReplay {
    pub decision_id: String,
    pub match_id: String,
    pub ancestor_revision: u64,
    pub ancestor_snapshot_sha256: String,
    pub selected_reference: String,
    pub reviewer: String,
}

/// Footprints selected for pose reconciliation across an ancestor and two branches.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FootprintMoveMatch {
    pub match_id: String,
    pub ancestor_revision: u64,
    pub left_revision: u64,
    pub right_revision: u64,
    pub references: BTreeSet<String>,
}

/// A source trace segment and its explicit branch replacements.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TraceReplacementMatch {
    pub match_id: String,
    pub ancestor_revision: u64,
    pub left_revision: u64,
    pub right_revision: u64,
    pub ancestor_segment: String,
    pub left_segment: Option<String>,
    pub right_segment: Option<String>,
}

/// A via selected for deletion and contact comparison across three revisions.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ViaDeletionMatch {
    pub match_id: String,
    pub via_id: String,
    pub ancestor_revision: u64,
    pub left_revision: u64,
    pub right_revision: u64,
}

/// Indices of one logical corner on the outer contour in three snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OutlineCornerMatch {
    pub ancestor_index: usize,
    pub left_index: usize,
    pub right_index: usize,
}

/// Explicit outer contour corner correspondences for a reconciliation.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OutlineBoundaryMatch {
    pub match_id: String,
    pub ancestor_revision: u64,
    pub left_revision: u64,
    pub right_revision: u64,
    pub corners: BTreeMap<String, OutlineCornerMatch>,
}

/// One footprint selected for reconciliation of a placement lock and branch rotations.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutLockMatch {
    pub match_id: String,
    pub reference: String,
    pub ancestor_revision: u64,
    pub left_revision: u64,
    pub right_revision: u64,
}

/// Disciplines assigned to a reviewer in one engineering approval package.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewerAssignment {
    pub package_id: String,
    pub reviewer_id: String,
    pub disciplines: BTreeSet<String>,
}

/// A recorded approval from one reviewer for one discipline.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DisciplineApproval {
    pub discipline: String,
    pub reviewer_id: String,
}

/// The required and recorded approvals in one engineering package.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalQuorum {
    pub package_id: String,
    pub required: BTreeMap<String, u16>,
    pub approvals: BTreeSet<DisciplineApproval>,
}

/// A package approval valid for the recorded base assembly BOM.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConditionalApproval {
    pub package_id: String,
    pub reviewer_id: String,
    pub discipline: String,
    pub approved_bom_sha256: String,
}

/// A rejection vote with its order within one reviewer's discipline history.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RejectionVote {
    pub package_id: String,
    pub event_id: String,
    pub reviewer_id: String,
    pub discipline: String,
    pub vote_number: u64,
    pub reason: String,
}

/// Source provenance for a design copy that starts a fresh approval.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalTransfer {
    pub transfer_id: String,
    pub package_id: String,
    pub source_revision: u64,
    pub source_snapshot_sha256: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Board {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub change_request_identities: Vec<ChangeRequestIdentity>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub change_request_affected_objects: Vec<ChangeRequestAffectedObjects>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub change_request_rationales: Vec<ChangeRequestRationale>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub change_request_review_deadlines: Vec<ChangeRequestReviewDeadline>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub change_request_dependencies: Vec<ChangeRequestDependencies>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frozen_assembly_snapshots: Vec<FrozenAssemblySnapshot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub branch_origins: Vec<BranchOrigin>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub baseline_labels: Vec<BaselineLabel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub baseline_exclusions: Vec<BaselineExclusion>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub baseline_retirements: Vec<BaselineRetirement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symbol_rename_matches: Vec<SymbolRenameMatch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pin_reconnect_matches: Vec<PinReconnectMatch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sheet_deletion_matches: Vec<SheetDeletionMatch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parallel_property_matches: Vec<ParallelPropertyMatch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symbol_resolution_replays: Vec<SymbolResolutionReplay>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub footprint_move_matches: Vec<FootprintMoveMatch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trace_replacement_matches: Vec<TraceReplacementMatch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub via_deletion_matches: Vec<ViaDeletionMatch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outline_boundary_matches: Vec<OutlineBoundaryMatch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layout_lock_matches: Vec<LayoutLockMatch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviewer_assignments: Vec<ReviewerAssignment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approval_quorums: Vec<ApprovalQuorum>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditional_approvals: Vec<ConditionalApproval>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rejection_votes: Vec<RejectionVote>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approval_transfers: Vec<ApprovalTransfer>,
    #[serde(default, skip_serializing_if = "crate::pinplan::PinPlan::is_empty")]
    pub pin_plan: crate::pinplan::PinPlan,
    #[serde(
        default,
        skip_serializing_if = "crate::firmware::FirmwareInterface::is_empty"
    )]
    pub firmware_interface: crate::firmware::FirmwareInterface,
    #[serde(
        default,
        skip_serializing_if = "crate::power_sequence::PowerSequencing::is_empty"
    )]
    pub power_sequencing: crate::power_sequence::PowerSequencing,
    #[serde(
        default,
        skip_serializing_if = "crate::power_budget::PowerBudgets::is_empty"
    )]
    pub power_budgets: crate::power_budget::PowerBudgets,
    #[serde(
        default,
        skip_serializing_if = "crate::battery::BatteryEstimates::is_empty"
    )]
    pub battery_estimates: crate::battery::BatteryEstimates,
    #[serde(default, skip_serializing_if = "crate::dc::DcNetworks::is_empty")]
    pub dc_networks: crate::dc::DcNetworks,
    #[serde(
        default,
        skip_serializing_if = "crate::thermal::ThermalEstimates::is_empty"
    )]
    pub thermal_estimates: crate::thermal::ThermalEstimates,
    #[serde(
        default,
        skip_serializing_if = "crate::spice_model::SpiceModels::is_empty"
    )]
    pub spice_models: crate::spice_model::SpiceModels,
    #[serde(default, skip_serializing_if = "crate::spice::SpiceNetlists::is_empty")]
    pub spice_netlists: crate::spice::SpiceNetlists,
    #[serde(
        default,
        skip_serializing_if = "crate::experiment::Experiments::is_empty"
    )]
    pub experiments: crate::experiment::Experiments,
    #[serde(default, skip_serializing_if = "crate::waveform::Waveforms::is_empty")]
    pub waveforms: crate::waveform::Waveforms,
    #[serde(
        default,
        skip_serializing_if = "crate::tolerance::ToleranceStudies::is_empty"
    )]
    pub tolerance_studies: crate::tolerance::ToleranceStudies,
    #[serde(
        default,
        skip_serializing_if = "crate::clock::ClockDistribution::is_empty"
    )]
    pub clock_distribution: crate::clock::ClockDistribution,
    #[serde(
        default,
        skip_serializing_if = "crate::channel::ChannelBudgets::is_empty"
    )]
    pub channel_budgets: crate::channel::ChannelBudgets,
    #[serde(
        default,
        skip_serializing_if = "crate::flex::FlexConstruction::is_empty"
    )]
    pub flex_construction: crate::flex::FlexConstruction,
    #[serde(default, skip_serializing_if = "crate::fold::FoldInspection::is_empty")]
    pub fold_inspection: crate::fold::FoldInspection,
    #[serde(default, skip_serializing_if = "crate::hdi::HdiConstruction::is_empty")]
    pub hdi_construction: crate::hdi::HdiConstruction,
    #[serde(
        default,
        skip_serializing_if = "crate::coupon::FabricationCoupons::is_empty"
    )]
    pub fabrication_coupons: crate::coupon::FabricationCoupons,
    #[serde(default, skip_serializing_if = "crate::serial::BoardSerials::is_empty")]
    pub board_serials: crate::serial::BoardSerials,
    #[serde(default, skip_serializing_if = "crate::probe::ProbePlanning::is_empty")]
    pub probe_planning: crate::probe::ProbePlanning,
    #[serde(
        default,
        skip_serializing_if = "crate::test_fixture::TestFixture::is_empty"
    )]
    pub test_fixture: crate::test_fixture::TestFixture,
    #[serde(
        default,
        skip_serializing_if = "crate::flying_probe::FlyingProbe::is_empty"
    )]
    pub flying_probe: crate::flying_probe::FlyingProbe,
    #[serde(
        default,
        skip_serializing_if = "crate::boundary_scan::BoundaryScan::is_empty"
    )]
    pub boundary_scan: crate::boundary_scan::BoundaryScan,
    #[serde(
        default,
        skip_serializing_if = "crate::functional::FunctionalFixture::is_empty"
    )]
    pub functional_fixture: crate::functional::FunctionalFixture,
    #[serde(
        default,
        skip_serializing_if = "crate::test_results::TestResults::is_empty"
    )]
    pub test_results: crate::test_results::TestResults,
    #[serde(default, skip_serializing_if = "crate::line::LineFixture::is_empty")]
    pub line_fixture: crate::line::LineFixture,
    #[serde(
        default,
        skip_serializing_if = "crate::printing::PrintingFixture::is_empty"
    )]
    pub printing_fixture: crate::printing::PrintingFixture,
    #[serde(
        default,
        skip_serializing_if = "crate::reflow::ReflowFixture::is_empty"
    )]
    pub reflow_fixture: crate::reflow::ReflowFixture,
    #[serde(default, skip_serializing_if = "crate::aoi::AoiFixture::is_empty")]
    pub aoi_fixture: crate::aoi::AoiFixture,
    #[serde(default, skip_serializing_if = "crate::xray::XrayFixture::is_empty")]
    pub xray_fixture: crate::xray::XrayFixture,
    #[serde(default, skip_serializing_if = "crate::lots::LotsFixture::is_empty")]
    pub lots_fixture: crate::lots::LotsFixture,
    #[serde(
        default,
        skip_serializing_if = "crate::inventory::InventoryFixture::is_empty"
    )]
    pub inventory_fixture: crate::inventory::InventoryFixture,
    #[serde(
        default,
        skip_serializing_if = "crate::sourcing::SourcingFixture::is_empty"
    )]
    pub sourcing_fixture: crate::sourcing::SourcingFixture,
    #[serde(
        default,
        skip_serializing_if = "crate::repair::RepairFixture::is_empty"
    )]
    pub repair_fixture: crate::repair::RepairFixture,
    #[serde(
        default,
        skip_serializing_if = "crate::service::ServiceFixture::is_empty"
    )]
    pub service_fixture: crate::service::ServiceFixture,
    #[serde(
        default,
        skip_serializing_if = "crate::failure::FailureFixture::is_empty"
    )]
    pub failure_fixture: crate::failure::FailureFixture,
    #[serde(
        default,
        skip_serializing_if = "crate::reliability::ReliabilityFixture::is_empty"
    )]
    pub reliability_fixture: crate::reliability::ReliabilityFixture,
    #[serde(
        default,
        skip_serializing_if = "crate::workspace::offline_review::OfflineReview::is_empty"
    )]
    pub offline_review: crate::workspace::offline_review::OfflineReview,
    #[serde(
        default,
        skip_serializing_if = "crate::viewer::accessible_review::ReviewDocuments::is_empty"
    )]
    pub review_documents: crate::viewer::accessible_review::ReviewDocuments,
    #[serde(
        default,
        skip_serializing_if = "crate::project_search::ProjectSearch::is_empty"
    )]
    pub project_search: crate::project_search::ProjectSearch,
    #[serde(
        default,
        skip_serializing_if = "crate::lifecycle::LifecycleRehearsals::is_empty"
    )]
    pub lifecycle: crate::lifecycle::LifecycleRehearsals,
    #[serde(
        default,
        skip_serializing_if = "crate::qualification::QualificationEvidence::is_empty"
    )]
    pub qualification: crate::qualification::QualificationEvidence,
    #[serde(
        default,
        skip_serializing_if = "crate::review_bundle::ReviewBundle::is_empty"
    )]
    pub review_bundle: crate::review_bundle::ReviewBundle,
    pub outline: Option<Rect>,
    #[serde(default, skip_serializing_if = "is_default_dfm_preset")]
    pub dfm_preset: crate::dfm::Preset,
    #[serde(default, skip_serializing_if = "crate::dfm::RuleOverrides::is_empty")]
    pub dfm_rules: crate::dfm::RuleOverrides,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dfm_dispositions: BTreeMap<String, crate::dfm::ReviewDisposition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thickness_um: Option<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inner_copper_layers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) physical_stackup: Option<crate::stackup::Stackup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<crate::profile::Profile>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) fabrication_instructions: BTreeMap<String, crate::fab::instructions::Instruction>,
    #[serde(default, skip_serializing_if = "crate::mechanical::Rules::is_empty")]
    pub(crate) mechanical: crate::mechanical::Rules,
    pub keepouts: BTreeMap<String, Keepout>,
    pub custom: BTreeMap<String, BTreeMap<u32, Footprint>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub library: BTreeMap<String, BTreeMap<u32, crate::library::Part>>,
    #[serde(
        default,
        skip_serializing_if = "crate::library::ImportedModels::is_empty"
    )]
    pub(crate) imported_models: crate::library::ImportedModels,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) stencil_grids: BTreeMap<String, crate::apertures::stencil_grid::Grid>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) paste_exclusions: BTreeMap<String, Vec<crate::apertures::stencil_grid::Exclusion>>,
    #[serde(
        default,
        skip_serializing_if = "crate::placement::constraints::Constraints::is_empty"
    )]
    pub(crate) placement_constraints: crate::placement::constraints::Constraints,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) measured_clearance_dispositions:
        BTreeMap<String, BTreeMap<String, crate::placement::layout_review::Disposition>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) placement_groups: BTreeMap<String, BTreeSet<String>>,
    pub components: BTreeMap<String, Component>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub locked_components: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) assembly_variant_values: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) assembly_variant_alternates: BTreeMap<String, BTreeMap<String, PartRef>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) assembly_datums: BTreeMap<String, Point>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) assembly_datum_x_axes_deg: BTreeMap<String, u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) assembly_datum: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) bottom_placement: Option<crate::fab::assembly::BottomPlacement>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub assembly_variants: BTreeMap<String, crate::fab::assembly::Variant>,
    pub nets: BTreeMap<String, BTreeSet<String>>,
    pub tracks: BTreeMap<String, Track>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub trace_profile_escapes: BTreeMap<String, crate::rules::TraceProfileEscape>,
    pub vias: BTreeMap<String, Via>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub locked_copper: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub automatic_copper: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub net_classes: BTreeMap<String, crate::rules::NetClass>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) rule_regions: BTreeMap<String, crate::rules::RuleRegion>,
    #[serde(
        default,
        skip_serializing_if = "crate::rules::waivers::Waivers::is_empty"
    )]
    pub(crate) drc_waivers: crate::rules::waivers::Waivers,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub net_clearance_overrides: BTreeMap<String, i32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub net_assignments: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub differential_pairs: BTreeMap<String, crate::pairs::DifferentialPair>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub net_via_tenting: BTreeMap<String, crate::apertures::ViaTenting>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub via_spans: BTreeMap<String, Vec<ViaSpan>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pour: Option<crate::pour::Pour>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pours: BTreeMap<String, crate::pour::Pour>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub silk: BTreeMap<String, SilkLine>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub silk_text: BTreeMap<String, crate::silk::Text>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub holes: BTreeMap<String, MechanicalHole>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unplaced: BTreeMap<String, PartRef>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub stale_routes: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "crate::schematic::Schematic::is_empty")]
    pub schematic: crate::schematic::Schematic,
}

fn is_default_dfm_preset(preset: &crate::dfm::Preset) -> bool {
    *preset == crate::dfm::Preset::Etchline
}

impl Board {
    pub fn thickness_um(&self) -> i32 {
        self.thickness_um.unwrap_or(BOARD_THICKNESS_UM_DEFAULT)
    }

    pub fn copper_layer_names(&self) -> impl Iterator<Item = &str> {
        std::iter::once("top")
            .chain(self.inner_copper_layers.iter().map(String::as_str))
            .chain(std::iter::once("bottom"))
    }

    pub(crate) fn validate_copper_layers(inner: &[String]) -> Result<()> {
        let mut names = BTreeSet::from(["top".to_owned(), "bottom".to_owned()]);
        for name in inner {
            id(name)?;
            if !names.insert(name.to_ascii_lowercase()) {
                return Err(format!("duplicate or reserved copper layer name {name}").into());
            }
        }
        Ok(())
    }

    pub(crate) fn check_via_spans(&self, inner: &[String]) -> Result<()> {
        for (id, via) in &self.vias {
            if let Some(span) = &via.span {
                span.indices(inner)
                    .map_err(|error| format!("via/{id}: {error}"))?;
            }
        }
        Ok(())
    }

    pub(crate) fn check_routing_via_spans(&self, inner: &[String]) -> Result<()> {
        for (net, spans) in &self.via_spans {
            self.require_net(net)?;
            Self::validate_routing_via_spans(spans, inner)?;
        }
        Ok(())
    }

    fn validate_routing_via_spans(spans: &[ViaSpan], inner: &[String]) -> Result<()> {
        let mut seen = BTreeSet::new();
        for span in spans {
            if !seen.insert(span.indices(inner)?) {
                return Err("duplicate routing via span".into());
            }
        }
        Ok(())
    }

    pub(crate) fn check_keepout_layers(&self, inner: &[String]) -> Result<()> {
        for (id, keepout) in &self.keepouts {
            if let Some(layers) = keepout.layer_names() {
                Keepout::validate_layers(layers, inner, keepout.restrictions())
                    .map_err(|error| format!("keepout/{id}: {error}"))?;
            }
        }
        Ok(())
    }

    pub(crate) fn check_track_layers(&self, inner: &[String]) -> Result<()> {
        for (track, geometry) in &self.tracks {
            if let TrackLayer::Inner { layer } = &geometry.layer
                && !inner.contains(layer)
            {
                return Err(format!("track/{track} references inner copper layer {layer}").into());
            }
            geometry
                .taper_land()
                .map_err(|error| format!("track/{track}: {error}"))?;
            if let Some(arc) = &geometry.arc {
                crate::profile::circular_arc(geometry.a, arc.mid, geometry.b)
                    .map_err(|error| format!("track/{track}: {error}"))?;
                crate::profile::tessellate_arc(geometry.a, arc.mid, geometry.b)
                    .map_err(|error| format!("track/{track}: {error}"))?;
            }
        }
        Ok(())
    }

    fn add_track(
        &mut self,
        id: String,
        net: String,
        layer: TrackLayer,
        input: TrackInput,
    ) -> Result<()> {
        self.require_net(&net)?;
        if let TrackLayer::Inner { layer } = &layer
            && !self.inner_copper_layers.contains(layer)
        {
            return Err(format!("unknown inner copper layer {layer}").into());
        }
        let copper_layer = match &layer {
            TrackLayer::Outer { side: Side::Top } => crate::geometry::CopperLayer::Top,
            TrackLayer::Outer { side: Side::Bottom } => crate::geometry::CopperLayer::Bottom,
            TrackLayer::Inner { layer } => crate::geometry::CopperLayer::Inner(
                self.inner_copper_layers
                    .iter()
                    .position(|name| name == layer)
                    .expect("validated inner layer"),
            ),
        };
        if let Some(profile) = self.net_rules(&net).trace_profile
            && !crate::rules::trace_profile_allows(
                profile,
                copper_layer,
                self.inner_copper_layers.len(),
            )
        {
            let selected = match copper_layer {
                crate::geometry::CopperLayer::Top => "top".to_owned(),
                crate::geometry::CopperLayer::Bottom => "bottom".to_owned(),
                crate::geometry::CopperLayer::Inner(index) => {
                    self.inner_copper_layers[index].clone()
                }
            };
            return Err(format!("trace_profile_layer_forbidden: class {} revision {} does not permit routing net {net} on layer {selected}", self.class_name(&net), profile.revision).into());
        }
        let key = format!("track/{id}");
        if self.locked_copper.contains(&key) {
            return Err(format!("unlock {key} before replacing it").into());
        }
        let (a, b) = (point(input.from)?, point(input.to)?);
        if a == b {
            return Err("track endpoints must differ".into());
        }
        let width = size(input.width)?;
        let arc = input
            .arc_mid
            .map(point)
            .transpose()?
            .map(|mid| {
                crate::profile::circular_arc(a, mid, b)?;
                crate::profile::tessellate_arc(a, mid, b)?;
                Ok::<_, Box<dyn std::error::Error>>(TrackArc { mid })
            })
            .transpose()?;
        unique(
            &mut self.tracks,
            id,
            Track {
                taper_end_width_um: None,
                a,
                b,
                arc,
                layer,
                width,
                net,
            },
        )?;
        self.automatic_copper.remove(&key);
        Ok(())
    }

    pub fn pad(&self, endpoint: &str) -> Result<&Pad> {
        let (component, pin) = endpoint.split_once('.').ok_or("use COMPONENT.PIN")?;
        self.components
            .get(component)
            .filter(|component| !component.mechanical_pads.contains(pin))
            .and_then(|component| component.pads.get(pin))
            .ok_or_else(|| format!("unknown pad {endpoint}").into())
    }

    pub fn require_net(&self, net: &str) -> Result<()> {
        if !self.nets.contains_key(net) {
            return Err(format!("unknown net {net}").into());
        }
        Ok(())
    }

    pub(crate) fn resolved_net_names(&self) -> BTreeMap<String, String> {
        self.schematic.resolved_net_names(&self.nets)
    }

    pub(crate) fn resolved_nets(&self) -> BTreeMap<String, BTreeSet<String>> {
        let names = self.resolved_net_names();
        let mut groups = BTreeMap::<String, BTreeSet<String>>::new();
        for (net, pads) in &self.nets {
            let root = names.get(net).unwrap_or(net);
            groups
                .entry(root.clone())
                .or_default()
                .extend(pads.iter().cloned());
        }
        groups
    }

    pub(crate) fn resolved_net_group(&self, net: &str) -> BTreeSet<String> {
        let names = self.resolved_net_names();
        let Some(root) = names.get(net) else {
            return BTreeSet::from([net.to_owned()]);
        };
        names
            .iter()
            .filter(|(_, candidate_root)| *candidate_root == root)
            .map(|(name, _)| name.clone())
            .collect()
    }

    pub(crate) fn resolved_net_endpoints(&self, net: &str) -> BTreeSet<String> {
        self.resolved_net_group(net)
            .iter()
            .filter_map(|name| self.nets.get(name))
            .flatten()
            .cloned()
            .collect()
    }

    pub(crate) fn same_electrical_net(&self, first: &str, second: &str) -> bool {
        if !self.schematic.has_bindings() {
            return first == second;
        }
        let names = self.resolved_net_names();
        names.get(first).map_or(first, String::as_str)
            == names.get(second).map_or(second, String::as_str)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PadInput {
    at: [f64; 2],
    end: Option<[f64; 2]>,
    diameter: Option<f64>,
    drill: Option<f64>,
    drill_offset: Option<[f64; 2]>,
    slot: Option<crate::pad_geometry::SlotInput>,
    shape: Option<crate::land::LandInput>,
    #[serde(default)]
    apertures: crate::apertures::Input,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    SetFabricationInstruction(crate::fab::instructions::InstructionEdit),
    SetHeightRegion(crate::mechanical::HeightRegionEdit),
    SetMatingClearance(crate::mechanical::MatingClearanceEdit),
    SetEnclosureEnvelope(crate::mechanical::EnclosureEnvelopeEdit),
    SetMatingApproach(crate::mechanical::MatingApproachEdit),
    SetMountingFeature(crate::mechanical::MountingFeatureEdit),
    SetCableApproach(crate::mechanical::CableApproachEdit),
    SetDirectionalClearance(crate::mechanical::DirectionalClearanceEdit),
    RemoveMatingClearance {
        id: String,
    },
    RemoveHeightRegion {
        id: String,
    },
    Outline {
        min: [f64; 2],
        max: [f64; 2],
    },
    SetDielectrics {
        intervals: Vec<crate::stackup::DielectricInput>,
    },
    SetDielectricMaterial(crate::stackup::DielectricMaterialInput),
    RemoveDielectricMaterial {
        id: String,
    },
    SetReferencePlanes {
        references: Vec<crate::stackup::ReferencePlane>,
    },
    AcknowledgeReference(crate::stackup::AcknowledgeReferenceInput),
    ClearPhysicalStackup,
    SetPhysicalStackup(crate::stackup::Replacement),
    SetCopperThicknesses {
        layers: Vec<crate::stackup::CopperInput>,
    },
    SetCopperLayers {
        inner: Vec<String>,
    },
    SetBoardThickness {
        thickness_mm: f64,
    },
    DfmPreset {
        preset: crate::dfm::Preset,
    },
    DfmRules {
        rules: Box<crate::dfm::RuleOverridesInput>,
    },
    DfmDisposition {
        disposition: crate::dfm::ReviewDisposition,
    },
    BoardProfile {
        #[serde(default)]
        outer: Option<Vec<[f64; 2]>>,
        #[serde(default)]
        cutouts: Vec<Vec<[f64; 2]>>,
        #[serde(default)]
        outer_segments: Option<Vec<crate::profile::SegmentInput>>,
        #[serde(default)]
        cutout_segments: Vec<Vec<crate::profile::SegmentInput>>,
    },
    Keepout {
        id: String,
        #[serde(default)]
        min: Option<[f64; 2]>,
        #[serde(default)]
        max: Option<[f64; 2]>,
        polygon: Option<Vec<[f64; 2]>>,
        #[serde(default)]
        restrictions: KeepoutRestrictions,
        #[serde(default, deserialize_with = "deserialize_keepout_layer_names")]
        layers: Option<Vec<String>>,
        #[serde(default)]
        replace: bool,
    },
    Footprint {
        id: String,
        revision: u32,
        description: String,
        source: String,
        pads: BTreeMap<String, PadInput>,
        #[serde(default)]
        pad_numbers: BTreeMap<String, String>,
        #[serde(default)]
        mechanical_pads: BTreeSet<String>,
        #[serde(default)]
        logical_pins: BTreeMap<String, Vec<String>>,
        #[serde(default)]
        internal_shorts: Vec<Vec<String>>,
        #[serde(default)]
        testability: BTreeMap<String, ContactTestability>,
        assembly: Option<Assembly>,
        metadata: Option<AssemblyMetadataInput>,
        courtyard: Option<RectInput>,
        #[serde(default)]
        courtyard_review_note: Option<String>,
        #[serde(default)]
        pin_one_marker: Option<[f64; 2]>,
        #[serde(default)]
        review_dimensions: BTreeMap<String, FootprintDimensionInput>,
        #[serde(default)]
        mechanical_datum: Option<[f64; 2]>,
        #[serde(default)]
        insertion_vector: Option<[i32; 2]>,
        #[serde(default)]
        certificate_evidence: Box<BTreeMap<String, String>>,
    },
    AssemblyMetadata {
        id: String,
        metadata: AssemblyMetadataInput,
        #[serde(default)]
        clear: BTreeSet<AssemblyMetadataField>,
    },
    RecordSubstitutionDecision {
        id: String,
        original: crate::library::Key,
        selected: crate::library::Key,
        reason: String,
        sources: Vec<crate::library::Source>,
        #[serde(default)]
        input_digest: Option<String>,
    },
    Place {
        id: String,
        part: String,
        library_revision: u32,
        at: [f64; 2],
        rotation: f64,
        side: Side,
    },
    AddComponent {
        id: String,
        part: String,
        library_revision: u32,
    },
    PlaceComponent {
        id: String,
        at: [f64; 2],
        rotation: f64,
        side: Side,
    },
    FlipPlacementGroup {
        id: String,
        pivot_x_mm: f64,
    },
    RotatePlacementGroup {
        id: String,
        pivot: [f64; 2],
        rotation: f64,
    },
    TranslatePlacementGroup {
        id: String,
        delta: [f64; 2],
    },
    DistributeCourtyards {
        members: BTreeSet<String>,
        axis: crate::placement::groups::Axis,
    },
    AlignCourtyardEdge {
        members: BTreeSet<String>,
        anchor: String,
        edge: crate::placement::groups::Edge,
    },
    SetDecouplingProximity(crate::placement::constraints::DecouplingInput),
    SetPlacementCorridor(crate::placement::constraints::CorridorInput),
    SetPlacementPadDistance(crate::placement::constraints::DistanceInput),
    SetConnectorPlacement(crate::placement::constraints::ConnectorInput),
    SeedTemplatePlacement {
        source: String,
        target: String,
        delta: [f64; 2],
    },
    SetPlacementGroup {
        id: String,
        members: BTreeSet<String>,
    },
    SpaceFootprints(crate::placement::layout_actions::SpaceFootprints),
    DispositionLayoutClearance {
        component: String,
        edge: String,
        reviewer_note: String,
    },
    MoveComponent(crate::placement::Move),
    SetComponentLock {
        id: String,
        locked: bool,
    },
    NetViaTenting {
        net: String,
        tenting: crate::apertures::ViaTenting,
    },
    SetViaSpans {
        net: String,
        spans: Vec<ViaSpan>,
    },
    ViaTenting {
        id: String,
        tenting: crate::apertures::ViaTentingOverride,
    },
    SetPadStack(crate::pad_geometry::SetPadStackInput),
    SetPasteExclusions {
        pad: String,
        exclusions: Vec<crate::apertures::stencil_grid::ExclusionInput>,
    },
    SetPasteWindowGrid {
        pad: String,
        grid: Option<crate::apertures::stencil_grid::GridInput>,
    },
    PadApertures {
        pad: String,
        settings: crate::apertures::Input,
    },
    SetAssemblyVariantAlternate {
        variant: String,
        component: String,
        alternate: Option<PartRef>,
    },
    SetBottomPlacement {
        convention: Option<crate::fab::assembly::BottomPlacement>,
    },
    SetAssemblyDatum {
        name: String,
        at: [f64; 2],
        #[serde(default)]
        x_axis_deg: u16,
    },
    SelectAssemblyDatum {
        name: Option<String>,
    },
    SetAssemblyVariantValue {
        variant: String,
        component: String,
        value: Option<String>,
    },
    AssemblyVariant {
        name: String,
        populate: BTreeMap<String, bool>,
    },
    Connect {
        net: String,
        pads: Vec<String>,
    },
    Disconnect {
        net: String,
        pads: Vec<String>,
    },
    ClearRoute {
        net: String,
    },
    LockCopper {
        objects: Vec<String>,
    },
    UnlockCopper {
        objects: Vec<String>,
    },
    DeleteCopper {
        id: String,
    },
    NetClass(crate::rules::ClassEdit),
    TraceProfileEscape(crate::rules::TraceProfileEscapeEdit),
    RuleRegion(crate::rules::RegionEdit),
    SetNetClearance {
        net: String,
        clearance_mm: Option<f64>,
    },
    AssignNetClass {
        net: String,
        class: String,
    },
    DifferentialPair(crate::pairs::DifferentialPairEdit),
    ApplyPairTuning(crate::router::ApplyPairTuning),
    DeleteDifferentialPair {
        id: String,
    },
    SplitTrack(crate::route_edit::SplitTrack),
    JoinTracks(crate::route_edit::JoinTracks),
    ConnectorEscape(crate::route_edit::escape::ConnectorEscape),
    ShoveTrack(crate::route_edit::shove::ShoveTrack),
    SlideTrack(crate::route_edit::SlideTrack),
    DragTrackCorner(crate::route_edit::DragTrackCorner),
    DetourTrack(crate::route_edit::DetourTrack),
    FilletTrackCorner(crate::route_edit::FilletTrackCorner),
    MoveVia(crate::route_edit::MoveVia),
    SetViaSpan(crate::route_edit::SetViaSpan),
    TaperTrack(crate::route_edit::TaperTrack),
    TrimTrackTail(crate::route_edit::TrimTrackTail),
    LockTrackChain(crate::route_edit::TrackPoint),
    CopperPour(crate::pour::PourEdit),
    SetPourPriorities {
        priorities: Vec<crate::pour::PriorityChange>,
    },
    DeleteCopperPour {
        #[serde(default)]
        id: Option<String>,
    },
    GenerateSchematic,
    RelayoutSchematic,
    DefineBusBitAlias(crate::schematic::DefineBusBitAlias),
    DefineBusConcatenation(crate::schematic::DefineBusConcatenation),
    SetConfigurationPin(crate::pinplan::SetConfigurationPin),
    SetPinBankVoltage(crate::pinplan::SetPinBankVoltage),
    SetPinClockInput(crate::pinplan::SetPinClockInput),
    SetPlannedPinPair(crate::pinplan::SetPlannedPinPair),
    SetPinPackageMigration(crate::pinplan::SetPinPackageMigration),
    SetFirmwareGpioMap(crate::firmware::SetFirmwareGpioMap),
    SetFirmwareSignalPolarity(crate::firmware::SetFirmwareSignalPolarity),
    SetFirmwareStartupMode(crate::firmware::SetFirmwareStartupMode),
    SetFirmwareMuxTable(crate::firmware::SetFirmwareMuxTable),
    SetFirmwareMapComparison(crate::firmware::SetFirmwareMapComparison),
    SetRailEnableDependencies(crate::power_sequence::SetRailEnableDependencies),
    SetRailSettlingIntervals(crate::power_sequence::SetRailSettlingIntervals),
    SetResetRelease(crate::power_sequence::SetResetRelease),
    SetRailShutdownConstraint(crate::power_sequence::SetRailShutdownConstraint),
    SetBrownoutCase(crate::power_sequence::SetBrownoutCase),
    SetPowerOperatingMode(crate::power_budget::SetPowerOperatingMode),
    SetPowerDutyProfile(crate::power_budget::SetPowerDutyProfile),
    SetPowerConverterStage(crate::power_budget::SetPowerConverterStage),
    SetPowerLoadGroup(crate::power_budget::SetPowerLoadGroup),
    SetPowerSupplyLimit(crate::power_budget::SetPowerSupplyLimit),
    SetBatteryCapacity(crate::battery::SetBatteryCapacity),
    SetBatteryStandbyLoad(crate::battery::SetBatteryStandbyLoad),
    SetBatteryMission(crate::battery::SetBatteryMission),
    SetBatteryReserve(crate::battery::SetBatteryReserve),
    SetBatteryRuntimeScenario(crate::battery::SetBatteryRuntimeScenario),
    SetDcCopperBranch(crate::dc::SetDcCopperBranch),
    SetDcParallelGroup(crate::dc::SetDcParallelGroup),
    SetDcContactResistance(crate::dc::SetDcContactResistance),
    SetDcTemperatureModel(crate::dc::SetDcTemperatureModel),
    SetDcIslandStudy(crate::dc::SetDcIslandStudy),
    SetDcReferenceSelection(crate::dc::SetDcReferenceSelection),
    SetDcFixedCurrentStudy(crate::dc::SetDcFixedCurrentStudy),
    SetDcSourceSharing(crate::dc::SetDcSourceSharing),
    SetDcVoltageLimit(crate::dc::SetDcVoltageLimit),
    SetDcCurrentBalanceCheck(crate::dc::SetDcCurrentBalanceCheck),
    SetThermalComponentLoss(crate::thermal::SetThermalComponentLoss),
    SetThermalAmbientScenario(crate::thermal::SetThermalAmbientScenario),
    SetThermalResistanceChain(crate::thermal::SetThermalResistanceChain),
    SetThermalSharedHeatsink(crate::thermal::SetThermalSharedHeatsink),
    SetThermalTemperatureMargin(crate::thermal::SetThermalTemperatureMargin),
    SetSpiceLocalModelFile(crate::spice_model::SetSpiceLocalModelFile),
    SetSpiceSubcircuitBinding(crate::spice_model::SetSpiceSubcircuitBinding),
    SetSpiceCornerSelection(crate::spice_model::SetSpiceCornerSelection),
    SetSpiceIncludeGraph(crate::spice_model::SetSpiceIncludeGraph),
    SetSpiceModelRedistribution(crate::spice_model::SetSpiceModelRedistribution),
    SetSpiceGroundAliases(crate::spice::SetSpiceGroundAliases),
    SetSpicePassiveValue(crate::spice::SetSpicePassiveValue),
    SetSpiceControlledSource(crate::spice::SetSpiceControlledSource),
    SetSpiceHierarchicalSubcircuit(crate::spice::SetSpiceHierarchicalSubcircuit),
    SetSpiceSimulationExclusion(crate::spice::SetSpiceSimulationExclusion),
    SetDcSweep(crate::experiment::SetDcSweep),
    SetAcDecades(crate::experiment::SetAcDecades),
    SetTransientSampling(crate::experiment::SetTransientSampling),
    SetSimulatorAdapter(crate::experiment::SetSimulatorAdapter),
    SetSimulatorCapture(crate::experiment::SetSimulatorCapture),
    SetExperimentParameterPlan(crate::experiment::SetExperimentParameterPlan),
    CancelExperimentRun(crate::experiment::CancelExperimentRun),
    RecordExperimentRun(crate::experiment::RecordExperimentRun),
    SetVoltageTrace(crate::waveform::SetVoltageTrace),
    SetWaveformCrossing(crate::waveform::SetWaveformCrossing),
    SetWaveformPulseWidth(crate::waveform::SetWaveformPulseWidth),
    SetWaveformSettlingCheck(crate::waveform::SetWaveformSettlingCheck),
    SetWaveformAlignment(crate::waveform::SetWaveformAlignment),
    SetComponentTolerance(crate::tolerance::SetComponentTolerance),
    SetCorrelatedTolerance(crate::tolerance::SetCorrelatedTolerance),
    SetToleranceSampleSet(crate::tolerance::SetToleranceSampleSet),
    SetToleranceCornerPlan(crate::tolerance::SetToleranceCornerPlan),
    SetToleranceYieldStudy(crate::tolerance::SetToleranceYieldStudy),
    SetClockSource(crate::clock::SetClockSource),
    SetClockDividerChain(crate::clock::SetClockDividerChain),
    SetClockFanoutLimit(crate::clock::SetClockFanoutLimit),
    SetClockJitterBudget(crate::clock::SetClockJitterBudget),
    SetClockDomainCrossing(crate::clock::SetClockDomainCrossing),
    SetChannelConnectorDelays(crate::channel::SetChannelConnectorDelays),
    SetChannelPackageSkew(crate::channel::SetChannelPackageSkew),
    SetChannelCableDelay(crate::channel::SetChannelCableDelay),
    SetChannelDeskewWindow(crate::channel::SetChannelDeskewWindow),
    SetChannelUncertainty(crate::channel::SetChannelUncertainty),
    SetFlexRegion(crate::flex::SetFlexRegion),
    SetFlexLayerAvailability(crate::flex::SetFlexLayerAvailability),
    SetFlexBendAxis(crate::flex::SetFlexBendAxis),
    SetFlexBendRadius(crate::flex::SetFlexBendRadius),
    SetFlexStiffener(crate::flex::SetFlexStiffener),
    SetFoldHingeGraph(crate::fold::SetFoldHingeGraph),
    SetFoldPose(crate::fold::SetFoldPose),
    SetFoldComponentPose(crate::fold::SetFoldComponentPose),
    SetFoldSequence(crate::fold::SetFoldSequence),
    SetFoldFlatRecovery(crate::fold::SetFoldFlatRecovery),
    SetHdiLaminationPlan(crate::hdi::SetHdiLaminationPlan),
    SetHdiLaserDrill(crate::hdi::SetHdiLaserDrill),
    SetHdiCaptureStack(crate::hdi::SetHdiCaptureStack),
    SetHdiStaggerCheck(crate::hdi::SetHdiStaggerCheck),
    SetHdiViaFillRequirement(crate::hdi::SetHdiViaFillRequirement),
    SetCouponRail(crate::coupon::SetCouponRail),
    SetCouponImpedanceWitness(crate::coupon::SetCouponImpedanceWitness),
    SetCouponViaChain(crate::coupon::SetCouponViaChain),
    SetCouponRegistration(crate::coupon::SetCouponRegistration),
    SetCouponRemovalBoundary(crate::coupon::SetCouponRemovalBoundary),
    SetBoardSerialBatch(crate::serial::SetBoardSerialBatch),
    SetPanelSerialMapping(crate::serial::SetPanelSerialMapping),
    SetSerialLegend(crate::serial::SetSerialLegend),
    SetSerialDataMatrix(crate::serial::SetSerialDataMatrix),
    RetireBoardSerial(crate::serial::RetireBoardSerial),
    SetProbeCoverage(crate::probe::SetProbeCoverage),
    SetProbeTipCheck(crate::probe::SetProbeTipCheck),
    SetProbeApproach(crate::probe::SetProbeApproach),
    SetProbeSpacing(crate::probe::SetProbeSpacing),
    SetProbeSelection(crate::probe::SetProbeSelection),
    SetFixtureDatums(crate::test_fixture::SetFixtureDatums),
    SetFixtureSpringCheck(crate::test_fixture::SetFixtureSpringCheck),
    SetFixtureSupportPost(crate::test_fixture::SetFixtureSupportPost),
    SetFixtureForceBudget(crate::test_fixture::SetFixtureForceBudget),
    SetFixtureDrillChart(crate::test_fixture::SetFixtureDrillChart),
    SetFlyingProbeReach(crate::flying_probe::SetFlyingProbeReach),
    SetFlyingProbeLift(crate::flying_probe::SetFlyingProbeLift),
    SetFlyingProbeVisits(crate::flying_probe::SetFlyingProbeVisits),
    SetFlyingProbeContinuity(crate::flying_probe::SetFlyingProbeContinuity),
    SetFlyingProbeIsolation(crate::flying_probe::SetFlyingProbeIsolation),
    SetBsdlPackageMap(crate::boundary_scan::SetBsdlPackageMap),
    SetBoundaryScanChain(crate::boundary_scan::SetBoundaryScanChain),
    SetBoundaryScanInstructionLengths(crate::boundary_scan::SetBoundaryScanInstructionLengths),
    SetBoundaryScanBypassPlan(crate::boundary_scan::SetBoundaryScanBypassPlan),
    SetFunctionalResourceBinding(crate::functional::SetFunctionalResourceBinding),
    SetFunctionalStimulusLimit(crate::functional::SetFunctionalStimulusLimit),
    SetFunctionalMeasurementWindow(crate::functional::SetFunctionalMeasurementWindow),
    SetFunctionalRetryRule(crate::functional::SetFunctionalRetryRule),
    SetFunctionalCleanupSteps(crate::functional::SetFunctionalCleanupSteps),
    SetStationIdentity(crate::test_results::SetStationIdentity),
    SetCalibrationExpiry(crate::test_results::SetCalibrationExpiry),
    SetCalibrationFixtureProfile(crate::test_results::SetCalibrationFixtureProfile),
    SetMeasurementReadings(crate::test_results::SetMeasurementReadings),
    SetMeasurementKeys(crate::test_results::SetMeasurementKeys),
    SetMeasurementBatch(crate::test_results::SetMeasurementBatch),
    SetCalibrationApplicability(crate::test_results::SetCalibrationApplicability),
    SetCalibrationChannelMapping(crate::test_results::SetCalibrationChannelMapping),
    SetCalibrationUncertainty(crate::test_results::SetCalibrationUncertainty),
    SetCalibrationReference(crate::test_results::SetCalibrationReference),
    SetUnitResultIngestion(crate::test_results::SetUnitResultIngestion),
    SetFailureLocalization(crate::test_results::SetFailureLocalization),
    SetRetestLineage(crate::test_results::SetRetestLineage),
    SetFeederSlotAssignment(crate::line::SetFeederSlotAssignment),
    SetNozzleCompatibility(crate::line::SetNozzleCompatibility),
    SetReelOrientationOffset(crate::line::SetReelOrientationOffset),
    SetTrayPocketIndex(crate::line::SetTrayPocketIndex),
    SetChangeoverCount(crate::line::SetChangeoverCount),
    SetSqueegeeTravelLimit(crate::printing::SetSqueegeeTravelLimit),
    SetPasteVolumeEstimate(crate::printing::SetPasteVolumeEstimate),
    SetTransferEfficiency(crate::printing::SetTransferEfficiency),
    SetDepositImbalance(crate::printing::SetDepositImbalance),
    SetPrintInspection(crate::printing::SetPrintInspection),
    SetThermocoupleAssignment(crate::reflow::SetThermocoupleAssignment),
    SetRampRateLimit(crate::reflow::SetRampRateLimit),
    SetSoakDuration(crate::reflow::SetSoakDuration),
    SetTimeAboveLiquidus(crate::reflow::SetTimeAboveLiquidus),
    SetPeakTemperatureReview(crate::reflow::SetPeakTemperatureReview),
    SetCameraFieldCoverage(crate::aoi::SetCameraFieldCoverage),
    SetPolarityInspectionRegion(crate::aoi::SetPolarityInspectionRegion),
    SetOcclusionMask(crate::aoi::SetOcclusionMask),
    SetInspectionDefectImport(crate::aoi::SetInspectionDefectImport),
    SetFalsePositiveDisposition(crate::aoi::SetFalsePositiveDisposition),
    SetHiddenJointInventory(crate::xray::SetHiddenJointInventory),
    SetViewAngleAssignment(crate::xray::SetViewAngleAssignment),
    SetVoidFractionMeasurement(crate::xray::SetVoidFractionMeasurement),
    SetBridgeAnnotation(crate::xray::SetBridgeAnnotation),
    SetInspectionSamplingRule(crate::xray::SetInspectionSamplingRule),
    SetSupplierLotIdentity(crate::lots::SetSupplierLotIdentity),
    SetReelSplit(crate::lots::SetReelSplit),
    SetPlacementGenealogy(crate::lots::SetPlacementGenealogy),
    SetRegisteredMaterialReel(crate::lots::SetRegisteredMaterialReel),
    SetGenealogyReelEdges(crate::lots::SetGenealogyReelEdges),
    SetGenealogyReleaseEvidence(crate::lots::SetGenealogyReleaseEvidence),
    SetGenealogyHoldTimeline(crate::lots::SetGenealogyHoldTimeline),
    SetGenealogyHoldScope(crate::lots::SetGenealogyHoldScope),
    SetGenealogyPlacementHistory(crate::lots::SetGenealogyPlacementHistory),
    SetLotQuarantine(crate::lots::SetLotQuarantine),
    SetRecallScope(crate::lots::SetRecallScope),
    SetUnitConversion(crate::inventory::SetUnitConversion),
    SetStockReservation(crate::inventory::SetStockReservation),
    SetProcurementDemand(crate::inventory::SetProcurementDemand),
    SetProcurementPackPlan(crate::inventory::SetProcurementPackPlan),
    SetProcurementLeadTime(crate::inventory::SetProcurementLeadTime),
    SetProcurementStock(crate::inventory::SetProcurementStock),
    SetAttritionAllowance(crate::inventory::SetAttritionAllowance),
    SetMinimumOrderMultiple(crate::inventory::SetMinimumOrderMultiple),
    SetShortageDates(crate::inventory::SetShortageDates),
    SetDatedSupplierQuote(crate::sourcing::SetDatedSupplierQuote),
    SetProcurementBids(crate::sourcing::SetProcurementBids),
    SetQuantityPriceBreaks(crate::sourcing::SetQuantityPriceBreaks),
    CaptureCurrencySnapshot(crate::sourcing::CaptureCurrencySnapshot),
    SetLeadTimeAlternatives(crate::sourcing::SetLeadTimeAlternatives),
    SetRemovalSequence(crate::repair::SetRemovalSequence),
    SetRepairToolAccess(crate::repair::SetRepairToolAccess),
    SetReplacementOrientation(crate::repair::SetReplacementOrientation),
    SetHeatExposure(crate::repair::SetHeatExposure),
    SetPostRepairCheck(crate::repair::SetPostRepairCheck),
    SetFieldReplaceableUnit(crate::service::SetFieldReplaceableUnit),
    SetServiceSymptomTree(crate::service::SetServiceSymptomTree),
    SetServiceAssemblyUnit(crate::service::SetServiceAssemblyUnit),
    SetServiceCaseLink(crate::service::SetServiceCaseLink),
    SetServiceReviewDecision(crate::service::SetServiceReviewDecision),
    SetServiceDispositionReview(crate::service::SetServiceDispositionReview),
    SetServiceEvidenceFreshness(crate::service::SetServiceEvidenceFreshness),
    SetServiceSymptomReview(crate::service::SetServiceSymptomReview),
    SetServiceMeasurementCallout(crate::service::SetServiceMeasurementCallout),
    SetServiceRevisionApplicability(crate::service::SetServiceRevisionApplicability),
    SetIncidentIntake(crate::failure::SetIncidentIntake),
    SetFailureModeCatalog(crate::failure::SetFailureModeCatalog),
    SetFailureAttachment(crate::failure::SetFailureAttachment),
    SetCorrectiveClosure(crate::failure::SetCorrectiveClosure),
    SetCampaignComparison(crate::reliability::SetCampaignComparison),
    SetReferenceIndex(crate::project_search::SetReferenceIndex),
    SetResistanceQuery(crate::project_search::SetResistanceQuery),
    SetSearchProvenance(crate::project_search::SetSearchProvenance),
    SetDisclosureProfile(crate::review_bundle::SetDisclosureProfile),
    SetControllerChangeRehearsal(crate::lifecycle::SetControllerChangeRehearsal),
    SetPowerRedesignRehearsal(crate::lifecycle::SetPowerRedesignRehearsal),
    SetFlexAssemblyRehearsal(crate::lifecycle::SetFlexAssemblyRehearsal),
    SetPilotLotRehearsal(crate::lifecycle::SetPilotLotRehearsal),
    SetFieldRecallRehearsal(crate::lifecycle::SetFieldRecallRehearsal),
    SetHistoricalReplay(crate::qualification::SetHistoricalReplay),
    SetNativeRun(crate::qualification::SetNativeRun),
    SetSolverComparison(crate::qualification::SetSolverComparison),
    SetFactoryHandoff(crate::qualification::SetFactoryHandoff),
    SetReviewPseudonyms(crate::review_bundle::SetReviewPseudonyms),
    SetDisclosureAudit(crate::review_bundle::SetDisclosureAudit),
    SetAttachmentRedaction(crate::review_bundle::SetAttachmentRedaction),
    SetReturnedReviewComment(crate::review_bundle::SetReturnedReviewComment),
    SetSearchConnectivity(crate::project_search::SetSearchConnectivity),
    SetSavedReferenceQuery(crate::project_search::SetSavedReferenceQuery),
    SetSampleCohort(crate::reliability::SetSampleCohort),
    SetReliabilityCohortSelection(crate::reliability::SetReliabilityCohortSelection),
    SetOfflineArtifactManifest(crate::workspace::offline_review::SetOfflineArtifactManifest),
    SetAccessibleReview(crate::viewer::accessible_review::SetAccessibleReview),
    AcceptAccessibleReviewDecision(
        crate::viewer::accessible_review::AcceptAccessibleReviewDecision,
    ),
    SetOfflineNoteMerge(crate::workspace::offline_review::SetOfflineNoteMerge),
    SetOfflinePortableLinks(crate::workspace::offline_review::SetOfflinePortableLinks),
    SetReliabilityStratifiedComparison(crate::reliability::SetReliabilityStratifiedComparison),
    SetReliabilityConfidenceBound(crate::reliability::SetReliabilityConfidenceBound),
    SetReliabilityRateEstimate(crate::reliability::SetReliabilityRateEstimate),
    SetReliabilityExposureIntervals(crate::reliability::SetReliabilityExposureIntervals),
    SetReliabilityCycleExposure(crate::reliability::SetReliabilityCycleExposure),
    SetReliabilityRateDenominator(crate::reliability::SetReliabilityRateDenominator),
    SetReliabilityObservations(crate::reliability::SetReliabilityObservations),
    SetFailureRootCause(crate::failure::SetFailureRootCause),
    SetServiceKit(crate::service::SetServiceKit),
    SetServiceProcedure(crate::service::SetServiceProcedure),
    SetSplitOrderCosting(crate::sourcing::SetSplitOrderCosting),
    SetBoundaryScanOutputStates(crate::boundary_scan::SetBoundaryScanOutputStates),
    DefineBusRange(crate::schematic::DefineBusRange),
    DefineBusSliceConnection(crate::schematic::DefineBusSliceConnection),
    SetSparseBusMembers(crate::schematic::SetSparseBusMembers),
    SetElectricalContractInstancePorts(crate::schematic::SetElectricalContractInstancePorts),
    SetElectricalContractPorts(crate::schematic::SetElectricalContractPorts),
    SetElectricalContractPairs(crate::schematic::SetElectricalContractPairs),
    SetElectricalContractPowerBoundaries(crate::schematic::SetElectricalContractPowerBoundaries),
    SetElectricalContractMembership(crate::schematic::SetElectricalContractMembership),
    SetElectricalContractSourceCardinality(
        crate::schematic::SetElectricalContractSourceCardinality,
    ),
    SetElectricalContractAliases(crate::schematic::SetElectricalContractAliases),
    SetElectricalContractOptionalPorts(crate::schematic::SetElectricalContractOptionalPorts),
    ApplyElectricalContractMigration(crate::schematic::ApplyElectricalContractMigration),
    SetElectricalContractBoardException(crate::schematic::SetElectricalContractBoardException),
    DefineElectricalContract(crate::schematic::DefineElectricalContract),
    DefineSheetTemplate(crate::schematic::DefineSheetTemplate),
    RenameSheetTemplate(crate::schematic::RenameSheetTemplate),
    SetSheetTemplateChildren(crate::schematic::SetSheetTemplateChildren),
    InstantiateSheetTemplate(crate::schematic::InstantiateSheetTemplate),
    SetSheetTemplateSymbols(crate::schematic::SetSheetTemplateSymbols),
    SetSheetTemplateContactKeys(crate::schematic::SetSheetTemplateContactKeys),
    DefineHarness(crate::schematic::DefineHarness),
    SetHarnessTermination(crate::schematic::SetHarnessTermination),
    SetHarnessVariant(crate::schematic::SetHarnessVariant),
    SetSheetTemplateNets(crate::schematic::SetSheetTemplateNets),
    SetSheetTemplateBindings(crate::schematic::SetSheetTemplateBindings),
    PinBlockVersion(crate::schematic::PinBlockVersion),
    SetBlockIsolation(crate::schematic::SetBlockIsolation),
    ApplyBlockPortMigration(crate::schematic::ApplyBlockPortMigration),
    SetBlockInstanceException(crate::schematic::SetBlockInstanceException),
    SetBlockParameterMigration(crate::schematic::SetBlockParameterMigration),
    SetBlockPortMigration(crate::schematic::SetBlockPortMigration),
    ApplyBlockUpgradeBatch(crate::schematic::ApplyBlockUpgradeBatch),
    SetBlockUpgradeBatch(crate::schematic::SetBlockUpgradeBatch),
    SetNestedUpgradePlan(crate::schematic::SetNestedUpgradePlan),
    SetNestedBlockSelection(crate::schematic::SetNestedBlockSelection),
    SetSheetTemplateParameters(crate::schematic::SetSheetTemplateParameters),
    SetSheetTemplatePins(crate::schematic::SetSheetTemplatePins),
    SetSheetTemplateNetClasses(crate::schematic::SetSheetTemplateNetClasses),
    ProjectSheetTemplates,
    DetachSheetTemplate(crate::schematic::DetachSheetTemplate),
    DeleteSheetTemplateInstance(crate::schematic::DeleteSheetTemplateInstance),
    AddSchematicSheet {
        id: String,
        name: String,
    },
    RenameSchematicSheet {
        id: String,
        name: String,
    },
    SetSchematicSheetParent {
        id: String,
        parent: String,
    },
    DeleteSchematicSheet {
        id: String,
    },
    AssignSymbolSheet {
        id: String,
        sheet: String,
    },
    SchematicPort {
        sheet: String,
        name: String,
        net: String,
        direction: crate::schematic::PortDirection,
        #[serde(default)]
        voltage_domain: Option<String>,
    },
    DeclareLevelShifter {
        id: String,
        input_pin: String,
        output_pin: String,
        from_domain: String,
        to_domain: String,
    },
    BindSchematicPort {
        child_sheet: String,
        port_name: String,
    },
    UnbindSchematicPort {
        child_sheet: String,
        port_name: String,
    },
    DeleteSchematicPort {
        sheet: String,
        name: String,
    },
    SchematicPowerFlag {
        net: String,
        enabled: bool,
    },
    DefineSymbol {
        id: String,
        name: String,
        pins: Vec<crate::schematic::Pin>,
    },
    MoveSymbol {
        id: String,
        at: Option<Point>,
        rotation: Option<i16>,
    },
    SetBlockInstanceOrigin {
        instance: String,
        at: Option<[f64; 2]>,
    },
    SetSchematicPinLabel {
        pin: String,
        label: Option<String>,
    },
    MoveLabel {
        pin: String,
        at: Option<Point>,
    },
    NoConnect {
        pin: String,
        marked: bool,
    },
    RenameComponentReference {
        from: String,
        to: String,
    },
    WaiveErcFinding {
        code: String,
        endpoint: String,
        reason: String,
        #[serde(default)]
        scope: Option<String>,
    },
    ConnectPins {
        net: String,
        pins: Vec<String>,
    },
    DisconnectPins {
        net: String,
        pins: Vec<String>,
    },
    Track {
        id: String,
        net: String,
        side: Side,
        from: [f64; 2],
        to: [f64; 2],
        width: f64,
    },
    ArcTrack {
        id: String,
        net: String,
        side: Side,
        from: [f64; 2],
        mid: [f64; 2],
        to: [f64; 2],
        width: f64,
    },
    InnerTrack {
        id: String,
        net: String,
        layer: String,
        from: [f64; 2],
        to: [f64; 2],
        width: f64,
    },
    InnerArcTrack {
        id: String,
        net: String,
        layer: String,
        from: [f64; 2],
        mid: [f64; 2],
        to: [f64; 2],
        width: f64,
    },
    Via {
        id: String,
        net: String,
        at: [f64; 2],
        diameter: f64,
        drill: f64,
        span: Option<ViaSpan>,
    },
    #[serde(rename = "stitch_vias")]
    ViaStitch(crate::stitch::ViaStitchEdit),
    SilkLine {
        id: String,
        side: Side,
        from: [f64; 2],
        to: [f64; 2],
        width: f64,
        #[serde(default)]
        replace: bool,
    },
    SilkText(crate::silk::TextEdit),
    DeleteSilk {
        id: String,
    },
    GenerateSilkRefs,
    AddRoundedCutout {
        center: [f64; 2],
        width: f64,
        length: Option<f64>,
        #[serde(default)]
        rotation: f64,
    },
    BoardSlot {
        id: String,
        slot: crate::pad_geometry::SlotInput,
    },
    Hole {
        id: String,
        at: [f64; 2],
        diameter: f64,
        #[serde(default)]
        drill_offset: Option<[f64; 2]>,
    },
}

fn unique<T>(items: &mut BTreeMap<String, T>, key: String, value: T) -> Result<()> {
    id(&key)?;
    match items.entry(key) {
        std::collections::btree_map::Entry::Vacant(entry) => {
            entry.insert(value);
            Ok(())
        }
        std::collections::btree_map::Entry::Occupied(entry) => {
            Err(format!("duplicate identifier {}", entry.key()).into())
        }
    }
}

impl Board {
    pub(crate) fn saved_footprints(&self) -> impl Iterator<Item = &Footprint> {
        self.custom
            .values()
            .flat_map(|revisions| revisions.values())
            .chain(
                self.library
                    .values()
                    .flat_map(|revisions| revisions.values().map(|part| &part.footprint)),
            )
    }

    pub(crate) fn library_part(&self, part: &str, revision: u32) -> Option<&crate::library::Part> {
        self.library.get(part)?.get(&revision)
    }

    pub(crate) fn has_kicad_footprint_properties(&self) -> bool {
        self.custom
            .values()
            .flat_map(|family| family.values())
            .chain(
                self.library
                    .values()
                    .flat_map(|family| family.values().map(|part| &part.footprint)),
            )
            .any(|footprint| {
                footprint.geometry.kicad_reference.is_some()
                    || footprint.geometry.kicad_value.is_some()
            })
    }

    pub(crate) fn local_footprint(&self, part: &str, revision: u32) -> Option<&Footprint> {
        self.library_part(part, revision)
            .map(|part| &part.footprint)
            .or_else(|| self.custom.get(part)?.get(&revision))
    }

    pub(crate) fn embed_library_part(&mut self, part: crate::library::Part) -> Result<()> {
        let name = part.key.qualified();
        let revision = part.key.revision;
        if let Some(existing) = self.library_part(&name, revision) {
            if existing != &part {
                return Err(format!("project revision conflict for {}", part.key).into());
            }
            return Ok(());
        }
        part.validate()?;
        crate::pad_geometry::validate_footprint_stack(&part.footprint, Some(self))?;
        self.library.entry(name).or_default().insert(revision, part);
        Ok(())
    }

    pub(crate) fn footprint(
        &self,
        part: &str,
        revision: u32,
        catalog: fn(&str, u32) -> Option<Footprint>,
    ) -> Result<Footprint> {
        self.local_footprint(part, revision)
            .cloned()
            .or_else(|| catalog(part, revision))
            .ok_or_else(|| format!("unknown footprint {part}@{revision}").into())
    }

    pub(crate) fn require_endpoint(
        &self,
        endpoint: &str,
        catalog: fn(&str, u32) -> Option<Footprint>,
    ) -> Result<()> {
        if let Some((reference, pad)) = endpoint.split_once('.')
            && let Some(part) = self.unplaced.get(reference)
            && let Ok(footprint) = self.footprint(&part.part, part.library_revision, catalog)
            && footprint.pads.contains_key(pad)
            && !footprint.geometry.mechanical_pads.contains(pad)
        {
            return Ok(());
        }
        self.pad(endpoint).map(|_| ())
    }

    pub(crate) fn mark_route_stale(&mut self, net: &str) {
        if self.tracks.values().any(|track| track.net == net)
            || self.vias.values().any(|via| via.net == net)
        {
            self.stale_routes.insert(net.into());
        }
    }

    pub(crate) fn unavailable_pads<'a>(
        &self,
        pads: &'a BTreeSet<String>,
    ) -> impl Iterator<Item = &'a String> {
        pads.iter().filter(|endpoint| self.pad(endpoint).is_err())
    }

    pub(crate) fn add_footprint(
        &mut self,
        footprint: Footprint,
        catalog: fn(&str, u32) -> Option<Footprint>,
    ) -> Result<()> {
        let name = &footprint.id;
        let revision = footprint.revision;
        id(name)?;
        if revision == 0
            || (footprint.pads.is_empty() && footprint.geometry.holes.is_empty())
            || footprint.source.trim().is_empty()
            || self
                .custom
                .get(name)
                .is_some_and(|revisions| revisions.contains_key(&revision))
            || catalog(name, revision).is_some()
        {
            return Err(
                "footprint requires a new positive revision, source and pads or mechanical holes"
                    .into(),
            );
        }
        self.custom
            .entry(name.clone())
            .or_default()
            .insert(revision, footprint);
        Ok(())
    }
}

impl Component {
    pub(crate) fn check_rotation(&self) -> Result<()> {
        if let Some(rotation) = self.rotation_mdeg {
            let Some(local) = &self.local_geometry else {
                return Err("invalid arbitrary component rotation in saved project".into());
            };
            if self.rotation != 0
                || !(0..360_000).contains(&rotation)
                || rotation % 90_000 == 0
                || local.pads.keys().ne(self.pads.keys())
            {
                return Err("invalid arbitrary component rotation in saved project".into());
            }
            for pad in local.pads.values() {
                if let Some(slot) = pad.slot {
                    slot.validate()?;
                }
                if let Some(shape) = &pad.shape {
                    shape.validate()?;
                }
            }
            for hole in local.holes.values() {
                hole.validate_slot()?;
            }
        } else if ![0, 90, 180, 270].contains(&self.rotation) || self.local_geometry.is_some() {
            return Err("invalid component rotation in saved project".into());
        }
        Ok(())
    }

    pub(crate) fn pose_rotation_mdeg(&self) -> i32 {
        self.rotation_mdeg
            .unwrap_or(i32::from(self.rotation) * 1000)
    }

    pub(crate) fn set_pose_rotation_mdeg(&mut self, rotation: i32) {
        let rotation = rotation.rem_euclid(360_000);
        if rotation % 90_000 == 0 {
            self.rotation = (rotation / 1000) as i16;
            self.rotation_mdeg = None;
        } else {
            self.rotation = 0;
            self.rotation_mdeg = Some(rotation);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ComponentTransform {
    at: Point,
    rotation_mdeg: i32,
    side: Side,
}

impl ComponentTransform {
    #[cfg(test)]
    pub(crate) fn from_parts(at: Point, rotation: i16, side: Side) -> Self {
        Self::from_mdeg(at, i32::from(rotation) * 1000, side)
    }

    pub(crate) fn from_mdeg(at: Point, rotation_mdeg: i32, side: Side) -> Self {
        Self {
            at,
            rotation_mdeg: rotation_mdeg.rem_euclid(360_000),
            side,
        }
    }

    pub(crate) fn from_component(component: &Component) -> Self {
        Self::from_mdeg(component.at, component.pose_rotation_mdeg(), component.side)
    }

    pub(crate) fn point(self, local: Point) -> Point {
        let [x, y] = placed_offset_mdeg(local, self.rotation_mdeg, self.side);
        [
            (i64::from(self.at[0]) + x) as i32,
            (i64::from(self.at[1]) + y) as i32,
        ]
    }

    pub(crate) fn vector(self, local: Point) -> Point {
        let [x, y] = placed_offset_mdeg(local, self.rotation_mdeg, self.side);
        [x as i32, y as i32]
    }

    pub(crate) fn checked_point(self, local: Point) -> Result<Point> {
        let [x, y] = placed_offset_mdeg(local, self.rotation_mdeg, self.side);
        let x = i64::from(self.at[0]) + x;
        let y = i64::from(self.at[1]) + y;
        let convert = |value| {
            i32::try_from(value).map_err(|_| "placed component coordinate outside native range")
        };
        Ok([convert(x)?, convert(y)?])
    }

    pub(crate) fn checked_offset(self, local: Point) -> Result<Point> {
        let [x, y] = placed_offset_mdeg(local, self.rotation_mdeg, self.side);
        let convert =
            |value| i32::try_from(value).map_err(|_| "placed drill offset outside native range");
        Ok([convert(x)?, convert(y)?])
    }

    pub(crate) fn local_offset(self, placed: Point) -> Result<Point> {
        let [mut x, mut y] = [f64::from(placed[0]), f64::from(placed[1])];
        [x, y] = crate::pad_geometry::rotated([x, y], (-self.rotation_mdeg).rem_euclid(360_000));
        if self.side == Side::Bottom {
            x = -x;
        }
        let convert = |value: f64| {
            i32::try_from(value.round() as i64)
                .map_err(|_| "component-local drill offset outside native range")
        };
        Ok([convert(x)?, convert(y)?])
    }

    pub(crate) fn local_point(self, board: Point) -> Result<Point> {
        let [mut x, mut y] = [
            f64::from(board[0]) - f64::from(self.at[0]),
            f64::from(board[1]) - f64::from(self.at[1]),
        ];
        let rotation = (-self.rotation_mdeg).rem_euclid(360_000);
        [x, y] = crate::pad_geometry::rotated([x, y], rotation);
        if self.side == Side::Bottom {
            x = -x;
        }
        let (x, y) = (x.round() as i64, y.round() as i64);
        let convert = |value| {
            i32::try_from(value).map_err(|_| "component-local coordinate outside native range")
        };
        Ok([convert(x)?, convert(y)?])
    }

    pub(crate) fn placed_angle(self, local: i32) -> i32 {
        crate::pad_geometry::placed_angle_mdeg(local, self.rotation_mdeg, self.side)
    }

    pub(crate) fn local_angle(self, placed: i32) -> i32 {
        let local = (placed - self.rotation_mdeg).rem_euclid(360_000);
        if self.side == Side::Bottom {
            (180_000 - local).rem_euclid(360_000)
        } else {
            local
        }
    }
}

fn placed_offset_mdeg(local: Point, rotation_mdeg: i32, side: Side) -> [i64; 2] {
    let mut local = [f64::from(local[0]), f64::from(local[1])];
    if side == Side::Bottom {
        local[0] = -local[0];
    }
    crate::pad_geometry::rotated(local, rotation_mdeg).map(|value| value.round() as i64)
}

pub(crate) fn placed_point(local: Point, at: Point, rotation: i16, side: Side) -> Point {
    let [x, y] = placed_offset_mdeg(local, i32::from(rotation) * 1000, side);
    [(i64::from(at[0]) + x) as i32, (i64::from(at[1]) + y) as i32]
}

pub fn edit(
    board: &mut Board,
    edit: Edit,
    catalog: fn(&str, u32) -> Option<Footprint>,
) -> Result<()> {
    edit_with_report(board, edit, catalog).map(drop)
}

#[derive(Default)]
pub(crate) struct EditReport {
    pub references: Option<crate::silk::ReferenceReport>,
    pub changed_trace_segments: Vec<String>,
    pub clear: Option<crate::copper_lock::ClearReport>,
}

pub(crate) fn edit_with_report(
    board: &mut Board,
    edit: Edit,
    catalog: fn(&str, u32) -> Option<Footprint>,
) -> Result<EditReport> {
    match edit {
        Edit::SetMatingClearance(clearance) => clearance.put(board)?,
        Edit::SetEnclosureEnvelope(envelope) => envelope.put(board)?,
        Edit::SetMatingApproach(approach) => approach.put(board)?,
        Edit::SetMountingFeature(feature) => feature.put(board)?,
        Edit::SetCableApproach(approach) => approach.put(board)?,
        Edit::SetDirectionalClearance(clearance) => clearance.put(board)?,
        Edit::RemoveMatingClearance { id } => {
            if board.mechanical.mating_clearances.remove(&id).is_none() {
                return Err(format!("unknown mating clearance {id}").into());
            }
        }
        Edit::SetFabricationInstruction(instruction) => instruction.put(board)?,
        Edit::SetHeightRegion(region) => region.put(board)?,
        Edit::RemoveHeightRegion { id } => {
            if board.mechanical.height_regions.remove(&id).is_none() {
                return Err(format!("unknown height region {id}").into());
            }
        }
        Edit::GenerateSchematic => crate::schematic::generate(board),
        Edit::NetClass(class) => class.put(board)?,
        Edit::TraceProfileEscape(escape) => escape.put(board)?,
        Edit::RuleRegion(region) => region.put(board)?,
        Edit::SetNetClearance { net, clearance_mm } => {
            board.set_net_clearance(net, clearance_mm)?
        }
        Edit::AssignNetClass { net, class } => board.assign_class(net, class)?,
        Edit::DifferentialPair(pair) => pair.put(board)?,
        Edit::ApplyPairTuning(tuning) => tuning.put(board)?,
        Edit::DeleteDifferentialPair { id } => crate::pairs::remove(board, &id)?,
        Edit::SplitTrack(split) => split.put(board)?,
        Edit::JoinTracks(join) => join.put(board)?,
        Edit::ConnectorEscape(escape) => escape.put(board)?,
        Edit::ShoveTrack(shove) => shove.put(board)?,
        Edit::SlideTrack(slide) => slide.put(board)?,
        Edit::DragTrackCorner(drag) => drag.put(board)?,
        Edit::DetourTrack(detour) => detour.put(board)?,
        Edit::FilletTrackCorner(fillet) => fillet.put(board)?,
        Edit::MoveVia(via) => via.put(board)?,
        Edit::SetViaSpan(span) => span.put(board)?,
        Edit::TaperTrack(taper) => taper.put(board)?,
        Edit::TrimTrackTail(trim) => trim.put(board)?,
        Edit::LockTrackChain(query) => crate::route_edit::lock_chain(board, query)?,
        Edit::CopperPour(pour) => pour.put(board)?,
        Edit::SetPourPriorities { priorities } => crate::pour::set_priorities(board, priorities)?,
        Edit::DeleteCopperPour { id: None } => {
            if board.pour.take().is_none() && !board.pours.is_empty() {
                return Err("delete_copper_pour requires the named pour id".into());
            }
        }
        Edit::DeleteCopperPour { id: Some(id) } => {
            if board.pours.remove(&id).is_none() {
                return Err(format!("unknown copper pour '{id}'").into());
            }
        }
        Edit::ViaStitch(edit) => edit.apply(board)?,
        Edit::RelayoutSchematic => crate::schematic::relayout(board),
        Edit::DefineBusConcatenation(concatenation) => concatenation.put(board)?,
        Edit::DefineBusBitAlias(alias) => alias.put(board)?,
        Edit::SetConfigurationPin(pin) => pin.put(board)?,
        Edit::SetPinBankVoltage(voltage) => voltage.put(board)?,
        Edit::SetPinClockInput(input) => input.put(board)?,
        Edit::SetPlannedPinPair(pair) => pair.put(board)?,
        Edit::SetPinPackageMigration(migration) => migration.put(board, catalog)?,
        Edit::SetFirmwareGpioMap(gpio) => gpio.put(board)?,
        Edit::SetFirmwareSignalPolarity(polarity) => polarity.put(board)?,
        Edit::SetFirmwareStartupMode(mode) => mode.put(board)?,
        Edit::SetFirmwareMuxTable(table) => table.put(board)?,
        Edit::SetFirmwareMapComparison(comparison) => comparison.put(board)?,
        Edit::SetRailEnableDependencies(sequence) => sequence.put(board)?,
        Edit::SetRailSettlingIntervals(intervals) => intervals.put(board)?,
        Edit::SetResetRelease(reset) => reset.put(board)?,
        Edit::SetRailShutdownConstraint(constraint) => constraint.put(board)?,
        Edit::SetBrownoutCase(case) => case.put(board)?,
        Edit::SetPowerOperatingMode(mode) => mode.put(board)?,
        Edit::SetPowerDutyProfile(profile) => profile.put(board)?,
        Edit::SetPowerConverterStage(stage) => stage.put(board)?,
        Edit::SetPowerLoadGroup(group) => group.put(board)?,
        Edit::SetPowerSupplyLimit(supply) => supply.put(board)?,
        Edit::SetBatteryCapacity(capacity) => capacity.put(board)?,
        Edit::SetBatteryStandbyLoad(load) => load.put(board)?,
        Edit::SetBatteryMission(mission) => mission.put(board)?,
        Edit::SetBatteryReserve(reserve) => reserve.put(board)?,
        Edit::SetBatteryRuntimeScenario(scenario) => scenario.put(board)?,
        Edit::SetDcCopperBranch(branch) => branch.put(board)?,
        Edit::SetDcParallelGroup(group) => group.put(board)?,
        Edit::SetDcContactResistance(contact) => contact.put(board)?,
        Edit::SetDcTemperatureModel(model) => model.put(board)?,
        Edit::SetDcIslandStudy(study) => study.put(board)?,
        Edit::SetDcReferenceSelection(reference) => reference.put(board)?,
        Edit::SetDcFixedCurrentStudy(study) => study.put(board)?,
        Edit::SetDcSourceSharing(sharing) => sharing.put(board)?,
        Edit::SetDcVoltageLimit(limit) => limit.put(board)?,
        Edit::SetDcCurrentBalanceCheck(check) => check.put(board)?,
        Edit::SetThermalComponentLoss(loss) => loss.put(board)?,
        Edit::SetThermalAmbientScenario(scenario) => scenario.put(board)?,
        Edit::SetThermalResistanceChain(chain) => chain.put(board)?,
        Edit::SetThermalSharedHeatsink(heatsink) => heatsink.put(board)?,
        Edit::SetThermalTemperatureMargin(margin) => margin.put(board)?,
        Edit::SetSpiceLocalModelFile(model) => model.put(board)?,
        Edit::SetSpiceSubcircuitBinding(binding) => binding.put(board)?,
        Edit::SetSpiceCornerSelection(selection) => selection.put(board)?,
        Edit::SetSpiceIncludeGraph(graph) => graph.put(board)?,
        Edit::SetSpiceModelRedistribution(flag) => flag.put(board)?,
        Edit::SetSpiceGroundAliases(aliases) => aliases.put(board)?,
        Edit::SetSpicePassiveValue(value) => value.put(board)?,
        Edit::SetSpiceControlledSource(source) => source.put(board)?,
        Edit::SetSpiceHierarchicalSubcircuit(instance) => instance.put(board)?,
        Edit::SetSpiceSimulationExclusion(exclusion) => exclusion.put(board)?,
        Edit::SetDcSweep(sweep) => sweep.put(board)?,
        Edit::SetAcDecades(sweep) => sweep.put(board)?,
        Edit::SetTransientSampling(sampling) => sampling.put(board)?,
        Edit::SetSimulatorAdapter(adapter) => adapter.put(board)?,
        Edit::SetSimulatorCapture(capture) => capture.put(board)?,
        Edit::SetExperimentParameterPlan(plan) => plan.put(board)?,
        Edit::CancelExperimentRun(run) => run.put(board)?,
        Edit::RecordExperimentRun(run) => run.put(board)?,
        Edit::SetVoltageTrace(trace) => trace.put(board)?,
        Edit::SetWaveformCrossing(crossing) => crossing.put(board)?,
        Edit::SetWaveformPulseWidth(pulse) => pulse.put(board)?,
        Edit::SetWaveformSettlingCheck(check) => check.put(board)?,
        Edit::SetWaveformAlignment(alignment) => alignment.put(board)?,
        Edit::SetComponentTolerance(tolerance) => tolerance.put(board)?,
        Edit::SetCorrelatedTolerance(variation) => variation.put(board)?,
        Edit::SetToleranceSampleSet(samples) => samples.put(board)?,
        Edit::SetToleranceCornerPlan(plan) => plan.put(board)?,
        Edit::SetToleranceYieldStudy(study) => study.put(board)?,
        Edit::SetClockSource(source) => source.put(board)?,
        Edit::SetClockDividerChain(chain) => chain.put(board)?,
        Edit::SetClockFanoutLimit(limit) => limit.put(board)?,
        Edit::SetClockJitterBudget(budget) => budget.put(board)?,
        Edit::SetClockDomainCrossing(crossing) => crossing.put(board)?,
        Edit::SetChannelConnectorDelays(delays) => delays.put(board)?,
        Edit::SetChannelPackageSkew(package) => package.put(board)?,
        Edit::SetChannelCableDelay(cable) => cable.put(board)?,
        Edit::SetChannelDeskewWindow(window) => window.put(board)?,
        Edit::SetChannelUncertainty(budget) => budget.put(board)?,
        Edit::SetFlexRegion(region) => region.put(board)?,
        Edit::SetFlexLayerAvailability(availability) => availability.put(board)?,
        Edit::SetFlexBendAxis(axis) => axis.put(board)?,
        Edit::SetFlexBendRadius(radius) => radius.put(board)?,
        Edit::SetFlexStiffener(stiffener) => stiffener.put(board)?,
        Edit::SetFoldHingeGraph(graph) => graph.put(board)?,
        Edit::SetFoldPose(pose) => pose.put(board)?,
        Edit::SetFoldComponentPose(pose) => pose.put(board)?,
        Edit::SetFoldSequence(sequence) => sequence.put(board)?,
        Edit::SetFoldFlatRecovery(recovery) => recovery.put(board)?,
        Edit::SetHdiLaminationPlan(plan) => plan.put(board)?,
        Edit::SetHdiLaserDrill(drill) => drill.put(board)?,
        Edit::SetHdiCaptureStack(stack) => stack.put(board)?,
        Edit::SetHdiStaggerCheck(check) => check.put(board)?,
        Edit::SetHdiViaFillRequirement(requirement) => requirement.put(board)?,
        Edit::SetCouponRail(rail) => rail.put(board)?,
        Edit::SetCouponImpedanceWitness(witness) => witness.put(board)?,
        Edit::SetCouponViaChain(chain) => chain.put(board)?,
        Edit::SetCouponRegistration(pattern) => pattern.put(board)?,
        Edit::SetCouponRemovalBoundary(boundary) => boundary.put(board)?,
        Edit::SetBoardSerialBatch(batch) => batch.put(board)?,
        Edit::SetPanelSerialMapping(panel) => panel.put(board)?,
        Edit::SetSerialLegend(legend) => legend.put(board)?,
        Edit::SetSerialDataMatrix(mark) => mark.put(board)?,
        Edit::RetireBoardSerial(retirement) => retirement.put(board)?,
        Edit::SetProbeCoverage(coverage) => coverage.put(board)?,
        Edit::SetProbeTipCheck(check) => check.put(board)?,
        Edit::SetProbeApproach(check) => check.put(board)?,
        Edit::SetProbeSpacing(check) => check.put(board)?,
        Edit::SetProbeSelection(plan) => plan.put(board)?,
        Edit::SetFixtureDatums(datums) => datums.put(board)?,
        Edit::SetFixtureSpringCheck(check) => check.put(board)?,
        Edit::SetFixtureSupportPost(post) => post.put(board)?,
        Edit::SetFixtureForceBudget(budget) => budget.put(board)?,
        Edit::SetFixtureDrillChart(chart) => chart.put(board)?,
        Edit::SetFlyingProbeReach(plan) => plan.put(board)?,
        Edit::SetFlyingProbeLift(plan) => plan.put(board)?,
        Edit::SetFlyingProbeVisits(plan) => plan.put(board)?,
        Edit::SetFlyingProbeContinuity(check) => check.put(board)?,
        Edit::SetFlyingProbeIsolation(check) => check.put(board)?,
        Edit::SetBsdlPackageMap(map) => map.put(board)?,
        Edit::SetBoundaryScanChain(chain) => chain.put(board)?,
        Edit::SetBoundaryScanInstructionLengths(lengths) => lengths.put(board)?,
        Edit::SetBoundaryScanBypassPlan(plan) => plan.put(board)?,
        Edit::SetFunctionalResourceBinding(binding) => binding.put(board)?,
        Edit::SetFunctionalStimulusLimit(limits) => limits.put(board)?,
        Edit::SetFunctionalMeasurementWindow(window) => window.put(board)?,
        Edit::SetFunctionalRetryRule(rule) => rule.put(board)?,
        Edit::SetFunctionalCleanupSteps(cleanup) => cleanup.put(board)?,
        Edit::SetStationIdentity(record) => record.put(board)?,
        Edit::SetCalibrationExpiry(record) => record.put(board)?,
        Edit::SetCalibrationFixtureProfile(record) => record.put(board)?,
        Edit::SetMeasurementReadings(record) => record.put(board)?,
        Edit::SetMeasurementKeys(record) => record.put(board)?,
        Edit::SetMeasurementBatch(record) => record.put(board)?,
        Edit::SetCalibrationApplicability(record) => record.put(board)?,
        Edit::SetCalibrationChannelMapping(record) => record.put(board)?,
        Edit::SetCalibrationUncertainty(record) => record.put(board)?,
        Edit::SetCalibrationReference(record) => record.put(board)?,
        Edit::SetUnitResultIngestion(record) => record.put(board)?,
        Edit::SetFailureLocalization(record) => record.put(board)?,
        Edit::SetRetestLineage(record) => record.put(board)?,
        Edit::SetFeederSlotAssignment(assignment) => assignment.put(board)?,
        Edit::SetNozzleCompatibility(record) => record.put(board)?,
        Edit::SetReelOrientationOffset(record) => record.put(board)?,
        Edit::SetTrayPocketIndex(record) => record.put(board)?,
        Edit::SetChangeoverCount(record) => record.put(board)?,
        Edit::SetSqueegeeTravelLimit(record) => record.put(board)?,
        Edit::SetPasteVolumeEstimate(record) => record.put(board)?,
        Edit::SetTransferEfficiency(record) => record.put(board)?,
        Edit::SetDepositImbalance(record) => record.put(board)?,
        Edit::SetPrintInspection(record) => record.put(board)?,
        Edit::SetThermocoupleAssignment(record) => record.put(board)?,
        Edit::SetRampRateLimit(record) => record.put(board)?,
        Edit::SetSoakDuration(record) => record.put(board)?,
        Edit::SetTimeAboveLiquidus(record) => record.put(board)?,
        Edit::SetPeakTemperatureReview(record) => record.put(board)?,
        Edit::SetCameraFieldCoverage(record) => record.put(board)?,
        Edit::SetPolarityInspectionRegion(record) => record.put(board)?,
        Edit::SetOcclusionMask(record) => record.put(board)?,
        Edit::SetInspectionDefectImport(record) => record.put(board)?,
        Edit::SetFalsePositiveDisposition(record) => record.put(board)?,
        Edit::SetHiddenJointInventory(record) => record.put(board)?,
        Edit::SetViewAngleAssignment(record) => record.put(board)?,
        Edit::SetVoidFractionMeasurement(record) => record.put(board)?,
        Edit::SetBridgeAnnotation(record) => record.put(board)?,
        Edit::SetInspectionSamplingRule(record) => record.put(board)?,
        Edit::SetSupplierLotIdentity(record) => record.put(board)?,
        Edit::SetReelSplit(record) => record.put(board)?,
        Edit::SetPlacementGenealogy(record) => record.put(board)?,
        Edit::SetRegisteredMaterialReel(record) => record.put(board)?,
        Edit::SetGenealogyReelEdges(record) => record.put(board)?,
        Edit::SetGenealogyReleaseEvidence(record) => record.put(board)?,
        Edit::SetGenealogyHoldTimeline(record) => record.put(board)?,
        Edit::SetGenealogyHoldScope(record) => record.put(board)?,
        Edit::SetGenealogyPlacementHistory(record) => record.put(board)?,
        Edit::SetLotQuarantine(record) => record.put(board)?,
        Edit::SetRecallScope(record) => record.put(board)?,
        Edit::SetUnitConversion(record) => record.put(board)?,
        Edit::SetStockReservation(record) => record.put(board)?,
        Edit::SetProcurementDemand(record) => record.put(board)?,
        Edit::SetProcurementPackPlan(record) => record.put(board)?,
        Edit::SetProcurementLeadTime(record) => record.put(board)?,
        Edit::SetProcurementStock(record) => record.put(board)?,
        Edit::SetAttritionAllowance(record) => record.put(board)?,
        Edit::SetMinimumOrderMultiple(record) => record.put(board)?,
        Edit::SetShortageDates(record) => record.put(board)?,
        Edit::SetDatedSupplierQuote(record) => record.put(board)?,
        Edit::SetProcurementBids(record) => record.put(board)?,
        Edit::SetQuantityPriceBreaks(record) => record.put(board)?,
        Edit::CaptureCurrencySnapshot(snapshot) => snapshot.put(board)?,
        Edit::SetLeadTimeAlternatives(record) => record.put(board)?,
        Edit::SetRemovalSequence(record) => record.put(board)?,
        Edit::SetRepairToolAccess(region) => region.put(board)?,
        Edit::SetReplacementOrientation(region) => region.put(board)?,
        Edit::SetHeatExposure(region) => region.put(board)?,
        Edit::SetPostRepairCheck(check) => check.put(board)?,
        Edit::SetFieldReplaceableUnit(unit) => unit.put(board)?,
        Edit::SetServiceSymptomTree(tree) => tree.put(board)?,
        Edit::SetServiceAssemblyUnit(record) => record.put(board)?,
        Edit::SetServiceCaseLink(record) => record.put(board)?,
        Edit::SetServiceReviewDecision(record) => record.put(board)?,
        Edit::SetServiceDispositionReview(record) => record.put(board)?,
        Edit::SetServiceEvidenceFreshness(record) => record.put(board)?,
        Edit::SetServiceSymptomReview(record) => record.put(board)?,
        Edit::SetServiceMeasurementCallout(callout) => callout.put(board)?,
        Edit::SetServiceRevisionApplicability(record) => record.put(board)?,
        Edit::SetIncidentIntake(record) => record.put(board)?,
        Edit::SetFailureModeCatalog(catalog) => catalog.put(board)?,
        Edit::SetFailureAttachment(attachment) => attachment.put(board)?,
        Edit::SetCorrectiveClosure(closure) => closure.put(board)?,
        Edit::SetCampaignComparison(comparison) => comparison.put(board)?,
        Edit::SetReferenceIndex(record) => record.put(board)?,
        Edit::SetResistanceQuery(query) => query.put(board)?,
        Edit::SetSearchProvenance(provenance) => provenance.put(board)?,
        Edit::SetDisclosureProfile(record) => record.put(board)?,
        Edit::SetControllerChangeRehearsal(record) => record.put(board)?,
        Edit::SetPowerRedesignRehearsal(record) => record.put(board)?,
        Edit::SetFlexAssemblyRehearsal(record) => record.put(board)?,
        Edit::SetPilotLotRehearsal(record) => record.put(board)?,
        Edit::SetFieldRecallRehearsal(record) => record.put(board)?,
        Edit::SetHistoricalReplay(record) => record.put(board)?,
        Edit::SetNativeRun(record) => record.put(board)?,
        Edit::SetSolverComparison(record) => record.put(board)?,
        Edit::SetFactoryHandoff(record) => record.put(board)?,
        Edit::SetReviewPseudonyms(map) => map.put(board)?,
        Edit::SetDisclosureAudit(audit) => audit.put(board)?,
        Edit::SetAttachmentRedaction(redaction) => redaction.put(board)?,
        Edit::SetReturnedReviewComment(comment) => comment.put(board)?,
        Edit::SetSearchConnectivity(query) => query.put(board)?,
        Edit::SetSavedReferenceQuery(query) => query.put(board)?,
        Edit::SetSampleCohort(record) => record.put(board)?,
        Edit::SetReliabilityCohortSelection(record) => record.put(board)?,
        Edit::SetOfflineArtifactManifest(record) => record.put(board)?,
        Edit::SetAccessibleReview(record) => record.put(board)?,
        Edit::AcceptAccessibleReviewDecision(record) => record.put(board)?,
        Edit::SetOfflineNoteMerge(record) => record.put(board)?,
        Edit::SetOfflinePortableLinks(record) => record.put(board)?,
        Edit::SetReliabilityStratifiedComparison(record) => record.put(board)?,
        Edit::SetReliabilityConfidenceBound(record) => record.put(board)?,
        Edit::SetReliabilityRateEstimate(record) => record.put(board)?,
        Edit::SetReliabilityExposureIntervals(record) => record.put(board)?,
        Edit::SetReliabilityCycleExposure(exposure) => exposure.put(board)?,
        Edit::SetReliabilityRateDenominator(denominator) => denominator.put(board)?,
        Edit::SetReliabilityObservations(observations) => observations.put(board)?,
        Edit::SetFailureRootCause(cause) => cause.put(board)?,
        Edit::SetServiceKit(kit) => kit.put(board)?,
        Edit::SetServiceProcedure(procedure) => procedure.put(board)?,
        Edit::SetSplitOrderCosting(costing) => costing.put(board)?,
        Edit::SetBoundaryScanOutputStates(states) => states.put(board)?,
        Edit::DefineBusRange(range) => range.put(board)?,
        Edit::DefineBusSliceConnection(slice) => slice.put(board)?,
        Edit::SetSparseBusMembers(members) => members.put(board)?,
        Edit::SetElectricalContractInstancePorts(ports) => ports.put(board)?,
        Edit::SetElectricalContractPorts(ports) => ports.put(board)?,
        Edit::SetElectricalContractPairs(pairs) => pairs.put(board)?,
        Edit::SetElectricalContractPowerBoundaries(boundaries) => boundaries.put(board)?,
        Edit::SetElectricalContractMembership(membership) => membership.put(board)?,
        Edit::SetElectricalContractSourceCardinality(cardinality) => cardinality.put(board)?,
        Edit::SetElectricalContractAliases(aliases) => aliases.put(board)?,
        Edit::SetElectricalContractOptionalPorts(ports) => ports.put(board)?,
        Edit::ApplyElectricalContractMigration(migration) => migration.put(board)?,
        Edit::SetElectricalContractBoardException(exception) => exception.put(board)?,
        Edit::DefineElectricalContract(contract) => contract.put(board)?,
        Edit::DefineSheetTemplate(template) => template.put(board)?,
        Edit::RenameSheetTemplate(template) => template.put(board)?,
        Edit::SetSheetTemplateChildren(children) => children.put(board)?,
        Edit::InstantiateSheetTemplate(instance) => instance.put(board)?,
        Edit::SetSheetTemplateSymbols(symbols) => symbols.put(board)?,
        Edit::SetSheetTemplateContactKeys(contacts) => contacts.put(board)?,
        Edit::DefineHarness(harness) => harness.put(board)?,
        Edit::SetHarnessTermination(termination) => termination.put(board)?,
        Edit::SetHarnessVariant(variant) => variant.put(board)?,
        Edit::SetSheetTemplateNets(nets) => nets.put(board)?,
        Edit::SetSheetTemplateBindings(bindings) => bindings.put(board)?,
        Edit::PinBlockVersion(pin) => pin.put(board)?,
        Edit::SetBlockIsolation(isolation) => isolation.put(board)?,
        Edit::ApplyBlockPortMigration(migration) => migration.put(board)?,
        Edit::SetBlockInstanceException(exception) => exception.put(board)?,
        Edit::SetBlockParameterMigration(migration) => migration.put(board)?,
        Edit::SetBlockPortMigration(migration) => migration.put(board)?,
        Edit::ApplyBlockUpgradeBatch(batch) => batch.put(board)?,
        Edit::SetBlockUpgradeBatch(batch) => batch.put(board)?,
        Edit::SetNestedUpgradePlan(plan) => plan.put(board)?,
        Edit::SetNestedBlockSelection(selection) => selection.put(board)?,
        Edit::SetSheetTemplateParameters(parameters) => parameters.put(board)?,
        Edit::SetSheetTemplatePins(pins) => pins.put(board)?,
        Edit::SetSheetTemplateNetClasses(rules) => rules.put(board)?,
        Edit::ProjectSheetTemplates => crate::schematic::project_templates(board)?,
        Edit::DetachSheetTemplate(detach) => detach.put(board)?,
        Edit::DeleteSheetTemplateInstance(instance) => instance.put(board)?,
        Edit::AddSchematicSheet { id, name } => crate::schematic::add_sheet(board, id, name)?,
        Edit::RenameSchematicSheet { id, name } => {
            crate::schematic::rename_sheet(board, &id, name)?
        }
        Edit::SetSchematicSheetParent { id, parent } => {
            crate::schematic::set_sheet_parent(board, &id, &parent)?
        }
        Edit::DeleteSchematicSheet { id } => crate::schematic::delete_sheet(board, &id)?,
        Edit::AssignSymbolSheet { id, sheet } => {
            crate::schematic::assign_symbol_sheet(board, &id, &sheet)?
        }
        Edit::SchematicPort {
            sheet,
            name,
            net,
            direction,
            voltage_domain,
        } => crate::schematic::put_port(board, sheet, name, net, direction, voltage_domain)?,
        Edit::DeclareLevelShifter {
            id,
            input_pin,
            output_pin,
            from_domain,
            to_domain,
        } => crate::schematic::declare_level_shifter(
            board,
            id,
            input_pin,
            output_pin,
            from_domain,
            to_domain,
        )?,
        Edit::BindSchematicPort {
            child_sheet,
            port_name,
        } => crate::schematic::bind_port(board, child_sheet, port_name)?,
        Edit::UnbindSchematicPort {
            child_sheet,
            port_name,
        } => crate::schematic::unbind_port(board, &child_sheet, &port_name)?,
        Edit::DeleteSchematicPort { sheet, name } => {
            crate::schematic::delete_port(board, &sheet, &name)?
        }
        Edit::SchematicPowerFlag { net, enabled } => {
            crate::schematic::power_flag(board, &net, enabled)?
        }
        Edit::DefineSymbol { id, name, pins } => crate::schematic::define(board, id, name, pins)?,
        Edit::MoveSymbol { id, at, rotation } => {
            crate::schematic::move_symbol(board, &id, at, rotation)?
        }
        Edit::SetBlockInstanceOrigin { instance, at } => {
            crate::schematic::set_block_instance_origin(board, instance, at)?
        }
        Edit::SetSchematicPinLabel { pin, label } => {
            crate::schematic::set_pin_label(board, pin, label)?
        }
        Edit::MoveLabel { pin, at } => crate::schematic::move_label(board, pin, at)?,
        Edit::NoConnect { pin, marked } => crate::schematic::no_connect(board, pin, marked)?,
        Edit::RenameComponentReference { from, to } => {
            crate::schematic::rename_component_reference(board, &from, &to)?
        }
        Edit::WaiveErcFinding {
            code,
            endpoint,
            reason,
            scope,
        } => crate::schematic::waive_erc_finding(board, code, endpoint, reason, scope)?,
        Edit::ConnectPins { net, pins } => {
            let pads = crate::schematic::pad_endpoints(board, pins)?;
            return edit_with_report(board, Edit::Connect { net, pads }, catalog);
        }
        Edit::DisconnectPins { net, pins } => {
            let pads = crate::schematic::pad_endpoints(board, pins)?;
            return edit_with_report(board, Edit::Disconnect { net, pads }, catalog);
        }
        Edit::Outline { min, max } => {
            board.outline = Some(Rect::from_mm(min, max)?);
            board.profile = None;
        }
        Edit::SetDielectrics { intervals } => crate::stackup::set_dielectrics(board, intervals)?,
        Edit::SetDielectricMaterial(material) => crate::stackup::set_material(board, material)?,
        Edit::RemoveDielectricMaterial { id } => crate::stackup::remove_material(board, &id)?,
        Edit::SetCopperThicknesses { layers } => crate::stackup::set_copper(board, layers)?,
        Edit::SetReferencePlanes { references } => {
            crate::stackup::set_reference_planes(board, references)?
        }
        Edit::AcknowledgeReference(input) => crate::stackup::acknowledge_reference(board, input)?,
        Edit::ClearPhysicalStackup => board.physical_stackup = None,
        Edit::SetPhysicalStackup(replacement) => replacement.put(board, catalog)?,
        Edit::SetCopperLayers { inner } => {
            if board.physical_stackup.is_some() && inner != board.inner_copper_layers {
                return Err("layer changes with a physical stackup require set_physical_stackup with replacement data".into());
            }
            Board::validate_copper_layers(&inner)?;
            if board.rule_regions.values().any(|region| {
                region
                    .layers
                    .iter()
                    .any(|layer| layer != "top" && layer != "bottom" && !inner.contains(layer))
            }) {
                return Err("cannot remove a copper layer referenced by a rule region".into());
            }
            crate::pad_geometry::validate_inner_layer_replacement(
                &inner,
                board
                    .components
                    .values()
                    .flat_map(|component| component.pads.values().map(|pad| &pad.layer_overrides)),
            )?;
            crate::pad_geometry::validate_inner_layer_replacement(
                &inner,
                board
                    .saved_footprints()
                    .flat_map(|fp| fp.pads.values().map(|pad| &pad.layer_overrides)),
            )?;
            board.check_track_layers(&inner)?;
            board.check_keepout_layers(&inner)?;
            board.check_via_spans(&inner)?;
            board.check_routing_via_spans(&inner)?;
            for pour in board.pour.iter().chain(board.pours.values()) {
                if pour
                    .inner_layer_name
                    .as_ref()
                    .is_some_and(|name| !inner.iter().any(|layer| layer == name))
                {
                    return Err("cannot remove an inner copper layer used by a copper pour".into());
                }
            }
            let update_pour = |pour: &mut crate::pour::Pour| {
                if let Some(name) = &pour.inner_layer_name {
                    let index = inner
                        .iter()
                        .position(|layer| layer == name)
                        .expect("validated inner pour layer");
                    pour.layer = crate::geometry::CopperLayer::Inner(index);
                }
            };
            if let Some(pour) = &mut board.pour {
                update_pour(pour);
            }
            for pour in board.pours.values_mut() {
                update_pour(pour);
            }
            board.inner_copper_layers = inner;
        }
        Edit::SetBoardThickness { thickness_mm } => {
            let thickness = um(thickness_mm)?;
            if !BOARD_THICKNESS_UM_RANGE.contains(&thickness) {
                return Err("board thickness must be between 0.1 and 10 mm".into());
            }
            if let Some(stack) = &board.physical_stackup {
                stack.validate_total(thickness)?;
            }
            board.thickness_um = (thickness != BOARD_THICKNESS_UM_DEFAULT).then_some(thickness);
        }
        Edit::DfmPreset { preset } => board.dfm_preset = preset,
        Edit::DfmRules { rules } => board.dfm_rules = rules.native()?,
        Edit::DfmDisposition { disposition } => crate::dfm::set_disposition(board, disposition)?,
        Edit::BoardProfile {
            outer,
            cutouts,
            outer_segments,
            cutout_segments,
        } => {
            let profile = match (outer, outer_segments) {
                (Some(outer), None) => crate::profile::Profile::from_mm(outer, cutouts)?,
                (None, Some(segments)) => {
                    crate::profile::Profile::from_mm_segments(segments, cutouts)?
                }
                _ => {
                    return Err(
                        "board_profile requires exactly one of outer or outer_segments".into(),
                    );
                }
            };
            let cutout_segments = cutout_segments
                .into_iter()
                .map(|contour| {
                    contour
                        .into_iter()
                        .map(crate::profile::SegmentInput::resolve)
                        .collect()
                })
                .collect::<Result<Vec<_>>>()?;
            let profile = profile.with_curved_cutouts(cutout_segments)?;
            board.outline = Some(profile.bounds());
            board.profile =
                (profile.outer_segments.is_some() || !profile.rectangle()).then_some(profile);
        }
        Edit::AddRoundedCutout {
            center,
            width,
            length,
            rotation,
        } => {
            let profile = if let Some(profile) = &board.profile {
                profile.clone()
            } else {
                let rect = board.outline.ok_or("rounded cutout requires an outline")?;
                let [x, y] = rect.min;
                let [u, v] = rect.max;
                crate::profile::Profile::new(
                    vec![[x, y], [u, y], [u, v], [x, v], [x, y]],
                    Vec::new(),
                )?
            };
            board.profile = Some(profile.with_rounded_cutout(center, width, length, rotation)?);
        }
        Edit::BoardSlot { id, slot } => {
            let slot = slot.resolve()?;
            unique(
                &mut board.holes,
                id,
                MechanicalHole {
                    at: slot.center,
                    diameter: slot.width,
                    drill_offset: None,
                    slot: Some(slot),
                },
            )?;
        }
        Edit::Hole {
            id,
            at,
            diameter,
            drill_offset,
        } => {
            let hole = MechanicalHole {
                at: point(at)?,
                diameter: size(diameter)?,
                drill_offset: drill_offset.map(point).transpose()?,
                slot: None,
            };
            hole.validate_slot()?;
            unique(&mut board.holes, id, hole)?;
        }
        Edit::SilkLine {
            id,
            side,
            from,
            to,
            width,
            replace,
        } => crate::silk::put_line(
            board,
            id,
            SilkLine {
                a: point(from)?,
                b: point(to)?,
                width: size(width)?,
                side,
            },
            replace,
        )?,
        Edit::SilkText(text) => text.put(board)?,
        Edit::DeleteSilk { id } => crate::silk::delete(board, &id)?,
        Edit::GenerateSilkRefs => {
            return Ok(EditReport {
                references: Some(crate::silk::generate(board)),
                ..EditReport::default()
            });
        }
        Edit::Keepout {
            id,
            min,
            max,
            polygon,
            restrictions,
            layers,
            replace,
        } => {
            if let Some(layers) = &layers {
                Keepout::validate_layers(layers, &board.inner_copper_layers, &restrictions)?;
            }
            let is_global_default = restrictions.is_default() && layers.is_none();
            let keepout = match (min, max, polygon) {
                (Some(min), Some(max), None) => {
                    let rect = Rect::from_mm(min, max)?;
                    if is_global_default {
                        Keepout::Rectangle(rect)
                    } else {
                        Keepout::RestrictedRectangle {
                            rect,
                            restrictions,
                            layers,
                        }
                    }
                }
                (None, None, Some(points)) => {
                    let polygon = Polygon::from_mm(points)?;
                    if is_global_default {
                        Keepout::Polygon(polygon)
                    } else {
                        Keepout::RestrictedPolygon {
                            polygon,
                            restrictions,
                            layers,
                        }
                    }
                }
                (Some(_), Some(_), Some(_)) => {
                    return Err("keepout accepts either min and max or polygon, not both".into());
                }
                _ => {
                    return Err(
                        "keepout requires min and max for a rectangle, or a polygon outline".into(),
                    );
                }
            };
            if replace {
                let existing = board
                    .keepouts
                    .get_mut(&id)
                    .ok_or_else(|| format!("unknown keepout {id}"))?;
                *existing = keepout;
            } else {
                unique(&mut board.keepouts, id, keepout)?;
            }
        }
        Edit::Footprint {
            id: name,
            revision,
            description,
            source,
            pads,
            pad_numbers,
            mechanical_pads,
            logical_pins,
            internal_shorts,
            testability,
            assembly,
            metadata,
            courtyard,
            courtyard_review_note,
            pin_one_marker,
            review_dimensions,
            mechanical_datum,
            insertion_vector,
            certificate_evidence,
        } => {
            let pads: BTreeMap<String, PadSpec> = pads
                .into_iter()
                .map(|(pin, pad)| {
                    id(&pin)?;
                    let a = point(pad.at)?;
                    let b = pad.end.map(point).transpose()?.unwrap_or(a);
                    let drill = pad.drill.map(size).transpose()?;
                    if drill.is_some() && a != b {
                        return Err("drilled pads must be circular".into());
                    }
                    let shape = pad.shape.map(crate::land::LandInput::resolve).transpose()?;
                    let diameter = match (shape.as_ref(), pad.diameter, pad.end) {
                        (Some(shape), None, None) => shape.width(),
                        (None, Some(diameter), _) => size(diameter)?,
                        _ => {
                            return Err(
                                "use either shape or diameter with an optional end for a pad"
                                    .into(),
                            );
                        }
                    };
                    let pad_id = format!("{name}.{pin}");
                    let apertures = pad.apertures.resolve(&pad_id)?;
                    crate::apertures::validate_land_settings(shape.as_ref(), apertures, &pad_id)?;
                    apertures.validate_mask(diameter, &pad_id)?;
                    let spec = PadSpec {
                        a,
                        b,
                        diameter,
                        drill,
                        drill_offset: pad.drill_offset.map(point).transpose()?,
                        shape,
                        slot: pad
                            .slot
                            .map(crate::pad_geometry::SlotInput::resolve)
                            .transpose()?,
                        opposite: None,
                        layer_overrides: Default::default(),
                        apertures,
                    };
                    spec.validate_slot()?;
                    spec.validate_drill_offset()?;
                    Ok((pin, spec))
                })
                .collect::<Result<_>>()?;
            let pin_one_marker = pin_one_marker.map(point).transpose()?;
            let review_dimensions = review_dimensions
                .into_iter()
                .map(|(name, dimension)| {
                    id(&name)?;
                    if dimension.label.trim().is_empty()
                        || dimension.label.len() > 128
                        || dimension.label.chars().any(char::is_control)
                    {
                        return Err(format!("invalid review dimension label for {name}").into());
                    }
                    Ok((
                        name,
                        FootprintDimension {
                            from: point(dimension.from)?,
                            to: point(dimension.to)?,
                            label: dimension.label,
                        },
                    ))
                })
                .collect::<Result<BTreeMap<_, _>>>()?;
            let mechanical_datum = mechanical_datum.map(point).transpose()?;
            if insertion_vector
                .is_some_and(|vector| !matches!(vector, [1, 0] | [-1, 0] | [0, 1] | [0, -1]))
            {
                return Err("package insertion vector must be a unit cardinal vector".into());
            }
            for (certificate, reference) in certificate_evidence.iter() {
                id(certificate)?;
                let lower = reference.to_ascii_lowercase();
                if reference.trim().is_empty()
                    || reference.len() > 512
                    || reference.chars().any(char::is_control)
                    || lower.starts_with("data:")
                    || lower.starts_with("file:")
                {
                    return Err(format!(
                        "invalid certificate evidence reference for {certificate}"
                    )
                    .into());
                }
            }
            if let Some(marker) = pin_one_marker {
                for (contact, pad) in &pads {
                    let half = pad.diameter / 2;
                    let min = [pad.a[0].min(pad.b[0]) - half, pad.a[1].min(pad.b[1]) - half];
                    let max = [pad.a[0].max(pad.b[0]) + half, pad.a[1].max(pad.b[1]) + half];
                    if (0..2).all(|axis| (min[axis]..=max[axis]).contains(&marker[axis])) {
                        return Err(format!(
                            "pin-one marker is inside solderable area of contact {contact}"
                        )
                        .into());
                    }
                }
            }
            for (pin, printed) in &pad_numbers {
                if !pads.contains_key(pin) {
                    return Err(format!(
                        "printed terminal label references unknown physical pad {pin}"
                    )
                    .into());
                }
                if printed.trim().is_empty() || printed.chars().any(char::is_control) {
                    return Err(
                        format!("invalid printed terminal label on physical pad {pin}").into(),
                    );
                }
            }
            for pad in &mechanical_pads {
                id(pad)?;
                if !pads.contains_key(pad) {
                    return Err(format!(
                        "mechanical contact references unknown physical pad {pad}"
                    )
                    .into());
                }
            }
            for contact in testability.keys() {
                id(contact)?;
                if !pads.contains_key(contact) {
                    return Err(format!(
                        "testability hint references unknown physical pad {contact}"
                    )
                    .into());
                }
            }
            if courtyard_review_note.as_ref().is_some_and(|note| {
                note.trim().is_empty() || note.chars().any(char::is_control) || note.len() > 512
            }) {
                return Err("courtyard review note must contain 1-512 printable bytes".into());
            }
            let mut assigned_contacts = BTreeSet::new();
            for (logical_pin, contacts) in &logical_pins {
                id(logical_pin)?;
                if contacts.len() < 2 {
                    return Err(format!(
                        "logical pin {logical_pin} must map to at least two physical contacts"
                    )
                    .into());
                }
                let mut unique_contacts = BTreeSet::new();
                for contact in contacts {
                    id(contact)?;
                    if !pads.contains_key(contact) {
                        return Err(format!(
                            "logical pin {logical_pin} references unknown physical pad {contact}"
                        )
                        .into());
                    }
                    if !unique_contacts.insert(contact) || !assigned_contacts.insert(contact) {
                        return Err(
                            format!("physical pad {contact} is mapped more than once").into()
                        );
                    }
                }
            }
            let mut internally_shortened = BTreeSet::new();
            for group in &internal_shorts {
                if group.len() < 2 {
                    return Err(
                        "an internal short group must contain at least two physical pads".into(),
                    );
                }
                let mut unique_group = BTreeSet::new();
                for contact in group {
                    id(contact)?;
                    if !pads.contains_key(contact) {
                        return Err(format!(
                            "internal short references unknown physical pad {contact}"
                        )
                        .into());
                    }
                    if !unique_group.insert(contact) || !internally_shortened.insert(contact) {
                        return Err(format!(
                            "physical pad {contact} appears in more than one internal short"
                        )
                        .into());
                    }
                }
            }
            let footprint = Footprint {
                id: name.clone(),
                revision,
                description,
                source,
                pads,
                assembly,
                metadata: metadata
                    .map(AssemblyMetadataInput::native)
                    .transpose()?
                    .unwrap_or_default(),
                geometry: FootprintGeometry {
                    pad_numbers,
                    mechanical_pads,
                    logical_pin_contacts: logical_pins,
                    internal_short_groups: internal_shorts,
                    contact_testability: testability,
                    courtyard: courtyard.map(RectInput::resolve).transpose()?,
                    courtyard_review_note,
                    pin_one_marker,
                    review_dimensions,
                    mechanical_datum,
                    insertion_vector,
                    certificate_evidence: *certificate_evidence,
                    ..FootprintGeometry::default()
                },
            };
            board.add_footprint(footprint, catalog)?;
        }
        Edit::AssemblyMetadata {
            id,
            metadata,
            clear,
        } => {
            let component = board
                .components
                .get_mut(&id)
                .ok_or_else(|| format!("unknown component {id}"))?;
            let metadata = metadata.native()?;
            if clear.iter().any(|field| metadata.has(*field)) {
                return Err("assembly metadata cannot set and clear the same field".into());
            }
            component.metadata = metadata;
            component.metadata_cleared = clear;
        }
        Edit::RecordSubstitutionDecision {
            id,
            original,
            selected,
            reason,
            sources,
            input_digest,
        } => {
            original.validate()?;
            selected.validate()?;
            let component = board
                .components
                .get_mut(&id)
                .ok_or_else(|| format!("unknown component {id}"))?;
            let selected_part = component.part.rsplit(':').next().unwrap_or(&component.part);
            if selected.part != selected_part || selected.revision != component.library_revision {
                return Err(
                    format!("selected substitution key does not match component {id}").into(),
                );
            }
            if reason.trim().is_empty()
                || reason.len() > 512
                || reason.chars().any(char::is_control)
            {
                return Err("substitution reason must contain 1-512 printable bytes".into());
            }
            if sources.is_empty()
                || sources.len() > 32
                || sources.iter().any(|source| {
                    source.document.trim().is_empty()
                        || source.document.len() > 1000
                        || source.document.chars().any(char::is_control)
                        || source
                            .revision
                            .as_ref()
                            .is_some_and(|value| value.trim().is_empty() || value.len() > 100)
                })
            {
                return Err("substitution decision requires valid source identities".into());
            }
            if input_digest.as_ref().is_some_and(|digest| {
                digest.len() != 64
                    || !digest
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            }) {
                return Err("substitution input digest must be a lowercase SHA-256 value".into());
            }
            component.substitution_decision = Some(SubstitutionDecision {
                original,
                selected,
                reason,
                sources,
                input_digest,
            });
        }
        Edit::FlipPlacementGroup { id, pivot_x_mm } => {
            crate::placement::groups::flip(board, &id, pivot_x_mm)?
        }
        Edit::RotatePlacementGroup {
            id,
            pivot,
            rotation,
        } => crate::placement::groups::rotate(board, &id, pivot, rotation)?,
        Edit::TranslatePlacementGroup { id, delta } => {
            crate::placement::groups::translate(board, &id, delta)?
        }
        Edit::DistributeCourtyards { members, axis } => {
            crate::placement::groups::distribute(board, &members, axis)?
        }
        Edit::AlignCourtyardEdge {
            members,
            anchor,
            edge,
        } => crate::placement::groups::align(board, &members, &anchor, edge)?,
        Edit::SetDecouplingProximity(input) => input.put(board)?,
        Edit::SetPlacementCorridor(input) => input.put(board)?,
        Edit::SetPlacementPadDistance(input) => input.put(board)?,
        Edit::SetConnectorPlacement(input) => input.put(board)?,
        Edit::SeedTemplatePlacement {
            source,
            target,
            delta,
        } => crate::placement::groups::seed_template(board, &source, &target, delta)?,
        Edit::SetPlacementGroup { id, members } => {
            crate::placement::groups::set(board, id, members)?
        }
        Edit::SpaceFootprints(spacing) => spacing.put(board)?,
        Edit::DispositionLayoutClearance {
            component,
            edge,
            reviewer_note,
        } => crate::placement::layout_review::record(board, component, edge, reviewer_note)?,
        Edit::MoveComponent(movement) => {
            return Ok(EditReport {
                changed_trace_segments: crate::placement::apply(board, &movement)?,
                ..EditReport::default()
            });
        }
        Edit::SetComponentLock { id, locked } => {
            if !board.components.contains_key(&id) {
                return Err(format!("unknown placed component {id}").into());
            }
            if locked {
                board.locked_components.insert(id);
            } else {
                board.locked_components.remove(&id);
            }
        }
        Edit::NetViaTenting { net, tenting } => {
            board.require_net(&net)?;
            if tenting.top && tenting.bottom {
                board.net_via_tenting.remove(&net);
            } else {
                board.net_via_tenting.insert(net, tenting);
            }
        }
        Edit::SetViaSpans { net, spans } => {
            board.require_net(&net)?;
            Board::validate_routing_via_spans(&spans, &board.inner_copper_layers)?;
            if spans.is_empty() {
                board.via_spans.remove(&net);
            } else {
                board.via_spans.insert(net, spans);
            }
        }
        Edit::ViaTenting { id, tenting } => {
            let via = board
                .vias
                .get_mut(&id)
                .ok_or_else(|| format!("unknown via/{id}"))?;
            tenting.validate(via, &id)?;
            via.tenting = tenting;
        }
        Edit::SetPadStack(input) => crate::pad_geometry::set_pad_stack(board, input)?,
        Edit::SetPasteExclusions { pad, exclusions } => {
            crate::apertures::stencil_grid::set_exclusions(board, pad, exclusions)?
        }
        Edit::SetPasteWindowGrid { pad, grid } => {
            crate::apertures::stencil_grid::set(board, pad, grid)?
        }
        Edit::PadApertures { pad, settings } => crate::apertures::set(board, &pad, settings)?,
        Edit::SetAssemblyVariantAlternate {
            variant,
            component,
            alternate,
        } => crate::fab::assembly::set_variant_alternate(board, variant, component, alternate)?,
        Edit::SetBottomPlacement { convention } => board.bottom_placement = convention,
        Edit::SetAssemblyDatum {
            name,
            at,
            x_axis_deg,
        } => {
            id(&name)?;
            if !matches!(x_axis_deg, 0 | 90 | 180 | 270) {
                return Err("assembly datum X axis must be 0, 90, 180, or 270 degrees".into());
            }
            board.assembly_datums.insert(name.clone(), point(at)?);
            if x_axis_deg == 0 {
                board.assembly_datum_x_axes_deg.remove(&name);
            } else {
                board
                    .assembly_datum_x_axes_deg
                    .insert(name.clone(), x_axis_deg);
            }
            board.assembly_datum = Some(name);
        }
        Edit::SelectAssemblyDatum { name } => {
            if let Some(name) = &name
                && !board.assembly_datums.contains_key(name)
            {
                return Err(format!("unknown assembly datum {name}").into());
            }
            board.assembly_datum = name;
        }
        Edit::SetAssemblyVariantValue {
            variant,
            component,
            value,
        } => crate::fab::assembly::set_variant_value(board, variant, component, value)?,
        Edit::AssemblyVariant { name, populate } => {
            crate::fab::assembly::Variant::put(board, name, populate)?;
        }
        Edit::AddComponent {
            id,
            part,
            library_revision,
        } => {
            if board.schematic.reserves_template_reference(&id) && !board.unplaced.contains_key(&id)
            {
                return Err(
                    format!("component reference {id} is reserved by a sheet template").into(),
                );
            }
            if board.components.contains_key(&id) {
                return Err(format!("duplicate identifier {id}").into());
            }
            board.footprint(&part, library_revision, catalog)?;
            unique(
                &mut board.unplaced,
                id,
                PartRef {
                    part,
                    library_revision,
                },
            )?;
        }
        Edit::PlaceComponent {
            id,
            at,
            rotation,
            side,
        } => {
            let part = board
                .unplaced
                .get(&id)
                .ok_or_else(|| format!("unknown unplaced component {id}"))?
                .clone();
            return edit_with_report(
                board,
                Edit::Place {
                    id,
                    part: part.part,
                    library_revision: part.library_revision,
                    at,
                    rotation,
                    side,
                },
                catalog,
            );
        }
        Edit::Place {
            id,
            part,
            library_revision,
            at,
            rotation,
            side,
        } => {
            if board.schematic.reserves_template_reference(&id) && !board.unplaced.contains_key(&id)
            {
                return Err(
                    format!("component reference {id} is reserved by a sheet template").into(),
                );
            }
            let at = point(at)?;
            let rotation_mdeg = crate::pad_geometry::orientation(rotation)?;
            let transform = ComponentTransform::from_mdeg(at, rotation_mdeg, side);
            if board.unplaced.get(&id).is_some_and(|saved| {
                saved.part != part || saved.library_revision != library_revision
            }) {
                return Err(format!("placement footprint differs from component {id}").into());
            }
            let footprint = board.footprint(&part, library_revision, catalog)?;
            let local_geometry = (rotation_mdeg % 90_000 != 0).then(|| ComponentLocalGeometry {
                pads: footprint
                    .pads
                    .iter()
                    .map(|(pin, pad)| {
                        (
                            pin.clone(),
                            Pad {
                                a: pad.a,
                                b: pad.b,
                                diameter: pad.diameter,
                                drill: pad.drill,
                                drill_offset: pad.drill_offset,
                                slot: pad.slot,
                                shape: pad.shape.clone(),
                                aperture_defaults: pad.apertures,
                                layer_overrides: pad.layer_overrides.clone(),
                                aperture_overrides: Default::default(),
                                side: if pad.opposite == Some(true) {
                                    Side::Bottom
                                } else {
                                    Side::Top
                                },
                            },
                        )
                    })
                    .collect(),
                holes: footprint
                    .geometry
                    .holes
                    .iter()
                    .enumerate()
                    .map(|(index, hole)| (format!("{id}.hole.{}", index + 1), hole.clone()))
                    .collect(),
                silk: footprint
                    .geometry
                    .silk
                    .iter()
                    .enumerate()
                    .map(|(index, line)| (format!("{id}.silk.{}", index + 1), line.clone()))
                    .collect(),
                silk_text: footprint
                    .geometry
                    .silk_text
                    .iter()
                    .enumerate()
                    .map(|(index, template)| {
                        let mut text = template.text.clone();
                        if template.reference {
                            text.text = id.clone();
                            text.reference = Some(id.clone());
                        }
                        (format!("{id}.text.{}", index + 1), text)
                    })
                    .collect(),
            });
            let pads = footprint
                .pads
                .into_iter()
                .map(|(pin, p)| {
                    Ok((
                        pin,
                        Pad {
                            a: transform.checked_point(p.a)?,
                            b: transform.checked_point(p.b)?,
                            diameter: p.diameter,
                            drill: p.drill,
                            drill_offset: p
                                .drill_offset
                                .map(|offset| transform.checked_offset(offset))
                                .transpose()?,
                            slot: p
                                .slot
                                .map(|mut slot| -> Result<_> {
                                    slot.center = transform.checked_point(slot.center)?;
                                    slot.rotation_mdeg = transform.placed_angle(slot.rotation_mdeg);
                                    Ok(slot)
                                })
                                .transpose()?,
                            shape: p.shape.map(|mut shape| {
                                shape.rotation_mdeg = transform.placed_angle(shape.rotation_mdeg);
                                shape
                            }),
                            aperture_defaults: p.apertures,
                            layer_overrides: crate::pad_geometry::place_layer_overrides(
                                &p.layer_overrides,
                                at,
                                rotation_mdeg,
                                side,
                            )?,
                            aperture_overrides: Default::default(),
                            side: if p.opposite == Some(true) {
                                side.other()
                            } else {
                                side
                            },
                        },
                    ))
                })
                .collect::<Result<BTreeMap<_, _>>>()?;
            for (pin, pad) in &pads {
                crate::pad_geometry::validate_saved_overrides(board, pad, &format!("{id}.{pin}"))?;
            }
            let holes = footprint
                .geometry
                .holes
                .into_iter()
                .enumerate()
                .map(|(index, hole)| {
                    let at = transform.checked_point(hole.at)?;
                    let hole = MechanicalHole {
                        at,
                        diameter: hole.diameter,
                        drill_offset: hole
                            .drill_offset
                            .map(|offset| transform.checked_offset(offset))
                            .transpose()?,
                        slot: hole.slot.map(|mut slot| {
                            slot.center = at;
                            slot.rotation_mdeg = transform.placed_angle(slot.rotation_mdeg);
                            slot
                        }),
                    };
                    hole.validate_slot()?;
                    Ok((format!("{id}.hole.{}", index + 1), hole))
                })
                .collect::<Result<Vec<_>>>()?;
            let silk = footprint
                .geometry
                .silk
                .into_iter()
                .enumerate()
                .map(|(index, line)| {
                    Ok((
                        format!("{id}.silk.{}", index + 1),
                        SilkLine {
                            a: transform.checked_point(line.a)?,
                            b: transform.checked_point(line.b)?,
                            width: line.width,
                            side: if line.side == Side::Top {
                                side
                            } else {
                                side.other()
                            },
                        },
                    ))
                })
                .collect::<Result<Vec<_>>>()?;
            let silk_text = footprint
                .geometry
                .silk_text
                .iter()
                .enumerate()
                .map(|(index, template)| {
                    let mut text = template.text.clone();
                    text.at = transform.checked_point(text.at)?;
                    text.side = if text.side == Side::Top {
                        side
                    } else {
                        side.other()
                    };
                    let angle = transform.placed_angle(
                        text.rotation_mdeg
                            .unwrap_or(i32::from(text.rotation) * 1000),
                    );
                    text.rotation = (angle / 1000) as i16;
                    text.rotation_mdeg = (angle % 90_000 != 0).then_some(angle);
                    if template.reference {
                        text.text = id.clone();
                        text.reference = Some(id.clone());
                    }
                    Ok((format!("{id}.text.{}", index + 1), text))
                })
                .collect::<Result<Vec<_>>>()?;
            unique(
                &mut board.components,
                id.clone(),
                Component {
                    part,
                    library_revision,
                    source: footprint.source,
                    mechanical_pads: footprint.geometry.mechanical_pads,
                    at,
                    rotation: 0,
                    rotation_mdeg: None,
                    side,
                    local_geometry,
                    pads,
                    metadata: AssemblyMetadata::default(),
                    metadata_cleared: BTreeSet::new(),
                    substitution_decision: None,
                },
            )?;
            board
                .components
                .get_mut(&id)
                .expect("placed component")
                .set_pose_rotation_mdeg(rotation_mdeg);
            board.unplaced.remove(&id);
            board.holes.extend(holes);
            board.silk.extend(silk);
            board.silk_text.extend(silk_text);
            crate::placement::validate_keepout_placement(board, &id)?;
        }
        Edit::Connect { net, pads } => {
            net_id(&net)?;
            if pads.is_empty() {
                return Err("connect requires pads".into());
            }
            for endpoint in &pads {
                board.require_endpoint(endpoint, catalog)?;
                if board
                    .nets
                    .iter()
                    .any(|(other, existing)| *other != net && existing.contains(endpoint))
                {
                    return Err(format!("pad {endpoint} already assigned to another net").into());
                }
            }
            let existing = board.nets.entry(net.clone()).or_default();
            let before = existing.len();
            existing.extend(pads);
            if existing.len() != before {
                board.mark_route_stale(&net);
            }
        }
        Edit::Disconnect { net, pads } => {
            board.require_net(&net)?;
            let existing = &board.nets[&net];
            if existing.iter().all(|pad| pads.contains(pad))
                && !crate::copper_lock::on_net(board, &net).is_empty()
            {
                return Err(format!("unlock copper on {net} before removing its net").into());
            }
            let existing = board
                .nets
                .get_mut(&net)
                .ok_or_else(|| format!("unknown net {net}"))?;
            if pads.is_empty() || pads.iter().any(|pad| !existing.contains(pad)) {
                return Err(format!("disconnect requires pads assigned to {net}").into());
            }
            if pads.iter().collect::<BTreeSet<_>>().len() == existing.len()
                && let Some((pair, _)) = board
                    .differential_pairs
                    .iter()
                    .find(|(_, pair)| pair.nets.contains(&net))
            {
                return Err(
                    format!("delete differential pair {pair} before removing net {net}").into(),
                );
            }
            for pad in pads {
                existing.remove(&pad);
            }
            if existing.is_empty() {
                board.nets.remove(&net);
                board.net_clearance_overrides.remove(&net);
                board.net_assignments.remove(&net);
                board.net_via_tenting.remove(&net);
                board.via_spans.remove(&net);
            }
            board.mark_route_stale(&net);
        }
        Edit::ClearRoute { net } => {
            return Ok(EditReport {
                clear: Some(crate::copper_lock::clear(board, net)?),
                ..EditReport::default()
            });
        }
        Edit::LockCopper { objects } => crate::copper_lock::set(board, objects, true)?,
        Edit::UnlockCopper { objects } => crate::copper_lock::set(board, objects, false)?,
        Edit::DeleteCopper { id } => crate::copper_lock::delete(board, &id)?,
        Edit::Track {
            id,
            net,
            side,
            from,
            to,
            width,
        } => board.add_track(
            id,
            net,
            TrackLayer::Outer { side },
            TrackInput {
                from,
                to,
                width,
                arc_mid: None,
            },
        )?,
        Edit::ArcTrack {
            id,
            net,
            side,
            from,
            mid,
            to,
            width,
        } => {
            board.add_track(
                id,
                net,
                TrackLayer::Outer { side },
                TrackInput {
                    from,
                    to,
                    width,
                    arc_mid: Some(mid),
                },
            )?;
        }
        Edit::InnerTrack {
            id,
            net,
            layer,
            from,
            to,
            width,
        } => board.add_track(
            id,
            net,
            TrackLayer::Inner { layer },
            TrackInput {
                from,
                to,
                width,
                arc_mid: None,
            },
        )?,
        Edit::InnerArcTrack {
            id,
            net,
            layer,
            from,
            mid,
            to,
            width,
        } => {
            board.add_track(
                id,
                net,
                TrackLayer::Inner { layer },
                TrackInput {
                    from,
                    to,
                    width,
                    arc_mid: Some(mid),
                },
            )?;
        }
        Edit::Via {
            id,
            net,
            at,
            diameter,
            drill,
            span,
        } => {
            board.require_net(&net)?;
            let diameter_um = size(diameter)?;
            let drill_um = size(drill)?;
            if let Some(capability) = board
                .physical_stackup
                .as_ref()
                .and_then(|stackup| stackup.via_capability_um.as_ref())
                && (!(capability.drill_min_um..=capability.drill_max_um).contains(&drill_um)
                    || !(capability.pad_min_um..=capability.pad_max_um).contains(&diameter_um))
            {
                return Err(
                    "via drill or pad is outside the selected fabrication profile capability range"
                        .into(),
                );
            }
            if let Some(span) = &span {
                span.indices(&board.inner_copper_layers)?;
            }
            let span = span.filter(|span| span.from != "top" || span.to != "bottom");
            if board.locked_copper.contains(&format!("via/{id}")) {
                return Err(format!("unlock via/{id} before replacing it").into());
            }
            board.automatic_copper.remove(&format!("via/{id}"));
            unique(
                &mut board.vias,
                id,
                Via {
                    at: point(at)?,
                    diameter: diameter_um,
                    drill: drill_um,
                    net,
                    span,
                    tenting: Default::default(),
                },
            )?;
        }
    }
    Ok(EditReport::default())
}
