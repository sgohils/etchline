//! Project-local fabrication coupon allocation and evidence inputs.

use crate::model::{Board, LIMIT, Rect, RectInput, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FabricationCoupons {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    rails: BTreeMap<String, CouponRail>,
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
    }

    fn rail(&self, name: &str) -> Result<&CouponRail> {
        self.rails
            .get(name)
            .ok_or_else(|| format!("unknown coupon rail {name:?}").into())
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

    pub(crate) fn has_rails(&self) -> bool {
        !self.rails.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, rail) in &self.rails {
            id(name)?;
            rail.validate()?;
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
