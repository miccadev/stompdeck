// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tests of edits sent to the unit
// Copyright (C) 2026 Micca Dev
//
// Checks block switches, controller assignments and reconnects. Each edit goes out once, on the
// key of the block it was made on, and a late reply does not undo it.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use super::super::link::Failure;
use super::super::unit_sync::REREAD_DEBOUNCE;
use super::*;

#[test]
fn picker_step_rules() {
    // The first audition opens a step, and later ones merge into it while it is the latest.
    assert!(picker_needs_step(None, 4));
    assert!(!picker_needs_step(Some(5), 5));
    // After a knob edit in between, at depth 6, the next audition opens a new step.
    assert!(picker_needs_step(Some(5), 6));
    assert!(picker_can_undo(1, Some(5), 5));
    assert!(!picker_can_undo(1, Some(5), 6), "other edits came after the picker's step");
    assert!(!picker_can_undo(2, Some(7), 7), "two steps: restore explicitly");
    assert!(!picker_can_undo(0, None, 3));
}

/// Footswitches A, B and C follow the block key. A click in the editor writes ENABLE of the block
/// the switch is linked to, and a press on the unit, `np preset/fxc/K/ENABLE`, lights the switch
/// linked to block K. Nothing else changes.
#[test]
fn footswitches_abc_follow_the_fxc_key() {
    let (_ctx, mut app, _frame) = headless_unit();
    app.preview.unit = true;
    app.reread(Reread::Load);
    app.client.as_mut().unwrap().clear_queue();
    app.on_reply(Request::ReadContainer("preset".into()), Some(clear_sky().to_value()));
    let led = |app: &EditorApp, c: &str| {
        let d = app.doc.as_ref().unwrap();
        let target = d.buf.controllers().into_iter().find(|x| x.name == c).and_then(|x| x.target).unwrap();
        let (k, _) = crate::doc::parse_target(&target).unwrap();
        d.chain().into_iter().find(|s| s.key == k).and_then(|s| s.enabled)
    };
    assert_eq!([led(&app, "ctrlA"), led(&app, "ctrlB"), led(&app, "ctrlC")], [Some(1), Some(0), Some(1)]);
    // Turning A off in the editor writes once to fxc/7 and leaves B and C alone.
    app.apply(Action::ToggleBlock("7".into(), ToggleFrom::Test));
    app.sync_device();
    assert_eq!(
        queued(&app),
        vec![Request::SetProp { path: "preset/fxc/7/ENABLE".into(), value: serde_json::json!(0) }]
    );
    assert_eq!([led(&app, "ctrlA"), led(&app, "ctrlB"), led(&app, "ctrlC")], [Some(0), Some(0), Some(1)]);
    // Pressing B on the unit turns block 8 on, and A stays off.
    notify(&mut app, "np", "preset/fxc/8/ENABLE", serde_json::json!(1));
    assert_eq!([led(&app, "ctrlA"), led(&app, "ctrlB"), led(&app, "ctrlC")], [Some(0), Some(1), Some(1)]);
}

/// The expression pedal offers values it can sweep, including the Volume block's VOLUME and the
/// wah's PEDAL, but never an on or off target. The footswitches offer only on and off.
#[test]
fn exp_menu_offers_volume_and_wah_pedal() {
    let p = clear_sky();
    let chain = p.chain();
    let opts = |ctrl: &str| -> Vec<(String, Vec<String>)> {
        crate::doc::target_options(&chain, ctrl)
            .into_iter()
            .map(|(s, params)| (s.key.clone(), params.to_vec()))
            .collect()
    };
    let exp = opts("treadle");
    assert!(exp.contains(&("6".into(), vec!["VOLUME".into()])), "{exp:?}");
    assert!(exp.contains(&("0".into(), vec!["PEDAL".into()])), "{exp:?}");
    assert!(exp.iter().all(|(_, ps)| !ps.iter().any(|p| p == "ENABLE" || p == "CABINET")));
    let a = opts("ctrlA");
    assert!(a.iter().all(|(_, ps)| ps == &vec!["ENABLE".to_owned()]) && !a.iter().any(|(k, _)| k == "6"));
}

