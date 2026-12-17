// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — preset edit buffer
// Copyright (C) 2026 Micca Dev
//
// The preset open in the editor with its undo history. Also holds the controller names, the link
// targets and the clean-up applied to presets loaded from files, the clipboard or the unit.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! A document holds a working copy of one preset, the stored copy it is compared against, and
//! undo and redo as whole-preset snapshots. Every change here is a local JSON edit. Talking to
//! the unit is the app's job.

use serde_json::{Map, Value};
use stompdeck_core::model::{ChainSlot, Controller, DevicePreset, ModelDef};

use crate::gear::compat;

/// Where the preset in the editor came from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Source {
    /// The unit's current edit buffer, as read with `rc preset`.
    EditBuffer,
    /// User slot 0 to 98.
    User(usize),
    /// Factory slot 0 to 98, which is read-only.
    Factory(usize),
    /// A `.rp360p` file, or one preset of a `.rp360b` with its index.
    File(String, Option<usize>),
}

impl Source {
    /// Slot number as the library shows it, from "01" to "99". A single file shows a dash and the
    /// edit buffer two dots.
    pub fn slot_label(&self) -> String {
        match self {
            Source::User(n) | Source::Factory(n) => format!("{:02}", n + 1),
            Source::File(_, Some(i)) => format!("{:02}", i + 1),
            Source::File(_, None) => "—".into(),
            Source::EditBuffer => "··".into(),
        }
    }
}

/// Read-only snapshot of the open document for one frame. [`Doc::view`] builds it once and every
/// panel borrows it, because `DevicePreset::chain` copies every block and parameter.
#[derive(Debug, Clone)]
pub struct DocView {
    /// The preset being edited.
    pub buf: DevicePreset,
    /// Its signal chain, in order.
    pub chain: Vec<ChainSlot>,
    /// Its controller assignments.
    pub ctrls: Vec<Controller>,
}

impl DocView {
    /// Chain slot `key`.
    pub fn slot(&self, key: &str) -> Option<&ChainSlot> {
        self.chain.iter().find(|s| s.key == key)
    }

    /// Controller `name`.
    pub fn ctrl(&self, name: &str) -> Option<&Controller> {
        self.ctrls.iter().find(|c| c.name == name)
    }

    /// Badge and parameter of each controller that targets slot `key`.
    pub fn badges(&self, key: &str) -> Vec<(&'static str, String)> {
        badges(&self.ctrls, key)
    }
}

/// Badge and parameter of each controller that targets slot `key`.
pub fn badges(ctrls: &[Controller], key: &str) -> Vec<(&'static str, String)> {
    ctrls
        .iter()
        .filter_map(|c| {
            let (k, param) = parse_target(c.target.as_deref()?)?;
            (k == key).then(|| (ctrl_badge(&c.name), param))
        })
        .collect()
}

/// What [`Doc::change_model`] did besides swapping the model, for the toasts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelChange {
    /// CABINET before the change, or `None` without the key, as on every block but an amp.
    pub cab_before: Option<i64>,
    /// CABINET after the change, or `None` without the key, as on every block but an amp.
    pub cab_after: Option<i64>,
    /// Set when the old cabinet was a custom choice, so the toast can offer to keep it.
    pub keep_offer: Option<i64>,
    /// Controller links cleared, each with the parameter the new model lacks.
    pub unlinked: Vec<(String, String)>,
}

