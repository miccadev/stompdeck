// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tests of the window
// Copyright (C) 2026 Micca Dev
//
// Tests of the window title, a second start, the editor row and closing dialogs, plus a
// frame-time benchmark.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use super::super::frame::window_title;
use super::*;

#[test]
fn window_title_names_the_open_preset_or_file() {
    let t = |s: Option<Source>, n: Option<&str>| window_title(s.as_ref(), n);
    assert_eq!(t(None, None), "Stompdeck Editor");
    assert_eq!(t(Some(Source::EditBuffer), Some("Fixture Sky")), "Stompdeck Editor — Fixture Sky");
    assert_eq!(t(Some(Source::User(2)), Some("  ")), "Stompdeck Editor");
    assert_eq!(
        t(Some(Source::File(r"C:\p\Clean.rp360p".into(), None)), Some("Clean")),
        "Stompdeck Editor — Clean.rp360p"
    );
    assert_eq!(
        t(Some(Source::File("x/bank.rp360b".into(), Some(2))), Some("Fixture Lead")),
        "Stompdeck Editor — Fixture Lead"
    );
    assert_eq!(
        t(Some(Source::File("x/bank.rp360b".into(), Some(2))), None),
        "Stompdeck Editor — bank.rp360b"
    );
}

/// Times headless frames with a full user bank and a preset open. Run it with
/// `cargo test --release -p stompdeck-ui frame_bench -- --ignored --nocapture`.
#[test]
#[ignore]
fn frame_bench() {
    use eframe::egui::{Pos2, RawInput, Rect, vec2};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let backup = root.join(crate::app::FIXTURE_BANK);
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = EditorApp::new(&cc, None, Some(format!("{}#3", backup.display())));
    app.splash = None;
    // The fixture bank holds five presets, so repeat them to fill all 99 user slots.
    let five = stompdeck_core::files::read_backup_file(&backup).unwrap();
    let bank: Vec<_> =
        five.iter().cycle().take(usize::from(stompdeck_core::model::USER_PRESET_COUNT)).cloned().collect();
    let full = std::env::temp_dir().join(format!("stompdeck-frame-bench-{}.rp360b", std::process::id()));
    stompdeck_core::files::write_backup_file(&full, &bank).unwrap();
    app.fill_library_from_backup(&full).unwrap();
    let _ = std::fs::remove_file(&full);
    let mut frame = eframe::Frame::_new_kittest();
    let input = || RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))),
        ..Default::default()
    };
    let mut run = |n: u32, label: &str, app: &mut EditorApp| {
        let (mut ui_t, mut tess_t, mut verts) = (0.0, 0.0, 0usize);
        for _ in 0..n {
            let t0 = std::time::Instant::now();
            let mut out = ctx.run_ui(input(), |ui| eframe::App::ui(app, ui, &mut frame));
            out.textures_delta.clear(); // no renderer to upload to
            let t1 = std::time::Instant::now();
            let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
            verts = prims
                .iter()
                .map(|p| match &p.primitive {
                    egui::epaint::Primitive::Mesh(m) => m.vertices.len(),
                    _ => 0,
                })
                .sum();
            std::hint::black_box(prims);
            ui_t += (t1 - t0).as_secs_f64();
            tess_t += t1.elapsed().as_secs_f64();
        }
        let k = 1e3 / f64::from(n);
        println!(
            "{label:28} ui {:6.2} ms  tessellate {:6.2} ms  total {:6.2} ms/frame  {:>4}k vertices",
            ui_t * k,
            tess_t * k,
            (ui_t + tess_t) * k,
            verts / 1000
        );
    };
    run(20, "warm-up", &mut app);
    run(200, "device tab, preset open", &mut app);
    app.lib.search = "a".into();
    run(200, "  + library search \"a\"", &mut app);
    app.lib.search.clear();
    let amp = app.lib.user[0]
        .preset
        .as_ref()
        .and_then(|p| p.chain().into_iter().find(|s| s.prefix() == Some("amp")));
    app.lib.filter.amp = amp.map(|s| app.model_name(&s));
    app.lib.filter.effect = Some("delay".into());
    run(200, "  + amp + effect filter", &mut app);
    app.lib.filter = Default::default();
    // The floating amp, cabinet and pedal pickers.
    let chain = app.doc.as_ref().map(crate::doc::Doc::chain).unwrap_or_default();
    let amp = chain.iter().find(|s| app.block_name(s) == "amp").cloned();
    let pedal =
        chain.iter().find(|s| !matches!(app.block_name(s).as_str(), "amp" | "eq" | "volume")).cloned();
    if let Some(a) = &amp {
        app.open_picker(a);
        run(100, "  + amp picker", &mut app);
        app.picker = None;
        app.open_cab_picker(a);
        run(100, "  + cabinet picker", &mut app);
        app.picker = None;
    }
    if let Some(pd) = &pedal {
        app.open_picker(pd);
        run(100, "  + pedal picker", &mut app);
        assert!(app.picker.is_some(), "picker stays open");
        app.picker = None;
    }
    // About with the whole licence text in its box, and the splash.
    app.dialog = Some(Dialog::About);
    run(100, "  + About (licences box)", &mut app);
    app.dialog = None;
    app.splash = Some(crate::panels::splash::Splash::preview(crate::panels::splash::Phase::Looking {
        connecting: false,
    }));
    run(100, "  + splash", &mut app);
    app.splash = None;
}

