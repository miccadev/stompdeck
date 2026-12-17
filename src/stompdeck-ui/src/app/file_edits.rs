// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — edits of presets from files, Save, Save as and Export
// Copyright (C) 2026 Micca Dev
//
// A preset opened from a .rp360p or .rp360b file keeps its edits in memory while the app runs, so
// switching to another preset and back shows them again. The file on disk changes only through
// Save, Save as or Export. Closing the app drops unsaved edits without asking.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Keeps the edits of file presets in memory and saves them.

use stompdeck_core::files;
use stompdeck_core::model::DevicePreset;

use crate::app::{Action, Dir, EditorApp, ToastKind};
use crate::doc::{Doc, Source};
use crate::folders::SaveKind;

impl EditorApp {
    /// Opens `d` in the editor. A file preset it replaces keeps its edits in memory. Unstored edits
    /// to a preset from the unit are dropped, as they are on the unit itself.
    pub(crate) fn set_doc(&mut self, d: Doc) {
        if let Some(old) = self.doc.take() {
            self.keep_file_edits(old);
        }
        self.doc = Some(d);
    }

    /// Keeps a closed file preset in memory if it has edits.
    fn keep_file_edits(&mut self, old: Doc) {
        if !matches!(old.source, Source::File(..)) {
            return;
        }
        self.file_edits.retain(|d| d.source != old.source);
        if old.dirty() {
            self.file_edits.push(old);
        }
    }

    /// Takes the kept edits of file preset `src` out of memory so it can be opened again.
    pub(crate) fn take_file_edits(&mut self, src: &Source) -> Option<Doc> {
        let i = self.file_edits.iter().position(|d| d.source == *src)?;
        Some(self.file_edits.remove(i))
    }

    /// Whether preset `src` has unstored or unsaved edits, open or kept in memory.
    pub fn is_edited(&self, src: &Source) -> bool {
        self.doc.as_ref().is_some_and(|d| d.source == *src && d.dirty())
            || self.file_edits.iter().any(|d| d.source == *src)
    }

    /// Preset `src` as the app currently has it, edits included.
    pub fn current_preset(&self, src: &Source) -> Option<DevicePreset> {
        if let Some(d) = self.doc.iter().chain(&self.file_edits).find(|d| d.source == *src) {
            return Some(d.buf.clone());
        }
        match src {
            Source::User(n) => self.lib.user.get(*n)?.preset.clone(),
            Source::Factory(n) => self.lib.factory.get(*n)?.preset.clone(),
            Source::EditBuffer => None,
            Source::File(path, Some(i)) => self.bank_presets(path)?.get(*i).cloned(),
            Source::File(path, None) => files::read_preset_file(path).ok(),
        }
    }

    /// The presets of bank file `path` as opened in the Files tab, else as on disk.
    fn bank_presets(&self, path: &str) -> Option<Vec<DevicePreset>> {
        match self.lib.expanded.iter().find(|(p, _)| p.to_string_lossy() == path) {
            Some((_, v)) => Some(v.clone()),
            None => files::read_backup_file(path).ok(),
        }
    }

    /// The toolbar's Save. A preset from a file is saved in place, any other preset as a new file.
    pub fn save_file(&mut self) {
        match self.doc.as_ref().map(|d| &d.source) {
            None => {}
            Some(Source::File(..)) => self.act(Action::SaveInPlace),
            Some(_) => self.ask_save_as(),
        }
    }

    /// Ctrl+S saves a file preset in place. For a preset from the unit it opens the Store dialog
    /// while connected and saves a new file otherwise.
    pub fn save_or_store(&mut self) {
        match self.doc.as_ref().map(|d| &d.source) {
            None => {}
            Some(Source::File(..)) => self.act(Action::SaveInPlace),
            Some(_) if self.is_ready() => self.ask_store(),
            Some(_) => self.ask_save_as(),
        }
    }

