// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — installer screens of the install
// Copyright (C) 2026 Micca Dev
//
// The screens of an install, from the Windows version check and the Repair or Uninstall choice
// through Licence and Location to Done.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use eframe::egui::{
    self, Align2, Color32, Id, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, pos2, vec2,
};
use stompdeck_look::brand::{self, app_name_job};
use stompdeck_look::theme::{self, p};
use stompdeck_look::{icon, paint};
use stompdeck_setup::paths::{self, Scope};

use super::{RUNNING, folder_field_id, for_whom, heading, result_row};
use crate::app::{Action, Choice, SetupApp};
use crate::kit::{self, AMBER_TEXT, Below, Btn, GAP, TOP, X0, X1, line};

/// The licence text shown in the box, the same as in the app's About window.
const LICENCES: &str = include_str!("../../../../assets/licenses/ABOUT-LICENSES.txt");
const NO_WARRANTY: &str = "Stompdeck Editor is provided as is, without any warranty, to the extent permitted by law. You use it at your own risk.";
const FILE_TYPES: &str = "Open .rp360p and .rp360b files with Stompdeck Editor";
/// Wrench and bin icons of the Repair and Uninstall cards, as SVG paths on a 24-unit grid.
const WRENCH: &str = "M14.7 6.3a4 4 0 0 0 5 5l-8.4 8.4a2 2 0 0 1-2.8-2.8l8.4-8.4M14.7 6.3 17 4l3 3-2.3 2.3";
const BIN: &str = "M4 7h16M10 11v6M14 11v6M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V4h6v3";
/// Ring of an unselected scope card's radio mark.
const RADIO_OFF: Color32 = Color32::from_rgb(0x4A, 0x50, 0x5C);

/// Shown on Windows older than 11. Names the version found and offers only Close.
pub(super) fn unsupported(app: &mut SetupApp, ui: &mut Ui, r: Rect) -> Option<Action> {
    let found = app.old_windows.map(|v| v.found()).unwrap_or_default();
    let bottom = result_row(ui, kit::warning_disc, " needs Windows 11 or newer.", &found, None);
    kit::para(
        ui,
        X0,
        X1,
        bottom + GAP,
        kit::job(
            "Nothing was installed. Stompdeck Editor supports Windows 11 (build 22000) and newer.",
            theme::ui(400, 13.0),
            p().mid,
        ),
        19.0,
    );
    kit::footer(ui, r, &[(Btn::Primary, "Close")]).map(|_| Action::Close)
}

// ------------------------------------------------------------------ Repair or Uninstall

/// Offers Repair or Uninstall when the same or a newer version is already installed.
pub(super) fn already_installed(app: &mut SetupApp, ui: &mut Ui, r: Rect) -> Option<Action> {
    let (version, scope) =
        app.existing.as_ref().map_or((brand::VERSION, app.scope), |e| (e.version.as_str(), e.scope));
    let who = for_whom(scope);
    line(ui, X0, TOP, "Stompdeck Editor is already installed", theme::display(700, 20.0), 20.0, p().hi);
    let y = TOP + 20.0 + GAP - 4.0;
    line(
        ui,
        X0,
        y,
        &format!("Version {version}, {who}. Choose what to do:"),
        theme::ui(400, 13.0),
        18.0,
        p().mid,
    );
    let mut y = y + 18.0 + GAP;
    let repair = format!(
        "Reinstall version {} over the existing files. Settings, presets and backups are kept.",
        brand::VERSION
    );
    let cards = [
        (Choice::Repair, "Repair", repair.as_str(), WRENCH),
        (
            Choice::Uninstall,
            "Uninstall",
            "Remove Stompdeck Editor from this computer. The next screen asks about your settings.",
            BIN,
        ),
    ];
    for (i, (choice, title, help, icon_path)) in cards.into_iter().enumerate() {
        y += choice_card(app, ui, y, i, choice, title, help, icon_path) + GAP;
    }
    if app.app_running {
        y += running_line(ui, y) + GAP;
    }
    if let Some(n) = app.note.clone().or_else(|| app.carried.problem.clone()) {
        kit::note(ui, y, &n, p().danger_text);
    }
    match kit::footer(ui, r, &[(Btn::Ghost, "Cancel"), (Btn::Primary, "Next")]) {
        Some(0) => Some(Action::Cancel),
        Some(1) => Some(Action::Next),
        _ => None,
    }
}

