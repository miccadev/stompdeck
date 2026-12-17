// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tests of the busy unit and the device globals
// Copyright (C) 2026 Micca Dev
//
// Nothing is sent while the unit is in its tuner. The master level and the USB audio levels are
// device globals with their own reads, writes and controls.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use super::super::connection::MOCK_PORT;
use super::super::link::Failure;
use super::super::unit_sync::busy_after;
use super::*;
use crate::globals::GlobalId;

/// MODE 1 makes the unit busy, MODE 2 changes nothing and any other mode means ready.
#[test]
fn busy_rule_transitions() {
    assert_eq!(busy_after(false, 1), Some(true));
    assert_eq!(busy_after(true, 1), None);
    assert_eq!(busy_after(false, 2), None);
    assert_eq!(busy_after(true, 2), None, "footswitches held: stay busy");
    assert_eq!(busy_after(true, 0), Some(false));
    assert_eq!(busy_after(false, 0), None);
    assert_eq!(busy_after(true, 3), Some(false));
}

/// The busy rule against a real `DeviceClient` on the offline mock port. The mock never finishes
/// the handshake, so every request stays visible in the client's queue.
#[test]
fn unit_busy_sends_nothing_and_rereads_the_preset_once() {
    let (_ctx, mut app, _frame) = headless_with_preset();
    app.connect(MOCK_PORT.into());
    let queued = |app: &EditorApp| app.client.as_ref().expect("client").queued();
    let mode = |app: &mut EditorApp, m: i64| {
        app.on_notification("np".into(), Some("system/MODE".into()), Some(serde_json::json!(m)))
    };
    let read = |p: &str| Request::ReadContainer(p.into());
    let status_before = app.status().1;

    app.request(read("banks/user/4"));
    mode(&mut app, 2);
    assert!(!app.unit_busy, "MODE 2 alone is not busy");
    mode(&mut app, 1);
    assert!(app.unit_busy);
    assert!(queued(&app).is_empty(), "the queued read is taken back: nothing goes out");

    // While busy, each read waits once, writes are never queued and edits are ignored.
    app.request(Request::ReadPath("system/LAST PRES".into()));
    app.request(read("banks/user/4"));
    app.request(Request::SetProp { path: "preset/PRS LEVL".into(), value: serde_json::json!(40) });
    assert!(queued(&app).is_empty());
    let before = app.doc.as_ref().expect("doc").buf.clone();
    app.apply(Action::SetLevel { value: 12, begin: true });
    app.apply(Action::ToggleBlock("0".into(), ToggleFrom::Test));
    app.apply(Action::Undo);
    assert_eq!(app.doc.as_ref().expect("doc").buf, before, "no edit while busy");
    assert_eq!(app.status().1, status_before, "silent: the status pill does not change");
    mode(&mut app, 2);
    assert!(app.unit_busy, "MODE 2 keeps the rule");
    assert!(queued(&app).is_empty());

    // At MODE 0 the current preset is read once, then the held reads. A repeated MODE 0 adds
    // nothing.
    mode(&mut app, 0);
    assert!(!app.unit_busy);
    let expect = vec![read("preset"), read("banks/user/4"), Request::ReadPath("system/LAST PRES".into())];
    assert_eq!(queued(&app), expect);
    mode(&mut app, 0);
    assert_eq!(queued(&app), expect);

    // Editing works again.
    app.apply(Action::SetLevel { value: 12, begin: true });
    assert_ne!(app.doc.as_ref().expect("doc").buf, before);
    app.disconnect();
}

