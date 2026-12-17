// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — device globals
// Copyright (C) 2026 Micca Dev
//
// The master level and the two USB audio settings of the connected unit. Formats their raw
// values for display and tracks each one from the user's edit to the unit's ack.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! These live in the unit's `system` component, not in presets, so they never touch the edit
//! buffer, undo, the modified state, preset files or banks. They are read after the handshake and
//! kept in step from `np` notifications. Writes go out as `sp`, only to the paths the core's
//! `SYSTEM_WRITABLE` allows, with one write in flight at a time.

use stompdeck_core::protocol::json::SYSTEM_WRITABLE;

/// Seconds a slider edit waits after the last change before it is sent. The value on release
/// goes out at once.
pub const DEBOUNCE_S: f64 = 0.080;

/// One of the device globals the editor shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobalId {
    /// `system/MASTERVOL`, 0 to 99. The unit shows it as MASTER LEVEL under EDIT 3.
    Master,
    /// `system/USB REC`, 0 to 36 for -12 to +24 dB.
    UsbRec,
    /// `system/USB PBKQ`, 0 to 100, with 50 shown as "USB:RP".
    UsbMix,
}

impl GlobalId {
    /// Every device global, in display order.
    pub const ALL: [GlobalId; 3] = [GlobalId::Master, GlobalId::UsbRec, GlobalId::UsbMix];

    fn index(self) -> usize {
        match self {
            GlobalId::Master => 0,
            GlobalId::UsbRec => 1,
            GlobalId::UsbMix => 2,
        }
    }

    /// Device path, from the core's `SYSTEM_WRITABLE` table.
    pub fn path(self) -> &'static str {
        SYSTEM_WRITABLE[self.index()].0
    }

    /// Raw range, from the core's `SYSTEM_WRITABLE` table.
    pub fn range(self) -> (i64, i64) {
        let (_, lo, hi) = SYSTEM_WRITABLE[self.index()];
        (lo, hi)
    }

    /// Factory value. The USB sliders fill from it and return to it on a double-click. The master
    /// level ships at 99, but its fill starts at 0.
    pub fn factory(self) -> i64 {
        match self {
            GlobalId::Master => 99,
            GlobalId::UsbRec => 12,
            GlobalId::UsbMix => 50,
        }
    }

    /// Step for the wheel or the arrow keys with Shift held.
    pub fn big_step(self) -> i64 {
        match self {
            GlobalId::Master => 10,
            GlobalId::UsbRec | GlobalId::UsbMix => 5,
        }
    }

    /// The global with device path `path`.
    pub fn from_path(path: &str) -> Option<GlobalId> {
        GlobalId::ALL.into_iter().find(|g| g.path() == path)
    }

    /// The display text for raw value `raw`.
    pub fn label(self, raw: i64) -> String {
        match self {
            GlobalId::Master => format!("{:02}", master_level(raw)),
            GlobalId::UsbRec => usb_rec_label(raw),
            GlobalId::UsbMix => usb_mix_label(raw),
        }
    }

    /// Toast title after a write the unit refused or did not answer.
    pub fn refused_title(self) -> &'static str {
        match self {
            GlobalId::Master => "The unit didn't accept the master level",
            GlobalId::UsbRec | GlobalId::UsbMix => "The unit didn't accept the USB setting",
        }
    }

    /// Clamps `raw` to the global's range.
    pub fn clamp(self, raw: i64) -> i64 {
        let (lo, hi) = self.range();
        raw.clamp(lo, hi)
    }
}

/// The master level as the unit's display shows it, which is the raw value itself.
pub fn master_level(raw: i64) -> i64 {
    GlobalId::Master.clamp(raw)
}

/// USB record level in dB, which is the raw value minus 12.
pub fn usb_rec_db(raw: i64) -> i64 {
    GlobalId::UsbRec.clamp(raw) - 12
}

/// USB record level as text, such as "+6 dB", with a typographic minus sign below zero.
pub fn usb_rec_label(raw: i64) -> String {
    match usb_rec_db(raw) {
        0 => "0 dB".into(),
        d if d > 0 => format!("+{d} dB"),
        d => format!("\u{2212}{} dB", -d),
    }
}

/// USB playback mix as the unit shows it. The centre value 50 reads "USB:RP". Below it the text is
/// "n USB" and above it "n RP", where n is twice the distance from 50.
pub fn usb_mix_label(raw: i64) -> String {
    let raw = GlobalId::UsbMix.clamp(raw);
    let n = (raw - 50).abs() * 2;
    match raw.cmp(&50) {
        std::cmp::Ordering::Equal => "USB:RP".into(),
        std::cmp::Ordering::Less => format!("{n} USB"),
        std::cmp::Ordering::Greater => format!("{n} RP"),
    }
}

/// State of one device global, from the user's edit to the unit's ack. Times are seconds on any
/// monotonic clock.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Global {
    /// Last value read from or accepted by the unit. `None` while offline or if the read failed.
    pub confirmed: Option<i64>,
    /// The user's value until the unit confirms it. It is shown instead of `confirmed`.
    edit: Option<i64>,
    /// Time of the last change of an edit that has not been sent yet.
    changed_at: Option<f64>,
    /// Set when a drag ends, so the pending edit goes out without the debounce.
    release: bool,
    /// Value sent, waiting for the unit's ack.
    in_flight: Option<i64>,
}

