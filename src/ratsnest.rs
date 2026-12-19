use crate::geometry::{Connectivity, Item, items};
use crate::model::{Board, Point};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(PartialEq, Eq, Serialize)]
pub(crate) struct Link<'a> {
    pub from: &'a str,
    pub to: &'a str,
    pub from_um: Point,
    pub to_um: Point,
    pub estimated_length_um: u32,
}

#[derive(PartialEq, Eq, Serialize)]
pub(crate) struct Net<'a> {
    pub groups: Vec<Vec<&'a str>>,
    pub missing_pads: Vec<&'a str>,
    pub links: Vec<Link<'a>>,
    pub estimated_remaining_um: u64,
    pub estimated_placement_um: u64,
}

pub(crate) struct Ratsnest<'a> {
    board: &'a Board,
    items: Vec<Item<'a>>,
    connectivity: Connectivity,
}

impl<'a> Ratsnest<'a> {
    pub fn new(board: &'a Board) -> Self {
        let items = items(board);
        let fills = crate::pour::FillSnapshot::evaluate(board, &items);
        let connectivity = Connectivity::with_fill(&items, fills.primary());
        Self {
            board,
            items,
            connectivity,
        }
    }

    pub fn nets(&self) -> BTreeMap<&str, Net<'_>> {
        self.board
            .nets
            .keys()
            .map(|net| (net.as_str(), self.net(net)))
            .collect()
    }

    pub fn net(&self, net: &str) -> Net<'_> {
        let pads = &self.board.nets[net];
        let mut groups: Vec<_> = self
            .connectivity
            .pad_groups(&self.items, pads)
            .into_values()
            .collect();
        groups.sort_unstable();
        let placed: Vec<_> = groups.iter().flatten().map(|&index| vec![index]).collect();
        let links = self.tree(&groups);
        Net {
            groups: groups
                .iter()
                .map(|group| {
                    group
                        .iter()
                        .map(|&index| self.items[index].id.as_str())
                        .collect()
                })
                .collect(),
            missing_pads: self
                .board
                .unavailable_pads(pads)
                .map(String::as_str)
                .collect(),
            estimated_remaining_um: length(&links),
            estimated_placement_um: length(&self.tree(&placed)),
            links,
        }
    }

    // Prim's algorithm on pad groups. Distances and ties use integer geometry and
    // stable item order. Anchor each endpoint at its pad center.
    fn tree(&self, groups: &[Vec<usize>]) -> Vec<Link<'_>> {
        let mut links = Vec::new();
        let mut best = vec![None; groups.len()];
        let mut joined = vec![false; groups.len()];
        let mut current = 0;
        for _ in 1..groups.len() {
            joined[current] = true;
            for (group, target) in groups.iter().enumerate().filter(|(i, _)| !joined[*i]) {
                for &from in &groups[current] {
                    for &to in target {
                        let candidate = (
                            estimate(self.center(from), self.center(to)),
                            from.min(to),
                            from.max(to),
                        );
                        if best[group].is_none_or(|prior| candidate < prior) {
                            best[group] = Some(candidate);
                        }
                    }
                }
            }
            let ((estimated_length_um, from, to), group) = best
                .iter()
                .enumerate()
                .filter(|(i, _)| !joined[*i])
                .filter_map(|(i, edge)| Some(((*edge)?, i)))
                .min()
                .expect("placed groups have pads");
            links.push(Link {
                from: &self.items[from].id,
                to: &self.items[to].id,
                from_um: self.center(from),
                to_um: self.center(to),
                estimated_length_um,
            });
            current = group;
        }
        links
    }

    fn center(&self, index: usize) -> Point {
        let copper = self.items[index].copper;
        std::array::from_fn(|axis| (copper.a[axis] + copper.b[axis]) / 2)
    }
}

fn length(links: &[Link<'_>]) -> u64 {
    links
        .iter()
        .map(|link| u64::from(link.estimated_length_um))
        .sum()
}

fn estimate(a: Point, b: Point) -> u32 {
    let (x, y) = (a[0].abs_diff(b[0]), a[1].abs_diff(b[1]));
    x.max(y) + x.min(y) * 414 / 1000
}

#[derive(Serialize)]
pub(crate) struct Metrics {
    pub connections: usize,
    pub affected_nets: Vec<String>,
    pub missing_pad_nets: Vec<String>,
    pub estimated_remaining_um: u64,
    pub estimated_placement_um: u64,
}

pub(crate) fn metrics(nets: &BTreeMap<&str, Net<'_>>) -> Metrics {
    Metrics {
        connections: nets.values().map(|net| net.links.len()).sum(),
        affected_nets: nets
            .iter()
            .filter(|(_, net)| !net.links.is_empty())
            .map(|(&id, _)| id.into())
            .collect(),
        missing_pad_nets: nets
            .iter()
            .filter(|(_, net)| !net.missing_pads.is_empty())
            .map(|(&id, _)| id.into())
            .collect(),
        estimated_remaining_um: nets.values().map(|net| net.estimated_remaining_um).sum(),
        estimated_placement_um: nets.values().map(|net| net.estimated_placement_um).sum(),
    }
}
