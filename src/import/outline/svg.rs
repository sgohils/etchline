use super::{Segment, edges, plan, plan_profile, segmented_profile};
use crate::import::Plan;
use crate::model::{Result, point};
use crate::profile::Segment as NativeSegment;
use roxmltree::Node;

const NS: &str = "http://www.w3.org/2000/svg";
const PX: f64 = 25.4 / 96.0;

#[derive(Clone, Copy)]
struct Matrix([f64; 6]);

impl Matrix {
    const ID: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn apply(self, [x, y]: [f64; 2]) -> [f64; 2] {
        let [a, b, c, d, e, f] = self.0;
        [a * x + c * y + e, b * x + d * y + f]
    }

    fn then(self, outer: Self) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let [g, h, i, j, k, l] = outer.0;
        Self([
            g * a + i * b,
            h * a + j * b,
            g * c + i * d,
            h * c + j * d,
            g * e + i * f + k,
            h * e + j * f + l,
        ])
    }

    fn translate(x: f64, y: f64) -> Self {
        Self([1.0, 0.0, 0.0, 1.0, x, y])
    }

    fn scale(x: f64, y: f64) -> Self {
        Self([x, 0.0, 0.0, y, 0.0, 0.0])
    }
}

fn separators(s: &str) -> &str {
    s.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',')
}

