mod dense;

use super::{Artwork, Kind, Pose, Sheet, Symbol};
use crate::model::{Point, Side, placed_point};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

const INK: &str = "#172637";
const NET: &str = "#006652";
const MUTED: &str = "#40596b";
const PAPER: &str = "#fcfdfc";
const ACTIVE: &str = "#a34300";

fn text_width(value: &str, size: i32) -> i32 {
    // Reserve a full em for glyphs that can use a fallback font.
    value
        .chars()
        .map(|c| {
            if c.is_ascii() {
                (size * 2 + 2) / 3
            } else {
                size
            }
        })
        .sum()
}

#[derive(Debug, Clone, Copy)]
struct Bounds {
    min: Point,
    max: Point,
}

impl Bounds {
    fn at(point: Point) -> Self {
        Self {
            min: point,
            max: point,
        }
    }

    fn include(&mut self, point: Point) {
        for (axis, value) in point.into_iter().enumerate() {
            self.min[axis] = self.min[axis].min(value);
            self.max[axis] = self.max[axis].max(value);
        }
    }

    fn overlaps(self, other: Self) -> bool {
        (0..2).all(|axis| self.min[axis] < other.max[axis] && other.min[axis] < self.max[axis])
    }

    fn translated(mut self, at: Point) -> Self {
        for (i, offset) in at.into_iter().enumerate() {
            self.min[i] += offset;
            self.max[i] += offset;
        }
        self
    }

    fn padded(mut self, margin: i32) -> Self {
        for axis in 0..2 {
            self.min[axis] -= margin;
            self.max[axis] += margin;
        }
        self
    }
}

struct Drawing {
    xml: String,
    bounds: Bounds,
    measure: bool,
    ink: Vec<(String, Bounds)>,
}

impl Drawing {
    fn new(at: Point, measure: bool) -> Self {
        Self {
            xml: String::new(),
            bounds: Bounds::at(at),
            measure,
            ink: Vec::new(),
        }
    }

    fn line(&mut self, a: Point, b: Point, color: &str) {
        self.bounds.include(a);
        self.bounds.include(b);
        if !self.measure {
            let [x1, y1] = a;
            let [x2, y2] = b;
            writeln!(
                self.xml,
                r#"<line x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke="{color}"/>"#
            )
            .unwrap();
        }
    }

