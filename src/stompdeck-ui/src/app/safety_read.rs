// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — safety-net read of the unit's edit buffer
// Copyright (C) 2026 Micca Dev
//
// The unit does not report every change it makes to its edit buffer. To catch the rest, the
// editor reads the whole edit buffer when its window gets the focus back and after a quiet spell,
// and takes over whatever differs. Nothing here writes to the unit.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Safety-net read of the edit buffer.
//!
//! The read runs when the window gets the focus back, and once per quiet spell of [`IDLE_S`]
//! without user input or messages from the unit. It never runs in the tuner, which is
//! `system/MODE` 1, or in Preset Bypass, MODE 2, because a request pending there ends the tuner
//! that follows. Bulk reads, stores, backups, restores and other reads of the edit buffer hold it
//! back too, and a read still queued is withdrawn when one of them starts.
//!
//! The read is one `rc preset` at the lowest priority, sent only when the link is idle and matched
//! to its reply by request id. A message from the unit or a write from the editor while it is in
//! flight makes the reply stale, and a stale reply is dropped.
//!
//! Each value that differs is applied as if the unit had reported it, with no write, no undo step
//! and no modified marker. A value the user has edited but not yet sent keeps the user's value.
//! Every correction is logged, so the console shows what the unit did not report.

use serde_json::Value;
use stompdeck_core::client::Priority;
use stompdeck_core::model::DevicePreset;
use stompdeck_core::notify::{LeafChange, apply_value, leaf_changes, value_at};
use stompdeck_core::protocol::Request;

use super::link::edit_buffer_read;
use super::{Dir, EditorApp, Reread};

/// Seconds without user input or messages from the unit before the idle read.
pub(crate) const IDLE_S: f64 = 15.0;

/// Why a safety read was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    /// The window got the focus back.
    Focus,
    /// [`IDLE_S`] without input or message.
    Idle,
}

impl Why {
    fn text(self) -> String {
        match self {
            Why::Focus => "window focus".into(),
            Why::Idle => format!("quiet for {IDLE_S} s"),
        }
    }
}

/// Progress of the safety read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum State {
    #[default]
    None,
    /// Queued but not sent yet.
    Queued(Why),
    /// Sent as request `id`. `stale` is set when the edit buffer changes before the reply arrives.
    InFlight { id: u32, why: Why, stale: bool },
}

/// When the safety read is due and whether one is in flight.
#[derive(Debug, Clone)]
pub(crate) struct SafetyNet {
    /// The read queued or in flight, if any.
    pub state: State,
    /// App time of the last user input or message from the unit.
    pub last_activity: f64,
    /// An idle read is due once the app has been quiet for [`IDLE_S`].
    pub idle_due: bool,
    /// A read is due because the window got the focus back.
    pub focus_due: bool,
    /// The window had the focus in the last frame.
    pub had_focus: bool,
    /// Values corrected since the app started, counted for the tests.
    #[cfg(test)]
    pub corrections: usize,
}

impl Default for SafetyNet {
    fn default() -> Self {
        Self {
            state: State::None,
            last_activity: 0.0,
            idle_due: true,
            focus_due: false,
            had_focus: true,
            #[cfg(test)]
            corrections: 0,
        }
    }
}

impl SafetyNet {
    /// Restarts the quiet spell after a message from the unit. A read in flight may already be
    /// older than the editor's copy.
    pub(crate) fn on_unit_message(&mut self, now: f64) {
        self.last_activity = now;
        self.idle_due = true;
        self.make_stale();
    }

    /// Marks a read in flight as stale, after a write or another read of the edit buffer.
    pub(crate) fn make_stale(&mut self) {
        if let State::InFlight { stale, .. } = &mut self.state {
            *stale = true;
        }
    }

    /// Drops the pending read when the connection closes or is lost.
    pub(crate) fn forget(&mut self) {
        self.state = State::None;
    }
}

impl EditorApp {
    /// Whether a safety read may go out or stay queued.
    fn safety_read_allowed(&self) -> bool {
        self.is_ready()
            && !self.conn_lost
            && self.splash.is_none()
            && self.edit_buffer_shown
            && self.synced.is_some()
            && self.doc.is_some()
            && self.follows_unit()
            && !self.unit_busy
            && !self.unit_held
            && self.reread.is_none()
            && self.reread_due.is_none()
            && self.store_pending.is_none()
            && self.backup.is_none()
            && self.restore.is_none()
            && !self.reading()
            && !self.lib.user.iter().any(|s| s.checking)
            && self.gesture.is_none()
    }

