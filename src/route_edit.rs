use crate::model::{Board, Point, Result, Side, Track, TrackLayer, point};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(crate) mod escape;
pub(crate) mod shove;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackPoint {
    track: String,
    at: [f64; 2],
}

fn track_on_point(track: &Track, at: Point) -> bool {
    if let Some(arc) = &track.arc {
        at == track.a
            || at == track.b
            || crate::profile::circular_arc(track.a, arc.mid, track.b)
                .is_ok_and(|arc| arc.contains_interior_point(at))
    } else {
        crate::geometry::point_distance(at, track.a, track.b) < 1e-7
    }
}

fn layer_name(layer: &TrackLayer) -> &str {
    match layer {
        TrackLayer::Outer { side: Side::Top } => "top",
        TrackLayer::Outer { side: Side::Bottom } => "bottom",
        TrackLayer::Inner { layer } => layer,
    }
}

fn local_via(board: &Board, first: &Track, second: &Track, at: Point) -> Option<String> {
    let index = |name| board.copper_layer_names().position(|layer| layer == name);
    let first_index = index(layer_name(&first.layer))?;
    let second_index = index(layer_name(&second.layer))?;
    board.vias.iter().find_map(|(id, via)| {
        let covers = via.span.as_ref().is_none_or(|span| {
            span.indices(&board.inner_copper_layers)
                .is_ok_and(|(first, last)| {
                    let range = first..=last;
                    range.contains(&first_index) && range.contains(&second_index)
                })
        });
        (via.at == at && covers && board.same_electrical_net(&first.net, &via.net))
            .then(|| id.clone())
    })
}

pub(crate) fn neighbors(board: &Board, revision: u64, query: TrackPoint) -> Result<Value> {
    let at = point(query.at)?;
    let selected = board
        .tracks
        .get(&query.track)
        .ok_or_else(|| format!("unknown track {}", query.track))?;
    if !track_on_point(selected, at) {
        return Err("selection does not lie on the track centerline".into());
    }
    let neighbors: Vec<_> = board
        .tracks
        .iter()
        .filter(|(id, track)| **id != query.track && track_on_point(track, at))
        .map(|(id, track)| {
            let layer_match = selected.layer == track.layer;
            let same_net = board.same_electrical_net(&selected.net, &track.net);
            let via = if same_net && !layer_match {
                local_via(board, selected, track, at)
            } else {
                None
            };
            let relationship = if same_net && (layer_match || via.is_some()) {
                "junction"
            } else if layer_match {
                "foreign_copper"
            } else {
                "crossing"
            };
            let mut entry = json!({"track":id,"net":track.net,"layer":layer_name(&track.layer),
                "relationship":relationship,"endpoint":at==track.a||at==track.b});
            if let Some(via) = via {
                entry["via"] = json!(via);
            }
            entry
        })
        .collect();
    Ok(
        json!({"revision":revision,"track":query.track,"at_um":at,"layer":layer_name(&selected.layer),
        "neighbors":neighbors}),
    )
}

struct Projection {
    at_um: [f64; 2],
    split_at_um: Point,
    fraction: f64,
    distance_um: f64,
}

fn selection_mm_to_um(at: [f64; 2]) -> Result<[f64; 2]> {
    let native = at.map(|value| value * 1000.0);
    if native
        .into_iter()
        .any(|value| !value.is_finite() || value.abs() > f64::from(crate::model::LIMIT))
    {
        return Err("selection is outside the native coordinate range".into());
    }
    Ok(native)
}

fn project_segment(track: &Track, at: [f64; 2]) -> Result<Projection> {
    let delta = [track.b[0] - track.a[0], track.b[1] - track.a[1]];
    let vector = delta.map(f64::from);
    let relative = std::array::from_fn::<_, 2, _>(|i| at[i] - f64::from(track.a[i]));
    let length2 = vector[0] * vector[0] + vector[1] * vector[1];
    if length2 == 0.0 {
        return Err("cannot project onto a zero-length track".into());
    }
    let fraction = ((vector[0] * relative[0] + vector[1] * relative[1]) / length2).clamp(0.0, 1.0);
    let at_um = std::array::from_fn(|i| f64::from(track.a[i]) + vector[i] * fraction);

    // The GCD is the number of equal intervals with both coordinates on the native grid.
    let [mut steps, mut remainder] = delta.map(i32::abs);
    while remainder != 0 {
        (steps, remainder) = (remainder, steps % remainder);
    }
    let step = (fraction * f64::from(steps)).round() as i32;
    let split_at_um = std::array::from_fn(|i| track.a[i] + delta[i] / steps * step);
    let distance_um = (at_um[0] - at[0]).hypot(at_um[1] - at[1]);
    Ok(Projection {
        at_um,
        split_at_um,
        fraction,
        distance_um,
    })
}

fn project_track(track: &Track, at: [f64; 2]) -> Result<Projection> {
    Ok(if let Some(arc) = &track.arc {
        let (projected, fraction) =
            crate::profile::circular_arc(track.a, arc.mid, track.b)?.project(at)?;
        Projection {
            at_um: projected,
            split_at_um: projected.map(|v| v.round() as i32),
            fraction,
            distance_um: (projected[0] - at[0]).hypot(projected[1] - at[1]),
        }
    } else {
        project_segment(track, at)?
    })
}

