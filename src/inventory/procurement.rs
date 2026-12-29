use super::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DemandScenario {
    scenario_id: String,
    demand_rows: BTreeMap<String, DemandRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DemandRow {
    job_id: String,
    units: u32,
    active: bool,
}

impl DemandScenario {
    pub(super) fn report(&self, revision: u64, name: &str) -> serde_json::Value {
        let mut total = 0u64;
        let mut included_jobs = std::collections::BTreeSet::new();
        let mut rows = BTreeMap::new();
        for (id, row) in &self.demand_rows {
            let contribution = if row.active { row.units } else { 0 };
            total += u64::from(contribution);
            if row.active {
                included_jobs.insert(&row.job_id);
            }
            rows.insert(
                id,
                serde_json::json!({"job_id":row.job_id,"active":row.active,
                "authored_units":row.units,"contributed_units":contribution,
                "input_source":{"scenario_id":self.scenario_id,"job_id":row.job_id,"demand_row_id":id}}),
            );
        }
        serde_json::json!({"revision":revision,"record_id":name,"scenario_id":self.scenario_id,
            "demand_units":total,"included_job_ids":included_jobs,"rows":rows})
    }

    pub(super) fn validate(&self) -> Result<()> {
        id(&self.scenario_id)?;
        if !(1..=256).contains(&self.demand_rows.len()) {
            return Err("a procurement scenario requires 1 to 256 demand rows".into());
        }
        for (name, row) in &self.demand_rows {
            id(name)?;
            id(&row.job_id)?;
            if !(1..=1_000_000).contains(&row.units) {
                return Err(format!("demand row {name:?} requires 1 to 1000000 units").into());
            }
        }
        Ok(())
    }
}

/// Record authored demand rows in a local procurement scenario.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetProcurementDemand {
    id: String,
    record: DemandScenario,
}

