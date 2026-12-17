// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tests of following the unit
// Copyright (C) 2026 Micca Dev
//
// Checks that messages from the unit about knobs, footswitches, preset changes, stores and the
// expression pedal reach the open preset without anything being written back.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use super::super::unit_sync::REREAD_DEBOUNCE;
use super::*;

/// Feeds the recorded unit messages from the fixture through the app. Every value lands in the
/// open preset and the editor's copy of the unit stays equal to it, so nothing is ever due to be
/// written. Each load, store or model change reads the edit buffer once, and no toast appears.
#[test]
fn recorded_unit_messages_update_the_editor_and_write_nothing() {
    let (_ctx, mut app, _frame) = headless_unit();
    let read = Request::ReadContainer("preset".into());
    let mut unit = unit_preset();
    for line in UNIT_MESSAGES.lines() {
        let m: Value = serde_json::from_str(line).unwrap();
        let (op, path, v) = (m["op"].as_str().unwrap(), m["path"].as_str().unwrap(), m["value"].clone());
        // The unit's own copy, as its reply to `rc preset` would show it.
        if let stompdeck_core::notify::UnitChange::Value { path: rel, value } =
            stompdeck_core::notify::classify(op, path, Some(&v))
        {
            stompdeck_core::notify::apply_value(&mut unit, &rel, &value);
        } else if op == "np" && path.ends_with("/name") {
            stompdeck_core::notify::apply_value(&mut unit, path.trim_start_matches("preset/"), &v);
        }
        notify(&mut app, op, path, v.clone());
        if op == "np" && path.starts_with("preset/") && !path.ends_with("/name") {
            assert_eq!(buf_at(&app, path.trim_start_matches("preset/")), Some(v), "{line}");
        }
        // Answer every read of the edit buffer as the unit would.
        while app.reread.is_some() {
            assert_eq!(queued(&app).iter().filter(|r| **r == read).count(), 1, "one read at a time: {line}");
            app.client.as_mut().unwrap().clear_queue();
            app.on_reply(read.clone(), Some(unit.to_value()));
        }
        let d = app.doc.as_ref().unwrap();
        assert_eq!(app.synced.as_ref(), Some(&d.buf), "nothing to write after {line}");
        assert!(queued(&app).iter().all(|r| !r.is_write()), "{line}");
        app.client.as_mut().unwrap().clear_queue();
    }
    assert!(app.toasts.is_empty(), "no toast: {:?}", app.toasts.iter().map(|t| &t.title).collect::<Vec<_>>());
    assert_eq!(app.unit_slot, Some(1), "the recording ends on user preset 2");
}

/// Knob, footswitch and preset level changes apply in place and set the modified marker without a
/// read.
#[test]
fn unit_value_changes_apply_in_place() {
    let (_ctx, mut app, _frame) = headless_unit();
    notify(&mut app, "np", "preset/fxc/4/fx/RVB LEVL", serde_json::json!(36));
    notify(&mut app, "np", "preset/fxc/4/ENABLE", serde_json::json!(0));
    notify(&mut app, "np", "preset/PRS LEVL", serde_json::json!(91));
    assert_eq!(buf_at(&app, "fxc/4/fx/RVB LEVL"), Some(serde_json::json!(36)));
    assert_eq!(buf_at(&app, "fxc/4/ENABLE"), Some(serde_json::json!(0)));
    assert_eq!(buf_at(&app, "PRS LEVL"), Some(serde_json::json!(91)));
    let d = app.doc.as_ref().unwrap();
    assert!(d.dirty() && d.block_dirty("4"), "modified marker");
    assert_eq!(d.undo_depth(), 0, "a change on the unit is not an editor undo step");
    assert_eq!(app.synced.as_ref(), Some(&d.buf));
    assert!(queued(&app).is_empty(), "no read, no write");
    // PRESETDIRTY 0 from the unit marks the preset clean again.
    notify(&mut app, "np", "system/PRESETDIRTY", serde_json::json!(0));
    assert!(!app.doc.as_ref().unwrap().dirty());
    // Paths the editor's copy does not have lead to one read of the edit buffer.
    notify(&mut app, "np", "preset/fxc/4/fx/GAIN", serde_json::json!(3));
    notify(&mut app, "np", "preset/fxc/9/ENABLE", serde_json::json!(1));
    assert!(queued(&app).is_empty(), "read once the unit is quiet");
    app.advance_clock(REREAD_DEBOUNCE + 0.01);
    app.flush_reread();
    assert_eq!(queued(&app), vec![Request::ReadContainer("preset".into())], "one read for both");
    assert_eq!(app.reread_next, None);
}

