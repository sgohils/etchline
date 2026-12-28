use super::Key;
use crate::model::{Board, Component, Footprint, Rect, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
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
    pub aperture_changes: Vec<String>,
    pub placement_impact: serde_json::Value,
    pub input_digest: String,
    pub catalog_drift: bool,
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
        let input_bytes = serde_json::to_vec(&(source, target))?;
        let input_digest = format!("{:x}", Sha256::digest(input_bytes));
        let catalog_drift = board
            .components
            .get(reference)
            .and_then(|component| component.substitution_decision.as_ref())
            .and_then(|decision| decision.input_digest.as_ref())
            .is_some_and(|saved| saved != &input_digest);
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
        let before_issues = serde_json::to_value(crate::placement::courtyards(board).issues)?;
        let mut candidate_board = board.clone();
        candidate_board.embed_library_part(target.clone())?;
        let after_issues = if let Some(component) = board.components.get(reference) {
            let source = source_part(board, reference)?.0;
            candidate_board
                .components
                .get_mut(reference)
                .expect("source component")
                .library_revision = target.key.revision;
            redraw(&mut candidate_board, reference, component, source, target)?;
            serde_json::to_value(crate::placement::courtyards(&candidate_board).issues)?
        } else {
            before_issues.clone()
        };
        let before_array = before_issues.as_array().cloned().unwrap_or_default();
        let after_array = after_issues.as_array().cloned().unwrap_or_default();
        let introduced: Vec<_> = after_array
            .iter()
            .filter(|issue| !before_array.contains(issue))
            .cloned()
            .collect();
        let aperture_changes = comparison
            .pads
            .iter()
            .filter(|change| {
                change
                    .fields
                    .iter()
                    .any(|field| matches!(field, super::PadField::Apertures))
            })
            .map(|change| change.name.clone())
            .collect();
        let mut assembly_conflicts = Vec::new();
        if let Some(component) = board.components.get(reference)
            && let Some(before) = world_courtyard_bounds(component, &source.footprint)?
            && let Some(after) = world_courtyard_bounds(component, &target.footprint)?
        {
            for (other_reference, other) in &board.components {
                if other_reference == reference {
                    continue;
                }
                let footprint =
                    board.footprint(&other.part, other.library_revision, crate::parts::get)?;
                if let Some(bounds) = world_courtyard_bounds(other, &footprint)?
                    && !bounds_overlap(before, bounds)
                    && bounds_overlap(after, bounds)
                {
                    assembly_conflicts.push(other_reference.clone());
                }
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
            aperture_changes,
            placement_impact: json!({"before_issues":before_issues,"after_issues":after_issues,
                "introduced_issues":introduced,"assembly_conflicts":assembly_conflicts,
                "assembly_conflict":!introduced.is_empty() || !assembly_conflicts.is_empty()}),
            input_digest,
            catalog_drift,
        })
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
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
    pub(crate) fn apply_upgrade(
        board: &mut Board,
        reference: &str,
        from: &Key,
        target: super::Part,
        pin_map: Option<&[PinMapping]>,
    ) -> Result<()> {
        let upgrade = Self::new(board, reference, &target, pin_map)?;
        if &upgrade.comparison.from != from || upgrade.comparison.to == *from {
            return Err(
                format!("{reference} needs a different pinned source and target revision").into(),
            );
        }
        if upgrade.component_locked {
            return Err(format!("unlock component {reference} before upgrading it").into());
        }
        if upgrade.pin_map_required && upgrade.pad_map.is_none() {
            return Err(format!("{reference} requires an explicit pin migration map").into());
        }
        if upgrade.comparison.compatibility == super::Compatibility::ElectricalReviewRequired {
            return Err(format!("{reference} requires electrical review before migrating").into());
        }
        if pin_map.is_some() && !upgrade.pin_map_required {
            return Err("pin maps apply to revisions with changed pin assignments".into());
        }
        if upgrade.pin_map_required && board.schematic.reserves_template_reference(reference) {
            return Err(
                format!("detach template component {reference} before remapping its pins").into(),
            );
        }
        if let Some(item) = upgrade
            .pad_movements
            .iter()
            .flat_map(|pad| &pad.copper)
            .min_by_key(|item| (!item.locked, item.object.as_str()))
        {
            let reason = if item.locked {
                "locked copper"
            } else {
                "attached copper"
            };
            return Err(format!("upgrade of {reference} affects {reason} {}", item.object).into());
        }
        let mut candidate = board.clone();
        candidate.drc_waivers.replace_component_pads(reference)?;
        let target_revision = target.key.revision;
        candidate.embed_library_part(target.clone())?;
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
        if (!upgrade.comparison.pads.is_empty() || upgrade.comparison.footprint_geometry_changed)
            && let Some(component) = board.components.get(reference)
        {
            let source = source_part(board, reference)?.0;
            redraw(&mut candidate, reference, component, source, &target)?;
        }
        if let Some(pads) = &upgrade.pad_map {
            let remap = |pad: String| {
                if let Some((part, name)) = pad.split_once('.')
                    && part == reference
                    && let Some(new) = pads.get(name)
                {
                    return format!("{reference}.{new}");
                }
                pad
            };
            for members in candidate.nets.values_mut() {
                *members = std::mem::take(members).into_iter().map(&remap).collect();
            }
            for pair in candidate.differential_pairs.values_mut() {
                if let Some(ends) = &mut pair.terminals {
                    for endpoint in [
                        &mut ends.start.positive,
                        &mut ends.start.negative,
                        &mut ends.goal.positive,
                        &mut ends.goal.negative,
                    ] {
                        *endpoint = remap(std::mem::take(endpoint));
                    }
                }
            }
        }
        if let Some(mapping) = pin_map {
            candidate
                .schematic
                .remap_pin_annotations(reference, mapping)?;
        }
        for pad in candidate.nets.values().flatten() {
            candidate.require_endpoint(pad, crate::parts::get)?;
        }
        candidate.validate_pairs()?;
        if !upgrade.pad_movements.is_empty() || upgrade.comparison.footprint_geometry_changed {
            crate::route_edit::routing_edit_check(board, &candidate)?;
        }
        candidate.schematic.validate(&candidate)?;
        *board = candidate;
        Ok(())
    }
}

