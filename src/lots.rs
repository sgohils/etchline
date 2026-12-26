//! Board-local material traceability and lot study inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct LotsFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    supplier_lots: BTreeMap<String, SupplierLotIdentity>,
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

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, record) in &self.supplier_lots {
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