impl SetProcurementDemand {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .inventory_fixture
            .demand_scenarios
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StockScenario {
    item_id: String,
    lots: Vec<StockLot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StockLot {
    stock_lot_id: String,
    on_hand_units: u32,
    exclusions: BTreeMap<String, StockExclusion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StockExclusion {
    kind: ExclusionKind,
    units: u32,
    active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ExclusionKind {
    Reserved,
    Quarantined,
}

impl StockExclusion {
    fn applied_units(&self) -> u64 {
        if self.active {
            u64::from(self.units)
        } else {
            0
        }
    }
}

impl StockScenario {
    pub(super) fn report(&self, revision: u64, name: &str) -> serde_json::Value {
        let mut lot_results = BTreeMap::new();
        let mut on_hand = 0u64;
        let mut reserved = 0u64;
        let mut quarantined = 0u64;
        for lot in &self.lots {
            on_hand += u64::from(lot.on_hand_units);
            let mut deductions = BTreeMap::new();
            let mut total_deduction = 0u64;
            for (id, exclusion) in &lot.exclusions {
                let units = exclusion.applied_units();
                total_deduction += units;
                match exclusion.kind {
                    ExclusionKind::Reserved => reserved += units,
                    ExclusionKind::Quarantined => quarantined += units,
                }
                deductions.insert(
                    id,
                    serde_json::json!({"kind":exclusion.kind,"active":exclusion.active,
                    "authored_units":exclusion.units,"applied_units":units,
                    "input_source":{"item_id":self.item_id,"stock_lot_id":lot.stock_lot_id,"exclusion_id":id}}),
                );
            }
            lot_results.insert(&lot.stock_lot_id,serde_json::json!({"on_hand_units":lot.on_hand_units,
                "usable_units":u64::from(lot.on_hand_units)-total_deduction,"deductions":deductions}));
        }
        serde_json::json!({"revision":revision,"record_id":name,"item_id":self.item_id,
            "on_hand_units":on_hand,"reserved_units":reserved,"quarantined_units":quarantined,
            "usable_units":on_hand-reserved-quarantined,"lots":lot_results})
    }

    pub(super) fn validate(&self) -> Result<()> {
        id(&self.item_id)?;
        if !(1..=256).contains(&self.lots.len()) {
            return Err("stock scenario requires 1 to 256 distinct lots".into());
        }
        let mut stock_ids = std::collections::BTreeSet::new();
        for lot in &self.lots {
            id(&lot.stock_lot_id)?;
            if !stock_ids.insert(&lot.stock_lot_id) {
                return Err(format!("duplicate stock lot {:?}", lot.stock_lot_id).into());
            }
            if lot.on_hand_units > 1_000_000 || lot.exclusions.len() > 128 {
                return Err(format!(
                    "stock lot {:?} exceeds quantity or exclusion limit",
                    lot.stock_lot_id
                )
                .into());
            }
            for (name, exclusion) in &lot.exclusions {
                id(name)?;
                if !(1..=1_000_000).contains(&exclusion.units) {
                    return Err(
                        format!("stock exclusion {name:?} requires 1 to 1000000 units").into(),
                    );
                }
            }
            let excluded: u64 = lot
                .exclusions
                .values()
                .map(StockExclusion::applied_units)
                .sum();
            if excluded > u64::from(lot.on_hand_units) {
                return Err(format!(
                    "active deductions exceed on hand for stock lot {:?}",
                    lot.stock_lot_id
                )
                .into());
            }
        }
        Ok(())
    }
}

/// Store the local stock scenarios record and its authored identifiers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetProcurementStock {
    id: String,
    record: StockScenario,
}

impl SetProcurementStock {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .inventory_fixture
            .stock_scenarios
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LeadTime {
    job_id: String,
    supplier_id: String,
    due_day: u32,
    supplier_lead_days: u32,
    receiving_days: u32,
}

impl LeadTime {
    pub(super) fn report(&self, revision: u64, name: &str) -> serde_json::Value {
        let order_by_day = i64::from(self.due_day)
            - i64::from(self.supplier_lead_days)
            - i64::from(self.receiving_days);
        serde_json::json!({"revision":revision,"record_id":name,"inputs":self,
            "latest_order_by_day":order_by_day,"rule":"due_day_minus_supplier_and_receiving_days",
            "input_source":{"job_id":self.job_id,"supplier_id":self.supplier_id,"due_day":self.due_day,
                "supplier_lead_days":self.supplier_lead_days,"receiving_days":self.receiving_days}})
    }

    pub(super) fn validate(&self) -> Result<()> {
        id(&self.job_id)?;
        id(&self.supplier_id)
    }
}

/// Store the local lead times record and its authored identifiers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetProcurementLeadTime {
    id: String,
    record: LeadTime,
}

impl SetProcurementLeadTime {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .inventory_fixture
            .lead_times
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PackPlan {
    sku: String,
    pack_quantity: u32,
    shortages: BTreeMap<String, JobShortage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct JobShortage {
    due_day: u32,
    shortage_units: u32,
}

impl PackPlan {
    pub(super) fn report(&self, revision: u64, name: &str) -> serde_json::Value {
        let required_units: u64 = self
            .shortages
            .values()
            .map(|job| u64::from(job.shortage_units))
            .sum();
        let (packs, order_units) = super::whole_pack_order(required_units, self.pack_quantity);
        let mut jobs: Vec<_> = self.shortages.iter().collect();
        jobs.sort_by_key(|(name, job)| (job.due_day, *name));
        let mut remaining = order_units;
        let allocations:Vec<_>=jobs.into_iter().map(|(id,job)|{
            remaining-=u64::from(job.shortage_units);
            serde_json::json!({"job_id":id,"due_day":job.due_day,"allocated_units":job.shortage_units,
                "remaining_units":remaining,"input_source":{"sku":self.sku,
                    "job_id":id,"due_day":job.due_day,"shortage_units":job.shortage_units}})
        }).collect();
        serde_json::json!({"revision":revision,"record_id":name,"sku":self.sku,"pack_quantity":self.pack_quantity,
            "shortage_units":required_units,"packs":packs,"planned_order_units":order_units,
            "allocations":allocations,"retained_surplus_units":remaining,
            "surplus_source":{"sku":self.sku,"pack_quantity":self.pack_quantity,
                "planned_order_units":order_units,"allocated_units":required_units}})
    }

    pub(super) fn validate(&self) -> Result<()> {
        id(&self.sku)?;
        if !(1..=1_000_000).contains(&self.pack_quantity)
            || !(1..=256).contains(&self.shortages.len())
        {
            return Err(
                "pack plan requires a positive bounded pack quantity and 1 to 256 jobs".into(),
            );
        }
        for (name, shortage) in &self.shortages {
            id(name)?;
            if !(1..=1_000_000).contains(&shortage.shortage_units) {
                return Err(format!("job {name:?} requires 1 to 1000000 shortage units").into());
            }
        }
        Ok(())
    }
}

/// Store the local pack plans record and its authored identifiers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetProcurementPackPlan {
    id: String,
    record: PackPlan,
}

impl SetProcurementPackPlan {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .inventory_fixture
            .pack_plans
            .insert(self.id, self.record);
        Ok(())
    }
}
