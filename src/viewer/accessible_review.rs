use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, transparent)]
pub struct ReviewDocuments(BTreeMap<String, ReviewDocument>);

impl ReviewDocuments {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn get(&self, name: &str) -> Result<&ReviewDocument> {
        self.0
            .get(name)
            .ok_or_else(|| format!("unknown accessible review {name:?}").into())
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, document) in &self.0 {
            id(name)?;
            document.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReviewDocument {
    sections: Vec<Section>,
    findings: Vec<Finding>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Section {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    section_id: Option<String>,
    heading: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Finding {
    summary: String,
}

impl ReviewDocument {
    fn validate(&self) -> Result<()> {
        if !(1..=12).contains(&self.sections.len()) || self.findings.len() > 400 {
            return Err(
                "accessible review requires 1 to 12 sections and at most 400 findings".into(),
            );
        }
        let mut sections = BTreeSet::new();
        for section in &self.sections {
            if let Some(name) = &section.section_id {
                id(name)?;
                if !sections.insert(name) {
                    return Err(format!("duplicate review section {name}").into());
                }
            }
            text(&section.heading)?;
            if section.hidden && section.section_id.as_deref() != Some("evidence") {
                return Err("only an empty Evidence section may be hidden".into());
            }
        }
        for finding in &self.findings {
            text(&finding.summary)?;
        }
        Ok(())
    }

    pub(crate) fn report(&self) -> serde_json::Value {
        let headings = self
            .sections
            .iter()
            .filter(|section| !section.hidden)
            .filter_map(|section| {
                let id = section.section_id.as_deref()?;
                Some(serde_json::json!({"section_id":id,"name":section.heading,"level":2,
            "heading_id":format!("heading-{id}"),"region_id":format!("section-{id}"),"control_id":format!("link-{id}")}))
            })
            .collect::<Vec<_>>();
        serde_json::json!({"headings":headings,"finding_count":self.findings.len()})
    }

    pub(crate) fn html(&self) -> Result<String> {
        // Escape the less-than byte so an authored string cannot close the data block.
        let input = serde_json::to_string(self)?.replace('<', "\\u003c");
        Ok(include_str!("accessible_review.html").replace("@@REVIEW_INPUT@@", &input))
    }
}

fn text(value: &str) -> Result<()> {
    if value.trim().is_empty() || value.len() > 1024 {
        return Err("review labels require 1 to 1024 bytes of text".into());
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetAccessibleReview {
    id: String,
    record: ReviewDocument,
}

impl SetAccessibleReview {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.review_documents.0.insert(self.id, self.record);
        Ok(())
    }
}
