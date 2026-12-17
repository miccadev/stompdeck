// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — About window
// Copyright (C) 2026 Micca Dev
//
// Draws the About dialog, opened from the app mark in the title bar or the Help button. It shows
// the version, author and contact details, the connected unit, the licence texts built into the
// executable and the trademark notice.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The licence box is a read-only, selectable text field with both scrollbars.

use std::sync::Arc;

use eframe::egui::scroll_area::ScrollBarVisibility;
use eframe::egui::style::ScrollStyle;
use eframe::egui::{
    self, Align2, Color32, Context, CursorIcon, FontId, Frame, Galley, Id, Margin, Modal, OpenUrl, Rect,
    Response, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, pos2, vec2,
};
use eframe::epaint::text::{LayoutJob, TextFormat};

use crate::app::{EditorApp, ToastKind};
use crate::licences::ABOUT_LICENSES;
use crate::panels::settings::wrapped;
use crate::theme::{self, p};
use crate::widgets::{colours, controls, icon};
use stompdeck_look::brand::{app_name_job, paint_app_mark};

/// Width of the About window.
pub const WIDTH: f32 = 600.0;
const PAD: f32 = 26.0;
const PAD_BOTTOM: f32 = 22.0;
/// Width inside the padding.
pub const CONTENT_W: f32 = WIDTH - 2.0 * PAD;
const GAP: f32 = 18.0;
const MARK: f32 = 64.0;
/// Width of the label column in the facts box.
pub const LABEL_W: f32 = 96.0;
const COL_GAP: f32 = 14.0;
const ROW_H: f32 = 20.0;
const ROW_GAP: f32 = 6.0;
const FACTS_PAD: (f32, f32) = (16.0, 14.0);
/// Height of the licences box.
pub const LICENCES_H: f32 = 236.0;
/// Height of the line holding the "LICENCES" heading.
const CAPS_H: f32 = 10.5;
const TEXT_SIZE: f32 = 11.5;
const TEXT_LINE: f32 = TEXT_SIZE * 1.55;
/// Height of the window's buttons.
pub const BTN_H: f32 = 34.0;
/// Ghost button text.
const GHOST_TEXT: Color32 = colours::LIGHT_TEXT;
/// Licences box scrollbar thumb.
const SCROLL_THUMB: Color32 = colours::SECONDARY_RING;

const DESCRIPTION: &str = "Preset librarian & editor for DigiTech RP360 and RP360 XP. Open source.";
/// The trademark notice. The embedded licence text and the README carry the same line, and a test
/// in `licences.rs` checks the licence text.
pub const TRADEMARK: &str = "Not affiliated with DigiTech, DOD or Cor-Tek. DigiTech, RP360 and RP360 XP are trademarks of their respective owners.";

/// Id of the licences box, read back by the layout test.
pub fn licences_box_id() -> Id {
    Id::unique("about_licences_box")
}
/// Id of the licences text, read back by the layout test.
pub fn licences_text_id() -> Id {
    Id::unique("about_licences")
}