/// A notification equal to what the editor last sent only confirms it and does not overwrite an
/// edit the editor has not sent yet.
#[test]
fn unit_confirmation_of_own_write_is_ignored() {
    let (_ctx, mut app, _frame) = headless_unit();
    app.apply(Action::SetParam { key: "4".into(), param: "RVB LEVL".into(), value: 50, begin: true });
    // Mark it as sent, as `sync_device` would, so the unit's copy has 50.
    let buf = app.doc.as_ref().unwrap().buf.clone();
    app.synced = Some(buf);
    app.gesture = None;
    // The next edit is not sent yet when the unit confirms 50.
    app.apply(Action::SetParam { key: "4".into(), param: "RVB LEVL".into(), value: 52, begin: false });
    app.gesture = None;
    notify(&mut app, "np", "preset/fxc/4/fx/RVB LEVL", serde_json::json!(50));
    assert_eq!(buf_at(&app, "fxc/4/fx/RVB LEVL"), Some(serde_json::json!(52)));
}

/// While the user drags a knob, the unit's values for it wait. On release the unit's last value
/// wins without a write, and the editor's copy of the unit takes it too.
#[test]
fn unit_value_during_drag_wins_after_release() {
    let (_ctx, mut app, _frame) = headless_unit();
    app.apply(Action::SetParam { key: "4".into(), param: "PREDELAY".into(), value: 9, begin: true });
    let buf = app.doc.as_ref().unwrap().buf.clone();
    app.synced = Some(buf);
    assert_eq!(app.gesture.as_deref(), Some("preset/fxc/4/fx/PREDELAY"));
    notify(&mut app, "np", "preset/fxc/4/fx/PREDELAY", serde_json::json!(2));
    notify(&mut app, "np", "preset/fxc/4/fx/PREDELAY", serde_json::json!(3));
    notify(&mut app, "np", "preset/fxc/4/fx/RVB LEVL", serde_json::json!(20));
    assert_eq!(buf_at(&app, "fxc/4/fx/PREDELAY"), Some(serde_json::json!(9)), "no flicker while dragging");
    assert_eq!(buf_at(&app, "fxc/4/fx/RVB LEVL"), Some(serde_json::json!(20)), "other controls follow");
    app.end_gesture_if_released(true);
    assert_eq!(buf_at(&app, "fxc/4/fx/PREDELAY"), Some(serde_json::json!(9)), "still held");
    app.end_gesture_if_released(false);
    assert_eq!(buf_at(&app, "fxc/4/fx/PREDELAY"), Some(serde_json::json!(3)));
    assert_eq!(app.synced.as_ref(), app.doc.as_ref().map(|d| &d.buf), "nothing is written back");
}

/// When a preset is loaded on the unit, the editor reads the edit buffer and shows it without a
/// toast.
#[test]
fn unit_preset_change_rereads_and_shows_it() {
    let (_ctx, mut app, _frame) = headless_unit();
    let read = Request::ReadContainer("preset".into());
    notify(&mut app, "np", "preset/fxc/4/fx/RVB LEVL", serde_json::json!(36));
    notify(&mut app, "cm", "banks/user/1", serde_json::json!("preset"));
    notify(&mut app, "cm", "banks/factory/98", serde_json::json!("preset"));
    assert_eq!(queued(&app), vec![read.clone()], "one read in flight");
    assert_eq!(app.unit_slot, None, "factory preset: no user slot");
    let mut other = unit_preset();
    stompdeck_core::notify::apply_value(&mut other, "name", &serde_json::json!("Other"));
    // The first read has gone out. The mock unit never takes it off the queue by itself.
    app.client.as_mut().unwrap().clear_queue();
    app.on_reply(read.clone(), Some(unit_preset().to_value()));
    assert_eq!(queued(&app), vec![read.clone()], "the second load is read once more");
    app.on_reply(read, Some(other.to_value()));
    let d = app.doc.as_ref().unwrap();
    assert_eq!(d.buf.name(), Some("Other"));
    assert_eq!((&d.source, d.dirty(), d.undo_depth()), (&Source::EditBuffer, false, 0));
    assert_eq!(app.synced.as_ref(), Some(&d.buf));
    assert!(app.toasts.is_empty());
    assert!(queued(&app).iter().all(|r| !r.is_write()));
}

