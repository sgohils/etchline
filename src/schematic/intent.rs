use super::{InterfaceRole, PortDirection, Schematic};
use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Contract {
    template: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    expected_sources: BTreeMap<String, u32>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    aliases: std::collections::BTreeSet<(String, String)>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    membership: BTreeMap<String, Membership>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    optional_ports: BTreeMap<String, std::collections::BTreeSet<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    required_ports: BTreeMap<String, Option<InterfaceRole>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    instance_ports: BTreeMap<String, BTreeMap<String, Option<InterfaceRole>>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    power_boundaries: BTreeMap<String, PowerBoundary>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    board_exceptions: BTreeMap<String, BoardException>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pairs: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct BoardExceptionTarget {
    port_path: String,
    schematic_path: String,
    board_path: String,
}

impl BoardExceptionTarget {
    fn matches(&self, finding: &Value) -> bool {
        finding["kind"] == "board_net_mismatch"
            && finding["port_path"] == self.port_path
            && finding["schematic_path"] == self.schematic_path
            && finding["board_path"] == self.board_path
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct BoardException {
    target: BoardExceptionTarget,
    reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approved_mapping: Option<Value>,
}

fn exception_mapping(finding: &Value) -> Value {
    json!({
        "schematic_net":finding["schematic_net"],
        "expected_board_net":finding["expected_board_net"],
        "actual_board_net":finding["actual_board_net"],
        "board_path":finding["board_path"]
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetElectricalContractBoardException {
    contract: String,
    id: String,
    target: BoardExceptionTarget,
    reason: String,
}

impl SetElectricalContractBoardException {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let reason = self.reason.trim();
        if reason.is_empty() {
            return Err("board exception requires an approval reason".into());
        }
        let report = board.schematic.electrical_contracts_report(board, 0)?;
        let contract_report = report["contracts"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|contract| contract["id"] == self.contract)
            .ok_or("unknown electrical contract")?;
        let finding = contract_report["findings"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(
                contract_report["excepted"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|row| &row["finding"]),
            )
            .find(|finding| self.target.matches(finding))
            .ok_or("board exception target does not match a current board net finding")?;
        let approved_mapping = Some(exception_mapping(finding));
        let contract = board
            .schematic
            .electrical_contracts
            .get_mut(&self.contract)
            .expect("known contract");
        if contract
            .board_exceptions
            .iter()
            .any(|(key, item)| key != &self.id && item.target == self.target)
        {
            return Err("board net finding already has an exception".into());
        }
        contract.board_exceptions.insert(
            self.id,
            BoardException {
                target: self.target,
                approved_mapping,
                reason: reason.to_owned(),
            },
        );
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PowerBoundary {
    from_domain: String,
    to_domain: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyElectricalContractMigration {
    snapshot_sha256: String,
    proposals: Vec<Value>,
}

impl ApplyElectricalContractMigration {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        if self.snapshot_sha256 != crate::project::snapshot_digest(board)? {
            return Err("contract migration source snapshot changed; preview it again".into());
        }
        let preview = board.schematic.electrical_contract_migration();
        if preview["conflicts"]
            .as_array()
            .is_some_and(|conflicts| !conflicts.is_empty())
        {
            return Err("contract migration has unresolved declaration conflicts".into());
        }
        if self.proposals.is_empty() || json!(self.proposals) != preview["proposals"] {
            return Err("contract migration requires the complete reviewed proposals from the current preview".into());
        }
        let mut candidate = board.clone();
        let mut migrated = std::collections::BTreeSet::new();
        for proposal in self.proposals {
            let name = proposal["id"]
                .as_str()
                .expect("preview contract identifier")
                .to_owned();
            let template = proposal["template"]
                .as_str()
                .expect("preview template identifier")
                .to_owned();
            let ports = proposal["ports"]
                .as_array()
                .expect("preview ports")
                .iter()
                .map(|port| {
                    serde_json::from_value(json!({"port":port["port"],"role":port["role"]}))
                })
                .collect::<std::result::Result<Vec<_>, _>>()?;
            DefineElectricalContract {
                id: name.clone(),
                template,
            }
            .put(&mut candidate)?;
            migrated.insert(name.clone());
            SetElectricalContractPorts { id: name, ports }.put(&mut candidate)?;
        }
        let report = candidate
            .schematic
            .electrical_contracts_report(&candidate, 0)?;
        for contract in report["contracts"].as_array().into_iter().flatten() {
            let name = contract["id"]
                .as_str()
                .expect("resolved contract identifier");
            if !migrated.contains(name) {
                continue;
            }
            if let Some(mismatch) = contract["findings"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|finding| finding["kind"] == "board_net_mismatch")
            {
                return Err(format!(
                    "contract migration board net mismatch: {} → {}, expected {}, found {}",
                    mismatch["schematic_path"].as_str().unwrap_or("?"),
                    mismatch["board_path"].as_str().unwrap_or("?"),
                    mismatch["expected_board_net"]
                        .as_str()
                        .unwrap_or("unassigned"),
                    mismatch["actual_board_net"]
                        .as_str()
                        .unwrap_or("unassigned")
                )
                .into());
            }
        }
        *board = candidate;
        Ok(())
    }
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
        if let Some(existing) = schematic.electrical_contracts.get(&self.id) {
            let instances = schematic.expand_template_instances()?;
            let declaration = |template: &str| {
                let path = instances.iter().find(|(_, name)| *name == template);
                path.map_or_else(
                    || format!("templates/{template}"),
                    |(inst, _)| String::from(inst.clone()),
                )
            };
            return Err(format!("electrical contract {} already exists: declarations at {} (template {}) and {} (template {})",
                self.id, declaration(&existing.template), existing.template,
                declaration(&self.template), self.template
            ).into());
        }
        schematic.electrical_contracts.insert(
            self.id,
            Contract {
                instance_ports: BTreeMap::new(),
                power_boundaries: BTreeMap::new(),
                board_exceptions: BTreeMap::new(),
                pairs: Vec::new(),
                expected_sources: BTreeMap::new(),
                aliases: std::collections::BTreeSet::new(),
                membership: BTreeMap::new(),
                optional_ports: BTreeMap::new(),
                required_ports: BTreeMap::new(),
                template: self.template,
            },
        );
        Ok(())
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

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetElectricalContractPowerBoundaries {
    id: String,
    boundaries: Vec<PowerBoundaryDeclaration>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PowerBoundaryDeclaration {
    instance: String,
    port: String,
    from_domain: String,
    to_domain: String,
}
impl SetElectricalContractPowerBoundaries {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let schematic = &board.schematic;
        let contract = schematic
            .electrical_contracts
            .get(&self.id)
            .ok_or_else(|| format!("unknown electrical contract {}", self.id))?;
        let instances: Instances<'_> = schematic
            .expand_template_instances()?
            .into_iter()
            .map(|(path, template)| (String::from(path), template))
            .collect();
        let mut boundaries = BTreeMap::new();
        for entry in self.boundaries {
            id(&entry.from_domain)?;
            id(&entry.to_domain)?;
            if entry.from_domain == entry.to_domain {
                return Err("power boundary domains must differ".into());
            }
            if instances.get(&entry.instance).copied() != Some(contract.template.as_str())
                || !contract.required_ports.contains_key(&entry.port)
            {
                return Err(format!(
                    "unknown contract boundary port {}/{}",
                    entry.instance, entry.port
                )
                .into());
            }
            let path = format!("{}/{}", entry.instance, entry.port);
            let value = PowerBoundary {
                from_domain: entry.from_domain,
                to_domain: entry.to_domain,
            };
            if boundaries.insert(path.clone(), value).is_some() {
                return Err(format!("duplicate power boundary {path}").into());
            }
        }
        board
            .schematic
            .electrical_contracts
            .get_mut(&self.id)
            .unwrap()
            .power_boundaries = boundaries;
        Ok(())
    }
}

const MAX_CONTRACT_PAIRS: usize = 64;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetElectricalContractPairs {
    id: String,
    pairs: Vec<ContractPair>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ContractPair {
    first: String,
    second: String,
}

impl SetElectricalContractPairs {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let contract = board
            .schematic
            .electrical_contracts
            .get_mut(&self.id)
            .ok_or_else(|| format!("unknown electrical contract {}", self.id))?;
        if self.pairs.len() > MAX_CONTRACT_PAIRS {
            return Err(format!("electrical contract pair limit is {MAX_CONTRACT_PAIRS}").into());
        }
        let mut pairs = Vec::with_capacity(self.pairs.len());
        let mut ports = std::collections::BTreeSet::new();
        for pair in self.pairs {
            if pair.first == pair.second {
                return Err(format!("contract pair ports must be distinct: {}", pair.first).into());
            }
            for port in [&pair.first, &pair.second] {
                if !contract.required_ports.contains_key(port) {
                    return Err(format!("pair requires declared contract port {port}").into());
                }
                if !ports.insert(port.clone()) {
                    return Err(format!("contract port {port} occurs in more than one pair").into());
                }
            }
            pairs.push(if pair.first < pair.second {
                (pair.first, pair.second)
            } else {
                (pair.second, pair.first)
            });
        }
        pairs.sort();
        contract.pairs = pairs;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Membership {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    exact: bool,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    no_connect: std::collections::BTreeSet<String>,
    #[serde(default)]
    allow: std::collections::BTreeSet<String>,
    #[serde(default)]
    forbid: std::collections::BTreeSet<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetElectricalContractMembership {
    id: String,
    port: String,
    membership: Membership,
}

impl SetElectricalContractMembership {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let schematic = &board.schematic;
        let contract = schematic
            .electrical_contracts
            .get(&self.id)
            .ok_or_else(|| format!("unknown electrical contract {}", self.id))?;
        validate_membership(schematic, board, contract, &self.port, &self.membership)?;
        board
            .schematic
            .electrical_contracts
            .get_mut(&self.id)
            .expect("known contract")
            .membership
            .insert(self.port, self.membership);
        Ok(())
    }
}

fn validate_membership(
    schematic: &Schematic,
    board: &Board,
    contract: &Contract,
    port: &str,
    membership: &Membership,
) -> Result<()> {
    if !contract.required_ports.contains_key(port) {
        return Err(format!("membership requires a declared contract port {port}").into());
    }
    if let Some(pin) = membership.allow.intersection(&membership.forbid).next() {
        return Err(format!("contract member {pin} is both allowed and forbidden").into());
    }
    if let Some(pin) = membership.no_connect.difference(&membership.allow).next() {
        return Err(format!("no-connect {pin} must name a required contract member").into());
    }
    let template = &schematic.templates[&contract.template];
    for pin in membership.allow.iter().chain(&membership.forbid) {
        template.contract_pin_footprint(board, pin)?;
    }
    Ok(())
}

struct MembershipEvidence {
    reports: Vec<Value>,
    findings: Vec<Value>,
}

fn membership_evidence(
    schematic: &Schematic,
    board: &Board,
    contract: &Contract,
    instances: &[String],
    canonical_nets: &BTreeMap<String, String>,
    pins: &[super::ExpandedTemplatePin],
) -> Result<MembershipEvidence> {
    let template = &schematic.templates[&contract.template];
    let mut evidence = MembershipEvidence {
        reports: Vec::new(),
        findings: Vec::new(),
    };
    for instance in instances {
        for (port, rule) in &contract.membership {
            let net = format!("{instance}/{}", template.ports[port].net);
            let identity = canonical_nets.get(&net).unwrap_or(&net);
            let actual: std::collections::BTreeSet<_> = pins
                .iter()
                .filter(|pin| &pin.net == identity && &pin.path == instance)
                .map(|pin| pin.pin.as_str())
                .collect();
            let port_path = format!("{instance}/{port}");
            let mut allowed = Vec::new();
            let mut exemptions = Vec::new();
            for pin in &rule.allow {
                let object_path = format!("{instance}/{pin}");
                if rule.no_connect.contains(pin) {
                    if pins
                        .iter()
                        .any(|candidate| &candidate.path == instance && candidate.pin == *pin)
                    {
                        evidence.findings.push(json!({
                            "kind":"connected_contract_no_connect","port_path":port_path,"object_path":object_path
                        }));
                    } else {
                        exemptions.push(object_path);
                    }
                    continue;
                }
                if actual.contains(pin.as_str()) {
                    allowed.push(object_path);
                } else {
                    let (part, revision, mapped) = template.contract_pin_footprint(board, pin)?;
                    if mapped {
                        evidence.findings.push(json!({
                            "kind":"missing_allowed_member","port_path":port_path,"object_path":object_path
                        }));
                    } else {
                        let (symbol, pin_number) =
                            pin.split_once('.').expect("validated logical pin");
                        evidence.findings.push(json!({
                            "kind":"unbound_physical_pin","port_path":port_path,"object_path":object_path,
                            "sheet":instance,"symbol":symbol,"pin":pin_number,
                            "footprint":part,"library_revision":revision
                        }));
                    }
                }
            }
            for pin in &rule.forbid {
                if actual.contains(pin.as_str()) {
                    evidence.findings.push(json!({
                        "kind":"forbidden_member","port_path":port_path,"object_path":format!("{instance}/{pin}")
                    }));
                }
            }
            let mut report =
                json!({"port_path":port_path,"net":identity,"allowed_members":allowed});
            if !rule.no_connect.is_empty() {
                report["no_connect_members"] = json!(exemptions);
            }
            if rule.exact {
                let qualify = |pin: &str| format!("{instance}/{pin}");
                report["expected_members"] = json!(
                    rule.allow
                        .difference(&rule.no_connect)
                        .map(|pin| qualify(pin))
                        .collect::<Vec<_>>()
                );
                report["actual_members"] =
                    json!(actual.iter().map(|pin| qualify(pin)).collect::<Vec<_>>());
                for pin in actual {
                    if !rule.allow.contains(pin) && !rule.forbid.contains(pin) {
                        evidence.findings.push(json!({
                            "kind":"unexpected_member","port_path":port_path,"object_path":qualify(pin)
                        }));
                    }
                }
            }
            evidence.reports.push(report);
        }
    }
    Ok(evidence)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetElectricalContractSourceCardinality {
    id: String,
    port: String,
    expected_sources: u32,
}

impl SetElectricalContractSourceCardinality {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let contract = board
            .schematic
            .electrical_contracts
            .get_mut(&self.id)
            .ok_or_else(|| format!("unknown electrical contract {}", self.id))?;
        if !contract.required_ports.contains_key(&self.port) {
            return Err(format!(
                "source cardinality requires a declared contract port {}",
                self.port
            )
            .into());
        }
        contract
            .expected_sources
            .insert(self.port, self.expected_sources);
        Ok(())
    }
}

type Drivers<'a> = BTreeMap<&'a str, std::collections::BTreeSet<String>>;

fn drivers_by_net<'a>(
    board: &Board,
    pins: &'a [super::ExpandedTemplatePin],
) -> Result<Drivers<'a>> {
    let (virtual_board, _) = super::erc::expanded_symbol_board(board)?;
    let mut drivers = Drivers::new();
    for pin in pins {
        let (_, number) = pin
            .pin
            .split_once('.')
            .ok_or("template pin requires REFERENCE.PIN")?;
        let symbol = super::symbols::get(&virtual_board, &pin.reference)?;
        let pin_kind = symbol
            .definition
            .pins
            .iter()
            .find(|candidate| candidate.number == number)
            .ok_or_else(|| format!("unknown template pin {}", pin.pin))?
            .kind;
        if super::erc::drives_net(pin_kind) {
            drivers
                .entry(&pin.net)
                .or_default()
                .insert(format!("{}/{}", pin.path, pin.pin));
        }
    }
    Ok(drivers)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetElectricalContractAliases {
    id: String,
    aliases: Vec<AliasDeclaration>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AliasDeclaration {
    from: String,
    to: String,
}

impl SetElectricalContractAliases {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let schematic = &mut board.schematic;
        let contract = schematic
            .electrical_contracts
            .get_mut(&self.id)
            .ok_or_else(|| format!("unknown electrical contract {}", self.id))?;
        let mut aliases = std::collections::BTreeSet::new();
        for alias in self.aliases {
            validate_alias(
                &schematic.templates[&contract.template],
                &alias.from,
                &alias.to,
            )?;
            let pair = if alias.from < alias.to {
                (alias.from, alias.to)
            } else {
                (alias.to, alias.from)
            };
            if !aliases.insert(pair) {
                return Err(
                    format!("duplicate net alias on electrical contract {}", self.id).into(),
                );
            }
        }
        contract.aliases = aliases;
        Ok(())
    }
}

fn validate_alias(template: &super::templates::SheetTemplate, from: &str, to: &str) -> Result<()> {
    if !template.ports.contains_key(from) || !template.ports.contains_key(to) {
        return Err(
            format!("electrical alias refers to unknown boundary ports {from} or {to}").into(),
        );
    }
    if from == to || template.ports[from].net == template.ports[to].net {
        return Err("electrical alias requires two distinct local nets".into());
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetElectricalContractOptionalPorts {
    id: String,
    instance: String,
    ports: std::collections::BTreeSet<String>,
}

impl SetElectricalContractOptionalPorts {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let schematic = &mut board.schematic;
        let contract = schematic
            .electrical_contracts
            .get(&self.id)
            .ok_or_else(|| format!("unknown electrical contract {}", self.id))?;
        let instances: Instances<'_> = schematic
            .expand_template_instances()?
            .into_iter()
            .map(|(path, template)| (String::from(path), template))
            .collect();
        validate_optional_ports(contract, &instances, &self.instance, &self.ports)?;
        let contract = schematic
            .electrical_contracts
            .get_mut(&self.id)
            .expect("known contract");
        if self.ports.is_empty() {
            contract.optional_ports.remove(&self.instance);
        } else {
            contract.optional_ports.insert(self.instance, self.ports);
        }
        Ok(())
    }
}

fn validate_optional_ports(
    contract: &Contract,
    instances: &Instances<'_>,
    instance: &str,
    ports: &std::collections::BTreeSet<String>,
) -> Result<()> {
    if instances.get(instance).copied() != Some(contract.template.as_str()) {
        return Err(format!("unknown optional-port contract instance {instance}").into());
    }
    if let Some(port) = ports
        .iter()
        .find(|port| !contract.required_ports.contains_key(*port))
    {
        return Err(format!("unknown optional contract port {instance}/{port}").into());
    }
    Ok(())
}

type Instances<'a> = BTreeMap<String, &'a str>;

fn parent_template_binding<'a>(
    schematic: &'a Schematic,
    instances: &Instances<'_>,
    child_path: &str,
) -> Option<&'a BTreeMap<String, String>> {
    let (parent, child) = child_path.rsplit_once('/')?;
    let template = instances.get(parent)?;
    schematic.templates[*template]
        .child_port_bindings
        .get(child)
}

struct ChildPort<'a> {
    path: &'a str,
    port: &'a str,
    local_net: &'a str,
}

type InterfaceEdges<'a> = BTreeMap<(String, String), Vec<ChildPort<'a>>>;

fn interface_edges<'a>(
    schematic: &'a Schematic,
    instances: &'a Instances<'_>,
) -> InterfaceEdges<'a> {
    let mut edges = InterfaceEdges::new();
    for (path, template) in instances {
        let Some((parent, _)) = path.rsplit_once('/') else {
            continue;
        };
        let Some(bindings) = parent_template_binding(schematic, instances, path) else {
            continue;
        };
        for (port, parent_net) in bindings {
            let child_net = &schematic.templates[*template].ports[port].net;
            edges
                .entry((parent.to_owned(), parent_net.clone()))
                .or_default()
                .push(ChildPort {
                    path,
                    port,
                    local_net: child_net,
                });
        }
    }
    edges
}

fn inherit_contract_ports(
    schematic: &Schematic,
    contract: &Contract,
    instance_paths: &[String],
    edges: &InterfaceEdges<'_>,
) -> Vec<Value> {
    let template = &schematic.templates[&contract.template];
    let mut inherited = Vec::new();
    for instance in instance_paths {
        for (port, role) in &contract.required_ports {
            let role = contract
                .instance_ports
                .get(instance)
                .and_then(|ports| ports.get(port))
                .unwrap_or(role);
            let origin = format!("{instance}/{port}");
            let mut pending = std::collections::VecDeque::from([(
                instance.clone(),
                template.ports[port].net.clone(),
            )]);
            let mut expanded = std::collections::BTreeSet::new();
            while let Some(source) = pending.pop_front() {
                if !expanded.insert(source.clone()) {
                    continue;
                }
                if let Some(children) = edges.get(&source) {
                    for child in children {
                        inherited.push(json!({
                            "port_path":format!("{}/{}",child.path,child.port),
                            "origin_port":origin,"role":role,
                        }));
                        pending.push_back((child.path.to_owned(), child.local_net.to_owned()));
                    }
                }
            }
        }
    }
    inherited
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetElectricalContractInstancePorts {
    id: String,
    instance: String,
    ports: Vec<RequiredPort>,
}

impl SetElectricalContractInstancePorts {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let schematic = &mut board.schematic;
        let template = schematic
            .electrical_contracts
            .get(&self.id)
            .ok_or_else(|| format!("unknown electrical contract {}", self.id))?
            .template
            .clone();
        let instance_template = schematic
            .expand_template_instances()?
            .into_iter()
            .find(|(path, _)| String::from(path.clone()) == self.instance)
            .map(|(_, template)| template)
            .ok_or_else(|| format!("unknown sheet instance {}", self.instance))?;
        if instance_template != template {
            return Err(format!(
                "sheet instance {} does not use contract template {}",
                self.instance, template
            )
            .into());
        }
        let contract = schematic.electrical_contracts.get_mut(&self.id).unwrap();
        let mut ports = BTreeMap::new();
        for entry in self.ports {
            if !contract.required_ports.contains_key(&entry.port) {
                return Err(format!(
                    "port {} is not declared by electrical contract {}",
                    entry.port, self.id
                )
                .into());
            }
            if ports.insert(entry.port.clone(), entry.role).is_some() {
                return Err(format!(
                    "duplicate required port {} on instance {}",
                    entry.port, self.instance
                )
                .into());
            }
        }
        contract.instance_ports.insert(self.instance, ports);
        Ok(())
    }
}

fn board_membership_evidence(
    schematic: &Schematic,
    contract: &Contract,
    instances: &[String],
    canonical_nets: &BTreeMap<String, String>,
    pins: &[super::ExpandedTemplatePin],
    board_nets: &BTreeMap<String, String>,
    net_by_pad: &BTreeMap<&str, &str>,
) -> MembershipEvidence {
    let template = &schematic.templates[&contract.template];
    let mut evidence = MembershipEvidence {
        reports: Vec::new(),
        findings: Vec::new(),
    };
    for instance in instances {
        for port in contract.required_ports.keys() {
            let local_net = format!("{instance}/{}", template.ports[port].net);
            let schematic_net = canonical_nets.get(&local_net).unwrap_or(&local_net);
            let Some(projected) = schematic.projected_net_name(schematic_net) else {
                continue;
            };
            let expected = board_nets.get(projected).map_or(projected, String::as_str);
            for pin in pins
                .iter()
                .filter(|pin| &pin.path == instance && &pin.net == schematic_net)
            {
                let board_path = format!("{}.{}", pin.reference, pin.pad);
                let actual = net_by_pad.get(board_path.as_str()).copied();
                let mut row = json!({
                    "port_path":format!("{instance}/{port}"),
                    "schematic_path":format!("{instance}/{}", pin.pin),
                    "board_path":board_path,"schematic_net":schematic_net,
                    "expected_board_net":expected,"actual_board_net":actual
                });
                evidence.reports.push(row.clone());
                if actual != Some(expected) {
                    row["kind"] = json!("board_net_mismatch");
                    evidence.findings.push(row);
                }
            }
        }
    }
    evidence
}

fn contract_board_paths(contracts: &[Value]) -> BTreeMap<String, Vec<Value>> {
    let mut declarations: BTreeMap<String, Vec<(&Value, &Value)>> = BTreeMap::new();
    let mut members: BTreeMap<(&str, &str), &Value> = BTreeMap::new();
    for contract in contracts {
        for row in contract["resolved_requirements"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let instance = row["instance_path"].as_str().expect("resolved instance");
            let port = row["port"].as_str().expect("resolved port");
            declarations
                .entry(format!("{instance}/{port}"))
                .or_default()
                .push((&contract["id"], row));
        }
        for member in contract["board_membership"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let board_path = member["board_path"].as_str().expect("resolved board pad");
            let port_path = member["port_path"]
                .as_str()
                .expect("resolved contract port");
            members.entry((board_path, port_path)).or_insert(member);
        }
    }
    let mut paths: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for ((board_path, port_path), member) in members {
        for (contract, requirement) in declarations.get(port_path).into_iter().flatten() {
            paths.entry(board_path.to_owned()).or_default().push(json!({
                "contract_id":contract,"port_path":port_path,
                "declaration":requirement["declaration"],"inherited":requirement["inherited"],
                "schematic_path":member["schematic_path"],"schematic_net":member["schematic_net"],
                "expected_board_net":member["expected_board_net"],"actual_board_net":member["actual_board_net"]
            }));
        }
    }
    paths
}

fn contract_coverage(contracts: &[Value], conflicts: &[Value]) -> Value {
    let mut counts = BTreeMap::from([
        ("required", 0),
        ("satisfied", 0),
        ("excepted", 0),
        ("unbound", 0),
        ("failed", 0),
    ]);
    let mut rows = Vec::new();
    for contract in contracts {
        let mut ports = std::collections::BTreeSet::new();
        for requirement in contract["resolved_requirements"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let instance = requirement["instance_path"]
                .as_str()
                .expect("resolved instance");
            let port = requirement["port"].as_str().expect("resolved port");
            if !ports.insert((instance, port)) {
                continue;
            }
            let path = format!("{instance}/{port}");
            let applies = |finding: &Value| {
                [
                    "port_path",
                    "child_port_path",
                    "parent_port_path",
                    "first_port_path",
                    "second_port_path",
                    "mate_port_path",
                ]
                .iter()
                .any(|field| finding[*field] == path)
            };
            let active = contract["findings"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|finding| applies(finding));
            let unbound = active.clone().any(|finding| {
                matches!(
                    finding["kind"].as_str(),
                    Some("unmapped_boundary_port" | "unbound_physical_pin")
                )
            });
            let role_conflict = conflicts.iter().any(|finding| {
                applies(finding)
                    && (finding["child"]["contract_id"] == contract["id"]
                        || finding["ancestor"]["contract_id"] == contract["id"])
            });
            let failed = active.count() > 0 || role_conflict;
            let optional = contract["optional_ports"][instance]
                .as_array()
                .is_some_and(|optional| optional.iter().any(|candidate| candidate == port))
                && !contract["interface_bindings"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(applies);
            let excepted = optional
                || contract["excepted"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|exception| applies(&exception["finding"]));
            let status = if unbound {
                "unbound"
            } else if failed {
                "failed"
            } else if excepted {
                "excepted"
            } else {
                "satisfied"
            };
            *counts.get_mut(status).expect("known coverage bucket") += 1;
            *counts
                .get_mut("required")
                .expect("required coverage bucket") += 1;
            rows.push(
                json!({"contract_id":contract["id"],"port_path":path,"status":status,
                "declaration":requirement["declaration"]}),
            );
        }
    }
    json!({"counts":counts,"ports":rows})
}

fn contract_recovery_hints(contracts: &[Value], conflicts: &[Value]) -> Vec<Value> {
    let mut hints = Vec::new();
    for contract in contracts {
        for finding in contract["findings"].as_array().into_iter().flatten() {
            match finding["kind"].as_str() {
                Some("unmapped_boundary_port") => hints.push(json!({
                    "contract_id":contract["id"],"finding_kind":finding["kind"],
                    "object_path":finding["port_path"],"action":"bind_child_port",
                    "message":"Bind the child port to its intended parent net in the parent template."
                })),
                Some("board_net_mismatch") => hints.push(json!({
                    "contract_id":contract["id"],"finding_kind":finding["kind"],
                    "object_path":finding["board_path"],"schematic_path":finding["schematic_path"],
                    "action":"reconcile_board_pad_net","expected_board_net":finding["expected_board_net"],
                    "message":"Check the physical pad and reconcile its board net with the schematic assignment."
                })),
                _ => {}
            }
        }
    }
    for conflict in conflicts {
        hints.push(json!({
            "contract_id":conflict["child"]["contract_id"],"finding_kind":conflict["kind"],
            "object_path":conflict["port_path"],"action":"reconcile_contract_roles",
            "ancestor":conflict["ancestor"],"child":conflict["child"],
            "message":"Review the ancestor and child declarations and correct the conflicting port role."
        }));
    }
    hints
}

fn inherited_conflicts(contracts: &[Value]) -> Vec<Value> {
    let mut by_port = BTreeMap::<(&str, &str), Vec<&Value>>::new();
    for contract in contracts {
        for rule in contract["resolved_requirements"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let path = rule["instance_path"]
                .as_str()
                .expect("resolved instance path");
            let port = rule["port"].as_str().expect("resolved port");
            by_port.entry((path, port)).or_default().push(rule);
        }
    }

    let mut conflicts = Vec::new();
    for ((path, port), rules) in by_port {
        for ancestor in rules.iter().copied().filter(|row| row["inherited"] == true) {
            for child in rules
                .iter()
                .copied()
                .filter(|row| row["inherited"] == false)
            {
                if matches!(
                    (ancestor["role"].as_str(), child["role"].as_str()),
                    (Some("source"), Some("destination")) | (Some("destination"), Some("source"))
                ) {
                    conflicts.push(json!({
                        "kind":"inherited_role_conflict","port_path":format!("{path}/{port}"),
                        "ancestor":ancestor["declaration"],"ancestor_role":ancestor["role"],
                        "child":child["declaration"],"child_role":child["role"],
                    }));
                }
            }
        }
    }
    conflicts
}

impl Schematic {
    pub(super) fn union_electrical_aliases(
        &self,
        template_id: &str,
        path: &str,
        groups: &mut BTreeMap<String, String>,
    ) {
        let template = &self.templates[template_id];
        for contract in self
            .electrical_contracts
            .values()
            .filter(|contract| contract.template == template_id)
        {
            for (left, right) in &contract.aliases {
                if let (Some(left), Some(right)) =
                    (template.ports.get(left), template.ports.get(right))
                {
                    super::union_net_names(
                        groups,
                        &format!("{path}/{}", left.net),
                        &format!("{path}/{}", right.net),
                    );
                }
            }
        }
    }

    /// Propose declarations only from explicit native template port roles.
    pub(crate) fn electrical_contract_migration(&self) -> Value {
        let mut proposals = Vec::new();
        let mut conflicts = Vec::new();
        for (template_id, template) in &self.templates {
            if self
                .electrical_contracts
                .values()
                .any(|contract| contract.template == *template_id)
            {
                continue;
            }
            let ports: Vec<_> = template
                .ports
                .iter()
                .filter_map(|(name, port)| {
                    Some(json!({
                        "port":name,"role":port.role?,"net":port.net,
                        "source_path":format!("templates/{template_id}/ports/{name}")
                    }))
                })
                .collect();
            if ports.is_empty() {
                continue;
            }
            if let Some(occupied) = self.electrical_contracts.get(template_id) {
                conflicts.push(json!({
                    "kind":"contract_id_in_use","contract_id":template_id,
                    "existing_template":occupied.template,"requested_template":template_id
                }));
                continue;
            }
            proposals.push(json!({"id":template_id,"template":template_id,"ports":ports}));
        }
        json!({"proposals":proposals,"conflicts":conflicts})
    }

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
            for (from, to) in &contract.aliases {
                validate_alias(&self.templates[&contract.template], from, to)?;
            }
            if contract.pairs.len() > MAX_CONTRACT_PAIRS {
                return Err(
                    format!("electrical contract pair limit is {MAX_CONTRACT_PAIRS}").into(),
                );
            }
            for (first, second) in &contract.pairs {
                if first == second
                    || !contract.required_ports.contains_key(first)
                    || !contract.required_ports.contains_key(second)
                {
                    return Err(format!(
                        "invalid required-port pair {first}/{second} on contract {name}"
                    )
                    .into());
                }
            }
            for port in contract.expected_sources.keys() {
                if !contract.required_ports.contains_key(port) {
                    return Err(format!(
                        "source cardinality requires a declared contract port {port} on {name}"
                    )
                    .into());
                }
            }
            for port in contract.required_ports.keys() {
                if !self.templates[&contract.template].ports.contains_key(port) {
                    return Err(
                        format!("unknown port {port} for electrical contract {name}").into(),
                    );
                }
            }
            let instances: Instances<'_> = self
                .expand_template_instances()?
                .into_iter()
                .map(|(path, template)| (String::from(path), template))
                .collect();
            for (instance, ports) in &contract.optional_ports {
                validate_optional_ports(contract, &instances, instance, ports)?;
            }
            for (instance, ports) in &contract.instance_ports {
                if instances.get(instance).copied() != Some(contract.template.as_str()) {
                    return Err(format!("unknown contract instance {instance} for {name}").into());
                }
                for port in ports.keys() {
                    if !contract.required_ports.contains_key(port) {
                        return Err(format!(
                            "port {port} is not declared by electrical contract {name}"
                        )
                        .into());
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn validate_electrical_memberships(&self, board: &Board) -> Result<()> {
        for contract in self.electrical_contracts.values() {
            for (port, membership) in &contract.membership {
                validate_membership(self, board, contract, port, membership)?;
            }
        }
        Ok(())
    }

    pub(crate) fn electrical_contracts_report(
        &self,
        board: &Board,
        revision: u64,
    ) -> Result<Value> {
        let expansion = self.expand_template_instances_counted()?;
        let instances: Instances<'_> = expansion
            .instances
            .iter()
            .map(|(path, template)| (String::from(path.clone()), *template))
            .collect();
        let mut paths = BTreeMap::<&str, Vec<String>>::new();
        for (path, template) in &instances {
            paths.entry(template).or_default().push(path.clone());
        }
        let canonical_nets = if self.has_electrical_contracts() {
            self.resolved_template_nets_for(&expansion.instances)
        } else {
            BTreeMap::new()
        };
        let board_nets = if self.has_template_projection() && self.has_electrical_contracts() {
            board.resolved_net_names()
        } else {
            BTreeMap::new()
        };
        let net_by_pad: BTreeMap<_, _> =
            if self.has_template_projection() && self.has_electrical_contracts() {
                board
                    .nets
                    .iter()
                    .flat_map(|(net, pads)| {
                        let identity = board_nets.get(net).unwrap_or(net);
                        pads.iter()
                            .map(move |pad| (pad.as_str(), identity.as_str()))
                    })
                    .collect()
            } else {
                BTreeMap::new()
            };
        let pins = if self.electrical_contracts.values().any(|contract| {
            !contract.membership.is_empty()
                || !contract.expected_sources.is_empty()
                || (self.has_template_projection() && !contract.required_ports.is_empty())
        }) {
            self.expanded_template_pins_for(board, &expansion.instances, &canonical_nets)?
        } else {
            Vec::new()
        };
        let drivers = if self
            .electrical_contracts
            .values()
            .any(|contract| !contract.expected_sources.is_empty())
        {
            drivers_by_net(board, &pins)?
        } else {
            Drivers::new()
        };
        let edges = interface_edges(self, &instances);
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
                    if !contract.instance_ports.is_empty() {
                        result["instance_overrides"] = json!(contract.instance_ports);
                    }
                    let mut findings = Vec::new();
                    for instance in instance_paths {
                        let overrides = contract.instance_ports.get(instance);
                        for (port, role) in &contract.required_ports {
                            if overrides.and_then(|ports| ports.get(port)).unwrap_or(role).is_none() {
                                findings.push(json!({"kind":"missing_boundary_role","port_path":format!("{instance}/{port}")}));
                            }
                        }
                    }
                    let mut bindings = Vec::new();
                    for instance in instance_paths {
                        let Some((parent,_)) = instance.rsplit_once('/') else { continue };
                        if !instances.contains_key(parent) { continue; }
                        let mapping = parent_template_binding(self, &instances, instance);
                        for port in contract.required_ports.keys() {
                            let port_path = format!("{instance}/{port}");
                            if let Some(net) = mapping.and_then(|mapping| mapping.get(port)) {
                                let parent_net = format!("{parent}/{net}");
                                let canonical_net = canonical_nets.get(&parent_net).unwrap_or(&parent_net);
                                bindings.push(json!({"port_path":port_path,"parent_net":parent_net,"canonical_net":canonical_net}));
                                let child_template = &self.templates[instances[instance]];
                                let parent_template = &self.templates[instances[parent]];
                                let child_direction = child_template.ports[port].direction;
                                let parent_boundary = parent_template.ports.iter()
                                    .find(|(_, boundary)| boundary.net == *net);
                                if let Some((parent_port, boundary)) = parent_boundary
                                    && matches!((boundary.direction,child_direction),(PortDirection::Output,PortDirection::Input))
                                {
                                    findings.push(json!({
                                        "kind":"boundary_direction_mismatch",
                                        "parent_port_path":format!("{parent}/{parent_port}"),
                                        "child_port_path":port_path,
                                        "parent_direction":boundary.direction,
                                        "child_direction":child_direction,
                                    }));
                                }
                            } else if !contract.optional_ports.get(instance).is_some_and(|ports| ports.contains(port)) {
                                findings.push(json!({"kind":"unmapped_boundary_port","port_path":port_path}));
                            }
                        }
                    }
                    if !contract.optional_ports.is_empty() {
                        result["optional_ports"] = json!(contract.optional_ports);
                    }
                    result["interface_bindings"] = json!(bindings);
                    if !contract.pairs.is_empty() {
                        let mut pair_rows = Vec::new();
                        for instance in instance_paths {
                            let Some((parent, _)) = instance.rsplit_once('/') else { continue };
                            if !instances.contains_key(parent) { continue; }
                            let mapping = parent_template_binding(self, &instances, instance);
                            for (first, second) in &contract.pairs {
                                let first_path = format!("{instance}/{first}");
                                let second_path = format!("{instance}/{second}");
                                let first_net = mapping.and_then(|m| m.get(first)).map(|net| {
                                    let qualified = format!("{parent}/{net}");
                                    canonical_nets.get(&qualified).unwrap_or(&qualified).clone()
                                });
                                let second_net = mapping.and_then(|m| m.get(second)).map(|net| {
                                    let qualified = format!("{parent}/{net}");
                                    canonical_nets.get(&qualified).unwrap_or(&qualified).clone()
                                });
                                let status = match (&first_net, &second_net) {
                                    (Some(a), Some(b)) if a == b => "shorted",
                                    (Some(_), Some(_)) => "mapped",
                                    (Some(_), None) | (None, Some(_)) => "split",
                                    (None, None) => "unmapped",
                                };
                                pair_rows.push(json!({"first_port_path":first_path,"second_port_path":second_path,
                                    "first_net":first_net,"second_net":second_net,"status":status}));
                                match (&first_net, &second_net) {
                                    (Some(a), Some(b)) if a == b => findings.push(json!({
                                        "kind":"shorted_pair_alias","first_port_path":first_path,"second_port_path":second_path,"canonical_net":a
                                    })),
                                    (Some(_), None) => findings.push(json!({
                                        "kind":"split_pair_missing_mate","port_path":second_path,"mate_port_path":first_path
                                    })),
                                    (None, Some(_)) => findings.push(json!({
                                        "kind":"split_pair_missing_mate","port_path":first_path,"mate_port_path":second_path
                                    })),
                                    _ => {}
                                }
                            }
                        }
                        result["interface_pairs"] = json!(pair_rows);
                    }
                    let mut power_crossings = Vec::new();
                    for instance in instance_paths {
                        let Some((parent, _)) = instance.rsplit_once('/') else { continue };
                        let Some(mapping) = parent_template_binding(self, &instances, instance) else { continue };
                        let child_template = &self.templates[instances[instance]];
                        let parent_template = &self.templates[instances[parent]];
                        for (port, parent_net) in mapping {
                            if !contract.required_ports.contains_key(port) { continue; }
                            let child_domain = child_template.ports[port].voltage_domain.as_deref();
                            let Some(to_domain) = child_domain else { continue };
                            for (parent_port, boundary) in &parent_template.ports {
                                if boundary.net != *parent_net { continue; }
                                let Some(from_domain) = boundary.voltage_domain.as_deref() else { continue };
                                if from_domain == to_domain { continue; }
                                let parent_port_path = format!("{parent}/{parent_port}");
                                let child_port_path = format!("{instance}/{port}");
                                let declared = contract.power_boundaries.get(&child_port_path)
                                    .is_some_and(|boundary| boundary.from_domain == from_domain && boundary.to_domain == to_domain);
                                power_crossings.push(json!({"parent_port_path":parent_port_path,
                                    "child_port_path":child_port_path,"from_domain":from_domain,
                                    "to_domain":to_domain,"declared_boundary":declared}));
                                if !declared { findings.push(json!({"kind":"power_domain_discontinuity",
                                    "parent_port_path":parent_port_path,"child_port_path":child_port_path,
                                    "from_domain":from_domain,"to_domain":to_domain})); }
                            }
                        }
                    }
                    if !power_crossings.is_empty() { result["power_domain_crossings"] = json!(power_crossings); }
                    if !contract.power_boundaries.is_empty() { result["power_boundaries"] = json!(contract.power_boundaries); }
                    let inherited = inherit_contract_ports(self,contract,instance_paths,&edges);
                    if !inherited.is_empty() {
                        result["inherited_ports"] = json!(inherited);
                    }
                    let membership = membership_evidence(self,board,contract,instance_paths,&canonical_nets,&pins)?;
                    if !membership.reports.is_empty() {
                        result["membership"] = json!(membership.reports);
                        findings.extend(membership.findings);
                    }
                    if !contract.expected_sources.is_empty() {
                        let mut summaries = Vec::new();
                        let template = &self.templates[&contract.template];
                        let empty = std::collections::BTreeSet::new();
                        for instance in instance_paths {
                            for (port, expected) in &contract.expected_sources {
                                let local_net = format!("{instance}/{}",template.ports[port].net);
                                let net = canonical_nets.get(&local_net).unwrap_or(&local_net);
                                let sources = drivers.get(net.as_str()).unwrap_or(&empty);
                                let port_path = format!("{instance}/{port}");
                                summaries.push(json!({"port_path":port_path,"expected":expected,"sources":sources}));
                                if sources.len() != *expected as usize {
                                    findings.push(json!({"kind":"source_cardinality","port_path":port_path,
                                        "expected":expected,"actual":sources.len(),"sources":sources}));
                                }
                            }
                        }
                        result["source_cardinality"] = json!(summaries);
                    }
                    if self.has_template_projection() {
                        let checks = board_membership_evidence(self, contract, instance_paths,
                            &canonical_nets, &pins, &board_nets, &net_by_pad);
                        result["board_membership"] = json!(checks.reports);
                        findings.extend(checks.findings);
                    }
                    let mut resolved = Vec::new();
                    for instance in instance_paths {
                        for (port, role) in &contract.required_ports {
                            let effective = contract.instance_ports.get(instance)
                                .and_then(|ports| ports.get(port)).unwrap_or(role);
                            resolved.push(json!({
                                "instance_path":instance,"port":port,"role":effective,"inherited":false,
                                "declaration":{"contract_id":name,"template":contract.template,
                                    "instance_path":instance,"port":port},
                            }));
                        }
                    }
                    if let Some(inherited_rows) = result["inherited_ports"].as_array() {
                        for row in inherited_rows {
                            let (path, port) = row["port_path"].as_str().and_then(|path| path.rsplit_once('/'))
                                .expect("qualified inherited port path");
                            let (origin, declared_port) = row["origin_port"].as_str().and_then(|path| path.rsplit_once('/'))
                                .expect("qualified declaration path");
                            resolved.push(json!({
                                "instance_path":path,"port":port,"role":row["role"],"inherited":true,
                                "declaration":{"contract_id":name,"template":contract.template,
                                    "instance_path":origin,"port":declared_port},
                            }));
                        }
                    }
                    result["resolved_requirements"] = json!(resolved);
                    if !contract.board_exceptions.is_empty() {
                        let mut excepted = Vec::new();
                        let mut stale = Vec::new();
                        for (key, approval) in &contract.board_exceptions {
                            let position = findings.iter().position(|finding| approval.target.matches(finding));
                            let current_mapping = position.map(|index| exception_mapping(&findings[index]));
                            if let Some(index) = position
                                && current_mapping.is_some()
                                && current_mapping == approval.approved_mapping
                            {
                                let finding = findings.remove(index);
                                excepted.push(json!({"id":key,"reason":approval.reason,"finding":finding}));
                            } else {
                                stale.push(json!({"id":key,"target":approval.target,"reason":approval.reason,
                                    "approved_mapping":approval.approved_mapping,"current_mapping":current_mapping}));
                            }
                        }
                        result["excepted"] = json!(excepted);
                        if !stale.is_empty() {
                            result["stale_exceptions"] = json!(stale);
                        }
                    }
                    result["findings"] = json!(findings);
                }
                Ok(result)
            })
            .collect::<Result<Vec<_>>>()?;
        let conflicts = inherited_conflicts(&contracts);
        let board_paths = contract_board_paths(&contracts);
        let coverage = contract_coverage(&contracts, &conflicts);
        let recovery_hints = contract_recovery_hints(&contracts, &conflicts);
        let mut report = json!({"revision":revision,"contracts":contracts,"conflicts":conflicts});
        if !board_paths.is_empty() {
            report["board_paths"] = json!(board_paths);
        }
        report["coverage"] = coverage;
        report["expansion_metrics"] = json!({"visited_instances":expansion.visited_instances});
        if !recovery_hints.is_empty() {
            report["recovery_hints"] = json!(recovery_hints);
        }
        Ok(report)
    }
}
