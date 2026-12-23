//! Project-local clock distribution declarations.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClockDistribution {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    sources: BTreeMap<String, ClockSource>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    divider_chains: BTreeMap<String, DividerChain>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    fanout_limits: BTreeMap<String, FanoutLimit>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    jitter_budgets: BTreeMap<String, JitterBudget>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    domain_crossings: BTreeMap<String, DomainCrossing>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ClockSource {
    oscillator: String,
    frequency_hz: u64,
    buffers: BTreeSet<String>,
}

impl ClockSource {
    fn validate(&self) -> Result<()> {
        id(&self.oscillator)?;
        if self.frequency_hz == 0 {
            return Err("clock frequency_hz must be positive".into());
        }
        if self.buffers.len() > 1000 {
            return Err("a clock source supports at most 1000 buffers".into());
        }
        for buffer in &self.buffers {
            id(buffer)?;
            if buffer == &self.oscillator {
                return Err("a clock source cannot feed itself as a buffer".into());
            }
        }
        Ok(())
    }
}

impl ClockDistribution {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_sources()
            && !self.has_divider_chains()
            && !self.has_fanout_limits()
            && !self.has_jitter_budgets()
            && !self.has_domain_crossings()
    }

    fn source(&self, name: &str) -> Result<&ClockSource> {
        self.sources
            .get(name)
            .ok_or_else(|| format!("unknown clock source {name:?}").into())
    }

    pub(crate) fn domain_crossing_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let crossing = self
            .domain_crossings
            .get(name)
            .ok_or_else(|| format!("unknown clock domain crossing {name:?}"))?;
        let (outcome, message) = match &crossing.synchronizer {
            None => (
                "unsynchronized",
                format!(
                    "Signal {} crosses from {} to {} without a declared synchronizer.",
                    crossing.signal, crossing.from_domain, crossing.to_domain,
                ),
            ),
            Some(reference) => (
                "synchronizer_declared",
                format!(
                    "Signal {} crossing from {} to {} declares synchronizer {reference}.",
                    crossing.signal, crossing.from_domain, crossing.to_domain,
                ),
            ),
        };
        Ok(serde_json::json!({
            "revision":revision,"crossing_id":name,"inputs":crossing,"outcome":outcome,"message":message,
        }))
    }

    pub(crate) fn jitter_reports(&self, revision: u64) -> Result<Vec<serde_json::Value>> {
        self.jitter_budgets.iter().map(|(name,budget)| {
            let missing: Vec<_> = budget.contributions_fs.iter()
                .filter_map(|(name,value)| value.is_none().then_some(name)).collect();
            let subtotal = budget.known_subtotal()?;
            let total = missing.is_empty().then_some(subtotal);
            let outcome = match total {
                None => "unknown_total",
                Some(total) if total > budget.limit_fs => "over_limit",
                Some(_) => "within_limit",
            };
            Ok(serde_json::json!({
                "revision":revision,"budget_id":name,"inputs":budget,"additive":true,
                "known_subtotal_fs":subtotal,"total_fs":total,"missing_contributions":missing,"outcome":outcome,
            }))
        }).collect()
    }

    pub(crate) fn fanout_limit_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let limit = self
            .fanout_limits
            .get(name)
            .ok_or_else(|| format!("unknown clock fanout limit {name:?}"))?;
        let source = self.source(&limit.source_id)?;
        let loads = source.buffers.len();
        let excess = loads.saturating_sub(usize::from(limit.max_loads));
        Ok(serde_json::json!({
            "revision":revision,"limit_id":name,"source_id":limit.source_id,"oscillator":source.oscillator,
            "buffers":source.buffers,"loads":loads,"max_loads":limit.max_loads,"excess":excess,
            "outcome":if excess == 0 { "within_limit" } else { "over_limit" },
        }))
    }

    pub(crate) fn divider_chain_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let chain = self
            .divider_chains
            .get(name)
            .ok_or_else(|| format!("unknown clock divider chain {name:?}"))?;
        let source = self.source(&chain.source_id)?;
        let mut stages = Vec::with_capacity(chain.stages.len());
        let mut product = 1_u64;
        for stage in &chain.stages {
            product = product
                .checked_mul(u64::from(stage.divide_by))
                .ok_or("clock divider chain divisor exceeds u64")?;
            let whole_hz = source
                .frequency_hz
                .is_multiple_of(product)
                .then(|| source.frequency_hz / product);
            stages.push(serde_json::json!({
                "id":stage.id,"divide_by":stage.divide_by,"frequency_hz":whole_hz,
                "ratio":{"numerator_hz":source.frequency_hz,"denominator":product},
            }));
        }
        Ok(serde_json::json!({
            "revision":revision,"chain_id":name,"source_id":chain.source_id,
            "source_frequency_hz":source.frequency_hz,"stages":stages,
        }))
    }

    pub(crate) fn source_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let source = self.source(name)?;
        let edges: Vec<_> = source
            .buffers
            .iter()
            .map(|buffer| {
                serde_json::json!({
                    "from":source.oscillator,"to":buffer,"frequency_hz":source.frequency_hz,
                })
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"source_id":name,"inputs":source,"edges":edges,"outcome":"resolved",
        }))
    }

    pub(crate) fn has_domain_crossings(&self) -> bool {
        !self.domain_crossings.is_empty()
    }

    pub(crate) fn has_jitter_budgets(&self) -> bool {
        !self.jitter_budgets.is_empty()
    }

    pub(crate) fn has_fanout_limits(&self) -> bool {
        !self.fanout_limits.is_empty()
    }

    pub(crate) fn has_divider_chains(&self) -> bool {
        !self.divider_chains.is_empty()
    }

    pub(crate) fn has_sources(&self) -> bool {
        !self.sources.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, source) in &self.sources {
            id(name)?;
            source.validate()?;
        }
        for (name, chain) in &self.divider_chains {
            id(name)?;
            chain.validate(self)?;
        }
        for (name, limit) in &self.fanout_limits {
            id(name)?;
            self.source(&limit.source_id)?;
        }
        for (name, budget) in &self.jitter_budgets {
            id(name)?;
            budget.validate(self)?;
        }
        for (name, crossing) in &self.domain_crossings {
            id(name)?;
            crossing.validate()?;
        }
        Ok(())
    }
}

