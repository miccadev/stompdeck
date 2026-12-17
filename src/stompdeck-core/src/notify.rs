// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — notifications from the unit
// Copyright (C) 2026 Micca Dev
//
// Works out what the editor should do with each message the unit sends on its own, such as a
// turned knob or a preset loaded on the unit, and applies single value changes to a preset.
// Nothing here sends anything to the unit.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Notifications from the unit.
//!
//! The messages the unit sends on its own once the handshake has subscribed.
//!
//! | message | meaning |
//! |---|---|
//! | `np preset/fxc/N/fx/<PARAM> <int>` | parameter of an effect or amp block |
//! | `np preset/fxc/N/<PARAM> <int>` | parameter of a fixed block such as the EQ |
//! | `np preset/fxc/N/ENABLE 0\|1` | block switched by a footswitch in stomp mode or the editor |
//! | `np preset/fxc/N/fx/name "<wire>"` | model changed on the unit |
//! | `np preset/PRS LEVL <int>` | preset level |
//! | `np system/<KEY> <int>` | device setting such as `MASTERVOL` or `MODE` |
//! | `cm banks/<bank>/N "preset"` | the unit loaded that preset into its edit buffer |
//! | `cm preset "banks/user/N"` | the unit stored its edit buffer into user slot N |
//!
//! The expression pedal sends nothing while it moves. It only changes the value it is linked to,
//! which the client's watch reads. Its toe switch sends the `ENABLE` of the block it turns on or
//! off, but not every time, so the editor reads that value as well.

use serde_json::Value;

use crate::model::DevicePreset;

/// What the editor does with one notification.
#[derive(Debug, Clone, PartialEq)]
pub enum UnitChange {
    /// One value of the edit buffer. `path` is relative to the preset root, such as
    /// `fxc/4/fx/RVB LEVL` or `PRS LEVL`.
    Value { path: String, value: Value },
    /// A device setting, with `key` stripped of the `system/` prefix.
    System { key: String, value: Value },
    /// The unit loaded `banks/<bank>/<slot>` into its edit buffer.
    Loaded { bank: String, slot: usize },
    /// The unit stored its edit buffer into user slot `slot`.
    Stored { slot: usize },
    /// A stored preset changed on the unit, not the edit buffer.
    Slot { bank: String, slot: usize },
    /// The edit buffer changed by more than one plain value, such as a new model or chain. Read it
    /// again. The text names the reason.
    Reread(&'static str),
    /// Nothing the editor shows.
    Ignore,
}

/// A block's `name` is its model, and its parameter set changes with it. `path` is relative to
/// the preset root, where the preset's own `name` is a plain value.
fn is_model_name(path: &str) -> bool {
    path != "name" && path.ends_with("/name")
}

/// Whether both values are numbers, both strings or both booleans.
fn same_kind(a: &Value, b: &Value) -> bool {
    (a.is_number() && b.is_number()) || (a.is_string() && b.is_string()) || (a.is_boolean() && b.is_boolean())
}

/// Splits `banks/<bank>/<n>`, with anything after it, into the bank and the slot number.
pub fn bank_slot(path: &str) -> Option<(&str, usize)> {
    let mut it = path.strip_prefix("banks/")?.split('/');
    let bank = it.next()?;
    let n = it.next()?.parse().ok()?;
    Some((bank, n))
}

/// Sorts one notification, given its `op`, `path` and `value` as received.
pub fn classify(op: &str, path: &str, value: Option<&Value>) -> UnitChange {
    match op {
        "np" => {
            let Some(value) = value else { return UnitChange::Ignore };
            if let Some(key) = path.strip_prefix("system/") {
                return UnitChange::System { key: key.into(), value: value.clone() };
            }
            if let Some(rel) = path.strip_prefix("preset/") {
                if value.is_object() || value.is_array() {
                    return UnitChange::Reread("structure");
                }
                if is_model_name(rel) {
                    return UnitChange::Reread("model");
                }
                return UnitChange::Value { path: rel.into(), value: value.clone() };
            }
            if path == "preset" {
                return UnitChange::Reread("preset");
            }
            match bank_slot(path) {
                Some((bank, slot)) => UnitChange::Slot { bank: bank.into(), slot },
                None => UnitChange::Ignore,
            }
        }
        "cm" => {
            let to = value.and_then(Value::as_str).unwrap_or_default();
            if to == "preset"
                && let Some((bank, slot)) = bank_slot(path)
            {
                return UnitChange::Loaded { bank: bank.into(), slot };
            }
            if path == "preset"
                && let Some(("user", slot)) = bank_slot(to)
            {
                return UnitChange::Stored { slot };
            }
            if path.starts_with("preset") || to.starts_with("preset") {
                return UnitChange::Reread("move");
            }
            match bank_slot(to).or_else(|| bank_slot(path)) {
                Some((bank, slot)) => UnitChange::Slot { bank: bank.into(), slot },
                None => UnitChange::Ignore,
            }
        }
        // Deleted, added or reordered components, `rsync` and any op not known yet.
        _ => {
            if path.is_empty() || path.starts_with("preset") {
                return UnitChange::Reread("structure");
            }
            match bank_slot(path) {
                Some((bank, slot)) => UnitChange::Slot { bank: bank.into(), slot },
                None => UnitChange::Ignore,
            }
        }
    }
}

/// Result of [`apply_value`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    /// The value was set.
    Changed,
    /// The preset already had this value.
    Same,
    /// The path does not exist in the preset or the value has another type. The editor's copy is
    /// out of step with the unit, so read it again.
    Missing,
}

