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
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    children: BTreeMap<String, String>,
}

impl SheetTemplate {
    pub(super) fn validate(&self, template_id: &str) -> Result<()> {
        check_sheet(template_id, &self.name)?;
        for (name, port) in &self.ports {
            id(name)?;
            id(&port.net)?;
        }
        for (name, child) in &self.children {
            id(name)?;
            id(child)?;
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
            children: BTreeMap::new(),
        };
        template.validate(&self.id)?;
        templates.insert(self.id, template);
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSheetTemplateChildren {
    id: String,
    children: Vec<TemplateChild>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TemplateChild {
    name: String,
    template: String,
}

impl SetSheetTemplateChildren {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let mut children = BTreeMap::new();
        for child in self.children {
            if children
                .insert(child.name.clone(), child.template)
                .is_some()
            {
                return Err(format!("duplicate child template name {}", child.name).into());
            }
        }
        for (name, child) in &children {
            id(name)?;
            id(child)?;
        }
        let template = board
            .schematic
            .templates
            .get_mut(&self.id)
            .ok_or_else(|| format!("unknown schematic template {}", self.id))?;
        let previous = std::mem::replace(&mut template.children, children);
        if let Err(error) = board.schematic.validate_template_dependencies() {
            board
                .schematic
                .templates
                .get_mut(&self.id)
                .expect("known template")
                .children = previous;
            return Err(error);
        }
        Ok(())
    }
}

#[derive(Debug)]
pub(crate) struct TemplateCycle(pub(crate) Vec<String>);

impl std::fmt::Display for TemplateCycle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "schematic template cycle: {}", self.0.join(" -> "))
    }
}

impl std::error::Error for TemplateCycle {}

impl super::Schematic {
    pub(super) fn validate_template_dependencies(&self) -> Result<()> {
        for (id, template) in &self.templates {
            for (name, child) in &template.children {
                if !self.templates.contains_key(child) {
                    return Err(format!(
                        "template {id} child {name} references unknown template {child}"
                    )
                    .into());
                }
            }
        }
        enum Visit<'a> {
            Enter(&'a str),
            Leave(&'a str),
        }
        let mut done = std::collections::BTreeSet::new();
        let mut visiting = std::collections::BTreeSet::new();
        let mut path = Vec::new();
        for root in self.templates.keys() {
            let mut pending = vec![Visit::Enter(root)];
            while let Some(step) = pending.pop() {
                match step {
                    Visit::Enter(id) if done.contains(id) => {}
                    Visit::Enter(id) => {
                        if !visiting.insert(id) {
                            let start = path
                                .iter()
                                .position(|ancestor| *ancestor == id)
                                .expect("visiting node in DFS path");
                            let cycle = path[start..]
                                .iter()
                                .copied()
                                .chain([id])
                                .map(str::to_owned)
                                .collect();
                            return Err(TemplateCycle(cycle).into());
                        }
                        path.push(id);
                        pending.push(Visit::Leave(id));
                        for child in self.templates[id].children.values().rev() {
                            pending.push(Visit::Enter(child));
                        }
                    }
                    Visit::Leave(id) => {
                        path.pop();
                        visiting.remove(id);
                        done.insert(id);
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub(super) struct QualifiedSheetPath(Vec<String>);

impl TryFrom<String> for QualifiedSheetPath {
    type Error = Box<dyn std::error::Error>;

    fn try_from(path: String) -> Result<Self> {
        let relative = path
            .strip_prefix("root/")
            .ok_or("sheet instance path must begin with root/")?;
        let segments = relative
            .split('/')
            .map(|segment| {
                id(segment)?;
                Ok(segment.to_owned())
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self(segments))
    }
}

impl From<QualifiedSheetPath> for String {
    fn from(path: QualifiedSheetPath) -> Self {
        format!("root/{}", path.0.join("/"))
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstantiateSheetTemplate {
    path: QualifiedSheetPath,
    template: String,
}

impl InstantiateSheetTemplate {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let schematic = &mut board.schematic;
        schematic.validate_template_instance(&self.path, &self.template)?;
        match schematic.template_instances.entry(self.path) {
            std::collections::btree_map::Entry::Vacant(vacant) => {
                vacant.insert(self.template);
                Ok(())
            }
            std::collections::btree_map::Entry::Occupied(occupied) => {
                let path = String::from(occupied.key().clone());
                Err(format!("sheet instance path {path} already exists").into())
            }
        }
    }
}

impl super::Schematic {
    pub(super) fn validate_template_instance(
        &self,
        path: &QualifiedSheetPath,
        template: &str,
    ) -> Result<()> {
        let [name] = path.0.as_slice() else {
            return Err("an instance declaration requires one segment below root".into());
        };
        if !self.templates.contains_key(template) {
            return Err(format!("unknown schematic template {template}").into());
        }
        if name == "root" || self.sheets.contains_key(name) {
            return Err(format!("sheet instance name {name} is already used or reserved").into());
        }
        Ok(())
    }
}