impl Global {
    /// The value to show, which is the user's edit if there is one, else the unit's.
    pub fn shown(&self) -> Option<i64> {
        self.edit.or(self.confirmed)
    }

    /// True while the user is changing the value or a write is on its way.
    pub fn busy(&self) -> bool {
        self.changed_at.is_some() || self.in_flight.is_some()
    }

    /// Takes a value from a read reply or a notification. While the user is editing, their value
    /// stays on screen and is still sent.
    pub fn on_unit(&mut self, raw: i64) {
        self.confirmed = Some(raw);
        if !self.busy() {
            self.edit = None;
        }
    }

    /// Records the user's value `raw` at time `now`. `release` marks the final value of a drag.
    pub fn set(&mut self, raw: i64, now: f64, release: bool) {
        self.edit = Some(raw);
        self.changed_at = Some(now);
        self.release |= release;
    }

    /// Ends a drag, so a pending edit goes out at once.
    pub fn release(&mut self) {
        if self.changed_at.is_some() {
            self.release = true;
        }
    }

    /// The value to send at `now`, if any. An edit is due when no write is in flight and it was
    /// released or has not changed for [`DEBOUNCE_S`]. It then becomes the write in flight.
    pub fn due(&mut self, now: f64) -> Option<i64> {
        if self.in_flight.is_some() {
            return None;
        }
        let t = self.changed_at?;
        if !self.release && now - t < DEBOUNCE_S {
            return None;
        }
        let v = self.edit?;
        self.changed_at = None;
        self.release = false;
        if Some(v) == self.confirmed {
            // The edit ended where the unit already is, so there is nothing to send.
            self.edit = None;
            return None;
        }
        self.in_flight = Some(v);
        Some(v)
    }

    /// Seconds until [`Global::due`] may return a value, or `None` if nothing waits on a timer.
    pub fn wake_in(&self, now: f64) -> Option<f64> {
        let t = self.changed_at?;
        if self.in_flight.is_some() {
            return None; // the ack wakes the app
        }
        Some(if self.release { 0.0 } else { (t + DEBOUNCE_S - now).max(0.0) })
    }

    /// The unit acked a write of `raw`.
    pub fn on_ack(&mut self, raw: i64) {
        self.confirmed = Some(raw);
        if self.in_flight == Some(raw) {
            self.in_flight = None;
        }
        if !self.busy() {
            self.edit = None;
        }
    }

    /// Goes back to the last confirmed value after a write was refused, timed out or could not be
    /// sent. A newer pending edit is dropped too. Returns whether anything was reverted.
    pub fn on_fail(&mut self) -> bool {
        let had = self.edit.is_some() || self.in_flight.is_some();
        self.edit = None;
        self.changed_at = None;
        self.release = false;
        self.in_flight = None;
        had
    }

    /// Drops an edit that has not been sent. The write in flight stays and its ack still counts.
    /// Called when the unit becomes busy, because edits are not queued.
    pub fn drop_pending(&mut self) {
        self.changed_at = None;
        self.release = false;
        if self.in_flight.is_none() {
            self.edit = None;
        }
    }
}

/// All device globals of the connected unit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Globals([Global; 3]);

impl Globals {
    /// The state of global `id`.
    pub fn get(&self, id: GlobalId) -> &Global {
        &self.0[id.index()]
    }

    /// The state of global `id`, to change it.
    pub fn get_mut(&mut self, id: GlobalId) -> &mut Global {
        &mut self.0[id.index()]
    }

    /// The earliest [`Global::wake_in`] of all globals.
    pub fn wake_in(&self, now: f64) -> Option<f64> {
        self.0.iter().filter_map(|g| g.wake_in(now)).reduce(f64::min)
    }
}

