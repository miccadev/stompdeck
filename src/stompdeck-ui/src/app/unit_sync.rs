// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — following the unit
// Copyright (C) 2026 Micca Dev
//
// Follows changes made on the unit itself, such as knob turns, footswitches, preset changes,
// stores and the tuner, without writing anything back. When a message cannot say what changed,
// the edit buffer is read again.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::time::Duration;

use serde_json::Value;
use stompdeck_core::client::{DeviceClient, Priority};
use stompdeck_core::model::DevicePreset;
use stompdeck_core::protocol::Request;

use super::link::{Failure, edit_buffer_read, global_write, is_store, restore_slot};
use super::{BACKGROUND_PAUSE, Dir, EditorApp, Reread, SLOTS};
use crate::doc::{Doc, Source};
use crate::globals::GlobalId;

/// Seconds of quiet after a model change or unknown path from the unit before the edit buffer is
/// read. A turn of the model knob then costs one read, not one per step.
pub(super) const REREAD_DEBOUNCE: f64 = 0.3;

/// Seconds during which a `cm` from the unit counts as the echo of a store the editor sent.
pub(super) const OWN_MOVE_SECS: f64 = 3.0;

impl EditorApp {
    /// Deals with a request that cannot go out while the unit is busy. A read waits for MODE 0 and
    /// is sent once then. A write is dropped, because edits are never queued.
    pub(super) fn hold_while_busy(&mut self, req: Request) {
        if !req.is_write() {
            if !self.held_reads.contains(&req) {
                self.held_reads.push(req);
            }
            return;
        }
        self.log(Dir::Warn, format!("not sent while the unit is busy: {}", req.summary()));
        if let Some(id) = global_write(&req) {
            // A device-global edit falls back to the unit's value without a message.
            self.globals.get_mut(id).on_fail();
            return;
        }
        if is_store(&req) || restore_slot(&req).is_some() {
            // The user started a store or restore, so report it like any failed write.
            self.on_failed(&req, Failure::Busy);
        } else {
            // A live edit may leave the unit's edit buffer different from the editor's copy. It
            // is read again quietly once the unit is back at MODE 0.
            self.reread(Reread::Refresh);
        }
    }

    /// Handles `system/MODE` from the unit. [`busy_after`] decides whether the busy state changes.
    pub(super) fn on_unit_mode(&mut self, mode: i64) {
        self.unit_held = mode == 2;
        match busy_after(self.unit_busy, mode) {
            Some(true) => {
                self.unit_busy = true;
                for id in GlobalId::ALL {
                    self.globals.get_mut(id).drop_pending();
                }
                let dropped = self.client.as_mut().map(DeviceClient::clear_queue).unwrap_or_default();
                self.log(
                    Dir::Info,
                    format!(
                        "unit busy (system/MODE 1), sending nothing, {} held or dropped",
                        crate::fmt::count(dropped.len(), "queued request")
                    ),
                );
                for req in dropped {
                    self.hold_while_busy(req);
                }
            }
            Some(false) => {
                self.unit_busy = false;
                let mut reads = std::mem::take(&mut self.held_reads);
                reads.retain(|r| *r != edit_buffer_read());
                // Held reads of the edit buffer become the one read below. The reason of an
                // unfinished re-read carries over to the next one.
                if self.reread.is_some() {
                    self.reread_next = self.reread_next.max(self.reread.take());
                }
                self.log(
                    Dir::Info,
                    format!(
                        "unit ready (system/MODE {mode}), reading the current preset again, then {}",
                        crate::fmt::count(reads.len(), "held read")
                    ),
                );
                // Read the current preset first, then whatever was held, such as library reads and
                // globals.
                self.reread(Reread::Refresh);
                for r in reads {
                    self.request(r);
                }
            }
            None => {}
        }
    }

