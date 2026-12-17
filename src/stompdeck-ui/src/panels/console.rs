// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — console drawer
// Copyright (C) 2026 Micca Dev
//
// Draws the drawer along the bottom of the main window with the app's log of messages, warnings
// and errors, and optionally the raw frames and link events of the serial connection. Collapsed,
// it shows the latest message. Open, it lists every line with filters, Copy and Clear.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Copy takes the visible lines, or only the line selected with a click.

use eframe::egui::{
    self, Align2, CursorIcon, Id, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use crate::app::{Dir, EditorApp, LogLine, clock};
use crate::theme::{self, alpha, p};
use crate::widgets::icon;
use crate::widgets::tooltip::{Tip, TipExt};

/// Height of the collapsed console bar.
pub const COLLAPSED_H: f32 = 30.0;

/// Whether a log line passes the Raw TX/RX and Link filters. Other lines always pass.
fn visible(raw: bool, link: bool, l: &LogLine) -> bool {
    match l.dir {
        Dir::Tx | Dir::Rx => raw,
        Dir::Link => link,
        _ => true,
    }
}

/// Draws the coloured direction tag, such as "TX" or "ERR", starting at `pos`. A `flash` from 0 to
/// 1 brightens it.
fn tag(pt: &egui::Painter, pos: egui::Pos2, dir: Dir, flash: f32) -> Rect {
    let r = Rect::from_min_size(pos2(pos.x, pos.y - 8.0), vec2(30.0, 16.0));
    pt.rect_filled(r, 3.0, alpha(dir.color(), 0.13 + 0.5 * flash));
    theme::text(pt, r.center(), Align2::CENTER_CENTER, dir.tag(), theme::mono(600, 10.5), dir.color());
    r
}

/// The filter pills of the expanded console.
#[derive(Debug, Clone, Copy, Hash)]
enum Filter {
    /// Raw frames sent and received.
    Raw,
    /// Link events.
    Link,
}

/// The buttons on the right of the expanded console's header.
#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq)]
enum Button {
    Clear,
    Copy,
}

impl EditorApp {
    /// Height the console takes at the bottom of the window, which is the drawer height when open.
    pub(crate) fn console_h(&self) -> f32 {
        if self.console.open { self.console.height } else { COLLAPSED_H }
    }

    /// Draws the console's header bar and, when open, the log lines.
    pub fn console_panel(&mut self, ui: &mut Ui) {
        let t = p();
        let full = ui.max_rect();
        ui.painter().hline(full.x_range(), full.top() + 0.5, Stroke::new(1.0, t.line_soft));
        if self.console.open {
            self.console.height = full.height();
            self.console_expanded(ui, full);
        } else {
            self.console_collapsed(ui, full);
        }
    }

    fn console_toggle(&mut self, ui: &mut Ui, at: egui::Pos2) -> Rect {
        let t = p();
        let r = Rect::from_min_size(at, vec2(92.0, 22.0));
        let resp = ui.interact(r, Id::unique("console_toggle"), Sense::click());
        let pt = ui.painter();
        if resp.hovered() {
            pt.rect_filled(r, 6.0, t.bg3);
        }
        let ic = if self.console.open { "chevron-down" } else { "chevron-up" };
        icon::paint(
            pt,
            ic,
            Rect::from_center_size(pos2(r.left() + 12.0, r.center().y), Vec2::splat(14.0)),
            t.mid,
            1.4,
        );
        theme::text(
            pt,
            pos2(r.left() + 24.0, r.center().y),
            Align2::LEFT_CENTER,
            "Console",
            theme::ui(600, 12.0),
            t.hi,
        );
        if resp
            .tip(Tip::new("Console").keys(&["Ctrl", "`"]))
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
        {
            self.console.open = !self.console.open;
        }
        r
    }

    fn console_collapsed(&mut self, ui: &mut Ui, full: Rect) {
        let t = p();
        let r = self.console_toggle(ui, pos2(full.left() + 10.0, full.center().y - 11.0));
        let now = self.now();
        let pt = ui.painter().clone();
        let (raw, link) = (self.console.raw, self.console.link);
        if let Some(l) = self
            .console
            .lines
            .iter()
            .rev()
            .find(|l| visible(raw, link, l) && !matches!(l.dir, Dir::Tx | Dir::Rx))
        {
            let flash = if l.dir == Dir::Error && now - self.console.last_error_at < 0.6 {
                1.0 - ((now - self.console.last_error_at) / 0.6) as f32
            } else {
                0.0
            };
            if flash > 0.0 {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
            }
            let tr = tag(&pt, pos2(r.right() + 12.0, full.center().y), l.dir, flash);
            let summary = self.console_summary();
            let sw = theme::text_width(&pt, &summary, theme::mono(400, 11.5), 0.0);
            let max = full.right() - 20.0 - sw - 20.0 - (tr.right() + 8.0);
            let msg = theme::ellipsize(&pt, &l.text, theme::mono(400, 11.5), max.max(40.0));
            theme::text(
                &pt,
                pos2(tr.right() + 8.0, full.center().y),
                Align2::LEFT_CENTER,
                msg,
                theme::mono(400, 11.5),
                t.console_text,
            );
            theme::text(
                &pt,
                pos2(full.right() - 16.0, full.center().y),
                Align2::RIGHT_CENTER,
                summary,
                theme::mono(400, 11.5),
                t.tertiary,
            );
        }
    }

    /// Right-hand text of the collapsed bar, with the number of presets read and the last backup.
    fn console_summary(&self) -> String {
        let n = self.user_read_count();
        let mut s = format!("{n} presets read");
        if let Some((path, _)) = &self.backup_done {
            let file = std::path::Path::new(path)
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default();
            s.push_str(&format!(" · backup saved {file}"));
        }
        s
    }

    fn console_expanded(&mut self, ui: &mut Ui, full: Rect) {
        let t = p();
        let header = Rect::from_min_size(full.min, vec2(full.width(), 40.0));
        ui.painter().hline(header.x_range(), header.bottom() - 0.5, Stroke::new(1.0, t.line_row));
        let tr = self.console_toggle(ui, pos2(header.left() + 10.0, header.center().y - 11.0));
        let mut x = tr.right() + 12.0;
        for (label, which) in [("Raw TX/RX", Filter::Raw), ("Link", Filter::Link)] {
            let on = match which {
                Filter::Raw => self.console.raw,
                Filter::Link => self.console.link,
            };
            let font = theme::ui(600, 11.5);
            let w = theme::text_width(ui.painter(), label, font.clone(), 0.0) + 20.0;
            let r = Rect::from_min_size(pos2(x, header.center().y - 11.0), vec2(w, 22.0));
            let resp = ui.interact(r, Id::unique(("cpill", which)), Sense::click());
            let pt = ui.painter();
            if on {
                pt.rect_filled(r, 11.0, t.bg3);
            } else {
                pt.rect_stroke(r, 11.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
            }
            theme::text(pt, r.center(), Align2::CENTER_CENTER, label, font, if on { t.hi } else { t.mid });
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                match which {
                    Filter::Raw => self.console.set_raw(!self.console.raw),
                    Filter::Link => self.console.link = !self.console.link,
                }
            }
            x = r.right() + 8.0;
        }
        // Copy and Clear on the right.
        let mut rx = header.right() - 14.0;
        for (label, id) in [("Clear", Button::Clear), ("Copy", Button::Copy)] {
            let font = theme::ui(600, 12.0);
            let w = theme::text_width(ui.painter(), label, font.clone(), 0.0) + 16.0;
            let r = Rect::from_min_size(pos2(rx - w, header.center().y - 12.0), vec2(w, 24.0));
            let resp = ui.interact(r, Id::unique(("cbtn", id)), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(r, 6.0, t.bg3);
            }
            theme::text(ui.painter(), r.center(), Align2::CENTER_CENTER, label, font, t.icon);
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                if id == Button::Clear {
                    self.console.lines.clear();
                    self.console.selected = None;
                } else {
                    let (raw, link) = (self.console.raw, self.console.link);
                    let sel = self.console.selected;
                    let text: String = self
                        .console
                        .lines
                        .iter()
                        .enumerate()
                        .filter(|(i, l)| sel.map_or(visible(raw, link, l), |s| s == *i))
                        .map(|(_, l)| format!("{} {} {}\n", clock(l.t), l.dir.tag(), l.text))
                        .collect();
                    ui.ctx().copy_text(text);
                }
            }
            rx = r.left() - 6.0;
        }

        let body = Rect::from_min_max(
            pos2(full.left() + 14.0, header.bottom() + 6.0),
            pos2(full.right() - 14.0, full.bottom() - 4.0),
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
        let (raw, link) = (self.console.raw, self.console.link);
        let idx: Vec<usize> = self
            .console
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| visible(raw, link, l))
            .map(|(i, _)| i)
            .collect();
        let row_h = 19.0;
        let mut clicked: Option<usize> = None;
        ScrollArea::vertical()
            .id_salt("console_body")
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show_rows(&mut child, row_h, idx.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for &i in &idx[range] {
                    let l = &self.console.lines[i];
                    let w = ui.available_width();
                    let (r, resp) = ui.allocate_exact_size(vec2(w, row_h), Sense::click());
                    let pt = ui.painter();
                    if self.console.selected == Some(i) {
                        pt.rect_filled(r, 4.0, t.bg2);
                    }
                    let tr = theme::text(
                        pt,
                        pos2(r.left(), r.center().y),
                        Align2::LEFT_CENTER,
                        clock(l.t),
                        theme::mono(400, 12.0),
                        t.lo,
                    );
                    let tg = tag(pt, pos2(tr.right() + 10.0, r.center().y), l.dir, 0.0);
                    let msg =
                        theme::ellipsize(pt, &l.text, theme::mono(400, 12.0), r.right() - tg.right() - 14.0);
                    let truncated = msg != l.text;
                    theme::text(
                        pt,
                        pos2(tg.right() + 10.0, r.center().y),
                        Align2::LEFT_CENTER,
                        msg,
                        theme::mono(400, 12.0),
                        t.console_text,
                    );
                    let resp = if truncated { resp.tip(&l.text) } else { resp };
                    if resp.clicked() {
                        clicked = Some(i);
                    }
                }
            });
        if let Some(i) = clicked {
            self.console.selected = if self.console.selected == Some(i) { None } else { Some(i) };
        }
    }
}
