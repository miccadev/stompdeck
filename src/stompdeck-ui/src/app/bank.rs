// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — the user and factory banks
// Copyright (C) 2026 Micca Dev
//
// Reads the unit's user and factory banks and saves them, so that later starts can show them at
// once. A saved copy is checked against the unit by its modification counter.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::{Path, PathBuf};

use serde_json::Value;
use stompdeck_core::client::Priority;
use stompdeck_core::protocol::Request;

use super::settings::data_dir;
use super::{Dir, EditorApp, SLOTS, SlotState};
use crate::doc::Source;

/// Seconds between saves of the user bank while it keeps changing.
pub(super) const USER_CACHE_EVERY: f64 = 5.0;

impl EditorApp {
    /// User slots read, checked or failed since the app connected.
    pub fn user_read_count(&self) -> usize {
        self.lib.user.iter().filter(|s| s.done()).count()
    }

    /// User slots the library has something to show for.
    pub fn user_known_count(&self) -> usize {
        self.lib.user.iter().filter(|s| s.known()).count()
    }

    /// A read of the user bank that the user sees is running. That covers slots with no preset
    /// yet and "Read all user presets again", but not the quiet check of the saved copy.
    pub fn reading(&self) -> bool {
        self.is_ready() && (self.lib.reading_all || self.lib.user.iter().any(|s| s.requested && !s.known()))
    }

    /// Progress of [`Self::reading`]. During "read all" it counts confirmed slots, else shown ones.
    pub fn user_progress(&self) -> usize {
        if self.lib.reading_all { self.user_read_count() } else { self.user_known_count() }
    }

    /// Reads every user slot again in the background, from the library menu. As the user started
    /// it, the header shows the progress. Rows keep their presets until each read arrives.
    pub fn read_user_bank_again(&mut self) {
        if !self.is_ready() {
            return;
        }
        self.log(Dir::Info, "user bank: reading all 99 presets again");
        self.lib.reading_all = true;
        for n in 0..SLOTS {
            self.lib.user[n].fresh = false;
            self.read_user_slot_at(n, Priority::Background);
        }
    }

    /// Reads user slot `n` from the unit.
    pub(super) fn read_user_slot(&mut self, n: usize) {
        self.read_user_slot_at(n, Priority::Normal);
    }

    /// Reads user slot `n` at `priority`.
    pub(super) fn read_user_slot_at(&mut self, n: usize, priority: Priority) {
        let s = &mut self.lib.user[n];
        s.requested = true;
        s.checking = false;
        s.error = None;
        self.request_at(Request::ReadContainer(format!("banks/user/{n}")), priority);
    }

    /// Checks the saved copy of user slot `n` against the unit's `FACTMODIFY` counter.
    ///
    /// The unit raises the counter on every store, and a name only changes by a store. Reading it
    /// takes about 50 ms against 0.65 s for the whole preset. A saved copy without a counter is
    /// read whole.
    pub(super) fn check_user_slot(&mut self, n: usize, priority: Priority) {
        let has_counter =
            self.lib.user[n].preset.as_ref().is_some_and(|p| p.as_object().contains_key("FACTMODIFY"));
        if !has_counter {
            self.read_user_slot_at(n, priority);
            return;
        }
        let s = &mut self.lib.user[n];
        s.requested = true;
        s.checking = true;
        s.error = None;
        self.request_at(Request::ReadPath(format!("banks/user/{n}/FACTMODIFY")), priority);
    }

    /// Starts on the bank once the root reply has given the model. User slots without a saved
    /// copy are read at once, as the splash waits for them. The saved ones are checked once the
    /// splash has closed, by [`Self::maybe_start_bank_check`].
    pub(super) fn start_bank_sync(&mut self) {
        if self.bank_sync_started {
            return;
        }
        self.bank_sync_started = true;
        if let (Some(saved), Some(unit)) = (&self.saved_user_model, &self.unit_id)
            && saved != unit
        {
            self.log(
                Dir::Info,
                format!("saved user bank is from a {saved}, the unit is a {unit}: reading it"),
            );
            self.lib.clear_user();
            self.saved_user_model = None;
        }
        // A lost connection cut off "Read all user presets again", so go on with the slots it had
        // not reached. Slots read right before the cut count as read.
        if let Some(done) = self.resume_read_all.take() {
            let left = done.iter().filter(|d| !**d).count();
            self.log(Dir::Info, format!("user bank: going on with reading all presets again ({left} left)"));
            self.lib.reading_all = left > 0;
            for (n, done) in done.into_iter().enumerate().take(SLOTS) {
                if done {
                    self.lib.user[n].fresh = self.lib.user[n].preset.is_some();
                } else {
                    self.read_user_slot_at(n, Priority::Background);
                }
            }
        }
        // While the splash is shown nothing else competes, and input must not pause the reads.
        let priority = if self.splash.is_some() { Priority::Normal } else { Priority::Background };
        let (mut saved, mut reads) = (0, 0);
        for n in 0..SLOTS {
            let s = &self.lib.user[n];
            if s.fresh || s.requested {
                continue;
            }
            if s.preset.is_some() {
                saved += 1;
            } else {
                self.read_user_slot_at(n, priority);
                reads += 1;
            }
        }
        self.bank_check_due = true;
        self.log(
            Dir::Info,
            format!(
                "user bank: {} shown, {reads} to read, the saved ones are checked after the splash",
                crate::fmt::count(saved, "saved preset")
            ),
        );
    }

