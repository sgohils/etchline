use super::Schematic;
use crate::model::{Board, PartRef, Result};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize)]
pub(super) struct NavigationTarget {
    pub(super) title: String,
    pub(super) template: Option<String>,
    pub(super) parent: Option<String>,
    pub(super) children: Vec<String>,
    pub(super) references: Vec<String>,
}

pub(super) fn instance_targets(
    schematic: &Schematic,
) -> Result<BTreeMap<String, NavigationTarget>> {
    let root = NavigationTarget {
        title: "Root".into(),
        template: None,
        parent: None,
        children: Vec::new(),
        references: Vec::new(),
    };
    let mut targets = BTreeMap::from([("root".to_owned(), root)]);
    for (path, template) in schematic.expand_template_instances()? {
        let path = String::from(path);
        let parent = path
            .rsplit_once('/')
            .expect("qualified instance path")
            .0
            .to_owned();
        targets
            .get_mut(&parent)
            .expect("parents expand before children")
            .children
            .push(path.clone());
        targets.insert(
            path,
            NavigationTarget {
                title: schematic.templates[template].name.clone(),
                template: Some(template.to_owned()),
                parent: Some(parent),
                children: Vec::new(),
                references: Vec::new(),
            },
        );
    }
    for symbol in schematic.expanded_template_symbols()? {
        if let Some(reference) = schematic.template_reference(&symbol.path, &symbol.local_ref) {
            targets
                .get_mut(&symbol.path)
                .expect("expanded symbol has an instance")
                .references
                .push(reference.into());
        }
    }
    Ok(targets)
}

#[derive(Debug)]
pub(super) struct Boundary {
    pub(super) path: String,
    pub(super) title: String,
    pub(super) ports: Vec<(String, super::Port)>,
    pub(super) resolved_ports: BTreeMap<String, String>,
}

fn ordered_ports(ports: &BTreeMap<String, super::Port>) -> Vec<(String, super::Port)> {
    let mut ports = ports
        .iter()
        .map(|(name, port)| (name.clone(), port.clone()))
        .collect::<Vec<_>>();
    let rank = |port: &super::Port| match port.direction {
        super::PortDirection::Input => 0,
        super::PortDirection::Bidirectional => 1,
        super::PortDirection::Output => 2,
    };
    ports.sort_by(|(a_name, a), (b_name, b)| (rank(a), a_name).cmp(&(rank(b), b_name)));
    ports
}

pub(super) fn child_boundaries(board: &Board, path: &str) -> Result<Vec<Boundary>> {
    if !board.schematic.has_template_instances() {
        return Ok(Vec::new());
    }
    let index = instance_targets(&board.schematic)?;
    let Some(target) = index.get(path) else {
        return Ok(Vec::new());
    };
    let resolved = board.schematic.resolved_template_nets()?;
    Ok(target
        .children
        .iter()
        .map(|child| {
            let selected = &index[child];
            let template =
                &board.schematic.templates[selected.template.as_deref().expect("child template")];
            Boundary {
                path: child.clone(),
                title: selected.title.clone(),
                ports: ordered_ports(&template.ports),
                resolved_ports: template
                    .ports
                    .iter()
                    .filter_map(|(name, port)| {
                        resolved
                            .get(&format!("{child}/{}", port.net))
                            .map(|net| (name.clone(), net.clone()))
                    })
                    .collect(),
            }
        })
        .collect())
}

