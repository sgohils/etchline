use super::{Frame, drills, publish};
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
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}mm" height="{height}mm" viewBox="0 0 {width} {height}">
<title>Etchline board top view</title>
<rect id="outline" width="{width}" height="{height}" fill="#1d403c"/>
"##
    );
    let at = |p| frame.position(p).map(mm);
    let items = geometry::items(board);
    for (side, name, color) in [
        (Side::Bottom, "bottom", "#66a6d8"),
        (Side::Top, "top", "#efab59"),
    ] {
        writeln!(
            svg,
            r#"<g id="copper-{name}" fill="{color}" stroke-linecap="round">"#
        )?;
        for item in items
            .iter()
            .filter(|item| item.copper.side.is_none_or(|value| value == side))
        {
            let c = item.copper;
            let [x, y] = at(c.a);
            let radius = mm(c.radius);
            let id = escape(&item.id);
            if c.a == c.b {
                writeln!(
                    svg,
                    r#"<circle data-item="{id}" cx="{x}" cy="{y}" r="{radius}"/>"#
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
    svg.push_str("<g id=\"drills\" fill=\"#0b1016\">\n");
    for drill in drills(board, &items) {
        let [x, y] = at(drill.at);
        let radius = mm(f64::from(drill.diameter) / 2.0);
        let id = escape(&drill.id);
        let plated = drill.plated;
        writeln!(
            svg,
            r#"<circle data-item="{id}" data-plated="{plated}" cx="{x}" cy="{y}" r="{radius}"/>"#
        )?;
    }
    svg.push_str("</g>\n</svg>\n");
    publish(path, svg.as_bytes())
}
