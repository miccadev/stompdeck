// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — link and sync tests against a simulated unit
// Copyright (C) 2026 Micca Dev
//
// Runs the headless editor against a simulated unit that uses the real framing and the real
// unit's timing. These tests need no hardware and run with the rest of the suite.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use stompdeck_core::client::load_link_state;
use stompdeck_core::sim::{SimRecord, SimTiming, SimUnit};

use super::connection::RECOVER_RETRY_S;
use super::link_bench::{Bench, bank_presets, count, save_banks};
use super::tests::{UNIT_MESSAGES, temp_dir};
use super::*;

/// Longest gap between replayed messages. The bursts are what matters, and a turned knob sends a
/// message every 20 to 80 ms.
const REPLAY_GAP_CAP: f64 = 0.04;

/// A frame of the test harness slower than this means the machine was busy with other tests.
const HARNESS_STALL_MS: f64 = 30.0;

/// A unit like the real one where every reply takes 20 ms, for tests where timing is not the
/// point.
fn quick() -> SimTiming {
    SimTiming {
        prop_think: Duration::from_millis(20),
        write_think: Duration::from_millis(20),
        ..SimTiming::instant()
    }
}

fn unit_preset_value() -> Value {
    super::tests::unit_preset().to_value()
}

/// Runs frames until the machine is quiet, as the first seconds of the suite are busy. Quiet means
/// a second of frames with none slower than three times the fastest, and the wait gives up after
/// 30 s.
fn wait_for_a_quiet_machine(b: &mut Bench) {
    let (mut best, mut calm, mut n) = (f64::MAX, 0, 0);
    let end = Instant::now() + Duration::from_secs(30);
    let mut calm_since = Instant::now();
    while Instant::now() < end && (calm < 20 || calm_since.elapsed() < Duration::from_secs(1)) {
        let t = Instant::now();
        b.frame(Vec::new());
        std::thread::sleep(Duration::from_millis(1));
        let ms = t.elapsed().as_secs_f64() * 1e3;
        n += 1;
        best = best.min(ms);
        if n > 30 && ms <= best * 3.0 {
            calm += 1;
        } else {
            calm = 0;
            calm_since = Instant::now();
        }
    }
}

/// The `ENABLE` of every block that has one, in the unit's edit buffer and in the editor.
fn enables(b: &Bench) -> (BTreeMap<String, i64>, BTreeMap<String, i64>) {
    let unit = DevicePreset::from_value(b.sim.get("preset").unwrap()).unwrap();
    let of = |p: &DevicePreset| p.chain().into_iter().filter_map(|s| Some((s.key, s.enabled?))).collect();
    (of(&unit), b.app.doc.as_ref().map(|d| of(&d.buf)).unwrap_or_default())
}

/// No write is queued or on the wire, and the unit has everything the editor shows.
fn settled(b: &mut Bench) -> bool {
    let Some(c) = &b.app.client else { return false };
    b.app.synced.as_ref() == b.app.doc.as_ref().map(|d| &d.buf)
        && !c.queued().iter().any(Request::is_write)
        && !c.in_flight().is_some_and(|r| r.is_write())
        && b.sim.idle()
}

/// Writes the unit received.
fn edits_received(sim: &SimUnit) -> Vec<Value> {
    sim.log()
        .into_iter()
        .filter_map(|(_, r)| match r {
            SimRecord::Request(v) => Some(v),
            SimRecord::Sent(_) => None,
        })
        .filter(|v| matches!(v[0].as_str(), Some("sp" | "ssc" | "shc" | "mc" | "dc")))
        .collect()
}

fn percentile(xs: &[Duration], q: f64) -> Duration {
    let mut v = xs.to_vec();
    v.sort();
    v[((v.len() - 1) as f64 * q).round() as usize]
}

