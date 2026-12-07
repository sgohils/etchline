use super::catalog::read_limited;
use super::model::{MAX_MODEL_BYTES, Model};
use super::{Catalog, FootprintUnits, Key, Metadata, Part};
use crate::model::{Board, Result};
use std::fs::File;
use std::path::Path;

impl Catalog {
    pub fn capture(
        board: &Board,
        reference: &str,
        key: Key,
        mut metadata: Metadata,
        asset: Option<&Path>,
    ) -> Result<Self> {
        let (id, revision) = if let Some(component) = board.components.get(reference) {
            (&component.part, component.library_revision)
        } else if let Some(component) = board.unplaced.get(reference) {
            (&component.part, component.library_revision)
        } else {
            return Err(format!("unknown component {reference}").into());
        };
        let mut footprint = board
            .custom
            .get(id)
            .and_then(|revisions| revisions.get(&revision))
            .ok_or_else(|| format!("component {reference} needs a project-local footprint"))?
            .clone();
        let symbol = crate::schematic::part_symbol(board, reference)?;
        if metadata.package.is_empty() {
            metadata.package.clone_from(id);
        }
        footprint.id.clone_from(&key.part);
        footprint.revision = key.revision;
        let mut catalog = Self::default();
        let model = asset
            .map(|path| -> Result<_> {
                let file = File::open(path)
                    .map_err(|error| format!("cannot open model {}: {error}", path.display()))?;
                let text = String::from_utf8(read_limited(file, MAX_MODEL_BYTES)?)?;
                let (model, bounds) = Model::from_text(&text)?;
                footprint.geometry.body.get_or_insert(bounds);
                catalog.models.insert(model.sha256.clone(), text);
                Ok(model)
            })
            .transpose()?;
        let part = Part {
            key,
            footprint_units: FootprintUnits::Micrometers,
            footprint,
            symbol,
            metadata,
            model,
        };
        part.validate()?;
        catalog.parts.push(part);
        Ok(catalog)
    }

    pub(crate) fn resolve<'a>(
        catalogs: impl Iterator<Item = (usize, &'a Self)>,
        key: &Key,
    ) -> Result<&'a Part> {
        let mut matches =
            catalogs.filter_map(|(index, catalog)| catalog.get(key).map(|part| (index, part)));
        let (index, part) = matches
            .next()
            .ok_or_else(|| format!("unknown catalog part {key}"))?;
        if let Some((other, _)) = matches.next() {
            return Err(format!("ambiguous catalog part {key} in catalogs {index} and {other}; select a catalog index").into());
        }
        Ok(part)
    }
}