/// Sets the existing leaf at `path` to `value`. The path is relative to the preset root and
/// separated by `/`. A key is never added, so a path the preset lacks gives [`Applied::Missing`].
pub fn apply_value(preset: &mut DevicePreset, path: &str, value: &Value) -> Applied {
    let mut segs = path.split('/');
    let Some(first) = segs.next() else { return Applied::Missing };
    let mut cur = match preset.root_mut().get_mut(first) {
        Some(v) => v,
        None => return Applied::Missing,
    };
    for s in segs {
        cur = match cur.as_object_mut().and_then(|o| o.get_mut(s)) {
            Some(v) => v,
            None => return Applied::Missing,
        };
    }
    if !same_kind(cur, value) {
        return Applied::Missing;
    }
    if cur == value {
        return Applied::Same;
    }
    *cur = value.clone();
    Applied::Changed
}

/// Reads the leaf at `path`, given as for [`apply_value`].
pub fn value_at<'a>(preset: &'a DevicePreset, path: &str) -> Option<&'a Value> {
    let mut segs = path.split('/');
    let mut cur = preset.as_object().get(segs.next()?)?;
    for s in segs {
        cur = cur.as_object()?.get(s)?;
    }
    Some(cur)
}

/// One value that differs between two presets of the same shape, as [`leaf_changes`] lists them.
#[derive(Debug, Clone, PartialEq)]
pub struct LeafChange {
    /// Relative to the preset root, as for [`apply_value`].
    pub path: String,
    /// The value in the first preset.
    pub old: Value,
    /// The value in the second preset.
    pub new: Value,
}

/// Every leaf value that differs between `old` and `new`, with its path from the preset root.
/// `None` when the two differ in shape, such as a key or object on one side only, a value of
/// another kind, a changed list or another model in a block. Then only the whole preset will do.
pub fn leaf_changes(old: &DevicePreset, new: &DevicePreset) -> Option<Vec<LeafChange>> {
    let mut out = Vec::new();
    diff_objects(old.as_object(), new.as_object(), "", &mut out)?;
    Some(out)
}