/// Brings a loaded preset in line with the unit's compatibility rules. Acoustic amps lose CABINET,
/// and other known amps get their default cabinet if theirs is missing or not allowed. Volume
/// loses its ENABLE, and controller links the unit would refuse are cleared. Returns the preset
/// and one note per fix, so no notes means nothing changed.
pub fn normalize(preset: &DevicePreset) -> (DevicePreset, Vec<String>) {
    let mut d = Doc::new(Source::EditBuffer, preset.clone());
    let mut notes = Vec::new();
    for s in d.chain() {
        let Some(w) = s.wire_name.as_deref() else { continue };
        match compat::block_of_wire(w) {
            Some("amp") if compat::amp(w).is_some() => {
                let cab = slot_param(&s, "CABINET");
                let has_key = s.params.iter().any(|(k, _)| k == "CABINET");
                if !compat::has_cabinet(w) {
                    if has_key {
                        d.edit_body(&s.key, |b| {
                            b.remove("CABINET");
                        });
                        notes.push(format!("{w}: cabinet removed, acoustic amps have none"));
                    }
                } else if !cab.is_some_and(|c| compat::cabinet_allowed(w, c))
                    && let Some(def) = compat::default_cabinet(w)
                {
                    d.edit_body(&s.key, |b| {
                        b.insert("CABINET".into(), Value::from(def));
                    });
                    let was = cab.map_or("missing".to_owned(), |c| c.to_string());
                    notes.push(format!("{w}: cabinet {was} replaced by the default {def}"));
                }
            }
            Some("volume") if s.enabled.is_some() => {
                d.edit_body(&s.key, |b| {
                    b.remove("ENABLE");
                });
                notes.push(format!("{w}: on/off switch removed, Volume has none"));
            }
            _ => {}
        }
    }
    for (c, p) in d.clear_invalid_links(None) {
        notes.push(format!("{} link to {p} cleared", ctrl_name(&c)));
    }
    (d.buf, notes)
}

#[derive(Debug, Clone)]
struct Step {
    label: String,
    before: DevicePreset,
    selected: usize,
}

/// The open document, with its source, its edited and stored copies, the selected block and the
/// undo history.
#[derive(Debug, Clone)]
pub struct Doc {
    /// Where the preset came from.
    pub source: Source,
    /// The edited copy.
    pub buf: DevicePreset,
    /// The copy as last stored or saved, which `dirty` compares against.
    pub stored: DevicePreset,
    /// Index of the selected chain block.
    pub selected: usize,
    undo: Vec<Step>,
    redo: Vec<Step>,
}

/// Device key, badge and display name of each controller.
const CONTROLLER_INFO: [(&str, &str, &str); 7] = [
    ("treadle", "EXP", "Expression pedal"),
    ("altTreadle", "EXP2", "Alt pedal (EXP 2)"),
    ("lfo1", "LFO", "LFO 1"),
    ("ctrlA", "A", "Footswitch A"),
    ("ctrlB", "B", "Footswitch B"),
    ("ctrlC", "C", "Footswitch C"),
    ("ctrlVSw", "VSW", "V-Switch"),
];

/// Controllers that sweep a parameter, offered in a parameter row's assign menu.
pub const SWEEP_CONTROLLERS: [&str; 3] = ["treadle", "altTreadle", "lfo1"];
/// Controllers that toggle a block on/off.
pub const SWITCH_CONTROLLERS: [&str; 4] = ["ctrlA", "ctrlB", "ctrlC", "ctrlVSw"];

fn ctrl_info(name: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    CONTROLLER_INFO.iter().find(|c| c.0 == name)
}

/// Short badge text for a controller.
pub fn ctrl_badge(name: &str) -> &'static str {
    ctrl_info(name).map_or("?", |c| c.1)
}

/// Display name of a controller.
pub fn ctrl_name(name: &str) -> &'static str {
    ctrl_info(name).map_or("Controller", |c| c.2)
}

/// Controller key for a badge, such as `treadle` for `EXP`.
pub fn ctrl_by_badge(badge: &str) -> Option<&'static str> {
    CONTROLLER_INFO.iter().find(|c| c.1 == badge).map(|c| c.0)
}

/// Splits a target path such as `preset/fxc/4/fx/DECAY` into the slot key and the parameter.
/// Paths without the `fx/` part work too.
pub fn parse_target(target: &str) -> Option<(String, String)> {
    let rest = target.strip_prefix("preset/fxc/")?;
    let (key, param) = rest.split_once('/')?;
    let param = param.strip_prefix("fx/").unwrap_or(param);
    Some((key.to_owned(), param.to_owned()))
}

