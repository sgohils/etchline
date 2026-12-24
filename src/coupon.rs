//! Project-local fabrication coupon allocation and evidence inputs.

use crate::model::{Board, LIMIT, Point, Rect, RectInput, Result, Track, id, point};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FabricationCoupons {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    rails: BTreeMap<String, CouponRail>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    impedance_witnesses: BTreeMap<String, ImpedanceWitness>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    via_chains: BTreeMap<String, ViaChain>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    registration_patterns: BTreeMap<String, RegistrationPattern>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    removal_boundaries: BTreeMap<String, RemovalBoundary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CouponRail {
    bounds: Rect,
    reserved: bool,
    coupons: BTreeMap<String, Rect>,
}

fn validate_rect(rect: Rect) -> Result<()> {
    if (0..2).any(|axis| {
        rect.min[axis] < -LIMIT || rect.max[axis] > LIMIT || rect.min[axis] >= rect.max[axis]
    }) {
        return Err(
            "coupon geometry requires ordered rectangle coordinates within the board range".into(),
        );
    }
    Ok(())
}

fn contains_rect(outer: Rect, inner: Rect) -> bool {
    (0..2).all(|axis| outer.min[axis] <= inner.min[axis] && outer.max[axis] >= inner.max[axis])
}

fn rects_overlap(a: Rect, b: Rect) -> bool {
    (0..2).all(|axis| a.min[axis] < b.max[axis] && b.min[axis] < a.max[axis])
}

impl CouponRail {
    fn validate(&self) -> Result<()> {
        validate_rect(self.bounds)?;
        if self.coupons.len() > 64 {
            return Err("a coupon rail supports at most 64 recorded allocations".into());
        }
        for (name, bounds) in &self.coupons {
            id(name)?;
            validate_rect(*bounds)?;
        }
        Ok(())
    }
}

impl FabricationCoupons {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_rails()
            && !self.has_impedance_witnesses()
            && !self.has_via_chains()
            && !self.has_registration_patterns()
            && !self.has_removal_boundaries()
    }

    fn rail(&self, name: &str) -> Result<&CouponRail> {
        self.rails
            .get(name)
            .ok_or_else(|| format!("unknown coupon rail {name:?}").into())
    }

    pub(crate) fn removal_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let removal = self
            .removal_boundaries
            .get(name)
            .ok_or_else(|| format!("unknown coupon removal boundary {name:?}"))?;
        let outline = board
            .outline
            .ok_or("coupon removal review needs a product outline")?;
        let rail = self.rail(&removal.rail_id)?;
        let coupon = self.coupon_bounds(&removal.rail_id, &removal.coupon_id)?;
        let other_coupons: Vec<_> = rail
            .coupons
            .iter()
            .filter(|(key, bounds)| {
                key.as_str() != removal.coupon_id.as_str()
                    && rects_overlap(removal.bounds, **bounds)
            })
            .map(|(key, _)| key)
            .collect();
        let outcome = if rects_overlap(outline, removal.bounds) {
            "product_overlap"
        } else if !contains_rect(rail.bounds, removal.bounds)
            || !contains_rect(removal.bounds, coupon)
        {
            "boundary_mismatch"
        } else if !other_coupons.is_empty() {
            "other_coupon_overlap"
        } else {
            "coupon_removed"
        };
        let mut remaining = rail.coupons.clone();
        if outcome == "coupon_removed" {
            remaining.remove(&removal.coupon_id);
        }
        Ok(serde_json::json!({
            "revision":revision,"boundary_id":name,"rail_id":removal.rail_id,"coupon_id":removal.coupon_id,
            "boundary_um":removal.bounds,"outcome":outcome,"other_coupon_ids":other_coupons,
            "before":{"product_outline_um":outline,"product_profile":board.profile,"coupons":rail.coupons},
            "after":{"product_outline_um":outline,"product_profile":board.profile,"coupons":remaining},
        }))
    }

    pub(crate) fn registration_reports(
        &self,
        board: &Board,
        revision: u64,
    ) -> Vec<serde_json::Value> {
        self.registration_patterns.iter().map(|(name,pattern)| {
            let by_layer: BTreeMap<_,_> = pattern.markers.iter().map(|(id,marker)| (marker.layer.as_str(),(id,marker))).collect();
            let mut markers = Vec::new();
            let mut missing = Vec::new();
            for layer in board.copper_layer_names() {
                if let Some((id,marker)) = by_layer.get(layer) {
                    markers.push(serde_json::json!({"marker_id":id,"layer":layer,"at_um":marker.at_um,
                        "diameter_um":marker.diameter_um}));
                } else {
                    missing.push(layer);
                }
            }
            serde_json::json!({
                "revision":revision,"pattern_id":name,"rail_id":pattern.rail_id,"coupon_id":pattern.coupon_id,
                "markers":markers,"missing_layers":missing,
                "outcome":if missing.is_empty() { "all_layers_marked" } else { "missing_markers" },
            })
        }).collect()
    }

    pub(crate) fn via_chain_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let chain = self
            .via_chains
            .get(name)
            .ok_or_else(|| format!("unknown coupon via chain {name:?}"))?;
        let gaps: Vec<_> = chain
            .transitions
            .windows(2)
            .zip(&chain.links)
            .filter(|(pair, link)| {
                pair[0].to_layer != link.layer
                    || pair[1].from_layer != link.layer
                    || pair[0].at_um != link.from_um
                    || pair[1].at_um != link.to_um
            })
            .map(|(pair, link)| {
                serde_json::json!({
                    "first_transition":pair[0].id,"second_transition":pair[1].id,"link":link,
                })
            })
            .collect();
        let path_count = 1 + gaps.len();
        Ok(serde_json::json!({
            "revision":revision,"chain_id":name,"inputs":chain,
            "transition_count":chain.transitions.len(),"path_count":path_count,"gaps":gaps,
            "outcome":if path_count == 1 { "continuous" } else { "disconnected" },
        }))
    }

    pub(crate) fn impedance_witness_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .impedance_witnesses
            .get(name)
            .ok_or_else(|| format!("unknown coupon impedance witness {name:?}"))?;
        let source = record.source(board)?;
        let translate = |point: Point| {
            let shifted =
                std::array::from_fn(|axis| point[axis] - source.a[axis] + record.origin_um[axis]);
            if shifted
                .iter()
                .any(|value| !(-LIMIT..=LIMIT).contains(value))
            {
                return Err("translated witness exceeds the board coordinate range");
            }
            Ok(shifted)
        };
        let mut witness = source.clone();
        witness.a = record.origin_um;
        witness.b = translate(source.b)?;
        if let Some(arc) = &mut witness.arc {
            arc.mid = translate(arc.mid)?;
        }
        Ok(serde_json::json!({
            "revision":revision,"witness_id":name,"inputs":record,"layer":source.layer.conductor_name(),
            "source_trace":source,"witness_trace":witness,
        }))
    }

    pub(crate) fn rail_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let rail = self.rail(name)?;
        let outside: Vec<_> = rail
            .coupons
            .iter()
            .filter(|(_, bounds)| !contains_rect(rail.bounds, **bounds))
            .map(|(name, _)| name)
            .collect();
        let count = rail.coupons.len();
        let outcome = match (rail.reserved, count, outside.is_empty()) {
            (false, _, _) => "unreserved",
            (true, 1, true) => "allocated",
            (true, 1, false) => "outside_rail",
            (true, _, _) => "capacity_mismatch",
        };
        Ok(serde_json::json!({
            "revision":revision,"rail_id":name,"rail_bounds_um":rail.bounds,"reserved":rail.reserved,
            "coupon_bounds_um":rail.coupons,"outside_coupon_ids":outside,"coupon_count":count,"outcome":outcome,
        }))
    }

    pub(crate) fn has_removal_boundaries(&self) -> bool {
        !self.removal_boundaries.is_empty()
    }

    pub(crate) fn has_registration_patterns(&self) -> bool {
        !self.registration_patterns.is_empty()
    }

    pub(crate) fn has_via_chains(&self) -> bool {
        !self.via_chains.is_empty()
    }

    pub(crate) fn has_impedance_witnesses(&self) -> bool {
        !self.impedance_witnesses.is_empty()
    }

    pub(crate) fn has_rails(&self) -> bool {
        !self.rails.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, rail) in &self.rails {
            id(name)?;
            rail.validate()?;
        }
        for (name, witness) in &self.impedance_witnesses {
            id(name)?;
            witness.validate(board)?;
        }
        for (name, chain) in &self.via_chains {
            id(name)?;
            chain.validate(board)?;
        }
        for (name, pattern) in &self.registration_patterns {
            id(name)?;
            pattern.validate(board)?;
        }
        for (name, boundary) in &self.removal_boundaries {
            id(name)?;
            boundary.validate(self)?;
        }
        Ok(())
    }
}