pub(crate) fn pick(board: &Board, revision: u64, query: TrackPoint) -> Result<Value> {
    let at = selection_mm_to_um(query.at)?;
    let track = board
        .tracks
        .get(&query.track)
        .ok_or_else(|| format!("unknown track {}", query.track))?;
    let projected = project_track(track, at)?;
    Ok(
        json!({"revision":revision,"track":query.track,"layer":layer_name(&track.layer),
            "projected_um":projected.at_um,"split_at_um":projected.split_at_um,
            "fraction":projected.fraction,"distance_um":projected.distance_um
        }),
    )
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplitTrack {
    track: String,
    new_id: String,
    at: [f64; 2],
    first_width_mm: Option<f64>,
    second_width_mm: Option<f64>,
}

impl SplitTrack {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        crate::model::id(&self.new_id)?;
        let original = board
            .tracks
            .get(&self.track)
            .ok_or_else(|| format!("unknown track {}", self.track))?;
        if board.tracks.contains_key(&self.new_id) {
            return Err(format!("duplicate track {}", self.new_id).into());
        }
        let object = format!("track/{}", self.track);
        if board.locked_copper.contains(&object) {
            return Err(format!("unlock {object} before splitting it").into());
        }
        if original.taper_end_width_um.is_some() {
            return Err("remove the taper before splitting this track".into());
        }
        let projected = project_track(original, selection_mm_to_um(self.at)?)?;
        if projected.distance_um > f64::from(original.width) / 2.0 {
            return Err("split selection is outside the track copper".into());
        }
        let split = projected.split_at_um;
        if split == original.a || split == original.b {
            return Err("split requires an interior track grid point".into());
        }
        let (first_arc, second_arc) = if let Some(arc) = &original.arc {
            let (a, b) = split_arc(original, arc.mid, split, projected.fraction)?;
            (Some(a), Some(b))
        } else {
            (None, None)
        };
        let first_width = self
            .first_width_mm
            .map(crate::model::size)
            .transpose()?
            .unwrap_or(original.width);
        let second_width = self
            .second_width_mm
            .map(crate::model::size)
            .transpose()?
            .unwrap_or(original.width);
        let first = Track {
            b: split,
            arc: first_arc,
            width: first_width,
            ..original.clone()
        };
        let second = Track {
            a: split,
            arc: second_arc,
            width: second_width,
            ..original.clone()
        };
        board.tracks.insert(self.track, first);
        board.tracks.insert(self.new_id, second);
        // An explicit copper edit is manual from this revision onward.
        board.automatic_copper.remove(&object);
        Ok(())
    }
}

