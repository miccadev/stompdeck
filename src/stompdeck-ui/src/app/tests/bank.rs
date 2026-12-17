// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tests of the user and factory banks
// Copyright (C) 2026 Micca Dev
//
// Tests of the saved user and factory banks and how they are checked against the unit. The
// factory bank is read once and then kept.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use super::*;

/// A connected test unit whose queue shows what would be sent. The user bank holds saved copies
/// in its first two slots only, and the root reply has arrived.
fn bank_unit(cache: Option<PathBuf>) -> (egui::Context, EditorApp, eframe::Frame) {
    let (ctx, mut app, frame) = headless_unit();
    app.preview.unit = true;
    app.cache_dir = cache;
    app.firmware = Some(0x0103_0000);
    app.lib.clear_user();
    app.lib.clear_factory();
    for (n, name) in [(0, "Fixture Drive"), (1, "Fixture Sky")] {
        let p = saved_preset(name, 2);
        app.lib.user[n] = SlotState::from_preset(p);
    }
    let root = root_reply("RP360XP");
    app.on_reply(Request::ReadContainer(String::new()), Some(root));
    (ctx, app, frame)
}

/// On connect the unsaved slots are read at once. The saved ones are checked in the background
/// by their modification counter, and only a changed slot is read again. Its row keeps the saved
/// preset until the new one arrives.
#[test]
fn bank_sync_checks_saved_copies_and_reads_only_changes() {
    let (_ctx, mut app, _frame) = bank_unit(None);
    let rp = |p: &str| Request::ReadPath(p.into());
    let rc = |p: String| Request::ReadContainer(p);
    let q = queued(&app);
    assert_eq!(q.len(), 97, "only the slots without a saved copy");
    assert_eq!(q[0], rc("banks/user/2".into()));
    app.maybe_start_bank_check();
    let q = queued(&app);
    assert_eq!(q[97..99], [rp("banks/user/0/FACTMODIFY"), rp("banks/user/1/FACTMODIFY")]);
    assert_eq!(q.len(), 97 + 2 + 99, "the unsaved user slots, the checks, the factory bank");
    assert_eq!(q[99], rc("banks/factory/0".into()), "factory after the user bank");
    assert!(!q.iter().any(|r| matches!(r, Request::ReadPath(p) if p.ends_with("/name"))), "no name check");
    assert_eq!(app.client.as_ref().unwrap().background_queued(), q.len(), "all in the background");
    assert!(app.reading(), "the slots without a saved copy are a visible read");
    for n in 2..SLOTS {
        app.on_reply(rc(format!("banks/user/{n}")), Some(saved_preset("X", 0).to_value()));
    }
    assert!(!app.reading() && app.user_progress() == SLOTS, "the check shows no progress");
    // The first slot is unchanged. The second was stored on the unit since, so its counter rose.
    app.on_reply(rp("banks/user/0/FACTMODIFY"), Some(serde_json::json!(2)));
    assert!(app.lib.user[0].fresh && app.lib.user[0].done());
    app.on_reply(rp("banks/user/1/FACTMODIFY"), Some(serde_json::json!(3)));
    assert!(!app.lib.user[1].fresh && !app.lib.user[1].checking);
    assert_eq!(queued(&app).last(), Some(&rc("banks/user/1".into())), "read, last");
    let s = &app.lib.user[1];
    assert!(s.name.as_deref() == Some("Fixture Sky") && s.preset.is_some(), "the row stays as it was");
    // A saved copy that is not confirmed is never compared for a restore.
    app.restore_src = Some(("x.rp360b".into(), vec![saved_preset("A", 0), saved_preset("B", 0)]));
    assert_eq!(app.restore_changes(), None);
    app.on_reply(rc("banks/user/1".into()), Some(saved_preset("Fixture Sky", 3).to_value()));
    assert!(app.lib.user[1].fresh);
    assert_eq!(app.restore_changes(), Some(vec![true, true]));
}

/// An unread slot is read first and opens when it arrives. A saved copy opens at once and its
/// check moves to the front.
#[test]
fn opening_an_unread_slot_reads_it_first() {
    let (_ctx, mut app, _frame) = bank_unit(None);
    let read = Request::ReadContainer("banks/user/5".into());
    app.apply(Action::Open(Source::User(5)));
    assert_eq!(app.doc.as_ref().unwrap().source, Source::EditBuffer, "nothing to show yet");
    assert_eq!(queued(&app)[0], read);
    app.client.as_mut().unwrap().clear_queue();
    app.on_reply(read, Some(saved_preset("Five", 0).to_value()));
    for a in std::mem::take(&mut app.actions) {
        app.apply(a);
    }
    let d = app.doc.as_ref().unwrap();
    assert_eq!((&d.source, d.buf.name()), (&Source::User(5), Some("Five")));
    // A saved copy shows at once and is checked first. It then loads on the unit as usual.
    app.client.as_mut().unwrap().clear_queue();
    app.apply(Action::Open(Source::User(1)));
    assert_eq!(app.doc.as_ref().unwrap().source, Source::User(1));
    let q = queued(&app);
    assert_eq!(
        q[0],
        Request::ReadPath("banks/user/1/FACTMODIFY".into()),
        "its counter, before the check started"
    );
    assert!(!q.contains(&Request::ReadContainer("banks/user/1".into())), "not the whole preset");
}