/// MODE 2 is Preset Bypass, which the unit also passes through while footswitches 1 and 2 are
/// held for the tuner. The pedal watch rests there, because the unit would answer a pending read
/// late and leave the tuner. The unit goes from MODE 2 to 1 to 0 for the tuner, and from 2 to 0
/// for Preset Bypass from an FS3X. Edits still go out.
#[test]
fn mode_2_rests_the_pedal_watch_until_the_unit_is_back() {
    let (_ctx, mut app, _frame) = headless_unit();
    (app.preview.unit, app.edit_buffer_shown, app.splash) = (true, true, None);
    let mode = |app: &mut EditorApp, m: i64| {
        notify(app, "np", "system/MODE", serde_json::json!(m));
        // Back from busy, the edit buffer is read once. Answer it as the unit would.
        if app.reread.is_some() {
            app.on_reply(Request::ReadContainer("preset".into()), Some(unit_preset().to_value()));
        }
    };
    app.pedal_watch_tick(false);
    assert!(!app.pedal_watch.is_empty(), "idle: the pedal's targets are watched");
    for (m, watched) in [(2, false), (1, false), (0, true), (2, false), (0, true)] {
        mode(&mut app, m);
        app.pedal_watch_tick(false);
        assert_eq!(!app.pedal_watch.is_empty(), watched, "after MODE {m}");
    }
    mode(&mut app, 2);
    assert!(!app.unit_busy, "MODE 2 is not busy: edits go out");
    app.client.as_mut().unwrap().clear_queue();
    app.apply(Action::SetLevel { value: 12, begin: true });
    app.sync_device();
    assert!(queued(&app).iter().any(Request::is_write), "the edit is sent: {:?}", queued(&app));
}

/// A polled pedal value is where the pedal stands, not an edit. It is shown with nothing queued,
/// no undo step and no modified marker. A knob the user is dragging is left alone, a path that is
/// not watched is ignored, and the toe switch's block is handled like a message from the unit.
#[test]
fn a_pedal_value_is_shown_but_is_not_an_edit() {
    let (_ctx, mut app, _frame) = headless_unit();
    app.pedal_watch = crate::pedal_poll::targets(&app.doc.as_ref().unwrap().buf);
    assert_eq!(app.pedal_watch.sweep.as_deref(), Some("fxc/6/VOLUME"), "wah off: the pedal's target");
    assert_eq!(app.pedal_watch.switch.as_deref(), Some("fxc/0/ENABLE"));
    app.on_watched("preset/fxc/6/VOLUME", serde_json::json!(42));
    let d = app.doc.as_ref().unwrap();
    assert_eq!(buf_at(&app, "fxc/6/VOLUME"), Some(serde_json::json!(42)));
    assert_eq!((d.dirty(), d.undo_depth()), (false, 0));
    assert_eq!(app.synced.as_ref(), Some(&d.buf));
    assert!(app.pedal_moving("6", "VOLUME") && !app.pedal_moving("0", "PEDAL"));
    app.sync_device();
    assert!(queued(&app).is_empty(), "nothing is sent for the pedal: {:?}", queued(&app));

    app.on_watched("preset/fxc/4/fx/RVB LEVL", serde_json::json!(1));
    assert_ne!(buf_at(&app, "fxc/4/fx/RVB LEVL"), Some(serde_json::json!(1)), "not a watched value");
    app.gesture = Some("preset/fxc/6/VOLUME".into());
    app.on_watched("preset/fxc/6/VOLUME", serde_json::json!(7));
    assert_eq!(buf_at(&app, "fxc/6/VOLUME"), Some(serde_json::json!(42)), "the user is dragging this knob");
    app.gesture = None;

    app.on_watched("preset/fxc/0/ENABLE", serde_json::json!(1));
    assert_eq!(buf_at(&app, "fxc/0/ENABLE"), Some(serde_json::json!(1)));
    let d = app.doc.as_ref().unwrap();
    assert_eq!((d.dirty(), d.undo_depth()), (false, 0), "the toe switch is not an edit either");
    app.sync_device();
    assert!(queued(&app).is_empty());
}

