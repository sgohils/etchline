use super::{Board, Result, SourcingFixture, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BidScenario {
    item_id: String,
    comparison_currency: String,
    evaluation_day: u32,
    due_day: u32,
    required_units: u32,
    bids: BTreeMap<String, SupplierBid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SupplierBid {
    quote_id: String,
    quote_currency: String,
    available_day: u32,
    available_units: u32,
}

fn validate_currency(code: &str) -> Result<()> {
    if code.len() != 3 || !code.bytes().all(|letter| letter.is_ascii_uppercase()) {
        return Err(format!("invalid three-letter currency code {code:?}").into());
    }
    Ok(())
}

impl BidScenario {
    pub(super) fn validate(&self, sourcing: &SourcingFixture) -> Result<()> {
        id(&self.item_id)?;
        validate_currency(&self.comparison_currency)?;
        if !(1..=1_000_000).contains(&self.required_units) || !(1..=128).contains(&self.bids.len())
        {
            return Err("bid scenario requires 1 to 1000000 units and 1 to 128 bids".into());
        }
        for (id_value, bid) in &self.bids {
            id(id_value)?;
            id(&bid.quote_id)?;
            validate_currency(&bid.quote_currency)?;
            let quote = sourcing.quotes.get(&bid.quote_id).ok_or_else(|| {
                format!(
                    "bid {id_value:?} has unknown supplier quote {:?}",
                    bid.quote_id
                )
            })?;
            if quote.item != self.item_id {
                return Err(format!("bid {id_value:?} quotes a different item").into());
            }
        }
        Ok(())
    }
}

/// Record local supplier bids and their native dated quote references.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetProcurementBids {
    id: String,
    record: BidScenario,
}

impl SetProcurementBids {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate(&board.sourcing_fixture)?;
        board
            .sourcing_fixture
            .procurement_bids
            .insert(self.id, self.record);
        Ok(())
    }
}