/// Recorded unit messages replayed at real speed reach the editor's preset within 100 ms, and a
/// preset change starts the edit-buffer read within 100 ms. The editor ends up equal to the unit
/// and writes nothing back.
#[test]
fn recorded_unit_messages_reach_the_editor_in_100_ms_at_the_median() {
    let cache = temp_dir("replay");
    let sim = SimUnit::with_bank(&[unit_preset_value()], SimTiming::unit());
    save_banks(&sim, &cache);
    let (mut b, _) = Bench::start(&cache, sim.clone());
    b.until(Duration::from_secs(10), |b| b.shown() && b.app.splash.is_none())
        .expect("preset shown, splash closed");
    wait_for_a_quiet_machine(&mut b);

    let (mut values, mut loads, mut stalled) = (Vec::new(), Vec::new(), 0usize);
    let mut last_t: Option<f64> = None;
    let mut last_sent = Instant::now();
    for line in UNIT_MESSAGES.lines() {
        let m: Value = serde_json::from_str(line).unwrap();
        let (t, op, path, v) = (
            m["t"].as_f64().unwrap(),
            m["op"].as_str().unwrap(),
            m["path"].as_str().unwrap(),
            m["value"].clone(),
        );
        let gap = last_t.map_or(0.0, |p| (t - p).clamp(0.0, REPLAY_GAP_CAP));
        last_t = Some(t);
        // The gap counts from the previous message, not from the end of its check.
        let wait = Duration::from_secs_f64(gap).saturating_sub(last_sent.elapsed());
        b.until(wait, |_| false);

        let to = v.as_str().unwrap_or_default();
        if op == "cm" && to == "preset" {
            // A preset chosen on the unit. Let the previous read finish first, as if the selector
            // were turned slowly, so the time from this message to its read can be measured. A
            // slot read after a store cannot be cut short, so wait for a free wire too.
            b.until(Duration::from_secs(3), |b| {
                b.app.reread.is_none()
                    && b.app.reread_due.is_none()
                    && b.app.client.as_ref().is_some_and(|c| c.in_flight().is_none())
            });
        }
        let rel = path.strip_prefix("preset/").filter(|r| !r.ends_with("/name"));
        // A value the editor's preset holds with a different value must change in place.
        let in_place = op == "np" && rel.is_some_and(|r| b.buf_at(r).is_some_and(|have| have != v));
        let no_read_pending = b.app.reread.is_none() && b.app.reread_due.is_none();
        let mark = sim.log().len();
        last_sent = Instant::now();
        let slot = |p: &str| p.rsplit('/').next().and_then(|n| n.parse::<u8>().ok()).unwrap();
        match op {
            "np" => sim.turn(path, v.clone()),
            "cm" if path == "preset" => sim.store(slot(to)),
            "cm" => sim.load(path.split('/').nth(1).unwrap(), slot(path)),
            other => panic!("unknown op in the messages: {other}"),
        }
        let sent_at = |b: &Bench| {
            b.sim.log()[mark..].iter().find_map(|(at, r)| match r {
                SimRecord::Sent(s) if s[0] == op && s[2] == path && s[3] == v => Some(*at),
                _ => None,
            })
        };
        let frames_before = b.frame_ms.len();
        if in_place {
            let rel = rel.unwrap();
            b.until(Duration::from_secs(3), |b| b.buf_at(rel).as_ref() == Some(&v))
                .unwrap_or_else(|| panic!("never shown: {line}"));
            let seen = Instant::now();
            // The unit logs the message once its frame is acked.
            b.until(Duration::from_millis(200), |b| sent_at(b).is_some());
            let sent = sent_at(&b).unwrap_or_else(|| panic!("never sent: {line}"));
            // The harness draws its own frames in a debug build alongside the rest of the suite.
            // A sample taken while one of those frames stalled says nothing about the app, so it
            // is only counted.
            if b.frame_ms[frames_before..].iter().any(|ms| *ms > HARNESS_STALL_MS) {
                stalled += 1;
            } else {
                values.push(seen.saturating_duration_since(sent));
            }
        } else if op == "cm" && to == "preset" && no_read_pending {
            let read = |b: &Bench| {
                b.sim.log()[mark..].iter().find_map(|(at, r)| match r {
                    SimRecord::Request(q) if q[0] == "rc" && q[2] == "preset" => Some(*at),
                    _ => None,
                })
            };
            b.until(Duration::from_secs(3), |b| read(b).is_some() && sent_at(b).is_some())
                .unwrap_or_else(|| panic!("no read after: {line}"));
            loads.push(read(&b).unwrap().saturating_duration_since(sent_at(&b).unwrap()));
        }
    }
    // Once the unit rests, the last reads finish.
    b.until(Duration::from_secs(10), |b| {
        b.app.reread.is_none() && b.app.reread_due.is_none() && b.sim.idle()
    })
    .expect("the last read of the edit buffer finished");
    b.until(Duration::from_millis(400), |_| false);

    let (v50, v95, vmax) = (percentile(&values, 0.5), percentile(&values, 0.95), percentile(&values, 1.0));
    let lmax = percentile(&loads, 1.0);
    println!(
        "replay: {} values in place (+ {stalled} left out, harness frame over {HARNESS_STALL_MS} ms): median {v50:?}, p95 {v95:?}, max {vmax:?}; {} preset changes → read asked: max {lmax:?}",
        values.len(),
        loads.len()
    );
    // Samples left out for a stalled harness still count as replayed. In the full suite that can
    // be half of them.
    assert!(
        values.len() + stalled >= 130 && values.len() >= 50 && loads.len() >= 5,
        "the messages were replayed: {} values (+ {stalled} left out), {} loads",
        values.len(),
        loads.len()
    );
    // The target is 100 ms. The maximum leaves room for a machine busy with the rest of the suite.
    assert!(v50 <= Duration::from_millis(100), "unit → editor median {v50:?} (max {vmax:?})");
    assert!(vmax <= Duration::from_millis(500), "unit → editor max {vmax:?} (median {v50:?})");
    assert!(percentile(&loads, 0.5) <= Duration::from_millis(100), "preset change → read: {loads:?}");
    assert!(lmax <= Duration::from_millis(500), "preset change → read: {loads:?}");

    let unit = DevicePreset::from_value(sim.get("preset").unwrap()).unwrap();
    let d = b.app.doc.as_ref().unwrap();
    assert_eq!(d.source, Source::EditBuffer);
    assert_eq!(d.buf.name(), unit.name(), "the editor shows the unit's preset");
    assert_eq!(
        crate::sync::sanitize(&d.buf),
        crate::sync::sanitize(&unit),
        "the editor equals the unit's edit buffer"
    );
    assert_eq!(b.app.synced.as_ref(), Some(&d.buf), "nothing is due to be written");
    assert_eq!(edits_received(&sim), Vec::<Value>::new(), "the editor wrote nothing back");
    assert!(
        b.app.toasts.is_empty(),
        "no toast: {:?}",
        b.app.toasts.iter().map(|t| &t.title).collect::<Vec<_>>()
    );
    b.close();
    let _ = std::fs::remove_dir_all(&cache);
}