/// Steps a device-global slider by one, or by [`GlobalId::big_step`] with Shift, within its range.
pub fn step(id: GlobalId, raw: i64, up: bool, shift: bool) -> i64 {
    let d = if shift { id.big_step() } else { 1 };
    id.clamp(if up { raw + d } else { raw - d })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_ranges_match_the_core_gate() {
        assert_eq!(GlobalId::Master.path(), "system/MASTERVOL");
        assert_eq!(GlobalId::UsbRec.path(), "system/USB REC");
        assert_eq!(GlobalId::UsbMix.path(), "system/USB PBKQ");
        assert_eq!(GlobalId::Master.range(), (0, 99));
        assert_eq!(GlobalId::UsbRec.range(), (0, 36));
        assert_eq!(GlobalId::UsbMix.range(), (0, 100));
        assert_eq!(GlobalId::from_path("system/USB REC"), Some(GlobalId::UsbRec));
        assert_eq!(GlobalId::from_path("system/MODE"), None);
    }

    #[test]
    fn master_level_conversion() {
        assert_eq!(master_level(0), 0);
        assert_eq!(master_level(43), 43);
        assert_eq!(master_level(99), 99);
        assert_eq!(master_level(120), 99);
        assert_eq!(GlobalId::Master.label(7), "07");
        assert_eq!(GlobalId::Master.label(99), "99");
    }

    #[test]
    fn usb_record_level_conversion() {
        assert_eq!(usb_rec_db(12), 0);
        assert_eq!(usb_rec_db(0), -12);
        assert_eq!(usb_rec_db(36), 24);
        assert_eq!(usb_rec_db(40), 24, "clamped to the range");
        assert_eq!(usb_rec_label(12), "0 dB");
        assert_eq!(usb_rec_label(18), "+6 dB");
        assert_eq!(usb_rec_label(9), "\u{2212}3 dB");
        assert_eq!(usb_rec_label(0), "\u{2212}12 dB");
        assert_eq!(usb_rec_label(36), "+24 dB");
    }

    #[test]
    fn usb_play_mix_conversion() {
        assert_eq!(usb_mix_label(50), "USB:RP");
        assert_eq!(usb_mix_label(85), "70 RP");
        assert_eq!(usb_mix_label(100), "100 RP");
        assert_eq!(usb_mix_label(30), "40 USB");
        assert_eq!(usb_mix_label(0), "100 USB");
        assert_eq!(usb_mix_label(51), "2 RP");
    }

    #[test]
    fn steps() {
        assert_eq!(step(GlobalId::Master, 75, true, false), 76);
        assert_eq!(step(GlobalId::Master, 75, true, true), 85);
        assert_eq!(step(GlobalId::Master, 95, true, true), 99);
        assert_eq!(step(GlobalId::Master, 3, false, true), 0);
        assert_eq!(step(GlobalId::UsbRec, 12, true, true), 17);
        assert_eq!(step(GlobalId::UsbMix, 50, false, true), 45);
        assert_eq!(step(GlobalId::UsbMix, 50, false, false), 49);
    }

    #[test]
    fn debounce_then_one_write_in_flight() {
        let mut g = Global::default();
        g.on_unit(99);
        assert_eq!(g.shown(), Some(99));
        g.set(90, 1.000, false);
        g.set(80, 1.050, false);
        assert_eq!(g.shown(), Some(80), "the user's value shows at once");
        assert_eq!(g.due(1.100), None, "80 ms since the last change not over");
        assert!((g.wake_in(1.100).unwrap() - 0.030).abs() < 1e-9);
        assert_eq!(g.due(1.131), Some(80));
        // A newer value waits for the ack, even when released.
        g.set(70, 1.140, true);
        assert_eq!(g.due(2.0), None, "one write in flight");
        assert_eq!(g.wake_in(2.0), None, "the ack wakes the app");
        g.on_ack(80);
        assert_eq!((g.confirmed, g.shown()), (Some(80), Some(70)));
        assert_eq!(g.due(2.0), Some(70), "released: no debounce");
        g.on_ack(70);
        assert_eq!((g.confirmed, g.shown(), g.busy()), (Some(70), Some(70), false));
    }

    #[test]
    fn release_sends_the_final_value_at_once() {
        let mut g = Global { confirmed: Some(50), ..Default::default() };
        g.set(60, 5.0, false);
        g.release();
        assert_eq!(g.due(5.0), Some(60));
    }

    #[test]
    fn refused_write_reverts_to_the_confirmed_value() {
        let mut g = Global { confirmed: Some(12), ..Default::default() };
        g.set(18, 0.0, true);
        assert_eq!(g.due(0.0), Some(18));
        g.set(20, 0.01, false);
        assert!(g.on_fail());
        assert_eq!((g.shown(), g.busy()), (Some(12), false));
        assert_eq!(g.due(1.0), None, "the newer edit is dropped too");
        assert!(!g.on_fail(), "nothing left to revert");
    }

    #[test]
    fn unit_values_follow_unless_the_user_is_editing() {
        let mut g = Global::default();
        g.on_unit(75);
        g.on_unit(43); // EDIT 3 on the unit
        assert_eq!(g.shown(), Some(43));
        g.set(60, 0.0, false);
        g.on_unit(44);
        assert_eq!(g.shown(), Some(60), "the user's edit stays on screen");
        assert_eq!(g.due(0.1), Some(60));
    }

    #[test]
    fn back_to_the_unit_value_sends_nothing() {
        let mut g = Global { confirmed: Some(50), ..Default::default() };
        g.set(55, 0.0, false);
        g.set(50, 0.02, false);
        assert_eq!(g.due(0.2), None);
        assert_eq!((g.shown(), g.busy()), (Some(50), false));
    }

    #[test]
    fn busy_unit_drops_the_pending_edit_but_not_the_write_in_flight() {
        let mut g = Global { confirmed: Some(99), ..Default::default() };
        g.set(90, 0.0, true);
        assert_eq!(g.due(0.0), Some(90));
        g.set(80, 0.01, false);
        g.drop_pending();
        assert_eq!(g.due(1.0), None);
        g.on_ack(90);
        assert_eq!((g.shown(), g.busy()), (Some(90), false));
    }
}
