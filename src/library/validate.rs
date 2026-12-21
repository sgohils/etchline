use super::{Metadata, Part, Verification};
use crate::model::{Footprint, LIMIT, Point, Rect, Result, id};
use std::collections::BTreeSet;

impl Part {
    pub fn validate(&self) -> Result<()> {
        self.key.validate()?;
        if self.footprint.id != self.key.part || self.footprint.revision != self.key.revision {
            return Err(format!("footprint identity differs from {}", self.key).into());
        }
        geometry(&self.footprint)?;
        crate::pad_geometry::validate_footprint_stack(&self.footprint, None)?;
        if let Some(pin) = self
            .symbol
            .pins
            .iter()
            .find(|pin| pin.required && pin.pad.is_none())
        {
            return Err(format!(
                "required logical pin {} has no physical contact",
                pin.number
            )
            .into());
        }
        self.symbol.validate_mapping(&self.footprint)?;
        self.metadata.validate()?;
        if let Some(qualification) = &self.metadata.qualification
            && qualification.footprint_revision != self.footprint.revision
        {
            return Err(format!(
                "qualification cites footprint revision {}, but {} is embedded",
                qualification.footprint_revision, self.footprint.revision
            )
            .into());
        }
        for replacement in &self.metadata.replacements {
            replacement.key.validate()?;
            if replacement.key == self.key {
                return Err("part cannot replace itself".into());
            }
            printable(&replacement.reason, 256)?;
            if replacement.electrical_differences.len() > 32 {
                return Err("replacement has too many electrical difference notes".into());
            }
            for difference in &replacement.electrical_differences {
                printable(difference, 128)?;
            }
        }
        if let Some(qualification) = &self.metadata.qualification
            && !qualification.permitted_package_families.is_empty()
            && self
                .metadata
                .package_family
                .as_ref()
                .is_none_or(|family| !qualification.permitted_package_families.contains(family))
        {
            return Err("package family is not permitted by the qualification policy".into());
        }
        if let Some(model) = &self.model {
            model.validate()?;
            if self.footprint.geometry.body.is_none() {
                return Err("model-bearing parts require a fallback body envelope".into());
            }
        }
        Ok(())
    }
}

impl Metadata {
    fn validate(&self) -> Result<()> {
        printable(&self.package, 80)?;
        if let Some(family) = &self.package_family {
            printable(family, 80)?;
        }
        if let Some(number) = &self.manufacturer_part_number {
            printable(number, 100)?;
        }
        if self.manufacturer_aliases.len() > 32 {
            return Err("a part supports at most 32 approved manufacturer aliases".into());
        }
        let mut aliases = BTreeSet::new();
        for alias in &self.manufacturer_aliases {
            printable(alias, 100)?;
            let normalized: String = alias
                .chars()
                .filter(|character| character.is_ascii_alphanumeric())
                .flat_map(char::to_uppercase)
                .collect();
            if normalized.is_empty() || !aliases.insert(normalized) {
                return Err("manufacturer aliases must be unique ordering codes".into());
            }
        }
        if let Some(manufacturer) = &self.manufacturer {
            printable(manufacturer, 256)?;
        }
        if let Some(supplier_sku) = &self.supplier_sku {
            printable(supplier_sku, 256)?;
        }
        if self.package_height_um.is_some_and(|height| height <= 0) {
            return Err("package height must be positive micrometers".into());
        }
        for (key, value) in &self.electrical {
            id(key)?;
            if key != &key.to_ascii_lowercase() {
                return Err("electrical attribute keys must be lowercase".into());
            }
            printable(value, 100)?;
        }
        for (key, rating) in &self.ratings {
            id(key)?;
            if key != &key.to_ascii_lowercase() {
                return Err("rating keys must be lowercase".into());
            }
            printable(&rating.unit, 32)?;
            if rating
                .tolerance_ppm
                .is_some_and(|tolerance| tolerance > 1_000_000)
            {
                return Err("rating tolerance must not exceed one million ppm".into());
            }
        }
        if self.electrical.len() > 32 || self.sources.len() > 32 {
            return Err("a part supports at most 32 attributes and 32 source references".into());
        }
        if self.replacements.len() > 32 {
            return Err("a part supports at most 32 replacement candidates".into());
        }
        for source in &self.sources {
            printable(&source.document, 1000)?;
            if let Some(revision) = &source.revision {
                printable(revision, 100)?;
            }
        }
        if self.verification == Verification::SourceChecked && self.sources.is_empty() {
            return Err("source_checked requires at least one source reference".into());
        }
        if let Some(qualification) = &self.qualification {
            printable(&qualification.drawing.document, 1000)?;
            if let Some(revision) = &qualification.drawing.revision {
                printable(revision, 100)?;
            }
            printable(&qualification.reviewer, 128)?;
            for family in &qualification.permitted_package_families {
                printable(family, 80)?;
            }
            if qualification.footprint_revision == 0 {
                return Err("qualification footprint revision must be positive".into());
            }
        }
        Ok(())
    }
}

