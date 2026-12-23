//! Deterministic prerequisite ordering and cycle witnesses.

use crate::model::Result;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct DependencyOrder<'a> {
    pub(crate) ready_order: Vec<&'a str>,
    pub(crate) blocked: BTreeSet<&'a str>,
    pub(crate) cycle: Vec<&'a str>,
}

pub(crate) fn dependency_order(
    dependencies: &BTreeMap<String, BTreeSet<String>>,
) -> Result<DependencyOrder<'_>> {
    let mut counts = BTreeMap::new();
    let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (rail, prerequisites) in dependencies {
        counts.insert(rail.as_str(), prerequisites.len());
        for prerequisite in prerequisites {
            dependents.entry(prerequisite).or_default().push(rail);
        }
    }
    let mut ready: BTreeSet<_> = counts
        .iter()
        .filter_map(|(&rail, &count)| (count == 0).then_some(rail))
        .collect();
    let mut ready_order = Vec::new();
    while let Some(rail) = ready.pop_first() {
        ready_order.push(rail);
        for dependent in dependents.get(rail).into_iter().flatten() {
            let count = counts
                .get_mut(dependent)
                .expect("dependent came from the graph");
            *count -= 1;
            if *count == 0 {
                ready.insert(dependent);
            }
        }
    }

    let blocked: BTreeSet<_> = counts
        .into_iter()
        .filter_map(|(rail, count)| (count != 0).then_some(rail))
        .collect();
    let mut cycle = Vec::new();
    if let Some(&start) = blocked.first() {
        let mut rail = start;
        let mut path = Vec::new();
        let mut positions = BTreeMap::new();
        loop {
            if let Some(&index) = positions.get(rail) {
                cycle.extend_from_slice(&path[index..]);
                break;
            }
            positions.insert(rail, path.len());
            path.push(rail);
            rail = dependencies[rail]
                .iter()
                .find(|prerequisite| blocked.contains(prerequisite.as_str()))
                .ok_or("blocked node has no blocked prerequisite")?;
        }
    }
    Ok(DependencyOrder {
        ready_order,
        blocked,
        cycle,
    })
}
