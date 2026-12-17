// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — file dialog actions
// Copyright (C) 2026 Micca Dev
//
// The file dialog's primary action under its Open, Save and Folder rules, the Replace
// question, Cancel, New folder and inline rename.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::{Path, PathBuf};

use super::{After, FileDialog, Focus, Rename};
use crate::file_dialog::names::{self, Loc};
use crate::file_dialog::{Mode, Outcome};

impl FileDialog {
    /// Whether the primary button can be pressed.
    pub fn can_commit(&self) -> bool {
        match self.mode() {
            Mode::Folder => self.folder_choice().is_some(),
            _ => !self.name.trim().is_empty() || self.selected_entry().is_some_and(|e| e.is_dir),
        }
    }

    /// The folder that Folder mode picks, which is the selected folder or else the open one.
    pub fn folder_choice(&self) -> Option<PathBuf> {
        match self.selected_entry().filter(|e| e.is_dir) {
            Some(e) => Some(e.path.clone()),
            None => self.loc.dir().map(Path::to_path_buf),
        }
    }

    /// Runs the primary action, Open, Save or Select folder.
    pub fn commit(&mut self) {
        self.name_error = None;
        match self.mode() {
            Mode::Folder => {
                if let Some(p) = self.folder_choice() {
                    self.result = Some(Outcome::Picked(p));
                }
            }
            Mode::Open | Mode::Save => {
                let typed = self.name.trim().to_owned();
                if typed.is_empty() {
                    if let Some(e) = self.selected_entry().filter(|e| e.is_dir).cloned() {
                        self.navigate(Loc::Dir(e.path));
                    }
                    return;
                }
                let (folder, name) = names::split_typed(&typed);
                if let Some(folder) = folder {
                    match names::parse_typed(&folder, &self.loc) {
                        Some(to @ Loc::Dir(_)) => {
                            self.name = name.clone();
                            self.go(to, After::Pick(name), true);
                        }
                        _ => self.name_error = Some("Choose a folder first.".into()),
                    }
                    return;
                }
                if self.mode() == Mode::Open {
                    self.commit_open(&name);
                } else {
                    self.commit_save(&name);
                }
            }
        }
    }

    fn commit_open(&mut self, name: &str) {
        match self.entry(name).cloned() {
            Some(e) if e.is_dir => self.navigate(Loc::Dir(e.path)),
            Some(e) => self.result = Some(Outcome::Picked(e.path)),
            None => self.name_error = Some(format!("“{name}” was not found in {}.", self.loc.name())),
        }
    }

    /// The extension Save adds, from the purpose's file type.
    fn save_extension(&self) -> &'static str {
        self.filters().get(self.filter).and_then(|f| f.exts.first().copied()).unwrap_or("")
    }

    fn commit_save(&mut self, name: &str) {
        let Some(dir) = self.loc.dir().map(Path::to_path_buf) else {
            self.name_error = Some("Choose a folder to save in.".into());
            return;
        };
        let trimmed = name.trim().trim_end_matches([' ', '.']);
        if let Some(e) = self.entry(name.trim()).filter(|e| e.is_dir).cloned() {
            self.name.clear();
            self.navigate(Loc::Dir(e.path));
            return;
        }
        if let Some(problem) = names::name_problem(trimmed) {
            self.name_error = Some(problem);
            return;
        }
        let file = names::with_extension(trimmed, self.save_extension());
        self.name = file.clone();
        match self.entry(&file).cloned() {
            Some(e) if e.is_dir => self.name_error = Some(format!("“{file}” is a folder.")),
            Some(e) => {
                self.replace = Some(e.path);
            }
            None => self.result = Some(Outcome::Picked(dir.join(&file))),
        }
    }

    /// Acts on the answer to the Replace question.
    pub fn answer_replace(&mut self, replace: bool) {
        if let Some(p) = self.replace.take()
            && replace
        {
            self.result = Some(Outcome::Picked(p));
        } else {
            self.focus_request = Some(Focus::Name);
        }
    }

    /// A typed path turned out to be a file.
    pub(super) fn typed_file(&mut self, path: PathBuf) {
        match self.mode() {
            Mode::Open => self.result = Some(Outcome::Picked(path)),
            Mode::Save => {
                if let Some(dir) = path.parent() {
                    self.address = None;
                    self.name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    self.replace = Some(path.clone());
                    if self.loc.dir() != Some(dir) {
                        self.navigate(Loc::Dir(dir.to_path_buf()));
                    }
                }
            }
            Mode::Folder => self.error = Some(format!("“{}” is not a folder.", path.display())),
        }
    }

    /// Closes the dialog without a choice.
    pub fn cancel(&mut self) {
        self.result = Some(Outcome::Cancelled);
    }

    // ---- new folder and rename ------------------------------------------------

    /// New folder is offered when saving or choosing a folder inside a real folder.
    pub fn can_new_folder(&self) -> bool {
        self.mode() != Mode::Open && self.loc.dir().is_some()
    }

    /// Adds an inline row for a new folder, ready to be named. The folder is made when its name
    /// is confirmed.
    pub fn new_folder(&mut self) {
        if !self.can_new_folder() {
            return;
        }
        let text = (1..)
            .map(|n| if n == 1 { "New folder".to_owned() } else { format!("New folder ({n})") })
            .find(|n| self.entry(n).is_none())
            .unwrap_or_default();
        self.rename = Some(Rename { from: None, text });
        self.focus = Focus::Rename;
        self.focus_request = Some(Focus::Rename);
        self.scroll_to_selected = true;
    }

    /// Starts renaming the selected file or folder inline. Shortcuts and drives are not renamed.
    pub fn start_rename(&mut self) {
        let Some(e) = self.selected_entry().cloned() else { return };
        if e.link || self.loc.dir().is_none() {
            return;
        }
        self.rename = Some(Rename { from: Some(e.name.clone()), text: e.name });
        self.focus = Focus::Rename;
        self.focus_request = Some(Focus::Rename);
    }

    /// Makes the new folder or renames the item when the rename field is confirmed.
    pub fn commit_rename(&mut self) {
        let (Some(r), Some(dir)) = (self.rename.clone(), self.loc.dir().map(Path::to_path_buf)) else {
            return;
        };
        let text = r.text.trim().to_owned();
        if r.from.as_deref() == Some(text.as_str()) {
            self.cancel_rename();
            return;
        }
        if let Some(p) = names::name_problem(&text) {
            self.error = Some(p);
            return;
        }
        let done = match &r.from {
            None => self.fs.create_dir(&dir.join(&text)),
            Some(from) => self.fs.rename(&dir.join(from), &dir.join(&text)),
        };
        match done {
            Ok(()) => {
                self.rename = None;
                self.error = None;
                self.focus = Focus::List;
                self.focus_request = Some(Focus::List);
                self.go(self.loc.clone(), After::Refresh { select: Some(text) }, false);
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Ends an inline rename or New folder without a change.
    pub fn cancel_rename(&mut self) {
        self.rename = None;
        self.focus = Focus::List;
        self.focus_request = Some(Focus::List);
    }
}
