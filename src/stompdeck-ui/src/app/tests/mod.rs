// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tests of the editor state
// Copyright (C) 2026 Micca Dev
//
// Helpers shared by the editor's test modules, with one module per area of the editor. The
// editor runs headless on a 1440 by 900 screen, with no window, no device and none of the user's
// files.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

mod about;
mod backup;
mod bank;
mod busy_globals;
mod edits;
mod frame;
mod link;
mod settings;
mod splash;
mod unit_sync;
mod updates;

use super::connection::MOCK_PORT;
use super::*;

/// The app without a window, device or files, on a 1440 by 900 screen.
pub(super) fn headless() -> (egui::Context, EditorApp, eframe::Frame) {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = EditorApp::new(&cc, None, None);
    // The splash screen has its own tests, so start without it.
    app.splash = None;
    (ctx, app, eframe::Frame::_new_kittest())
}

/// The headless app with preset 3 of the fixture bank open, as `--screenshot-main` starts it.
fn headless_with_preset() -> (egui::Context, EditorApp, eframe::Frame) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let backup = root.join(crate::app::FIXTURE_BANK);
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = EditorApp::new(&cc, None, Some(format!("{}#3", backup.display())));
    app.splash = None;
    app.fill_library_from_backup(&backup).unwrap();
    // The start-up open is a deferred action, as in the first frame.
    settle_actions(&mut app);
    assert!(app.doc.is_some(), "preset #3 open");
    (ctx, app, eframe::Frame::_new_kittest())
}

pub(super) fn key_event(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

/// Runs frames until the automatic UI scale has settled and returns the last output. The scale
/// has settled once the logical screen size stays the same for three frames.
pub(super) fn settle(
    ctx: &egui::Context,
    app: &mut EditorApp,
    frame: &mut eframe::Frame,
) -> egui::FullOutput {
    let (mut last, mut same) = (egui::Rect::NOTHING, 0);
    for _ in 0..60 {
        let out = run_frame(ctx, app, frame, vec![]);
        let now = ctx.content_rect();
        same = if now == last { same + 1 } else { 0 };
        last = now;
        if same >= 3 {
            return out;
        }
    }
    panic!("UI scale did not settle");
}

pub(super) fn run_frame(
    ctx: &egui::Context,
    app: &mut EditorApp,
    frame: &mut eframe::Frame,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    run_frame_on(ctx, app, frame, events, egui::vec2(1440.0, 900.0))
}

/// [`run_frame`] on a screen of `size` points.
pub(super) fn run_frame_on(
    ctx: &egui::Context,
    app: &mut EditorApp,
    frame: &mut eframe::Frame,
    events: Vec<egui::Event>,
    size: egui::Vec2,
) -> egui::FullOutput {
    use eframe::egui::{Pos2, RawInput, Rect};
    // A real window also reports changes to the held modifiers, which the shortcuts read. Hold
    // those of this frame's key event, or none.
    let held = events
        .iter()
        .find_map(|e| match e {
            egui::Event::Key { modifiers, .. } => Some(*modifiers),
            _ => None,
        })
        .unwrap_or_default();
    let changed = (held != ctx.input(|i| i.modifiers)).then_some(egui::Event::ModifiersChanged(held));
    let events = changed.into_iter().chain(events).collect();
    let input =
        RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, frame));
    out.textures_delta.clear();
    out
}

/// Centre of the AccessKit button labelled `label` in a frame's output.
pub(super) fn button_centre(out: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
    button_centre_in(out.platform_output.accesskit_update.as_ref()?, label)
}

/// [`button_centre`] in an AccessKit update kept from a frame.
pub(super) fn button_centre_in(update: &egui::accesskit::TreeUpdate, label: &str) -> Option<egui::Pos2> {
    update.nodes.iter().find_map(|(_, n)| {
        let b = n.bounds()?;
        (n.role() == egui::accesskit::Role::Button && n.label() == Some(label))
            .then(|| egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32))
    })
}

/// Bounds in egui points of the AccessKit node with this role and label.
fn node_rect(out: &egui::FullOutput, role: egui::accesskit::Role, label: &str) -> Option<egui::Rect> {
    let update = out.platform_output.accesskit_update.as_ref()?;
    update.nodes.iter().find_map(|(_, n)| {
        let b = n.bounds()?;
        (n.role() == role && n.label() == Some(label)).then(|| {
            egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            )
        })
    })
}

pub(super) fn click_at(
    ctx: &egui::Context,
    app: &mut EditorApp,
    frame: &mut eframe::Frame,
    at: egui::Pos2,
) -> egui::FullOutput {
    use eframe::egui::{Event, Modifiers, PointerButton};
    run_frame(ctx, app, frame, vec![Event::PointerMoved(at)]);
    let press = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    run_frame(ctx, app, frame, vec![press(true)]);
    run_frame(ctx, app, frame, vec![press(false)])
}

/// Messages a unit sends while its knobs, footswitches and preset selector are used, one JSON
/// line each with its time.
pub(super) const UNIT_MESSAGES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../stompdeck-core/tests/fixtures/unit-to-app-sync.jsonl"
));

const UNIT_PRESET: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../stompdeck-core/tests/fixtures/unit-sync-preset.json"
));

pub(super) fn unit_preset() -> DevicePreset {
    DevicePreset::from_value(serde_json::from_str(UNIT_PRESET).unwrap()).unwrap()
}

