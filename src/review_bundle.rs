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

    pub(crate) fn drawing_bundle(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<(serde_json::Value, BTreeMap<String, String>)> {
        let profile = self
            .profiles
            .get(name)
            .ok_or_else(|| format!("unknown selective disclosure profile {name:?}"))?;
        let items = crate::geometry::items(board);
        let fills = crate::pour::FillSnapshot::evaluate(board, &items);
        let frame = crate::fab::Frame::new(board.outline);
        let count = board.copper_layer_names().count();
        let mut drawings = Vec::new();
        let mut files = BTreeMap::new();
        for (index, layer_name) in board.copper_layer_names().enumerate() {
            if !profile.approved_layers.contains(layer_name) {
                continue;
            }
            let ordinal = index + 1;
            let layer = crate::geometry::CopperLayer::at(index, count);
            let file = format!("drawing-L{ordinal}.gbr");
            files.insert(
                file.clone(),
                crate::fab::gerber::copper_layer(
                    board,
                    &items,
                    frame,
                    layer,
                    ordinal,
                    fills.on_copper_layer(layer),
                )?,
            );
            drawings.push(serde_json::json!({"layer":layer_name,"file":file}));
        }
        let report = serde_json::json!({
            "revision":revision,"profile_id":name,"recipient":profile.recipient,
            "drawings":drawings,"outcome":"approved_drawings_resolved",
        });
        Ok((report, files))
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
