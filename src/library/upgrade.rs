use super::Key;
use crate::model::{Board, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Consumer {
    pub reference: String,
    pub state: ConsumerState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_ref: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConsumerState {
    Placed,
    Unplaced,
    SchematicOnly,
}

impl Board {
    pub fn library_consumers(&self, key: &Key) -> Result<Vec<Consumer>> {
        key.validate()?;
        let qualified = key.qualified();
        let matches = |part: &str, revision| part == qualified && revision == key.revision;
        let mut consumers = BTreeMap::new();
        let placed = self.components.iter().filter_map(|(reference, part)| {
            matches(&part.part, part.library_revision).then_some((reference, ConsumerState::Placed))
        });
        let unplaced = self.unplaced.iter().filter_map(|(reference, part)| {
            matches(&part.part, part.library_revision)
                .then_some((reference, ConsumerState::Unplaced))
        });
        for (reference, state) in placed.chain(unplaced) {
            consumers.insert(
                reference.clone(),
                Consumer {
                    reference: reference.clone(),
                    state,
                    template_path: None,
                    local_ref: None,
                },
            );
        }
        for symbol in self.schematic.expanded_template_symbols()? {
            if !matches(&symbol.part, symbol.library_revision) {
                continue;
            }
            let reference = self
                .schematic
                .template_reference(&symbol.path, &symbol.local_ref)
                .ok_or_else(|| {
                    format!(
                        "missing schematic reference for {}/{}",
                        symbol.path, symbol.local_ref
                    )
                })?;
            let consumer = consumers
                .entry(reference.to_owned())
                .or_insert_with(|| Consumer {
                    reference: reference.into(),
                    state: ConsumerState::SchematicOnly,
                    template_path: None,
                    local_ref: None,
                });
            consumer.template_path = Some(symbol.path);
            consumer.local_ref = Some(symbol.local_ref);
        }
        Ok(consumers.into_values().collect())
    }
}

#[derive(Debug, Serialize)]
pub struct UpgradePreview {
    pub reference: String,
    pub state: ConsumerState,
    pub component_locked: bool,
    pub comparison: super::RevisionComparison,
    pub pin_map_required: bool,
    pub pad_map: Option<BTreeMap<String, String>>,
    pub pad_movements: Vec<PadMovement>,
}

#[derive(Debug, Serialize)]
pub struct PadMovement {
    pub pad: String,
    pub before_um: Option<crate::model::Point>,
    pub after_um: Option<crate::model::Point>,
    pub copper: Vec<CopperImpact>,
}

#[derive(Debug, Serialize)]
pub struct CopperImpact {
    pub object: String,
    pub net: String,
    pub locked: bool,
}

fn source_part<'a>(board: &'a Board, reference: &str) -> Result<(&'a super::Part, ConsumerState)> {
    let (part, revision, state) = if let Some(component) = board.components.get(reference) {
        (
            &component.part,
            component.library_revision,
            ConsumerState::Placed,
        )
    } else if let Some(component) = board.unplaced.get(reference) {
        (
            &component.part,
            component.library_revision,
            ConsumerState::Unplaced,
        )
    } else {
        let symbol = board
            .schematic
            .expanded_template_symbols()?
            .into_iter()
            .find(|symbol| {
                board
                    .schematic
                    .template_reference(&symbol.path, &symbol.local_ref)
                    == Some(reference)
            })
            .ok_or_else(|| format!("unknown component {reference}"))?;
        let part = board
            .library_part(&symbol.part, symbol.library_revision)
            .ok_or_else(|| {
                format!("component {reference} has no pinned external library revision")
            })?;
        return Ok((part, ConsumerState::SchematicOnly));
    };
    let part = board
        .library_part(part, revision)
        .ok_or_else(|| format!("component {reference} has no pinned external library revision"))?;
    Ok((part, state))
}

impl UpgradePreview {
    pub(crate) fn new(
        board: &Board,
        reference: &str,
        target: &super::Part,
        pin_map: Option<&[PinMapping]>,
    ) -> Result<Self> {
        let (source, state) = source_part(board, reference)?;
        if source.key.namespace != target.key.namespace || source.key.part != target.key.part {
            return Err(format!(
                "upgrade target {} differs from the pinned part {}",
                target.key, source.key
            )
            .into());
        }
        let comparison = super::RevisionComparison::between(source, target);
        let pin_map_required =
            comparison.compatibility == super::Compatibility::PinMigrationRequired;
        let pad_map = pin_map
            .map(|mapping| validated_pad_map(board, reference, source, target, mapping))
            .transpose()?;
        let mut pad_movements = Vec::new();
        if let Some(component) = board.components.get(reference) {
            let transform = crate::model::ComponentTransform::from_component(component);
            let items = crate::geometry::items(board);
            let mut affected = std::collections::BTreeSet::new();
            affected.extend(comparison.pads.iter().map(|pad| pad.name.as_str()));
            affected.extend(
                pad_map
                    .iter()
                    .flat_map(|items| items.iter())
                    .filter(|(old, new)| old != new)
                    .map(|(old, _)| old.as_str()),
            );
            affected.extend(
                comparison
                    .pins
                    .iter()
                    .filter(|pin| pin.mapping_changed)
                    .filter_map(|pin| pin.before.as_ref()?.pad.as_deref()),
            );
            for pad in affected {
                let before_um = component.pads.get(pad).map(|pad| pad.a);
                let after_um = target
                    .footprint
                    .pads
                    .get(pad)
                    .map(|pad| transform.checked_point(pad.a))
                    .transpose()?;
                let endpoint = format!("{reference}.{pad}");
                let mut copper = BTreeMap::new();
                if let Some(land) = items.iter().find(|item| item.id == endpoint) {
                    for item in &items {
                        if let Some(net) = item.net
                            && land.net_identity.is_some()
                            && item.net_identity == land.net_identity
                            && (item.id.starts_with("track/") || item.id.starts_with("via/"))
                            && land.touches(item)
                        {
                            copper.entry(&item.id).or_insert(CopperImpact {
                                object: item.id.clone(),
                                net: net.into(),
                                locked: board.locked_copper.contains(&item.id),
                            });
                        }
                    }
                }
                pad_movements.push(PadMovement {
                    pad: pad.into(),
                    before_um,
                    after_um,
                    copper: copper.into_values().collect(),
                });
            }
        }
        Ok(Self {
            reference: reference.into(),
            state,
            component_locked: board.locked_components.contains(reference),
            comparison,
            pin_map_required,
            pad_map,
            pad_movements,
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinMapping {
    pub from: String,
    pub to: Option<String>,
}

fn validated_pad_map(
    board: &Board,
    reference: &str,
    source: &super::Part,
    target: &super::Part,
    entries: &[PinMapping],
) -> Result<BTreeMap<String, String>> {
    let mut mapped_sources = BTreeSet::new();
    let mut mapped_targets = BTreeSet::new();
    let mut pads = BTreeMap::new();
    for entry in entries {
        let old = source
            .symbol
            .pins
            .iter()
            .find(|pin| pin.number == entry.from)
            .ok_or_else(|| format!("unknown source pin {}", entry.from))?;
        if !mapped_sources.insert(entry.from.as_str()) {
            return Err(format!("source pin {} is mapped twice", entry.from).into());
        }
        let new = entry
            .to
            .as_ref()
            .map(|number| {
                if !mapped_targets.insert(number) {
                    return Err(format!("multiple source pins map to target pin {number}").into());
                }
                let pin = target
                    .symbol
                    .pins
                    .iter()
                    .find(|pin| pin.number == *number)
                    .ok_or_else(|| format!("unknown target pin {number}"))?;
                if old.kind != pin.kind || old.required != pin.required {
                    return Err(format!(
                        "pin {} and target pin {number} have different electrical roles",
                        old.number
                    )
                    .into());
                }
                Ok::<_, Box<dyn std::error::Error>>(pin)
            })
            .transpose()?;
        if let Some(old_pad) = &old.pad {
            if let Some(new_pad) = new.and_then(|pin| pin.pad.as_ref()) {
                if pads.insert(old_pad.clone(), new_pad.clone()).is_some() {
                    return Err(format!("ambiguous migration for source pad {old_pad}").into());
                }
            } else {
                let endpoint = format!("{reference}.{old_pad}");
                if board
                    .nets
                    .values()
                    .any(|members| members.contains(&endpoint))
                {
                    return Err(format!("cannot drop connected pad {endpoint}").into());
                }
            }
        }
    }
    for pin in &source.symbol.pins {
        if !mapped_sources.contains(pin.number.as_str()) {
            return Err(format!("missing explicit migration for source pin {}", pin.number).into());
        }
    }
    Ok(pads)
}

impl UpgradePreview {
    pub(crate) fn apply_metadata(
        board: &mut Board,
        reference: &str,
        from: &Key,
        target: super::Part,
    ) -> Result<()> {
        let upgrade = Self::new(board, reference, &target, None)?;
        if &upgrade.comparison.from != from || upgrade.comparison.to == *from {
            return Err(
                format!("{reference} needs a different pinned source and target revision").into(),
            );
        }
        if upgrade.component_locked {
            return Err(format!("unlock component {reference} before upgrading it").into());
        }
        if !matches!(
            upgrade.comparison.compatibility,
            super::Compatibility::Identical | super::Compatibility::MetadataOnly
        ) {
            return Err(format!("{reference} requires footprint or electrical review").into());
        }
        let mut candidate = board.clone();
        let target_revision = target.key.revision;
        candidate.embed_library_part(target)?;
        candidate.schematic.revise_template_parts(
            &BTreeSet::from([reference]),
            from,
            target_revision,
        )?;
        if let Some(component) = candidate.components.get_mut(reference) {
            component.library_revision = target_revision;
        } else if let Some(component) = candidate.unplaced.get_mut(reference) {
            component.library_revision = target_revision;
        }
        candidate.schematic.validate(&candidate)?;
        *board = candidate;
        Ok(())
    }
}
