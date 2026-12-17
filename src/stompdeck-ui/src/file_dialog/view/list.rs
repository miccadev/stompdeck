// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — file dialog list
// Copyright (C) 2026 Micca Dev
//
// The sortable list of the file dialog, with its column headers, rows, inline rename field and
// file-type icons.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use eframe::egui::{
    self, Align2, Color32, CursorIcon, Frame, Margin, Painter, Rect, ScrollArea, Sense, Stroke, StrokeKind,
    TextEdit, Ui, UiBuilder, Vec2, pos2, vec2,
};

use super::{
    COL_DATE, COL_GAP, COL_SIZE, COL_TYPE, DOC, DRIVE, FOLDER, FOLDER_AMBER, Glyph, HEADER_H, ROW_H,
    ROW_PITCH, SPINNER_AFTER, WARN, id, labelled,
};
use crate::file_dialog::fs::Entry;
use crate::file_dialog::names::{self, Loc};
use crate::file_dialog::state::{Column, FileDialog, Focus};
use crate::theme::{self, alpha, hex, p};
use crate::widgets::colours::{LIGHT_TEXT, SIGNAL_CYAN};
use crate::widgets::icon;

impl FileDialog {
    /// Draws the file list with its headers, error line and rows. Only the rows in view are built.
    pub(super) fn list(&mut self, ui: &mut Ui, r: Rect) {
        let t = p();
        let header = self.list_header(ui, r);
        let mut area = Rect::from_min_max(pos2(r.left(), header.bottom() + 4.0), r.max);
        if let Some(e) = self.error.clone() {
            area.min.y = error_line(ui, area, e);
        }

        let rows: Vec<Entry> = self.rows().into_iter().cloned().collect();
        let creating = self.rename.as_ref().is_some_and(|r| r.from.is_none());
        let n = rows.len() + usize::from(creating);
        let bg = ui.interact(area, id("list-bg"), Sense::click());
        if bg.clicked() {
            self.focus_request = Some(Focus::List);
            self.selected = None;
        }
        if n == 0 && self.error.is_none() && self.loading_for().is_none() {
            let msg = if self.search.trim().is_empty() {
                "This folder is empty."
            } else {
                "No items match your search."
            };
            theme::text(
                ui.painter(),
                pos2(area.center().x, area.top() + 40.0),
                Align2::CENTER_CENTER,
                msg,
                theme::ui(400, 12.5),
                t.lo,
            );
        }
        // Keep the selected row in view after a key moved it.
        let sel_index =
            self.selected.as_ref().and_then(|s| rows.iter().position(|e| e.name.eq_ignore_ascii_case(s)));
        let mut scroll =
            ScrollArea::vertical().id_salt(("fd-list", self.loc.text())).auto_shrink([false, false]);
        let mem = id("list-scroll");
        if self.scroll_to_selected {
            self.scroll_to_selected = false;
            let (off, h): (f32, f32) = ui.ctx().data(|d| d.get_temp(mem)).unwrap_or((0.0, area.height()));
            let target = match (creating, sel_index) {
                (true, _) => Some(0.0),
                (false, Some(i)) => Some((i + usize::from(creating)) as f32 * ROW_PITCH),
                _ => None,
            };
            if let Some(y) = target {
                if y < off {
                    scroll = scroll.vertical_scroll_offset(y);
                } else if y + ROW_PITCH > off + h {
                    scroll = scroll.vertical_scroll_offset(y + ROW_PITCH - h);
                }
            }
        }
        let mut child = ui.new_child(UiBuilder::new().max_rect(area).id_salt("file-dialog-list"));
        let mut clicked: Option<(String, bool)> = None;
        let out = scroll.show_rows(&mut child, ROW_PITCH, n, |ui, range| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for i in range {
                let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_PITCH), Sense::hover());
                let row = Rect::from_min_size(
                    pos2(slot.left() + 6.0, slot.top() + 0.5),
                    vec2(slot.width() - 12.0, ROW_H),
                );
                if creating && i == 0 {
                    self.rename_row(ui, row, None);
                    continue;
                }
                let e = &rows[i - usize::from(creating)];
                if let Some(c) = self.row(ui, row, e) {
                    clicked = Some(c);
                }
            }
        });
        ui.ctx().data_mut(|d| d.insert_temp(mem, (out.state.clamped_offset().y, out.inner_rect.height())));
        if let Some((name, double)) = clicked {
            self.focus_request = Some(Focus::List);
            if double {
                self.activate(&name);
            } else {
                self.select(&name);
            }
        }
    }

    /// Draws the column headers and the spinner of a slow folder read, and returns the header's
    /// rectangle. Clicking a header sorts by it, and clicking again reverses the order.
    fn list_header(&mut self, ui: &mut Ui, r: Rect) -> Rect {
        let t = p();
        let header = Rect::from_min_size(r.min, vec2(r.width(), HEADER_H));
        ui.painter().hline(r.x_range(), header.bottom() - 0.5, Stroke::new(1.0, t.line_row));
        let cols = columns(Rect::from_min_max(pos2(r.left() + 6.0, 0.0), pos2(r.right() - 6.0, 0.0)));
        for (col, label, span) in [
            (Column::Name, "Name", cols.name),
            (Column::Modified, "Date modified", cols.date),
            (Column::Type, "Type", cols.kind),
            (Column::Size, "Size", cols.size),
        ] {
            let cell = Rect::from_x_y_ranges(span, header.y_range());
            let resp = ui.interact(cell, id("sort").with(label), Sense::click());
            labelled(&resp, label, true);
            let right = col == Column::Size;
            let font = theme::ui(600, 11.0);
            let lw = theme::text_width(ui.painter(), label, font.clone(), 0.02);
            let x = if right { cell.right() } else { cell.left() };
            let anchor = if right { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
            let col_text = if resp.hovered() { t.hi } else { t.tertiary };
            if self.sort == col {
                let arrow = if self.ascending { "\u{25b2}" } else { "\u{25bc}" };
                let ax = if right { cell.right() - lw - 4.0 } else { cell.left() + lw + 4.0 };
                theme::text(
                    ui.painter(),
                    pos2(ax, cell.center().y),
                    anchor,
                    arrow,
                    theme::ui(600, 9.0),
                    t.accent_light,
                );
            }
            theme::text_sp(ui.painter(), pos2(x, cell.center().y), anchor, label, font, col_text, 0.02);
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.sort_by(col);
            }
        }
        if self.loading_for().is_some_and(|d| d.as_secs_f32() > SPINNER_AFTER) {
            let sr = Rect::from_center_size(
                pos2(header.right() - 16.0 - COL_SIZE - COL_GAP, header.center().y),
                Vec2::splat(14.0),
            );
            ui.put(sr, egui::Spinner::new().size(14.0).color(t.tertiary));
        }
        header
    }

    /// Draws one row. When it was clicked, returns its name and whether it was a double-click.
    fn row(&mut self, ui: &mut Ui, r: Rect, e: &Entry) -> Option<(String, bool)> {
        let t = p();
        if self
            .rename
            .as_ref()
            .and_then(|x| x.from.as_deref())
            .is_some_and(|f| f.eq_ignore_ascii_case(&e.name))
        {
            self.rename_row(ui, r, Some(e));
            return None;
        }
        let ok = self.selectable(e);
        let resp = ui.interact(r, id("row").with(&e.name), if ok { Sense::click() } else { Sense::hover() });
        labelled(&resp, &e.name, ok);
        let selected = self.selected.as_ref().is_some_and(|s| s.eq_ignore_ascii_case(&e.name));
        let mut pt = ui.painter().clone();
        if selected {
            pt.rect_filled(r, 6.0, alpha(t.accent, 0.14));
            pt.rect_stroke(r, 6.0, Stroke::new(1.0, alpha(t.accent, 0.5)), StrokeKind::Inside);
        } else if ok && resp.hovered() {
            pt.rect_filled(r, 6.0, Color32::from_white_alpha(10));
        }
        if !ok {
            pt.multiply_opacity(0.4);
        }
        let cols = columns(r);
        let cy = r.center().y;
        let ir = Rect::from_center_size(pos2(cols.name.min + 10.0, cy), Vec2::splat(17.0));
        file_icon(&pt, ir, e, self.loc == Loc::ThisPc);
        let font = theme::ui(400, 12.5);
        let name = theme::ellipsize(&pt, &e.name, font.clone(), cols.name.max - ir.right() - 9.0);
        theme::text(&pt, pos2(ir.right() + 10.0, cy), Align2::LEFT_CENTER, name, font, LIGHT_TEXT);
        let small = theme::ui(400, 12.0);
        theme::text(
            &pt,
            pos2(cols.date.min, cy),
            Align2::LEFT_CENTER,
            &e.modified_text,
            small.clone(),
            t.tertiary,
        );
        let kind =
            if self.loc == Loc::ThisPc { "Drive".to_owned() } else { names::type_name(&e.name, e.is_dir) };
        let kind = theme::ellipsize(&pt, &kind, small.clone(), COL_TYPE);
        theme::text(&pt, pos2(cols.kind.min, cy), Align2::LEFT_CENTER, kind, small, t.tertiary);
        if let Some(sz) = e.size {
            theme::text(
                &pt,
                pos2(cols.size.max, cy),
                Align2::RIGHT_CENTER,
                names::size_text(sz),
                theme::mono(400, 12.0),
                t.tertiary,
            );
        }
        let resp = resp.on_hover_text(e.path.to_string_lossy());
        if resp.double_clicked() {
            Some((e.name.clone(), true))
        } else if resp.clicked() {
            Some((e.name.clone(), false))
        } else {
            None
        }
    }

    /// Draws an inline name field over the row being renamed, or for a new folder when `e` is
    /// `None`.
    fn rename_row(&mut self, ui: &mut Ui, r: Rect, e: Option<&Entry>) {
        let t = p();
        let pt = ui.painter().clone();
        pt.rect_filled(r, 6.0, alpha(t.accent, 0.14));
        let cols = columns(r);
        let ir = Rect::from_center_size(pos2(cols.name.min + 10.0, r.center().y), Vec2::splat(17.0));
        match e {
            Some(e) => file_icon(&pt, ir, e, false),
            None => Glyph::Path(FOLDER).paint(&pt, ir, hex(FOLDER_AMBER)),
        }
        let field =
            Rect::from_min_max(pos2(ir.right() + 6.0, r.top() + 3.0), pos2(cols.name.max, r.bottom() - 3.0));
        pt.rect_filled(field, 5.0, t.inset);
        pt.rect_stroke(field, 5.0, Stroke::new(1.0, t.accent), StrokeKind::Inside);
        if let Some(rn) = &mut self.rename {
            let edit = TextEdit::singleline(&mut rn.text)
                .id(id("rename"))
                .frame(Frame::NONE)
                .font(theme::ui(400, 12.5))
                .text_color(t.hi)
                .margin(Margin::symmetric(4, 0))
                .align(Align2::LEFT_CENTER);
            ui.put(field, edit);
        }
    }
}