/// The master level is a device global. Covers reads, notifications, acks and refusals, the send
/// path into a real client queue, and that none of it touches the preset, its undo or its
/// modified marker.
#[test]
fn master_level_is_a_device_global() {
    let (_ctx, mut app, _frame) = headless_with_preset();
    app.connect(MOCK_PORT.into());
    let m = GlobalId::Master;
    let master = |app: &EditorApp| app.globals.get(m).clone();
    let queued = |app: &EditorApp| app.client.as_ref().expect("client").queued();
    let sp = |v: i64| Request::SetProp { path: "system/MASTERVOL".into(), value: serde_json::json!(v) };
    let (buf, depth) = {
        let d = app.doc.as_ref().unwrap();
        (d.buf.clone(), d.undo_depth())
    };

    // A failed read after the handshake only logs a warning, shows no toast and leaves the value
    // blank.
    app.on_failed(&Request::ReadPath("system/MASTERVOL".into()), Failure::TimedOut);
    assert_eq!(master(&app).shown(), None);
    assert!(app.toasts.is_empty());
    app.on_reply(Request::ReadPath("system/MASTERVOL".into()), Some(serde_json::json!(99)));
    assert_eq!(master(&app).shown(), Some(99));
    // EDIT 3 on the unit.
    app.on_notification("np".into(), Some("system/MASTERVOL".into()), Some(serde_json::json!(43)));
    assert_eq!(master(&app).shown(), Some(43));

    // Edits are debounced, so nothing goes out before 80 ms and then one `sp` through the client.
    app.globals.get_mut(m).set(60, 10.0, false);
    app.flush_globals_at(10.05, true);
    assert!(queued(&app).is_empty());
    app.flush_globals_at(10.09, true);
    assert_eq!(queued(&app), vec![sp(60)]);
    app.on_reply(sp(60), None);
    assert_eq!((master(&app).confirmed, master(&app).busy()), (Some(60), false));

    // A refusal returns to the confirmed value and shows a toast.
    app.globals.get_mut(m).set(70, 11.0, true);
    app.flush_globals_at(11.0, true);
    app.on_failed(&sp(70), Failure::Refused(Some(serde_json::json!(3))));
    assert_eq!(master(&app).shown(), Some(60));
    assert_eq!(app.toasts.last().map(|t| t.title.as_str()), Some("The unit didn't accept the master level"));

    // When the unit is busy, an unsent edit is dropped silently and nothing is sent.
    let n = app.toasts.len();
    app.client.as_mut().unwrap().clear_queue();
    app.globals.get_mut(m).set(20, 12.0, true);
    app.flush_globals_at(12.0, true);
    app.on_unit_mode(1);
    assert!(queued(&app).is_empty());
    assert_eq!((master(&app).shown(), app.toasts.len()), (Some(60), n));
    app.globals.get_mut(m).set(25, 12.1, true);
    app.flush_globals_at(12.2, true);
    assert!(queued(&app).is_empty(), "never sent while the unit is busy");
    app.on_unit_mode(0);

    // Not preset data.
    let d = app.doc.as_ref().unwrap();
    assert_eq!((d.buf == buf, d.undo_depth(), d.dirty()), (true, depth, false));
    app.disconnect();
    assert_eq!(master(&app).shown(), None, "offline: \u{2014}");
}

/// The master control sits centred in the 48 px title bar, right of Connect and inside the
/// window. Offline it takes no input and shows a dash.
#[test]
fn title_bar_master_layout() {
    let (ctx, mut app, mut frame) = headless_with_preset();
    ctx.enable_accesskit();
    let out = settle(&ctx, &mut app, &mut frame);
    let screen = ctx.content_rect();
    let hit = ctx.read_response(egui::Id::unique("master_level")).expect("master slider").rect;
    assert!(hit.top() >= 0.0 && hit.bottom() <= 48.0, "{hit:?}");
    assert!((hit.center().y - 24.0).abs() <= 0.5, "{hit:?}");
    assert!(hit.right() < screen.right() - 16.0, "{hit:?} {screen:?}");
    let connect = button_centre(&out, "Connect").expect("Connect button");
    assert!(hit.left() > connect.x + 40.0, "{hit:?} vs Connect at {connect:?}");
    assert_eq!(
        crate::widgets::global_slider::value_text(
            GlobalId::Master,
            app.globals.get(GlobalId::Master).shown()
        ),
        "\u{2014}"
    );
    assert_eq!(app.global_mode(None), crate::widgets::global_slider::Mode::Off);
}

/// After the handshake the edit buffer is read first, since the user is waiting for it, then the
/// model ID and the three device globals. Bank reads start only once the model ID is known.
#[test]
fn globals_are_read_after_the_handshake() {
    let (_ctx, mut app, _frame) = headless();
    app.connect(MOCK_PORT.into());
    app.on_client_event(ClientEvent::Ready);
    let q: Vec<Request> = app.client.as_ref().unwrap().queued();
    let rp = |p: &str| Request::ReadPath(p.into());
    assert_eq!(
        q[..5],
        [
            Request::ReadContainer("preset".into()),
            Request::ReadContainer(String::new()),
            rp("system/MASTERVOL"),
            rp("system/USB REC"),
            rp("system/USB PBKQ")
        ]
    );
    assert!(!q.iter().any(|r| matches!(r, Request::ReadContainer(p) if p.starts_with("banks/"))));
    app.disconnect();
}