/// What controller `ctrl` may target. Lists the blocks of `chain` that have at least one allowed
/// parameter, in chain order, with those parameters. Sweep controllers get the model's
/// `sweep_targets`, and switches get ENABLE.
pub fn target_options<'a>(chain: &'a [ChainSlot], ctrl: &str) -> Vec<(&'a ChainSlot, &'static [String])> {
    let switch = SWITCH_CONTROLLERS.contains(&ctrl);
    chain
        .iter()
        .filter_map(|s| {
            let w = s.wire_name.as_deref()?;
            let t = if switch { compat::switch_targets(w) } else { compat::sweep_targets(w) };
            (!t.is_empty()).then_some((s, t))
        })
        .collect()
}

/// The relative `LNK` path from a controller to a slot's parameter.
pub fn link_for(slot: &ChainSlot, param: &str) -> String {
    // Links are relative to the controller at `preset/ctrls/<name>`.
    let path = slot.param_path(param);
    format!("../../{}", path.strip_prefix("preset/").unwrap_or(&path))
}

/// Integer value of a slot parameter, ENABLE included.
pub fn slot_param(slot: &ChainSlot, key: &str) -> Option<i64> {
    if key == "ENABLE" {
        return slot.enabled;
    }
    slot.params.iter().find(|(k, _)| k == key).and_then(|(_, v)| v.as_i64())
}

/// The object holding a block's model `name` and parameters. That is `fx` in a swappable slot and
/// the slot itself in a fixed one. The rule lives in the core.
pub(crate) use stompdeck_core::model::{model_body as model_body_ref, with_model_body_mut};

/// Rewrites every controller link `../../fxc/<key>/<tail>` in `ctrls` whose `key` maps to a new
/// key. Links that do not map stay as they are.
pub(crate) fn remap_links(ctrls: &mut Map<String, Value>, new_key: impl Fn(&str) -> Option<String>) {
    for c in ctrls.values_mut() {
        let Some(obj) = c.as_object_mut() else { continue };
        let Some(lnk) = obj.get("LNK").and_then(Value::as_str).map(str::to_owned) else { continue };
        if let Some(rest) = lnk.strip_prefix("../../fxc/")
            && let Some((k, tail)) = rest.split_once('/')
            && let Some(new) = new_key(k)
        {
            obj.insert("LNK".into(), Value::from(format!("../../fxc/{new}/{tail}")));
        }
    }
}

impl Doc {
    /// A document with no edits.
    pub fn new(source: Source, preset: DevicePreset) -> Self {
        Self { source, stored: preset.clone(), buf: preset, selected: 0, undo: Vec::new(), redo: Vec::new() }
    }

    /// The edited copy differs from the stored one.
    pub fn dirty(&self) -> bool {
        self.buf != self.stored
    }

    /// The chain slot `key` differs from the stored copy.
    #[cfg(test)]
    pub fn block_dirty(&self, key: &str) -> bool {
        let get = |p: &DevicePreset| p.as_object().get("fxc").and_then(|f| f.get(key)).cloned();
        get(&self.buf) != get(&self.stored)
    }

    /// Marks the buffer as stored, after a successful store or save.
    pub fn mark_stored(&mut self) {
        self.stored = self.buf.clone();
    }

