use super::{Artwork, Definition, Kind, Pin, Symbol};
use crate::model::{Board, Result};
use std::collections::BTreeSet;

pub(super) fn all(board: &Board) -> Vec<Symbol<'_>> {
    board
        .components
        .keys()
        .chain(board.unplaced.keys())
        .filter_map(|reference| get(board, reference).ok())
        .collect()
}

pub(super) fn get<'a>(board: &'a Board, reference: &str) -> Result<Symbol<'a>> {
    let (reference, part, library_revision, placed, electrical_pads) =
        if let Some((reference, component)) = board.components.get_key_value(reference) {
            (
                reference,
                &component.part,
                component.library_revision,
                true,
                electrical(component.pads.keys(), &component.mechanical_pads),
            )
        } else if let Some((reference, component)) = board.unplaced.get_key_value(reference) {
            let pads = board
                .footprint(
                    &component.part,
                    component.library_revision,
                    crate::parts::get,
                )
                .map(|footprint| {
                    electrical(footprint.pads.keys(), &footprint.geometry.mechanical_pads)
                })
                .unwrap_or_default();
            (
                reference,
                &component.part,
                component.library_revision,
                false,
                pads,
            )
        } else {
            return Err(format!("unknown component {reference}").into());
        };
    let definition = board
        .schematic
        .custom
        .get(reference)
        .cloned()
        .or_else(|| {
            board
                .library_part(part, library_revision)
                .map(|part| part.symbol.clone())
        })
        .unwrap_or_else(|| builtin(part, library_revision, &electrical_pads));
    Ok(Symbol {
        reference,
        part,
        library_revision,
        placed,
        electrical_pads,
        definition,
    })
}

fn template_symbol<'a>(board: &Board, part: &'a str, revision: u32) -> Result<Symbol<'a>> {
    let footprint = board.footprint(part, revision, crate::parts::get)?;
    let pads = electrical(footprint.pads.keys(), &footprint.geometry.mechanical_pads);
    let definition = board.library_part(part, revision).map_or_else(
        || builtin(part, revision, &pads),
        |part| part.symbol.clone(),
    );
    Ok(Symbol {
        reference: "",
        part,
        library_revision: revision,
        placed: false,
        electrical_pads: pads,
        definition,
    })
}

pub(super) fn template_pin(
    board: &Board,
    part: &str,
    revision: u32,
    number: &str,
) -> Result<String> {
    let symbol = template_symbol(board, part, revision)?;
    let pin = symbol
        .definition
        .pins
        .iter()
        .find(|pin| pin.number == number)
        .ok_or_else(|| format!("unknown template pin {part}.{number}"))?;
    symbol
        .mapped_pad(pin)
        .map(str::to_owned)
        .ok_or_else(|| format!("template pin {part}.{number} has no unique electrical pad").into())
}

pub(super) fn template_pin_choices(
    board: &Board,
    part: &str,
    revision: u32,
) -> Result<Vec<(String, String, Option<String>)>> {
    let symbol = template_symbol(board, part, revision)?;
    Ok(symbol
        .definition
        .pins
        .iter()
        .map(|pin| {
            (
                pin.number.clone(),
                pin.label.clone(),
                symbol.mapped_pad(pin).map(str::to_owned),
            )
        })
        .collect())
}

fn electrical<'a>(
    pads: impl Iterator<Item = &'a String>,
    mechanical: &BTreeSet<String>,
) -> BTreeSet<String> {
    pads.filter(|pad| !mechanical.contains(*pad))
        .cloned()
        .collect()
}

fn pin(number: &str, label: &str, x: i32, y: i32, kind: Kind, required: bool) -> Pin {
    Pin {
        number: number.into(),
        label: label.into(),
        pad: Some(number.into()),
        at: [x, y],
        kind,
        required,
    }
}

