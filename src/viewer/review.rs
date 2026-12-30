use crate::engine::Engine;
use crate::geometry::{Copper, CopperLayer, Item, items};
use crate::model::{Board, LIMIT, Point, Result};
use crate::pour::{FillSnapshot, Region};
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeMap;

struct Query<'a>(BTreeMap<&'a str, String>);

impl<'a> Query<'a> {
    fn parse(raw: &'a str, expected: &[&str]) -> Result<Self> {
        let mut values = BTreeMap::new();
        for pair in raw.split('&') {
            let (key, value) = pair.split_once('=').ok_or("invalid query parameter")?;
            let value = super::decode_component(value).ok_or("invalid encoded query value")?;
            if !expected
                .iter()
                .any(|allowed| allowed.trim_start_matches('?') == key)
                || values.insert(key, value).is_some()
            {
                return Err("unexpected or duplicate query parameter".into());
            }
        }
        if expected
            .iter()
            .any(|key| !key.starts_with('?') && !values.contains_key(key))
        {
            return Err("missing query parameter".into());
        }
        Ok(Self(values))
    }

    fn get(&self, key: &str) -> &str {
        &self.0[key]
    }

    fn point(&self, x: &str, y: &str) -> Result<Point> {
        let point: Point = [self.get(x).parse()?, self.get(y).parse()?];
        if point.iter().any(|v| !(-LIMIT..=LIMIT).contains(v)) {
            return Err("query point is outside board coordinate limits".into());
        }
        Ok(point)
    }
}

fn layer(board: &Board, name: &str) -> Result<CopperLayer> {
    let index = board
        .copper_layer_names()
        .position(|layer| layer == name)
        .ok_or("unknown copper layer")?;
    Ok(CopperLayer::at(index, board.inner_copper_layers.len() + 2))
}

pub(super) fn regional_rules_svg(engine: &Engine, raw: &str) -> Result<Vec<u8>> {
    let query = Query::parse(raw, &["revision", "layer"])?;
    let revision = query.get("revision").parse()?;
    let layer_name = query.get("layer");
    crate::project::with_project(engine.project_path(), false, |project| {
        let board = project.board(revision)?;
        layer(board, layer_name)?;
        let outline = board.outline.ok_or("board requires an outline")?;
        let width = f64::from(outline.max[0] - outline.min[0]) / 1000.0;
        let height = f64::from(outline.max[1] - outline.min[1]) / 1000.0;
        let mut svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}mm" height="{height}mm" viewBox="0 0 {width} {height}" role="img" aria-label="Regional rules for {layer_name}"><title>Regional rule overlay: {layer_name}</title><desc>Polygons show regional width and clearance values on this copper layer.</desc><g fill="#eb5370" fill-opacity="0.14" stroke="#a91d3b" stroke-width="0.12">"##
        );
        for (id, region) in &board.rule_regions {
            if !region.layers.is_empty() && !region.layers.contains(layer_name) {
                continue;
            }
            if region.minimum_trace_width_um.is_none() && region.clearance_um.is_none() {
                continue;
            }
            let points = region
                .polygon
                .iter()
                .map(|point| {
                    let x = if layer_name == "bottom" {
                        outline.max[0] - point[0]
                    } else {
                        point[0] - outline.min[0]
                    };
                    let y = point[1] - outline.min[1];
                    format!("{:.3},{:.3}", f64::from(x) / 1000.0, f64::from(y) / 1000.0)
                })
                .collect::<Vec<_>>()
                .join(" ");
            let width_text = region.minimum_trace_width_um.map_or_else(
                || "inherited".into(),
                |value| format!("{:.3} mm", f64::from(value) / 1000.0),
            );
            let clearance_text = region.clearance_um.map_or_else(
                || "inherited".into(),
                |value| format!("{:.3} mm", f64::from(value) / 1000.0),
            );
            let safe_id = crate::visual::svg::escape(id);
            use std::fmt::Write as _;
            writeln!(
                svg,
                "<polygon data-region=\"{safe_id}\" data-minimum-width-um=\"{}\" data-clearance-um=\"{}\" points=\"{points}\"/><text x=\"{}\" y=\"{}\" fill=\"#641329\" stroke=\"none\" font-size=\"0.65\">{safe_id}: width {width_text}, clearance {clearance_text}</text>",
                region
                    .minimum_trace_width_um
                    .map_or_else(|| "inherited".into(), |value| value.to_string()),
                region
                    .clearance_um
                    .map_or_else(|| "inherited".into(), |value| value.to_string()),
                points
                    .split_whitespace()
                    .next()
                    .and_then(|pair| pair.split_once(',').map(|(x, _)| x))
                    .unwrap_or("0"),
                points
                    .split_whitespace()
                    .next()
                    .and_then(|pair| pair.split_once(',').map(|(_, y)| y))
                    .unwrap_or("0")
            )?;
        }
        svg.push_str("</g></svg>");
        Ok(svg.into_bytes())
    })
}

