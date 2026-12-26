//! Board-local procurement scenarios.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SourcingFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    quotes: BTreeMap<String, DatedSupplierQuote>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DatedSupplierQuote {
    item: String,
    supplier: String,
    issued_day: u32,
    expires_day: u32,
    evaluation_day: u32,
    unit_price_minor: u32,
}

impl DatedSupplierQuote {
    fn validate(&self) -> Result<()> {
        id(&self.item)?;
        id(&self.supplier)?;
        if self.issued_day > self.expires_day
            || self.expires_day > 3650
            || self.evaluation_day > 3650
        {
            return Err("quote validity must be ordered within scenario days 0 to 3650".into());
        }
        Ok(())
    }
}

impl SourcingFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_quotes()
    }

    pub(crate) fn quote_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let quote = self
            .quotes
            .get(name)
            .ok_or_else(|| format!("unknown supplier quote {name:?}"))?;
        let status = if quote.evaluation_day < quote.issued_day {
            "not_yet_valid"
        } else if quote.evaluation_day > quote.expires_day {
            "expired"
        } else {
            "eligible"
        };
        Ok(serde_json::json!({
            "revision":revision,"quote_id":name,"inputs":quote,
            "eligible":status == "eligible","outcome":status,
        }))
    }

    pub(crate) fn has_quotes(&self) -> bool {
        !self.quotes.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, record) in &self.quotes {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Record the supplier quote and its inclusive validity window.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDatedSupplierQuote {
    id: String,
    record: DatedSupplierQuote,
}

impl SetDatedSupplierQuote {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.sourcing_fixture.quotes.insert(self.id, self.record);
        Ok(())
    }
}
