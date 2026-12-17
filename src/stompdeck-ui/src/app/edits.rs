// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — edits and opening presets
// Copyright (C) 2026 Micca Dev
//
// Runs the actions the UI queues each frame. They edit the open preset, open presets from the
// unit or from files, and send the edits to the unit.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::PathBuf;

use stompdeck_core::client::Priority;
use stompdeck_core::files;
use stompdeck_core::protocol::Request;

use super::link::edit_buffer_read;
use super::{
    Action, Dialog, Dir, EditorApp, LibTab, Reread, SLOTS, SlotState, ToastKind, ToggleFrom, clean_path,
};
use crate::doc::{Doc, Source};

impl EditorApp {
    /// Makes the unit's edit buffer follow the open document. The unit loads a bank slot itself
    /// with `mc`, and later edits go out as differences. A file reaches the unit only through Load
    /// to device or Store.
    fn attach_doc_to_unit(&mut self) {
        if !self.is_ready() || self.unit_busy {
            return;
        }
        let Some(d) = &self.doc else { return };
        let (bank_path, stored) = match &d.source {
            Source::User(n) => (Some(format!("banks/user/{n}")), d.stored.clone()),
            Source::Factory(n) => (Some(format!("banks/factory/{n}")), d.stored.clone()),
            Source::EditBuffer => (None, d.stored.clone()),
            Source::File(..) => return,
        };
        if let Some(from) = bank_path {
            self.log(Dir::Info, format!("loading {from} on the unit"));
            self.request(Request::MoveComp { from, to: "preset".into() });
        }
        self.synced = Some(stored);
    }

    /// Load to device. Opens `src` if needed and puts it into the unit's edit buffer without
    /// storing it. The unit loads a bank slot itself with `mc`, and a file is sent whole with
    /// `ssc preset`.
    fn load_to_unit(&mut self, src: Source) {
        if !self.is_ready() || self.unit_busy {
            self.log(Dir::Info, format!("load to device not possible now: {}", source_label(&src)));
            return;
        }
        let open = self.doc.as_ref().is_some_and(|d| d.source == src);
        if !open {
            // Opening a bank slot loads it on the unit.
            self.open_source(src.clone());
        } else if self.synced.is_none() {
            self.attach_doc_to_unit();
        }
        let Some(d) = self.doc.as_ref().filter(|d| d.source == src) else { return };
        if !matches!(src, Source::File(..)) {
            return;
        }
        let buf = d.buf.clone();
        self.log(Dir::Info, format!("loading {} on the unit (edit buffer, not stored)", source_label(&src)));
        self.toast(
            ToastKind::Info,
            "Loading on the unit",
            "The whole preset is sent (a few seconds). Store keeps it in a slot.",
            None,
        );
        if self.reread.is_some() {
            self.writes_after_reread = true;
        }
        self.request(crate::sync::full(&buf));
        self.synced = Some(buf);
    }

    /// The unit switched to another preset and its edit buffer has not been read yet.
    fn unit_load_pending(&self) -> bool {
        self.reread == Some(Reread::Load)
            || self.reread_next == Some(Reread::Load)
            || self.reread_due.is_some_and(|(_, why)| why == Reread::Load)
    }

    /// Send whatever the document changed since the unit was last in sync.
    pub(super) fn sync_device(&mut self) {
        if !self.is_ready() || self.unit_busy {
            return;
        }
        if self.unit_load_pending() {
            // The unit has switched to another preset, and an edit sent by block key would change
            // a different block there. Wait until the new preset is read and replaces the document.
            return;
        }
        let (Some(synced), Some(d)) = (&self.synced, &self.doc) else { return };
        if *synced == d.buf {
            return;
        }
        let buf = d.buf.clone();
        if self.reread.is_some() {
            self.writes_after_reread = true;
        }
        match crate::sync::plan(synced, &buf) {
            crate::sync::Plan::Nothing => {}
            crate::sync::Plan::Ops(ops) => {
                for op in ops {
                    self.request(op);
                }
            }
            crate::sync::Plan::Full(req) => {
                self.log(Dir::Info, "sending the whole preset to the unit for a model or chain change");
                self.toast(
                    ToastKind::Info,
                    "Updating the unit",
                    "Model changes send the whole preset (about 4 s).",
                    None,
                );
                self.request(req);
            }
        }
        self.synced = Some(buf);
    }

