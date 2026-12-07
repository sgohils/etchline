use crate::model::{Assembly, Board, Body, Footprint, PadSpec, Point, Rect, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::borrow::Cow;

const FTDI: &str = "FTDI FT232R v2.12 §§3.1–3.3, 6.1, 8.1; https://www.ftdichip.com/Support/Documents/DataSheets/ICs/DS_FT232R_V212.pdf#page=7";
const LED: &str = "Kingbright WP7113ID package and recommended PCB layout; https://www.kingbrightusa.com/images/catalog/spec/wp7113id.pdf";
pub(crate) const FTDI_PINS: [&str; 28] = [
    "TXD", "DTR#", "RTS#", "VCCIO", "RXD", "RI#", "GND", "NC", "DSR#", "DCD#", "CTS#", "CBUS4",
    "CBUS2", "CBUS3", "USBDP", "USBDM", "3V3OUT", "GND", "RESET#", "VCC", "GND", "CBUS1", "CBUS0",
    "NC", "AGND", "TEST", "OSCI", "OSCO",
];
const BUILTINS: [&str; 6] = [
    "LED-5MM",
    "R-0805",
    "C-0805",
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
        opposite: None,
        apertures: Default::default(),
    }
}

pub(crate) fn assembly(id: &str, revision: u32) -> Option<(Assembly, &'static str)> {
    if revision != 1 {
        return None;
    }
    match id {
        "R-0805" | "C-0805" => Some((Assembly::Smd, "0805")),
        "FT232RL" => Some((Assembly::Smd, "SSOP-28")),
        "LED-5MM" => Some((Assembly::ThroughHole, "LED-5MM")),
        "USB-CABLE" => Some((Assembly::BareLand, "USB-CABLE")),
        "POWER-2" => Some((Assembly::WireTermination, "POWER-2")),
        _ => None,
    }
}

pub fn get(id: &str, revision: u32) -> Option<Footprint> {
    if revision != 1 {
        return None;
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
                            opposite: None,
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
            ..Default::default()
        },
    })
}

pub(crate) fn body(id: &str, revision: u32) -> Option<Body> {
    if revision != 1 {
        return None;
    }
    let (min, max, height) = match id {
        "FT232RL" => ([-2650, -5100], [2650, 5100], 2000),
        "R-0805" => ([-1000, -625], [1000, 625], 550),
        "C-0805" => ([-1000, -625], [1000, 625], 800),
        "LED-5MM" => ([-1230, -2500], [3770, 2500], 8600),
        _ => return None,
    };
    Some(Body {
        profile: Rect { min, max },
        height,
    })
}

fn catalog(board: &Board) -> impl Iterator<Item = Cow<'_, Footprint>> {
    BUILTINS
        .into_iter()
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
            json!({"part":part.id,"library_revision":part.revision,
            "description":part.description,"pins":pins(&part),"source":part.source})
        })
        .collect()
}

pub(crate) const MAX_QUERIES: usize = 8;
pub(crate) const MAX_RESULTS: usize = 5;
pub(crate) const DEFAULT_RESULTS: usize = 3;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Batch {
    queries: Vec<String>,
    limit: Option<usize>,
    #[serde(default)]
    pins: bool,
    #[serde(default)]
    source: bool,
}

impl Batch {
    pub(crate) fn search(&self, board: &Board) -> Result<Value> {
        let limit = self.limit.unwrap_or(DEFAULT_RESULTS);
        if !(1..=MAX_QUERIES).contains(&self.queries.len()) {
            return Err(format!("queries must contain 1 to {MAX_QUERIES} entries").into());
        }
        if !(1..=MAX_RESULTS).contains(&limit) {
            return Err(format!("limit must be 1 to {MAX_RESULTS}").into());
        }
        let catalog: Vec<_> = catalog(board).collect();
        let results: Vec<_> = self
            .queries
            .iter()
            .map(|query| {
                let text = query.trim().to_ascii_lowercase();
                let terms: Vec<_> = text.split_whitespace().collect();
                let mut ranked: Vec<_> = catalog
                    .iter()
                    .filter(|part| matches(part, &terms))
                    .map(|part| (rank(part, &text, &terms), part))
                    .collect();
                ranked.sort_unstable_by(|(rank_a, a), (rank_b, b)| {
                    rank_a
                        .cmp(rank_b)
                        .then_with(|| a.id.cmp(&b.id))
                        .then_with(|| b.revision.cmp(&a.revision))
                });
                let parts: Vec<_> = ranked
                    .into_iter()
                    .take(limit)
                    .map(|(_, part)| {
                        let mut result = json!({"part":part.id,"library_revision":part.revision});
                        if self.pins {
                            result["pins"] = json!(pins(part));
                        }
                        if self.source {
                            result["source"] = json!(part.source);
                        }
                        result
                    })
                    .collect();
                json!({"query":query,"parts":parts})
            })
            .collect();
        Ok(json!({"results":results}))
    }
}

fn rank(part: &Footprint, query: &str, terms: &[&str]) -> u8 {
    let id = part.id.to_ascii_lowercase();
    if query == id || (part.id == "LED-5MM" && part.revision == 1 && query == "wp7113id") {
        0
    } else if id.starts_with(query) || terms.iter().all(|term| id.contains(term)) {
        1
    } else {
        2
    }
}