#[derive(Serialize)]
struct Hit<'a> {
    id: String,
    kind: &'static str,
    net: Option<&'a str>,
}

pub(super) fn hits(engine: &Engine, raw: &str) -> Result<Vec<u8>> {
    let query = Query::parse(raw, &["revision", "layer", "x", "y", "?net"])?;
    let revision = query.get("revision").parse()?;
    let point = query.point("x", "y")?;
    crate::project::with_project(engine.project_path(), false, |project| {
        let board = project.board(revision)?;
        let layer = layer(board, query.get("layer"))?;
        let net_names = board.resolved_net_names();
        let isolated = query
            .0
            .get("net")
            .map(|net| net_names.get(net).ok_or("unknown isolated net"))
            .transpose()?;
        let items = items(board);
        let mut hits = BTreeMap::new();
        for item in items
            .iter()
            .filter(|item| isolated.is_none_or(|net| item.net_identity.as_ref() == Some(net)))
        {
            if item
                .copper_on_layer(layer)
                .is_some_and(|copper| copper.signed_distance(point) <= 0.0)
            {
                let (rank, kind) = if item.id.starts_with("via/") {
                    (0, "via")
                } else if item.id.starts_with("track/") {
                    (2, "track")
                } else {
                    (1, "pad")
                };
                hits.insert(
                    (rank, item.id.clone()),
                    Hit {
                        id: item.id.clone(),
                        kind,
                        net: item.net,
                    },
                );
            }
        }
        let fills = FillSnapshot::evaluate(board, &items);
        for (name, net, fill) in fills
            .named_layer_fills(layer)
            .filter(|(_, net, _)| isolated.is_none_or(|name| name == net))
        {
            for region in &fill.regions {
                if region.contains(point) {
                    let id = pour_id(name, region);
                    hits.insert(
                        (3, id.clone()),
                        Hit {
                            id,
                            kind: "pour",
                            net: Some(net),
                        },
                    );
                }
            }
        }
        Ok(serde_json::to_vec(
            &json!({"revision":revision,"layer":query.get("layer"),
            "point_um":point,"hits":hits.into_values().collect::<Vec<_>>()}),
        )?)
    })
}

pub(super) fn drill_snap(engine: &Engine, raw: &str) -> Result<Vec<u8>> {
    let query = Query::parse(raw, &["revision", "layer", "x", "y", "radius_um"])?;
    let revision = query.get("revision").parse()?;
    let point = query.point("x", "y")?;
    let radius: i32 = query.get("radius_um").parse()?;
    if !(0..=5000).contains(&radius) {
        return Err("drill snap radius must be in 0..=5000 micrometers".into());
    }
    crate::project::with_project(engine.project_path(), false, |project| {
        let board = project.board(revision)?;
        let layer = layer(board, query.get("layer"))?;
        let items = items(board);
        let plated = items.iter().filter_map(|item| {
            let bore = item.bore()?;
            bore.layers.includes(layer).then(|| {
                let center = item.slot.map_or(bore.a, |slot| slot.center);
                (item.id.clone(), center)
            })
        });
        let unplated = board
            .holes
            .iter()
            .map(|(id, hole)| (format!("hole/{id}"), hole.center()));
        let selected = plated
            .chain(unplated)
            .filter_map(|(id, center)| {
                let distance = (0..2)
                    .map(|axis| i64::from(center[axis] - point[axis]).pow(2))
                    .sum::<i64>();
                (distance <= i64::from(radius).pow(2)).then_some((distance, id, center))
            })
            .min();
        let snap = selected.map(|(_, id, center)| json!({"id":id,"center_um":center}));
        Ok(serde_json::to_vec(
            &json!({"revision":revision,"snap":snap}),
        )?)
    })
}

