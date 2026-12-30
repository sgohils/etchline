mod bus;
pub use bus::{
    DefineBusBitAlias, DefineBusConcatenation, DefineBusRange, DefineBusSliceConnection,
    SetSparseBusMembers,
};
mod erc;
mod intent;
pub use intent::ApplyElectricalContractMigration;
pub use intent::SetElectricalContractAliases;
pub use intent::SetElectricalContractBoardException;
pub use intent::SetElectricalContractMembership;
pub use intent::SetElectricalContractOptionalPorts;
pub use intent::SetElectricalContractPairs;
pub use intent::SetElectricalContractSourceCardinality;
pub use intent::{
    DefineElectricalContract, SetElectricalContractInstancePorts, SetElectricalContractPorts,
    SetElectricalContractPowerBoundaries,
};
mod navigation;
pub(crate) use navigation::{cross_probe_pins, net_members};
mod svg;
mod symbols;
mod templates;

pub use templates::{
    ApplyBlockPortMigration, ApplyBlockUpgradeBatch, DefineHarness, DefineSheetTemplate,
    DeleteSheetTemplateInstance, DetachSheetTemplate, ExpandedTemplatePin,
    InstantiateSheetTemplate, PinBlockVersion, RenameSheetTemplate, SetBlockInstanceException,
    SetBlockIsolation, SetBlockParameterMigration, SetBlockPortMigration, SetBlockUpgradeBatch,
    SetHarnessTermination, SetHarnessVariant, SetNestedBlockSelection, SetNestedUpgradePlan,
    SetSheetTemplateBindings, SetSheetTemplateChildren, SetSheetTemplateContactKeys,
    SetSheetTemplateNetClasses, SetSheetTemplateNets, SetSheetTemplateParameters,
    SetSheetTemplatePins, SetSheetTemplateSymbols, TemplateNetIdentity, TemplateSymbolIdentity,
};
pub(crate) use templates::{
    ConflictingTemplateRules, IncompatibleTemplateDrivers, TemplateCycle,
    block_upgrade_batch_report, harness_variant_evidence, preview_mating_connector_map,
    preview_template_changes, project_templates, select_harness_report,
    template_definition_changes, template_report,
};