pub(super) fn instance_board(board: &Board, path: &str) -> Result<Board> {
    let index = instance_targets(&board.schematic)?;
    let selected = index
        .get(path)
        .ok_or_else(|| format!("unknown sheet instance {path}"))?;
    let template = selected
        .template
        .as_deref()
        .ok_or("expected a template instance")?;
    let mut scene = board.clone();
    scene.schematic = Schematic::default();
    scene
        .components
        .retain(|reference, _| selected.references.contains(reference));
    scene
        .unplaced
        .retain(|reference, _| selected.references.contains(reference));
    for symbol in board
        .schematic
        .expanded_template_symbols()?
        .into_iter()
        .filter(|symbol| symbol.path == path)
    {
        let reference = board
            .schematic
            .template_reference(path, &symbol.local_ref)
            .ok_or_else(|| format!("missing reference for {path}/{}", symbol.local_ref))?;
        if !scene.components.contains_key(reference) {
            scene
                .unplaced
                .entry(reference.to_owned())
                .or_insert(PartRef {
                    part: symbol.part,
                    library_revision: symbol.library_revision,
                });
        }
    }
    scene.nets.clear();
    for pin in board.schematic.expanded_template_pins(board)? {
        scene
            .nets
            .entry(pin.net)
            .or_default()
            .insert(format!("{}.{}", pin.reference, pin.pad));
    }
    scene.schematic.ports.insert(
        path.to_owned(),
        board.schematic.templates[template].ports.clone(),
    );
    Ok(scene)
}

pub(crate) fn cross_probe_pins(
    board: &Board,
    qualified: &str,
    revision: u64,
) -> Result<serde_json::Value> {
    use serde_json::json;
    let (path, local) = qualified
        .rsplit_once('/')
        .ok_or("a qualified reference is required")?;
    let symbol = board
        .schematic
        .expanded_template_symbols()?
        .into_iter()
        .find(|symbol| symbol.path == path && symbol.local_ref == local)
        .ok_or_else(|| format!("unknown template reference {qualified}"))?;
    let reference = board
        .schematic
        .template_reference(path, local)
        .ok_or("no board reference has been allocated")?;
    let nets = board
        .schematic
        .expanded_template_pins(board)?
        .into_iter()
        .filter(|pin| pin.path == path && pin.reference == reference)
        .map(|pin| {
            (
                pin.pin.split_once('.').expect("qualified pin").1.to_owned(),
                pin.net,
            )
        })
        .collect::<BTreeMap<_, _>>();
    let pins = super::symbols::template_pin_choices(board, &symbol.part, symbol.library_revision)?
        .into_iter()
        .map(|(pin, label, pad)| {
            let board_pad = pad
                .map(|pad| format!("{reference}.{pad}"))
                .filter(|endpoint| board.pad(endpoint).is_ok());
            json!({"pin":pin,"label":label,"board_pad":board_pad,"net":nets.get(&pin)})
        })
        .collect::<Vec<_>>();
    Ok(
        json!({"revision":revision,"qualified_reference":qualified,"reference":reference,"pins":pins}),
    )
}

pub(crate) fn net_members(
    board: &Board,
    selector: &str,
    revision: u64,
) -> Result<serde_json::Value> {
    use serde_json::json;
    let resolved = board.schematic.resolved_template_nets()?;
    let root = resolved.get(selector).ok_or("unknown template net")?;
    let aliases = resolved
        .iter()
        .filter_map(|(name, net)| (net == root).then_some(name))
        .collect::<Vec<_>>();
    let pins = board
        .schematic
        .expanded_template_pins(board)?
        .into_iter()
        .filter(|pin| &pin.net == root)
        .collect::<Vec<_>>();
    Ok(json!({"revision":revision,"net":root,"aliases":aliases,"members":pins}))
}

pub(super) fn internal_pin(board: &Board, path: &str, qualified: &str) -> Result<String> {
    let (owner, pin) = qualified
        .rsplit_once('/')
        .ok_or("expected a qualified instance pin")?;
    let (local, number) = pin.split_once('.').ok_or("expected REFERENCE.PIN")?;
    if owner != path {
        return Err("the ERC pin is on a different sheet".into());
    }
    let symbol = board
        .schematic
        .expanded_template_symbols()?
        .into_iter()
        .find(|item| item.path == path && item.local_ref == local)
        .ok_or("unknown template symbol")?;
    let available =
        super::symbols::template_pin_choices(board, &symbol.part, symbol.library_revision)?;
    if !available.iter().any(|entry| entry.0 == number) {
        return Err("unknown template pin".into());
    }
    let reference = board
        .schematic
        .template_reference(path, local)
        .ok_or("missing board reference")?;
    Ok(format!("{reference}.{number}"))
}