fn number(s: &mut &str) -> Result<f64> {
    let input = separators(s);
    let mut bytes = input.bytes().peekable();
    let mut len = 0;
    if matches!(bytes.peek(), Some(b'+' | b'-')) {
        bytes.next();
        len += 1;
    }
    while bytes.next_if(u8::is_ascii_digit).is_some() {
        len += 1;
    }
    if bytes.next_if_eq(&b'.').is_some() {
        len += 1;
        while bytes.next_if(u8::is_ascii_digit).is_some() {
            len += 1;
        }
    }
    if matches!(bytes.peek(), Some(b'e' | b'E'))
        && input
            .as_bytes()
            .get(len + 1)
            .is_some_and(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-'))
    {
        bytes.next();
        len += 1;
        if matches!(bytes.peek(), Some(b'+' | b'-')) {
            bytes.next();
            len += 1;
        }
        while bytes.next_if(u8::is_ascii_digit).is_some() {
            len += 1;
        }
    }
    let value: f64 = input[..len].parse().map_err(|_| "expected an SVG number")?;
    if !value.is_finite() {
        return Err("SVG number must be finite".into());
    }
    *s = &input[len..];
    Ok(value)
}

fn numbers(mut s: &str) -> Result<Vec<f64>> {
    let mut values = Vec::new();
    while !separators(s).is_empty() {
        values.push(number(&mut s)?);
    }
    Ok(values)
}

fn length(mut s: &str) -> Result<(f64, &'static str)> {
    let value = number(&mut s)?;
    let (unit, scale) = match s.trim() {
        "" | "px" => ("px", PX),
        "mm" => ("mm", 1.0),
        "cm" => ("cm", 10.0),
        "in" => ("in", 25.4),
        "pt" => ("pt", 25.4 / 72.0),
        "pc" => ("pc", 25.4 / 6.0),
        "Q" => ("Q", 0.25),
        _ => return Err(format!("unsupported SVG length unit {:?}", s.trim()).into()),
    };
    Ok((value * scale, unit))
}

fn transform(mut s: &str) -> Result<Matrix> {
    let mut result = Matrix::ID;
    while !separators(s).is_empty() {
        let (name, rest) = separators(s)
            .split_once('(')
            .ok_or("invalid SVG transform")?;
        let (parameters, rest) = rest.split_once(')').ok_or("unclosed SVG transform")?;
        let values = numbers(parameters)?;
        let matrix = match (name.trim(), values.as_slice()) {
            ("matrix", [a, b, c, d, e, f]) => Matrix([*a, *b, *c, *d, *e, *f]),
            ("translate", [x]) => Matrix::translate(*x, 0.0),
            ("translate", [x, y]) => Matrix::translate(*x, *y),
            ("scale", [x]) => Matrix::scale(*x, *x),
            ("scale", [x, y]) => Matrix::scale(*x, *y),
            ("rotate", [angle] | [angle, _, _]) => {
                let (sin, cos) = angle.to_radians().sin_cos();
                let rotate = Matrix([cos, sin, -sin, cos, 0.0, 0.0]);
                if let [_, x, y] = values.as_slice() {
                    Matrix::translate(-x, -y)
                        .then(rotate)
                        .then(Matrix::translate(*x, *y))
                } else {
                    rotate
                }
            }
            ("skewX", [angle]) => Matrix([1.0, 0.0, angle.to_radians().tan(), 1.0, 0.0, 0.0]),
            ("skewY", [angle]) => Matrix([1.0, angle.to_radians().tan(), 0.0, 1.0, 0.0, 0.0]),
            _ => return Err(format!("unsupported SVG transform {name:?}").into()),
        };
        result = matrix.then(result);
        s = rest;
    }
    Ok(result)
}

fn viewport(root: Node<'_, '_>, width: f64, height: f64) -> Result<Matrix> {
    let Some(box_text) = root.attribute("viewBox") else {
        return Ok(Matrix::scale(PX, PX));
    };
    let [x, y, w, h] = numbers(box_text)?
        .try_into()
        .map_err(|_| "SVG viewBox requires four numbers")?;
    if w <= 0.0 || h <= 0.0 {
        return Err("SVG viewBox dimensions must be positive".into());
    }
    let (sx, sy) = (width / w, height / h);
    let aspect: Vec<_> = root
        .attribute("preserveAspectRatio")
        .unwrap_or("xMidYMid meet")
        .split_whitespace()
        .collect();
    let (sx, sy, dx, dy) = match aspect.as_slice() {
        ["none"] | ["none", "meet" | "slice"] => (sx, sy, 0.0, 0.0),
        [anchor] | [anchor, "meet" | "slice"] => {
            let scale = if aspect.get(1) == Some(&"slice") {
                sx.max(sy)
            } else {
                sx.min(sy)
            };
            let Some((ax, ay)) = anchor.strip_prefix('x').and_then(|s| s.split_once('Y')) else {
                return Err("invalid SVG preserveAspectRatio alignment".into());
            };
            let align = |axis| match axis {
                "Min" => Ok(0.0),
                "Mid" => Ok(0.5),
                "Max" => Ok(1.0),
                _ => Err("invalid SVG preserveAspectRatio alignment"),
            };
            (
                scale,
                scale,
                (width - w * scale) * align(ax)?,
                (height - h * scale) * align(ay)?,
            )
        }
        _ => return Err("invalid SVG preserveAspectRatio".into()),
    };
    Ok(Matrix::translate(-x, -y)
        .then(Matrix::scale(sx, sy))
        .then(Matrix::translate(dx, dy)))
}

struct Arc {
    start: [f64; 2],
    end: [f64; 2],
    center: [f64; 2],
    radius: f64,
    sweep: bool,
}

fn arc_flag(input: &mut &str) -> Result<bool> {
    let s = separators(input);
    let Some(flag @ (b'0' | b'1')) = s.bytes().next() else {
        return Err("SVG arc flag must be 0 or 1".into());
    };
    *input = &s[1..];
    Ok(flag == b'1')
}

fn parse_arc(input: &mut &str, start: [f64; 2], origin: [f64; 2]) -> Result<Arc> {
    let rx = number(input)?;
    let ry = number(input)?;
    number(input)?; // Axis rotation has no effect on a circle.
    let large = arc_flag(input)?;
    let sweep = arc_flag(input)?;
    let end = [origin[0] + number(input)?, origin[1] + number(input)?];
    if rx <= 0.0 || rx != ry {
        return Err("curved SVG path segment requires equal positive radii".into());
    }
    let [dx, dy] = [(end[0] - start[0]) / 2.0, (end[1] - start[1]) / 2.0];
    let half_chord = dx.hypot(dy);
    if half_chord == 0.0 || half_chord > rx * (1.0 + 1e-12) {
        return Err("SVG circular arc needs distinct endpoints within its diameter".into());
    }
    let height = (rx * rx - half_chord * half_chord).max(0.0).sqrt();
    let offset = if large == sweep { -height } else { height } / half_chord;
    let center = [start[0] + dx - dy * offset, start[1] + dy + dx * offset];
    Ok(Arc {
        start,
        end,
        center,
        radius: rx,
        sweep,
    })
}

impl Arc {
    fn native(&self, matrix: Matrix) -> Result<NativeSegment> {
        let [a, b, c, d, _, _] = matrix.0;
        let scale = a.hypot(b);
        let other = c.hypot(d);
        if scale <= 0.0
            || (scale - other).abs() > scale * 1e-10
            || (a * c + b * d).abs() > scale * other * 1e-10
        {
            return Err("SVG transform does not preserve circular arc geometry".into());
        }

        let transformed_center = matrix.apply(self.center);
        let [start_world, end_world] = [matrix.apply(self.start), matrix.apply(self.end)];
        let start = point(start_world)?;
        let end = point(end_world)?;
        let direction = if self.sweep == (a * d - b * c > 0.0) {
            1.0
        } else {
            -1.0
        };
        let angle =
            |p: [f64; 2]| (p[1] - transformed_center[1]).atan2(p[0] - transformed_center[0]);
        let first = angle(start_world);
        let distance = |theta: f64| ((theta - first) * direction).rem_euclid(std::f64::consts::TAU);
        let sweep = distance(angle(end_world));
        let radius = self.radius * scale;

        // The midpoint parameter can be any interior point of the circular sweep.
        // Try the halfway point and cardinal angles before rejecting off-grid geometry.
        let angles = std::iter::once(first + direction * sweep / 2.0)
            .chain((0..4).map(|index| f64::from(index) * std::f64::consts::FRAC_PI_2));
        for theta in angles {
            let offset = distance(theta);
            if offset <= 1e-10 || offset >= sweep - 1e-10 {
                continue;
            }
            let midpoint = [
                transformed_center[0] + radius * theta.cos(),
                transformed_center[1] + radius * theta.sin(),
            ];
            if let Ok(mid) = point(midpoint) {
                return Ok(NativeSegment::Arc { start, mid, end });
            }
        }
        Err("SVG circular arc interior point is not representable on the micrometer grid".into())
    }
}

fn path(mut s: &str, segments: &mut Vec<Segment>, arcs: &mut Vec<Arc>) -> Result<()> {
    let mut command = ' ';
    let mut last = [0.0; 2];
    let mut first = [0.0; 2];
    let mut started = false;
    if !matches!(separators(s).as_bytes().first(), Some(b'M' | b'm')) {
        return Err("SVG path must begin with moveto".into());
    }
    while !separators(s).is_empty() {
        s = separators(s);
        if let Some(c) = s.chars().next().filter(char::is_ascii_alphabetic) {
            command = c;
            s = &s[1..];
        }
        let relative = command.is_ascii_lowercase();
        let origin = if relative { last } else { [0.0, 0.0] };
        let next = match command {
            'M' | 'm' => {
                first = [origin[0] + number(&mut s)?, origin[1] + number(&mut s)?];
                last = first;
                started = true;
                command = if relative { 'l' } else { 'L' };
                continue;
            }
            'L' | 'l' => [origin[0] + number(&mut s)?, origin[1] + number(&mut s)?],
            'H' | 'h' => [origin[0] + number(&mut s)?, last[1]],
            'V' | 'v' => [last[0], origin[1] + number(&mut s)?],
            'Z' | 'z' if started => {
                command = ' ';
                if first != last {
                    segments.push([last, first]);
                }
                last = first;
                continue;
            }
            'A' | 'a' => {
                let arc = parse_arc(&mut s, last, origin)?;
                last = arc.end;
                arcs.push(arc);
                continue;
            }
            'C' | 'c' | 'Q' | 'q' | 'S' | 's' | 'T' | 't' => {
                return Err("curved SVG path segment".into());
            }
            _ => return Err("unknown or incomplete SVG path command".into()),
        };
        segments.push([last, next]);
        last = next;
    }
    Ok(())
}

fn primitive(node: Node<'_, '_>, result: &mut Vec<Segment>, arcs: &mut Vec<Arc>) -> Result<()> {
    let attr = |name| {
        node.attribute(name)
            .ok_or_else(|| format!("missing SVG {name}"))
    };
    let coord = |name, default: Option<&str>| -> Result<f64> {
        let input = node
            .attribute(name)
            .or(default)
            .ok_or_else(|| format!("missing SVG {name}"))?;
        Ok(length(input)?.0 / PX)
    };
    match node.tag_name().name() {
        "rect" => {
            if coord("rx", Some("0"))? != 0.0 || coord("ry", Some("0"))? != 0.0 {
                return Err("rounded SVG rectangle".into());
            }
            let (x, y, w, h) = (
                coord("x", Some("0"))?,
                coord("y", Some("0"))?,
                coord("width", None)?,
                coord("height", None)?,
            );
            if w <= 0.0 || h <= 0.0 {
                return Err("SVG rectangle dimensions must be positive".into());
            }
            edges(
                &[[x, y], [x + w, y], [x + w, y + h], [x, y + h]],
                true,
                result,
            );
        }
        "line" => result.push([
            [coord("x1", Some("0"))?, coord("y1", Some("0"))?],
            [coord("x2", Some("0"))?, coord("y2", Some("0"))?],
        ]),
        kind @ ("polygon" | "polyline") => {
            let points = numbers(attr("points")?)?;
            if points.len() < 4 || points.len() % 2 != 0 {
                return Err("invalid SVG points".into());
            }
            edges(points.as_chunks::<2>().0, kind == "polygon", result);
        }
        "path" => path(attr("d")?, result, arcs)?,
        "circle" | "ellipse" => return Err("curved SVG outline primitive".into()),
        _ => return Err("unsupported SVG outline element".into()),
    }
    Ok(())
}

fn geometry_attributes(node: Node<'_, '_>) -> Result<()> {
    for attribute in node.attributes() {
        if matches!(
            attribute.name(),
            "style" | "class" | "clip-path" | "mask" | "filter" | "display" | "visibility"
        ) {
            return Err(format!("unsupported SVG geometry attribute {}", attribute.name()).into());
        }
    }
    Ok(())
}

fn collect(
    root: Node<'_, '_>,
    matrix: Matrix,
    segments: &mut Vec<Segment>,
    arcs: &mut Vec<NativeSegment>,
    unsupported: &mut Vec<String>,
) {
    let mut pending: Vec<_> = root
        .children()
        .rev()
        .filter(Node::is_element)
        .map(|node| (node, matrix))
        .collect();
    while let Some((node, parent)) = pending.pop() {
        let tag = node.tag_name().name();
        let local = || -> Result<Matrix> {
            if node.tag_name().namespace().is_some_and(|ns| ns != NS) {
                return Err("foreign geometry namespace".into());
            }
            geometry_attributes(node)?;
            Ok(transform(node.attribute("transform").unwrap_or(""))?.then(parent))
        };
        match local() {
            Ok(matrix) if tag == "g" => pending.extend(
                node.children()
                    .rev()
                    .filter(Node::is_element)
                    .map(|child| (child, matrix)),
            ),
            Ok(_) if matches!(tag, "title" | "desc" | "metadata" | "defs") => {}
            Ok(matrix) => {
                let mut local = Vec::new();
                let mut local_arcs = Vec::new();
                if let Err(error) = primitive(node, &mut local, &mut local_arcs) {
                    unsupported.push(format!("{tag}: {error}"));
                    continue;
                }
                segments.extend(
                    local
                        .into_iter()
                        .map(|[a, b]| [matrix.apply(a), matrix.apply(b)]),
                );
                for arc in local_arcs {
                    match arc.native(matrix) {
                        Ok(arc) => arcs.push(arc),
                        Err(error) => unsupported.push(format!("{tag}: {error}")),
                    }
                }
            }
            Err(error) => unsupported.push(format!("{tag}: {error}")),
        }
    }
}

pub(in crate::import) fn parse(input: &str) -> Result<Plan> {
    let doc = roxmltree::Document::parse(input)?;
    if doc
        .root()
        .children()
        .any(|node| node.pi().is_some_and(|pi| pi.target == "xml-stylesheet"))
    {
        return Err("external SVG stylesheets are unsupported".into());
    }
    let root = doc.root_element();
    if root.tag_name().name() != "svg" || root.tag_name().namespace().is_some_and(|ns| ns != NS) {
        return Err("expected an SVG root element".into());
    }
    let (width, x_unit) = length(
        root.attribute("width")
            .ok_or("SVG needs an explicit width")?,
    )?;
    let (height, y_unit) = length(
        root.attribute("height")
            .ok_or("SVG needs an explicit height")?,
    )?;
    if width <= 0.0 || height <= 0.0 {
        return Err("SVG viewport dimensions must be positive".into());
    }
    let units = if x_unit == y_unit { x_unit } else { "mixed" };
    let mut unsupported = Vec::new();
    if x_unit != y_unit {
        unsupported.push(format!(
            "SVG viewport width and height use mixed coordinate units ({x_unit} and {y_unit})"
        ));
    }
    let mut segments = Vec::new();
    let matrix = viewport(root, width, height)?;
    if let Err(error) = geometry_attributes(root) {
        unsupported.push(error.to_string());
    }
    if root.attribute("transform").is_some()
        || root.attribute("x").is_some()
        || root.attribute("y").is_some()
    {
        unsupported.push("root SVG transforms or offsets are unsupported; use a group".into());
    }
    if root.descendants().any(|node| node.has_tag_name("style")) {
        unsupported.push("SVG stylesheets can change outline geometry".into());
    }
    let mut arcs = Vec::new();
    collect(root, matrix, &mut segments, &mut arcs, &mut unsupported);
    if segments
        .iter()
        .flatten()
        .any(|p| p[0] < -1e-8 || p[1] < -1e-8 || p[0] > width + 1e-8 || p[1] > height + 1e-8)
    {
        unsupported.push("outline extends outside the SVG viewport".into());
    }
    if arcs.is_empty() {
        return Ok(plan(units, segments, unsupported));
    }
    Ok(plan_profile(units, unsupported, || {
        for [start, end] in segments {
            arcs.push(NativeSegment::Line {
                start: point(start)?,
                end: point(end)?,
            });
        }
        let profile = segmented_profile(arcs)?;
        let outline = profile.bounds();
        if outline.min.iter().any(|&value| value < 0)
            || f64::from(outline.max[0]) > width * 1000.0 + 1e-7
            || f64::from(outline.max[1]) > height * 1000.0 + 1e-7
        {
            return Err("outline extends outside the SVG viewport".into());
        }
        Ok(profile)
    }))
}