    fn rect(&mut self, a: Point, b: Point, fill: &str) {
        self.bounds.include(a);
        self.bounds.include(b);
        if !self.measure {
            let [x, y] = [a[0].min(b[0]), a[1].min(b[1])];
            let [width, height] = [(a[0] - b[0]).abs(), (a[1] - b[1]).abs()];
            writeln!(self.xml, r#"<rect x="{x}" y="{y}" width="{width}" height="{height}" rx="2" fill="{fill}" stroke="{INK}"/>"#).unwrap();
        }
    }

    fn body(&mut self, a: Point, b: Point, fill: &str) {
        self.rect(a, b, fill);
        if !self.measure {
            let mut bounds = Bounds::at(a);
            bounds.include(b);
            self.ink.push((String::new(), bounds));
        }
    }

    fn text(&mut self, at: Point, value: &str, size: i32, anchor: i32, color: &str, class: &str) {
        self.oriented_text(at, value, size, [anchor, 0], color, class);
    }

    fn oriented_text(
        &mut self,
        [x, y]: Point,
        value: &str,
        size: i32,
        [anchor, rotation]: [i32; 2],
        color: &str,
        class: &str,
    ) {
        let width = text_width(value, size);
        let left = match anchor {
            -1 => -width,
            1 => 0,
            _ => -width / 2,
        };
        let bounds = if rotation == -90 {
            Bounds {
                min: [x - size, y - left - width],
                max: [x + 3, y - left],
            }
        } else {
            Bounds {
                min: [x + left, y - size],
                max: [x + left + width, y + 3],
            }
        };
        self.bounds.include(bounds.min);
        self.bounds.include(bounds.max);
        if !self.measure {
            self.ink.push((value.into(), bounds));
            let anchor = match anchor {
                -1 => "end",
                1 => "start",
                _ => "middle",
            };
            let transform = if rotation == -90 {
                format!(r#" transform="rotate(-90 {x} {y})""#)
            } else {
                String::new()
            };
            writeln!(self.xml,
                r#"<text class="{class}" x="{x}" y="{y}" font-size="{size}" text-anchor="{anchor}" fill="{color}"{transform}>{}</text>"#,
                escape(value)).unwrap();
        }
    }
}

pub(super) fn escape(value: &str) -> String {
    let mut xml = String::new();
    for c in value.chars() {
        match c {
            '&' => xml.push_str("&amp;"),
            '<' => xml.push_str("&lt;"),
            '>' => xml.push_str("&gt;"),
            '"' => xml.push_str("&quot;"),
            c if !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}') => xml.push(c),
            _ => xml.push('\u{fffd}'),
        }
    }
    xml
}

fn body(symbol: &Symbol<'_>) -> Bounds {
    let pins = &symbol.definition.pins;
    let single_side_width = pins
        .iter()
        .map(|pin| pin.label.chars().count() as i32 * 13 + 24)
        .max()
        .unwrap_or_default()
        .max(128);
    let left_pin = pins.iter().map(|pin| pin.at[0]).filter(|x| *x < 0).max();
    let right_pin = pins.iter().map(|pin| pin.at[0]).filter(|x| *x > 0).min();
    let max_lead = left_pin
        .zip(right_pin)
        .map_or(i32::MAX, |(left, right)| (right - left - 8).max(0) / 2);
    let lead = |side| {
        pins.iter()
            .filter(|pin| pin.at[0].signum() == side)
            .map(|pin| pin.number.len() as i32 * 8 + 8)
            .max()
            .unwrap_or_default()
            .max(28)
            .min(max_lead)
    };
    let left = left_pin.map_or_else(
        || right_pin.unwrap_or(60) - lead(1) - single_side_width,
        |x| x + lead(-1),
    );
    let right = right_pin.map_or(left + single_side_width, |x| x - lead(1));
    Bounds {
        min: [
            left.min(right - 8),
            pins.iter().map(|pin| pin.at[1]).min().unwrap_or(0) - 16,
        ],
        max: [
            right.max(left + 8),
            pins.iter().map(|pin| pin.at[1]).max().unwrap_or(0) + 16,
        ],
    }
}

fn draw_symbol(
    sheet: &Sheet<'_>,
    symbol: &Symbol<'_>,
    pose: Pose,
    measure: bool,
    wired: &BTreeSet<String>,
) -> Drawing {
    let mut draw = Drawing::new(pose.at, measure);
    let pt = |p| placed_point(p, pose.at, pose.rotation, Side::Top);
    let artwork = symbol.definition.artwork;
    let passive = matches!(
        artwork,
        Artwork::Capacitor | Artwork::Resistor | Artwork::Led
    );
    let bounds = body(symbol);
    if !measure {
        writeln!(
            draw.xml,
            r#"<g data-reference="{}">"#,
            escape(symbol.reference)
        )
        .unwrap();
    }
    match artwork {
        Artwork::Capacitor => {
            for x in [-4, 4] {
                draw.line(pt([x, -13]), pt([x, 13]), INK);
            }
        }
        Artwork::Resistor => draw.body(pt([-18, -9]), pt([18, 9]), PAPER),
        Artwork::Led => {
            for (a, b) in [
                ([-12, -11], [-12, 11]),
                ([-12, 11], [11, 0]),
                ([11, 0], [-12, -11]),
                ([11, -11], [11, 11]),
                ([-8, -16], [0, -23]),
                ([3, -16], [11, -23]),
                ([-5, -23], [0, -23]),
                ([0, -23], [0, -18]),
                ([6, -23], [11, -23]),
                ([11, -23], [11, -18]),
            ] {
                draw.line(pt(a), pt(b), INK);
            }
        }
        _ => draw.body(pt(bounds.min), pt(bounds.max), "#edf2f4"),
    }
    if !measure && matches!(artwork, Artwork::Capacitor | Artwork::Led) {
        draw.ink.push((String::new(), draw.bounds.padded(1)));
    }
    let heading_x = (draw.bounds.min[0] + draw.bounds.max[0]) / 2;
    let top = draw.bounds.min[1];

    for pin in &symbol.definition.pins {
        let endpoint = format!("{}.{}", symbol.reference, pin.number);
        let side = pin.at[0].signum();
        let edge = match artwork {
            Artwork::Capacitor => side * 4,
            Artwork::Resistor => side * 18,
            Artwork::Led if side < 0 => -12,
            Artwork::Led => 11,
            _ if side < 0 => bounds.min[0],
            _ => bounds.max[0],
        };
        let [x, y] = pin.at;
        let tip = pt(pin.at);
        let inside = pt([edge, y]);
        let outward = pt([x + side, y]);
        let dx = outward[0] - tip[0];
        let dy = outward[1] - tip[1];
        let text_rotation = -90 * dy.abs();
        let nets = symbol
            .mapped_pad(pin)
            .map_or(&[][..], |pad| sheet.nets_for(symbol.reference, pad));
        let marked = sheet.no_connects.contains(&endpoint) || pin.kind == Kind::NoConnect;
        if !measure {
            writeln!(
                draw.xml,
                r#"<g data-pin="{}" data-pad="{}" data-nets="{}">"#,
                escape(&endpoint),
                escape(pin.pad.as_deref().unwrap_or("")),
                escape(&nets.join(" "))
            )
            .unwrap();
        }

        if !measure && sheet.focus_pin.as_deref() == Some(&endpoint) {
            let [cx, cy] = tip;
            writeln!(draw.xml,r##"<circle class="erc-pin-focus" cx="{cx}" cy="{cy}" r="9" stroke="#b51b47" stroke-width="2.5" fill="none"/>"##).unwrap();
            draw.bounds.include([cx - 10, cy - 10]);
            draw.bounds.include([cx + 10, cy + 10]);
        }
        let highlighted = sheet
            .focus_net
            .as_deref()
            .is_some_and(|net| nets.contains(&net));
        if highlighted && !measure {
            let [cx, cy] = tip;
            writeln!(draw.xml,r#"<circle class="resolved-net-highlight" cx="{cx}" cy="{cy}" r="6" stroke="{ACTIVE}" fill="none"/>"#).unwrap();
        }
        draw.line(
            inside,
            tip,
            if highlighted {
                ACTIVE
            } else if nets.is_empty() {
                INK
            } else {
                NET
            },
        );
        if artwork == Artwork::Connector && !measure {
            let [cx, cy] = inside;
            writeln!(
                draw.xml,
                r#"<circle cx="{cx}" cy="{cy}" r="2.5" fill="{INK}"/>"#
            )
            .unwrap();
        }
        draw.oriented_text(
            [
                (tip[0] + inside[0]) / 2 - dy.abs() * 5,
                (tip[1] + inside[1]) / 2 - dx.abs() * 5,
            ],
            &pin.number,
            10,
            [0, text_rotation],
            INK,
            "pin-number",
        );
        if !passive {
            let label = pt([edge - side * 9, y]);
            draw.oriented_text(
                [label[0] + dy.abs() * 5, label[1] + dx.abs() * 5],
                &pin.label,
                12,
                [dy - dx, text_rotation],
                INK,
                "pin-label",
            );
        }

        if !nets.is_empty() && !wired.contains(&endpoint) {
            let (at, orientation) =
                if let Some(at) = sheet.labels.get(&endpoint).filter(|_| !measure) {
                    let anchor = if at[0] < tip[0] { -1 } else { 1 };
                    let end = [at[0] - anchor * 4, at[1] - 4];
                    let elbow = [end[0], tip[1]];
                    draw.line(tip, elbow, NET);
                    draw.line(elbow, end, NET);
                    (*at, [anchor, 0])
                } else {
                    let end = [tip[0] + dx * 9, tip[1] + dy * 9];
                    draw.line(tip, end, NET);
                    (
                        [
                            end[0] + dx * 4 + dy.abs() * 4,
                            end[1] + dy * 4 + dx.abs() * 4,
                        ],
                        [dx - dy, text_rotation],
                    )
                };
            draw.oriented_text(at, &nets.join(" / "), 12, orientation, NET, "net-label");
        }
        if marked {
            let [x, y] = tip;
            draw.line([x - 4, y - 4], [x + 4, y + 4], "#8e2732");
            draw.line([x - 4, y + 4], [x + 4, y - 4], "#8e2732");
        }
        if !measure {
            draw.xml.push_str("</g>\n");
        }
    }
    // Keep IDs and descriptions separate. Symbol definitions without a value
    // expose the catalog name and stable part ID.
    let heading_y = top - 12;
    let name = symbol.definition.name.as_str();
    draw.text(
        [heading_x, heading_y - 16],
        symbol.reference,
        16,
        0,
        INK,
        "reference",
    );
    if name == symbol.part {
        draw.text([heading_x, heading_y], symbol.part, 11, 0, MUTED, "part");
    } else {
        let leading = text_width(name, 12) + 9;
        let start = heading_x - (leading + text_width(symbol.part, 11)) / 2;
        draw.text([start, heading_y], name, 12, 1, INK, "value");
        draw.text(
            [start + leading, heading_y],
            symbol.part,
            11,
            1,
            MUTED,
            "part",
        );
    }
    if !symbol.placed {
        draw.text(
            [heading_x, draw.bounds.max[1] + 15],
            "Unplaced",
            11,
            0,
            MUTED,
            "placement-status",
        );
    }
    if !measure {
        draw.xml.push_str("</g>\n");
    }
    draw
}

struct Endpoint {
    symbol: usize,
    id: String,
    at: Point,
    direct: bool,
}

fn connections(sheet: &Sheet<'_>) -> BTreeMap<String, Vec<Endpoint>> {
    let mut nets = BTreeMap::<String, Vec<Endpoint>>::new();
    for (index, symbol) in sheet.symbols.iter().enumerate() {
        for pin in &symbol.definition.pins {
            let Some(pad) = symbol.mapped_pad(pin) else {
                continue;
            };
            let names = sheet.nets_for(symbol.reference, pad);
            let id = format!("{}.{}", symbol.reference, pin.number);
            for net in names {
                nets.entry((*net).to_owned()).or_default().push(Endpoint {
                    symbol: index,
                    id: id.clone(),
                    at: pin.at,
                    direct: names.len() == 1
                        && pin.kind != Kind::NoConnect
                        && !sheet.no_connects.contains(&id)
                        && !sheet.labels.contains_key(&id),
                });
            }
        }
    }
    nets
}

fn point(pose: Pose, local: Point) -> Point {
    placed_point(local, pose.at, pose.rotation, Side::Top)
}

fn direction(pose: Pose, at: Point) -> Point {
    let tip = point(pose, at);
    let step = point(pose, [at[0] + at[0].signum(), at[1]]);
    [step[0] - tip[0], step[1] - tip[1]]
}

fn supply(net: &str) -> bool {
    [
        "GND", "VBUS", "VCC", "VDD", "VSS", "VIN", "3V3", "V3V3", "5V",
    ]
    .iter()
    .any(|name| net.eq_ignore_ascii_case(name))
}

pub(super) fn arrange(sheet: &mut Sheet<'_>) {
    if sheet
        .symbols
        .iter()
        .all(|s| sheet.layout.contains_key(s.reference))
    {
        return;
    }
    let nets = connections(sheet);
    if sheet.symbols.len() >= 12
        && sheet.layout.is_empty()
        && sheet.labels.is_empty()
        && dense::arrange(sheet, &nets)
    {
        return;
    }
    let mut occupied: BTreeMap<_, _> = sheet
        .symbols
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            sheet.layout.get(s.reference).map(|pose| {
                (
                    i,
                    draw_symbol(sheet, s, *pose, false, &BTreeSet::new()).bounds,
                )
            })
        })
        .collect();
    let kind = |s: &Symbol<'_>| match s.definition.artwork {
        Artwork::Box => 0,
        Artwork::Connector => 1,
        Artwork::Generic => 2,
        _ => 3,
    };
    let mut supply_only = vec![false; sheet.symbols.len()];
    let mut signal = vec![false; sheet.symbols.len()];
    for (net, endpoints) in &nets {
        let supply = supply(net);
        for pin in endpoints {
            if supply {
                supply_only[pin.symbol] = true;
            } else {
                signal[pin.symbol] = true;
            }
        }
    }
    for (i, symbol) in sheet.symbols.iter().enumerate() {
        supply_only[i] &= !signal[i] && matches!(symbol.definition.artwork, Artwork::Capacitor);
    }
    let mut missing: BTreeSet<_> = (0..sheet.symbols.len())
        .filter(|i| !occupied.contains_key(i))
        .collect();
    while !missing.is_empty() {
        let unplaced = &missing;
        let link = nets
            .iter()
            .filter(|(_, endpoints)| endpoints.len() <= 8)
            .flat_map(|(net, endpoints)| {
                endpoints
                    .iter()
                    .filter(|pin| occupied.contains_key(&pin.symbol))
                    .flat_map(move |anchor| {
                        endpoints
                            .iter()
                            .filter(|pin| unplaced.contains(&pin.symbol))
                            .map(move |pin| (net, endpoints.len(), anchor, pin))
                    })
            })
            .min_by_key(|(net, count, anchor, pin)| {
                (
                    supply_only[pin.symbol],
                    net.eq_ignore_ascii_case("gnd"),
                    *count,
                    kind(&sheet.symbols[pin.symbol]),
                    sheet.symbols[anchor.symbol].reference,
                    net.as_str(),
                    pin.id.as_str(),
                )
            });
        let index = link.map(|(_, _, _, pin)| pin.symbol).unwrap_or_else(|| {
            *missing
                .iter()
                .min_by_key(|i| (kind(&sheet.symbols[**i]), sheet.symbols[**i].reference))
                .unwrap()
        });
        let symbol = &sheet.symbols[index];
        let mut pose = Pose {
            at: [0, 0],
            rotation: 0,
        };
        if let Some((_, _, anchor, pin)) = link {
            let neighbor = sheet.layout[sheet.symbols[anchor.symbol].reference];
            let dir = direction(neighbor, anchor.at)[0];
            if dir != 0 && pin.at[0].signum() == dir {
                pose.rotation = 180;
            }
            let [x, y] = point(neighbor, anchor.at);
            let local = point(pose, pin.at);
            pose.at = [x + dir * 36 - local[0], y - local[1]];
        } else if matches!(symbol.definition.artwork, Artwork::Connector) {
            pose.rotation = 180;
        }
        if supply_only[index] {
            pose.rotation = 0;
        }
        let extent = draw_symbol(
            sheet,
            symbol,
            Pose { at: [0, 0], ..pose },
            true,
            &BTreeSet::new(),
        )
        .bounds;
        let clear = |at| {
            let candidate = extent.translated(at).padded(9);
            occupied.values().all(|bounds| !candidate.overlaps(*bounds))
        };
        let origin = pose.at;
        let side = link
            .map_or(1, |(_, _, anchor, _)| {
                direction(
                    sheet.layout[sheet.symbols[anchor.symbol].reference],
                    anchor.at,
                )[0]
            })
            .clamp(-1, 1);
        let side = if side == 0 { 1 } else { side };
        let linked_at = [0, 48, -48, 96, -96, 144, -144].into_iter().find_map(|dy| {
            (0..=7)
                .map(|column| [origin[0] + side * column * 24, origin[1] + dy])
                .find(|&at| clear(at))
        });
        let fallback = || {
            [
                -extent.min[0],
                occupied
                    .values()
                    .map(|b| b.max[1])
                    .max()
                    .unwrap_or_default()
                    + 32
                    - extent.min[1],
            ]
        };
        pose.at = if supply_only[index] {
            let baseline = occupied
                .iter()
                .filter(|(i, _)| !supply_only[**i])
                .map(|(_, bounds)| bounds.max[1])
                .max()
                .unwrap_or_default()
                + 36;
            let left = occupied
                .values()
                .map(|b| b.min[0])
                .min()
                .unwrap_or_default();
            let at = [left - extent.min[0], baseline - extent.min[1]];
            (0..=48)
                .map(|step| [at[0] + 24 * step, at[1]])
                .find(|&at| clear(at))
                .unwrap_or_else(fallback)
        } else {
            linked_at.unwrap_or_else(fallback)
        };
        occupied.insert(index, extent.translated(pose.at));
        sheet.layout.insert(symbol.reference.into(), pose);
        missing.remove(&index);
    }
}

