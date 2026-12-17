// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — update check on screen
// Copyright (C) 2026 Micca Dev
//
// The update pill in the title bar, the update window with the release notes and the update rows
// in the settings. Also starts the check once at start-up.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The check itself lives in `crate::update`. All the app ever does with a result is open the
//! release page. It never downloads anything.

use std::sync::Arc;
use std::time::Duration;

use eframe::egui::text::CCursor;
use eframe::egui::{
    self, Align2, Color32, Context, CursorIcon, Frame, Id, Margin, Modal, OpenUrl, Rect, Response,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};

use crate::app::{Dialog, Dir, EditorApp};
use crate::panels::about::first_baseline;
use crate::panels::settings::{row_rich, wrapped};
use crate::theme::{self, p};
use crate::update::{self, Repo, StatusLine, Updates, Version};
use crate::widgets::colours::{LIGHT_TEXT, SECONDARY_RING, SIGNAL_CYAN};
use crate::widgets::tooltip::TipExt;
use crate::widgets::{controls, icon};

/// Glyphs used here, as SVG path data on the 24-unit icon grid.
const ARROW_UP: &str = "M12 19V5M6 11l6-6 6 6";
const REFRESH: &str = "M20 12a8 8 0 1 1-2.34-5.66M20 4v4.5h-4.5";
const EXTERNAL: &str = "M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5";
const TICK: &str = "M5 12.5l4.5 4.5L19 7.5";

/// Colour used only here.
const CYAN_TEXT: Color32 = Color32::from_rgb(0x9B, 0xE9, 0xFF);

/// The signal cyan at `alpha`.
fn cyan(alpha: f32) -> Color32 {
    let c = SIGNAL_CYAN;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (alpha * 255.0).round() as u8)
}

/// Height of the title bar pill.
pub const PILL_H: f32 = 28.0;
/// Width of the update window.
pub const WINDOW_W: f32 = 460.0;
const PAD: f32 = 22.0;
const PAD_BOTTOM: f32 = 18.0;
/// Width inside the padding.
pub const CONTENT_W: f32 = WINDOW_W - 2.0 * PAD;
/// Height of the window's header.
const HEADER_H: f32 = 36.5;
/// Height of the release notes box.
pub const NOTES_H: f32 = 118.0;
/// Height of the window's buttons.
pub const BTN_H: f32 = 32.0;
/// Height of the Check now button in the settings.
pub const CHECK_BTN_H: f32 = 30.0;
/// Size of the checkbox.
pub const CHECKBOX: f32 = 18.0;

/// How to install a newer version, under the release notes.
pub const HELP: &str =
    "Download the installer from the release page and run it. Your settings, presets and backups are kept.";
const START_HELP: &str = "Asks GitHub once when the app starts. Nothing is downloaded or installed.";
/// The status line's link. No-break spaces keep it on one line.
const LINK: &str = "Open\u{a0}download\u{a0}page\u{a0}\u{2197}";

/// Id of the release notes box, which the layout tests read back.
pub fn notes_box_id() -> Id {
    Id::unique("update_notes_box")
}
/// Id of the title bar update pill, which the layout tests read back.
pub fn pill_id() -> Id {
    Id::unique("update_pill")
}

/// The app's update check, which asks for the latest release of `REPO_URL`. It sends no request
/// while the repository is a placeholder. Tests never read the environment or reach the network.
pub fn session_updates() -> Updates {
    let repo = Repo::from_url(crate::REPO_URL);
    let (debug_override, fetch): (Option<String>, Arc<dyn update::Fetch>) = if cfg!(test) {
        (None, Arc::new(update::NoNetwork))
    } else {
        (update::debug_override(), Arc::new(update::NativeFetch))
    };
    Updates::new(update::endpoint(crate::REPO_IS_PLACEHOLDER, repo.as_ref(), debug_override), repo, fetch)
}

