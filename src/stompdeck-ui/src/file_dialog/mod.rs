// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — the app's own file dialog
// Copyright (C) 2026 Micca Dev
//
// One dialog for every file and folder choice of the app, in the app's theme and working like the
// Windows dialog. It has an Open, a Save and a Folder mode, and each action of the app sets its own
// title, file types and button label.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! [`FileDialog`] keeps its state in `state` and draws itself in `view`. It reads the disk through
//! [`fs::FileSystem`], which is [`real::RealFs`] in the app and `MemFs`, held in memory, in tests
//! and screenshots. The app opens one for a [`Purpose`] and acts on its [`Outcome`].

pub mod fs;
#[cfg(any(test, feature = "dev-tools"))]
mod mem;
pub mod names;
pub mod real;
pub mod state;
mod view;

#[cfg(test)]
mod tests;

use std::path::PathBuf;

pub use state::FileDialog;

use crate::doc::Source;

/// What the dialog chooses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// An existing file.
    Open,
    /// A file to write. If it exists, the user is asked before it is replaced.
    Save,
    /// A folder.
    Folder,
}

/// One entry of the file type list. `exts` are lower case without the dot, and empty means all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Filter {
    pub label: &'static str,
    pub exts: &'static [&'static str],
}

pub const STOMPDECK_FILES: Filter =
    Filter { label: "Stompdeck files (*.rp360p; *.rp360b)", exts: &["rp360p", "rp360b"] };
pub const PRESET: Filter = Filter { label: "Stompdeck preset (*.rp360p)", exts: &["rp360p"] };
pub const BANK: Filter = Filter { label: "Stompdeck bank (*.rp360b)", exts: &["rp360b"] };
pub const ALL_FILES: Filter = Filter { label: "All files (*.*)", exts: &[] };

/// The app action a dialog is for.
#[derive(Debug, Clone, PartialEq)]
pub enum Purpose {
    /// Open in the toolbar, for a preset or a bank.
    OpenFile,
    /// The Files tab's folder.
    OpenFolder,
    /// Save as, for the open preset.
    SaveAs,
    /// Export as file, from this library row.
    Export(Source),
    /// Where Backup all writes the bank file.
    Backup,
    /// The backup that Restore all reads.
    Restore,
    /// The default folder for files, chosen in the settings.
    DefaultFolder,
}

impl Purpose {
    /// Settings key. Size and last folder are remembered per action.
    pub fn key(&self) -> &'static str {
        match self {
            Purpose::OpenFile => "open",
            Purpose::OpenFolder => "open-folder",
            Purpose::SaveAs => "save-as",
            Purpose::Export(_) => "export",
            Purpose::Backup => "backup",
            Purpose::Restore => "restore",
            Purpose::DefaultFolder => "default-folder",
        }
    }

    pub fn mode(&self) -> Mode {
        match self {
            Purpose::OpenFile | Purpose::Restore => Mode::Open,
            Purpose::SaveAs | Purpose::Export(_) | Purpose::Backup => Mode::Save,
            Purpose::OpenFolder | Purpose::DefaultFolder => Mode::Folder,
        }
    }

    pub fn title(&self) -> &'static str {
        match self {
            Purpose::OpenFile => "Open preset or bank",
            Purpose::OpenFolder => "Open folder",
            Purpose::SaveAs => "Save preset as",
            Purpose::Export(_) => "Export preset as file",
            Purpose::Backup => "Save backup as",
            Purpose::Restore => "Open backup to restore",
            Purpose::DefaultFolder => "Choose default folder",
        }
    }

    pub fn filters(&self) -> &'static [Filter] {
        match self {
            Purpose::OpenFile => &[STOMPDECK_FILES, PRESET, BANK, ALL_FILES],
            Purpose::SaveAs | Purpose::Export(_) => &[PRESET],
            Purpose::Backup => &[BANK],
            Purpose::Restore => &[BANK, ALL_FILES],
            Purpose::OpenFolder | Purpose::DefaultFolder => &[],
        }
    }

    /// Label of the primary button.
    pub fn primary(&self) -> &'static str {
        match self.mode() {
            Mode::Open => "Open",
            Mode::Save => "Save",
            Mode::Folder => "Select folder",
        }
    }
}

/// How the dialog ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The file or folder chosen. A Save target may exist if the user agreed to replace it.
    Picked(PathBuf),
    Cancelled,
}
