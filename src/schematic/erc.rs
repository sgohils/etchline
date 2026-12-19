use super::{Kind, Sheet};
use crate::model::{Board, Result};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

pub(super) struct Checks {
    pub issues: Vec<Value>,
    unknown: Vec<String>,
    pins: BTreeMap<String, Value>,
}

pub(super) fn collect(board: &Board, sheet: &Sheet<'_>) -> Checks {
    let mut issues = Vec::new();
    let mut unknown = Vec::new();
    let mut drivers = BTreeMap::<_, Vec<_>>::new();
    let mut pins = BTreeMap::new();
    for symbol in &sheet.symbols {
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
                    json!({"pad":pin.pad,"no_connect":marked || unmapped_no_connect,"nets":[]}),
                );
                continue;
            };
            let nets = sheet.nets_for(symbol.reference, pad);
            if pin.kind == Kind::Input
                && pin.required
                && !marked
                && !nets.iter().any(|net| board.nets[*net].len() > 1)
            {
                issues.push(issue("floating_input", &endpoint));
            }
            if !nets.is_empty() {
                if marked || pin.kind == Kind::NoConnect {
                    issues.push(issue("connected_no_connect", &endpoint));
                }
                if matches!(pin.kind, Kind::Output | Kind::PowerOut) {
                    for net in nets {
                        drivers.entry(*net).or_default().push(endpoint.clone());
                    }
                }
            }
            // A one-pin net has a label but does not connect to another endpoint.
            if pin.required
                && pin.kind != Kind::Input
                && !marked
                && !nets.iter().any(|net| board.nets[*net].len() > 1)
            {
                issues.push(issue("dangling_required_pin", &endpoint));
            }
            pins.insert(endpoint, json!({"pad":pad,"no_connect":marked,"nets":nets}));
        }
    }
    for pin in &sheet.no_connects {
        if !pins.contains_key(pin) {
            issues.push(issue("unknown_no_connect_pin", pin));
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
    for (net, pins) in drivers {
        if pins.len() > 1 {
            issues.push(json!({"code":"multiple_outputs","net":net,"pins":pins}));
        }
    }
    let mut ports = BTreeMap::<&str, Vec<(&str, &super::Port)>>::new();
    for (sheet_id, entries) in &sheet.data.ports {
        for (name, port) in entries {
            ports.entry(name).or_default().push((sheet_id, port));
        }
    }
    for (name, entries) in ports.into_iter().filter(|(_, entries)| entries.len() > 1) {
        let relevant =
            sheet.id == "all" || entries.iter().any(|(sheet_id, _)| *sheet_id == sheet.id);
        if !relevant {
            continue;
        }
        let endpoints: Vec<_> = entries
            .iter()
            .map(|(sheet_id, _)| format!("{sheet_id}/{name}"))
            .collect();
        if entries.iter().any(|(_, port)| port.net != entries[0].1.net) {
            issues.push(
                json!({"code":"sheet_port_net_mismatch","port":name,"ports":endpoints,
                "nets":entries.iter().map(|(_, port)| &port.net).collect::<Vec<_>>() }),
            );
        }
        let has_input = entries
            .iter()
            .any(|(_, port)| port.direction == super::PortDirection::Input);
        let has_output = entries
            .iter()
            .any(|(_, port)| port.direction == super::PortDirection::Output);
        let all_bidirectional = entries
            .iter()
            .all(|(_, port)| port.direction == super::PortDirection::Bidirectional);
        if !all_bidirectional && !(has_input && has_output) {
            issues.push(
                json!({"code":"sheet_port_direction_mismatch","port":name,"ports":endpoints,
                "directions":entries.iter().map(|(_, port)| port.direction).collect::<Vec<_>>() }),
            );
        }
    }
    Checks {
        issues,
        unknown,
        pins,
    }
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
    } = collect(board, sheet);
    let mut result = json!({
        "revision":revision,"issues":issues,"coverage":{
            "missing_pin_types":unknown,"complete":unknown.is_empty()
        }
    });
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
        result["label_positions"] = json!(sheet.labels);
        result["no_connects"] = json!(sheet.no_connects);
        result["layout_diagnostics"] = super::svg::diagnostics(sheet);
        result["pins"] = json!(pins);
        result["nets"] = json!(board.nets);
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