impl EditorApp {
    /// Runs once per frame. Takes the result of a finished check, and starts the check at start-up
    /// once the splash has closed and the app has run for [`update::START_DELAY_S`].
    pub fn update_tick(&mut self, ctx: &Context) {
        if let Some(done) = self.updates.poll(update::local_now) {
            let (dir, line) = update::log_line(&done);
            self.log(dir, line);
        }
        if self.updates.start_done || self.preview().ppp.is_some() {
            return;
        }
        if !self.check_updates_at_start {
            self.updates.start_done = true;
            return;
        }
        if self.splash.is_some() {
            return;
        }
        if !self.updates.available() {
            // No request is ever made while the repository is unpublished, so stop waiting.
            self.updates.start_done = true;
            self.log(Dir::Info, "update check at start: not possible, the repository is not published");
            return;
        }
        let wait = update::START_DELAY_S - self.now();
        if wait > 0.0 {
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
            return;
        }
        self.updates.start_done = true;
        self.updates.start(false, Some(ctx));
    }

    /// Draws the title bar pill when a version newer than this one and the skipped one exists.
    pub fn update_pill(&mut self, ui: &mut Ui) {
        let Some(v) = self.updates.pill_version(self.skipped_version.as_deref()) else { return };
        if pill(ui, &v).clicked() {
            self.dialog = Some(Dialog::Update);
        }
    }

