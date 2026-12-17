// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — link benchmarks against a simulated unit
// Copyright (C) 2026 Micca Dev
//
// Runs the editor headless against a simulated unit with the timings of a real RP360 XP. The
// benchmarks time start-up, frames during bulk reads and edits in both directions, print the
// numbers and check them against targets.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Run with
//! `cargo test --release -p stompdeck-ui link_bench -- --ignored --nocapture --test-threads=1`.

use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui::{self, Pos2, RawInput, Rect, vec2};
use serde_json::{Value, json};
use stompdeck_core::sim::{SimRecord, SimTiming, SimUnit};

use super::connection::CONNECTION_LOST;
use super::tests::temp_dir;
use super::*;

/// The fixture preset closest in size to a real one, about 1.3 KB as an `rc` reply.
pub(super) fn bank_presets() -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../stompdeck-core/tests/fixtures/bank.json");
    let bank: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let lead = bank["presets"].as_array().unwrap().iter().find(|p| p["name"] == "Fixture Lead").unwrap();
    vec![lead.clone()]
}

pub(super) struct Bench {
    pub ctx: egui::Context,
    pub app: EditorApp,
    pub frame: eframe::Frame,
    pub sim: SimUnit,
    /// UI time of each frame in milliseconds, for layout and tessellation without the GPU.
    pub frame_ms: Vec<f64>,
    pub(super) pointer: f32,
}

impl Bench {
    /// Starts the editor with any saved banks in `cache` and connects it to a fresh unit.
    pub fn start(cache: &Path, sim: SimUnit) -> (Self, Instant) {
        Self::start_hooked(cache, sim, |_| {})
    }

    /// Like [`Self::start`], with `before` setting up test hooks before the app connects.
    pub fn start_hooked(cache: &Path, sim: SimUnit, before: impl FnOnce(&mut EditorApp)) -> (Self, Instant) {
        TEST_UNIT.with(|u| *u.borrow_mut() = Some(sim.clone()));
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = EditorApp::new(&cc, None, None);
        let t0 = Instant::now();
        app.load_saved_bank_from(cache.to_path_buf());
        before(&mut app);
        app.connect("SIM".into());
        let b =
            Self { ctx, app, frame: eframe::Frame::_new_kittest(), sim, frame_ms: Vec::new(), pointer: 0.0 };
        (b, t0)
    }

    /// Runs one frame as the window would, with `events` as its input.
    pub fn frame(&mut self, events: Vec<egui::Event>) {
        self.frame_focused(true, events);
    }

