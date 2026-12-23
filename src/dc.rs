//! Authored DC conductor models stored alongside the board.

mod operating_point;

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::{NonZeroU32, NonZeroU64},
};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct DcNetworks {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    copper_branches: BTreeMap<String, BTreeMap<String, CopperBranch>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    parallel_groups: BTreeMap<String, BTreeMap<String, ParallelGroup>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    contacts: BTreeMap<String, BTreeMap<String, ContactResistance>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    temperature_models: BTreeMap<String, BTreeMap<String, TemperatureModel>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    island_studies: BTreeMap<String, BTreeMap<String, IslandStudy>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    reference_selections: BTreeMap<String, BTreeMap<String, ReferenceSelection>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    fixed_current_studies: BTreeMap<String, BTreeMap<String, FixedCurrentStudy>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    source_sharing: BTreeMap<String, BTreeMap<String, SourceSharing>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    voltage_limits: BTreeMap<String, BTreeMap<String, VoltageLimit>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    current_balance_checks: BTreeMap<String, BTreeMap<String, CurrentBalanceCheck>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CopperBranch {
    from: String,
    to: String,
    length_um: NonZeroU32,
    width_um: NonZeroU32,
    thickness_um: NonZeroU32,
    resistivity_nano_ohm_m: NonZeroU32,
}

impl CopperBranch {
    fn resistance_terms(&self) -> (u128, u128) {
        let area_um2 = u128::from(self.width_um.get()) * u128::from(self.thickness_um.get());
        // Convert inverse micrometers to inverse meters.
        let numerator = u128::from(self.resistivity_nano_ohm_m.get())
            * u128::from(self.length_um.get())
            * 1_000_000;
        (numerator, area_um2)
    }

    fn resistance_nano_ohms(&self) -> Result<u64> {
        let (numerator, denominator) = self.resistance_terms();
        Ok(u64::try_from(numerator.div_ceil(denominator))?)
    }

    fn validate(&self) -> Result<()> {
        id(&self.from)?;
        id(&self.to)?;
        if self.from == self.to {
            return Err("copper branch requires two distinct nodes".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ParallelGroup {
    branches: BTreeSet<String>,
}

impl CopperBranch {
    fn nodes(&self) -> (&str, &str) {
        if self.from < self.to {
            (&self.from, &self.to)
        } else {
            (&self.to, &self.from)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ContactResistance {
    branch_id: String,
    resistance_nano_ohms: NonZeroU64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TemperatureModel {
    branch_id: String,
    coefficient_ppm_per_c: i32,
    reference_millic: i32,
    temperature_millic: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct IslandStudy {
    source_potentials_uv: BTreeMap<String, i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ReferenceSelection {
    study_id: String,
    reference_nodes: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FixedCurrentStudy {
    selection_id: String,
    sinks_ua: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SourceSharing {
    study_id: String,
    source_node: String,
    branches: BTreeSet<String>,
    tolerance_ua: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct VoltageLimit {
    study_id: String,
    node: String,
    minimum_uv: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CurrentBalanceCheck {
    study_id: String,
    source_node: String,
    expected_ua: i64,
    tolerance_ua: u64,
}

fn connected_components<'a>(graph: &BTreeMap<&'a str, Vec<&'a str>>) -> Vec<BTreeSet<&'a str>> {
    let mut remaining: BTreeSet<_> = graph.keys().copied().collect();
    let mut components = Vec::new();
    while let Some(first) = remaining.pop_first() {
        let mut nodes = BTreeSet::new();
        let mut visit = vec![first];
        while let Some(node) = visit.pop() {
            nodes.insert(node);
            for &neighbor in &graph[node] {
                if remaining.remove(neighbor) {
                    visit.push(neighbor);
                }
            }
        }
        components.push(nodes);
    }
    components
}

impl DcNetworks {
    fn copper_branch(&self, network: &str, branch_id: &str) -> Result<&CopperBranch> {
        self.copper_branches
            .get(network)
            .and_then(|branches| branches.get(branch_id))
            .ok_or_else(|| {
                format!("unknown copper branch {branch_id:?} in network {network:?}").into()
            })
    }

    pub(crate) fn copper_branch_report(
        &self,
        revision: u64,
        network: &str,
        branch_id: &str,
    ) -> Result<serde_json::Value> {
        let branch = self.copper_branch(network, branch_id)?;
        Ok(serde_json::json!({
            "revision":revision,"network_id":network,"branch_id":branch_id,"branch":branch,
            "resistance_nano_ohms":branch.resistance_nano_ohms()?,"outcome":"calculated",
        }))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.copper_branches.is_empty()
    }

    pub(crate) fn parallel_group_report(
        &self,
        revision: u64,
        network: &str,
        group_id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let group = self
            .parallel_groups
            .get(network)
            .and_then(|groups| groups.get(group_id))
            .ok_or_else(|| format!("unknown parallel group {group_id:?} in network {network:?}"))?;
        self.validate_parallel_group(network, group)?;
        let mut resistances = BTreeMap::new();
        for id in &group.branches {
            let (numerator, denominator) = self.copper_branch(network, id)?.resistance_terms();
            resistances.insert(id, numerator as f64 / denominator as f64);
        }
        let minimum = resistances.values().copied().fold(f64::INFINITY, f64::min);
        let conductance_ratio: f64 = resistances.values().map(|value| minimum / value).sum();
        Ok(json!({
            "revision":revision,"network_id":network,"group_id":group_id,
            "branch_resistances_nano_ohms":resistances,"equivalent_nano_ohms":minimum/conductance_ratio,
        }))
    }

    pub(crate) fn has_parallel_groups(&self) -> bool {
        !self.parallel_groups.is_empty()
    }

    fn validate_parallel_group(&self, network: &str, group: &ParallelGroup) -> Result<()> {
        let mut branches = group.branches.iter();
        let first = branches
            .next()
            .filter(|_| group.branches.len() >= 2)
            .ok_or("parallel group requires at least two copper branches")?;
        let nodes = self.copper_branch(network, first)?.nodes();
        for branch in branches {
            if self.copper_branch(network, branch)?.nodes() != nodes {
                return Err(
                    format!("parallel branch {branch:?} has different terminal nodes").into(),
                );
            }
        }
        Ok(())
    }

    pub(crate) fn contact_report(
        &self,
        revision: u64,
        network: &str,
        contact_id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let contacts = self
            .contacts
            .get(network)
            .ok_or_else(|| format!("no contacts in DC network {network:?}"))?;
        let selected = contacts
            .get(contact_id)
            .ok_or_else(|| format!("unknown DC contact {contact_id:?}"))?;
        let copper_nano_ohms = self
            .copper_branch(network, &selected.branch_id)?
            .resistance_nano_ohms()?;
        let mut total_nano_ohms = copper_nano_ohms;
        let mut terms = Vec::new();
        for (id, contact) in contacts
            .iter()
            .filter(|(_, entry)| entry.branch_id == selected.branch_id)
        {
            total_nano_ohms = total_nano_ohms
                .checked_add(contact.resistance_nano_ohms.get())
                .ok_or("series contact resistance overflow")?;
            terms
                .push(json!({"contact_id":id,"resistance_nano_ohms":contact.resistance_nano_ohms}));
        }
        Ok(json!({
            "revision":revision,"network_id":network,"contact_id":contact_id,"contact":selected,
            "copper_nano_ohms":copper_nano_ohms,"series_contacts":terms,"total_nano_ohms":total_nano_ohms,
        }))
    }

    pub(crate) fn has_contacts(&self) -> bool {
        !self.contacts.is_empty()
    }

    pub(crate) fn temperature_report(
        &self,
        revision: u64,
        network: &str,
        model_id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let model = self
            .temperature_models
            .get(network)
            .and_then(|models| models.get(model_id))
            .ok_or_else(|| format!("unknown DC temperature model {model_id:?} in {network:?}"))?;
        let branch = self.copper_branch(network, &model.branch_id)?;
        let delta_millic = i64::from(model.temperature_millic) - i64::from(model.reference_millic);
        const ONE_BILLION: u128 = 1_000_000_000;
        let correction =
            1_000_000_000i128 + i128::from(model.coefficient_ppm_per_c) * i128::from(delta_millic);
        let mut outcome = "invalid_linear_adjustment";
        let mut adjusted = None;
        if correction > 0 {
            let (numerator, denominator) = branch.resistance_terms();
            let scaled = numerator
                .checked_mul(u128::try_from(correction)?)
                .ok_or("temperature-adjusted resistance arithmetic overflow")?;
            adjusted = Some(u64::try_from(scaled.div_ceil(denominator * ONE_BILLION))?);
            outcome = if delta_millic == 0 {
                "reference_temperature"
            } else {
                "correction_applied"
            };
        }
        Ok(json!({
            "revision":revision,"network_id":network,"model_id":model_id,"model":model,
            "delta_millic":delta_millic,"base_nano_ohms":branch.resistance_nano_ohms()?,
            "adjusted_nano_ohms":adjusted,"outcome":outcome,
        }))
    }

    pub(crate) fn temperature_review(
        &self,
        revision: u64,
        network: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;
        let models = self
            .temperature_models
            .get(network)
            .ok_or_else(|| format!("no temperature models in DC network {network:?}"))?;
        let mut reports = Vec::new();
        let mut findings = Vec::new();
        for (id, model) in models {
            let report = self.temperature_report(revision, network, id)?;
            let explanation = match report["outcome"].as_str() {
                Some("reference_temperature") => {
                    "At the reference temperature the copper resistance is unchanged."
                }
                Some("invalid_linear_adjustment") => {
                    "The linear correction gives a nonpositive resistance factor."
                }
                _ => {
                    "The saved coefficient scales the copper resistance from the reference temperature."
                }
            };
            findings.push(json!({
                "model_id":id,"branch_id":model.branch_id,"code":report["outcome"],"explanation":explanation,
            }));
            reports.push(report);
        }
        Ok(json!({"revision":revision,"network_id":network,"models":reports,"findings":findings}))
    }

    pub(crate) fn has_temperature_models(&self) -> bool {
        !self.temperature_models.is_empty()
    }

    pub(crate) fn island_study_report(
        &self,
        revision: u64,
        network: &str,
        study_id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let study = self.island_study(network, study_id)?;
        let graph = self.branch_graph(network)?;
        let mut components = Vec::new();
        let mut floating_count = 0;
        for nodes in connected_components(&graph) {
            let mut has_source = false;
            let node_voltages_uv: BTreeMap<_, _> = nodes
                .iter()
                .map(|&node| {
                    let voltage = study.source_potentials_uv.get(node);
                    has_source |= voltage.is_some();
                    (node, voltage)
                })
                .collect();
            if !has_source {
                floating_count += 1;
            }
            components.push(json!({
                "nodes":nodes,"node_voltages_uv":node_voltages_uv,
                "outcome":if has_source {"has_source"} else {"floating"},
            }));
        }
        Ok(json!({
            "revision":revision,"network_id":network,"study_id":study_id,"study":study,
            "components":components,"floating_count":floating_count,
        }))
    }

    pub(crate) fn has_island_studies(&self) -> bool {
        !self.island_studies.is_empty()
    }

    fn branch_graph(&self, network: &str) -> Result<BTreeMap<&str, Vec<&str>>> {
        let branches = self
            .copper_branches
            .get(network)
            .ok_or_else(|| format!("unknown DC network {network:?}"))?;
        let mut graph: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for branch in branches.values() {
            graph.entry(&branch.from).or_default().push(&branch.to);
            graph.entry(&branch.to).or_default().push(&branch.from);
        }
        Ok(graph)
    }

    fn validate_island_study(&self, network: &str, study: &IslandStudy) -> Result<()> {
        let graph = self.branch_graph(network)?;
        for node in study.source_potentials_uv.keys() {
            if !graph.contains_key(node.as_str()) {
                return Err(format!("island study names unknown source node {node:?}").into());
            }
        }
        Ok(())
    }

    fn reference_selection(&self, network: &str, id: &str) -> Result<&ReferenceSelection> {
        self.reference_selections
            .get(network)
            .and_then(|selections| selections.get(id))
            .ok_or_else(|| format!("unknown reference selection {id:?} in {network:?}").into())
    }

    pub(crate) fn reference_report(
        &self,
        revision: u64,
        network: &str,
        selection_id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let selection = self.reference_selection(network, selection_id)?;
        let study = self.island_study(network, &selection.study_id)?;
        let graph = self.branch_graph(network)?;
        let mut missing = 0;
        let mut reviewed = Vec::new();
        for nodes in connected_components(&graph) {
            let sources: Vec<_> = nodes
                .iter()
                .copied()
                .filter(|&node| study.source_potentials_uv.contains_key(node))
                .collect();
            let references: Vec<_> = nodes
                .iter()
                .copied()
                .filter(|&node| selection.reference_nodes.contains(node))
                .collect();
            let outcome = if !references.is_empty() {
                "referenced"
            } else if sources.is_empty() {
                "floating"
            } else {
                missing += 1;
                "missing_reference"
            };
            reviewed.push(
                json!({"nodes":nodes,"sources":sources,"references":references,"outcome":outcome}),
            );
        }
        Ok(json!({
            "revision":revision,"network_id":network,"selection_id":selection_id,"selection":selection,
            "outcome":if missing == 0 {"ready"} else {"missing_references"},
            "missing_reference_count":missing,"components":reviewed,
        }))
    }

    pub(crate) fn has_reference_selections(&self) -> bool {
        !self.reference_selections.is_empty()
    }

    fn island_study(&self, network: &str, study_id: &str) -> Result<&IslandStudy> {
        self.island_studies
            .get(network)
            .and_then(|studies| studies.get(study_id))
            .ok_or_else(|| format!("unknown DC island study {study_id:?} in {network:?}").into())
    }

    fn validate_reference_selection(
        &self,
        network: &str,
        selection: &ReferenceSelection,
    ) -> Result<()> {
        let study = self.island_study(network, &selection.study_id)?;
        let graph = self.branch_graph(network)?;
        for node in &selection.reference_nodes {
            if !graph.contains_key(node.as_str()) {
                return Err(format!("unknown voltage reference node {node:?}").into());
            }
            if study
                .source_potentials_uv
                .get(node)
                .is_some_and(|&voltage| voltage != 0)
            {
                return Err(
                    format!("reference node {node:?} has a nonzero source potential").into(),
                );
            }
        }
        Ok(())
    }

    pub(crate) fn has_fixed_current_studies(&self) -> bool {
        !self.fixed_current_studies.is_empty()
    }

    fn validate_fixed_current_study(&self, network: &str, study: &FixedCurrentStudy) -> Result<()> {
        self.reference_selection(network, &study.selection_id)?;
        let graph = self.branch_graph(network)?;
        for sink in study.sinks_ua.keys() {
            if !graph.contains_key(sink.as_str()) {
                return Err(format!("unknown fixed current sink node {sink:?}").into());
            }
        }
        Ok(())
    }

    pub(crate) fn has_source_sharing(&self) -> bool {
        !self.source_sharing.is_empty()
    }

    fn validate_source_sharing(&self, network: &str, sharing: &SourceSharing) -> Result<()> {
        self.require_study_source(network, &sharing.study_id, &sharing.source_node)?;
        if sharing.branches.len() < 2 {
            return Err("source sharing needs at least two branches".into());
        }
        for branch_id in &sharing.branches {
            let branch = self.copper_branch(network, branch_id)?;
            if branch.from != sharing.source_node && branch.to != sharing.source_node {
                return Err(format!(
                    "branch {branch_id:?} does not touch source {:?}",
                    sharing.source_node
                )
                .into());
            }
        }
        Ok(())
    }

    pub(crate) fn has_voltage_limits(&self) -> bool {
        !self.voltage_limits.is_empty()
    }

    fn validate_voltage_limit(&self, network: &str, limit: &VoltageLimit) -> Result<()> {
        self.fixed_current_study(network, &limit.study_id)?;
        if !self
            .branch_graph(network)?
            .contains_key(limit.node.as_str())
        {
            return Err(format!("unknown voltage margin node {:?}", limit.node).into());
        }
        Ok(())
    }

    pub(crate) fn has_current_balance_checks(&self) -> bool {
        !self.current_balance_checks.is_empty()
    }

    fn require_study_source(&self, network: &str, study_id: &str, source: &str) -> Result<()> {
        let study = self.fixed_current_study(network, study_id)?;
        let selection = self.reference_selection(network, &study.selection_id)?;
        let island = self.island_study(network, &selection.study_id)?;
        if !island.source_potentials_uv.contains_key(source) {
            return Err(format!("node {source:?} has no prescribed source potential").into());
        }
        Ok(())
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (network, branches) in &self.copper_branches {
            id(network)?;
            for (branch_id, branch) in branches {
                id(branch_id)?;
                branch.validate()?;
            }
        }
        for (network, groups) in &self.parallel_groups {
            for (group_id, group) in groups {
                id(group_id)?;
                self.validate_parallel_group(network, group)?;
            }
        }
        for (network, contacts) in &self.contacts {
            for (contact_id, contact) in contacts {
                id(contact_id)?;
                self.copper_branch(network, &contact.branch_id)?;
            }
        }
        for (network, models) in &self.temperature_models {
            for (model_id, model) in models {
                id(model_id)?;
                self.copper_branch(network, &model.branch_id)?;
            }
        }
        for (network, studies) in &self.island_studies {
            for (study_id, study) in studies {
                id(study_id)?;
                self.validate_island_study(network, study)?;
            }
        }
        for (network, selections) in &self.reference_selections {
            for (name, selection) in selections {
                id(name)?;
                self.validate_reference_selection(network, selection)?;
            }
        }
        for (network, studies) in &self.fixed_current_studies {
            for (study_id, study) in studies {
                id(study_id)?;
                self.validate_fixed_current_study(network, study)?;
            }
        }
        for (network, records) in &self.source_sharing {
            for (sharing_id, sharing) in records {
                id(sharing_id)?;
                self.validate_source_sharing(network, sharing)?;
            }
        }
        for (network, limits) in &self.voltage_limits {
            for (limit_id, limit) in limits {
                id(limit_id)?;
                self.validate_voltage_limit(network, limit)?;
            }
        }
        for (network, checks) in &self.current_balance_checks {
            for (check_id, check) in checks {
                id(check_id)?;
                self.require_study_source(network, &check.study_id, &check.source_node)?;
            }
        }
        Ok(())
    }
}

/// Save conductor dimensions and material resistivity for a uniform copper branch.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDcCopperBranch {
    network_id: String,
    id: String,
    branch: CopperBranch,
}

impl SetDcCopperBranch {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.network_id)?;
        id(&self.id)?;
        self.branch.validate()?;
        board
            .dc_networks
            .copper_branches
            .entry(self.network_id)
            .or_default()
            .insert(self.id, self.branch);
        Ok(())
    }
}

/// Group copper branches that connect the same pair of terminal nodes.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDcParallelGroup {
    network_id: String,
    id: String,
    group: ParallelGroup,
}

impl SetDcParallelGroup {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let networks = &mut board.dc_networks;
        networks.validate_parallel_group(&self.network_id, &self.group)?;
        networks
            .parallel_groups
            .entry(self.network_id)
            .or_default()
            .insert(self.id, self.group);
        Ok(())
    }
}

/// Record a contact's series resistance on a named copper branch.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDcContactResistance {
    network_id: String,
    id: String,
    contact: ContactResistance,
}

impl SetDcContactResistance {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let networks = &mut board.dc_networks;
        networks.copper_branch(&self.network_id, &self.contact.branch_id)?;
        networks
            .contacts
            .entry(self.network_id)
            .or_default()
            .insert(self.id, self.contact);
        Ok(())
    }
}

/// Store a linear temperature correction for a copper branch.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDcTemperatureModel {
    network_id: String,
    id: String,
    model: TemperatureModel,
}

impl SetDcTemperatureModel {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let networks = &mut board.dc_networks;
        networks.copper_branch(&self.network_id, &self.model.branch_id)?;
        networks
            .temperature_models
            .entry(self.network_id)
            .or_default()
            .insert(self.id, self.model);
        Ok(())
    }
}

/// Save the prescribed source potentials used to identify unpowered components.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDcIslandStudy {
    network_id: String,
    id: String,
    study: IslandStudy,
}

impl SetDcIslandStudy {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let networks = &mut board.dc_networks;
        networks.validate_island_study(&self.network_id, &self.study)?;
        networks
            .island_studies
            .entry(self.network_id)
            .or_default()
            .insert(self.id, self.study);
        Ok(())
    }
}

/// Record zero-voltage reference nodes for an authored DC island study.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDcReferenceSelection {
    network_id: String,
    id: String,
    selection: ReferenceSelection,
}

impl SetDcReferenceSelection {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let networks = &mut board.dc_networks;
        networks.validate_reference_selection(&self.network_id, &self.selection)?;
        networks
            .reference_selections
            .entry(self.network_id)
            .or_default()
            .insert(self.id, self.selection);
        Ok(())
    }
}

/// Define fixed current sinks referred to the selected zero-voltage nodes.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDcFixedCurrentStudy {
    network_id: String,
    id: String,
    study: FixedCurrentStudy,
}

impl SetDcFixedCurrentStudy {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let networks = &mut board.dc_networks;
        networks.validate_fixed_current_study(&self.network_id, &self.study)?;
        networks
            .fixed_current_studies
            .entry(self.network_id)
            .or_default()
            .insert(self.id, self.study);
        Ok(())
    }
}