    /// Opens the file dialog to save the open preset as a new `.rp360p` named after it.
    pub fn ask_save_as(&mut self) {
        if self.doc.is_some() {
            self.open_file_dialog(crate::file_dialog::Purpose::SaveAs);
        }
    }

    /// Saves the open preset's file in place. A `.rp360b` is rewritten as a whole bank with every
    /// edited preset in it.
    pub fn save_in_place(&mut self) {
        if let Some(Source::File(path, _)) = self.doc.as_ref().map(|d| d.source.clone()) {
            self.save_collection(&path);
        }
    }

    /// Writes `path` with every edit the app holds for it, which then count as saved.
    fn save_collection(&mut self, path: &str) {
        let of_path = |d: &&Doc| matches!(&d.source, Source::File(p, _) if p == path);
        let edits: Vec<(Option<usize>, DevicePreset)> = self
            .doc
            .iter()
            .chain(&self.file_edits)
            .filter(of_path)
            .filter_map(|d| match &d.source {
                Source::File(_, i) => Some((*i, d.buf.clone())),
                _ => None,
            })
            .collect();
        let bank = edits.iter().any(|(i, _)| i.is_some());
        let written = if bank {
            let Some(mut presets) = self.bank_presets(path) else {
                self.save_failed(path, "the bank file could not be read");
                return;
            };
            for (i, p) in edits.iter().filter_map(|(i, p)| Some((i.as_ref()?, p))) {
                if let Some(slot) = presets.get_mut(*i) {
                    *slot = p.clone();
                }
            }
            files::write_backup_file(path, &presets).map(|()| {
                if let Some((_, v)) = self.lib.expanded.iter_mut().find(|(p, _)| p.to_string_lossy() == path)
                {
                    *v = presets;
                }
            })
        } else {
            match edits.first() {
                Some((_, p)) => files::write_preset_file(path, p),
                None => return,
            }
        };
        if let Err(e) = written {
            self.save_failed(path, &e.to_string());
            return;
        }
        if let Some(d) = self.doc.as_mut().filter(|d| matches!(&d.source, Source::File(p, _) if p == path)) {
            d.mark_stored();
        }
        self.file_edits.retain(|d| !matches!(&d.source, Source::File(p, _) if p == path));
        self.log(Dir::Info, format!("saved {path}"));
        self.toast(ToastKind::Success, "Saved", path.to_owned(), None);
        self.lib.files_scanned = false;
    }

    fn save_failed(&mut self, path: &str, why: &str) {
        self.log(Dir::Error, format!("{path}: not saved: {why}"));
        self.toast(ToastKind::Error, "Save failed", format!("{path}: {why}"), None);
    }

    /// Writes a `.rp360p` at `path`. Export passes the library row `what` with its current edits,
    /// and Save as passes `None` for the open preset. A file preset saved as a new file is then
    /// shown as that file, while any other preset keeps its source and its edits.
    pub(crate) fn save_preset_file(&mut self, path: &str, what: Option<&Source>) {
        let kind = if what.is_some() { SaveKind::Export } else { SaveKind::SaveAs };
        let target = std::path::PathBuf::from(path);
        let preset = match what {
            Some(src) => self.current_preset(src),
            None => self.doc.as_ref().map(|d| d.buf.clone()),
        };
        let Some(preset) = preset else { return };
        if let Err(e) = files::write_preset_file(path, &preset) {
            self.save_failed(path, &e.to_string());
            return;
        }
        self.wrote_to(kind, &target);
        let here = Source::File(path.to_owned(), None);
        if let Some(d) = self.doc.as_mut()
            && d.buf == preset
            && (d.source == here || (what.is_none() && matches!(d.source, Source::File(..))))
        {
            d.source = here.clone();
            d.mark_stored();
        }
        // Kept edits of this file that match what was written count as saved.
        self.file_edits.retain(|d| !(d.source == here && d.buf == preset));
        self.log(Dir::Info, format!("saved {path}"));
        self.toast(ToastKind::Success, "Saved to file", path.to_owned(), None);
        self.lib.files_scanned = false;
    }
}
