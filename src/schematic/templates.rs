use super::{Port, check_sheet};
use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SheetTemplate {
    name: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    ports: BTreeMap<String, Port>,
}

impl SheetTemplate {
    pub(super) fn validate(&self, template_id: &str) -> Result<()> {
        check_sheet(template_id, &self.name)?;
        for (name, port) in &self.ports {
            id(name)?;
            id(&port.net)?;
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefineSheetTemplate {
    id: String,
    name: String,
    #[serde(default)]
    ports: Vec<TemplatePort>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TemplatePort {
    name: String,
    net: String,
    direction: super::PortDirection,
}

impl DefineSheetTemplate {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let templates = &mut board.schematic.templates;
        if templates.contains_key(&self.id) {
            return Err(format!("schematic template {} already exists", self.id).into());
        }
        let mut ports = BTreeMap::new();
        for port in self.ports {
            if ports
                .insert(
                    port.name.clone(),
                    Port {
                        net: port.net,
                        direction: port.direction,
                    },
                )
                .is_some()
            {
                return Err(format!("duplicate template port {}", port.name).into());
            }
        }
        let template = SheetTemplate {
            name: self.name,
            ports,
        };
        template.validate(&self.id)?;
        templates.insert(self.id, template);
        Ok(())
    }
}
