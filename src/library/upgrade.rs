use super::Key;
use crate::model::{Board, Result};
use serde::Serialize;
use std::collections::BTreeMap;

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
