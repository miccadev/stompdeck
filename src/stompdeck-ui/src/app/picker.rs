// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — model and cabinet changes
// Copyright (C) 2026 Micca Dev
//
// Catalogue lookups and compatibility checks for a chain slot, and the floating picker that
// auditions a model or cabinet before the user keeps or cancels it.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use stompdeck_core::model::{BlockDef, ChainSlot, DevicePreset, ModelDef};

use super::{Action, Dir, EditorApp, PickerState, ToastKind};
use crate::doc::{Doc, ModelChange, slot_param};
use crate::gear::compat;

/// A picker change opens a new undo step unless the picker's own step is still the latest, in
/// which case auditions merge into it.
pub(crate) fn picker_needs_step(step_depth: Option<usize>, depth: usize) -> bool {
    step_depth != Some(depth)
}

/// Cancel can undo if the picker made exactly one step and nothing was recorded after it.
/// Otherwise the original is put back as a new step.
pub(crate) fn picker_can_undo(steps: usize, step_depth: Option<usize>, depth: usize) -> bool {
    steps == 1 && step_depth == Some(depth)
}

impl EditorApp {
    /// Normalises a preset loaded from a file, the clipboard or the unit. Combinations the unit
    /// cannot hold, such as a cabinet on an acoustic amp, are fixed and reported in one console
    /// warning.
    pub(super) fn normalized(&mut self, what: &str, p: DevicePreset) -> DevicePreset {
        let (n, notes) = crate::doc::normalize(&p);
        if !notes.is_empty() {
            self.log(
                Dir::Warn,
                format!("{what}: {} adjusted, {}", crate::fmt::count(notes.len(), "item"), notes.join(", ")),
            );
        }
        n
    }

    /// The catalogue's block and model for a chain slot.
    pub fn model_of(&self, slot: &ChainSlot) -> Option<(&BlockDef, &ModelDef)> {
        let cat = self.catalog.as_ref()?;
        cat.model_by_wire_name(slot.wire_name.as_deref()?)
    }

    /// Catalogue block name of a chain slot, such as `delay` or `amp`.
    pub fn block_name(&self, slot: &ChainSlot) -> String {
        if let Some((b, _)) = self.model_of(slot) {
            return b.block.clone();
        }
        let prefix = slot.prefix().unwrap_or("");
        self.catalog
            .as_ref()
            .and_then(|c| c.block_by_prefix(prefix))
            .map(|b| b.block.clone())
            .unwrap_or_else(|| prefix.to_owned())
    }

    /// Display name of the model in `slot`, or its wire name if the catalogue does not know it.
    pub fn model_name(&self, slot: &ChainSlot) -> String {
        self.model_of(slot)
            .map(|(_, m)| m.display_name.clone())
            .or_else(|| slot.wire_name.clone())
            .unwrap_or_else(|| "?".into())
    }

    /// Chain slot `key` of the open preset.
    pub(super) fn open_slot(&self, key: &str) -> Option<ChainSlot> {
        chain_slot(self.doc.as_ref()?, key)
    }

    /// Whether slot `key` holds an amp that takes cabinet `cab`.
    pub(super) fn cabinet_ok(&self, key: &str, cab: i64) -> bool {
        self.open_slot(key).and_then(|s| s.wire_name).is_some_and(|w| compat::cabinet_allowed(&w, cab))
    }

    /// Whether controller `ctrl` may point at `link`, a parameter of a block in the chain.
    pub(super) fn link_ok(&self, ctrl: &str, link: &str) -> bool {
        let Some((key, param)) =
            stompdeck_core::model::resolve_link(ctrl, link).as_deref().and_then(crate::doc::parse_target)
        else {
            return false;
        };
        self.open_slot(&key).and_then(|s| s.wire_name).is_some_and(|w| compat::is_target(ctrl, &w, &param))
    }

    /// Changes the model of slot `key` if the new model fits it. `begin` opens a new undo step.
    /// Returns the model name, the cabinet before the change and what else changed.
    fn change_model_step(
        &mut self,
        key: &str,
        wire: &str,
        begin: bool,
    ) -> Option<(String, Option<i64>, ModelChange)> {
        let model = self.catalog.as_ref().and_then(|c| c.model_by_wire_name(wire)).map(|(_, m)| m.clone())?;
        // Only a model of the slot's own block type, and never on the fixed EQ and volume blocks.
        let slot = self.open_slot(key)?;
        let block = self.block_name(&slot);
        if compat::is_fixed(&block) || compat::block_of_wire(wire) != Some(block.as_str()) {
            self.log(Dir::Warn, format!("refused: {wire} cannot replace the {block} block in slot {key}"));
            return None;
        }
        let old_cab = slot_param(&slot, "CABINET");
        let d = self.doc.as_mut()?;
        if begin {
            d.begin(format!("Model {}", model.display_name));
        }
        let ch = d.change_model(key, wire, &model);
        Some((model.display_name, old_cab, ch))
    }

    /// What the picker's slot holds, as a wire name or cabinet index.
    pub fn picker_current(&self, pk: &PickerState) -> Option<String> {
        let slot = self.open_slot(&pk.slot_key)?;
        if pk.cabinet { slot_param(&slot, "CABINET").map(|c| c.to_string()) } else { slot.wire_name }
    }