/// After fast clicks and a knob drag the unit ends with exactly what the editor shows. A drag goes
/// out as a few writes, never one per step.
#[test]
fn fast_clicks_and_knob_drags_end_right_on_the_unit() {
    let cache = temp_dir("fast");
    let sim = SimUnit::with_bank(&[unit_preset_value()], SimTiming::unit());
    save_banks(&sim, &cache);
    let (mut b, _) = Bench::start(&cache, sim.clone());
    b.until(Duration::from_secs(10), |b| b.shown() && b.app.splash.is_none()).expect("preset shown");
    wait_for_a_quiet_machine(&mut b);
    let keys: Vec<String> = enables(&b).1.into_keys().collect();
    assert!(keys.len() >= 4, "{keys:?}");
    let before = enables(&b).0;

    for key in keys.iter().take(2) {
        for n in [5usize, 1] {
            let path = format!("preset/fxc/{key}/ENABLE");
            let sent_before = count(&sim, "sp", &path);
            for _ in 0..n {
                b.app.apply(Action::ToggleBlock(key.clone(), ToggleFrom::Test));
                b.until(Duration::from_millis(100), |_| false);
            }
            b.until(Duration::from_secs(5), settled).expect("writes settled");
            let (unit, editor) = enables(&b);
            assert_eq!(unit, editor, "after {n} fast clicks on block {key}");
            let sent = count(&sim, "sp", &path) - sent_before;
            assert!((1..=n).contains(&sent), "{n} clicks on {key}: {sent} writes");
        }
    }
    // After six clicks each block is back where it was.
    assert_eq!(enables(&b).0, before);
    // Click every block once, 100 ms apart, and then again.
    for round in 0..2 {
        for key in &keys {
            b.app.apply(Action::ToggleBlock(key.clone(), ToggleFrom::Test));
            b.until(Duration::from_millis(100), |_| false);
        }
        b.until(Duration::from_secs(5), settled).expect("writes settled");
        let (unit, editor) = enables(&b);
        assert_eq!(unit, editor, "a click on every block, round {round}");
        assert_eq!(unit == before, round == 1, "all inverted, then all back");
    }

    // A knob dragged over twelve frames.
    let path = "preset/fxc/4/fx/RVB LEVL";
    let start = sim.get(path).and_then(|v| v.as_i64()).expect("the fixture's reverb level");
    let sent_before = count(&sim, "sp", path);
    for i in 1..=12 {
        b.app.apply(Action::SetParam {
            key: "4".into(),
            param: "RVB LEVL".into(),
            value: start + i,
            begin: i == 1,
        });
        b.frame(Vec::new());
        std::thread::sleep(Duration::from_millis(15));
    }
    b.until(Duration::from_secs(5), settled).expect("the drag settled");
    assert_eq!(sim.get(path), Some(json!(start + 12)), "the unit has the last value");
    assert_eq!(b.buf_at("fxc/4/fx/RVB LEVL"), Some(json!(start + 12)));
    let sent = count(&sim, "sp", path) - sent_before;
    // The unit takes about 0.1 s per write, and the steps queued behind it merge into one.
    assert!((1..=11).contains(&sent), "12 steps were sent as {sent} writes");
    // Nothing but those switches and that knob was ever written.
    let other: Vec<Value> = edits_received(&sim)
        .into_iter()
        .filter(|v| v[0] != "sp" || !(v[2].as_str().is_some_and(|p| p.ends_with("/ENABLE")) || v[2] == path))
        .collect();
    assert_eq!(other, Vec::<Value>::new());
    b.close();
    let _ = std::fs::remove_dir_all(&cache);
}

