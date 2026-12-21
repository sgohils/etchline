use crate::engine::Engine;
use crate::geometry::{CopperLayer, items};
use crate::model::{Board, LIMIT, Point, Result};
use crate::pour::FillSnapshot;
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
            if !expected.contains(&key) || values.insert(key, value).is_some() {
                return Err("unexpected or duplicate query parameter".into());
            }
        }
        if values.len() != expected.len() {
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

#[derive(Serialize)]
struct Hit<'a> {
    id: String,
    kind: &'static str,
    net: Option<&'a str>,
}

pub(super) fn hits(engine: &Engine, raw: &str) -> Result<Vec<u8>> {
    let query = Query::parse(raw, &["revision", "layer", "x", "y"])?;
    let revision = query.get("revision").parse()?;
    let point = query.point("x", "y")?;
    crate::project::with_project(engine.project_path(), false, |project| {
        let board = project.board(revision)?;
        let layer = layer(board, query.get("layer"))?;
        let items = items(board);
        let mut hits = BTreeMap::new();
        for item in &items {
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
        for (name, net, fill) in fills.named_layer_fills(layer) {
            for region in &fill.regions {
                if region.contains(point) {
                    let id = format!("pour/{}/{}", name.unwrap_or("default"), region.id);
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
