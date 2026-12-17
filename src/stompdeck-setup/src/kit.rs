// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — installer widgets
// Copyright (C) 2026 Micca Dev
//
// The installer's own widgets, from the title strip and footer to checkboxes, option cards and
// the progress bar. Each one handles input through egui, paints itself and describes itself to
// screen readers.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Id, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind,
    Ui, ViewportCommand, pos2, vec2,
};
use eframe::epaint::text::{LayoutJob, TextFormat};
use stompdeck_look::brand::{self, Ember, WaveStyle};
use stompdeck_look::theme::{self, CssAlign, p};
use stompdeck_look::{icon, paint};

/// Window width in points.
pub(crate) const W: f32 = 640.0;
/// Window height in points.
pub(crate) const H: f32 = 460.0;
/// Left edge of the content column.
pub(crate) const X0: f32 = 32.0;
/// Right edge of the content column.
pub(crate) const X1: f32 = W - 32.0;
/// Top of the content area, below the title strip.
pub(crate) const TOP: f32 = 64.0;
/// Space between blocks of a screen.
pub(crate) const GAP: f32 = 14.0;
const STRIP_H: f32 = 44.0;
const FOOTER_H: f32 = 64.0;

// Colours only the installer uses, so they are not in the theme palette.
/// Bright text for the window title and the outline buttons.
pub(crate) const TEXT: Color32 = Color32::from_rgb(0xE6, 0xE9, 0xEE);
/// Text of the amber no-warranty box.
pub(crate) const AMBER_TEXT: Color32 = Color32::from_rgb(0xD8, 0xCD, 0xB4);
const ON_DANGER: Color32 = Color32::from_rgb(0x1A, 0x03, 0x08);

// Icons as SVG paths on a 24-unit grid.
/// Tick for the checkboxes and the success disc.
const TICK: &str = "M5 12.5l4.5 4.5L19 7.5";
/// Folder icon of the folder chips.
const FOLDER: &str = "M3 6.5A1.5 1.5 0 0 1 4.5 5H9l2 2.5h8.5A1.5 1.5 0 0 1 21 9v8.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5z";
/// Shield on the "Administrator" tag.
pub(crate) const SHIELD: &str = "M12 3l7 3v5c0 4.5-3 8-7 10-4-2-7-5.5-7-10V6z";
const CLOSE: &str = "M6 6l12 12M18 6L6 18";

/// One left-aligned line of text in a line box `line_h` tall from `top`. Returns the glyph box.
pub(crate) fn line(ui: &Ui, x: f32, top: f32, s: &str, font: FontId, line_h: f32, color: Color32) -> Rect {
    theme::css_text(ui.painter(), x, X1, top, CssAlign::Left, s, font, line_h, 0.0, color, None)
}

/// Paints wrapped text between `x` and `right` and returns its height.
pub(crate) fn para(ui: &Ui, x: f32, right: f32, top: f32, job: LayoutJob, line_h: f32) -> f32 {
    let mut job = job;
    job.wrap.max_width = right - x;
    for s in &mut job.sections {
        s.format.line_height = Some(line_h);
    }
    let g = ui.painter().layout_job(job);
    let h = g.size().y;
    ui.painter().galley(pos2(x, top), g, p().hi);
    h
}

/// A one-format text job for [`para`].
pub(crate) fn job(s: &str, font: FontId, color: Color32) -> LayoutJob {
    let mut j = LayoutJob::default();
    j.append(s, 0.0, TextFormat { font_id: font, color, ..Default::default() });
    j
}

/// Fills the whole window with the background and waves. Windows draws the outline and the rounded
/// corners, so nothing here is rounded or outlined.
pub(crate) fn window_background(ui: &Ui, r: Rect) {
    let pt = ui.painter();
    brand::ember_background(pt, r, 0.0, Ember { centre_y: 1.15, rx: 0.8, ry: 0.6 });
    // Map the waves' 600 by 400 grid onto a band 180 points high, ending 40 above the bottom.
    let at = |x: f32, y: f32| r.min + vec2(x * W / 600.0, (H - 40.0 - 180.0) + y * 180.0 / 400.0);
    brand::waves(pt, at, WaveStyle { halo: 0.3 * 0.32, cyan: 0.24, orange: 0.32 });
}

