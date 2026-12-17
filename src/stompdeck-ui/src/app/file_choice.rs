// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — choosing files and folders
// Copyright (C) 2026 Micca Dev
//
// Opens the app's own file dialog for each file action with the right mode, start folder and
// proposed name, then acts on the choice. Each action remembers its own folder and window size,
// and the last folders used appear in the sidebar.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::{Path, PathBuf};

use super::{Action, Dialog, Dir, EditorApp, LibTab, ToastKind};
use crate::doc::Source;
use crate::file_dialog::names::same_path;
use crate::file_dialog::state::Opening;
use crate::file_dialog::{FileDialog, Mode, Outcome, Purpose};
use crate::folders::SaveKind;

/// How many recent folders the sidebar lists.
const RECENT_MAX: usize = 5;

impl EditorApp {
    /// Open the file dialog for `purpose` with its usual start folder and proposed name.
    pub fn open_file_dialog(&mut self, purpose: Purpose) {
        self.ensure_default_folder();
        let default = self.default_folder();
        let remembered = self
            .dialog_places
            .get(purpose.key())
            .and_then(|p| p.dir.as_ref())
            .map(PathBuf::from)
            .filter(|p| p.is_absolute());
        let (start, name) = match &purpose {
            Purpose::OpenFile | Purpose::Restore if remembered.is_some() => {
                (remembered.clone().unwrap_or_default(), String::new())
            }
            Purpose::OpenFile => (default.clone(), String::new()),
            Purpose::Restore => (self.save_dir(SaveKind::Backup), String::new()),
            Purpose::OpenFolder => (self.lib.files_dir.clone(), String::new()),
            Purpose::SaveAs => {
                let name = self.doc.as_ref().map(|_| self.doc_name()).unwrap_or_default();
                (self.save_dir(SaveKind::SaveAs), preset_file_name(&name))
            }
            Purpose::Export(_) => (self.save_dir(SaveKind::Export), String::new()),
            Purpose::Backup => {
                let current = match &self.dialog {
                    Some(Dialog::Backup { path, .. }) => PathBuf::from(path),
                    _ => PathBuf::from(self.default_backup_path()),
                };
                let dir = current.parent().map_or_else(|| self.save_dir(SaveKind::Backup), Path::to_path_buf);
                let name = current.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                (dir, name)
            }
            Purpose::DefaultFolder => (default.clone(), String::new()),
        };
        self.show_file_dialog(purpose, start, name);
    }

    /// Export as file from the library, proposing the preset's name as the file name.
    pub fn ask_export(&mut self, src: Source, name: &str) {
        self.ensure_default_folder();
        let start = self.save_dir(SaveKind::Export);
        self.show_file_dialog(Purpose::Export(src), start, preset_file_name(name));
    }

    /// Opens the dialog in `start` with `name` in the name field. If `start` cannot be read, the
    /// dialog falls back to the default folder, or to Documents when `start` is the default folder.
    fn show_file_dialog(&mut self, purpose: Purpose, start: PathBuf, name: String) {
        let default = self.default_folder();
        let fallback =
            if same_path(&start, &default) { crate::folders::documents_dir() } else { Some(default.clone()) };
        let size = self.dialog_places.get(purpose.key()).and_then(|p| p.size);
        self.log(Dir::Info, format!("file dialog: {} in {}", purpose.key(), start.display()));
        let opening = Opening {
            start,
            fallback,
            name,
            default_folder: default,
            recent: self.recent_folders.clone(),
            size,
        };
        self.file_dialog = Some(FileDialog::new(purpose, self.file_system.clone(), opening));
    }

    /// Draw the open file dialog and act on its result.
    pub(crate) fn file_dialog_layer(&mut self, ctx: &eframe::egui::Context) {
        let Some(d) = &mut self.file_dialog else { return };
        d.show(ctx);
        if let Some(outcome) = d.result.take() {
            self.finish_file_dialog(outcome);
        }
    }

    /// Remembers the closed dialog's size and folder, then does what it was opened for.
    pub(crate) fn finish_file_dialog(&mut self, outcome: Outcome) {
        let Some(d) = self.file_dialog.take() else { return };
        let place = self.dialog_places.entry(d.purpose.key().to_owned()).or_default();
        place.size = Some(d.size);
        let Outcome::Picked(path) = outcome else { return };
        let folder =
            if d.mode() == Mode::Folder { Some(path.clone()) } else { path.parent().map(Path::to_path_buf) };
        if let Some(f) = &folder {
            place.dir = Some(f.to_string_lossy().into_owned());
            self.recent_folders.retain(|r| !same_path(r, f));
            self.recent_folders.insert(0, f.clone());
            self.recent_folders.truncate(RECENT_MAX);
        }
        let shown = path.to_string_lossy().into_owned();
        match d.purpose {
            Purpose::OpenFile => self.act(Action::OpenPath(shown)),
            Purpose::OpenFolder => {
                self.lib.files_dir = path;
                self.lib.files_scanned = false;
                self.lib.tab = LibTab::Files;
            }
            Purpose::SaveAs => self.act(Action::SaveFile { path: shown, what: None }),
            Purpose::Export(src) => self.act(Action::SaveFile { path: shown, what: Some(src) }),
            Purpose::Backup => {
                // The dialog has already asked about replacing an existing file.
                self.backup_replaces = self.file_system.is_file(&path).then(|| shown.clone());
                if let Some(Dialog::Backup { path: p, .. }) = &mut self.dialog {
                    *p = shown;
                }
            }
            Purpose::Restore => {
                if let Err(e) = self.load_restore_file(&shown) {
                    self.toast(ToastKind::Error, "Could not open backup", e, None);
                }
                if let Some(Dialog::Restore { confirmed }) = &mut self.dialog {
                    *confirmed = false;
                }
            }
            Purpose::DefaultFolder => {
                if let Err(e) = self.set_files_folder(&path) {
                    self.toast(ToastKind::Error, "Folder not used", e, None);
                }
            }
        }
    }

    /// Creates the default folder `Documents\Stompdeck` if it is in use and missing. It is the only
    /// folder the app creates on its own.
    pub(crate) fn ensure_default_folder(&mut self) {
        if self.files_folder.is_some() {
            return;
        }
        let dir = self.default_folder();
        if !self.file_system.is_dir(&dir)
            && let Err(e) = self.file_system.create_dir_all(&dir)
        {
            self.log(Dir::Error, format!("{}: folder not created: {e}", dir.display()));
        }
    }
}

/// Turns a preset name into a safe `.rp360p` file name.
pub(crate) fn preset_file_name(name: &str) -> String {
    let safe: String = name
        .trim()
        .chars()
        .map(|c| if c.is_alphanumeric() || " -_()".contains(c) { c } else { '-' })
        .collect();
    let file = if safe.trim().is_empty() { "preset".to_owned() } else { safe.trim().to_owned() };
    format!("{file}.rp360p")
}
