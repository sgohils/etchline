use super::{Kind, Sheet};
use crate::model::{Board, Result};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;

pub(super) struct Checks {
    pub issues: Vec<Value>,
    unknown: Vec<String>,
    pins: BTreeMap<String, Value>,
    power_roles: BTreeMap<String, Value>,
    bias_roles: BTreeMap<String, Value>,
    unit_coverage: BTreeMap<String, Value>,
}

pub(super) fn collect(board: &Board, sheet: &Sheet<'_>) -> Checks {
    let mut issues = Vec::new();
    let mut unknown = Vec::new();
    let mut drivers = BTreeMap::<_, Vec<_>>::new();
    let resolved_names = board.resolved_net_names();
    let resolved_nets = board.resolved_nets();
    let connected = |net: &str| {
        resolved_names
            .get(net)
            .and_then(|root| resolved_nets.get(root))
            .is_some_and(|pads| pads.len() > 1)
    };
    let mut power_inputs = BTreeMap::<String, Vec<String>>::new();
    let mut power_sources = BTreeMap::<String, Vec<String>>::new();
    let mut passive_ties = BTreeMap::<String, Vec<String>>::new();
    let mut pull_ups = BTreeMap::<String, Vec<String>>::new();
    let mut pull_downs = BTreeMap::<String, Vec<String>>::new();
    let mut signal_sources = BTreeSet::new();
    let mut required_inputs = Vec::<(String, Vec<String>)>::new();
    let mut pins = BTreeMap::new();
    for symbol in &sheet.symbols {
        if sheet.data.projected_reference(symbol.reference) {
            continue;
        }
        let mut mappings = BTreeMap::<_, usize>::new();
        for pad in symbol
            .definition
            .pins
            .iter()
            .filter_map(|pin| pin.pad.as_deref())
        {
            *mappings.entry(pad).or_default() += 1;
        }
        for pad in &symbol.electrical_pads {
            match mappings.get(pad.as_str()).copied().unwrap_or_default() {
                0 => issues.push(issue(
                    "unmapped_pad",
                    &format!("{}.{pad}", symbol.reference),
                )),
                1 => {}
                _ => issues.push(issue(
                    "duplicate_pad_mapping",
                    &format!("{}.{pad}", symbol.reference),
                )),
            }
        }
        for pin in &symbol.definition.pins {
            let endpoint = format!("{}.{}", symbol.reference, pin.number);
            let marked = sheet.no_connects.contains(&endpoint);
            if pin.kind == Kind::Unknown {
                unknown.push(endpoint.clone());
            }
            let Some(pad) = symbol.mapped_pad(pin) else {
                let unmapped_no_connect =
                    pin.pad.is_none() && pin.kind == Kind::NoConnect && !pin.required;
                if !unmapped_no_connect {
                    issues.push(issue("invalid_pin_mapping", &endpoint));
                }
                pins.insert(
                    endpoint,
                    json!({"pad":pin.pad,"unit":pin.unit(),"pin_number":pin.pin_number(),
                        "kind":pin.kind,"expected_function":pin.kind,
                        "no_connect":marked || unmapped_no_connect,"nets":[]}),
                );
                continue;
            };
            let nets = sheet.nets_for(symbol.reference, pad);
            if pin.kind == Kind::EnableInput && pin.required && !marked {
                required_inputs.push((
                    endpoint.clone(),
                    nets.iter()
                        .map(|net| {
                            resolved_names
                                .get(*net)
                                .map_or(*net, String::as_str)
                                .to_owned()
                        })
                        .collect(),
                ));
            }
            if matches!(pin.kind, Kind::Input | Kind::LevelShiftInput)
                && pin.required
                && !marked
                && !nets.iter().any(|net| connected(net))
            {
                issues.push(issue("floating_input", &endpoint));
            }
            if pin.kind == Kind::PowerIn {
                for net in nets {
                    let identity = resolved_names.get(*net).map_or(*net, String::as_str);
                    power_inputs
                        .entry(identity.to_owned())
                        .or_default()
                        .push(endpoint.clone());
                }
            }
            if matches!(pin.kind, Kind::PowerOut | Kind::Passive) {
                for net in nets {
                    let identity = resolved_names.get(*net).map_or(*net, String::as_str);
                    let roles = if pin.kind == Kind::PowerOut {
                        &mut power_sources
                    } else {
                        &mut passive_ties
                    };
                    roles
                        .entry(identity.to_owned())
                        .or_default()
                        .push(endpoint.clone());
                }
            }
            if matches!(
                pin.kind,
                Kind::Output
                    | Kind::Bidirectional
                    | Kind::OpenDrain
                    | Kind::PowerOut
                    | Kind::TriState
                    | Kind::LevelShiftOutput
                    | Kind::PullUp
                    | Kind::PullDown
            ) {
                signal_sources.extend(nets.iter().map(|net| {
                    resolved_names
                        .get(*net)
                        .map_or(*net, String::as_str)
                        .to_owned()
                }));
            }
            if matches!(pin.kind, Kind::PullUp | Kind::PullDown) {
                let roles = if pin.kind == Kind::PullUp {
                    &mut pull_ups
                } else {
                    &mut pull_downs
                };
                for net in nets {
                    let identity = resolved_names.get(*net).map_or(*net, String::as_str);
                    roles
                        .entry(identity.to_owned())
                        .or_default()
                        .push(endpoint.clone());
                }
            }
            if !nets.is_empty() {
                if marked || pin.kind == Kind::NoConnect {
                    issues.push(issue("connected_no_connect", &endpoint));
                }
                if drives_net(pin.kind) {
                    for net in nets {
                        let driver = if matches!(pin.kind, Kind::PowerIn | Kind::PowerOut) {
                            format!("{}.{pad}", symbol.reference)
                        } else {
                            endpoint.clone()
                        };
                        let net_drivers = drivers.entry(*net).or_default();
                        if !net_drivers.contains(&(driver.clone(), pin.kind)) {
                            net_drivers.push((driver, pin.kind));
                        }
                    }
                }
            }
            // A one-pin net has a label but does not connect to another endpoint.
            if pin.required
                && pin.kind != Kind::Input
                && !marked
                && !nets.iter().any(|net| connected(net))
            {
                issues.push(issue("dangling_required_pin", &endpoint));
            }
            pins.insert(
                endpoint,
                json!({"pad":pad,"unit":pin.unit(),"pin_number":pin.pin_number(),
                    "kind":pin.kind,"expected_function":pin.kind,
                    "no_connect":marked,"nets":nets}),
            );
        }
    }
    for pin in &sheet.no_connects {
        if !pins.contains_key(pin) {
            issues.push(issue("unknown_no_connect_pin", pin));
        }
    }
    for (endpoint, nets) in required_inputs {
        if !nets.iter().any(|net| signal_sources.contains(net)) {
            issues.push(issue("floating_input", &endpoint));
        }
    }
    for (pad, nets) in &sheet.nets {
        let belongs = pad
            .split_once('.')
            .is_some_and(|(reference, _)| sheet.symbols.iter().any(|s| s.reference == reference));
        if !belongs {
            continue;
        }
        if nets.len() > 1 {
            issues.push(json!({"code":"conflicting_pin_assignments","endpoint":pad,"nets":nets}));
        }
        if board.require_endpoint(pad, crate::parts::get).is_err() {
            issues.push(issue("unknown_net_pad", pad));
        }
    }
    for (net, drivers) in &drivers {
        let conflicting: Vec<_> = drivers
            .iter()
            .enumerate()
            .flat_map(|(index, first)| {
                drivers.iter().skip(index + 1).filter_map(move |second| {
                    let open_drain_pullup = matches!(
                        (first.1, second.1),
                        (Kind::OpenDrain, Kind::PowerOut) | (Kind::PowerOut, Kind::OpenDrain)
                    );
                    (!(first.1 == Kind::OpenDrain && second.1 == Kind::OpenDrain)
                        && !open_drain_pullup)
                        .then_some((first, second))
                })
            })
            .collect();
        if !conflicting.is_empty() {
            let pins: Vec<_> = drivers.iter().map(|(pin, _)| pin).collect();
            issues.push(json!({"code":"multiple_outputs","net":net,"pins":pins}));
            for ((first_pin, first_kind), (second_pin, second_kind)) in conflicting {
                issues.push(json!({
                    "code":"pin_direction_conflict",
                    "net":net,
                    "pins":[first_pin,second_pin],
                    "directions":[first_kind,second_kind]
                }));
            }
        }
    }
    let mut power_output_nets = BTreeSet::new();
    for symbol in super::symbols::all(board) {
        for pin in symbol
            .definition
            .pins
            .iter()
            .filter(|pin| pin.kind == Kind::PowerOut)
        {
            let Some(pad) = symbol.mapped_pad(pin) else {
                continue;
            };
            let endpoint = format!("{}.{pad}", symbol.reference);
            for (net, pads) in &board.nets {
                if pads.contains(&endpoint) {
                    power_output_nets.insert(
                        resolved_names
                            .get(net)
                            .cloned()
                            .unwrap_or_else(|| net.clone()),
                    );
                }
            }
        }
    }
    let power_flag_groups: BTreeSet<_> = sheet
        .data
        .power_flags
        .iter()
        .map(|net| {
            resolved_names
                .get(net)
                .cloned()
                .unwrap_or_else(|| net.clone())
        })
        .collect();
    let role_nets: BTreeSet<_> = power_sources
        .keys()
        .chain(power_inputs.keys())
        .chain(passive_ties.keys())
        .chain(power_flag_groups.iter())
        .cloned()
        .collect();
    let power_roles = role_nets
        .into_iter()
        .map(|net| {
            let sources = power_sources.get(&net).cloned().unwrap_or_default();
            let sinks = power_inputs.get(&net).cloned().unwrap_or_default();
            let ties = passive_ties.get(&net).cloned().unwrap_or_default();
            let power_flag = power_flag_groups.contains(&net);
            let powered = !sources.is_empty() || power_flag;
            (
                net,
                json!({"sources":sources,"sinks":sinks,"passive_ties":ties,
                    "power_flag":power_flag,"powered":powered}),
            )
        })
        .collect();
    let bias_nets: BTreeSet<_> = pull_ups.keys().chain(pull_downs.keys()).cloned().collect();
    let bias_roles = bias_nets
        .into_iter()
        .map(|net| {
            let pull_up = pull_ups.get(&net).cloned().unwrap_or_default();
            let pull_down = pull_downs.get(&net).cloned().unwrap_or_default();
            (net, json!({"pull_up":pull_up,"pull_down":pull_down}))
        })
        .collect();
    let unit_coverage = sheet
        .symbols
        .iter()
        .map(|symbol| {
            let mut units = BTreeMap::<String, Vec<Value>>::new();
            for pin in &symbol.definition.pins {
                units.entry(pin.unit().to_owned()).or_default().push(json!({
                    "number":pin.pin_number(),"pad":pin.pad,"kind":pin.kind
                }));
            }
            (symbol.reference.to_owned(), json!(units))
        })
        .collect();
    for (net, pins) in power_inputs {
        if !power_output_nets.contains(&net) && !power_flag_groups.contains(&net) {
            issues.push(json!({"code":"unpowered_power_input","net":net,"pins":pins}));
        }
    }
    for (child, ports) in &sheet.data.ports {
        let parent = sheet
            .data
            .sheet_parents
            .get(child)
            .map_or("root", String::as_str);
        if child == "root" {
            continue;
        }
        if sheet.id != "all" && sheet.id != child.as_str() && sheet.id != parent {
            continue;
        }
        for (name, port) in ports {
            let Some(parent_port) = sheet
                .data
                .ports
                .get(parent)
                .and_then(|parent_ports| parent_ports.get(name))
            else {
                issues.push(json!({"code":"missing_parent_port","sheet":child,
                    "parent":parent,"port":name}));
                continue;
            };
            if parent_port.net != port.net
                && !sheet.data.bindings.contains(&super::PortBinding {
                    child_sheet: child.clone(),
                    port_name: name.clone(),
                })
            {
                issues.push(json!({"code":"sheet_port_net_mismatch","parent":parent,
                    "sheet":child,"port":name,"parent_net":parent_port.net,"net":port.net}));
            }
            if let (Some(parent_domain), Some(child_domain)) =
                (&parent_port.voltage_domain, &port.voltage_domain)
                && parent_domain != child_domain
            {
                issues.push(json!({
                    "code":"voltage_domain_mismatch",
                    "parent_instance":parent,
                    "child_instance":child,
                    "parent_port":format!("{parent}/{name}"),
                    "child_port":format!("{child}/{name}"),
                    "parent_domain":parent_domain,
                    "child_domain":child_domain
                }));
            }
            let directions_match = matches!(
                (parent_port.direction, port.direction),
                (super::PortDirection::Input, super::PortDirection::Output)
                    | (super::PortDirection::Output, super::PortDirection::Input)
                    | (
                        super::PortDirection::Bidirectional,
                        super::PortDirection::Bidirectional
                    )
            );
            if !directions_match {
                issues.push(
                    json!({"code":"sheet_port_direction_mismatch","parent":parent,
                    "sheet":child,"port":name,"parent_direction":parent_port.direction,
                    "direction":port.direction}),
                );
            }
        }
    }
    for (reference, boundary) in &sheet.data.level_shifters {
        let Some(symbol) = sheet
            .symbols
            .iter()
            .find(|symbol| symbol.reference == reference)
        else {
            continue;
        };
        let domain_for = |pin_number: &str| {
            let pin = symbol
                .definition
                .pins
                .iter()
                .find(|pin| pin.number == pin_number)?;
            let pad = symbol.mapped_pad(pin)?;
            let nets = sheet.nets_for(reference, pad);
            let roots: BTreeSet<_> = nets
                .iter()
                .map(|net| resolved_names.get(*net).map_or(*net, String::as_str))
                .collect();
            let domains: BTreeSet<_> = sheet
                .data
                .ports
                .values()
                .flat_map(BTreeMap::values)
                .filter(|port| {
                    let root = resolved_names
                        .get(&port.net)
                        .map_or(port.net.as_str(), String::as_str);
                    roots.contains(root)
                })
                .filter_map(|port| port.voltage_domain.as_deref())
                .collect();
            (domains.len() == 1).then(|| *domains.first().unwrap())
        };
        let actual_from = domain_for(&boundary.input_pin);
        let actual_to = domain_for(&boundary.output_pin);
        let expected_matches = actual_from == Some(boundary.from_domain.as_str())
            && actual_to == Some(boundary.to_domain.as_str());
        if !expected_matches {
            let reversed = actual_from == Some(boundary.to_domain.as_str())
                && actual_to == Some(boundary.from_domain.as_str());
            issues.push(json!({
                "code":if reversed {"reversed_level_shifter"} else {"level_shifter_domain_mismatch"},
                "instance":reference,
                "input_pin":format!("{reference}.{}",boundary.input_pin),
                "output_pin":format!("{reference}.{}",boundary.output_pin),
                "declared_from":boundary.from_domain,
                "declared_to":boundary.to_domain,
                "actual_from":actual_from,
                "actual_to":actual_to
            }));
        }
    }
    if sheet.id == "all" && sheet.data.has_template_instances() {
        match expanded_issues(board) {
            Ok(expanded) => issues.extend(expanded),
            Err(error) => {
                issues.push(json!({"code":"template_expansion","message":error.to_string()}))
            }
        }
    }
    Checks {
        issues,
        unknown,
        pins,
        power_roles,
        bias_roles,
        unit_coverage,
    }
}