struct Wire {
    a: Point,
    b: Point,
    net: String,
    pins: [String; 2],
}

fn wires(sheet: &Sheet<'_>) -> Vec<Wire> {
    let mut net_counts = BTreeMap::new();
    for names in sheet.nets.values() {
        for name in names {
            *net_counts.entry(*name).or_insert(0) += 1;
        }
    }
    let occupied: Vec<_> = sheet
        .symbols
        .iter()
        .map(|symbol| {
            draw_symbol(
                sheet,
                symbol,
                sheet.layout[symbol.reference],
                false,
                &BTreeSet::new(),
            )
            .bounds
        })
        .collect();
    let mut wires: Vec<Wire> = Vec::new();
    for (net, endpoints) in connections(sheet) {
        let [first, second] = endpoints.as_slice() else {
            continue;
        };
        if net_counts.get(net.as_str()) != Some(&2)
            || !first.direct
            || !second.direct
            || first.symbol == second.symbol
        {
            continue;
        }
        let place = |pin: &Endpoint| sheet.layout[sheet.symbols[pin.symbol].reference];
        let a = point(place(first), first.at);
        let b = point(place(second), second.at);
        let delta = [b[0] - a[0], b[1] - a[1]];
        let length = delta[0].abs() + delta[1].abs();
        if !(16..=225).contains(&length)
            || delta != direction(place(first), first.at).map(|d| d * length)
            || delta != direction(place(second), second.at).map(|d| -d * length)
        {
            continue;
        }
        let area = |a, b| {
            let mut bounds = Bounds::at(a);
            bounds.include(b);
            bounds.padded(3)
        };
        let bounds = area(a, b);
        if occupied
            .iter()
            .enumerate()
            .any(|(i, other)| i != first.symbol && i != second.symbol && bounds.overlaps(*other))
            || wires
                .iter()
                .any(|wire| bounds.overlaps(area(wire.a, wire.b)))
        {
            continue;
        }
        wires.push(Wire {
            a,
            b,
            net,
            pins: [first.id.clone(), second.id.clone()],
        });
    }
    wires
}

