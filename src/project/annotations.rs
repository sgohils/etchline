use super::Project;
use crate::error::{CallError, tool_codes};
use crate::model::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Annotation {
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    tags: BTreeSet<String>,
}

impl Annotation {
    pub(super) fn validate(&self) -> Result<()> {
        if self.title.as_ref().is_some_and(|title| title.len() > 200)
            || self.note.as_ref().is_some_and(|note| note.len() > 8_192)
            || self.tags.len() > 16
            || self.tags.iter().any(|tag| tag.is_empty() || tag.len() > 64)
        {
            return Err(CallError::new(tool_codes::INVALID_ARGUMENTS,
                "Use a title of at most 200 bytes, a note of at most 8192 bytes, and up to 16 nonempty tags of at most 64 bytes.")
                .at("annotation").into());
        }
        Ok(())
    }
}

impl Project {
    pub(crate) fn annotation(&self, revision: u64) -> Result<Value> {
        self.entry(revision)?;
        Ok(json!({"revision":revision,"annotation":self.annotations.get(&revision)}))
    }

    pub(crate) fn annotate(&mut self, revision: u64, annotation: Annotation) -> Result<Value> {
        self.entry(revision)?;
        annotation.validate()?;
        if annotation == Annotation::default() {
            self.annotations.remove(&revision);
        } else {
            self.annotations.insert(revision, annotation);
        }
        self.annotation(revision)
    }
}
