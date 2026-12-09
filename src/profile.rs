use crate::model::{Point, Rect, Result, point};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Profile {
    pub outer: Vec<Point>,
    pub cutouts: Vec<Vec<Point>>,
}

impl Profile {
    pub(crate) fn check_saved(&self, bounds: Option<Rect>) -> Result<()> {
        let close = |points: &[Point]| points.iter().chain(points.first()).copied().collect();
        if self
            .contours()
            .flatten()
            .flatten()
            .any(|&v| !(-crate::model::LIMIT..=crate::model::LIMIT).contains(&v))
        {
            return Err("saved profile coordinate outside native range".into());
        }
        let rebuilt = Self::new(
            close(&self.outer),
            self.cutouts.iter().map(|p| close(p)).collect(),
        )?;
        if bounds != Some(rebuilt.bounds()) {
            return Err("saved profile does not match its outline bounds".into());
        }
        Ok(())
    }

    pub(crate) fn from_mm(outer: Vec<[f64; 2]>, cutouts: Vec<Vec<[f64; 2]>>) -> Result<Self> {
        let convert = |contour: Vec<_>| contour.into_iter().map(point).collect::<Result<Vec<_>>>();
        Self::new(
            convert(outer)?,
            cutouts.into_iter().map(convert).collect::<Result<_>>()?,
        )
    }

    pub(crate) fn new(outer: Vec<Point>, cutouts: Vec<Vec<Point>>) -> Result<Self> {
        let outer = validate(outer)?;
        let mut cutouts = cutouts
            .into_iter()
            .map(validate)
            .collect::<Result<Vec<_>>>()?;
        for (i, cutout) in cutouts.iter().enumerate() {
            if !contains(&outer, cutout[0]) || touches(&outer, cutout) {
                return Err(
                    "cutout must be strictly inside the outer contour without touching it".into(),
                );
            }
            for other in &cutouts[..i] {
                if touches(other, cutout)
                    || contains(other, cutout[0])
                    || contains(cutout, other[0])
                {
                    return Err("cutouts must not touch or overlap".into());
                }
            }
        }
        cutouts.sort_unstable();
        Ok(Self { outer, cutouts })
    }

    pub fn contours(&self) -> impl Iterator<Item = &[Point]> {
        std::iter::once(self.outer.as_slice()).chain(self.cutouts.iter().map(Vec::as_slice))
    }

    pub fn bounds(&self) -> Rect {
        self.outer.iter().fold(
            Rect {
                min: self.outer[0],
                max: self.outer[0],
            },
            |mut rect, p| {
                for (i, &coord) in p.iter().enumerate() {
                    rect.min[i] = rect.min[i].min(coord);
                    rect.max[i] = rect.max[i].max(coord);
                }
                rect
            },
        )
    }

    pub(crate) fn rectangle(&self) -> bool {
        let rect = self.bounds();
        self.cutouts.is_empty()
            && edges(&self.outer).all(|(a, b)| {
                (0..2).any(|i| a[i] == b[i] && (a[i] == rect.min[i] || a[i] == rect.max[i]))
            })
    }

    pub(crate) fn contains(&self, p: Point) -> bool {
        contains(&self.outer, p) && !self.cutouts.iter().any(|hole| contains(hole, p))
    }
}

/// Contours include their closing vertex when supplied by callers.
pub(crate) fn validate(mut contour: Vec<Point>) -> Result<Vec<Point>> {
    if contour.len() < 4 || contour.first() != contour.last() {
        return Err("profile contour must be closed with at least three vertices".into());
    }
    contour.pop();
    let n = contour.len();
    let segments: Vec<_> = edges(&contour).collect();
    for (i, &(a, b)) in segments.iter().enumerate() {
        let c = contour[(i + 2) % n];
        if a == b || (cross(a, b, c) == 0 && (on_box(a, b, c) || on_box(b, c, a))) {
            return Err("profile contour has a zero-length or overlapping edge".into());
        }
        for (j, &(c, d)) in segments[..i].iter().enumerate() {
            if j + 1 != i && !(j == 0 && i + 1 == n) && intersects(a, b, c, d) {
                return Err("self-intersecting profile contour".into());
            }
        }
    }
    let area = area2(&contour);
    if area == 0 {
        return Err("profile contour has zero area".into());
    }
    if area < 0 {
        contour.reverse();
    }
    let mut corners = Vec::with_capacity(n);
    for (i, &p) in contour.iter().enumerate() {
        if cross(contour[(i + n - 1) % n], p, contour[(i + 1) % n]) != 0 {
            corners.push(p);
        }
    }
    let mut contour = corners;
    let first = (0..contour.len()).min_by_key(|&i| contour[i]).unwrap();
    contour.rotate_left(first);
    Ok(contour)
}

pub(crate) fn edges(points: &[Point]) -> impl Iterator<Item = (Point, Point)> {
    points
        .iter()
        .copied()
        .zip(points.iter().copied().cycle().skip(1))
}

pub(crate) fn area2(points: &[Point]) -> i64 {
    edges(points).map(|(a, b)| cross([0, 0], a, b)).sum()
}

pub(crate) fn cross(a: Point, b: Point, c: Point) -> i64 {
    (i64::from(b[0]) - i64::from(a[0])) * (i64::from(c[1]) - i64::from(a[1]))
        - (i64::from(b[1]) - i64::from(a[1])) * (i64::from(c[0]) - i64::from(a[0]))
}

fn on_box(a: Point, b: Point, p: Point) -> bool {
    (0..2).all(|i| (a[i].min(b[i])..=a[i].max(b[i])).contains(&p[i]))
}

pub(crate) fn intersects(a: Point, b: Point, c: Point, d: Point) -> bool {
    (0..2).all(|i| a[i].min(b[i]) <= c[i].max(d[i]) && c[i].min(d[i]) <= a[i].max(b[i]))
        && cross(a, b, c).signum() * cross(a, b, d).signum() <= 0
        && cross(c, d, a).signum() * cross(c, d, b).signum() <= 0
}

fn touches(first: &[Point], second: &[Point]) -> bool {
    edges(first).any(|(a, b)| edges(second).any(|(c, d)| intersects(a, b, c, d)))
}

pub(crate) fn contains(contour: &[Point], point: Point) -> bool {
    edges(contour).fold(false, |inside, (a, b)| {
        if (a[1] > point[1]) != (b[1] > point[1]) {
            inside ^ (cross(a, b, point).signum() == i64::from(b[1] - a[1]).signum())
        } else {
            inside
        }
    })
}