/// After a reconnect, a document that mirrored the unit is replaced by the unit's edit buffer,
/// even if the unit had modified it, and later edits are sent. The editor never keeps the old
/// preset detached from the unit.
#[test]
fn reconnect_replaces_a_document_that_mirrored_the_unit() {
    let (_ctx, mut app, _frame) = headless_unit();
    notify(&mut app, "np", "preset/PRS LEVL", serde_json::json!(81));
    assert!(app.doc.as_ref().unwrap().dirty(), "the unit's change shows as modified");
    app.disconnect();
    app.connect(MOCK_PORT.into());
    app.preview.unit = true;
    app.on_reply(Request::ReadContainer("preset".into()), Some(clear_sky().to_value()));
    let d = app.doc.as_ref().unwrap();
    assert_eq!(d.buf.name(), Some("Fixture Sky"));
    assert_eq!(app.synced.as_ref(), Some(&d.buf), "attached to the unit");
    app.client.as_mut().unwrap().clear_queue();
    app.apply(Action::ToggleBlock("7".into(), ToggleFrom::Test));
    app.sync_device();
    assert_eq!(queued(&app).len(), 1, "the edit is sent");
}

/// Fixture Sky open and in sync with the unit, nothing queued.
fn clear_sky_unit() -> (egui::Context, EditorApp, eframe::Frame) {
    let (ctx, mut app, frame) = headless_unit();
    app.preview.unit = true;
    app.reread(Reread::Load);
    app.on_reply(Request::ReadContainer("preset".into()), Some(clear_sky().to_value()));
    assert_eq!(app.doc.as_ref().unwrap().buf.name(), Some("Fixture Sky"));
    assert!(app.is_ready());
    app.client.as_mut().unwrap().clear_queue();
    (ctx, app, frame)
}

fn enable_writes(app: &EditorApp) -> Vec<(String, Value)> {
    queued(app)
        .into_iter()
        .filter_map(|r| match r {
            Request::SetProp { path, value } if path.ends_with("/ENABLE") => Some((path, value)),
            _ => None,
        })
        .collect()
}

/// A store on the unit starts a read of the edit buffer, and the user turns A off before the
/// reply. That reply predates the switch, so it must not turn A back on, and a newer read follows.
/// The switch goes out once, on its own key.
#[test]
fn a_stale_store_reply_does_not_undo_a_block_switch() {
    let (_ctx, mut app, _frame) = clear_sky_unit();
    let read = Request::ReadContainer("preset".into());
    notify(&mut app, "cm", "preset", serde_json::json!("banks/user/1"));
    app.apply(Action::ToggleBlock("7".into(), ToggleFrom::Board));
    app.sync_device();
    assert_eq!(enable_writes(&app), vec![("preset/fxc/7/ENABLE".into(), serde_json::json!(0))]);
    app.client.as_mut().unwrap().clear_queue();
    app.on_reply(read.clone(), Some(clear_sky().to_value()));
    assert_eq!(buf_at(&app, "fxc/7/ENABLE"), Some(serde_json::json!(0)), "A stays off");
    app.flush_reread();
    assert!(queued(&app).contains(&read), "a newer read follows");
    // The newer reply agrees with the editor, so nothing more is written.
    let mut unit = clear_sky();
    stompdeck_core::notify::apply_value(&mut unit, "fxc/7/ENABLE", &serde_json::json!(0));
    app.client.as_mut().unwrap().clear_queue();
    app.on_reply(read, Some(unit.to_value()));
    app.sync_device();
    assert_eq!(buf_at(&app, "fxc/7/ENABLE"), Some(serde_json::json!(0)));
    assert!(enable_writes(&app).is_empty() && queued(&app).iter().all(|r| !r.is_write()));
}