/// While the user bank is read in the background, a click goes out as soon as the read on the
/// wire is done, ahead of every queued read. The queue keeps moving while no frames are drawn.
#[test]
fn an_edit_overtakes_background_reads_and_the_queue_moves_without_frames() {
    let cache = temp_dir("overtake");
    let sim = SimUnit::with_bank(&[unit_preset_value()], SimTiming::unit());
    let (mut b, _) = Bench::start(&cache, sim.clone());
    b.until(Duration::from_secs(10), |b| b.shown()).expect("preset shown");
    wait_for_a_quiet_machine(&mut b);
    let slot_read = |r: &Request| matches!(r, Request::ReadContainer(p) if p.starts_with("banks/"));
    for round in 0..2 {
        b.until(Duration::from_secs(5), |b| {
            b.app.client.as_ref().is_some_and(|c| {
                c.in_flight().as_ref().is_some_and(slot_read) && c.queued().iter().any(slot_read)
            })
        })
        .expect("a slot read on the wire, more queued");
        let mark = sim.log().len();
        let t = Instant::now();
        // A click is applied and sent to the client in the same frame.
        b.app.apply(Action::ToggleBlock("4".into(), ToggleFrom::Test));
        b.app.sync_device();
        // The read on the wire when the click is queued may finish first. On a busy machine it
        // can be a newer read than the one seen above, started before the click existed.
        let on_wire = match b.app.client.as_ref().and_then(|c| c.in_flight()) {
            Some(Request::ReadContainer(p)) => Some(p),
            _ => None,
        };
        b.until(Duration::from_secs(5), |b| {
            b.sim.log()[mark..].iter().any(|(_, r)| matches!(r, SimRecord::Request(v) if v[0] == "sp"))
        })
        .expect("the write arrived");
        let log = sim.log();
        let at =
            log[mark..].iter().position(|(_, r)| matches!(r, SimRecord::Request(v) if v[0] == "sp")).unwrap();
        let reads_first: Vec<&Value> = log[mark..mark + at]
            .iter()
            .filter_map(|(_, r)| match r {
                SimRecord::Request(v) if v[0] == "rc" && on_wire.as_deref() != v[2].as_str() => Some(v),
                _ => None,
            })
            .collect();
        assert!(
            reads_first.is_empty(),
            "round {round}: no read was started between the click and its write \
             (on the wire at the click: {on_wire:?}; started: {reads_first:?})"
        );
        let took = log[mark + at].0.saturating_duration_since(t);
        assert!(
            took <= Duration::from_millis(4500),
            "round {round}: click → write on the unit {took:?} (one slot read at most)"
        );
        // Not `settled`, because the bank read goes on and the unit is never idle here.
        b.until(Duration::from_secs(5), |b| {
            let (unit, editor) = enables(b);
            unit == editor && b.app.synced.as_ref() == b.app.doc.as_ref().map(|d| &d.buf)
        })
        .expect("the unit has the switch");
        // Background reads start again a second after the edit.
        b.until(Duration::from_millis(1100), |_| false);
    }
    let (unit, editor) = enables(&b);
    assert_eq!(unit, editor);

    // With no frames at all, as when the window is minimised, the client thread goes on.
    let before = b.bank_reads("user");
    let t0 = Instant::now();
    while b.bank_reads("user") < before + 2 && t0.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let read = b.bank_reads("user") - before;
    assert!(read >= 2, "slot reads while no frame was drawn: {read}");
    b.close();
    let _ = std::fs::remove_dir_all(&cache);
}