    /// Stores the document as `name` in user slot `slot`, counted from 0. The whole preset is
    /// written to the edit buffer first and then moved into the slot, so the slot gets exactly what
    /// the editor shows even if the unit has changed preset in the meantime.
    pub fn store_to_slot(&mut self, name: &str, slot: usize) {
        if !self.is_ready() || self.unit_busy || slot >= SLOTS {
            return;
        }
        let Some(d) = &mut self.doc else { return };
        if d.buf.name() != Some(name) {
            d.begin("Rename");
            d.set_name(name);
        }
        let buf = d.buf.clone();
        self.log(Dir::Info, format!("storing \"{name}\" to user slot {:02}", slot + 1));
        self.request(crate::sync::full(&buf));
        self.request(Request::MoveComp { from: "preset".into(), to: format!("banks/user/{slot}") });
        self.synced = Some(buf.clone());
        self.store_pending = Some((slot, buf));
    }

    /// The unit has confirmed a store into user slot `n`. If the editor is waiting for that store,
    /// the slot and the open preset are marked as stored.
    pub(super) fn on_stored(&mut self, n: usize) {
        // A reply for another slot is for a different store, so the pending one keeps waiting.
        if self.store_pending.as_ref().is_none_or(|(slot, _)| *slot != n) {
            return;
        }
        let Some((_, buf)) = self.store_pending.take() else { return };
        self.unit_slot = Some(n);
        let s = &mut self.lib.user[n];
        *s = SlotState { requested: s.requested, fresh: true, ..SlotState::from_preset(buf.clone()) };
        self.user_bank_changed();
        if let Some(d) = &mut self.doc
            && d.buf == buf
        {
            d.source = Source::User(n);
            d.mark_stored();
        }
        self.log(Dir::Info, format!("stored user slot {:02}", n + 1));
        self.toast(
            ToastKind::Success,
            "Stored",
            format!(
                "{} is now in user slot {:02}.",
                buf.name().filter(|s| !s.is_empty()).unwrap_or("The preset"),
                n + 1
            ),
            None,
        );
        self.lib.scroll_to = Some(n);
    }

    /// Run one queued action. While the unit is busy, actions that change the preset or the unit
    /// are ignored.
    pub(super) fn apply(&mut self, a: Action) {
        if self.unit_busy && changes_doc_or_unit(&a) {
            // Controls are disabled while the unit is busy, and edits are not queued.
            self.log(Dir::Info, format!("{} ignored while the unit is busy", a.name()));
            return;
        }
        match a {
            Action::Connect => self.retry_connect(),
            Action::Disconnect => self.stop_link(false),
            Action::WorkOffline => self.stop_link(true),
            Action::Open(src) => self.open_source(src),
            Action::LoadToUnit(src) => self.load_to_unit(src),
            Action::RenameRow { src, name } => {
                if self.doc.as_ref().is_none_or(|d| d.source != src) {
                    self.open_source(src.clone());
                }
                // An unread slot opens when its read arrives, and the rename is not kept for it.
                if self.doc.as_ref().is_some_and(|d| d.source == src) {
                    self.dialog = Some(Dialog::Rename { name });
                }
            }
            Action::Undo => {
                if let Some(d) = &mut self.doc
                    && let Some(l) = d.undo()
                {
                    self.log(Dir::Info, format!("undo: {l}"));
                }
            }
            Action::Redo => {
                if let Some(d) = &mut self.doc
                    && let Some(l) = d.redo()
                {
                    self.log(Dir::Info, format!("redo: {l}"));
                }
            }
            Action::SelectBlock(i) => {
                if let Some(d) = &mut self.doc {
                    d.selected = i;
                }
            }
            Action::ToggleBlock(key, from) => self.toggle_block(key, from),
            Action::Reorder(from, to) => {
                let Some(d) = &mut self.doc else { return };
                d.begin("Reorder chain");
                d.reorder(from, to);
            }
            Action::SetParam { key, param, value, begin } => {
                let label = crate::labels::label(&param);
                if param == "CABINET" && !self.cabinet_ok(&key, value) {
                    self.log(Dir::Warn, format!("refused: cabinet {value} is not allowed for slot {key}"));
                    return;
                }
                let Some(d) = &mut self.doc else { return };
                if begin {
                    d.begin(label);
                }
                if let Some(path) = d.set_param(&key, &param, value) {
                    self.gesture = Some(path);
                }
            }
            Action::SetLevel { value, begin } => {
                let Some(d) = &mut self.doc else { return };
                if begin {
                    d.begin("Preset level");
                }
                self.gesture = Some(d.set_level(value));
            }
            Action::Assign { ctrl, link } => {
                if let Some(l) = &link
                    && !self.link_ok(&ctrl, l)
                {
                    self.log(Dir::Warn, format!("refused: {l} is not a valid target for {ctrl}"));
                    return;
                }
                let Some(d) = &mut self.doc else { return };
                d.begin(format!("Assign {}", crate::doc::ctrl_name(&ctrl)));
                d.assign(&ctrl, link);
            }
            Action::CtrlField { ctrl, field, value, begin } => {
                let Some(d) = &mut self.doc else { return };
                if begin {
                    d.begin(format!("{} {field}", crate::doc::ctrl_name(&ctrl)));
                }
                d.set_ctrl_field(&ctrl, &field, value);
            }
            Action::PickerApply(id) => self.picker_apply(&id),
            Action::PickerUse => self.picker_use(),
            Action::PickerCancel => {
                if let Some(pk) = self.picker.take() {
                    self.picker_restore(&pk);
                }
            }
            Action::ResetBlock(key) => self.reset_block(&key),
            Action::CopyPreset => {
                if let Some(d) = &self.doc {
                    self.clipboard = Some(d.buf.clone());
                    self.ctx.copy_text(d.buf.to_json());
                    self.toast(ToastKind::Info, "Preset copied", d.buf.name().unwrap_or("").to_owned(), None);
                }
            }
            Action::PastePreset => self.paste_preset(),
            Action::SaveFile { path, what } => self.save_preset_file(&path, what.as_ref()),
            Action::SaveInPlace => self.save_in_place(),
            Action::OpenPath(path) => self.open_path(path),
            Action::StartBackup(path) => self.start_backup(path),
            Action::StartRestore => self.start_restore(),
            Action::ShowConsole => self.console.open = true,
        }
    }

