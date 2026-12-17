// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — file dialog footer
// Copyright (C) 2026 Micca Dev
//
// The bottom of the file dialog, with the name field, the file-type filter, the primary and
// Cancel buttons, and the question before a file is replaced.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use eframe::egui::{
    self, Align2, Color32, CursorIcon, Frame, Margin, Painter, Rect, Response, Sense, Stroke, StrokeKind,
    TextEdit, Ui, Vec2, pos2, vec2,
};

use super::{FILTER_W, FOLDER_FIELD_W, Glyph, NAME_FIELD_W, WARN, id, labelled};
use crate::file_dialog::Mode;
use crate::file_dialog::names::Loc;
use crate::file_dialog::state::{FileDialog, Focus};
use crate::theme::{self, alpha, p};
use crate::widgets::colours::{LIGHT_TEXT, SECONDARY_RING};
use crate::widgets::controls;
use crate::widgets::icon;

impl FileDialog {
    /// Draws the footer with the file name field, type filter, primary button and Cancel.
    pub(super) fn footer(&mut self, ui: &mut Ui, r: Rect) {
        let t = p();
        let row1 = Rect::from_min_size(pos2(r.left() + 16.0, r.top() + 12.0), vec2(r.width() - 32.0, 32.0));
        let folder = self.mode() == Mode::Folder;
        let label = if folder { "Folder" } else { "File name" };
        let lr = theme::text(
            ui.painter(),
            pos2(row1.left(), row1.center().y),
            Align2::LEFT_CENTER,
            label,
            theme::ui(500, 12.0),
            t.mid,
        );
        let filter_w = if folder { 0.0 } else { FILTER_W + 12.0 };
        let want = if folder { FOLDER_FIELD_W } else { NAME_FIELD_W };
        let fw = want.min(row1.right() - filter_w - lr.right() - 10.0).max(120.0);
        let field = Rect::from_min_size(pos2(lr.right() + 10.0, row1.top()), vec2(fw, 32.0));
        let pt = ui.painter().clone();
        pt.rect_filled(field, 7.0, t.inset);
        let focused = self.focus == Focus::Name;
        let ring = if self.name_error.is_some() {
            t.danger
        } else if focused {
            t.accent
        } else {
            t.line
        };
        if focused && self.name_error.is_none() {
            pt.rect_stroke(
                field.expand(2.0),
                9.0,
                Stroke::new(3.0, alpha(t.accent, 0.18)),
                StrokeKind::Inside,
            );
        }
        pt.rect_stroke(field, 7.0, Stroke::new(1.0, ring), StrokeKind::Inside);
        let inner = field.shrink2(vec2(6.0, 0.0));
        if folder {
            let text = self.folder_choice().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            let shown = theme::ellipsize(&pt, &text, theme::ui(400, 12.5), inner.width() - 8.0);
            theme::text(
                &pt,
                pos2(inner.left() + 4.0, field.center().y),
                Align2::LEFT_CENTER,
                shown,
                theme::ui(400, 12.5),
                t.hi,
            );
        } else if self.replace.is_some() {
            theme::text(
                &pt,
                pos2(inner.left() + 4.0, field.center().y),
                Align2::LEFT_CENTER,
                &self.name,
                theme::ui(400, 12.5),
                t.hi,
            );
        } else {
            let edit = TextEdit::singleline(&mut self.name)
                .id(id("name"))
                .frame(Frame::NONE)
                .font(theme::ui(400, 12.5))
                .text_color(t.hi)
                .margin(Margin::symmetric(4, 0))
                .align(Align2::LEFT_CENTER);
            if ui.put(inner, edit).changed() {
                self.name_error = None;
            }
        }
        if let Some(e) = &self.name_error {
            theme::text(
                &pt,
                pos2(field.left() + 2.0, field.bottom() + 5.0),
                Align2::LEFT_TOP,
                e,
                theme::ui(500, 11.5),
                t.danger_light,
            );
        }
        if !folder {
            self.filter_dropdown(
                ui,
                Rect::from_min_size(pos2(row1.right() - FILTER_W, row1.top()), vec2(FILTER_W, 32.0)),
            );
        }
        // Cancel and the primary button, right-aligned.
        let y = row1.bottom() + 10.0;
        let primary = self.purpose.primary();
        let pw = button_width(&pt, primary, 92.0);
        let cw = button_width(&pt, "Cancel", 92.0);
        let pr = Rect::from_min_size(pos2(row1.right() - pw, y), vec2(pw, 32.0));
        let cr = Rect::from_min_size(pos2(pr.left() - 8.0 - cw, y), vec2(cw, 32.0));
        if text_button(ui, cr, "footer", "Cancel", false, true).clicked() {
            self.cancel();
        }
        let can = self.can_commit() && self.replace.is_none();
        if text_button(ui, pr, "footer", primary, true, can).clicked() {
            match self.selected_entry().cloned() {
                // With a folder selected and no name typed, Open goes into the folder.
                Some(e) if e.is_dir && self.mode() == Mode::Open && self.focus == Focus::List => {
                    self.navigate(Loc::Dir(e.path));
                }
                _ => self.commit(),
            }
        }
    }