/// After a store on the unit, the slot and the edit buffer are read and the document is clean.
#[test]
fn unit_store_marks_the_document_stored() {
    let (_ctx, mut app, _frame) = headless_unit();
    notify(&mut app, "np", "preset/fxc/2/fx/TONE", serde_json::json!(30));
    assert!(app.doc.as_ref().unwrap().dirty());
    notify(&mut app, "cm", "preset", serde_json::json!("banks/user/4"));
    let read = Request::ReadContainer("preset".into());
    // The edit buffer comes first, as that is what the user is waiting for.
    assert_eq!(queued(&app), vec![read.clone(), Request::ReadContainer("banks/user/4".into())]);
    assert_eq!(app.unit_slot, Some(4));
    let unit = app.synced.clone().unwrap();
    app.on_reply(read, Some(unit.to_value()));
    let d = app.doc.as_ref().unwrap();
    assert!(!d.dirty(), "stored on the unit = clean");
    assert_eq!(buf_at(&app, "fxc/2/fx/TONE"), Some(serde_json::json!(30)));
}

/// The unit sends no `cm` for a load the editor asked for. A `cm` for the same slot right after
/// the editor's own load is therefore the user choosing that preset on the unit, and the editor
/// follows it rather than taking it for an echo.
#[test]
fn a_load_on_the_unit_right_after_the_editors_own_load_is_followed() {
    let (_ctx, mut app, _frame) = headless_unit();
    app.request(Request::MoveComp { from: "banks/user/7".into(), to: "preset".into() });
    app.client.as_mut().unwrap().clear_queue();
    notify(&mut app, "cm", "banks/user/7", serde_json::json!("preset"));
    assert_eq!(queued(&app), vec![Request::ReadContainer("preset".into())], "the edit buffer is read");
    assert_eq!(app.reread, Some(Reread::Load));
    assert_eq!(app.unit_slot, Some(7));
}

/// The unit can report a value its own preset does not have, as the `cmpr.CS COMP` knob does with
/// `fx/TONE`. That costs one read of the edit buffer, and the path is ignored from then on, so a
/// turned knob never causes a stream of reads.
#[test]
fn unit_only_path_is_read_once_then_ignored() {
    let (_ctx, mut app, _frame) = headless_unit();
    let read = Request::ReadContainer("preset".into());
    for v in 10..15 {
        notify(&mut app, "np", "preset/fxc/4/fx/NOSUCH", serde_json::json!(v));
    }
    assert!(queued(&app).is_empty(), "read once the knob rests");
    app.advance_clock(REREAD_DEBOUNCE + 0.01);
    app.flush_reread();
    assert_eq!(queued(&app), vec![read.clone()]);
    app.client.as_mut().unwrap().clear_queue();
    app.on_reply(read, Some(unit_preset().to_value()));
    assert!(app.unit_only.contains("fxc/4/fx/NOSUCH"));
    for v in 15..40 {
        notify(&mut app, "np", "preset/fxc/4/fx/NOSUCH", serde_json::json!(v));
    }
    app.advance_clock(REREAD_DEBOUNCE + 0.01);
    app.flush_reread();
    assert!(queued(&app).is_empty() && app.reread.is_none(), "no more reads for it");
    // Known values still apply in place.
    notify(&mut app, "np", "preset/fxc/4/fx/RVB LEVL", serde_json::json!(44));
    assert_eq!(buf_at(&app, "fxc/4/fx/RVB LEVL"), Some(serde_json::json!(44)));
}