/// A client on the offline mock port, where requests stay visible in the queue, with the fixture
/// preset open as the unit's edit buffer and in sync.
pub(super) fn headless_unit() -> (egui::Context, EditorApp, eframe::Frame) {
    let (ctx, mut app, frame) = headless_with_preset();
    app.connect(MOCK_PORT.into());
    app.reread(Reread::Load);
    app.on_reply(Request::ReadContainer("preset".into()), Some(unit_preset().to_value()));
    let d = app.doc.as_ref().unwrap();
    assert_eq!((&d.source, d.dirty()), (&Source::EditBuffer, false));
    assert_eq!(app.synced.as_ref(), Some(&d.buf));
    app.client.as_mut().unwrap().clear_queue();
    (ctx, app, frame)
}

pub(super) fn queued(app: &EditorApp) -> Vec<Request> {
    app.client.as_ref().expect("client").queued()
}

fn notify(app: &mut EditorApp, op: &str, path: &str, v: Value) {
    app.on_notification(op.into(), Some(path.into()), Some(v));
}

fn buf_at(app: &EditorApp, rel: &str) -> Option<Value> {
    stompdeck_core::notify::value_at(&app.doc.as_ref().unwrap().buf, rel).cloned()
}

fn saved_preset(name: &str, factmodify: i64) -> DevicePreset {
    let mut v = unit_preset().to_value();
    v["name"] = serde_json::json!(name);
    v["FACTMODIFY"] = serde_json::json!(factmodify);
    DevicePreset::from_value(v).unwrap()
}

/// A hand-made preset, "Fixture Sky". Footswitches A, B and C are linked to blocks 7, 8 and 9,
/// which hold Detune on, Analog delay off and Plate reverb on.
pub(super) fn clear_sky() -> DevicePreset {
    let fx = |name: &str, en: i64| serde_json::json!({"ENABLE": en, "fx": {"name": name}});
    DevicePreset::from_value(serde_json::json!({
        "name": "Fixture Sky", "PRS LEVL": 70, "FACTMODIFY": 0,
        "fxc": {
            "0": fx("wah.CRY WAH", 0), "1": fx("cmpr.CS COMP", 0), "2": fx("dist.808", 0),
            "3": {"ENABLE": 1, "fx": {"name": "amp.DIGBRGHT", "CABINET": 3}},
            "4": {"name": "eq.EQ", "ENABLE": 1}, "5": fx("gate.GATE", 1),
            "6": {"name": "vol.VOLUME", "VOLUME": 99},
            "7": fx("mod.DETUNE", 1), "8": fx("dly.ANALOG", 0), "9": fx("rvb.EMTPLATE", 1)
        },
        "ctrls": {
            "treadle": {"LNK": "../../fxc/6/VOLUME", "MIN": 0, "MAX": 99},
            "altTreadle": {"LNK": "../../fxc/0/fx/PEDAL", "MIN": 0, "MAX": 99},
            "ctrlVSw": {"LNK": "../../fxc/0/ENABLE"},
            "ctrlA": {"LNK": "../../fxc/7/ENABLE"},
            "ctrlB": {"LNK": "../../fxc/8/ENABLE"},
            "ctrlC": {"LNK": "../../fxc/9/ENABLE"}
        }
    }))
    .unwrap()
}

fn button_labels(out: &egui::FullOutput) -> Vec<String> {
    let Some(u) = out.platform_output.accesskit_update.as_ref() else { return Vec::new() };
    u.nodes
        .iter()
        .filter(|(_, n)| n.role() == egui::accesskit::Role::Button)
        .filter_map(|(_, n)| n.label().map(str::to_owned))
        .collect()
}

/// Every text drawn in a frame.
pub(super) fn drawn_texts(out: &egui::FullOutput) -> Vec<String> {
    fn walk(sh: &egui::Shape, acc: &mut Vec<String>) {
        match sh {
            egui::Shape::Text(t) => acc.push(t.galley.text().to_owned()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, acc)),
            _ => {}
        }
    }
    let mut acc = Vec::new();
    out.shapes.iter().for_each(|cs| walk(&cs.shape, &mut acc));
    acc
}

/// The editor, its egui context and its frame, as the headless helpers return them.
pub(super) type Ui3 = (egui::Context, EditorApp, eframe::Frame);

/// An empty folder of its own in the temp folder for one test.
pub(super) fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("stompdeck-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Runs `n` frames, at least one, and returns the last output.
pub(super) fn frames(
    ctx: &egui::Context,
    app: &mut EditorApp,
    frame: &mut eframe::Frame,
    n: usize,
) -> egui::FullOutput {
    let mut out = run_frame(ctx, app, frame, vec![]);
    for _ in 1..n {
        out = run_frame(ctx, app, frame, vec![]);
    }
    out
}

/// Runs the queued UI actions, as the end of a frame does, until none are left.
pub(super) fn settle_actions(app: &mut EditorApp) {
    while !app.actions.is_empty() {
        for a in std::mem::take(&mut app.actions) {
            app.apply(a);
        }
    }
}

/// The reply to `rc ""` for the root container of a unit with model ID `id`.
pub(super) fn root_reply(id: &str) -> serde_json::Value {
    serde_json::json!({"": {"ID": id, "STATE": 0, "VERSION": 16973824, "SUBSCRIBE": 1}})
}

/// The screen rectangle of the drawn text `s`.
pub(super) fn text_rect(out: &egui::FullOutput, s: &str) -> egui::Rect {
    fn walk(sh: &egui::Shape, s: &str) -> Option<egui::Rect> {
        match sh {
            egui::Shape::Text(t) if t.galley.text() == s => Some(t.galley.rect.translate(t.pos.to_vec2())),
            egui::Shape::Vec(v) => v.iter().find_map(|x| walk(x, s)),
            _ => None,
        }
    }
    out.shapes.iter().find_map(|cs| walk(&cs.shape, s)).unwrap_or_else(|| panic!("{s} is not drawn"))
}

/// The vertical middle of the drawn text `s`.
pub(super) fn text_middle(out: &egui::FullOutput, s: &str) -> f32 {
    text_rect(out, s).center().y
}