fn drawings(sheet: &Sheet<'_>, wires: &[Wire]) -> Vec<Drawing> {
    let wired = wires.iter().flat_map(|wire| wire.pins.clone()).collect();
    sheet
        .symbols
        .iter()
        .map(|symbol| draw_symbol(sheet, symbol, sheet.layout[symbol.reference], false, &wired))
        .collect()
}

pub(super) fn diagnostics(sheet: &Sheet<'_>) -> Value {
    let drawings = drawings(sheet, &wires(sheet));
    let mut issues = Vec::new();
    let mut count = 0;
    for (i, draw) in drawings.iter().enumerate() {
        for (j, other) in drawings[..=i].iter().enumerate() {
            if i != j && !draw.bounds.overlaps(other.bounds) {
                continue;
            }
            for (k, (first, bounds)) in draw.ink.iter().enumerate() {
                let prior = if i == j { &other.ink[..k] } else { &other.ink };
                for (second, region) in prior {
                    // Pin labels belong inside their own symbol body.
                    if i == j && (first.is_empty() || second.is_empty()) {
                        continue;
                    }
                    if bounds.overlaps(*region) {
                        count += 1;
                        if issues.len() < 64 {
                            issues.push(json!({"code":"layout_overlap",
                                "symbols":[sheet.symbols[i].reference,sheet.symbols[j].reference],
                                "text":[first,second]}));
                        }
                    }
                }
            }
        }
    }
    json!({"overlap_count":count,"issues":issues})
}