/// One part of a fact value.
enum Part<'a> {
    Text(&'a str),
    Link(&'a str, String),
}

/// What the About window asks the app to do after drawing.
#[derive(Default)]
struct Out {
    close: bool,
    copied: bool,
}

impl EditorApp {
    /// Draws the About modal and returns true when it should close.
    pub fn about_window(&mut self, ctx: &Context) -> bool {
        let t = p();
        let unit = self.unit_line();
        let frame = Frame::new()
            .fill(t.bg1)
            .corner_radius(16)
            .inner_margin(Margin {
                left: PAD as i8,
                right: PAD as i8,
                top: PAD as i8,
                bottom: PAD_BOTTOM as i8,
            })
            .stroke(Stroke::new(1.0, t.line))
            .shadow(egui::Shadow {
                offset: [0, 30],
                blur: 60,
                spread: 0,
                color: Color32::from_black_alpha(153),
            });
        let mut out = Out::default();
        let modal = Modal::new(Id::unique("dlg_about"))
            .backdrop_color(crate::overlays::BACKDROP)
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(CONTENT_W);
                ui.spacing_mut().item_spacing = vec2(0.0, GAP);
                header(ui);
                let g = wrapped(
                    ui.painter(),
                    &[(DESCRIPTION, theme::ui(400, 13.5), t.mid)],
                    CONTENT_W,
                    13.5 * 1.5,
                );
                let (r, _) = ui.allocate_exact_size(vec2(CONTENT_W, g.size().y), Sense::hover());
                ui.painter().galley(r.min, g, t.mid);
                facts(ui, unit.as_deref());
                licences(ui);
                let g =
                    wrapped(ui.painter(), &[(TRADEMARK, theme::ui(400, 11.5), t.lo)], CONTENT_W, 11.5 * 1.5);
                let (r, _) = ui.allocate_exact_size(vec2(CONTENT_W, g.size().y), Sense::hover());
                ui.painter().galley(r.min, g, t.lo);
                let (r, _) = ui.allocate_exact_size(vec2(CONTENT_W, BTN_H), Sense::hover());
                let copy = button(ui, r.left(), r.top(), Kind::Ghost, Some(Glyph::Copy), "Copy licences");
                let open = button(
                    ui,
                    copy.rect.right() + 10.0,
                    r.top(),
                    Kind::Ghost,
                    Some(Glyph::External),
                    "Open repository",
                );
                let close_w = button_width(ui, "Close", None);
                let close = button(ui, r.right() - close_w, r.top(), Kind::Primary, None, "Close");
                if copy.clicked() {
                    ui.ctx().copy_text(ABOUT_LICENSES.to_owned());
                    out.copied = true;
                }
                if open.clicked() {
                    ui.ctx().open_url(OpenUrl::new_tab(crate::REPO_URL));
                }
                out.close |= close.clicked();
            });
        if out.copied {
            self.toast(ToastKind::Success, "Licences copied", "", None);
        }
        // Esc, Enter, a click on the backdrop and the Close button all close it.
        modal.should_close() || out.close || crate::overlays::dismiss_keys(ctx)
    }
}

/// The app mark with the product name and version beside it, centred on the mark.
fn header(ui: &mut Ui) {
    let t = p();
    let (r, _) = ui.allocate_exact_size(vec2(CONTENT_W, MARK), Sense::hover());
    let pt = ui.painter();
    paint_app_mark(pt, Rect::from_min_size(r.min, vec2(MARK, MARK)));
    let x = r.left() + MARK + 18.0;
    let top = r.top() + (MARK - (26.0 + 8.0 + 12.5)) / 2.0;
    let g = pt.layout_job(app_name_job(26.0, -0.26));
    let y = top + (26.0 - g.size().y) / 2.0;
    pt.galley(pos2(x, y), g, t.hi);
    let version = format!("Version {}", env!("CARGO_PKG_VERSION"));
    theme::css_text(
        pt,
        x,
        r.right(),
        top + 26.0 + 8.0,
        theme::CssAlign::Left,
        &version,
        theme::mono(500, 12.5),
        12.5,
        0.0,
        t.mid,
        None,
    );
}

/// The facts box, with a row for the unit while one is connected.
fn facts(ui: &mut Ui, unit: Option<&str>) {
    let t = p();
    let author = crate::AUTHOR_URL.trim_start_matches("https://");
    let repo = crate::REPO_URL.trim_start_matches("https://");
    let copyright = format!("\u{a9} 2026 {}", crate::AUTHOR);
    let author_name = format!("{} \u{b7} ", crate::AUTHOR);
    let source = vec![Part::Link(repo, crate::REPO_URL.to_owned())];
    let mut rows: Vec<(&str, Vec<Part>)> = vec![
        ("Author", vec![Part::Text(&author_name), Part::Link(author, crate::AUTHOR_URL.to_owned())]),
        ("Copyright", vec![Part::Text(&copyright)]),
        ("Contact", vec![Part::Link(crate::CONTACT_EMAIL, format!("mailto:{}", crate::CONTACT_EMAIL))]),
        ("Licence", vec![Part::Text("GNU GPL v3.0 or later")]),
        ("Source", source),
    ];
    if let Some(u) = unit {
        rows.push(("Unit", vec![Part::Text(u)]));
    }
    let n = rows.len() as f32;
    let h = FACTS_PAD.1 * 2.0 + n * ROW_H + (n - 1.0) * ROW_GAP;
    let (r, _) = ui.allocate_exact_size(vec2(CONTENT_W, h), Sense::hover());
    ui.painter().rect(r, 10.0, t.bg2, Stroke::new(1.0, t.line_soft), StrokeKind::Inside);
    for (i, (label, parts)) in rows.iter().enumerate() {
        let top = r.top() + FACTS_PAD.1 + i as f32 * (ROW_H + ROW_GAP);
        let x0 = r.left() + FACTS_PAD.0;
        theme::css_text(
            ui.painter(),
            x0,
            x0 + LABEL_W,
            top,
            theme::CssAlign::Left,
            &label.to_uppercase(),
            theme::ui(600, 11.0),
            ROW_H,
            0.1,
            t.tertiary,
            None,
        );
        let mut x = x0 + LABEL_W + COL_GAP;
        for part in parts {
            x = match part {
                Part::Text(s) => line(ui.painter(), x, top, ROW_H, s, theme::ui(500, 13.0), t.hi).0.right(),
                Part::Link(s, url) => link(ui, x, top, s, url).right(),
            };
        }
    }
}

