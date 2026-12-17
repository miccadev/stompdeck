// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tests of the start-up splash
// Copyright (C) 2026 Micca Dev
//
// Tests of the start-up splash and its flow from looking for the unit to reading the user bank,
// with Continue offline, Retry and the setting that starts offline.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use super::super::connection::MOCK_PORT;
use super::*;

/// A headless app with a fresh splash, once the UI scale has settled.
fn with_splash(reduce_motion: bool) -> (egui::Context, EditorApp, eframe::Frame, egui::FullOutput) {
    let (ctx, mut app, mut frame) = headless();
    ctx.enable_accesskit();
    app.reduce_motion = reduce_motion;
    settle(&ctx, &mut app, &mut frame);
    app.splash = Some(crate::panels::splash::Splash::new());
    let out = frames(&ctx, &mut app, &mut frame, 21);
    (ctx, app, frame, out)
}

/// The splash card is centred with no close button, and its link and footer buttons sit in their
/// fixed places.
#[test]
fn splash_layout() {
    use crate::panels::splash::{Phase, Splash};
    use eframe::egui::accesskit::Role;
    let (ctx, mut app, mut frame, out) = with_splash(true);
    let card = ctx.read_response(crate::panels::splash::card_id()).expect("splash card").rect;
    assert!((card.width() - 760.0).abs() < 0.5 && (card.height() - 480.0).abs() < 0.5, "{card:?}");
    let screen = ctx.content_rect();
    assert!((card.center() - screen.center()).length() <= 1.0, "centred over the window");
    assert!(node_rect(&out, Role::Button, "Close").is_none(), "no × button");
    assert!(ctx.read_response(egui::Id::unique("splash_ring")).is_none(), "no ring");
    let link = node_rect(&out, Role::Link, "github.com/miccadev").expect("GitHub link");
    assert!(
        link.left() > card.left() + 56.0
            && link.top() > card.top() + 52.0
            && link.bottom() < card.top() + 236.0,
        "{link:?} {card:?}"
    );
    let labels = button_labels(&out);
    assert!(!labels.iter().any(|l| l == "Retry" || l == "Continue offline"), "looking: no buttons");
    app.splash = Some(Splash::preview(Phase::Error { title: "T".into(), help: "H".into() }));
    let out = frames(&ctx, &mut app, &mut frame, 3);
    let retry = node_rect(&out, Role::Button, "Retry").expect("Retry");
    let offline = node_rect(&out, Role::Button, "Continue offline").expect("Continue offline");
    assert!((offline.right() - (card.right() - 56.0)).abs() < 0.5, "{offline:?}");
    assert!((offline.left() - retry.right() - 8.0).abs() < 0.5 && (retry.height() - 32.0).abs() < 0.5);
    assert!(offline.top() > card.bottom() - 116.0, "in the footer");
}