fn pour_id(name: Option<&str>, region: &Region) -> String {
    format!("pour/{}/{}", name.unwrap_or("default"), region.id)
}

enum PickedCopper<'a> {
    Lands {
        shapes: Vec<Copper>,
        net: Option<&'a str>,
    },
    Pour {
        region: &'a Region,
        net: &'a str,
    },
}

impl<'a> PickedCopper<'a> {
    fn find(
        id: &str,
        layer: CopperLayer,
        items: &'a [Item<'_>],
        fills: &'a FillSnapshot,
    ) -> Result<Self> {
        if id.starts_with("pour/") {
            for (name, net, fill) in fills.named_layer_fills(layer) {
                if let Some(region) = fill
                    .regions
                    .iter()
                    .find(|region| pour_id(name, region) == id)
                {
                    return Ok(Self::Pour { region, net });
                }
            }
        } else {
            let mut shapes = Vec::new();
            let mut net = None;
            for item in items.iter().filter(|item| item.id == id) {
                let copper = item.copper_on_layer(layer).cloned().or_else(|| {
                    item.has_layer_overrides()
                        .then(|| item.bore())
                        .flatten()
                        .filter(|bore| bore.layers.includes(layer))
                });
                if let Some(copper) = copper {
                    shapes.push(copper);
                    net = item.net;
                }
            }
            if !shapes.is_empty() {
                return Ok(Self::Lands { shapes, net });
            }
        }
        Err("picked copper object is unavailable on the layer".into())
    }

    fn net(&self) -> Option<&str> {
        match self {
            Self::Lands { net, .. } => *net,
            Self::Pour { net, .. } => Some(net),
        }
    }

    fn gap(&self, other: &Self) -> f64 {
        match (self, other) {
            (Self::Lands { shapes: a, .. }, Self::Lands { shapes: b, .. }) => a
                .iter()
                .flat_map(|first| b.iter().map(move |second| first.gap(second)))
                .fold(f64::INFINITY, f64::min),
            (Self::Lands { shapes, .. }, Self::Pour { region, .. })
            | (Self::Pour { region, .. }, Self::Lands { shapes, .. }) => shapes
                .iter()
                .map(|land| region.copper_gap(land))
                .fold(f64::INFINITY, f64::min),
            (Self::Pour { region: a, .. }, Self::Pour { region: b, .. }) => a.region_gap(b),
        }
    }
}

pub(super) fn copper_gap(engine: &Engine, raw: &str) -> Result<Vec<u8>> {
    let query = Query::parse(raw, &["revision", "layer", "first", "second"])?;
    let revision = query.get("revision").parse()?;
    let first = query.get("first");
    let second = query.get("second");
    if first == second {
        return Err("select two distinct copper objects".into());
    }
    crate::project::with_project(engine.project_path(), false, |project| {
        let board = project.board(revision)?;
        let layer = layer(board, query.get("layer"))?;
        let items = items(board);
        let fills = FillSnapshot::evaluate(board, &items);
        let a = PickedCopper::find(first, layer, &items, &fills)?;
        let b = PickedCopper::find(second, layer, &items, &fills)?;
        let resolved = board.resolved_net_names();
        let [net_a, net_b] = [a.net(), b.net()].map(|net| net.and_then(|id| resolved.get(id)));
        let clearance = if net_a.is_some() && net_a == net_b {
            None
        } else {
            Some(board.copper_clearance(a.net(), b.net()))
        };
        let gap = a.gap(&b);
        Ok(serde_json::to_vec(
            &json!({"revision":revision,"first":first,"second":second,
            "gap_um":gap,"clearance_um":clearance,
            "below_clearance":clearance.is_some_and(|minimum|gap < minimum-1e-7)}),
        )?)
    })
}

fn view_layer(board: &Board, name: &str) -> Result<(Option<crate::model::Side>, Option<usize>)> {
    Ok(match layer(board, name)? {
        CopperLayer::Top => (Some(crate::model::Side::Top), None),
        CopperLayer::Bottom => (Some(crate::model::Side::Bottom), None),
        CopperLayer::Inner(index) => (None, Some(index)),
    })
}