/// The reply to a store into another slot does not end the store that is waiting. The slot it
/// was meant for is marked as stored when its own reply comes.
#[test]
fn a_store_reply_for_another_slot_keeps_the_pending_store() {
    let (_ctx, mut app, _frame) = clear_sky_unit();
    app.store_to_slot("Fixture Store", 5);
    let stored = app.doc.as_ref().unwrap().buf.clone();
    let store = |n: usize| Request::MoveComp { from: "preset".into(), to: format!("banks/user/{n}") };
    app.on_reply(store(3), None);
    assert!(app.store_pending.is_some(), "still waiting for slot 6");
    assert_ne!(app.lib.user[3].preset.as_ref(), Some(&stored), "slot 4 is not marked");
    app.on_reply(store(5), None);
    assert!(app.store_pending.is_none());
    assert_eq!(app.lib.user[5].preset.as_ref(), Some(&stored), "slot 6 has the stored preset");
    assert_eq!(app.doc.as_ref().unwrap().source, Source::User(5));
}

/// A store the unit does not confirm ends, and the editor reads the edit buffer again. The store
/// sends the whole preset first, so the unit may or may not hold it.
#[test]
fn a_failed_store_rereads_the_edit_buffer() {
    let (_ctx, mut app, _frame) = clear_sky_unit();
    app.store_to_slot("Fixture Store", 5);
    app.client.as_mut().unwrap().clear_queue();
    let store = Request::MoveComp { from: "preset".into(), to: "banks/user/5".into() };
    app.on_failed(&store, Failure::TimedOut);
    assert!(app.store_pending.is_none());
    assert!(queued(&app).contains(&Request::ReadContainer("preset".into())), "the edit buffer is read");
    assert_eq!(app.toasts.last().map(|t| t.title.as_str()), Some("Store failed"));
}

/// The unit has changed preset from a footswitch, and its edit buffer is still being read when
/// the user switches a block. Nothing is sent, as the key would switch a block of the other
/// preset, and the new preset replaces the document when it arrives.
#[test]
fn a_block_switch_during_a_unit_preset_change_is_not_sent() {
    let (_ctx, mut app, _frame) = clear_sky_unit();
    let read = Request::ReadContainer("preset".into());
    notify(&mut app, "cm", "banks/user/5", serde_json::json!("preset"));
    app.apply(Action::ToggleBlock("8".into(), ToggleFrom::Board));
    app.sync_device();
    assert!(enable_writes(&app).is_empty(), "not sent to the other preset");
    app.client.as_mut().unwrap().clear_queue();
    app.on_reply(read, Some(unit_preset().to_value()));
    app.sync_device();
    let d = app.doc.as_ref().unwrap();
    assert_eq!(d.buf, unit_preset(), "the unit's new preset is shown");
    assert_eq!(app.synced.as_ref(), Some(&d.buf));
    assert!(queued(&app).iter().all(|r| !r.is_write()), "and nothing is written");
}

/// Every block switch of Fixture Sky made on the pedalboard goes out as one `sp` on that block's
/// own key, with the value the pedalboard shows.
#[test]
fn each_board_switch_writes_its_own_key() {
    let (_ctx, mut app, _frame) = clear_sky_unit();
    let keys: Vec<String> = app.doc.as_ref().unwrap().chain().iter().map(|b| b.key.clone()).collect();
    for key in keys {
        let before = buf_at(&app, &format!("fxc/{key}/ENABLE"));
        let Some(before) = before.and_then(|v| v.as_i64()) else { continue };
        for want in [1 - before, before] {
            app.apply(Action::ToggleBlock(key.clone(), ToggleFrom::Board));
            app.sync_device();
            assert_eq!(
                enable_writes(&app),
                vec![(format!("preset/fxc/{key}/ENABLE"), serde_json::json!(want))],
                "{key}"
            );
            assert_eq!(queued(&app).len(), 1, "{key}: one write only");
            app.client.as_mut().unwrap().clear_queue();
        }
    }
}

