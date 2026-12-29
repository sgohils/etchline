use super::{Board, LotsFixture, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RegisteredReel {
    supplier_lot_id: String,
}

impl RegisteredReel {
    pub(super) fn validate(&self, lots: &LotsFixture) -> Result<()> {
        id(&self.supplier_lot_id)?;
        if !lots.supplier_lots.contains_key(&self.supplier_lot_id) {
            return Err(format!("unknown supplier lot {:?}", self.supplier_lot_id).into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReelEdges {
    serial_id: String,
    edges: BTreeMap<String, ReelParent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ReelParent {
    parent_id: String,
}

impl ReelEdges {
    pub(super) fn report(
        &self,
        revision: u64,
        name: &str,
        lots: &LotsFixture,
    ) -> serde_json::Value {
        let mut verified = 0;
        let mut edges = BTreeMap::new();
        for (edge, parent) in &self.edges {
            let source = lots.registered_reels.get(&parent.parent_id);
            verified += usize::from(source.is_some());
            edges.insert(
                edge,
                serde_json::json!({
                    "input_source":{"serial_id":self.serial_id,"edge_id":edge,"parent_id":parent.parent_id},
                "parent_id":parent.parent_id,"source_verified":source.is_some(),
                    "status":if source.is_some() {"resolved"} else {"unresolved"},
                    "supplier_lot_id":source.map(|reel|reel.supplier_lot_id.as_str()),
                }),
            );
        }
        serde_json::json!({"revision":revision,"record_id":name,"serial_id":self.serial_id,
            "verified_source_count":verified,"edges":edges})
    }

    pub(super) fn validate(&self) -> Result<()> {
        id(&self.serial_id)?;
        if !(1..=128).contains(&self.edges.len()) {
            return Err("a serial genealogy requires 1 to 128 reel edges".into());
        }
        for (edge, parent) in &self.edges {
            id(edge)?;
            id(&parent.parent_id)?;
        }
        Ok(())
    }
}

/// Record a reel identity from an existing local supplier lot.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetRegisteredMaterialReel {
    id: String,
    record: RegisteredReel,
}

impl SetRegisteredMaterialReel {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate(&board.lots_fixture)?;
        board
            .lots_fixture
            .registered_reels
            .insert(self.id, self.record);
        Ok(())
    }
}

/// Record a serial's declared parent reel edges for later validation.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetGenealogyReelEdges {
    id: String,
    record: ReelEdges,
}

impl SetGenealogyReelEdges {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.lots_fixture.reel_edges.insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PlacementHistory {
    serial_id: String,
    selected_placement_revision: u64,
    placements: BTreeMap<String, RevisionedPlacement>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RevisionedPlacement {
    reference: String,
    reel_id: String,
    placement_revision: u64,
}

impl PlacementHistory {
    pub(super) fn report(
        &self,
        revision: u64,
        name: &str,
        lots: &LotsFixture,
    ) -> serde_json::Value {
        let mut selected: BTreeMap<&str, (&str, &RevisionedPlacement)> = BTreeMap::new();
        for (event, placement) in &self.placements {
            if placement.placement_revision <= self.selected_placement_revision
                && selected
                    .get(placement.reference.as_str())
                    .is_none_or(|(_, previous)| {
                        placement.placement_revision > previous.placement_revision
                    })
            {
                selected.insert(&placement.reference, (event, placement));
            }
        }
        let resolved: BTreeMap<_, _> = selected
            .into_iter()
            .map(|(reference, (event, placement))| {
                let reel = lots.registered_reels.get(&placement.reel_id);
                (
                    reference,
                    serde_json::json!({"event_id":event,"reel_id":placement.reel_id,
                "placement_revision":placement.placement_revision,
                "input_source":{"serial_id":self.serial_id,"reference":reference,
                    "event_id":event,"reel_id":placement.reel_id,"placement_revision":placement.placement_revision},
                "supplier_lot_id":reel.map(|record|record.supplier_lot_id.as_str())}),
                )
            })
            .collect();
        serde_json::json!({"revision":revision,"record_id":name,"serial_id":self.serial_id,
            "selected_placement_revision":self.selected_placement_revision,"placements":resolved})
    }

    pub(super) fn validate(&self, lots: &LotsFixture) -> Result<()> {
        id(&self.serial_id)?;
        if self.selected_placement_revision == 0 || !(1..=256).contains(&self.placements.len()) {
            return Err("a placement genealogy requires a positive selected revision and 1 to 256 placements".into());
        }
        let mut revisions = std::collections::BTreeSet::new();
        for (event, placement) in &self.placements {
            id(event)?;
            id(&placement.reference)?;
            id(&placement.reel_id)?;
            if !lots.registered_reels.contains_key(&placement.reel_id) {
                return Err(format!(
                    "placement {event:?} references unregistered reel {:?}",
                    placement.reel_id
                )
                .into());
            }
            if placement.placement_revision == 0
                || !revisions.insert((&placement.reference, placement.placement_revision))
            {
                return Err(format!(
                    "placement {event:?} has an invalid or duplicate reference revision"
                )
                .into());
            }
        }
        Ok(())
    }
}

/// Store the local placement histories record and its authored identifiers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetGenealogyPlacementHistory {
    id: String,
    record: PlacementHistory,
}

impl SetGenealogyPlacementHistory {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate(&board.lots_fixture)?;
        board
            .lots_fixture
            .placement_histories
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HoldScope {
    hold_id: String,
    hold_roots: BTreeMap<String, String>,
    genealogy_ids: std::collections::BTreeSet<String>,
}

#[derive(Clone, Copy, Serialize)]
struct SplitHop<'a> {
    split_id: &'a str,
    from_reel_id: &'a str,
    to_reel_id: &'a str,
}

struct SplitGraph<'a> {
    outgoing: BTreeMap<&'a str, Vec<SplitHop<'a>>>,
}

impl<'a> SplitGraph<'a> {
    fn from_lots(lots: &'a LotsFixture) -> Self {
        let mut outgoing: BTreeMap<&str, Vec<SplitHop<'_>>> = BTreeMap::new();
        for (split_id, split) in &lots.reel_splits {
            if !lots.registered_reels.contains_key(&split.parent_reel) {
                continue;
            }
            for child in &split.children {
                if lots.registered_reels.contains_key(&child.reel) {
                    outgoing
                        .entry(&split.parent_reel)
                        .or_default()
                        .push(SplitHop {
                            split_id,
                            from_reel_id: &split.parent_reel,
                            to_reel_id: &child.reel,
                        });
                }
            }
        }
        for children in outgoing.values_mut() {
            children.sort_by_key(|hop| (hop.split_id, hop.to_reel_id));
        }
        Self { outgoing }
    }

    fn reachable(&self, root: &'a str) -> BTreeMap<&'a str, Option<SplitHop<'a>>> {
        use std::collections::{VecDeque, btree_map::Entry};
        let mut visited = BTreeMap::from([(root, None)]);
        let mut pending = VecDeque::from([root]);
        while let Some(reel) = pending.pop_front() {
            for hop in self.outgoing.get(reel).into_iter().flatten() {
                if let Entry::Vacant(entry) = visited.entry(hop.to_reel_id) {
                    entry.insert(Some(*hop));
                    pending.push_back(hop.to_reel_id);
                }
            }
        }
        visited
    }
}

fn split_path<'a>(
    reels: &BTreeMap<&'a str, Option<SplitHop<'a>>>,
    target: &'a str,
) -> Vec<SplitHop<'a>> {
    let mut hops = Vec::new();
    let mut reel = target;
    while let Some(Some(hop)) = reels.get(reel) {
        hops.push(*hop);
        reel = hop.from_reel_id;
    }
    hops.reverse();
    hops
}

impl HoldScope {
    pub(super) fn report(
        &self,
        revision: u64,
        name: &str,
        lots: &LotsFixture,
    ) -> serde_json::Value {
        let graph = SplitGraph::from_lots(lots);
        let reachable: BTreeMap<_, _> = self
            .hold_roots
            .iter()
            .map(|(hold, root)| (hold.as_str(), graph.reachable(root)))
            .collect();
        let mut affected = std::collections::BTreeSet::new();
        let mut eligible = std::collections::BTreeSet::new();
        let mut serials = BTreeMap::new();
        for genealogy_id in &self.genealogy_ids {
            let Some(genealogy) = lots.reel_edges.get(genealogy_id) else {
                continue;
            };
            let mut holds = std::collections::BTreeSet::new();
            let mut unresolved_reels = std::collections::BTreeSet::new();
            let mut hold_paths = Vec::new();
            for (edge_id, parent) in &genealogy.edges {
                if !lots.registered_reels.contains_key(&parent.parent_id) {
                    unresolved_reels.insert(&parent.parent_id);
                }
                for (hold, reels) in &reachable {
                    if reels.contains_key(parent.parent_id.as_str()) {
                        holds.insert(*hold);
                        hold_paths.push(serde_json::json!({"hold_id":hold,"root_reel_id":self.hold_roots[*hold],
                            "edge_id":edge_id,"serial_id":genealogy.serial_id,"reel_id":parent.parent_id,
                            "splits":split_path(reels,&parent.parent_id)}));
                    }
                }
            }
            if holds.contains(self.hold_id.as_str()) {
                affected.insert(&genealogy.serial_id);
            }
            if holds.is_empty() && unresolved_reels.is_empty() {
                eligible.insert(&genealogy.serial_id);
            }
            serials.insert(&genealogy.serial_id,serde_json::json!({
                "genealogy_id":genealogy_id,"hold_ids":holds,"unresolved_reel_ids":unresolved_reels,
                "hold_paths":hold_paths
            }));
        }
        serde_json::json!({"revision":revision,"record_id":name,"hold_id":self.hold_id,
            "hold_roots":self.hold_roots,"serials":serials,
            "affected_serials":affected,"eligible_serials":eligible})
    }

    pub(super) fn validate(&self, lots: &LotsFixture) -> Result<()> {
        id(&self.hold_id)?;
        if !(1..=32).contains(&self.hold_roots.len())
            || !self.hold_roots.contains_key(&self.hold_id)
        {
            return Err("hold scope requires 1 to 32 hold roots and a known selected hold".into());
        }
        for (hold, reel) in &self.hold_roots {
            id(hold)?;
            id(reel)?;
            if !lots.registered_reels.contains_key(reel) {
                return Err(format!("hold {hold:?} references unregistered reel {reel:?}").into());
            }
        }
        if !(1..=128).contains(&self.genealogy_ids.len()) {
            return Err("hold scope requires 1 to 128 serial genealogies".into());
        }
        let mut serials = std::collections::BTreeSet::new();
        for name in &self.genealogy_ids {
            let genealogy = lots
                .reel_edges
                .get(name)
                .ok_or_else(|| format!("unknown serial genealogy {name:?}"))?;
            if !serials.insert(&genealogy.serial_id) {
                return Err(format!(
                    "hold scope has multiple records for serial {:?}",
                    genealogy.serial_id
                )
                .into());
            }
        }
        Ok(())
    }
}

/// Store the local hold scopes record and its authored identifiers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetGenealogyHoldScope {
    id: String,
    record: HoldScope,
}

