// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — the install journal
// Copyright (C) 2026 Micca Dev
//
// Records every change the installer makes together with how to take it back. A file that gets
// replaced is moved to a backup first. Cancelling or an error replays the journal backwards, and a
// finished install deletes the backups.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::assoc::{self, Op};
use crate::registry::{self, Registry, Root, UNINSTALL_KEY, Value, Values};

/// One change and how to take it back.
#[derive(Debug)]
enum Undo {
    /// A file that did not exist before.
    Remove(PathBuf),
    /// A file that was moved to `backup` before being replaced or removed.
    Restore { path: PathBuf, backup: PathBuf },
    /// A folder that did not exist before.
    RemoveDir(PathBuf),
    /// The uninstall entry as it was, or `None` if there was none.
    Registry { root: Root, old: Option<Values> },
    /// One registry value as it was, or `None` if there was none.
    Value { root: Root, key: String, name: String, old: Option<Value> },
    /// A registry key that did not exist before. Rollback deletes it again if it is empty.
    NewKey { root: Root, key: String },
}

/// The changes of one install, oldest first.
#[derive(Debug, Default)]
pub(super) struct Journal {
    undo: Vec<Undo>,
    /// Backups left by an earlier install that did not finish. They are deleted only when this
    /// install is committed, so a rollback leaves them as they were.
    leftovers: Vec<PathBuf>,
}

/// The backup name for `path`, with `n` added after the first one.
fn backup_path(path: &Path, n: u32) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".stompdeck-old");
    if n > 0 {
        name.push(format!("-{n}"));
    }
    path.with_file_name(name)
}

impl Journal {
    /// Creates `dir` and any missing folders above it, remembering each new one.
    pub(super) fn create_dir(&mut self, dir: &Path) -> io::Result<()> {
        let mut missing = Vec::new();
        let mut d = Some(dir);
        while let Some(p) = d.filter(|p| !p.as_os_str().is_empty() && !p.exists()) {
            missing.push(p.to_path_buf());
            d = p.parent();
        }
        for p in missing.into_iter().rev() {
            fs::create_dir(&p).map_err(|e| with_path(e, &p))?;
            self.undo.push(Undo::RemoveDir(p));
        }
        Ok(())
    }

    /// Moves `path` to its backup and remembers how to put it back. Returns false if there was no
    /// such file.
    fn back_up(&mut self, path: &Path) -> io::Result<bool> {
        if !path.exists() {
            return Ok(false);
        }
        let leftover = backup_path(path, 0);
        if leftover.exists() && !self.leftovers.contains(&leftover) {
            self.leftovers.push(leftover);
        }
        let backup = (0..).map(|n| backup_path(path, n)).find(|b| !b.exists()).unwrap_or_default();
        fs::rename(path, &backup).map_err(|e| with_path(e, path))?;
        self.undo.push(Undo::Restore { path: path.to_path_buf(), backup });
        Ok(true)
    }

    /// Makes room for a new file at `path` by moving any existing one to its backup.
    pub(super) fn make_room(&mut self, path: &Path) -> io::Result<()> {
        if !self.back_up(path)? {
            self.undo.push(Undo::Remove(path.to_path_buf()));
        }
        Ok(())
    }

    /// Removes a file for good once the install is done. Until then it stays as a backup.
    pub(super) fn remove(&mut self, path: &Path) -> io::Result<()> {
        self.back_up(path).map(|_| ())
    }

    /// Applies a file-type change and remembers how to take it back. Deleting an emptied key needs
    /// no undo, because putting its values back creates it again.
    pub(super) fn registry_op(&mut self, reg: &mut dyn Registry, root: Root, op: &Op) -> io::Result<()> {
        if let Op::Set { key, .. } = op {
            let mut at = String::new();
            for part in key.split('\\') {
                if !at.is_empty() {
                    at.push('\\');
                }
                at.push_str(part);
                if !reg.exists(root, &at)? {
                    self.undo.push(Undo::NewKey { root, key: at.clone() });
                }
            }
        }
        if let Op::Set { key, name, .. } | Op::Remove { key, name } = op {
            let old = registry::get(reg, root, key, name)?;
            self.undo.push(Undo::Value { root, key: key.clone(), name: name.clone(), old });
        }
        assoc::apply(reg, root, op).map_err(|e| registry_error(e, root, assoc::op_key(op)))
    }