/// On a preset whose block keys have gaps, so that a block's place is not its key, every
/// on-screen switch sends exactly one write to the key of the block it shows. That covers the
/// pedalboard LEDs, the editor's ON switch, the amp's lever, the footswitch caps and Space. Only
/// that block's state changes in the editor.
#[test]
fn on_screen_switches_write_the_key_of_their_block() {
    let (ctx, mut app, mut frame) = headless_unit();
    // Fixture Sky without the compressor, the distortion and the gate keeps keys 0, 3, 4, 6, 7, 8
    // and 9.
    let mut v = clear_sky().to_value();
    for k in ["1", "2", "5"] {
        v["fxc"].as_object_mut().unwrap().remove(k);
    }
    app.preview.unit = true;
    app.reread(Reread::Load);
    app.on_reply(Request::ReadContainer("preset".into()), Some(v));
    app.client.as_mut().unwrap().clear_queue();
    let keys: Vec<String> = app.doc.as_ref().unwrap().chain().iter().map(|s| s.key.clone()).collect();
    assert_eq!(keys, ["0", "3", "4", "6", "7", "8", "9"], "the preset keeps its keys");
    assert!(app.is_ready());
    settle(&ctx, &mut app, &mut frame);
    app.client.as_mut().unwrap().clear_queue();
    let state = |app: &EditorApp| -> Vec<(String, Option<i64>)> {
        app.doc.as_ref().unwrap().chain().into_iter().map(|s| (s.key, s.enabled)).collect()
    };
    // One switch of block `key` by `how` makes exactly one write on that key, and nothing else
    // moves.
    let check = |app: &mut EditorApp, before: &[(String, Option<i64>)], key: &str, how: &str| {
        let was = before
            .iter()
            .find(|(k, _)| k == key)
            .and_then(|(_, e)| *e)
            .unwrap_or_else(|| panic!("{how}: block {key}"));
        assert_eq!(
            queued(app),
            vec![Request::SetProp {
                path: format!("preset/fxc/{key}/ENABLE"),
                value: serde_json::json!(1 - was)
            }],
            "{how}: one write, to block {key}"
        );
        let want: Vec<(String, Option<i64>)> =
            before.iter().map(|(k, e)| (k.clone(), if k == key { Some(1 - was) } else { *e })).collect();
        assert_eq!(state(app), want, "{how}: only block {key} changed in the editor");
        app.client.as_mut().unwrap().clear_queue();
    };
    let click = |app: &mut EditorApp, frame: &mut eframe::Frame, at: egui::Pos2| {
        click_at(&ctx, app, frame, at);
        // The edit is sent by the frame after the click.
        run_frame(&ctx, app, frame, vec![]);
    };

    // Pedalboard LEDs, twice each to turn the block off and on again.
    let leds = app.hooks.board_leds.clone();
    let led_keys: Vec<&str> = leds.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(led_keys, ["0", "4", "7", "8", "9"], "a LED for every pedal that can be switched");
    for (key, rect) in &leds {
        for _ in 0..2 {
            let before = state(&app);
            click(&mut app, &mut frame, rect.center());
            check(&mut app, &before, key, "board LED");
        }
        // Two quick clicks on a LED count as a double-click. They must still be two switches,
        // and the model picker must stay closed, since an open picker would take the next clicks
        // as model choices.
        assert!(app.picker.is_none(), "LED of block {key}: a double-click must not open the picker");
    }
    // The editor's ON switch, for every block that has one.
    for (pos, key) in keys.iter().enumerate() {
        app.doc.as_mut().unwrap().selected = pos;
        frames(&ctx, &mut app, &mut frame, 2);
        app.client.as_mut().unwrap().clear_queue();
        let Some(sw) = ctx.read_response(egui::Id::unique(("onsw", key))) else {
            assert_eq!(key, "6", "only Volume has no ON switch");
            continue;
        };
        let before = state(&app);
        click(&mut app, &mut frame, sw.rect.center());
        check(&mut app, &before, key, "editor switch");
        // Space switches the selected block back.
        let before = state(&app);
        run_frame(&ctx, &mut app, &mut frame, vec![key_event(egui::Key::Space, egui::Modifiers::NONE)]);
        run_frame(&ctx, &mut app, &mut frame, vec![]);
        check(&mut app, &before, key, "Space");
    }
    // The amp's lever on the stage.
    let lever = ctx.read_response(egui::Id::unique(("amp_on", "3"))).expect("amp lever").rect;
    for _ in 0..2 {
        let before = state(&app);
        click(&mut app, &mut frame, lever.center());
        check(&mut app, &before, "3", "amp lever");
    }
    // The footswitch caps A, B and C are linked to blocks 7, 8 and 9.
    for (letter, key) in [("A", "7"), ("B", "8"), ("C", "9")] {
        let cap = ctx
            .read_response(egui::Id::unique(("fs", letter)))
            .unwrap_or_else(|| panic!("footswitch {letter}"))
            .rect;
        for _ in 0..2 {
            let before = state(&app);
            click(&mut app, &mut frame, cap.center());
            check(&mut app, &before, key, "footswitch cap");
        }
    }
}

