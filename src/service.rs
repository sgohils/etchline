//! Board-local serviceability inputs.

use crate::model::{Board, Result, id};
mod case_review;
pub use case_review::{
    SetServiceAssemblyUnit, SetServiceCaseLink, SetServiceDispositionReview,
    SetServiceEvidenceFreshness, SetServiceReviewDecision, SetServiceSymptomReview,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ServiceFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    field_replaceable_units: BTreeMap<String, FieldReplaceableUnit>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    symptom_trees: BTreeMap<String, SymptomTree>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    assembly_units: BTreeMap<String, case_review::ServiceUnit>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    case_links: BTreeMap<String, case_review::ServiceCaseLink>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    review_decisions: BTreeMap<String, case_review::ReviewDecision>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    disposition_reviews: BTreeMap<String, case_review::DispositionReview>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    evidence_freshness: BTreeMap<String, case_review::EvidenceFreshness>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    symptom_reviews: BTreeMap<String, case_review::SymptomReview>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    measurement_callouts: BTreeMap<String, MeasurementCallout>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    revision_applicability: BTreeMap<String, ServiceRevisionApplicability>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    service_kits: BTreeMap<String, ServiceKit>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    procedures: BTreeMap<String, ServiceProcedure>,
}

impl ServiceFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_field_replaceable_units()
            && !self.has_symptom_trees()
            && !self.has_service_case_links()
            && !self.has_review_decisions()
            && !self.has_disposition_reviews()
            && !self.has_evidence_freshness()
            && !self.has_symptom_reviews()
            && !self.has_measurement_callouts()
            && !self.has_service_kits()
            && !self.has_procedures()
            && !self.has_revision_applicability()
    }

    pub(crate) fn field_replaceable_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let unit = self
            .field_replaceable_units
            .get(name)
            .ok_or_else(|| format!("unknown field replaceable unit {name:?}"))?;
        let service_unit_count = if unit.sealed {
            1
        } else {
            unit.component_ids.len()
        };
        Ok(serde_json::json!({
            "revision":revision,"unit_id":name,"owner_id":unit.owner_id,
            "source_component_ids":unit.component_ids,"sealed":unit.sealed,
            "service_unit_count":service_unit_count,
            "outcome":if unit.sealed { "sealed_as_one_unit" } else { "components_serviceable_individually" },
        }))
    }

    pub(crate) fn has_field_replaceable_units(&self) -> bool {
        !self.field_replaceable_units.is_empty()
    }

    pub(crate) fn symptom_tree_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let tree = self
            .symptom_trees
            .get(name)
            .ok_or_else(|| format!("unknown service symptom tree {name:?}"))?;
        let mut step_sources = BTreeMap::<_, std::collections::BTreeSet<_>>::new();
        for (symptom, route) in &tree.routes {
            for step in route {
                step_sources.entry(step).or_default().insert(symptom);
            }
        }
        let steps: Vec<_> = step_sources
            .iter()
            .map(|(id, symptoms)| {
                serde_json::json!({
                    "step_id":id,"description":tree.steps[*id],"symptom_ids":symptoms,
                })
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"tree_id":name,"routes":tree.routes,
            "diagnostic_steps":steps,"outcome":"steps_resolved",
        }))
    }

    pub(crate) fn service_case_link_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .case_links
            .get(name)
            .ok_or_else(|| format!("unknown service case link {name:?}"))?;
        Ok(record.report(
            revision,
            name,
            self.assembly_units.get(record.unit_serial()),
        ))
    }

    pub(crate) fn has_symptom_reviews(&self) -> bool {
        !self.symptom_reviews.is_empty()
    }

    pub(crate) fn service_symptom_review_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .symptom_reviews
            .get(name)
            .ok_or_else(|| format!("unknown symptom reviews record {name:?}"))?;
        Ok(record.report(revision, name, self))
    }

    pub(crate) fn has_evidence_freshness(&self) -> bool {
        !self.evidence_freshness.is_empty()
    }

    pub(crate) fn service_evidence_freshness_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .evidence_freshness
            .get(name)
            .ok_or_else(|| format!("unknown evidence freshness record {name:?}"))?;
        Ok(record.report(revision, name))
    }

    pub(crate) fn has_disposition_reviews(&self) -> bool {
        !self.disposition_reviews.is_empty()
    }

    pub(crate) fn service_disposition_review_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .disposition_reviews
            .get(name)
            .ok_or_else(|| format!("unknown disposition reviews record {name:?}"))?;
        Ok(record.report(revision, name))
    }

    pub(crate) fn has_review_decisions(&self) -> bool {
        !self.review_decisions.is_empty()
    }

    pub(crate) fn service_review_decision_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .review_decisions
            .get(name)
            .ok_or_else(|| format!("unknown review decisions record {name:?}"))?;
        Ok(record.report(revision, name))
    }

    pub(crate) fn has_service_case_links(&self) -> bool {
        !self.assembly_units.is_empty() || !self.case_links.is_empty()
    }

    pub(crate) fn has_symptom_trees(&self) -> bool {
        !self.symptom_trees.is_empty()
    }

    pub(crate) fn measurement_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let callout = self
            .measurement_callouts
            .get(name)
            .ok_or_else(|| format!("unknown service measurement callout {name:?}"))?;
        let expected = i64::from(callout.expected_mv);
        let tolerance = i64::from(callout.tolerance_mv);
        let location = |endpoint: &str| -> Result<crate::model::Point> {
            let pad = board.pad(endpoint)?;
            Ok(std::array::from_fn(|axis| {
                i32::midpoint(pad.a[axis], pad.b[axis])
            }))
        };
        Ok(serde_json::json!({
            "revision":revision,"callout_id":name,"inputs":callout,
            "test_position_um":location(&callout.test_pad)?,
            "reference_position_um":location(&callout.reference_pad)?,
            "expected_range_mv":[expected - tolerance,expected + tolerance],"outcome":"callout_resolved",
        }))
    }

    pub(crate) fn has_measurement_callouts(&self) -> bool {
        !self.measurement_callouts.is_empty()
    }

    pub(crate) fn kit_review(
        &self,
        revision: u64,
        name: &str,
        first: &str,
        second: &str,
    ) -> Result<serde_json::Value> {
        let kit = self
            .service_kits
            .get(name)
            .ok_or_else(|| format!("unknown service kit {name:?}"))?;
        let a = self
            .procedures
            .get(first)
            .ok_or_else(|| format!("unknown service procedure {first:?}"))?;
        let b = self
            .procedures
            .get(second)
            .ok_or_else(|| format!("unknown service procedure {second:?}"))?;
        let findings: Vec<_> = a.required_tools.intersection(&b.required_tools).map(|tool| {
            let quantity = kit.contents.get(tool).copied().unwrap_or(0);
            serde_json::json!({
                "kit_id":name,"tool_id":tool,"procedure_ids":[first,second],"quantity":quantity,
                "message":if quantity > 0 {
                    "Both procedures list the tool and the kit records stock for it."
                } else {
                    "Both procedures require this tool and the kit has no recorded stock for it."
                },
            })
        }).collect();
        Ok(serde_json::json!({
            "revision":revision,"kit_id":name,"kit":kit,"findings":findings,
        }))
    }

    pub(crate) fn has_service_kits(&self) -> bool {
        !self.service_kits.is_empty()
    }

    pub(crate) fn shared_required_tools(
        &self,
        first: &str,
        second: &str,
    ) -> Result<serde_json::Value> {
        let a = self
            .procedures
            .get(first)
            .ok_or_else(|| format!("unknown service procedure {first:?}"))?;
        let b = self
            .procedures
            .get(second)
            .ok_or_else(|| format!("unknown service procedure {second:?}"))?;
        let shared: Vec<_> = a
            .required_tools
            .intersection(&b.required_tools)
            .cloned()
            .collect();
        Ok(
            serde_json::json!({"first_procedure":first,"second_procedure":second,
            "first_required_tools":a.required_tools,"second_required_tools":b.required_tools,
            "shared_required_tools":shared}),
        )
    }

    pub(crate) fn has_procedures(&self) -> bool {
        !self.procedures.is_empty()
    }

    pub(crate) fn revision_applicability_report(
        &self,
        revision: u64,
        owner_id: &str,
        unit_id: &str,
        unit_revision: u32,
    ) -> Result<serde_json::Value> {
        let matching: Vec<_> = self
            .revision_applicability
            .iter()
            .filter(|(_, record)| {
                record.owner_id == owner_id
                    && record.unit_id == unit_id
                    && record.unit_revision == unit_revision
            })
            .collect();
        if matching.len() != 1 {
            return Err(if matching.is_empty() {
                format!("no service procedure applies to owner {owner_id:?}, unit {unit_id:?}, revision {unit_revision}")
            } else {
                format!("multiple service procedures apply to owner {owner_id:?}, unit {unit_id:?}, revision {unit_revision}")
            }.into());
        }
        let (applicability_id, record) = matching[0];
        let procedure = self
            .procedures
            .get(&record.procedure_id)
            .ok_or_else(|| format!("unknown service procedure {:?}", record.procedure_id))?;
        Ok(serde_json::json!({
            "revision":revision,"owner_id":owner_id,"unit_id":unit_id,"unit_revision":unit_revision,
            "applicability_id":applicability_id,"procedure_id":record.procedure_id,
            "required_tools":procedure.required_tools,"steps":procedure.steps,
            "outcome":"matching_procedure_selected",
        }))
    }

    pub(crate) fn has_revision_applicability(&self) -> bool {
        !self.revision_applicability.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (serial, unit) in &self.assembly_units {
            id(serial)?;
            unit.validate()?;
        }
        for (name, record) in &self.symptom_reviews {
            id(name)?;
            record.validate(self)?;
        }
        for (name, record) in &self.evidence_freshness {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.disposition_reviews {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.review_decisions {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.case_links {
            id(name)?;
            record.validate()?;
        }
        for (name, tree) in &self.symptom_trees {
            id(name)?;
            tree.validate()?;
        }
        for (name, procedure) in &self.procedures {
            id(name)?;
            procedure.validate()?;
        }
        for (name, kit) in &self.service_kits {
            id(name)?;
            kit.validate()?;
        }
        for (name, applicability) in &self.revision_applicability {
            id(name)?;
            applicability.validate(&self.procedures)?;
        }
        for (name, callout) in &self.measurement_callouts {
            id(name)?;
            callout.validate(board)?;
        }
        for (name, unit) in &self.field_replaceable_units {
            id(name)?;
            unit.validate(board)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FieldReplaceableUnit {
    owner_id: String,
    component_ids: BTreeSet<String>,
    sealed: bool,
}

impl FieldReplaceableUnit {
    fn validate(&self, board: &Board) -> Result<()> {
        id(&self.owner_id)?;
        if self.component_ids.is_empty() {
            return Err("field replaceable unit must contain at least one component".into());
        }
        for component in &self.component_ids {
            if !board.components.contains_key(component) {
                return Err(format!("unknown service component {component:?}").into());
            }
        }
        Ok(())
    }
}

/// Save the source owner and component membership of a service unit.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFieldReplaceableUnit {
    id: String,
    unit: FieldReplaceableUnit,
}

impl SetFieldReplaceableUnit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.unit.validate(board)?;
        board
            .service_fixture
            .field_replaceable_units
            .insert(self.id, self.unit);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SymptomTree {
    steps: BTreeMap<String, String>,
    routes: BTreeMap<String, Vec<String>>,
}

impl SymptomTree {
    fn validate(&self) -> Result<()> {
        if !(1..=128).contains(&self.steps.len()) || !(1..=128).contains(&self.routes.len()) {
            return Err("symptom trees require 1 to 128 steps and symptom routes".into());
        }
        for (step, description) in &self.steps {
            id(step)?;
            if !(1..=256).contains(&description.trim().len())
                || description.chars().any(char::is_control)
            {
                return Err(format!("invalid description for diagnostic step {step:?}").into());
            }
        }
        for (symptom, route) in &self.routes {
            id(symptom)?;
            if !(1..=128).contains(&route.len()) {
                return Err(format!("invalid length for symptom route {symptom:?}").into());
            }
            for step in route {
                if !self.steps.contains_key(step) {
                    return Err(
                        format!("unknown diagnostic step {step:?} in route {symptom:?}").into(),
                    );
                }
            }
        }
        Ok(())
    }
}

/// Record troubleshooting routes with stable IDs for shared diagnostic steps.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetServiceSymptomTree {
    id: String,
    tree: SymptomTree,
}

impl SetServiceSymptomTree {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.tree.validate()?;
        board
            .service_fixture
            .symptom_trees
            .insert(self.id, self.tree);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MeasurementCallout {
    test_pad: String,
    reference_pad: String,
    expected_mv: i32,
    tolerance_mv: u32,
}

impl MeasurementCallout {
    fn validate(&self, board: &Board) -> Result<()> {
        if self.test_pad == self.reference_pad {
            return Err("a measurement requires distinct test and reference pads".into());
        }
        board.pad(&self.test_pad)?;
        board.pad(&self.reference_pad)?;
        Ok(())
    }
}

/// Record a DC voltage expectation and its two physical endpoints.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetServiceMeasurementCallout {
    id: String,
    callout: MeasurementCallout,
}

impl SetServiceMeasurementCallout {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.callout.validate(board)?;
        board
            .service_fixture
            .measurement_callouts
            .insert(self.id, self.callout);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ServiceKit {
    owner_id: String,
    contents: BTreeMap<String, u32>,
    storage_location: String,
}

impl ServiceKit {
    fn validate(&self) -> Result<()> {
        id(&self.owner_id)?;
        if self.contents.is_empty() || self.contents.values().any(|quantity| *quantity == 0) {
            return Err("service kits require contents with positive quantities".into());
        }
        for item in self.contents.keys() {
            id(item)?;
        }
        if self.storage_location.trim().is_empty()
            || self.storage_location.chars().any(char::is_control)
        {
            return Err("service kit storage location must be non-empty and printable".into());
        }
        Ok(())
    }
}

/// Record the contents and owning assembly for a service kit.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetServiceKit {
    id: String,
    kit: ServiceKit,
}

impl SetServiceKit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.kit.validate()?;
        board.service_fixture.service_kits.insert(self.id, self.kit);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ServiceProcedure {
    required_tools: BTreeSet<String>,
    steps: Vec<String>,
}

impl ServiceProcedure {
    fn validate(&self) -> Result<()> {
        if self.required_tools.is_empty() || self.steps.is_empty() {
            return Err("service procedures require tools and at least one step".into());
        }
        for tool in &self.required_tools {
            id(tool)?;
        }
        for step in &self.steps {
            if step.trim().is_empty() || step.chars().any(char::is_control) {
                return Err("service procedure steps must be non-empty and printable".into());
            }
        }
        Ok(())
    }
}

/// Record required tools and ordered steps for a service procedure.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetServiceProcedure {
    id: String,
    procedure: ServiceProcedure,
}

impl SetServiceProcedure {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.procedure.validate()?;
        board
            .service_fixture
            .procedures
            .insert(self.id, self.procedure);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ServiceRevisionApplicability {
    owner_id: String,
    unit_id: String,
    unit_revision: u32,
    procedure_id: String,
}

impl ServiceRevisionApplicability {
    fn validate(&self, procedures: &BTreeMap<String, ServiceProcedure>) -> Result<()> {
        id(&self.owner_id)?;
        id(&self.unit_id)?;
        id(&self.procedure_id)?;
        if !procedures.contains_key(&self.procedure_id) {
            return Err(format!("unknown service procedure {:?}", self.procedure_id).into());
        }
        if self.unit_revision == 0 || self.unit_revision > 1_000_000 {
            return Err("service unit revision must be 1 to 1000000".into());
        }
        Ok(())
    }
}

/// Store a procedure for one owner's exact unit revision.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetServiceRevisionApplicability {
    id: String,
    applicability: ServiceRevisionApplicability,
}

impl SetServiceRevisionApplicability {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.applicability
            .validate(&board.service_fixture.procedures)?;
        board
            .service_fixture
            .revision_applicability
            .insert(self.id, self.applicability);
        Ok(())
    }
}
