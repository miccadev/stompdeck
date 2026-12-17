// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — the actions that write to the unit
// Copyright (C) 2026 Micca Dev
//
// Every action the user starts that writes to the unit's memory begins here. Store and Restore
// all overwrite stored presets, so they ask in their own dialog first. Loading into the edit
// buffer, renaming and live edits go out at once.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Entry points of the actions that write to the unit.
//!
//! Store, Rename and Restore all start from the toolbar, and Load to device and Rename also from
//! the library. Edits to knobs, switches, names, assignments and block order, the master level
//! and the USB audio levels are sent as they are made.

use crate::app::{Action, Dialog, EditorApp};
use crate::doc::Source;

impl EditorApp {
    /// Opens the Store dialog for the open preset, from the toolbar or Ctrl+S.
    pub fn ask_store(&mut self) {
        if self.doc.is_none() {
            return;
        }
        self.dialog = Some(Dialog::Store { name: self.doc_name(), slot: self.doc_slot().unwrap_or(0) });
    }

    /// Opens the Rename dialog for the open preset, from the toolbar or F2.
    pub fn ask_rename(&mut self) {
        if self.doc.is_none() {
            return;
        }
        self.dialog = Some(Dialog::Rename { name: self.doc_name() });
    }

    /// Opens the Restore dialog with the backup chosen last. With none chosen yet, the file dialog
    /// opens on top of it to pick one.
    pub fn ask_restore(&mut self) {
        self.dialog = Some(Dialog::Restore { confirmed: false });
        if self.restore_src.is_none() {
            self.open_file_dialog(crate::file_dialog::Purpose::Restore);
        }
    }

    /// Load to device from the library puts the preset into the unit's edit buffer without storing
    /// it.
    pub fn load_row(&mut self, src: Source) {
        self.act(Action::LoadToUnit(src));
    }

    /// Rename from the library's context menu or a double-click on a user slot. Opens the row,
    /// then asks for the new name.
    pub fn rename_row(&mut self, src: Source, name: String) {
        self.act(Action::RenameRow { src, name });
    }
}
