// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — file dialog sidebar
// Copyright (C) 2026 Micca Dev
//
// The left column of the file dialog, with Quick access, This PC and the drives, and the current
// place marked.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Rect, Response, ScrollArea, Sense, Ui, UiBuilder, Vec2, pos2,
    vec2,
};

use super::{Glyph, SIDE_TEXT, labelled, place_glyph};
use crate::file_dialog::fs::{Place, PlaceIcon};
use crate::file_dialog::names::{self, Loc};
use crate::file_dialog::state::FileDialog;
use crate::theme::{self, alpha, hex, p};

impl FileDialog {
    /// Draws the sidebar with the default folder, known folders, drives and recent folders.
    pub(super) fn sidebar(&mut self, ui: &mut Ui, r: Rect) {
        let inner =
            Rect::from_min_max(pos2(r.left() + 8.0, r.top() + 4.0), pos2(r.right() - 8.0, r.bottom() - 8.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(inner).id_salt("file-dialog-sidebar"));
        let mut go = None;
        ScrollArea::vertical().id_salt("fd-sidebar").auto_shrink([false, false]).show(&mut child, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let quick: Vec<_> =
                std::iter::once(self.default_place.clone()).chain(self.known.iter().cloned()).collect();
            let recent: Vec<_> = self
                .recent
                .iter()
                .take(5)
                .map(|p| Place {
                    label: p.file_name().map_or_else(
                        || p.to_string_lossy().into_owned(),
                        |n| n.to_string_lossy().into_owned(),
                    ),
                    path: p.clone(),
                    icon: PlaceIcon::Recent,
                })
                .collect();
            let mut current_drawn = false;
            for (head, items) in
                [("QUICK ACCESS", &quick), ("THIS PC", &self.drives), ("RECENT FOLDERS", &recent)]
            {
                if items.is_empty() {
                    continue;
                }
                section_head(ui, head);
                for place in items.iter() {
                    let here =
                        !current_drawn && self.loc.dir().is_some_and(|d| names::same_path(d, &place.path));
                    current_drawn |= here;
                    if side_item(ui, place, here).clicked() {
                        go = Some(Loc::Dir(place.path.clone()));
                    }
                }
            }
        });
        if let Some(to) = go {
            self.navigate(to);
        }
    }
}

fn section_head(ui: &mut Ui, label: &str) {
    ui.add_space(12.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.5), Sense::hover());
    theme::text_sp(
        ui.painter(),
        pos2(r.left() + 10.0, r.top()),
        Align2::LEFT_TOP,
        label,
        theme::ui(700, 9.5),
        p().lo,
        0.14,
    );
    ui.add_space(6.0);
}

fn side_item(ui: &mut Ui, place: &Place, here: bool) -> Response {
    let t = p();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    labelled(&resp, &place.label, true);
    let resp = resp.on_hover_text(place.path.to_string_lossy());
    let pt = ui.painter();
    if here {
        pt.rect_filled(r, 6.0, alpha(t.accent, 0.12));
        pt.rect_filled(
            Rect::from_min_size(r.min, vec2(2.0, r.height())),
            egui::CornerRadius { nw: 6, sw: 6, ..Default::default() },
            t.accent,
        );
    } else if resp.hovered() {
        pt.rect_filled(r, 6.0, Color32::from_white_alpha(10));
    }
    let ir = Rect::from_min_size(pos2(r.left() + 10.0, r.center().y - 7.5), Vec2::splat(15.0));
    let icol = if here || place.icon == PlaceIcon::Default { t.accent_light } else { t.tertiary };
    Glyph::Path(place_glyph(place.icon)).paint(pt, ir, icol);
    let font: FontId = theme::ui(500, 12.5);
    let label = theme::ellipsize(pt, &place.label, font.clone(), r.right() - ir.right() - 18.0);
    theme::text(
        pt,
        pos2(ir.right() + 9.0, r.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        if here { t.hi } else { hex(SIDE_TEXT) },
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}
