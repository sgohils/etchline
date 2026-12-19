use super::{Frame, contour_path, escape, mm, profile};
use crate::geometry::{self, CopperLayer};
use crate::model::{Board, Result, Side, SilkLine};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Clone, PartialEq, Eq)]
struct Mark {
    net: Option<String>,
    svg: String,
}

fn layer(board: &Board, name: &str) -> Result<CopperLayer> {
    if name == "top" {
        Ok(CopperLayer::Top)
    } else if name == "bottom" {
        Ok(CopperLayer::Bottom)
    } else {
        board
            .inner_copper_layers
            .iter()
            .position(|layer| layer == name)
            .map(CopperLayer::Inner)
            .ok_or_else(|| format!("unknown copper layer '{name}'").into())
    }
}

fn collect(board: &Board, frame: &Frame, selected: CopperLayer) -> Result<BTreeMap<String, Mark>> {
    let at = |point| frame.position(point).map(mm);
    let mut marks = BTreeMap::new();
    let items = geometry::items(board);
    let fills = crate::pour::FillSnapshot::evaluate(board, &items);
    for item in items
        .into_iter()
        .filter(|item| item.copper.layers.includes(selected))
    {
        let c = item.copper;
        let [x, y] = at(c.a);
        let stable_id = if item.id.contains('/') {
            item.id.clone()
        } else {
            format!("pad/{}", item.id)
        };
        let id = escape(&stable_id);
        let mut svg = String::new();
        if let Some(contour) = c.contour() {
            let mut d = String::new();
            contour_path(&mut d, &contour, at)?;
            write!(svg, r#"<path d="{}"/>"#, d.trim_end())?;
        } else if c.a == c.b {
            let drill = item.drill.unwrap_or_default();
            write!(
                svg,
                r#"<circle cx="{x}" cy="{y}" r="{}" data-drill-mm="{}"/>"#,
                mm(c.radius),
                mm(f64::from(drill))
            )?;
        } else {
            let [bx, by] = at(c.b);
            write!(
                svg,
                r#"<line x1="{x}" y1="{y}" x2="{bx}" y2="{by}" stroke-width="{}" stroke-linecap="round"/>"#,
                mm(c.radius * 2.0)
            )?;
        }
        if let Some(bore) = item.bore() {
            let [hole_x, hole_y] = at(bore.a);
            if bore.a == bore.b {
                write!(
                    svg,
                    r##"<circle cx="{hole_x}" cy="{hole_y}" r="{}" fill="#f5f4ec" stroke="currentColor" stroke-width="0.04""##,
                    mm(bore.radius)
                )?;
                if let Some(offset) = item.drill_offset {
                    write!(
                        svg,
                        r#" data-drill-offset-um="{},{}""#,
                        offset[0], offset[1]
                    )?;
                }
                svg.push_str("/>");
            } else {
                let [hole_bx, hole_by] = at(bore.b);
                write!(
                    svg,
                    r#"<line x1="{hole_x}" y1="{hole_y}" x2="{hole_bx}" y2="{hole_by}" stroke="currentColor" stroke-width="{}" stroke-linecap="round"/>"#,
                    mm(bore.radius * 2.0)
                )?;
            }
        }
        marks.insert(
            id,
            Mark {
                net: item.net.map(str::to_owned),
                svg,
            },
        );
    }
    for config in board.pour.iter().chain(board.pours.values()) {
        if !matches!(
            (config.layer, selected),
            (Side::Top, CopperLayer::Top) | (Side::Bottom, CopperLayer::Bottom)
        ) {
            continue;
        }
        let Some(fill) = fills.on_layer(config.layer) else {
            continue;
        };
        for (index, region) in fill.regions.iter().enumerate() {
            let mut d = String::new();
            for contour in &region.contours_um {
                contour_path(&mut d, contour, at)?;
            }
            marks.insert(
                format!("pour/{}/{index}", config.id.as_deref().unwrap_or("region")),
                Mark {
                    net: Some(config.net.clone()),
                    svg: format!(
                        r#"<path d="{}" fill="currentColor" fill-rule="evenodd" stroke="none"/>"#,
                        d.trim_end()
                    ),
                },
            );
        }
    }
    Ok(marks)
}

pub(crate) fn render(before: &Board, after: &Board, layer_name: &str) -> Result<(String, Value)> {
    if before.outline != after.outline || before.profile != after.profile {
        return Err("copper diff requires unchanged board outline geometry".into());
    }
    let old_layer = layer(before, layer_name)?;
    let new_layer = layer(after, layer_name)?;
    if old_layer != new_layer {
        return Err(
            "copper diff layer must resolve to the same physical layer in both revisions".into(),
        );
    }
    let frame = Frame::new(after)?;
    let old = collect(before, &frame, old_layer)?;
    let new = collect(after, &frame, new_layer)?;
    let layer_title = escape(layer_name);
    let ids: std::collections::BTreeSet<_> = old.keys().chain(new.keys()).cloned().collect();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut modified = Vec::new();
    let mut body = String::new();
    for id in ids {
        match (old.get(&id), new.get(&id)) {
            (None, Some(after)) => {
                added.push(json!({"id":id,"net":after.net}));
                writeln!(
                    body,
                    r#"<g data-state="added" data-item="{id}">{}</g>"#,
                    after.svg
                )?;
            }
            (Some(before), None) => {
                removed.push(json!({"id":id,"net":before.net}));
                writeln!(
                    body,
                    r#"<g data-state="removed" data-item="{id}">{}</g>"#,
                    before.svg
                )?;
            }
            (Some(before), Some(after)) if before != after => {
                modified.push(json!({"id":id,"before_net":before.net,"after_net":after.net}));
                writeln!(
                    body,
                    r#"<g data-state="modified-before" data-item="{id}">{}</g>"#,
                    before.svg
                )?;
                writeln!(
                    body,
                    r#"<g data-state="modified-after" data-item="{id}">{}</g>"#,
                    after.svg
                )?;
            }
            _ => {}
        }
    }
    let size = frame.size();
    let width = mm(f64::from(size[0]));
    let height = mm(f64::from(size[1]));
    let at = |point| frame.position(point).map(mm);
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}mm" height="{height}mm" viewBox="0 0 {width} {height}" data-view="copper-diff">
<title>Etchline {layer_title} copper revision diff</title>
<desc>Green geometry was added, red geometry was removed, and amber geometry was modified.</desc>
"##
    );
    let clipped = profile(&mut svg, after, at, false)?;
    if !clipped {
        let bg = crate::visual::preview::hex(crate::visual::preview::BOARD);
        let edge = crate::visual::preview::hex(crate::visual::preview::EDGE);
        writeln!(
            svg,
            r#"<rect id="outline" width="{width}" height="{height}" fill="{bg}" stroke="{edge}"/>"#
        )?;
    }
    writeln!(
        svg,
        r##"<g fill="none" stroke-width="0.12"><g color="#48d597" stroke="#48d597" fill="#48d597">"##
    )?;
    for line in body
        .lines()
        .filter(|line| line.contains("data-state=\"added\""))
    {
        writeln!(svg, "{line}")?;
    }
    svg.push_str("</g><g color=\"#ef7777\" stroke=\"#ef7777\" fill=\"#ef7777\">\n");
    for line in body
        .lines()
        .filter(|line| line.contains("data-state=\"removed\""))
    {
        writeln!(svg, "{line}")?;
    }
    svg.push_str("</g><g color=\"#f1bf65\" stroke=\"#f1bf65\" fill=\"#f1bf65\">\n");
    for line in body
        .lines()
        .filter(|line| line.contains("data-state=\"modified-"))
    {
        writeln!(svg, "{line}")?;
    }
    svg.push_str("</g></g>\n");
    if clipped {
        svg.push_str("</g>\n");
    }
    svg.push_str("</svg>\n");
    Ok((
        svg,
        json!({"layer":layer_name,"added":added,"removed":removed,"modified":modified}),
    ))
}