    /// Runs every frame. Queues the safety read when it is due and withdraws a queued one that is
    /// not allowed to go out. `focused` tells whether the window has the focus, `input` whether
    /// the user did anything.
    pub(super) fn safety_tick(&mut self, focused: bool, input: bool) {
        let now = self.now();
        let net = &mut self.safety;
        if input {
            net.last_activity = now;
            net.idle_due = true;
        }
        if focused && !net.had_focus {
            net.focus_due = true;
        }
        net.had_focus = focused;
        let allowed = self.safety_read_allowed();
        if let State::Queued(why) = self.safety.state {
            if !allowed {
                if let Some(c) = &mut self.client {
                    c.cancel_queued(&edit_buffer_read());
                }
                self.safety.state = State::None;
                match why {
                    Why::Focus => self.safety.focus_due = true,
                    Why::Idle => self.safety.idle_due = true,
                }
            }
            return;
        }
        if self.safety.state != State::None || !allowed {
            return;
        }
        let why = if self.safety.focus_due {
            Why::Focus
        } else if self.safety.idle_due {
            let wait = IDLE_S - (now - self.safety.last_activity);
            if wait > 0.0 {
                self.ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
                return;
            }
            Why::Idle
        } else {
            return;
        };
        // Wait for an idle link so the read never lands between the requests of another task.
        let Some(c) = &self.client else { return };
        if c.in_flight().is_some() || !c.queued().is_empty() {
            return;
        }
        self.safety.focus_due = false;
        self.safety.idle_due = false;
        self.safety.state = State::Queued(why);
        self.request_at(edit_buffer_read(), Priority::Background);
    }

    /// Records the request id once the client sends the queued safety read.
    pub(super) fn safety_on_sent(&mut self, id: u32, request: &Request) {
        if let State::Queued(why) = self.safety.state
            && *request == edit_buffer_read()
        {
            self.safety.state = State::InFlight { id, why, stale: false };
        }
    }

    /// Called when the edit buffer is re-read for another reason. A queued safety read is the same
    /// request, which the client sends only once, so it is dropped. One already in flight is older
    /// than the re-read and goes stale. The idle read stays due, as it covers what happens later.
    pub(super) fn safety_on_reread(&mut self) {
        // The re-read also covers a read due for the window focus.
        self.safety.focus_due = false;
        match self.safety.state {
            State::Queued(_) => self.safety.state = State::None,
            State::InFlight { .. } => self.safety.make_stale(),
            State::None => {}
        }
    }

    /// Whether request `id` is the safety read in flight.
    pub(super) fn safety_owns(&self, id: u32) -> bool {
        matches!(self.safety.state, State::InFlight { id: sid, .. } if sid == id)
    }

    /// Handles the answer to the safety read. A failure is only logged, and the next read follows
    /// when it is due.
    pub(super) fn safety_on_answer(&mut self, answer: Result<Option<Value>, String>) {
        let State::InFlight { why, stale, .. } = std::mem::take(&mut self.safety.state) else { return };
        match answer {
            Ok(Some(v)) => self.on_safety_read(why, stale, v),
            Ok(None) => self.log(Dir::Warn, format!("safety read ({}): empty reply", why.text())),
            Err(e) => self.log(Dir::Warn, format!("safety read ({}): {e}", why.text())),
        }
    }

