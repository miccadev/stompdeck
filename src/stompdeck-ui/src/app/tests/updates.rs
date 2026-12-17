// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tests of the update check
// Copyright (C) 2026 Micca Dev
//
// Tests of the update pill, the update window, the settings rows and the check at start. No
// request leaves the machine.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use super::*;

const UPDATE_PILL: &str = "Update 0.0.2";

const RELEASE_URL: &str = "https://github.com/miccadev/stompdeck/releases/tag/v0.0.2";

/// Sets the app up as if a check had found 0.0.2, without a request.
fn with_update(app: &mut EditorApp) {
    use crate::update::{LocalTime, Release, Repo, Status, Updates, Version};
    let release = Release {
        version: Version::parse("0.0.2").unwrap(),
        url: RELEASE_URL.into(),
        released: Some("12 Jan 2027".into()),
        notes: "- EQ frequency knobs show Hz and kHz\n- The app runs from any folder".into(),
    };
    let at = LocalTime { year: 2026, month: 12, day: 15, hour: 14, minute: 2 };
    app.updates = Updates::preview(Status::Available { release, at }, Repo::from_url(crate::REPO_URL));
}

/// Counts requests and fails every one, as without a network.
struct Offline(std::sync::atomic::AtomicUsize);

impl crate::update::Fetch for Offline {
    fn get(&self, _: &str, _: &str, _: &[(&str, &str)], _: Duration, _: usize) -> Result<Vec<u8>, String> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Err("offline".into())
    }
}

/// A published repository whose requests go to `fetch`.
fn published_updates(fetch: Arc<dyn crate::update::Fetch>) -> crate::update::Updates {
    let repo = crate::update::Repo::from_url("https://github.com/miccadev/stompdeck").unwrap();
    crate::update::Updates::new(Some(repo.api_latest()), Some(repo), fetch)
}

