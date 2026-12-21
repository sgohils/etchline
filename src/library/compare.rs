use super::{Catalog, Key, Lifecycle, Model, Part};
use crate::model::{Footprint, PadSpec, Result};
use crate::schematic::Pin;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Serialize)]
pub struct RevisionComparison {
    pub from: Key,
    pub to: Key,
    pub symbol_presentation_changed: bool,
    pub pins: Vec<PinChange>,
    pub pads: Vec<PadChange>,
    pub pin_mapping_permutations: Vec<Vec<String>>,
    pub footprint_geometry_changed: bool,
    pub assembly_type_changed: bool,
    pub model: Option<ModelChange>,
    pub metadata_changed: bool,
    pub compatibility: Compatibility,
}

#[derive(Debug, Serialize)]
pub struct InventoryChange {
    pub status: InventoryStatus,
    pub key: Key,
    pub changed_fields: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InventoryStatus {
    Added,
    Retired,
    Substituted,
    Modified,
}

#[derive(Debug, Serialize)]
pub struct PinChange {
    pub number: String,
    pub before: Option<Pin>,
    pub after: Option<Pin>,
    pub position_changed: bool,
    pub label_changed: bool,
    pub mapping_changed: bool,
    pub electrical_changed: bool,
}

#[derive(Debug, Serialize)]
pub struct PadChange {
    pub name: String,
    pub before: Option<PadSpec>,
    pub after: Option<PadSpec>,
    pub fields: Vec<PadField>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PadField {
    Position,
    Copper,
    Drill,
    Side,
    Apertures,
    LayerOverrides,
}

#[derive(Debug, Serialize)]
pub struct ModelChange {
    pub before: Option<Model>,
    pub after: Option<Model>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Compatibility {
    Identical,
    MetadataOnly,
    PresentationOnly,
    FootprintReviewRequired,
    ElectricalReviewRequired,
    PinMigrationRequired,
}

fn compare_pads(before: &Footprint, after: &Footprint) -> Vec<PadChange> {
    let names: BTreeSet<_> = before.pads.keys().chain(after.pads.keys()).collect();
    names
        .into_iter()
        .filter_map(|name| {
            let old = before.pads.get(name);
            let new = after.pads.get(name);
            if old == new {
                return None;
            }
            let mut fields = Vec::new();
            if let Some((old, new)) = old.zip(new) {
                if old.a != new.a || old.b != new.b {
                    fields.push(PadField::Position);
                }
                if old.diameter != new.diameter || old.shape != new.shape {
                    fields.push(PadField::Copper);
                }
                if old.drill != new.drill
                    || old.drill_offset != new.drill_offset
                    || old.slot != new.slot
                {
                    fields.push(PadField::Drill);
                }
                if old.opposite != new.opposite {
                    fields.push(PadField::Side);
                }
                if old.apertures != new.apertures {
                    fields.push(PadField::Apertures);
                }
                if old.layer_overrides != new.layer_overrides {
                    fields.push(PadField::LayerOverrides);
                }
            }
            Some(PadChange {
                name: name.clone(),
                before: old.cloned(),
                after: new.cloned(),
                fields,
            })
        })
        .collect()
}

fn mapping_permutations(pins: &[PinChange]) -> Vec<Vec<String>> {
    let mut changes = BTreeMap::new();
    for change in pins.iter().filter(|pin| pin.mapping_changed) {
        let old = change.before.as_ref().and_then(|pin| pin.pad.as_deref());
        let new = change.after.as_ref().and_then(|pin| pin.pad.as_deref());
        if let Some((old, new)) = old.zip(new) {
            changes.insert(old, (new, change.number.as_str()));
        }
    }
    let mut permutations = Vec::new();
    while let Some((start, _)) = changes.first_key_value() {
        let start = *start;
        let mut current = start;
        let mut pins = Vec::new();
        while let Some((next, pin)) = changes.remove(current) {
            pins.push(pin.to_owned());
            current = next;
        }
        if current == start {
            permutations.push(pins);
        }
    }
    permutations
}

impl Catalog {
    /// Compares exact revision identities across two offline inventories.
    pub fn compare_inventory(&self, other: &Catalog) -> Vec<InventoryChange> {
        let before: BTreeMap<_, _> = self.parts.iter().map(|part| (&part.key, part)).collect();
        let after: BTreeMap<_, _> = other.parts.iter().map(|part| (&part.key, part)).collect();
        let keys: BTreeSet<_> = before.keys().chain(after.keys()).copied().collect();
        keys.into_iter()
            .filter_map(|key| match (before.get(key), after.get(key)) {
                (None, Some(_)) => Some(InventoryChange {
                    status: InventoryStatus::Added,
                    key: key.clone(),
                    changed_fields: vec!["revision".into()],
                }),
                (Some(_), None) => Some(InventoryChange {
                    status: InventoryStatus::Retired,
                    key: key.clone(),
                    changed_fields: vec!["revision_removed".into()],
                }),
                (Some(old), Some(new)) if old == new => None,
                (Some(old), Some(new))
                    if old.metadata.lifecycle != new.metadata.lifecycle
                        && new.metadata.lifecycle != Lifecycle::Active =>
                {
                    Some(InventoryChange {
                        status: InventoryStatus::Retired,
                        key: key.clone(),
                        changed_fields: vec!["lifecycle".into()],
                    })
                }
                (Some(old), Some(new))
                    if old.metadata.replacements != new.metadata.replacements =>
                {
                    Some(InventoryChange {
                        status: InventoryStatus::Substituted,
                        key: key.clone(),
                        changed_fields: vec!["replacements".into()],
                    })
                }
                (Some(_), Some(_)) => Some(InventoryChange {
                    status: InventoryStatus::Modified,
                    key: key.clone(),
                    changed_fields: vec!["part_data".into()],
                }),
                (None, None) => None,
            })
            .collect()
    }

