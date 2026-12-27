use super::{Fill, polygon};
use crate::model::Result;
use serde_json::{Value, json};
use std::collections::BTreeSet;

const MAX_BOUNDARY_VERTICES: usize = 4096;

pub(super) fn measure(fill: &Fill, pour: &str) -> Result<Value> {
    let mut best = None;
    for region in &fill.regions {
        let contours = &region.contours_um;
        let vertex_count = contours.iter().map(Vec::len).sum::<usize>();
        if vertex_count > MAX_BOUNDARY_VERTICES {
            return Err(format!(
                "pour region {} exceeds {MAX_BOUNDARY_VERTICES} vertices for neck width inspection",
                region.id
            )
            .into());
        }
        for axis in 0..2 {
            let across = 1 - axis;
            let stations = contours
                .iter()
                .flatten()
                .map(|point| point[axis])
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>();
            for window in stations.windows(2) {
                let station2 = i64::from(window[0]) + i64::from(window[1]);
                let station = station2 as f64 / 2.0;
                let mut crossings = contours
                    .iter()
                    .flat_map(|contour| polygon::edges(contour))
                    .filter_map(|(a, b)| {
                        let min = f64::from(a[axis].min(b[axis]));
                        let max = f64::from(a[axis].max(b[axis]));
                        if station <= min || station >= max {
                            return None;
                        }
                        let fraction =
                            (station - f64::from(a[axis])) / f64::from(b[axis] - a[axis]);
                        let value =
                            f64::from(a[across]) + fraction * f64::from(b[across] - a[across]);
                        Some((value, a[across] == b[across]))
                    })
                    .collect::<Vec<_>>();
                crossings.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                for run in crossings.as_chunks::<2>().0 {
                    let [(start, parallel_start), (end, parallel_end)] = [run[0], run[1]];
                    if !(parallel_start && parallel_end) || end <= start {
                        continue;
                    }
                    let width = (end - start) as i32;
                    let key = (
                        width,
                        axis,
                        station2,
                        start as i32,
                        end as i32,
                        region.id.as_str(),
                    );
                    if best.is_none_or(|current| key < current) {
                        best = Some(key);
                    }
                }
            }
        }
    }
    let result = best.map(|(width, axis, station2, start, end, region)| {
        let station = station2 as f64 / 2.0;
        let point = |cross: i32| {
            let mut value = [station; 2];
            value[1 - axis] = f64::from(cross);
            value
        };
        json!({"pour":pour,"region":region,"minimum_width_um":width,
            "method":"parallel_boundary_cross_cut","axis":if axis==0 {"y"} else {"x"},
            "witness_um":[point(start),point(end)]})
    });
    Ok(result
        .unwrap_or_else(|| json!({"pour":pour,"measurement":"no_parallel_boundary_cross_cut"})))
}
