use super::{InterfaceRole, Schematic};
use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Contract {
    template: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    required_ports: BTreeMap<String, Option<InterfaceRole>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefineElectricalContract {
    id: String,
    template: String,
}

impl DefineElectricalContract {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let schematic = &mut board.schematic;
        id(&self.id)?;
        if !schematic.templates.contains_key(&self.template) {
            return Err(format!(
                "unknown template {} for electrical contract {}",
                self.template, self.id
            )
            .into());
        }
        match schematic.electrical_contracts.entry(self.id) {
            std::collections::btree_map::Entry::Occupied(entry) => {
                Err(format!("electrical contract {} already exists", entry.key()).into())
            }
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(Contract {
                    required_ports: BTreeMap::new(),
                    template: self.template,
                });
                Ok(())
            }
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetElectricalContractPorts {
    id: String,
    ports: Vec<RequiredPort>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RequiredPort {
    port: String,
    role: Option<InterfaceRole>,
}

impl SetElectricalContractPorts {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let schematic = &mut board.schematic;
        let contract = schematic
            .electrical_contracts
            .get_mut(&self.id)
            .ok_or_else(|| format!("unknown electrical contract {}", self.id))?;
        let mut required_ports = BTreeMap::new();
        for entry in self.ports {
            if !schematic.templates[&contract.template]
                .ports
                .contains_key(&entry.port)
            {
                return Err(format!(
                    "unknown port {} on template {} for contract {}",
                    entry.port, contract.template, self.id
                )
                .into());
            }
            if required_ports
                .insert(entry.port.clone(), entry.role)
                .is_some()
            {
                return Err(format!(
                    "duplicate required port {} on contract {}",
                    entry.port, self.id
                )
                .into());
            }
        }
        contract.required_ports = required_ports;
        Ok(())
    }
}

impl Schematic {
    pub(crate) fn has_electrical_contracts(&self) -> bool {
        !self.electrical_contracts.is_empty()
    }

    pub(super) fn validate_electrical_contracts(&self) -> Result<()> {
        for (name, contract) in &self.electrical_contracts {
            id(name)?;
            if !self.templates.contains_key(&contract.template) {
                return Err(format!(
                    "unknown template {} for electrical contract {name}",
                    contract.template
                )
                .into());
            }
            for port in contract.required_ports.keys() {
                if !self.templates[&contract.template].ports.contains_key(port) {
                    return Err(
                        format!("unknown port {port} for electrical contract {name}").into(),
                    );
                }
            }
        }
        Ok(())
    }

    pub(crate) fn electrical_contracts_report(&self, revision: u64) -> Result<Value> {
        let mut paths = BTreeMap::<&str, Vec<String>>::new();
        for (path, template) in self.expand_template_instances()? {
            paths.entry(template).or_default().push(String::from(path));
        }
        let contracts = self
            .electrical_contracts
            .iter()
            .map(|(name, contract)| {
                let instance_paths = paths
                    .get(contract.template.as_str())
                    .map_or(&[][..], Vec::as_slice);
                let mut result = json!({"id":name,"template":contract.template,"instance_paths":instance_paths});
                if !contract.required_ports.is_empty() {
                    result["boundary_ports"] = json!(contract.required_ports);
                    let findings: Vec<_> = instance_paths.iter().flat_map(|instance| {
                        contract.required_ports.iter().filter(|(_, role)| role.is_none()).map(move |(port,_)| {
                            json!({"kind":"missing_boundary_role","port_path":format!("{instance}/{port}")})
                        })
                    }).collect();
                    result["findings"] = json!(findings);
                }
                result
            })
            .collect::<Vec<_>>();
        Ok(json!({"revision":revision,"contracts":contracts}))
    }
}