/// One option card with a radio mark, an icon tile, a title and a wrapped help line. A click
/// anywhere on it selects. Returns its height.
#[allow(clippy::too_many_arguments)] // one call per card, every argument differs
fn choice_card(
    app: &mut SetupApp,
    ui: &mut Ui,
    top: f32,
    index: usize,
    choice: Choice,
    title: &str,
    help: &str,
    icon_path: &'static str,
) -> f32 {
    let text_x = X0 + 16.0 + 18.0 + 14.0 + 34.0 + 14.0;
    let mut job = kit::job(help, theme::ui(400, 12.0), p().tertiary);
    job.wrap.max_width = X1 - 16.0 - text_x;
    job.sections[0].format.line_height = Some(16.0);
    let g = ui.painter().layout_job(job);
    let text_h = 16.8 + 4.0 + g.size().y;
    let h = 14.0 * 2.0 + text_h.max(34.0);
    let rect = Rect::from_min_max(pos2(X0, top), pos2(X1, top + h));
    let cy = rect.center().y;
    let radio = kit::Radio { centre: pos2(X0 + 16.0 + 9.0, cy), ring_r: 8.25, dot_r: 4.5, off: p().lo };
    let id = Id::unique(("choice", index));
    if kit::radio_card(ui, rect, id, title, app.choice == choice, 15, radio).clicked() {
        app.choice = choice;
    }
    let pt = ui.painter();
    let tile = Rect::from_min_size(pos2(X0 + 16.0 + 18.0 + 14.0, cy - 17.0), vec2(34.0, 34.0));
    pt.rect(tile, 9.0, p().bg2, Stroke::new(1.0, p().line), StrokeKind::Inside);
    icon::paint_path(
        pt,
        icon_path,
        Rect::from_center_size(tile.center(), vec2(16.0, 16.0)),
        p().console_text,
        2.0 * 16.0 / 24.0,
    );
    let ty = cy - text_h / 2.0;
    line(ui, text_x, ty, title, theme::ui(600, 14.0), 16.8, p().hi);
    ui.painter().galley(pos2(text_x, ty + 16.8 + 4.0), g, p().tertiary);
    h
}

/// The running-app note in a quiet box with an amber dot. Returns its height.
fn running_line(ui: &Ui, top: f32) -> f32 {
    let rect = Rect::from_min_max(pos2(X0, top), pos2(X1, top + 32.0));
    let pt = ui.painter();
    pt.rect(rect, 8.0, p().bg2, Stroke::new(1.0, p().line_soft), StrokeKind::Inside);
    let dot = pos2(X0 + 12.0 + 3.5, rect.center().y);
    let running = p().warn_running;
    paint::glow(pt, dot, 3.5, kit::with_alpha(running, 140), 6.0);
    pt.circle_filled(dot, 3.5, running);
    line(ui, X0 + 12.0 + 7.0 + 8.0, top + 8.0, RUNNING, theme::ui(400, 12.0), 16.0, p().mid);
    32.0
}

// ------------------------------------------------------------------ Licence

