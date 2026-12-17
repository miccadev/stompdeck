// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — user-bank comparison
// Copyright (C) 2026 Micca Dev
//
// Compares two presets by their audible content. Before a restore the editor uses this to
// find the user-bank slots whose preset in the backup file differs from the one on the unit,
// so only those slots are written.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Compares presets by content, for backup and restore.
//!
//! Every store bumps `FACTMODIFY`, so it counts as metadata, not content. A store also saves the
//! live pedal position into the values the `treadle` and `altTreadle` controllers drive. Comparing
//! those would flag unchanged presets, so they are left out too.

use serde_json::{Map, Value};

use crate::model::{DevicePreset, resolve_link};

/// Controllers whose target value follows a physical pedal.
const PEDALS: [&str; 2] = ["treadle", "altTreadle"];

/// The values the pedal controllers drive, as paths from the preset root. A `treadle` link of
/// `../../fxc/0/fx/PEDAL` gives `["fxc", "0", "fx", "PEDAL"]`.
fn pedal_targets(root: &Map<String, Value>) -> Vec<Vec<String>> {
    let Some(ctrls) = root.get("ctrls").and_then(Value::as_object) else { return Vec::new() };
    PEDALS
        .iter()
        .filter_map(|c| {
            let link = ctrls.get(*c)?.get("LNK")?.as_str().filter(|l| !l.is_empty())?;
            let target = resolve_link(c, link)?;
            let rel = target.strip_prefix("preset/")?;
            Some(rel.split('/').map(str::to_owned).collect())
        })
        .collect()
}

fn remove_path(v: &mut Value, path: &[String]) {
    match path {
        [] => {}
        [last] => {
            if let Some(o) = v.as_object_mut() {
                o.remove(last);
            }
        }
        [head, rest @ ..] => {
            if let Some(next) = v.get_mut(head.as_str()) {
                remove_path(next, rest);
            }
        }
    }
}

/// The preset with metadata and pedal-driven values removed.
fn content(p: &DevicePreset) -> Value {
    let root = p.as_object();
    let mut v = Value::Object(root.clone());
    if let Some(o) = v.as_object_mut() {
        o.remove("FACTMODIFY");
    }
    for t in pedal_targets(root) {
        remove_path(&mut v, &t);
    }
    v
}

/// True if storing `a` over `b`, or the other way round, would change nothing audible.
pub fn same_content(a: &DevicePreset, b: &DevicePreset) -> bool {
    content(a) == content(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn p(v: Value) -> DevicePreset {
        DevicePreset::from_value(v).unwrap()
    }

    fn base() -> Value {
        json!({
            "name": "Fixture C", "PRS LEVL": 80, "FACTMODIFY": 0,
            "fxc": {
                "0": {"ENABLE": 1, "fx": {"name": "wah.CRY WAH", "WAH LEVL": 6, "PEDAL": 0}},
                "1": {"ENABLE": 1, "VOLUME": 99}
            },
            "ctrls": {
                "altTreadle": {"LNK": "../../fxc/0/fx/PEDAL"},
                "treadle": {"LNK": "../../fxc/1/VOLUME", "MIN": 0, "MAX": 99}
            }
        })
    }

    #[test]
    fn ignores_factmodify_and_pedal_values() {
        let mut b = base();
        b["FACTMODIFY"] = json!(4);
        b["fxc"]["0"]["fx"]["PEDAL"] = json!(99);
        b["fxc"]["1"]["VOLUME"] = json!(12);
        assert!(same_content(&p(base()), &p(b)));
    }

    #[test]
    fn sees_real_changes() {
        let mut b = base();
        b["fxc"]["0"]["fx"]["WAH LEVL"] = json!(7);
        assert!(!same_content(&p(base()), &p(b)));
        let mut c = base();
        c["name"] = json!("Fixture Renamed");
        assert!(!same_content(&p(base()), &p(c)));
        // An unlinked pedal makes its old target a normal value again.
        let mut d = base();
        d["ctrls"]["altTreadle"] = json!({});
        d["fxc"]["0"]["fx"]["PEDAL"] = json!(99);
        assert!(!same_content(&p(base()), &p(d)));
    }
}