use crate::model::{Board, Point, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Schematic {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    bus_ranges: BTreeMap<String, bus::BusRange>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    sparse_bus_members: BTreeMap<String, bus::SparseBusMembers>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    bus_concatenations: BTreeMap<String, bus::BusConcatenation>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    bus_slice_connections: BTreeMap<String, bus::BusSliceConnection>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    bus_bit_aliases: BTreeMap<String, bus::BusBitAlias>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    layout: BTreeMap<String, Pose>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    custom: BTreeMap<String, Definition>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    labels: BTreeMap<String, Point>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pin_label_texts: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    no_connects: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    sheets: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    sheet_parents: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    symbol_sheets: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    ports: BTreeMap<String, BTreeMap<String, Port>>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    bindings: BTreeSet<PortBinding>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    power_flags: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    erc_waivers: BTreeMap<String, ErcWaiver>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    level_shifters: BTreeMap<String, LevelShifter>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    electrical_contracts: BTreeMap<String, intent::Contract>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    templates: BTreeMap<String, templates::SheetTemplate>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    template_instances: BTreeMap<templates::QualifiedSheetPath, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    block_instance_origins: BTreeMap<String, Point>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    nested_block_selections: BTreeMap<String, templates::NestedBlockSelection>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    block_isolation_policies: BTreeMap<String, templates::BlockIsolationPolicy>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    block_version_pins: BTreeMap<String, templates::BlockVersionPin>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    block_port_migrations: BTreeMap<String, templates::BlockPortMigration>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    block_parameter_migrations: BTreeMap<String, templates::BlockParameterMigration>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    block_instance_exceptions: BTreeMap<String, templates::BlockInstanceException>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    nested_upgrade_plans: BTreeMap<String, templates::NestedUpgradePlan>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    block_upgrade_batches: BTreeMap<String, templates::BlockUpgradeBatch>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    template_references: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    template_projection: Option<templates::TemplateProjection>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    harnesses: BTreeMap<String, templates::HarnessDefinition>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct PairTerminalManifest {
    pub pair_id: String,
    pub positive_net: String,
    pub negative_net: String,
    pub start_positive: String,
    pub start_negative: String,
    pub goal_positive: String,
    pub goal_negative: String,
}

impl Schematic {
    pub fn pair_terminal_manifest(board: &Board) -> Result<Vec<PairTerminalManifest>> {
        board
            .differential_pairs
            .iter()
            .map(|(pair_id, pair)| {
                let terminals = pair
                    .terminals
                    .as_ref()
                    .ok_or_else(|| format!("pair {pair_id} has no explicit terminal mapping"))?;
                Ok(PairTerminalManifest {
                    pair_id: pair_id.clone(),
                    positive_net: pair.nets[0].clone(),
                    negative_net: pair.nets[1].clone(),
                    start_positive: terminals.start.positive.clone(),
                    start_negative: terminals.start.negative.clone(),
                    goal_positive: terminals.goal.positive.clone(),
                    goal_negative: terminals.goal.negative.clone(),
                })
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
struct ErcWaiver {
    reason: String,
    fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scope: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PortDirection {
    Input,
    Output,
    Bidirectional,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum InterfaceRole {
    Source,
    Destination,
    Bidirectional,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Port {
    net: String,
    direction: PortDirection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    role: Option<InterfaceRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    voltage_domain: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LevelShifter {
    input_pin: String,
    output_pin: String,
    from_domain: String,
    to_domain: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PortBinding {
    child_sheet: String,
    port_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
struct Pose {
    at: Point,
    rotation: i16,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub(crate) number: String,
    pub(crate) label: String,
    pub(crate) pad: Option<String>,
    pub(crate) at: Point,
    #[serde(default)]
    pub(crate) kind: Kind,
    #[serde(default)]
    pub(crate) required: bool,
}

impl Pin {
    pub(crate) fn unit(&self) -> &str {
        self.number.split_once('/').map_or("A", |(unit, _)| unit)
    }

    pub(crate) fn pin_number(&self) -> &str {
        self.number
            .split_once('/')
            .map_or(self.number.as_str(), |(_, number)| number)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    #[default]
    Unknown,
    Passive,
    Input,
    Output,
    Bidirectional,
    OpenDrain,
    TriState,
    TriStateDisabled,
    LevelShiftInput,
    LevelShiftOutput,
    PullUp,
    PullDown,
    EnableInput,
    PowerIn,
    PowerOut,
    NoConnect,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Definition {
    pub(crate) name: String,
    pub(crate) pins: Vec<Pin>,
    #[serde(default)]
    pub(crate) artwork: Artwork,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Artwork {
    #[default]
    Box,
    Generic,
    Connector,
    Capacitor,
    Resistor,
    Led,
}

#[derive(Debug, Serialize)]
struct Symbol<'a> {
    reference: &'a str,
    part: &'a str,
    library_revision: u32,
    placed: bool,
    electrical_pads: BTreeSet<String>,
    definition: Definition,
}

impl Symbol<'_> {
    fn mapped_pad<'a>(&self, pin: &'a Pin) -> Option<&'a str> {
        let pad = pin.pad.as_deref()?;
        let mappings: Vec<_> = self
            .definition
            .pins
            .iter()
            .filter(|candidate| candidate.pad.as_deref() == Some(pad))
            .collect();
        let shared_power = mappings.len() > 1
            && matches!(pin.kind, Kind::PowerIn | Kind::PowerOut)
            && mappings.iter().all(|candidate| {
                candidate.kind == pin.kind
                    && matches!(candidate.kind, Kind::PowerIn | Kind::PowerOut)
            })
            && mappings
                .iter()
                .map(|candidate| candidate.unit())
                .collect::<BTreeSet<_>>()
                .len()
                == mappings.len();
        if self.electrical_pads.contains(pad) && (mappings.len() == 1 || shared_power) {
            Some(pad)
        } else {
            None
        }
    }
}

struct Sheet<'a> {
    id: String,
    symbols: Vec<Symbol<'a>>,
    layout: BTreeMap<String, Pose>,
    labels: BTreeMap<String, Point>,
    no_connects: BTreeSet<String>,
    data: &'a Schematic,
    nets: BTreeMap<String, Vec<&'a str>>,
    boundaries: Vec<navigation::Boundary>,
    parent_address: Option<String>,
    focus_net: Option<String>,
    focus_pin: Option<String>,
    links: Option<&'a BTreeMap<String, String>>,
}

impl<'a> Sheet<'a> {
    fn new(board: &'a Board) -> Self {
        Self::selected(board, None).expect("root sheet always exists")
    }

    fn selected(board: &'a Board, selected: Option<&str>) -> Result<Self> {
        let sheet_id = selected.unwrap_or("all");
        if let Some(sheet_id) = selected
            && sheet_id != "root"
            && !board.schematic.sheets.contains_key(sheet_id)
        {
            return Err(format!("unknown schematic sheet {sheet_id:?}").into());
        }
        let mut symbols = symbols::all(board);
        for symbol in &mut symbols {
            for pin in &mut symbol.definition.pins {
                let endpoint = format!("{}.{}", symbol.reference, pin.number);
                if let Some(label) = board.schematic.pin_label_texts.get(&endpoint) {
                    pin.label.clone_from(label);
                }
            }
        }
        if selected.is_some() {
            symbols.retain(|symbol| {
                board
                    .schematic
                    .symbol_sheets
                    .get(symbol.reference)
                    .map_or("root", String::as_str)
                    == sheet_id
            });
        }
        let references: BTreeSet<_> = symbols.iter().map(|symbol| symbol.reference).collect();
        let mut layout = board.schematic.layout.clone();
        let mut labels = board.schematic.labels.clone();
        let mut no_connects = board.schematic.no_connects.clone();
        if selected.is_some() {
            layout.retain(|reference, _| references.contains(reference.as_str()));
            let belongs = |endpoint: &str| {
                endpoint
                    .split_once('.')
                    .is_some_and(|(reference, _)| references.contains(reference))
            };
            labels.retain(|endpoint, _| belongs(endpoint));
            no_connects.retain(|endpoint| belongs(endpoint));
        }
        let mut nets = BTreeMap::<_, Vec<_>>::new();
        for (net, pads) in &board.nets {
            for pad in pads {
                nets.entry(pad.clone()).or_default().push(net.as_str());
            }
        }
        let mut sheet = Self {
            id: sheet_id.into(),
            symbols,
            layout,
            labels,
            no_connects,
            data: &board.schematic,
            boundaries: Vec::new(),
            parent_address: None,
            focus_net: None,
            focus_pin: None,
            links: None,
            nets,
        };
        svg::arrange(&mut sheet);
        Ok(sheet)
    }

    fn nets_for(&self, reference: &str, pad: &str) -> &[&str] {
        self.nets
            .get(&format!("{reference}.{pad}"))
            .map_or(&[], Vec::as_slice)
    }
}

impl Schematic {
    pub(crate) fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    pub(crate) fn has_block_instance_origins(&self) -> bool {
        !self.block_instance_origins.is_empty()
    }

    pub(crate) fn has_pin_label_texts(&self) -> bool {
        !self.pin_label_texts.is_empty()
    }

    pub(crate) fn has_bindings(&self) -> bool {
        !self.bindings.is_empty()
    }

    pub(crate) fn resolved_net_names(
        &self,
        nets: &BTreeMap<String, BTreeSet<String>>,
    ) -> BTreeMap<String, String> {
        let mut parents = nets
            .keys()
            .map(|net| (net.clone(), net.clone()))
            .collect::<BTreeMap<_, _>>();
        for binding in &self.bindings {
            let child = &binding.child_sheet;
            let parent = self.sheet_parents.get(child).map_or("root", String::as_str);
            let Some(child_ports) = self.ports.get(child) else {
                continue;
            };
            let Some(parent_ports) = self.ports.get(parent) else {
                continue;
            };
            if let (Some(parent_port), Some(child_port)) = (
                parent_ports.get(&binding.port_name),
                child_ports.get(&binding.port_name),
            ) {
                union_net_names(&mut parents, &parent_port.net, &child_port.net);
            }
        }
        nets.keys()
            .map(|net| (net.clone(), net_root(&mut parents, net)))
            .collect()
    }

    pub(crate) fn has_templates(&self) -> bool {
        !self.templates.is_empty()
    }

    pub(crate) fn has_template_projection(&self) -> bool {
        self.template_projection.is_some()
    }

    pub(crate) fn has_template_references(&self) -> bool {
        !self.template_references.is_empty()
    }

    pub(crate) fn has_template_instances(&self) -> bool {
        !self.template_instances.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        self.validate_bus_ranges()?;
        if self.has_block_instance_origins() {
            let instances = navigation::instance_targets(self)?;
            for (instance, origin) in &self.block_instance_origins {
                if instance == "root" || !instances.contains_key(instance) {
                    return Err(format!("unknown block origin owner {instance:?}").into());
                }
                check_point(*origin)?;
            }
        }
        for (endpoint, label) in &self.pin_label_texts {
            with_pin(board, endpoint, |_, _| Ok(()))?;
            check_text(label)?;
        }
        for (reference, boundary) in &self.level_shifters {
            let symbol = symbols::get(board, reference)?;
            let input = symbol
                .definition
                .pins
                .iter()
                .find(|pin| pin.number == boundary.input_pin);
            let output = symbol
                .definition
                .pins
                .iter()
                .find(|pin| pin.number == boundary.output_pin);
            if input.is_none_or(|pin| pin.kind != Kind::LevelShiftInput)
                || output.is_none_or(|pin| pin.kind != Kind::LevelShiftOutput)
                || boundary.from_domain == boundary.to_domain
            {
                return Err(format!(
                    "invalid directional level-shifter declaration on {reference}"
                )
                .into());
            }
            id(&boundary.from_domain)?;
            id(&boundary.to_domain)?;
        }
        for (id, template) in &self.templates {
            template.validate(id)?;
            template.validate_symbols(board)?;
        }
        self.validate_template_dependencies()?;
        self.validate_template_bindings()?;
        for (path, template) in &self.template_instances {
            self.validate_template_instance(path, template)?;
        }
        self.validate_electrical_contracts()?;
        self.validate_electrical_memberships(board)?;
        self.validate_template_symbol_count()?;
        self.validate_template_directions()?;
        self.validate_template_pins(board)?;
        if self.has_templates() {
            self.expanded_template_net_classes(board)?;
        }
        self.validate_template_references(board)?;
        let mut names = BTreeSet::from(["root".to_owned()]);
        for (sheet, name) in &self.sheets {
            check_sheet(sheet, name)?;
            if sheet == "root" || !names.insert(name.to_ascii_lowercase()) {
                return Err("duplicate or reserved schematic sheet in saved project".into());
            }
        }
        for (sheet, parent) in &self.sheet_parents {
            if !self.sheets.contains_key(sheet)
                || (parent != "root" && !self.sheets.contains_key(parent))
            {
                return Err(format!("unknown schematic sheet parent {parent:?}").into());
            }
            let mut ancestor = parent.as_str();
            let mut seen = BTreeSet::from([sheet.as_str()]);
            while ancestor != "root" {
                if !seen.insert(ancestor) {
                    return Err("schematic sheet hierarchy contains a cycle".into());
                }
                ancestor = self
                    .sheet_parents
                    .get(ancestor)
                    .map_or("root", String::as_str);
            }
        }
        for (reference, sheet) in &self.symbol_sheets {
            symbols::get(board, reference)?;
            if sheet == "root" || !self.sheets.contains_key(sheet) {
                return Err(format!("unknown assigned schematic sheet {sheet:?}").into());
            }
        }
        for (sheet, ports) in &self.ports {
            if sheet != "root" && !self.sheets.contains_key(sheet) {
                return Err(format!("unknown port sheet {sheet:?} in saved project").into());
            }
            for (name, port) in ports {
                id(name)?;
                board.require_net(&port.net)?;
            }
        }
        for binding in &self.bindings {
            let child = &binding.child_sheet;
            if child == "root" || !self.sheets.contains_key(child) {
                return Err(format!("unknown or reserved binding sheet {child:?}").into());
            }
            let parent = self.sheet_parents.get(child).map_or("root", String::as_str);
            if !self
                .ports
                .get(parent)
                .is_some_and(|ports| ports.contains_key(&binding.port_name))
                || !self
                    .ports
                    .get(child)
                    .is_some_and(|ports| ports.contains_key(&binding.port_name))
            {
                return Err(format!(
                    "invalid schematic port binding {child}/{}",
                    binding.port_name
                )
                .into());
            }
        }
        let resolved = self.resolved_net_names(&board.nets);
        let mut members = BTreeMap::<&str, Vec<&str>>::new();
        for (net, root) in &resolved {
            members.entry(root).or_default().push(net);
        }
        for names in members.values().filter(|names| names.len() > 1) {
            let first = names[0];
            if names.iter().skip(1).any(|net| {
                board.net_assignments.get(first) != board.net_assignments.get(*net)
                    || board.via_spans.get(first) != board.via_spans.get(*net)
                    || board.net_via_tenting.get(first) != board.net_via_tenting.get(*net)
            }) {
                return Err(format!(
                    "bound nets {:?} have conflicting net classes, via spans, or tenting rules",
                    names
                )
                .into());
            }
        }
        for pair in board.differential_pairs.values() {
            if resolved.get(&pair.nets[0]) == resolved.get(&pair.nets[1]) {
                return Err(format!(
                    "schematic binding joins both nets of differential pair {:?}",
                    pair.nets
                )
                .into());
            }
        }
        for net in &self.power_flags {
            board.require_net(net)?;
        }
        Ok(())
    }
}

fn net_root(parents: &mut BTreeMap<String, String>, net: &str) -> String {
    let parent = parents.get(net).cloned().unwrap_or_else(|| net.to_owned());
    if parent == net {
        return parent;
    }
    let root = net_root(parents, &parent);
    parents.insert(net.to_owned(), root.clone());
    root
}

fn union_net_names(parents: &mut BTreeMap<String, String>, first: &str, second: &str) {
    if !parents.contains_key(first) || !parents.contains_key(second) {
        return;
    }
    let first_root = net_root(parents, first);
    let second_root = net_root(parents, second);
    if first_root != second_root {
        let (root, child) = if first_root < second_root {
            (first_root, second_root)
        } else {
            (second_root, first_root)
        };
        parents.insert(child, root);
    }
}

pub(crate) fn add_sheet(board: &mut Board, id: String, name: String) -> Result<()> {
    check_sheet(&id, &name)?;
    if id == "root" || board.schematic.sheets.contains_key(&id) {
        return Err(format!("schematic sheet ID {id:?} is already used or reserved").into());
    }
    if board
        .schematic
        .sheets
        .values()
        .any(|existing| existing.eq_ignore_ascii_case(&name))
        || name.eq_ignore_ascii_case("root")
    {
        return Err(format!("schematic sheet name {name:?} is already used").into());
    }
    board.schematic.sheets.insert(id, name);
    Ok(())
}

pub(crate) fn rename_sheet(board: &mut Board, id: &str, name: String) -> Result<()> {
    check_sheet(id, &name)?;
    if id == "root" {
        return Err("the root schematic sheet cannot be renamed".into());
    }
    if !board.schematic.sheets.contains_key(id) {
        return Err(format!("unknown schematic sheet {id:?}").into());
    }
    if board
        .schematic
        .sheets
        .iter()
        .any(|(other_id, existing)| other_id != id && existing.eq_ignore_ascii_case(&name))
        || name.eq_ignore_ascii_case("root")
    {
        return Err(format!("schematic sheet name {name:?} is already used").into());
    }
    board.schematic.sheets.insert(id.into(), name);
    Ok(())
}

pub(crate) fn set_sheet_parent(board: &mut Board, id: &str, parent: &str) -> Result<()> {
    if id == "root" || !board.schematic.sheets.contains_key(id) {
        return Err(format!("unknown or reserved schematic sheet {id:?}").into());
    }
    if parent != "root" && !board.schematic.sheets.contains_key(parent) {
        return Err(format!("unknown schematic sheet parent {parent:?}").into());
    }
    let mut ancestor = parent;
    let mut seen = BTreeSet::from([id]);
    while ancestor != "root" {
        if !seen.insert(ancestor) {
            return Err("schematic sheet hierarchy would contain a cycle".into());
        }
        ancestor = board
            .schematic
            .sheet_parents
            .get(ancestor)
            .map_or("root", String::as_str);
    }
    let before = board.resolved_net_names();
    if parent == "root" {
        board.schematic.sheet_parents.remove(id);
    } else {
        board
            .schematic
            .sheet_parents
            .insert(id.into(), parent.into());
    }
    invalidate_changed_routes(board, before);
    Ok(())
}

/// Return labels owned by the selected sheet and its descendants, or None if it is absent.
pub(crate) fn sheet_subtree_labels(board: &Board, id: &str) -> Option<BTreeMap<String, Point>> {
    let schematic = &board.schematic;
    if id != "root" && !schematic.sheets.contains_key(id) {
        return None;
    }
    let mut children = BTreeMap::<&str, Vec<&str>>::new();
    for sheet in schematic.sheets.keys() {
        let parent = schematic
            .sheet_parents
            .get(sheet)
            .map_or("root", String::as_str);
        children.entry(parent).or_default().push(sheet);
    }
    let mut pending = vec![id];
    let mut subtree = BTreeSet::new();
    while let Some(sheet) = pending.pop() {
        if subtree.insert(sheet) {
            pending.extend(children.get(sheet).into_iter().flatten().copied());
        }
    }
    Some(
        schematic
            .labels
            .iter()
            .filter_map(|(pin, &position)| {
                let (reference, _) = pin.split_once('.')?;
                let sheet = schematic
                    .symbol_sheets
                    .get(reference)
                    .map_or("root", String::as_str);
                subtree.contains(sheet).then(|| (pin.clone(), position))
            })
            .collect(),
    )
}

pub(crate) fn delete_sheet(board: &mut Board, id: &str) -> Result<()> {
    if id == "root" {
        return Err("the root schematic sheet cannot be deleted".into());
    }
    if !board.schematic.sheets.contains_key(id) {
        return Err(format!("unknown schematic sheet {id:?}").into());
    }
    if board
        .schematic
        .symbol_sheets
        .values()
        .any(|sheet| sheet == id)
    {
        return Err(format!("schematic sheet {id:?} still owns symbols").into());
    }
    if board
        .schematic
        .sheet_parents
        .values()
        .any(|parent| parent == id)
    {
        return Err(format!("schematic sheet {id:?} still has child sheets").into());
    }
    if board.schematic.ports.contains_key(id) {
        return Err(format!("schematic sheet {id:?} still has declared ports").into());
    }
    board.schematic.sheets.remove(id);
    board.schematic.sheet_parents.remove(id);
    Ok(())
}

pub(crate) fn assign_symbol_sheet(board: &mut Board, reference: &str, sheet: &str) -> Result<()> {
    symbols::get(board, reference)?;
    if sheet != "root" && !board.schematic.sheets.contains_key(sheet) {
        return Err(format!("unknown schematic sheet {sheet:?}").into());
    }
    if sheet == "root" {
        board.schematic.symbol_sheets.remove(reference);
    } else {
        board
            .schematic
            .symbol_sheets
            .insert(reference.into(), sheet.into());
    }
    Ok(())
}

pub(crate) fn put_port(
    board: &mut Board,
    sheet: String,
    name: String,
    net: String,
    direction: PortDirection,
    voltage_domain: Option<String>,
) -> Result<()> {
    if sheet != "root" && !board.schematic.sheets.contains_key(&sheet) {
        return Err(format!("unknown schematic sheet {sheet:?}").into());
    }
    id(&name)?;
    if let Some(domain) = &voltage_domain {
        id(domain)?;
    }
    board.require_net(&net)?;
    let before = board.resolved_net_names();
    board.schematic.ports.entry(sheet).or_default().insert(
        name,
        Port {
            net,
            direction,
            role: None,
            voltage_domain,
        },
    );
    invalidate_changed_routes(board, before);
    Ok(())
}

pub(crate) fn declare_level_shifter(
    board: &mut Board,
    reference: String,
    input_pin: String,
    output_pin: String,
    from_domain: String,
    to_domain: String,
) -> Result<()> {
    id(&input_pin)?;
    id(&output_pin)?;
    id(&from_domain)?;
    id(&to_domain)?;
    if from_domain == to_domain {
        return Err("a level shifter must cross two different voltage domains".into());
    }
    let symbol = symbols::get(board, &reference)?;
    let input = symbol
        .definition
        .pins
        .iter()
        .find(|pin| pin.number == input_pin)
        .ok_or_else(|| format!("unknown level-shifter input pin {reference}.{input_pin}"))?;
    let output = symbol
        .definition
        .pins
        .iter()
        .find(|pin| pin.number == output_pin)
        .ok_or_else(|| format!("unknown level-shifter output pin {reference}.{output_pin}"))?;
    if input.kind != Kind::LevelShiftInput || output.kind != Kind::LevelShiftOutput {
        return Err("level-shifter declarations must point from a level_shift_input pin to a level_shift_output pin".into());
    }
    board.schematic.level_shifters.insert(
        reference,
        LevelShifter {
            input_pin,
            output_pin,
            from_domain,
            to_domain,
        },
    );
    Ok(())
}

pub(crate) fn delete_port(board: &mut Board, sheet: &str, name: &str) -> Result<()> {
    let before = board.resolved_net_names();
    let ports = board
        .schematic
        .ports
        .get_mut(sheet)
        .ok_or_else(|| format!("unknown schematic sheet {sheet:?}"))?;
    if ports.remove(name).is_none() {
        return Err(format!("unknown schematic port {sheet}/{name}").into());
    }
    if ports.is_empty() {
        board.schematic.ports.remove(sheet);
    }
    invalidate_changed_routes(board, before);
    Ok(())
}

pub(crate) fn bind_port(board: &mut Board, child_sheet: String, port_name: String) -> Result<()> {
    if child_sheet == "root" || !board.schematic.sheets.contains_key(&child_sheet) {
        return Err(format!("unknown or reserved schematic sheet {child_sheet:?}").into());
    }
    let parent = board
        .schematic
        .sheet_parents
        .get(&child_sheet)
        .map_or("root", String::as_str);
    if !board
        .schematic
        .ports
        .get(parent)
        .is_some_and(|ports| ports.contains_key(&port_name))
        || !board
            .schematic
            .ports
            .get(&child_sheet)
            .is_some_and(|ports| ports.contains_key(&port_name))
    {
        return Err(format!(
            "port {port_name:?} must exist on parent {parent:?} and child {child_sheet:?}"
        )
        .into());
    }
    let before = board.resolved_net_names();
    let binding = PortBinding {
        child_sheet,
        port_name,
    };
    if !board.schematic.bindings.insert(binding.clone()) {
        return Err(format!(
            "schematic port binding {}/{} already exists",
            binding.child_sheet, binding.port_name
        )
        .into());
    }
    invalidate_changed_routes(board, before);
    Ok(())
}

pub(crate) fn unbind_port(board: &mut Board, child_sheet: &str, port_name: &str) -> Result<()> {
    let before = board.resolved_net_names();
    if !board.schematic.bindings.remove(&PortBinding {
        child_sheet: child_sheet.into(),
        port_name: port_name.into(),
    }) {
        return Err(format!("unknown schematic port binding {child_sheet}/{port_name}").into());
    }
    invalidate_changed_routes(board, before);
    Ok(())
}

fn invalidate_changed_routes(board: &mut Board, before: BTreeMap<String, String>) {
    let after = board.resolved_net_names();
    let changed: BTreeSet<_> = board
        .nets
        .keys()
        .filter(|net| before.get(*net) != after.get(*net))
        .flat_map(|net| {
            [before.get(net), after.get(net)]
                .into_iter()
                .flatten()
                .cloned()
        })
        .collect();
    for net in board.nets.keys() {
        if before.get(net).is_some_and(|root| changed.contains(root))
            || after.get(net).is_some_and(|root| changed.contains(root))
        {
            board.stale_routes.insert(net.clone());
        }
    }
}

pub(crate) fn power_flag(board: &mut Board, net: &str, enabled: bool) -> Result<()> {
    board.require_net(net)?;
    if enabled {
        board.schematic.power_flags.insert(net.into());
    } else {
        board.schematic.power_flags.remove(net);
    }
    Ok(())
}

fn check_sheet(id_value: &str, name: &str) -> Result<()> {
    id(id_value)?;
    if name.trim().is_empty() || name.len() > 80 || name.chars().any(char::is_control) {
        return Err("schematic sheet name must contain 1 to 80 visible characters".into());
    }
    Ok(())
}

pub(crate) fn generate(board: &mut Board) {
    board.schematic.layout = Sheet::new(board).layout;
}

pub(crate) fn part_symbol(board: &Board, reference: &str) -> Result<Definition> {
    Ok(symbols::get(board, reference)?.definition)
}

pub(crate) fn relayout(board: &mut Board) {
    board.schematic.layout.clear();
    board.schematic.labels.clear();
    generate(board);
}

pub(crate) fn move_symbol(
    board: &mut Board,
    reference: &str,
    at: Option<Point>,
    rotation: Option<i16>,
) -> Result<()> {
    if at.is_none() && rotation.is_none() {
        return Err("move_symbol requires at or rotation".into());
    }
    if let Some(at) = at {
        check_point(at)?;
    }
    if rotation.is_some_and(|value| ![0, 90, 180, 270].contains(&value)) {
        return Err("rotation must be 0, 90, 180 or 270 degrees".into());
    }
    symbols::get(board, reference)?;
    generate(board);
    let pose = board
        .schematic
        .layout
        .get_mut(reference)
        .expect("generated pose");
    pose.at = at.unwrap_or(pose.at);
    pose.rotation = rotation.unwrap_or(pose.rotation);
    Ok(())
}

pub(crate) fn define(
    board: &mut Board,
    reference: String,
    name: String,
    pins: Vec<Pin>,
) -> Result<()> {
    let symbol = symbols::get(board, &reference)?;
    if board
        .library_part(symbol.part, symbol.library_revision)
        .is_some()
    {
        return Err("the component symbol is pinned to its catalog revision".into());
    }
    let mut definition = Definition {
        name,
        pins,
        artwork: Artwork::Box,
    };
    definition.validate()?;
    if definition.pins.iter().any(|pin| pin.number.contains('/')) {
        let footprint = board.footprint(symbol.part, symbol.library_revision, crate::parts::get)?;
        definition.validate_mapping(&footprint)?;
        if let Some(previous) = board.schematic.custom.get(&reference)
            && previous.pins.iter().any(|pin| pin.number.contains('/'))
        {
            for pin in &definition.pins {
                let Some(pad) = pin.pad.as_deref() else {
                    continue;
                };
                let previous_pin = previous
                    .pins
                    .iter()
                    .find(|previous_pin| previous_pin.number == pin.number);
                if previous_pin.is_some_and(|previous_pin| previous_pin.pad.as_deref() != Some(pad))
                    && let Some(previous_owner) = previous
                        .pins
                        .iter()
                        .find(|previous_pin| previous_pin.pad.as_deref() == Some(pad))
                    && previous_owner.kind != pin.kind
                {
                    return Err(format!(
                        "cannot swap {}.{} onto pad {pad} assigned to a pin with a different function",
                        reference, pin.number
                    )
                    .into());
                }
            }
        }
    }
    definition.pins.sort_by(|a, b| a.number.cmp(&b.number));
    board.schematic.custom.insert(reference, definition);
    Ok(())
}

pub(crate) fn authored_pad_names<'a>(
    board: &'a Board,
    reference: &str,
    component: &crate::model::Component,
) -> BTreeMap<&'a str, BTreeSet<&'a str>> {
    let mut names = BTreeMap::<_, BTreeSet<_>>::new();
    let definition = board
        .library_part(&component.part, component.library_revision)
        .map(|part| &part.symbol)
        .or_else(|| board.schematic.custom.get(reference));
    for pin in definition
        .into_iter()
        .flat_map(|definition| &definition.pins)
    {
        if let Some(pad) = pin.pad.as_deref()
            && !pin.label.trim().is_empty()
        {
            names.entry(pad).or_default().insert(pin.label.as_str());
        }
    }
    names
}

impl Definition {
    pub(crate) fn pins_json(&self) -> serde_json::Value {
        serde_json::json!(self.pins)
    }

    pub(crate) fn validate_mapping(&self, footprint: &crate::model::Footprint) -> Result<()> {
        self.validate()?;
        if self.pins.len() > 512 {
            return Err("symbols support at most 512 pins".into());
        }
        if self
            .pins
            .iter()
            .any(|pin| pin.pad.is_none() && (pin.kind != Kind::NoConnect || pin.required))
        {
            return Err("only optional no-connect symbol pins may omit a pad mapping".into());
        }
        if !self.pins.iter().any(|pin| pin.number.contains('/')) {
            return crate::library::validate::validate_mapping(
                footprint,
                self.pins.iter().filter_map(|pin| pin.pad.as_deref()),
            );
        }
        let mut mappings = BTreeMap::<&str, Vec<&Pin>>::new();
        for pin in &self.pins {
            let Some(pad) = pin.pad.as_deref() else {
                continue;
            };
            if !footprint.pads.contains_key(pad) || footprint.geometry.mechanical_pads.contains(pad)
            {
                return Err(format!("symbol maps to missing or non-electrical pad {pad}").into());
            }
            mappings.entry(pad).or_default().push(pin);
        }
        for (pad, pins) in &mappings {
            if pins.len() > 1 {
                let first = pins[0];
                let shared_power = matches!(first.kind, Kind::PowerIn | Kind::PowerOut)
                    && pins.iter().all(|pin| pin.kind == first.kind)
                    && pins
                        .iter()
                        .map(|pin| pin.unit())
                        .collect::<BTreeSet<_>>()
                        .len()
                        == pins.len();
                if !shared_power {
                    return Err(format!("multiple symbol pins map to pad {pad}").into());
                }
            }
        }
        for pad in footprint.pads.keys() {
            if !footprint.geometry.mechanical_pads.contains(pad)
                && !mappings.contains_key(pad.as_str())
            {
                return Err(format!("electrical pad {pad} has no symbol pin").into());
            }
        }
        Ok(())
    }

    pub(crate) fn validate(&self) -> Result<()> {
        check_text(&self.name)?;
        let mut numbers = BTreeSet::new();
        let mut positions = BTreeSet::new();
        for pin in &self.pins {
            let unit = pin.unit();
            let number = pin.pin_number();
            id(unit)?;
            id(number)?;
            if let Some(pad) = &pin.pad {
                id(pad)?;
            }
            check_text(&pin.label)?;
            check_point(pin.at)?;
            let [x, y] = pin.at;
            if x == 0 || !numbers.insert((unit, number)) || !positions.insert((unit, x.signum(), y))
            {
                return Err(
                    "symbol pins require unique unit numbers, unique rows per unit and nonzero X"
                        .into(),
                );
            }
        }
        Ok(())
    }
}

fn check_text(text: &str) -> Result<()> {
    if text.trim().is_empty()
        || text.chars().count() > 80
        || text
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
    {
        return Err("symbol text requires 1 to 80 printable characters".into());
    }
    Ok(())
}

fn check_point([x, y]: Point) -> Result<()> {
    if !(-1_000_000..=1_000_000).contains(&x) || !(-1_000_000..=1_000_000).contains(&y) {
        return Err("schematic coordinates must be between -1000000 and 1000000".into());
    }
    Ok(())
}

fn with_pin<T>(
    board: &Board,
    endpoint: &str,
    action: impl FnOnce(&Symbol<'_>, &Pin) -> Result<T>,
) -> Result<T> {
    let (reference, number) = endpoint.split_once('.').ok_or("use COMPONENT.PIN")?;
    let symbol = symbols::get(board, reference)?;
    let pin = symbol
        .definition
        .pins
        .iter()
        .find(|pin| pin.number == number)
        .ok_or_else(|| format!("unknown pin {endpoint}"))?;
    action(&symbol, pin)
}

pub(crate) fn pad_endpoints(board: &Board, pins: Vec<String>) -> Result<Vec<String>> {
    pins.into_iter()
        .map(|endpoint| {
            with_pin(board, &endpoint, |symbol, pin| {
                let pad = symbol.mapped_pad(pin).ok_or_else(|| {
                    format!("pin {endpoint} has no unique electrical pad mapping")
                })?;
                Ok(format!("{}.{pad}", symbol.reference))
            })
        })
        .collect::<Result<BTreeSet<_>>>()
        .map(|pads| pads.into_iter().collect())
}

pub(crate) fn set_pin_label(board: &mut Board, pin: String, label: Option<String>) -> Result<()> {
    let (reference, selector) = pin.split_once('.').ok_or("use COMPONENT.PIN")?;
    let symbol = symbols::get(board, reference)?;
    let mut matching = symbol
        .definition
        .pins
        .iter()
        .filter(|pin| pin.number == selector || pin.label == selector);
    let native = matching
        .next()
        .ok_or_else(|| format!("unknown pin {pin}"))?;
    if matching.next().is_some() {
        return Err(format!("ambiguous pin {pin}").into());
    }
    let endpoint = format!("{reference}.{}", native.number);
    if let Some(label) = label {
        check_text(&label)?;
        board.schematic.pin_label_texts.insert(endpoint, label);
    } else {
        board.schematic.pin_label_texts.remove(&endpoint);
    }
    Ok(())
}

pub(crate) fn move_label(board: &mut Board, pin: String, at: Option<Point>) -> Result<()> {
    with_pin(board, &pin, |_, _| Ok(()))?;
    if let Some(at) = at {
        check_point(at)?;
        board.schematic.labels.insert(pin, at);
    } else {
        board.schematic.labels.remove(&pin);
    }
    Ok(())
}

pub(crate) fn no_connect(board: &mut Board, pin: String, marked: bool) -> Result<()> {
    if marked {
        with_pin(board, &pin, |_, _| Ok(()))?;
        board.schematic.no_connects.insert(pin);
    } else {
        board.schematic.no_connects.remove(&pin);
    }
    Ok(())
}

pub(crate) fn waive_erc_finding(
    board: &mut Board,
    code: String,
    endpoint: String,
    reason: String,
    scope: Option<String>,
) -> Result<()> {
    if code.is_empty() || endpoint.is_empty() || reason.trim().is_empty() {
        return Err("ERC waiver requires a code, endpoint, and non-empty reason".into());
    }
    let issue = erc::collect(board, &Sheet::new(board))
        .issues
        .into_iter()
        .find(|issue| issue["code"] == code && issue["endpoint"] == endpoint)
        .ok_or_else(|| format!("no current ERC finding {code} at {endpoint}"))?;
    let fingerprint = serde_json::to_string(&issue)?;
    let key = format!("{code}\0{endpoint}\0{}", scope.as_deref().unwrap_or(""));
    board.schematic.erc_waivers.insert(
        key,
        ErcWaiver {
            reason: reason.trim().to_owned(),
            fingerprint,
            scope,
        },
    );
    Ok(())
}

pub(crate) fn preview_symbol_role(
    board: &Board,
    reference: &str,
    pin_number: &str,
    role: Kind,
) -> Result<serde_json::Value> {
    let symbol = symbols::get(board, reference)?;
    let mut pins = symbol.definition.pins.clone();
    let pin = pins
        .iter_mut()
        .find(|pin| pin.number == pin_number)
        .ok_or_else(|| format!("unknown symbol pin {reference}.{pin_number}"))?;
    pin.kind = role;
    let mut projected = board.clone();
    define(
        &mut projected,
        reference.to_owned(),
        symbol.definition.name,
        pins,
    )?;
    let findings = |board: &Board| -> Result<BTreeMap<String, serde_json::Value>> {
        erc::collect(board, &Sheet::new(board))
            .issues
            .into_iter()
            .map(|finding| Ok((serde_json::to_string(&finding)?, finding)))
            .collect()
    };
    let before = findings(board)?;
    let after = findings(&projected)?;
    let newly_affected = after
        .iter()
        .filter(|(key, _)| !before.contains_key(*key))
        .map(|(_, finding)| finding.clone())
        .collect::<Vec<_>>();
    Ok(
        serde_json::json!({"reference":reference,"pin":pin_number,"role":role,
        "new_findings":newly_affected,"accepted":true,"persisted":false}),
    )
}

pub(crate) fn rename_component_reference(board: &mut Board, from: &str, to: &str) -> Result<()> {
    crate::model::id(to)?;
    if from == to {
        return Err("new component reference must differ from the current reference".into());
    }
    if board.components.contains_key(to)
        || board.unplaced.contains_key(to)
        || board.schematic.reserves_template_reference(to)
    {
        return Err(format!("component reference {to} is already in use").into());
    }
    let placed = board.components.contains_key(from);
    if placed {
        let component = board
            .components
            .remove(from)
            .ok_or("unknown component reference")?;
        board.components.insert(to.to_owned(), component);
    } else {
        let part = board
            .unplaced
            .remove(from)
            .ok_or("unknown component reference")?;
        board.unplaced.insert(to.to_owned(), part);
    }
    for pads in board.nets.values_mut() {
        let old_prefix = format!("{from}.");
        let updated = pads
            .iter()
            .filter_map(|endpoint| {
                endpoint
                    .strip_prefix(&old_prefix)
                    .map(|pad| format!("{to}.{pad}"))
                    .or_else(|| Some(endpoint.clone()))
            })
            .collect();
        *pads = updated;
    }
    if board.locked_components.remove(from) {
        board.locked_components.insert(to.to_owned());
    }
    for members in board.placement_groups.values_mut() {
        if members.remove(from) {
            members.insert(to.to_owned());
        }
    }
    for values in board.assembly_variant_values.values_mut() {
        if let Some(value) = values.remove(from) {
            values.insert(to.to_owned(), value);
        }
    }
    for values in board.assembly_variant_alternates.values_mut() {
        if let Some(value) = values.remove(from) {
            values.insert(to.to_owned(), value);
        }
    }
    let rename_key = |value: &str| {
        value
            .strip_prefix(&format!("{from}."))
            .map_or_else(|| value.to_owned(), |pin| format!("{to}.{pin}"))
    };
    if let Some(value) = board.schematic.layout.remove(from) {
        board.schematic.layout.insert(to.to_owned(), value);
    }
    if let Some(value) = board.schematic.custom.remove(from) {
        board.schematic.custom.insert(to.to_owned(), value);
    }
    if let Some(value) = board.schematic.symbol_sheets.remove(from) {
        board.schematic.symbol_sheets.insert(to.to_owned(), value);
    }
    board.schematic.labels = std::mem::take(&mut board.schematic.labels)
        .into_iter()
        .map(|(pin, at)| (rename_key(&pin), at))
        .collect();
    board.schematic.pin_label_texts = std::mem::take(&mut board.schematic.pin_label_texts)
        .into_iter()
        .map(|(endpoint, label)| (rename_key(&endpoint), label))
        .collect();
    board.schematic.no_connects = std::mem::take(&mut board.schematic.no_connects)
        .into_iter()
        .map(|pin| rename_key(&pin))
        .collect();
    board.schematic.erc_waivers = std::mem::take(&mut board.schematic.erc_waivers)
        .into_iter()
        .map(|(key, mut waiver)| {
            let mut parts = key.splitn(3, '\0');
            let code = parts.next().unwrap_or_default();
            let endpoint = rename_key(parts.next().unwrap_or_default());
            let scope = parts.next().unwrap_or_default();
            waiver.fingerprint = waiver
                .fingerprint
                .replace(&format!("{from}."), &format!("{to}."));
            (format!("{code}\0{endpoint}\0{scope}"), waiver)
        })
        .collect();
    Ok(())
}

pub(crate) fn save(
    board: &Board,
    path: &Path,
    selected: Option<&str>,
    focus: Option<&str>,
    erc_pin: Option<&str>,
) -> Result<()> {
    use std::io::Write;
    let document = render_selected(board, selected, focus, erc_pin, None)?;
    crate::project::publish_atomic(path, |out| {
        out.write_all(document.as_bytes())?;
        Ok(())
    })
}

fn render_selected(
    board: &Board,
    selected: Option<&str>,
    focus: Option<&str>,
    erc_pin: Option<&str>,
    links: Option<&BTreeMap<String, String>>,
) -> Result<String> {
    let focus = focus
        .map(|net| -> Result<String> {
            Ok(board
                .schematic
                .resolved_template_nets()?
                .get(net)
                .cloned()
                .ok_or_else(|| format!("unknown template net {net}"))?)
        })
        .transpose()?;
    let address = selected.unwrap_or("root");
    let focus_pin = erc_pin
        .map(|pin| navigation::internal_pin(board, address, pin))
        .transpose()?;

    if address.starts_with("root/") {
        let scene = navigation::instance_board(board, address)?;
        let mut sheet = Sheet::new(&scene);
        sheet.id = address.to_owned();
        sheet.focus_net = focus;
        sheet.focus_pin = focus_pin;
        sheet.boundaries = navigation::child_boundaries(board, address)?;
        sheet.parent_address = navigation::instance_targets(&board.schematic)?
            .get(address)
            .and_then(|entry| entry.parent.clone());
        sheet.links = links;
        return Ok(svg::render(&sheet));
    }
    let mut sheet = Sheet::selected(board, Some(address))?;
    sheet.focus_net = focus;
    sheet.boundaries = navigation::child_boundaries(board, address)?;
    sheet.links = links;
    Ok(svg::render(&sheet))
}

fn hierarchy_filenames<'a>(paths: impl IntoIterator<Item = &'a str>) -> BTreeMap<String, String> {
    use sha2::{Digest, Sha256};
    let mut used = BTreeSet::new();
    let mut files = BTreeMap::new();
    for address in paths {
        let hash = Sha256::digest(address.as_bytes());
        let stem = format!("sheet-{hash:x}");
        let name = (0..)
            .map(|index| {
                if index == 0 {
                    format!("{stem}.svg")
                } else {
                    format!("{stem}-{index}.svg")
                }
            })
            .find(|name| used.insert(name.clone()))
            .expect("finite hierarchy filenames");
        files.insert(address.to_owned(), name);
    }
    files
}

pub(crate) fn save_hierarchy(board: &Board, path: &Path) -> Result<usize> {
    use std::fmt::Write as _;
    use std::io::Write as _;
    let targets = navigation::instance_targets(&board.schematic)?;
    let files = hierarchy_filenames(targets.keys().map(String::as_str));
    let mut index = String::from(
        "<!doctype html>\n<meta charset=\"utf-8\">\n<title>Etchline schematic hierarchy</title>\n<h1>Schematic hierarchy</h1>\n<ul>\n",
    );
    for (address, target) in &targets {
        writeln!(
            index,
            r#"<li><a href="{}">{} · {}</a></li>"#,
            files[address],
            svg::escape(address),
            svg::escape(&target.title)
        )?;
    }
    index.push_str("</ul>\n");
    crate::project::publish_atomic(path, |out| {
        let mut archive = zip::ZipWriter::new(out);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default())
            .unix_permissions(0o644);
        archive.start_file("index.html", options)?;
        archive.write_all(index.as_bytes())?;
        for (address, name) in &files {
            let document = render_selected(board, Some(address), None, None, Some(&files))?;
            archive.start_file(name, options)?;
            archive.write_all(document.as_bytes())?;
        }
        archive.finish()?;
        Ok(())
    })?;
    Ok(files.len())
}

pub(crate) fn save_print_tiles(
    board: &Board,
    path: &Path,
    selected: Option<&str>,
) -> Result<usize> {
    use std::fmt::Write as _;
    use std::io::Write as _;

    const TILE_WIDTH: i32 = 1000;
    const TILE_HEIGHT: i32 = 690;
    const OVERLAP: i32 = 24;
    const MAX_PAGES: usize = 256;

    let document = render_selected(board, selected, None, None, None)?;
    let ([x, y, width, height], body) = svg_parts(&document)?;
    let boxes = body
        .split("data-print-box=\"")
        .skip(1)
        .map(|part| {
            let text = part.split_once('"').ok_or("invalid print boundary")?.0;
            let values = text
                .split_whitespace()
                .map(str::parse)
                .collect::<std::result::Result<Vec<i32>, _>>()?;
            let region: [i32; 4] = values
                .try_into()
                .map_err(|_| "invalid print boundary bounds")?;
            Ok(region)
        })
        .collect::<Result<Vec<_>>>()?;
    let finish = boxes
        .iter()
        .map(|region| region[1])
        .min()
        .unwrap_or(y + height);
    let mut pages = Vec::new();
    let mut top = y;
    while top < finish {
        let page_height = (finish - top).min(TILE_HEIGHT);
        let mut left = x;
        while left < x + width {
            let page_width = (x + width - left).min(TILE_WIDTH);
            pages.push([left, top, page_width, page_height]);
            if pages.len() > MAX_PAGES {
                return Err("schematic print export exceeds 256 tiles".into());
            }
            if page_width < TILE_WIDTH || left + page_width == x + width {
                break;
            }
            left += TILE_WIDTH - OVERLAP;
        }
        if page_height < TILE_HEIGHT || top + page_height == finish {
            break;
        }
        top += TILE_HEIGHT - OVERLAP;
    }
    pages.extend(boxes);
    if pages.len() > MAX_PAGES {
        return Err("schematic print export exceeds 256 tiles".into());
    }
    crate::project::publish_atomic(path, |out| {
        let mut archive = zip::ZipWriter::new(out);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default())
            .unix_permissions(0o644);
        let mut index = String::from(
            "<!doctype html><meta charset=\"utf-8\"><title>Etchline print tiles</title>\n<style>@page{size:A4 landscape;margin:10mm}img{display:block;width:100%;break-after:page}</style>\n",
        );
        for (number, &[left, top, width, height]) in pages.iter().enumerate() {
            let name = format!("page-{:03}.svg", number + 1);
            let fixed = [left - 24, top - 24, width + 48, height + 48];
            let [x, y, w, h] = fixed;
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="277mm" height="190mm" viewBox="{x} {y} {w} {h}">
<defs><clipPath id="print-tile"><rect x="{left}" y="{top}" width="{width}" height="{height}"/></clipPath></defs>
<g clip-path="url(#print-tile)">{body}</g></svg>
"#
            );
            archive.start_file(&name, options)?;
            archive.write_all(svg.as_bytes())?;
            writeln!(
                index,
                r#"<img src="{name}" alt="Schematic tile {}">"#,
                number + 1
            )?;
        }
        archive.start_file("print.html", options)?;
        archive.write_all(index.as_bytes())?;
        archive.finish()?;
        Ok(())
    })?;
    Ok(pages.len())
}

pub(crate) fn save_report(
    board: &Board,
    revision: u64,
    view: &str,
    path: &Path,
    selected: Option<&str>,
) -> Result<(usize, usize)> {
    let selected = if view == "schematic" {
        Some(selected.unwrap_or("root"))
    } else {
        selected
    };
    if let Some(address) = selected.filter(|path| path.starts_with("root/")) {
        let scene = navigation::instance_board(board, address)?;
        let mut sheet = Sheet::new(&scene);
        sheet.id = address.to_owned();
        return erc::report(&scene, &sheet, revision, view, path);
    }
    erc::report(
        board,
        &Sheet::selected(board, selected)?,
        revision,
        view,
        path,
    )
}

pub(crate) fn diff(
    before: &Board,
    before_revision: u64,
    after: &Board,
    after_revision: u64,
) -> Result<(String, serde_json::Value)> {
    let picture = |board: &Board| -> Result<String> {
        if board.schematic.has_template_instances() {
            render_selected(board, Some("root"), None, None, None)
        } else {
            Ok(svg::render(&Sheet::new(board)))
        }
    };
    let before_svg = picture(before)?;
    let after_svg = picture(after)?;
    let (before_view, before_body) = svg_parts(&before_svg)?;
    let (after_view, after_body) = svg_parts(&after_svg)?;
    let width = before_view[2] + after_view[2] + 80;
    let height = before_view[3].max(after_view[3]);
    let mut output = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\" data-view=\"schematic-diff\">\n<title>Etchline schematic revision diff</title>\n<desc>Before and after schematics appear side by side for direct visual comparison.</desc>\n"
    );
    use std::fmt::Write as _;
    writeln!(
        output,
        "<text x=\"20\" y=\"24\">Before revision {before_revision}</text>"
    )
    .unwrap();
    writeln!(
        output,
        "<text x=\"{}\" y=\"24\">After revision {after_revision}</text>",
        before_view[2] + 60
    )
    .unwrap();
    writeln!(output, "<svg x=\"0\" y=\"40\" width=\"{}\" height=\"{}\" viewBox=\"{} {} {} {}\">{before_body}</svg>", before_view[2], before_view[3], before_view[0], before_view[1], before_view[2], before_view[3]).unwrap();
    writeln!(output, "<svg x=\"{}\" y=\"40\" width=\"{}\" height=\"{}\" viewBox=\"{} {} {} {}\">{after_body}</svg>", before_view[2] + 80, after_view[2], after_view[3], after_view[0], after_view[1], after_view[2], after_view[3]).unwrap();
    output.push_str("</svg>\n");

    let keys: BTreeSet<_> = before
        .components
        .keys()
        .chain(after.components.keys())
        .collect();
    let (mut added_symbols, mut removed_symbols, mut modified_symbols) =
        (Vec::new(), Vec::new(), Vec::new());
    for key in keys {
        match (before.components.get(key), after.components.get(key)) {
            (None, Some(_)) => added_symbols.push(key),
            (Some(_), None) => removed_symbols.push(key),
            (Some(old), Some(new)) if old != new => modified_symbols.push(key),
            _ => {}
        }
    }
    let keys: BTreeSet<_> = before.nets.keys().chain(after.nets.keys()).collect();
    let (mut added_nets, mut removed_nets, mut modified_nets) =
        (Vec::new(), Vec::new(), Vec::new());
    for key in keys {
        match (before.nets.get(key), after.nets.get(key)) {
            (None, Some(_)) => added_nets.push(key),
            (Some(_), None) => removed_nets.push(key),
            (Some(old), Some(new)) if old != new => modified_nets.push(key),
            _ => {}
        }
    }
    let mut report = serde_json::json!({
            "before_revision":before_revision,"after_revision":after_revision,
            "symbols":{"added":added_symbols,"removed":removed_symbols,"modified":modified_symbols},
            "nets":{"added":added_nets,"removed":removed_nets,"modified":modified_nets},
            "schematic_layout_changed":before.schematic != after.schematic
    });
    let references: BTreeSet<_> = before
        .components
        .keys()
        .chain(after.components.keys())
        .chain(before.unplaced.keys())
        .chain(after.unplaced.keys())
        .collect();
    let mut unit_substitutions = Vec::new();
    for reference in references {
        let (Ok(old), Ok(new)) = (
            symbols::get(before, reference),
            symbols::get(after, reference),
        ) else {
            continue;
        };
        let units = |symbol: &Symbol<'_>| {
            let mut result: BTreeMap<String, Vec<(String, Option<String>)>> = BTreeMap::new();
            for pin in &symbol.definition.pins {
                result
                    .entry(pin.unit().to_owned())
                    .or_default()
                    .push((pin.pin_number().to_owned(), pin.pad.clone()));
            }
            for pins in result.values_mut() {
                pins.sort();
            }
            result
        };
        let old_units = units(&old);
        let new_units = units(&new);
        for unit in old_units
            .keys()
            .chain(new_units.keys())
            .collect::<BTreeSet<_>>()
        {
            let old_pins = old_units.get(unit);
            let new_pins = new_units.get(unit);
            if old_pins == new_pins || old_pins.is_none() || new_pins.is_none() {
                continue;
            }
            unit_substitutions.push(serde_json::json!({
                "reference":reference,
                "unit":unit,
                "before_pins":old_pins,
                "after_pins":new_pins
            }));
        }
    }
    report["unit_substitutions"] = serde_json::Value::Array(unit_substitutions);
    let mut renamed_refs = BTreeMap::<String, String>::new();
    for (old, component) in &before.components {
        if after.components.contains_key(old) {
            continue;
        }
        let matches = after
            .components
            .iter()
            .filter(|(new, candidate)| {
                !before.components.contains_key(*new) && *candidate == component
            })
            .map(|(new, _)| new)
            .collect::<Vec<_>>();
        if let [new] = matches.as_slice() {
            renamed_refs.insert((*new).clone(), old.clone());
        }
    }
    for (old, part) in &before.unplaced {
        if after.unplaced.contains_key(old) {
            continue;
        }
        let matches = after
            .unplaced
            .iter()
            .filter(|(new, candidate)| !before.unplaced.contains_key(*new) && *candidate == part)
            .map(|(new, _)| new)
            .collect::<Vec<_>>();
        if let [new] = matches.as_slice() {
            renamed_refs.insert((*new).clone(), old.clone());
        }
    }
    let finding_keys =
        |board: &Board, normalize: bool| -> Result<BTreeMap<String, serde_json::Value>> {
            let checks = erc::collect(board, &Sheet::new(board));
            checks
                .issues
                .into_iter()
                .map(|finding| {
                    let mut key = serde_json::to_string(&finding)?;
                    if normalize {
                        for (new, old) in &renamed_refs {
                            key = key.replace(&format!("{new}."), &format!("{old}."));
                        }
                    }
                    Ok((key, finding))
                })
                .collect()
        };
    let old_findings = finding_keys(before, false)?;
    let new_findings = finding_keys(after, true)?;
    let mut new = Vec::new();
    let mut cleared = Vec::new();
    let mut carried = Vec::new();
    for (key, finding) in &old_findings {
        if let Some(after_finding) = new_findings.get(key) {
            carried.push(serde_json::json!({"before":finding,"after":after_finding}));
        } else {
            cleared.push(finding.clone());
        }
    }
    for (key, finding) in &new_findings {
        if !old_findings.contains_key(key) {
            new.push(finding.clone());
        }
    }
    report["electrical_findings"] =
        serde_json::json!({"new":new,"cleared":cleared,"carried":carried});
    if before.schematic.has_template_instances() || after.schematic.has_template_instances() {
        report["instances"] = templates::instance_connectivity_diff(before, after)?;
        report["interface_contact_changes"] = templates::interface_contact_changes(before, after)?;
    }
    Ok((output, report))
}

fn svg_parts(svg: &str) -> Result<([i32; 4], &str)> {
    let (_, root) = svg
        .split_once("viewBox=\"")
        .ok_or("invalid schematic SVG root")?;
    let (view, _) = root
        .split_once('"')
        .ok_or("invalid schematic SVG viewBox")?;
    let values: Vec<i32> = view
        .split_whitespace()
        .map(str::parse)
        .collect::<std::result::Result<_, _>>()?;
    let view: [i32; 4] = values
        .try_into()
        .map_err(|_| "invalid schematic SVG viewBox")?;
    let (_, body) = svg.split_once('>').ok_or("invalid schematic SVG body")?;
    let (body, _) = body
        .rsplit_once("</svg>")
        .ok_or("invalid schematic SVG end")?;
    Ok((view, body))
}

pub(crate) fn issues(board: &Board) -> Vec<serde_json::Value> {
    erc::collect(board, &Sheet::new(board)).issues
}

impl Schematic {
    pub(crate) fn remap_pin_annotations(
        &mut self,
        reference: &str,
        mapping: &[crate::library::PinMapping],
    ) -> Result<()> {
        let endpoints: BTreeMap<_, _> = mapping
            .iter()
            .map(|entry| {
                (
                    format!("{reference}.{}", entry.from),
                    entry.to.as_ref().map(|to| format!("{reference}.{to}")),
                )
            })
            .collect();
        for (before, after) in &endpoints {
            if after.is_none()
                && (self.no_connects.contains(before)
                    || self.labels.contains_key(before)
                    || self.pin_label_texts.contains_key(before))
            {
                return Err(format!(
                    "remove schematic annotations on {before} before dropping the pin"
                )
                .into());
            }
        }
        let remap = |pin: String| endpoints.get(&pin).and_then(Clone::clone).unwrap_or(pin);
        self.labels = std::mem::take(&mut self.labels)
            .into_iter()
            .map(|(pin, at)| (remap(pin), at))
            .collect();
        self.pin_label_texts = std::mem::take(&mut self.pin_label_texts)
            .into_iter()
            .map(|(endpoint, label)| (remap(endpoint), label))
            .collect();
        self.no_connects = std::mem::take(&mut self.no_connects)
            .into_iter()
            .map(remap)
            .collect();
        Ok(())
    }
}

pub(crate) fn set_block_instance_origin(
    board: &mut Board,
    instance: String,
    at: Option<[f64; 2]>,
) -> Result<()> {
    if let Some(at) = at {
        let targets = navigation::instance_targets(&board.schematic)?;
        if instance == "root" || !targets.contains_key(&instance) {
            return Err(format!("unknown block origin owner {instance:?}").into());
        }
        board
            .schematic
            .block_instance_origins
            .insert(instance, crate::model::point(at)?);
    } else {
        board.schematic.block_instance_origins.remove(&instance);
    }
    Ok(())
}
