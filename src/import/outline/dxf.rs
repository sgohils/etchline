use super::{Segment, edges, plan, plan_profile, segmented_profile};
use crate::import::Plan;
use crate::model::{Result, point};
use crate::profile::Segment as NativeSegment;

type Group<'a> = (u16, &'a str);

fn groups(input: &str) -> Result<Vec<Group<'_>>> {
    let mut lines = input.trim_start_matches('\u{feff}').lines();
    let mut output = Vec::new();
    while let Some(code) = lines.next() {
        if code.trim().is_empty() && lines.clone().all(|line| line.trim().is_empty()) {
            break;
        }
        let code = code.trim().parse()?;
        let value = lines.next().ok_or("DXF group is missing its value")?.trim();
        if code != 999 {
            output.push((code, value));
        }
    }
    Ok(output)
}

fn value<'a>(groups: &[Group<'a>], code: u16) -> Option<&'a str> {
    groups.iter().find(|g| g.0 == code).map(|g| g.1)
}

fn number(raw: &str) -> Result<f64> {
    let value: f64 = raw.parse()?;
    if !value.is_finite() {
        return Err("DXF coordinate must be finite".into());
    }
    Ok(value)
}

fn coord(entity: &[Group<'_>], code: u16) -> Result<f64> {
    let mut values = entity.iter().filter(|group| group.0 == code);
    let raw = values
        .next()
        .ok_or_else(|| format!("missing DXF group {code}"))?
        .1;
    if values.next().is_some() {
        return Err(format!("duplicate DXF coordinate group {code}").into());
    }
    number(raw)
}

fn plane(groups: &[Group<'_>], arc: bool) -> Result<()> {
    for &(code, raw) in groups {
        match code {
            30 | 31 | 38 | 39 | 210 | 220 if number(raw)? != 0.0 => {
                return Err("elevated geometry, thickness, or nonstandard extrusion".into());
            }
            230 if number(raw)? != 1.0 => return Err("nonstandard extrusion".into()),
            40 if arc => {}
            40 | 41 | 43 if number(raw)? != 0.0 => return Err("wide polyline segment".into()),
            67 if raw != "0" => return Err("paper-space geometry".into()),
            410 if !raw.eq_ignore_ascii_case("model") => return Err("paper-space geometry".into()),
            _ => {}
        }
    }
    Ok(())
}

fn closed(groups: &[Group<'_>]) -> Result<()> {
    let flags = value(groups, 70).unwrap_or("0").parse::<u16>()?;
    if flags & !129 != 0 {
        return Err("unsupported polyline flags".into());
    }
    if flags & 1 == 0 {
        return Err("open DXF polyline".into());
    }
    Ok(())
}

struct Curves {
    scale: f64,
    segments: Vec<NativeSegment>,
}

impl Curves {
    fn arc(&mut self, start: [f64; 2], mid: [f64; 2], end: [f64; 2]) -> Result<()> {
        let native = |[x, y]: [f64; 2]| point([x * self.scale, -y * self.scale]);
        self.segments.push(NativeSegment::Arc {
            start: native(start)?,
            mid: native(mid)?,
            end: native(end)?,
        });
        Ok(())
    }
}

fn arc_entity(groups: &[Group<'_>], curves: &mut Curves) -> Result<()> {
    let [cx, cy] = [coord(groups, 10)?, coord(groups, 20)?];
    let radius = coord(groups, 40)?;
    let start = coord(groups, 50)?.to_radians();
    let end = coord(groups, 51)?.to_radians();
    let sweep = (end - start).rem_euclid(std::f64::consts::TAU);
    if radius <= 0.0 || sweep < 1e-10 || std::f64::consts::TAU - sweep < 1e-10 {
        return Err("DXF ARC requires a positive radius and a distinct end angle".into());
    }
    let position = |theta: f64| [cx + radius * theta.cos(), cy + radius * theta.sin()];
    let [a, b] = [position(start), position(end)];
    let directions = std::iter::once(start + sweep / 2.0)
        .chain((0..4).map(|i| f64::from(i) * std::f64::consts::FRAC_PI_2));
    for theta in directions {
        let offset = (theta - start).rem_euclid(std::f64::consts::TAU);
        if offset > 1e-10 && offset < sweep - 1e-10 && curves.arc(a, position(theta), b).is_ok() {
            return Ok(());
        }
    }
    Err("DXF ARC is not representable on the micrometer grid".into())
}

type Vertex = ([f64; 2], Option<f64>);

fn polyline_edges(
    vertices: &[Vertex],
    segments: &mut Vec<Segment>,
    curves: &mut Curves,
) -> Result<()> {
    if vertices
        .iter()
        .all(|(_, bulge)| bulge.unwrap_or(0.0) == 0.0)
    {
        let points: Vec<_> = vertices.iter().map(|(point, _)| *point).collect();
        edges(&points, true, segments);
        return Ok(());
    }
    for ((start, bulge), (end, _)) in vertices.iter().zip(vertices.iter().cycle().skip(1)) {
        let bulge = bulge.unwrap_or(0.0);
        if bulge == 0.0 {
            if start != end {
                segments.push([*start, *end]);
            }
        } else {
            if start == end {
                return Err("DXF bulge requires distinct endpoints".into());
            }
            let dx = (end[0] - start[0]) / 2.0;
            let dy = (end[1] - start[1]) / 2.0;
            let mid = [start[0] + dx + dy * bulge, start[1] + dy - dx * bulge];
            curves
                .arc(*start, mid, *end)
                .map_err(|error| format!("DXF bulge: {error}"))?;
        }
    }
    Ok(())
}

fn entity(
    kind: &str,
    groups: &[Group<'_>],
    segments: &mut Vec<Segment>,
    curves: &mut Curves,
) -> Result<()> {
    if matches!(kind, "CIRCLE" | "ELLIPSE" | "SPLINE") {
        return Err(format!(
            "unsupported DXF outline entity {kind}: curved contours are unsupported"
        )
        .into());
    }
    if !matches!(kind, "LINE" | "LWPOLYLINE" | "ARC") {
        return Err("unsupported DXF outline entity".into());
    }
    plane(groups, kind == "ARC")?;
    match kind {
        "LINE" => segments.push([
            [coord(groups, 10)?, coord(groups, 20)?],
            [coord(groups, 11)?, coord(groups, 21)?],
        ]),
        "ARC" => arc_entity(groups, curves)?,
        "LWPOLYLINE" => {
            closed(groups)?;
            let count: usize = value(groups, 90)
                .ok_or("missing DXF vertex count")?
                .parse()?;
            let mut vertices: Vec<Vertex> = Vec::new();
            let mut pending = None;
            for &(code, raw) in groups {
                match code {
                    10 if pending.is_none() => pending = Some(number(raw)?),
                    20 => vertices.push((
                        [pending.take().ok_or("DXF vertex lacks X")?, number(raw)?],
                        None,
                    )),
                    10 => return Err("DXF vertex lacks Y".into()),
                    42 if pending.is_none() => {
                        let (_, bulge) = vertices.last_mut().ok_or("DXF bulge lacks a vertex")?;
                        if bulge.replace(number(raw)?).is_some() {
                            return Err("duplicate DXF bulge group".into());
                        }
                    }
                    42 => return Err("DXF bulge lacks a complete vertex".into()),
                    _ => {}
                }
            }
            if pending.is_some() || count != vertices.len() || count < 3 {
                return Err("invalid DXF polyline vertex count".into());
            }
            polyline_edges(&vertices, segments, curves)?;
        }
        _ => unreachable!("supported entity checked above"),
    }
    Ok(())
}

fn record<'a, 'b>(rest: &mut &'b [Group<'a>]) -> Result<(&'a str, &'b [Group<'a>])> {
    let (&(code, tag), tail) = rest.split_first().ok_or("missing DXF entity")?;
    if code != 0 {
        return Err("expected DXF entity group 0".into());
    }
    let end = tail.iter().position(|g| g.0 == 0).unwrap_or(tail.len());
    *rest = &tail[end..];
    Ok((tag, &tail[..end]))
}

fn classic_polyline(
    header: &[Group<'_>],
    rest: &mut &[Group<'_>],
    segments: &mut Vec<Segment>,
    curves: &mut Curves,
) -> Result<()> {
    plane(header, false)?;
    closed(header)?;
    let mut vertices = Vec::new();
    loop {
        if !matches!(rest.first(), Some((0, "VERTEX" | "SEQEND"))) {
            return Err("DXF POLYLINE is missing SEQEND".into());
        }
        let (tag, vertex) = record(rest)?;
        if tag == "SEQEND" {
            break;
        }
        plane(vertex, false)?;
        if value(vertex, 70).unwrap_or("0").parse::<u16>()? != 0 {
            return Err("nonplanar or curved DXF vertex flags".into());
        }
        let bulge = value(vertex, 42).map(|_| coord(vertex, 42)).transpose()?;
        vertices.push(([coord(vertex, 10)?, coord(vertex, 20)?], bulge));
    }
    if vertices.len() < 3 {
        return Err("invalid DXF polyline vertex count".into());
    }
    polyline_edges(&vertices, segments, curves)
}

fn section<'a, 'b>(groups: &'b [Group<'a>], name: &str) -> Result<&'b [Group<'a>]> {
    let mut matches = groups
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0] == (0, "SECTION") && pair[1] == (2, name));
    let start = matches
        .next()
        .ok_or_else(|| format!("missing DXF {name} section"))?
        .0
        + 2;
    if matches.next().is_some() {
        return Err(format!("multiple DXF {name} sections").into());
    }
    let end = groups[start..]
        .iter()
        .position(|g| *g == (0, "ENDSEC"))
        .ok_or("unclosed DXF section")?;
    Ok(&groups[start..start + end])
}

pub(in crate::import) fn parse(input: &str) -> Result<Plan> {
    let groups = groups(input)?;
    if groups.last() != Some(&(0, "EOF")) {
        return Err("expected ASCII DXF with EOF group".into());
    }
    let header = section(&groups, "HEADER")?;
    let mut insunits = header.windows(2).filter(|pair| pair[0] == (9, "$INSUNITS"));
    let (units, scale) = match insunits.next().map(|pair| pair[1]) {
        Some((70, "1")) => ("in", 25.4),
        Some((70, "2")) => ("ft", 304.8),
        Some((70, "4")) => ("mm", 1.0),
        Some((70, "5")) => ("cm", 10.0),
        Some((70, "6")) => ("m", 1000.0),
        Some((70, "13")) => ("um", 0.001),
        _ => return Err("DXF requires an explicit supported nonzero $INSUNITS value".into()),
    };
    if insunits.next().is_some() {
        return Err("duplicate DXF $INSUNITS".into());
    }
    let entities = section(&groups, "ENTITIES")?;
    let mut unsupported = Vec::new();
    let mut segments = Vec::new();
    let mut curves = Curves {
        scale,
        segments: Vec::new(),
    };
    let mut rest = entities;
    while !rest.is_empty() {
        let (kind, fields) = record(&mut rest)?;
        let result = if kind == "POLYLINE" {
            classic_polyline(fields, &mut rest, &mut segments, &mut curves)
        } else {
            entity(kind, fields, &mut segments, &mut curves)
        };
        if let Err(error) = result {
            unsupported.push(format!("{kind}: {error}"));
        }
    }
    for p in segments.iter_mut().flatten() {
        *p = [p[0] * scale, -p[1] * scale];
    }
    if curves.segments.is_empty() {
        return Ok(plan(units, segments, unsupported));
    }
    Ok(plan_profile(units, unsupported, || {
        for [start, end] in segments {
            curves.segments.push(NativeSegment::Line {
                start: point(start)?,
                end: point(end)?,
            });
        }
        segmented_profile(curves.segments)
    }))
}
