// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tests of the About window
// Copyright (C) 2026 Micca Dev
//
// Tests of the About window's layout, actions and texts. The window is drawn headless, so the
// tests can check sizes and click its buttons and links.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use super::*;

/// Opens About and lets the modal finish fading in.
fn about_open(ctx: &egui::Context, app: &mut EditorApp, frame: &mut eframe::Frame) -> egui::FullOutput {
    app.dialog = Some(Dialog::About);
    settle(ctx, app, frame);
    frames(ctx, app, frame, 21)
}

/// About places its buttons, links and licences box by its layout constants, and shows the unit
/// row only while connected.
#[test]
fn about_window_layout() {
    use crate::panels::about;
    use eframe::egui::accesskit::Role;
    let (ctx, mut app, mut frame) = headless();
    ctx.enable_accesskit();
    let out = about_open(&ctx, &mut app, &mut frame);
    let node =
        |role, label: &str| node_rect(&out, role, label).unwrap_or_else(|| panic!("no {role:?} {label:?}"));
    let (copy, open, close) = (
        node(Role::Button, "Copy licences"),
        node(Role::Button, "Open repository"),
        node(Role::Button, "Close"),
    );
    assert!(
        (close.right() - copy.left() - about::CONTENT_W).abs() <= 1.0,
        "button row spans the content: {copy:?} {close:?}"
    );
    assert!((copy.height() - about::BTN_H).abs() < 0.5 && (close.height() - about::BTN_H).abs() < 0.5);
    assert!(
        (open.left() - copy.right() - 10.0).abs() < 0.5
            && open.top() == copy.top()
            && close.top() == copy.top()
    );
    let screen = ctx.content_rect();
    assert!(
        (copy.left() - (screen.center().x - about::WIDTH / 2.0 + 26.0)).abs() <= 1.0,
        "dialog centred, 600 wide"
    );
    let boxr = ctx.read_response(about::licences_box_id()).expect("licences box").rect;
    assert!(
        (boxr.height() - about::LICENCES_H).abs() < 0.5 && (boxr.width() - about::CONTENT_W).abs() < 0.5,
        "{boxr:?}"
    );
    assert!((boxr.left() - copy.left()).abs() < 0.5 && boxr.bottom() < copy.top());
    for link in ["github.com/miccadev", "developer@micca.dev", "github.com/miccadev/stompdeck"] {
        let r = node(Role::Link, link);
        assert!(
            r.bottom() < boxr.top() && r.left() > copy.left() + about::LABEL_W,
            "{link} in the facts value column"
        );
    }
    // While connected, the unit row pushes the licences box down.
    app.preview.unit = true;
    app.unit_id = Some("RP360XP".into());
    app.firmware = Some(0x0103_0000);
    assert_eq!(app.unit_line().as_deref(), Some("RP360 XP \u{b7} firmware 1.3.0"));
    frames(&ctx, &mut app, &mut frame, 3);
    let boxc = ctx.read_response(about::licences_box_id()).expect("licences box").rect;
    // The modal centres itself again, so the box moves by half the added height.
    assert!(((boxc.top() - boxr.top()) - 13.0).abs() <= 1.0, "Unit row added: {boxr:?} → {boxc:?}");
}

/// The About buttons copy the licences and open the repository, and a backdrop click closes it.
#[test]
fn about_window_actions() {
    use crate::licences::ABOUT_LICENSES;
    use eframe::egui::{Event, Key, Modifiers, OutputCommand};
    let (ctx, mut app, mut frame) = headless();
    ctx.enable_accesskit();
    let out = about_open(&ctx, &mut app, &mut frame);
    let copied = |out: &egui::FullOutput| {
        out.platform_output
            .commands
            .iter()
            .any(|c| matches!(c, OutputCommand::CopyText(t) if t == ABOUT_LICENSES))
    };
    let at = button_centre(&out, "Copy licences").expect("Copy licences");
    let out = click_at(&ctx, &mut app, &mut frame, at);
    assert!(copied(&out), "Copy licences puts the whole text on the clipboard");
    assert!(app.toasts.iter().any(|t| t.title == "Licences copied"));
    assert!(app.dialog.is_some(), "copying keeps About open");

    let at = button_centre(&out, "Open repository").expect("Open repository");
    let out = click_at(&ctx, &mut app, &mut frame, at);
    assert!(
        out.platform_output
            .commands
            .iter()
            .any(|c| matches!(c, OutputCommand::OpenUrl(u) if u.url == crate::REPO_URL))
    );

    // Select all and copy inside the licences box, after a click gives it focus.
    let boxr = ctx.read_response(crate::panels::about::licences_box_id()).expect("box").rect;
    click_at(&ctx, &mut app, &mut frame, boxr.left_top() + egui::vec2(40.0, 40.0));
    assert!(
        ctx.memory(|m| m.has_focus(crate::panels::about::licences_text_id())),
        "the text box takes focus"
    );
    run_frame(&ctx, &mut app, &mut frame, vec![key_event(Key::A, Modifiers::COMMAND)]);
    let out = run_frame(&ctx, &mut app, &mut frame, vec![Event::Copy]);
    assert!(copied(&out), "Ctrl+A, Ctrl+C copy the whole licence text");
    assert!(app.dialog.is_some(), "selecting text keeps About open");

    // A backdrop click closes. `single_action_dialogs_close` covers Esc, Enter and Close.
    click_at(&ctx, &mut app, &mut frame, egui::pos2(8.0, 8.0));
    run_frame(&ctx, &mut app, &mut frame, vec![]);
    assert!(app.dialog.is_none(), "backdrop click closes About");
}

