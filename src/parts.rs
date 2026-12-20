use crate::model::{Assembly, Board, Body, Footprint, PadSpec, Point, Rect};
use serde_json::{Value, json};
use std::borrow::Cow;

const FTDI: &str = "FTDI FT232R v2.12 §§3.1–3.3, 6.1, 8.1; https://www.ftdichip.com/Support/Documents/DataSheets/ICs/DS_FT232R_V212.pdf#page=7";
const LED: &str = "Kingbright WP7113ID package and recommended PCB layout; https://www.kingbrightusa.com/images/catalog/spec/wp7113id.pdf";
pub(crate) const FTDI_PINS: [&str; 28] = [
    "TXD", "DTR#", "RTS#", "VCCIO", "RXD", "RI#", "GND", "NC", "DSR#", "DCD#", "CTS#", "CBUS4",
    "CBUS2", "CBUS3", "USBDP", "USBDM", "3V3OUT", "GND", "RESET#", "VCC", "GND", "CBUS1", "CBUS0",
    "NC", "AGND", "TEST", "OSCI", "OSCO",
];
const BUILTINS: [&str; 12] = [
    "LED-5MM",
    "R-0805",
    "C-0805",
    "R-0603",
    "C-0603",
    "R-0402",
    "C-0402",
    "R-1206",
    "C-1206",
    "POWER-2",
    "FT232RL",
    "USB-CABLE",
];

fn pad(at: Point, diameter: i32, drill: Option<i32>) -> PadSpec {
    PadSpec {
        a: at,
        b: at,
        diameter,
        drill,
        drill_offset: None,
        slot: None,
        shape: None,
        opposite: None,
        layer_overrides: Default::default(),
        apertures: Default::default(),
    }
}

pub(crate) fn assembly(id: &str, revision: u32) -> Option<(Assembly, &'static str)> {
    if revision != 1 {
        return None;
    }
    match id {
        "R-0805" | "C-0805" => Some((Assembly::Smd, "0805")),
        "R-0603" | "C-0603" => Some((Assembly::Smd, "0603")),
        "R-0402" | "C-0402" => Some((Assembly::Smd, "0402")),
        "R-1206" | "C-1206" => Some((Assembly::Smd, "1206")),
        "FT232RL" => Some((Assembly::Smd, "SSOP-28")),
        "LED-5MM" => Some((Assembly::ThroughHole, "LED-5MM")),
        "USB-CABLE" => Some((Assembly::BareLand, "USB-CABLE")),
        "POWER-2" => Some((Assembly::WireTermination, "POWER-2")),
        _ => sourced::spec(id).map(|part| (part.mounting(), part.package)),
    }
}

pub fn get(id: &str, revision: u32) -> Option<Footprint> {
    if revision != 1 {
        return None;
    }
    if let Some(spec) = sourced::spec(id) {
        return Some(spec.footprint());
    }
    let (description, source, pads) = match id {
        "LED-5MM" => (
            "WP7113ID red through-hole LED",
            LED,
            [
                ("A".into(), pad([0, 0], 1600, Some(900))),
                ("K".into(), pad([2540, 0], 1600, Some(900))),
            ]
            .into_iter()
            .collect(),
        ),
        "R-0805" | "C-0805" => (
            if id == "R-0805" {
                "Generic 0805 resistor"
            } else {
                "Generic 0805 capacitor"
            },
            "Etchline generic 2.0 × 1.25 mm passive land pattern",
            [
                ("1".into(), pad([-950, 0], 1100, None)),
                ("2".into(), pad([950, 0], 1100, None)),
            ]
            .into_iter()
            .collect(),
        ),
        "R-0603" | "C-0603" => (
            if id == "R-0603" {
                "Generic 0603 resistor"
            } else {
                "Generic 0603 capacitor"
            },
            "Etchline generic nominal 1.6 × 0.8 mm passive land pattern",
            [
                ("1".into(), pad([-800, 0], 900, None)),
                ("2".into(), pad([800, 0], 900, None)),
            ]
            .into_iter()
            .collect(),
        ),
        "R-0402" | "C-0402" => (
            if id == "R-0402" {
                "Generic 0402 resistor"
            } else {
                "Generic 0402 capacitor"
            },
            "Etchline generic nominal 1.0 × 0.5 mm passive land pattern",
            [
                ("1".into(), pad([-500, 0], 600, None)),
                ("2".into(), pad([500, 0], 600, None)),
            ]
            .into_iter()
            .collect(),
        ),
        "R-1206" | "C-1206" => (
            if id == "R-1206" {
                "Generic 1206 resistor"
            } else {
                "Generic 1206 capacitor"
            },
            "Etchline generic nominal 3.2 × 1.6 mm passive land pattern",
            [
                ("1".into(), pad([-1600, 0], 1400, None)),
                ("2".into(), pad([1600, 0], 1400, None)),
            ]
            .into_iter()
            .collect(),
        ),
        "POWER-2" => (
            "Two soldered power terminals",
            "Etchline 2.54 mm wire termination",
            [
                ("POS".into(), pad([0, 0], 1600, Some(900))),
                ("GND".into(), pad([0, 2540], 1600, Some(900))),
            ]
            .into_iter()
            .collect(),
        ),
        "USB-CABLE" => (
            "USB cable solder lands (VBUS, D−, D+, ground, shield)",
            "Etchline wired termination, 2.54 mm pitch; signal names per FTDI FT232R v2.12 §6.1",
            ["VBUS", "DM", "DP", "GND", "SHIELD"]
                .into_iter()
                .enumerate()
                .map(|(i, pin)| (pin.into(), pad([0, i as i32 * 2540], 1600, Some(900))))
                .collect(),
        ),
        "FT232RL" => (
            "FTDI USB-to-UART bridge, SSOP-28",
            FTDI,
            (1..=28)
                .map(|pin: i32| {
                    let (sign, index) = if pin <= 14 {
                        (-1, pin - 1)
                    } else {
                        (1, 28 - pin)
                    };
                    let y = index * 650 - 4225;
                    (
                        pin.to_string(),
                        PadSpec {
                            a: [sign * 2325, y],
                            b: [sign * 3625, y],
                            diameter: 350,
                            drill: None,
                            drill_offset: None,
                            slot: None,
                            shape: None,
                            opposite: None,
                            layer_overrides: Default::default(),
                            apertures: Default::default(),
                        },
                    )
                })
                .collect(),
        ),
        _ => return None,
    };
    Some(Footprint {
        id: id.into(),
        revision,
        description: description.into(),
        source: source.into(),
        pads,
        assembly: assembly(id, revision).map(|(mounting, _)| mounting),
        geometry: crate::model::FootprintGeometry {
            body: body(id, revision),
            courtyard: matches!(id, "R-1206" | "C-1206").then_some(Rect {
                min: [-2550, -1050],
                max: [2550, 1050],
            }),
            ..Default::default()
        },
        metadata: crate::model::AssemblyMetadata::default(),
    })
}