/// On the first start the splash stays until the whole user bank is in. On the next start the
/// saved bank shows at once, and the silent change check waits for the splash to close.
#[test]
fn the_splash_closes_only_with_the_whole_user_bank() {
    let cache = temp_dir("splash");
    let sim = SimUnit::with_bank(&bank_presets(), quick());
    let (mut b, t0) = Bench::start(&cache, sim.clone());
    assert_eq!(b.app.user_known_count(), 0);
    let (mut waited_for_the_bank, mut known_at_close, mut bar) = (false, None, 0);
    b.until(Duration::from_secs(20), |b| {
        let known = b.app.user_known_count();
        if let crate::panels::splash::Phase::Reading { done, .. } = b.app.splash_phase() {
            bar = bar.max(done);
        }
        match &b.app.splash {
            Some(s) if s.is_closing() => {
                known_at_close.get_or_insert(known);
            }
            Some(_) => {
                waited_for_the_bank |=
                    b.shown() && known < SLOTS && t0.elapsed() > Duration::from_millis(1400)
            }
            None => {}
        }
        b.app.splash.is_none()
    })
    .expect("the splash closed");
    assert!(
        waited_for_the_bank,
        "the splash was still open after 1.4 s with the preset shown and the bank incomplete"
    );
    assert_eq!(known_at_close, Some(SLOTS), "it began to close with the whole bank in the library");
    assert!(bar >= SLOTS - 1, "the bar ran to the end: {bar}");
    let mut late = false;
    b.until(Duration::from_millis(400), |b| {
        late |= b.app.reading() || b.app.user_known_count() != SLOTS;
        false
    });
    assert!(!late, "nothing loads in after the splash");
    b.until(Duration::from_secs(20), |_| {
        crate::preset_cache::load("user", &crate::preset_cache::user_path(&cache))
            .is_ok_and(|s| s.known() == SLOTS)
    })
    .expect("bank saved");
    b.close();

    // Second start.
    let (mut b, t0) = Bench::start(&cache, sim.clone());
    assert_eq!(b.app.user_known_count(), SLOTS, "99 listed before the unit answers");
    let checks = count(&sim, "rp", "/FACTMODIFY");
    let reads = b.bank_reads("user");
    let mut early = 0;
    b.until(Duration::from_secs(10), |b| {
        if b.app.splash.is_some() {
            early = count(&b.sim, "rp", "/FACTMODIFY") - checks;
        }
        b.app.splash.is_none()
    })
    .expect("the splash closed");
    let closed = t0.elapsed();
    assert!(b.shown(), "the preset is shown when the splash closes");
    assert!(closed <= Duration::from_secs(15), "second start: splash closed after {closed:?}");
    assert_eq!(early, 0, "the change check waits for the splash");
    let mut visible = false;
    b.until(Duration::from_secs(20), |b| {
        visible |= b.app.reading();
        b.app.lib.user.iter().all(|s| s.fresh)
    })
    .expect("the saved bank was checked");
    assert!(!visible, "the check is silent");
    assert_eq!(count(&sim, "rp", "/FACTMODIFY") - checks, SLOTS, "one counter per slot");
    assert_eq!(b.bank_reads("user"), reads, "no slot is read again");
    b.close();
    let _ = std::fs::remove_dir_all(&cache);
}

/// A preset stored by another computer or program since the bank was saved is found by its
/// counter. Only that slot is read again, and nothing is written.
#[test]
fn a_slot_changed_elsewhere_is_found_by_its_counter() {
    let cache = temp_dir("changed-elsewhere");
    let sim = SimUnit::with_bank(&bank_presets(), SimTiming::instant());
    save_banks(&sim, &cache);
    sim.set_quietly("banks/user/40/name", json!("Changed Elsewhere"));
    sim.set_quietly("banks/user/40/FACTMODIFY", json!(3));
    let (mut b, _) = Bench::start(&cache, sim.clone());
    assert_eq!(b.app.user_known_count(), SLOTS);
    b.until(Duration::from_secs(20), |b| b.app.lib.user.iter().all(|s| s.fresh))
        .expect("the user bank was not checked in time");
    assert_eq!(count(&sim, "rp", "/FACTMODIFY"), SLOTS, "every counter checked");
    assert_eq!(b.bank_reads("user"), 1, "only the changed slot is read");
    assert_eq!(b.app.lib.user[40].name.as_deref(), Some("Changed Elsewhere"));
    assert_eq!(edits_received(&sim), Vec::<Value>::new(), "nothing written");
    b.close();
    let _ = std::fs::remove_dir_all(&cache);
}

