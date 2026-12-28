use super::{DEFAULT_RESULTS, MAX_QUERIES, MAX_RESULTS, assembly, catalog, matches, pins};
use crate::library::{Catalog, Part, Verification};
use crate::model::{Board, Footprint, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Batch {
    queries: Vec<String>,
    limit: Option<usize>,
    #[serde(default)]
    exact: bool,
    #[serde(default)]
    active_only: bool,
    package: Option<String>,
    #[serde(default)]
    electrical: BTreeMap<String, String>,
    #[serde(default)]
    minimum_ratings: BTreeMap<String, RatingMinimum>,
    verification: Option<Verification>,
    #[serde(default)]
    pins: bool,
    #[serde(default)]
    source: bool,
    #[serde(default)]
    assets: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RatingMinimum {
    value: i64,
    unit: String,
}

struct Entry<'a> {
    id: Cow<'a, str>,
    footprint: Cow<'a, Footprint>,
    part: Option<&'a Part>,
    catalog: Option<(usize, &'a Catalog)>,
}

fn entries<'a>(board: &'a Board, catalogs: &'a [(usize, Catalog)]) -> Vec<Entry<'a>> {
    let mut entries: Vec<_> = catalog(board)
        .map(|footprint| Entry {
            id: Cow::Owned(footprint.id.clone()),
            footprint,
            part: None,
            catalog: None,
        })
        .collect();
    entries.extend(catalogs.iter().flat_map(|(index, catalog)| {
        catalog.parts().iter().map(|part| Entry {
            id: Cow::Owned(part.key.qualified()),
            footprint: Cow::Borrowed(&part.footprint),
            part: Some(part),
            catalog: Some((*index, catalog)),
        })
    }));
    for (id, revisions) in &board.library {
        entries.extend(
            revisions
                .values()
                .filter(|part| {
                    !catalogs
                        .iter()
                        .any(|(_, catalog)| catalog.get(&part.key) == Some(part))
                })
                .map(|part| Entry {
                    id: Cow::Borrowed(id),
                    footprint: Cow::Borrowed(&part.footprint),
                    part: Some(part),
                    catalog: None,
                }),
        );
    }
    entries
}

impl Entry<'_> {
    fn package(&self) -> &str {
        if let Some(part) = self.part {
            &part.metadata.package
        } else {
            assembly(&self.footprint.id, self.footprint.revision)
                .map_or(&self.footprint.id, |(_, package)| package)
        }
    }

    fn part_number(&self) -> Option<&str> {
        self.part.map_or_else(
            || match (self.footprint.id.as_str(), self.footprint.revision) {
                ("LED-5MM", 1) => Some("WP7113ID"),
                ("FT232RL", 1) => Some("FT232RL"),
                (id, 1) => super::sourced::spec(id).map(|spec| spec.id),
                _ => None,
            },
            |part| part.metadata.manufacturer_part_number.as_deref(),
        )
    }

    fn exact(&self, query: &str) -> bool {
        self.id.eq_ignore_ascii_case(query)
            || self.footprint.id.eq_ignore_ascii_case(query)
            || self
                .part_number()
                .is_some_and(|number| number.eq_ignore_ascii_case(query))
            || self
                .part
                .is_some_and(|part| part.matches_manufacturer_part_number(query))
    }

    fn rank(&self, query: &str, terms: &[&str], exact: bool) -> Option<u8> {
        if self.exact(query) {
            return Some(0);
        }
        if exact {
            return None;
        }
        let id = self.id.to_ascii_lowercase();
        if terms.iter().all(|term| id.contains(term)) {
            return Some(1);
        }
        let model_number = self.part_number().unwrap_or_default().to_ascii_lowercase();
        let searchable = format!(
            "{id} {} {} {model_number}",
            self.package(),
            self.footprint.description
        )
        .to_ascii_lowercase();
        (matches(&self.footprint, terms) || terms.iter().all(|term| searchable.contains(term)))
            .then_some(2)
    }

    fn reply(&self, batch: &Batch, legacy: bool) -> Value {
        let mut reply = json!({"part":self.id,"library_revision":self.footprint.revision});
        if let Some((index, _)) = self.catalog {
            reply["catalog"] = json!(index);
        }
        if batch.pins || legacy {
            reply["pins"] = self.part.map_or_else(
                || json!(pins(&self.footprint)),
                |part| part.symbol.pins_json(),
            );
        }
        if batch.source || legacy {
            reply["source"] = json!(self.footprint.source);
            super::evidence::add_to(&mut reply, &self.footprint, self.part);
            if let Some(part) = self.part {
                reply["metadata"] = json!(part.metadata);
                reply["qualification_findings"] = json!(part.qualification_findings());
            }
        }
        if legacy {
            reply["description"] = json!(self.footprint.description);
        }
        if batch.assets {
            let model = self
                .part
                .and_then(|part| part.model.as_ref().map(|model| (part, model)));
            reply["model"] = match model {
                None => json!({"status":"none"}),
                Some((part, model)) => {
                    let available = self
                        .catalog
                        .is_some_and(|(_, catalog)| catalog.model_available(part));
                    json!({"status":if available {"available"} else {"missing"},"asset":model})
                }
            };
        }
        reply
    }
}

impl Batch {
    pub(crate) fn search(&self, board: &Board, catalogs: &[(usize, Catalog)]) -> Result<Value> {
        self.run(board, catalogs, false)
    }

    fn run(&self, board: &Board, catalogs: &[(usize, Catalog)], legacy: bool) -> Result<Value> {
        let limit = self.limit.unwrap_or(DEFAULT_RESULTS);
        if !(1..=MAX_QUERIES).contains(&self.queries.len()) {
            return Err(format!("queries must contain 1 to {MAX_QUERIES} entries").into());
        }
        if !(1..=MAX_RESULTS).contains(&limit) {
            return Err(format!("limit must be 1 to {MAX_RESULTS}").into());
        }
        if self.queries.iter().any(|query| query.len() > 256) {
            return Err("search queries may contain at most 256 bytes".into());
        }
        if self.minimum_ratings.len() > 32
            || self
                .minimum_ratings
                .iter()
                .any(|(key, minimum)| key.is_empty() || minimum.unit.trim().is_empty())
        {
            return Err("minimum rating constraints require named ratings and units".into());
        }
        let entries = entries(board, catalogs);
        let results: Vec<_> = self
            .queries
            .iter()
            .map(|query| {
                let text = query.trim().to_ascii_lowercase();
                let terms: Vec<_> = text.split_whitespace().collect();
                let mut ranked: Vec<_> = entries
                    .iter()
                    .filter(|entry| self.filter(entry))
                    .filter_map(|entry| {
                        entry
                            .rank(&text, &terms, self.exact)
                            .map(|rank| (rank, entry))
                    })
                    .collect();
                ranked.sort_unstable_by(|(rank_a, a), (rank_b, b)| {
                    rank_a
                        .cmp(rank_b)
                        .then_with(|| a.id.cmp(&b.id))
                        .then_with(|| b.footprint.revision.cmp(&a.footprint.revision))
                        .then_with(|| {
                            a.catalog
                                .map(|(index, _)| index)
                                .cmp(&b.catalog.map(|(index, _)| index))
                        })
                });
                let exact_catalogs: BTreeSet<_> = ranked
                    .iter()
                    .take_while(|(rank, _)| *rank == 0)
                    .filter_map(|(_, entry)| entry.catalog.map(|(index, _)| index))
                    .collect();
                let parts: Vec<_> = ranked
                    .into_iter()
                    .take(limit)
                    .map(|(_, entry)| entry.reply(self, legacy))
                    .collect();
                let mut result = json!({"query":query,"parts":parts});
                if exact_catalogs.len() > 1 {
                    result["ambiguous"] = json!(true);
                    result["matching_catalogs"] = json!(exact_catalogs);
                }
                result
            })
            .collect();
        Ok(json!({"results":results}))
    }

    fn filter(&self, entry: &Entry<'_>) -> bool {
        let metadata = entry.part.map(|part| &part.metadata);
        (!self.active_only
            || metadata.is_none_or(|data| data.lifecycle == crate::library::Lifecycle::Active))
            && self
                .package
                .as_ref()
                .is_none_or(|package| entry.package().eq_ignore_ascii_case(package))
            && self.verification.is_none_or(|state| {
                state == metadata.map_or(Verification::Unverified, |data| data.verification)
            })
            && self.electrical.iter().all(|(key, value)| {
                metadata
                    .and_then(|data| data.electrical.get(key))
                    .is_some_and(|stored| stored.eq_ignore_ascii_case(value))
            })
            && self.minimum_ratings.iter().all(|(key, minimum)| {
                metadata
                    .and_then(|data| data.ratings.get(key))
                    .is_some_and(|rating| {
                        rating.unit == minimum.unit && rating.value >= minimum.value
                    })
            })
    }

    pub(crate) fn legacy(
        board: &Board,
        catalogs: &[(usize, Catalog)],
        query: String,
    ) -> Result<Value> {
        let batch = Self {
            queries: vec![query],
            limit: Some(MAX_RESULTS),
            exact: false,
            active_only: false,
            package: None,
            electrical: BTreeMap::new(),
            minimum_ratings: BTreeMap::new(),
            verification: None,
            pins: true,
            source: true,
            assets: false,
        };
        let mut result = batch.run(board, catalogs, true)?["results"][0].take();
        result
            .as_object_mut()
            .expect("search result object")
            .remove("query");
        Ok(result)
    }
}