/// The licence text, the no-warranty box and the checkbox to agree.
pub(super) fn licence(app: &mut SetupApp, ui: &mut Ui, r: Rect) -> Option<Action> {
    let pt = ui.painter().clone();
    // The app mark beside the name and tagline, in a row 44.5 points tall.
    brand::paint_app_mark(&pt, Rect::from_min_size(pos2(X0, TOP + 2.25), vec2(40.0, 40.0)));
    let name = pt.layout_job(app_name_job(26.0, -0.26));
    pt.galley(pos2(X0 + 54.0, TOP + (26.0 - name.size().y) / 2.0), name, p().hi);
    line(ui, X0 + 54.0, TOP + 32.0, brand::TAGLINE, theme::ui(400, 12.5), 12.5, p().mid);
    // Chips and the source link.
    let y = TOP + 44.5 + GAP;
    let mut x = chip(
        ui,
        X0,
        y,
        "OPEN SOURCE",
        theme::ui(700, 10.0),
        0.12,
        p().signal,
        Color32::from_rgba_unmultiplied(63, 216, 255, 25),
        Color32::from_rgba_unmultiplied(63, 216, 255, 89),
    );
    x = chip(
        ui,
        x + 8.0,
        y,
        "GPL-3.0-or-later",
        theme::mono(500, 11.0),
        0.0,
        p().console_text,
        p().bg2,
        p().line,
    );
    let lead = line(ui, x + 8.0, y + 4.75, "Source code: ", theme::ui(400, 12.5), 12.5, p().mid);
    link(ui, lead.right(), y + 4.75, brand::REPO_URL.trim_start_matches("https://"), brand::REPO_URL);
    // The licences box.
    let y = y + 22.0 + GAP;
    let boxr = Rect::from_min_max(pos2(X0, y), pos2(X1, y + 118.0));
    pt.rect(boxr, 10.0, p().inset, Stroke::new(1.0, p().line), StrokeKind::Inside);
    let inner = boxr.shrink2(vec2(12.0, 10.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).id_salt("licences"));
    ScrollArea::both().id_salt("licences_scroll").auto_shrink([false, false]).show(&mut child, |ui| {
        let text = egui::RichText::new(LICENCES)
            .font(theme::mono(400, 11.0))
            .color(p().console_text)
            .line_height(Some(16.5));
        ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend).selectable(true));
    });
    let bottom = warranty_note(&pt, y + 118.0 + GAP);
    let y = bottom + GAP;
    kit::checkbox(ui, X0, y, "I agree to the licence terms", Below::None, &mut app.agree);
    let next = if app.agree { Btn::Primary } else { Btn::Disabled };
    match kit::footer(ui, r, &[(Btn::Ghost, "Cancel"), (next, "Next")]) {
        Some(0) => Some(Action::Cancel),
        Some(1) => Some(Action::Next),
        _ => None,
    }
}

/// Paints the amber no-warranty box from `y` and returns its bottom.
fn warranty_note(pt: &egui::Painter, y: f32) -> f32 {
    let label_w = theme::text_width(pt, "NO WARRANTY", theme::ui(700, 10.0), 0.12) + 1.2;
    let text_x = X0 + 12.0 + label_w + 10.0;
    let mut job = kit::job(NO_WARRANTY, theme::ui(400, 12.0), AMBER_TEXT);
    job.wrap.max_width = X1 - 12.0 - text_x;
    for s in &mut job.sections {
        s.format.line_height = Some(16.0);
    }
    let g = pt.layout_job(job);
    let warn = Rect::from_min_max(pos2(X0, y), pos2(X1, y + 18.0 + g.size().y));
    pt.rect(
        warn,
        10.0,
        Color32::from_rgba_unmultiplied(255, 176, 32, 20),
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 176, 32, 77)),
        StrokeKind::Inside,
    );
    theme::css_text(
        pt,
        X0 + 12.0,
        X1,
        y + 9.0,
        theme::CssAlign::Left,
        "NO WARRANTY",
        theme::ui(700, 10.0),
        16.0,
        0.12,
        p().warn,
        None,
    );
    pt.galley(pos2(text_x, y + 9.0), g, AMBER_TEXT);
    warn.bottom()
}

/// A small labelled chip. Returns its right edge.
#[allow(clippy::too_many_arguments)] // the two chips differ in every style argument
fn chip(
    ui: &Ui,
    x: f32,
    top: f32,
    s: &str,
    font: egui::FontId,
    ls_em: f32,
    color: Color32,
    fill: Color32,
    ring: Color32,
) -> f32 {
    let pt = ui.painter();
    let w = theme::text_width(pt, s, font.clone(), ls_em) + ls_em * font.size + 16.0;
    let r = Rect::from_min_size(pos2(x, top), vec2(w, 22.0));
    pt.rect(r, 6.0, fill, Stroke::new(1.0, ring), StrokeKind::Inside);
    theme::css_text(
        pt,
        r.left() + 8.0,
        r.right(),
        top,
        theme::CssAlign::Left,
        s,
        font,
        22.0,
        ls_em,
        color,
        None,
    );
    r.right()
}

/// An underlined link that opens `url` in the browser.
fn link(ui: &mut Ui, x: f32, top: f32, s: &str, url: &str) {
    let rect = line(ui, x, top, s, theme::ui(400, 12.5), 12.5, p().signal);
    ui.painter().hline(rect.left()..=rect.right(), rect.bottom() + 2.0, Stroke::new(1.0, p().signal));
    let resp = ui.interact(rect.expand(2.0), Id::unique(("link", url)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, s));
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        stompdeck_setup::win::open_url(url);
    }
}

// ------------------------------------------------------------------ Location

