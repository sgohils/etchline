use super::{Catalog, Key, Part};
use crate::model::Result;
use crate::schematic::Pin;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Serialize)]
pub struct RevisionComparison {
    pub from: Key,
    pub to: Key,
    pub symbol_presentation_changed: bool,
    pub pins: Vec<PinChange>,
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

impl Catalog {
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
        Self {
            from: before.key.clone(),
            to: after.key.clone(),
            symbol_presentation_changed: before.symbol.name != after.symbol.name
                || before.symbol.artwork != after.symbol.artwork,
            pins: numbers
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
                .collect(),
        }
    }
}