/// Where a step stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dot {
    /// Finished, shown as a filled dot.
    Done,
    /// The current step, with an accent dot and a lit label.
    Current,
    /// Still to come, shown as a dim dot.
    Next,
}

/// Paints the title strip with the app mark, title, step dots and close button. Dragging the strip
/// moves the window. Returns true when the close button was clicked.
pub(crate) fn title_strip(ui: &mut Ui, r: Rect, title: &str, steps: &[(&str, Dot)]) -> bool {
    let strip = Rect::from_min_size(r.min, vec2(W, STRIP_H));
    let drag = ui.interact(strip, Id::unique("title_strip"), Sense::click_and_drag());
    if drag.drag_started() {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    let pt = ui.painter();
    pt.hline(r.left()..=r.right(), strip.bottom() - 0.5, Stroke::new(1.0, p().line_row));
    let cy = strip.center().y;
    brand::paint_app_mark(pt, Rect::from_center_size(pos2(r.left() + 18.0 + 9.0, cy), vec2(18.0, 18.0)));
    theme::text(pt, pos2(r.left() + 46.0, cy), Align2::LEFT_CENTER, title, theme::ui(600, 13.0), TEXT);
    // The close button sits 12 points in from the right edge, and the dots end 14 before it.
    let close = Rect::from_center_size(pos2(r.right() - 12.0 - 14.0, cy), vec2(28.0, 28.0));
    let mut x = close.left() - 14.0;
    for (label, dot) in steps.iter().rev() {
        let (dot_c, text_c) = match dot {
            Dot::Done => (p().on, p().mid),
            Dot::Current => (p().accent, p().hi),
            Dot::Next => (Color32::from_rgb(0x3A, 0x3F, 0x4C), p().lo),
        };
        let w = theme::text_width(pt, label, theme::ui(600, 11.0), 0.04);
        theme::text_sp(pt, pos2(x, cy), Align2::RIGHT_CENTER, *label, theme::ui(600, 11.0), text_c, 0.04);
        pt.circle_filled(pos2(x - w - 6.0 - 3.5, cy), 3.5, dot_c);
        x -= w + 6.0 + 7.0 + 14.0;
    }
    let resp = ui.interact(close, Id::unique("close_button"), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close"));
    let pt = ui.painter();
    let fill = if resp.hovered() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 20)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 10)
    };
    pt.rect(close, 8.0, fill, Stroke::new(1.0, p().line), StrokeKind::Inside);
    icon::paint_path(
        pt,
        CLOSE,
        Rect::from_center_size(close.center(), vec2(13.0, 13.0)),
        p().console_text,
        2.2 * 13.0 / 24.0,
    );
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Button kinds of the footer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Btn {
    /// Outline only, for Cancel and Back.
    Ghost,
    /// Accent fill, for the button that moves on.
    Primary,
    /// Red fill, for the button that removes.
    Danger,
    /// Greyed and not clickable.
    Disabled,
}

/// Paints the footer with the version on the left and `buttons` on the right. Returns the index of
/// the button clicked.
pub(crate) fn footer(ui: &mut Ui, r: Rect, buttons: &[(Btn, &str)]) -> Option<usize> {
    let f = Rect::from_min_max(pos2(r.left(), r.bottom() - FOOTER_H), r.max);
    let pt = ui.painter();
    pt.rect_filled(f, 0.0, Color32::from_rgba_unmultiplied(12, 13, 18, 184));
    pt.hline(f.left()..=f.right(), f.top() + 0.5, Stroke::new(1.0, p().line_row));
    theme::text(
        pt,
        pos2(f.left() + 32.0, f.center().y),
        Align2::LEFT_CENTER,
        format!("v{}", stompdeck_look::brand::VERSION),
        theme::mono(500, 12.0),
        p().lo,
    );
    let mut x = f.right() - 20.0;
    let mut clicked = None;
    for (i, (kind, label)) in buttons.iter().enumerate().rev() {
        let w = theme::text_width(ui.painter(), label, theme::ui(600, 13.0), 0.0) + 32.0;
        let rect = Rect::from_min_size(pos2(x - w, f.center().y - 17.0), vec2(w, 34.0));
        if button(ui, rect, *kind, label).clicked() {
            clicked = Some(i);
        }
        x -= w + 10.0;
    }
    clicked
}

