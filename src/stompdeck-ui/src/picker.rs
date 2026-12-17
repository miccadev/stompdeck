// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — picker contents
// Copyright (C) 2026 Micca Dev
//
// Decides which models or cabinets a picker offers for a slot, groups them for the filter
// chips and filters them by search. The picker windows do the drawing.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! A cabinet picker lists only the cabinets the amp allows, which is none for an acoustic amp. A
//! model picker lists only the models of the slot's block. Incompatible items never appear, not
//! even in a search.

use stompdeck_core::model::Catalog;

use crate::gear::{self, compat};

/// One card of a picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickItem {
    /// Wire name such as `dly.TAPE`, or the cabinet index as text.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Filter-chip group such as "Tweed" or "2x12". Empty for none.
    pub group: String,
    /// Number of controls on the model. Always 0 for a cabinet.
    pub controls: usize,
}

/// Chip label for each amp era, in chip order.
const ERAS: [(&str, &str); 9] = [
    ("tweed", "Tweed"),
    ("black", "Black"),
    ("plexi", "Plexi"),
    ("chime", "Chime"),
    ("modern", "Modern"),
    ("house", "In-house"),
    ("solid", "Solid-state"),
    ("acoustic", "Acoustic · Direct"),
    ("direct", "Acoustic · Direct"),
];
/// Chip label for each cabinet speaker layout, in chip order.
const CFGS: [(&str, &str); 8] = [
    ("1x8", "1x8"),
    ("1x12", "1x12"),
    ("2x12", "2x12"),
    ("2x15", "2x15"),
    ("4x10", "4x10"),
    ("4x12", "4x12"),
    ("digi", "Special"),
    ("direct", "Special"),
];
/// Chip label for each drive tag of `assets/gear/effects.json`, in chip order.
const DRIVES: [(&str, &str); 3] = [("DRIVE", "Overdrive"), ("DIST", "Distortion"), ("FUZZ", "Fuzz")];

fn lookup(table: &[(&str, &str)], key: &str) -> (usize, String) {
    table
        .iter()
        .position(|(k, _)| *k == key)
        .map_or((table.len(), String::new()), |i| (i, table[i].1.to_owned()))
}

/// The cabinets amp `amp_wire` allows, grouped by speaker layout.
pub fn cabinet_items(amp_wire: &str) -> Vec<PickItem> {
    let mut v: Vec<(usize, PickItem)> = compat::allowed_cabinets(amp_wire)
        .iter()
        .map(|&i| {
            let cfg = gear::cab_by_index(i).map(|c| c.cfg.clone()).unwrap_or_default();
            let (rank, group) = lookup(&CFGS, &cfg);
            let name = compat::cabinet_name(i).unwrap_or("?").to_owned();
            (rank, PickItem { id: i.to_string(), name, group, controls: 0 })
        })
        .collect();
    v.sort_by_key(|(rank, _)| *rank); // stable, so index order holds inside a group
    v.into_iter().map(|(_, it)| it).collect()
}

/// The models of catalogue block `block`, in catalogue order and grouped for the chips.
pub fn model_items(cat: &Catalog, block: &str) -> Vec<PickItem> {
    let mut sub_order: Vec<String> = Vec::new();
    let mut v: Vec<(usize, PickItem)> = compat::models_for_block(block)
        .iter()
        .filter_map(|m| {
            let (_, def) = cat.model_by_wire_name(&m.wire)?;
            let (rank, group) = match block {
                "amp" => {
                    lookup(&ERAS, &gear::amp_by_wire(&m.wire).map(|a| a.era.clone()).unwrap_or_default())
                }
                "distortion" => {
                    lookup(&DRIVES, &gear::effect_by_wire(&m.wire).map(|e| e.tag.clone()).unwrap_or_default())
                }
                _ => {
                    let sub = gear::effect_by_wire(&m.wire).and_then(|e| e.sub.clone()).unwrap_or_default();
                    let rank = sub_order.iter().position(|s| *s == sub).unwrap_or_else(|| {
                        sub_order.push(sub.clone());
                        sub_order.len() - 1
                    });
                    (rank, sub)
                }
            };
            let controls =
                def.params.iter().filter(|p| p.address != "ENABLE" && p.address != "CABINET").count();
            Some((rank, PickItem { id: m.wire.clone(), name: def.display_name.clone(), group, controls }))
        })
        .collect();
    v.sort_by_key(|(rank, _)| *rank);
    v.into_iter().map(|(_, it)| it).collect()
}