    /// Handles a message the unit sends on its own after a knob, footswitch or preset change. The
    /// editor follows at once and never writes anything back.
    pub(crate) fn on_notification(&mut self, op: String, path: Option<String>, value: Option<Value>) {
        use stompdeck_core::notify::{UnitChange, classify};
        let path = path.unwrap_or_default();
        self.log(
            Dir::Msg,
            format!("notify {op} {path} {}", value.as_ref().map(Value::to_string).unwrap_or_default()),
        );
        let now = self.now();
        self.safety.on_unit_message(now);
        // Someone is playing the unit. Its next message waits for any reply in progress, and a
        // slot read takes about 0.65 s, so hold back new background reads.
        if let Some(c) = &mut self.client {
            c.pause_background(std::time::Instant::now() + BACKGROUND_PAUSE);
        }
        if op == "cm" {
            let to = value.as_ref().and_then(Value::as_str).unwrap_or_default();
            self.prune_own_moves(now);
            if let Some(i) = self.own_moves.iter().position(|m| m.0 == path && m.1 == to) {
                self.own_moves.remove(i);
                return;
            }
        }
        match classify(&op, &path, value.as_ref()) {
            UnitChange::Value { path: rel, value } => self.on_unit_value(&rel, value),
            UnitChange::System { key, value } => self.on_unit_system(&key, &value),
            UnitChange::Loaded { bank, slot } => {
                self.unit_slot = (bank == "user").then_some(slot);
                self.reread(Reread::Load);
            }
            UnitChange::Stored { slot } => {
                // The reply to the editor's own store finishes it in `on_stored`.
                if self.store_pending.as_ref().is_some_and(|(n, _)| *n == slot) {
                    return;
                }
                self.unit_slot = Some(slot);
                if slot < SLOTS {
                    self.lib.user[slot].fresh = false;
                    self.read_user_slot(slot);
                }
                self.reread(Reread::Stored);
            }
            UnitChange::Slot { bank, slot } => {
                if slot < SLOTS && (bank == "user" || bank == "factory") {
                    self.lib.bank_mut(&bank)[slot].fresh = false;
                    self.request(Request::ReadContainer(format!("banks/{bank}/{slot}")));
                }
            }
            UnitChange::Reread("model") => {
                // The model knob sends one message per step, so read once it rests.
                self.reread_later(Reread::Refresh);
            }
            UnitChange::Reread(why) => {
                self.log(Dir::Info, format!("edit buffer changed on the unit ({why}): reading it again"));
                self.reread(Reread::Refresh);
            }
            UnitChange::Ignore => {
                // Several device settings in one message.
                if path == "system"
                    && let Some(obj) = value.as_ref().and_then(Value::as_object)
                {
                    for (key, v) in obj {
                        if let Some(id) = global_at(key) {
                            self.on_global_value(id, Some(v), "notification");
                        }
                    }
                }
            }
        }
    }

    /// Forgets stores the editor sent more than [`OWN_MOVE_SECS`] ago.
    pub(super) fn prune_own_moves(&mut self, now: f64) {
        self.own_moves.retain(|m| now - m.2 < OWN_MOVE_SECS);
    }

    /// Whether the open document mirrors the unit's edit buffer, so changes made on the unit apply
    /// to it.
    pub(super) fn follows_unit(&self) -> bool {
        match &self.doc {
            None => true,
            Some(d) => d.source == Source::EditBuffer || self.synced.is_some(),
        }
    }

    /// One value of the edit buffer changed on the unit. `rel` is relative to the preset root.
    fn on_unit_value(&mut self, rel: &str, value: Value) {
        use stompdeck_core::notify::{Applied, apply_value};
        if !self.follows_unit() {
            return;
        }
        let device_path = format!("preset/{rel}");
        if self.gesture.as_deref() == Some(device_path.as_str()) {
            // The user is dragging this control. Keep it steady and apply the unit's value on
            // release.
            self.deferred.retain(|(p, _)| p != rel);
            self.deferred.push((rel.to_owned(), value));
            return;
        }
        // A value equal to the unit's known value only confirms the editor's own write.
        let unit = match &mut self.synced {
            Some(s) => apply_value(s, rel, &value),
            None => Applied::Changed,
        };
        // The pedal's toe switch is played, not edited. Its block's switch goes into the stored
        // copy as well, so it never marks the preset as modified. A value the unit already had is
        // the echo of the editor's own write and stays an edit.
        if unit == Applied::Changed
            && let Some(d) = &mut self.doc
            && crate::pedal_poll::targets(&d.buf).switch.as_deref() == Some(rel)
        {
            apply_value(&mut d.stored, rel, &value);
        }
        let doc = match (&mut self.doc, unit) {
            (_, Applied::Same) => Applied::Same,
            (Some(d), _) => apply_value(&mut d.buf, rel, &value),
            (None, _) => Applied::Same,
        };
        if unit == Applied::Missing || doc == Applied::Missing {
            if self.unit_only.contains(rel) {
                return;
            }
            if !self.missing_paths.iter().chain(&self.missing_checking).any(|p| p == rel) {
                self.log(
                    Dir::Info,
                    format!("{device_path}: not in the editor's copy, reading the edit buffer again"),
                );
                self.missing_paths.push(rel.to_owned());
            }
            self.reread_later(Reread::Refresh);
        } else {
            self.unit_only.remove(rel);
        }
    }

