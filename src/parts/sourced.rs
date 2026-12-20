use crate::land::Land;
use crate::model::{Assembly, Body, Footprint, FootprintGeometry, Point, Rect, Side, SilkLine};
use crate::schematic::{Artwork, Definition, Kind, Pin};

pub(super) const ALL: &[Spec] = &[
    T491B, MBR0520, PESD5V, TPD4, MMBT3904, BSS138N, TPS736, TPS7A49, PCA9306, SN65, JST_PH2,
    ARM_SWD, USB4125,
];
type Terminal = (&'static str, Kind, Point, Point);

pub(crate) struct Spec {
    pub(super) id: &'static str,
    drill: Option<i32>,
    pub(super) package: &'static str,
    description: &'static str,
    pub(super) source: &'static str,
    pub(super) land_reference: &'static str,
    body: [i32; 3],
    courtyard: Point,
    terminals: &'static [Terminal],
    artwork: Artwork,
    marks: &'static [(Point, Point)],
}

const T491B: Spec = Spec {
    id: "T491B106M025AT",
    drill: None,
    package: "3528-21",
    description: "KEMET polarized tantalum capacitor, 10 µF 25 V",
    source: "KEMET T2005 T491 polarity and case B https://content.kemet.com/datasheets/KEM_T2005_T491.pdf",
    land_reference: "KEMET T2005 T491 Table 2 density B https://content.kemet.com/datasheets/KEM_T2005_T491.pdf#page=15",
    body: [3500, 2800, 2100],
    courtyard: [5220, 3500],
    terminals: &[
        ("+", Kind::Passive, [-1460, 0], [1800, 2230]),
        ("−", Kind::Passive, [1460, 0], [1800, 2230]),
    ],
    artwork: Artwork::Capacitor,
    marks: &[
        ([-1900, -1500], [-1500, -1500]),
        ([-1700, -1700], [-1700, -1300]),
    ],
};

const MBR0520: Spec = Spec {
    id: "MBR0520LT1G",
    drill: None,
    package: "SOD-123",
    description: "onsemi Schottky rectifier, SOD-123",
    source: "onsemi MBR0520LT1/D Rev 7, pin 1 cathode https://www.onsemi.com/download/data-sheet/pdf/mbr0520lt1-d.pdf#page=4",
    land_reference: "Etchline nominal lands for onsemi case 425 issue H",
    body: [2690, 1600, 1170],
    courtyard: [4600, 2100],
    terminals: &[
        ("K", Kind::Passive, [-1650, 0], [1200, 900]),
        ("A", Kind::Passive, [1650, 0], [1200, 900]),
    ],
    artwork: Artwork::Box,
    marks: &[([-1220, -700], [-1220, 700])],
};

const PESD5V: Spec = Spec {
    id: "PESD5V0S1BA",
    drill: None,
    package: "SOD323",
    description: "Nexperia bidirectional single-line ESD protection diode",
    source: "Nexperia PESD5V0S1BA product data sheet rev 6 https://assets.nexperia.com/documents/data-sheet/PESD5V0S1BA.pdf",
    land_reference: "Etchline nominal reflow lands using the Nexperia SOD323 package outline",
    body: [1700, 1250, 950],
    courtyard: [3050, 1650],
    terminals: &[
        ("IO1", Kind::Passive, [-1100, 0], [600, 500]),
        ("IO2", Kind::Passive, [1100, 0], [600, 500]),
    ],
    artwork: Artwork::Box,
    marks: &[],
};

const TPD4: Spec = Spec {
    id: "TPD4EUSB30",
    drill: None,
    package: "DQA0010A",
    description: "TI four-channel ESD array for two USB differential pairs",
    source: "Texas Instruments TPD4EUSB30 data sheet and DQA0010A drawing https://www.ti.com/lit/ds/symlink/tpd4eusb30.pdf",
    land_reference: "Texas Instruments DQA0010A example board layout https://www.ti.com/lit/ds/symlink/tpd4eusb30.pdf",
    body: [1000, 2500, 550],
    courtyard: [1900, 3000],
    terminals: &[
        ("D1+", Kind::Bidirectional, [-418, -1000], [565, 200]),
        ("D1−", Kind::Bidirectional, [-418, -500], [565, 200]),
        ("GND", Kind::PowerIn, [-418, 0], [565, 400]),
        ("D2+", Kind::Bidirectional, [-418, 500], [565, 200]),
        ("D2−", Kind::Bidirectional, [-418, 1000], [565, 200]),
        ("NC", Kind::NoConnect, [418, 1000], [565, 200]),
        ("NC", Kind::NoConnect, [418, 500], [565, 200]),
        ("GND", Kind::PowerIn, [418, 0], [565, 400]),
        ("NC", Kind::NoConnect, [418, -500], [565, 200]),
        ("NC", Kind::NoConnect, [418, -1000], [565, 200]),
    ],
    artwork: Artwork::Box,
    marks: &[([-600, -1330], [-350, -1330])],
};

const MMBT3904: Spec = Spec {
    id: "MMBT3904LT1G",
    drill: None,
    package: "SOT-23",
    description: "onsemi general-purpose NPN transistor",
    source: "onsemi MMBT3904L data sheet, case 318 style 6 https://www.onsemi.com/download/data-sheet/pdf/mmbt3904lt1-d.pdf",
    land_reference: "Etchline nominal SOT-23 land pattern, 1.9 mm pitch on the paired leads",
    body: [1300, 2900, 1000],
    courtyard: [3400, 3400],
    terminals: &[
        ("B", Kind::Input, [-1050, -950], [950, 800]),
        ("E", Kind::Passive, [-1050, 950], [950, 800]),
        ("C", Kind::Passive, [1050, 0], [950, 800]),
    ],
    artwork: Artwork::Box,
    marks: &[([-1050, -1510], [-750, -1510])],
};

const BSS138N: Spec = Spec {
    id: "BSS138N",
    drill: None,
    package: "PG-SOT-23",
    description: "Infineon N-channel logic-level MOSFET",
    source: "Infineon BSS138N data sheet, PG-SOT-23 https://www.infineon.com/assets/row/public/documents/24/49/infineon-bss138n-ds-en.pdf",
    land_reference: "Etchline nominal SOT-23 land pattern, 1.9 mm pitch on the paired leads",
    body: [1300, 2900, 1000],
    courtyard: [3400, 3400],
    terminals: &[
        ("G", Kind::Input, [-1050, -950], [950, 800]),
        ("S", Kind::Passive, [-1050, 950], [950, 800]),
        ("D", Kind::Passive, [1050, 0], [950, 800]),
    ],
    artwork: Artwork::Box,
    marks: &[([-1050, -1510], [-750, -1510])],
};

const TPS736: Spec = Spec {
    id: "TPS73633DBVR",
    drill: None,
    package: "SOT-23-5",
    description: "TI 3.3 V fixed linear regulator, active-high enable and noise-reduction bypass",
    source: "Texas Instruments TPS736 data sheet, fixed DBV pin table https://www.ti.com/lit/ds/symlink/tps736.pdf",
    land_reference: "Etchline nominal DBV SOT-23-5 footprint with 0.95 mm pitch",
    body: [1600, 2900, 1200],
    courtyard: [3700, 3400],
    terminals: &[
        ("IN", Kind::PowerIn, [-1100, -950], [1150, 600]),
        ("GND", Kind::PowerIn, [-1100, 0], [1150, 600]),
        ("EN", Kind::Input, [-1100, 950], [1150, 600]),
        ("NR", Kind::Passive, [1100, 950], [1150, 600]),
        ("OUT", Kind::PowerOut, [1100, -950], [1150, 600]),
    ],
    artwork: Artwork::Box,
    marks: &[([-1400, -1490], [-1150, -1490])],
};

const TPS7A49: Spec = Spec {
    id: "TPS7A4901DGNR",
    drill: None,
    package: "DGN PowerPAD",
    description: "TI adjustable low-noise linear regulator, exposed ground paddle",
    source: "Texas Instruments TPS7A49 data sheet and DGN pin table https://www.ti.com/lit/ds/symlink/tps7a49.pdf",
    land_reference: "Etchline nominal 0.65 mm-pitch DGN package lands with a reduced exposed-pad aperture",
    body: [3000, 3000, 1100],
    courtyard: [5500, 3700],
    terminals: &[
        ("OUT", Kind::PowerOut, [-2050, -975], [1200, 380]),
        ("NC", Kind::NoConnect, [-2050, -325], [1200, 380]),
        ("FB", Kind::Input, [-2050, 325], [1200, 380]),
        ("GND", Kind::PowerIn, [-2050, 975], [1200, 380]),
        ("EN", Kind::Input, [2050, 975], [1200, 380]),
        ("NR", Kind::Passive, [2050, 325], [1200, 380]),
        ("IN", Kind::PowerIn, [2050, -325], [1200, 380]),
        ("NC", Kind::NoConnect, [2050, -975], [1200, 380]),
        ("EP/GND", Kind::PowerIn, [0, 0], [1500, 2000]),
    ],
    artwork: Artwork::Box,
    marks: &[([-1750, -1500], [-1430, -1500])],
};

const PCA9306: Spec = Spec {
    id: "PCA9306DCTR",
    drill: None,
    package: "DCT SSOP-8",
    description: "TI bidirectional I2C voltage translator, two reference domains and active-high enable",
    source: "Texas Instruments PCA9306 data sheet and DCT pin table https://www.ti.com/lit/ds/symlink/pca9306.pdf",
    land_reference: "Etchline nominal DCT SSOP-8 lands at 0.65 mm pitch",
    body: [2000, 2950, 1100],
    courtyard: [4600, 3450],
    terminals: &[
        ("GND", Kind::PowerIn, [-1650, -975], [1000, 350]),
        ("VREF1", Kind::PowerIn, [-1650, -325], [1000, 350]),
        ("SCL1", Kind::Bidirectional, [-1650, 325], [1000, 350]),
        ("SDA1", Kind::Bidirectional, [-1650, 975], [1000, 350]),
        ("SDA2", Kind::Bidirectional, [1650, 975], [1000, 350]),
        ("SCL2", Kind::Bidirectional, [1650, 325], [1000, 350]),
        ("VREF2", Kind::PowerIn, [1650, -325], [1000, 350]),
        ("EN", Kind::Input, [1650, -975], [1000, 350]),
    ],
    artwork: Artwork::Box,
    marks: &[([-1400, -1480], [-1090, -1480])],
};

const SN65: Spec = Spec {
    id: "SN65HVD3082EDR",
    drill: None,
    package: "SOIC-8",
    description: "TI half-duplex RS-485 transceiver, active-high driver enable",
    source: "Texas Instruments SN65HVD3082E data sheet pin functions https://www.ti.com/lit/ds/symlink/sn65hvd3082e.pdf",
    land_reference: "Etchline nominal D-package 1.27 mm SOIC lands",
    body: [3900, 4900, 1750],
    courtyard: [7300, 5600],
    terminals: &[
        ("R", Kind::Output, [-2700, -1905], [1550, 600]),
        ("/RE", Kind::Input, [-2700, -635], [1550, 600]),
        ("DE", Kind::Input, [-2700, 635], [1550, 600]),
        ("D", Kind::Input, [-2700, 1905], [1550, 600]),
        ("GND", Kind::PowerIn, [2700, 1905], [1550, 600]),
        ("A", Kind::Bidirectional, [2700, 635], [1550, 600]),
        ("B", Kind::Bidirectional, [2700, -635], [1550, 600]),
        ("VCC", Kind::PowerIn, [2700, -1905], [1550, 600]),
    ],
    artwork: Artwork::Box,
    marks: &[([-2500, -2510], [-2200, -2510])],
};

const JST_PH2: Spec = Spec {
    id: "B2B-PH-K-S",
    drill: Some(700),
    package: "JST PH top-entry",
    description: "JST PH keyed 2-contact through-hole wire header",
    source: "JST PH series page 2 top-entry header https://www.jst.com/wp-content/uploads/2021/08/ePH-new.pdf",
    land_reference: "JST PH layout 2.0 mm pitch and nominal 0.7 mm plated holes https://www.jst.com/wp-content/uploads/2021/08/ePH-new.pdf",
    body: [5900, 4500, 6000],
    courtyard: [6500, 5100],
    terminals: &[
        ("1", Kind::Passive, [-1000, 0], [1450, 1450]),
        ("2", Kind::Passive, [1000, 0], [1450, 1450]),
    ],
    artwork: Artwork::Connector,
    marks: &[
        ([-2400, -1800], [-1250, -1800]),
        ([-2400, -1800], [-2400, -950]),
    ],
};

const ARM_SWD: Spec = Spec {
    id: "CORTEX-SWD-10",
    drill: Some(650),
    package: "Cortex Debug 2×5 1.27 mm",
    description: "Arm Cortex Debug connector, through-hole implementation with position 7 keyed",
    source: "Arm Cortex Debug Connector specification KAN339 https://documentation-service.arm.com/static/5fce6c49e167456a35b36af1",
    land_reference: "Etchline nominal through-hole lands at Arm's 1.27 mm contact pitch",
    body: [4780, 6350, 5500],
    courtyard: [5300, 6900],
    terminals: &[
        ("VTref", Kind::PowerIn, [-635, -2540], [1000, 1000]),
        ("SWDIO", Kind::Bidirectional, [635, -2540], [1000, 1000]),
        ("GND", Kind::PowerIn, [-635, -1270], [1000, 1000]),
        ("SWDCLK", Kind::Input, [635, -1270], [1000, 1000]),
        ("GND", Kind::PowerIn, [-635, 0], [1000, 1000]),
        ("SWO", Kind::Output, [635, 0], [1000, 1000]),
        ("KEY", Kind::NoConnect, [-635, 1270], [0, 0]),
        ("NC/TDI", Kind::Input, [635, 1270], [1000, 1000]),
        ("GNDDetect", Kind::PowerIn, [-635, 2540], [1000, 1000]),
        ("nRESET", Kind::Bidirectional, [635, 2540], [1000, 1000]),
    ],
    artwork: Artwork::Connector,
    marks: &[([-1100, -3020], [-500, -3020])],
};

const USB4125: Spec = Spec {
    id: "USB4125-GF-A",
    drill: None,
    package: "USB4125 hybrid SMT/through-hole",
    description: "GCT USB-C charge-only receptacle with four soldered shield stakes",
    source: "GCT USB4125 product drawing A4 https://www.mouser.com/catalog/specsheets/GCT_USB4125_Product_Drawing.pdf",
    land_reference: "GCT USB4125 recommended PCB layout, corroborated by the KiCad USB4125 footprint",
    body: [8940, 6800, 3160],
    courtyard: [10100, 8200],
    terminals: &[
        ("GND", Kind::PowerIn, [-2750, -3080], [800, 1200]),
        ("VBUS", Kind::PowerIn, [-1520, -3080], [760, 1200]),
        ("CC1", Kind::Bidirectional, [-500, -3080], [700, 1200]),
        ("CC2", Kind::Bidirectional, [500, -3080], [700, 1200]),
        ("VBUS", Kind::PowerIn, [1520, -3080], [760, 1200]),
        ("GND", Kind::PowerIn, [2750, -3080], [800, 1200]),
        ("Shield", Kind::Passive, [-4320, -3000], [1100, 1700]),
        ("Shield", Kind::Passive, [4320, -3000], [1100, 1700]),
        ("Shield", Kind::Passive, [-4320, 800], [1100, 1700]),
        ("Shield", Kind::Passive, [4320, 800], [1100, 1700]),
    ],
    artwork: Artwork::Connector,
    marks: &[],
};

pub(crate) fn spec(id: &str) -> Option<&'static Spec> {
    ALL.iter().find(|spec| spec.id == id)
}