/// Save a coupon rail's bounds, reservation and coupon footprints.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCouponRail {
    id: String,
    reserved: bool,
    bounds_mm: RectInput,
    coupons_mm: BTreeMap<String, RectInput>,
}

impl SetCouponRail {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let coupons = self
            .coupons_mm
            .into_iter()
            .map(|(name, bounds)| Ok((name, bounds.resolve()?)))
            .collect::<Result<_>>()?;
        let rail = CouponRail {
            bounds: self.bounds_mm.resolve()?,
            reserved: self.reserved,
            coupons,
        };
        rail.validate()?;
        board.fabrication_coupons.rails.insert(self.id, rail);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ImpedanceWitness {
    rail_id: String,
    coupon_id: String,
    source_track_id: String,
    origin_um: Point,
}

impl FabricationCoupons {
    fn coupon_bounds(&self, rail: &str, coupon: &str) -> Result<Rect> {
        self.rail(rail)?
            .coupons
            .get(coupon)
            .copied()
            .ok_or_else(|| format!("unknown coupon {coupon:?} on rail {rail:?}").into())
    }
}

impl ImpedanceWitness {
    fn source<'a>(&self, board: &'a Board) -> Result<&'a Track> {
        board.tracks.get(&self.source_track_id).ok_or_else(|| {
            format!("unknown witness source track {:?}", self.source_track_id).into()
        })
    }

    fn validate(&self, board: &Board) -> Result<()> {
        self.source(board)?;
        let bounds = board
            .fabrication_coupons
            .coupon_bounds(&self.rail_id, &self.coupon_id)?;
        if (0..2).any(|axis| !(bounds.min[axis]..=bounds.max[axis]).contains(&self.origin_um[axis]))
        {
            return Err("impedance witness origin must lie within the named coupon".into());
        }
        Ok(())
    }
}