/// If a connection ends in the middle of a slot read, the unit keeps waiting for the ack of its
/// frame and drops every request until it gets one. The next start releases the old reply and
/// gets ready all the same, even when the saved frame number is a few frames old.
#[test]
fn a_start_after_a_session_that_died_during_a_read_does_not_hang() {
    let cache = temp_dir("died");
    let state = cache.join("link-state.json");
    let sim = SimUnit::with_bank(&[unit_preset_value()], SimTiming::unit());
    for stale in [false, true] {
        let cut = Arc::new(AtomicBool::new(false));
        let (mut a, _) = Bench::start_hooked(&cache, sim.clone(), |app| {
            app.hooks.link_state = Some(state.clone());
            app.hooks.cut = Some(cut.clone());
        });
        a.until(Duration::from_secs(10), |b| b.shown())
            .unwrap_or_else(|| panic!("stale {stale}: preset shown"));
        a.until(Duration::from_secs(10), |b| {
            b.sim.mid_reply()
                && b.app
                    .client
                    .as_ref()
                    .and_then(|c| c.in_flight())
                    .is_some_and(|r| matches!(r, Request::ReadContainer(p) if p.starts_with("banks/")))
        })
        .expect("in the middle of a slot read");
        cut.store(true, Ordering::Relaxed);
        sim.host_lost();
        a.until(Duration::from_secs(5), |b| matches!(b.app.dialog, Some(Dialog::ConnectionLost)))
            .expect("connection lost");
        a.close();
        // The comm thread of the dead connection writes its last frame number as it stops.
        std::thread::sleep(Duration::from_millis(150));
        if stale && let Some(n) = load_link_state(&state) {
            stompdeck_core::client::save_link_state(&state, n.wrapping_sub(3));
        }
        let reads = sim.requests("rc").len();

        let (mut b, t) =
            Bench::start_hooked(&cache, sim.clone(), |app| app.hooks.link_state = Some(state.clone()));
        b.until(Duration::from_secs(30), |b| b.app.is_ready()).unwrap_or_else(|| {
            let log: Vec<&str> = b.app.console.lines.iter().map(|l| l.text.as_str()).collect();
            panic!("stale {stale}: the next start never got ready: {log:#?}")
        });
        let ready = t.elapsed();
        assert!(ready <= Duration::from_secs(30), "stale {stale}: ready after {ready:?}");
        b.until(Duration::from_secs(5), |b| b.shown()).expect("the preset is shown");
        b.until(Duration::from_secs(8), |b| b.sim.requests("rc").len() >= reads + 3)
            .expect("reading goes on");
        assert!(b.app.dialog.is_none(), "no dialog: {:?}", b.app.dialog.is_some());
        println!(
            "start after a connection that was cut mid-read (saved frame number {}): ready after {ready:?}",
            if stale { "3 old" } else { "current" }
        );
        b.close();
        std::thread::sleep(Duration::from_millis(150));
    }
    let _ = std::fs::remove_dir_all(&cache);
}

/// After the cable is pulled during "Read all user presets again", the unit ignores the first
/// handshake. The app tries again by itself, and once the unit answers the read goes on with the
/// slots it had not reached.
#[test]
fn read_all_again_goes_on_after_a_reconnect_that_needed_two_tries() {
    let cache = temp_dir("resume");
    let sim = SimUnit::with_bank(&bank_presets(), SimTiming::unit());
    save_banks(&sim, &cache);
    let (mut b, _) = Bench::start(&cache, sim.clone());
    b.until(Duration::from_secs(10), |b| b.app.is_ready() && b.shown() && b.app.splash.is_none())
        .expect("started");
    b.app.read_user_bank_again();
    b.until(Duration::from_secs(20), |b| b.app.user_read_count() >= 3).expect("three slots read again");
    assert!(b.app.lib.reading_all);
    b.app.port = Some("SIM".into());
    sim.unplug();
    b.until(Duration::from_secs(10), |b| matches!(b.app.dialog, Some(Dialog::ConnectionLost)))
        .expect("connection lost");
    let done = b.app.resume_read_all.clone().expect("the read is remembered");
    let left = done.iter().filter(|d| !**d).count();
    assert!((1..=SLOTS - 3).contains(&left), "{left} left");

    // Plugged in again, the unit takes nothing yet and the handshake fails.
    let deaf = SimUnit::with_bank(&bank_presets(), SimTiming::instant());
    deaf.deaf(true);
    TEST_UNIT.with(|u| *u.borrow_mut() = Some(deaf));
    b.app.connect("SIM".into());
    b.until(Duration::from_secs(12), |b| b.app.client.is_none()).expect("the failed try is given up");
    assert!(matches!(b.app.dialog, Some(Dialog::ConnectionLost)), "the dialog stays");
    assert!(b.app.not_ready.is_none() && b.app.conn_lost && b.app.recovering, "no \"Device not ready\"");
    assert!(b.app.next_scan_at <= b.app.now() + RECOVER_RETRY_S, "the next try comes at once");

    // The next try, after the scan finds the unit again, gets its answer.
    let back = SimUnit::with_bank(&bank_presets(), SimTiming::instant());
    TEST_UNIT.with(|u| *u.borrow_mut() = Some(back.clone()));
    b.sim = back.clone();
    b.app.connect("SIM".into());
    b.until(Duration::from_secs(10), |b| b.app.is_ready()).expect("reconnected");
    b.frame(Vec::new());
    assert!(b.app.dialog.is_none() && !b.app.recovering, "the dialog closed by itself");
    b.until(Duration::from_secs(20), |b| !b.app.lib.reading_all && b.app.lib.user.iter().all(|s| s.fresh))
        .expect("the read went on to the end");
    let slot_reads = back
        .requests("rc")
        .iter()
        .filter(|(_, m)| m[2].as_str().is_some_and(|p| p.starts_with("banks/user/")))
        .count();
    assert_eq!(slot_reads, left, "only the slots not reached before the cut are read");
    assert!(b.app.console.lines.iter().any(|l| l.text.contains("going on with reading all presets again")));
    b.close();
    let _ = std::fs::remove_dir_all(&cache);
}