/// Several model changes while the unit's knob turns lead to one read in flight and at most one
/// after it. The new model and its cabinet come from the unit, and nothing is written back.
#[test]
fn unit_model_change_rereads_without_writes() {
    let (_ctx, mut app, _frame) = headless_unit();
    let read = Request::ReadContainer("preset".into());
    for m in ["amp.JUMBO AC", "amp.DIG MOSH", "amp.DIG FUZZ"] {
        notify(&mut app, "np", "preset/fxc/5/fx/name", serde_json::json!(m));
        app.advance_clock(REREAD_DEBOUNCE / 2.0);
        app.flush_reread();
    }
    assert!(queued(&app).is_empty(), "no read while the knob turns");
    app.advance_clock(REREAD_DEBOUNCE);
    app.flush_reread();
    assert_eq!(queued(&app), vec![read.clone()], "one read once it rests");
    // The unit's edit buffer has Dig Fuzz with its own cabinet, though it sent no CABINET message.
    let mut unit = unit_preset();
    stompdeck_core::notify::apply_value(&mut unit, "fxc/5/fx/name", &serde_json::json!("amp.DIG FUZZ"));
    stompdeck_core::notify::apply_value(&mut unit, "fxc/5/fx/CABINET", &serde_json::json!(3));
    app.on_reply(read.clone(), Some(unit.to_value()));
    app.on_reply(read, Some(unit.to_value()));
    assert!(app.reread.is_none());
    assert_eq!(buf_at(&app, "fxc/5/fx/name"), Some(serde_json::json!("amp.DIG FUZZ")));
    assert_eq!(buf_at(&app, "fxc/5/fx/CABINET"), Some(serde_json::json!(3)));
    let d = app.doc.as_ref().unwrap();
    assert!(d.dirty() && d.block_dirty("5"), "modified, the stored copy is kept");
    assert_eq!(app.synced.as_ref(), Some(&d.buf));
    assert_eq!(crate::sync::plan(app.synced.as_ref().unwrap(), &d.buf), crate::sync::Plan::Nothing);
    assert!(app.toasts.is_empty());
}

/// On screen, a knob turned on the unit moves the editor's knob, and a footswitch turns the
/// pedalboard LED off.
#[test]
fn unit_notification_moves_knob_and_led_on_screen() {
    use eframe::egui::accesskit::{Role, Toggled};
    let (ctx, mut app, mut frame) = headless_unit();
    ctx.enable_accesskit();
    app.doc.as_mut().unwrap().selected = 4;
    let reverb = app.model_name(&app.doc.as_ref().unwrap().chain()[4]);
    let knob = |out: &egui::FullOutput| {
        out.platform_output.accesskit_update.as_ref().and_then(|u| {
            u.nodes.iter().find_map(|(_, n)| {
                (n.role() == Role::Slider && n.label() == Some("Reverb level")).then(|| n.numeric_value())
            })
        })
    };
    let led = |out: &egui::FullOutput| {
        out.platform_output.accesskit_update.as_ref().and_then(|u| {
            u.nodes.iter().find_map(|(_, n)| {
                (n.role() == Role::CheckBox && n.label() == Some(reverb.as_str())).then(|| n.toggled())
            })
        })
    };
    let out = frames(&ctx, &mut app, &mut frame, 4);
    assert_eq!(knob(&out), Some(Some(35.0)));
    assert_eq!(led(&out), Some(Some(Toggled::True)));
    notify(&mut app, "np", "preset/fxc/4/fx/RVB LEVL", serde_json::json!(12));
    notify(&mut app, "np", "preset/fxc/4/ENABLE", serde_json::json!(0));
    let out = run_frame(&ctx, &mut app, &mut frame, vec![]);
    assert_eq!(knob(&out), Some(Some(12.0)));
    assert_eq!(led(&out), Some(Some(Toggled::False)));
}
