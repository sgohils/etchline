//! Board-local approval profiles for external review drawings.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReviewBundle {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    profiles: BTreeMap<String, DisclosureProfile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DisclosureProfile {
    recipient: String,
    approved_layers: BTreeSet<String>,
}

impl DisclosureProfile {
    fn validate(&self, board: &Board) -> Result<()> {
        id(&self.recipient)?;
        if self.approved_layers.is_empty() {
            return Err(
                "a disclosure profile requires at least one approved copper drawing layer".into(),
            );
        }
        for layer in &self.approved_layers {
            if !board
                .copper_layer_names()
                .any(|available| available == layer)
            {
                return Err(format!("unknown approved copper layer {layer:?}").into());
            }
        }
        Ok(())
    }
}

impl ReviewBundle {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_profiles()
    }

    pub(crate) fn has_profiles(&self) -> bool {
        !self.profiles.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, record) in &self.profiles {
            id(name)?;
            record.validate(board)?;
        }
        Ok(())
    }
}

/// Record the approved drawing layers for a review recipient.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDisclosureProfile {
    id: String,
    record: DisclosureProfile,
}

impl SetDisclosureProfile {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate(board)?;
        board.review_bundle.profiles.insert(self.id, self.record);
        Ok(())
    }
}