/// Starting up saves the user bank only a handful of times and wakes the window a few times per
/// message at most. An idle connected app does neither.
#[test]
fn disk_writes_and_wake_ups_are_counted() {
    let cache = temp_dir("counts");
    let sim = SimUnit::with_bank(&bank_presets(), quick());
    // The first start reads all 99 slots.
    let (mut b, _) = Bench::start(&cache, sim.clone());
    let mut frames = 0usize;
    b.until(Duration::from_secs(30), |b| {
        frames += 1;
        b.app.lib.user.iter().all(|s| s.fresh) && b.app.lib.factory.iter().all(|s| s.fresh)
    })
    .expect("first start done");
    let (saves, wakes, messages) =
        (b.app.hooks.user_saves, b.app.hooks.wakes.load(Ordering::Relaxed), sim.log().len());
    println!(
        "first start: {frames} frames, {messages} messages, {saves} saves of the user bank, {wakes} wake-ups"
    );
    assert!(saves <= 15, "first start: {saves} saves of the user bank in {frames} frames");
    assert!(wakes <= 4 * messages + 50, "first start: {wakes} wake-ups for {messages} messages");
    b.close();

    // The second start runs the change check.
    let from = sim.log().len();
    let (mut b, _) = Bench::start(&cache, sim.clone());
    let mut frames = 0usize;
    b.until(Duration::from_secs(30), |b| {
        frames += 1;
        b.app.splash.is_none() && b.app.lib.user.iter().all(|s| s.fresh)
    })
    .expect("second start done");
    b.until(Duration::from_millis(300), |_| false);
    let (saves, wakes, messages) =
        (b.app.hooks.user_saves, b.app.hooks.wakes.load(Ordering::Relaxed), sim.log().len() - from);
    println!(
        "second start: {frames} frames, {messages} messages, {saves} saves of the user bank, {wakes} wake-ups"
    );
    assert!(saves <= 3, "second start: {saves} saves of the user bank in {frames} frames");
    assert!(wakes <= 4 * messages + 50, "second start: {wakes} wake-ups for {messages} messages");
    // Idle and connected, nothing happens.
    b.until(Duration::from_millis(500), |_| false);
    assert_eq!(b.app.hooks.user_saves, saves, "idle: no disk write");
    let idle_wakes = b.app.hooks.wakes.load(Ordering::Relaxed) - wakes;
    assert!(idle_wakes <= 2, "idle: {idle_wakes} wake-ups in 0.5 s");
    b.close();
    let _ = std::fs::remove_dir_all(&cache);
}

