use crate::model::{Board, Result, Side, Via, id, size};
use crate::pour::FillSnapshot;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViaStitchEdit {
    id_prefix: String,
    net: String,
    pitch_mm: f64,
    #[serde(default)]
    clearance_mm: f64,
    #[serde(default)]
    edge_setback_mm: f64,
    #[serde(default = "default_true")]
    avoid_keepouts: bool,
}

fn default_true() -> bool {
    true
}

fn nonnegative(mm: f64) -> Result<i32> {
    let scaled = mm * 1000.0;
    if !scaled.is_finite()
        || !(0.0..=400_000.0).contains(&scaled)
        || (scaled - scaled.round()).abs() > 1e-7
    {
        return Err("use a nonnegative dimension in mm with micrometer precision".into());
    }
    Ok(scaled.round() as i32)
}

impl ViaStitchEdit {
    pub(crate) fn apply(self, board: &mut Board) -> Result<()> {
        id(&self.id_prefix)?;
        board.require_net(&self.net)?;
        let pitch = size(self.pitch_mm)?;
        let clearance = nonnegative(self.clearance_mm)?;
        let edge_setback = nonnegative(self.edge_setback_mm)?.max(crate::model::EDGE as i32);
        let bounds = board
            .outline
            .ok_or("via stitching requires a board outline")?;
        let [diameter, drill] = board.routing_via(&self.net);
        if pitch < diameter + clearance {
            return Err(
                "via stitching pitch must be at least the via diameter plus clearance".into(),
            );
        }
        if let Some(spans) = board.via_spans.get(&self.net)
            && !spans.is_empty()
            && !spans
                .iter()
                .any(|span| span.from == "top" && span.to == "bottom")
        {
            return Err("via stitching requires a permitted through-via span".into());
        }

        let items = crate::geometry::items(board);
        let net_identity = board.resolved_net_names().get(&self.net).cloned();
        let fills = FillSnapshot::evaluate(board, &items);
        if ![Side::Top, Side::Bottom].into_iter().all(|layer| {
            board.pours.values().chain(board.pour.iter()).any(|pour| {
                board.same_electrical_net(&pour.net, &self.net) && pour.layer.face() == Some(layer)
            })
        }) {
            return Err(
                "via stitching requires a pour for the selected net on both outer layers".into(),
            );
        }

        let mut additions = Vec::<(String, Via)>::new();
        let mut x = i64::from(bounds.min[0]) + i64::from(pitch);
        let mut tested = 0usize;
        while x < i64::from(bounds.max[0]) {
            let mut y = i64::from(bounds.min[1]) + i64::from(pitch);
            while y < i64::from(bounds.max[1]) {
                tested += 1;
                if tested > 100_000 {
                    return Err("via stitching grid exceeds 100000 candidate positions".into());
                }
                let at = [x as i32, y as i32];
                let copper = crate::geometry::Copper {
                    land: None,
                    a: at,
                    b: at,
                    radius: f64::from(diameter) / 2.0,
                    layers: crate::geometry::LayerSet::All,
                };
                let in_profile =
                    crate::geometry::edge_clearance(&copper, bounds, board.profile.as_ref())
                        >= f64::from(edge_setback);
                let in_fills = [Side::Top, Side::Bottom].into_iter().all(|layer| {
                    net_identity
                        .as_deref()
                        .is_some_and(|identity| fills.contains_net(identity, layer, at))
                });
                let in_keepout = self.avoid_keepouts
                    && board.keepouts.values().any(|keepout| {
                        crate::geometry::intersects_keepout_on_layers(
                            &copper,
                            keepout,
                            crate::geometry::KeepoutClass::Via,
                            &board.inner_copper_layers,
                        )
                    });
                let minimum =
                    f64::from(clearance).max(board.copper_clearance(Some(&self.net), None));
                let clear_of_board = items.iter().all(|item| {
                    let required = if item.net_identity == net_identity {
                        if item.id.starts_with("via/") {
                            f64::from(clearance)
                        } else {
                            return true;
                        }
                    } else {
                        minimum
                    };
                    !copper.near(&item.copper, required)
                        || copper.gap(&item.copper) >= required - 1e-7
                }) && board.holes.values().all(|hole| {
                    let bore = crate::geometry::hole_extent(hole);
                    !copper.near(&bore, minimum) || copper.gap(&bore) >= minimum - 1e-7
                }) && additions.iter().all(|(_, via)| {
                    let center = crate::geometry::Copper {
                        a: via.at,
                        b: via.at,
                        radius: f64::from(via.diameter) / 2.0,
                        ..copper.clone()
                    };
                    !copper.near(&center, f64::from(clearance))
                        || copper.gap(&center) >= f64::from(clearance) - 1e-7
                });
                if in_profile && in_fills && !in_keepout && clear_of_board {
                    let mut sequence = additions.len() + 1;
                    let name = loop {
                        let name = format!("{}-{sequence:04}", self.id_prefix);
                        if !board.vias.contains_key(&name)
                            && !additions.iter().any(|(id, _)| id == &name)
                        {
                            break name;
                        }
                        sequence += 1;
                    };
                    additions.push((
                        name,
                        Via {
                            at,
                            diameter,
                            drill,
                            net: self.net.clone(),
                            span: None,
                            tenting: Default::default(),
                        },
                    ));
                }
                y += i64::from(pitch);
            }
            x += i64::from(pitch);
        }
        if additions.is_empty() {
            return Err("via stitching found no eligible positions in the selected pours".into());
        }
        for (id, via) in additions {
            board.vias.insert(id, via);
        }
        Ok(())
    }
}
