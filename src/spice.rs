//! Project-local inputs for SPICE netlist generation.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

// The lowercase hex encoding is injective even in case-insensitive simulators.
fn encoded_name(prefix: char, id: &str) -> String {
    use std::fmt::Write;

    let mut name = String::with_capacity(1 + 2 * id.len());
    name.push(prefix);
    for byte in id.bytes() {
        write!(&mut name, "{byte:02x}").expect("writing into a String cannot fail");
    }
    name
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpiceNetlists {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    ground_aliases: BTreeMap<String, GroundAliases>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    passive_values: BTreeMap<String, PassiveValue>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    controlled_sources: BTreeMap<String, ControlledSource>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    hierarchical_subcircuits: BTreeMap<String, HierarchicalSubcircuit>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    simulation_exclusions: BTreeMap<String, SimulationExclusion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct GroundAliases {
    nets: BTreeSet<String>,
}

impl GroundAliases {
    fn validate(&self, board: &Board) -> Result<()> {
        if self.nets.is_empty() {
            return Err("SPICE ground aliases need at least one return net".into());
        }
        for net in &self.nets {
            board.require_net(net)?;
        }
        Ok(())
    }
}

impl SpiceNetlists {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_ground_aliases()
            && !self.has_passive_values()
            && !self.has_controlled_sources()
            && !self.has_hierarchical_subcircuits()
            && !self.has_simulation_exclusions()
    }

    pub(crate) fn has_simulation_exclusions(&self) -> bool {
        !self.simulation_exclusions.is_empty()
    }

    pub(crate) fn has_hierarchical_subcircuits(&self) -> bool {
        !self.hierarchical_subcircuits.is_empty()
    }

    pub(crate) fn has_controlled_sources(&self) -> bool {
        !self.controlled_sources.is_empty()
    }

    pub(crate) fn has_passive_values(&self) -> bool {
        !self.passive_values.is_empty()
    }

    pub(crate) fn has_ground_aliases(&self) -> bool {
        !self.ground_aliases.is_empty()
    }

    pub(crate) fn simulation_exclusion_report(
        &self,
        board: &Board,
        revision: u64,
    ) -> Result<serde_json::Value> {
        let excluded_sources: BTreeSet<_> = self
            .simulation_exclusions
            .values()
            .filter(|exclusion| exclusion.target == ExcludedItemKind::ControlledSource)
            .map(|exclusion| &exclusion.target_id)
            .collect();
        let controlled_sources = self
            .controlled_sources
            .keys()
            .filter(|id| !excluded_sources.contains(id))
            .map(|id| self.controlled_source_report(board, revision, id, None))
            .collect::<Result<Vec<_>>>()?;
        let hierarchy = self.hierarchical_subcircuit_report(board, revision, None)?;
        let exclusions: Vec<_> = self
            .simulation_exclusions
            .iter()
            .map(|(id, exclusion)| {
                serde_json::json!({
                    "id":id,"record":exclusion,"outcome":match exclusion.target {
                        ExcludedItemKind::MechanicalHole => "geometry_only",
                        ExcludedItemKind::ControlledSource => "omitted_device",
                    },
                })
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"exclusions":exclusions,
            "controlled_sources":controlled_sources,"subcircuits":hierarchy["instances"],
        }))
    }

    fn node_resolver(
        &self,
        board: &Board,
        ground_alias_id: Option<&str>,
    ) -> Result<impl Fn(&str) -> String + use<>> {
        let resolved = board.resolved_net_names();
        let root = move |net: &str| {
            resolved
                .get(net)
                .map_or_else(|| net.to_owned(), Clone::clone)
        };
        let grounds = if let Some(id) = ground_alias_id {
            let aliases = self
                .ground_aliases
                .get(id)
                .ok_or_else(|| format!("unknown SPICE ground alias set {id:?}"))?;
            aliases.nets.iter().map(|net| root(net)).collect()
        } else {
            BTreeSet::new()
        };
        Ok(move |net: &str| {
            let root = root(net);
            if root == "0" || net == "0" || grounds.contains(&root) {
                "0".to_owned()
            } else {
                encoded_name('n', &root)
            }
        })
    }

    pub(crate) fn hierarchical_subcircuit_report(
        &self,
        board: &Board,
        revision: u64,
        ground_alias_id: Option<&str>,
    ) -> Result<serde_json::Value> {
        let node = self.node_resolver(board, ground_alias_id)?;
        let mut instances = Vec::with_capacity(self.hierarchical_subcircuits.len());
        for (id, instance) in &self.hierarchical_subcircuits {
            let template = board.schematic.instance_template_id(&instance.path)?;
            let binding = board
                .spice_models
                .subcircuit_binding(&instance.binding_id)?;
            let name = encoded_name('X', &instance.path);
            let terminals: Vec<_> = instance.nets.iter().map(|net| node(net)).collect();
            let mut tokens = vec![name.as_str()];
            tokens.extend(terminals.iter().map(String::as_str));
            tokens.push(&binding.subcircuit);
            instances.push(serde_json::json!({
                "id":id,"path":instance.path,"template_id":template,"binding_id":instance.binding_id,
                "model_id":binding.model_id,"subcircuit":binding.subcircuit,
                "source_nets":instance.nets,"terminals":terminals,"instance":name,
                "terminal_order":binding.terminals,"line":tokens.join(" "),
            }));
        }
        Ok(serde_json::json!({
            "revision":revision,"ground_alias_id":ground_alias_id,"instances":instances,
        }))
    }

    pub(crate) fn controlled_source_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
        ground_alias_id: Option<&str>,
    ) -> Result<serde_json::Value> {
        let source = self
            .controlled_sources
            .get(name)
            .ok_or_else(|| format!("unknown SPICE controlled source {name:?}"))?;
        let node = self.node_resolver(board, ground_alias_id)?;
        let terminals = [
            node(&source.output.positive),
            node(&source.output.negative),
            node(&source.control.positive),
            node(&source.control.negative),
        ];
        let prefix = match source.kind {
            ControlledSourceKind::VoltageControlledVoltage => 'E',
            ControlledSourceKind::VoltageControlledCurrent => 'G',
        };
        let instance = encoded_name(prefix, name);
        let gain = format!(
            "{}e{}",
            source.gain_coefficient, source.gain_decimal_exponent
        );
        let line = format!("{instance} {} {gain}", terminals.join(" "));
        Ok(serde_json::json!({
            "revision":revision,"source_id":name,"ground_alias_id":ground_alias_id,
            "source":source,"terminals":terminals,"instance":instance,"line":line,
        }))
    }

    pub(crate) fn passive_value_report(
        &self,
        revision: u64,
        component: &str,
    ) -> Result<serde_json::Value> {
        let value = self
            .passive_values
            .get(component)
            .ok_or_else(|| format!("unknown SPICE passive component {component:?}"))?;
        let unit = match value.kind {
            PassiveKind::Resistance => "ohm",
            PassiveKind::Capacitance => "farad",
            PassiveKind::Inductance => "henry",
        };
        Ok(serde_json::json!({
            "revision":revision,"component":component,"kind":value.kind,"unit":unit,
            "coefficient":value.coefficient,"decimal_exponent":value.decimal_exponent,
            "spice_value":format!("{}e{}", value.coefficient, value.decimal_exponent),
        }))
    }

    pub(crate) fn ground_alias_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let aliases = self
            .ground_aliases
            .get(name)
            .ok_or_else(|| format!("unknown SPICE ground alias set {name:?}"))?;
        let resolved_names = board.resolved_net_names();
        let nodes: Vec<_> = aliases
            .nets
            .iter()
            .map(|net| {
                serde_json::json!({
                    "source_net":net,
                    "resolved_net":resolved_names.get(net).unwrap_or(net),
                    "node":"0",
                })
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"alias_id":name,"outcome":"resolved","nodes":nodes,
        }))
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, exclusion) in &self.simulation_exclusions {
            id(name)?;
            exclusion.validate(board)?;
        }
        for (name, aliases) in &self.ground_aliases {
            id(name)?;
            aliases.validate(board)?;
        }
        for (component, passive) in &self.passive_values {
            id(component)?;
            passive.validate()?;
        }
        for (source_id, source) in &self.controlled_sources {
            id(source_id)?;
            source.validate(board)?;
        }
        let mut occupied_paths = BTreeSet::new();
        for (name, instance) in &self.hierarchical_subcircuits {
            id(name)?;
            instance.validate(board)?;
            if !occupied_paths.insert(&instance.path) {
                return Err(format!("duplicate SPICE subcircuit at {:?}", instance.path).into());
            }
        }
        Ok(())
    }
}