/// A button in `rect`.
pub(crate) fn button(ui: &mut Ui, rect: Rect, kind: Btn, label: &str) -> Response {
    let enabled = kind != Btn::Disabled;
    let resp = ui.interact(
        rect,
        Id::unique(("button", label)),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let (hovered, pressed) = (enabled && resp.hovered(), enabled && resp.is_pointer_button_down_on());
    let shade = |c: Color32| {
        if pressed {
            theme::mix(c, Color32::BLACK, 0.08)
        } else if hovered {
            theme::mix(c, Color32::WHITE, 0.08)
        } else {
            c
        }
    };
    let pt = ui.painter();
    let text = match kind {
        Btn::Primary => {
            pt.rect_filled(rect, 8.0, shade(p().accent));
            p().on_accent
        }
        Btn::Danger => {
            pt.rect_filled(rect, 8.0, shade(p().danger));
            ON_DANGER
        }
        Btn::Ghost => {
            if hovered {
                pt.rect_filled(rect, 8.0, Color32::from_rgba_unmultiplied(255, 255, 255, 10));
            }
            pt.rect_stroke(rect, 8.0, Stroke::new(1.0, p().line), StrokeKind::Inside);
            TEXT
        }
        Btn::Disabled => {
            pt.rect_filled(rect, 8.0, p().bg3);
            p().lo
        }
    };
    if resp.has_focus() {
        pt.rect_stroke(rect.expand(2.0), 10.0, Stroke::new(2.0, p().accent), StrokeKind::Outside);
    }
    theme::text(pt, rect.center(), Align2::CENTER_CENTER, label, theme::ui(600, 13.0), text);
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}

/// Paints the box of a checkbox, ticked when `on`.
fn check_box(pt: &egui::Painter, r: Rect, on: bool) {
    if on {
        pt.rect_filled(r, 5.0, p().accent);
        icon::paint_path(
            pt,
            TICK,
            Rect::from_center_size(r.center(), vec2(12.0, 12.0)),
            p().on_accent,
            3.4 * 12.0 / 24.0,
        );
    } else {
        pt.rect_filled(r, 5.0, p().bg1);
        pt.rect_stroke(r, 5.0, Stroke::new(1.5, p().lo), StrokeKind::Inside);
    }
}

/// What goes under a checkbox label.
pub(crate) enum Below<'a> {
    /// Nothing.
    None,
    /// A help line.
    Help(&'a str),
    /// Underlined link text. A click toggles the row like anywhere else and opens nothing.
    Link(&'a str),
}

/// A checkbox row with an optional line under the label. A click anywhere on the row toggles
/// `on`. Returns the row's height.
pub(crate) fn checkbox(ui: &mut Ui, x: f32, top: f32, label: &str, below: Below, on: &mut bool) -> f32 {
    let label_w = theme::text_width(ui.painter(), label, theme::ui(500, 13.5), 0.0);
    let below_w = match below {
        Below::None => 0.0,
        Below::Help(s) | Below::Link(s) => theme::text_width(ui.painter(), s, theme::ui(400, 12.0), 0.0),
    };
    let h = if matches!(below, Below::None) { 20.0 } else { 38.0 };
    let row = Rect::from_min_size(pos2(x, top), vec2(28.0 + label_w.max(below_w), h));
    let resp = ui.interact(row, Id::unique(("checkbox", label)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, label));
    if resp.clicked() {
        *on = !*on;
    }
    let pt = ui.painter();
    let b = Rect::from_min_size(pos2(x, top + 1.0), vec2(18.0, 18.0));
    check_box(pt, b, *on);
    if resp.has_focus() {
        pt.rect_stroke(b.expand(2.0), 7.0, Stroke::new(2.0, p().accent), StrokeKind::Outside);
    }
    line(ui, x + 28.0, top, label, theme::ui(500, 13.5), 20.0, p().hi);
    match below {
        Below::None => {}
        Below::Help(s) => {
            line(ui, x + 28.0, top + 22.0, s, theme::ui(400, 12.0), 16.0, p().tertiary);
        }
        Below::Link(s) => {
            let r = line(ui, x + 28.0, top + 22.0, s, theme::ui(400, 12.0), 16.0, p().signal);
            ui.painter().hline(r.left()..=r.right(), r.bottom() + 1.5, Stroke::new(1.0, p().signal));
        }
    }
    resp.on_hover_cursor(CursorIcon::PointingHand);
    h
}

/// The radio mark of a [`radio_card`]. When selected, the ring turns accent and a dot appears
/// inside.
pub(crate) struct Radio {
    /// Centre of the mark.
    pub(crate) centre: Pos2,
    /// Radius of the ring.
    pub(crate) ring_r: f32,
    /// Radius of the dot.
    pub(crate) dot_r: f32,
    /// Ring colour when not selected.
    pub(crate) off: Color32,
}

/// A clickable card that selects one option of a group. `tint` is the alpha of the accent fill
/// when selected. A click always selects, and the card shows that in the same frame.
pub(crate) fn radio_card(
    ui: &Ui,
    rect: Rect,
    id: Id,
    label: &str,
    selected: bool,
    tint: u8,
    radio: Radio,
) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, label));
    let selected = selected || resp.clicked();
    let pt = ui.painter();
    if selected {
        let fill = with_alpha(p().accent, tint);
        pt.rect(rect, 10.0, fill, Stroke::new(1.5, p().accent), StrokeKind::Inside);
    } else {
        pt.rect(rect, 10.0, p().bg1, Stroke::new(1.0, p().line), StrokeKind::Inside);
    }
    if resp.has_focus() {
        pt.rect_stroke(rect.expand(2.0), 12.0, Stroke::new(2.0, p().accent), StrokeKind::Outside);
    }
    let ring = if selected { p().accent } else { radio.off };
    pt.circle_stroke(radio.centre, radio.ring_r, Stroke::new(1.5, ring));
    if selected {
        pt.circle_filled(radio.centre, radio.dot_r, p().accent);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// A rounded chip with a folder icon and `path`, shortened to fit. Returns its rectangle.
pub(crate) fn folder_chip(ui: &Ui, x: f32, top: f32, path: &str) -> Rect {
    let pt = ui.painter();
    let shown = theme::ellipsize(pt, path, theme::mono(400, 11.5), X1 - x - 40.0);
    let w = 10.0 + 13.0 + 7.0 + theme::text_width(pt, &shown, theme::mono(400, 11.5), 0.0) + 10.0;
    let r = Rect::from_min_size(pos2(x, top), vec2(w, 26.0));
    pt.rect(r, 7.0, p().inset, Stroke::new(1.0, p().line), StrokeKind::Inside);
    icon::paint_path(
        pt,
        FOLDER,
        Rect::from_center_size(pos2(x + 10.0 + 6.5, r.center().y), vec2(13.0, 13.0)),
        p().tertiary,
        2.0 * 13.0 / 24.0,
    );
    theme::text(
        pt,
        pos2(x + 30.0, r.center().y),
        Align2::LEFT_CENTER,
        shown,
        theme::mono(400, 11.5),
        p().console_text,
    );
    r
}

/// Colours of a result disc. The glow is plain RGB because it is drawn at several alphas.
struct DiscColours {
    glow: (u8, u8, u8),
    top: Color32,
    bottom: Color32,
    mark: Color32,
}

/// A glowing circular badge with its top-left corner at `at`. `mark` paints the sign in the middle,
/// given the centre and colour.
fn result_disc(ui: &Ui, at: Pos2, c: &DiscColours, mark: impl FnOnce(&egui::Painter, Pos2, Color32)) {
    let pt = ui.painter();
    let centre = at + vec2(34.0, 34.0);
    let (r, g, b) = c.glow;
    let glow = |a: u8| Color32::from_rgba_unmultiplied(r, g, b, a);
    paint::radial_disc(
        pt,
        centre,
        34.0,
        &[(0.0, glow(51)), (0.7, Color32::TRANSPARENT), (1.0, Color32::TRANSPARENT)],
        vec2(0.0, 0.0),
    );
    pt.circle_stroke(centre, 33.5, Stroke::new(1.0, glow(71)));
    // A soft shadow below and a faint halo ring around the button.
    paint::glow(pt, centre + vec2(0.0, 6.0), 23.0, glow(89), 18.0);
    pt.circle_filled(centre, 28.0, glow(31));
    let inner = Rect::from_center_size(centre, vec2(46.0, 46.0));
    let mut mesh = egui::Mesh::default();
    let pts = paint::circle_points(centre, 23.0, pt.pixels_per_point());
    paint::fan(&mut mesh, &pts, &|q: Pos2| {
        theme::mix(c.top, c.bottom, ((q.y - inner.top()) / 46.0).clamp(0.0, 1.0))
    });
    pt.add(Shape::mesh(mesh));
    // Inset top highlight.
    pt.add(Shape::line(
        paint::arc_points(centre, 22.5, -60.0, 60.0),
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 115)),
    ));
    mark(pt, centre, c.mark);
}