    /// Disconnects at the user's request and stays disconnected until Connect. With `offline` the
    /// app also works offline, showing the Files tab and no connection-lost notice.
    fn stop_link(&mut self, offline: bool) {
        self.auto_connect_on = false;
        self.recovering = false;
        self.resume_read_all = None;
        self.disconnect();
        self.offline = offline;
        if offline {
            self.conn_lost = false;
            self.lib.tab = LibTab::Files;
        }
    }

    /// Turns block `key` of the open preset on or off as one undo step.
    fn toggle_block(&mut self, key: String, from: ToggleFrom) {
        let Some(d) = &mut self.doc else { return };
        let chain = d.chain();
        let Some(pos) = chain.iter().position(|s| s.key == key) else {
            self.trace(format!("toggle from the {}: block {key} is not in the open preset", from.name()));
            return;
        };
        let slot = chain[pos].clone();
        let Some(en) = slot.enabled else { return };
        let v = if en == 0 { 1 } else { 0 };
        let name = self.model_name(&slot);
        if cfg!(feature = "dev-trace") {
            let synced = self.synced.as_ref().map_or("nothing", |s| s.name().unwrap_or("?"));
            self.trace(format!(
                "toggle from the {}: block {key}, place {} of {}, {name} ENABLE {en} to {v}, last synced \"{synced}\", re-read {}",
                from.name(),
                pos + 1,
                chain.len(),
                if self.reread.is_some() { "running" } else { "idle" },
            ));
        }
        let d = self.doc.as_mut().expect("no preset is open");
        d.begin(format!("{} {name}", if v == 1 { "Turn on" } else { "Turn off" }));
        d.set_param(&key, "ENABLE", v);
    }

    /// Close the picker, applying its chosen model when that is not the current one.
    fn picker_use(&mut self) {
        if let Some(pk) = self.picker.clone() {
            let current = self.picker_current(&pk);
            if let Some(c) = pk.chosen.as_ref().filter(|c| Some(*c) != current.as_ref()) {
                self.picker_apply(c);
            }
        }
        if let Some(pk) = self.picker.take() {
            self.picker_summary(&pk);
        }
    }

    /// Sets every parameter of block `key` to its model's default as one undo step.
    fn reset_block(&mut self, key: &str) {
        let Some(slot) = self.open_slot(key) else { return };
        let Some(model) = self.model_of(&slot).map(|(_, m)| m.clone()) else { return };
        let d = self.doc.as_mut().expect("no preset is open");
        d.begin(format!("Reset {}", model.display_name));
        d.reset_block(key, &model);
    }

    /// Replaces the open preset with the copied one as one undo step.
    fn paste_preset(&mut self) {
        if let (Some(clip), true) = (self.clipboard.clone(), self.doc.is_some()) {
            let clip = self.normalized("pasted preset", clip);
            let d = self.doc.as_mut().expect("no preset is open");
            d.begin("Paste preset");
            d.buf = clip;
        }
    }