/// Specify which outgoing branch currents to compare at a source node.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDcSourceSharing {
    network_id: String,
    id: String,
    sharing: SourceSharing,
}

impl SetDcSourceSharing {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let networks = &mut board.dc_networks;
        networks.validate_source_sharing(&self.network_id, &self.sharing)?;
        networks
            .source_sharing
            .entry(self.network_id)
            .or_default()
            .insert(self.id, self.sharing);
        Ok(())
    }
}

/// Specify the minimum voltage at one node in a fixed current study.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDcVoltageLimit {
    network_id: String,
    id: String,
    limit: VoltageLimit,
}

impl SetDcVoltageLimit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let networks = &mut board.dc_networks;
        networks.validate_voltage_limit(&self.network_id, &self.limit)?;
        networks
            .voltage_limits
            .entry(self.network_id)
            .or_default()
            .insert(self.id, self.limit);
        Ok(())
    }
}

/// Record the expected source current and allowed current-balance residual.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDcCurrentBalanceCheck {
    network_id: String,
    id: String,
    check: CurrentBalanceCheck,
}

impl SetDcCurrentBalanceCheck {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let networks = &mut board.dc_networks;
        networks.require_study_source(
            &self.network_id,
            &self.check.study_id,
            &self.check.source_node,
        )?;
        networks
            .current_balance_checks
            .entry(self.network_id)
            .or_default()
            .insert(self.id, self.check);
        Ok(())
    }
}
