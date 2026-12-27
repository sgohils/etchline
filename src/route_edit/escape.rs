use super::routing_edit_check;
use crate::geometry::{CopperLayer, items, segment_distance};
use crate::model::{Board, Edit, Result, edit, point, size};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectorEscape {
    net: String,
    corridor: String,
    start_pad: String,
    neighbor_pad: String,
    trace_ids: [String; 2],
    points: [[f64; 2]; 3],
    width_mm: f64,
}

impl ConnectorEscape {
    fn candidate(&self, board: &Board) -> Result<(Board, serde_json::Value)> {
        board.require_net(&self.net)?;
        let source = board.pad(&self.start_pad)?;
        board.pad(&self.neighbor_pad)?;
        if !board.nets[&self.net].contains(&self.start_pad) || self.start_pad == self.neighbor_pad {
            return Err(
                "connector escape requires an owning net pad and a distinct neighbor".into(),
            );
        }
        let region = board
            .rule_regions
            .get(&self.corridor)
            .ok_or("unknown connector escape corridor")?;
        let layer = match source.side {
            crate::model::Side::Top => CopperLayer::Top,
            crate::model::Side::Bottom => CopperLayer::Bottom,
        };
        let layer_name = match source.side {
            crate::model::Side::Top => "top",
            crate::model::Side::Bottom => "bottom",
        };
        if region.net.as_deref().is_some_and(|net| net != self.net)
            || region
                .net_class
                .as_deref()
                .is_some_and(|class| class != board.class_name(&self.net))
            || !region.layers.is_empty() && !region.layers.contains(layer_name)
        {
            return Err(
                "the connector corridor does not include the requested layer and net".into(),
            );
        }
        let width = size(self.width_mm)?;
        let required = board
            .net_rules(&self.net)
            .trace_width
            .max(region.minimum_trace_width_um.unwrap_or(0));
        if width < required {
            return Err(
                format!("connector escape requires trace width of at least {required} um").into(),
            );
        }
        let [start, corner, end] = [
            point(self.points[0])?,
            point(self.points[1])?,
            point(self.points[2])?,
        ];
        if start != crate::placement::pad_center(source)
            || start == corner
            || corner == end
            || start == end
        {
            return Err(
                "connector escape requires two nonzero segments beginning at the owning pad center"
                    .into(),
            );
        }
        for [a, b] in [[start, corner], [corner, end]] {
            if !crate::profile::contains(&region.polygon, a)
                || !crate::profile::contains(&region.polygon, b)
                || crate::profile::edges(&region.polygon)
                    .any(|(c, d)| segment_distance(a, b, c, d) + 1e-7 < f64::from(width) / 2.0)
            {
                return Err("connector escape copper does not fit the declared corridor".into());
            }
        }
        if self.trace_ids[0] == self.trace_ids[1]
            || self
                .trace_ids
                .iter()
                .any(|id| board.tracks.contains_key(id))
        {
            return Err("connector escape requires two unique unused track IDs".into());
        }
        let mut candidate = board.clone();
        for (segment, id) in self.trace_ids.iter().enumerate() {
            edit(
                &mut candidate,
                Edit::Track {
                    id: id.clone(),
                    net: self.net.clone(),
                    side: source.side,
                    from: self.points[segment],
                    to: self.points[segment + 1],
                    width: self.width_mm,
                },
                crate::parts::get,
            )?;
        }
        let copper = items(&candidate);
        let other = copper
            .iter()
            .find(|item| item.id == self.neighbor_pad)
            .ok_or("unknown neighbor copper")?;
        let land = other
            .copper_on_layer(layer)
            .ok_or("neighbor has no copper on the escape layer")?;
        let clearance = board.copper_clearance(Some(&self.net), other.net);
        let mut measured = f64::INFINITY;
        for id in &self.trace_ids {
            let key = format!("track/{id}");
            let track = copper
                .iter()
                .find(|item| item.id == key)
                .expect("new escape track");
            let gap = track.copper.gap(land);
            measured = measured.min(gap);
            if gap + 1e-7 < clearance {
                return Err(format!(
                    "connector escape violates clearance to {}",
                    self.neighbor_pad
                )
                .into());
            }
        }
        routing_edit_check(board, &candidate)?;
        let bounds = crate::pour::polygon::bounds(&region.polygon);
        let width_um = (bounds.max[0] - bounds.min[0]).min(bounds.max[1] - bounds.min[1]);
        Ok((
            candidate,
            serde_json::json!({
                "net":self.net,"corridor":self.corridor,"layer":layer_name,
                "corridor_bounds_um":bounds,"corridor_bounding_width_um":width_um,
                "trace_ids":self.trace_ids,"trace_width_um":width,"points_um":[start,corner,end],
                "start_pad":self.start_pad,"neighbor_pad":self.neighbor_pad,"actual_gap_um":measured,
                "minimum_clearance_um":clearance
            }),
        ))
    }

    pub(crate) fn preview(&self, board: &Board) -> Result<serde_json::Value> {
        self.candidate(board).map(|(_, review)| review)
    }

    pub(crate) fn put(&self, board: &mut Board) -> Result<()> {
        *board = self.candidate(board)?.0;
        Ok(())
    }
}
