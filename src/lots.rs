//! Board-local material traceability and lot study inputs.

use crate::model::{Board, Result, id};
mod genealogy;
pub use genealogy::{
    SetGenealogyHoldScope, SetGenealogyHoldTimeline, SetGenealogyPlacementHistory,
    SetGenealogyReelEdges, SetGenealogyReleaseEvidence, SetRegisteredMaterialReel,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct LotsFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    supplier_lots: BTreeMap<String, SupplierLotIdentity>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    reel_splits: BTreeMap<String, ReelSplit>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    genealogies: BTreeMap<String, PlacementGenealogy>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    registered_reels: BTreeMap<String, genealogy::RegisteredReel>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    reel_edges: BTreeMap<String, genealogy::ReelEdges>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    release_evidence: BTreeMap<String, genealogy::ReleaseEvidence>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    hold_timelines: BTreeMap<String, genealogy::HoldTimeline>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    hold_scopes: BTreeMap<String, genealogy::HoldScope>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    placement_histories: BTreeMap<String, genealogy::PlacementHistory>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    quarantines: BTreeMap<String, LotQuarantine>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    recall_scopes: BTreeMap<String, RecallScope>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SupplierLotIdentity {
    supplier: String,
    lot_code: String,
    received_units: u32,
}

impl SupplierLotIdentity {
    fn validate(&self) -> Result<()> {
        id(&self.supplier)?;
        id(&self.lot_code)?;
        if !(1..=1_000_000).contains(&self.received_units) {
            return Err("supplier lot quantity must be 1 to 1000000 units".into());
        }
        Ok(())
    }

    fn identity_key(&self) -> String {
        format!("{}:{}", self.supplier, self.lot_code)
    }
}

impl LotsFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_supplier_lots()
            && !self.has_reel_splits()
            && !self.has_genealogies()
            && !self.has_genealogy_reel_edges()
            && !self.has_release_evidence()
            && !self.has_hold_timelines()
            && !self.has_hold_scopes()
            && !self.has_placement_histories()
            && !self.has_quarantines()
            && !self.has_recall_scopes()
    }

    pub(crate) fn supplier_lot_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .supplier_lots
            .get(name)
            .ok_or_else(|| format!("unknown supplier lot identity {name:?}"))?;
        Ok(serde_json::json!({
            "revision":revision,"lot_id":name,"inputs":record,
            "supplier":record.supplier,"lot_code":record.lot_code,
            "received_units":record.received_units,
            "identity_key":record.identity_key(),"outcome":"supplier_lot_identified",
        }))
    }

    pub(crate) fn has_supplier_lots(&self) -> bool {
        !self.supplier_lots.is_empty()
    }

    pub(crate) fn reel_split_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .reel_splits
            .get(name)
            .ok_or_else(|| format!("unknown reel split {name:?}"))?;
        let child_reels: Vec<&str> = record
            .children
            .iter()
            .map(|child| child.reel.as_str())
            .collect();
        let child_quantities: Vec<u32> =
            record.children.iter().map(|child| child.quantity).collect();
        let child_total: u64 = record
            .children
            .iter()
            .map(|child| u64::from(child.quantity))
            .sum();
        let balanced = child_total == u64::from(record.parent_quantity);
        Ok(serde_json::json!({
            "revision":revision,"split_id":name,"inputs":record,
            "parent_reel":record.parent_reel,"parent_quantity":record.parent_quantity,
            "child_reels":child_reels,"child_quantities":child_quantities,
            "child_total":child_total,"balanced":balanced,
            "outcome":if balanced { "balanced_split" } else { "unbalanced_split" },
        }))
    }

    pub(crate) fn has_reel_splits(&self) -> bool {
        !self.reel_splits.is_empty()
    }

    pub(crate) fn genealogy_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .genealogies
            .get(name)
            .ok_or_else(|| format!("unknown placement genealogy {name:?}"))?;
        let references: Vec<&str> = record
            .placements
            .iter()
            .map(|placement| placement.reference.as_str())
            .collect();
        let reels: Vec<&str> = record
            .placements
            .iter()
            .map(|placement| placement.reel.as_str())
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"genealogy_id":name,"inputs":record,"unit":record.unit,
            "references":references,"reels":reels,
            "placement_count":record.placements.len(),"outcome":"traced_to_reels",
        }))
    }

    pub(crate) fn genealogy_reel_edges_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let edges = self
            .reel_edges
            .get(name)
            .ok_or_else(|| format!("unknown genealogy edge record {name:?}"))?;
        Ok(edges.report(revision, name, self))
    }

    pub(crate) fn has_placement_histories(&self) -> bool {
        !self.placement_histories.is_empty()
    }

    pub(crate) fn genealogy_placement_history_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .placement_histories
            .get(name)
            .ok_or_else(|| format!("unknown placement histories record {name:?}"))?;
        Ok(record.report(revision, name, self))
    }

    pub(crate) fn has_hold_scopes(&self) -> bool {
        !self.hold_scopes.is_empty()
    }

    pub(crate) fn genealogy_hold_scope_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .hold_scopes
            .get(name)
            .ok_or_else(|| format!("unknown hold scopes record {name:?}"))?;
        Ok(record.report(revision, name, self))
    }

    pub(crate) fn has_hold_timelines(&self) -> bool {
        !self.hold_timelines.is_empty()
    }

    pub(crate) fn genealogy_hold_timeline_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .hold_timelines
            .get(name)
            .ok_or_else(|| format!("unknown hold timelines record {name:?}"))?;
        Ok(record.report(revision, name))
    }

    pub(crate) fn has_release_evidence(&self) -> bool {
        !self.release_evidence.is_empty()
    }

    pub(crate) fn genealogy_release_evidence_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .release_evidence
            .get(name)
            .ok_or_else(|| format!("unknown release evidence record {name:?}"))?;
        Ok(record.report(revision, name))
    }

    pub(crate) fn has_genealogy_reel_edges(&self) -> bool {
        !self.reel_edges.is_empty() || !self.registered_reels.is_empty()
    }

    pub(crate) fn has_genealogies(&self) -> bool {
        !self.genealogies.is_empty()
    }

    pub(crate) fn quarantine_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .quarantines
            .get(name)
            .ok_or_else(|| format!("unknown lot quarantine {name:?}"))?;
        let can_supply = !record.blocked;
        Ok(serde_json::json!({
            "revision":revision,"quarantine_id":name,"inputs":record,"reel":record.reel,
            "requested_job":record.requested_job,"blocked":record.blocked,
            "can_supply":can_supply,
            "outcome":if can_supply { "job_allowed" } else { "job_blocked" },
        }))
    }

    pub(crate) fn quarantine_ids(&self) -> impl Iterator<Item = &str> {
        self.quarantines.keys().map(String::as_str)
    }

    pub(crate) fn has_quarantines(&self) -> bool {
        !self.quarantines.is_empty()
    }

    pub(crate) fn recall_scope_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .recall_scopes
            .get(name)
            .ok_or_else(|| format!("unknown recall scope {name:?}"))?;
        let affected_units: Vec<&str> = record
            .units
            .iter()
            .filter(|unit| unit.lots.iter().any(|lot| lot == &record.affected_lot))
            .map(|unit| unit.unit.as_str())
            .collect();
        let affected_count = affected_units.len();
        let outcome = if affected_count == 0 {
            "no_units_affected"
        } else {
            "recall_limited"
        };
        Ok(serde_json::json!({
            "revision":revision,"scope_id":name,"inputs":record,
            "affected_lot":record.affected_lot,"affected_units":affected_units,
            "affected_count":affected_count,"outcome":outcome,
        }))
    }

    pub(crate) fn has_recall_scopes(&self) -> bool {
        !self.recall_scopes.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, record) in &self.supplier_lots {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.reel_splits {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.registered_reels {
            id(name)?;
            record.validate(self)?;
        }
        for (name, record) in &self.placement_histories {
            id(name)?;
            record.validate(self)?;
        }
        for (name, record) in &self.hold_scopes {
            id(name)?;
            record.validate(self)?;
        }
        for (name, record) in &self.hold_timelines {
            id(name)?;
            record.validate(self)?;
        }
        for (name, record) in &self.release_evidence {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.reel_edges {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.genealogies {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.quarantines {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.recall_scopes {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Record a supplier lot identity for material traceability.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSupplierLotIdentity {
    id: String,
    record: SupplierLotIdentity,
}

impl SetSupplierLotIdentity {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .lots_fixture
            .supplier_lots
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ReelSplitChild {
    reel: String,
    quantity: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ReelSplit {
    parent_reel: String,
    parent_quantity: u32,
    children: Vec<ReelSplitChild>,
}

impl ReelSplit {
    fn validate(&self) -> Result<()> {
        id(&self.parent_reel)?;
        if !(1..=1_000_000).contains(&self.parent_quantity) {
            return Err("parent reel quantity must be 1 to 1000000 units".into());
        }
        if self.children.is_empty() {
            return Err("reel split requires at least one child reel".into());
        }
        for child in &self.children {
            id(&child.reel)?;
            if !(1..=1_000_000).contains(&child.quantity) {
                return Err("child reel quantity must be 1 to 1000000 units".into());
            }
        }
        Ok(())
    }
}

/// Record a parent reel's split into child reel quantities.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetReelSplit {
    id: String,
    record: ReelSplit,
}

impl SetReelSplit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.lots_fixture.reel_splits.insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct UnitPlacement {
    reference: String,
    reel: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PlacementGenealogy {
    unit: String,
    placements: Vec<UnitPlacement>,
}

impl PlacementGenealogy {
    fn validate(&self) -> Result<()> {
        id(&self.unit)?;
        if self.placements.is_empty() {
            return Err("placement genealogy requires at least one placement".into());
        }
        for placement in &self.placements {
            id(&placement.reference)?;
            id(&placement.reel)?;
        }
        Ok(())
    }
}

/// Record a unit's component placements and their source reels.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPlacementGenealogy {
    id: String,
    record: PlacementGenealogy,
}

impl SetPlacementGenealogy {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.lots_fixture.genealogies.insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LotQuarantine {
    reel: String,
    requested_job: String,
    blocked: bool,
}

impl LotQuarantine {
    fn validate(&self) -> Result<()> {
        id(&self.reel)?;
        id(&self.requested_job)?;
        Ok(())
    }
}

/// Record a reel quarantine state and the job requesting that reel.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetLotQuarantine {
    id: String,
    record: LotQuarantine,
}

impl SetLotQuarantine {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.lots_fixture.quarantines.insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RecallUnit {
    unit: String,
    lots: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RecallScope {
    affected_lot: String,
    units: Vec<RecallUnit>,
}

impl RecallScope {
    fn validate(&self) -> Result<()> {
        id(&self.affected_lot)?;
        if self.units.is_empty() {
            return Err("recall scope requires at least one unit".into());
        }
        for unit in &self.units {
            id(&unit.unit)?;
            if unit.lots.is_empty() {
                return Err("recall scope unit must list at least one lot".into());
            }
            for lot in &unit.lots {
                id(lot)?;
            }
        }
        Ok(())
    }
}

/// Record a recall scope mapping units to the lots they consumed.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetRecallScope {
    id: String,
    record: RecallScope,
}

impl SetRecallScope {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .lots_fixture
            .recall_scopes
            .insert(self.id, self.record);
        Ok(())
    }
}
