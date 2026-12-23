//! Linear DC operating points for authored resistance networks.

use super::{DcNetworks, FixedCurrentStudy, connected_components};
use crate::model::Result;
use serde::Serialize;
use std::collections::BTreeMap;

const MAX_SOLVED_NODES_PER_COMPONENT: usize = 256;

fn solve(mut matrix: Vec<Vec<f64>>, mut rhs: Vec<f64>) -> Result<Vec<f64>> {
    for column in 0..rhs.len() {
        let pivot = (column..rhs.len())
            .max_by(|&a, &b| matrix[a][column].abs().total_cmp(&matrix[b][column].abs()))
            .expect("pivot candidates include the current row");
        if matrix[pivot][column] == 0.0 {
            return Err("singular conductance matrix".into());
        }
        matrix.swap(column, pivot);
        rhs.swap(column, pivot);
        let (reduced, rest) = matrix.split_at_mut(column + 1);
        let pivot_row = &reduced[column];
        let pivot_value = pivot_row[column];
        let pivot_rhs = rhs[column];
        for (offset, row) in rest.iter_mut().enumerate() {
            let ratio = row[column] / pivot_value;
            for (value, pivot_entry) in row[column..].iter_mut().zip(&pivot_row[column..]) {
                *value -= ratio * pivot_entry;
            }
            rhs[column + offset + 1] -= ratio * pivot_rhs;
        }
    }
    let mut answer = vec![0.0; rhs.len()];
    for row in (0..rhs.len()).rev() {
        let known: f64 = matrix[row][row + 1..]
            .iter()
            .zip(&answer[row + 1..])
            .map(|(coefficient, value)| coefficient * value)
            .sum();
        answer[row] = (rhs[row] - known) / matrix[row][row];
        if !answer[row].is_finite() {
            return Err("nonfinite DC solution".into());
        }
    }
    Ok(answer)
}

#[derive(Serialize)]
struct DcBranchCurrent<'a> {
    from: &'a str,
    to: &'a str,
    current_ua: f64,
}

impl DcBranchCurrent<'_> {
    fn outgoing_at(&self, node: &str) -> Option<f64> {
        if self.from == node {
            Some(self.current_ua)
        } else if self.to == node {
            Some(-self.current_ua)
        } else {
            None
        }
    }
}

#[derive(Serialize)]
pub(super) struct OperatingPoint<'a> {
    node_voltages_uv: BTreeMap<&'a str, Option<f64>>,
    branch_currents: BTreeMap<&'a str, DcBranchCurrent<'a>>,
}

impl DcNetworks {
    pub(super) fn fixed_current_study(
        &self,
        network: &str,
        id: &str,
    ) -> Result<&FixedCurrentStudy> {
        self.fixed_current_studies
            .get(network)
            .and_then(|studies| studies.get(id))
            .ok_or_else(|| format!("unknown fixed current study {id:?} in {network:?}").into())
    }

    pub(super) fn operating_point(
        &self,
        network: &str,
        study_id: &str,
    ) -> Result<OperatingPoint<'_>> {
        let study = self.fixed_current_study(network, study_id)?;
        let selection = self.reference_selection(network, &study.selection_id)?;
        let sources = self.island_study(network, &selection.study_id)?;
        let graph = self.branch_graph(network)?;
        let branches = &self.copper_branches[network];
        let mut result = OperatingPoint {
            node_voltages_uv: graph.keys().copied().map(|node| (node, None)).collect(),
            branch_currents: BTreeMap::new(),
        };