fn split_arc(
    track: &Track,
    mid: Point,
    split: Point,
    t: f64,
) -> Result<(crate::model::TrackArc, crate::model::TrackArc)> {
    let parent = crate::profile::circular_arc(track.a, mid, track.b)?;
    let first_mid = parent.sample(t / 2.0).map(|value| value.round() as i32);
    let second_mid = parent
        .sample((1.0 + t) / 2.0)
        .map(|value| value.round() as i32);
    let first = crate::profile::circular_arc(track.a, first_mid, split)?;
    let second = crate::profile::circular_arc(split, second_mid, track.b)?;
    let sweep_error = (first.sweep + second.sweep - parent.sweep).abs() * parent.radius;
    let length = |arc: &crate::profile::CircularArc| arc.radius * arc.sweep.abs();
    let length_error = (length(&first) + length(&second) - length(&parent)).abs();
    let sign = parent.sweep.signum();
    let deviation = |arc: &crate::profile::CircularArc, start: f64, end: f64| {
        [0.25, 0.75].into_iter().any(|fraction| {
            let actual = arc.sample(fraction);
            let reference = parent.sample(start + (end - start) * fraction);
            (actual[0] - reference[0]).hypot(actual[1] - reference[1]) > 2.0
        })
    };
    if first.sweep.signum() != sign
        || second.sweep.signum() != sign
        || sweep_error > 8.0
        || length_error > 4.0
        || deviation(&first, 0.0, t)
        || deviation(&second, t, 1.0)
    {
        return Err("split arc exceeds the native grid sweep or length tolerance".into());
    }
    crate::profile::tessellate_arc(track.a, first_mid, split)?;
    crate::profile::tessellate_arc(split, second_mid, track.b)?;
    Ok((
        crate::model::TrackArc { mid: first_mid },
        crate::model::TrackArc { mid: second_mid },
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JoinTracks {
    tracks: [String; 2],
}

pub(crate) fn physical_layer(board: &Board, layer: &TrackLayer) -> crate::geometry::CopperLayer {
    use crate::geometry::CopperLayer;
    match layer {
        TrackLayer::Outer { side: Side::Top } => CopperLayer::Top,
        TrackLayer::Outer { side: Side::Bottom } => CopperLayer::Bottom,
        TrackLayer::Inner { layer } => CopperLayer::Inner(
            board
                .inner_copper_layers
                .iter()
                .position(|name| name == layer)
                .expect("validated track layer"),
        ),
    }
}

fn join_context<'a>(
    board: &'a Board,
    ids: &[String; 2],
) -> Result<(&'a Track, &'a Track, Point, Point, Point)> {
    let track = |id: &str| -> Result<&'a Track> {
        let object = format!("track/{id}");
        if board.locked_copper.contains(&object) {
            return Err(format!("unlock {object} before joining it").into());
        }
        board
            .tracks
            .get(id)
            .ok_or_else(|| format!("unknown track {id}").into())
    };
    if ids[0] == ids[1] {
        return Err("join_tracks requires two different tracks".into());
    }
    let first = track(&ids[0])?;
    let second = track(&ids[1])?;
    if first.taper_end_width_um.is_some() || second.taper_end_width_um.is_some() {
        return Err("remove tapers before editing this track joint".into());
    }
    if first.net != second.net || first.width != second.width || first.layer != second.layer {
        return Err("tracks must have matching net, width and layer".into());
    }
    let shared: Vec<_> = [first.a, first.b]
        .into_iter()
        .filter(|point| *point == second.a || *point == second.b)
        .collect();
    let [joint] = shared.as_slice() else {
        return Err("tracks must share exactly one endpoint".into());
    };
    let joint = *joint;
    let layer = physical_layer(board, &first.layer);
    let branch = board.tracks.iter().any(|(id, track)| {
        !ids.contains(id)
            && track.layer == first.layer
            && board.same_electrical_net(&track.net, &first.net)
            && track_on_point(track, joint)
    });
    let anchored = crate::geometry::items(board).iter().any(|item| {
        !item.id.starts_with("track/")
            && item
                .net
                .is_some_and(|net| board.same_electrical_net(net, &first.net))
            && item
                .copper_on_layer(layer)
                .is_some_and(|copper| copper.signed_distance(joint) <= 1e-7)
    });
    if branch || anchored {
        return Err("cannot join tracks through a branch, pad or via".into());
    }
    let other = |track: &Track| if track.a == joint { track.b } else { track.a };
    Ok((first, second, other(first), joint, other(second)))
}

impl JoinTracks {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let (source, other, a, joint, b) = join_context(board, &self.tracks)?;
        let arc = match (&source.arc, &other.arc) {
            (Some(first), Some(second)) => Some(join_arcs(a, first.mid, joint, second.mid, b)?),
            (None, None) => {
                let u = std::array::from_fn::<_, 2, _>(|i| i64::from(joint[i] - a[i]));
                let v = std::array::from_fn::<_, 2, _>(|i| i64::from(b[i] - joint[i]));
                if u[0] * v[1] != u[1] * v[0] || u[0] * v[0] + u[1] * v[1] <= 0 {
                    return Err("tracks must be collinear without backtracking".into());
                }
                None
            }
            _ => return Err("cannot join a straight track and an arc".into()),
        };
        let track = Track {
            a,
            b,
            arc,
            ..source.clone()
        };
        let [first, second] = self.tracks;
        board.automatic_copper.remove(&format!("track/{first}"));
        board.automatic_copper.remove(&format!("track/{second}"));
        board.tracks.remove(&second);
        board.tracks.insert(first, track);
        Ok(())
    }
}

fn join_arcs(
    a: Point,
    first_mid: Point,
    joint: Point,
    second_mid: Point,
    b: Point,
) -> Result<crate::model::TrackArc> {
    let first = crate::profile::circular_arc(a, first_mid, joint)?;
    let second = crate::profile::circular_arc(joint, second_mid, b)?;
    let [fx, fy] = first.center();
    let [sx, sy] = second.center();
    if (fx - sx).hypot(fy - sy) > 10.0 || (first.radius - second.radius).abs() > 10.0 {
        return Err("arc centers or radii do not match on the native grid".into());
    }
    if first.sweep.signum() != second.sweep.signum() {
        return Err("arc travel directions do not match".into());
    }
    let sweep = first.sweep.abs() + second.sweep.abs();
    if sweep >= std::f64::consts::TAU || a == b {
        return Err("joined arc must span less than one full circle".into());
    }
    let halfway = sweep / 2.0;
    let mid = if halfway <= first.sweep.abs() {
        first.sample(halfway / first.sweep.abs())
    } else {
        second.sample((halfway - first.sweep.abs()) / second.sweep.abs())
    }
    .map(|value| value.round() as i32);
    let joined = crate::profile::circular_arc(a, mid, b)?;
    let close_to = |arc: &crate::profile::CircularArc, start: f64| {
        [0.25, 0.5, 0.75].into_iter().all(|fraction| {
            let source = arc.sample(fraction);
            let dest = joined.sample((start + arc.sweep.abs() * fraction) / sweep);
            (source[0] - dest[0]).hypot(source[1] - dest[1]) <= 2.0
        })
    };
    if joined.sweep.signum() != first.sweep.signum()
        || !close_to(&first, 0.0)
        || !close_to(&second, first.sweep.abs())
    {
        return Err("joined arc would change the routed geometry".into());
    }
    crate::profile::tessellate_arc(a, mid, b)?;
    Ok(crate::model::TrackArc { mid })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlideTrack {
    track: String,
    offset_mm: f64,
}

fn editable_track<'a>(board: &'a Board, id: &str) -> Result<&'a Track> {
    let object = format!("track/{id}");
    if board.locked_copper.contains(&object) {
        return Err(format!("unlock {object} before editing it").into());
    }
    let track = board
        .tracks
        .get(id)
        .ok_or_else(|| format!("unknown track {id}"))?;
    if track.taper_end_width_um.is_some() {
        return Err(format!("remove the taper from {object} before moving it").into());
    }
    Ok(track)
}