fn printable(value: &str, limit: usize) -> Result<()> {
    if value.trim().is_empty() || value.len() > limit || value.chars().any(char::is_control) {
        return Err(format!("expected 1 to {limit} bytes of printable text").into());
    }
    Ok(())
}

fn position(at: Point) -> bool {
    at.into_iter().all(|v| (-LIMIT..=LIMIT).contains(&v))
}

fn dimension(value: i32) -> bool {
    (1..=LIMIT).contains(&value)
}

fn rectangle(rect: Rect) -> bool {
    position(rect.min)
        && position(rect.max)
        && rect.min.into_iter().zip(rect.max).all(|(a, b)| a < b)
}

fn geometry(footprint: &Footprint) -> Result<()> {
    printable(&footprint.description, 500)?;
    printable(&footprint.source, 1000)?;
    let shape = &footprint.geometry;
    if (footprint.pads.is_empty() && shape.holes.is_empty())
        || footprint.pads.len() > 512
        || shape.holes.len() > 512
        || shape.silk.len() > 4096
    {
        return Err("missing footprint geometry or geometry exceeds supported counts".into());
    }
    if shape.hole_numbers.len() != shape.holes.len() && !shape.hole_numbers.is_empty() {
        return Err("footprint hole numbers do not match holes".into());
    }
    for (key, pad) in &footprint.pads {
        if !shape.mechanical_pads.contains(key) {
            id(key)?;
        }
        if !position(pad.a)
            || !position(pad.b)
            || !dimension(pad.diameter)
            || pad.drill.is_some_and(|drill| {
                !dimension(drill)
                    || drill >= pad.diameter
                    || pad.a != pad.b
                    || pad.opposite == Some(true)
            })
        {
            return Err(
                format!("invalid footprint geometry for pad {key} (integer micrometers)").into(),
            );
        }
        pad.apertures.validate_library(pad.diameter, key)?;
        if pad.apertures.has_face_mask() {
            for side in [crate::model::Side::Top, crate::model::Side::Bottom] {
                crate::apertures::validate_face_mask(
                    pad.diameter,
                    pad.shape.as_ref(),
                    pad.apertures,
                    side,
                    key,
                )?;
            }
        }
        if pad.apertures.has_face_paste() {
            for side in [crate::model::Side::Top, crate::model::Side::Bottom] {
                crate::apertures::validate_face_paste(
                    pad.diameter,
                    pad.shape.as_ref(),
                    pad.apertures,
                    side,
                    key,
                )?;
            }
        }
        if let Some(shape) = &pad.shape {
            shape.validate()?;
            crate::apertures::validate_land_settings(
                Some(shape),
                pad.apertures,
                &format!("{}.{key}", footprint.id),
            )?;
            if pad.a != pad.b || pad.diameter != shape.width() {
                return Err(format!("inconsistent rectangular land geometry for pad {key}").into());
            }
        }
        pad.validate_slot()?;
        pad.validate_drill_offset()?;
    }
    if shape.mechanical_pads.iter().any(|key| {
        !footprint
            .pads
            .get(key)
            .is_some_and(|pad| pad.drill.is_some() || pad.slot.is_some())
            || key.len() > 64
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    }) || shape
        .pad_numbers
        .keys()
        .any(|key| !footprint.pads.contains_key(key))
    {
        return Err("footprint metadata references an invalid or missing pad".into());
    }
    if shape.holes.iter().any(|hole| {
        !position(hole.at) || !dimension(hole.diameter) || hole.validate_slot().is_err()
    }) || shape.silk.iter().any(|line| {
        !position(line.a) || !position(line.b) || line.a == line.b || !dimension(line.width)
    }) || shape.courtyard.is_some_and(|rect| !rectangle(rect))
        || shape.courtyards.values().any(|contours| {
            contours.is_empty()
                || contours.iter().any(|contour| {
                    !contour.iter().copied().all(position)
                        || crate::profile::validate(
                            contour.iter().chain(contour.first()).copied().collect(),
                        )
                        .is_err()
                })
        })
        || shape
            .body
            .as_ref()
            .is_some_and(|body| !rectangle(body.profile) || !dimension(body.height))
    {
        return Err("invalid footprint hole, silkscreen, courtyard or body dimensions (integer micrometers)".into());
    }
    Ok(())
}

pub(crate) fn validate_mapping<'a>(
    footprint: &'a Footprint,
    mapped: impl Iterator<Item = &'a str>,
) -> Result<()> {
    let mut pads = BTreeSet::new();
    for pad in mapped {
        if !footprint.pads.contains_key(pad) || footprint.geometry.mechanical_pads.contains(pad) {
            return Err(format!("symbol maps to missing or non-electrical pad {pad}").into());
        }
        if !pads.insert(pad) {
            return Err(format!("multiple symbol pins map to pad {pad}").into());
        }
    }
    for pad in footprint.pads.keys() {
        if !footprint.geometry.mechanical_pads.contains(pad) && !pads.contains(pad.as_str()) {
            return Err(format!("electrical pad {pad} has no symbol pin").into());
        }
    }
    Ok(())
}