    /// Runs every frame and tells the client which values to poll for the expression pedal, if
    /// any. The client polls only while the link is idle and reports only changes. `input` is set
    /// while the user is doing something in the editor.
    pub(super) fn pedal_watch_tick(&mut self, input: bool) {
        let follow = self.is_ready()
            && !self.unit_busy
            && !self.unit_held
            && self.edit_buffer_shown
            && self.splash.is_none()
            && !self.conn_lost
            && self.synced.is_some()
            && self.follows_unit()
            && self.reread.is_none()
            && self.reread_due.is_none()
            && self.store_pending.is_none()
            && self.backup.is_none()
            && self.restore.is_none();
        #[cfg(test)]
        let follow = follow && !self.hooks.no_pedal_watch;
        let want = match &self.doc {
            Some(d) if follow => crate::pedal_poll::targets(&d.buf),
            _ => Default::default(),
        };
        let Some(c) = &mut self.client else { return };
        if want != self.pedal_watch {
            c.set_watch(want.watch_items());
            self.pedal_watch = want;
        }
        if (input || self.gesture.is_some()) && !self.pedal_watch.is_empty() {
            c.pause_watch(std::time::Instant::now() + crate::pedal_poll::INPUT_PAUSE);
        }
    }

    /// A polled pedal value has changed. The toe switch's block is handled like a message from the
    /// unit. The value the pedal sweeps is where the pedal stands, not an edit, so it goes into the
    /// open preset, the unit's copy and the stored copy alike. Nothing is written back, and there
    /// is no modified marker or undo step.
    pub(super) fn on_watched(&mut self, path: &str, value: Value) {
        use stompdeck_core::notify::{Applied, apply_value};
        let Some(rel) = path.strip_prefix("preset/") else { return };
        if !self.pedal_watch.contains(rel) || !self.follows_unit() || !value.is_i64() {
            return;
        }
        if self.pedal_watch.switch.as_deref() == Some(rel) {
            self.on_unit_value(rel, value);
            return;
        }
        if self.gesture.as_deref() == Some(path) {
            return;
        }
        let (Some(synced), Some(d)) = (&mut self.synced, &mut self.doc) else { return };
        apply_value(synced, rel, &value);
        apply_value(&mut d.stored, rel, &value);
        if apply_value(&mut d.buf, rel, &value) == Applied::Changed {
            self.pedal_moved = Some((rel.to_owned(), self.now()));
            self.ctx.request_repaint_after(Duration::from_secs_f64(crate::pedal_poll::BUBBLE_S));
        }
    }

    /// The expression pedal moved parameter `param` of block `key` a moment ago.
    pub(crate) fn pedal_moving(&self, key: &str, param: &str) -> bool {
        self.pedal_moved.as_ref().is_some_and(|(rel, at)| {
            self.now() - at < crate::pedal_poll::BUBBLE_S
                && rel
                    .strip_prefix("fxc/")
                    .and_then(|r| r.strip_prefix(key))
                    .is_some_and(|r| r.strip_prefix("/fx/").or_else(|| r.strip_prefix('/')) == Some(param))
        })
    }

    /// Read the edit buffer once the unit has been quiet for [`REREAD_DEBOUNCE`].
    pub(super) fn reread_later(&mut self, why: Reread) {
        let due = self.now() + REREAD_DEBOUNCE;
        let why = self.reread_due.map_or(why, |(_, w)| w.max(why));
        self.reread_due = Some((due, why));
        self.ctx.request_repaint_after(Duration::from_secs_f64(REREAD_DEBOUNCE));
    }

    /// Runs every frame and sends the read asked for by [`Self::reread_later`] once it is due.
    pub(super) fn flush_reread(&mut self) {
        match self.reread_due {
            Some((due, why)) if self.now() >= due => {
                self.reread_due = None;
                self.reread(why);
            }
            Some((due, _)) => {
                self.ctx.request_repaint_after(Duration::from_secs_f64((due - self.now()).max(0.005)));
            }
            None => {}
        }
    }

    /// A `system/<key>` value from the unit.
    fn on_unit_system(&mut self, key: &str, value: &Value) {
        match key {
            "MODE" => {
                if let Some(mode) = value.as_i64() {
                    self.on_unit_mode(mode);
                }
            }
            "LAST PRES" => {
                let slot = user_slot_of(value);
                if slot != self.unit_slot {
                    self.unit_slot = slot;
                    self.reread(Reread::Load);
                }
            }
            // Only 0 has a clear meaning. It says the edit buffer matches the stored preset.
            "PRESETDIRTY" => {
                if value.as_i64() == Some(0)
                    && self.follows_unit()
                    && let Some(d) = &mut self.doc
                {
                    d.mark_stored();
                }
            }
            _ => {
                // A device global changed on the unit. The master level is set with EDIT 3 and USB
                // audio in the System menu.
                if let Some(id) = global_at(key) {
                    self.on_global_value(id, Some(value), "notification");
                }
            }
        }
    }