pub(crate) fn centerline_lengths(board: &Board) -> BTreeMap<&str, f64> {
    let mut lengths = BTreeMap::new();
    for track in board.tracks.values() {
        *lengths.entry(track.net.as_str()).or_default() += track.centerline_length_um();
    }
    lengths
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct LengthDelta {
    before: i64,
    after: i64,
    delta: i64,
}

impl LengthDelta {
    pub(crate) fn new(before: Option<&f64>, after: Option<&f64>) -> Self {
        let before = before.map_or(0, |length| length.round() as i64);
        let after = after.map_or(0, |length| length.round() as i64);
        Self {
            before,
            after,
            delta: after - before,
        }
    }
}

#[derive(Debug)]
pub(crate) struct RoutingEditBlocked {
    pub(crate) issues: Vec<crate::geometry::Issue>,
    pub(crate) length_um_by_net: BTreeMap<String, LengthDelta>,
}

impl std::fmt::Display for RoutingEditBlocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let issue = &self.issues[0];
        write!(
            f,
            "routing edit introduces {} on {}",
            issue.code,
            issue.items.join(", ")
        )
    }
}

impl std::error::Error for RoutingEditBlocked {}

pub(crate) fn placement_obstacles(
    before: &Board,
    after: &[crate::geometry::Issue],
    component: &str,
) -> Vec<Value> {
    let component_prefix = format!("{component}.");
    let candidates: Vec<_> = after
        .iter()
        .filter(|issue| {
            matches!(issue.code, "short" | "clearance")
                && issue
                    .items
                    .iter()
                    .any(|item| item.starts_with(&component_prefix))
                && issue.items.iter().any(|item| item.starts_with("track/"))
        })
        .collect();
    if candidates.is_empty() {
        return Vec::new();
    }
    let prior: std::collections::BTreeSet<_> = crate::geometry::check(before)
        .into_iter()
        .map(|issue| (issue.code, issue.items))
        .collect();
    candidates
        .into_iter()
        .filter(|issue| !prior.contains(&(issue.code, issue.items.clone())))
        .flat_map(|issue| {
            issue
                .items
                .iter()
                .filter(|item| item.starts_with("track/"))
                .map(move |track| json!({"track":track,"component":component,"issue":issue}))
        })
        .collect()
}

pub(crate) fn routing_edit_check(before: &Board, after: &Board) -> Result<()> {
    let existing: std::collections::BTreeSet<_> = crate::geometry::check(before)
        .into_iter()
        .map(|issue| (issue.code, issue.items))
        .collect();
    let issues: Vec<_> = crate::geometry::check(after)
        .into_iter()
        .filter(|issue| !existing.contains(&(issue.code, issue.items.clone())))
        .collect();
    if issues.is_empty() {
        return Ok(());
    }
    let before_lengths = centerline_lengths(before);
    let after_lengths = centerline_lengths(after);
    let nets: std::collections::BTreeSet<_> = before_lengths
        .keys()
        .chain(after_lengths.keys())
        .copied()
        .collect();
    let length_um_by_net = nets
        .into_iter()
        .filter_map(|net| {
            let length = LengthDelta::new(before_lengths.get(net), after_lengths.get(net));
            (length.delta != 0).then(|| (net.to_owned(), length))
        })
        .collect();
    Err(RoutingEditBlocked {
        issues,
        length_um_by_net,
    }
    .into())
}

fn moved_endpoint(track: &Track, from: Point, to: Point) -> Result<Track> {
    let a = if track.a == from { to } else { track.a };
    let b = if track.b == from { to } else { track.b };
    if a == b {
        return Err("track edit would collapse a segment".into());
    }
    Ok(Track {
        a,
        b,
        ..track.clone()
    })
}

fn pad_or_via_at(board: &Board, track: &Track, at: Point) -> bool {
    let layer = physical_layer(board, &track.layer);
    crate::geometry::items(board).iter().any(|item| {
        !item.id.starts_with("track/")
            && item
                .net
                .is_some_and(|net| board.same_electrical_net(net, &track.net))
            && item
                .copper_on_layer(layer)
                .is_some_and(|copper| copper.signed_distance(at) <= 1e-7)
    })
}

