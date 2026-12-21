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

fn merge_field<T: Clone + PartialEq>(
    name: &'static str,
    base: &T,
    current: &T,
    proposed: &T,
    conflicts: &mut Vec<&'static str>,
) -> T {
    if proposed == base {
        return current.clone();
    }
    if current == base || current == proposed {
        return proposed.clone();
    }
    conflicts.push(name);
    current.clone()
}

impl Project {
    pub(crate) fn annotation(&self, revision: u64) -> Result<Value> {
        self.entry(revision)?;
        Ok(json!({"revision":revision,"annotation":self.annotations.get(&revision)}))
    }

    pub(crate) fn merge_annotation(
        &mut self,
        revision: u64,
        base: Option<Annotation>,
        proposed: Annotation,
    ) -> Result<Value> {
        self.entry(revision)?;
        let base = base.unwrap_or_default();
        base.validate()?;
        proposed.validate()?;
        let fallback = Annotation::default();
        let current = self.annotations.get(&revision).unwrap_or(&fallback);
        let mut conflicts = Vec::new();
        let merged = Annotation {
            title: merge_field(
                "title",
                &base.title,
                &current.title,
                &proposed.title,
                &mut conflicts,
            ),
            note: merge_field(
                "note",
                &base.note,
                &current.note,
                &proposed.note,
                &mut conflicts,
            ),
            tags: merge_field(
                "tags",
                &base.tags,
                &current.tags,
                &proposed.tags,
                &mut conflicts,
            ),
        };
        if !conflicts.is_empty() {
            let mut error = CallError::new(
                tool_codes::ANNOTATION_CONFLICT,
                "The revision annotation changed since the supplied base.",
            )
            .at("annotation");
            error.paths = conflicts
                .iter()
                .map(|field| format!("/annotation/{field}"))
                .collect();
            error.details = Some(json!({"revision":revision,"fields":conflicts}));
            return Err(error.into());
        }
        self.annotate(revision, merged)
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