    /// Puts everything back, newest change first. A failed step does not stop the rest, and the
    /// error lists every step that failed.
    pub(super) fn rollback(self, registry: &mut dyn Registry) -> Result<(), String> {
        let mut errors = Vec::new();
        for u in self.undo.into_iter().rev() {
            let r = match &u {
                Undo::Remove(p) if p.exists() => fs::remove_file(p).map_err(|e| with_path(e, p)),
                Undo::Remove(_) => Ok(()),
                Undo::Restore { path, backup } => {
                    let gone = if path.exists() { fs::remove_file(path) } else { Ok(()) };
                    gone.and_then(|()| fs::rename(backup, path)).map_err(|e| with_path(e, path))
                }
                Undo::RemoveDir(p) => match fs::remove_dir(p) {
                    Err(e) if p.exists() => Err(with_path(e, p)),
                    _ => Ok(()),
                },
                Undo::Registry { root, old: Some(values) } => registry.write(*root, UNINSTALL_KEY, values),
                Undo::Registry { root, old: None } => registry.delete(*root, UNINSTALL_KEY),
                Undo::Value { root, key, name, old: Some(v) } => registry.set(*root, key, name, v),
                Undo::Value { root, key, name, old: None } => registry.delete_value(*root, key, name),
                Undo::NewKey { root, key } => registry.delete_if_empty(*root, key),
            };
            if let Err(e) = r {
                errors.push(crate::error_text(&e));
            }
        }
        if errors.is_empty() { Ok(()) } else { Err(errors.join("; ")) }
    }

    /// Call before replacing the uninstall entry. `old` is what it held, or `None` if there was
    /// none.
    pub(super) fn entry_replaced(&mut self, root: Root, old: Option<Values>) {
        self.undo.push(Undo::Registry { root, old });
    }

    /// Finishes the install by deleting its backups and those an earlier install left behind.
    pub(super) fn commit(self) {
        let backups = self.undo.into_iter().filter_map(|u| match u {
            Undo::Restore { backup, .. } => Some(backup),
            _ => None,
        });
        for backup in backups.chain(self.leftovers) {
            // A backup that cannot be deleted does no harm. A later install deletes it.
            let _ = fs::remove_file(backup);
        }
    }
}

/// An I/O error that names the file.
pub(super) fn with_path(e: io::Error, path: &Path) -> io::Error {
    io::Error::new(e.kind(), format!("{}: {e}", path.display()))
}

/// A registry error that names the key.
pub(super) fn registry_error(e: io::Error, root: Root, key: &str) -> io::Error {
    io::Error::new(e.kind(), format!("{}: {e}", registry::key_path(root, key)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("stompdeck-journal-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// A backup left by an earlier install survives a rollback untouched, and a finished install
    /// deletes it with its own backups.
    #[test]
    fn a_leftover_backup_is_kept_until_the_install_is_committed() {
        for commit in [false, true] {
            let dir = folder(if commit { "commit" } else { "rollback" });
            let file = dir.join("app.exe");
            let leftover = dir.join("app.exe.stompdeck-old");
            fs::write(&file, "current").unwrap();
            fs::write(&leftover, "leftover").unwrap();
            let mut j = Journal::default();
            j.make_room(&file).unwrap();
            fs::write(&file, "new").unwrap();
            assert_eq!(fs::read_to_string(&leftover).unwrap(), "leftover");
            if commit {
                j.commit();
                assert_eq!(fs::read_to_string(&file).unwrap(), "new");
                let names: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
                assert_eq!(names, ["app.exe"], "no backups left");
            } else {
                j.rollback(&mut crate::registry::MemoryRegistry::default()).unwrap();
                assert_eq!(fs::read_to_string(&file).unwrap(), "current");
                assert_eq!(fs::read_to_string(&leftover).unwrap(), "leftover", "the leftover is not lost");
            }
            let _ = fs::remove_dir_all(&dir);
        }
    }
}
