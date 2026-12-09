#[derive(Clone, Copy)]
pub(super) enum Package {
    Passive {
        size: [f64; 2],
        resistor: bool,
    },
    Gullwing {
        size: [f64; 3],
        pins: usize,
        sides: usize,
    },
    Leadless {
        size: [f64; 3],
        pins: usize,
        balls: bool,
    },
    Dip {
        pins: usize,
    },
    Power {
        size: [f64; 3],
        through: bool,
    },
    Header {
        female: bool,
        rows: usize,
        pins: usize,
    },
    Led,
    SmdLed,
    MetalCan,
    Diode,
    Inductor,
    Connector {
        kind: Connector,
    },
}

#[derive(Clone, Copy)]
pub(super) enum Connector {
    UsbC,
    MicroUsb,
    Jst,
    Screw,
    Barrel,
    Sd,
    Switch,
    Encoder,
}

pub(super) fn package(key: &str) -> Option<Package> {
    let (family, variant) = key.rsplit_once('-').unwrap_or((key, ""));
    let pins = variant.parse::<usize>().unwrap_or(0);
    let row = match family {
        "SOIC" => Some(([3.9, pins as f64 * 0.635 + 0.15, 1.55], 2)),
        "SSOP" => Some(([5.3, pins as f64 * 0.325 + 1.1, 1.8], 2)),
        "TSSOP" => Some(([4.4, pins as f64 * 0.325 + 0.5, 1.05], 2)),
        "QFP" | "LQFP" if matches!(pins, 32 | 48 | 64 | 80 | 100) => {
            let body = match pins {
                32 | 48 => 7.0,
                64 => 10.0,
                _ => 14.0,
            };
            Some(([body, body, if family == "QFP" { 2.0 } else { 1.4 }], 4))
        }
        _ => None,
    };
    if let Some((size, sides)) = row {
        return (6..=100)
            .contains(&pins)
            .then_some(Package::Gullwing { size, pins, sides });
    }
    if matches!(family, "QFN" | "DFN" | "BGA") && (4..=144).contains(&pins) {
        let length = if pins <= 10 {
            3.0
        } else if pins <= 24 {
            4.0
        } else if pins <= 48 {
            6.0
        } else {
            10.0
        };
        let width = if family == "DFN" {
            length * 0.67
        } else {
            length
        };
        return Some(Package::Leadless {
            size: [width, length, 0.85],
            pins,
            balls: family == "BGA",
        });
    }
    if family == "DIP" && (4..=40).contains(&pins) && pins.is_multiple_of(2) {
        return Some(Package::Dip { pins });
    }
    if matches!(family, "R" | "C" | "FB") {
        let size = match variant {
            "0201" => [0.6, 0.3],
            "0402" => [1.0, 0.5],
            "0603" => [1.6, 0.8],
            "0805" => [2.0, 1.25],
            "1206" => [3.2, 1.6],
            "1210" => [3.2, 2.5],
            "2010" => [5.0, 2.5],
            "2512" => [6.3, 3.2],
            _ => return None,
        };
        return Some(Package::Passive {
            size,
            resistor: family == "R",
        });
    }
    for (prefix, female) in [("PIN-HEADER-", false), ("PIN-SOCKET-", true)] {
        if let Some((rows, pins)) = key
            .strip_prefix(prefix)
            .and_then(|tail| tail.split_once('X'))
            && let (Ok(rows), Ok(pins)) = (rows.parse::<usize>(), pins.parse::<usize>())
            && (1..=2).contains(&rows)
            && (1..=40).contains(&pins)
        {
            return Some(Package::Header { female, rows, pins });
        }
    }
    Some(match key {
        "LED-5MM" => Package::Led,
        "LED-0603" | "LED-0805" | "LED-1206" => Package::SmdLed,
        "SOT-23" | "SOT-23-5" | "SOT-23-6" => Package::Gullwing {
            size: [1.35, 2.9, 0.95],
            pins: if pins == 23 { 3 } else { pins },
            sides: 2,
        },
        "SOT-223" => Package::Power {
            size: [3.5, 6.5, 1.6],
            through: false,
        },
        "TO-252" => Package::Power {
            size: [6.1, 6.5, 2.3],
            through: false,
        },
        "TO-220" => Package::Power {
            size: [4.5, 10.0, 12.0],
            through: true,
        },
        "ELECTROLYTIC-RADIAL" | "CRYSTAL-HC49" | "OSCILLATOR-3225" | "CRYSTAL-3225" => {
            Package::MetalCan
        }
        "SOD-123" | "SOD-323" | "SMA" | "SMB" | "SMC" => Package::Diode,
        "INDUCTOR-SMD" => Package::Inductor,
        "USB-C" => Package::Connector {
            kind: Connector::UsbC,
        },
        "MICRO-USB" => Package::Connector {
            kind: Connector::MicroUsb,
        },
        "JST-PH" | "JST-XH" => Package::Connector {
            kind: Connector::Jst,
        },
        "SCREW-TERMINAL" => Package::Connector {
            kind: Connector::Screw,
        },
        "BARREL-JACK" => Package::Connector {
            kind: Connector::Barrel,
        },
        "SD-SOCKET" | "MICRO-SD-SOCKET" => Package::Connector {
            kind: Connector::Sd,
        },
        "TACTILE-SWITCH" => Package::Connector {
            kind: Connector::Switch,
        },
        "ROTARY-ENCODER" => Package::Connector {
            kind: Connector::Encoder,
        },
        _ => return None,
    })
}