pub(crate) fn render_silkscreen(
    before: &Board,
    after: &Board,
    side_name: &str,
) -> Result<(String, Value)> {
    if before.outline != after.outline || before.profile != after.profile {
        return Err("silkscreen diff requires unchanged board outline geometry".into());
    }
    let side = match side_name {
        "top" => Side::Top,
        "bottom" => Side::Bottom,
        _ => return Err("silkscreen diff side must be top or bottom".into()),
    };
    let frame = Frame::new(after)?;
    let collect = |board: &Board| {
        let mut marks = BTreeMap::new();
        let mut add = |id: String, line: SilkLine| {
            if line.side != side {
                return;
            }
            let [x1, y1] = frame.position(line.a).map(mm);
            let [x2, y2] = frame.position(line.b).map(mm);
            marks.insert(
                id.clone(),
                Mark {
                    net: None,
                    svg: format!(
                        r#"<line x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke-width="{}" stroke-linecap="round"/>"#,
                        mm(f64::from(line.width))
                    ),
                },
            );
        };
        for (id, line) in &board.silk {
            add(format!("silk/{id}"), line.clone());
        }
        for (id, text) in &board.silk_text {
            for (index, line) in text.strokes().into_iter().enumerate() {
                add(format!("silk-text/{id}/{index:04}"), line);
            }
        }
        marks
    };
    let old = collect(before);
    let new = collect(after);
    let ids: std::collections::BTreeSet<_> = old.keys().chain(new.keys()).cloned().collect();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut modified = Vec::new();
    let mut body = String::new();
    for id in ids {
        match (old.get(&id), new.get(&id)) {
            (None, Some(mark)) => {
                added.push(json!({"id":id}));
                writeln!(
                    body,
                    r#"<g data-state="added" data-item="{}">{}</g>"#,
                    escape(&id),
                    mark.svg
                )?;
            }
            (Some(mark), None) => {
                removed.push(json!({"id":id}));
                writeln!(
                    body,
                    r#"<g data-state="removed" data-item="{}">{}</g>"#,
                    escape(&id),
                    mark.svg
                )?;
            }
            (Some(old), Some(new)) if old != new => {
                modified.push(json!({"id":id}));
                writeln!(
                    body,
                    r#"<g data-state="modified-before" data-item="{}">{}</g>"#,
                    escape(&id),
                    old.svg
                )?;
                writeln!(
                    body,
                    r#"<g data-state="modified-after" data-item="{}">{}</g>"#,
                    escape(&id),
                    new.svg
                )?;
            }
            _ => {}
        }
    }
    let size = frame.size();
    let width = mm(f64::from(size[0]));
    let height = mm(f64::from(size[1]));
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}mm" height="{height}mm" viewBox="0 0 {width} {height}" data-view="silkscreen-diff">
<title>Etchline {side_name} silkscreen revision diff</title>
<desc>Green markings were added, red markings were removed, and amber markings were modified.</desc>
"##
    );
    let at = |point| frame.position(point).map(mm);
    let clipped = profile(&mut svg, after, at, false)?;
    if !clipped {
        let bg = crate::visual::preview::hex(crate::visual::preview::BOARD);
        let edge = crate::visual::preview::hex(crate::visual::preview::EDGE);
        writeln!(
            svg,
            r#"<rect id="outline" width="{width}" height="{height}" fill="{bg}" stroke="{edge}"/>"#
        )?;
    }
    svg.push_str(r##"<g fill="none" stroke-width="0.12"><g color="#48d597" stroke="#48d597" fill="#48d597">"##);
    for line in body
        .lines()
        .filter(|line| line.contains("data-state=\"added\""))
    {
        writeln!(svg, "{line}")?;
    }
    svg.push_str("</g><g color=\"#ef7777\" stroke=\"#ef7777\" fill=\"#ef7777\">\n");
    for line in body
        .lines()
        .filter(|line| line.contains("data-state=\"removed\""))
    {
        writeln!(svg, "{line}")?;
    }
    svg.push_str("</g><g color=\"#f1bf65\" stroke=\"#f1bf65\" fill=\"#f1bf65\">\n");
    for line in body
        .lines()
        .filter(|line| line.contains("data-state=\"modified-"))
    {
        writeln!(svg, "{line}")?;
    }
    svg.push_str("</g></g>\n");
    if clipped {
        svg.push_str("</g>\n");
    }
    svg.push_str("</svg>\n");
    Ok((
        svg,
        json!({"side":side_name,"added":added,"removed":removed,"modified":modified}),
    ))
}