    /// Reads the edit buffer again with `rc preset`. Only one read runs at a time, and anything
    /// asked for meanwhile gets one more read after the reply.
    pub(crate) fn reread(&mut self, why: Reread) {
        self.safety_on_reread();
        if self.reread.is_some() {
            self.reread_next = self.reread_next.max(Some(why));
            return;
        }
        self.reread = Some(why);
        self.writes_after_reread = false;
        // The paths seen missing so far are checked against this read.
        self.missing_checking = std::mem::take(&mut self.missing_paths);
        self.request_at(edit_buffer_read(), Priority::Interactive);
    }

    /// Marks as unit-only every path that was missing from the editor's copy and is missing from
    /// the unit's preset too. Such paths do not trigger another re-read.
    pub(super) fn note_unit_only(&mut self, preset: &DevicePreset) {
        for rel in std::mem::take(&mut self.missing_checking) {
            if stompdeck_core::notify::value_at(preset, &rel).is_none() {
                self.log(
                    Dir::Info,
                    format!("preset/{rel}: the unit reports it but its preset has no such value, ignored"),
                );
                self.unit_only.insert(rel);
            }
        }
    }

    /// The reply to [`Self::reread`].
    pub(super) fn on_reread(&mut self, why: Reread, preset: DevicePreset) {
        let stale = std::mem::take(&mut self.writes_after_reread);
        match why {
            Reread::Load => {
                // Follow the unit. Edits of a file preset stay in memory, and unstored edits of the
                // unit's presets are dropped, as on the unit.
                self.log(Dir::Info, format!("unit loaded \"{}\"", preset.name().unwrap_or("?")));
                if self.doc.as_ref().zip(self.synced.as_ref()).is_some_and(|(d, s)| d.buf != *s) {
                    self.log(Dir::Warn, "edits made while the unit changed presets were not sent (they were for the previous preset)");
                }
                let sel = self.doc.as_ref().map_or(0, |d| d.selected);
                let mut d = Doc::new(Source::EditBuffer, preset.clone());
                d.selected = sel.min(d.chain().len().saturating_sub(1));
                self.set_doc(d);
                self.picker = None;
                self.synced = Some(preset);
            }
            Reread::Stored | Reread::Refresh => {
                if stale {
                    // The editor's own writes went out after this read, so taking it would undo
                    // them on screen. A newer read follows.
                    self.reread_next = self.reread_next.max(Some(why));
                    return;
                }
                if !self.follows_unit() {
                    return;
                }
                match &mut self.doc {
                    Some(d) => {
                        d.buf = preset.clone();
                        if why == Reread::Stored {
                            d.mark_stored();
                        }
                    }
                    None => self.set_doc(Doc::new(Source::EditBuffer, preset.clone())),
                }
                self.synced = Some(preset);
            }
        }
    }

    /// Runs at the start of a frame. Once the pointer is released the drag is over, and the
    /// unit's values that came in during it apply.
    pub(super) fn end_gesture_if_released(&mut self, pointer_down: bool) {
        if pointer_down || self.gesture.is_none() {
            return;
        }
        self.gesture = None;
        for (rel, v) in std::mem::take(&mut self.deferred) {
            self.on_unit_value(&rel, v);
        }
    }
}

/// The device global at `system/<key>`.
fn global_at(key: &str) -> Option<GlobalId> {
    GlobalId::from_path(&format!("system/{key}"))
}

/// The user slot named by `system/LAST PRES`. The unit counts from 0, so it reports 11 while it
/// shows user preset 12.
pub(super) fn user_slot_of(v: &Value) -> Option<usize> {
    v.as_u64().and_then(|n| usize::try_from(n).ok()).filter(|&n| n < SLOTS)
}

/// The new busy state, if `system/MODE` changing to `mode` changes it. MODE 1 is the tuner and
/// makes the unit busy. MODE 2, Preset Bypass or footswitches held on the way to the tuner, leaves
/// the state alone. Any other mode means the unit is ready.
pub(super) fn busy_after(busy: bool, mode: i64) -> Option<bool> {
    match mode {
        1 => (!busy).then_some(true),
        2 => None,
        _ => busy.then_some(false),
    }
}