    /// Draws the update window and returns true when it should close. Esc, the close button and a
    /// click beside the window all mean Later.
    pub fn update_window(&mut self, ctx: &Context) -> bool {
        let Some(rel) = self.updates.release().cloned() else {
            // Nothing to show yet. Stay open only while a check runs, for a screenshot that waits
            // for it.
            return !self.updates.checking();
        };
        let t = p();
        let frame = Frame::new()
            .fill(t.bg1)
            .corner_radius(14)
            // The padding counts from the outer edge of the ring. egui draws the stroke outside
            // the margin, so the margin is one point less.
            .inner_margin(Margin {
                left: PAD as i8 - 1,
                right: PAD as i8 - 1,
                top: PAD as i8 - 1,
                bottom: PAD_BOTTOM as i8 - 1,
            })
            .stroke(Stroke::new(1.0, t.line))
            .shadow(egui::Shadow {
                offset: [0, 24],
                blur: 60,
                spread: 0,
                color: Color32::from_black_alpha(153),
            });
        let mut choice = None;
        let modal = Modal::new(Id::unique("dlg_update"))
            .backdrop_color(crate::overlays::BACKDROP)
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(CONTENT_W);
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                if header(ui, &rel) {
                    choice = Some(Choice::Later);
                }
                ui.add_space(16.0);
                let (r, _) = ui.allocate_exact_size(vec2(CONTENT_W, 10.0), Sense::hover());
                theme::text_sp(
                    ui.painter(),
                    r.left_top(),
                    Align2::LEFT_TOP,
                    "RELEASE NOTES",
                    theme::ui(700, 10.0),
                    t.tertiary,
                    0.14,
                );
                ui.add_space(8.0);
                notes_box(ui, &rel.notes);
                ui.add_space(12.0);
                let g = wrapped(ui.painter(), &[(HELP, theme::ui(400, 12.5), t.mid)], CONTENT_W, 18.0);
                let (r, _) = ui.allocate_exact_size(vec2(CONTENT_W, g.size().y), Sense::hover());
                ui.painter().galley(r.min, g, t.mid);
                ui.add_space(18.0);
                let (r, _) = ui.allocate_exact_size(vec2(CONTENT_W, BTN_H), Sense::hover());
                let open_w = button_width(ui, "Open download page", Some(12.0));
                let open = Rect::from_min_size(pos2(r.right() - open_w, r.top()), vec2(open_w, BTN_H));
                let later_w = button_width(ui, "Later", None);
                let later =
                    Rect::from_min_size(pos2(open.left() - 8.0 - later_w, r.top()), vec2(later_w, BTN_H));
                let skip =
                    Rect::from_min_size(r.min, vec2(button_width(ui, "Skip this version", None), BTN_H));
                if button(ui, skip, Btn::Ghost, None, "Skip this version").clicked() {
                    choice = Some(Choice::Skip);
                }
                if button(ui, later, Btn::Secondary, None, "Later").clicked() {
                    choice = Some(Choice::Later);
                }
                if button(ui, open, Btn::Primary, Some((EXTERNAL, 12.0, 2.2)), "Open download page").clicked()
                {
                    choice = Some(Choice::Open);
                }
            });
        match choice {
            Some(Choice::Skip) => self.skipped_version = Some(rel.version.to_string()),
            Some(Choice::Open) => ctx.open_url(OpenUrl::new_tab(&rel.url)),
            _ => {}
        }
        choice.is_some() || modal.should_close()
    }

    /// The update rows at the end of the App section in the settings.
    pub(crate) fn settings_update_rows(&mut self, ui: &mut Ui) {
        let t = p();
        let cr = row_rich(
            ui,
            "Check for updates at start",
            &[(START_HELP, theme::ui(400, 12.0), t.mid)],
            CHECKBOX,
            CHECKBOX,
            true,
            false,
        )
        .0;
        if checkbox(
            ui,
            cr,
            Id::unique("check_updates_at_start"),
            self.check_updates_at_start,
            "Check for updates at start",
        )
        .clicked()
        {
            self.check_updates_at_start = !self.check_updates_at_start;
            self.update_pref = Some(self.check_updates_at_start);
        }

        let label = if self.updates.checking() { "Checking\u{2026}" } else { "Check now" };
        let bw = button_width(ui, label, Some(13.0));
        let line = update::status_line(&self.updates, update::local_now());
        let first;
        let second;
        let sections: Vec<(&str, egui::FontId, Color32)> = match &line {
            StatusLine::Plain(s) => vec![(s.as_str(), theme::ui(400, 12.0), t.mid)],
            StatusLine::Warn(s) => vec![(s.as_str(), theme::ui(400, 12.0), p().warn_running)],
            StatusLine::Available { version, current } => {
                first = format!("Version {version} is available");
                second = format!(" \u{b7} you have {current} \u{b7} ");
                vec![
                    (first.as_str(), theme::ui(600, 12.0), t.signal),
                    (second.as_str(), theme::ui(400, 12.0), t.mid),
                    (LINK, theme::ui(400, 12.0), t.signal),
                ]
            }
        };
        // This is the last row of the sheet, so it has no line under it.
        let (cr, help) = row_rich(ui, "Updates", &sections, bw, CHECK_BTN_H, false, false);
        // The link at the end of the "available" line.
        if let (Some(rel), Some((at, g))) = (self.updates.release().cloned(), help)
            && matches!(line, StatusLine::Available { .. })
        {
            let start: usize = sections[..2].iter().map(|s| s.0.chars().count()).sum();
            let end = start + LINK.chars().count();
            let (a, b) = (g.pos_from_cursor(CCursor::new(start)), g.pos_from_cursor(CCursor::new(end)));
            let rect = Rect::from_min_max(a.min, b.max).translate(at.to_vec2());
            let base = rect.top() + first_baseline(&g, 12.0) + 3.0;
            ui.painter().hline(rect.x_range(), base, Stroke::new(1.0, t.signal));
            let resp = ui.interact(rect, Id::unique("update_link"), Sense::click());
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Link, true, "Open download page \u{2197}")
            });
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                ui.ctx().open_url(OpenUrl::new_tab(&rel.url));
            }
        }
        let kind = if self.updates.can_check() { Btn::Secondary } else { Btn::Disabled };
        let btn = Rect::from_min_size(cr.min, vec2(bw, CHECK_BTN_H));
        if button(ui, btn, kind, Some((REFRESH, 13.0, 2.2)), label).clicked() {
            self.updates.start(true, Some(ui.ctx()));
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Choice {
    Skip,
    Later,
    Open,
}

/// The title bar pill. Its tooltip names the version.
fn pill(ui: &mut Ui, v: &Version) -> Response {
    let text = format!("Update {v}");
    let font = theme::ui(600, 12.5);
    let tw = theme::text_width(ui.painter(), &text, font.clone(), 0.0);
    let (rect, _) = ui.allocate_exact_size(vec2(12.0 + 13.0 + 7.0 + tw + 12.0, PILL_H), Sense::hover());
    let resp = ui.interact(rect, pill_id(), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &text));
    let pt = ui.painter();
    let r = PILL_H / 2.0;
    pt.rect_filled(rect, r, cyan(if resp.hovered() { 0.16 } else { 0.1 }));
    pt.rect_stroke(rect, r, Stroke::new(1.0, cyan(0.4)), StrokeKind::Inside);
    let ir = Rect::from_center_size(pos2(rect.left() + 12.0 + 6.5, rect.center().y), vec2(13.0, 13.0));
    icon::paint_path(pt, ARROW_UP, ir, CYAN_TEXT, 2.4 * 13.0 / 24.0);
    theme::text(pt, pos2(ir.right() + 7.0, rect.center().y), Align2::LEFT_CENTER, &text, font, CYAN_TEXT);
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .tip(format!("{} {v} is available \u{2014} click for details", crate::APP_NAME))
}

