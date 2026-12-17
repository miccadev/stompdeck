// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — installer screens of the uninstall
// Copyright (C) 2026 Micca Dev
//
// The Confirm and Removed screens of an uninstall. Removed turns amber and lists what is left
// when something could not be removed.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use eframe::egui::{self, Align2, Color32, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use eframe::epaint::text::{LayoutJob, TextFormat};
use stompdeck_look::brand;
use stompdeck_look::theme::{self, p};
use stompdeck_setup::paths;
use stompdeck_setup::uninstall::Outcome;

use super::{RUNNING, for_whom, result_row};
use crate::app::{Action, SetupApp};
use crate::kit::{self, Below, Btn, GAP, TOP, X0, X1, line};

/// How many items the amber Removed screen lists before it counts the rest.
const LEFT_SHOWN: usize = 4;

/// Says what the uninstall removes and keeps, and asks whether to remove the settings too.
pub(super) fn confirm(app: &mut SetupApp, ui: &mut Ui, r: Rect) -> Option<Action> {
    line(ui, X0, TOP, "Remove Stompdeck Editor", theme::display(700, 20.0), 20.0, p().hi);
    let y = TOP + 20.0 + GAP - 4.0;
    let who = for_whom(app.scope);
    line(
        ui,
        X0,
        y,
        &format!("Version {}, installed {who} in", brand::VERSION),
        theme::ui(400, 13.0),
        18.0,
        p().mid,
    );
    kit::folder_chip(ui, X0, y + 26.0, app.folder.trim());
    let y = y + 52.0 + GAP;
    let h = kit::para(
        ui,
        X0,
        X1,
        y,
        kit::job(
            "This removes the program files, the Start menu and desktop shortcuts, and the entry in Windows Settings \u{2192} Apps.",
            theme::ui(400, 13.0),
            p().mid,
        ),
        19.0,
    );
    let y = y + h + GAP;
    kit::checkbox(
        ui,
        X0,
        y,
        "Also remove my settings and log",
        Below::Help("Your settings, window layout and log in %LOCALAPPDATA%\\Stompdeck"),
        &mut app.remove_settings,
    );
    let y = y + 38.0 + GAP;
    let mut job = LayoutJob::default();
    job.append(
        "Always kept:",
        0.0,
        TextFormat { font_id: theme::ui(600, 12.0), color: p().hi, ..Default::default() },
    );
    job.append(
        " preset and bank files and backups you saved yourself. Nothing on the unit is changed \u{2014} its presets stay as they are.",
        0.0,
        TextFormat { font_id: theme::ui(400, 12.0), color: p().mid, ..Default::default() },
    );
    job.wrap.max_width = X1 - X0 - 24.0;
    for s in &mut job.sections {
        s.format.line_height = Some(17.0);
    }
    let g = ui.painter().layout_job(job);
    let boxr = Rect::from_min_max(pos2(X0, y), pos2(X1, y + 20.0 + g.size().y));
    ui.painter().rect(boxr, 10.0, p().bg2, Stroke::new(1.0, p().line_soft), StrokeKind::Inside);
    ui.painter().galley(pos2(X0 + 12.0, y + 10.0), g, p().mid);
    if app.app_running {
        kit::note(ui, boxr.bottom() + GAP, RUNNING, p().warn);
    }
    match kit::footer(ui, r, &[(Btn::Ghost, "Cancel"), (Btn::Danger, "Uninstall")]) {
        Some(0) => Some(Action::Cancel),
        Some(1) => Some(Action::Uninstall),
        _ => None,
    }
}

// ------------------------------------------------------------------ Removed

/// The last screen of an uninstall, which also covers a partial removal and nothing installed.
pub(super) fn removed(app: &mut SetupApp, ui: &mut Ui, r: Rect) -> Option<Action> {
    if app.not_installed {
        return not_installed(app, ui, r);
    }
    let outcome = app.outcome.clone().unwrap_or_default();
    if !outcome.not_removed.is_empty() {
        return removed_with_problems(app, ui, r, &outcome);
    }
    let bottom = result_row(
        ui,
        kit::success_disc,
        " has been removed",
        &format!("Version {} \u{b7} program files and shortcuts removed", brand::VERSION),
        None,
    );
    let mut y = bottom + GAP;
    let settings = app.dirs.settings_dir();
    if outcome.settings_removed {
        y = settings_removed_line(ui, y);
    } else if settings.exists() || app.preview {
        y += kit::para(
            ui,
            X0,
            X1,
            y,
            kit::job(
                "Your settings and log were kept in this folder. They are used again if you reinstall, or you can delete the folder yourself.",
                theme::ui(400, 13.0),
                p().mid,
            ),
            19.0,
        ) + GAP;
        kit::folder_chip(ui, X0, y, &settings.display().to_string());
        y += 26.0 + GAP;
    }
    unchanged_and_close(ui, r, y)
}