/// The green success disc with a tick, its top-left corner at `at`.
pub(crate) fn success_disc(ui: &Ui, at: Pos2) {
    let colours = DiscColours {
        glow: (62, 240, 138),
        top: Color32::from_rgb(0x5C, 0xF7, 0xA0),
        bottom: Color32::from_rgb(0x22, 0xC4, 0x6A),
        mark: Color32::from_rgb(0x06, 0x21, 0x0F),
    };
    result_disc(ui, at, &colours, |pt, c, colour| {
        icon::paint_path(pt, TICK, Rect::from_center_size(c, vec2(24.0, 24.0)), colour, 3.0);
    });
}

/// The amber warning disc with an exclamation mark, for a screen that ends with something left to
/// do. Its top-left corner goes at `at`.
pub(crate) fn warning_disc(ui: &Ui, at: Pos2) {
    let colours = DiscColours {
        glow: (255, 176, 32),
        top: Color32::from_rgb(0xFF, 0xCB, 0x5C),
        bottom: Color32::from_rgb(0xE8, 0x96, 0x0C),
        mark: Color32::from_rgb(0x2A, 0x18, 0x02),
    };
    result_disc(ui, at, &colours, |pt, c, colour| {
        pt.line_segment([c + vec2(0.0, -9.0), c + vec2(0.0, 3.0)], Stroke::new(3.2, colour));
        pt.circle_filled(c + vec2(0.0, -9.0), 1.6, colour);
        pt.circle_filled(c + vec2(0.0, 3.0), 1.6, colour);
        pt.circle_filled(c + vec2(0.0, 9.5), 2.1, colour);
    });
}