/// Choose a product track and a starting point for a corresponding coupon witness.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCouponImpedanceWitness {
    id: String,
    rail_id: String,
    coupon_id: String,
    source_track_id: String,
    origin_mm: [f64; 2],
}

impl SetCouponImpedanceWitness {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let witness = ImpedanceWitness {
            rail_id: self.rail_id,
            coupon_id: self.coupon_id,
            source_track_id: self.source_track_id,
            origin_um: point(self.origin_mm)?,
        };
        witness.validate(board)?;
        board
            .fabrication_coupons
            .impedance_witnesses
            .insert(self.id, witness);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ViaChain {
    rail_id: String,
    coupon_id: String,
    transitions: Vec<ViaTransition>,
    links: Vec<CouponLink>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ViaTransition {
    id: String,
    at_um: Point,
    from_layer: String,
    to_layer: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CouponLink {
    from_um: Point,
    to_um: Point,
    layer: String,
}

impl ViaChain {
    fn validate(&self, board: &Board) -> Result<()> {
        let bounds = board
            .fabrication_coupons
            .coupon_bounds(&self.rail_id, &self.coupon_id)?;
        if !(1..=256).contains(&self.transitions.len())
            || self.links.len() + 1 != self.transitions.len()
        {
            return Err(
                "a coupon via chain requires 1 to 256 transitions and one link per adjacent pair"
                    .into(),
            );
        }
        let layers: BTreeSet<_> = board.copper_layer_names().collect();
        let contains = |point: Point| {
            (0..2).all(|axis| (bounds.min[axis]..=bounds.max[axis]).contains(&point[axis]))
        };
        let mut ids = BTreeSet::new();
        for via in &self.transitions {
            id(&via.id)?;
            if !ids.insert(&via.id) || !contains(via.at_um) {
                return Err(
                    "coupon via transitions require distinct IDs and centers within the coupon"
                        .into(),
                );
            }
            if via.from_layer == via.to_layer
                || !layers.contains(via.from_layer.as_str())
                || !layers.contains(via.to_layer.as_str())
            {
                return Err(format!(
                    "coupon via transition {:?} must join two distinct copper layers",
                    via.id
                )
                .into());
            }
        }
        for link in &self.links {
            if !layers.contains(link.layer.as_str())
                || !contains(link.from_um)
                || !contains(link.to_um)
            {
                return Err(
                    "coupon link endpoints must be on a known layer within the coupon".into(),
                );
            }
        }
        Ok(())
    }
}

/// Declare ordered coupon via transitions and their straight centerline links.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCouponViaChain {
    id: String,
    chain: ViaChain,
}

impl SetCouponViaChain {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.chain.validate(board)?;
        board
            .fabrication_coupons
            .via_chains
            .insert(self.id, self.chain);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RegistrationPattern {
    rail_id: String,
    coupon_id: String,
    markers: BTreeMap<String, LayerMarker>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LayerMarker {
    layer: String,
    at_um: Point,
    diameter_um: u32,
}

impl RegistrationPattern {
    fn validate(&self, board: &Board) -> Result<()> {
        let bounds = board
            .fabrication_coupons
            .coupon_bounds(&self.rail_id, &self.coupon_id)?;
        if self.markers.is_empty() {
            return Err("a coupon registration pattern requires at least one layer marker".into());
        }
        let layers: BTreeSet<_> = board.copper_layer_names().collect();
        let mut used = BTreeSet::new();
        for (name, marker) in &self.markers {
            id(name)?;
            if !layers.contains(marker.layer.as_str()) || !used.insert(&marker.layer) {
                return Err(
                    format!("coupon marker {name:?} needs a unique known copper layer").into(),
                );
            }
            let radius = i64::from(marker.diameter_um.div_ceil(2));
            if radius == 0
                || (0..2).any(|axis| {
                    let center = i64::from(marker.at_um[axis]);
                    center - radius < i64::from(bounds.min[axis])
                        || center + radius > i64::from(bounds.max[axis])
                })
            {
                return Err(format!(
                    "coupon marker {name:?} must have positive size and fit within the coupon"
                )
                .into());
            }
        }
        Ok(())
    }
}

/// Record individual registration markers and their copper layers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCouponRegistration {
    id: String,
    pattern: RegistrationPattern,
}

impl SetCouponRegistration {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.pattern.validate(board)?;
        board
            .fabrication_coupons
            .registration_patterns
            .insert(self.id, self.pattern);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RemovalBoundary {
    rail_id: String,
    coupon_id: String,
    bounds: Rect,
}

impl RemovalBoundary {
    fn validate(&self, coupons: &FabricationCoupons) -> Result<()> {
        coupons.coupon_bounds(&self.rail_id, &self.coupon_id)?;
        validate_rect(self.bounds)
    }
}

/// Save the intended removal boundary for a named coupon.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCouponRemovalBoundary {
    id: String,
    rail_id: String,
    coupon_id: String,
    bounds_mm: RectInput,
}

impl SetCouponRemovalBoundary {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let boundary = RemovalBoundary {
            rail_id: self.rail_id,
            coupon_id: self.coupon_id,
            bounds: self.bounds_mm.resolve()?,
        };
        boundary.validate(&board.fabrication_coupons)?;
        board
            .fabrication_coupons
            .removal_boundaries
            .insert(self.id, boundary);
        Ok(())
    }
}
