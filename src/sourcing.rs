//! Board-local procurement scenarios.

use crate::model::{Board, Result, id};
mod procurement_bids;
pub use procurement_bids::SetProcurementBids;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SourcingFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    quotes: BTreeMap<String, DatedSupplierQuote>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    procurement_bids: BTreeMap<String, procurement_bids::BidScenario>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    price_breaks: BTreeMap<String, QuantityPriceBreaks>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    currency_snapshots: BTreeMap<String, CurrencySnapshot>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    split_orders: BTreeMap<String, SplitOrderCosting>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    lead_time_changes: BTreeMap<String, LeadTimeAlternatives>,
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
    fn status_on(&self, day: u32) -> &'static str {
        if day < self.issued_day {
            "not_yet_valid"
        } else if day > self.expires_day {
            "expired"
        } else {
            "eligible"
        }
    }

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
            && !self.has_procurement_bids()
            && !self.has_price_breaks()
            && !self.has_currency_snapshots()
            && !self.has_split_orders()
            && !self.has_lead_time_changes()
    }

    pub(crate) fn quote_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let quote = self
            .quotes
            .get(name)
            .ok_or_else(|| format!("unknown supplier quote {name:?}"))?;
        let status = quote.status_on(quote.evaluation_day);
        Ok(serde_json::json!({
            "revision":revision,"quote_id":name,"inputs":quote,
            "eligible":status == "eligible","outcome":status,
        }))
    }

    pub(crate) fn procurement_bid_ranking_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .procurement_bids
            .get(name)
            .ok_or_else(|| format!("unknown procurement bid scenario {name:?}"))?;
        record.report(revision, name, self)
    }

    pub(crate) fn has_procurement_bids(&self) -> bool {
        !self.procurement_bids.is_empty()
    }

    pub(crate) fn has_quotes(&self) -> bool {
        !self.quotes.is_empty()
    }

    pub(crate) fn price_break_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let order = self
            .price_breaks
            .get(name)
            .ok_or_else(|| format!("unknown price break record {name:?}"))?;
        let selected = order
            .tiers
            .iter()
            .rev()
            .find(|tier| tier.minimum_quantity <= order.quantity);
        let total =
            selected.map(|tier| u64::from(order.quantity) * u64::from(tier.unit_price_minor));
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":order,
            "selected_tier":selected,"total_minor":total,
            "outcome":if selected.is_some() { "tier_selected" } else { "below_minimum" },
        }))
    }

    pub(crate) fn has_price_breaks(&self) -> bool {
        !self.price_breaks.is_empty()
    }

    pub(crate) fn currency_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let snapshot = self
            .currency_snapshots
            .get(name)
            .ok_or_else(|| format!("unknown currency snapshot {name:?}"))?;
        let denominator = u64::from(snapshot.denominator);
        let scaled = u64::from(snapshot.source_minor) * u64::from(snapshot.numerator);
        let converted = (scaled + denominator / 2) / denominator;
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":name,"inputs":snapshot,
            "target_minor":converted,"rounding":"nearest_half_up","outcome":"converted",
        }))
    }

    pub(crate) fn has_currency_snapshots(&self) -> bool {
        !self.currency_snapshots.is_empty()
    }

    pub(crate) fn split_order_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let costing = self
            .split_orders
            .get(name)
            .ok_or_else(|| format!("unknown split order costing {name:?}"))?;
        let mut suppliers = Vec::new();
        let mut total_minor = 0_u64;
        for allocation in &costing.allocations {
            let goods_minor = u64::from(allocation.quantity) * u64::from(allocation.unit_minor);
            let supplier_total = goods_minor + u64::from(allocation.fixed_fee_minor);
            total_minor += supplier_total;
            suppliers.push(serde_json::json!({
                "supplier_id":allocation.supplier_id,"quantity":allocation.quantity,
                "goods_minor":goods_minor,"fixed_fee_minor":allocation.fixed_fee_minor,
                "total_minor":supplier_total,
            }));
        }
        suppliers.sort_by(|left, right| {
            left["supplier_id"]
                .as_str()
                .cmp(&right["supplier_id"].as_str())
        });
        Ok(
            serde_json::json!({"revision":revision,"costing_id":name,"inputs":costing,
            "suppliers":suppliers,"total_minor":total_minor,"outcome":"costed"}),
        )
    }

    pub(crate) fn has_split_orders(&self) -> bool {
        !self.split_orders.is_empty()
    }

    pub(crate) fn lead_time_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .lead_time_changes
            .get(name)
            .ok_or_else(|| format!("unknown lead time alternatives {name:?}"))?;
        let selected = record
            .alternatives
            .iter()
            .min_by_key(|option| {
                (
                    option.lead_time_days,
                    option.additional_cost_minor,
                    option.id.as_str(),
                )
            })
            .ok_or("lead time alternatives require at least one option")?;
        let total_cost_minor =
            u64::from(record.baseline_cost_minor) + u64::from(selected.additional_cost_minor);
        Ok(serde_json::json!({
            "revision":revision,"alternatives_id":name,"inputs":record,
            "item":record.item,"baseline_lead_time_days":record.baseline_lead_time_days,
            "baseline_cost_minor":record.baseline_cost_minor,
            "selected_option":selected.id,"lead_time_days":selected.lead_time_days,
            "additional_cost_minor":selected.additional_cost_minor,
            "total_cost_minor":total_cost_minor,"outcome":"alternative_selected",
        }))
    }

    pub(crate) fn has_lead_time_changes(&self) -> bool {
        !self.lead_time_changes.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, record) in &self.price_breaks {
            id(name)?;
            record.validate()?;
        }
        for (name, costing) in &self.split_orders {
            id(name)?;
            costing.validate()?;
        }
        for (name, alternatives) in &self.lead_time_changes {
            id(name)?;
            alternatives.validate()?;
        }
        for (name, snapshot) in &self.currency_snapshots {
            id(name)?;
            snapshot.validate()?;
        }
        for (name, record) in &self.procurement_bids {
            id(name)?;
            record.validate(self)?;
        }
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

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PriceTier {
    minimum_quantity: u32,
    unit_price_minor: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct QuantityPriceBreaks {
    quote_id: String,
    quantity: u32,
    tiers: Vec<PriceTier>,
}

impl QuantityPriceBreaks {
    fn validate(&self) -> Result<()> {
        id(&self.quote_id)?;
        if self.quantity == 0 || !(1..=128).contains(&self.tiers.len()) {
            return Err("price breaks require a positive quantity and 1 to 128 tiers".into());
        }
        if self.tiers[0].minimum_quantity == 0
            || self
                .tiers
                .windows(2)
                .any(|pair| pair[0].minimum_quantity >= pair[1].minimum_quantity)
        {
            return Err(
                "price break minimum quantities must be positive and strictly increasing".into(),
            );
        }
        Ok(())
    }
}

/// Record the requested quantity and ordered minimum quantities from a supplier quote.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetQuantityPriceBreaks {
    id: String,
    record: QuantityPriceBreaks,
}