    /// Like [`Self::frame`], with `focused` false as if another window were in front.
    pub fn frame_focused(&mut self, focused: bool, events: Vec<egui::Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))),
            events,
            focused,
            ..Default::default()
        };
        let t = Instant::now();
        let app = &mut self.app;
        let frame = &mut self.frame;
        let mut out = self.ctx.run_ui(input, |ui| eframe::App::ui(app, ui, frame));
        out.textures_delta.clear();
        std::hint::black_box(self.ctx.tessellate(out.shapes, out.pixels_per_point));
        self.frame_ms.push(t.elapsed().as_secs_f64() * 1e3);
    }

    /// Runs frames until `done` and returns how long that took, or `None` after `max`. Frames come
    /// about once a millisecond, as the window redraws as soon as the client wakes it.
    pub fn until(&mut self, max: Duration, mut done: impl FnMut(&mut Self) -> bool) -> Option<Duration> {
        let t = Instant::now();
        while t.elapsed() < max {
            self.frame(Vec::new());
            if done(self) {
                return Some(t.elapsed());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        None
    }

    /// Runs frames for `d` with the pointer moving, as when the user reaches for a knob.
    pub fn move_pointer_for(&mut self, d: Duration) {
        let t = Instant::now();
        while t.elapsed() < d {
            self.pointer = (self.pointer + 3.0) % 600.0;
            self.frame(vec![egui::Event::PointerMoved(Pos2::new(400.0 + self.pointer, 300.0))]);
            std::thread::sleep(Duration::from_millis(16));
        }
    }

    pub fn shown(&self) -> bool {
        self.app.edit_buffer_shown && self.app.doc.as_ref().is_some_and(|d| d.source == Source::EditBuffer)
    }

    pub fn buf_at(&self, rel: &str) -> Option<Value> {
        stompdeck_core::notify::value_at(&self.app.doc.as_ref()?.buf, rel).cloned()
    }

    /// Chain key and name of an integer parameter in the open preset.
    fn some_param(&self) -> (String, String) {
        let preset = self.sim.get("preset").unwrap();
        for (k, block) in preset["fxc"].as_object().unwrap() {
            if let Some(fx) = block["fx"].as_object()
                && let Some((p, _)) = fx.iter().find(|(p, v)| *p != "name" && v.is_i64())
            {
                return (k.clone(), p.clone());
            }
        }
        panic!("no parameter");
    }

    /// Time from an edit in the editor until its `sp` reaches the unit.
    pub fn edit_latency(&mut self, value: i64) -> Duration {
        let (key, param) = self.some_param();
        let before = self.sim.requests("sp").len();
        let t = Instant::now();
        self.app.apply(Action::SetParam { key, param, value, begin: true });
        self.until(Duration::from_secs(5), |b| b.sim.requests("sp").len() > before).expect("sp sent");
        self.sim.requests("sp")[before].0.saturating_duration_since(t)
    }

    /// Time from a knob turn on the unit until the editor shows the value.
    fn unit_latency(&mut self, value: i64) -> Duration {
        let (key, param) = self.some_param();
        let t = Instant::now();
        self.sim.turn(&format!("preset/fxc/{key}/fx/{param}"), json!(value));
        let rel = format!("fxc/{key}/fx/{param}");
        self.until(Duration::from_secs(5), |b| b.buf_at(&rel) == Some(json!(value))).expect("value shown");
        t.elapsed()
    }

    pub fn bank_reads(&self, bank: &str) -> usize {
        let prefix = format!("banks/{bank}/");
        self.sim
            .log()
            .iter()
            .filter(|(_, r)| matches!(r, SimRecord::Request(v) if v[0] == "rc" && v[2].as_str().is_some_and(|p| p.starts_with(&prefix))))
            .count()
    }

    pub fn close(mut self) {
        eframe::App::on_exit(&mut self.app, None);
        TEST_UNIT.with(|u| *u.borrow_mut() = None);
    }
}

fn stats(label: &str, xs: &[Duration]) -> (f64, f64) {
    let mut ms: Vec<f64> = xs.iter().map(|d| d.as_secs_f64() * 1e3).collect();
    ms.sort_by(f64::total_cmp);
    let p = |q: f64| ms[((ms.len() - 1) as f64 * q).round() as usize];
    let (med, max) = (p(0.5), ms[ms.len() - 1]);
    println!(
        "  {label:<52} n {:>3}  median {med:>6.1} ms  p90 {:>6.1} ms  max {max:>6.1} ms",
        ms.len(),
        p(0.9)
    );
    (med, max)
}

fn frame_stats(label: &str, ms: &[f64]) -> f64 {
    let mut v = ms.to_vec();
    v.sort_by(f64::total_cmp);
    let p = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    let max = v[v.len() - 1];
    println!(
        "  {label:<52} n {:>5}  median {:>5.2} ms  p99 {:>5.2} ms  max {max:>6.2} ms",
        v.len(),
        p(0.5),
        p(0.99)
    );
    max
}

/// First start without saved banks. The banks are read in the background while the user edits in
/// the editor and on the unit.
#[test]
#[ignore]
fn link_bench_first_start() {
    let cache = temp_dir("first");
    let sim = SimUnit::with_bank(&bank_presets(), SimTiming::unit());
    let (mut b, t0) = Bench::start(&cache, sim);
    println!("\nlink bench — first start, no saved banks (simulated unit, real timings)");
    b.until(Duration::from_secs(10), |b| b.shown()).expect("preset shown");
    let shown = t0.elapsed();
    println!("  start-up → current preset shown: {:.0} ms", shown.as_secs_f64() * 1e3);
    b.frame_ms.clear();

    // An edit or a knob turn every few seconds while the bulk reads run.
    let (mut cold, mut reached, mut unit_first, mut unit_next) = (vec![], vec![], vec![], vec![]);
    let end = Instant::now() + Duration::from_secs(60);
    let mut v = 10;
    // Time the edits at random against the slot reads, which take 0.65 s each.
    let mut seed = u64::from(std::process::id()) | 1;
    let mut random_ms = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    while Instant::now() < end {
        // Background reads run again after the pause.
        let wait = 1200 + random_ms(700);
        b.until(Duration::from_millis(wait), |_| false);
        v = (v + 7) % 90;
        match cold.len() + reached.len() + unit_first.len() {
            n if n % 3 == 0 => cold.push(b.edit_latency(v)),
            n if n % 3 == 1 => {
                let m0 = Instant::now();
                b.move_pointer_for(Duration::from_millis(500));
                reached.push(b.edit_latency(v));
                if std::env::var_os("BENCH_TRACE").is_some() {
                    for (t, r) in b.sim.log() {
                        if t + Duration::from_millis(800) >= m0 {
                            let ms = if t >= m0 {
                                (t - m0).as_millis() as i64
                            } else {
                                -((m0 - t).as_millis() as i64)
                            };
                            println!("    {ms:>6} ms {r:?}");
                        }
                    }
                }
            }
            _ => {
                unit_first.push(b.unit_latency(v));
                for _ in 0..4 {
                    std::thread::sleep(Duration::from_millis(80));
                    v = (v + 1) % 90;
                    unit_next.push(b.unit_latency(v));
                }
            }
        }
    }
    println!(
        "  user slot reads done in 60 s: {} (+ {} factory)",
        b.bank_reads("user"),
        b.bank_reads("factory")
    );
    stats("editor → unit, during bulk reads, no input before", &cold);
    let (_, reach_max) = stats("editor → unit, during bulk reads, pointer moved 0.5 s", &reached);
    stats("unit → editor, during bulk reads, first step", &unit_first);
    stats("unit → editor, during bulk reads, next steps", &unit_next);
    let worst_frame = frame_stats("UI frame during bulk reads", &b.frame_ms);
    b.close();
    let _ = std::fs::remove_dir_all(&cache);
    assert!(worst_frame <= 33.0, "frame time");
    assert!(reach_max <= 250.0, "editor → unit while background reads run");
}

/// Saves both banks of `sim` into `cache`, as if the app had run before.
pub(super) fn save_banks(sim: &SimUnit, cache: &Path) {
    let slots = |bank: &str| -> Vec<Option<DevicePreset>> {
        (0..SLOTS)
            .map(|n| sim.get(&format!("banks/{bank}/{n}")).and_then(|v| DevicePreset::from_value(v).ok()))
            .collect()
    };
    let saved = |slots| crate::preset_cache::SavedBank {
        model: Some("RP360XP".into()),
        firmware: Some("1.3.0".into()),
        slots,
    };
    stompdeck_core::files::save_atomic(
        &crate::preset_cache::user_path(cache),
        crate::preset_cache::to_json("user", &saved(slots("user"))).as_bytes(),
    )
    .unwrap();
    stompdeck_core::files::save_atomic(
        &crate::preset_cache::factory_path(cache, "RP360XP", "1.3.0"),
        crate::preset_cache::to_json("factory", &saved(slots("factory"))).as_bytes(),
    )
    .unwrap();
}

/// Start with both banks saved. The factory bank is never read and the user bank only checked.
#[test]
#[ignore]
fn link_bench_cached_start() {
    let cache = temp_dir("cached");
    let sim = SimUnit::with_bank(&bank_presets(), SimTiming::unit());
    save_banks(&sim, &cache);

    let (mut b, t0) = Bench::start(&cache, sim);
    println!("\nlink bench — start with saved banks (simulated unit, real timings)");
    let listed = b.app.lib.user.iter().filter(|s| s.preset.is_some()).count();
    println!("  saved presets listed before the unit answers: {listed} user, {} factory", {
        b.app.lib.factory.iter().filter(|s| s.preset.is_some()).count()
    });
    b.until(Duration::from_secs(10), |b| b.shown()).expect("preset shown");
    let shown = t0.elapsed();
    println!("  start-up → current preset shown: {:.0} ms", shown.as_secs_f64() * 1e3);
    let checked =
        b.until(Duration::from_secs(60), |b| b.app.lib.user.iter().all(|s| s.fresh)).expect("bank checked");
    println!(
        "  user bank checked (FACTMODIFY per slot, after the splash): {:.1} s; slot reads {}, factory reads {}",
        (shown + checked).as_secs_f64(),
        b.bank_reads("user"),
        b.bank_reads("factory")
    );
    b.frame_ms.clear();
    let (mut edit, mut unit) = (vec![], vec![]);
    for i in 0..20 {
        b.until(Duration::from_millis(150), |_| false);
        edit.push(b.edit_latency(20 + i));
        b.until(Duration::from_millis(150), |_| false);
        unit.push(b.unit_latency(60 - i));
    }
    let (_, edit_max) = stats("editor → unit, idle", &edit);
    let (_, unit_max) = stats("unit → editor, idle", &unit);
    frame_stats("UI frame, idle editing", &b.frame_ms);
    let factory = b.bank_reads("factory");
    b.close();
    let _ = std::fs::remove_dir_all(&cache);
    assert_eq!(factory, 0, "factory bank never read when saved");
    assert!(shown <= Duration::from_secs(3), "start-up with saved banks");
    assert!(edit_max <= 100.0, "editor → unit, idle");
    assert!(unit_max <= 100.0, "unit → editor, idle");
}

pub(super) fn count(sim: &SimUnit, op: &str, path_suffix: &str) -> usize {
    sim.requests(op).iter().filter(|(_, v)| v[2].as_str().is_some_and(|p| p.ends_with(path_suffix))).count()
}

/// The first start reads both banks and saves them without writing to the unit. A second start
/// checks every counter in the background and reads no slot whole. A preset stored while the app
/// was closed is found by its counter and read alone. A store on the unit while connected is read
/// too, and the saved bank follows.
#[test]
fn saved_bank_flow_with_simulated_unit() {
    let cache = temp_dir("saved-flow");
    let sim = SimUnit::with_bank(&bank_presets(), SimTiming::instant());
    let saved = || crate::preset_cache::load("user", &crate::preset_cache::user_path(&cache)).ok();
    let all_fresh =
        |b: &Bench| b.app.lib.user.iter().all(|s| s.fresh) && b.app.lib.factory.iter().all(|s| s.fresh);
    let wait = Duration::from_secs(20);

    // 1. The first start reads and saves 99 slots per bank and writes nothing to the unit.
    let (mut b, _) = Bench::start(&cache, sim.clone());
    b.until(wait, |b| all_fresh(b) && saved().is_some_and(|s| s.known() == SLOTS))
        .expect("bank read and saved");
    assert_eq!((b.bank_reads("user"), b.bank_reads("factory")), (SLOTS, SLOTS));
    assert!(sim.requests("sp").is_empty() && sim.requests("ssc").is_empty(), "no write");
    b.close();

    // 2. The second start checks the counters and reads no slot whole.
    let (mut b, _) = Bench::start(&cache, sim.clone());
    assert_eq!(b.app.user_known_count(), SLOTS, "listed at once");
    let checks = count(&sim, "rp", "/FACTMODIFY");
    b.until(wait, |b| b.app.lib.user.iter().all(|s| s.fresh)).expect("the user bank was not checked in time");
    b.until(Duration::from_millis(300), |_| false);
    assert_eq!(count(&sim, "rp", "/FACTMODIFY") - checks, SLOTS, "every counter checked");
    assert_eq!((b.bank_reads("user"), b.bank_reads("factory")), (SLOTS, SLOTS), "nothing read again");
    b.close();

    // 3. A store on the unit while the app was closed raises the counter by one.
    sim.set_quietly("banks/user/5/name", json!("Stored Closed"));
    sim.set_quietly("banks/user/5/FACTMODIFY", json!(1));
    let (mut b, _) = Bench::start(&cache, sim.clone());
    b.until(wait, |b| b.app.lib.user.iter().all(|s| s.fresh)).expect("the user bank was not checked in time");
    assert_eq!(b.bank_reads("user"), SLOTS + 1, "only the changed slot is read");
    assert_eq!(b.app.lib.user[5].name.as_deref(), Some("Stored Closed"));

    // 4. A store on the unit while connected is read and saved.
    sim.store(7);
    let factmodify_7 = |s: &crate::preset_cache::SavedBank| {
        s.slots[7].as_ref().and_then(|p| p.as_object().get("FACTMODIFY").cloned())
    };
    b.until(wait, |_| saved().is_some_and(|s| factmodify_7(&s) == Some(json!(1))))
        .expect("saved after the store");
    assert_eq!(b.bank_reads("user"), SLOTS + 2);
    b.close();
    let _ = std::fs::remove_dir_all(&cache);
}

/// The unit goes away during the bank read and comes back. The app reconnects, the "Connection
/// lost" dialog and its toast close by themselves, and the read resumes.
#[test]
fn reconnect_closes_the_connection_lost_dialog() {
    let cache = temp_dir("lost");
    let sim = SimUnit::with_bank(&bank_presets(), SimTiming::unit());
    let (mut b, _) = Bench::start(&cache, sim.clone());
    b.until(Duration::from_secs(10), |b| b.app.is_ready() && b.app.user_known_count() >= 2).expect("reading");
    b.app.port = Some("SIM".into());
    sim.unplug();
    b.until(Duration::from_secs(10), |b| matches!(b.app.dialog, Some(Dialog::ConnectionLost)))
        .expect("connection lost dialog");
    b.app.toast(ToastKind::Error, CONNECTION_LOST, "The unit stopped answering.", None);
    // Plug in a fresh unit with the same content, as the next scan would find it.
    let back = SimUnit::with_bank(&bank_presets(), SimTiming::instant());
    TEST_UNIT.with(|u| *u.borrow_mut() = Some(back.clone()));
    b.sim = back;
    b.app.connect("SIM".into());
    b.until(Duration::from_secs(10), |b| b.app.is_ready()).expect("reconnected");
    b.frame(Vec::new());
    assert!(b.app.dialog.is_none(), "the dialog closed by itself");
    assert!(!b.app.toasts.iter().any(|t| t.title == CONNECTION_LOST), "and its toast");
    b.until(Duration::from_secs(20), |b| b.app.lib.user.iter().all(|s| s.fresh)).expect("the read resumed");
    b.close();
    let _ = std::fs::remove_dir_all(&cache);
}
