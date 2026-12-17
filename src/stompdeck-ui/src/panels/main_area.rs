// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — main area
// Copyright (C) 2026 Micca Dev
//
// Splits the main column into amp stage, pedalboard and block editor, scrolls it when the
// window is too short, and shows the empty state when no document is open.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The main column with the stage, pedalboard and block editor rows, or the empty state.

use eframe::egui::{self, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::board_art::SlotArt;
use super::layout::{self, SlotShape};
use crate::app::{Action, EditorApp};
use crate::doc::DocView;
use crate::gear;
use crate::paint::radial_rect;
use crate::theme::{self, p};
use crate::widgets::controls::{self, BtnKind};

/// Pedalboard shapes of the chain's slots. The amp only holds a position.
fn slot_shapes(arts: &[SlotArt]) -> Vec<SlotShape> {
    arts.iter()
        .map(|a| match a {
            SlotArt::Pedal(f) => SlotShape::Pedal(gear::pedal_size(f, 1.0)),
            SlotArt::Amp => SlotShape::Marker,
        })
        .collect()
}

impl EditorApp {
    /// Draws the central panel. The column scrolls when the window is shorter than
    /// `layout::min_main_h`.
    pub fn main_area(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        let Some(doc) = &self.doc else {
            self.empty_state(ui, full);
            return;
        };
        // One snapshot of the open document per frame, borrowed by every panel.
        let view = doc.view();
        let min_h = layout::min_main_h();
        if full.height() + 0.5 < min_h {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(full));
            egui::ScrollArea::vertical().id_salt("main_scroll").auto_shrink([false, false]).show(
                &mut child,
                |ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), min_h), Sense::hover());
                    self.main_layout(ui, r, &view);
                },
            );
        } else {
            self.main_layout(ui, full, &view);
        }
    }

    /// Lays out the amp stage, pedalboard and editor rows. Rows and gear grow with the window,
    /// and the editor takes the remaining height.
    fn main_layout(&mut self, ui: &mut Ui, full: Rect, v: &DocView) {
        let arts: Vec<SlotArt> = v.chain.iter().map(|s| self.slot_art(s)).collect();
        let selected = self.doc.as_ref().map_or(0, |d| d.selected_index(v.chain.len()));
        let editor_pedal = match arts.get(selected) {
            Some(SlotArt::Pedal(f)) => Some(gear::pedal_size(f, 1.0)),
            _ => None,
        };
        let l = layout::main_layout(full, &slot_shapes(&arts), self.board_scroll, editor_pedal);
        self.dock_rect = Some(l.rows.editor);
        self.amp_stage(ui, l.rows.stage, &l.stage, v);
        self.pedalboard(ui, &l.board, &arts, v);
        self.editor(ui, &l.editor, v);
    }

    /// Shown when no document is open. Without a unit it offers Work offline. It has no Connect
    /// button because the app connects by itself.
    fn empty_state(&mut self, ui: &mut Ui, full: Rect) {
        let t = p();
        let rect = full.shrink(20.0);
        let pt = ui.painter_at(full);
        radial_rect(
            &pt,
            rect,
            14.0,
            pos2(rect.center().x, rect.top()),
            vec2(rect.width() * 0.7, rect.height()),
            &[(0.0, t.board_top), (1.0, t.board_bottom)],
        );
        pt.rect_stroke(rect, 14.0, Stroke::new(1.0, t.line_soft), StrokeKind::Inside);
        let (title, body, offline_button) = if self.is_ready() || self.offline {
            ("Pick a preset", "Choose a preset from the library to see its signal chain.", false)
        } else {
            (
                "No RP360 / RP360 XP connected",
                "Plug the unit in over USB and switch it on \u{2014} the app connects by itself. \
                 You can still open .rp360p and .rp360b files and edit them offline.",
                true,
            )
        };
        // Title, body and button stacked in a centred column.
        let title_g = pt.layout_no_wrap(title.to_owned(), theme::display(700, 20.0), t.hi);
        let body_g = pt.layout(body.to_owned(), theme::ui(400, 13.0), t.mid, 380.0);
        let button_h = if offline_button { 16.0 + 36.0 } else { 0.0 };
        let total = title_g.size().y + 16.0 + body_g.size().y + button_h;
        let c = rect.center();
        let top = c.y - total / 2.0;
        pt.galley(pos2(c.x - title_g.size().x / 2.0, top), title_g.clone(), t.hi);
        let by = top + title_g.size().y + 16.0;
        pt.galley(pos2(c.x - body_g.size().x / 2.0, by), body_g.clone(), t.mid);
        if offline_button {
            let label = "Work offline";
            let w = theme::text_width(&pt, label, theme::ui(600, 13.0), 0.0) + 32.0;
            let area = Rect::from_min_size(pos2(c.x - w / 2.0, by + body_g.size().y + 16.0), vec2(w, 36.0));
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(area)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            if controls::button(&mut child, BtnKind::Ghost, None, label, 36.0, true).clicked() {
                self.act(Action::WorkOffline);
            }
        }
    }
}