/// Lets the user choose who the app is for, the folder, shortcuts and file types.
pub(super) fn location(app: &mut SetupApp, ui: &mut Ui, r: Rect) -> Option<Action> {
    let y = heading(ui, "Where to install", Some("Choose who can use Stompdeck Editor on this computer."));
    let y = scope_cards(app, ui, y) + GAP;
    let (y, browse) = folder_row(app, ui, y);
    options_and_notes(app, ui, y + GAP);
    let install = if app.carried.files.is_some() { Btn::Primary } else { Btn::Disabled };
    match kit::footer(ui, r, &[(Btn::Ghost, "Cancel"), (Btn::Ghost, "Back"), (install, "Install")]) {
        Some(0) => Some(Action::Cancel),
        Some(1) => Some(Action::Back),
        Some(2) => Some(Action::Install),
        _ => browse.then_some(Action::Browse),
    }
}

/// The "Only for me" and "For all users" cards from `y`. Returns their bottom.
fn scope_cards(app: &mut SetupApp, ui: &mut Ui, y: f32) -> f32 {
    let card_w = (X1 - X0 - 12.0) / 2.0;
    let all_users_dir = app.dirs.default_dir(Scope::AllUsers).display().to_string();
    let cards = [
        (
            Scope::User,
            "Only for me",
            r"%LOCALAPPDATA%\Programs\Stompdeck Editor".to_owned(),
            "No administrator rights needed.",
            false,
        ),
        (Scope::AllUsers, "For all users", all_users_dir, "Windows will ask for permission.", true),
    ];
    let text_w = card_w - 28.0 - 26.0;
    let path_jobs: Vec<_> = cards
        .iter()
        .map(|c| {
            let mut j = kit::job(&c.2, theme::mono(400, 11.0), p().mid);
            j.wrap.max_width = text_w;
            j.sections[0].format.line_height = Some(15.0);
            ui.painter().layout_job(j)
        })
        .collect();
    let card_h =
        12.0 + 18.0 + 4.0 + path_jobs.iter().map(|g| g.size().y).fold(15.0, f32::max) + 4.0 + 16.0 + 12.0;
    for (i, (scope, title, _, help, admin)) in cards.iter().enumerate() {
        let x = X0 + i as f32 * (card_w + 12.0);
        let rect = Rect::from_min_size(pos2(x, y), vec2(card_w, card_h));
        let centre = pos2(x + 14.0 + 8.0, y + 12.0 + 2.0 + 8.0);
        let radio = kit::Radio { centre, ring_r: 7.25, dot_r: 4.0, off: RADIO_OFF };
        let id = Id::unique(("scope", i));
        if kit::radio_card(ui, rect, id, title, app.scope == *scope, 18, radio).clicked() {
            app.set_scope(*scope);
        }
        let tx = x + 14.0 + 16.0 + 10.0;
        let t = line(ui, tx, y + 12.0, title, theme::ui(600, 13.5), 18.0, p().hi);
        if *admin {
            let ax = t.right() + 8.0;
            icon::paint_path(
                ui.painter(),
                kit::SHIELD,
                Rect::from_center_size(pos2(ax + 7.0, y + 21.0), vec2(14.0, 14.0)),
                p().warn,
                2.0 * 14.0 / 24.0,
            );
            line(ui, ax + 18.0, y + 15.5, "Administrator", theme::ui(600, 11.0), 11.0, p().warn);
        }
        let g = path_jobs[i].clone();
        let gh = g.size().y;
        ui.painter().galley(pos2(tx, y + 12.0 + 18.0 + 4.0), g, p().mid);
        line(ui, tx, y + 12.0 + 18.0 + 4.0 + gh + 4.0, help, theme::ui(400, 12.0), 16.0, p().tertiary);
    }
    y + card_h
}

