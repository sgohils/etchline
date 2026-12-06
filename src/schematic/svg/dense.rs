use super::{Bounds, Endpoint, Pose, Sheet, draw_symbol, supply};
use crate::model::Point;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

/// Pack connected groups into rows when the sheet has several multi-pin blocks.
pub(super) fn arrange(sheet: &mut Sheet<'_>, nets: &BTreeMap<String, Vec<Endpoint>>) -> bool {
    let anchors: BTreeSet<_> = sheet
        .symbols
        .iter()
        .enumerate()
        .filter_map(|(i, symbol)| (symbol.definition.pins.len() > 2).then_some(i))
        .collect();
    if anchors.len() < 2 {
        return false;
    }
    let primary = *anchors
        .iter()
        .min_by_key(|&&i| {
            let component = &sheet.symbols[i];
            (
                Reverse(component.definition.pins.len()),
                component.reference,
            )
        })
        .expect("at least two blocks");
    let mut groups: BTreeMap<usize, Vec<usize>> = anchors.iter().map(|&i| (i, vec![i])).collect();
    let signal_nets: Vec<_> = nets
        .iter()
        .filter(|(net, pins)| pins.len() <= 8 && !supply(net))
        .map(|(_, pins)| {
            let blocks: BTreeSet<_> = pins
                .iter()
                .map(|pin| pin.symbol)
                .filter(|a| anchors.contains(a))
                .collect();
            (pins, blocks)
        })
        .collect();
    for i in (0..sheet.symbols.len()).filter(|i| !anchors.contains(i)) {
        let mut affinity = BTreeMap::<usize, usize>::new();
        for (pins, blocks) in &signal_nets {
            if pins.iter().any(|pin| pin.symbol == i) {
                for &anchor in blocks {
                    *affinity.entry(anchor).or_default() += 9 - pins.len();
                }
            }
        }
        let related = affinity
            .into_iter()
            .min_by_key(|&(anchor, weight)| {
                (
                    Reverse(weight),
                    anchor == primary,
                    sheet.symbols[anchor].reference,
                )
            })
            .map_or(primary, |(anchor, _)| anchor);
        groups.get_mut(&related).expect("anchor group").push(i);
    }

    let mut ordered: Vec<_> = groups.into_iter().collect();
    ordered.sort_by_key(|(anchor, _)| (*anchor != primary, sheet.symbols[*anchor].reference));
    let mut cursor = [0, 0];
    let mut row_height = 0;
    for (anchor, group) in ordered {
        let mut group_poses = Vec::new();
        let mut size: Point = [0, 0];
        let mut parts = group.as_slice();
        // Give the primary block its own column so its pins remain easy to scan.
        while !parts.is_empty() {
            let length = if anchor == primary && group_poses.is_empty() {
                1
            } else {
                4
            };
            let (column, remaining) = parts.split_at(parts.len().min(length));
            parts = remaining;
            let (mut y, mut width) = (0, 0);
            for &index in column {
                let symbol = &sheet.symbols[index];
                let pose = Pose {
                    at: [0, 0],
                    rotation: 0,
                };
                let Bounds { min, max } =
                    draw_symbol(sheet, symbol, pose, true, &BTreeSet::new()).bounds;
                group_poses.push((index, [size[0] - min[0], y - min[1]]));
                width = width.max(max[0] - min[0]);
                y += max[1] - min[1] + 20;
            }
            size[0] += width + 36;
            size[1] = size[1].max(y - 20);
        }
        if cursor[0] != 0 && cursor[0] + size[0] > 1360 {
            cursor = [0, cursor[1] + row_height + 42];
            row_height = 0;
        }
        for (index, at) in group_poses {
            let at = [at[0] + cursor[0], at[1] + cursor[1]];
            sheet.layout.insert(
                sheet.symbols[index].reference.into(),
                Pose { at, rotation: 0 },
            );
        }
        cursor[0] += size[0] + 24;
        row_height = row_height.max(size[1]);
    }
    true
}
