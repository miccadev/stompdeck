// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — Backup all and Restore all
// Copyright (C) 2026 Micca Dev
//
// Backup all reads every user preset and writes them to a .rp360b file. Restore all writes the
// presets of a .rp360b file that differ from the unit, one slot at a time.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use serde_json::Value;
use stompdeck_core::model::DevicePreset;
use stompdeck_core::protocol::Request;
use stompdeck_core::{bank, files};

#[cfg(any(test, feature = "dev-tools"))]
use super::SlotState;
use super::{BackupJob, Dialog, Dir, EditorApp, RestoreJob, SLOTS, ToastKind};

/// The fixture bank that the screenshot mode and tests show as the user bank, relative to the
/// workspace root.
#[cfg(any(test, feature = "dev-tools"))]
pub(crate) const FIXTURE_BANK: &str = "src/stompdeck-core/tests/fixtures/bank.rp360b";

impl EditorApp {
    /// The file "Backup all" suggests, a free dated name in the folder of the last backup. The
    /// first backup goes into a Backups folder in the default folder for files.
    pub fn default_backup_path(&mut self) -> String {
        self.ensure_default_folder();
        let dir = self.save_dir(crate::folders::SaveKind::Backup);
        crate::folders::new_backup_path(&dir, crate::clock::local_now()).to_string_lossy().into_owned()
    }

    /// Starts "Backup all" into `path`. User slots that are not confirmed yet are read first, and
    /// the file is written once all are in.
    pub(super) fn start_backup(&mut self, path: String) {
        self.backup_done = None;
        self.backup_failed = None;
        self.backup_error = None;
        self.backup = Some(BackupJob { path });
        // Confirmed slots are reused. The rest are missing, failed or unchecked saved copies.
        let missing: Vec<usize> = (0..SLOTS).filter(|n| self.lib.user[*n].confirmed().is_none()).collect();
        self.log(
            Dir::Info,
            format!("backup: {} confirmed, reading {}", SLOTS - missing.len(), missing.len()),
        );
        for n in missing {
            self.read_user_slot(n);
        }
        self.finish_backup_if_done();
    }

    /// Shows the presets of a backup file as the unit's user bank without a unit, for the
    /// screenshot mode and tests.
    #[cfg(any(test, feature = "dev-tools"))]
    pub(crate) fn fill_library_from_backup(&mut self, path: &Path) -> Result<(), String> {
        let presets = files::read_backup_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
        for (i, pr) in presets.into_iter().enumerate() {
            if let Some(slot) = self.lib.user.get_mut(i) {
                *slot = SlotState { requested: true, fresh: true, ..SlotState::from_preset(pr) };
            }
        }
        Ok(())
    }

    /// Loads a `.rp360b` file as the restore source.
    pub fn load_restore_file(&mut self, path: &str) -> Result<usize, String> {
        let checked = files::read_backup_file(path).map_err(|e| e.to_string()).and_then(|p| {
            if p.is_empty() || p.len() > SLOTS {
                Err(format!("{} presets in the file (expected 1–{SLOTS})", p.len()))
            } else {
                Ok(p)
            }
        });
        let presets = match checked {
            Ok(p) => p,
            Err(e) => {
                self.log(Dir::Error, format!("restore source {path}: {e}"));
                return Err(e);
            }
        };
        let n = presets.len();
        self.log(Dir::Info, format!("restore source {path}: {n} presets"));
        self.restore_src = Some((path.to_owned(), presets));
        self.restore_done = None;
        Ok(n)
    }

    /// For each preset in the file, whether it differs from the unit's slot. `None` until the
    /// whole user bank has been read, so a restore never writes blind.
    pub fn restore_changes(&self) -> Option<Vec<bool>> {
        let (_, src) = self.restore_src.as_ref()?;
        src.iter()
            .enumerate()
            .map(|(n, p)| self.lib.user[n].confirmed().map(|d| !bank::same_content(d, p)))
            .collect()
    }

    /// Starts "Restore all" from the loaded backup.
    pub(super) fn start_restore(&mut self) {
        if !self.is_ready() || self.unit_busy || self.restore.is_some() {
            return;
        }
        let (Some(changes), Some((path, src))) = (self.restore_changes(), self.restore_src.as_ref()) else {
            return;
        };
        let queue: VecDeque<(usize, DevicePreset)> =
            src.iter().enumerate().filter(|(n, _)| changes[*n]).map(|(n, p)| (n, p.clone())).collect();
        self.log(
            Dir::Info,
            format!("restore from {path}: writing {} that changed", crate::fmt::count(queue.len(), "slot")),
        );
        self.restore_done = None;
        self.restore =
            Some(RestoreJob { total: queue.len(), queue, done: 0, failed: Vec::new(), current: None });
        self.restore_next();
    }