pub(super) fn isolated_svg(
    engine: &Engine,
    revision: u64,
    name: &str,
    net: &str,
) -> Result<Vec<u8>> {
    crate::project::with_project(engine.project_path(), false, |project| {
        let board = project.board(revision)?;
        let net_names = board.resolved_net_names();
        let canonical = net_names.get(net).ok_or("unknown isolated net")?;
        let (side, inner) = view_layer(board, name)?;
        Ok(crate::visual::svg::render(
            board,
            side,
            inner,
            false,
            Default::default(),
            Some(canonical),
        )?
        .into_bytes())
    })
}

pub(super) fn comparison_svg(engine: &Engine, raw: &str) -> Result<Vec<u8>> {
    let query = Query::parse(raw, &["revision", "against", "layer"])?;
    let revision = query.get("revision").parse()?;
    let against = query.get("against").parse()?;
    crate::project::with_project(engine.project_path(), false, |project| {
        let board = project.board(revision)?;
        let other = project.board(against)?;
        let own = board.outline.ok_or("selected revision has no outline")?;
        let compare = other.outline.ok_or("comparison revision has no outline")?;
        let shared = crate::model::Rect {
            min: std::array::from_fn(|axis| own.min[axis].min(compare.min[axis])),
            max: std::array::from_fn(|axis| own.max[axis].max(compare.max[axis])),
        };
        let (side, inner) = view_layer(board, query.get("layer"))?;
        Ok(crate::visual::svg::render_in_frame(
            board,
            side,
            inner,
            false,
            Default::default(),
            None,
            Some(shared),
        )?
        .into_bytes())
    })
}

pub(super) fn via_span(engine: &Engine, raw: &str) -> Result<Vec<u8>> {
    let query = Query::parse(raw, &["revision", "id"])?;
    let revision = query.get("revision").parse()?;
    let id = query
        .get("id")
        .strip_prefix("via/")
        .ok_or("expected via id")?;
    crate::project::with_project(engine.project_path(), false, |project| {
        let board = project.board(revision)?;
        let via = board.vias.get(id).ok_or("unknown via")?;
        let (from, to) = if let Some(span) = &via.span {
            span.indices(&board.inner_copper_layers)?
        } else {
            (0, board.inner_copper_layers.len() + 1)
        };
        let layers = board
            .copper_layer_names()
            .skip(from)
            .take(to - from + 1)
            .collect::<Vec<_>>();
        Ok(serde_json::to_vec(
            &json!({"revision":revision,"id":id,"at_um":via.at,"layers":layers}),
        )?)
    })
}

fn inspect_report(engine: &Engine, revision: u64, view: &str) -> Result<serde_json::Value> {
    let reply = engine.call("inspect", json!({"revision":revision,"view":view}))?;
    if let Some(path) = crate::native_path::decode(&reply["report"]) {
        Ok(serde_json::from_reader(std::fs::File::open(path)?)?)
    } else {
        Ok(reply)
    }
}

pub(super) fn findings(engine: &Engine, raw: &str) -> Result<Vec<u8>> {
    let query = Query::parse(raw, &["revision", "?layer", "?severity"])?;
    let revision = query.get("revision").parse()?;
    let severity = query.0.get("severity").map(String::as_str);
    if !matches!(severity, None | Some("error" | "warning")) {
        return Err("unknown review severity".into());
    }
    let selected = query.0.get("layer").map(String::as_str);
    let drc = inspect_report(engine, revision, "board")?;
    let dfm = inspect_report(engine, revision, "dfm")?;
    crate::project::with_project(engine.project_path(), false, |project| {
        let board = project.board(revision)?;
        let selected_layer = selected.map(|name| layer(board, name)).transpose()?;
        let mut item_layers = BTreeMap::<String, Vec<CopperLayer>>::new();
        if selected_layer.is_some() {
            let items = items(board);
            let count = board.inner_copper_layers.len() + 2;
            for item in &items {
                item_layers.entry(item.id.clone()).or_insert_with(|| {
                    (0..count)
                        .map(|index| CopperLayer::at(index, count))
                        .filter(|layer| item.copper_on_layer(*layer).is_some())
                        .collect()
                });
            }
        }
        let errors = drc["issues"].as_array().ok_or("missing DRC issues")?;
        let warnings = dfm["issues"].as_array().ok_or("missing DFM issues")?;
        let mut findings = Vec::new();
        for (kind, issues) in [("error", errors), ("warning", warnings)] {
            if severity.is_some_and(|severity| severity != kind) {
                continue;
            }
            for issue in issues {
                if let Some(layer) = selected_layer {
                    let explicit = issue["layer"].as_str().or_else(|| issue["side"].as_str());
                    let matches = explicit.map_or_else(
                        || {
                            issue["items"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|item| item.as_str())
                                .filter_map(|id| item_layers.get(id))
                                .any(|layers| layers.contains(&layer))
                        },
                        |name| Some(name) == selected,
                    );
                    if !matches {
                        continue;
                    }
                }
                findings.push(json!({"severity":kind,"issue":issue}));
            }
        }
        Ok(serde_json::to_vec(&json!({"revision":revision,
            "source_counts":{"error":errors.len(),"warning":warnings.len()},
            "visible_count":findings.len(),"findings":findings}))?)
    })
}