/// The progress block, with the current file and percentage above the bar and the step below.
pub(crate) fn progress(ui: &Ui, top: f32, file: &str, fraction: f32, step_line: &str) -> f32 {
    let pt = ui.painter();
    let shown = theme::ellipsize(pt, file, theme::mono(500, 12.5), X1 - X0 - 60.0);
    line(ui, X0, top, &shown, theme::mono(500, 12.5), 13.0, p().console_text);
    let pct = format!("{} %", (fraction * 100.0).round() as u32);
    theme::text(pt, pos2(X1, top + 6.5), Align2::RIGHT_CENTER, pct, theme::mono(600, 13.0), p().hi);
    let bar = Rect::from_min_size(pos2(X0, top + 23.0), vec2(X1 - X0, 8.0));
    pt.rect_filled(bar, 4.0, p().bg3);
    let w = bar.width() * fraction.clamp(0.0, 1.0);
    if w > 0.5 {
        let fill = Rect::from_min_size(bar.min, vec2(w.max(8.0), 8.0));
        paint::glow_rect(pt, fill, 4.0, with_alpha(p().accent, 153), 10.0);
        paint::linear_rect_h(pt, fill, 4.0, &[(0.0, p().accent), (1.0, p().accent_light)]);
    }
    line(ui, X0, top + 41.0, step_line, theme::ui(400, 12.0), 12.0, p().lo);
    top + 41.0 + 12.0
}

/// `c`, an opaque colour, with alpha `a`.
pub(crate) fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// A note wrapped across the content width at `top`. Returns its height.
pub(crate) fn note(ui: &Ui, top: f32, s: &str, color: Color32) -> f32 {
    para(ui, X0, X1, top, job(s, theme::ui(500, 12.0), color), 16.0)
}