    /// Writes the next slot of the restore, or finishes it when none is left.
    pub(super) fn restore_next(&mut self) {
        let Some(job) = &mut self.restore else { return };
        if job.current.is_some() {
            return;
        }
        match job.queue.pop_front() {
            Some((n, preset)) => {
                job.current = Some(n);
                let mut value = serde_json::Map::new();
                value
                    .insert(n.to_string(), Value::Object(crate::sync::sanitize(&preset).as_object().clone()));
                self.request(Request::SetSubComp { path: "banks/user".into(), value: Value::Object(value) });
            }
            None => {
                let job = self.restore.take().expect("the restore job is missing");
                let written = job.done;
                if job.failed.is_empty() {
                    self.log(
                        Dir::Info,
                        format!("restore finished: {} written", crate::fmt::count(written, "slot")),
                    );
                    self.toast(
                        ToastKind::Success,
                        "Restore finished",
                        format!("{} written to the unit.", crate::overlays::presets_n(written)),
                        None,
                    );
                } else {
                    let list = slot_list(&job.failed);
                    self.log(Dir::Error, format!("restore finished with failures: {list}"));
                    self.toast(
                        ToastKind::Error,
                        "Restore incomplete",
                        format!("{} written. Slots {list} failed.", crate::overlays::presets_n(written)),
                        None,
                    );
                }
                self.restore_done = Some((written, job.failed));
            }
        }
    }

    /// Reads back restored slot `n` once the unit has taken it, and goes on with the next.
    pub(super) fn on_restored(&mut self, n: usize) {
        let Some(job) = &mut self.restore else { return };
        if job.current != Some(n) {
            return;
        }
        job.current = None;
        job.done += 1;
        self.log(Dir::Info, format!("restored user slot {:02}", n + 1));
        // The slot is not confirmed until it is read back.
        self.lib.user[n].fresh = false;
        self.user_bank_changed();
        // The read-back shows what the unit stored, in the library and in the open preset if it
        // has no edits.
        self.request(Request::ReadContainer(format!("banks/user/{n}")));
        self.restore_next();
    }

    /// Stops after the write in flight. Slots already written stay written.
    pub fn cancel_restore(&mut self) {
        if let Some(job) = &mut self.restore {
            let skipped = job.queue.len();
            job.queue.clear();
            self.log(
                Dir::Warn,
                format!("restore cancelled: {} not written", crate::fmt::count(skipped, "slot")),
            );
        }
    }

    /// Stops a running restore and logs `why`. The dialog still learns what was written and what
    /// was not.
    pub(super) fn abort_restore(&mut self, why: &str) {
        if let Some(job) = self.restore.take() {
            self.log(Dir::Warn, format!("restore stopped after {} of {} slots: {why}", job.done, job.total));
            self.restore_done =
                Some((job.done, job.queue.iter().map(|(n, _)| *n).chain(job.current).collect()));
        }
    }

    /// Writes the backup file once every user slot has been read or has failed.
    pub(super) fn finish_backup_if_done(&mut self) {
        if self.backup.is_none() {
            return;
        }
        if self.lib.user.iter().any(|s| !s.done()) {
            return;
        }
        let job = self.backup.take().expect("the backup job is missing");
        let failed: Vec<usize> = (0..SLOTS).filter(|n| self.lib.user[*n].preset.is_none()).collect();
        let in_dialog = matches!(self.dialog, Some(Dialog::Backup { .. }));
        if !failed.is_empty() {
            let list = slot_list(&failed);
            self.log(Dir::Error, format!("backup not written, slots {list} could not be read"));
            if !in_dialog {
                self.toast(
                    ToastKind::Error,
                    "Backup not written",
                    format!("Slots {list} could not be read."),
                    None,
                );
            }
            self.backup_failed = Some(failed);
            return;
        }
        let presets: Vec<DevicePreset> = self.lib.user.iter().filter_map(|s| s.preset.clone()).collect();
        // Never overwrite a file unless the user agreed to in the file dialog. Otherwise a number
        // is added to the name, and the dialog shows the name actually used.
        let target = if self.backup_replaces.as_deref() == Some(job.path.as_str()) {
            PathBuf::from(&job.path)
        } else {
            crate::folders::free_path(Path::new(&job.path))
        };
        if let Some(dir) = target.parent().filter(|d| !d.as_os_str().is_empty()) {
            let _ = std::fs::create_dir_all(dir);
        }
        let shown = target.to_string_lossy().into_owned();
        match files::write_backup_file(&shown, &presets) {
            Ok(()) => {
                self.log(Dir::Info, format!("backup written: {shown} ({} presets)", presets.len()));
                self.backup_done = Some((shown.clone(), presets.len()));
                self.wrote_to(crate::folders::SaveKind::Backup, &target);
                if !in_dialog {
                    self.toast(
                        ToastKind::Success,
                        "Backup saved",
                        format!("{} saved to {shown}.", crate::overlays::presets_n(presets.len())),
                        None,
                    );
                }
            }
            Err(e) => {
                self.log(Dir::Error, format!("backup write failed: {e}"));
                self.backup_error = Some(e.to_string());
                if !in_dialog {
                    self.toast(ToastKind::Error, "Backup failed", e.to_string(), None);
                }
            }
        }
    }
}

/// Slot numbers as the user sees them, counted from 1 with two digits, such as "03, 17".
pub(crate) fn slot_list(slots: &[usize]) -> String {
    slots.iter().map(|n| format!("{:02}", n + 1)).collect::<Vec<_>>().join(", ")
}