/// Draws one line of text centred in a line of height `line_h`. Returns the text's rectangle and
/// its baseline.
fn line(
    pt: &egui::Painter,
    x: f32,
    top: f32,
    line_h: f32,
    s: &str,
    font: FontId,
    color: Color32,
) -> (Rect, f32) {
    let g = pt.layout_no_wrap(s.to_owned(), font, color);
    let y = crate::paint::snap(pt, top + (line_h - g.size().y) / 2.0);
    let base = y + first_baseline(&g, g.size().y * 0.8);
    let rect = Rect::from_min_size(pos2(x, y), g.size());
    pt.galley(rect.min, g, color);
    (rect, base)
}

/// Baseline of a galley's first glyph, measured from its top, or `fallback` if it has no glyphs.
pub(crate) fn first_baseline(g: &Galley, fallback: f32) -> f32 {
    g.rows.first().and_then(|row| row.glyphs.first()).map_or(fallback, |gl| gl.pos.y)
}

/// Draws an underlined link in the signal colour that opens `url` when clicked.
fn link(ui: &mut Ui, x: f32, top: f32, s: &str, url: &str) -> Rect {
    let t = p();
    let (rect, base) = line(ui.painter(), x, top, ROW_H, s, theme::ui(500, 13.0), t.signal);
    ui.painter().hline(rect.x_range(), base + 3.0, Stroke::new(1.0, t.signal));
    let resp = ui.interact(rect, Id::unique(("about_link", url)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, s));
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        ui.ctx().open_url(OpenUrl::new_tab(url));
    }
    rect
}

/// The "LICENCES" heading above the read-only text box, which does not wrap and scrolls both ways.
fn licences(ui: &mut Ui) {
    let t = p();
    let (r, _) = ui.allocate_exact_size(vec2(CONTENT_W, CAPS_H + 8.0 + LICENCES_H), Sense::hover());
    // The heading sits alone in a line as tall as its font size.
    let pt = ui.painter();
    let caps = theme::galley(pt, "LICENCES".to_owned(), theme::ui(700, 10.5), t.tertiary, 0.14);
    pt.galley(pos2(r.left(), r.top() + (CAPS_H - caps.size().y) / 2.0), caps, t.tertiary);

    let boxr = Rect::from_min_size(pos2(r.left(), r.bottom() - LICENCES_H), vec2(CONTENT_W, LICENCES_H));
    ui.interact(boxr, licences_box_id(), Sense::hover());
    ui.painter().rect_filled(boxr, 10.0, t.inset);
    let font = theme::mono(400, TEXT_SIZE);
    let color = t.console_text;
    let mut layouter = move |ui: &Ui, buf: &dyn egui::TextBuffer, _wrap: f32| -> Arc<Galley> {
        let mut job = LayoutJob::single_section(
            buf.as_str().to_owned(),
            TextFormat { font_id: font.clone(), color, line_height: Some(TEXT_LINE), ..Default::default() },
        );
        job.wrap.max_width = f32::INFINITY;
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let inner = boxr.shrink(1.0);
    ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
        ui.set_clip_rect(inner);
        // Always show both scrollbars, with thumbs that stand out from the box.
        ui.spacing_mut().scroll =
            ScrollStyle { bar_outer_margin: 2.0, bar_inner_margin: 2.0, ..ScrollStyle::solid() };
        let v = ui.visuals_mut();
        v.extreme_bg_color = t.inset;
        for (w, c) in [
            (&mut v.widgets.inactive, SCROLL_THUMB),
            (&mut v.widgets.hovered, theme::mix(SCROLL_THUMB, Color32::WHITE, 0.12)),
            (&mut v.widgets.active, theme::mix(SCROLL_THUMB, Color32::WHITE, 0.22)),
        ] {
            w.bg_fill = c;
            w.corner_radius = 3.into();
        }
        ScrollArea::both()
            .id_salt("about_licences_scroll")
            .auto_shrink([false, false])
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
            .max_height(inner.height())
            .show(ui, |ui| {
                let mut text: &str = ABOUT_LICENSES;
                let w = layouter(ui, &text, f32::INFINITY).size().x + 28.0;
                ui.add(
                    TextEdit::multiline(&mut text)
                        .id(licences_text_id())
                        .frame(Frame::NONE.inner_margin(Margin { left: 14, right: 14, top: 12, bottom: 12 }))
                        .desired_width(w)
                        .min_size(vec2(w, 0.0))
                        .layouter(&mut layouter),
                );
            });
    });
    ui.painter().rect_stroke(boxr, 10.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Ghost,
    Primary,
}