fn world_courtyard_bounds(component: &Component, footprint: &Footprint) -> Result<Option<Rect>> {
    let Some(rect) = footprint.geometry.courtyard else {
        return Ok(None);
    };
    let transform = crate::model::ComponentTransform::from_component(component);
    let points = [
        rect.min,
        [rect.min[0], rect.max[1]],
        [rect.max[0], rect.min[1]],
        rect.max,
    ]
    .into_iter()
    .map(|point| transform.checked_point(point))
    .collect::<Result<Vec<_>>>()?;
    Ok(Some(Rect {
        min: std::array::from_fn(|axis| points.iter().map(|point| point[axis]).min().unwrap()),
        max: std::array::from_fn(|axis| points.iter().map(|point| point[axis]).max().unwrap()),
    }))
}

fn bounds_overlap(first: Rect, second: Rect) -> bool {
    (0..2).all(|axis| first.min[axis] < second.max[axis] && second.min[axis] < first.max[axis])
}

fn redraw(
    board: &mut Board,
    reference: &str,
    old: &crate::model::Component,
    source: &super::Part,
    target: &super::Part,
) -> Result<()> {
    use crate::model::{Edit, edit};
    let place = |revision| Edit::Place {
        id: reference.into(),
        part: old.part.clone(),
        library_revision: revision,
        at: old.at.map(|coordinate| f64::from(coordinate) / 1000.0),
        rotation: f64::from(old.rotation_mdeg.unwrap_or(i32::from(old.rotation) * 1000)) / 1000.0,
        side: old.side,
    };
    let generate = |revision| -> Result<Board> {
        let mut generated = Board {
            library: board.library.clone(),
            inner_copper_layers: board.inner_copper_layers.clone(),
            ..Board::default()
        };
        edit(&mut generated, place(revision), crate::parts::get)?;
        Ok(generated)
    };
    let baseline = generate(source.key.revision)?;
    let mut replacement = generate(target.key.revision)?;
    let mut placed = replacement
        .components
        .remove(reference)
        .expect("generated component");
    for (name, pad) in &old.pads {
        let previous = &baseline.components[reference].pads[name];
        if !pad.aperture_overrides.is_empty() {
            let updated = placed.pads.get_mut(name).ok_or_else(|| {
                format!("resolve aperture settings on removed pad {reference}.{name}")
            })?;
            updated.aperture_overrides = pad.aperture_overrides;
            if let Some(local) = &mut placed.local_geometry {
                local.pads.get_mut(name).unwrap().aperture_overrides = pad.aperture_overrides;
            }
        }
        if previous.layer_overrides != pad.layer_overrides {
            return Err(format!(
                "resolve local copper-layer overrides on {reference}.{name} before upgrading"
            )
            .into());
        }
    }
    placed.metadata = old.metadata.clone();
    placed.metadata_cleared = old.metadata_cleared.clone();
    replace_generated(&mut board.holes, &baseline.holes, replacement.holes)?;
    replace_generated(&mut board.silk, &baseline.silk, replacement.silk)?;
    replace_generated(
        &mut board.silk_text,
        &baseline.silk_text,
        replacement.silk_text,
    )?;
    board.components.insert(reference.into(), placed);
    crate::placement::validate_keepout_placement(board, reference)
}

fn replace_generated<T: PartialEq>(
    items: &mut BTreeMap<String, T>,
    before: &BTreeMap<String, T>,
    mut after: BTreeMap<String, T>,
) -> Result<()> {
    let keys: BTreeSet<_> = before.keys().chain(after.keys()).cloned().collect();
    for key in keys {
        if before.get(&key) == after.get(&key) {
            continue;
        }
        if items.get(&key) != before.get(&key) {
            return Err(
                format!("resolve local edits to footprint asset {key} before upgrading").into(),
            );
        }
        if let Some(item) = after.remove(&key) {
            items.insert(key, item);
        } else {
            items.remove(&key);
        }
    }
    Ok(())
}
