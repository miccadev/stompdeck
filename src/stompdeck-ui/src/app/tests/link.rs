// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tests of requests and replies
// Copyright (C) 2026 Micca Dev
//
// Tests of how replies are matched to their requests, including the unit's model from the root
// read, and of replies the editor cannot use.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use super::super::link::{Failure, bank_slot, edit_buffer_read, restore_slot};
use super::*;

#[test]
fn restore_slot_matches_only_single_slot_bank_writes() {
    let ssc = |path: &str, v: Value| Request::SetSubComp { path: path.into(), value: v };
    assert_eq!(restore_slot(&ssc("banks/user", serde_json::json!({"98": {}}))), Some(98));
    assert_eq!(restore_slot(&ssc("banks/user", serde_json::json!({"99": {}}))), None);
    assert_eq!(restore_slot(&ssc("banks/user", serde_json::json!({"1": {}, "2": {}}))), None);
    assert_eq!(restore_slot(&ssc("", serde_json::json!({"preset": {}}))), None);
    assert_eq!(restore_slot(&Request::ReadContainer("banks/user/3".into())), None);
}

#[test]
fn bank_slot_parsing() {
    assert_eq!(bank_slot("banks/user/0"), Some(("user", 0)));
    assert_eq!(bank_slot("banks/factory/98"), Some(("factory", 98)));
    assert_eq!(bank_slot("banks/user/99"), None);
    assert_eq!(bank_slot("banks/other/1"), None);
    assert_eq!(bank_slot("preset"), None);
}

/// The unit's model comes from the root `ID`, and an unknown ID shows as it is.
#[test]
fn unit_model_comes_from_the_root_id() {
    let (_ctx, mut app, _frame) = headless();
    let root = |id: &str| Some(root_reply(id));
    assert_eq!(app.unit_model(), None);
    app.on_reply(Request::ReadContainer(String::new()), root("RP360XP"));
    assert_eq!(app.unit_model().as_deref(), Some("RP360 XP"));
    app.on_reply(Request::ReadContainer(String::new()), root("RP360"));
    assert_eq!(app.unit_model().as_deref(), Some("RP360"));
    app.on_reply(Request::ReadContainer(String::new()), root("RP999"));
    assert_eq!(app.unit_model().as_deref(), Some("RP999"));
    assert!(app.doc.is_none(), "the root reply is not a preset");
    // Without a ready connection, About and the pill tooltip show no unit line.
    assert_eq!(app.unit_line(), None);
}

/// A bank-slot read answered with no value or with something that is not a preset marks the
/// slot failed, and "Read all" ends when that was the last slot.
#[test]
fn a_bad_slot_reply_marks_the_slot_failed_and_ends_read_all() {
    let (_ctx, mut app, _frame) = headless_unit();
    for s in &mut app.lib.user {
        *s = SlotState { fresh: true, ..SlotState::from_preset(clear_sky()) };
    }
    app.lib.user[7] = SlotState { requested: true, ..SlotState::default() };
    app.lib.user[8] = SlotState { requested: true, ..SlotState::default() };
    app.lib.reading_all = true;
    let read = |n: usize| Request::ReadContainer(format!("banks/user/{n}"));
    app.on_reply(read(7), None);
    assert!(app.lib.user[7].error.is_some(), "no value: slot 8 failed");
    assert!(app.lib.reading_all, "slot 9 is still being read");
    app.on_reply(read(8), Some(serde_json::json!("not a preset")));
    assert!(app.lib.user[8].error.is_some(), "not a preset: slot 9 failed");
    assert!(!app.lib.reading_all, "the last slot ends Read all");
}

/// A re-read of the edit buffer answered with something that is not a preset ends the re-read,
/// so the next one can start.
#[test]
fn a_bad_edit_buffer_reply_ends_the_reread() {
    let (_ctx, mut app, _frame) = headless_unit();
    app.reread(Reread::Refresh);
    assert!(app.reread.is_some());
    app.on_reply(edit_buffer_read(), Some(serde_json::json!(42)));
    assert!(app.reread.is_none());
    app.client.as_mut().unwrap().clear_queue();
    app.reread(Reread::Refresh);
    assert!(queued(&app).contains(&edit_buffer_read()), "the next re-read is sent");
}

/// A failed first edit-buffer read is sent once more. If that fails too the start goes on without
/// it, so the splash never waits for ever.
#[test]
fn a_failed_first_edit_buffer_read_is_retried_once_then_the_start_goes_on() {
    for bad_reply in [false, true] {
        let (_ctx, mut app, _frame) = headless_with_preset();
        app.connect(MOCK_PORT.into());
        app.client.as_mut().unwrap().clear_queue();
        let fail = |app: &mut EditorApp| {
            if bad_reply {
                app.on_reply(edit_buffer_read(), None);
            } else {
                app.on_failed(&edit_buffer_read(), Failure::TimedOut);
            }
        };
        fail(&mut app);
        assert!(!app.edit_buffer_shown, "bad reply {bad_reply}: one more try first");
        assert_eq!(queued(&app), vec![edit_buffer_read()], "bad reply {bad_reply}");
        app.client.as_mut().unwrap().clear_queue();
        fail(&mut app);
        assert!(app.edit_buffer_shown, "bad reply {bad_reply}: the start goes on");
        assert!(queued(&app).is_empty(), "bad reply {bad_reply}: no third try");
    }
}

/// Error notices say what happened in plain words. The unit's error code and the request go only
/// to the console log.
#[test]
fn error_toasts_say_what_happened_in_plain_words() {
    let (_ctx, mut app, _frame) = headless_unit();
    let body = |app: &EditorApp| app.toasts.last().map(|t| t.body.clone()).unwrap_or_default();

    let master = Request::SetProp { path: "system/MASTERVOL".into(), value: serde_json::json!(70) };
    app.on_failed(&master, Failure::TimedOut);
    assert_eq!(body(&app), "The unit did not answer. The master level shows the unit's value again.");

    let usb = Request::SetProp { path: "system/USB REC".into(), value: serde_json::json!(12) };
    app.on_failed(&usb, Failure::Refused(Some(serde_json::json!(3))));
    assert_eq!(
        body(&app),
        "The unit did not accept the change. The USB record level shows the unit's value again."
    );

    let write = Request::SetProp { path: "preset/fxc/7/ENABLE".into(), value: serde_json::json!(0) };
    app.on_failed(&write, Failure::Refused(Some(serde_json::json!(3))));
    assert_eq!(body(&app), "The unit did not accept the change. The editor shows the unit's preset again.");

    let store = Request::MoveComp { from: "preset".into(), to: "banks/user/5".into() };
    app.on_failed(&store, Failure::TimedOut);
    assert_eq!(body(&app), "The unit did not answer. The editor reads the unit's preset again.");

    for t in &app.toasts {
        assert!(!t.body.contains("code") && !t.body.contains("system/"), "{t:?}");
    }
    assert_eq!(Failure::Refused(Some(serde_json::json!(3))).detail(), "refused by the unit (code 3)");
}