#[derive(Clone, Copy)]
enum Glyph {
    Copy,
    External,
}

/// Width of a button, from its label and optional icon.
fn button_width(ui: &Ui, label: &str, glyph: Option<Glyph>) -> f32 {
    let tw = theme::text_width(ui.painter(), label, theme::ui(600, 13.0), 0.0);
    14.0 * 2.0 + tw + if glyph.is_some() { 14.0 + 7.0 } else { 0.0 }
}

fn button(ui: &mut Ui, x: f32, top: f32, kind: Kind, glyph: Option<Glyph>, label: &str) -> Response {
    let t = p();
    let rect = Rect::from_min_size(pos2(x, top), vec2(button_width(ui, label, glyph), BTN_H));
    let resp = ui.interact(rect, Id::unique(("about_btn", label)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let (hovered, pressed) = (resp.hovered(), resp.is_pointer_button_down_on());
    let pt = ui.painter();
    let text_col = match kind {
        Kind::Primary => {
            pt.rect_filled(rect, 8.0, controls::button_fill(t.accent, hovered, pressed));
            t.on_accent
        }
        Kind::Ghost => {
            if hovered {
                pt.rect_filled(rect, 8.0, t.bg3);
            }
            pt.rect_stroke(rect, 8.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
            GHOST_TEXT
        }
    };
    if resp.has_focus() {
        controls::focus_ring(pt, rect, 8.0);
    }
    let mut tx = rect.left() + 14.0;
    if let Some(g) = glyph {
        let ir = Rect::from_center_size(pos2(tx + 7.0, rect.center().y), vec2(14.0, 14.0));
        match g {
            Glyph::Copy => icon::paint(pt, "copy", ir, text_col, 2.0 * 14.0 / 24.0),
            Glyph::External => external_link(pt, ir, text_col),
        }
        tx += 14.0 + 7.0;
    }
    theme::text(pt, pos2(tx, rect.center().y), Align2::LEFT_CENTER, label, theme::ui(600, 13.0), text_col);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Draws the external-link glyph, an arrow leaving the top-right corner of a box.
fn external_link(pt: &egui::Painter, r: Rect, color: Color32) {
    let s = r.width() / 24.0;
    let at = |x: f32, y: f32| r.min + vec2(x, y) * s;
    let stroke = Stroke::new(2.0 * s, color);
    pt.line(vec![at(14.0, 4.0), at(20.0, 4.0), at(20.0, 10.0)], stroke);
    pt.line_segment([at(20.0, 4.0), at(11.0, 13.0)], stroke);
    pt.line(vec![at(18.0, 14.0), at(18.0, 20.0), at(4.0, 20.0), at(4.0, 6.0), at(10.0, 6.0)], stroke);
}
