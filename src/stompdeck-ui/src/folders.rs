// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — where files are written
// Copyright (C) 2026 Micca Dev
//
// Picks the folders file dialogs start in. Each save action starts where it last wrote, else in
// the default folder for files. It never starts in the program folder or the working directory,
// which depends on how the app was started. Backups get a dated name that never overwrites a file.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::{Path, PathBuf};

use crate::app::{Dir, EditorApp};
use crate::clock::LocalTime;

/// The dated name of a bank backup, `user-bank-YYYY-MM-DD.rp360b`.
pub fn default_name(date: LocalTime) -> String {
    format!("user-bank-{:04}-{:02}-{:02}.rp360b", date.year, date.month, date.day)
}

/// Returns `path` if it is free, otherwise the same name with the first free number in brackets,
/// starting at 2.
pub fn free_path(path: &Path) -> PathBuf {
    free_path_with(path, |p| p.exists())
}

/// Like [`free_path`], with the existence check passed in so tests can use a list of names.
pub(crate) fn free_path_with(path: &Path, exists: impl Fn(&Path) -> bool) -> PathBuf {
    if !exists(path) {
        return path.to_path_buf();
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let dir = path.parent().unwrap_or(Path::new(""));
    (2u32..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !exists(p))
        .expect("no unused file name was found")
}

/// The default folder for files. That is `chosen` from Settings if it is a full path, otherwise
/// `Stompdeck` inside Documents, or inside the app's data folder if Windows has no Documents.
pub fn default_folder(chosen: Option<&Path>, documents: Option<PathBuf>) -> PathBuf {
    match chosen {
        Some(c) if is_full(c) => c.to_path_buf(),
        _ => documents.unwrap_or_else(crate::app::data_dir).join("Stompdeck"),
    }
}

/// The folder a save dialog starts in. That is `last`, where the action last wrote, while it
/// exists and is not in `avoid`, otherwise `fallback`.
pub fn start_dir(last: Option<&Path>, fallback: PathBuf, avoid: &[PathBuf]) -> PathBuf {
    match last {
        Some(l) if l.is_dir() && is_full(l) && !avoid.iter().any(|a| same_dir(a, l)) => l.to_path_buf(),
        _ => fallback,
    }
}

/// The program folder and the working directory, where a save dialog never starts on its own.
pub fn avoided() -> Vec<PathBuf> {
    program_dir().into_iter().chain(std::env::current_dir().ok()).collect()
}

/// The Backups folder inside the default folder, where backups go unless the user picks another.
pub fn backup_dir(default_folder: &Path) -> PathBuf {
    default_folder.join("Backups")
}

/// True for a path with a drive or share and a root, such as `C:\x` or `\\server\share\x`.
fn is_full(p: &Path) -> bool {
    p.is_absolute()
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// The folder of the running program.
pub fn program_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

/// The user's Documents folder, wherever Windows keeps it. Tests get a temp folder instead, so
/// they never write into the user's Documents.
pub fn documents_dir() -> Option<PathBuf> {
    if cfg!(test) {
        return Some(std::env::temp_dir().join("stompdeck-test-documents"));
    }
    #[cfg(windows)]
    if let Some(p) = crate::win::known_folder(&crate::win::DOCUMENTS) {
        return Some(p);
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join("Documents"))
}

/// A dated path for a new backup in `dir` that never names an existing file. The folder itself is
/// created when the backup is written.
pub fn new_backup_path(dir: &Path, date: LocalTime) -> PathBuf {
    free_path(&dir.join(default_name(date)))
}

/// What a save dialog is for. Each kind starts in the folder it last wrote to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveKind {
    /// Save as, which writes the open preset to a new `.rp360p` file.
    SaveAs,
    /// Export as file, from the library.
    Export,
    /// Backup all, which writes a `.rp360b` file to the Backups folder by default.
    Backup,
}

impl EditorApp {
    /// The user's Documents folder, or the one a test sets.
    fn documents(&self) -> Option<PathBuf> {
        #[cfg(test)]
        if let Some(d) = &self.hooks.documents {
            return Some(d.clone());
        }
        documents_dir()
    }

    /// The default folder for files, from Settings or else in Documents.
    pub fn default_folder(&self) -> PathBuf {
        default_folder(self.files_folder.as_deref(), self.documents())
    }

    /// The folder the save dialog for `kind` starts in.
    pub fn save_dir(&self, kind: SaveKind) -> PathBuf {
        let base = self.default_folder();
        let (last, fallback) = match kind {
            SaveKind::SaveAs => (self.last_save_dir.as_deref(), base),
            SaveKind::Export => (self.last_export_dir.as_deref(), base),
            SaveKind::Backup => (self.last_backup_dir.as_deref(), backup_dir(&base)),
        };
        start_dir(last, fallback, &avoided())
    }

    /// Records that `kind` wrote `file`, so its dialog starts in that folder next time. The
    /// folder is kept in the settings.
    pub(crate) fn wrote_to(&mut self, kind: SaveKind, file: &Path) {
        let dir = file.parent().map(Path::to_path_buf);
        match kind {
            SaveKind::SaveAs => self.last_save_dir = dir,
            SaveKind::Export => self.last_export_dir = dir,
            SaveKind::Backup => self.last_backup_dir = dir,
        }
    }

    /// Sets the default folder for files, as chosen in Settings. Save as, Export and Backup start
    /// there from then on, and the Files tab shows it.
    pub(crate) fn set_files_folder(&mut self, dir: &Path) -> Result<(), String> {
        if !is_full(dir) {
            return Err(format!("“{}” is not a full path.", dir.display()));
        }
        let dir = dir.to_path_buf();
        self.log(Dir::Info, format!("default folder for files: {}", dir.display()));
        self.files_folder = Some(dir.clone());
        self.last_save_dir = None;
        self.last_export_dir = None;
        self.last_backup_dir = None;
        self.lib.files_dir = dir;
        self.lib.files_scanned = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date() -> LocalTime {
        LocalTime { year: 2026, month: 3, day: 7, hour: 9, minute: 5 }
    }

    #[test]
    fn dated_name() {
        assert_eq!(default_name(date()), "user-bank-2026-03-07.rp360b");
    }

    #[test]
    fn existing_files_get_a_number() {
        let base = Path::new("B").join("user-bank-2026-03-07.rp360b");
        assert_eq!(free_path_with(&base, |_| false), base);
        let taken = [base.clone(), Path::new("B").join("user-bank-2026-03-07 (2).rp360b")];
        assert_eq!(
            free_path_with(&base, |p| taken.iter().any(|t| t == p)),
            Path::new("B").join("user-bank-2026-03-07 (3).rp360b")
        );
        // The same on disk, where an existing file is never picked.
        let dir = std::env::temp_dir().join(format!("stompdeck-backup-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = dir.join(default_name(date()));
        assert_eq!(free_path(&first), first);
        std::fs::write(&first, b"x").unwrap();
        let second = free_path(&first);
        assert_eq!(second, dir.join("user-bank-2026-03-07 (2).rp360b"));
        std::fs::write(&second, b"x").unwrap();
        assert_eq!(free_path(&first), dir.join("user-bank-2026-03-07 (3).rp360b"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn default_folder_documents_unless_chosen() {
        let docs = std::env::temp_dir().join("Docs");
        assert_eq!(default_folder(None, Some(docs.clone())), docs.join("Stompdeck"));
        let chosen = std::env::temp_dir().join("My presets");
        assert_eq!(default_folder(Some(&chosen), Some(docs.clone())), chosen);
        assert_eq!(
            default_folder(Some(Path::new("relative")), Some(docs.clone())),
            docs.join("Stompdeck"),
            "a chosen folder must be a full path"
        );
        assert_eq!(backup_dir(&docs.join("Stompdeck")), docs.join("Stompdeck").join("Backups"));
        #[cfg(windows)]
        assert!(crate::win::known_folder(&crate::win::DOCUMENTS).is_some_and(|p| p.is_absolute()));
    }

    #[test]
    fn start_folder_last_used_never_the_program_folder_or_working_directory() {
        let tmp = std::env::temp_dir();
        let fallback = tmp.join("Docs").join("Stompdeck");
        assert_eq!(start_dir(None, fallback.clone(), &[]), fallback);
        assert_eq!(start_dir(Some(&tmp), fallback.clone(), &[]), tmp, "last used folder");
        assert_eq!(start_dir(Some(&tmp), fallback.clone(), std::slice::from_ref(&tmp)), fallback, "avoided");
        let gone = tmp.join("stompdeck-no-such-folder-xyz");
        assert_eq!(start_dir(Some(&gone), fallback.clone(), &[]), fallback, "a folder that is gone");
        let avoid = avoided();
        assert!(avoid.contains(&program_dir().unwrap()), "{avoid:?}");
        assert!(avoid.contains(&std::env::current_dir().unwrap()), "{avoid:?}");
        let here = std::env::current_dir().unwrap();
        assert_eq!(start_dir(Some(&here), fallback.clone(), &avoid), fallback);
    }
}
