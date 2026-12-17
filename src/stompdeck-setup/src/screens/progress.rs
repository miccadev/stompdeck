// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — installer screens while working
// Copyright (C) 2026 Micca Dev
//
// The Installing and Removing screens with their progress and any failure, and the question
// shown before an install is cancelled.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use eframe::egui::{Align2, Color32, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use stompdeck_look::paint;
use stompdeck_look::theme::{self, p};

use super::heading;
use crate::app::{Action, Screen, SetupApp};
use crate::kit::{self, Btn};

/// The Installing and Removing screens. A failure shows its reason under the progress bar.
pub(super) fn working(app: &mut SetupApp, ui: &mut Ui, r: Rect) -> Option<Action> {
    let removing = app.screen == Screen::Removing;
    let dir = app.folder.trim().to_owned();
    let (title, sub) = if removing {
        ("Removing", format!("Removing Stompdeck Editor from {dir}"))
    } else if app.cancelling {
        ("Cancelling", "Taking back what was copied\u{2026}".to_owned())
    } else {
        ("Installing", format!("Copying files to {dir}"))
    };
    let y = heading(ui, title, Some(&sub));
    let pr = &app.progress;
    let step = if pr.next.is_empty() {
        String::new()
    } else {
        format!("Step {} of {} \u{b7} {}", pr.step, pr.steps, pr.next)
    };
    let bottom = kit::progress(ui, y + 30.0, &pr.file, pr.fraction, &step);
    if let Some(f) = &app.failure {
        kit::note(ui, bottom + 18.0, f, p().danger_text);
    }
    let buttons: &[(Btn, &str)] = if app.busy {
        if removing {
            &[(Btn::Disabled, "Close")]
        } else {
            &[(Btn::Ghost, "Cancel"), (Btn::Disabled, "Close")]
        }
    } else {
        &[(Btn::Primary, "Close")]
    };
    match kit::footer(ui, r, buttons) {
        Some(i) if buttons[i].1 == "Cancel" => Some(Action::Cancel),
        Some(_) => Some(Action::Close),
        None => None,
    }
}

/// Asks whether to cancel, on top of the Installing screen.
pub(super) fn cancel_question(ui: &mut Ui, r: Rect) -> Option<Action> {
    let pt = ui.painter();
    pt.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(6, 7, 10, 150));
    let card = Rect::from_center_size(r.center(), vec2(380.0, 150.0));
    paint::shadow(pt, card, 12.0, 12.0, 30.0, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 140));
    pt.rect(card, 12.0, p().bg2, Stroke::new(1.0, p().line), StrokeKind::Inside);
    theme::text(
        pt,
        card.min + vec2(20.0, 22.0),
        Align2::LEFT_TOP,
        "Cancel the installation?",
        theme::ui(600, 15.0),
        p().hi,
    );
    theme::text(
        pt,
        card.min + vec2(20.0, 50.0),
        Align2::LEFT_TOP,
        "Everything copied so far is removed again.",
        theme::ui(400, 13.0),
        p().mid,
    );
    let mut x = card.right() - 16.0;
    let mut out = None;
    for (kind, label, stop) in
        [(Btn::Danger, "Cancel installation", true), (Btn::Ghost, "Keep installing", false)]
    {
        let w = theme::text_width(ui.painter(), label, theme::ui(600, 13.0), 0.0) + 32.0;
        let b = Rect::from_min_size(pos2(x - w, card.bottom() - 16.0 - 34.0), vec2(w, 34.0));
        if kit::button(ui, b, kind, label).clicked() {
            out = Some(Action::StopInstall(stop));
        }
        x -= w + 10.0;
    }
    out
}