fn centered(size: Point) -> Rect {
    let min = size.map(|width| -width / 2);
    Rect {
        min,
        max: [min[0] + size[0], min[1] + size[1]],
    }
}

impl Spec {
    fn pin_number(&self, index: usize) -> String {
        if self.id == USB4125.id {
            [
                "B12", "B9", "A5", "B5", "A9", "A12", "SH1", "SH2", "SH3", "SH4",
            ][index]
                .into()
        } else {
            (index + 1).to_string()
        }
    }

    pub(super) fn mounting(&self) -> Assembly {
        if self.drill.is_some() {
            Assembly::ThroughHole
        } else {
            Assembly::Smd
        }
    }

    pub(super) fn body(&self) -> Body {
        Body {
            profile: centered([self.body[0], self.body[1]]),
            height: self.body[2],
        }
    }

    pub(super) fn footprint(&self) -> Footprint {
        let pads = self
            .terminals
            .iter()
            .enumerate()
            .filter(|(_, (_, _, _, size))| *size != [0, 0])
            .map(|(index, (_, _, at, size))| {
                let mut spec = super::pad(*at, size[0].min(size[1]), self.drill);
                spec.shape = Some(Land {
                    size: *size,
                    corner_radius: 0,
                    rotation_mdeg: 0,
                    trapezoid_delta: None,
                    polygon: None,
                });
                if self.id == TPS7A49.id && index == 8 {
                    spec.apertures.paste_expansion = Some(-200);
                }
                if self.id == USB4125.id && index >= 6 {
                    spec.drill = Some(600);
                    spec.slot = Some(crate::pad_geometry::Slot {
                        center: *at,
                        width: 600,
                        length: 1200,
                        rotation_mdeg: 90_000,
                    });
                }
                (self.pin_number(index), spec)
            })
            .collect();
        Footprint {
            id: self.id.into(),
            revision: 1,
            description: self.description.into(),
            source: self.source.into(),
            pads,
            assembly: Some(self.mounting()),
            geometry: FootprintGeometry {
                body: Some(self.body()),
                courtyard: Some(centered(self.courtyard)),
                silk: self
                    .marks
                    .iter()
                    .map(|(a, b)| SilkLine {
                        a: *a,
                        b: *b,
                        width: 120,
                        side: Side::Top,
                    })
                    .collect(),
                ..FootprintGeometry::default()
            },
            metadata: Default::default(),
        }
    }

    pub(crate) fn symbol(&self) -> Definition {
        let rows = self.terminals.len().div_ceil(2);
        let pins = self
            .terminals
            .iter()
            .enumerate()
            .map(|(index, (label, kind, _, size))| {
                let number = self.pin_number(index);
                Pin {
                    pad: (*size != [0, 0]).then(|| number.clone()),
                    number,
                    label: (*label).into(),
                    at: [
                        if index < rows { -48 } else { 48 },
                        (index % rows) as i32 * 24,
                    ],
                    kind: *kind,
                    required: false,
                }
            })
            .collect();
        Definition {
            name: self.id.into(),
            pins,
            artwork: self.artwork,
        }
    }
}
