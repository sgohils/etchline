use super::{InterfaceRole, Port, PortDirection, check_sheet};
use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SheetTemplate {
    pub(super) name: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) ports: BTreeMap<String, Port>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    supply_ports: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    parameters: BTreeMap<String, BlockParameter>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    children: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    symbols: BTreeMap<String, TemplateSymbol>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    local_nets: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) child_port_bindings: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pin_nets: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    net_classes: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TemplateSymbol {
    part: String,
    library_revision: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    contact_keys: BTreeMap<String, ContactKey>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ContactKeyState {
    #[default]
    Active,
    Spare,
    Reserved,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ContactKey {
    key: String,
    #[serde(default)]
    state: ContactKeyState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    group: Option<String>,
    #[serde(default = "required_contact")]
    required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    polarity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    equivalence_group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mating_position: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mounting_side: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    keying: Option<String>,
}

fn required_contact() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TemplateSymbolIdentity {
    pub path: String,
    pub local_ref: String,
    pub part: String,
    pub library_revision: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum BlockParameterUnit {
    Ohm,
    Milliohm,
    Millivolt,
    Count,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct BlockParameter {
    unit: BlockParameterUnit,
    default: i64,
}

fn validate_parameters(parameters: &BTreeMap<String, BlockParameter>) -> Result<()> {
    for (name, parameter) in parameters {
        id(name)?;
        if parameter.default < 0 && parameter.unit != BlockParameterUnit::Millivolt {
            return Err(format!("parameter {name:?} requires a nonnegative default").into());
        }
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSheetTemplateParameters {
    id: String,
    parameters: BTreeMap<String, BlockParameter>,
}

impl SetSheetTemplateParameters {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        validate_parameters(&self.parameters)?;
        let template = board
            .schematic
            .templates
            .get_mut(&self.id)
            .ok_or_else(|| format!("unknown schematic template {:?}", self.id))?;
        template.parameters = self.parameters;
        Ok(())
    }
}

impl SheetTemplate {
    fn local_net_names(&self) -> BTreeSet<&str> {
        self.local_nets
            .iter()
            .map(String::as_str)
            .chain(self.ports.values().map(|port| port.net.as_str()))
            .collect()
    }

    pub(super) fn validate_symbols(&self, board: &Board) -> Result<()> {
        for (local_ref, symbol) in &self.symbols {
            id(local_ref)?;
            board.footprint(&symbol.part, symbol.library_revision, crate::parts::get)?;
        }
        Ok(())
    }

    pub(super) fn validate(&self, template_id: &str) -> Result<()> {
        check_sheet(template_id, &self.name)?;
        validate_parameters(&self.parameters)?;
        for name in &self.local_nets {
            id(name)?;
        }
        for (name, port) in &self.ports {
            id(name)?;
            id(&port.net)?;
            if let Some(domain) = &port.voltage_domain {
                id(domain)?;
            }
        }
        if self
            .supply_ports
            .iter()
            .any(|name| !self.ports.contains_key(name))
        {
            return Err(format!("template {template_id:?} marks an unknown port as supply").into());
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
    #[serde(default)]
    supply: bool,
    #[serde(default)]
    role: Option<InterfaceRole>,
    #[serde(default)]
    voltage_domain: Option<String>,
}

impl DefineSheetTemplate {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let templates = &mut board.schematic.templates;
        if templates.contains_key(&self.id) {
            return Err(format!("schematic template {} already exists", self.id).into());
        }
        let mut ports = BTreeMap::new();
        let mut supply_ports = BTreeSet::new();
        for port in self.ports {
            if port.supply {
                supply_ports.insert(port.name.clone());
            }
            if matches!(
                (port.role, port.direction),
                (Some(InterfaceRole::Source), PortDirection::Input)
                    | (Some(InterfaceRole::Destination), PortDirection::Output)
                    | (
                        Some(InterfaceRole::Bidirectional),
                        PortDirection::Input | PortDirection::Output
                    )
            ) {
                return Err(format!(
                    "interface role {:?} conflicts with direction {:?} on port {}",
                    port.role, port.direction, port.name
                )
                .into());
            }
            if ports
                .insert(
                    port.name.clone(),
                    Port {
                        net: port.net,
                        direction: port.direction,
                        role: port.role,
                        voltage_domain: port.voltage_domain,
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
            supply_ports,
            parameters: BTreeMap::new(),
            children: BTreeMap::new(),
            symbols: BTreeMap::new(),
            local_nets: BTreeSet::new(),
            child_port_bindings: BTreeMap::new(),
            pin_nets: BTreeMap::new(),
            net_classes: BTreeMap::new(),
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
        if let Err(error) = board
            .schematic
            .validate_template_dependencies()
            .and_then(|()| board.schematic.validate_template_bindings())
            .and_then(|()| board.schematic.validate_template_directions())
            .and_then(|()| board.schematic.validate_template_symbol_count())
        {
            board
                .schematic
                .templates
                .get_mut(&self.id)
                .expect("known template")
                .children = previous;
            return Err(error);
        }
        refresh_template_references(board)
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

/// The nested instance paths selected for a saved block inspection.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NestedBlockSelection {
    paths: BTreeSet<QualifiedSheetPath>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetNestedBlockSelection {
    id: String,
    paths: BTreeSet<QualifiedSheetPath>,
}

impl SetNestedBlockSelection {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        if self.paths.is_empty() {
            return Err("select at least one nested block instance".into());
        }
        let available: BTreeSet<_> = board
            .schematic
            .expand_template_instances()?
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        for path in &self.paths {
            if !available.contains(path) {
                return Err(
                    format!("unknown block instance {:?}", String::from(path.clone())).into(),
                );
            }
        }
        board
            .schematic
            .nested_block_selections
            .insert(self.id, NestedBlockSelection { paths: self.paths });
        Ok(())
    }
}

/// The ports allowed to share copper identity between two copies of a block.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BlockIsolationPolicy {
    first: QualifiedSheetPath,
    second: QualifiedSheetPath,
    shared_ports: BTreeSet<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBlockIsolation {
    id: String,
    policy: BlockIsolationPolicy,
}

impl SetBlockIsolation {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        board.schematic.block_isolation_template(&self.policy)?;
        board
            .schematic
            .block_isolation_policies
            .insert(self.id, self.policy);
        Ok(())
    }
}

/// A frozen template graph and its source-library revision.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BlockVersionPin {
    source_template: String,
    library_revision: u32,
    instance: QualifiedSheetPath,
    captured_template: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinBlockVersion {
    id: String,
    template: String,
    library_revision: u32,
    instance: QualifiedSheetPath,
}

impl PinBlockVersion {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        if self.library_revision == 0 {
            return Err("block library revision must be positive".into());
        }
        if board.schematic.block_version_pins.contains_key(&self.id) {
            return Err(format!("block version pin {:?} already exists", self.id).into());
        }
        let graph = board.schematic.block_template_graph(&self.template)?;
        let mut candidate = board.clone();
        let mut aliases = BTreeMap::new();
        let mut number = 0_u64;
        for source in graph.keys() {
            loop {
                number += 1;
                let alias = format!("frozen-block-{number}");
                if !candidate.schematic.templates.contains_key(&alias) {
                    aliases.insert(source.clone(), alias);
                    break;
                }
            }
        }
        for (source, mut frozen) in graph {
            for child in frozen.children.values_mut() {
                *child = aliases[child.as_str()].clone();
            }
            candidate
                .schematic
                .templates
                .insert(aliases[&source].clone(), frozen);
        }
        let captured_template = aliases[&self.template].clone();
        InstantiateSheetTemplate {
            path: self.instance.clone(),
            template: captured_template.clone(),
        }
        .put(&mut candidate)?;
        candidate.schematic.block_version_pins.insert(
            self.id,
            BlockVersionPin {
                source_template: self.template,
                library_revision: self.library_revision,
                instance: self.instance,
                captured_template,
            },
        );
        *board = candidate;
        Ok(())
    }
}

/// Port names to preserve when replacing a child template on its parent definition.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BlockPortMigration {
    parent_template: String,
    child: String,
    source_template: String,
    target_template: String,
    port_map: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBlockPortMigration {
    id: String,
    migration: BlockPortMigration,
}

impl SetBlockPortMigration {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let item = &self.migration;
        let templates = &board.schematic.templates;
        let parent = templates
            .get(&item.parent_template)
            .ok_or("unknown migration parent template")?;
        if parent.children.get(&item.child) != Some(&item.source_template) {
            return Err("migration child does not use the recorded source template".into());
        }
        if item.source_template == item.target_template {
            return Err("migration target template must differ from the source".into());
        }
        let source = templates
            .get(&item.source_template)
            .ok_or("unknown migration source template")?;
        let target = templates
            .get(&item.target_template)
            .ok_or("unknown migration target template")?;
        let mut targets = BTreeSet::new();
        for (from, to) in &item.port_map {
            let old = source
                .ports
                .get(from)
                .ok_or_else(|| format!("unknown source port {from:?}"))?;
            let new = target
                .ports
                .get(to)
                .ok_or_else(|| format!("unknown target port {to:?}"))?;
            if old.direction != new.direction {
                return Err(format!("migration changes direction from {from:?} to {to:?}").into());
            }
            if !targets.insert(to) {
                return Err(format!("more than one source port maps to {to:?}").into());
            }
        }
        board
            .schematic
            .block_port_migrations
            .insert(self.id, self.migration);
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyBlockPortMigration {
    id: String,
}

impl ApplyBlockPortMigration {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let migration = board
            .schematic
            .block_port_migrations
            .get(&self.id)
            .ok_or_else(|| format!("unknown block port migration {:?}", self.id))?;
        let templates = &board.schematic.templates;
        let parent = templates
            .get(&migration.parent_template)
            .ok_or("unknown migration parent template")?;
        if parent.children.get(&migration.child) != Some(&migration.source_template) {
            return Err("migration child no longer uses the recorded source template".into());
        }
        let source = templates
            .get(&migration.source_template)
            .ok_or("unknown migration source template")?;
        let target = templates
            .get(&migration.target_template)
            .ok_or("unknown migration target template")?;
        let mut migrated = BTreeMap::new();
        for (old_name, net) in parent
            .child_port_bindings
            .get(&migration.child)
            .into_iter()
            .flatten()
        {
            let new_name = migration.port_map.get(old_name).unwrap_or(old_name);
            let old = source
                .ports
                .get(old_name)
                .ok_or_else(|| format!("missing bound source port {old_name:?}"))?;
            let new = target
                .ports
                .get(new_name)
                .ok_or_else(|| format!("migration would drop the connection of {old_name:?}"))?;
            if old.direction != new.direction {
                return Err(
                    format!("migration changes direction of bound port {old_name:?}").into(),
                );
            }
            if migrated.insert(new_name.clone(), net.clone()).is_some() {
                return Err(
                    format!("migration collapses multiple connections on {new_name:?}").into(),
                );
            }
        }
        let mut candidate = board.clone();
        let parent = candidate
            .schematic
            .templates
            .get_mut(&migration.parent_template)
            .expect("validated parent template");
        parent
            .children
            .insert(migration.child.clone(), migration.target_template.clone());
        if migrated.is_empty() {
            parent.child_port_bindings.remove(&migration.child);
        } else {
            parent
                .child_port_bindings
                .insert(migration.child.clone(), migrated);
        }
        candidate.schematic.validate_template_dependencies()?;
        candidate.schematic.validate_template_bindings()?;
        candidate.schematic.validate_template_directions()?;
        refresh_template_references(&mut candidate)?;
        candidate.schematic.validate(&candidate)?;
        *board = candidate;
        Ok(())
    }
}

/// Parameter changes and existing overrides to review before upgrading a block.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BlockParameterMigration {
    source_template: String,
    target_template: String,
    renames: BTreeMap<String, String>,
    overrides: BTreeMap<String, i64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBlockParameterMigration {
    id: String,
    migration: BlockParameterMigration,
}

impl SetBlockParameterMigration {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let record = &self.migration;
        if record.source_template == record.target_template {
            return Err("parameter migration target must differ from the source".into());
        }
        for name in [&record.source_template, &record.target_template] {
            if !board.schematic.templates.contains_key(name) {
                return Err(format!("unknown schematic template {name:?}").into());
            }
        }
        for name in record
            .renames
            .keys()
            .chain(record.renames.values())
            .chain(record.overrides.keys())
        {
            id(name)?;
        }
        board
            .schematic
            .block_parameter_migrations
            .insert(self.id, self.migration);
        Ok(())
    }
}

/// An authored component value scoped to one instance and local symbol.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BlockInstanceException {
    instance: QualifiedSheetPath,
    local_ref: String,
    value: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBlockInstanceException {
    id: String,
    exception: BlockInstanceException,
}

impl SetBlockInstanceException {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let entry = &self.exception;
        id(&entry.local_ref)?;
        if entry.value.trim().is_empty() || entry.value.len() > 256 {
            return Err("instance exception value requires 1 to 256 bytes of nonblank text".into());
        }
        let instance = String::from(entry.instance.clone());
        if board
            .schematic
            .template_reference(&instance, &entry.local_ref)
            .is_none()
        {
            return Err(format!("unknown block symbol {instance}/{}", entry.local_ref).into());
        }
        if board
            .schematic
            .block_instance_exceptions
            .iter()
            .any(|(id, existing)| {
                id != &self.id
                    && existing.instance == entry.instance
                    && existing.local_ref == entry.local_ref
            })
        {
            return Err(
                "another exception already supplies a value for this instance symbol".into(),
            );
        }
        board
            .schematic
            .block_instance_exceptions
            .insert(self.id, self.exception);
        Ok(())
    }
}

/// Selected instance paths and their intended replacement templates.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NestedUpgradePlan {
    targets: BTreeMap<QualifiedSheetPath, String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetNestedUpgradePlan {
    id: String,
    targets: BTreeMap<QualifiedSheetPath, String>,
}

impl SetNestedUpgradePlan {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        if self.targets.is_empty() {
            return Err("nested upgrade plan must select at least one instance".into());
        }
        let available: BTreeMap<_, _> = board
            .schematic
            .expand_template_instances()?
            .into_iter()
            .collect();
        for (path, target) in &self.targets {
            if !available.contains_key(path) {
                return Err(
                    format!("unknown upgrade instance {:?}", String::from(path.clone())).into(),
                );
            }
            if !board.schematic.templates.contains_key(target) {
                return Err(format!("unknown upgrade target template {target:?}").into());
            }
        }
        board.schematic.nested_upgrade_plans.insert(
            self.id,
            NestedUpgradePlan {
                targets: self.targets,
            },
        );
        Ok(())
    }
}

/// Ordered port migration steps executed as one board change.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BlockUpgradeBatch {
    migrations: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBlockUpgradeBatch {
    id: String,
    migrations: Vec<String>,
}

impl SetBlockUpgradeBatch {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        if self.migrations.is_empty() || self.migrations.len() > MAX_EXPANDED_INSTANCES {
            return Err("block upgrade batch requires between 1 and 512 migrations".into());
        }
        let mut seen = BTreeSet::new();
        for migration in &self.migrations {
            if !seen.insert(migration) {
                return Err(format!("duplicate batch migration {migration:?}").into());
            }
            if !board
                .schematic
                .block_port_migrations
                .contains_key(migration)
            {
                return Err(format!("unknown block port migration {migration:?}").into());
            }
        }
        board.schematic.block_upgrade_batches.insert(
            self.id,
            BlockUpgradeBatch {
                migrations: self.migrations,
            },
        );
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyBlockUpgradeBatch {
    id: String,
}

enum BlockUpgradeEvaluation {
    Ready {
        board: Box<Board>,
        prepared: Vec<String>,
    },
    RolledBack {
        prepared: Vec<String>,
        failed_migration: String,
        error: String,
    },
}

fn evaluate_block_upgrade(board: &Board, batch_id: &str) -> Result<BlockUpgradeEvaluation> {
    let batch = board
        .schematic
        .block_upgrade_batches
        .get(batch_id)
        .ok_or_else(|| format!("unknown block upgrade batch {batch_id:?}"))?;
    if batch.migrations.is_empty() || batch.migrations.len() > MAX_EXPANDED_INSTANCES {
        return Err("block upgrade batch requires between 1 and 512 migrations".into());
    }
    let mut candidate = Box::new(board.clone());
    let mut prepared = Vec::new();
    for migration in &batch.migrations {
        if let Err(error) = (ApplyBlockPortMigration {
            id: migration.clone(),
        })
        .put(&mut candidate)
        {
            return Ok(BlockUpgradeEvaluation::RolledBack {
                prepared,
                failed_migration: migration.clone(),
                error: error.to_string(),
            });
        }
        prepared.push(migration.clone());
    }
    Ok(BlockUpgradeEvaluation::Ready {
        board: candidate,
        prepared,
    })
}

impl ApplyBlockUpgradeBatch {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        match evaluate_block_upgrade(board, &self.id)? {
            BlockUpgradeEvaluation::Ready {
                board: candidate, ..
            } => {
                *board = *candidate;
                Ok(())
            }
            BlockUpgradeEvaluation::RolledBack {
                failed_migration,
                error,
                ..
            } => {
                Err(format!("batch rolled back at migration {failed_migration:?}: {error}").into())
            }
        }
    }
}

pub(crate) fn block_upgrade_batch_report(
    board: &Board,
    revision: u64,
    batch_id: &str,
) -> Result<serde_json::Value> {
    let migrations = &board
        .schematic
        .block_upgrade_batches
        .get(batch_id)
        .ok_or_else(|| format!("unknown block upgrade batch {batch_id:?}"))?
        .migrations;
    let result = evaluate_block_upgrade(board, batch_id)?;
    let (outcome, prepared, failed_migration, error) = match result {
        BlockUpgradeEvaluation::Ready { prepared, .. } => ("ready", prepared, None, None),
        BlockUpgradeEvaluation::RolledBack {
            prepared,
            failed_migration,
            error,
        } => ("rolled_back", prepared, Some(failed_migration), Some(error)),
    };
    Ok(serde_json::json!({
        "revision":revision,"batch_id":batch_id,"migrations":migrations,
        "outcome":outcome,"prepared_on_copy":prepared,"failed_migration":failed_migration,
        "error":error,"persisted":false,
    }))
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
        if schematic.template_instances.contains_key(&self.path) {
            let path = String::from(self.path);
            return Err(format!("sheet instance path {path} already exists").into());
        }
        schematic
            .template_instances
            .insert(self.path.clone(), self.template);
        if let Err(error) = board
            .schematic
            .validate_template_symbol_count()
            .and_then(|()| board.schematic.validate_template_directions())
            .and_then(|()| {
                board
                    .schematic
                    .expanded_template_net_classes(board)
                    .map(|_| ())
            })
        {
            board.schematic.template_instances.remove(&self.path);
            return Err(error);
        }
        refresh_template_references(board)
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

const MAX_INSTANCE_DEPTH: usize = 16;
const MAX_EXPANDED_INSTANCES: usize = 512;
const MAX_EXPANDED_SYMBOLS: usize = 4096;

pub(super) struct InstanceExpansion<'a> {
    pub(super) instances: Vec<(QualifiedSheetPath, &'a str)>,
    pub(super) visited_instances: usize,
}

impl super::Schematic {
    pub(super) fn expand_template_instances(&self) -> Result<Vec<(QualifiedSheetPath, &str)>> {
        Ok(self.expand_template_instances_counted()?.instances)
    }

    pub(super) fn expand_template_instances_counted(&self) -> Result<InstanceExpansion<'_>> {
        let too_many = || format!("schematic expansion exceeds {MAX_EXPANDED_INSTANCES} instances");
        if self.template_instances.len() > MAX_EXPANDED_INSTANCES {
            return Err(too_many().into());
        }
        let mut pending: Vec<_> = self
            .template_instances
            .iter()
            .rev()
            .map(|(path, id)| (path.clone(), id.as_str()))
            .collect();
        let mut expanded = Vec::new();
        let mut visited_instances = 0;
        while let Some((path, id)) = pending.pop() {
            visited_instances += 1;
            let template = &self.templates[id];
            if !template.children.is_empty() && path.0.len() == MAX_INSTANCE_DEPTH {
                let path = String::from(path);
                return Err(format!(
                    "schematic expansion exceeds depth {MAX_INSTANCE_DEPTH} below {path}"
                )
                .into());
            }
            if expanded
                .len()
                .saturating_add(1)
                .saturating_add(pending.len())
                .saturating_add(template.children.len())
                > MAX_EXPANDED_INSTANCES
            {
                return Err(too_many().into());
            }
            for (name, child) in template.children.iter().rev() {
                let mut child_path = path.clone();
                child_path.0.push(name.clone());
                pending.push((child_path, child));
            }
            expanded.push((path, id));
        }
        Ok(InstanceExpansion {
            instances: expanded,
            visited_instances,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSheetTemplateSymbols {
    id: String,
    symbols: Vec<SymbolDeclaration>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SymbolDeclaration {
    local_ref: String,
    part: String,
    library_revision: u32,
}

impl SetSheetTemplateSymbols {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let old_symbols = board
            .schematic
            .templates
            .get(&self.id)
            .map(|template| template.symbols.clone())
            .unwrap_or_default();
        let mut symbols = BTreeMap::new();
        for symbol in self.symbols {
            id(&symbol.local_ref)?;
            board.footprint(&symbol.part, symbol.library_revision, crate::parts::get)?;
            let local_ref = symbol.local_ref;
            let contact_keys = old_symbols
                .get(&local_ref)
                .filter(|old| {
                    old.part == symbol.part && old.library_revision == symbol.library_revision
                })
                .map(|old| old.contact_keys.clone())
                .unwrap_or_default();
            if symbols
                .insert(
                    local_ref.clone(),
                    TemplateSymbol {
                        part: symbol.part,
                        library_revision: symbol.library_revision,
                        contact_keys,
                    },
                )
                .is_some()
            {
                return Err(format!("duplicate template symbol {local_ref}").into());
            }
        }
        let template = board
            .schematic
            .templates
            .get_mut(&self.id)
            .ok_or_else(|| format!("unknown schematic template {}", self.id))?;
        let previous = std::mem::replace(&mut template.symbols, symbols);
        if let Err(error) = board
            .schematic
            .validate_template_symbol_count()
            .and_then(|()| board.schematic.validate_template_pins(board))
        {
            board
                .schematic
                .templates
                .get_mut(&self.id)
                .expect("known template")
                .symbols = previous;
            return Err(error);
        }
        refresh_template_references(board)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSheetTemplateContactKeys {
    id: String,
    local_ref: String,
    contacts: Vec<ContactKeyDeclaration>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ContactKeyDeclaration {
    pin: String,
    key: String,
    #[serde(default)]
    state: ContactKeyState,
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    required: Option<bool>,
    #[serde(default)]
    polarity: Option<String>,
    #[serde(default)]
    equivalence_group: Option<String>,
    #[serde(default)]
    mating_position: Option<i32>,
    #[serde(default)]
    mounting_side: Option<String>,
    #[serde(default)]
    keying: Option<String>,
}

impl SetSheetTemplateContactKeys {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let template = board
            .schematic
            .templates
            .get(&self.id)
            .ok_or_else(|| format!("unknown schematic template {}", self.id))?;
        let symbol = template
            .symbols
            .get(&self.local_ref)
            .ok_or_else(|| format!("unknown template symbol {}", self.local_ref))?;
        let mut contacts = BTreeMap::new();
        let mut keys = BTreeSet::new();
        for contact in self.contacts {
            id(&contact.key)?;
            if let Some(group) = &contact.group {
                id(group)?;
            }
            if let Some(polarity) = &contact.polarity {
                id(polarity)?;
            }
            if let Some(group) = &contact.equivalence_group {
                id(group)?;
            }
            if let Some(keying) = &contact.keying {
                id(keying)?;
            }
            if contact
                .mounting_side
                .as_deref()
                .is_some_and(|side| side != "front" && side != "back")
            {
                return Err("connector mounting_side must be front or back".into());
            }
            if contact.mating_position.is_some() != contact.mounting_side.is_some() {
                return Err("mating_position and mounting_side must be provided together".into());
            }
            let pad = super::symbols::template_pin(
                board,
                &symbol.part,
                symbol.library_revision,
                &contact.pin,
            )?;
            if !keys.insert(contact.key.clone())
                || contacts
                    .insert(
                        pad.clone(),
                        ContactKey {
                            key: contact.key,
                            state: contact.state,
                            group: contact.group,
                            required: contact
                                .required
                                .unwrap_or(contact.state != ContactKeyState::Spare),
                            polarity: contact.polarity,
                            equivalence_group: contact.equivalence_group,
                            mating_position: contact.mating_position,
                            mounting_side: contact.mounting_side,
                            keying: contact.keying,
                        },
                    )
                    .is_some()
            {
                return Err(format!(
                    "duplicate contact key or physical pad on {}/{}",
                    self.id, self.local_ref
                )
                .into());
            }
        }
        let template = board
            .schematic
            .templates
            .get_mut(&self.id)
            .expect("template validated above");
        let symbol = template
            .symbols
            .get_mut(&self.local_ref)
            .expect("symbol validated above");
        let previous = std::mem::replace(&mut symbol.contact_keys, contacts);
        if let Err(error) = board.schematic.validate_template_pins(board) {
            board
                .schematic
                .templates
                .get_mut(&self.id)
                .expect("known template")
                .symbols
                .get_mut(&self.local_ref)
                .expect("known symbol")
                .contact_keys = previous;
            return Err(error);
        }
        Ok(())
    }
}

fn refresh_template_references(board: &mut Board) -> Result<()> {
    let symbols = board.schematic.expanded_template_symbols()?;
    let mut allocated = board.schematic.template_references.clone();
    let mut taken = board
        .components
        .keys()
        .chain(board.unplaced.keys())
        .cloned()
        .chain(allocated.values().cloned())
        .collect::<std::collections::BTreeSet<_>>();
    let mut next = BTreeMap::<String, usize>::new();
    for identity in symbols {
        let key = format!("{}/{}", identity.path, identity.local_ref);
        if let std::collections::btree_map::Entry::Vacant(entry) = allocated.entry(key) {
            let letters = identity
                .local_ref
                .trim_end_matches(|ch: char| ch.is_ascii_digit());
            let prefix = if letters.is_empty() { "U" } else { letters };
            let limit = prefix.len().min(56);
            let prefix = &prefix[..limit];
            let serial = next.entry(prefix.to_owned()).or_insert(1);
            loop {
                let reference = format!("{prefix}{serial}");
                *serial += 1;
                if taken.insert(reference.clone()) {
                    entry.insert(reference);
                    break;
                }
            }
        }
    }
    board.schematic.template_references = allocated;
    Ok(())
}

impl super::Schematic {
    pub fn template_reference(&self, path: &str, local_ref: &str) -> Option<&str> {
        self.template_references
            .get(&format!("{path}/{local_ref}"))
            .map(String::as_str)
    }

    pub(crate) fn reserves_template_reference(&self, reference: &str) -> bool {
        self.template_references
            .values()
            .any(|existing| existing == reference)
    }

    pub(super) fn validate_template_references(&self, board: &Board) -> Result<()> {
        let mut references = std::collections::BTreeSet::new();
        for (key, reference) in &self.template_references {
            let (path, local_ref) = key.rsplit_once('/').ok_or("invalid template symbol key")?;
            QualifiedSheetPath::try_from(path.to_owned())?;
            id(local_ref)?;
            id(reference)?;
            if !references.insert(reference)
                || ((board.components.contains_key(reference)
                    || board.unplaced.contains_key(reference))
                    && !self.projected_reference(reference))
            {
                return Err(format!("conflicting template board reference {reference}").into());
            }
        }
        Ok(())
    }
}

impl super::Schematic {
    fn bounded_symbol_instances(&self) -> Result<Vec<(QualifiedSheetPath, &str)>> {
        let instances = self.expand_template_instances()?;
        let count = instances.iter().fold(0usize, |total, (_, id)| {
            total.saturating_add(self.templates[*id].symbols.len())
        });
        if count > MAX_EXPANDED_SYMBOLS {
            return Err(
                format!("schematic expansion exceeds {MAX_EXPANDED_SYMBOLS} symbols").into(),
            );
        }
        Ok(instances)
    }

    pub(super) fn validate_template_symbol_count(&self) -> Result<()> {
        self.bounded_symbol_instances().map(|_| ())
    }

    pub fn expanded_template_symbols(&self) -> Result<Vec<TemplateSymbolIdentity>> {
        let mut symbols = Vec::new();
        for (path, template) in self.bounded_symbol_instances()? {
            let path = String::from(path);
            symbols.extend(
                self.templates[template]
                    .symbols
                    .iter()
                    .map(|(local_ref, symbol)| TemplateSymbolIdentity {
                        path: path.clone(),
                        local_ref: local_ref.clone(),
                        part: symbol.part.clone(),
                        library_revision: symbol.library_revision,
                    }),
            );
        }
        Ok(symbols)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct TemplateNetIdentity {
    pub path: String,
    pub local_net: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSheetTemplateNets {
    id: String,
    nets: Vec<String>,
}

impl SetSheetTemplateNets {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let mut nets = BTreeSet::new();
        for name in self.nets {
            id(&name)?;
            if !nets.insert(name.clone()) {
                return Err(format!("duplicate template net {name}").into());
            }
        }
        let template = board
            .schematic
            .templates
            .get_mut(&self.id)
            .ok_or_else(|| format!("unknown schematic template {}", self.id))?;
        let prior = std::mem::replace(&mut template.local_nets, nets);
        if let Err(error) = board
            .schematic
            .validate_template_bindings()
            .and_then(|()| board.schematic.validate_template_pins(board))
            .and_then(|()| {
                board
                    .schematic
                    .expanded_template_net_classes(board)
                    .map(|_| ())
            })
        {
            board
                .schematic
                .templates
                .get_mut(&self.id)
                .expect("known template")
                .local_nets = prior;
            return Err(error);
        }
        Ok(())
    }
}

impl super::Schematic {
    pub fn expanded_template_nets(&self) -> Result<Vec<TemplateNetIdentity>> {
        let mut found = Vec::new();
        for (path, template) in self.expand_template_instances()? {
            let path = String::from(path);
            found.extend(
                self.templates[template]
                    .local_net_names()
                    .into_iter()
                    .map(|net| TemplateNetIdentity {
                        path: path.clone(),
                        local_net: net.to_owned(),
                    }),
            );
        }
        Ok(found)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSheetTemplateBindings {
    id: String,
    bindings: Vec<BindingDeclaration>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BindingDeclaration {
    child: String,
    port: String,
    parent_net: String,
}

impl SetSheetTemplateBindings {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let mut bindings = BTreeMap::<String, BTreeMap<String, String>>::new();
        for entry in self.bindings {
            if bindings
                .entry(entry.child.clone())
                .or_default()
                .insert(entry.port.clone(), entry.parent_net)
                .is_some()
            {
                return Err(format!(
                    "duplicate template port binding {}/{}",
                    entry.child, entry.port
                )
                .into());
            }
        }
        let template = board
            .schematic
            .templates
            .get_mut(&self.id)
            .ok_or_else(|| format!("unknown schematic template {}", self.id))?;
        let prior = std::mem::replace(&mut template.child_port_bindings, bindings);
        if let Err(error) = board
            .schematic
            .validate_template_bindings()
            .and_then(|()| board.schematic.validate_template_directions())
            .and_then(|()| {
                board
                    .schematic
                    .expanded_template_net_classes(board)
                    .map(|_| ())
            })
        {
            board
                .schematic
                .templates
                .get_mut(&self.id)
                .expect("known template")
                .child_port_bindings = prior;
            return Err(error);
        }
        Ok(())
    }
}

impl super::Schematic {
    pub(super) fn validate_template_bindings(&self) -> Result<()> {
        for (template_id, template) in &self.templates {
            let names = template.local_net_names();
            for (child_name, ports) in &template.child_port_bindings {
                let child = template
                    .children
                    .get(child_name)
                    .and_then(|id| self.templates.get(id))
                    .ok_or_else(|| {
                        format!("unknown template child {template_id}/{child_name} in port binding")
                    })?;
                let mut child_nets = BTreeMap::new();
                for (port, net) in ports {
                    let Some(child_port) = child.ports.get(port) else {
                        return Err(
                            format!("unknown port {template_id}/{child_name}/{port}").into()
                        );
                    };
                    if child_nets
                        .insert(&child_port.net, net)
                        .is_some_and(|existing| existing != net)
                    {
                        return Err(format!("template {template_id}/{child_name} local net {} binds to different parent nets",child_port.net).into());
                    }
                    if !names.contains(net.as_str()) {
                        return Err(format!("template {template_id}/{child_name}/{port} binds to unknown local net {net}").into());
                    }
                }
            }
        }
        Ok(())
    }

    pub(crate) fn block_parameter_report(
        &self,
        revision: u64,
        template_id: &str,
    ) -> Result<serde_json::Value> {
        let template = self
            .templates
            .get(template_id)
            .ok_or_else(|| format!("unknown schematic template {template_id:?}"))?;
        validate_parameters(&template.parameters)?;
        Ok(serde_json::json!({
            "revision":revision,"template_id":template_id,"parameters":template.parameters,
        }))
    }

    pub(crate) fn instance_template_id(&self, path: &str) -> Result<&str> {
        let qualified = QualifiedSheetPath::try_from(path.to_owned())?;
        self.expand_template_instances()?
            .into_iter()
            .find_map(|(candidate, template)| (candidate == qualified).then_some(template))
            .ok_or_else(|| format!("unknown block instance {path:?}").into())
    }

    pub(crate) fn nested_block_report(
        &self,
        revision: u64,
        selection_id: &str,
    ) -> Result<serde_json::Value> {
        let selection = self
            .nested_block_selections
            .get(selection_id)
            .ok_or_else(|| format!("unknown nested block selection {selection_id:?}"))?;
        if selection.paths.is_empty() {
            return Err("nested block selection has no instance paths".into());
        }
        let navigation = super::navigation::instance_targets(self)?;
        let selected: BTreeSet<_> = selection.paths.iter().cloned().map(String::from).collect();
        let mut symbols = BTreeMap::<String, Vec<serde_json::Value>>::new();
        for symbol in self.expanded_template_symbols()? {
            if selected.contains(&symbol.path) {
                let reference = self
                    .template_reference(&symbol.path, &symbol.local_ref)
                    .ok_or_else(|| {
                        format!(
                            "missing qualified reference for {}/{}",
                            symbol.path, symbol.local_ref
                        )
                    })?;
                symbols
                    .entry(symbol.path.clone())
                    .or_default()
                    .push(serde_json::json!({
                        "local_ref":symbol.local_ref,"reference":reference,
                        "part":symbol.part,"library_revision":symbol.library_revision,
                    "value_override":self.block_instance_value(&symbol.path, &symbol.local_ref)?,
                    }));
            }
        }
        let instances = selected.into_iter().map(|path| {
            let target = navigation.get(&path).ok_or_else(|| format!("saved block instance {path:?} no longer exists"))?;
            Ok(serde_json::json!({
                "path":path,"template_id":target.template,"symbols":symbols.remove(&path).unwrap_or_default(),
            }))
        }).collect::<Result<Vec<_>>>()?;
        Ok(
            serde_json::json!({"revision":revision,"selection_id":selection_id,"instances":instances}),
        )
    }

    fn block_isolation_template(&self, policy: &BlockIsolationPolicy) -> Result<&SheetTemplate> {
        if policy.first == policy.second {
            return Err("select two different instances for isolation review".into());
        }
        let navigation = super::navigation::instance_targets(self)?;
        let template_id = |path: &QualifiedSheetPath| {
            let path = String::from(path.clone());
            navigation
                .get(&path)
                .and_then(|target| target.template.as_deref())
                .ok_or_else(|| format!("unknown block instance {path:?}"))
        };
        let first = template_id(&policy.first)?;
        let second = template_id(&policy.second)?;
        if first != second {
            return Err("block isolation expects two instances of the same template".into());
        }
        let template = &self.templates[first];
        for port in &policy.shared_ports {
            if !template.ports.contains_key(port) {
                return Err(format!("unknown shared port {port:?} in template {first:?}").into());
            }
        }
        Ok(template)
    }

    pub(crate) fn block_isolation_report(
        &self,
        revision: u64,
        policy_id: &str,
    ) -> Result<serde_json::Value> {
        let policy = self
            .block_isolation_policies
            .get(policy_id)
            .ok_or_else(|| format!("unknown block isolation policy {policy_id:?}"))?;
        let template = self.block_isolation_template(policy)?;
        let first = String::from(policy.first.clone());
        let second = String::from(policy.second.clone());
        let resolved = self.resolved_template_nets()?;
        let shared_nets: BTreeSet<_> = policy
            .shared_ports
            .iter()
            .map(|port| template.ports[port].net.as_str())
            .collect();
        let mut groups = BTreeMap::<&str, (Vec<&str>, Vec<&str>)>::new();
        for net in template.local_net_names() {
            let left = resolved
                .get(&format!("{first}/{net}"))
                .ok_or("first block net is absent")?;
            let right = resolved
                .get(&format!("{second}/{net}"))
                .ok_or("second block net is absent")?;
            groups.entry(left).or_default().0.push(net);
            groups.entry(right).or_default().1.push(net);
        }
        let mut findings = Vec::new();
        let mut isolated_nets = Vec::new();
        let mut only_declared_ports_shared = true;
        for (resolved_net, (left, right)) in groups {
            if left.is_empty() || right.is_empty() {
                isolated_nets.extend(left.into_iter().map(|net| format!("{first}/{net}")));
                isolated_nets.extend(right.into_iter().map(|net| format!("{second}/{net}")));
                continue;
            }
            let declared = left
                .iter()
                .chain(&right)
                .all(|net| shared_nets.contains(net));
            only_declared_ports_shared &= declared;
            findings.push(serde_json::json!({
                "resolved_net":resolved_net,
                "first_nets":left,
                "second_nets":right,
                "outcome":if declared { "declared_ports_shared" } else { "unexpected_shared_net" },
                "explanation":if declared {
                    "The instances share this electrical net through declared ports."
                } else {
                    "This electrical net shares an undeclared local connection between the instances."
                },
            }));
        }
        isolated_nets.sort_unstable();
        Ok(serde_json::json!({
            "revision":revision,"policy_id":policy_id,"policy":policy,
            "only_declared_ports_shared":only_declared_ports_shared,
            "isolated_nets":isolated_nets,"findings":findings,
        }))
    }

    pub(crate) fn block_isolation_review(&self, revision: u64) -> Result<serde_json::Value> {
        let policies = self
            .block_isolation_policies
            .keys()
            .map(|id| self.block_isolation_report(revision, id))
            .collect::<Result<Vec<_>>>()?;
        Ok(serde_json::json!({"revision":revision,"policies":policies}))
    }

    fn block_template_graph(&self, root: &str) -> Result<BTreeMap<String, SheetTemplate>> {
        let mut graph = BTreeMap::new();
        let mut pending = vec![root.to_owned()];
        while let Some(id) = pending.pop() {
            if graph.contains_key(&id) {
                continue;
            }
            let template = self
                .templates
                .get(&id)
                .ok_or_else(|| format!("unknown schematic template {id:?}"))?;
            if graph.len() == MAX_EXPANDED_INSTANCES {
                return Err("block copy exceeds the template graph limit".into());
            }
            pending.extend(template.children.values().cloned());
            graph.insert(id, template.clone());
        }
        Ok(graph)
    }

    pub(crate) fn block_version_report(
        &self,
        revision: u64,
        pin_id: &str,
    ) -> Result<serde_json::Value> {
        let pin = self
            .block_version_pins
            .get(pin_id)
            .ok_or_else(|| format!("unknown block version pin {pin_id:?}"))?;
        if self.template_instances.get(&pin.instance) != Some(&pin.captured_template) {
            return Err("pinned block instance no longer matches the captured template".into());
        }
        let captured = self.block_template_graph(&pin.captured_template)?;
        Ok(serde_json::json!({
            "revision":revision,"pin_id":pin_id,"pin":pin,"captured_templates":captured,
        }))
    }

    pub(crate) fn block_port_migration_report(
        &self,
        revision: u64,
        migration_id: &str,
    ) -> Result<serde_json::Value> {
        let migration = self
            .block_port_migrations
            .get(migration_id)
            .ok_or_else(|| format!("unknown block port migration {migration_id:?}"))?;
        let parent = self
            .templates
            .get(&migration.parent_template)
            .ok_or("unknown migration parent template")?;
        let current = parent.children.get(&migration.child);
        let outcome = if current == Some(&migration.source_template) {
            "source_selected"
        } else if current == Some(&migration.target_template) {
            "target_selected"
        } else {
            "child_changed"
        };
        Ok(serde_json::json!({
            "revision":revision,"migration_id":migration_id,"migration":migration,
            "current_template":current,"outcome":outcome,
            "current_bindings":parent.child_port_bindings.get(&migration.child).cloned().unwrap_or_default(),
            "unconnected_ports":current.and_then(|name|self.templates.get(name)).into_iter().flat_map(|template|template.ports.keys()).filter(|name|{
                parent.child_port_bindings.get(&migration.child).is_none_or(|bindings|!bindings.contains_key(*name))
            }).collect::<Vec<_>>(),
        }))
    }

    pub(crate) fn block_parameter_migration_report(
        &self,
        revision: u64,
        migration_id: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .block_parameter_migrations
            .get(migration_id)
            .ok_or_else(|| format!("unknown block parameter migration {migration_id:?}"))?;
        let source = self
            .templates
            .get(&record.source_template)
            .ok_or("unknown migration source template")?;
        let target = self
            .templates
            .get(&record.target_template)
            .ok_or("unknown migration target template")?;
        let mut target_counts = BTreeMap::new();
        for old in record.overrides.keys() {
            *target_counts
                .entry(record.renames.get(old).unwrap_or(old))
                .or_insert(0) += 1;
        }
        let mut proposed = BTreeMap::new();
        let mut findings = Vec::new();
        for (old_name, &value) in &record.overrides {
            let new_name = record.renames.get(old_name).unwrap_or(old_name);
            let reason = match (
                source.parameters.get(old_name),
                target.parameters.get(new_name),
            ) {
                (None, _) => Some("unknown_source_parameter"),
                (_, None) => Some("obsolete_override"),
                (Some(old), Some(new)) if old.unit != new.unit => Some("unit_changed"),
                (_, Some(new)) if value < 0 && new.unit != BlockParameterUnit::Millivolt => {
                    Some("invalid_override")
                }
                _ if target_counts[new_name] > 1 => Some("overrides_conflict"),
                _ => None,
            };
            if reason.is_none() {
                proposed.insert(new_name, value);
            }
            findings.push(serde_json::json!({
                "source_parameter":old_name,"target_parameter":new_name,"value":value,
                "outcome":if reason.is_some() { "requires_review" } else { "carried_forward" },
                "reason":reason,
            }));
        }
        Ok(serde_json::json!({
            "revision":revision,"migration_id":migration_id,"migration":record,
            "ready":proposed.len() == record.overrides.len(),
            "proposed_overrides":proposed,"findings":findings,
        }))
    }

    pub(crate) fn block_instance_value(
        &self,
        instance: &str,
        local_ref: &str,
    ) -> Result<Option<&str>> {
        let path = QualifiedSheetPath::try_from(instance.to_owned())?;
        let mut matches = self
            .block_instance_exceptions
            .values()
            .filter(|entry| entry.instance == path && entry.local_ref == local_ref);
        let value = matches.next().map(|entry| entry.value.as_str());
        if matches.next().is_some() {
            return Err(format!("multiple local values for {instance}/{local_ref}").into());
        }
        Ok(value)
    }

    pub(crate) fn block_instance_exception_report(
        &self,
        revision: u64,
        exception_id: &str,
    ) -> Result<serde_json::Value> {
        let exception = self
            .block_instance_exceptions
            .get(exception_id)
            .ok_or_else(|| format!("unknown block instance exception {exception_id:?}"))?;
        let path = String::from(exception.instance.clone());
        let reference = self.template_reference(&path, &exception.local_ref);
        let instances = super::navigation::instance_targets(self)?;
        let template = instances
            .get(&path)
            .and_then(|target| target.template.as_deref());
        let value = if reference.is_some() {
            self.block_instance_value(&path, &exception.local_ref)?
        } else {
            None
        };
        Ok(serde_json::json!({
            "revision":revision,"exception_id":exception_id,"exception":exception,
            "instance":path,"template_id":template,"reference":reference,"effective_value":value,
            "outcome":if value.is_some() { "preserved" } else { "symbol_requires_review" },
        }))
    }

    pub(crate) fn nested_upgrade_report(
        &self,
        revision: u64,
        plan_id: &str,
    ) -> Result<serde_json::Value> {
        let plan = self
            .nested_upgrade_plans
            .get(plan_id)
            .ok_or_else(|| format!("unknown nested upgrade plan {plan_id:?}"))?;
        if plan.targets.is_empty() {
            return Err("nested upgrade plan has no targets".into());
        }
        let instances: BTreeMap<_, _> = self.expand_template_instances()?.into_iter().collect();
        let mut order: Vec<_> = plan.targets.iter().collect();
        order.sort_by(|(a, _), (b, _)| b.0.len().cmp(&a.0.len()).then_with(|| a.cmp(b)));
        let steps = order.into_iter().enumerate().map(|(position, (path, target))| {
            let current = instances.get(path)
                .ok_or_else(|| format!("planned instance {:?} no longer exists", String::from(path.clone())))?;
            if !self.templates.contains_key(target) {
                return Err(format!("planned target template {target:?} no longer exists").into());
            }
            let precedes: Vec<_> = plan.targets.keys()
                .filter(|child| child.0.len() > path.0.len() && child.0.starts_with(&path.0))
                .map(|child| String::from(child.clone())).collect();
            let explanation = if precedes.is_empty() {
                "This instance has no selected descendants."
            } else {
                "Upgrade the selected descendants before replacing their parent definition."
            };
            Ok(serde_json::json!({
                "position":position + 1,"path":path,"source_template":current,"target_template":target,
                "prerequisites":precedes,"explanation":explanation,
            }))
        }).collect::<Result<Vec<_>>>()?;
        Ok(serde_json::json!({"revision":revision,"plan_id":plan_id,"plan":plan,"steps":steps}))
    }

    pub(crate) fn nested_upgrade_review(&self, revision: u64) -> Result<serde_json::Value> {
        let plans = self
            .nested_upgrade_plans
            .keys()
            .map(|id| self.nested_upgrade_report(revision, id))
            .collect::<Result<Vec<_>>>()?;
        Ok(serde_json::json!({"revision":revision,"plans":plans}))
    }

    pub(crate) fn has_block_upgrade_batches(&self) -> bool {
        !self.block_upgrade_batches.is_empty()
    }

    pub(crate) fn has_nested_upgrade_plans(&self) -> bool {
        !self.nested_upgrade_plans.is_empty()
    }

    pub(crate) fn has_block_instance_exceptions(&self) -> bool {
        !self.block_instance_exceptions.is_empty()
    }

    pub(crate) fn has_block_parameter_migrations(&self) -> bool {
        !self.block_parameter_migrations.is_empty()
    }

    pub(crate) fn has_block_port_migrations(&self) -> bool {
        !self.block_port_migrations.is_empty()
    }

    pub(crate) fn has_block_version_pins(&self) -> bool {
        !self.block_version_pins.is_empty()
    }

    pub(crate) fn has_block_isolation_policies(&self) -> bool {
        !self.block_isolation_policies.is_empty()
    }

    pub(crate) fn has_nested_block_selections(&self) -> bool {
        !self.nested_block_selections.is_empty()
    }

    pub(crate) fn has_template_parameters(&self) -> bool {
        self.templates
            .values()
            .any(|template| !template.parameters.is_empty())
    }

    pub(crate) fn has_template_supply_ports(&self) -> bool {
        self.templates
            .values()
            .any(|template| !template.supply_ports.is_empty())
    }

    pub(crate) fn block_port_report(&self, revision: u64, path: &str) -> Result<serde_json::Value> {
        let navigation = super::navigation::instance_targets(self)?;
        let target = navigation
            .get(path)
            .ok_or_else(|| format!("unknown block instance {path:?}"))?;
        let template_id = target
            .template
            .as_deref()
            .ok_or("select a block instance rather than the project root")?;
        let template = &self.templates[template_id];
        let parent_bindings = target.parent.as_deref().and_then(|parent| {
            let parent_template = navigation[parent].template.as_deref()?;
            let (_, child) = path.rsplit_once('/')?;
            self.templates[parent_template]
                .child_port_bindings
                .get(child)
        });
        let resolved = self.resolved_template_nets()?;
        let ports: Vec<_> = template
            .ports
            .iter()
            .map(|(name, port)| {
                let parent_net = parent_bindings.and_then(|bindings| {
                    bindings.iter().find_map(|(port_name, net)| {
                        (template.ports[port_name].net == port.net).then_some(net)
                    })
                });
                let supply = template.supply_ports.contains(name);
                let status = if parent_net.is_some() {
                    "bound"
                } else if supply {
                    "unbound_supply"
                } else {
                    "unbound"
                };
                serde_json::json!({
                    "port":name,
                    "port_id":format!("{path}/{name}"),
                    "local_net":port.net,
                    "direction":port.direction,
                    "supply":supply,
                    "resolved_net":resolved.get(&format!("{path}/{}",port.net)),
                    "parent_net":parent_net,
                    "status":status,
                })
            })
            .collect();
        Ok(
            serde_json::json!({"revision":revision,"instance":path,"template_id":template_id,"ports":ports,
                "origin_um":self.block_instance_origins.get(path)}),
        )
    }

    pub fn resolved_template_nets(&self) -> Result<BTreeMap<String, String>> {
        Ok(self.resolved_template_nets_for(&self.expand_template_instances()?))
    }

    pub(super) fn resolved_template_nets_for(
        &self,
        instances: &[(QualifiedSheetPath, &str)],
    ) -> BTreeMap<String, String> {
        let mut nets = Vec::new();
        for (path, id) in instances {
            let path = String::from(path.clone());
            nets.extend(
                self.templates[*id]
                    .local_net_names()
                    .into_iter()
                    .map(|net| format!("{path}/{net}")),
            );
        }
        let mut groups = nets
            .iter()
            .map(|key| (key.clone(), key.clone()))
            .collect::<BTreeMap<_, _>>();
        for (path, id) in instances {
            let parent = String::from(path.clone());
            let template = &self.templates[*id];
            self.union_electrical_aliases(id, &parent, &mut groups);
            for (name, ports) in &template.child_port_bindings {
                let child = &self.templates[&template.children[name]];
                for (port, parent_local) in ports {
                    let child_net = &child.ports[port].net;
                    super::union_net_names(
                        &mut groups,
                        &format!("{parent}/{parent_local}"),
                        &format!("{parent}/{name}/{child_net}"),
                    );
                }
            }
        }
        nets.into_iter()
            .map(|key| {
                let root = super::net_root(&mut groups, &key);
                (key, root)
            })
            .collect()
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct IncompatibleTemplateDrivers {
    net: String,
    first: String,
    second: String,
}

impl std::fmt::Display for IncompatibleTemplateDrivers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "multiple output ports drive template net {} from {} and {}",
            self.net, self.first, self.second
        )
    }
}

impl std::error::Error for IncompatibleTemplateDrivers {}

impl super::Schematic {
    pub(super) fn validate_template_directions(&self) -> Result<()> {
        for (path, id) in self.expand_template_instances()? {
            let path = String::from(path);
            let template = &self.templates[id];
            let mut drivers = BTreeMap::<&str, (&str, &str, &str)>::new();
            for (child, bindings) in &template.child_port_bindings {
                let declared = &self.templates[&template.children[child]];
                for (port, parent_net) in bindings {
                    let endpoint = &declared.ports[port];
                    if endpoint.direction != super::PortDirection::Output {
                        continue;
                    }
                    let current = (child.as_str(), endpoint.net.as_str(), port.as_str());
                    if let Some((previous, net, first)) = drivers.insert(parent_net, current)
                        && (previous != child || net != endpoint.net)
                    {
                        return Err(IncompatibleTemplateDrivers {
                            net: format!("{path}/{parent_net}"),
                            first: format!("{path}/{previous}/{first}"),
                            second: format!("{path}/{child}/{port}"),
                        }
                        .into());
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSheetTemplatePins {
    id: String,
    connections: Vec<PinConnection>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PinConnection {
    pin: String,
    net: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExpandedTemplatePin {
    pub path: String,
    pub reference: String,
    pub pin: String,
    pub pad: String,
    pub net: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contact_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contact_state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conductor_group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub polarity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub equivalence_group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mating_position: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mounting_side: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keying: Option<String>,
}

impl SetSheetTemplatePins {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let mut connections = BTreeMap::new();
        for binding in self.connections {
            if connections
                .insert(binding.pin.clone(), binding.net)
                .is_some()
            {
                return Err(format!("duplicate template pin {}", binding.pin).into());
            }
        }
        let template = board
            .schematic
            .templates
            .get_mut(&self.id)
            .ok_or_else(|| format!("unknown schematic template {}", self.id))?;
        let previous = std::mem::replace(&mut template.pin_nets, connections);
        if let Err(error) = board.schematic.validate_template_pins(board) {
            board
                .schematic
                .templates
                .get_mut(&self.id)
                .expect("known template")
                .pin_nets = previous;
            return Err(error);
        }
        Ok(())
    }
}

impl SheetTemplate {
    pub(super) fn contract_pin_footprint<'a>(
        &'a self,
        board: &Board,
        pin: &str,
    ) -> Result<(&'a str, u32, bool)> {
        let (reference, number) = pin
            .split_once('.')
            .ok_or("template pin requires REFERENCE.PIN")?;
        let symbol = self
            .symbols
            .get(reference)
            .ok_or_else(|| format!("unknown template symbol {reference}"))?;
        let (_, _, pad) =
            super::symbols::template_pin_choices(board, &symbol.part, symbol.library_revision)?
                .into_iter()
                .find(|(logical, _, _)| logical == number)
                .ok_or_else(|| format!("unknown template pin {pin}"))?;
        Ok((&symbol.part, symbol.library_revision, pad.is_some()))
    }

    pub(super) fn pin_pad(&self, board: &Board, pin: &str) -> Result<(String, String)> {
        let (local_ref, number) = pin
            .split_once('.')
            .ok_or("template pin requires REFERENCE.PIN")?;
        let symbol = self
            .symbols
            .get(local_ref)
            .ok_or_else(|| format!("unknown template symbol {local_ref}"))?;
        let pad =
            super::symbols::template_pin(board, &symbol.part, symbol.library_revision, number)?;
        Ok((local_ref.to_owned(), pad))
    }
}

impl super::Schematic {
    pub(super) fn validate_template_pins(&self, board: &Board) -> Result<()> {
        for (id, template) in &self.templates {
            let local = template.local_net_names();
            let mut used = BTreeSet::new();
            for (pin, net) in &template.pin_nets {
                if !local.contains(net.as_str()) {
                    return Err(
                        format!("template {id} pin {pin} uses unknown local net {net}").into(),
                    );
                }
                let (local_ref, pad) = template.pin_pad(board, pin)?;
                if template
                    .symbols
                    .get(&local_ref)
                    .and_then(|symbol| symbol.contact_keys.get(&pad))
                    .is_some_and(|contact| contact.state == ContactKeyState::Reserved)
                {
                    return Err(format!(
                        "reserved connector contact {id}/{pin} cannot be connected"
                    )
                    .into());
                }
                let target = (local_ref, pad);
                if !used.insert(target) {
                    return Err(
                        format!("template {id} pin {pin} duplicates an assigned pad").into(),
                    );
                }
            }
        }
        Ok(())
    }

    pub fn expanded_template_pins(&self, board: &Board) -> Result<Vec<ExpandedTemplatePin>> {
        let instances = self.expand_template_instances()?;
        let nets = self.resolved_template_nets_for(&instances);
        self.expanded_template_pins_for(board, &instances, &nets)
    }

    pub(super) fn expanded_template_pins_for(
        &self,
        board: &Board,
        instances: &[(QualifiedSheetPath, &str)],
        nets: &BTreeMap<String, String>,
    ) -> Result<Vec<ExpandedTemplatePin>> {
        let mut found = Vec::new();
        for (path, template) in instances {
            let path = String::from(path.clone());
            let definition = &self.templates[*template];
            for (pin, net) in &definition.pin_nets {
                let (local, pad) = definition.pin_pad(board, pin)?;
                let reference = self.template_reference(&path, &local).ok_or_else(|| {
                    format!("sheet instance {path} has no board reference for {local}")
                })?;
                let net = nets
                    .get(&format!("{path}/{net}"))
                    .ok_or("unresolved template net")?;
                let contact = definition
                    .symbols
                    .get(&local)
                    .and_then(|symbol| symbol.contact_keys.get(&pad))
                    .cloned();
                let conductor_group = contact.as_ref().and_then(|contact| contact.group.clone());
                let polarity = contact
                    .as_ref()
                    .and_then(|contact| contact.polarity.clone());
                let equivalence_group = contact
                    .as_ref()
                    .and_then(|contact| contact.equivalence_group.clone());
                found.push(ExpandedTemplatePin {
                    path: path.clone(),
                    reference: reference.to_owned(),
                    pin: pin.clone(),
                    pad,
                    net: net.clone(),
                    contact_key: contact.as_ref().map(|contact| contact.key.clone()),
                    contact_state: contact.as_ref().map(|contact| {
                        match contact.state {
                            ContactKeyState::Active => "active",
                            ContactKeyState::Spare => "spare",
                            ContactKeyState::Reserved => "reserved",
                        }
                        .to_owned()
                    }),
                    conductor_group,
                    polarity,
                    equivalence_group,
                    mating_position: contact.as_ref().and_then(|contact| contact.mating_position),
                    mounting_side: contact
                        .as_ref()
                        .and_then(|contact| contact.mounting_side.clone()),
                    keying: contact.and_then(|contact| contact.keying),
                });
            }
        }
        Ok(found)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSheetTemplateNetClasses {
    id: String,
    rules: Vec<TemplateRuleDeclaration>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TemplateRuleDeclaration {
    net: String,
    class: String,
}

impl SetSheetTemplateNetClasses {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let mut rules = BTreeMap::new();
        for rule in self.rules {
            if rules.insert(rule.net.clone(), rule.class).is_some() {
                return Err(format!("duplicate template rule on {}", rule.net).into());
            }
        }
        let template = board
            .schematic
            .templates
            .get_mut(&self.id)
            .ok_or_else(|| format!("unknown schematic template {}", self.id))?;
        let previous = std::mem::replace(&mut template.net_classes, rules);
        if let Err(error) = board.schematic.expanded_template_net_classes(board) {
            board
                .schematic
                .templates
                .get_mut(&self.id)
                .expect("known template")
                .net_classes = previous;
            return Err(error);
        }
        Ok(())
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct ConflictingTemplateRules {
    first: String,
    first_class: String,
    second: String,
    second_class: String,
}

impl std::fmt::Display for ConflictingTemplateRules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "conflicting net classes {} on {} and {} on {}",
            self.first_class, self.first, self.second_class, self.second
        )
    }
}

impl std::error::Error for ConflictingTemplateRules {}

impl super::Schematic {
    pub fn expanded_template_net_classes(&self, board: &Board) -> Result<BTreeMap<String, String>> {
        use crate::rules::{DEFAULT, DEFAULT_CLASS};
        let mut used = BTreeMap::new();
        let get = |class: &str| {
            if class == DEFAULT {
                Some(DEFAULT_CLASS)
            } else {
                board.net_classes.get(class).copied()
            }
        };
        for (id, template) in &self.templates {
            let locals = template.local_net_names();
            for (local, class) in &template.net_classes {
                if !locals.contains(local.as_str()) || get(class).is_none() {
                    return Err(
                        format!("invalid template net class {class} on {id}/{local}").into(),
                    );
                }
            }
        }
        let resolved = self.resolved_template_nets()?;
        for (path, template) in self.expand_template_instances()? {
            let path = String::from(path);
            for (net, class) in &self.templates[template].net_classes {
                let source = format!("{path}/{net}");
                let root = &resolved[&source];
                let rule = get(class).expect("validated template net class");
                let item = (source.clone(), class.clone(), rule);
                let (before, previous_class, previous) = used.entry(root.clone()).or_insert(item);
                if *previous != rule {
                    return Err(ConflictingTemplateRules {
                        first: before.clone(),
                        first_class: previous_class.clone(),
                        second: source,
                        second_class: class.clone(),
                    }
                    .into());
                }
            }
        }
        Ok(used
            .into_iter()
            .map(|(net, (_, class, _))| (net, class))
            .collect())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TemplateProjection {
    references: BTreeSet<String>,
    nets: BTreeMap<String, ProjectedTemplateNet>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ProjectedTemplateNet {
    name: String,
    pads: BTreeSet<String>,
}

impl super::Schematic {
    pub(super) fn projected_net_name(&self, schematic_net: &str) -> Option<&str> {
        self.template_projection
            .as_ref()?
            .nets
            .get(schematic_net)
            .map(|net| net.name.as_str())
    }

    pub(super) fn projected_reference(&self, reference: &str) -> bool {
        self.template_projection
            .as_ref()
            .is_some_and(|state| state.references.contains(reference))
    }
}

pub(crate) fn project_templates(board: &mut Board) -> Result<()> {
    use crate::model::PartRef;

    if !board.schematic.has_template_instances() {
        return Err("projecting templates requires a sheet instance".into());
    }
    let identities = board.schematic.expanded_template_symbols()?;
    let pins = board.schematic.expanded_template_pins(board)?;
    let classes = board.schematic.expanded_template_net_classes(board)?;
    let mut candidate = board.clone();
    let mut state = board
        .schematic
        .template_projection
        .clone()
        .unwrap_or_default();
    for symbol in identities {
        let reference = board
            .schematic
            .template_reference(&symbol.path, &symbol.local_ref)
            .ok_or_else(|| {
                format!(
                    "missing board reference for {}/{}",
                    symbol.path, symbol.local_ref
                )
            })?;
        if let Some(component) = candidate.components.get(reference) {
            if !state.references.contains(reference)
                || component.part != symbol.part
                || component.library_revision != symbol.library_revision
            {
                return Err(
                    format!("materialized component {reference} has an incompatible part").into(),
                );
            }
        } else {
            candidate.unplaced.insert(
                reference.to_owned(),
                PartRef {
                    part: symbol.part,
                    library_revision: symbol.library_revision,
                },
            );
        }
        state.references.insert(reference.to_owned());
    }
    for previous in state.nets.values() {
        if let Some(endpoints) = candidate.nets.get_mut(&previous.name) {
            endpoints.retain(|pad| !previous.pads.contains(pad));
        }
    }
    let mut desired = BTreeMap::<_, BTreeSet<_>>::new();
    for pin in pins {
        desired
            .entry(pin.net)
            .or_default()
            .insert(format!("{}.{}", pin.reference, pin.pad));
    }
    for (net, previous) in &mut state.nets {
        if !desired.contains_key(net) && !previous.pads.is_empty() {
            candidate.mark_route_stale(&previous.name);
            previous.pads.clear();
        }
    }
    let mut next = 1;
    let mut names = candidate
        .nets
        .keys()
        .cloned()
        .chain(state.nets.values().map(|net| net.name.clone()))
        .collect::<BTreeSet<_>>();
    for (net, pads) in desired {
        let projected = state.nets.entry(net.clone()).or_insert_with(|| {
            let name = loop {
                let name = format!("sheet-net-{next}");
                next += 1;
                if names.insert(name.clone()) {
                    break name;
                }
            };
            ProjectedTemplateNet {
                name,
                pads: BTreeSet::new(),
            }
        });
        for pad in &pads {
            candidate.require_endpoint(pad, crate::parts::get)?;
            if candidate
                .nets
                .iter()
                .any(|(name, endpoints)| *name != projected.name && endpoints.contains(pad))
            {
                return Err(
                    format!("template pad {pad} already belongs to another board net").into(),
                );
            }
        }
        if projected.pads != pads {
            candidate.mark_route_stale(&projected.name);
        }
        let saved = candidate.nets.entry(projected.name.clone()).or_default();
        saved.retain(|pad| !projected.pads.contains(pad));
        saved.extend(pads.iter().cloned());
        projected.pads = pads;
        if let Some(class) = classes.get(&net) {
            if class == crate::rules::DEFAULT {
                candidate.net_clearance_overrides.remove(&projected.name);
                candidate.net_assignments.remove(&projected.name);
            } else {
                candidate
                    .net_assignments
                    .insert(projected.name.clone(), class.clone());
            }
        }
    }
    candidate.schematic.template_projection = Some(state);
    *board = candidate;
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct TemplatePartImpact {
    identity: TemplateSymbolIdentity,
    pins: Vec<ExpandedTemplatePin>,
}

fn template_part_state(board: &Board) -> Result<BTreeMap<String, TemplatePartImpact>> {
    let mut mapped = BTreeMap::<String, Vec<ExpandedTemplatePin>>::new();
    for pin in board.schematic.expanded_template_pins(board)? {
        mapped.entry(pin.reference.clone()).or_default().push(pin);
    }
    let mut parts = BTreeMap::new();
    for identity in board.schematic.expanded_template_symbols()? {
        if let Some(reference) = board
            .schematic
            .template_reference(&identity.path, &identity.local_ref)
        {
            parts.insert(
                reference.to_owned(),
                TemplatePartImpact {
                    pins: mapped.remove(reference).unwrap_or_default(),
                    identity,
                },
            );
        }
    }
    Ok(parts)
}

pub(crate) fn preview_template_changes(
    before: &Board,
    after: &Board,
) -> Result<Option<serde_json::Value>> {
    use serde_json::json;
    if !before.schematic.has_template_instances() && !after.schematic.has_template_instances() {
        return Ok(None);
    }
    let earlier = template_part_state(before)?;
    let later = template_part_state(after)?;
    let refs = earlier.keys().chain(later.keys()).collect::<BTreeSet<_>>();
    let mut parts = Vec::new();
    let mut interface_changes = Vec::new();
    let mut changed_groups = BTreeSet::new();
    for reference in refs {
        let old = earlier.get(reference);
        let new = later.get(reference);
        if old == new {
            continue;
        }
        let impact = new.or(old).expect("reference came from either snapshot");
        let change = match (old, new) {
            (None, _) => "added",
            (_, None) => "removed",
            _ => "modified",
        };
        parts.push(json!({
            "reference":reference,"instance":impact.identity.path,"local_ref":impact.identity.local_ref,
            "change":change,
        }));
        for part in old.into_iter().chain(new) {
            changed_groups.extend(part.pins.iter().map(|pin| pin.net.as_str()));
        }
        if let (Some(old), Some(new)) = (old, new) {
            let previous = old
                .pins
                .iter()
                .filter_map(|pin| pin.contact_key.as_ref().map(|key| (key, pin)))
                .collect::<BTreeMap<_, _>>();
            let current = new
                .pins
                .iter()
                .filter_map(|pin| pin.contact_key.as_ref().map(|key| (key, pin)))
                .collect::<BTreeMap<_, _>>();
            for key in previous
                .keys()
                .chain(current.keys())
                .collect::<BTreeSet<_>>()
            {
                let from = previous.get(*key).copied();
                let to = current.get(*key).copied();
                let facts = |pin: Option<&ExpandedTemplatePin>| {
                    pin.map(|pin| {
                        json!({"keying":pin.keying,"mounting_side":pin.mounting_side,
                        "mating_position":pin.mating_position,"polarity":pin.polarity,
                        "equivalence_group":pin.equivalence_group})
                    })
                };
                if facts(from) != facts(to) {
                    interface_changes.push(json!({"reference":reference,"contact":key,
                        "before":facts(from),"after":facts(to)}));
                }
            }
        }
    }
    let first_rules = before.schematic.expanded_template_net_classes(before)?;
    let final_rules = after.schematic.expanded_template_net_classes(after)?;
    changed_groups.extend(
        first_rules
            .keys()
            .chain(final_rules.keys())
            .filter(|net| first_rules.get(*net) != final_rules.get(*net))
            .map(String::as_str),
    );
    let projected = before
        .schematic
        .template_projection
        .as_ref()
        .into_iter()
        .chain(after.schematic.template_projection.as_ref());
    let mut stale = BTreeSet::new();
    for state in projected {
        for root in &changed_groups {
            if let Some(net) = state.nets.get(*root)
                && (before.tracks.values().any(|track| track.net == net.name)
                    || before.vias.values().any(|via| via.net == net.name))
            {
                stale.insert(net.name.as_str());
            }
        }
    }
    if parts.is_empty() && stale.is_empty() {
        return Ok(None);
    }
    Ok(Some(
        json!({"affected_parts":parts,"interface_changes":interface_changes,
        "stale_routes":stale}),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetachSheetTemplate {
    path: QualifiedSheetPath,
}

impl DetachSheetTemplate {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        if !board.schematic.template_instances.contains_key(&self.path) {
            let path = String::from(self.path);
            return Err(format!("no standalone template declaration at {path}").into());
        }
        let mut candidate = board.clone();
        project_templates(&mut candidate)?;
        let detached = candidate
            .schematic
            .expand_template_instances()?
            .into_iter()
            .filter(|(path, _)| path.0.starts_with(&self.path.0))
            .map(|(path, id)| (path, candidate.schematic.templates[id].name.clone()))
            .collect::<Vec<_>>();
        let instance_paths = detached
            .iter()
            .map(|(path, _)| String::from(path.clone()))
            .collect::<BTreeSet<_>>();
        let owned = candidate
            .schematic
            .expanded_template_symbols()?
            .into_iter()
            .filter(|symbol| instance_paths.contains(&symbol.path))
            .map(|symbol| {
                let key = format!("{}/{}", symbol.path, symbol.local_ref);
                let reference = candidate
                    .schematic
                    .template_references
                    .get(&key)
                    .expect("projected symbol reference")
                    .clone();
                (symbol.path, key, reference)
            })
            .collect::<Vec<_>>();
        candidate.schematic.template_instances.remove(&self.path);

        let mut names = BTreeMap::<QualifiedSheetPath, String>::new();
        for (path, title) in detached {
            let leaf = path.0.last().expect("nonempty path");
            let available = |id: &str| {
                id != "root"
                    && !candidate.schematic.sheets.contains_key(id)
                    && !candidate
                        .schematic
                        .sheets
                        .values()
                        .any(|name| name.eq_ignore_ascii_case(id))
                    && !candidate
                        .schematic
                        .template_instances
                        .keys()
                        .any(|other| other.0[0] == id)
            };
            let id = if available(leaf) {
                leaf.clone()
            } else {
                (1..)
                    .map(|index| format!("detached-{index}"))
                    .find(|id| available(id))
                    .expect("finite sheet names")
            };
            let title = if title.eq_ignore_ascii_case("root")
                || candidate
                    .schematic
                    .sheets
                    .values()
                    .any(|name| name.eq_ignore_ascii_case(&title))
            {
                id.clone()
            } else {
                title
            };
            super::add_sheet(&mut candidate, id.clone(), title)?;
            if path.0.len() > self.path.0.len() {
                let parent = QualifiedSheetPath(path.0[..path.0.len() - 1].to_vec());
                super::set_sheet_parent(&mut candidate, &id, &names[&parent])?;
            }
            names.insert(path, id);
        }
        let mut released = BTreeSet::new();
        for (path, key, reference) in owned {
            let path = QualifiedSheetPath::try_from(path)?;
            super::assign_symbol_sheet(&mut candidate, &reference, &names[&path])?;
            candidate.schematic.template_references.remove(&key);
            released.insert(reference);
        }
        let state = candidate
            .schematic
            .template_projection
            .as_mut()
            .expect("projected state");
        state
            .references
            .retain(|reference| !released.contains(reference));
        for net in state.nets.values_mut() {
            net.pads.retain(|endpoint| {
                endpoint
                    .split_once('.')
                    .is_none_or(|(reference, _)| !released.contains(reference))
            });
        }
        state.nets.retain(|_, net| !net.pads.is_empty());
        *board = candidate;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeleteSheetTemplateInstance {
    path: QualifiedSheetPath,
}

impl DeleteSheetTemplateInstance {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        if !board.schematic.template_instances.contains_key(&self.path) {
            let path = String::from(self.path);
            return Err(format!("unknown template instance {path}").into());
        }
        let prefix = format!("{}/", String::from(self.path.clone()));
        let references = board
            .schematic
            .template_references
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
            .map(|(_, reference)| reference.clone())
            .collect::<BTreeSet<_>>();
        if let Some(reference) = references.intersection(&board.locked_components).next() {
            return Err(
                format!("unlock component {reference} before deleting its sheet instance").into(),
            );
        }
        let belongs = |endpoint: &str| {
            endpoint
                .split_once('.')
                .is_some_and(|(reference, _)| references.contains(reference))
        };
        let affected = board
            .nets
            .iter()
            .filter(|(_, pads)| pads.iter().any(|pad| belongs(pad)))
            .map(|(net, _)| net.clone())
            .collect::<BTreeSet<_>>();
        for object in &board.locked_copper {
            let net = object.split_once('/').and_then(|(kind, id)| match kind {
                "track" => board.tracks.get(id).map(|track| track.net.as_str()),
                "via" => board.vias.get(id).map(|via| via.net.as_str()),
                _ => None,
            });
            if let Some(net) = net
                && affected
                    .iter()
                    .any(|affected| board.same_electrical_net(net, affected))
            {
                return Err(format!(
                    "locked copper {object} on {net} prevents deletion of {prefix}"
                )
                .into());
            }
        }
        let generated = |id: &str, kind: &str| {
            id.split_once('.').is_some_and(|(reference, suffix)| {
                references.contains(reference)
                    && suffix
                        .strip_prefix(kind)
                        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            })
        };
        board
            .components
            .retain(|reference, _| !references.contains(reference));
        board
            .unplaced
            .retain(|reference, _| !references.contains(reference));
        board.holes.retain(|id, _| !generated(id, "hole."));
        board.silk.retain(|id, _| !generated(id, "silk."));
        board.silk_text.retain(|id, text| {
            !generated(id, "text.")
                && text
                    .reference
                    .as_ref()
                    .is_none_or(|reference| !references.contains(reference))
        });
        for variant in board.assembly_variants.values_mut() {
            variant.retain_components(|reference| !references.contains(reference));
        }
        for net in affected {
            board
                .nets
                .get_mut(&net)
                .expect("known net")
                .retain(|pad| !belongs(pad));
            board.mark_route_stale(&net);
        }
        let schematic = &mut board.schematic;
        schematic.template_instances.remove(&self.path);
        schematic
            .template_references
            .retain(|key, _| !key.starts_with(&prefix));
        schematic
            .layout
            .retain(|reference, _| !references.contains(reference));
        schematic
            .custom
            .retain(|reference, _| !references.contains(reference));
        schematic
            .symbol_sheets
            .retain(|reference, _| !references.contains(reference));
        schematic.labels.retain(|pin, _| !belongs(pin));
        schematic.no_connects.retain(|pin| !belongs(pin));
        if let Some(state) = &mut schematic.template_projection {
            state
                .references
                .retain(|reference| !references.contains(reference));
            for net in state.nets.values_mut() {
                net.pads.retain(|pad| !belongs(pad));
            }
        }
        Ok(())
    }
}

pub(crate) fn template_report(
    board: &Board,
    revision: u64,
    selected: Option<&str>,
) -> Result<serde_json::Value> {
    let navigation = super::navigation::instance_targets(&board.schematic)?;
    let selected = selected
        .map(|path| {
            navigation
                .get(path)
                .map(|entry| (path, entry))
                .ok_or_else(|| format!("unknown sheet instance {path}"))
        })
        .transpose()?;
    use serde_json::json;
    let instances = board
        .schematic
        .expand_template_instances()?
        .into_iter()
        .map(|(path, template)| (String::from(path), template))
        .collect::<BTreeMap<_, _>>();
    let interfaces = instances
        .iter()
        .flat_map(|(path, template)| {
            board.schematic.templates[*template]
                .ports
                .iter()
                .filter_map(move |(name, port)| {
                    port.role
                        .map(|role| json!({"instance":path,"port":name,"role":role}))
                })
        })
        .collect::<Vec<_>>();
    let mut contacts = Vec::new();
    let mut connector_table = Vec::new();
    let mut unbound_interface_contacts = Vec::new();
    for (path, template_id) in &instances {
        let template = &board.schematic.templates[*template_id];
        let is_interface = template.ports.values().any(|port| port.role.is_some());
        for (local_ref, symbol) in &template.symbols {
            for (pad, contact) in &symbol.contact_keys {
                let connected = template.pin_nets.keys().any(|pin| {
                    template
                        .pin_pad(board, pin)
                        .is_ok_and(|(local, assigned_pad)| {
                            local == *local_ref && assigned_pad == *pad
                        })
                });
                let assembly_position = contact.mating_position.map(|position| {
                    position
                        * if contact.mounting_side.as_deref() == Some("back") {
                            -1
                        } else {
                            1
                        }
                });
                let row = json!({"instance":path,"local_ref":local_ref,"pad":pad,
                    "key":contact.key,"state":contact.state,"group":contact.group,
                    "required":contact.required,"polarity":contact.polarity,
                    "equivalence_group":contact.equivalence_group,"connected":connected,
                    "mating_position":contact.mating_position,"assembly_position":assembly_position,
                    "mounting_side":contact.mounting_side,"marking":contact.key,
                    "keying":contact.keying});
                contacts.push(row.clone());
                connector_table.push(row);
                if is_interface && contact.required && !connected {
                    unbound_interface_contacts.push(json!({
                        "diagnostic":"unbound_connector_contact","instance":path,
                        "local_ref":local_ref,"contact":contact.key,"pad":pad,
                        "label_issue":false
                    }));
                }
            }
        }
    }
    connector_table.sort_by(|left, right| {
        left["instance"]
            .as_str()
            .cmp(&right["instance"].as_str())
            .then_with(|| left["local_ref"].as_str().cmp(&right["local_ref"].as_str()))
            .then_with(|| {
                left["assembly_position"]
                    .as_i64()
                    .cmp(&right["assembly_position"].as_i64())
            })
            .then_with(|| left["key"].as_str().cmp(&right["key"].as_str()))
    });
    let expanded_pins = board.schematic.expanded_template_pins(board)?;
    let mut wiring_schedules = Vec::new();
    let mut wiring_list = Vec::new();
    let harness_variants = board
        .schematic
        .harnesses
        .iter()
        .flat_map(|(id, harness)| {
            harness.variants.iter().map(move |(variant, assignments)| {
            json!({"harness":id,"variant":variant,"assignments":assignments})
        })
        })
        .collect::<Vec<_>>();
    for (id, harness) in &board.schematic.harnesses {
        let mut conductors = Vec::new();
        for contact in &harness.contacts {
            let locate = |path: &str| {
                expanded_pins.iter().find(|pin| {
                    (pin.path == path || pin.path.starts_with(&format!("{path}/")))
                        && pin.contact_key.as_deref() == Some(contact)
                })
            };
            let source = locate(&harness.source_instance)
                .ok_or_else(|| format!("harness {id} contact {contact} has no source endpoint"))?;
            let endpoint = |pin: &ExpandedTemplatePin, instance: &str| {
                let termination = harness.terminations.get(&format!("{instance}\0{contact}"));
                json!({"instance":pin.path,"reference":pin.reference,"pin":pin.pin,
                    "pad":pin.pad,"net":pin.net,"endpoint":format!("{}.{}",pin.reference,pin.pad),
                    "termination":termination})
            };
            let branches = harness
                .destination_instances
                .iter()
                .map(|path| {
                    let destination = locate(path);
                    json!({"instance":path,"connected":destination.is_some(),
                        "destination":destination.map(|pin| endpoint(pin, path))})
                })
                .collect::<Vec<_>>();
            for (index, branch) in branches.iter().enumerate() {
                let destination = branch
                    .get("destination")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                wiring_list.push(json!({
                    "conductor_id":format!("{id}:{contact}:{}", index + 1),
                    "harness":id,"contact":contact,
                    "signal":source.net,
                    "source":endpoint(source,&harness.source_instance),
                    "destination":destination
                }));
            }
            let destination = branches
                .first()
                .and_then(|branch| branch.get("destination"))
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            conductors.push(
                json!({"contact":contact,"source":endpoint(source,&harness.source_instance),
                "destination":destination,"branches":branches}),
            );
        }
        wiring_schedules.push(json!({"id":id,"conductors":conductors}));
    }
    Ok(json!({
        "revision":revision,
        "navigation":navigation,
        "selected_instance":selected.map(|(path,entry)|serde_json::json!({"path":path,"target":entry})),
        "definitions":board.schematic.templates,
        "instances":instances,
        "symbols":board.schematic.expanded_template_symbols()?,
        "interfaces":interfaces,
        "contacts":contacts,
        "connector_table":connector_table,
        "unbound_interface_contacts":unbound_interface_contacts,
        "harnesses":board.schematic.harnesses,
        "harness_variants":harness_variants,
        "wiring_schedules":wiring_schedules,
        "wiring_list":wiring_list,
        "references":board.schematic.template_references,
        "net_groups":board.schematic.resolved_template_nets()?,
        "pins":board.schematic.expanded_template_pins(board)?,
        "net_classes":board.schematic.expanded_template_net_classes(board)?,
        "projection":board.schematic.template_projection,
    }))
}

pub(crate) fn harness_variant_evidence(
    board: &Board,
    revision: u64,
    variant: &str,
) -> Result<serde_json::Value> {
    id(variant)?;
    let mut harnesses = Vec::new();
    for (harness_id, harness) in &board.schematic.harnesses {
        if let Some(assignments) = harness.variants.get(variant) {
            harnesses.push(serde_json::json!({
                "harness":harness_id,"assignments":assignments,
                "contacts":harness.contacts,"source_instance":harness.source_instance,
                "destination_instances":harness.destination_instances
            }));
        }
    }
    Ok(serde_json::json!({"revision":revision,"variant":variant,"harnesses":harnesses}))
}

pub(crate) fn select_harness_report(
    mut report: serde_json::Value,
    harness: &str,
    variant: Option<&str>,
) -> Result<serde_json::Value> {
    id(harness)?;
    let schedule = report["wiring_schedules"]
        .as_array()
        .and_then(|items| items.iter().find(|item| item["id"] == harness))
        .cloned()
        .ok_or_else(|| format!("unknown harness {harness}"))?;
    let definition = report["harnesses"][harness].clone();
    let endpoints = std::iter::once(
        definition["source_instance"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    )
    .chain(
        definition["destination_instances"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .map(str::to_owned),
    )
    .collect::<BTreeSet<_>>();
    let roles = report["interfaces"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| {
            entry["instance"]
                .as_str()
                .is_some_and(|path| endpoints.contains(path))
        })
        .cloned()
        .collect::<Vec<_>>();
    let wiring = report["wiring_list"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["harness"] == harness)
        .cloned()
        .collect::<Vec<_>>();
    let variant_evidence = variant
        .map(|name| {
            report["harness_variants"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|entry| entry["harness"] == harness && entry["variant"] == name)
                .cloned()
                .ok_or_else(|| format!("harness {harness} has no wiring variant {name}"))
        })
        .transpose()?;
    report["selected_harness"] = serde_json::json!({
        "id":harness,"roles":roles,"schedule":schedule,"wiring":wiring,
        "variant":variant_evidence
    });
    Ok(report)
}

pub(crate) fn preview_mating_connector_map(
    board: &Board,
    source_path: &str,
    destination_path: &str,
    required_contacts: &[String],
) -> Result<serde_json::Value> {
    use serde_json::json;
    let instances = board
        .schematic
        .expand_template_instances()?
        .into_iter()
        .map(|(path, template)| (String::from(path), template))
        .collect::<BTreeMap<_, _>>();
    let role_at = |path: &str| -> Result<Option<InterfaceRole>> {
        let id = instances
            .get(path)
            .ok_or_else(|| format!("unknown connector interface instance {path}"))?;
        let template = board
            .schematic
            .templates
            .get(*id)
            .ok_or_else(|| format!("unknown connector interface template {id}"))?;
        Ok(template.ports.values().find_map(|port| port.role))
    };
    if role_at(source_path)? != Some(InterfaceRole::Source)
        || role_at(destination_path)? != Some(InterfaceRole::Destination)
    {
        return Err("mating preview requires a source and a destination interface instance".into());
    }
    let pins = board.schematic.expanded_template_pins(board)?;
    let contacts_at = |path: &str| -> Result<BTreeMap<String, ExpandedTemplatePin>> {
        let mut contacts = BTreeMap::new();
        for pin in pins
            .iter()
            .filter(|pin| pin.path == path || pin.path.starts_with(&format!("{path}/")))
        {
            if let Some(key) = &pin.contact_key
                && contacts.insert(key.clone(), pin.clone()).is_some()
            {
                return Err(
                    format!("connector instance {path} repeats logical contact {key}").into(),
                );
            }
        }
        Ok(contacts)
    };
    let source = contacts_at(source_path)?;
    let destination = contacts_at(destination_path)?;
    let keys = source
        .keys()
        .chain(destination.keys())
        .cloned()
        .collect::<BTreeSet<_>>();
    let mut matched = Vec::new();
    let mut mismatched_numbering = Vec::new();
    let mut polarity_mismatches = Vec::new();
    for key in &keys {
        if let (Some(from), Some(to)) = (source.get(key), destination.get(key)) {
            let from_pin = from.pin.rsplit('.').next().unwrap_or(&from.pin);
            let to_pin = to.pin.rsplit('.').next().unwrap_or(&to.pin);
            let entry = json!({"contact":key,"source_pin":from.pin,"destination_pin":to.pin,
                "source_pad":from.pad,"destination_pad":to.pad,
                "source_group":from.conductor_group,"destination_group":to.conductor_group,
                "source_polarity":from.polarity,"destination_polarity":to.polarity});
            matched.push(entry.clone());
            if from_pin != to_pin {
                mismatched_numbering.push(entry);
            }
            if matches!(
                (from.polarity.as_deref(), to.polarity.as_deref()),
                (Some("positive"), Some("negative")) | (Some("negative"), Some("positive"))
            ) {
                polarity_mismatches.push(json!({"contact":key,"source":from.polarity,
                    "destination":to.polarity,"source_pin":from.pin,"destination_pin":to.pin}));
            }
        }
    }
    let ordered_contacts = |contacts: &BTreeMap<String, ExpandedTemplatePin>| {
        let mut ordered = contacts
            .iter()
            .filter_map(|(key, pin)| {
                pin.mating_position.map(|position| {
                    let facing = if pin.mounting_side.as_deref() == Some("back") {
                        -1
                    } else {
                        1
                    };
                    (position * facing, key.clone())
                })
            })
            .collect::<Vec<_>>();
        ordered.sort();
        ordered.into_iter().map(|(_, key)| key).collect::<Vec<_>>()
    };
    let source_order = ordered_contacts(&source);
    let destination_order = ordered_contacts(&destination);
    let orientation_mismatches = if source_order.is_empty()
        || destination_order.is_empty()
        || source_order == destination_order
    {
        Vec::new()
    } else {
        vec![
            json!({"source_order":source_order,"destination_order":destination_order,
            "source_mounting_side":source.values().find_map(|pin| pin.mounting_side.as_deref()),
            "destination_mounting_side":destination.values().find_map(|pin| pin.mounting_side.as_deref())}),
        ]
    };
    let keying_ids = |contacts: &BTreeMap<String, ExpandedTemplatePin>| {
        contacts
            .values()
            .filter_map(|pin| pin.keying.clone())
            .collect::<BTreeSet<_>>()
    };
    let source_keying = keying_ids(&source);
    let destination_keying = keying_ids(&destination);
    let keying_mismatches = if source_keying.is_empty()
        || destination_keying.is_empty()
        || source_keying == destination_keying
    {
        Vec::new()
    } else {
        vec![json!({"source_keying":source_keying,"destination_keying":destination_keying})]
    };
    let equivalent = |from: &ExpandedTemplatePin, to: &ExpandedTemplatePin| {
        from.equivalence_group.is_some()
            && from.equivalence_group == to.equivalence_group
            && from.polarity.is_some()
            && from.polarity == to.polarity
    };
    let mut equivalent_contacts = Vec::new();
    let mut paired_equivalents = BTreeSet::new();
    for (from_key, from) in &source {
        if destination.contains_key(from_key) {
            continue;
        }
        for (to_key, to) in &destination {
            if source.contains_key(to_key) || !equivalent(from, to) {
                continue;
            }
            if paired_equivalents.insert((from_key.clone(), to_key.clone())) {
                equivalent_contacts.push(json!({"source_contact":from_key,"destination_contact":to_key,
                    "source_pin":from.pin,"destination_pin":to.pin,"equivalence_group":from.equivalence_group,
                    "polarity":from.polarity}));
            }
        }
    }
    let unmatched_required = required_contacts
        .iter()
        .filter(|key| {
            let from = source.get(*key);
            let to = destination.get(*key);
            let source_present = from.is_some()
                || to.is_some_and(|to| source.values().any(|from| equivalent(from, to)));
            let destination_present = to.is_some()
                || from.is_some_and(|from| destination.values().any(|to| equivalent(from, to)));
            !source_present || !destination_present
        })
        .map(|key| {
            let from = source.get(key);
            let to = destination.get(key);
            let source_present = from.is_some()
                || to.is_some_and(|to| source.values().any(|from| equivalent(from, to)));
            let destination_present = to.is_some()
                || from.is_some_and(|from| destination.values().any(|to| equivalent(from, to)));
            json!({"contact":key,"missing_from_source":!source_present,
            "missing_from_destination":!destination_present})
        })
        .collect::<Vec<_>>();
    Ok(
        json!({"source_instance":source_path,"destination_instance":destination_path,
        "matched_contacts":matched,"mismatched_numbering":mismatched_numbering,
        "polarity_mismatches":polarity_mismatches,"orientation_mismatches":orientation_mismatches,
        "keying_mismatches":keying_mismatches,"equivalent_contacts":equivalent_contacts,
        "unmatched_required":unmatched_required,
        "accepted":mismatched_numbering.is_empty() && polarity_mismatches.is_empty()
            && orientation_mismatches.is_empty() && keying_mismatches.is_empty()
            && unmatched_required.is_empty()}),
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HarnessDefinition {
    pub(super) source_instance: String,
    pub(super) destination_instances: BTreeSet<String>,
    pub(super) contacts: BTreeSet<String>,
    pub(super) terminations: BTreeMap<String, HarnessTermination>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) variants: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum HarnessTermination {
    Grounded,
    Open,
    Bonded,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefineHarness {
    id: String,
    source_instance: String,
    destination_instance: String,
    #[serde(default)]
    branch_instances: Vec<String>,
    contacts: Vec<String>,
}

impl DefineHarness {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        if self.contacts.is_empty() {
            return Err("harness requires at least one logical contact".into());
        }
        let mut contacts = BTreeSet::new();
        for key in self.contacts {
            id(&key)?;
            if !contacts.insert(key.clone()) {
                return Err(format!("duplicate harness contact {key}").into());
            }
        }
        let required = contacts.iter().cloned().collect::<Vec<_>>();
        let preview = preview_mating_connector_map(
            board,
            &self.source_instance,
            &self.destination_instance,
            &required,
        )?;
        if preview["accepted"] != true {
            return Err(format!(
                "harness {} has an incompatible connector map: {preview}",
                self.id
            )
            .into());
        }
        let mut destinations = BTreeSet::from([self.destination_instance]);
        for branch in self.branch_instances {
            preview_mating_connector_map(board, &self.source_instance, &branch, &[])?;
            destinations.insert(branch);
        }
        board.schematic.harnesses.insert(
            self.id,
            HarnessDefinition {
                source_instance: self.source_instance,
                destination_instances: destinations,
                contacts,
                terminations: BTreeMap::new(),
                variants: BTreeMap::new(),
            },
        );
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetHarnessVariant {
    id: String,
    variant: String,
    assignments: Vec<HarnessVariantAssignment>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct HarnessVariantAssignment {
    contact: String,
    conductor: String,
}

impl SetHarnessVariant {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.variant)?;
        let harness = board
            .schematic
            .harnesses
            .get_mut(&self.id)
            .ok_or_else(|| format!("unknown harness {}", self.id))?;
        let mut assignments = BTreeMap::new();
        for assignment in self.assignments {
            if !harness.contacts.contains(&assignment.contact) {
                return Err(format!(
                    "contact {} is not part of harness {}",
                    assignment.contact, self.id
                )
                .into());
            }
            id(&assignment.conductor)?;
            if assignments
                .insert(assignment.contact.clone(), assignment.conductor)
                .is_some()
            {
                return Err(
                    format!("duplicate harness variant contact {}", assignment.contact).into(),
                );
            }
        }
        if assignments.len() != harness.contacts.len() {
            return Err(
                format!("harness variant {} must assign every contact", self.variant).into(),
            );
        }
        harness.variants.insert(self.variant, assignments);
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetHarnessTermination {
    id: String,
    instance: String,
    contact: String,
    termination: HarnessTermination,
}

impl SetHarnessTermination {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let harness = board
            .schematic
            .harnesses
            .get_mut(&self.id)
            .ok_or_else(|| format!("unknown harness {}", self.id))?;
        if self.instance != harness.source_instance
            && !harness.destination_instances.contains(&self.instance)
        {
            return Err(format!(
                "instance {} is not an endpoint of harness {}",
                self.instance, self.id
            )
            .into());
        }
        if !harness.contacts.contains(&self.contact) {
            return Err(format!(
                "contact {} is not part of harness {}",
                self.contact, self.id
            )
            .into());
        }
        harness.terminations.insert(
            format!("{}\0{}", self.instance, self.contact),
            self.termination,
        );
        Ok(())
    }
}

pub(crate) fn interface_contact_changes(
    before: &Board,
    after: &Board,
) -> Result<serde_json::Value> {
    use serde_json::json;
    type Identity = (String, String, String);
    let contacts = |board: &Board| -> Result<BTreeMap<Identity, serde_json::Value>> {
        let report = template_report(board, 0, None)?;
        Ok(report["contacts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|contact| {
                let key = (
                    contact["instance"].as_str().unwrap_or_default().to_owned(),
                    contact["local_ref"].as_str().unwrap_or_default().to_owned(),
                    contact["key"].as_str().unwrap_or_default().to_owned(),
                );
                (key, contact.clone())
            })
            .collect::<BTreeMap<_, _>>())
    };
    let old = contacts(before)?;
    let new = contacts(after)?;
    let identities = old
        .keys()
        .chain(new.keys())
        .cloned()
        .collect::<BTreeSet<_>>();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut modified = Vec::new();
    let mut affected = BTreeSet::new();
    for identity in identities {
        match (old.get(&identity), new.get(&identity)) {
            (None, Some(contact)) => {
                if contact["required"] == true {
                    affected.insert(identity.0.clone());
                    added.push(contact.clone());
                }
            }
            (Some(contact), None) => {
                if contact["required"] == true {
                    affected.insert(identity.0.clone());
                    removed.push(contact.clone());
                }
            }
            (Some(previous), Some(current)) if previous != current => {
                affected.insert(identity.0.clone());
                modified.push(json!({"before":previous,"after":current}));
            }
            _ => {}
        }
    }
    Ok(
        json!({"added_required_contacts":added,"removed_required_contacts":removed,
        "modified_contacts":modified,"affected_interfaces":affected}),
    )
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenameSheetTemplate {
    id: String,
    name: String,
}

impl RenameSheetTemplate {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        check_sheet(&self.id, &self.name)?;
        board
            .schematic
            .templates
            .get_mut(&self.id)
            .ok_or_else(|| format!("unknown schematic template {}", self.id))?
            .name = self.name;
        Ok(())
    }
}

pub(crate) fn instance_connectivity_diff(
    before: &Board,
    after: &Board,
) -> Result<serde_json::Value> {
    use serde_json::json;
    let index_before = super::navigation::instance_targets(&before.schematic)?;
    let index_after = super::navigation::instance_targets(&after.schematic)?;
    let renamed = index_before
        .iter()
        .filter_map(|(path, old)| {
            let new = index_after.get(path)?;
            (old.title != new.title)
                .then(|| json!({"path":path,"before":old.title,"after":new.title}))
        })
        .collect::<Vec<_>>();
    let port_bindings =
        |schematic: &super::Schematic| -> Result<BTreeMap<(String, String), String>> {
            let mut result = BTreeMap::new();
            for (path, template) in schematic.expand_template_instances()? {
                let path = String::from(path);
                for (child, ports) in &schematic.templates[template].child_port_bindings {
                    for (port, net) in ports {
                        result.insert(
                            (format!("{path}/{child}"), port.clone()),
                            format!("{path}/{net}"),
                        );
                    }
                }
            }
            Ok(result)
        };
    let old = port_bindings(&before.schematic)?;
    let new = port_bindings(&after.schematic)?;
    let ports = old.keys().chain(new.keys()).collect::<BTreeSet<_>>();
    let ports = ports
        .into_iter()
        .filter_map(|key| {
            let before = old.get(key);
            let after = new.get(key);
            (before != after)
                .then(|| json!({"instance":key.0,"port":key.1,"before":before,"after":after}))
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "renamed_instances":renamed,"port_reassignments":ports,
        "added_instances":index_after.keys().filter(|key|!index_before.contains_key(*key)).collect::<Vec<_>>(),
        "removed_instances":index_before.keys().filter(|key|!index_after.contains_key(*key)).collect::<Vec<_>>(),
    }))
}

pub(crate) fn template_definition_changes(
    before: &Board,
    after: &Board,
) -> Result<Vec<serde_json::Value>> {
    use serde_json::{Value, json};
    let before_instances = before.schematic.expand_template_instances()?;
    let after_instances = after.schematic.expand_template_instances()?;
    let definitions = before
        .schematic
        .templates
        .keys()
        .chain(after.schematic.templates.keys())
        .collect::<BTreeSet<_>>();
    let mut changes = Vec::new();
    for id in definitions {
        let old = before.schematic.templates.get(id);
        let new = after.schematic.templates.get(id);
        if old == new {
            continue;
        }
        let previous = serde_json::to_value(old)?;
        let next = serde_json::to_value(new)?;
        let fields = previous
            .as_object()
            .into_iter()
            .chain(next.as_object())
            .flat_map(|object| object.keys())
            .filter(|&field| previous.get(field) != next.get(field))
            .collect::<BTreeSet<_>>();
        let instances = before_instances
            .iter()
            .chain(&after_instances)
            .filter(|(_, template)| *template == id)
            .map(|(path, _)| String::from(path.clone()))
            .collect::<BTreeSet<_>>();
        let name = new
            .or(old)
            .map(|definition| Value::String(definition.name.clone()));
        changes.push(json!({"id":id,"name":name,"fields":fields,"instances":instances}));
    }
    Ok(changes)
}

impl super::Schematic {
    pub(crate) fn revise_template_parts(
        &mut self,
        chosen: &BTreeSet<&str>,
        from: &crate::library::Key,
        target_revision: u32,
    ) -> Result<()> {
        let part = from.qualified();
        let mut matches = BTreeMap::<(String, String), (Vec<String>, Vec<String>)>::new();
        for (path, template) in self.bounded_symbol_instances()? {
            let path = String::from(path);
            for (local, symbol) in &self.templates[template].symbols {
                if symbol.part != part || symbol.library_revision != from.revision {
                    continue;
                }
                let reference = self
                    .template_reference(&path, local)
                    .ok_or_else(|| format!("missing schematic reference for {path}/{local}"))?;
                let (selected, omitted) = matches
                    .entry((template.to_owned(), local.clone()))
                    .or_default();
                if chosen.contains(reference) {
                    selected.push(reference.to_owned());
                } else {
                    omitted.push(reference.to_owned());
                }
            }
        }
        for ((template, local), (selected, omitted)) in matches {
            if selected.is_empty() {
                continue;
            }
            if !omitted.is_empty() {
                return Err(format!(
                    "upgrade all instances of {template}/{local}; also select {}",
                    omitted.join(", ")
                )
                .into());
            }
            self.templates
                .get_mut(&template)
                .unwrap()
                .symbols
                .get_mut(&local)
                .unwrap()
                .library_revision = target_revision;
        }
        Ok(())
    }
}

impl super::Schematic {
    pub(crate) fn template_part_revisions(&self) -> impl Iterator<Item = (&str, u32)> {
        self.templates.values().flat_map(|template| {
            template
                .symbols
                .values()
                .map(|symbol| (symbol.part.as_str(), symbol.library_revision))
        })
    }
}

#[cfg(test)]
mod block_version_tests {
    use super::*;
    use crate::project::with_project;
    use serde_json::json;

    #[test]
    fn upstream_template_update_leaves_the_pinned_nested_copy_unchanged() {
        let mut project = crate::project::Project::default();
        project.apply(0, |board| {
            for input in [
                json!({"op":"define_sheet_template","id":"leaf","name":"Leaf"}),
                json!({"op":"define_sheet_template","id":"wrapper","name":"Wrapper"}),
                json!({"op":"set_sheet_template_children","id":"wrapper","children":[{"name":"stage","template":"leaf"}]}),
                json!({"op":"set_sheet_template_symbols","id":"leaf","symbols":[{"local_ref":"R1","part":"R-0805","library_revision":1}]}),
                json!({"op":"instantiate_sheet_template","path":"root/live","template":"wrapper"}),
                json!({"op":"pin_block_version","id":"wrapper-v7","template":"wrapper","library_revision":7,"instance":"root/pinned"}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        let original = project.block_version_report(1, "wrapper-v7").unwrap();
        project.apply(1, |board| {
            let update = serde_json::from_value(json!({
                "op":"set_sheet_template_symbols","id":"leaf",
                "symbols":[{"local_ref":"R1","part":"R-0805","library_revision":1},{"local_ref":"R2","part":"R-0805","library_revision":1}],
            }))?;
            crate::model::edit(board, update, crate::parts::get)
        }).unwrap();

        let after = project.block_version_report(2, "wrapper-v7").unwrap();
        assert_eq!(after["pin"], original["pin"]);
        assert_eq!(after["captured_templates"], original["captured_templates"]);
        let symbols = project
            .board(2)
            .unwrap()
            .schematic
            .expanded_template_symbols()
            .unwrap();
        assert!(
            symbols
                .iter()
                .any(|symbol| symbol.path == "root/live/stage" && symbol.local_ref == "R2")
        );
        assert!(
            !symbols
                .iter()
                .any(|symbol| symbol.path == "root/pinned/stage" && symbol.local_ref == "R2")
        );
    }

    #[test]
    fn block_version_pin_survives_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-block-version-{}.etch",
            std::process::id()
        ));
        let pin = BlockVersionPin {
            source_template: "cell".into(),
            library_revision: 7,
            instance: QualifiedSheetPath::try_from("root/pinned".to_owned()).unwrap(),
            captured_template: "captured-cell".into(),
        };
        with_project(&path, true, |project| project.apply(0, |board| {
            for input in [
                json!({"op":"define_sheet_template","id":"cell","name":"Cell"}),
                json!({"op":"define_sheet_template","id":"captured-cell","name":"Captured cell"}),
                json!({"op":"instantiate_sheet_template","path":"root/pinned","template":"captured-cell"}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            board.schematic.block_version_pins.insert("cell-v7".into(), pin.clone());
            Ok(())
        })).unwrap();

        with_project(&path, false, |project| {
            assert_eq!(project.format_report()["format"], 75);
            assert!(project.board(0)?.schematic.block_version_pins.is_empty());
            assert_eq!(
                project.board(1)?.schematic.block_version_pins["cell-v7"],
                pin
            );
            Ok(())
        })
        .unwrap();
        std::fs::remove_file(path.with_extension("etch.lock")).unwrap();
        std::fs::remove_file(path).unwrap();
    }
}