    fn open_source(&mut self, src: Source) {
        if matches!(src, Source::File(..)) {
            if self.doc.as_ref().is_some_and(|d| d.source == src) {
                // Open already, with whatever edits it has.
                return;
            }
            if let Some(d) = self.take_file_edits(&src) {
                // Its edits, kept in memory since it was last open.
                self.set_doc(d);
                self.synced = None;
                return;
            }
        }
        self.read_first(&src);
        let preset = match &src {
            Source::User(n) => self.lib.user[*n].preset.clone(),
            Source::Factory(n) => self.lib.factory[*n].preset.clone(),
            Source::EditBuffer => {
                self.request(edit_buffer_read());
                None
            }
            Source::File(path, idx) => match idx {
                Some(i) => self
                    .lib
                    .expanded
                    .iter()
                    .find(|(p, _)| p.to_string_lossy() == *path)
                    .and_then(|(_, v)| v.get(*i).cloned()),
                None => match files::read_preset_file(path) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        self.log(Dir::Error, format!("{path}: {e}"));
                        self.toast(ToastKind::Error, "Could not open file", e.to_string(), None);
                        None
                    }
                },
            },
        };
        if let Some(p) = preset {
            let p = self.normalized(&source_label(&src), p);
            self.set_doc(Doc::new(src.clone(), p));
            self.synced = None;
            self.attach_doc_to_unit();
        }
    }

    /// Reads a bank slot ahead of everything else when the user opens it and the copy may differ
    /// from the unit. A slot that has never been read opens when the read arrives.
    fn read_first(&mut self, src: &Source) {
        if !self.is_ready() {
            return;
        }
        let (bank, n) = match src {
            Source::User(n) => ("user", *n),
            Source::Factory(n) => ("factory", *n),
            _ => return,
        };
        let s = &self.lib.bank_mut(bank)[n];
        if s.fresh {
            return;
        }
        if s.preset.is_none() {
            self.open_after_read = Some(src.clone());
        }
        if bank == "user" && s.preset.is_some() {
            // A saved copy exists. Check its change counter and read the whole preset only if it
            // has changed.
            self.check_user_slot(n, Priority::Interactive);
        } else {
            self.lib.bank_mut(bank)[n].requested = true;
            self.request_at(Request::ReadContainer(format!("banks/{bank}/{n}")), Priority::Interactive);
        }
    }

    fn open_path(&mut self, path: String) {
        let p = clean_path(&path).to_owned();
        if p.to_ascii_lowercase().ends_with(".rp360b") {
            match files::read_backup_file(&p) {
                Ok(presets) => {
                    self.log(Dir::Info, format!("opened backup {p}: {} presets", presets.len()));
                    let pb = PathBuf::from(&p);
                    if let Some(dir) = pb.parent() {
                        self.lib.files_dir = dir.to_path_buf();
                        self.lib.files_scanned = false;
                    }
                    self.lib.expanded.retain(|(x, _)| *x != pb);
                    self.lib.expanded.push((pb, presets));
                    self.lib.tab = LibTab::Files;
                }
                Err(e) => self.toast(ToastKind::Error, "Could not open backup", e.to_string(), None),
            }
        } else {
            self.act(Action::Open(Source::File(p, None)));
        }
    }
}

/// Actions that edit the document or load or store on the unit. They are ignored while the unit is
/// busy.
fn changes_doc_or_unit(a: &Action) -> bool {
    match a {
        Action::Open(src) => !matches!(src, Source::File(..)),
        Action::LoadToUnit(_) | Action::RenameRow { .. } => true,
        Action::Undo
        | Action::Redo
        | Action::ToggleBlock(..)
        | Action::Reorder(..)
        | Action::SetParam { .. }
        | Action::SetLevel { .. }
        | Action::Assign { .. }
        | Action::CtrlField { .. }
        | Action::PickerApply(_)
        | Action::PickerUse
        | Action::PickerCancel
        | Action::ResetBlock(_)
        | Action::PastePreset
        | Action::StartRestore => true,
        Action::Connect
        | Action::Disconnect
        | Action::WorkOffline
        | Action::SelectBlock(_)
        | Action::CopyPreset
        | Action::SaveFile { .. }
        | Action::SaveInPlace
        | Action::OpenPath(_)
        | Action::StartBackup(_)
        | Action::ShowConsole => false,
    }
}

/// Short description of a document source for log lines.
fn source_label(src: &Source) -> String {
    match src {
        Source::EditBuffer => "edit buffer".into(),
        Source::User(n) => format!("user slot {:02}", n + 1),
        Source::Factory(n) => format!("factory slot {:02}", n + 1),
        Source::File(path, Some(i)) => format!("{path} #{}", i + 1),
        Source::File(path, None) => path.clone(),
    }
}
