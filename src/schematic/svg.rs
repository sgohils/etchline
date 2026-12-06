use super::{Artwork, Kind, Pose, Sheet, Symbol};
use crate::model::{Point, Result, Side, placed_point};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;

const INK: &str = "#172637";
const NET: &str = "#006652";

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
}

struct Drawing {
    xml: String,
    bounds: Bounds,
    measure: bool,
}

impl Drawing {
    fn new(at: Point, measure: bool) -> Self {
        Self {
            xml: String::new(),
            bounds: Bounds::at(at),
            measure,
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
        // Monospace ASCII occupies about 0.6 em. Reserve a full em for non-ASCII glyphs.
        let width: i32 = value
            .chars()
            .map(|c| {
                if c.is_ascii() {
                    (size * 2 + 2) / 3
                } else {
                    size
                }
            })
            .sum();
        let left = match anchor {
            -1 => -width,
            1 => 0,
            _ => -width / 2,
        };
        if rotation == -90 {
            self.bounds.include([x - size, y - left - width]);
            self.bounds.include([x + 4, y - left]);
        } else {
            self.bounds.include([x + left, y - size]);
            self.bounds.include([x + left + width, y + 4]);
        }
        if !self.measure {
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

fn escape(value: &str) -> String {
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

fn draw_symbol(sheet: &Sheet<'_>, symbol: &Symbol<'_>, pose: Pose, measure: bool) -> Drawing {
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
        Artwork::Resistor => draw.rect(pt([-18, -9]), pt([18, 9]), "#fff"),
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
        _ => draw.rect(pt(bounds.min), pt(bounds.max), "#f2f6fa"),
    }
    let heading_x = (draw.bounds.min[0] + draw.bounds.max[0]) / 2;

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
        let marked = sheet.data.no_connects.contains(&endpoint) || pin.kind == Kind::NoConnect;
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

        draw.line(inside, tip, if nets.is_empty() { INK } else { NET });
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
            11,
            [0, text_rotation],
            INK,
            "pin-number",
        );
        if !passive {
            let label = pt([edge - side * 9, y]);
            draw.oriented_text(
                [label[0] + dy.abs() * 5, label[1] + dx.abs() * 5],
                &pin.label,
                13,
                [dy - dx, text_rotation],
                INK,
                "pin-label",
            );
        }

        if !nets.is_empty() {
            let (at, orientation) =
                if let Some(at) = sheet.data.labels.get(&endpoint).filter(|_| !measure) {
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
            draw.oriented_text(at, &nets.join(" / "), 13, orientation, NET, "net-label");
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
    let heading_y = draw.bounds.min[1] - 11;
    draw.text(
        [heading_x, heading_y - 19],
        symbol.reference,
        16,
        0,
        INK,
        "reference",
    );
    draw.text(
        [heading_x, heading_y],
        &symbol.definition.name,
        13,
        0,
        INK,
        "part",
    );
    if !measure {
        draw.xml.push_str("</g>\n");
    }
    draw
}

pub(super) fn arrange(sheet: &mut Sheet<'_>) {
    let mut missing: Vec<_> = sheet
        .symbols
        .iter()
        .filter(|symbol| !sheet.layout.contains_key(symbol.reference))
        .collect();
    if missing.is_empty() {
        return;
    }
    missing.sort_by_key(|symbol| {
        (
            match symbol.definition.artwork {
                Artwork::Box => 0,
                Artwork::Connector => 1,
                _ => 2,
            },
            symbol.reference,
        )
    });
    let mut cursor = [32, 76];
    // New symbols occupy fresh space below saved poses, which are never shifted.
    for symbol in &sheet.symbols {
        if let Some(pose) = sheet.layout.get(symbol.reference) {
            let bounds = draw_symbol(sheet, symbol, *pose, false).bounds;
            cursor[1] = cursor[1].max(bounds.max[1] + 46);
        }
    }
    let mut row_bottom = cursor[1];
    for symbol in missing {
        let pose = Pose {
            at: [0, 0],
            rotation: 0,
        };
        let Bounds { min, max } = draw_symbol(sheet, symbol, pose, true).bounds;
        if cursor[0] > 32 && cursor[0] + max[0] - min[0] > 1050 {
            cursor = [32, row_bottom + 38];
        }
        let at = [cursor[0] - min[0], cursor[1] - min[1]];
        sheet
            .layout
            .insert(symbol.reference.into(), Pose { at, ..pose });
        cursor[0] += max[0] - min[0] + 48;
        row_bottom = row_bottom.max(at[1] + max[1]);
    }
}

pub(super) fn save(sheet: &Sheet<'_>, path: &Path) -> Result<()> {
    let mut bounds = None::<Bounds>;
    let mut artwork = String::new();
    for symbol in &sheet.symbols {
        let draw = draw_symbol(sheet, symbol, sheet.layout[symbol.reference], false);
        let bounds = bounds.get_or_insert(draw.bounds);
        bounds.include(draw.bounds.min);
        bounds.include(draw.bounds.max);
        artwork.push_str(&draw.xml);
    }
    let Bounds {
        min: [x, y],
        max: [right, bottom],
    } = bounds.unwrap_or_else(|| Bounds::at([0, 0]));
    let mut legend = Drawing::new([x, y], false);
    legend.text(
        [x + 12, y - 35],
        "Etchline schematic",
        19,
        1,
        INK,
        "sheet-title",
    );
    legend.text(
        [x + 12, y - 12],
        "Matching net labels are electrically joined. An X marks no-connect.",
        13,
        1,
        INK,
        "legend",
    );
    let [left, top] = [x - 24, y - 68];
    let width = right.max(legend.bounds.max[0]) - left + 24;
    let height = bottom - top + 26;
    crate::project::publish_atomic(path, |out| {
        writeln!(
            out,
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{left} {top} {width} {height}" width="{width}" height="{height}" role="img" aria-label="Etchline schematic">
<rect x="{left}" y="{top}" width="{width}" height="{height}" fill="#fff"/>
<g font-family="monospace" stroke-width="1.7" stroke-linecap="round">
{}{}</g>
</svg>"##,
            legend.xml, artwork
        )?;
        Ok(())
    })
}