impl SetGenealogyHoldScope {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate(&board.lots_fixture)?;
        board.lots_fixture.hold_scopes.insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HoldTimeline {
    reel_id: String,
    selected_event: u64,
    decisions: BTreeMap<String, HoldDecision>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct HoldDecision {
    disposition: HoldDisposition,
    effective_event: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    supersedes: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum HoldDisposition {
    Hold,
    Release,
}

impl HoldTimeline {
    pub(super) fn report(&self, revision: u64, name: &str) -> serde_json::Value {
        let effective: BTreeMap<_, _> = self
            .decisions
            .iter()
            .filter(|(_, entry)| entry.effective_event <= self.selected_event)
            .collect();
        let superseded: std::collections::BTreeSet<_> = effective
            .values()
            .filter_map(|decision| decision.supersedes.as_ref())
            .collect();
        let held: BTreeMap<_, _> = effective
            .iter()
            .filter_map(|(id, decision)| {
                (decision.disposition == HoldDisposition::Hold && !superseded.contains(*id))
                    .then_some((*id, *decision))
            })
            .collect();
        let releases: BTreeMap<_, _> = effective
            .iter()
            .filter_map(|(id, decision)| {
                (decision.disposition == HoldDisposition::Release).then_some((*id, *decision))
            })
            .collect();
        let mut conflicting = std::collections::BTreeSet::new();
        for (release_id, release) in &releases {
            if release.supersedes.is_none() {
                for (hold_id, hold) in &held {
                    if hold.effective_event <= release.effective_event {
                        conflicting.insert(*release_id);
                        conflicting.insert(*hold_id);
                    }
                }
            }
        }
        let outcome = if !conflicting.is_empty() {
            "held_pending_disposition"
        } else if !held.is_empty() {
            "held"
        } else if !releases.is_empty() {
            "released"
        } else {
            "no_effective_decision"
        };
        let decision_sources: Vec<_> = effective
            .iter()
            .map(|(id, decision)| {
                serde_json::json!({
                    "decision_id":id,"reel_id":self.reel_id,"disposition":decision.disposition,
                    "effective_event":decision.effective_event,"supersedes":decision.supersedes
                })
            })
            .collect();
        serde_json::json!({"revision":revision,"record_id":name,"reel_id":self.reel_id,
            "selected_event":self.selected_event,"decisions":effective,"input_sources":decision_sources,
            "is_held":!held.is_empty(),"conflicting_decision_ids":conflicting,"outcome":outcome})
    }

    pub(super) fn validate(&self, lots: &LotsFixture) -> Result<()> {
        id(&self.reel_id)?;
        if !lots.registered_reels.contains_key(&self.reel_id) {
            return Err(format!("unknown reel {:?}", self.reel_id).into());
        }
        if self.selected_event == 0 || !(1..=128).contains(&self.decisions.len()) {
            return Err(
                "hold timeline requires a positive selected event and 1 to 128 decisions".into(),
            );
        }
        for (decision_id, decision) in &self.decisions {
            id(decision_id)?;
            if decision.effective_event == 0 {
                return Err(format!(
                    "decision {decision_id:?} requires a positive effective_event"
                )
                .into());
            }
            if let Some(previous) = &decision.supersedes {
                let prior = self.decisions.get(previous);
                if decision.disposition != HoldDisposition::Release
                    || !prior.is_some_and(|target| {
                        target.disposition == HoldDisposition::Hold
                            && target.effective_event < decision.effective_event
                    })
                {
                    return Err(format!(
                        "decision {decision_id:?} must supersede a named earlier hold"
                    )
                    .into());
                }
            }
        }
        Ok(())
    }
}

/// Store the local hold timelines record and its authored identifiers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetGenealogyHoldTimeline {
    id: String,
    record: HoldTimeline,
}

impl SetGenealogyHoldTimeline {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate(&board.lots_fixture)?;
        board
            .lots_fixture
            .hold_timelines
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReleaseEvidence {
    release_id: String,
    required_evidence_ids: BTreeMap<String, EvidenceKind>,
    evidence_records: BTreeMap<String, RecordedReleaseEvidence>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum EvidenceKind {
    SignedInspection,
    VerifiedRetest,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum RecordedReleaseEvidence {
    SignedInspection {
        signer_id: String,
        signature_record_id: String,
        passed: bool,
    },
    VerifiedRetest {
        retest_run_id: String,
        verification_id: String,
        passed: bool,
    },
}

impl RecordedReleaseEvidence {
    fn satisfies(&self, kind: EvidenceKind) -> bool {
        matches!(
            (self, kind),
            (
                Self::SignedInspection { passed: true, .. },
                EvidenceKind::SignedInspection
            ) | (
                Self::VerifiedRetest { passed: true, .. },
                EvidenceKind::VerifiedRetest
            )
        )
    }

    fn validate(&self) -> Result<()> {
        match self {
            Self::SignedInspection {
                signer_id,
                signature_record_id,
                ..
            } => {
                id(signer_id)?;
                id(signature_record_id)?;
            }
            Self::VerifiedRetest {
                retest_run_id,
                verification_id,
                ..
            } => {
                id(retest_run_id)?;
                id(verification_id)?;
            }
        }
        Ok(())
    }
}

impl ReleaseEvidence {
    pub(super) fn report(&self, revision: u64, name: &str) -> serde_json::Value {
        let mut missing = Vec::new();
        let mut invalid = Vec::new();
        let mut sources = BTreeMap::new();
        for (evidence_id, kind) in &self.required_evidence_ids {
            let record = self.evidence_records.get(evidence_id);
            let status = match record {
                None => {
                    missing.push(evidence_id);
                    "missing"
                }
                Some(record) if !record.satisfies(*kind) => {
                    invalid.push(evidence_id);
                    "invalid"
                }
                Some(_) => "satisfied",
            };
            sources.insert(
                evidence_id,
                serde_json::json!({"release_id":self.release_id,
                "evidence_id":evidence_id,"required_kind":kind,"record":record,"status":status}),
            );
        }
        let complete = missing.is_empty() && invalid.is_empty();
        serde_json::json!({"revision":revision,"record_id":name,"release_id":self.release_id,
            "outcome":if complete {"evidence_complete"} else {"release_blocked"},
            "missing_evidence_ids":missing,"invalid_evidence_ids":invalid,"evidence_sources":sources})
    }

    pub(super) fn validate(&self) -> Result<()> {
        id(&self.release_id)?;
        if !(1..=64).contains(&self.required_evidence_ids.len())
            || self.evidence_records.len() > 128
        {
            return Err(
                "release requires 1 to 64 evidence IDs and at most 128 evidence records".into(),
            );
        }
        for required in self.required_evidence_ids.keys() {
            id(required)?;
        }
        for (record_id, record) in &self.evidence_records {
            id(record_id)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Store the local release evidence record and its authored identifiers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetGenealogyReleaseEvidence {
    id: String,
    record: ReleaseEvidence,
}

impl SetGenealogyReleaseEvidence {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .lots_fixture
            .release_evidence
            .insert(self.id, self.record);
        Ok(())
    }
}