/// Draws the warning line above the list for a folder that could not be read. Returns the top of
/// the space left for the list.
fn error_line(ui: &Ui, area: Rect, e: String) -> f32 {
    let t = p();
    let line =
        Rect::from_min_size(pos2(area.left() + 6.0, area.top() + 1.0), vec2(area.width() - 12.0, 32.0));
    let pt = ui.painter();
    pt.rect_filled(line, 6.0, t.warn_tint);
    pt.rect_stroke(line, 6.0, Stroke::new(1.0, t.warn_ring), StrokeKind::Inside);
    let ir = Rect::from_min_size(pos2(line.left() + 12.0, line.center().y - 7.5), Vec2::splat(15.0));
    Glyph::Path(WARN).paint(pt, ir, t.warn);
    let text = theme::ellipsize(pt, &e, theme::ui(500, 12.5), line.right() - ir.right() - 20.0);
    let tr = theme::text(
        pt,
        pos2(ir.right() + 9.0, line.center().y),
        Align2::LEFT_CENTER,
        &text,
        theme::ui(500, 12.5),
        t.warn_text,
    );
    let _ = ui.interact(tr, id("error"), Sense::hover()).on_hover_text(e);
    line.bottom() + 4.0
}

/// Column spans of a row or of the header. The Name column takes what the others leave.
struct Cols {
    name: egui::Rangef,
    date: egui::Rangef,
    kind: egui::Rangef,
    size: egui::Rangef,
}

