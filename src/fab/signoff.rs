//! Review requirements for common fabrication workflows.

use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionStatus {
    Pending,
    Accepted,
    Superseded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckMethod {
    AutomatedGeometry,
    ManualInspection,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MethodCheck {
    pub name: String,
    pub method: CheckMethod,
    pub status: DecisionStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct ChecklistEntry {
    pub name: String,
    pub status: DecisionStatus,
    pub evidence_path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProfileGate {
    pub provisional: bool,
    pub acknowledged: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeCategory {
    Bom,
    Paste,
    Assembly,
    SharedCopper,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PackagingProvenance {
    pub packaged_by: String,
    pub reviewer_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReleaseAudit {
    pub missing_provenance: bool,
    pub unchecked_members: Vec<String>,
    pub outdated_disposition: bool,
}

impl ReleaseAudit {
    pub fn is_complete(&self) -> bool {
        !self.missing_provenance && self.unchecked_members.is_empty() && !self.outdated_disposition
    }
}

pub fn audit_release_completeness(
    members: &std::collections::BTreeSet<String>,
    checked_members: &std::collections::BTreeSet<String>,
    has_provenance: bool,
    disposition_current: bool,
) -> ReleaseAudit {
    ReleaseAudit {
        missing_provenance: !has_provenance,
        unchecked_members: members.difference(checked_members).cloned().collect(),
        outdated_disposition: !disposition_current,
    }
}

pub fn resolve_bundled_evidence(
    workspace: &Path,
    evidence_paths: &[String],
) -> Result<Vec<PathBuf>, String> {
    evidence_paths
        .iter()
        .map(|relative| {
            let path = Path::new(relative);
            if path.is_absolute()
                || path
                    .components()
                    .any(|part| part == std::path::Component::ParentDir)
            {
                return Err(format!(
                    "evidence path is outside the review bundle: {relative}"
                ));
            }
            let resolved = workspace.join(path);
            if !resolved.is_file() {
                return Err(format!("bundled evidence is missing: {relative}"));
            }
            Ok(resolved)
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AssemblyReviewSummary {
    pub variant: String,
    pub selected_alternates: Vec<String>,
    pub limitations: Vec<String>,
}

impl AssemblyReviewSummary {
    pub fn render(&self) -> String {
        format!(
            "Assembly review: {}\nSelected alternates: {}\nLimitations: {}\n",
            self.variant,
            if self.selected_alternates.is_empty() {
                "none".into()
            } else {
                self.selected_alternates.join(", ")
            },
            if self.limitations.is_empty() {
                "none".into()
            } else {
                self.limitations.join("; ")
            },
        )
    }
}

impl PackagingProvenance {
    pub fn new(packaged_by: impl Into<String>, reviewer_ids: Vec<String>) -> Self {
        Self {
            packaged_by: packaged_by.into(),
            reviewer_ids,
        }
    }
}

pub fn classify_manufacturing_change(file: &str) -> ChangeCategory {
    if file == "bom.csv" {
        ChangeCategory::Bom
    } else if file.starts_with("paste-") {
        ChangeCategory::Paste
    } else if file == "placement.csv" || file == "procurement-notes.csv" {
        ChangeCategory::Assembly
    } else if file.starts_with("copper-") {
        ChangeCategory::SharedCopper
    } else {
        ChangeCategory::Other
    }
}

impl ProfileGate {
    pub fn preview_allowed(self) -> bool {
        true
    }

    pub fn release_allowed(self) -> bool {
        !self.provisional || self.acknowledged
    }
}

pub fn render_go_through_checklist(entries: &[ChecklistEntry]) -> String {
    let mut output = String::from("# Manufacturing review checklist\n\n");
    for entry in entries {
        let status = match entry.status {
            DecisionStatus::Pending => "Outstanding",
            DecisionStatus::Accepted => "Accepted",
            DecisionStatus::Superseded => "Superseded",
        };
        output.push_str(&format!(
            "- [{status}] {} — evidence: `{}`\n",
            entry.name, entry.evidence_path
        ));
    }
    output
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviewDecision {
    pub status: DecisionStatus,
    pub note: Option<ReviewerNote>,
    pub manifest_sha256: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ReviewHistory {
    decisions: Vec<ReviewDecision>,
}

impl ReviewHistory {
    pub fn reopen(&self) -> Self {
        self.clone()
    }

    pub fn record(&mut self, decision: ReviewDecision) {
        self.decisions.push(decision);
    }

    pub fn decisions(&self) -> &[ReviewDecision] {
        &self.decisions
    }

    pub fn is_current_for(&self, manifest_sha256: &str) -> bool {
        self.decisions.last().is_some_and(|decision| {
            decision.status == DecisionStatus::Accepted
                && decision.manifest_sha256 == manifest_sha256
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Workflow {
    BareBoard,
    AssembledBoard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReviewPolicy {
    pub workflow: Workflow,
    pub required_outputs: &'static [&'static str],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviewerNote {
    pub output_role: String,
    pub report_path: String,
    pub explanation: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactMismatch {
    pub file: String,
    pub reference_present: bool,
    pub candidate_present: bool,
    pub contents_differ: bool,
}

pub fn compare_common_board_artifacts(
    reference: &BTreeMap<String, String>,
    candidate: &BTreeMap<String, String>,
) -> Vec<ArtifactMismatch> {
    let names = reference
        .keys()
        .chain(candidate.keys())
        .filter(|name| name.starts_with("copper-") || name.ends_with(".drl"))
        .collect::<std::collections::BTreeSet<_>>();
    names
        .into_iter()
        .filter_map(|name| {
            let first = reference.get(name);
            let second = candidate.get(name);
            (first != second).then(|| ArtifactMismatch {
                file: name.clone(),
                reference_present: first.is_some(),
                candidate_present: second.is_some(),
                contents_differ: first.is_some() && second.is_some(),
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DnpMismatch {
    pub reference: String,
    pub missing_from: Vec<String>,
}

pub fn compare_dnp_dispositions(
    bom: &std::collections::BTreeSet<String>,
    placement: &std::collections::BTreeSet<String>,
    marking: &std::collections::BTreeSet<String>,
) -> Vec<DnpMismatch> {
    let all = bom
        .iter()
        .chain(placement)
        .chain(marking)
        .collect::<std::collections::BTreeSet<_>>();
    all.into_iter()
        .filter_map(|reference| {
            let mut missing_from = Vec::new();
            if !bom.contains(reference) {
                missing_from.push("bom".into());
            }
            if !placement.contains(reference) {
                missing_from.push("placement".into());
            }
            if !marking.contains(reference) {
                missing_from.push("marking".into());
            }
            (!missing_from.is_empty()).then(|| DnpMismatch {
                reference: reference.clone(),
                missing_from,
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AssemblyStepChange {
    pub reference: String,
    pub added_steps: Vec<String>,
    pub removed_steps: Vec<String>,
}

pub fn compare_through_hole_steps(
    first: &BTreeMap<String, std::collections::BTreeSet<String>>,
    second: &BTreeMap<String, std::collections::BTreeSet<String>>,
) -> Vec<AssemblyStepChange> {
    let references = first
        .keys()
        .chain(second.keys())
        .collect::<std::collections::BTreeSet<_>>();
    references
        .into_iter()
        .filter_map(|reference| {
            let before = first.get(reference);
            let after = second.get(reference);
            let added_steps = after
                .into_iter()
                .flatten()
                .filter(|step| !before.is_some_and(|steps| steps.contains(*step)))
                .cloned()
                .collect::<Vec<_>>();
            let removed_steps = before
                .into_iter()
                .flatten()
                .filter(|step| !after.is_some_and(|steps| steps.contains(*step)))
                .cloned()
                .collect::<Vec<_>>();
            (!added_steps.is_empty() || !removed_steps.is_empty()).then(|| AssemblyStepChange {
                reference: reference.clone(),
                added_steps,
                removed_steps,
            })
        })
        .collect()
}

impl ReviewerNote {
    pub fn new(
        output_role: impl Into<String>,
        report_path: impl Into<String>,
        explanation: impl Into<String>,
    ) -> Self {
        Self {
            output_role: output_role.into(),
            report_path: report_path.into(),
            explanation: explanation.into(),
        }
    }
}

impl Workflow {
    pub fn review_policy(self) -> ReviewPolicy {
        let required_outputs = match self {
            Self::BareBoard => &[
                "copper-top.gbr",
                "copper-bottom.gbr",
                "mask-top.gbr",
                "mask-bottom.gbr",
                "outline.gbr",
                "plated.drl",
                "non-plated.drl",
            ][..],
            Self::AssembledBoard => &[
                "copper-top.gbr",
                "copper-bottom.gbr",
                "mask-top.gbr",
                "mask-bottom.gbr",
                "outline.gbr",
                "plated.drl",
                "non-plated.drl",
                "bom.csv",
                "placement.csv",
            ][..],
        };
        ReviewPolicy {
            workflow: self,
            required_outputs,
        }
    }
}