type TemplateOrigins = BTreeMap<String, (String, String)>;

pub(super) fn expanded_symbol_board(board: &Board) -> Result<(Board, TemplateOrigins)> {
    use crate::model::PartRef;
    let mut virtual_board = board.clone();
    virtual_board.schematic = super::Schematic::default();
    virtual_board.components.clear();
    virtual_board.unplaced.clear();
    virtual_board.nets.clear();
    let mut origins = BTreeMap::new();
    for symbol in board.schematic.expanded_template_symbols()? {
        let reference = board
            .schematic
            .template_reference(&symbol.path, &symbol.local_ref)
            .ok_or_else(|| format!("no reference for {}/{}", symbol.path, symbol.local_ref))?;
        origins.insert(reference.to_owned(), (symbol.path, symbol.local_ref));
        virtual_board.unplaced.insert(
            reference.to_owned(),
            PartRef {
                part: symbol.part,
                library_revision: symbol.library_revision,
            },
        );
    }
    Ok((virtual_board, origins))
}

fn expanded_issues(board: &Board) -> Result<Vec<Value>> {
    let (mut virtual_board, origins) = expanded_symbol_board(board)?;
    for pin in board.schematic.expanded_template_pins(board)? {
        virtual_board
            .nets
            .entry(pin.net)
            .or_default()
            .insert(format!("{}.{}", pin.reference, pin.pad));
    }
    let mut issues = collect(&virtual_board, &Sheet::new(&virtual_board)).issues;
    let qualified = |endpoint: &str| {
        let (reference, pin) = endpoint.split_once('.')?;
        let (path, local) = origins.get(reference)?;
        Some((path.clone(), format!("{path}/{local}.{pin}")))
    };
    for issue in &mut issues {
        if let Some((path, endpoint)) = issue["endpoint"].as_str().and_then(qualified) {
            issue["instance"] = json!(path);
            issue["endpoint"] = json!(endpoint);
            issue["source_path"] = json!(endpoint);
        }
        if let Some(pins) = issue.get_mut("pins").and_then(Value::as_array_mut) {
            let mut source_paths = Vec::new();
            for pin in pins {
                if let Some((_, endpoint)) = pin.as_str().and_then(qualified) {
                    *pin = json!(endpoint);
                    source_paths.push(endpoint);
                }
            }
            if !source_paths.is_empty() {
                issue["source_paths"] = json!(source_paths);
            }
        }
    }
    Ok(issues)
}