    /// Takes over whatever differs between the unit's edit buffer and the editor's copy.
    fn on_safety_read(&mut self, why: Why, stale: bool, value: Value) {
        let preset = match DevicePreset::from_value(value) {
            Ok(p) => p,
            Err(e) => {
                self.log(Dir::Warn, format!("safety read ({}): {e}", why.text()));
                return;
            }
        };
        if stale {
            self.log(
                Dir::Info,
                format!("safety read ({}): dropped, the edit buffer changed while it was read", why.text()),
            );
            return;
        }
        if !self.follows_unit() || self.unit_busy {
            return;
        }
        let preset = self.normalized("edit buffer", preset);
        let Some(synced) = &self.synced else { return };
        match leaf_changes(synced, &preset) {
            Some(changes) => {
                for c in changes {
                    self.safety_correct(why, c);
                }
            }
            None => {
                // The models or the chain differ. The unit reports such changes, so this is rare.
                // Take the whole preset unless the user has edits not sent yet.
                let unsent = self.doc.as_ref().zip(self.synced.as_ref()).is_some_and(|(d, s)| d.buf != *s);
                if unsent {
                    self.log(
                        Dir::Warn,
                        format!(
                            "safety read ({}): the unit's blocks differ, the editor keeps its unsent edits",
                            why.text()
                        ),
                    );
                    return;
                }
                self.log(
                    Dir::Warn,
                    format!(
                        "safety read ({}): the unit's blocks differ without a message from it, showing the unit's preset",
                        why.text()
                    ),
                );
                #[cfg(test)]
                {
                    self.safety.corrections += 1;
                }
                self.on_reread(Reread::Refresh, preset);
            }
        }
    }