/// Store the return nets that a simulation maps to SPICE node zero.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSpiceGroundAliases {
    id: String,
    aliases: GroundAliases,
}

impl SetSpiceGroundAliases {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.aliases.validate(board)?;
        board
            .spice_netlists
            .ground_aliases
            .insert(self.id, self.aliases);
        Ok(())
    }
}

// Store base-unit values as exact decimal quantities. SPICE suffix spelling is
// a property of the rendered netlist, so it never changes the stored magnitude.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PassiveValue {
    kind: PassiveKind,
    coefficient: u64,
    decimal_exponent: i8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum PassiveKind {
    Resistance,
    Capacitance,
    Inductance,
}

impl PassiveValue {
    fn validate(&self) -> Result<()> {
        if self.coefficient == 0 || !(-30..=30).contains(&self.decimal_exponent) {
            return Err("SPICE passive value needs a positive coefficient and a decimal exponent from -30 to 30".into());
        }
        Ok(())
    }
}

/// Give a simulation component an exact resistance, capacitance or inductance.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSpicePassiveValue {
    component: String,
    value: PassiveValue,
}

impl SetSpicePassiveValue {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.component)?;
        self.value.validate()?;
        board
            .spice_netlists
            .passive_values
            .insert(self.component, self.value);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ControlledSource {
    kind: ControlledSourceKind,
    output: TerminalPair,
    control: TerminalPair,
    gain_coefficient: i64,
    gain_decimal_exponent: i8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ControlledSourceKind {
    VoltageControlledVoltage,
    VoltageControlledCurrent,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TerminalPair {
    positive: String,
    negative: String,
}

impl ControlledSource {
    fn validate(&self, board: &Board) -> Result<()> {
        if !(-30..=30).contains(&self.gain_decimal_exponent) {
            return Err(
                "SPICE controlled source gain needs a decimal exponent from -30 to 30".into(),
            );
        }
        for net in [
            &self.output.positive,
            &self.output.negative,
            &self.control.positive,
            &self.control.negative,
        ] {
            if net != "0" {
                board.require_net(net)?;
            }
        }
        Ok(())
    }
}

/// Store an ideal voltage-controlled source with ordered terminal pairs.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSpiceControlledSource {
    id: String,
    source: ControlledSource,
}

impl SetSpiceControlledSource {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.source.validate(board)?;
        board
            .spice_netlists
            .controlled_sources
            .insert(self.id, self.source);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct HierarchicalSubcircuit {
    path: String,
    binding_id: String,
    nets: Vec<String>,
}

impl HierarchicalSubcircuit {
    fn validate(&self, board: &Board) -> Result<()> {
        board.schematic.instance_template_id(&self.path)?;
        let binding = board.spice_models.subcircuit_binding(&self.binding_id)?;
        if self.nets.len() != binding.terminals.len() {
            return Err(format!(
                "SPICE subcircuit {:?} needs {} terminal nets in binding order",
                self.binding_id,
                binding.terminals.len(),
            )
            .into());
        }
        for net in &self.nets {
            if net != "0" {
                board.require_net(net)?;
            }
        }
        Ok(())
    }
}

/// Connect a schematic block instance to a SPICE subcircuit binding.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSpiceHierarchicalSubcircuit {
    id: String,
    instance: HierarchicalSubcircuit,
}

impl SetSpiceHierarchicalSubcircuit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.instance.validate(board)?;
        if board
            .spice_netlists
            .hierarchical_subcircuits
            .iter()
            .any(|(id, instance)| id != &self.id && instance.path == self.instance.path)
        {
            return Err(format!("duplicate SPICE subcircuit at {:?}", self.instance.path).into());
        }
        board
            .spice_netlists
            .hierarchical_subcircuits
            .insert(self.id, self.instance);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SimulationExclusion {
    target: ExcludedItemKind,
    target_id: String,
    reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ExcludedItemKind {
    MechanicalHole,
    ControlledSource,
}

impl SimulationExclusion {
    fn validate(&self, board: &Board) -> Result<()> {
        id(&self.target_id)?;
        if self.reason.trim().is_empty() {
            return Err("SPICE simulation exclusion needs a reason".into());
        }
        let exists = match self.target {
            ExcludedItemKind::MechanicalHole => board.holes.contains_key(&self.target_id),
            ExcludedItemKind::ControlledSource => board
                .spice_netlists
                .controlled_sources
                .contains_key(&self.target_id),
        };
        if !exists {
            return Err(format!("unknown SPICE exclusion target {:?}", self.target_id).into());
        }
        Ok(())
    }
}

/// Record why a geometry feature or authored source is omitted from simulation.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSpiceSimulationExclusion {
    id: String,
    exclusion: SimulationExclusion,
}

impl SetSpiceSimulationExclusion {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.exclusion.validate(board)?;
        board
            .spice_netlists
            .simulation_exclusions
            .insert(self.id, self.exclusion);
        Ok(())
    }
}