/// A later start brings the window to the front and opens its file at once, even over unsaved
/// edits.
#[test]
fn second_start_focuses_and_opens_its_file() {
    let (ctx, mut app, _frame) = headless_with_preset();
    let backup =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(crate::app::FIXTURE_BANK);
    let commands = |out: &egui::FullOutput| out.viewport_output[&egui::ViewportId::ROOT].commands.clone();
    let forward = |app: &mut EditorApp, r: Handover| {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.forwarded(ui.ctx(), r.clone()));
        out.textures_delta.clear();
        settle_actions(app);
        out
    };
    // A start without a file only brings the window to the front.
    let before = app.doc.as_ref().unwrap().source.clone();
    let out = forward(&mut app, Handover::Focus);
    let cmds = commands(&out);
    assert!(cmds.contains(&egui::ViewportCommand::Minimized(false)), "{cmds:?}");
    assert!(cmds.contains(&egui::ViewportCommand::Focus), "{cmds:?}");
    assert_eq!(app.doc.as_ref().unwrap().source, before);
    // A file opens at once without a question, and the edited preset keeps its edits in memory.
    app.apply(Action::SetLevel { value: 12, begin: true });
    assert!(app.doc.as_ref().unwrap().dirty());
    let arg = format!("{}#5", backup.display());
    let out = forward(&mut app, Handover::Open(arg));
    assert!(commands(&out).contains(&egui::ViewportCommand::Focus));
    assert!(app.dialog.is_none(), "no question: {:?}", app.dialog);
    assert_eq!(app.doc.as_ref().unwrap().source, Source::File(backup.display().to_string(), Some(4)));
    assert!(app.is_edited(&before), "the edits of {before:?} are kept");
}

/// With a preset open, the editor row fills the main column from the pedalboard down to the
/// console bar.
#[test]
fn the_editor_row_fills_the_main_column() {
    let (ctx, mut app, mut frame) = headless_with_preset();
    settle(&ctx, &mut app, &mut frame);
    let editor = app.dock_rect.expect("the editor row is shown with a preset open");
    // The logical screen, which the automatic UI scale zooms, less the collapsed console bar.
    let console_top = ctx.content_rect().bottom() - 30.0;
    assert_eq!(editor.bottom(), console_top, "editor row reaches the console bar");
    // The layout function gives the same rows for the main column below the title bar and toolbar.
    let main = egui::Rect::from_min_max(
        egui::pos2(editor.left(), TITLEBAR_H + TOOLBAR_H),
        egui::pos2(editor.right(), console_top),
    );
    assert_eq!(editor, crate::panels::layout::rows(main).editor);
}

/// Single-action dialogs close with their button, Enter and Escape.
#[test]
fn single_action_dialogs_close() {
    use eframe::egui::{Event, Key, Modifiers, PointerButton};
    let (ctx, mut app, mut frame) = headless();
    ctx.enable_accesskit();
    let key = |k| Event::Key {
        key: k,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let cases = [(Dialog::About, "Close"), (Dialog::DeviceNotReady("handshake timeout".into()), "Close")];
    for (dialog, label) in cases {
        for how in ["click", "enter", "escape"] {
            app.dialog = Some(dialog.clone());
            // Let the modal finish its fade-in, 0.15 s at about 60 frames a second.
            let out = frames(&ctx, &mut app, &mut frame, 21);
            assert!(app.dialog.is_some(), "{dialog:?} stays open on its own");
            match how {
                "click" => {
                    let at = button_centre(&out, label)
                        .unwrap_or_else(|| panic!("{dialog:?}: no {label:?} button"));
                    run_frame(&ctx, &mut app, &mut frame, vec![Event::PointerMoved(at)]);
                    let press = |pressed| Event::PointerButton {
                        pos: at,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    };
                    run_frame(&ctx, &mut app, &mut frame, vec![press(true)]);
                    run_frame(&ctx, &mut app, &mut frame, vec![press(false)]);
                }
                "enter" => {
                    run_frame(&ctx, &mut app, &mut frame, vec![key(Key::Enter)]);
                }
                _ => {
                    run_frame(&ctx, &mut app, &mut frame, vec![key(Key::Escape)]);
                }
            }
            run_frame(&ctx, &mut app, &mut frame, vec![]);
            assert!(app.dialog.is_none(), "{dialog:?} did not close by {how}");
        }
    }
}

#[test]
fn clock_format() {
    assert_eq!(clock(3723.5), "01:02:03.500");
}
