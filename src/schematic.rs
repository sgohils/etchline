mod erc;
mod svg;
mod symbols;

use crate::model::{Board, Point, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Schematic {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    layout: BTreeMap<String, Pose>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    custom: BTreeMap<String, Definition>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    labels: BTreeMap<String, Point>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    no_connects: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
struct Pose {
    at: Point,
    rotation: i16,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    number: String,
    label: String,
    pad: Option<String>,
    at: Point,
    #[serde(default)]
    kind: Kind,
    #[serde(default)]
    required: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    #[default]
    Unknown,
    Passive,
    Input,
    Output,
    Bidirectional,
    PowerIn,
    PowerOut,
    NoConnect,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Definition {
    name: String,
    pins: Vec<Pin>,
    #[serde(default)]
    artwork: Artwork,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Artwork {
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
        if self.electrical_pads.contains(pad)
            && self
                .definition
                .pins
                .iter()
                .filter(|candidate| candidate.pad.as_deref() == Some(pad))
                .count()
                == 1
        {
            Some(pad)
        } else {
            None
        }
    }
}

struct Sheet<'a> {
    symbols: Vec<Symbol<'a>>,
    layout: BTreeMap<String, Pose>,
    data: &'a Schematic,
    nets: BTreeMap<String, Vec<&'a str>>,
}

impl<'a> Sheet<'a> {
    fn new(board: &'a Board) -> Self {
        let symbols = symbols::all(board);
        let mut nets = BTreeMap::<_, Vec<_>>::new();
        for (net, pads) in &board.nets {
            for pad in pads {
                nets.entry(pad.clone()).or_default().push(net.as_str());
            }
        }
        let mut sheet = Self {
            symbols,
            layout: board.schematic.layout.clone(),
            data: &board.schematic,
            nets,
        };
        svg::arrange(&mut sheet);
        sheet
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
    definition.pins.sort_by(|a, b| a.number.cmp(&b.number));
    board.schematic.custom.insert(reference, definition);
    Ok(())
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
        crate::library::validate::validate_mapping(
            footprint,
            self.pins.iter().filter_map(|pin| pin.pad.as_deref()),
        )
    }

    pub(crate) fn validate(&self) -> Result<()> {
        check_text(&self.name)?;
        let mut numbers = BTreeSet::new();
        let mut positions = BTreeSet::new();
        for pin in &self.pins {
            id(&pin.number)?;
            if let Some(pad) = &pin.pad {
                id(pad)?;
            }
            check_text(&pin.label)?;
            check_point(pin.at)?;
            let [x, y] = pin.at;
            if x == 0 || !numbers.insert(&pin.number) || !positions.insert([x.signum(), y]) {
                return Err(
                    "symbol pins require unique numbers, unique rows on each side and nonzero X"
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
        .collect()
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

pub(crate) fn save(board: &Board, path: &Path) -> Result<()> {
    svg::save(&Sheet::new(board), path)
}

pub(crate) fn issues(board: &Board) -> Vec<serde_json::Value> {
    erc::collect(board, &Sheet::new(board)).issues
}

pub(crate) fn report(
    board: &Board,
    revision: u64,
    view: &str,
    path: &Path,
) -> Result<(usize, usize)> {
    erc::report(board, &Sheet::new(board), revision, view, path)
}