/// A pedal target chosen in the editor goes out as one `sp` of `LNK`. Once the unit acks it, the
/// edit buffer is read once, the MIN and MAX the unit set for the new target show in the editor,
/// and nothing is written back.
#[test]
fn a_new_pedal_target_takes_the_units_min_and_max() {
    let (_ctx, mut app, _frame) = clear_sky_unit();
    let link = "../../fxc/0/fx/PEDAL";
    app.apply(Action::Assign { ctrl: "treadle".into(), link: Some(link.into()) });
    app.sync_device();
    let write = Request::SetProp { path: "preset/ctrls/treadle/LNK".into(), value: serde_json::json!(link) };
    assert_eq!(queued(&app), vec![write.clone()]);
    app.client.as_mut().unwrap().clear_queue();
    app.on_reply(write, None);
    assert!(queued(&app).is_empty(), "read once the unit rests");
    app.advance_clock(REREAD_DEBOUNCE + 0.01);
    app.flush_reread();
    let read = Request::ReadContainer("preset".into());
    assert_eq!(queued(&app), vec![read.clone()]);
    // The unit's edit buffer holds the new link with the range the unit gave it.
    let mut unit = clear_sky();
    stompdeck_core::notify::apply_value(&mut unit, "ctrls/treadle/LNK", &serde_json::json!(link));
    stompdeck_core::notify::apply_value(&mut unit, "ctrls/treadle/MIN", &serde_json::json!(5));
    stompdeck_core::notify::apply_value(&mut unit, "ctrls/treadle/MAX", &serde_json::json!(60));
    app.client.as_mut().unwrap().clear_queue();
    app.on_reply(read, Some(unit.to_value()));
    app.sync_device();
    assert_eq!(buf_at(&app, "ctrls/treadle/LNK"), Some(serde_json::json!(link)));
    assert_eq!(buf_at(&app, "ctrls/treadle/MIN"), Some(serde_json::json!(5)));
    assert_eq!(buf_at(&app, "ctrls/treadle/MAX"), Some(serde_json::json!(60)));
    assert!(queued(&app).iter().all(|r| !r.is_write()), "nothing is written back: {:?}", queued(&app));
    assert_eq!(app.synced.as_ref(), app.doc.as_ref().map(|d| &d.buf));
}

/// A reconnect keeps unsent edits. Only a document that mirrored the unit is replaced.
#[test]
fn reconnect_keeps_unsent_edits() {
    let (_ctx, mut app, _frame) = headless_unit();
    app.apply(Action::SetLevel { value: 12, begin: true });
    app.disconnect();
    app.connect(MOCK_PORT.into());
    app.on_reply(Request::ReadContainer("preset".into()), Some(clear_sky().to_value()));
    assert_ne!(app.doc.as_ref().unwrap().buf.name(), Some("Fixture Sky"));
}

/// Taps that give no time between them set no tempo and change nothing.
#[test]
fn tap_tempo_needs_time_between_taps() {
    let (_ctx, mut app, _frame) = clear_sky_unit();
    let before = app.doc.as_ref().unwrap().buf.clone();
    // The last tap seems to lie in the future, as after the clock went back.
    app.tap.taps = vec![app.now() + 1.0];
    app.tap_tempo();
    assert_eq!(app.tap.bpm, None);
    settle_actions(&mut app);
    assert_eq!(app.doc.as_ref().unwrap().buf, before, "no TIME change");
}