/// Save an oscillator's nominal frequency and direct buffer recipients.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetClockSource {
    id: String,
    source: ClockSource,
}

impl SetClockSource {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.source.validate()?;
        board
            .clock_distribution
            .sources
            .insert(self.id, self.source);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DividerChain {
    source_id: String,
    stages: Vec<DividerStage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DividerStage {
    id: String,
    divide_by: u32,
}

impl DividerChain {
    fn validate(&self, distribution: &ClockDistribution) -> Result<()> {
        distribution.source(&self.source_id)?;
        if !(1..=64).contains(&self.stages.len()) {
            return Err("a clock divider chain requires 1 to 64 stages".into());
        }
        let mut ids = BTreeSet::new();
        let mut product = 1_u64;
        for stage in &self.stages {
            id(&stage.id)?;
            if !ids.insert(&stage.id) || stage.divide_by == 0 {
                return Err("clock divider stages require unique IDs and positive divisors".into());
            }
            product = product
                .checked_mul(u64::from(stage.divide_by))
                .ok_or("clock divider chain divisor exceeds u64")?;
        }
        Ok(())
    }
}

/// Store an ordered chain of positive integer clock dividers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetClockDividerChain {
    id: String,
    chain: DividerChain,
}

impl SetClockDividerChain {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.chain.validate(&board.clock_distribution)?;
        board
            .clock_distribution
            .divider_chains
            .insert(self.id, self.chain);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FanoutLimit {
    source_id: String,
    max_loads: u16,
}

/// Save the maximum number of direct buffer loads for an authored clock source.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetClockFanoutLimit {
    id: String,
    limit: FanoutLimit,
}

impl SetClockFanoutLimit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        board.clock_distribution.source(&self.limit.source_id)?;
        board
            .clock_distribution
            .fanout_limits
            .insert(self.id, self.limit);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct JitterBudget {
    source_id: String,
    limit_fs: u64,
    contributions_fs: BTreeMap<String, Option<u64>>,
}

impl JitterBudget {
    fn known_subtotal(&self) -> Result<u64> {
        self.contributions_fs
            .values()
            .flatten()
            .try_fold(0_u64, |sum, value| {
                sum.checked_add(*value)
                    .ok_or_else(|| "clock jitter total exceeds u64 femtoseconds".into())
            })
    }

    fn validate(&self, distribution: &ClockDistribution) -> Result<()> {
        distribution.source(&self.source_id)?;
        if !(1..=1000).contains(&self.contributions_fs.len()) {
            return Err("a clock jitter budget requires 1 to 1000 contributions".into());
        }
        for name in self.contributions_fs.keys() {
            id(name)?;
        }
        self.known_subtotal()?;
        Ok(())
    }
}

/// Store a conservative additive budget with individually identified contributions.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetClockJitterBudget {
    id: String,
    budget: JitterBudget,
}

impl SetClockJitterBudget {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.budget.validate(&board.clock_distribution)?;
        board
            .clock_distribution
            .jitter_budgets
            .insert(self.id, self.budget);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DomainCrossing {
    signal: String,
    from_domain: String,
    to_domain: String,
    synchronizer: Option<String>,
}

impl DomainCrossing {
    fn validate(&self) -> Result<()> {
        id(&self.signal)?;
        id(&self.from_domain)?;
        id(&self.to_domain)?;
        if self.from_domain == self.to_domain {
            return Err("a clock crossing needs two distinct domain IDs".into());
        }
        if let Some(synchronizer) = &self.synchronizer {
            id(synchronizer)?;
        }
        Ok(())
    }
}

/// Declare a signal crossing and its optional synchronizer reference.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetClockDomainCrossing {
    id: String,
    crossing: DomainCrossing,
}

impl SetClockDomainCrossing {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.crossing.validate()?;
        board
            .clock_distribution
            .domain_crossings
            .insert(self.id, self.crossing);
        Ok(())
    }
}
