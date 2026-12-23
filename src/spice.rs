//! Project-local inputs for SPICE netlist generation.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpiceNetlists {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    ground_aliases: BTreeMap<String, GroundAliases>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    passive_values: BTreeMap<String, PassiveValue>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    controlled_sources: BTreeMap<String, ControlledSource>,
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
        !self.has_ground_aliases() && !self.has_passive_values() && !self.has_controlled_sources()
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