    /// Once the splash has closed, checks the saved user presets in the background and then reads
    /// the factory bank if it is not saved. Any input pauses the checks, and only rows that differ
    /// change. Called every frame.
    pub(super) fn maybe_start_bank_check(&mut self) {
        if !self.bank_check_due || self.splash.is_some() || !self.is_ready() || self.unit_busy {
            return;
        }
        self.bank_check_due = false;
        let saved: Vec<usize> = (0..SLOTS)
            .filter(|&n| {
                let s = &self.lib.user[n];
                !s.fresh && !s.requested && s.preset.is_some()
            })
            .collect();
        self.log(
            Dir::Info,
            format!(
                "user bank: checking {} in the background",
                crate::fmt::count(saved.len(), "saved preset")
            ),
        );
        for n in saved {
            self.check_user_slot(n, Priority::Background);
        }
        self.read_factory_bank();
    }

    /// Marks the saved user bank for writing after a slot was read, stored or restored.
    pub(super) fn user_bank_changed(&mut self) {
        self.user_cache_dirty = true;
    }

    /// Handles the reply to the read from [`Self::check_user_slot`].
    pub(super) fn on_slot_check(&mut self, n: usize, value: Option<&Value>) {
        let s = &self.lib.user[n];
        if s.fresh || !s.checking {
            return;
        }
        let Some(saved) = &s.preset else { return };
        if value.is_some() && saved.as_object().get("FACTMODIFY") == value {
            let s = &mut self.lib.user[n];
            s.checking = false;
            s.fresh = true;
            self.finish_backup_if_done();
        } else {
            self.log(
                Dir::Info,
                format!("user slot {:02} changed on the unit (FACTMODIFY): reading it", n + 1),
            );
            let open = self.doc.as_ref().is_some_and(|d| d.source == Source::User(n));
            let prio = if open { Priority::Interactive } else { Priority::Background };
            self.read_user_slot_at(n, prio);
        }
    }

    /// Turns on the saved banks and shows the saved user bank at once. Only the real app calls
    /// this, so tests and screenshots never touch the saved banks.
    pub fn load_saved_bank(&mut self) {
        self.load_saved_bank_from(crate::preset_cache::dir(&data_dir()));
    }

    /// Fills the library from the saved copies in `dir` and saves later copies there.
    pub(crate) fn load_saved_bank_from(&mut self, dir: PathBuf) {
        let path = crate::preset_cache::user_path(&dir);
        match crate::preset_cache::load("user", &path) {
            Ok(bank) => {
                for (s, p) in self.lib.user.iter_mut().zip(bank.slots) {
                    if let Some(p) = p {
                        *s = SlotState::from_preset(p);
                    }
                }
                let known = self.lib.user.iter().filter(|s| s.preset.is_some()).count();
                self.log(
                    Dir::Info,
                    format!(
                        "saved user bank: {} from {}",
                        crate::fmt::count(known, "preset"),
                        path.display()
                    ),
                );
                if let (Some(model), Some(fw)) = (&bank.model, &bank.firmware) {
                    self.load_saved_factory(&crate::preset_cache::factory_path(&dir, model, fw));
                }
                self.saved_user_model = bank.model;
            }
            Err(e) if path.exists() => {
                self.log(Dir::Warn, format!("saved user bank {} not used: {e}", path.display()))
            }
            Err(_) => {}
        }
        self.cache_dir = Some(dir);
    }

    /// The saved user bank has been put in the library, or there turned out to be none.
    pub(crate) fn saved_bank_loaded(&self) -> bool {
        self.cache_dir.is_some()
    }

    /// Fills the factory bank from its saved copy. Returns false if there is no complete copy.
    fn load_saved_factory(&mut self, path: &Path) -> bool {
        let Ok(bank) = crate::preset_cache::load("factory", path) else { return false };
        if bank.known() != SLOTS {
            return false;
        }
        for (s, p) in self.lib.factory.iter_mut().zip(bank.slots) {
            *s = SlotState { fresh: true, ..p.map(SlotState::from_preset).unwrap_or_default() };
        }
        self.factory_saved = true;
        self.log(Dir::Info, format!("factory bank: saved copy {}", path.display()));
        true
    }

    fn factory_cache_path(&self) -> Option<PathBuf> {
        let dir = self.cache_dir.as_ref()?;
        let model = self.unit_id.as_deref()?;
        let fw = stompdeck_core::protocol::json::firmware_display(self.firmware?);
        Some(crate::preset_cache::factory_path(dir, model, &fw))
    }