fn columns(r: Rect) -> Cols {
    let (l, rt) = (r.left() + 14.0, r.right() - 14.0);
    let size = egui::Rangef::new(rt - COL_SIZE, rt);
    let kind = egui::Rangef::new(size.min - COL_GAP - COL_TYPE, size.min - COL_GAP);
    let date = egui::Rangef::new(kind.min - COL_GAP - COL_DATE, kind.min - COL_GAP);
    let name = egui::Rangef::new(l, (date.min - COL_GAP).max(l + 40.0));
    Cols { name, date, kind, size }
}

/// Draws a row's icon. Folders are amber, presets and banks carry a letter, and the drives on
/// This PC get a drive icon.
fn file_icon(pt: &Painter, r: Rect, e: &Entry, drive: bool) {
    let t = p();
    if drive {
        Glyph::Path(DRIVE).paint(pt, r, t.tertiary);
        return;
    }
    if e.is_dir {
        icon::paint_path(pt, FOLDER, r, hex(FOLDER_AMBER), 1.8 * r.width() / 24.0);
        return;
    }
    let (col, letter) = match names::extension(&e.name).as_str() {
        "rp360p" => (t.accent_light, Some("P")),
        "rp360b" => (SIGNAL_CYAN, Some("B")),
        _ => (t.tertiary, None),
    };
    icon::paint_path(pt, DOC, r, col, 1.8 * r.width() / 24.0);
    if let Some(l) = letter {
        theme::text(
            pt,
            pos2(r.center().x + 0.5, r.top() + 10.5),
            Align2::CENTER_CENTER,
            l,
            theme::ui(700, 6.5),
            col,
        );
    }
}