/// Draws the window header. Returns true when its close button was clicked.
fn header(ui: &mut Ui, rel: &update::Release) -> bool {
    let t = p();
    let (r, _) = ui.allocate_exact_size(vec2(CONTENT_W, HEADER_H), Sense::hover());
    let pt = ui.painter();
    let tile = Rect::from_min_size(pos2(r.left(), r.center().y - 18.0), vec2(36.0, 36.0));
    pt.rect_filled(tile, 10.0, cyan(0.1));
    pt.rect_stroke(tile, 10.0, Stroke::new(1.0, cyan(0.35)), StrokeKind::Inside);
    icon::paint_path(pt, ARROW_UP, Rect::from_center_size(tile.center(), vec2(13.0, 13.0)), t.signal, 1.3);
    let x = tile.right() + 12.0;
    let close = Rect::from_min_size(pos2(r.right() - 28.0, r.top()), vec2(28.0, 28.0));
    theme::css_text(
        pt,
        x,
        close.left(),
        r.top(),
        theme::CssAlign::Left,
        "Update available",
        theme::display(700, 18.0),
        18.0,
        0.0,
        t.hi,
        None,
    );
    let mut sub = format!("Version {}", rel.version);
    if let Some(d) = &rel.released {
        sub.push_str(&format!(" \u{b7} released {d}"));
    }
    sub.push_str(&format!(" \u{b7} you have {}", Version::current()));
    theme::css_text(
        pt,
        x,
        close.left(),
        r.top() + 18.0 + 6.0,
        theme::CssAlign::Left,
        &sub,
        theme::ui(400, 12.5),
        12.5,
        0.0,
        t.mid,
        None,
    );
    let resp = ui.interact(close, Id::unique("update_close"), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close"));
    if resp.hovered() {
        ui.painter().rect_filled(close, 8.0, t.bg3);
    }
    theme::text(ui.painter(), close.center(), Align2::CENTER_CENTER, "\u{d7}", theme::ui(400, 16.0), t.mid);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// The release notes, wrapped, scrolling when they are longer than the box.
fn notes_box(ui: &mut Ui, notes: &str) {
    let t = p();
    let (boxr, _) = ui.allocate_exact_size(vec2(CONTENT_W, NOTES_H), Sense::hover());
    ui.interact(boxr, notes_box_id(), Sense::hover());
    ui.painter().rect_filled(boxr, 10.0, t.inset);
    let text = if notes.trim().is_empty() { "No release notes." } else { notes };
    let inner = boxr.shrink(1.0);
    ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
        ui.set_clip_rect(inner);
        ScrollArea::vertical().id_salt("update_notes_scroll").auto_shrink([false, false]).show(ui, |ui| {
            Frame::NONE.inner_margin(Margin { left: 11, right: 11, top: 9, bottom: 9 }).show(ui, |ui| {
                let g = wrapped(
                    ui.painter(),
                    &[(text, theme::mono(400, 12.0), t.console_text)],
                    CONTENT_W - 24.0,
                    18.0,
                );
                let (r, _) = ui.allocate_exact_size(vec2(CONTENT_W - 24.0, g.size().y), Sense::hover());
                ui.painter().galley(r.min, g, t.console_text);
            });
        });
    });
    ui.painter().rect_stroke(boxr, 10.0, Stroke::new(1.0, t.line_soft), StrokeKind::Inside);
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Btn {
    /// Text only, for Skip this version.
    Ghost,
    /// Faint fill and ring, for Later and Check now.
    Secondary,
    Primary,
    /// Check now while checking or unavailable.
    Disabled,
}

/// Width of a button with `label` and an optional icon of the given size.
fn button_width(ui: &Ui, label: &str, icon: Option<f32>) -> f32 {
    let tw = theme::text_width(ui.painter(), label, theme::ui(600, 12.5), 0.0);
    14.0 * 2.0 + tw + icon.map_or(0.0, |s| s + 7.0)
}

/// Draws a button in `rect`. `glyph` holds an icon path, its size and its stroke width on the
/// 24-unit grid.
fn button(
    ui: &mut Ui,
    rect: Rect,
    kind: Btn,
    glyph: Option<(&'static str, f32, f32)>,
    label: &str,
) -> Response {
    let t = p();
    let enabled = kind != Btn::Disabled;
    let resp = ui.interact(
        rect,
        Id::unique(("update_btn", label)),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let (hovered, pressed) = (enabled && resp.hovered(), enabled && resp.is_pointer_button_down_on());
    let pt = ui.painter();
    let text_col = match kind {
        Btn::Primary => {
            pt.rect_filled(rect, 8.0, controls::button_fill(t.accent, hovered, pressed));
            t.on_accent
        }
        Btn::Secondary => {
            pt.rect_filled(
                rect,
                8.0,
                if hovered { t.bg3 } else { Color32::from_rgba_unmultiplied(255, 255, 255, 10) },
            );
            pt.rect_stroke(rect, 8.0, Stroke::new(1.0, SECONDARY_RING), StrokeKind::Inside);
            LIGHT_TEXT
        }
        Btn::Ghost => {
            if hovered {
                pt.rect_filled(rect, 8.0, t.bg3);
            }
            t.mid
        }
        Btn::Disabled => {
            pt.rect_stroke(rect, 8.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
            t.lo
        }
    };
    if resp.has_focus() {
        controls::focus_ring(pt, rect, 8.0);
    }
    let mut x = rect.left() + 14.0;
    if let Some((d, size, stroke)) = glyph {
        let ir = Rect::from_center_size(pos2(x + size / 2.0, rect.center().y), vec2(size, size));
        icon::paint_path(pt, d, ir, text_col, stroke * size / 24.0);
        x += size + 7.0;
    }
    theme::text(pt, pos2(x, rect.center().y), Align2::LEFT_CENTER, label, theme::ui(600, 12.5), text_col);
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}

/// A checkbox, in the accent colour with a dark tick when on.
fn checkbox(ui: &mut Ui, rect: Rect, id: Id, on: bool, label: &str) -> Response {
    let t = p();
    let resp = ui.interact(rect, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, label));
    let pt = ui.painter();
    if on {
        pt.rect_filled(rect, 5.0, t.accent);
        icon::paint_path(pt, TICK, Rect::from_center_size(rect.center(), vec2(12.0, 12.0)), t.on_accent, 1.7);
    } else {
        pt.rect_filled(rect, 5.0, t.bg1);
        pt.rect_stroke(rect, 5.0, Stroke::new(1.5, t.lo), StrokeKind::Inside);
    }
    if resp.has_focus() {
        pt.rect_stroke(rect.expand(2.0), 7.0, Stroke::new(2.0, t.accent), StrokeKind::Outside);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}