/// The USB record level and play mix follow reads and the unit's System menu. A refused write
/// reverts with the USB toast, and a busy unit gets nothing.
#[test]
fn usb_audio_settings_are_device_globals() {
    let (_ctx, mut app, _frame) = headless_with_preset();
    app.connect(MOCK_PORT.into());
    let (rec, mix) = (GlobalId::UsbRec, GlobalId::UsbMix);
    let queued = |app: &EditorApp| app.client.as_ref().expect("client").queued();
    let sp = |p: &str, v: i64| Request::SetProp { path: p.into(), value: serde_json::json!(v) };
    app.on_reply(Request::ReadPath("system/USB REC".into()), Some(serde_json::json!(12)));
    app.on_reply(Request::ReadPath("system/USB PBKQ".into()), Some(serde_json::json!(50)));
    assert_eq!((app.globals.get(rec).shown(), app.globals.get(mix).shown()), (Some(12), Some(50)));
    app.on_notification("np".into(), Some("system/USB PBKQ".into()), Some(serde_json::json!(85)));
    assert_eq!(crate::globals::usb_mix_label(app.globals.get(mix).shown().unwrap()), "70 RP");
    app.on_notification(
        "np".into(),
        Some("system".into()),
        Some(serde_json::json!({"USB REC": 18, "MODE": 0})),
    );
    assert_eq!(crate::globals::usb_rec_label(app.globals.get(rec).shown().unwrap()), "+6 dB");

    // A double-click sets the factory value, which goes out at once on release.
    app.globals.get_mut(rec).set(rec.factory(), 1.0, true);
    app.flush_globals_at(1.0, true);
    assert_eq!(queued(&app), vec![sp("system/USB REC", 12)]);
    app.on_failed(&sp("system/USB REC", 12), Failure::TimedOut);
    assert_eq!(app.globals.get(rec).shown(), Some(18), "reverted to the unit's value");
    assert_eq!(app.toasts.last().map(|t| t.title.as_str()), Some("The unit didn't accept the USB setting"));

    app.client.as_mut().unwrap().clear_queue();
    app.on_unit_mode(1);
    app.globals.get_mut(mix).set(60, 2.0, true);
    app.flush_globals_at(2.5, true);
    assert!(queued(&app).is_empty(), "nothing while MODE = 1");
    app.on_unit_mode(0);
    assert!(!queued(&app).iter().any(Request::is_write));
    app.disconnect();
    assert_eq!((app.globals.get(rec).shown(), app.globals.get(mix).shown()), (None, None));
}

/// The USB sliders sit right-aligned in their Settings rows, and the 62-point value column ends at
/// the sheet's content edge, 20 points in from the right.
#[test]
fn settings_usb_rows_layout() {
    let (ctx, mut app, mut frame) = headless_with_preset();
    app.preview.unit = true;
    app.unit_id = Some("RP360XP".into());
    app.globals.get_mut(GlobalId::UsbRec).on_unit(18);
    app.globals.get_mut(GlobalId::UsbMix).on_unit(85);
    app.settings_open = true;
    settle(&ctx, &mut app, &mut frame);
    let screen = ctx.content_rect();
    let content_right = screen.right() - crate::panels::settings::SHEET_W + 20.0 + 520.0;
    let slider = |p: &str| ctx.read_response(egui::Id::unique(("usb", p))).expect("usb slider").rect;
    let (rec, mix) = (slider("system/USB REC"), slider("system/USB PBKQ"));
    // The hit rect is the 180 px track plus half a 16 px thumb on each side.
    assert!((rec.width() - 196.0).abs() < 0.5 && (mix.width() - 196.0).abs() < 0.5);
    // Allow one physical pixel, as the sheet's area snaps to pixels.
    assert!((rec.right() - 8.0 - (content_right - 62.0 - 12.0)).abs() <= 1.0, "{rec:?} {content_right}");
    assert!(mix.right() - 8.0 < content_right - 62.0 - 12.0 - 12.0, "RP caps between slider and value");
    assert!(rec.bottom() < mix.top(), "record row above the mix row");
    assert!(
        rec.left() > screen.right() - crate::panels::settings::SHEET_W + 20.0 + 100.0,
        "text column on the left"
    );
}
