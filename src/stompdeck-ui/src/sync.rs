// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — device sync planner
// Copyright (C) 2026 Micca Dev
//
// Works out which requests bring the unit's edit buffer in line with the preset open in the
// editor. Single writes and a chain reorder are used where they suffice, otherwise the whole
// preset is sent. Every outgoing preset is first cleaned of what the unit must never receive.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The planner uses three write requests. `sp <path> <value>` sets one parameter, the name, the
//! level or a controller field, and takes 150 to 300 ms. `shc preset/fxc [order]` reorders the
//! chain so that `new[i] = old[order[i]]`, and the unit re-points controller links itself.
//! `ssc "" {"preset":{…}}` replaces the whole edit buffer in about 4.4 s, so it is kept for what
//! the other two cannot express, such as a model change, added or removed blocks, or a pasted or
//! opened preset.

use serde_json::{Map, Value, json};
use stompdeck_core::model::DevicePreset;
use stompdeck_core::protocol::Request;

use crate::doc::{remap_links, with_model_body_mut};
use crate::gear::compat;

/// How to bring the unit's edit buffer in line with the document.
#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    /// Already in sync.
    Nothing,
    /// Single writes and reorders, in order.
    Ops(Vec<Request>),
    /// Send the whole preset with `ssc`.
    Full(Request),
}

/// The request that sends the whole of `doc`, cleaned by [`sanitize`].
pub fn full(doc: &DevicePreset) -> Request {
    Request::SetSubComp { path: String::new(), value: json!({ "preset": sanitize(doc).to_value() }) }
}

/// Strips from `doc` what the unit must never receive. That is CABINET on an amp without a
/// cabinet, such as the Dread and Jumbo acoustics, and ENABLE on the Volume block. Every outgoing
/// preset goes through this, whatever the edit buffer holds. The fields are removed from a copy of
/// the preset object itself, so the result is always the cleaned preset and never the original.
pub fn sanitize(doc: &DevicePreset) -> DevicePreset {
    let mut root = doc.as_object().clone();
    if let Some(fxc) = root.get_mut("fxc").and_then(Value::as_object_mut) {
        for block in fxc.values_mut().filter_map(Value::as_object_mut) {
            with_model_body_mut(block, |body| {
                let Some(w) = body.get("name").and_then(Value::as_str).map(str::to_owned) else { return };
                match compat::block_of_wire(&w) {
                    Some("amp") if compat::amp(&w).is_some() && !compat::has_cabinet(&w) => {
                        body.remove("CABINET");
                    }
                    Some("volume") => {
                        body.remove("ENABLE");
                    }
                    _ => {}
                }
            });
        }
    }
    DevicePreset::from_object(root)
}

fn wire(block: &Value) -> Option<&str> {
    block
        .get("name")
        .and_then(Value::as_str)
        .or_else(|| block.get("fx").and_then(|f| f.get("name")).and_then(Value::as_str))
}

/// The chain's blocks in numeric key order, with their `fxc` keys. Writes address a block by its
/// key, never by its place in this list, since the keys can have gaps.
fn blocks(root: &Map<String, Value>) -> (Vec<String>, Vec<Value>) {
    let Some(fxc) = root.get("fxc").and_then(Value::as_object) else { return Default::default() };
    let mut v: Vec<(i64, &String, &Value)> =
        fxc.iter().filter_map(|(k, b)| Some((k.parse().ok()?, k, b))).collect();
    v.sort_by_key(|(n, _, _)| *n);
    v.into_iter().map(|(_, k, b)| (k.clone(), b.clone())).unzip()
}

/// Whether the keys run from 0 without gaps, as they do after a chain reorder.
fn dense(keys: &[String]) -> bool {
    keys.iter().enumerate().all(|(i, k)| *k == i.to_string())
}

/// Re-points `../../fxc/<old>/…` links after a reorder, as the unit does.
fn remap_ctrls(ctrls: &mut Map<String, Value>, order: &[usize]) {
    remap_links(ctrls, |k| {
        let old = k.parse::<usize>().ok()?;
        order.iter().position(|&o| o == old).map(|new| new.to_string())
    });
}