/// The distinct chip groups in item order. Items without a group add none.
pub fn groups(items: &[PickItem]) -> Vec<String> {
    let mut g: Vec<String> = Vec::new();
    for it in items {
        if !it.group.is_empty() && !g.contains(&it.group) {
            g.push(it.group.clone());
        }
    }
    g
}

/// The items to show. A search runs over every item whatever chip is active. Without a search,
/// the chip filters.
pub fn filter<'a>(items: &'a [PickItem], search: &str, group: Option<&str>) -> Vec<&'a PickItem> {
    let q = search.trim().to_lowercase();
    items
        .iter()
        .filter(|i| {
            if q.is_empty() { group.is_none_or(|g| i.group == g) } else { i.name.to_lowercase().contains(&q) }
        })
        .collect()
}

/// Title of the cabinet picker, naming the amp and its default cabinet.
pub fn cabinet_title(amp_name: &str, amp_wire: &str) -> String {
    match compat::default_cabinet(amp_wire).and_then(compat::cabinet_name) {
        Some(d) => format!("Cabinet for {amp_name} · default {d}"),
        None => format!("Cabinet for {amp_name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Catalog {
        Catalog::shipped()
    }

    #[test]
    fn model_pickers_offer_only_their_block() {
        let cat = catalog();
        for t in compat::compat().blocks.keys() {
            let items = model_items(&cat, t);
            let want = compat::models_for_block(t);
            assert_eq!(items.len(), want.len(), "{t}");
            for it in &items {
                assert_eq!(compat::block_of_wire(&it.id), Some(t.as_str()), "{t}: {}", it.id);
            }
        }
        // Modulation is one block, so all 7 sub-families share one picker and the chips filter.
        let m = model_items(&cat, "mod");
        assert_eq!(m.len(), 37);
        assert_eq!(groups(&m).len(), 7);
        let pitch = filter(&m, "", Some("Pitch"));
        assert!(!pitch.is_empty() && pitch.iter().all(|i| i.group == "Pitch"));
        assert_eq!(groups(&model_items(&cat, "distortion")), ["Overdrive", "Distortion", "Fuzz"]);
        let amps = model_items(&cat, "amp");
        assert_eq!(groups(&amps).first().map(String::as_str), Some("Tweed"));
        assert_eq!(groups(&amps).last().map(String::as_str), Some("Acoustic · Direct"));
        // Search runs over every item of the picker, regardless of the chip.
        let d = model_items(&cat, "distortion");
        let found = filter(&d, "fuzz", Some("Overdrive"));
        assert!(!found.is_empty() && found.iter().all(|i| i.name.to_lowercase().contains("fuzz")));
        assert!(filter(&d, "hall", None).is_empty(), "reverbs never appear in the drive picker");
    }

    #[test]
    fn cabinet_picker_lists_allowed_cabinets_only() {
        assert!(cabinet_items("amp.DREAD AC").is_empty());
        assert!(cabinet_items("amp.JUMBO AC").is_empty());
        let c = cabinet_items("amp.AC30 TB");
        assert_eq!(c.len(), 27);
        assert_eq!(groups(&c), ["1x8", "1x12", "2x12", "2x15", "4x10", "4x12", "Special"]);
        // Cabinet 18, "2x12: Bright", sits with the other 2x12s.
        let twelves: Vec<&str> = filter(&c, "", Some("2x12")).iter().map(|i| i.id.as_str()).collect();
        assert_eq!(twelves, ["5", "6", "7", "8", "18"]);
        assert_eq!(cabinet_items("amp.A DIRECT").len(), 27);
        assert_eq!(
            cabinet_title("BRITISH 30", "amp.AC30 TB"),
            "Cabinet for BRITISH 30 · default 2x12: AC British"
        );
        assert_eq!(cabinet_title("Direct", "amp.A DIRECT"), "Cabinet for Direct · default Direct");
    }
}