fn builtin(part: &str, revision: u32, pads: &BTreeSet<String>) -> Definition {
    if revision == 1
        && let Some(spec) = crate::parts::sourced::spec(part)
    {
        return spec.symbol();
    }
    let (name, artwork, pins) = match (part, revision) {
        ("FT232RL", 1) => ("FT232RL", Artwork::Box, ft232rl()),
        ("C-0805", 1) => ("0805 capacitor", Artwork::Capacitor, passive("1", "2")),
        ("C-0603", 1) => ("0603 capacitor", Artwork::Capacitor, passive("1", "2")),
        ("R-0603", 1) => ("0603 resistor", Artwork::Resistor, passive("1", "2")),
        ("C-0402", 1) => ("0402 capacitor", Artwork::Capacitor, passive("1", "2")),
        ("R-0402", 1) => ("0402 resistor", Artwork::Resistor, passive("1", "2")),
        ("C-1206", 1) => ("1206 capacitor", Artwork::Capacitor, passive("1", "2")),
        ("R-1206", 1) => ("1206 resistor", Artwork::Resistor, passive("1", "2")),
        ("R-0805", 1) => ("0805 resistor", Artwork::Resistor, passive("1", "2")),
        ("LED-5MM", 1) => ("5 mm LED", Artwork::Led, passive("A", "K")),
        ("USB-CABLE", 1) => (
            "USB cable",
            Artwork::Connector,
            connector(&["VBUS", "DM", "DP", "GND", "SHIELD"], true),
        ),
        ("POWER-2", 1) => (
            "Power terminals",
            Artwork::Connector,
            connector(&["POS", "GND"], true),
        ),
        ("UART-TEST-3", 1)
            if ["TX", "RX", "GND"].iter().all(|p| pads.contains(*p)) && pads.len() == 3 =>
        {
            (
                "UART test wires",
                Artwork::Connector,
                connector(&["TX", "RX", "GND"], true),
            )
        }
        _ => {
            let pins = pads
                .iter()
                .enumerate()
                .map(|(i, pad)| pin(pad, pad, -45, i as i32 * 24, Kind::Unknown, false))
                .collect();
            return Definition {
                name: format!("{part} (generic)"),
                pins,
                artwork: Artwork::Generic,
            };
        }
    };
    Definition {
        name: name.into(),
        artwork,
        pins,
    }
}

fn passive(left: &str, right: &str) -> Vec<Pin> {
    vec![
        pin(left, left, -48, 0, Kind::Passive, true),
        pin(right, right, 48, 0, Kind::Passive, true),
    ]
}

fn connector(numbers: &[&str], required: bool) -> Vec<Pin> {
    numbers
        .iter()
        .enumerate()
        .map(|(i, name)| {
            pin(
                name,
                name,
                -48,
                i as i32 * 24,
                Kind::Passive,
                required && *name != "SHIELD",
            )
        })
        .collect()
}

fn ft232rl() -> Vec<Pin> {
    // FTDI FT232R v2.12 tables 3.1–3.4. Optional UART and oscillator pins may float.
    let left = [15, 16, 4, 20, 17, 7, 18, 21, 25, 26, 19, 27, 8, 24];
    let right = [1, 5, 2, 3, 6, 9, 10, 11, 23, 22, 13, 14, 12, 28];
    left.into_iter()
        .map(|number| (-112, number))
        .enumerate()
        .chain(right.into_iter().map(|number| (112, number)).enumerate())
        .map(|(row, (x, number))| {
            let kind = match number {
                1..=3 | 28 => Kind::Output,
                4 | 7 | 18 | 20 | 21 | 25 => Kind::PowerIn,
                8 | 24 => Kind::NoConnect,
                12..=16 | 22 | 23 => Kind::Bidirectional,
                17 => Kind::PowerOut,
                _ => Kind::Input,
            };
            let required = matches!(number, 4 | 7 | 15..=18 | 20 | 21 | 25 | 26);
            pin(
                &number.to_string(),
                crate::parts::FTDI_PINS[number - 1],
                x,
                row as i32 * 24,
                kind,
                required,
            )
        })
        .collect()
}