pub(super) fn ratsnest(engine: &Engine, raw: &str) -> Result<Vec<u8>> {
    let query = Query::parse(raw, &["revision"])?;
    let revision = query.get("revision").parse()?;
    crate::project::with_project(engine.project_path(), false, |project| {
        let board = project.board(revision)?;
        let ratsnest = crate::ratsnest::Ratsnest::new(board);
        let mut visits = Vec::new();
        for (net, detail) in ratsnest.nets() {
            if detail.groups.len() < 2 {
                continue;
            }
            for group in detail.groups {
                if let Some((id, pad)) = group
                    .iter()
                    .find_map(|id| board.pad(id).ok().map(|pad| (id, pad)))
                {
                    visits.push(json!({"net":net,"representative":id,"pads":group,"at_um":pad.a,"layer":pad.side}));
                }
            }
        }
        Ok(serde_json::to_vec(
            &json!({"revision":revision,"groups":visits}),
        )?)
    })
}

pub(super) fn project_identity(engine: &Engine) -> String {
    use sha2::{Digest, Sha256};
    let original = engine.project_path();
    let canonical = original
        .canonicalize()
        .unwrap_or_else(|_| original.to_path_buf());
    format!(
        "{:x}",
        Sha256::digest(canonical.as_os_str().as_encoded_bytes())
    )
}

pub(super) fn bookmark_target(engine: &Engine, raw: &str) -> Result<Vec<u8>> {
    let query = Query::parse(raw, &["revision", "layer", "id"])?;
    let revision = query.get("revision").parse()?;
    let id = query.get("id");
    crate::project::with_project(engine.project_path(), false, |project| {
        let board = project.board(revision)?;
        let here = layer(board, query.get("layer"))?;
        if let Some(component) = board.components.get(id)
            && here.face() == Some(component.side)
        {
            return Ok(serde_json::to_vec(&json!({"revision":revision,
                "target":{"id":id,"kind":"component","at_um":component.at}}))?);
        }
        let items = items(board);
        let fills = FillSnapshot::evaluate(board, &items);
        let target = PickedCopper::find(id, here, &items, &fills)
            .ok()
            .map(|target| {
                let kind = id.split_once('/').map_or("pad", |(kind, _)| kind);
                json!({"id":id,"kind":kind,"net":target.net()})
            });
        Ok(serde_json::to_vec(
            &json!({"revision":revision,"target":target}),
        )?)
    })
}

pub(super) fn ghost_placement(engine: &Engine, raw: &str) -> Result<Vec<u8>> {
    let query = Query::parse(raw, &["revision", "id", "x", "y", "rotation"])?;
    let revision = query.get("revision").parse()?;
    let reference = query.get("id");
    let x: f64 = query.get("x").parse()?;
    let y: f64 = query.get("y").parse()?;
    let rotation: f64 = query.get("rotation").parse()?;
    crate::project::with_project(engine.project_path(), false, |project| {
        let board = project.board(revision)?;
        let original = board
            .components
            .get(reference)
            .ok_or_else(|| format!("unknown component {reference:?}"))?;
        let footprint =
            board.footprint(&original.part, original.library_revision, crate::parts::get)?;
        let body = footprint
            .geometry
            .body
            .as_ref()
            .ok_or("footprint has no measured body")?;
        let movement = serde_json::from_value(
            json!({"id":reference,"at":[x,y],"rotation":rotation,"side":original.side}),
        )?;
        let (candidate, _, detached) = crate::placement::candidate(board, &movement)?;
        let placed = &candidate.components[reference];
        let pads = placed
            .pads
            .iter()
            .map(|(id, pad)| {
                json!({"id":id,"at_um":crate::placement::pad_center(pad),
            "diameter_um":pad.diameter})
            })
            .collect::<Vec<_>>();
        let bounds = body.profile;
        let size = [0, 1].map(|axis| bounds.max[axis] - bounds.min[axis]);
        Ok(serde_json::to_vec(
            &json!({"revision":revision,"component":reference,
            "before_um":original.at,"after_um":placed.at,"rotation_mdeg":placed.pose_rotation_mdeg(),
            "body_um":size,"ghost_copper":pads,"detached":detached}),
        )?)
    })
}