/// The splash follows the start-up flow and closes by itself once the edit buffer and the user
/// bank are in, never within 1.2 s. Nothing repaints after it has closed.
#[test]
fn splash_follows_the_start_up_flow() {
    use crate::panels::splash::Phase;
    use eframe::egui::{Key, Modifiers, OutputCommand};
    // Without a unit the splash offers Continue offline after 5 s, and Esc, Enter or the button
    // close it.
    for how in ["escape", "enter", "button"] {
        let (ctx, mut app, mut frame, _) = with_splash(true);
        app.check_updates_at_start = false;
        assert_eq!(app.splash_phase(), Phase::Looking { connecting: false });
        run_frame(&ctx, &mut app, &mut frame, vec![key_event(Key::Escape, Modifiers::NONE)]);
        assert!(app.splash.is_some(), "{how}: Esc does nothing while looking");
        app.advance_clock(5.1);
        let out = run_frame(&ctx, &mut app, &mut frame, vec![]);
        let out = if how == "button" { run_frame(&ctx, &mut app, &mut frame, vec![]) } else { out };
        assert_eq!(app.splash_phase(), Phase::NoUnit);
        match how {
            "escape" | "enter" => {
                let key = if how == "escape" { Key::Escape } else { Key::Enter };
                run_frame(&ctx, &mut app, &mut frame, vec![key_event(key, Modifiers::NONE)]);
            }
            _ => {
                let at = button_centre(&out, "Continue offline").expect("button");
                click_at(&ctx, &mut app, &mut frame, at);
            }
        }
        run_frame(&ctx, &mut app, &mut frame, vec![]);
        assert!(app.splash.is_none(), "{how} closes the splash");
        assert!(!app.auto_connect_on, "{how}: a test never looks for a real unit");
        for _ in 0..5 {
            let out = run_frame(&ctx, &mut app, &mut frame, vec![]);
            let delay = out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay);
            assert_eq!(delay, Some(std::time::Duration::MAX), "{how}: no repaints after the close");
        }
    }
    // Connected without a saved bank, the splash reads at normal priority so input does not
    // pause it. It closes once the edit buffer and all 99 user presets are in, and the factory
    // bank follows.
    let (ctx, mut app, mut frame, _) = with_splash(true);
    app.connect(MOCK_PORT.into());
    app.preview.unit = true;
    app.lib.clear_user();
    let root = root_reply("RP360XP");
    app.on_reply(Request::ReadContainer(String::new()), Some(root));
    assert_eq!(app.splash_phase(), Phase::Reading { model: "RP360 XP".into(), done: 0 });
    assert_eq!(app.client.as_ref().unwrap().background_queued(), 0, "the splash read is not paused by input");
    run_frame(&ctx, &mut app, &mut frame, vec![]);
    assert!(app.splash.as_ref().is_some_and(|s| !s.is_closing()), "waits for the edit buffer");
    app.on_reply(Request::ReadContainer("preset".into()), Some(unit_preset().to_value()));
    app.advance_clock(1.3);
    run_frame(&ctx, &mut app, &mut frame, vec![]);
    assert!(app.splash.as_ref().is_some_and(|s| !s.is_closing()), "waits for the user bank");
    let factory = |app: &EditorApp| {
        queued(app).iter().any(|r| matches!(r, Request::ReadContainer(p) if p.starts_with("banks/factory/")))
    };
    assert!(!factory(&app), "nothing else while the splash reads");
    for n in 0..SLOTS {
        app.on_reply(
            Request::ReadContainer(format!("banks/user/{n}")),
            Some(saved_preset(&format!("U{n}"), 0).to_value()),
        );
        if n == 49 {
            assert_eq!(app.splash_phase(), Phase::Reading { model: "RP360 XP".into(), done: 50 });
        }
    }
    run_frame(&ctx, &mut app, &mut frame, vec![]);
    run_frame(&ctx, &mut app, &mut frame, vec![]);
    assert!(app.splash.is_none(), "closed by itself");
    assert!(app.lib.user.iter().all(|s| s.fresh) && !app.reading());
    assert!(factory(&app), "the factory bank follows the splash");
    // Retry clears an error.
    let (ctx, mut app, mut frame, _) = with_splash(true);
    app.link_error = Some(("The unit is in use by another program".into(), "Close other programs".into()));
    let out = frames(&ctx, &mut app, &mut frame, 3);
    assert!(matches!(app.splash_phase(), Phase::Error { .. }));
    click_at(&ctx, &mut app, &mut frame, button_centre(&out, "Retry").expect("Retry"));
    assert!(app.link_error.is_none() && app.splash.is_some(), "Retry keeps the splash");
    // The link keeps the splash and opens the profile.
    let (ctx, mut app, mut frame, out) = with_splash(false);
    let link = node_rect(&out, egui::accesskit::Role::Link, "github.com/miccadev").expect("link");
    let out = click_at(&ctx, &mut app, &mut frame, link.center());
    assert!(
        out.platform_output
            .commands
            .iter()
            .any(|c| matches!(c, OutputCommand::OpenUrl(u) if u.url == crate::AUTHOR_URL))
    );
    assert!(app.splash.as_ref().is_some_and(|s| !s.is_closing()), "link keeps the splash");
}

/// With "Connect to the unit at start" off, the splash shows no progress bar and closes once the
/// saved user bank is in the library, and the setting is saved.
#[test]
fn connect_at_start_off_starts_offline() {
    use crate::panels::splash::Phase;
    let (ctx, mut app, mut frame, _) = with_splash(true);
    app.connect_at_start = false;
    assert_eq!(app.splash_phase(), Phase::Offline);
    // The saved bank is not loaded yet, so the splash stays.
    assert!(!app.splash_can_close(&Phase::Offline));
    app.advance_clock(1.3);
    frames(&ctx, &mut app, &mut frame, 2);
    assert!(app.splash.is_some(), "waits for the saved bank");
    // A saved bank with one preset.
    let cache = temp_dir("splash-offline");
    let mut slots = vec![None; SLOTS];
    slots[4] = Some(saved_preset("Saved Five", 0));
    let bank = crate::preset_cache::SavedBank { model: None, firmware: None, slots };
    stompdeck_core::files::save_atomic(
        &crate::preset_cache::user_path(&cache),
        crate::preset_cache::to_json("user", &bank).as_bytes(),
    )
    .unwrap();
    app.load_saved_bank_from(cache.clone());
    assert!(app.splash_can_close(&Phase::Offline));
    frames(&ctx, &mut app, &mut frame, 2);
    assert!(app.splash.is_none());
    assert_eq!(app.lib.user[4].name.as_deref(), Some("Saved Five"), "the saved bank shows");
    let _ = std::fs::remove_dir_all(cache);
    // Without a saved bank the splash closes as soon as that is known.
    let (_, mut bare, _, _) = with_splash(true);
    bare.connect_at_start = false;
    bare.load_saved_bank_from(temp_dir("splash-offline-empty"));
    assert!(bare.splash_can_close(&Phase::Offline));
    app.start_auto_connect();
    assert!(!app.auto_connect_on, "off: no looking for the unit");
    app.save_settings_if_changed();
    assert_eq!(app.saved_settings.connect_at_start, Some(false), "kept in settings.json");
}
