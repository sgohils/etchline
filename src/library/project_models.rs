use super::Model;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImportedModels {
    attachments: BTreeMap<String, Vec<Attachment>>,
    assets: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Attachment {
    model: Model,
    #[serde(default, skip_serializing_if = "ModelTransform::is_identity")]
    transform: ModelTransform,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ModelTransform {
    pub(crate) offset_um: [i32; 3],
}

impl ModelTransform {
    fn is_identity(&self) -> bool {
        *self == Self::default()
    }
}

impl ImportedModels {
    pub(crate) fn is_empty(&self) -> bool {
        self.attachments.is_empty() && self.assets.is_empty()
    }

    pub(crate) fn attach(
        &mut self,
        reference: &str,
        model: Model,
        text: String,
        transform: ModelTransform,
    ) {
        self.assets.entry(model.sha256.clone()).or_insert(text);
        self.attachments
            .entry(reference.into())
            .or_default()
            .push(Attachment { model, transform });
    }
}

impl ImportedModels {
    pub(crate) fn validate(&self, board: &crate::model::Board) -> crate::model::Result<()> {
        if self.assets.len() > 128
            || self
                .assets
                .values()
                .try_fold(0usize, |sum, text| {
                    sum.checked_add(text.len())
                        .filter(|total| *total <= 16 * 1024 * 1024)
                })
                .is_none()
        {
            return Err("saved imported models exceed the project model asset budget".into());
        }
        let mut verified = BTreeMap::new();
        for (reference, attachments) in &self.attachments {
            if !board.components.contains_key(reference) || attachments.is_empty() {
                return Err(format!("invalid imported model component {reference}").into());
            }
            for attachment in attachments {
                let model = &attachment.model;
                if let Some(previous) = verified.get(&model.sha256) {
                    if previous != &model {
                        return Err(
                            format!("conflicting imported model metadata on {reference}").into(),
                        );
                    }
                    continue;
                }
                model.validate()?;
                let text = self.assets.get(&model.sha256).ok_or_else(|| {
                    format!(
                        "missing imported model bytes for {reference}: {}",
                        model.sha256
                    )
                })?;
                model.decode(text).map_err(|error| {
                    format!("invalid imported model bytes for {reference}: {error}")
                })?;
                verified.insert(&model.sha256, model);
            }
        }
        if verified.len() != self.assets.len() {
            return Err("saved imported model data contains an unreferenced asset".into());
        }
        Ok(())
    }
}

impl ImportedModels {
    pub(crate) fn single_asset(&self, reference: &str) -> crate::model::Result<Option<&str>> {
        match self.attachments.get(reference).map(Vec::as_slice) {
            None => Ok(None),
            Some([attachment]) if !attachment.transform.is_identity() => {
                Err(format!("component {reference} has a transformed model; specify a footprint-local model when publishing").into())
            }
            Some([attachment]) => Ok(Some(self.assets.get(&attachment.model.sha256)
                .ok_or_else(||format!("missing imported model bytes for {reference}"))?)),
            Some(_) => Err(format!("component {reference} has several model attachments; specify a model when publishing").into()),
        }
    }
}