    /// The user or factory bank in its saved form, for unit model `model`.
    fn saved_bank(&self, model: Option<String>, user: bool) -> crate::preset_cache::SavedBank {
        let slots = if user { &self.lib.user } else { &self.lib.factory };
        crate::preset_cache::SavedBank {
            model,
            firmware: self.firmware.map(stompdeck_core::protocol::json::firmware_display),
            slots: slots.iter().map(|s| s.preset.clone()).collect(),
        }
    }

    /// Saves the user bank at most every few seconds while it changes, or at once with `now`.
    pub(super) fn save_user_cache(&mut self, now: bool) {
        let Some(dir) = &self.cache_dir else { return };
        if !self.user_cache_dirty || (!now && self.now() - self.user_cache_saved < USER_CACHE_EVERY) {
            return;
        }
        let bank = self.saved_bank(self.unit_id.clone().or_else(|| self.saved_user_model.clone()), true);
        let path = crate::preset_cache::user_path(dir);
        let text = crate::preset_cache::to_json("user", &bank);
        #[cfg(test)]
        {
            self.hooks.user_saves += 1;
        }
        self.user_cache_dirty = false;
        self.user_cache_saved = self.now();
        let seq = crate::preset_cache::next_seq();
        if now {
            let result = crate::preset_cache::write_latest(&path, &text, seq).map(|_| ());
            self.on_cache_written(CacheWritten { factory: false, path, result });
        } else {
            self.write_in_background(false, path, move |p| {
                crate::preset_cache::write_latest(p, &text, seq).map(|_| ())
            });
        }
    }

    /// Saves the factory bank once all 99 presets are read, so it is never read again.
    pub(super) fn save_factory_if_complete(&mut self) {
        if self.factory_saved || self.lib.factory.iter().any(|s| s.preset.is_none()) {
            return;
        }
        let Some(path) = self.factory_cache_path() else { return };
        self.factory_saved = true;
        let bank = self.saved_bank(self.unit_id.clone(), false);
        let text = crate::preset_cache::to_json("factory", &bank);
        self.write_in_background(true, path, move |p| stompdeck_core::files::save_atomic(p, text.as_bytes()));
    }

    /// Writes a saved bank on its own thread and sends the result back to the frame loop.
    fn write_in_background(
        &self,
        factory: bool,
        path: PathBuf,
        write: impl FnOnce(&Path) -> std::io::Result<()> + Send + 'static,
    ) {
        let tx = self.cache_written.0.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = write(&path);
            let _ = tx.send(CacheWritten { factory, path, result });
            ctx.request_repaint();
        });
    }

    /// Logs the saved-bank writes that have finished.
    pub(super) fn poll_cache_writes(&mut self) {
        while let Ok(w) = self.cache_written.1.try_recv() {
            self.on_cache_written(w);
        }
    }

    fn on_cache_written(&mut self, w: CacheWritten) {
        let what = if w.factory { "factory" } else { "user" };
        match w.result {
            Ok(()) if w.factory => self.log(Dir::Info, format!("factory bank saved to {}", w.path.display())),
            Ok(()) => {}
            Err(e) => {
                self.log(Dir::Warn, format!("saving the {what} bank to {} failed: {e}", w.path.display()))
            }
        }
    }

    /// Forgets the saved factory bank and reads it from the unit again, from the library menu.
    pub fn reload_factory_bank(&mut self) {
        if !self.is_ready() {
            return;
        }
        if let Some(path) = self.factory_cache_path() {
            let _ = std::fs::remove_file(path);
        }
        self.lib.clear_factory();
        self.lib.factory_requested = false;
        self.factory_saved = false;
        self.read_factory_bank();
    }

    /// Loads the factory bank from its saved copy for this model and firmware. Without one it is
    /// read once from the unit at the lowest priority and then saved.
    pub fn read_factory_bank(&mut self) {
        if !self.is_ready() || self.lib.factory_requested || !self.bank_sync_started {
            return;
        }
        self.lib.factory_requested = true;
        if let Some(path) = self.factory_cache_path()
            && self.load_saved_factory(&path)
        {
            return;
        }
        if self.factory_saved {
            // The bank shown came from a saved copy for another model or firmware.
            self.lib.clear_factory();
            self.factory_saved = false;
        }
        self.log(Dir::Info, "factory bank: no saved copy for this unit, reading it once in the background");
        for n in 0..SLOTS {
            if self.lib.factory[n].fresh {
                continue;
            }
            self.lib.factory[n].requested = true;
            self.request_at(Request::ReadContainer(format!("banks/factory/{n}")), Priority::Background);
        }
    }
}

/// A finished write of a saved bank.
pub(super) struct CacheWritten {
    /// The factory bank rather than the user bank.
    factory: bool,
    path: PathBuf,
    result: std::io::Result<()>,
}