        for component in connected_components(&graph) {
            let has_reference = component
                .iter()
                .any(|&node| selection.reference_nodes.contains(node));
            let has_load = component
                .iter()
                .any(|&node| study.sinks_ua.get(node).is_some_and(|&load| load != 0));
            let has_source = component
                .iter()
                .any(|&node| sources.source_potentials_uv.contains_key(node));
            if !has_reference {
                if has_load || has_source {
                    return Err(format!(
                        "DC component beginning at {:?} is missing a reference",
                        component.first()
                    )
                    .into());
                }
                continue;
            }

            let mut fixed = BTreeMap::new();
            for &node in &component {
                if let Some(&voltage) = sources.source_potentials_uv.get(node) {
                    fixed.insert(node, voltage as f64);
                }
                if selection.reference_nodes.contains(node) {
                    fixed.insert(node, 0.0);
                }
            }
            let unknown: BTreeMap<_, _> = component
                .iter()
                .copied()
                .filter(|node| !fixed.contains_key(node))
                .enumerate()
                .map(|(index, node)| (node, index))
                .collect();
            let size = unknown.len();
            if size > MAX_SOLVED_NODES_PER_COMPONENT {
                return Err(format!("DC component has {size} unknown voltages; limit is {MAX_SOLVED_NODES_PER_COMPONENT}").into());
            }
            let mut matrix = vec![vec![0.0; size]; size];
            let mut rhs = vec![0.0; size];
            for (&node, &index) in &unknown {
                rhs[index] = -(study.sinks_ua.get(node).copied().unwrap_or(0) as f64);
            }

            let mut conductances = Vec::new();
            for (id, branch) in branches
                .iter()
                .filter(|(_, branch)| component.contains(branch.from.as_str()))
            {
                let (numerator, denominator) = branch.resistance_terms();
                let mut resistance = numerator as f64 / denominator as f64;
                for contact in self
                    .contacts
                    .get(network)
                    .into_iter()
                    .flat_map(|contacts| contacts.values())
                {
                    if contact.branch_id == *id {
                        resistance += contact.resistance_nano_ohms.get() as f64;
                    }
                }
                let conductance = 1_000_000_000.0 / resistance;
                let from = branch.from.as_str();
                let to = branch.to.as_str();
                for (node, other) in [(from, to), (to, from)] {
                    if let Some(&row) = unknown.get(node) {
                        matrix[row][row] += conductance;
                        if let Some(&column) = unknown.get(other) {
                            matrix[row][column] -= conductance;
                        } else {
                            rhs[row] += conductance * fixed[other];
                        }
                    }
                }
                conductances.push((id.as_str(), from, to, conductance));
            }

            let solved = solve(matrix, rhs)?;
            for (&node, &index) in &unknown {
                fixed.insert(node, solved[index]);
            }
            for (node, &voltage) in &fixed {
                result.node_voltages_uv.insert(node, Some(voltage));
            }
            for (id, from, to, conductance) in conductances {
                let current_ua = (fixed[from] - fixed[to]) * conductance;
                result.branch_currents.insert(
                    id,
                    DcBranchCurrent {
                        from,
                        to,
                        current_ua,
                    },
                );
            }
        }
        Ok(result)
    }

    pub(crate) fn source_sharing_report(
        &self,
        revision: u64,
        network: &str,
        id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let sharing = self
            .source_sharing
            .get(network)
            .and_then(|records| records.get(id))
            .ok_or_else(|| format!("unknown source sharing record {id:?} in {network:?}"))?;
        let point = self.operating_point(network, &sharing.study_id)?;
        let mut currents = BTreeMap::new();
        for branch_id in &sharing.branches {
            let branch = point
                .branch_currents
                .get(branch_id.as_str())
                .ok_or_else(|| {
                    format!("source sharing branch {branch_id:?} had no solved current")
                })?;
            let outgoing = branch.outgoing_at(&sharing.source_node).ok_or_else(|| {
                format!("source sharing branch {branch_id:?} has different endpoints")
            })?;
            currents.insert(branch_id, outgoing);
        }
        let minimum = currents.values().copied().fold(f64::INFINITY, f64::min);
        let maximum = currents.values().copied().fold(f64::NEG_INFINITY, f64::max);
        let spread_ua = maximum - minimum;
        Ok(json!({
            "revision":revision,"network_id":network,"sharing_id":id,"sharing":sharing,
            "outgoing_ua":currents,"spread_ua":spread_ua,
            "outcome":if spread_ua <= sharing.tolerance_ua as f64 {"balanced"} else {"imbalanced"},
        }))
    }

    pub(crate) fn voltage_margin_report(
        &self,
        revision: u64,
        network: &str,
        id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let limit = self
            .voltage_limits
            .get(network)
            .and_then(|limits| limits.get(id))
            .ok_or_else(|| format!("unknown voltage limit {id:?} in {network:?}"))?;
        let point = self.operating_point(network, &limit.study_id)?;
        let voltage_uv = point.node_voltages_uv[limit.node.as_str()];
        let margin_uv = voltage_uv.map(|voltage| voltage - limit.minimum_uv as f64);
        let outcome = match margin_uv {
            Some(margin) if margin < 0.0 => "below_minimum",
            Some(_) => "meets_minimum",
            None => "unresolved_voltage",
        };
        Ok(json!({
            "revision":revision,"network_id":network,"limit_id":id,"limit":limit,
            "voltage_uv":voltage_uv,"margin_uv":margin_uv,"outcome":outcome,
        }))
    }

    pub(crate) fn voltage_margin_review(
        &self,
        revision: u64,
        network: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let limits = self
            .voltage_limits
            .get(network)
            .ok_or_else(|| format!("no voltage limits in DC network {network:?}"))?;
        let mut reviews = Vec::new();
        let mut findings = Vec::new();
        for (id, limit) in limits {
            let check = self.voltage_margin_report(revision, network, id)?;
            let explanation = match check["outcome"].as_str() {
                Some("below_minimum") => {
                    Some("The solved node voltage is below the saved minimum.")
                }
                Some("unresolved_voltage") => {
                    Some("The node is in a floating component, so no voltage is available.")
                }
                _ => None,
            };
            if let Some(explanation) = explanation {
                findings.push(json!({
                    "limit_id":id,"node":limit.node,"code":check["outcome"],"explanation":explanation,
                }));
            }
            reviews.push(check);
        }
        Ok(json!({"revision":revision,"network_id":network,"checks":reviews,"findings":findings}))
    }

    pub(crate) fn current_balance_report(
        &self,
        revision: u64,
        network: &str,
        id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let check = self
            .current_balance_checks
            .get(network)
            .and_then(|checks| checks.get(id))
            .ok_or_else(|| format!("unknown current balance check {id:?} in {network:?}"))?;
        let point = self.operating_point(network, &check.study_id)?;
        let study = self.fixed_current_study(network, &check.study_id)?;
        let branch_outgoing_ua: BTreeMap<_, _> = point
            .branch_currents
            .iter()
            .filter_map(|(&id, branch)| {
                branch
                    .outgoing_at(&check.source_node)
                    .map(|current| (id, current))
            })
            .collect();
        let local_sink_ua = study.sinks_ua.get(&check.source_node).copied().unwrap_or(0);
        let required_source_ua = branch_outgoing_ua.values().sum::<f64>() + local_sink_ua as f64;
        let residual_ua = check.expected_ua as f64 - required_source_ua;
        Ok(json!({
            "revision":revision,"network_id":network,"check_id":id,"check":check,
            "branch_outgoing_ua":branch_outgoing_ua,"local_sink_ua":local_sink_ua,
            "required_source_ua":required_source_ua,"residual_ua":residual_ua,
            "outcome":if residual_ua.abs() <= check.tolerance_ua as f64 {"balanced"} else {"outside_tolerance"},
        }))
    }

    pub(crate) fn fixed_current_report(
        &self,
        revision: u64,
        network: &str,
        id: &str,
    ) -> Result<serde_json::Value> {
        let study = self.fixed_current_study(network, id)?;
        let point = self.operating_point(network, id)?;
        Ok(serde_json::json!({
            "revision":revision,"network_id":network,"study_id":id,"study":study,
            "outcome":"solved","operating_point":point,
        }))
    }
}
