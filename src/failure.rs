//! Board-local failure analysis cases.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FailureFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    incidents: BTreeMap<String, IncidentIntake>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    mode_catalogs: BTreeMap<String, ModeCatalog>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    attachments: BTreeMap<String, EvidenceAttachment>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    closure_checks: BTreeMap<String, ClosureCheck>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    root_causes: BTreeMap<String, FailureRootCause>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct IncidentIntake {
    source: String,
    summary: String,
}

impl IncidentIntake {
    fn validate(&self) -> Result<()> {
        id(&self.source)?;
        if !(1..=256).contains(&self.summary.trim().len())
            || self.summary.chars().any(char::is_control)
        {
            return Err("incident summary must contain 1 to 256 printable bytes".into());
        }
        Ok(())
    }
}

impl FailureFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_incidents()
            && !self.has_mode_catalogs()
            && !self.has_attachments()
            && !self.has_root_causes()
            && !self.has_closure_checks()
    }

    pub(crate) fn incident_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .incidents
            .get(name)
            .ok_or_else(|| format!("unknown incident {name:?}"))?;
        Ok(serde_json::json!({
            "revision":revision,"incident_id":name,"case_count":self.incidents.len(),
            "inputs":record,"outcome":"case_recorded",
        }))
    }

    pub(crate) fn has_incidents(&self) -> bool {
        !self.incidents.is_empty()
    }

    pub(crate) fn mode_catalog_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let catalog = self
            .mode_catalogs
            .get(name)
            .ok_or_else(|| format!("unknown failure mode catalog {name:?}"))?;
        let mut by_symptom = BTreeMap::<_, Vec<_>>::new();
        for (mode, record) in &catalog.modes {
            for symptom in &record.symptoms {
                by_symptom.entry(symptom).or_default().push(mode);
            }
        }
        Ok(serde_json::json!({
            "revision":revision,"catalog_id":name,"mode_count":catalog.modes.len(),
            "modes":catalog.modes,"modes_by_symptom":by_symptom,"outcome":"catalog_resolved",
        }))
    }

    pub(crate) fn has_mode_catalogs(&self) -> bool {
        !self.mode_catalogs.is_empty()
    }

    pub(crate) fn attachment_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let attachment = self
            .attachments
            .get(name)
            .ok_or_else(|| format!("unknown incident attachment {name:?}"))?;
        Ok(serde_json::json!({"revision":revision,"attachment_id":name,"inputs":attachment}))
    }

    pub(crate) fn verify_attachment(
        &self,
        revision: u64,
        name: &str,
        root: &std::path::Path,
    ) -> Result<serde_json::Value> {
        use sha2::{Digest, Sha256};
        use std::io::Read;
        let mut report = self.attachment_report(revision, name)?;
        let attachment = &self.attachments[name];
        let root = root.canonicalize()?;
        let paths = crate::fab::signoff::resolve_bundled_evidence(
            &root,
            std::slice::from_ref(&attachment.relative_path),
        )?;
        let path = paths[0].canonicalize()?;
        if !path.starts_with(&root) {
            return Err("resolved attachment escapes the evidence workspace".into());
        }
        let mut data = Vec::new();
        const MAX_BYTES: u64 = 64 * 1024 * 1024;
        std::fs::File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut data)?;
        if data.len() as u64 > MAX_BYTES {
            return Err("attachment exceeds the 64 MiB verification limit".into());
        }
        let digest = format!("{:x}", Sha256::digest(&data));
        report["actual_sha256"] = serde_json::json!(digest);
        report["outcome"] = serde_json::json!(if digest == attachment.sha256 {
            "content_verified"
        } else {
            "content_mismatch"
        });
        Ok(report)
    }

    pub(crate) fn has_attachments(&self) -> bool {
        !self.attachments.is_empty()
    }

    pub(crate) fn root_cause_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let cause = self
            .root_causes
            .get(name)
            .ok_or_else(|| format!("unknown failure root cause {name:?}"))?;
        Ok(serde_json::json!({
            "revision": revision, "root_cause_id": name, "incident_count": cause.incident_ids.len(),
            "incident_ids": cause.incident_ids, "cause": cause.cause, "evidence": cause.evidence,
            "owner_id": cause.owner_id, "outcome": "root_cause_linked",
        }))
    }

    pub(crate) fn root_cause_review(&self, revision: u64) -> Result<serde_json::Value> {
        let mut reports = Vec::new();
        let mut findings = Vec::new();
        for (name, cause) in &self.root_causes {
            reports.push(self.root_cause_report(revision, name)?);
            for incident in &cause.incident_ids {
                findings.push(serde_json::json!({
                    "root_cause_id":name,"incident_id":incident,
                    "summary":self.incidents[incident].summary,
                    "cause":cause.cause,"explanation":cause.evidence,
                }));
            }
        }
        Ok(serde_json::json!({"revision":revision,"reports":reports,"findings":findings}))
    }

    pub(crate) fn has_root_causes(&self) -> bool {
        !self.root_causes.is_empty()
    }

    pub(crate) fn closure_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let check = self
            .closure_checks
            .get(name)
            .ok_or_else(|| format!("unknown corrective closure {name:?}"))?;
        let unresolved: Vec<_> = check
            .verifications
            .iter()
            .filter_map(|(id, state)| (*state != Verification::Passed).then_some(id))
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"closure_id":name,"inputs":check,
            "unresolved_verifications":unresolved,
            "outcome":if unresolved.is_empty() { "closed" } else { "open" },
        }))
    }

    pub(crate) fn has_closure_checks(&self) -> bool {
        !self.closure_checks.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, catalog) in &self.mode_catalogs {
            id(name)?;
            catalog.validate()?;
        }
        for (name, attachment) in &self.attachments {
            id(name)?;
            attachment.validate(self)?;
        }
        for (name, cause) in &self.root_causes {
            id(name)?;
            cause.validate(self)?;
        }
        for (name, check) in &self.closure_checks {
            id(name)?;
            check.validate(self)?;
        }
        for (name, record) in &self.incidents {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Record a project-local incident under its stable case identifier.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetIncidentIntake {
    id: String,
    record: IncidentIntake,
}

impl SetIncidentIntake {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.failure_fixture.incidents.insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FailureMode {
    symptoms: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ModeCatalog {
    modes: BTreeMap<String, FailureMode>,
}

impl ModeCatalog {
    fn validate(&self) -> Result<()> {
        if !(1..=128).contains(&self.modes.len()) {
            return Err("failure mode catalogs require 1 to 128 modes".into());
        }
        for (name, mode) in &self.modes {
            id(name)?;
            if !(1..=64).contains(&mode.symptoms.len()) {
                return Err(format!("failure mode {name:?} requires 1 to 64 symptoms").into());
            }
            for symptom in &mode.symptoms {
                id(symptom)?;
            }
        }
        Ok(())
    }
}

/// Record candidate failure modes and the symptoms associated with each mode.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFailureModeCatalog {
    id: String,
    catalog: ModeCatalog,
}

impl SetFailureModeCatalog {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.catalog.validate()?;
        board
            .failure_fixture
            .mode_catalogs
            .insert(self.id, self.catalog);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FailureRootCause {
    incident_ids: BTreeSet<String>,
    cause: String,
    evidence: String,
    owner_id: String,
}

impl FailureRootCause {
    fn validate(&self, fixture: &FailureFixture) -> Result<()> {
        if self.incident_ids.is_empty() {
            return Err("a root cause must link at least one incident".into());
        }
        for incident_id in &self.incident_ids {
            if !fixture.incidents.contains_key(incident_id) {
                return Err(format!("unknown root cause incident {incident_id:?}").into());
            }
        }
        for (field, value, max) in [
            ("cause", &self.cause, 512),
            ("evidence", &self.evidence, 1024),
        ] {
            if !(1..=max).contains(&value.trim().len()) || value.chars().any(char::is_control) {
                return Err(
                    format!("root cause {field} must contain 1 to {max} printable bytes").into(),
                );
            }
        }
        id(&self.owner_id)?;
        Ok(())
    }
}

/// Save an authored root cause linked to one or more incident records.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFailureRootCause {
    id: String,
    root_cause: FailureRootCause,
}

impl SetFailureRootCause {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.root_cause.validate(&board.failure_fixture)?;
        board
            .failure_fixture
            .root_causes
            .insert(self.id, self.root_cause);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct EvidenceAttachment {
    incident_id: String,
    relative_path: String,
    sha256: String,
}

impl EvidenceAttachment {
    fn validate(&self, fixture: &FailureFixture) -> Result<()> {
        if !fixture.incidents.contains_key(&self.incident_id) {
            return Err(format!("unknown attachment incident {:?}", self.incident_id).into());
        }
        if !(1..=512).contains(&self.relative_path.len())
            || self.relative_path.contains(['\\', ':'])
            || self.relative_path.chars().any(char::is_control)
            || self
                .relative_path
                .split('/')
                .any(|part| matches!(part, "" | "." | ".."))
        {
            return Err(
                "attachment relative_path must name a member inside the evidence workspace".into(),
            );
        }
        if self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(
                "attachment sha256 must contain exactly 64 lowercase hexadecimal characters".into(),
            );
        }
        Ok(())
    }
}

/// Record an incident attachment and its content identity.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFailureAttachment {
    id: String,
    attachment: EvidenceAttachment,
}

impl SetFailureAttachment {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.attachment.validate(&board.failure_fixture)?;
        board
            .failure_fixture
            .attachments
            .insert(self.id, self.attachment);
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Verification {
    Pending,
    Passed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ClosureCheck {
    incident_id: String,
    verifications: BTreeMap<String, Verification>,
}

impl ClosureCheck {
    fn validate(&self, fixture: &FailureFixture) -> Result<()> {
        if !fixture.incidents.contains_key(&self.incident_id) {
            return Err(
                format!("unknown corrective action incident {:?}", self.incident_id).into(),
            );
        }
        if !(1..=128).contains(&self.verifications.len()) {
            return Err("corrective action closure requires 1 to 128 verification records".into());
        }
        for name in self.verifications.keys() {
            id(name)?;
        }
        Ok(())
    }
}

/// Record the verification states required to close a corrective action.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCorrectiveClosure {
    id: String,
    closure: ClosureCheck,
}

impl SetCorrectiveClosure {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.closure.validate(&board.failure_fixture)?;
        board
            .failure_fixture
            .closure_checks
            .insert(self.id, self.closure);
        Ok(())
    }
}
