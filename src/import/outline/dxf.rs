use super::{Segment, edges, plan};
use crate::import::Plan;
use crate::model::Result;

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
    number(value(entity, code).ok_or_else(|| format!("missing DXF group {code}"))?)
}

fn entity(kind: &str, groups: &[Group<'_>], segments: &mut Vec<Segment>) -> Result<()> {
    for &(code, raw) in groups {
        match code {
            30 | 31 | 38 | 39 | 210 | 220 if number(raw)? != 0.0 => {
                return Err("elevated geometry, thickness, or nonstandard extrusion".into());
            }
            230 if number(raw)? != 1.0 => return Err("nonstandard extrusion".into()),
            42 if number(raw)? != 0.0 => return Err("curved polyline bulge".into()),
            40 | 41 | 43 if number(raw)? != 0.0 => return Err("wide polyline segment".into()),
            67 if raw != "0" => return Err("paper-space geometry".into()),
            410 if !raw.eq_ignore_ascii_case("model") => return Err("paper-space geometry".into()),
            _ => {}
        }
    }
    match kind {
        "LINE" => segments.push([
            [coord(groups, 10)?, coord(groups, 20)?],
            [coord(groups, 11)?, coord(groups, 21)?],
        ]),
        "LWPOLYLINE" => {
            let flags = value(groups, 70).unwrap_or("0").parse::<u16>()?;
            if flags & !129 != 0 {
                return Err("unsupported polyline flags".into());
            }
            if flags & 1 == 0 {
                return Err("open DXF polyline".into());
            }
            let count: usize = value(groups, 90)
                .ok_or("missing DXF vertex count")?
                .parse()?;
            let mut vertices = Vec::new();
            let mut pending = None;
            for &(code, raw) in groups {
                match code {
                    10 if pending.is_none() => pending = Some(number(raw)?),
                    20 => {
                        vertices.push([pending.take().ok_or("DXF vertex lacks X")?, number(raw)?])
                    }
                    10 => return Err("DXF vertex lacks Y".into()),
                    _ => {}
                }
            }
            if pending.is_some() || count != vertices.len() || count < 3 {
                return Err("invalid DXF polyline vertex count".into());
            }
            edges(&vertices, true, segments);
        }
        _ => return Err("unsupported DXF outline entity".into()),
    }
    Ok(())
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
    let mut rest = entities;
    while let Some((&(code, kind), tail)) = rest.split_first() {
        if code != 0 {
            return Err("expected DXF entity group 0".into());
        }
        let end = tail.iter().position(|g| g.0 == 0).unwrap_or(tail.len());
        if let Err(error) = entity(kind, &tail[..end], &mut segments) {
            unsupported.push(format!("{kind}: {error}"));
        }
        rest = &tail[end..];
    }
    for p in segments.iter_mut().flatten() {
        *p = [p[0] * scale, -p[1] * scale];
    }
    Ok(plan(units, segments, unsupported))
}