fn store_manual(board: &mut Board, id: String, track: Track) {
    board.automatic_copper.remove(&format!("track/{id}"));
    board.tracks.insert(id, track);
}

impl SlideTrack {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let source = editable_track(board, &self.track)?;
        let delta = crate::model::um(self.offset_mm)?;
        let axis = match (
            source.a[0] == source.b[0],
            source.a[1] == source.b[1],
            source.arc.is_none(),
        ) {
            (true, false, true) => 0,
            (false, true, true) => 1,
            _ => return Err("slide_track requires a straight orthogonal track".into()),
        };
        let shift = |mut at: Point| -> Result<Point> {
            at[axis] += delta;
            if !(-crate::model::LIMIT..=crate::model::LIMIT).contains(&at[axis]) {
                return Err("shifted track endpoint is outside native coordinates".into());
            }
            Ok(at)
        };
        let mut updates = Vec::new();
        for joint in [source.a, source.b] {
            if pad_or_via_at(board, source, joint) {
                return Err("cannot slide a track anchored at a pad or via".into());
            }
            let mut neighbors = board.tracks.iter().filter(|(id, track)| {
                **id != self.track
                    && track.layer == source.layer
                    && board.same_electrical_net(&track.net, &source.net)
                    && track_on_point(track, joint)
            });
            let Some((id, _)) = neighbors.next() else {
                return Err("slide_track requires a neighboring track at each endpoint".into());
            };
            if neighbors.next().is_some() {
                return Err("cannot slide a track through a branch".into());
            }
            let track = editable_track(board, id)?;
            if track.arc.is_some()
                || (track.a != joint && track.b != joint)
                || track.a[1 - axis] != track.b[1 - axis]
            {
                return Err(
                    "slide_track requires perpendicular straight endpoint neighbors".into(),
                );
            }
            updates.push((id.clone(), moved_endpoint(track, joint, shift(joint)?)?));
        }
        if updates[0].0 == updates[1].0 {
            return Err("slide_track requires two different neighbors".into());
        }
        updates.push((
            self.track,
            Track {
                a: shift(source.a)?,
                b: shift(source.b)?,
                ..source.clone()
            },
        ));
        if delta == 0 {
            return Ok(());
        }
        let mut candidate = board.clone();
        for (id, track) in updates {
            store_manual(&mut candidate, id, track);
        }
        routing_edit_check(board, &candidate)?;
        *board = candidate;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DragTrackCorner {
    tracks: [String; 2],
    at: [f64; 2],
}

fn octilinear(a: Point, b: Point) -> bool {
    let dx = (a[0] - b[0]).abs();
    let dy = (a[1] - b[1]).abs();
    a != b && (dx == 0 || dy == 0 || dx == dy)
}

impl DragTrackCorner {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let (first, second, a, joint, b) = join_context(board, &self.tracks)?;
        if first.arc.is_some() || second.arc.is_some() {
            return Err("drag_track_corner requires straight neighboring tracks".into());
        }
        let target = point(self.at)?;
        if target == joint {
            return Ok(());
        }
        if !octilinear(a, target) || !octilinear(target, b) {
            return Err("both corner legs must follow a 45 degree or orthogonal direction".into());
        }
        let updates = [
            moved_endpoint(first, joint, target)?,
            moved_endpoint(second, joint, target)?,
        ];
        let mut candidate = board.clone();
        for (id, track) in self.tracks.into_iter().zip(updates) {
            store_manual(&mut candidate, id, track);
        }
        routing_edit_check(board, &candidate)?;
        *board = candidate;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetourTrack {
    track: String,
    new_ids: [String; 2],
    bends: [[f64; 2]; 2],
}

fn require_new_track(board: &Board, id: &str) -> Result<()> {
    crate::model::id(id)?;
    if board.tracks.contains_key(id) {
        return Err(format!("duplicate track {id}").into());
    }
    Ok(())
}

impl DetourTrack {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let track = editable_track(board, &self.track)?;
        if track.arc.is_some() {
            return Err("detour_track requires a straight source track".into());
        }
        if self.new_ids[0] == self.new_ids[1] {
            return Err("detour track ids must be different".into());
        }
        for id in &self.new_ids {
            require_new_track(board, id)?;
        }
        let [first, second] = self.bends;
        let bends = [point(first)?, point(second)?];
        let direction = std::array::from_fn::<_, 2, _>(|i| i64::from(track.b[i] - track.a[i]));
        let progresses = |a: Point, b: Point| {
            (0..2)
                .map(|i| i64::from(b[i] - a[i]) * direction[i])
                .sum::<i64>()
                > 0
        };
        let points = [track.a, bends[0], bends[1], track.b];
        let legs = points.windows(2).map(|pair| [pair[0], pair[1]]);
        if !legs
            .clone()
            .all(|[a, b]| octilinear(a, b) && progresses(a, b))
        {
            return Err("detour legs must follow 45 degree or orthogonal directions and advance along the original track".into());
        }
        let direction = |a: Point, b: Point| [b[0] - a[0], b[1] - a[1]].map(i32::signum);
        if points
            .windows(3)
            .any(|leg| direction(leg[0], leg[1]) == direction(leg[1], leg[2]))
        {
            return Err("detour requires two distinct bends".into());
        }
        let [second, third] = self.new_ids;
        let mut candidate = board.clone();
        for (id, [a, b]) in [self.track, second, third].into_iter().zip(legs) {
            store_manual(
                &mut candidate,
                id,
                Track {
                    a,
                    b,
                    ..track.clone()
                },
            );
        }
        routing_edit_check(board, &candidate)?;
        *board = candidate;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilletTrackCorner {
    tracks: [String; 2],
    new_id: String,
    radius_mm: f64,
}

impl FilletTrackCorner {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        require_new_track(board, &self.new_id)?;
        let radius = f64::from(crate::model::size(self.radius_mm)?);
        let (first, second, a, joint, b) = join_context(board, &self.tracks)?;
        if first.arc.is_some() || second.arc.is_some() {
            return Err("fillet_track_corner requires two straight tracks".into());
        }
        let toward = |at: Point| {
            let v = std::array::from_fn::<_, 2, _>(|i| f64::from(at[i] - joint[i]));
            let length = v[0].hypot(v[1]);
            (length, v.map(|value| value / length))
        };
        let (left, u) = toward(a);
        let (right, v) = toward(b);
        let dot = (u[0] * v[0] + u[1] * v[1]).clamp(-1.0, 1.0);
        if dot.abs() >= 1.0 - 1e-12 {
            return Err("fillet requires a noncollinear corner".into());
        }
        let half = dot.acos() / 2.0;
        let trim = radius / half.tan();
        if trim >= left || trim >= right {
            return Err("fillet radius exceeds one of the corner legs".into());
        }
        let p = f64_point(joint, u, trim);
        let q = f64_point(joint, v, trim);
        let tangent_a = project_segment(first, p)?.split_at_um;
        let tangent_b = project_segment(second, q)?.split_at_um;
        let distance = |grid: Point, target: [f64; 2]| {
            (f64::from(grid[0]) - target[0]).hypot(f64::from(grid[1]) - target[1])
        };
        if [a, joint].contains(&tangent_a)
            || [joint, b].contains(&tangent_b)
            || distance(tangent_a, p) > 1.0
            || distance(tangent_b, q) > 1.0
        {
            return Err("fillet tangents do not fit the straight-leg grid".into());
        }
        let bisector = [u[0] + v[0], u[1] + v[1]];
        let length = bisector[0].hypot(bisector[1]);
        let midpoint = f64_point(
            joint,
            bisector.map(|value| value / length),
            radius / half.sin() - radius,
        )
        .map(|value| value.round() as i32);
        let arc = crate::profile::circular_arc(tangent_a, midpoint, tangent_b)?;
        if (arc.radius - radius).abs() > 2.0 {
            return Err(
                "fillet radius cannot be represented within the native arc tolerance".into(),
            );
        }
        crate::profile::tessellate_arc(tangent_a, midpoint, tangent_b)?;
        let a_track = moved_endpoint(first, joint, tangent_a)?;
        let b_track = moved_endpoint(second, joint, tangent_b)?;
        let arc_track = Track {
            a: tangent_a,
            b: tangent_b,
            arc: Some(crate::model::TrackArc { mid: midpoint }),
            ..first.clone()
        };
        let mut candidate = board.clone();
        let [first_id, second_id] = self.tracks;
        for (id, track) in [
            (first_id, a_track),
            (self.new_id, arc_track),
            (second_id, b_track),
        ] {
            store_manual(&mut candidate, id, track);
        }
        routing_edit_check(board, &candidate)?;
        *board = candidate;
        Ok(())
    }
}

fn f64_point(origin: Point, direction: [f64; 2], distance: f64) -> [f64; 2] {
    std::array::from_fn(|i| f64::from(origin[i]) + direction[i] * distance)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveVia {
    id: String,
    at: [f64; 2],
}

fn editable_via<'a>(board: &'a Board, id: &str) -> Result<&'a crate::model::Via> {
    let object = format!("via/{id}");
    if board.locked_copper.contains(&object) {
        return Err(format!("unlock {object} before editing it").into());
    }
    board
        .vias
        .get(id)
        .ok_or_else(|| format!("unknown via {id}").into())
}

pub(crate) fn via_contacts(board: &Board, id: &str) -> std::collections::BTreeSet<String> {
    let object = format!("via/{id}");
    let items = crate::geometry::items(board);
    let via = items
        .iter()
        .find(|item| item.id == object)
        .expect("validated via id has copper");
    items
        .iter()
        .filter(|item| {
            item.id != object && item.net_identity == via.net_identity && via.touches(item)
        })
        .map(|item| item.id.clone())
        .collect()
}

impl MoveVia {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let via = editable_via(board, &self.id)?;
        let target = point(self.at)?;
        if target == via.at {
            return Ok(());
        }
        let mut candidate = board.clone();
        for contact in via_contacts(board, &self.id) {
            let Some(id) = contact.strip_prefix("track/") else {
                return Err(format!("via {} is anchored to {contact}", self.id).into());
            };
            let track = editable_track(board, id)?;
            if ![track.a, track.b].contains(&via.at) {
                return Err(format!("split track {id} at the via before moving it").into());
            }
            let moved = moved_endpoint(track, via.at, target)?;
            if let Some(arc) = &moved.arc {
                crate::profile::tessellate_arc(moved.a, arc.mid, moved.b)?;
            }
            store_manual(&mut candidate, id.to_owned(), moved);
        }
        candidate.vias.insert(
            self.id.clone(),
            crate::model::Via {
                at: target,
                ..via.clone()
            },
        );
        candidate
            .automatic_copper
            .remove(&format!("via/{}", self.id));
        routing_edit_check(board, &candidate)?;
        *board = candidate;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetViaSpan {
    id: String,
    span: Option<crate::model::ViaSpan>,
}

impl SetViaSpan {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let via = editable_via(board, &self.id)?;
        let span = self
            .span
            .filter(|span| span.from != "top" || span.to != "bottom");
        if span == via.span {
            return Ok(());
        }
        let range = span
            .as_ref()
            .map(|span| span.indices(&board.inner_copper_layers))
            .transpose()?
            .map(|(from, to)| from..=to);
        if let Some(range) = range {
            for object in via_contacts(board, &self.id) {
                if let Some(id) = object.strip_prefix("track/") {
                    let track = &board.tracks[id];
                    let index = match physical_layer(board, &track.layer) {
                        crate::geometry::CopperLayer::Top => 0,
                        crate::geometry::CopperLayer::Bottom => board.inner_copper_layers.len() + 1,
                        crate::geometry::CopperLayer::Inner(index) => index + 1,
                    };
                    if !range.contains(&index) {
                        return Err(format!(
                            "via span change would strand {object} on {}",
                            layer_name(&track.layer)
                        )
                        .into());
                    }
                }
            }
        }
        let mut candidate = board.clone();
        candidate.vias.insert(
            self.id.clone(),
            crate::model::Via {
                span,
                ..via.clone()
            },
        );
        candidate
            .automatic_copper
            .remove(&format!("via/{}", self.id));
        routing_edit_check(board, &candidate)?;
        *board = candidate;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaperTrack {
    track: String,
    end_width_mm: f64,
}

impl TaperTrack {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let object = format!("track/{}", self.track);
        if board.locked_copper.contains(&object) {
            return Err(format!("unlock {object} before tapering it").into());
        }
        let original = board
            .tracks
            .get(&self.track)
            .ok_or_else(|| format!("unknown {object}"))?;
        if original.arc.is_some() {
            return Err("taper_track requires a straight track".into());
        }
        let width = crate::model::size(self.end_width_mm)?;
        let track = Track {
            taper_end_width_um: (width != original.width).then_some(width),
            ..original.clone()
        };
        track.taper_land()?;
        let mut candidate = board.clone();
        store_manual(&mut candidate, self.track, track);
        routing_edit_check(board, &candidate)?;
        *board = candidate;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrimTrackTail {
    track: String,
    from: [f64; 2],
}

pub(crate) fn adjacent_tracks<'a>(
    board: &'a Board,
    id: &str,
    track: &Track,
    at: Point,
) -> impl Iterator<Item = (&'a str, &'a Track)> {
    board
        .tracks
        .iter()
        .filter(move |(name, other)| {
            name.as_str() != id
                && other.layer == track.layer
                && board.same_electrical_net(&track.net, &other.net)
                && track_on_point(other, at)
        })
        .map(|(name, track)| (name.as_str(), track))
}

pub(crate) fn interior_attachment(
    board: &Board,
    items: &[crate::geometry::Item<'_>],
    id: &str,
    track: &Track,
) -> bool {
    let object = format!("track/{id}");
    let layer = physical_layer(board, &track.layer);
    items.iter().filter(|item| item.id == object).any(|piece| {
        items
            .iter()
            .filter(|other| other.id != object && other.net_identity == piece.net_identity)
            .any(|other| {
                piece.touches(other) && {
                    if let Some(other_id) = other.id.strip_prefix("track/") {
                        let geometry = &board.tracks[other_id];
                        ![track.a, track.b]
                            .into_iter()
                            .any(|endpoint| track_on_point(geometry, endpoint))
                    } else {
                        other.copper_on_layer(layer).is_none_or(|land| {
                            ![track.a, track.b].into_iter().any(|endpoint| {
                                land.signed_distance(endpoint)
                                    <= f64::from(track.minimum_width()) / 2.0
                            })
                        })
                    }
                }
            })
    })
}

impl TrimTrackTail {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let from = point(self.from)?;
        let first = editable_track(board, &self.track)?;
        if ![first.a, first.b].contains(&from) {
            return Err("trim_track_tail starts at a track endpoint".into());
        }
        if pad_or_via_at(board, first, from)
            || adjacent_tracks(board, &self.track, first, from)
                .next()
                .is_some()
        {
            return Err("selected endpoint is attached to other copper".into());
        }
        let items = crate::geometry::items(board);
        let mut removed = Vec::new();
        let mut id = self.track.as_str();
        let mut from = from;
        loop {
            let track = &board.tracks[id];
            let object = format!("track/{id}");
            if board.locked_copper.contains(&object)
                || track.taper_end_width_um.is_some()
                || removed.contains(&object)
                || interior_attachment(board, &items, id, track)
            {
                break;
            }
            removed.push(object);
            let at = if track.a == from { track.b } else { track.a };
            if pad_or_via_at(board, track, at) {
                break;
            }
            let mut neighbors = adjacent_tracks(board, id, track, at);
            let Some((next, neighbor)) = neighbors.next() else {
                break;
            };
            if neighbors.next().is_some() || ![neighbor.a, neighbor.b].contains(&at) {
                break;
            }
            id = next;
            from = at;
        }
        if removed.is_empty() {
            return Err("no dangling track can be trimmed from this endpoint".into());
        }
        let mut candidate = board.clone();
        for id in removed {
            crate::copper_lock::delete(&mut candidate, &id)?;
        }
        routing_edit_check(board, &candidate)?;
        *board = candidate;
        Ok(())
    }
}

fn walk_chain(
    board: &Board,
    items: &[crate::geometry::Item<'_>],
    start: &str,
    from: Point,
    seen: &mut std::collections::BTreeSet<String>,
) -> Vec<String> {
    let mut chain = Vec::new();
    let mut name = start;
    let mut at = from;
    loop {
        let track = &board.tracks[name];
        let layer = physical_layer(board, &track.layer);
        if interior_attachment(board, items, name, track) {
            break;
        }
        let touches_pad = items.iter().any(|item| {
            !item.id.contains('/')
                && item
                    .net
                    .is_some_and(|net| board.same_electrical_net(net, &track.net))
                && item
                    .copper_on_layer(layer)
                    .is_some_and(|land| land.signed_distance(at) <= 1e-7)
        });
        if touches_pad {
            break;
        }
        let neighbors: Vec<_> = adjacent_tracks(board, name, track, at).collect();
        let vias: Vec<_> = board
            .vias
            .iter()
            .filter(|(_, via)| {
                via.at == at
                    && board.same_electrical_net(&via.net, &track.net)
                    && via.span.as_ref().is_none_or(|span| {
                        let index = match layer {
                            crate::geometry::CopperLayer::Top => 0,
                            crate::geometry::CopperLayer::Bottom => {
                                board.inner_copper_layers.len() + 1
                            }
                            crate::geometry::CopperLayer::Inner(index) => index + 1,
                        };
                        span.indices(&board.inner_copper_layers)
                            .is_ok_and(|(a, b)| (a..=b).contains(&index))
                    })
            })
            .map(|(id, _)| id)
            .collect();
        let next = match (neighbors.as_slice(), vias.as_slice()) {
            ([(neighbor, _)], []) => Some(*neighbor),
            ([], [via]) => {
                let other_contacts: Vec<_> = via_contacts(board, via)
                    .into_iter()
                    .filter(|object| object != &format!("track/{name}"))
                    .collect();
                let next = match other_contacts.as_slice() {
                    [] => None,
                    [only] if only.starts_with("track/") => {
                        let id = only.strip_prefix("track/").expect("track id prefix");
                        board.tracks.get_key_value(id).map(|(id, _)| id.as_str())
                    }
                    _ => break,
                };
                let key = format!("via/{via}");
                if !seen.insert(key.clone()) {
                    break;
                }
                chain.push(key);
                next
            }
            _ => break,
        };
        let Some(next) = next else {
            break;
        };
        let track = &board.tracks[next];
        if ![track.a, track.b].contains(&at) {
            break;
        }
        let key = format!("track/{next}");
        if !seen.insert(key.clone()) {
            break;
        }
        chain.push(key);
        name = next;
        at = if track.a == at { track.b } else { track.a };
    }
    chain
}

fn chain_objects(board: &Board, query: &TrackPoint) -> Result<Vec<String>> {
    let track = board
        .tracks
        .get(&query.track)
        .ok_or_else(|| format!("unknown track {}", query.track))?;
    if !track_on_point(track, point(query.at)?) {
        return Err("selection does not lie on the track centerline".into());
    }
    let key = format!("track/{}", query.track);
    let mut seen = std::collections::BTreeSet::from([key.clone()]);
    let items = crate::geometry::items(board);
    let first = walk_chain(board, &items, &query.track, track.a, &mut seen);
    let second = walk_chain(board, &items, &query.track, track.b, &mut seen);
    Ok(first.into_iter().rev().chain([key]).chain(second).collect())
}

pub(crate) fn chain(board: &Board, revision: u64, query: TrackPoint) -> Result<Value> {
    Ok(json!({"revision":revision,"track":query.track,"objects":chain_objects(board,&query)?}))
}

pub(crate) fn lock_chain(board: &mut Board, query: TrackPoint) -> Result<()> {
    let objects = chain_objects(board, &query)?;
    crate::copper_lock::set(board, objects, true)
}