    /// Applies picker item `id` without notices. All changes of one picker share an undo step.
    pub(super) fn picker_apply(&mut self, id: &str) {
        let Some(pk) = self.picker.clone() else { return };
        let key = pk.slot_key.clone();
        if self.picker_current(&pk).as_deref() == Some(id) {
            return;
        }
        let Some(depth) = self.doc.as_ref().map(Doc::undo_depth) else { return };
        let fresh = picker_needs_step(pk.step_depth, depth);
        let mut unlinked = Vec::new();
        if pk.cabinet {
            let Ok(v) = id.parse::<i64>() else { return };
            if !self.cabinet_ok(&key, v) {
                return;
            }
            let Some(d) = &mut self.doc else { return };
            if fresh {
                d.begin(format!("Cabinet {}", compat::cabinet_name(v).unwrap_or("?")));
            }
            if d.set_param(&key, "CABINET", v).is_none() {
                return;
            }
        } else {
            let Some((_, _, ch)) = self.change_model_step(&key, id, fresh) else { return };
            unlinked = ch.unlinked;
        }
        let depth = self.doc.as_ref().map(Doc::undo_depth);
        if let Some(p) = &mut self.picker {
            p.steps += usize::from(fresh);
            p.step_depth = depth;
            p.unlinked.extend(unlinked);
            p.chosen = Some(id.to_owned());
        }
    }

    /// Shows notices for what a closing picker changed, such as a new cabinet or cleared links.
    pub fn picker_summary(&mut self, pk: &PickerState) {
        if pk.cabinet || pk.steps == 0 {
            return;
        }
        let Some(wire) = self.picker_current(pk) else { return };
        let key = pk.slot_key.clone();
        if pk.orig.as_deref() == Some(wire.as_str()) && pk.unlinked.is_empty() {
            return;
        }
        let model = self
            .catalog
            .as_ref()
            .and_then(|c| c.model_by_wire_name(&wire))
            .map_or(wire.clone(), |(_, m)| m.display_name.clone());
        let cab_after = self.open_slot(&key).and_then(|s| slot_param(&s, "CABINET"));
        let keep_offer = compat::cab_transition(pk.orig.as_deref(), pk.orig_cab, &wire)
            .keep_offer
            .filter(|k| Some(*k) != cab_after);
        let ch =
            ModelChange { cab_before: pk.orig_cab, cab_after, keep_offer, unlinked: pk.unlinked.clone() };
        self.model_change_toasts(&key, &model, &wire, pk.orig_cab, &ch);
    }

    /// Puts back what the slot held when picker `pk` opened.
    pub(super) fn picker_restore(&mut self, pk: &PickerState) {
        if pk.steps == 0 {
            return;
        }
        let Some(d) = &mut self.doc else { return };
        if picker_can_undo(pk.steps, pk.step_depth, d.undo_depth()) {
            if let Some(l) = d.undo() {
                self.log(Dir::Info, format!("picker cancelled: undo {l}"));
            }
            return;
        }
        // Other edits came in between, so put the original back as a new step.
        let Some(orig) = pk.orig.clone() else { return };
        let key = pk.slot_key.clone();
        if pk.cabinet {
            if let Ok(v) = orig.parse::<i64>() {
                d.begin("Restore cabinet");
                let _ = d.set_param(&key, "CABINET", v);
            }
            return;
        }
        if self.change_model_step(&key, &orig, true).is_none() {
            return;
        }
        let Some(d) = &mut self.doc else { return };
        if let Some(c) = pk.orig_cab
            && compat::cabinet_allowed(&orig, c)
        {
            let _ = d.set_param(&key, "CABINET", c);
        }
        if let Some(slot) = chain_slot(d, &key) {
            for (ctrl, param) in &pk.unlinked {
                d.assign(ctrl, Some(crate::doc::link_for(&slot, param)));
            }
        }
        self.log(Dir::Info, "picker cancelled: original model restored");
    }

    /// Shows notices after a model change when the cabinet changed or controller links were
    /// cleared. A new cabinet comes with a button to keep the old one where that is allowed.
    fn model_change_toasts(
        &mut self,
        key: &str,
        model: &str,
        wire: &str,
        old_cab: Option<i64>,
        ch: &ModelChange,
    ) {
        if let Some(kind) = compat::amp_kind(wire) {
            match ch.cab_after {
                None if kind == compat::AmpKind::Acoustic && old_cab.is_some() => {
                    self.toast(
                        ToastKind::Info,
                        "No cabinet",
                        "Acoustic simulations don't use a cabinet.",
                        None,
                    );
                }
                Some(c) if Some(c) != old_cab => {
                    let name = compat::cabinet_name(c).unwrap_or("?");
                    let keep = ch.keep_offer.map(|k| {
                        let label = format!("Keep {}", compat::cabinet_name(k).unwrap_or("cabinet"));
                        (
                            label,
                            Action::SetParam {
                                key: key.to_owned(),
                                param: "CABINET".into(),
                                value: k,
                                begin: true,
                            },
                        )
                    });
                    self.toast(
                        ToastKind::Info,
                        format!("Cabinet set to {name}"),
                        format!("Default for {model}."),
                        keep,
                    );
                }
                _ => {}
            }
        }
        if !ch.unlinked.is_empty() {
            let who: Vec<&str> = ch.unlinked.iter().map(|(c, _)| crate::doc::ctrl_name(c)).collect();
            let what: Vec<String> = ch.unlinked.iter().map(|(_, p)| p.clone()).collect();
            let title = format!("{} unassigned", who.join(", "));
            let body = format!("{model} has no {} parameter.", what.join(" / "));
            self.log(Dir::Info, format!("{title}: {body}"));
            self.toast(ToastKind::Warn, title, body, None);
        }
    }
}

/// Chain slot `key` of `doc`.
fn chain_slot(doc: &Doc, key: &str) -> Option<ChainSlot> {
    doc.chain().into_iter().find(|s| s.key == key)
}