pub(crate) fn body(id: &str, revision: u32) -> Option<Body> {
    if revision != 1 {
        return None;
    }
    let (min, max, height) = match id {
        "FT232RL" => ([-2650, -5100], [2650, 5100], 2000),
        "R-0805" => ([-1000, -625], [1000, 625], 550),
        "R-0603" | "C-0603" => ([-800, -400], [800, 400], 500),
        "R-0402" | "C-0402" => ([-500, -250], [500, 250], 400),
        "R-1206" | "C-1206" => ([-1600, -800], [1600, 800], 700),
        "C-0805" => ([-1000, -625], [1000, 625], 800),
        "LED-5MM" => ([-1230, -2500], [3770, 2500], 8600),
        _ => return sourced::spec(id).map(|part| part.body()),
    };
    Some(Body {
        profile: Rect { min, max },
        height,
    })
}

fn catalog(board: &Board) -> impl Iterator<Item = Cow<'_, Footprint>> {
    BUILTINS
        .into_iter()
        .chain(sourced::ALL.iter().map(|part| part.id))
        .filter_map(|id| get(id, 1))
        .map(Cow::Owned)
        .chain(
            board
                .custom
                .values()
                .flat_map(|revisions| revisions.values().map(Cow::Borrowed)),
        )
}

fn matches(part: &Footprint, terms: &[&str]) -> bool {
    let tags = match part.id.as_str() {
        "LED-5MM" | "R-0805" | "POWER-2" => "led",
        "FT232RL" | "USB-CABLE" | "C-0805" => "usb-uart",
        _ => "",
    };
    let searchable = format!("{} {} {tags}", part.id, part.description).to_ascii_lowercase();
    terms.iter().all(|term| searchable.contains(term))
}

fn pins(part: &Footprint) -> Vec<String> {
    if part.revision == 1
        && let Some(spec) = sourced::spec(&part.id)
    {
        return spec
            .symbol()
            .pins
            .iter()
            .map(|pin| format!("{}:{}", pin.number, pin.label))
            .collect();
    }
    if part.id == "FT232RL" && part.revision == 1 {
        FTDI_PINS
            .iter()
            .enumerate()
            .map(|(i, signal)| format!("{}:{signal}", i + 1))
            .collect()
    } else {
        part.pads
            .keys()
            .filter(|pin| !part.geometry.mechanical_pads.contains(*pin))
            .cloned()
            .collect()
    }
}

pub fn find(board: &Board, query: &str) -> Vec<Value> {
    let query = query.to_ascii_lowercase();
    let terms: Vec<_> = query.split_whitespace().collect();
    catalog(board)
        .filter(|part| matches(part, &terms))
        .map(|part| {
            let mut reply = json!({"part":part.id,"library_revision":part.revision,
                "description":part.description,"pins":pins(&part),"source":part.source});
            evidence::add_to(&mut reply, &part, None);
            reply
        })
        .collect()
}

pub(crate) const MAX_QUERIES: usize = 8;
pub(crate) const MAX_RESULTS: usize = 5;
pub(crate) const DEFAULT_RESULTS: usize = 3;

mod evidence;
mod search;
pub(crate) mod sourced;
pub(crate) use search::Batch;
