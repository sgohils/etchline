use super::{Board, Result, ServiceFixture, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ServiceUnit {
    assembly_id: String,
    assembly_revision: u32,
}

impl ServiceUnit {
    pub(super) fn validate(&self) -> Result<()> {
        id(&self.assembly_id)?;
        if self.assembly_revision == 0 {
            return Err("unit assembly_revision must be positive".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ServiceCaseLink {
    case_id: String,
    unit_serial: String,
    assembly_revision: u32,
}

impl ServiceCaseLink {
    pub(super) fn report(
        &self,
        revision: u64,
        name: &str,
        unit: Option<&ServiceUnit>,
    ) -> serde_json::Value {
        let (outcome, matched) = match unit {
            Some(unit) if unit.assembly_revision == self.assembly_revision => {
                ("resolved", Some(unit))
            }
            Some(_) => ("assembly_revision_mismatch", None),
            None => ("unit_not_registered", None),
        };
        serde_json::json!({"revision":revision,"record_id":name,"case_id":self.case_id,
            "unit_serial":self.unit_serial,"assembly_revision":self.assembly_revision,
            "matched_unit_count":usize::from(matched.is_some()),"unit":matched,"outcome":outcome,
            "input_source":{"case_id":self.case_id,"unit_serial":self.unit_serial,
                "assembly_revision":self.assembly_revision,"assembly_id":matched.map(|record|record.assembly_id.as_str())}})
    }

    pub(super) fn unit_serial(&self) -> &str {
        &self.unit_serial
    }

    pub(super) fn validate(&self) -> Result<()> {
        id(&self.case_id)?;
        id(&self.unit_serial)?;
        if self.assembly_revision == 0 {
            return Err("case assembly_revision must be positive".into());
        }
        Ok(())
    }
}

/// Register a serial and assembly revision within this project's service input.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetServiceAssemblyUnit {
    id: String,
    record: ServiceUnit,
}

impl SetServiceAssemblyUnit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .service_fixture
            .assembly_units
            .insert(self.id, self.record);
        Ok(())
    }
}

/// Record the serial and assembly revision expected by a service case.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetServiceCaseLink {
    id: String,
    record: ServiceCaseLink,
}

impl SetServiceCaseLink {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .service_fixture
            .case_links
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SymptomReview {
    symptom_id: String,
    tree_id: String,
    check_states: BTreeMap<String, CheckState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum CheckState {
    Candidate,
    Retired,
}

impl SymptomReview {
    pub(super) fn report(
        &self,
        revision: u64,
        name: &str,
        service: &ServiceFixture,
    ) -> serde_json::Value {
        let tree = &service.symptom_trees[&self.tree_id];
        let mut selected = Vec::new();
        let mut retired = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for id in &tree.routes[&self.symptom_id] {
            if !seen.insert(id) {
                continue;
            }
            let row = serde_json::json!({"check_id":id,"description":tree.steps[id],
                "symptom_id":self.symptom_id,"association":"declared_symptom_route",
                "input_source":{"tree_id":self.tree_id,"symptom_id":self.symptom_id,"check_id":id}});
            if self.check_states.get(id) == Some(&CheckState::Retired) {
                retired.push(row);
            } else {
                selected.push(row);
            }
        }
        serde_json::json!({"revision":revision,"record_id":name,"symptom_id":self.symptom_id,"tree_id":self.tree_id,
            "selected_checks":selected,"retired_checks":retired})
    }

    pub(super) fn validate(&self, service: &ServiceFixture) -> Result<()> {
        id(&self.symptom_id)?;
        id(&self.tree_id)?;
        let tree = service
            .symptom_trees
            .get(&self.tree_id)
            .ok_or_else(|| format!("unknown symptom tree {:?}", self.tree_id))?;
        if !tree.routes.contains_key(&self.symptom_id) {
            return Err(format!(
                "unknown symptom {:?} on tree {:?}",
                self.symptom_id, self.tree_id
            )
            .into());
        }
        if self.check_states.len() > 128 {
            return Err("symptom review permits at most 128 explicit check states".into());
        }
        for check in self.check_states.keys() {
            id(check)?;
            if !tree.steps.contains_key(check) {
                return Err(format!(
                    "unrecognized check {check:?} in symptom tree {:?}",
                    self.tree_id
                )
                .into());
            }
        }
        Ok(())
    }
}

/// Store the local symptom reviews record and its authored identifiers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetServiceSymptomReview {
    id: String,
    record: SymptomReview,
}

impl SetServiceSymptomReview {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate(&board.service_fixture)?;
        board
            .service_fixture
            .symptom_reviews
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EvidenceFreshness {
    case_id: String,
    design_revision: u64,
    observations: BTreeMap<String, ServiceObservation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ServiceObservation {
    observed_revision: u64,
    measured_uv: i64,
}

impl EvidenceFreshness {
    pub(super) fn report(&self, revision: u64, name: &str) -> serde_json::Value {
        let mut current = Vec::new();
        let mut observations = BTreeMap::new();
        for (id, value) in &self.observations {
            let status = match value.observed_revision.cmp(&self.design_revision) {
                std::cmp::Ordering::Less => "historical",
                std::cmp::Ordering::Equal => {
                    current.push(id);
                    "current"
                }
                std::cmp::Ordering::Greater => "later_revision",
            };
            observations.insert(
                id,
                serde_json::json!({"observed_revision":value.observed_revision,
                "measured_uv":value.measured_uv,"status":status,"input_source":{
                    "case_id":self.case_id,"observation_id":id,"observed_revision":value.observed_revision}}),
            );
        }
        serde_json::json!({"revision":revision,"record_id":name,"case_id":self.case_id,
            "design_revision":self.design_revision,"observations":observations,"current_observation_ids":current})
    }

    pub(super) fn validate(&self) -> Result<()> {
        id(&self.case_id)?;
        if self.design_revision == 0 || !(1..=128).contains(&self.observations.len()) {
            return Err(
                "service review requires a positive design revision and 1 to 128 observations"
                    .into(),
            );
        }
        for (observation, input) in &self.observations {
            id(observation)?;
            if input.observed_revision == 0 {
                return Err(format!(
                    "observation {observation:?} requires a positive observed_revision"
                )
                .into());
            }
        }
        Ok(())
    }
}

/// Store the local evidence freshness record and its authored identifiers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetServiceEvidenceFreshness {
    id: String,
    record: EvidenceFreshness,
}

impl SetServiceEvidenceFreshness {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .service_fixture
            .evidence_freshness
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DispositionReview {
    case_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failure_class: Option<String>,
    verification_id: String,
    verification_state: VerificationState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum VerificationState {
    Pending,
    Passed,
    Failed,
}

impl DispositionReview {
    pub(super) fn report(&self, revision: u64, name: &str) -> serde_json::Value {
        let class_known = self.failure_class.is_some();
        let verified = self.verification_state == VerificationState::Passed;
        let mut blocked_by = Vec::new();
        if !class_known {
            blocked_by.push("known_failure_class");
        }
        if !verified {
            blocked_by.push("completed_rework_verification");
        }
        serde_json::json!({"revision":revision,"record_id":name,"case_id":self.case_id,
        "failure_class":self.failure_class,"verification_id":self.verification_id,
        "verification_state":self.verification_state,
        "outcome":if blocked_by.is_empty() {"ready_for_disposition"} else {"blocked"},
        "blocked_by":blocked_by,"predicate_sources":{
            "known_failure_class":{"case_id":self.case_id,"failure_class":self.failure_class,
                "satisfied":class_known},
            "completed_rework_verification":{"case_id":self.case_id,"verification_id":self.verification_id,
                "verification_state":self.verification_state,"satisfied":verified}
        }})
    }

    pub(super) fn validate(&self) -> Result<()> {
        id(&self.case_id)?;
        id(&self.verification_id)?;
        if let Some(class) = &self.failure_class {
            id(class)?;
        }
        Ok(())
    }
}

/// Store the local disposition reviews record and its authored identifiers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetServiceDispositionReview {
    id: String,
    record: DispositionReview,
}

impl SetServiceDispositionReview {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .service_fixture
            .disposition_reviews
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReviewDecision {
    decision_id: String,
    decision_revision: u64,
    evidence_ids: std::collections::BTreeSet<String>,
    evidence_confirmed: bool,
    rationale_required: bool,
    rationale: String,
}

impl ReviewDecision {
    pub(super) fn report(&self, revision: u64, name: &str) -> serde_json::Value {
        let mut pending = Vec::new();
        if !self.evidence_confirmed {
            pending.push("confirmed_evidence");
        }
        if self.rationale_required && self.rationale.trim().is_empty() {
            pending.push("rationale");
        }
        serde_json::json!({"revision":revision,"record_id":name,"decision_id":self.decision_id,
            "decision_revision":self.decision_revision,"inputs":self,
            "input_source":{"decision_id":self.decision_id,"decision_revision":self.decision_revision,
                "evidence_ids":self.evidence_ids,"rationale_pointer":"/inputs/rationale"},
            "outcome":if pending.is_empty() {"accepted"} else {"pending"},"pending_requirements":pending})
    }

    pub(super) fn validate(&self) -> Result<()> {
        id(&self.decision_id)?;
        if self.decision_revision == 0
            || self.evidence_ids.len() > 128
            || (self.evidence_confirmed && self.evidence_ids.is_empty())
        {
            return Err("review decision requires a positive revision and source IDs for confirmed evidence".into());
        }
        for evidence in &self.evidence_ids {
            id(evidence)?;
        }
        if self.rationale.chars().count() > 2048
            || self
                .rationale
                .chars()
                .any(|character| character.is_control() && !matches!(character, '\n' | '\t'))
        {
            return Err("invalid review rationale text".into());
        }
        Ok(())
    }
}

/// Store the local review decisions record and its authored identifiers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetServiceReviewDecision {
    id: String,
    record: ReviewDecision,
}

impl SetServiceReviewDecision {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .service_fixture
            .review_decisions
            .insert(self.id, self.record);
        Ok(())
    }
}
