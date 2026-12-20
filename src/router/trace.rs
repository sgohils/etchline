use crate::model::Point;
use serde::Serialize;
use std::{cell::RefCell, rc::Rc};

pub(super) const MAX_BYTES: usize = 1_048_576;
pub(crate) type Capture = Rc<RefCell<Trace>>;

#[derive(Serialize)]
pub(super) struct Event<'a> {
    pub(super) net: &'a str,
    pub(super) at_um: Point,
    pub(super) layer: &'a str,
    pub(super) step_um: i32,
    pub(super) phase: &'static str,
}

pub(crate) struct Trace {
    pub(crate) limit: usize,
    pub(crate) retained: usize,
    pub(crate) omitted: usize,
    bytes: Vec<u8>,
    scratch: Vec<u8>,
}

impl Trace {
    pub(super) fn capture(limit: usize) -> Capture {
        Rc::new(RefCell::new(Self {
            limit,
            retained: 0,
            omitted: 0,
            bytes: vec![b'['],
            scratch: Vec::new(),
        }))
    }

    pub(super) fn push(&mut self, event: Event<'_>) {
        if self.omitted > 0 {
            self.omitted += 1;
            return;
        }
        self.scratch.clear();
        serde_json::to_writer(&mut self.scratch, &event).expect("serializing a trace event");
        let separator = usize::from(self.retained > 0);
        if self.bytes.len() + separator + self.scratch.len() + 1 > self.limit {
            self.omitted += 1;
            return;
        }
        if self.retained > 0 {
            self.bytes.push(b',');
        }
        self.bytes.extend_from_slice(&self.scratch);
        self.retained += 1;
    }

    pub(crate) fn document(&self) -> Vec<u8> {
        let mut bytes = self.bytes.clone();
        bytes.push(b']');
        bytes
    }
}

pub(crate) fn density_svg(
    document: &[u8],
    outline: crate::model::Rect,
) -> crate::model::Result<String> {
    use std::{collections::BTreeMap, fmt::Write};
    #[derive(serde::Deserialize)]
    struct Visit {
        layer: String,
        at_um: Point,
        step_um: i32,
    }

    let visits: Vec<Visit> = serde_json::from_slice(document)?;
    let mut layers = BTreeMap::<String, BTreeMap<(Point, i32), usize>>::new();
    for visit in visits {
        *layers
            .entry(visit.layer)
            .or_default()
            .entry((visit.at_um, visit.step_um))
            .or_default() += 1;
    }
    let [width, height] =
        std::array::from_fn(|axis| f64::from(outline.max[axis] - outline.min[axis]) / 1000.0);
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}mm" height="{height}mm">
<title>Route search density</title>
<defs><clipPath id="board"><rect width="{width}" height="{height}"/></clipPath></defs>
<rect width="{width}" height="{height}" fill="#17232d"/>
<g clip-path="url(#board)" fill="#49c8e8">
"##
    );
    for (layer, cells) in layers {
        // The layer is emitted by the router from a validated board layer name.
        writeln!(svg, r#"<g data-layer="{layer}">"#)?;
        for ((at, step), visits) in cells {
            let cell = f64::from(step) / 1000.0;
            let [cx, cy] =
                std::array::from_fn(|axis| f64::from(at[axis] - outline.min[axis]) / 1000.0);
            let opacity = 0.15 + 0.085 * (visits.min(10) as f64);
            writeln!(
                svg,
                r#"<rect x="{}" y="{}" width="{cell}" height="{cell}" opacity="{opacity:.3}" data-visits="{visits}"/>"#,
                cx - cell / 2.0,
                cy - cell / 2.0
            )?;
        }
        svg.push_str("</g>\n");
    }
    svg.push_str("</g>\n</svg>\n");
    Ok(svg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn density_centers_cells_on_native_copper_and_keeps_layers_separate() {
        let document = br#"[
            {"layer":"top","at_um":[3500,10000],"step_um":500},
            {"layer":"top","at_um":[3500,10000],"step_um":500},
            {"layer":"signal","at_um":[3500,10000],"step_um":500}
        ]"#;
        let outline = crate::model::Rect {
            min: [1000, 8000],
            max: [11000, 18000],
        };
        let svg = density_svg(document, outline).unwrap();
        let doc = roxmltree::Document::parse(&svg).unwrap();
        assert_eq!(doc.root_element().attribute("viewBox"), Some("0 0 10 10"));
        for (layer, visits) in [("top", "2"), ("signal", "1")] {
            let parent = doc
                .descendants()
                .find(|node| node.attribute("data-layer") == Some(layer))
                .unwrap();
            let cell = parent.first_element_child().unwrap();
            assert_eq!(cell.attribute("x"), Some("2.25"));
            assert_eq!(cell.attribute("y"), Some("1.75"));
            assert_eq!(cell.attribute("width"), Some("0.5"));
            assert_eq!(cell.attribute("data-visits"), Some(visits));
        }
    }
}