pub(super) fn report(
    board: &Board,
    sheet: &Sheet<'_>,
    revision: u64,
    view: &str,
    path: &Path,
) -> Result<(usize, usize)> {
    let Checks {
        issues,
        unknown,
        pins,
        power_roles,
        bias_roles,
        unit_coverage,
    } = collect(board, sheet);
    let mut waived = Vec::new();
    let mut visible = Vec::new();
    let mut stale_waivers = Vec::new();
    let mut seen_waivers = BTreeSet::new();
    for mut finding in issues {
        let base_key = format!(
            "{}\0{}",
            finding["code"].as_str().unwrap_or_default(),
            finding["endpoint"].as_str().unwrap_or_default()
        );
        let scoped_key = format!("{base_key}\0{}", sheet.id);
        let global_key = format!("{base_key}\0");
        let matched_key = board
            .schematic
            .erc_waivers
            .contains_key(&scoped_key)
            .then_some(scoped_key)
            .or_else(|| {
                board
                    .schematic
                    .erc_waivers
                    .contains_key(&global_key)
                    .then_some(global_key)
            });
        if let Some(key) = matched_key
            && let Some(waiver) = board.schematic.erc_waivers.get(&key)
        {
            seen_waivers.insert(key.clone());
            let fingerprint = serde_json::to_string(&finding)?;
            if fingerprint == waiver.fingerprint {
                finding["waiver_reason"] = json!(waiver.reason);
                waived.push(finding);
            } else {
                stale_waivers.push(
                    json!({"code":finding["code"],"endpoint":finding["endpoint"],
                    "reason":waiver.reason,"current_finding":finding}),
                );
                visible.push(finding);
            }
        } else {
            visible.push(finding);
        }
    }
    for (key, waiver) in &board.schematic.erc_waivers {
        if waiver
            .scope
            .as_ref()
            .is_some_and(|scope| scope != &sheet.id)
        {
            continue;
        }
        if !seen_waivers.contains(key) {
            let mut parts = key.split('\0');
            let code = parts.next().unwrap_or_default();
            let endpoint = parts.next().unwrap_or_default();
            stale_waivers.push(
                json!({"code":code,"endpoint":endpoint,"reason":waiver.reason,
                "detail":"waived finding no longer exists at this endpoint"}),
            );
        }
    }
    let issues = visible;
    let mut result = json!({
        "revision":revision,"issues":issues,"coverage":{
            "missing_pin_types":unknown,"complete":unknown.is_empty()
        },"pins":pins,"unit_coverage":unit_coverage,"net_groups":board.resolved_nets(),
        "power_roles":power_roles,"bias_roles":bias_roles
    });
    result["waived_findings"] = json!(waived);
    result["stale_waivers"] = json!(stale_waivers);
    if view == "schematic" {
        result["symbols"] = json!(sheet.symbols);
        result["layout"] = json!(sheet.layout);
        result["selected_sheet"] = json!(sheet.id);
        result["sheets"] = json!({
            "root":{"name":"Root"},
            "saved":sheet.data.sheets,
            "parents":sheet.data.sheet_parents,
            "symbol_ownership":sheet.data.symbol_sheets
        });
        result["ports"] = if sheet.id == "all" {
            json!(sheet.data.ports)
        } else {
            json!({sheet.id.clone():sheet.data.ports.get(&sheet.id).cloned().unwrap_or_default()})
        };
        result["power_flags"] = json!(sheet.data.power_flags);
        result["label_positions"] = json!(sheet.labels);
        result["no_connects"] = json!(sheet.no_connects);
        result["layout_diagnostics"] = super::svg::diagnostics(sheet);
        result["nets"] = json!(board.nets);
        result["net_groups"] = json!(board.resolved_nets());
    }
    crate::project::publish_atomic(path, |out| {
        serde_json::to_writer_pretty(&mut *out, &result)?;
        writeln!(out)?;
        Ok(())
    })?;
    Ok((issues.len(), unknown.len()))
}

fn issue(code: &str, endpoint: &str) -> Value {
    json!({"code":code,"endpoint":endpoint})
}

pub(super) fn drives_net(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Output
            | Kind::Bidirectional
            | Kind::OpenDrain
            | Kind::PowerOut
            | Kind::LevelShiftOutput
            | Kind::TriState
    )
}