fn diff_objects(
    a: &serde_json::Map<String, Value>,
    b: &serde_json::Map<String, Value>,
    prefix: &str,
    out: &mut Vec<LeafChange>,
) -> Option<()> {
    if a.len() != b.len() || a.keys().any(|k| !b.contains_key(k)) {
        return None;
    }
    for (k, av) in a {
        let bv = &b[k];
        let path = if prefix.is_empty() { k.clone() } else { format!("{prefix}/{k}") };
        match (av, bv) {
            (Value::Object(x), Value::Object(y)) => diff_objects(x, y, &path, out)?,
            _ if av == bv => {}
            (Value::Object(_) | Value::Array(_), _) | (_, Value::Object(_) | Value::Array(_)) => return None,
            _ => {
                if !same_kind(av, bv) || is_model_name(&path) {
                    return None;
                }
                out.push(LeafChange { path, old: av.clone(), new: bv.clone() });
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn preset() -> DevicePreset {
        DevicePreset::from_value(json!({
            "name": "T", "PRS LEVL": 80,
            "fxc": {
                "3": {"name": "eq.EQ", "ENABLE": 1, "LOW LEVL": 12},
                "4": {"ENABLE": 1, "fx": {"name": "rvb.LEX HALL", "RVB LEVL": 30}}
            },
            "ctrls": {"treadle": {"LNK": "../../fxc/3/LOW LEVL", "MIN": 0, "MAX": 99}}
        }))
        .unwrap()
    }

    #[test]
    fn classify_np() {
        let c = |p: &str, v: Value| classify("np", p, Some(&v));
        assert_eq!(
            c("preset/fxc/4/fx/RVB LEVL", json!(36)),
            UnitChange::Value { path: "fxc/4/fx/RVB LEVL".into(), value: json!(36) }
        );
        assert_eq!(
            c("preset/name", json!("X")),
            UnitChange::Value { path: "name".into(), value: json!("X") }
        );
        assert_eq!(c("preset/fxc/4/fx/name", json!("rvb.EMTPLATE")), UnitChange::Reread("model"));
        assert_eq!(c("preset/fxc/4/name", json!("eq.EQ")), UnitChange::Reread("model"));
        assert_eq!(c("preset/fxc", json!({})), UnitChange::Reread("structure"));
        assert_eq!(c("preset", json!(1)), UnitChange::Reread("preset"));
        assert_eq!(
            c("system/FSWMODE", json!(0)),
            UnitChange::System { key: "FSWMODE".into(), value: json!(0) }
        );
        assert_eq!(c("banks/user/3/name", json!("A")), UnitChange::Slot { bank: "user".into(), slot: 3 });
        assert_eq!(c("other", json!(1)), UnitChange::Ignore);
        assert_eq!(classify("np", "preset/PRS LEVL", None), UnitChange::Ignore);
    }

    #[test]
    fn classify_cm_and_structure() {
        let cm = |p: &str, v: &str| classify("cm", p, Some(&json!(v)));
        assert_eq!(cm("banks/user/1", "preset"), UnitChange::Loaded { bank: "user".into(), slot: 1 });
        assert_eq!(cm("banks/factory/98", "preset"), UnitChange::Loaded { bank: "factory".into(), slot: 98 });
        assert_eq!(cm("preset", "banks/user/4"), UnitChange::Stored { slot: 4 });
        assert_eq!(cm("preset/fxc/1", "preset/fxc/2"), UnitChange::Reread("move"));
        assert_eq!(cm("banks/user/1", "banks/user/2"), UnitChange::Slot { bank: "user".into(), slot: 2 });
        assert_eq!(classify("nsc", "preset/fxc", None), UnitChange::Reread("structure"));
        assert_eq!(classify("ndc", "preset/fxc/2", None), UnitChange::Reread("structure"));
        assert_eq!(classify("rsync", "", None), UnitChange::Reread("structure"));
        assert_eq!(classify("ndc", "banks/user/7", None), UnitChange::Slot { bank: "user".into(), slot: 7 });
        assert_eq!(classify("nac", "elsewhere", None), UnitChange::Ignore);
    }

    #[test]
    fn apply_sets_only_existing_leaves() {
        let mut p = preset();
        assert_eq!(apply_value(&mut p, "fxc/4/fx/RVB LEVL", &json!(36)), Applied::Changed);
        assert_eq!(value_at(&p, "fxc/4/fx/RVB LEVL"), Some(&json!(36)));
        assert_eq!(apply_value(&mut p, "fxc/4/fx/RVB LEVL", &json!(36)), Applied::Same);
        assert_eq!(apply_value(&mut p, "fxc/3/LOW LEVL", &json!(5)), Applied::Changed);
        assert_eq!(apply_value(&mut p, "PRS LEVL", &json!(91)), Applied::Changed);
        assert_eq!(apply_value(&mut p, "ctrls/treadle/MAX", &json!(70)), Applied::Changed);
        assert_eq!(apply_value(&mut p, "fxc/4/ENABLE", &json!(0)), Applied::Changed);
        let before = p.clone();
        assert_eq!(apply_value(&mut p, "fxc/9/ENABLE", &json!(0)), Applied::Missing);
        assert_eq!(apply_value(&mut p, "fxc/4/fx/GAIN", &json!(1)), Applied::Missing);
        assert_eq!(apply_value(&mut p, "fxc/4/fx/RVB LEVL", &json!("x")), Applied::Missing);
        assert_eq!(apply_value(&mut p, "fxc/4/fx", &json!(1)), Applied::Missing);
        assert_eq!(p, before, "nothing added or changed by a missing path");
    }

    #[test]
    fn leaf_changes_lists_values_and_refuses_another_shape() {
        let a = preset();
        assert_eq!(leaf_changes(&a, &a), Some(vec![]));
        let mut b = a.clone();
        apply_value(&mut b, "fxc/4/fx/RVB LEVL", &json!(36));
        apply_value(&mut b, "PRS LEVL", &json!(70));
        apply_value(&mut b, "ctrls/treadle/LNK", &json!("../../fxc/4/fx/RVB LEVL"));
        apply_value(&mut b, "name", &json!("Renamed"));
        let mut got = leaf_changes(&a, &b).unwrap();
        got.sort_by(|x, y| x.path.cmp(&y.path));
        let want = |p: &str, o: Value, n: Value| LeafChange { path: p.into(), old: o, new: n };
        assert_eq!(
            got,
            vec![
                want("PRS LEVL", json!(80), json!(70)),
                want("ctrls/treadle/LNK", json!("../../fxc/3/LOW LEVL"), json!("../../fxc/4/fx/RVB LEVL")),
                want("fxc/4/fx/RVB LEVL", json!(30), json!(36)),
                want("name", json!("T"), json!("Renamed")),
            ]
        );
        // Another model, a block more or less or a value of another kind changes the shape.
        let shape = |f: &dyn Fn(&mut Value)| {
            let mut v = a.to_value();
            f(&mut v);
            leaf_changes(&a, &DevicePreset::from_value(v).unwrap())
        };
        assert_eq!(shape(&|v| v["fxc"]["4"]["fx"]["name"] = json!("rvb.EMTPLATE")), None);
        assert_eq!(shape(&|v| v["fxc"]["3"]["name"] = json!("eq.OTHER")), None);
        assert_eq!(
            shape(&|v| {
                v["fxc"].as_object_mut().unwrap().remove("3");
            }),
            None
        );
        assert_eq!(shape(&|v| v["fxc"]["4"]["fx"]["DECAY"] = json!(5)), None);
        assert_eq!(shape(&|v| v["PRS LEVL"] = json!("80")), None);
        assert_eq!(shape(&|v| v["fxc"]["3"]["LOW LEVL"] = json!({"x": 1})), None);
    }
}
