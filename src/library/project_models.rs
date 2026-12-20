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
}

impl ImportedModels {
    pub(crate) fn is_empty(&self) -> bool {
        self.attachments.is_empty() && self.assets.is_empty()
    }

    pub(crate) fn attach(&mut self, reference: &str, model: Model, text: String) {
        self.assets.entry(model.sha256.clone()).or_insert(text);
        self.attachments
            .entry(reference.into())
            .or_default()
            .push(Attachment { model });
    }
}