/// The folder label and the space needed, then the folder field and its Browse button. Returns
/// the bottom of the field and whether Browse was clicked.
fn folder_row(app: &mut SetupApp, ui: &mut Ui, y: f32) -> (f32, bool) {
    theme::css_text(
        ui.painter(),
        X0,
        X1,
        y,
        theme::CssAlign::Left,
        "FOLDER",
        theme::ui(600, 11.0),
        11.0,
        0.1,
        p().tertiary,
        None,
    );
    let fy = y + 11.0 + 6.0;
    let browse_w = theme::text_width(ui.painter(), "Browse\u{2026}", theme::ui(600, 13.0), 0.0) + 32.0;
    let field = Rect::from_min_max(pos2(X0, fy), pos2(X1 - browse_w - 8.0, fy + 34.0));
    ui.painter().rect(field, 8.0, p().inset, Stroke::new(1.0, p().line), StrokeKind::Inside);
    let mut child =
        ui.new_child(egui::UiBuilder::new().max_rect(field.shrink2(vec2(12.0, 8.0))).id_salt("folder"));
    let edit = TextEdit::singleline(&mut app.folder)
        .id(folder_field_id())
        .font(theme::mono(400, 12.0))
        .text_color(kit::TEXT)
        .frame(egui::Frame::NONE)
        .desired_width(field.width() - 24.0);
    if child.add(edit).changed() {
        app.folder_typed();
    }
    let browse = Rect::from_min_size(pos2(X1 - browse_w, fy), vec2(browse_w, 34.0));
    let browse = kit::button(ui, browse, Btn::Ghost, "Browse\u{2026}").clicked();
    // The space needed sits at the right end of the label row.
    let space = match &app.free {
        Some((drive, free)) => format!(
            "Needs about {} \u{b7} {} free on {drive}",
            paths::megabytes(app.carried.size),
            paths::free_space(*free)
        ),
        None => format!("Needs about {}", paths::megabytes(app.carried.size)),
    };
    theme::text(ui.painter(), pos2(X1, y + 5.5), Align2::RIGHT_CENTER, space, theme::ui(400, 12.0), p().lo);
    (fy + 34.0, browse)
}

/// The shortcut and file-type checkboxes, then any note on why Install cannot go on, an update in
/// place or a running app.
fn options_and_notes(app: &mut SetupApp, ui: &mut Ui, y: f32) {
    kit::checkbox(ui, X0, y, "Start menu shortcut", Below::None, &mut app.start_menu);
    let w = 28.0 + theme::text_width(ui.painter(), "Start menu shortcut", theme::ui(500, 13.5), 0.0) + 24.0;
    kit::checkbox(ui, X0 + w, y, "Desktop shortcut", Below::None, &mut app.desktop);
    let y = y + 20.0 + 10.0;
    kit::checkbox(ui, X0, y, FILE_TYPES, Below::None, &mut app.file_types);
    let mut ny = y + 20.0 + 12.0;
    let problem = app
        .folder_problem()
        .map(str::to_owned)
        .or_else(|| app.note.clone())
        .or_else(|| app.carried.problem.clone());
    if let Some(n) = problem {
        ny += kit::note(ui, ny, &n, p().danger_text) + 4.0;
    } else if let Some(e) = &app.existing
        && paths::same_path(&e.dir, std::path::Path::new(app.folder.trim()))
    {
        let s =
            format!("Version {} is installed here and will be updated. Your settings are kept.", e.version);
        ny += kit::note(ui, ny, &s, p().mid) + 4.0;
    }
    if app.app_running {
        kit::note(ui, ny, RUNNING, p().warn);
    }
}

/// The Done screen, with choices to open the app, visit the repository and check for updates.
pub(super) fn done(app: &mut SetupApp, ui: &mut Ui, r: Rect) -> Option<Action> {
    let who = match app.installed_scope {
        Scope::User => format!("{} only", for_whom(Scope::User)),
        Scope::AllUsers => for_whom(Scope::AllUsers).to_owned(),
    };
    let dir = app.installed_dir.display().to_string();
    let bottom = result_row(
        ui,
        kit::success_disc,
        " is installed",
        &format!("Version {} \u{b7} {who}", brand::VERSION),
        Some(&dir),
    );
    let y = bottom + GAP;
    line(
        ui,
        X0,
        y,
        "You can uninstall it any time from Windows Settings \u{2192} Apps.",
        theme::ui(400, 13.0),
        19.0,
        p().mid,
    );
    let mut y = y + 19.0 + GAP + 6.0;
    y += kit::checkbox(ui, X0, y, "Open Stompdeck Editor", Below::None, &mut app.open_app) + 12.0;
    let repo = brand::REPO_URL.trim_start_matches("https://");
    y += kit::checkbox(ui, X0, y, "Visit the repository on GitHub", Below::Link(repo), &mut app.visit_repo)
        + 12.0;
    kit::checkbox(
        ui,
        X0,
        y,
        "Check for updates when the app starts",
        Below::Help("Asks GitHub for the latest version. You download updates yourself."),
        &mut app.check_updates,
    );
    kit::footer(ui, r, &[(Btn::Primary, "Close")]).map(|_| Action::Close)
}