fn instance_href(sheet: &Sheet<'_>, path: &str) -> String {
    if let Some(file) = sheet.links.and_then(|files| files.get(path)) {
        escape(file)
    } else {
        format!("schematic.svg?sheet={}", escape(path))
    }
}

fn instance_boundaries(sheet: &Sheet<'_>, bounds: &mut Option<Bounds>, artwork: &mut String) {
    let base = bounds.unwrap_or_else(|| Bounds::at([0, 0]));
    let [x, _] = base.min;
    let mut y = base.max[1] + 28;
    for child in &sheet.boundaries {
        let label = child.path.rsplit('/').next().unwrap_or(&child.path);
        let title = format!("{label} · {}", child.title);
        let width = child
            .ports
            .iter()
            .map(|(name, _)| text_width(name, 12) + 44)
            .chain([text_width(&title, 16) + 36, 170])
            .max()
            .unwrap();
        let height = 44 + 24 * child.ports.len() as i32;
        let mut drawing = Drawing::new([x, y], false);
        let path = escape(&child.path);
        let href = instance_href(sheet, &child.path);
        writeln!(drawing.xml,r##"<g class="sheet-instance" data-instance="{path}"><rect data-print-box="{x} {y} {width} {height}" x="{x}" y="{y}" width="{width}" height="{height}" fill="#eef6f5" stroke="{NET}"/>"##).unwrap();
        writeln!(
            drawing.xml,
            r#"<a class="instance-link" href="{href}" aria-label="Open {}">"#,
            escape(&title)
        )
        .unwrap();
        drawing.text([x + 14, y + 24], &title, 16, 1, INK, "reference");
        drawing.xml.push_str("</a>\n");
        for (row, (name, port)) in child.ports.iter().enumerate() {
            let py = y + 45 + 24 * row as i32;
            writeln!(
                drawing.xml,
                r#"<a class="instance-link boundary-pin" href="{href}#port-{}" data-port="{}" data-direction="{}" aria-label="Open {} port {}">"#,
                escape(name), escape(name), direction_name(port.direction), escape(&title), escape(name)
            ).unwrap();
            let highlighted = sheet
                .focus_net
                .as_ref()
                .is_some_and(|net| child.resolved_ports.get(name) == Some(net));
            if highlighted {
                writeln!(drawing.xml,r#"<circle class="resolved-net-highlight" cx="{}" cy="{py}" r="4" fill="{ACTIVE}"/>"#,x+6).unwrap();
            }
            drawing.line([x, py], [x + 8, py], NET);
            drawing.text([x + 14, py + 4], name, 12, 1, NET, "sheet-port");
            drawing.xml.push_str("</a>\n");
        }
        drawing.xml.push_str("</g>\n");
        drawing.bounds.include([x + width, y + height]);
        let area = bounds.get_or_insert(drawing.bounds);
        area.include(drawing.bounds.min);
        area.include(drawing.bounds.max);
        artwork.push_str(&drawing.xml);
        y += height + 20;
    }
}

pub(super) fn render(sheet: &Sheet<'_>) -> String {
    let wires = wires(sheet);
    let mut bounds = None::<Bounds>;
    let mut artwork = String::new();
    for wire in &wires {
        let [x1, y1] = wire.a;
        let [x2, y2] = wire.b;
        writeln!(artwork, r#"<line class="wire" data-net="{}" data-endpoints="{} {}" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke="{NET}"/>"#,
            escape(&wire.net), escape(&wire.pins[0]), escape(&wire.pins[1])).unwrap();
    }
    for draw in drawings(sheet, &wires) {
        let bounds = bounds.get_or_insert(draw.bounds);
        bounds.include(draw.bounds.min);
        bounds.include(draw.bounds.max);
        artwork.push_str(&draw.xml);
    }
    let port_bounds = bounds.unwrap_or_else(|| Bounds::at([0, 0]));
    if let Some(ports) = sheet.data.ports.get(&sheet.id) {
        for (index, (name, port)) in ports.iter().enumerate() {
            let x = port_bounds.max[0] + 52;
            let y = port_bounds.min[1] + 24 + index as i32 * 28;
            let label = format!("{name} · {} · {}", direction_name(port.direction), port.net);
            let mut drawing = Drawing::new([x - 40, y], false);
            if sheet.id.starts_with("root/") {
                writeln!(drawing.xml, r#"<g id="port-{}">"#, escape(name)).unwrap();
            }
            drawing.line([x - 40, y], [x - 8, y], NET);
            drawing.text([x, y + 4], &label, 12, 1, NET, "sheet-port");
            if sheet.id.starts_with("root/") {
                drawing.xml.push_str("</g>\n");
            }
            let current = bounds.get_or_insert(drawing.bounds);
            current.include(drawing.bounds.min);
            current.include(drawing.bounds.max);
            artwork.push_str(&drawing.xml);
        }
    }
    instance_boundaries(sheet, &mut bounds, &mut artwork);
    let Bounds {
        min: [x, y],
        max: [right, bottom],
    } = bounds.unwrap_or_else(|| Bounds::at([0, 0]));
    let mut legend = Drawing::new([x, y], false);
    legend.text([x, y - 43], "Schematic", 21, 1, INK, "sheet-title");
    legend.text(
        [x, y - 22],
        "Matching labels join nets · × no-connect",
        11,
        1,
        MUTED,
        "legend",
    );
    if let Some(parent) = &sheet.parent_address {
        let parent = instance_href(sheet, parent);
        writeln!(
            legend.xml,
            r#"<a class="instance-parent" href="{parent}" aria-label="Open parent sheet">"#
        )
        .unwrap();
        legend.text([x, y - 63], "Parent sheet", 11, 1, NET, "ancestor-link");
        legend.xml.push_str("</a>\n");
    }
    let [left, top] = [x - 28, y - 83];
    let width = right.max(legend.bounds.max[0]) - left + 28;
    let height = bottom - top + 28;
    let (header_right, rule_y) = (left + width - 28, y - 13);
    let mut result = String::new();
    writeln!(
            result,
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{left} {top} {width} {height}" width="{width}" height="{height}" role="img" aria-label="Etchline schematic">
<rect x="{left}" y="{top}" width="{width}" height="{height}" fill="{PAPER}"/>
<style>.sheet-title,.reference{{font-weight:700}}.pin-number{{fill:#506776}}.wire{{stroke-width:2}}.sheet-port{{font-weight:700}}</style>
<line x1="{x}" y1="{rule_y}" x2="{header_right}" y2="{rule_y}" stroke="#c9d5da"/>
<g font-family="Consolas,monospace" stroke-width="1.65" stroke-linecap="round">
{}{}</g>
</svg>"##,
            legend.xml, artwork
        )
        .expect("writing schematic SVG to a string");
    result
}

fn direction_name(direction: super::PortDirection) -> &'static str {
    match direction {
        super::PortDirection::Input => "input",
        super::PortDirection::Output => "output",
        super::PortDirection::Bidirectional => "bidirectional",
    }
}
