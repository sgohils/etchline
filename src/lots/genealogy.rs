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

impl HoldScope {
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