    pub fn compare(&self, from: &Key, to: &Key) -> Result<RevisionComparison> {
        from.validate()?;
        to.validate()?;
        if from.namespace != to.namespace || from.part != to.part {
            return Err("part comparison requires revisions of the same qualified part".into());
        }
        let before = Self::resolve(std::iter::once((0, self)), from)?;
        let after = Self::resolve(std::iter::once((0, self)), to)?;
        Ok(RevisionComparison::between(before, after))
    }
}

impl RevisionComparison {
    pub(crate) fn between(before: &Part, after: &Part) -> Self {
        let pins = |part: &Part| {
            part.symbol
                .pins
                .iter()
                .map(|pin| (pin.number.clone(), pin.clone()))
                .collect::<BTreeMap<_, _>>()
        };
        let old = pins(before);
        let new = pins(after);
        let numbers: BTreeSet<_> = old.keys().chain(new.keys()).collect();
        let pins: Vec<_> = numbers
            .into_iter()
            .filter_map(|number| {
                let before = old.get(number);
                let after = new.get(number);
                if before == after {
                    return None;
                }
                Some(PinChange {
                    number: number.clone(),
                    before: before.cloned(),
                    after: after.cloned(),
                    position_changed: before.zip(after).is_some_and(|(a, b)| a.at != b.at),
                    label_changed: before.zip(after).is_some_and(|(a, b)| a.label != b.label),
                    mapping_changed: before.and_then(|pin| pin.pad.as_ref())
                        != after.and_then(|pin| pin.pad.as_ref()),
                    electrical_changed: before
                        .zip(after)
                        .is_none_or(|(a, b)| a.kind != b.kind || a.required != b.required),
                })
            })
            .collect();
        let pads = compare_pads(&before.footprint, &after.footprint);
        let footprint_geometry_changed = before.footprint.geometry != after.footprint.geometry;
        let assembly_type_changed = before.footprint.assembly != after.footprint.assembly;
        let symbol_presentation_changed = before.symbol.name != after.symbol.name
            || before.symbol.artwork != after.symbol.artwork;
        let metadata_changed = before.metadata != after.metadata
            || before.footprint.metadata != after.footprint.metadata
            || before.footprint.description != after.footprint.description
            || before.footprint.source != after.footprint.source;
        let compatibility = if pins
            .iter()
            .any(|pin| pin.mapping_changed || pin.before.is_none() || pin.after.is_none())
        {
            Compatibility::PinMigrationRequired
        } else if pins.iter().any(|pin| pin.electrical_changed)
            || before.metadata.electrical != after.metadata.electrical
        {
            Compatibility::ElectricalReviewRequired
        } else if !pads.is_empty() || footprint_geometry_changed || assembly_type_changed {
            Compatibility::FootprintReviewRequired
        } else if !pins.is_empty() || symbol_presentation_changed || before.model != after.model {
            Compatibility::PresentationOnly
        } else if metadata_changed {
            Compatibility::MetadataOnly
        } else {
            Compatibility::Identical
        };

        Self {
            pads,
            footprint_geometry_changed,
            assembly_type_changed,
            metadata_changed,
            compatibility,
            model: (before.model != after.model).then(|| ModelChange {
                before: before.model.clone(),
                after: after.model.clone(),
            }),
            from: before.key.clone(),
            to: after.key.clone(),
            symbol_presentation_changed,
            pin_mapping_permutations: mapping_permutations(&pins),
            pins,
        }
    }
}
