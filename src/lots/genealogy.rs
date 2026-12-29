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