/// The reorder that turns `old` into `new`, if both hold the same models.
fn gather_order(old: &[Value], new: &[Value]) -> Option<Vec<usize>> {
    if old.len() != new.len() {
        return None;
    }
    let mut used = vec![false; old.len()];
    let mut order = Vec::with_capacity(new.len());
    for nb in new {
        let w = wire(nb)?;
        // Prefer an identical block when a model appears twice, then any block of the same model.
        let j = (0..old.len())
            .find(|&j| !used[j] && old[j] == *nb)
            .or_else(|| (0..old.len()).find(|&j| !used[j] && wire(&old[j]) == Some(w)))?;
        used[j] = true;
        order.push(j);
    }
    Some(order)
}

/// Adds an `sp` for each scalar field of block `key` that differs. Returns `None` if `sp` cannot
/// express the change.
fn block_ops(key: &str, old: &Value, new: &Value, out: &mut Vec<Request>) -> Option<()> {
    let (o, n) = (old.as_object()?, new.as_object()?);
    if o.keys().ne(n.keys()) {
        return None;
    }
    for (k, nv) in n {
        let ov = &o[k];
        if ov == nv || k == "name" {
            continue;
        }
        if k == "fx" {
            let (of, nf) = (ov.as_object()?, nv.as_object()?);
            if of.keys().ne(nf.keys()) || of.get("name") != nf.get("name") {
                return None;
            }
            for (fk, fv) in nf {
                if of.get(fk) != Some(fv) {
                    fv.as_i64()?;
                    out.push(Request::SetProp {
                        path: format!("preset/fxc/{key}/fx/{fk}"),
                        value: fv.clone(),
                    });
                }
            }
        } else {
            nv.as_i64()?;
            out.push(Request::SetProp { path: format!("preset/fxc/{key}/{k}"), value: nv.clone() });
        }
    }
    Some(())
}

/// Plans the requests that take the unit from `device` to the cleaned `doc`.
pub fn plan(device: &DevicePreset, doc: &DevicePreset) -> Plan {
    if device == doc {
        return Plan::Nothing;
    }
    let doc = sanitize(doc);
    match small_ops(device, &doc) {
        Some(ops) if ops.is_empty() => Plan::Nothing,
        Some(ops) => Plan::Ops(ops),
        None => Plan::Full(full(&doc)),
    }
}