impl SetQuantityPriceBreaks {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .sourcing_fixture
            .price_breaks
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CurrencySnapshot {
    source_currency: String,
    target_currency: String,
    source_minor: u32,
    numerator: u32,
    denominator: u32,
}

impl CurrencySnapshot {
    fn validate(&self) -> Result<()> {
        for code in [&self.source_currency, &self.target_currency] {
            if code.len() != 3 || !code.bytes().all(|byte| byte.is_ascii_uppercase()) {
                return Err("currency code must be three uppercase ASCII letters".into());
            }
        }
        if self.numerator == 0 || self.denominator == 0 {
            return Err("currency rate numerator and denominator must be positive".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SplitOrderCosting {
    allocations: Vec<SplitOrderAllocation>,
    assumptions: SplitOrderAssumptions,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SplitOrderAllocation {
    supplier_id: String,
    quantity: u32,
    unit_minor: u32,
    fixed_fee_minor: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SplitOrderAssumptions {
    fee_applies_once_per_supplier: bool,
    lead_time_scope: String,
}

impl SplitOrderCosting {
    fn validate(&self) -> Result<()> {
        if self.allocations.is_empty() {
            return Err("split order costing requires at least one supplier allocation".into());
        }
        let mut suppliers = std::collections::BTreeSet::new();
        for allocation in &self.allocations {
            id(&allocation.supplier_id)?;
            if !suppliers.insert(&allocation.supplier_id) {
                return Err(format!(
                    "duplicate split order supplier {:?}",
                    allocation.supplier_id
                )
                .into());
            }
            if allocation.quantity == 0 {
                return Err("split order allocation quantity must be positive".into());
            }
        }
        if !self.assumptions.fee_applies_once_per_supplier {
            return Err(
                "split order costing requires the fixed fee once per supplier assumption".into(),
            );
        }
        if self.assumptions.lead_time_scope != "excluded" {
            return Err(
                "split order lead_time_scope must be explicitly recorded as excluded".into(),
            );
        }
        Ok(())
    }
}

/// Save per-supplier quantities, costs, fees, and scope assumptions.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSplitOrderCosting {
    id: String,
    costing: SplitOrderCosting,
}

impl SetSplitOrderCosting {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.costing.validate()?;
        let mut costing = self.costing;
        costing
            .allocations
            .sort_by(|left, right| left.supplier_id.cmp(&right.supplier_id));
        board.sourcing_fixture.split_orders.insert(self.id, costing);
        Ok(())
    }
}

/// Capture an immutable ratio of target minor units to source minor units.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureCurrencySnapshot {
    id: String,
    snapshot: CurrencySnapshot,
}

impl CaptureCurrencySnapshot {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.snapshot.validate()?;
        match board.sourcing_fixture.currency_snapshots.entry(self.id) {
            std::collections::btree_map::Entry::Occupied(entry)
                if entry.get() != &self.snapshot =>
            {
                return Err(
                    format!("currency snapshot {:?} is already frozen", entry.key()).into(),
                );
            }
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(self.snapshot);
            }
            _ => {}
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LeadTimeOption {
    id: String,
    lead_time_days: u32,
    additional_cost_minor: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LeadTimeAlternatives {
    item: String,
    baseline_lead_time_days: u32,
    baseline_cost_minor: u32,
    alternatives: Vec<LeadTimeOption>,
}

impl LeadTimeAlternatives {
    fn validate(&self) -> Result<()> {
        id(&self.item)?;
        if self.baseline_lead_time_days == 0 || self.baseline_lead_time_days > 3650 {
            return Err("baseline lead time must be 1 to 3650 days".into());
        }
        if self.alternatives.is_empty() {
            return Err("lead time alternatives require at least one option".into());
        }
        let mut ids = std::collections::BTreeSet::new();
        for option in &self.alternatives {
            id(&option.id)?;
            if !ids.insert(&option.id) {
                return Err(format!("duplicate lead time option {:?}", option.id).into());
            }
            if option.lead_time_days == 0 || option.lead_time_days > 3650 {
                return Err("alternative lead time must be 1 to 3650 days".into());
            }
        }
        Ok(())
    }
}

/// Store a baseline and named lead-time alternatives for a sourcing item.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetLeadTimeAlternatives {
    id: String,
    record: LeadTimeAlternatives,
}

impl SetLeadTimeAlternatives {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .sourcing_fixture
            .lead_time_changes
            .insert(self.id, self.record);
        Ok(())
    }
}