    /// Shows one value that differs on the unit, without marking it as an edit.
    fn safety_correct(&mut self, why: Why, c: LeafChange) {
        let LeafChange { path: rel, old, new } = c;
        let device_path = format!("preset/{rel}");
        let (Some(synced), Some(d)) = (&mut self.synced, &mut self.doc) else { return };
        // Record the unit's value as known.
        apply_value(synced, &rel, &new);
        if self.gesture.as_deref() == Some(device_path.as_str()) || value_at(&d.buf, &rel) != Some(&old) {
            // The user has changed it and the change has not reached the unit yet. The user's
            // value wins and goes out as usual.
            self.log(
                Dir::Info,
                format!(
                    "safety read ({}): {device_path}: the unit has {new}, the editor keeps its own edit",
                    why.text()
                ),
            );
            return;
        }
        // A value that was not modified before stays unmodified, so it gets no marker.
        let was_modified = value_at(&d.stored, &rel) != Some(&old);
        apply_value(&mut d.buf, &rel, &new);
        if !was_modified {
            apply_value(&mut d.stored, &rel, &new);
        }
        #[cfg(test)]
        {
            self.safety.corrections += 1;
        }
        self.log(
            Dir::Info,
            format!(
                "safety read ({}): {device_path} changed from {old} to {new} without a message from the unit",
                why.text()
            ),
        );
        self.ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use eframe::egui;
    use serde_json::json;
    use stompdeck_core::sim::{SimRecord, SimTiming, SimUnit};

    use super::super::link_bench::{Bench, save_banks};
    use super::super::tests::temp_dir;
    use super::super::{Action, Dir};
    use super::{IDLE_S, State};

    /// The fixture preset's reverb level, which the expression pedal does not drive.
    const PATH: &str = "preset/fxc/4/fx/RVB LEVL";
    const REL: &str = "fxc/4/fx/RVB LEVL";

    /// Connects the editor to a simulated unit with up-to-date saved banks and waits until the
    /// start-up reads are done and the link is idle.
    fn start(name: &str, timing: SimTiming) -> (Bench, SimUnit, std::path::PathBuf) {
        let cache = temp_dir(name);
        let sim = SimUnit::with_bank(&[super::super::tests::unit_preset().to_value()], timing);
        save_banks(&sim, &cache);
        let (mut b, _) = Bench::start_hooked(&cache, sim.clone(), |app| app.hooks.no_pedal_watch = true);
        b.until(Duration::from_secs(20), |b| {
            b.shown()
                && b.app.splash.is_none()
                && !b.app.lib.user.iter().any(|s| s.checking)
                && b.app.client.as_ref().is_some_and(|c| c.queued().is_empty() && c.in_flight().is_none())
                && b.sim.idle()
        })
        .expect("preset shown, start-up reads done");
        (b, sim, cache)
    }

    fn preset_reads(sim: &SimUnit) -> usize {
        sim.requests("rc").iter().filter(|(_, v)| v[2] == "preset").count()
    }

    /// Writes the unit received.
    fn writes(sim: &SimUnit) -> usize {
        sim.log()
            .iter()
            .filter(|(_, r)| {
                matches!(r, SimRecord::Request(v) if matches!(v[0].as_str(), Some("sp" | "ssc" | "shc" | "mc" | "dc")))
            })
            .count()
    }

    fn logged(b: &Bench, text: &str) -> bool {
        b.app.console.lines.iter().any(|l| l.text.contains(text))
    }

    /// Gives the focus to another window and then back to the editor.
    fn focus_back(b: &mut Bench) {
        b.frame_focused(false, Vec::new());
        b.frame_focused(false, Vec::new());
        b.frame_focused(true, Vec::new());
    }

    fn quiet_for(b: &mut Bench, d: Duration) {
        b.until(d, |_| false);
    }

    /// A value the unit changed without a message shows up after the window gets the focus back
    /// and after the quiet time. Each time there is one read and one log line with the old and new
    /// value, and no write, undo step or modified marker.
    #[test]
    fn a_value_the_unit_did_not_report_is_corrected_after_focus_and_after_the_quiet_time() {
        let (mut b, sim, cache) = start(
            "safety-focus",
            SimTiming { prop_think: Duration::from_millis(20), ..SimTiming::instant() },
        );
        let start_v = sim.get(PATH).and_then(|v| v.as_i64()).expect("the fixture's reverb level");
        let (writes0, reads0) = (writes(&sim), preset_reads(&sim));
        // The first idle read is not due yet, so nothing reads the change.
        sim.set_quietly(PATH, json!(start_v + 7));
        quiet_for(&mut b, Duration::from_millis(300));
        assert_eq!(b.buf_at(REL), Some(json!(start_v)), "nothing reads the edit buffer by itself");
        assert_eq!(preset_reads(&sim), reads0);

        // Window focus.
        focus_back(&mut b);
        b.until(Duration::from_secs(6), |b| b.buf_at(REL) == Some(json!(start_v + 7)))
            .expect("corrected after focus");
        assert_eq!(preset_reads(&sim), reads0 + 1, "one read");
        let d = b.app.doc.as_ref().unwrap();
        assert_eq!((d.dirty(), d.undo_depth()), (false, 0), "no modified marker, no undo step");
        assert_eq!(b.app.synced.as_ref(), Some(&d.buf));
        assert!(logged(
            &b,
            &format!("safety read (window focus): {PATH} changed from {} to {}", start_v, start_v + 7)
        ));
        assert_eq!(b.app.safety.corrections, 1);

        // The quiet time counts from the last input or message.
        sim.set_quietly(PATH, json!(start_v + 12));
        // Move the mouse twice, since the first move only places the pointer.
        b.frame(vec![egui::Event::PointerMoved(egui::pos2(300.0, 300.0))]);
        b.frame(vec![egui::Event::PointerMoved(egui::pos2(306.0, 302.0))]);
        assert!(b.app.safety.idle_due, "input starts a quiet spell");
        quiet_for(&mut b, Duration::from_millis(300));
        assert_eq!(preset_reads(&sim), reads0 + 1, "not before the quiet time");
        // Stop a few seconds short of the quiet time, leaving room for a slow machine, then go
        // past it.
        b.app.advance_clock(IDLE_S - 5.0);
        quiet_for(&mut b, Duration::from_millis(300));
        assert_eq!(preset_reads(&sim), reads0 + 1, "not early");
        b.app.advance_clock(5.5);
        b.until(Duration::from_secs(6), |b| b.buf_at(REL) == Some(json!(start_v + 12)))
            .expect("corrected after the quiet time");
        assert!(logged(
            &b,
            &format!(
                "safety read (quiet for {IDLE_S} s): {PATH} changed from {} to {}",
                start_v + 7,
                start_v + 12
            )
        ));
        assert_eq!(preset_reads(&sim), reads0 + 2);
        let d = b.app.doc.as_ref().unwrap();
        assert_eq!((d.dirty(), d.undo_depth()), (false, 0));

        // One read per quiet spell, and none while nothing happens.
        b.app.advance_clock(3.0 * IDLE_S);
        quiet_for(&mut b, Duration::from_millis(400));
        assert_eq!(preset_reads(&sim), reads0 + 2, "no read without a new reason");
        // With nothing different there is no log line and no correction.
        focus_back(&mut b);
        b.until(Duration::from_secs(6), |_| preset_reads(&sim) == reads0 + 3).expect("read on focus");
        quiet_for(&mut b, Duration::from_millis(200));
        assert_eq!(b.app.safety.corrections, 2);
        assert_eq!(writes(&sim), writes0, "nothing was written to the unit");
        b.close();
        let _ = std::fs::remove_dir_all(&cache);
    }

    /// No safety read goes out in the tuner, MODE 1, or in Preset Bypass, MODE 2, whatever its
    /// reason. Back at MODE 0 the due read follows.
    #[test]
    fn no_safety_read_while_the_unit_is_in_its_tuner_or_preset_bypass() {
        let (mut b, sim, cache) =
            start("safety-mode", SimTiming { prop_think: Duration::from_millis(20), ..SimTiming::instant() });
        let start_v = sim.get(PATH).and_then(|v| v.as_i64()).unwrap();
        for (i, mode) in [2, 1].into_iter().enumerate() {
            sim.turn("system/MODE", json!(mode));
            b.until(Duration::from_secs(10), |b| if mode == 1 { b.app.unit_busy } else { b.app.unit_held })
                .expect("mode seen");
            let reads = preset_reads(&sim);
            sim.set_quietly(PATH, json!(start_v + 1 + i as i64));
            focus_back(&mut b);
            b.app.advance_clock(IDLE_S + 1.0);
            quiet_for(&mut b, Duration::from_millis(1500));
            assert_eq!(preset_reads(&sim), reads, "MODE {mode}: no read of the edit buffer");
            assert!(matches!(b.app.safety.state, State::None), "MODE {mode}: nothing queued");
            sim.turn("system/MODE", json!(0));
            b.until(Duration::from_secs(4), |b| b.buf_at(REL) == Some(json!(start_v + 1 + i as i64)))
                .expect("read once the unit is back");
            quiet_for(&mut b, Duration::from_millis(300));
            assert!(preset_reads(&sim) > reads);
            if mode == 2 {
                // Only the safety read finds this change. After the tuner the editor re-reads the
                // whole edit buffer anyway.
                assert!(!b.app.doc.as_ref().unwrap().dirty(), "MODE 2: no modified marker");
            }
        }
        b.close();
        let _ = std::fs::remove_dir_all(&cache);
    }

    /// A knob turned while the safety read is in flight makes the read stale. The user's value
    /// stays in the editor and reaches the unit.
    #[test]
    fn a_user_edit_during_the_safety_read_wins() {
        // A preset read takes about 0.4 s here, close to the unit's 0.35 s.
        let timing = SimTiming {
            prop_think: Duration::from_millis(20),
            write_think: Duration::from_millis(20),
            comp_think_per_byte: Duration::from_micros(300),
            ..SimTiming::instant()
        };
        let (mut b, sim, cache) = start("safety-edit", timing);
        let start_v = sim.get(PATH).and_then(|v| v.as_i64()).unwrap();
        sim.set_quietly(PATH, json!(start_v + 20));
        focus_back(&mut b);
        b.until(Duration::from_secs(10), |b| matches!(b.app.safety.state, State::InFlight { .. }))
            .expect("safety read on the wire");
        let t = Instant::now();
        b.app.apply(Action::SetParam {
            key: "4".into(),
            param: "RVB LEVL".into(),
            value: start_v + 3,
            begin: true,
        });
        b.until(Duration::from_secs(10), |b| {
            matches!(b.app.safety.state, State::None)
                && b.sim.idle()
                && b.app.client.as_ref().is_some_and(|c| c.queued().is_empty() && c.in_flight().is_none())
        })
        .expect("read and write done");
        assert!(t.elapsed() < Duration::from_secs(10));
        assert_eq!(b.buf_at(REL), Some(json!(start_v + 3)), "the editor keeps the user's value");
        assert_eq!(sim.get(PATH), Some(json!(start_v + 3)), "and the unit has it");
        assert!(logged(&b, "dropped, the edit buffer changed while it was read"));
        assert_eq!(b.app.safety.corrections, 0);
        assert!(!b.app.console.lines.iter().any(|l| l.dir == Dir::Error));
        b.close();
        let _ = std::fs::remove_dir_all(&cache);
    }
}