/// The factory bank is read from the unit once, saved, and on the next connect taken from
/// the saved copy without a single read. The user bank is saved too.
#[test]
fn factory_bank_is_read_once_then_saved() {
    let dir = std::env::temp_dir().join(format!("stompdeck-cache-app-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (_ctx, mut app, _frame) = bank_unit(Some(dir.clone()));
    let factory = |q: &[Request]| {
        q.iter().filter(|r| matches!(r, Request::ReadContainer(p) if p.starts_with("banks/factory/"))).count()
    };
    assert_eq!(factory(&queued(&app)), 0, "after the check");
    app.maybe_start_bank_check();
    assert_eq!(factory(&queued(&app)), SLOTS);
    for n in 0..SLOTS {
        app.on_reply(
            Request::ReadContainer(format!("banks/factory/{n}")),
            Some(saved_preset(&format!("Factory {n}"), 0).to_value()),
        );
    }
    let file = crate::preset_cache::factory_path(&dir, "RP360XP", "1.3.0");
    wait_for_log(&mut app, "factory bank saved");
    assert!(file.is_file(), "saved: {}", file.display());
    // After a user slot is read, the user bank is saved when the unit goes away.
    app.on_reply(Request::ReadContainer("banks/user/7".into()), Some(saved_preset("Seven", 1).to_value()));
    app.disconnect();
    let user = crate::preset_cache::user_path(&dir);
    let t0 = std::time::Instant::now();
    while !user.is_file() && t0.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let saved = crate::preset_cache::load("user", &user).expect("user bank saved");
    assert_eq!(saved.model.as_deref(), Some("RP360XP"));
    assert_eq!(saved.slots[7].as_ref().and_then(|p| p.name()), Some("Seven"));
    assert_eq!(saved.known(), 3, "the two saved copies and the slot read");

    let (_ctx, mut app2, _frame) = bank_unit(Some(dir.clone()));
    app2.maybe_start_bank_check();
    assert_eq!(factory(&queued(&app2)), 0, "no factory read");
    assert!(app2.lib.factory.iter().all(|s| s.fresh));
    assert_eq!(app2.lib.factory[98].name.as_deref(), Some("Factory 98"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Runs the part of the frame loop that logs finished bank writes until a console line contains
/// `text`, for a minute at most.
fn wait_for_log(app: &mut EditorApp, text: &str) -> Dir {
    let t0 = std::time::Instant::now();
    loop {
        app.poll_cache_writes();
        if let Some(l) = app.console.lines.iter().find(|l| l.text.contains(text)) {
            return l.dir;
        }
        assert!(t0.elapsed() < Duration::from_secs(60), "no {text:?} in the console");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A bank write is logged once it has finished, and a failed one as a warning, also at exit.
#[test]
fn saved_bank_writes_are_logged_when_they_finish() {
    let dir = temp_dir("cache-log");
    let (_ctx, mut app, _frame) = bank_unit(Some(dir.clone()));
    for s in &mut app.lib.factory {
        *s = SlotState { fresh: true, ..SlotState::from_preset(saved_preset("Factory", 0)) };
    }
    app.save_factory_if_complete();
    assert_eq!(wait_for_log(&mut app, "factory bank saved"), Dir::Info);
    assert!(crate::preset_cache::factory_path(&dir, "RP360XP", "1.3.0").is_file(), "written before the log");

    // A file in place of the folder stops the user bank from being written.
    let blocked = dir.join("blocked");
    std::fs::write(&blocked, "").unwrap();
    app.cache_dir = Some(blocked);
    app.user_cache_dirty = true;
    app.save_user_cache(false);
    assert_eq!(wait_for_log(&mut app, "saving the user bank"), Dir::Warn);
    app.console.lines.clear();
    app.user_cache_dirty = true;
    app.save_user_cache(true);
    let failed = app.console.lines.iter().filter(|l| l.text.starts_with("saving the user bank")).count();
    assert_eq!(failed, 1, "at exit the failure is logged at once");
    let _ = std::fs::remove_dir_all(dir);
}