pub(super) fn selected_datum_fit(engine: &Engine, raw: &str) -> Result<Vec<u8>> {
    let query = Query::parse(raw, &["revision", "datum", "endpoint"])?;
    let revision = query.get("revision").parse()?;
    crate::project::with_project(engine.project_path(), false, |project| {
        let fit = crate::mechanical::selected_datum_fit(
            project.board(revision)?,
            revision,
            query.get("datum"),
            query.get("endpoint"),
        )?;
        Ok(serde_json::to_vec(&fit)?)
    })
}

pub(super) fn placement_compare_frame(engine: &Engine, raw: &str) -> Result<Vec<u8>> {
    let query = Query::parse(raw, &["revision", "against", "layer", "width", "height"])?;
    let revision = query.get("revision").parse()?;
    let against = query.get("against").parse()?;
    let width = query.get("width").parse::<u32>()?;
    let height = query.get("height").parse::<u32>()?;
    if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
        return Err("viewer dimensions must be in 1 to 4096 pixels".into());
    }
    crate::project::with_project(engine.project_path(), false, |project| {
        let before = project.board(against)?;
        let after = project.board(revision)?;
        let old = before
            .outline
            .ok_or("comparison requires a baseline board outline")?;
        let new = after
            .outline
            .ok_or("comparison requires a target board outline")?;
        let shared = crate::model::Rect {
            min: [0, 1].map(|axis| old.min[axis].min(new.min[axis])),
            max: [0, 1].map(|axis| old.max[axis].max(new.max[axis])),
        };
        let (side, inner) = view_layer(after, query.get("layer"))?;
        let [width_um, height_um] = [0, 1].map(|axis| shared.max[axis] - shared.min[axis]);
        let render = |board| -> Result<String> {
            let svg = crate::visual::svg::render_in_frame(
                board,
                side,
                inner,
                false,
                Default::default(),
                None,
                Some(shared),
            )?;
            let (_, contents) = svg.split_once(">\n").ok_or("review SVG has no root")?;
            let contents = contents
                .strip_suffix("</svg>\n")
                .ok_or("review SVG has no closing root")?;
            Ok(format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width_um} {height_um}"><g transform="scale(1000)">{contents}</g></svg>"#
            ))
        };
        let before_svg = render(before)?;
        let after_svg = render(after)?;
        let moves = before
            .components
            .iter()
            .filter_map(|(id, old)| {
                let new = after.components.get(id)?;
                (old.at != new.at).then_some((id, json!({"before_um":old.at,"after_um":new.at})))
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        let size = [0, 1].map(|axis| shared.max[axis] - shared.min[axis]);
        let mut overlay = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {} {}">"#,
            size[0], size[1]
        );
        for (id, change) in &moves {
            let (a, b) = (&change["before_um"], &change["after_um"]);
            let x = |value: &serde_json::Value| {
                value[0].as_i64().unwrap_or_default() - i64::from(shared.min[0])
            };
            let y = |value: &serde_json::Value| {
                value[1].as_i64().unwrap_or_default() - i64::from(shared.min[1])
            };
            use std::fmt::Write as _;
            write!(
                overlay,
                r#"<path data-component-ref="{id}" d="M{} {} L{} {}" stroke="orange" stroke-width="100"/>"#,
                x(a),
                y(a),
                x(b),
                y(b)
            )?;
        }
        overlay.push_str("</svg>");
        Ok(serde_json::to_vec(
            &json!({"revision":revision,"against":against,"viewport_px":[width,height],
            "before_svg":before_svg,"after_svg":after_svg,"overlay_svg":overlay,"moves":moves,
            "outline_before_um":{"min":old.min,"max":old.max},"outline_after_um":{"min":new.min,"max":new.max}}),
        )?)
    })
}
