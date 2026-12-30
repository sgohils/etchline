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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    keyboard_navigation: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    reverse_findings: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status_form: Option<StatusForm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    decision_form: Option<DecisionForm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    focus_context: Option<FocusContext>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    finding_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StatusForm {
    finding_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    finding_state: Option<FindingState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum FindingState {
    Pending,
    Reviewed,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DecisionForm {
    form_id: String,
    decision_id: String,
    finding_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    accepted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FocusContext {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    focus_return_id: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    filter_after_open: bool,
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
        let mut findings = BTreeSet::new();
        for finding in &self.findings {
            text(&finding.summary)?;
            if let Some(name) = &finding.finding_id {
                id(name)?;
                if !findings.insert(name) {
                    return Err(format!("duplicate review finding {name}").into());
                }
            }
        }
        if let Some(form) = &self.status_form
            && !findings.contains(&form.finding_id)
        {
            return Err(
                format!("status form references unknown finding {}", form.finding_id).into(),
            );
        }
        if let Some(form) = &self.decision_form {
            id(&form.form_id)?;
            id(&form.decision_id)?;
            if !findings.contains(&form.finding_id) {
                return Err(format!(
                    "decision form references unknown finding {}",
                    form.finding_id
                )
                .into());
            }
            if form
                .reason
                .as_ref()
                .is_some_and(|reason| reason.len() > 1024)
            {
                return Err("decision reason exceeds 1024 bytes".into());
            }
            if form.accepted
                && form
                    .reason
                    .as_deref()
                    .is_none_or(|reason| reason.trim().is_empty())
            {
                return Err("accepted decision requires a reason".into());
            }
        }
        if let Some(name) = self
            .focus_context
            .as_ref()
            .and_then(|context| context.focus_return_id.as_ref())
            && !findings.contains(name)
        {
            return Err(format!("focus return references unknown finding {name}").into());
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
        let mut findings=self.findings.iter().filter_map(|finding| {
            let id=finding.finding_id.as_deref()?;
            Some(serde_json::json!({"finding_id":id,"name":finding.summary,
                "control_id":format!("finding-{id}"),"details_heading_id":format!("detail-heading-{id}")}))
        }).collect::<Vec<_>>();
        if self.reverse_findings {
            findings.reverse();
        }
        let mut report = serde_json::json!({"headings":headings,"finding_count":self.findings.len(),"findings":findings,
            "finding_sort":if self.reverse_findings {"reverse"}else{"authored"}});
        if let Some(form) = &self.status_form {
            report["status_form"] = serde_json::json!({"finding_id":form.finding_id,"finding_state":form.finding_state,
                "live_region_id":"review-status","summary_id":"review-status-summary","control_id":"review-status-action"});
        }
        if let Some(form) = &self.decision_form {
            let dom_id = format!("decision-form-{}", form.form_id);
            report["decision_form"] = serde_json::json!({"form_id":form.form_id,"decision_id":form.decision_id,
                "finding_id":form.finding_id,"reason":form.reason,"accepted":form.accepted,"form_dom_id":dom_id,
                "reason_id":format!("{dom_id}-reason"),"error_id":format!("{dom_id}-error")});
        }
        if let Some(context) = &self.focus_context {
            let ids = report["findings"].as_array().expect("finding rows");
            let fallback = context
                .focus_return_id
                .as_deref()
                .and_then(|id| {
                    let index = ids.iter().position(|row| row["finding_id"] == id)?;
                    ids.get(index + 1)
                        .or_else(|| index.checked_sub(1).and_then(|previous| ids.get(previous)))
                        .and_then(|row| row["control_id"].as_str())
                })
                .unwrap_or("link-findings");
            report["focus_context"] = serde_json::json!({"initiating_finding_id":context.focus_return_id,
                "focus_return_control":context.focus_return_id.as_ref().map(|id|format!("finding-{id}")),
                "fallback_focus_target":fallback,"filter_after_open":context.filter_after_open});
        }
        report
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
        if self
            .record
            .decision_form
            .as_ref()
            .is_some_and(|form| form.accepted)
            || board
                .review_documents
                .0
                .get(&self.id)
                .and_then(|document| document.decision_form.as_ref())
                .is_some_and(|form| form.accepted)
        {
            return Err(
                "accepted review decisions cannot be authored or overwritten by a document edit"
                    .into(),
            );
        }
        board.review_documents.0.insert(self.id, self.record);
        Ok(())
    }
}

pub(crate) fn validated_capture(capture: serde_json::Value, digest: &str) -> Result<Vec<u8>> {
    if capture["schema"].as_u64() != Some(1) || capture["sha256"].as_str() != Some(digest) {
        return Err(
            "browser capture must use schema 1 and identify the exact review document digest"
                .into(),
        );
    }
    let actions = capture["actions"]
        .as_array()
        .ok_or("browser capture requires a keyboard action array")?;
    let observations = capture["observations"]
        .as_array()
        .ok_or("browser capture requires an action observation array")?;
    let accessibility = capture["accessibilityTree"]
        .as_array()
        .ok_or("browser capture requires an accessibility tree")?;
    if actions.len() > 20
        || observations.len() != actions.len()
        || accessibility.is_empty()
        || accessibility.len() > 4096
        || !capture["dom"].is_object()
        || !capture["state"].is_object()
    {
        return Err("browser capture has incomplete observations or exceeds review limits".into());
    }
    let bytes = serde_json::to_vec_pretty(&capture)?;
    if bytes.len() > 512 * 1024 {
        return Err("browser capture exceeds 512 KiB".into());
    }
    Ok(bytes)
}

/// Record a reasoned acceptance for the currently authored decision.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptAccessibleReviewDecision {
    id: String,
    decision_id: String,
    reason: String,
}

impl AcceptAccessibleReviewDecision {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let reason = self.reason.trim();
        text(reason)?;
        let document = board
            .review_documents
            .0
            .get_mut(&self.id)
            .ok_or_else(|| format!("unknown accessible review {:?}", self.id))?;
        let form = document
            .decision_form
            .as_mut()
            .ok_or("review has no decision form")?;
        if form.decision_id != self.decision_id {
            return Err(format!(
                "review decision {:?} does not match {:?}",
                self.decision_id, form.decision_id
            )
            .into());
        }
        if form.accepted {
            return Err(format!(
                "review decision {:?} has already been accepted",
                self.decision_id
            )
            .into());
        }
        form.reason = Some(reason.into());
        form.accepted = true;
        Ok(())
    }
}
