//! Project-local differential channel timing inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChannelBudgets {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    connector_delays: BTreeMap<String, ConnectorDelays>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    package_skews: BTreeMap<String, PackageSkew>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    cable_delays: BTreeMap<String, CableDelay>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    deskew_windows: BTreeMap<String, DeskewWindow>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    uncertainty_bounds: BTreeMap<String, ChannelUncertainty>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ConnectorDelays {
    pair_id: String,
    delays_fs: BTreeMap<String, u64>,
}

fn validate_pair(board: &Board, name: &str) -> Result<()> {
    if !board.differential_pairs.contains_key(name) {
        return Err(format!("unknown differential pair {name:?}").into());
    }
    Ok(())
}

impl ConnectorDelays {
    fn total_delay(&self) -> Result<u64> {
        self.delays_fs.values().try_fold(0_u64, |sum, delay| {
            sum.checked_add(*delay)
                .ok_or_else(|| "connector delay total exceeds u64 femtoseconds".into())
        })
    }

    fn validate(&self, board: &Board) -> Result<()> {
        validate_pair(board, &self.pair_id)?;
        if !(1..=1000).contains(&self.delays_fs.len()) {
            return Err("a channel connector record requires 1 to 1000 delay terms".into());
        }
        for connector in self.delays_fs.keys() {
            id(connector)?;
        }
        self.total_delay()?;
        Ok(())
    }
}

impl ChannelBudgets {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_connector_delays()
            && !self.has_package_skews()
            && !self.has_cable_delays()
            && !self.has_deskew_windows()
            && !self.has_uncertainty_bounds()
    }

    pub(crate) fn uncertainty_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let budget = self
            .uncertainty_bounds
            .get(name)
            .ok_or_else(|| format!("unknown channel uncertainty budget {name:?}"))?;
        let (lower, upper) = budget.known_bounds()?;
        let missing: Vec<_> = budget
            .contributions_fs
            .iter()
            .filter_map(|(name, term)| term.is_none().then_some(name))
            .collect();
        let total_upper = missing.is_empty().then_some(upper);
        let outcome = if lower > budget.limit_fs {
            "over_limit"
        } else {
            match total_upper {
                None => "unknown_bounds",
                Some(upper) if upper <= budget.limit_fs => "within_limit",
                Some(_) => "indeterminate",
            }
        };
        Ok(serde_json::json!({
            "revision":revision,"budget_id":name,"inputs":budget,
            "known_lower_fs":lower,"known_upper_fs":upper,"total_upper_fs":total_upper,
            "missing_terms":missing,"outcome":outcome,
        }))
    }

    pub(crate) fn deskew_reports(&self, revision: u64) -> Result<Vec<serde_json::Value>> {
        self.deskew_windows.iter().map(|(name,window)| {
            let reference = *window.lane_delays_fs.get(&window.reference_lane).ok_or("missing receiver reference lane")?;
            let lanes: Vec<_> = window.lane_delays_fs.iter().map(|(lane,delay)| {
                let skew = reference.abs_diff(*delay);
                serde_json::json!({
                    "lane_id":lane,"delay_fs":delay,"skew_fs":skew,"outside_window":skew > window.window_fs,
                })
            }).collect();
            Ok(serde_json::json!({
                "revision":revision,"window_id":name,"reference_lane":window.reference_lane,
                "reference_delay_fs":reference,"window_fs":window.window_fs,"lanes":lanes,
            }))
        }).collect()
    }

    pub(crate) fn cable_delay_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .cable_delays
            .get(name)
            .ok_or_else(|| format!("unknown channel cable delay {name:?}"))?;
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":record,"delay_fs":record.delay()?,
        }))
    }

    pub(crate) fn package_skew_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .package_skews
            .get(name)
            .ok_or_else(|| format!("unknown channel package skew {name:?}"))?;
        let pair = board
            .differential_pairs
            .get(&record.pair_id)
            .ok_or("missing package skew pair")?;
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"pair_id":record.pair_id,"ordered_nets":pair.nets,
            "offsets_fs":record.offsets_fs,"total_skew_fs":record.total_skew()?,
        }))
    }

    pub(crate) fn connector_delay_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .connector_delays
            .get(name)
            .ok_or_else(|| format!("unknown channel connector delay {name:?}"))?;
        let terms: Vec<_> = record
            .delays_fs
            .iter()
            .map(|(connector, delay)| {
                serde_json::json!({
                    "connector":connector,"delay_fs":delay,
                })
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"pair_id":record.pair_id,
            "terms":terms,"total_fs":record.total_delay()?,"outcome":"resolved",
        }))
    }

    pub(crate) fn has_uncertainty_bounds(&self) -> bool {
        !self.uncertainty_bounds.is_empty()
    }

    pub(crate) fn has_deskew_windows(&self) -> bool {
        !self.deskew_windows.is_empty()
    }

    pub(crate) fn has_cable_delays(&self) -> bool {
        !self.cable_delays.is_empty()
    }

    pub(crate) fn has_package_skews(&self) -> bool {
        !self.package_skews.is_empty()
    }

    pub(crate) fn has_connector_delays(&self) -> bool {
        !self.connector_delays.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, delays) in &self.connector_delays {
            id(name)?;
            delays.validate(board)?;
        }
        for (name, package) in &self.package_skews {
            id(name)?;
            package.validate(board)?;
        }
        for (name, cable) in &self.cable_delays {
            id(name)?;
            cable.validate(board)?;
        }
        for (name, window) in &self.deskew_windows {
            id(name)?;
            window.validate(board)?;
        }
        for (name, budget) in &self.uncertainty_bounds {
            id(name)?;
            budget.validate(board)?;
        }
        Ok(())
    }
}

