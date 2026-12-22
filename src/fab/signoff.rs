//! Review requirements for common fabrication workflows.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionStatus {
    Pending,
    Accepted,
    Superseded,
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