/// The unit sends no message while the expression pedal moves, so the editor reads the linked
/// value. It shows the value without a write, an undo step or the modified marker, and the reads
/// never hold up an edit.
#[test]
fn the_pedal_is_followed_without_writes_undo_or_the_modified_marker() {
    let cache = temp_dir("pedal");
    let mut preset = unit_preset_value();
    preset["ctrls"]["altTreadle"]["LNK"] = json!("../../fxc/0/fx/PEDAL");
    preset["fxc"]["0"]["ENABLE"] = json!(1);
    let sim = SimUnit::with_bank(&[preset], SimTiming::unit());
    save_banks(&sim, &cache);
    let (mut b, _) = Bench::start(&cache, sim.clone());
    b.until(Duration::from_secs(10), |b| b.shown() && b.app.splash.is_none()).expect("preset shown");
    let reads = |b: &Bench| b.app.client.as_ref().map_or(0, |c| c.watch_reads());
    b.until(Duration::from_secs(30), |b| reads(b) >= 3).expect("pedal reads started after the bank check");
    wait_for_a_quiet_machine(&mut b);
    let writes_before = edits_received(&sim).len();

    // With the wah on, the linked value follows the pedal step by step.
    let mut took = Vec::new();
    for v in [12, 35, 61, 99, 48, 3] {
        let t = Instant::now();
        sim.set_quietly("preset/fxc/0/fx/PEDAL", json!(v));
        b.until(Duration::from_secs(10), |b| b.buf_at("fxc/0/fx/PEDAL") == Some(json!(v)))
            .expect("wah position shown");
        took.push(t.elapsed());
        assert!(b.app.pedal_moving("0", "PEDAL"), "value bubble on the wah's PEDAL knob");
        assert!(!b.app.pedal_moving("0", "WAH LEVL") && !b.app.pedal_moving("6", "VOLUME"));
    }
    took.sort();
    println!(
        "pedal → editor: median {:.0} ms, max {:.0} ms",
        took[took.len() / 2].as_secs_f64() * 1e3,
        took[took.len() - 1].as_secs_f64() * 1e3
    );
    // A value is read every 300 ms at rest and every 100 ms while it moves, and a read takes
    // about 40 ms. The limits leave room for a machine busy with the rest of the suite.
    assert!(took[took.len() - 1] < Duration::from_millis(4000), "{took:?}");
    assert!(took[took.len() / 2] < Duration::from_millis(1500), "moving: about ten reads a second: {took:?}");
    let d = b.app.doc.as_ref().unwrap();
    assert_eq!((d.dirty(), d.undo_depth()), (false, 0), "the pedal is not an edit");
    assert_eq!(b.app.synced.as_ref(), Some(&d.buf));

    // At rest the reads go on at the slow rate and wake nobody.
    b.until(Duration::from_millis(3200), |_| false);
    let (wakes, n) = (b.app.hooks.wakes.load(Ordering::Relaxed), reads(&b));
    b.until(Duration::from_secs(1), |_| false);
    let (wakes, n) = (b.app.hooks.wakes.load(Ordering::Relaxed) - wakes, reads(&b) - n);
    println!("pedal at rest: {n} reads and {wakes} wake-ups in 1 s");
    assert!((2..=6).contains(&n), "{n} reads in 1 s at rest");
    assert!(wakes <= 2, "{wakes} wake-ups in 1 s with the pedal at rest");
    assert!(!b.app.pedal_moving("0", "PEDAL"), "the bubble is gone");

    // No reads while the user moves the mouse.
    let n = reads(&b);
    b.move_pointer_for(Duration::from_millis(700));
    assert!(reads(&b) - n <= 1, "{} reads while the pointer moved", reads(&b) - n);

    // A missed toe switch message is caught by reading the switch once a second, and the pedal
    // then drives the Volume block.
    sim.set_quietly("preset/fxc/0/ENABLE", json!(0));
    b.until(Duration::from_secs(3), |b| b.buf_at("fxc/0/ENABLE") == Some(json!(0))).expect("wah off shown");
    sim.set_quietly("preset/fxc/6/VOLUME", json!(40));
    b.until(Duration::from_secs(2), |b| b.buf_at("fxc/6/VOLUME") == Some(json!(40))).expect("volume shown");
    assert!(b.app.pedal_moving("6", "VOLUME"));
    let d = b.app.doc.as_ref().unwrap();
    assert!(!d.block_dirty("6") && d.undo_depth() == 0);
    // With the unit's message the switch shows at once.
    sim.turn("preset/fxc/0/ENABLE", json!(1));
    b.until(Duration::from_secs(1), |b| b.buf_at("fxc/0/ENABLE") == Some(json!(1))).expect("wah on shown");
    sim.set_quietly("preset/fxc/0/fx/PEDAL", json!(77));
    b.until(Duration::from_secs(2), |b| b.buf_at("fxc/0/fx/PEDAL") == Some(json!(77)))
        .expect("wah position shown again");
    assert_eq!(edits_received(&sim).len(), writes_before, "nothing was written for the pedal");

    // An edit while the pedal is being read, against the same edit without pedal reads.
    let median = |b: &mut Bench, off: bool| {
        b.app.hooks.no_pedal_watch = off;
        b.until(Duration::from_millis(400), |_| false);
        let mut xs: Vec<Duration> = (0..15)
            .map(|i| {
                // The pedal keeps moving, so the reads run at the fast rate.
                sim.set_quietly("preset/fxc/0/fx/PEDAL", json!(20 + i));
                let t = b.edit_latency(30 + i);
                b.until(Duration::from_secs(5), settled).expect("settled");
                b.until(Duration::from_millis(40 + 7 * i as u64), |_| false);
                t
            })
            .collect();
        xs.sort();
        xs[xs.len() / 2]
    };
    let without = median(&mut b, true);
    let with = median(&mut b, false);
    println!(
        "edit → unit: median {:.1} ms without pedal reads, {:.1} ms with",
        without.as_secs_f64() * 1e3,
        with.as_secs_f64() * 1e3
    );
    assert!(
        with < without + Duration::from_millis(400),
        "an edit waits for one pedal read at most: {with:?} vs {without:?}"
    );

    // Nothing is read while the unit is in the tuner, and the reads resume when it is ready.
    sim.turn("system/MODE", json!(1));
    b.until(Duration::from_millis(400), |_| false);
    let n = reads(&b);
    b.until(Duration::from_millis(800), |_| false);
    assert_eq!(reads(&b), n, "no pedal read while the unit is busy");
    sim.turn("system/MODE", json!(0));
    b.until(Duration::from_secs(5), |b| reads(b) > n).expect("pedal reads again after the unit is ready");
    b.close();
    let _ = std::fs::remove_dir_all(&cache);
}
