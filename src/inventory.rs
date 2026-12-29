//! Board-local inventory planning study inputs.

use crate::model::{Board, Result, id};
mod procurement;
pub use procurement::{
    SetProcurementDemand, SetProcurementLeadTime, SetProcurementPackPlan, SetProcurementStock,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct InventoryFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    conversions: BTreeMap<String, UnitConversion>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    reservations: BTreeMap<String, StockReservation>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    demand_scenarios: BTreeMap<String, procurement::DemandScenario>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pack_plans: BTreeMap<String, procurement::PackPlan>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    lead_times: BTreeMap<String, procurement::LeadTime>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    stock_scenarios: BTreeMap<String, procurement::StockScenario>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    attritions: BTreeMap<String, AttritionAllowance>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    multiples: BTreeMap<String, MinimumOrderMultiple>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    shortages: BTreeMap<String, ShortageDates>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct UnitConversion {
    item: String,
    trays: u32,
    per_tray: u32,
}

impl UnitConversion {
    fn validate(&self) -> Result<()> {
        id(&self.item)?;
        if !(1..=10_000).contains(&self.trays) {
            return Err("unit conversion tray count must be 1 to 10000".into());
        }
        if !(1..=10_000).contains(&self.per_tray) {
            return Err("unit conversion per-tray quantity must be 1 to 10000".into());
        }
        Ok(())
    }
}

fn whole_pack_order(required_units: u64, pack_quantity: u32) -> (u64, u64) {
    let units_per_pack = u64::from(pack_quantity);
    let packs = required_units.div_ceil(units_per_pack);
    (packs, packs * units_per_pack)
}

impl InventoryFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_conversions()
            && !self.has_reservations()
            && !self.has_demand_scenarios()
            && !self.has_pack_plans()
            && !self.has_lead_times()
            && !self.has_stock_scenarios()
            && !self.has_attritions()
            && !self.has_multiples()
            && !self.has_shortages()
    }

    pub(crate) fn conversion_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .conversions
            .get(name)
            .ok_or_else(|| format!("unknown unit conversion {name:?}"))?;
        let device_total = u64::from(record.trays) * u64::from(record.per_tray);
        Ok(serde_json::json!({
            "revision":revision,"conversion_id":name,"inputs":record,
            "item":record.item,"trays":record.trays,"per_tray":record.per_tray,
            "device_total":device_total,"outcome":"converted_to_devices",
        }))
    }

    pub(crate) fn has_conversions(&self) -> bool {
        !self.conversions.is_empty()
    }

    pub(crate) fn reservation_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .reservations
            .get(name)
            .ok_or_else(|| format!("unknown stock reservation {name:?}"))?;
        let mut available = record.on_hand;
        let mut allocations = Vec::new();
        let mut granted_jobs = Vec::new();
        let mut short_jobs = Vec::new();
        let mut shortfall_units: u64 = 0;
        for job in &record.jobs {
            let granted = job.quantity.min(available);
            available -= granted;
            let shortfall = job.quantity - granted;
            shortfall_units += u64::from(shortfall);
            let outcome = if granted == job.quantity {
                "granted"
            } else if granted == 0 {
                "short"
            } else {
                "partial"
            };
            if granted == job.quantity {
                granted_jobs.push(job.job.as_str());
            } else {
                short_jobs.push(job.job.as_str());
            }
            allocations.push(serde_json::json!({
                "job":job.job,"requested_units":job.quantity,
                "granted_units":granted,"shortfall_units":shortfall,
                "outcome":outcome,
            }));
        }
        let reserved_units = record.on_hand - available;
        let outcome = if shortfall_units == 0 {
            "all_reserved"
        } else {
            "reservation_limited"
        };
        Ok(serde_json::json!({
            "revision":revision,"reservation_id":name,"inputs":record,
            "part":record.part,"on_hand":record.on_hand,
            "reserved_units":reserved_units,"available_after":available,
            "granted_jobs":granted_jobs,"short_jobs":short_jobs,
            "shortfall_units":shortfall_units,"allocations":allocations,
            "outcome":outcome,
        }))
    }

    pub(crate) fn procurement_demand_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .demand_scenarios
            .get(name)
            .ok_or_else(|| format!("unknown demand scenarios record {name:?}"))?;
        Ok(record.report(revision, name))
    }

    pub(crate) fn has_stock_scenarios(&self) -> bool {
        !self.stock_scenarios.is_empty()
    }

    pub(crate) fn procurement_stock_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .stock_scenarios
            .get(name)
            .ok_or_else(|| format!("unknown stock scenarios record {name:?}"))?;
        Ok(record.report(revision, name))
    }

    pub(crate) fn has_lead_times(&self) -> bool {
        !self.lead_times.is_empty()
    }

    pub(crate) fn procurement_lead_time_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .lead_times
            .get(name)
            .ok_or_else(|| format!("unknown lead times record {name:?}"))?;
        Ok(record.report(revision, name))
    }

    pub(crate) fn has_pack_plans(&self) -> bool {
        !self.pack_plans.is_empty()
    }

    pub(crate) fn procurement_pack_plan_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .pack_plans
            .get(name)
            .ok_or_else(|| format!("unknown pack plans record {name:?}"))?;
        Ok(record.report(revision, name))
    }

    pub(crate) fn has_demand_scenarios(&self) -> bool {
        !self.demand_scenarios.is_empty()
    }

    pub(crate) fn has_reservations(&self) -> bool {
        !self.reservations.is_empty()
    }

    pub(crate) fn attrition_allowance_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .attritions
            .get(name)
            .ok_or_else(|| format!("unknown attrition allowance {name:?}"))?;
        let scaled = u64::from(record.base_units) * u64::from(record.allowance_per_mille);
        let spare_units = scaled.div_ceil(1_000);
        let planned_units = u64::from(record.base_units) + spare_units;
        let rounded_up = scaled % 1_000 != 0;
        Ok(serde_json::json!({
            "revision":revision,"allowance_id":name,"inputs":record,
            "item":record.item,"base_units":record.base_units,
            "allowance_per_mille":record.allowance_per_mille,
            "spare_units":spare_units,"planned_units":planned_units,
            "rounded_up":rounded_up,
            "outcome":if rounded_up { "fractional_spare_rounded_up" } else { "allowance_exact" },
        }))
    }

    pub(crate) fn has_attritions(&self) -> bool {
        !self.attritions.is_empty()
    }

    pub(crate) fn minimum_order_multiple_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .multiples
            .get(name)
            .ok_or_else(|| format!("unknown minimum order multiple {name:?}"))?;
        let (packs, order_units) =
            whole_pack_order(u64::from(record.required_units), record.pack_size);
        let rounded_up = record.required_units % record.pack_size != 0;
        Ok(serde_json::json!({
            "revision":revision,"multiple_id":name,"inputs":record,
            "item":record.item,"required_units":record.required_units,
            "pack_size":record.pack_size,"packs":packs,"order_units":order_units,
            "rounded_up":rounded_up,
            "outcome":if rounded_up { "rounded_to_pack_multiple" } else { "exact_pack_multiple" },
        }))
    }

    pub(crate) fn multiple_ids(&self) -> impl Iterator<Item = &str> {
        self.multiples.keys().map(String::as_str)
    }

    pub(crate) fn has_multiples(&self) -> bool {
        !self.multiples.is_empty()
    }

    pub(crate) fn shortage_dates_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .shortages
            .get(name)
            .ok_or_else(|| format!("unknown shortage dates {name:?}"))?;
        let mut deliveries: Vec<&ShortageDelivery> = record.deliveries.iter().collect();
        deliveries.sort_by(|left, right| {
            (left.arrival_day, left.delivery.as_str())
                .cmp(&(right.arrival_day, right.delivery.as_str()))
        });
        let mut jobs: Vec<&ShortageJob> = record.jobs.iter().collect();
        jobs.sort_by(|left, right| {
            (left.due_day, left.job.as_str()).cmp(&(right.due_day, right.job.as_str()))
        });
        let mut available = u64::from(record.on_hand);
        let mut delivery_index = 0;
        let mut schedule = Vec::new();
        let mut short_jobs = Vec::new();
        let mut total_shortfall: u64 = 0;
        for job in jobs {
            while delivery_index < deliveries.len()
                && deliveries[delivery_index].arrival_day <= job.due_day
            {
                available += u64::from(deliveries[delivery_index].quantity);
                delivery_index += 1;
            }
            let requested = u64::from(job.quantity);
            let fulfilled = requested.min(available);
            available -= fulfilled;
            let shortfall = requested - fulfilled;
            total_shortfall += shortfall;
            let outcome = if fulfilled == requested {
                "fulfilled"
            } else if fulfilled == 0 {
                "short"
            } else {
                "partial"
            };
            if shortfall > 0 {
                short_jobs.push(job.job.as_str());
            }
            schedule.push(serde_json::json!({
                "job":job.job,"due_day":job.due_day,
                "required_units":job.quantity,"fulfilled_units":fulfilled,
                "shortfall_units":shortfall,"outcome":outcome,
            }));
        }
        Ok(serde_json::json!({
            "revision":revision,"shortage_id":name,"inputs":record,
            "item":record.item,"on_hand":record.on_hand,"schedule":schedule,
            "short_jobs":short_jobs,"shortfall_units":total_shortfall,
            "available_after":available,
            "outcome":if total_shortfall > 0 { "shortage_projected" } else { "no_shortage" },
        }))
    }

    pub(crate) fn has_shortages(&self) -> bool {
        !self.shortages.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, record) in &self.conversions {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.stock_scenarios {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.lead_times {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.pack_plans {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.demand_scenarios {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.reservations {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.attritions {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.multiples {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.shortages {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Record a tray-to-device unit conversion for inventory planning.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetUnitConversion {
    id: String,
    record: UnitConversion,
}

impl SetUnitConversion {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .inventory_fixture
            .conversions
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ReservationJob {
    job: String,
    quantity: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StockReservation {
    part: String,
    on_hand: u32,
    jobs: Vec<ReservationJob>,
}

impl StockReservation {
    fn validate(&self) -> Result<()> {
        id(&self.part)?;
        if self.on_hand > 1_000_000 {
            return Err("stock on-hand quantity must be at most 1000000 units".into());
        }
        if self.jobs.is_empty() {
            return Err("stock reservation requires at least one job".into());
        }
        for job in &self.jobs {
            id(&job.job)?;
            if !(1..=1_000_000).contains(&job.quantity) {
                return Err("reservation job quantity must be 1 to 1000000 units".into());
            }
        }
        Ok(())
    }
}

/// Record a stock reservation request competing for on-hand parts.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetStockReservation {
    id: String,
    record: StockReservation,
}

impl SetStockReservation {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .inventory_fixture
            .reservations
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AttritionAllowance {
    item: String,
    base_units: u32,
    allowance_per_mille: u32,
}

impl AttritionAllowance {
    fn validate(&self) -> Result<()> {
        id(&self.item)?;
        if !(1..=1_000_000).contains(&self.base_units) {
            return Err("attrition base quantity must be 1 to 1000000 units".into());
        }
        if self.allowance_per_mille > 1_000 {
            return Err("attrition allowance must be at most 1000 per mille".into());
        }
        Ok(())
    }
}

/// Record an attrition allowance applied to a planned base quantity.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetAttritionAllowance {
    id: String,
    record: AttritionAllowance,
}

impl SetAttritionAllowance {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .inventory_fixture
            .attritions
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MinimumOrderMultiple {
    item: String,
    required_units: u32,
    pack_size: u32,
}

impl MinimumOrderMultiple {
    fn validate(&self) -> Result<()> {
        id(&self.item)?;
        if !(1..=1_000_000).contains(&self.required_units) {
            return Err("minimum order requirement must be 1 to 1000000 units".into());
        }
        if !(1..=1_000_000).contains(&self.pack_size) {
            return Err("minimum order pack size must be 1 to 1000000 units".into());
        }
        Ok(())
    }
}

/// Record a requirement and supplier pack size for minimum order rounding.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetMinimumOrderMultiple {
    id: String,
    record: MinimumOrderMultiple,
}

impl SetMinimumOrderMultiple {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .inventory_fixture
            .multiples
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ShortageDelivery {
    delivery: String,
    arrival_day: u32,
    quantity: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ShortageJob {
    job: String,
    due_day: u32,
    quantity: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ShortageDates {
    item: String,
    on_hand: u32,
    deliveries: Vec<ShortageDelivery>,
    jobs: Vec<ShortageJob>,
}

impl ShortageDates {
    fn validate(&self) -> Result<()> {
        id(&self.item)?;
        if self.on_hand > 1_000_000 {
            return Err("shortage on-hand quantity must be at most 1000000 units".into());
        }
        if self.jobs.is_empty() {
            return Err("shortage dates require at least one job".into());
        }
        for delivery in &self.deliveries {
            id(&delivery.delivery)?;
            if delivery.arrival_day > 3_650 {
                return Err("shortage delivery arrival day must be at most 3650".into());
            }
            if !(1..=1_000_000).contains(&delivery.quantity) {
                return Err("shortage delivery quantity must be 1 to 1000000 units".into());
            }
        }
        for job in &self.jobs {
            id(&job.job)?;
            if job.due_day > 3_650 {
                return Err("shortage job due day must be at most 3650".into());
            }
            if !(1..=1_000_000).contains(&job.quantity) {
                return Err("shortage job quantity must be 1 to 1000000 units".into());
            }
        }
        Ok(())
    }
}

/// Record delivery dates and job due dates for a shortage projection.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetShortageDates {
    id: String,
    record: ShortageDates,
}

impl SetShortageDates {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .inventory_fixture
            .shortages
            .insert(self.id, self.record);
        Ok(())
    }
}