/// The About description ends with "Open source.", and the window names the repository.
#[test]
fn about_window_texts() {
    let (ctx, mut app, mut frame) = headless();
    let out = about_open(&ctx, &mut app, &mut frame);
    let texts = drawn_texts(&out).join("\n");
    assert!(
        texts.contains("Preset librarian & editor for DigiTech RP360 and RP360 XP. Open source."),
        "{texts}"
    );
    assert!(!texts.contains("PLACEHOLDER"));
    assert!(texts.contains("github.com/miccadev/stompdeck"));
    assert!(texts.contains("LICENCES"));
}

/// The app shows no credit or roles text: neither the splash nor About mentions AI or who
/// leads, reviews or tests the project, and the splash's chip row holds only OPEN SOURCE and the
/// licence.
#[test]
fn no_credit_or_roles_text_on_splash_or_about() {
    use crate::panels::splash::{Phase, Splash, card_id};
    let (ctx, mut app, mut frame) = headless();
    let about = about_open(&ctx, &mut app, &mut frame);
    // The licences box holds third-party licence texts, which are not the app's own words.
    let licences = ctx.read_response(crate::panels::about::licences_box_id()).expect("box").rect;
    app.dialog = None;
    app.splash = Some(Splash::preview(Phase::NoUnit));
    let splash = frames(&ctx, &mut app, &mut frame, 3);
    assert!(drawn_texts(&about).iter().any(|t| t.contains("Open source.")), "About is drawn");
    assert!(drawn_texts(&splash).iter().any(|t| t == "GPL-3.0-or-later"), "the splash is drawn");
    // Whole words only, so that "compiled by" does not read as "led by".
    let roles = [
        " assisted",
        " assistance",
        " credit",
        " led by",
        " led,",
        " reviewed",
        " tested by",
        " written by",
        " written with",
    ];
    for (window, out) in [("About", &about), ("splash", &splash)] {
        for (t, r) in placed_texts(out) {
            if window == "About" && licences.intersects(r) {
                continue;
            }
            assert!(!t.split(|c: char| !c.is_alphanumeric()).any(|w| w == "AI"), "{window}: {t}");
            let lower =
                format!(" {}", t.to_lowercase().replace(|c: char| c.is_whitespace() || c == '-', " "));
            assert!(!roles.iter().any(|w| lower.contains(w)), "{window}: {t}");
        }
    }
    // Every text on the chip row inside the card belongs to one of the two chips.
    let placed = placed_texts(&splash);
    let card = ctx.read_response(card_id()).expect("splash card").rect;
    let row = text_middle(&splash, "GPL-3.0-or-later");
    let on_row: Vec<_> = placed
        .iter()
        .filter(|(t, r)| {
            !t.trim().is_empty() && card.contains(r.center()) && (r.center().y - row).abs() < 6.0
        })
        .map(|(t, _)| t.clone())
        .collect();
    assert!(!on_row.is_empty());
    for t in &on_row {
        assert!("OPEN SOURCE".contains(t.as_str()) || "GPL-3.0-or-later".contains(t.as_str()), "{on_row:?}");
    }
}

/// Every text drawn in a frame with its screen rectangle.
fn placed_texts(out: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
    fn walk(sh: &egui::Shape, acc: &mut Vec<(String, egui::Rect)>) {
        match sh {
            egui::Shape::Text(t) => {
                acc.push((t.galley.text().to_owned(), t.galley.rect.translate(t.pos.to_vec2())))
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, acc)),
            _ => {}
        }
    }
    let mut acc = Vec::new();
    out.shapes.iter().for_each(|cs| walk(&cs.shape, &mut acc));
    acc
}