/// Record named connector propagation delay contributions for a differential pair.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetChannelConnectorDelays {
    id: String,
    connectors: ConnectorDelays,
}

impl SetChannelConnectorDelays {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.connectors.validate(board)?;
        board
            .channel_budgets
            .connector_delays
            .insert(self.id, self.connectors);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PackageSkew {
    pair_id: String,
    offsets_fs: BTreeMap<String, i64>,
}

impl PackageSkew {
    fn total_skew(&self) -> Result<i64> {
        let sum: i128 = self.offsets_fs.values().copied().map(i128::from).sum();
        i64::try_from(sum).map_err(|_| "package skew total exceeds signed femtoseconds".into())
    }

    fn validate(&self, board: &Board) -> Result<()> {
        validate_pair(board, &self.pair_id)?;
        if !(1..=1000).contains(&self.offsets_fs.len()) {
            return Err("a channel package skew record requires 1 to 1000 offsets".into());
        }
        for name in self.offsets_fs.keys() {
            id(name)?;
        }
        self.total_skew()?;
        Ok(())
    }
}

/// Store signed package contributions measured first leg minus second leg.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetChannelPackageSkew {
    id: String,
    package: PackageSkew,
}

impl SetChannelPackageSkew {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.package.validate(board)?;
        board
            .channel_budgets
            .package_skews
            .insert(self.id, self.package);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CableDelay {
    pair_id: String,
    length_um: u64,
    propagation_fs_per_mm: u64,
}

impl CableDelay {
    fn delay(&self) -> Result<u64> {
        let product = u128::from(self.length_um) * u128::from(self.propagation_fs_per_mm);
        // Round upward to a whole femtosecond.
        u64::try_from(product.div_ceil(1000))
            .map_err(|_| "cable delay exceeds u64 femtoseconds".into())
    }

    fn validate(&self, board: &Board) -> Result<()> {
        validate_pair(board, &self.pair_id)?;
        if self.length_um == 0 || self.propagation_fs_per_mm == 0 {
            return Err("cable length_um and propagation_fs_per_mm must be positive".into());
        }
        self.delay()?;
        Ok(())
    }
}

/// Store cable length and propagation rate for a differential channel.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetChannelCableDelay {
    id: String,
    cable: CableDelay,
}

impl SetChannelCableDelay {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.cable.validate(board)?;
        board
            .channel_budgets
            .cable_delays
            .insert(self.id, self.cable);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DeskewWindow {
    reference_lane: String,
    window_fs: u64,
    lane_delays_fs: BTreeMap<String, u64>,
}

impl DeskewWindow {
    fn validate(&self, board: &Board) -> Result<()> {
        if !(2..=1000).contains(&self.lane_delays_fs.len()) {
            return Err("a receiver deskew window requires 2 to 1000 differential pairs".into());
        }
        if !self.lane_delays_fs.contains_key(&self.reference_lane) {
            return Err(
                format!("missing receiver reference lane {:?}", self.reference_lane).into(),
            );
        }
        for lane in self.lane_delays_fs.keys() {
            validate_pair(board, lane)?;
        }
        Ok(())
    }
}

/// Store arrival times and the receiver's allowed distance from a reference lane.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetChannelDeskewWindow {
    id: String,
    window: DeskewWindow,
}

impl SetChannelDeskewWindow {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.window.validate(board)?;
        board
            .channel_budgets
            .deskew_windows
            .insert(self.id, self.window);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ChannelUncertainty {
    pair_id: String,
    limit_fs: u64,
    contributions_fs: BTreeMap<String, Option<DelayRange>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DelayRange {
    lower_fs: u64,
    upper_fs: u64,
}

impl ChannelUncertainty {
    fn known_bounds(&self) -> Result<(u64, u64)> {
        self.contributions_fs
            .values()
            .flatten()
            .try_fold((0_u64, 0_u64), |(lower, upper), term| {
                let lower = lower
                    .checked_add(term.lower_fs)
                    .ok_or("channel known lower bound exceeds u64 femtoseconds")?;
                let upper = upper
                    .checked_add(term.upper_fs)
                    .ok_or("channel known upper bound exceeds u64 femtoseconds")?;
                Ok((lower, upper))
            })
    }

    fn validate(&self, board: &Board) -> Result<()> {
        validate_pair(board, &self.pair_id)?;
        if !(1..=1000).contains(&self.contributions_fs.len()) {
            return Err("a channel uncertainty estimate requires 1 to 1000 contributions".into());
        }
        for (name, term) in &self.contributions_fs {
            id(name)?;
            if term.is_some_and(|range| range.lower_fs > range.upper_fs) {
                return Err(
                    format!("channel uncertainty term {name:?} has inverted bounds").into(),
                );
            }
        }
        self.known_bounds()?;
        Ok(())
    }
}

/// Record bounded or unknown channel delays against an explicit timing limit.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetChannelUncertainty {
    id: String,
    budget: ChannelUncertainty,
}

impl SetChannelUncertainty {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.budget.validate(board)?;
        board
            .channel_budgets
            .uncertainty_bounds
            .insert(self.id, self.budget);
        Ok(())
    }
}