    fn filter_dropdown(&mut self, ui: &mut Ui, r: Rect) {
        let t = p();
        let filters = self.filters();
        let resp = ui.interact(r, id("filter"), Sense::click());
        let label = filters.get(self.filter).map_or("", |f| f.label);
        labelled(&resp, label, true);
        let pt = ui.painter();
        pt.rect_filled(r, 7.0, if resp.hovered() { theme::mix(t.bg2, Color32::WHITE, 0.03) } else { t.bg2 });
        pt.rect_stroke(r, 7.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
        let text = theme::ellipsize(pt, label, theme::ui(400, 12.5), r.width() - 40.0);
        theme::text(
            pt,
            pos2(r.left() + 10.0, r.center().y),
            Align2::LEFT_CENTER,
            text,
            theme::ui(400, 12.5),
            LIGHT_TEXT,
        );
        icon::paint(
            pt,
            "chevron-down",
            Rect::from_center_size(pos2(r.right() - 15.0, r.center().y), Vec2::splat(14.0)),
            t.tertiary,
            1.6,
        );
        let mut pick = None;
        egui::Popup::menu(&resp).width(r.width()).show(|ui| {
            for (i, f) in filters.iter().enumerate() {
                if ui
                    .selectable_label(i == self.filter, theme::rt(f.label, theme::ui(400, 12.5), LIGHT_TEXT))
                    .clicked()
                {
                    pick = Some(i);
                }
            }
        });
        if let Some(i) = pick {
            self.filter = i;
        }
    }

    /// The Replace question over the footer when Save would overwrite a file.
    pub(super) fn replace_box(&mut self, ui: &mut Ui, r: Rect) {
        let t = p();
        let Some(path) = self.replace.clone() else { return };
        // Cover the dialog so that nothing behind the question takes clicks.
        let _ = ui.interact(r, id("replace-cover"), Sense::click());
        let pt = ui.painter().clone();
        pt.rect_filled(r, 12.0, Color32::from_rgba_unmultiplied(8, 9, 12, 140));
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let folder = path
            .parent()
            .and_then(|d| d.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let w = 420.0;
        let title = format!("Replace \u{201c}{name}\u{201d}?");
        let body = format!(
            "A file with this name already exists in {folder}. Replacing it overwrites its contents."
        );
        let text_w = w - 40.0 - 32.0 - 12.0;
        let title_g =
            crate::panels::settings::wrapped(&pt, &[(&title, theme::display(700, 16.0), t.hi)], text_w, 19.2);
        let body_g =
            crate::panels::settings::wrapped(&pt, &[(&body, theme::ui(400, 12.5), t.mid)], text_w, 18.0);
        let h = 20.0 + title_g.size().y + 6.0 + body_g.size().y + 16.0 + 32.0 + 16.0;
        let b = Rect::from_center_size(r.center(), vec2(w, h));
        crate::paint::shadow(&pt, b, 12.0, 20.0, 50.0, 0.0, Color32::from_black_alpha(153));
        pt.rect_filled(b, 12.0, t.bg1);
        pt.rect_stroke(b, 12.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
        let tile = Rect::from_min_size(pos2(b.left() + 20.0, b.top() + 20.0), Vec2::splat(32.0));
        pt.rect_filled(tile, 9.0, alpha(t.warn, 0.12));
        Glyph::Path(WARN).paint(&pt, Rect::from_center_size(tile.center(), Vec2::splat(17.0)), t.warn);
        let tx = tile.right() + 12.0;
        pt.galley(pos2(tx, b.top() + 20.0), title_g.clone(), t.hi);
        pt.galley(pos2(tx, b.top() + 20.0 + title_g.size().y + 6.0), body_g, t.mid);
        let by = b.bottom() - 16.0 - 32.0;
        let rw = button_width(&pt, "Replace", 88.0);
        let cw = button_width(&pt, "Cancel", 88.0);
        let rr = Rect::from_min_size(pos2(b.right() - 20.0 - rw, by), vec2(rw, 32.0));
        let cr = Rect::from_min_size(pos2(rr.left() - 8.0 - cw, by), vec2(cw, 32.0));
        if text_button(ui, cr, "replace", "Cancel", false, true).clicked() {
            self.answer_replace(false);
        }
        if text_button(ui, rr, "replace", "Replace", true, true).clicked() {
            self.answer_replace(true);
        }
    }
}

/// One of the footer's buttons, either Cancel or the primary action.
fn text_button(ui: &mut Ui, rect: Rect, salt: &str, label: &str, primary: bool, enabled: bool) -> Response {
    let t = p();
    let resp = ui.interact(rect, id(salt).with(label), if enabled { Sense::click() } else { Sense::hover() });
    labelled(&resp, label, enabled);
    let mut pt = ui.painter().clone();
    if !enabled {
        pt.multiply_opacity(0.4);
    }
    let hover = enabled && resp.hovered();
    if primary {
        pt.rect_filled(rect, 8.0, controls::button_fill(t.accent, hover, false));
    } else {
        pt.rect_filled(rect, 8.0, Color32::from_white_alpha(if hover { 18 } else { 10 }));
        pt.rect_stroke(rect, 8.0, Stroke::new(1.0, SECONDARY_RING), StrokeKind::Inside);
    }
    let col = if primary { t.on_accent } else { LIGHT_TEXT };
    theme::text(&pt, rect.center(), Align2::CENTER_CENTER, label, theme::ui(600, 12.5), col);
    resp.on_hover_cursor(if enabled { CursorIcon::PointingHand } else { CursorIcon::Default })
}

fn button_width(pt: &Painter, label: &str, min_w: f32) -> f32 {
    (theme::text_width(pt, label, theme::ui(600, 12.5), 0.0) + 28.0).max(min_w)
}