    /// Number of undo steps. Pickers use it to merge their auditions into one step.
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }
    /// There is a step to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    /// There is a step to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    /// Name of the step Undo would take back.
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|s| s.label.as_str())
    }
    /// Name of the step Redo would apply again.
    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|s| s.label.as_str())
    }

    /// Starts a new undo step. Call it before the first change of a gesture.
    pub fn begin(&mut self, label: impl Into<String>) {
        self.undo.push(Step { label: label.into(), before: self.buf.clone(), selected: self.selected });
        self.redo.clear();
    }

    /// Undoes the last step and returns its label.
    pub fn undo(&mut self) -> Option<String> {
        let s = self.undo.pop()?;
        let (label, inverse) = self.swap_in(s);
        self.redo.push(inverse);
        Some(label)
    }

    /// Redoes the last undone step and returns its label.
    pub fn redo(&mut self) -> Option<String> {
        let s = self.redo.pop()?;
        let (label, inverse) = self.swap_in(s);
        self.undo.push(inverse);
        Some(label)
    }

    /// Restores the state of `s`. Returns its label and the step that reverts it.
    fn swap_in(&mut self, s: Step) -> (String, Step) {
        let inverse = Step {
            label: s.label.clone(),
            before: std::mem::replace(&mut self.buf, s.before),
            selected: self.selected,
        };
        self.selected = s.selected;
        (s.label, inverse)
    }

    fn edit_root(&mut self, f: impl FnOnce(&mut Map<String, Value>)) {
        let mut root = self.buf.as_object().clone();
        f(&mut root);
        if let Ok(p) = DevicePreset::from_value(Value::Object(root)) {
            self.buf = p;
        }
    }

    /// Edits the model body of slot `key`, which is `fx` in a swappable slot and the slot itself
    /// otherwise.
    fn edit_body(&mut self, key: &str, f: impl FnOnce(&mut Map<String, Value>)) {
        let key = key.to_owned();
        self.edit_root(|r| {
            let Some(slot) = r
                .get_mut("fxc")
                .and_then(Value::as_object_mut)
                .and_then(|x| x.get_mut(&key))
                .and_then(Value::as_object_mut)
            else {
                return;
            };
            with_model_body_mut(slot, f);
        });
    }

    /// The edited copy's chain. This copies every block.
    pub fn chain(&self) -> Vec<ChainSlot> {
        self.buf.chain()
    }

    /// A [`DocView`] snapshot for the panels to share in one frame.
    pub fn view(&self) -> DocView {
        DocView { chain: self.chain(), ctrls: self.buf.controllers(), buf: self.buf.clone() }
    }

    /// Index of the selected block in a chain of `len` blocks, or 0 if the chain is empty.
    pub fn selected_index(&self, len: usize) -> usize {
        self.selected.min(len.saturating_sub(1))
    }

    /// Chain keys in [`DevicePreset::chain`] order, without copying the blocks.
    pub fn chain_keys(&self) -> Vec<String> {
        let Some(fxc) = self.buf.as_object().get("fxc").and_then(Value::as_object) else {
            return Vec::new();
        };
        let mut keys: Vec<String> =
            fxc.iter().filter(|(_, v)| v.is_object()).map(|(k, _)| k.clone()).collect();
        keys.sort_by_key(|k| (k.parse::<u32>().unwrap_or(u32::MAX), k.clone()));
        keys
    }

    /// The selected chain block, if the chain is not empty.
    pub fn selected_slot(&self) -> Option<ChainSlot> {
        let chain = self.chain();
        chain.get(self.selected_index(chain.len())).cloned()
    }

    /// Sets a parameter or ENABLE on slot `key` and returns its device path.
    pub fn set_param(&mut self, key: &str, param: &str, v: i64) -> Option<String> {
        self.buf.set_param(key, param, v).ok()
    }

    /// Sets the preset level and returns its device path.
    pub fn set_level(&mut self, v: i64) -> String {
        self.edit_root(|r| {
            r.insert("PRS LEVL".into(), Value::from(v));
        });
        "preset/PRS LEVL".into()
    }

    /// Renames the preset.
    pub fn set_name(&mut self, name: &str) {
        let name = name.to_owned();
        self.edit_root(|r| {
            r.insert("name".into(), Value::from(name));
        });
    }

    /// Replaces the model of a swappable slot. Values whose keys exist in the new model are kept
    /// and the rest take the model defaults. Amps follow the cabinet rules, and controller links
    /// to parameters the new model lacks are cleared. All of it lands in the caller's undo step.
    pub fn change_model(&mut self, key: &str, wire: &str, model: &ModelDef) -> ModelChange {
        let old = self.chain().into_iter().find(|s| s.key == key);
        let old_wire = old.as_ref().and_then(|s| s.wire_name.clone());
        let cab_before = old.as_ref().and_then(|s| slot_param(s, "CABINET"));
        let trans = (compat::block_of_wire(wire) == Some("amp"))
            .then(|| compat::cab_transition(old_wire.as_deref(), cab_before, wire));
        let new_cab = trans.as_ref().and_then(|t| t.cab);
        let key = key.to_owned();
        let wire = wire.to_owned();
        // CABINET never comes from the catalogue's parameter list, which lists one for the
        // acoustic amps too. The compatibility rules decide it instead.
        let params: Vec<(String, i64)> = model
            .params
            .iter()
            .filter(|p| p.address != "ENABLE" && p.address != "CABINET")
            .map(|p| (p.address.clone(), p.default.unwrap_or(p.raw_min)))
            .collect();
        self.edit_model_body(&key, &wire, params, new_cab);
        let unlinked = self.clear_invalid_links(Some(&key));
        ModelChange { cab_before, cab_after: new_cab, keep_offer: trans.and_then(|t| t.keep_offer), unlinked }
    }

    fn edit_model_body(&mut self, key: &str, wire: &str, params: Vec<(String, i64)>, cab: Option<i64>) {
        let wire = wire.to_owned();
        self.edit_body(key, |body| {
            let old = body.clone();
            body.retain(|k, _| k == "ENABLE");
            body.insert("name".into(), Value::from(wire));
            for (k, d) in params {
                let v = old.get(&k).cloned().unwrap_or(Value::from(d));
                body.insert(k, v);
            }
            if let Some(c) = cab {
                body.insert("CABINET".into(), Value::from(c));
            }
        });
    }

    /// Clears controller links the unit would refuse. That is a link to a missing block, or to a
    /// parameter that is not a valid target for that controller on the block's model. `only_key`
    /// limits the check to one slot. Returns the controller and parameter of each cleared link.
    pub fn clear_invalid_links(&mut self, only_key: Option<&str>) -> Vec<(String, String)> {
        let chain = self.chain();
        let mut cleared = Vec::new();
        for c in self.buf.controllers() {
            let Some((k, param)) = c.target.as_deref().and_then(parse_target) else { continue };
            if only_key.is_some_and(|o| o != k) {
                continue;
            }
            let valid = match chain.iter().find(|s| s.key == k) {
                None => false,
                Some(s) => match s.wire_name.as_deref() {
                    // Leave the links of unknown models alone.
                    Some(w) if compat::model(w).is_some() => compat::is_target(&c.name, w, &param),
                    _ => true,
                },
            };
            if !valid {
                self.assign(&c.name, None);
                cleared.push((c.name.clone(), param));
            }
        }
        cleared
    }

    /// Resets the parameters of slot `key` to the model defaults. ENABLE and CABINET stay as they
    /// are.
    pub fn reset_block(&mut self, key: &str, model: &ModelDef) {
        for p in &model.params {
            if p.address == "ENABLE" || p.address == "CABINET" {
                continue;
            }
            if let Some(d) = p.default {
                let _ = self.buf.set_param(key, &p.address, d);
            }
        }
    }

    /// Moves the block at chain position `from` to `to`. Keys are renumbered from 0 and controller
    /// links follow their blocks. Returns the old keys in their new order, or `None` if nothing
    /// moved.
    pub fn reorder(&mut self, from: usize, to: usize) -> Option<Vec<i64>> {
        let chain = self.chain();
        if from >= chain.len() || to >= chain.len() || from == to {
            return None;
        }
        let mut order: Vec<String> = chain.iter().map(|s| s.key.clone()).collect();
        let k = order.remove(from);
        order.insert(to, k);
        let old_to_new: Vec<(String, String)> =
            order.iter().enumerate().map(|(i, old)| (old.clone(), i.to_string())).collect();
        let shuffle: Vec<i64> = order.iter().filter_map(|k| k.parse().ok()).collect();
        self.edit_root(|r| {
            if let Some(fxc) = r.get("fxc").and_then(Value::as_object).cloned() {
                let mut new = Map::new();
                for (old, newk) in &old_to_new {
                    if let Some(v) = fxc.get(old) {
                        new.insert(newk.clone(), v.clone());
                    }
                }
                r.insert("fxc".into(), Value::Object(new));
            }
            if let Some(ctrls) = r.get_mut("ctrls").and_then(Value::as_object_mut) {
                remap_links(ctrls, |k| old_to_new.iter().find(|(o, _)| o == k).map(|(_, n)| n.clone()));
            }
        });
        self.selected = to;
        Some(shuffle)
    }

    /// Points controller `ctrl` at a target link, or unassigns it with `None`.
    pub fn assign(&mut self, ctrl: &str, link: Option<String>) {
        let ctrl = ctrl.to_owned();
        self.edit_root(|r| {
            let ctrls = r.entry("ctrls").or_insert_with(|| Value::Object(Map::new()));
            let Some(ctrls) = ctrls.as_object_mut() else { return };
            let c = ctrls.entry(ctrl).or_insert_with(|| Value::Object(Map::new()));
            let Some(obj) = c.as_object_mut() else { return };
            match link {
                Some(l) => {
                    obj.insert("LNK".into(), Value::from(l));
                }
                None => {
                    obj.remove("LNK");
                }
            }
        });
    }

    /// Sets a numeric controller field such as MIN, MAX, SPEED or WAVEFORM.
    pub fn set_ctrl_field(&mut self, ctrl: &str, field: &str, v: i64) {
        let (ctrl, field) = (ctrl.to_owned(), field.to_owned());
        self.edit_root(|r| {
            if let Some(obj) = r
                .get_mut("ctrls")
                .and_then(Value::as_object_mut)
                .and_then(|c| c.get_mut(&ctrl))
                .and_then(Value::as_object_mut)
            {
                obj.insert(field, Value::from(v));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn controller_table_round_trips() {
        for c in SWEEP_CONTROLLERS.iter().chain(&SWITCH_CONTROLLERS) {
            assert_eq!(ctrl_by_badge(ctrl_badge(c)), Some(*c));
            assert_ne!(ctrl_name(c), "Controller");
        }
        assert_eq!(ctrl_badge("nope"), "?");
        assert_eq!(ctrl_by_badge("?"), None);
    }

    /// A hand-made `rc preset` reply with volume, gate, compressor, EQ, reverb and a Direct amp on
    /// cabinet 26. The expression pedal drives VOLUME and footswitch C the reverb's ENABLE.
    fn fixture_preset() -> DevicePreset {
        let text = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../stompdeck-core/tests/fixtures/rc-preset-reply.json"),
        )
        .unwrap();
        let reply: Value = serde_json::from_str(&text).unwrap();
        DevicePreset::from_value(reply[3].clone()).unwrap()
    }

    #[test]
    fn view_and_chain_keys_match_the_chain() {
        let mut d = Doc::new(Source::EditBuffer, fixture_preset());
        d.reorder(0, 3);
        let chain = d.chain();
        let keys: Vec<String> = chain.iter().map(|s| s.key.clone()).collect();
        assert!(keys.len() > 3);
        assert_eq!(d.chain_keys(), keys);
        let v = d.view();
        assert_eq!(v.chain, chain);
        assert_eq!(v.buf, d.buf);
        assert_eq!(v.ctrls, d.buf.controllers());
        for s in &chain {
            assert_eq!(v.slot(&s.key), Some(s));
            assert_eq!(v.badges(&s.key), badges(&d.buf.controllers(), &s.key));
        }
        d.selected = 99;
        assert_eq!(d.selected_index(chain.len()), chain.len() - 1);
        assert_eq!(d.selected_index(0), 0);
    }

    #[test]
    fn undo_redo_and_dirty() {
        let mut d = Doc::new(Source::EditBuffer, fixture_preset());
        assert!(!d.dirty());
        d.begin("Decay");
        d.set_param("4", "DECAY", 10).unwrap();
        assert!(d.dirty());
        assert!(d.block_dirty("4"));
        assert!(!d.block_dirty("1"));
        assert_eq!(d.undo().as_deref(), Some("Decay"));
        assert!(!d.dirty());
        d.redo();
        assert!(d.dirty());
    }

    #[test]
    fn reorder_moves_links() {
        let mut d = Doc::new(Source::EditBuffer, fixture_preset());
        // Footswitch C points at the reverb in slot 4. Move the reverb to the front.
        let shuffle = d.reorder(4, 0).unwrap();
        assert_eq!(shuffle, vec![4, 0, 1, 2, 3, 5]);
        let chain = d.chain();
        assert_eq!(chain[0].wire_name.as_deref(), Some("rvb.LEX HALL"));
        let c = d.buf.controllers().into_iter().find(|c| c.name == "ctrlC").unwrap();
        assert_eq!(c.link.as_deref(), Some("../../fxc/0/ENABLE"));
        let t = d.buf.controllers().into_iter().find(|c| c.name == "treadle").unwrap();
        assert_eq!(t.link.as_deref(), Some("../../fxc/1/VOLUME"));
    }

    #[test]
    fn normalize_fixes_impossible_combinations() {
        let raw = serde_json::json!({
            "name": "Odd", "PRS LEVL": 70,
            "fxc": {
                "0": {"ENABLE": 1, "fx": {"name": "amp.DREAD AC", "BASS": 45, "MID": 45, "TREBLE": 45, "LEVEL": 80, "CABINET": 4}},
                "1": {"ENABLE": 1, "fx": {"name": "amp.AC30 TB", "GAIN": 1, "BASS": 1, "MID": 1, "TREBLE": 1, "LEVEL": 1, "CABINET": 31}},
                "2": {"ENABLE": 1, "fx": {"name": "amp.A DIRECT", "LEVEL": 99}},
                "3": {"name": "vol.VOLUME", "ENABLE": 1, "VOLUME": 99},
                "4": {"ENABLE": 1, "fx": {"name": "dly.TAPE", "TIME": 10, "REPEATS": 1, "DLY LEVL": 1}}
            },
            "ctrls": {
                "treadle": {"LNK": "../../fxc/0/fx/CABINET"},
                "altTreadle": {"LNK": "../../fxc/4/fx/TIME"},
                "ctrlA": {"LNK": "../../fxc/3/ENABLE"},
                "ctrlB": {"LNK": "../../fxc/4/ENABLE"},
                "ctrlC": {"LNK": "../../fxc/9/ENABLE"},
                "lfo1": {"LNK": "../../fxc/1/fx/GAIN"}
            }
        });
        let (p, notes) = normalize(&DevicePreset::from_value(raw).unwrap());
        let fxc = &p.as_object()["fxc"];
        assert!(fxc["0"]["fx"].get("CABINET").is_none());
        assert_eq!(fxc["1"]["fx"]["CABINET"], 7, "BRITISH 30 default");
        assert_eq!(fxc["2"]["fx"]["CABINET"], 26, "Direct default");
        assert!(fxc["3"].get("ENABLE").is_none());
        let links: Vec<(String, Option<String>)> =
            p.controllers().into_iter().map(|c| (c.name, c.link)).collect();
        let link = |n: &str| links.iter().find(|(c, _)| c == n).and_then(|(_, l)| l.clone());
        assert_eq!(link("treadle"), None, "CABINET is never a target");
        assert_eq!(link("altTreadle").as_deref(), Some("../../fxc/4/fx/TIME"));
        assert_eq!(link("ctrlA"), None, "Volume has no on/off");
        assert_eq!(link("ctrlB").as_deref(), Some("../../fxc/4/ENABLE"));
        assert_eq!(link("ctrlC"), None, "dangling");
        assert_eq!(link("lfo1").as_deref(), Some("../../fxc/1/fx/GAIN"));
        assert_eq!(notes.len(), 7, "{notes:?}");
        // Normalising again changes nothing, and data from the unit is already normal.
        assert!(normalize(&p).1.is_empty());
        assert!(normalize(&fixture_preset()).1.is_empty());
    }

    #[test]
    fn model_change_clears_links_the_new_model_lacks() {
        let cat = stompdeck_core::model::Catalog::shipped();
        let mut d = Doc::new(Source::EditBuffer, fixture_preset());
        // Footswitch C switches the reverb in slot 4. Point the LFO at the reverb's DECAY.
        let rvb = d.chain()[4].clone();
        d.assign("lfo1", Some(link_for(&rvb, "DECAY")));
        let before = d.buf.clone();
        d.begin("Model");
        let (_, spring) = cat.model_by_wire_name("rvb.TWNSPRNG").unwrap();
        let ch = d.change_model("4", "rvb.TWNSPRNG", spring);
        // Spring Reverb has no DECAY, so the LFO link goes but the footswitch on ENABLE stays.
        assert_eq!(ch.unlinked, vec![("lfo1".to_owned(), "DECAY".to_owned())]);
        let ctrls = d.buf.controllers();
        assert!(ctrls.iter().find(|c| c.name == "lfo1").unwrap().link.is_none());
        assert_eq!(
            ctrls.iter().find(|c| c.name == "ctrlC").unwrap().link.as_deref(),
            Some("../../fxc/4/ENABLE")
        );
        assert_eq!((ch.cab_before, ch.cab_after), (None, None));
        d.undo();
        assert_eq!(d.buf, before, "model + links restored in one step");
    }

    #[test]
    fn picker_auditions_share_one_undo_step() {
        use crate::app::{picker_can_undo, picker_needs_step};
        let cat = stompdeck_core::model::Catalog::shipped();
        let mut d = Doc::new(Source::EditBuffer, fixture_preset());
        let before = d.buf.clone();
        let amp = d
            .chain()
            .into_iter()
            .find(|s| s.wire_name.as_deref().is_some_and(|w| w.starts_with("amp.")))
            .unwrap();
        let cab = |d: &Doc| slot_param(d.chain().iter().find(|s| s.key == amp.key).unwrap(), "CABINET");
        assert_eq!(cab(&d), Some(26), "the fixture has Direct on cabinet 26");
        // Three auditions, as the picker applies them.
        let mut step = None;
        for wire in ["amp.57 CHAMP", "amp.AC30 TB", "amp.57 CHAMP"] {
            if picker_needs_step(step, d.undo_depth()) {
                d.begin("Model");
            }
            let (_, m) = cat.model_by_wire_name(wire).unwrap();
            d.change_model(&amp.key, wire, m);
            step = Some(d.undo_depth());
        }
        assert_eq!(cab(&d), Some(0), "57 Champ default");
        assert_eq!(d.undo_depth(), 1);
        // Cancelling takes one undo to bring back the model and the cabinet.
        assert!(picker_can_undo(1, step, d.undo_depth()));
        d.undo();
        assert_eq!(d.buf, before);
    }

    #[test]
    fn controller_target_options() {
        // The fixture chain holds a gate, volume, compressor, EQ, reverb, a Direct amp and more.
        let d = Doc::new(Source::EditBuffer, fixture_preset());
        let chain = d.chain();
        let keys = |ctrl: &str| -> Vec<String> {
            target_options(&chain, ctrl).iter().map(|(s, _)| s.key.clone()).collect()
        };
        // Every block with a sweep target, Volume included, in chain order.
        let sweep = keys("treadle");
        let mut sorted = sweep.clone();
        sorted.sort_by_key(|k| k.parse::<u32>().unwrap());
        assert_eq!(sweep, sorted);
        for ctrl in SWEEP_CONTROLLERS {
            for (s, params) in target_options(&chain, ctrl) {
                assert!(!params.iter().any(|p| p == "CABINET" || p == "ENABLE"), "{:?}", s.wire_name);
            }
        }
        // Switches only ever target ENABLE, and never on Volume.
        for ctrl in SWITCH_CONTROLLERS {
            for (s, params) in target_options(&chain, ctrl) {
                assert_eq!(params, ["ENABLE".to_owned()]);
                assert_ne!(s.wire_name.as_deref(), Some("vol.VOLUME"));
            }
        }
        let vol = chain.iter().find(|s| s.wire_name.as_deref() == Some("vol.VOLUME")).unwrap();
        assert!(sweep.contains(&vol.key));
        assert!(!keys("ctrlA").contains(&vol.key));
        assert_eq!(keys("ctrlA").len(), chain.len() - 1);
    }

    #[test]
    fn assign_and_parse_target() {
        let mut d = Doc::new(Source::EditBuffer, fixture_preset());
        let slot = d.chain()[4].clone();
        d.assign("ctrlA", Some(link_for(&slot, "DECAY")));
        let c = d.buf.controllers().into_iter().find(|c| c.name == "ctrlA").unwrap();
        assert_eq!(parse_target(c.target.as_deref().unwrap()), Some(("4".into(), "DECAY".into())));
    }
}