/// Runs frames until no check is running, for 30 s at most.
fn finish_check(ctx: &egui::Context, app: &mut EditorApp, frame: &mut eframe::Frame) -> egui::FullOutput {
    let t = std::time::Instant::now();
    loop {
        let out = run_frame(ctx, app, frame, vec![]);
        if !app.updates.checking() {
            return out;
        }
        assert!(t.elapsed() < Duration::from_secs(30), "the check did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The update pill sits left of the status pill, and only for a release the user has not
/// skipped.
#[test]
fn update_pill_sits_left_of_the_status_pill() {
    use eframe::egui::accesskit::Role;
    let (ctx, mut app, mut frame) = headless();
    ctx.enable_accesskit();
    let out = settle(&ctx, &mut app, &mut frame);
    assert!(node_rect(&out, Role::Button, UPDATE_PILL).is_none(), "no pill before a check");
    let c0 = node_rect(&out, Role::Button, "Connect").expect("Connect");
    with_update(&mut app);
    let out = settle(&ctx, &mut app, &mut frame);
    let pill = node_rect(&out, Role::Button, UPDATE_PILL).expect("update pill");
    let c1 = node_rect(&out, Role::Button, "Connect").expect("Connect");
    assert!((pill.height() - crate::panels::updates::PILL_H).abs() < 0.5, "{pill:?}");
    // Everything from the status pill on moves right by the pill and one gap.
    assert!(((c1.left() - c0.left()) - (pill.width() + 12.0)).abs() <= 1.0, "{c0:?} → {c1:?}, {pill:?}");
    assert!((pill.center().y - c1.center().y).abs() <= 1.0, "centred on the bar");
    // Padding, icon, gap, text and padding.
    assert!(pill.width() > 12.0 + 13.0 + 7.0 + 12.0 + 60.0 && pill.width() < 130.0, "{pill:?}");

    app.skipped_version = Some("0.0.2".into());
    let out = run_frame(&ctx, &mut app, &mut frame, vec![]);
    assert!(node_rect(&out, Role::Button, UPDATE_PILL).is_none(), "the skipped version has no pill");
    app.skipped_version = Some("v0.0.1".into());
    let out = run_frame(&ctx, &mut app, &mut frame, vec![]);
    assert!(node_rect(&out, Role::Button, UPDATE_PILL).is_some(), "an older skip does not hide 0.0.2");
    app.skipped_version = None;
}

/// Clicks the pill and lets the update window fade in.
fn update_window_open(
    ctx: &egui::Context,
    app: &mut EditorApp,
    frame: &mut eframe::Frame,
) -> egui::FullOutput {
    let out = run_frame(ctx, app, frame, vec![]);
    let at = button_centre(&out, UPDATE_PILL).expect("update pill");
    click_at(ctx, app, frame, at);
    assert!(matches!(app.dialog, Some(Dialog::Update)), "the pill opens the update window");
    frames(ctx, app, frame, 21)
}

/// The update window is centred, with its buttons below the notes and Skip this version on the
/// left.
#[test]
fn update_window_layout() {
    use crate::panels::updates;
    use eframe::egui::accesskit::Role;
    let (ctx, mut app, mut frame) = headless();
    ctx.enable_accesskit();
    with_update(&mut app);
    settle(&ctx, &mut app, &mut frame);
    let out = update_window_open(&ctx, &mut app, &mut frame);
    let node = |label: &str| node_rect(&out, Role::Button, label).unwrap_or_else(|| panic!("no {label:?}"));
    let area = ctx.memory(|m| m.area_rect(egui::Id::unique("dlg_update"))).expect("update window area");
    assert!((area.width() - updates::WINDOW_W).abs() < 0.5, "{area:?}");
    assert!((area.center().x - ctx.content_rect().center().x).abs() <= 1.0, "centred");
    let notes = ctx.read_response(updates::notes_box_id()).expect("notes box").rect;
    assert!(
        (notes.width() - updates::CONTENT_W).abs() < 0.5 && (notes.height() - updates::NOTES_H).abs() < 0.5
    );
    assert!((notes.left() - area.left() - 22.0).abs() <= 1.0, "22 padding: {notes:?} in {area:?}");
    let (skip, later, open, close) =
        (node("Skip this version"), node("Later"), node("Open download page"), node("Close"));
    for b in [skip, later, open] {
        assert!((b.height() - updates::BTN_H).abs() < 0.5 && (b.top() - open.top()).abs() < 0.5, "{b:?}");
        assert!(b.top() > notes.bottom() + 12.0, "buttons below the notes and the help line");
    }
    assert!((skip.left() - notes.left()).abs() <= 1.0);
    assert!((open.right() - notes.right()).abs() <= 1.0);
    assert!(((open.left() - later.right()) - 8.0).abs() <= 1.0);
    assert!(close.bottom() < notes.top() && (close.right() - notes.right()).abs() <= 1.0, "{close:?}");
    assert!((area.bottom() - open.bottom() - 18.0).abs() <= 1.5, "18 bottom padding");
}

/// Every way of closing the update window keeps the pill except Skip this version, which saves
/// the version and hides it. Open download page opens the release page.
#[test]
fn update_window_choices() {
    use eframe::egui::accesskit::Role;
    use eframe::egui::{Key, Modifiers, OutputCommand};
    let (ctx, mut app, mut frame) = headless();
    ctx.enable_accesskit();
    with_update(&mut app);
    settle(&ctx, &mut app, &mut frame);
    for how in ["escape", "close", "later", "backdrop"] {
        let out = update_window_open(&ctx, &mut app, &mut frame);
        match how {
            "escape" => {
                run_frame(&ctx, &mut app, &mut frame, vec![key_event(Key::Escape, Modifiers::NONE)]);
            }
            "backdrop" => {
                click_at(&ctx, &mut app, &mut frame, egui::pos2(8.0, 450.0));
            }
            _ => {
                let label = if how == "close" { "Close" } else { "Later" };
                let at = button_centre(&out, label).unwrap_or_else(|| panic!("no {label:?}"));
                click_at(&ctx, &mut app, &mut frame, at);
            }
        }
        let out = run_frame(&ctx, &mut app, &mut frame, vec![]);
        assert!(app.dialog.is_none(), "{how} closes the window");
        assert_eq!(app.skipped_version, None, "{how} = Later");
        assert!(node_rect(&out, Role::Button, UPDATE_PILL).is_some(), "the pill stays after {how}");
    }

    let out = update_window_open(&ctx, &mut app, &mut frame);
    let at = button_centre(&out, "Open download page").expect("Open download page");
    let out = click_at(&ctx, &mut app, &mut frame, at);
    assert!(
        out.platform_output
            .commands
            .iter()
            .any(|c| matches!(c, OutputCommand::OpenUrl(u) if u.url == RELEASE_URL)),
        "Open download page opens the release page"
    );
    run_frame(&ctx, &mut app, &mut frame, vec![]);
    assert!(app.dialog.is_none(), "and closes");
    assert_eq!(app.skipped_version, None);

    let out = update_window_open(&ctx, &mut app, &mut frame);
    let at = button_centre(&out, "Skip this version").expect("Skip this version");
    click_at(&ctx, &mut app, &mut frame, at);
    let out = run_frame(&ctx, &mut app, &mut frame, vec![]);
    assert!(app.dialog.is_none());
    assert_eq!(app.skipped_version.as_deref(), Some("0.0.2"), "the skipped version is kept");
    assert!(node_rect(&out, Role::Button, UPDATE_PILL).is_none(), "and its pill hidden");
}

/// The update rows follow the connect toggle in the settings. With a placeholder repository
/// Check now is disabled and sends nothing, and a failed check turns the line amber.
#[test]
fn settings_update_rows() {
    use crate::update::{Repo, Status, Updates};
    use eframe::egui::accesskit::Role;
    let (ctx, mut app, mut frame) = headless();
    ctx.enable_accesskit();
    let offline = Arc::new(Offline(Default::default()));
    app.updates = Updates::new(None, Repo::from_url(crate::REPO_URL), offline.clone());
    app.settings_open = true;
    app.preview.settings_scroll_end = true;
    let out = settle(&ctx, &mut app, &mut frame);
    let toggle = ctx.read_response(egui::Id::unique("connect_at_start")).expect("connect toggle").rect;
    let cb = node_rect(&out, Role::CheckBox, "Check for updates at start").expect("checkbox");
    let btn = node_rect(&out, Role::Button, "Check now").expect("Check now");
    assert!((cb.width() - 18.0).abs() < 0.5 && (cb.height() - 18.0).abs() < 0.5, "{cb:?}");
    assert!((btn.height() - 30.0).abs() < 0.5, "{btn:?}");
    assert!(toggle.bottom() < cb.top() && cb.bottom() < btn.top(), "order: connect, start check, Updates");
    assert!((cb.right() - toggle.right()).abs() <= 1.0 && (btn.right() - toggle.right()).abs() <= 1.0);
    let disabled = |out: &egui::FullOutput| {
        out.platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .any(|(_, n)| n.role() == Role::Button && n.label() == Some("Check now") && n.is_disabled())
    };
    assert!(disabled(&out), "placeholder: Check now is disabled");
    click_at(&ctx, &mut app, &mut frame, btn.center());
    run_frame(&ctx, &mut app, &mut frame, vec![]);
    assert_eq!(offline.0.load(std::sync::atomic::Ordering::SeqCst), 0, "no request while a placeholder");
    assert_eq!(app.updates.status, Status::NotChecked);

    // The checkbox switches the start-up check and records the choice.
    let before = app.check_updates_at_start;
    click_at(&ctx, &mut app, &mut frame, cb.center());
    assert_eq!((app.check_updates_at_start, app.update_pref), (!before, Some(!before)));
    click_at(&ctx, &mut app, &mut frame, cb.center());
    assert_eq!((app.check_updates_at_start, app.update_pref), (before, Some(before)));

    // With a published repository Check now asks once, and a failure shows the amber line and
    // logs one line.
    app.updates = published_updates(offline.clone());
    let out = run_frame(&ctx, &mut app, &mut frame, vec![]);
    assert!(!disabled(&out));
    click_at(&ctx, &mut app, &mut frame, btn.center());
    finish_check(&ctx, &mut app, &mut frame);
    assert_eq!(offline.0.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(app.updates.status, Status::Failed);
    assert!(
        app.console.lines.iter().any(|l| l.dir == Dir::Warn && l.text == "update check failed: offline"),
        "one log line"
    );
}

/// With an update found, the settings line ends in a link to the release page.
#[test]
fn settings_update_link_opens_the_release_page() {
    use eframe::egui::OutputCommand;
    use eframe::egui::accesskit::Role;
    let (ctx, mut app, mut frame) = headless();
    ctx.enable_accesskit();
    with_update(&mut app);
    app.settings_open = true;
    app.preview.settings_scroll_end = true;
    let out = settle(&ctx, &mut app, &mut frame);
    let link = node_rect(&out, Role::Link, "Open download page \u{2197}").expect("link");
    let btn = node_rect(&out, Role::Button, "Check now").expect("Check now");
    assert!(link.right() < btn.left() && link.top() > btn.top() - 4.0, "{link:?} {btn:?}");
    let out = click_at(&ctx, &mut app, &mut frame, link.center());
    assert!(
        out.platform_output
            .commands
            .iter()
            .any(|c| matches!(c, OutputCommand::OpenUrl(u) if u.url == RELEASE_URL))
    );
}

/// The start-up check runs once if wanted, after the splash has closed and 3 s have passed. A
/// failure only goes to the log.
#[test]
fn start_check_waits_for_the_splash_and_3_s() {
    use crate::update::Status;
    use std::sync::atomic::Ordering;
    let (ctx, mut app, mut frame) = headless();
    let offline = Arc::new(Offline(Default::default()));
    app.updates = published_updates(offline.clone());
    app.check_updates_at_start = true;
    app.started = std::time::Instant::now();
    // The first frames settle the UI scale and repaint at once. After them one wake-up is due.
    settle(&ctx, &mut app, &mut frame);
    // A start time in the future holds the app clock at 0, however slow the machine.
    app.started = std::time::Instant::now() + Duration::from_secs(60);
    let out = run_frame(&ctx, &mut app, &mut frame, vec![]);
    assert!(!app.updates.start_done && !app.updates.checking(), "not before 3 s");
    let delay = out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay).unwrap();
    assert!(
        delay > Duration::from_secs(1) && delay <= Duration::from_secs(3),
        "one wake-up at 3 s: {delay:?}"
    );
    app.splash = Some(crate::panels::splash::Splash::preview(crate::panels::splash::Phase::NoUnit));
    app.started = std::time::Instant::now() - Duration::from_secs(4);
    run_frame(&ctx, &mut app, &mut frame, vec![]);
    assert!(!app.updates.start_done, "not while the splash shows");
    app.splash = None;
    run_frame(&ctx, &mut app, &mut frame, vec![]);
    assert!(app.updates.start_done);
    finish_check(&ctx, &mut app, &mut frame);
    frames(&ctx, &mut app, &mut frame, 3);
    assert_eq!(offline.0.load(Ordering::SeqCst), 1, "once per start");
    assert_eq!(app.updates.status, Status::NotChecked, "silent at start");
    let lines: Vec<_> = app.console.lines.iter().filter(|l| l.text.starts_with("update check")).collect();
    assert_eq!(lines.len(), 1);
    assert_eq!((lines[0].dir, lines[0].text.as_str()), (Dir::Warn, "update check at start failed: offline"));

    // Switched off, the check sends no request at all.
    let (ctx, mut app, mut frame) = headless();
    let offline = Arc::new(Offline(Default::default()));
    app.updates = published_updates(offline.clone());
    app.check_updates_at_start = false;
    app.started -= Duration::from_secs(4);
    frames(&ctx, &mut app, &mut frame, 3);
    assert!(app.updates.start_done && !app.updates.checking());
    assert_eq!(offline.0.load(Ordering::SeqCst), 0);

    // A placeholder repository gets one log line and no request or wake-up.
    let (ctx, mut app, mut frame) = headless();
    let offline = Arc::new(Offline(Default::default()));
    app.updates =
        crate::update::Updates::new(None, crate::update::Repo::from_url(crate::REPO_URL), offline.clone());
    app.check_updates_at_start = true;
    app.started = std::time::Instant::now();
    frames(&ctx, &mut app, &mut frame, 3);
    assert!(app.updates.start_done && !app.updates.checking());
    assert_eq!(offline.0.load(Ordering::SeqCst), 0);
    let lines: Vec<_> = app.console.lines.iter().filter(|l| l.text.starts_with("update check")).collect();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].text, "update check at start: not possible, the repository is not published");
}
