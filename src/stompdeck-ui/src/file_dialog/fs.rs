// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — what the file dialog reads from and writes to
// Copyright (C) 2026 Micca Dev
//
// The file dialog reaches the disk only through the `FileSystem` trait. The real one is in
// `real.rs`, and tests use `MemFs` from `mem.rs`, a file system held in memory.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The `FileSystem` trait the file dialog works through, and the types it returns.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// One item of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Name as shown. A shortcut to a folder shows without `.lnk`.
    pub name: String,
    /// Where it leads, which for a shortcut to a folder is the target.
    pub path: PathBuf,
    /// Set for a folder or a shortcut to one.
    pub is_dir: bool,
    /// Size in bytes, for files only.
    pub size: Option<u64>,
    /// Last change, if the file system reports it.
    pub modified: Option<SystemTime>,
    /// `modified` in the user's date and time format.
    pub modified_text: String,
    /// A hidden or system item, which is never shown.
    pub hidden: bool,
    /// A shortcut to a folder. `path` is its target, so it is never renamed here.
    pub link: bool,
}

/// Icon of a sidebar place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceIcon {
    /// The default folder for files, shown with a star.
    Default,
    Desktop,
    Documents,
    Downloads,
    Music,
    Drive,
    Cloud,
    Recent,
}

/// A sidebar entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// Name shown in the sidebar.
    pub label: String,
    /// Folder it opens.
    pub path: PathBuf,
    /// Its icon.
    pub icon: PlaceIcon,
}

/// The places Windows names, the known folders and the contents of This PC.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Places {
    /// Desktop, Documents, Downloads and Music, where they exist.
    pub known: Vec<Place>,
    /// Every drive, then OneDrive when there is one.
    pub drives: Vec<Place>,
}

/// The file system as the dialog sees it. Any call may be slow, for example on an offline network
/// drive, so the dialog lists folders off the UI thread.
pub trait FileSystem: Send + Sync {
    /// The items of `dir` with hidden ones marked, or a message saying why it cannot be read.
    fn list(&self, dir: &Path) -> Result<Vec<Entry>, String>;
    /// Known folders and drives. Labels can take a moment, so this runs off the UI thread.
    fn places(&self) -> Places;
    fn is_dir(&self, p: &Path) -> bool;
    fn is_file(&self, p: &Path) -> bool;
    /// Makes one folder in an existing parent.
    fn create_dir(&self, p: &Path) -> Result<(), String>;
    /// Makes a folder and any missing parents. Used only for the app's own default folder.
    fn create_dir_all(&self, p: &Path) -> Result<(), String>;
    fn rename(&self, from: &Path, to: &Path) -> Result<(), String>;
}

#[cfg(any(test, feature = "dev-tools"))]
pub use super::mem::MemFs;