fn small_ops(device: &DevicePreset, doc: &DevicePreset) -> Option<Vec<Request>> {
    let (d, n) = (device.as_object(), doc.as_object());
    let mut ops = Vec::new();

    // Reorder the chain first, then compare each block's parameters with the reordered state.
    let ((old_keys, mut old), (new_keys, new)) = (blocks(d), blocks(n));
    let mut d_ctrls = d.get("ctrls").and_then(Value::as_object).cloned().unwrap_or_default();
    // With the same model at every place there is no reorder, whatever the values. A matching
    // block elsewhere must never turn a parameter change into a swap of two blocks.
    let same_places = old.len() == new.len() && old.iter().zip(&new).all(|(o, n)| wire(o) == wire(n));
    let order = if same_places { (0..old.len()).collect() } else { gather_order(&old, &new)? };
    if order.iter().enumerate().any(|(i, &j)| i != j) {
        // A reorder renumbers the keys from 0, so both sides line up only if they have no gaps.
        if !dense(&old_keys) || !dense(&new_keys) {
            return None;
        }
        ops.push(Request::ShuffleComp {
            path: "preset/fxc".into(),
            order: order.iter().map(|&j| j as i64).collect(),
        });
        old = order.iter().map(|&j| old[j].clone()).collect();
        remap_ctrls(&mut d_ctrls, &order);
    } else if old_keys != new_keys {
        return None;
    }
    for ((ob, nb), key) in old.iter().zip(&new).zip(&new_keys) {
        if ob != nb {
            block_ops(key, ob, nb, &mut ops)?;
        }
    }

    // Name and level.
    if d.get("name") != n.get("name") {
        ops.push(Request::SetProp { path: "preset/name".into(), value: n.get("name")?.clone() });
    }
    if d.get("PRS LEVL") != n.get("PRS LEVL") {
        let v = n.get("PRS LEVL")?;
        v.as_i64()?;
        ops.push(Request::SetProp { path: "preset/PRS LEVL".into(), value: v.clone() });
    }

    // Controller links, where an empty link unassigns, and integer fields.
    let empty = Map::new();
    let n_ctrls = n.get("ctrls").and_then(Value::as_object).unwrap_or(&empty);
    for (c, nv) in n_ctrls {
        let nc = nv.as_object()?;
        let oc = d_ctrls.get(c).and_then(Value::as_object).cloned().unwrap_or_default();
        if oc.get("LNK") != nc.get("LNK") {
            let lnk = nc.get("LNK").and_then(Value::as_str).unwrap_or("");
            ops.push(Request::SetProp { path: format!("preset/ctrls/{c}/LNK"), value: Value::from(lnk) });
        }
        for (f, fv) in nc {
            if f != "LNK" && oc.get(f) != Some(fv) {
                fv.as_i64()?;
                ops.push(Request::SetProp { path: format!("preset/ctrls/{c}/{f}"), value: fv.clone() });
            }
        }
        // A field present on the unit but gone from the doc can't be unset with `sp`.
        if oc.keys().any(|f| f != "LNK" && !nc.contains_key(f)) {
            return None;
        }
    }
    Some(ops)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(v: Value) -> DevicePreset {
        DevicePreset::from_value(v).unwrap()
    }

    fn base() -> Value {
        json!({
            "name": "Test", "PRS LEVL": 78, "FACTMODIFY": 0,
            "fxc": {
                "0": {"ENABLE": 0, "fx": {"name": "wah.CRY WAH", "WAH LEVL": 6, "PEDAL": 0}},
                "1": {"ENABLE": 1, "fx": {"name": "dist.SCREAMER", "DRIVE": 50}},
                "2": {"name": "eq.EQ", "ENABLE": 1, "LOW LEVL": 12},
                "3": {"name": "vol.VOLUME", "VOLUME": 99}
            },
            "ctrls": {
                "treadle": {"LNK": "../../fxc/3/VOLUME", "MIN": 0, "MAX": 99},
                "ctrlA": {"LNK": "../../fxc/1/ENABLE"},
                "lfo1": {}
            }
        })
    }

    fn sp(p: &str, v: Value) -> Request {
        Request::SetProp { path: p.into(), value: v }
    }

    /// The cleaned preset is the preset object itself. A root with one member must not be taken
    /// for a wrapper and unwrapped, which would send something other than the open preset.
    #[test]
    fn sanitize_keeps_the_preset_object_whole() {
        let Value::Object(root) = json!({"ctrls": {"treadle": {"MIN": 0, "MAX": 99}}}) else { panic!() };
        let one_member = DevicePreset::from_object(root);
        assert_eq!(sanitize(&one_member), one_member);
        let Request::SetSubComp { value, .. } = full(&one_member) else { panic!() };
        assert_eq!(value, json!({"preset": {"ctrls": {"treadle": {"MIN": 0, "MAX": 99}}}}));

        let mut v = base();
        v["fxc"]["3"]["ENABLE"] = json!(1);
        let cleaned = sanitize(&preset(v.clone()));
        v["fxc"]["3"].as_object_mut().unwrap().remove("ENABLE");
        assert_eq!(cleaned, preset(v));
    }

    #[test]
    fn identical_is_nothing() {
        assert_eq!(plan(&preset(base()), &preset(base())), Plan::Nothing);
    }

    #[test]
    fn param_name_level_ctrl_ops() {
        let mut n = base();
        n["fxc"]["1"]["fx"]["DRIVE"] = json!(80);
        n["fxc"]["2"]["LOW LEVL"] = json!(14);
        n["fxc"]["0"]["ENABLE"] = json!(1);
        n["name"] = json!("New");
        n["PRS LEVL"] = json!(60);
        n["ctrls"]["treadle"]["MAX"] = json!(90);
        n["ctrls"]["ctrlA"] = json!({});
        n["ctrls"]["lfo1"] = json!({"LNK": "../../fxc/1/fx/DRIVE"});
        let Plan::Ops(ops) = plan(&preset(base()), &preset(n)) else { panic!("expected ops") };
        for want in [
            sp("preset/fxc/1/fx/DRIVE", json!(80)),
            sp("preset/fxc/2/LOW LEVL", json!(14)),
            sp("preset/fxc/0/ENABLE", json!(1)),
            sp("preset/name", json!("New")),
            sp("preset/PRS LEVL", json!(60)),
            sp("preset/ctrls/treadle/MAX", json!(90)),
            sp("preset/ctrls/ctrlA/LNK", json!("")),
            sp("preset/ctrls/lfo1/LNK", json!("../../fxc/1/fx/DRIVE")),
        ] {
            assert!(ops.contains(&want), "missing {want:?} in {ops:?}");
        }
        assert_eq!(ops.len(), 8);
    }

    #[test]
    fn reorder_is_one_shuffle_with_unit_link_remap() {
        // Move the wah from 0 to the end, with links re-pointed as `Doc::reorder` and the unit do.
        let mut n = base();
        let f = n["fxc"].clone();
        n["fxc"] = json!({"0": f["1"], "1": f["2"], "2": f["3"], "3": f["0"]});
        n["ctrls"]["treadle"]["LNK"] = json!("../../fxc/2/VOLUME");
        n["ctrls"]["ctrlA"]["LNK"] = json!("../../fxc/0/ENABLE");
        let ops = plan(&preset(base()), &preset(n));
        assert_eq!(
            ops,
            Plan::Ops(vec![Request::ShuffleComp { path: "preset/fxc".into(), order: vec![1, 2, 3, 0] }])
        );
    }

    #[test]
    fn reorder_plus_edit() {
        let mut n = base();
        let f = n["fxc"].clone();
        n["fxc"] = json!({"0": f["1"], "1": f["0"], "2": f["2"], "3": f["3"]});
        n["fxc"]["0"]["fx"]["DRIVE"] = json!(10);
        n["ctrls"]["ctrlA"]["LNK"] = json!("../../fxc/0/ENABLE");
        let Plan::Ops(ops) = plan(&preset(base()), &preset(n)) else { panic!() };
        assert_eq!(
            ops,
            vec![
                Request::ShuffleComp { path: "preset/fxc".into(), order: vec![1, 0, 2, 3] },
                sp("preset/fxc/0/fx/DRIVE", json!(10)),
            ]
        );
    }

    /// In a chain whose keys have a gap, as after a block is removed on the unit, a write goes to
    /// the block's key, not to its place in the chain.
    #[test]
    fn block_writes_use_the_fxc_key() {
        let mut gap = base();
        let f = gap["fxc"].clone();
        gap["fxc"] = json!({"0": f["0"], "1": f["1"], "5": f["2"], "7": f["3"]});
        gap["ctrls"]["treadle"]["LNK"] = json!("../../fxc/7/VOLUME");
        let mut n = gap.clone();
        n["fxc"]["5"]["ENABLE"] = json!(0);
        n["fxc"]["7"]["VOLUME"] = json!(50);
        let Plan::Ops(ops) = plan(&preset(gap.clone()), &preset(n)) else { panic!("expected ops") };
        assert_eq!(ops, vec![sp("preset/fxc/5/ENABLE", json!(0)), sp("preset/fxc/7/VOLUME", json!(50))]);
        // A reorder of such a chain renumbers the keys, so it is sent whole, never with guessed
        // paths.
        let mut moved = gap.clone();
        let g = gap["fxc"].clone();
        moved["fxc"] = json!({"0": g["1"], "1": g["0"], "5": g["5"], "7": g["7"]});
        assert!(matches!(plan(&preset(gap.clone()), &preset(moved)), Plan::Full(_)));
        // The same blocks under different keys also need the whole preset.
        let mut rekeyed = gap.clone();
        rekeyed["fxc"] = json!({"0": g["0"], "1": g["1"], "2": g["5"], "3": g["7"]});
        assert!(matches!(plan(&preset(gap), &preset(rekeyed)), Plan::Full(_)));
    }

    /// Two blocks of one model differ only in ENABLE, so switching one makes it equal to the
    /// other. That must be one `sp` on its own key, never a swap of the two, which would light the
    /// other block on the unit.
    #[test]
    fn switching_a_twin_block_is_one_write_on_its_key() {
        let twin = |en: i64| json!({"ENABLE": en, "fx": {"name": "dist.SCREAMER", "DRIVE": 50}});
        let mut dev = base();
        dev["fxc"]["0"] = twin(1);
        dev["fxc"]["1"] = twin(0);
        for (key, value) in [("0", 0), ("1", 1)] {
            let mut n = dev.clone();
            n["fxc"][key]["ENABLE"] = json!(value);
            assert_eq!(
                plan(&preset(dev.clone()), &preset(n)),
                Plan::Ops(vec![sp(&format!("preset/fxc/{key}/ENABLE"), json!(value))]),
                "key {key}"
            );
        }
    }

    #[test]
    fn model_change_needs_full_push() {
        let mut n = base();
        n["fxc"]["0"]["fx"] = json!({"name": "wah.CLYDEWAH", "WAH LEVL": 6, "PEDAL": 0});
        let doc = preset(n);
        assert_eq!(plan(&preset(base()), &doc), Plan::Full(full(&doc)));
        let Plan::Full(Request::SetSubComp { path, value }) = plan(&preset(base()), &doc) else { panic!() };
        assert_eq!(path, "");
        assert_eq!(value["preset"]["fxc"]["0"]["fx"]["name"], "wah.CLYDEWAH");
    }

    #[test]
    fn removed_block_needs_full_push() {
        let mut n = base();
        n["fxc"].as_object_mut().unwrap().remove("3");
        assert!(matches!(plan(&preset(base()), &preset(n)), Plan::Full(_)));
    }

    fn catalog() -> stompdeck_core::model::Catalog {
        stompdeck_core::model::Catalog::shipped()
    }

    /// The base preset with an electric amp in slot 2, the BRITISH 30 with custom cabinet 19.
    fn with_amp(fx: Value) -> Value {
        let mut b = base();
        let f = b["fxc"].clone();
        b["fxc"] = json!({"0": f["0"], "1": f["1"], "2": {"ENABLE": 1, "fx": fx}, "3": f["2"], "4": f["3"]});
        b["ctrls"]["treadle"]["LNK"] = json!("../../fxc/2/fx/GAIN");
        b
    }

    fn brit30() -> Value {
        json!({"name": "amp.AC30 TB", "GAIN": 50, "BASS": 45, "MID": 45, "TREBLE": 45, "LEVEL": 70, "CABINET": 19})
    }

    /// Every request a plan would send, flattened to text with paths and payloads.
    fn sent_text(plan: &Plan) -> String {
        match plan {
            Plan::Nothing => String::new(),
            Plan::Ops(ops) => format!("{ops:?}"),
            Plan::Full(r) => format!("{r:?}"),
        }
    }

    fn change(device: &Value, key: &str, wire: &str) -> (crate::doc::Doc, crate::doc::ModelChange) {
        let cat = catalog();
        let (_, m) = cat.model_by_wire_name(wire).unwrap();
        let mut d = crate::doc::Doc::new(crate::doc::Source::EditBuffer, preset(device.clone()));
        d.begin("Model");
        let ch = d.change_model(key, wire, m);
        (d, ch)
    }

    #[test]
    fn acoustic_amps_never_send_cabinet() {
        let device = with_amp(brit30());
        for ac in ["amp.DREAD AC", "amp.JUMBO AC"] {
            // Going from electric to acoustic drops CABINET from the buffer and the payload.
            let (d, ch) = change(&device, "2", ac);
            assert_eq!(ch.cab_before, Some(19));
            assert_eq!(ch.cab_after, None);
            assert!(!d.buf.as_object()["fxc"]["2"]["fx"].as_object().unwrap().contains_key("CABINET"));
            let p = plan(&preset(device.clone()), &d.buf);
            let Plan::Full(Request::SetSubComp { value, .. }) = &p else {
                panic!("model change is a full push: {p:?}")
            };
            assert_eq!(value["preset"]["fxc"]["2"]["fx"]["name"], ac);
            assert!(!sent_text(&p).contains("CABINET"), "{ac}: {p:?}");
            // An acoustic amp has no GAIN, so the expression pedal link is cleared.
            assert_eq!(ch.unlinked, vec![("treadle".to_owned(), "GAIN".to_owned())]);

            // With an acoustic amp already on the unit, a stray CABINET in the buffer is never
            // sent, neither as a single write nor inside a whole preset.
            let mut on_unit = device.clone();
            on_unit["fxc"]["2"]["fx"] = json!({"name": ac, "BASS": 45, "MID": 45, "TREBLE": 45, "LEVEL": 80});
            on_unit["ctrls"]["treadle"]["LNK"] = json!("../../fxc/4/VOLUME");
            let mut doc = on_unit.clone();
            doc["fxc"]["2"]["fx"]["CABINET"] = json!(3);
            assert_eq!(plan(&preset(on_unit.clone()), &preset(doc.clone())), Plan::Nothing);
            doc["fxc"]["2"]["fx"]["BASS"] = json!(60);
            assert_eq!(
                plan(&preset(on_unit.clone()), &preset(doc.clone())),
                Plan::Ops(vec![sp("preset/fxc/2/fx/BASS", json!(60))])
            );
            doc["fxc"].as_object_mut().unwrap().remove("4"); // Needs the whole preset.
            let p = plan(&preset(on_unit.clone()), &preset(doc.clone()));
            assert!(matches!(p, Plan::Full(_)) && !sent_text(&p).contains("CABINET"), "{p:?}");
            let Request::SetSubComp { value, .. } = full(&preset(doc)) else { panic!() };
            assert!(value["preset"]["fxc"]["2"]["fx"].get("CABINET").is_none());

            // Going back to electric restores CABINET as the new amp's default.
            let (d, ch) = change(&on_unit, "2", "amp.57 CHAMP");
            assert_eq!(ch.cab_after, Some(0));
            let Plan::Full(Request::SetSubComp { value, .. }) = plan(&preset(on_unit), &d.buf) else {
                panic!()
            };
            assert_eq!(value["preset"]["fxc"]["2"]["fx"]["CABINET"], 0);
        }
    }

    #[test]
    fn amp_change_loads_default_cabinet() {
        let device = with_amp(brit30());
        // Direct gets cabinet 26, and the custom cabinet 19 is offered back.
        let (d, ch) = change(&device, "2", "amp.A DIRECT");
        assert_eq!((ch.cab_after, ch.keep_offer), (Some(26), Some(19)));
        let Plan::Full(Request::SetSubComp { value, .. }) = plan(&preset(device.clone()), &d.buf) else {
            panic!()
        };
        assert_eq!(value["preset"]["fxc"]["2"]["fx"]["CABINET"], 26);
        // Between electric amps the new default applies, cabinet 0 for the 57 Champion.
        let (d, ch) = change(&device, "2", "amp.57 CHAMP");
        assert_eq!((ch.cab_after, ch.keep_offer), (Some(0), Some(19)));
        assert_eq!(d.buf.as_object()["fxc"]["2"]["fx"]["CABINET"], 0);
        assert!(ch.unlinked.is_empty(), "GAIN exists on both amps");
        // One undo step restores the model and cabinet together.
        let mut d = d;
        d.undo();
        assert_eq!(d.buf, preset(device));
    }

    #[test]
    fn fixture_presets_round_trip() {
        // A hand-made bank of synthetic presets in the unit's format.
        let text = include_str!("../../stompdeck-core/tests/fixtures/bank.rp360b");
        let presets = stompdeck_core::files::parse_backup(text).unwrap();
        assert_eq!(presets.len(), 5);
        for p in presets {
            let p = preset(p.to_value());
            assert_eq!(plan(&p, &p), Plan::Nothing);
        }
    }
}