/// The Removed screen when there was nothing to remove, with neither an uninstall entry for the
/// scope nor an installed copy next to the program.
fn not_installed(app: &SetupApp, ui: &mut Ui, r: Rect) -> Option<Action> {
    let who = for_whom(app.scope);
    let bottom = result_row(
        ui,
        kit::warning_disc,
        " is not installed here.",
        &format!("No install {who} was found. Nothing was removed."),
        None,
    );
    unchanged_and_close(ui, r, bottom + GAP)
}

/// The amber Removed screen. It lists what could not be removed, with the reason on hover, and
/// tells the user they can delete it.
fn removed_with_problems(app: &SetupApp, ui: &mut Ui, r: Rect, outcome: &Outcome) -> Option<Action> {
    let bottom = result_row(
        ui,
        kit::warning_disc,
        " was removed, with problems",
        &format!("Version {} \u{b7} some items could not be removed", brand::VERSION),
        None,
    );
    let left = &outcome.not_removed;
    let shown = if left.len() > LEFT_SHOWN { LEFT_SHOWN - 1 } else { left.len() };
    let rows = shown + usize::from(left.len() > shown);
    let y = bottom + GAP;
    let boxr = Rect::from_min_max(pos2(X0, y), pos2(X1, y + 20.0 + rows as f32 * 18.0));
    ui.painter().rect(
        boxr,
        10.0,
        p().inset,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 176, 32, 77)),
        StrokeKind::Inside,
    );
    for (i, (path, why)) in left.iter().take(shown).enumerate() {
        let row =
            Rect::from_min_size(pos2(X0 + 12.0, y + 10.0 + i as f32 * 18.0), vec2(X1 - X0 - 24.0, 18.0));
        let text =
            ellipsize_path(ui.painter(), &path.display().to_string(), theme::mono(400, 11.5), row.width());
        theme::text(
            ui.painter(),
            pos2(row.left(), row.center().y),
            Align2::LEFT_CENTER,
            text,
            theme::mono(400, 11.5),
            p().console_text,
        );
        ui.interact(row, Id::unique(("left", i)), Sense::hover()).on_hover_text(why.as_str());
    }
    if left.len() > shown {
        let ty = y + 10.0 + shown as f32 * 18.0 + 9.0;
        let more = format!("\u{2026} and {} more", left.len() - shown);
        theme::text(
            ui.painter(),
            pos2(X0 + 12.0, ty),
            Align2::LEFT_CENTER,
            more,
            theme::ui(400, 12.0),
            p().tertiary,
        );
    }
    let mut y = boxr.bottom() + 10.0;
    line(ui, X0, y, "You can delete these yourself.", theme::ui(400, 13.0), 19.0, p().mid);
    y += 19.0 + GAP;
    let settings = app.dirs.settings_dir();
    let settings_left = left.iter().any(|(p, _)| paths::same_path(p, &settings));
    if outcome.settings_removed {
        y = settings_removed_line(ui, y);
    } else if !settings_left && (settings.exists() || app.preview) {
        let s = format!("Your settings and log were kept in {}.", settings.display());
        let s = theme::ellipsize(ui.painter(), &s, theme::ui(400, 13.0), X1 - X0);
        line(ui, X0, y, &s, theme::ui(400, 13.0), 19.0, p().mid);
        y += 19.0 + GAP;
    }
    unchanged_and_close(ui, r, y)
}

/// Says the settings were removed and returns where the next line goes.
fn settings_removed_line(ui: &Ui, y: f32) -> f32 {
    line(ui, X0, y, "Your settings and log were removed.", theme::ui(400, 13.0), 19.0, p().mid);
    y + 19.0 + GAP
}

/// The last line of every Removed screen, at `y`, and its Close button.
fn unchanged_and_close(ui: &mut Ui, r: Rect, y: f32) -> Option<Action> {
    line(
        ui,
        X0,
        y,
        "Your preset files, backups and the unit were not changed.",
        theme::ui(400, 13.0),
        19.0,
        p().mid,
    );
    kit::footer(ui, r, &[(Btn::Primary, "Close")]).map(|_| Action::Close)
}

/// Shortens `path` in the middle to fit `max_w`, so the file or key name at its end stays
/// readable.
pub(super) fn ellipsize_path(pt: &egui::Painter, path: &str, font: egui::FontId, max_w: f32) -> String {
    if theme::text_width(pt, path, font.clone(), 0.0) <= max_w {
        return path.to_owned();
    }
    let Some((head, name)) = path.rsplit_once('\\') else {
        return theme::ellipsize(pt, path, font, max_w);
    };
    let tail = format!("\\{name}");
    let room = max_w - theme::text_width(pt, &tail, font.clone(), 0.0);
    if room < theme::text_width(pt, "C:\u{2026}", font.clone(), 0.0) {
        return theme::ellipsize(pt, path, font, max_w);
    }
    theme::ellipsize(pt, head, font, room) + &tail
}
