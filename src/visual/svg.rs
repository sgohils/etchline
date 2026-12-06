use super::{Frame, drills, preview, publish};
use crate::geometry;
use crate::model::{Board, Result, Side};
use std::fmt::Write;
use std::path::Path;

fn mm(um: f64) -> f64 {
    um / 1000.0
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

pub(crate) fn save(board: &Board, path: &Path) -> Result<()> {
    let frame = Frame::new(board)?;
    let [width, height] = frame.size().map(|v| mm(f64::from(v)));
    let background = preview::hex(preview::BOARD);
    let edge = preview::hex(preview::EDGE);
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}mm" height="{height}mm" viewBox="0 0 {width} {height}">
<title>Etchline board top view</title>
<desc>Top copper is amber and bottom copper is blue. Pale lands and dark drills are shown from above. Reference labels are for inspection.</desc>
<rect id="outline" width="{width}" height="{height}" fill="{background}" stroke="{edge}" stroke-width="0.24"/>
"##
    );
    let at = |p| frame.position(p).map(mm);
    let items = geometry::items(board);
    for (side, name) in [(Side::Bottom, "bottom"), (Side::Top, "top")] {
        writeln!(svg, r#"<g id="copper-{name}" stroke-linecap="round">"#)?;
        for item in items
            .iter()
            .filter(|item| item.copper.side.is_none_or(|value| value == side))
        {
            let c = item.copper;
            let [x, y] = at(c.a);
            let radius = mm(c.radius);
            let id = escape(&item.id);
            let color = preview::hex(preview::copper(item, side));
            if c.a == c.b {
                writeln!(
                    svg,
                    r#"<circle data-item="{id}" cx="{x}" cy="{y}" r="{radius}" fill="{color}"/>"#
                )?;
            } else {
                let [bx, by] = at(c.b);
                let width = radius * 2.0;
                writeln!(
                    svg,
                    r#"<line data-item="{id}" x1="{x}" y1="{y}" x2="{bx}" y2="{by}" stroke="{color}" stroke-width="{width}"/>"#
                )?;
            }
        }
        svg.push_str("</g>\n");
    }
    for (side, name) in [(Side::Bottom, "bottom"), (Side::Top, "top")] {
        let color = preview::hex(preview::legend_color(side));
        writeln!(
            svg,
            r#"<g id="silk-{name}" stroke="{color}" stroke-linecap="round">"#
        )?;
        for (id, line) in board.silk.iter().filter(|(_, line)| line.side == side) {
            let [x1, y1] = at(line.a);
            let [x2, y2] = at(line.b);
            let width = mm(f64::from(line.width));
            writeln!(
                svg,
                r#"<line data-item="{}" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke-width="{width}"/>"#,
                escape(id)
            )?;
        }
        svg.push_str("</g>\n");
    }
    writeln!(
        svg,
        r#"<g id="drills" fill="{}">"#,
        preview::hex(preview::DRILL)
    )?;
    for drill in drills(board, &items) {
        let [x, y] = at(drill.at);
        let radius = mm(f64::from(drill.diameter) / 2.0);
        let id = escape(&drill.id);
        let plated = drill.plated;
        let rim = if plated {
            String::new()
        } else {
            format!(
                r#" stroke="{}" stroke-width="0.09""#,
                preview::hex(preview::NON_PLATED)
            )
        };
        writeln!(
            svg,
            r#"<circle data-item="{id}" data-plated="{plated}" cx="{x}" cy="{y}" r="{radius}"{rim}/>"#
        )?;
    }
    svg.push_str(
        "</g>\n<g id=\"references\" font-family=\"Consolas,monospace\" font-weight=\"600\">\n",
    );
    for reference in preview::references(board, frame.outline, &items) {
        let [x, y] = at(reference.at);
        let size = mm(f64::from(reference.height));
        let y = y + 0.8 * size;
        let color = preview::hex(preview::legend_color(reference.side));
        let side = if reference.side == Side::Top {
            "top"
        } else {
            "bottom"
        };
        writeln!(
            svg,
            r#"<text data-side="{side}" x="{x}" y="{y}" font-size="{size}" fill="{color}">{}</text>"#,
            escape(reference.text)
        )?;
    }
    svg.push_str("</g>\n</svg>\n");
    publish(path, svg.as_bytes())
}
