// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — amp stage
// Copyright (C) 2026 Micca Dev
//
// The top row of the main area, with the preset's name, the amp and its cabinet, the amp's on
// switch and the preset level. Clicking the amp or the cabinet opens the matching picker.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Geometry comes from `layout::stage`. The cabinet is as tall as the amp body, with the bottoms
//! aligned. An acoustic amp has no cabinet, so the stage shows a dashed placeholder instead.

use eframe::egui::{
    self, Align2, Color32, CursorIcon, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use stompdeck_core::model::{ChainSlot, ParamDef};

use super::board_art::snap_to_pixels;
use super::editor::{knob_params, knob_write};
use super::layout::{self, Stage};
use crate::app::{Action, EditorApp, ToggleFrom};
use crate::doc::{DocView, slot_param};
use crate::gear::{self, GearKnob, compat};
use crate::paint::{dashed_rrect, radial_rect, shadow};
use crate::theme::{self, alpha, p};
use crate::widgets::colours;
use crate::widgets::controls::{self, Tone};
use crate::widgets::knob::{RawRange, value_bubble};
use crate::widgets::tooltip::TipExt;

/// Amp head scale at the stage's base size. The pills' offsets grow with the ratio to it.
const AMP_SCALE: f32 = layout::AMP_SCALE0;

/// Draws the dashed placeholder that stands in for the cabinet of an acoustic amp.
fn paint_no_cabinet(pt: &egui::Painter, r: Rect) {
    let t = p();
    pt.rect_filled(r, 12.0 * (r.width() / gear::CAB_BASE).min(1.0), alpha(t.bg0, 0.35));
    dashed_rrect(pt, r, 12.0 * (r.width() / gear::CAB_BASE).min(1.0), 6.0, 4.0, 1.5, colours::SECONDARY_RING);
    let size = (r.height() * 0.09).clamp(9.0, 13.0);
    theme::text(
        pt,
        r.center() - vec2(0.0, size * 0.7),
        Align2::CENTER_CENTER,
        "No cabinet",
        theme::ui(600, size),
        t.mid,
    );
    let g = pt.layout(
        "Acoustic simulations don't use a cabinet".into(),
        theme::ui(400, (size * 0.82).max(8.5)),
        t.tertiary,
        r.width() - 16.0,
    );
    let gw = g.size().x;
    pt.galley(pos2(r.center().x - gw / 2.0, r.center().y + size * 0.3), g, t.tertiary);
}

/// Draws the swap arrows for the Change pills, as the icon set has none.
fn swap_glyph(pt: &egui::Painter, c: Pos2, size: f32, col: Color32) {
    let s = size / 13.0;
    let w = Stroke::new(1.6 * s, col);
    let (y0, y1) = (c.y - 2.5 * s, c.y + 2.5 * s);
    pt.line_segment([pos2(c.x - 5.0 * s, y0), pos2(c.x + 5.0 * s, y0)], w);
    pt.line_segment([pos2(c.x + 5.0 * s, y0), pos2(c.x + 2.5 * s, y0 - 2.5 * s)], w);
    pt.line_segment([pos2(c.x + 5.0 * s, y1), pos2(c.x - 5.0 * s, y1)], w);
    pt.line_segment([pos2(c.x - 5.0 * s, y1), pos2(c.x - 2.5 * s, y1 + 2.5 * s)], w);
}

/// Draws a Change pill placed at `at` by `anchor`, and returns its click response.
fn change_pill(ui: &mut Ui, id: Id, at: Pos2, anchor: Align2, label: &str, tip: &str) -> egui::Response {
    let t = p();
    let font = theme::ui(600, 11.5);
    let tw = theme::text_width(ui.painter(), label, font.clone(), 0.0);
    let size = vec2(9.0 + 13.0 + 6.0 + tw + 9.0, 26.0);
    let r = anchor.anchor_size(at, size);
    let resp = ui.interact(r, id, Sense::click());
    let pt = ui.painter();
    shadow(pt, r, 7.0, 2.0, 6.0, 0.0, Color32::from_black_alpha(128));
    pt.rect_filled(
        r,
        7.0,
        if resp.hovered() {
            Color32::from_rgba_unmultiplied(26, 29, 37, 235)
        } else {
            Color32::from_rgba_unmultiplied(10, 11, 14, 217)
        },
    );
    pt.rect_stroke(
        r,
        7.0,
        Stroke::new(1.0, if resp.hovered() { t.accent } else { colours::SECONDARY_RING }),
        StrokeKind::Inside,
    );
    swap_glyph(pt, pos2(r.left() + 9.0 + 6.5, r.center().y), 13.0, theme::hex("#FF8A57"));
    theme::text(pt, pos2(r.left() + 9.0 + 13.0 + 6.0, r.center().y), Align2::LEFT_CENTER, label, font, t.hi);
    resp.tip(tip).on_hover_cursor(CursorIcon::PointingHand)
}

impl EditorApp {
    /// Draws the amp stage in `rect`, placed by `geo` from `layout::stage`.
    pub fn amp_stage(&mut self, ui: &mut Ui, rect: Rect, geo: &Stage, v: &DocView) {
        let t = p();
        let pt = ui.painter_at(rect);
        radial_rect(
            &pt,
            rect,
            0.0,
            pos2(rect.left() + rect.width() * 0.45, rect.top()),
            vec2(rect.width() * 0.7, rect.height() * 1.3),
            &[(0.0, theme::hex("#1F2331")), (1.0, theme::hex("#0E1015"))],
        );
        pt.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, t.line_soft));
        let Some(doc) = &self.doc else { return };
        let chain = &v.chain;
        let n = chain.len();
        let amp_i = chain.iter().position(|s| self.block_name(s) == "amp");
        let amp_selected = amp_i.is_some() && amp_i == Some(doc.selected_index(n));
        let dirty = doc.dirty();
        let slot_label = match (&doc.source, self.unit_slot) {
            (crate::doc::Source::EditBuffer, Some(k)) => format!("{:02}", k + 1),
            _ => doc.source.slot_label(),
        };

        // Header row with the slot, name, Edited pill and chain-position chip.
        let hy = rect.top() + 21.0;
        let r1 = theme::text(
            &pt,
            pos2(rect.left() + 20.0, hy),
            Align2::LEFT_CENTER,
            &slot_label,
            theme::mono(600, 22.0),
            t.accent,
        );
        let name = v.buf.name().unwrap_or("(unnamed)").to_owned();
        let r2 = theme::text(
            &pt,
            pos2(r1.right() + 12.0, hy),
            Align2::LEFT_CENTER,
            &name,
            theme::display(700, 22.0),
            t.hi,
        );
        if dirty {
            let font = theme::ui(600, 11.5);
            let tw = theme::text_width(&pt, "Edited · not stored", font.clone(), 0.0);
            let pr = Rect::from_min_size(pos2(r2.right() + 12.0, hy - 11.0), vec2(tw + 30.0, 22.0));
            controls::paint_pill(&pt, pr, Tone::Warn, "Edited · not stored", font, true, 1.0, None);
        }
        let hue = t.family("amp");
        let chip = match amp_i {
            Some(i) => format!("AMP + CAB · CHAIN POSITION {} / {n}", i + 1),
            None => format!("NO AMP · {n} / 10 BLOCKS"),
        };
        let font = theme::ui(600, 11.5);
        let cw = theme::text_width(&pt, &chip, font.clone(), 0.0) + 10.0 + 8.0 + 7.0 + 10.0;
        let cr = Rect::from_min_size(pos2(rect.right() - 20.0 - cw, hy - 12.0), vec2(cw, 24.0));
        pt.rect_filled(cr, 6.0, alpha(hue, 0.10));
        pt.rect_stroke(cr, 6.0, Stroke::new(1.0, alpha(hue, 0.30)), StrokeKind::Inside);
        pt.rect_filled(
            Rect::from_center_size(pos2(cr.left() + 14.0, cr.center().y), Vec2::splat(8.0)),
            2.0,
            hue,
        );
        theme::text(&pt, pos2(cr.left() + 25.0, cr.center().y), Align2::LEFT_CENTER, &chip, font, hue);
        if amp_selected {
            // The amp has no pedal editor, so selecting it outlines the stage.
            pt.rect_stroke(rect.shrink(0.5), 0.0, Stroke::new(1.0, t.accent), StrokeKind::Inside);
        }

        // Gear row. Both side columns are the same width, so the amp and cabinet are centred on
        // the stage.
        self.level_column(ui, geo.level_col);
        let Some(ai) = amp_i else {
            let row = geo.on_col.union(geo.level_col);
            theme::text(
                &pt,
                row.center(),
                Align2::CENTER_CENTER,
                "This preset has no amp block",
                theme::ui(500, 13.0),
                t.tertiary,
            );
            return;
        };
        let slot = chain[ai].clone();
        self.amp_on_column(ui, geo.on_col, &slot);
        self.amp_and_cab(ui, geo, &slot, v);
    }

    /// Draws the LED and lever that switch the amp on and off. The label always reads AMP ON, as
    /// the LED and the lever show the state.
    fn amp_on_column(&mut self, ui: &mut Ui, col: Rect, slot: &ChainSlot) {
        let t = p();
        let on = slot.enabled != Some(0);
        let enabled = !self.unit_busy && slot.enabled.is_some();
        let top = col.center().y - (14.0 + 10.0 + 52.0 + 10.0 + 10.0) / 2.0;
        let pt = ui.painter().clone();
        let led_c = pos2(col.center().x, top + 7.0);
        controls::led(&pt, led_c, 14.0, t.on, on);
        let sw = Rect::from_min_size(pos2(col.center().x - 15.0, top + 24.0), vec2(30.0, 52.0));
        let resp = ui.interact(
            sw.union(Rect::from_center_size(led_c, Vec2::splat(18.0))),
            Id::unique(("amp_on", &slot.key)),
            if enabled { Sense::click() } else { Sense::hover() },
        );
        pt.rect_filled(sw, 15.0, theme::hex("#0A0B0E"));
        pt.rect_stroke(
            sw,
            15.0,
            Stroke::new(1.0, if resp.hovered() { t.mid } else { theme::hex("#2B2F3A") }),
            StrokeKind::Inside,
        );
        let anim = ui.ctx().animate_bool_with_time(Id::unique(("amp_on_anim", &slot.key)), on, 0.15);
        let lever = Rect::from_min_size(
            pos2(sw.left() + 4.0, sw.top() + 4.0 + (1.0 - anim) * 20.0),
            vec2(22.0, 24.0),
        );
        shadow(&pt, lever, 11.0, 2.0, 4.0, 0.0, Color32::from_black_alpha(128));
        crate::paint::linear_rect(&pt, lever, 11.0, theme::hex("#F4F5F7"), theme::hex("#8E949D"));
        let (label, col_c) = ("AMP ON", if on { theme::hex("#8DF7B8") } else { t.tertiary });
        theme::text_sp(
            &pt,
            pos2(col.center().x, sw.bottom() + 10.0),
            Align2::CENTER_TOP,
            label,
            theme::ui(700, 10.0),
            col_c,
            0.12,
        );
        let tip = if on { "Amp on — click to turn off" } else { "Amp off — click to turn on" };
        if resp.tip(tip).on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.act(Action::ToggleBlock(slot.key.clone(), ToggleFrom::Stage));
        }
    }

    /// Draws the amp head and cabinet with their Change pills, badges and live knobs.
    fn amp_and_cab(&mut self, ui: &mut Ui, geo: &Stage, slot: &ChainSlot, v: &DocView) {
        let t = p();
        let wire = slot.wire_name.clone().unwrap_or_default();
        let model = self.model_of(slot).map(|(_, m)| m.clone());
        let on = slot.enabled != Some(0);
        let enabled = !self.unit_busy;
        // Snap to whole physical pixels so the cached gear meshes are reused from frame to frame.
        let (s, cs) = (geo.amp_scale, geo.cab_scale);
        let k = s / AMP_SCALE;
        let a = geo.amp.min;
        let snap = snap_to_pixels(a, ui.ctx().pixels_per_point()) - a;
        let body = geo.amp.translate(snap);
        let cab_r = geo.cab.translate(snap);
        let pt = ui.painter().clone();

        // Clicking the amp body opens the amp picker, while the knobs on top are live controls.
        let bresp = ui.interact(
            body,
            Id::unique(("amp_body", &slot.key)),
            if enabled { Sense::click() } else { Sense::hover() },
        );
        let badges = v.badges(&slot.key);
        let defs: Vec<ParamDef> =
            model.as_ref().map(|m| knob_params(m).cloned().collect()).unwrap_or_default();
        let mut gk: Vec<GearKnob> =
            self.gear_knobs(&badges, slot, model.as_ref()).into_iter().map(|(_, g)| g).collect();
        let mut bubble = None;
        match gear::amp_by_wire(&wire) {
            Some(a) => {
                let hits = gear::amp::layout_amp(body.min, s, gk.len()).knobs;
                bubble = self.live_knobs(ui, slot, &defs, &hits, &mut gk, enabled);
                gear::amp::paint_amp(&pt, body.min, s, a, &gk, on);
            }
            None => {
                pt.rect_filled(
                    body.shrink2(vec2(0.0, 10.0 * s)).translate(vec2(0.0, 5.0 * s)),
                    14.0 * s,
                    t.bg2,
                );
                theme::text(
                    &pt,
                    body.center(),
                    Align2::CENTER_CENTER,
                    self.model_name(slot),
                    theme::display(700, 18.0),
                    t.mid,
                );
            }
        }
        if bresp.hovered() && !bresp.is_pointer_button_down_on() {
            pt.rect_stroke(
                body.shrink2(vec2(0.0, 5.0 * s)).translate(vec2(0.0, 5.0 * s)),
                14.0 * s,
                Stroke::new(1.0, alpha(t.accent, 0.6)),
                StrokeKind::Outside,
            );
        }
        let mname = self.model_name(slot);
        if bresp
            .tip(format!("{mname} · click to change the amp"))
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
        {
            self.open_picker(slot);
        }
        if enabled
            && change_pill(
                ui,
                Id::unique("change_amp"),
                pos2(body.right() - 20.0 * k, body.top() + 17.0 * k),
                Align2::RIGHT_TOP,
                "Change amp",
                &format!("Change amp · now {mname}"),
            )
            .clicked()
        {
            self.open_picker(slot);
        }

        self.stage_cabinet(ui, slot, cab_r, cs, k, on);
        if let Some((c, d, text)) = bubble {
            value_bubble(ui.painter(), c - vec2(0.0, d / 2.0), &text);
        }
    }

    /// Draws the cabinet beside the amp with its Change cab pill and DEFAULT or CUSTOM badge. An
    /// acoustic simulation gets a placeholder instead, with no pill and no picker.
    fn stage_cabinet(&mut self, ui: &mut Ui, slot: &ChainSlot, cab_r: Rect, cs: f32, k: f32, on: bool) {
        let t = p();
        let wire = slot.wire_name.clone().unwrap_or_default();
        let enabled = !self.unit_busy;
        let pt = ui.painter().clone();
        if !compat::has_cabinet(&wire) {
            paint_no_cabinet(&pt, cab_r);
            let _ = ui
                .interact(cab_r, Id::unique(("cab_stage", &slot.key)), Sense::hover())
                .tip("Acoustic simulations don't use a cabinet");
        } else {
            let cab = slot_param(slot, "CABINET");
            let cab_name = cab.and_then(compat::cabinet_name).unwrap_or("—").to_owned();
            let cresp = ui.interact(
                cab_r,
                Id::unique(("cab_stage", &slot.key)),
                if enabled { Sense::click() } else { Sense::hover() },
            );
            // Hide the nameplate, as the Change cab pill takes its place.
            gear::cab::paint_cab_opts(&pt, cab_r.min, cs, cab.and_then(gear::cab_by_index), on, false);
            if cresp.hovered() {
                pt.rect_stroke(cab_r, 12.0 * cs, Stroke::new(1.0, alpha(t.accent, 0.6)), StrokeKind::Outside);
            }
            if cresp
                .tip(format!("{cab_name} · click to change the cabinet"))
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                self.open_cab_picker(slot);
            }
            if enabled
                && change_pill(
                    ui,
                    Id::unique("change_cab"),
                    pos2(cab_r.left() + 20.0 * k, cab_r.top() + 8.0 * k),
                    Align2::LEFT_TOP,
                    "Change cab",
                    &format!("Change cabinet · {cab_name}"),
                )
                .clicked()
            {
                self.open_cab_picker(slot);
            }
            // The badge sits bottom left, mirroring the cabinet's speaker badge.
            let default = compat::default_cabinet(&wire);
            let is_default = default.is_some() && default == cab;
            let at = pos2(cab_r.left() + 20.0 * k, cab_r.bottom() - 20.0 * k);
            let (text, fg, bg, ring, tip) = if is_default {
                (
                    "DEFAULT",
                    t.signal,
                    Color32::from_rgba_unmultiplied(10, 11, 14, 217),
                    Some(alpha(t.signal, 0.5)),
                    "Default cabinet for this amp".to_owned(),
                )
            } else {
                let d = default.and_then(compat::cabinet_name).unwrap_or("—");
                ("CUSTOM", t.mid, t.bg3, None, format!("Not the default for this amp ({d})"))
            };
            let br = controls::chip(
                &pt,
                at,
                Align2::LEFT_BOTTOM,
                text,
                theme::ui(700, 9.0),
                fg,
                bg,
                ring,
                vec2(6.0, 2.0),
                4.0,
            );
            let _ = ui.interact(br, Id::unique("cab_badge"), Sense::hover()).tip(tip);
        }
    }

    /// Draws the vertical preset level slider, which writes PRS LEVL.
    fn level_column(&mut self, ui: &mut Ui, col: Rect) {
        let t = p();
        let level = self.doc.as_ref().and_then(|d| d.buf.level());
        let enabled = level.is_some() && !self.unit_busy;
        let h = 26.0 + 10.0 + 104.0 + 10.0 + 15.0;
        let top = col.center().y - h / 2.0;
        let pt = ui.painter().clone();
        theme::text_sp(
            &pt,
            pos2(col.center().x, top),
            Align2::CENTER_TOP,
            "PRESET",
            theme::ui(700, 10.0),
            t.tertiary,
            0.12,
        );
        theme::text_sp(
            &pt,
            pos2(col.center().x, top + 13.0),
            Align2::CENTER_TOP,
            "LEVEL",
            theme::ui(700, 10.0),
            t.tertiary,
            0.12,
        );
        let track = Rect::from_min_size(pos2(col.center().x - 3.0, top + 36.0), vec2(6.0, 104.0));
        let raw = level.unwrap_or(0);
        let (resp, ev) = controls::vslider(
            ui,
            Id::unique("preset_level"),
            track,
            raw,
            RawRange { min: 0, max: 99, default: 99 },
            enabled,
        );
        let shown = ev.value.unwrap_or(raw);
        let txt = if level.is_some() { shown.to_string() } else { "--".into() };
        theme::text(
            &pt,
            pos2(col.center().x, track.bottom() + 10.0),
            Align2::CENTER_TOP,
            txt,
            theme::mono(600, 15.0),
            t.hi,
        );
        resp.tip("Preset level (PRS LEVL)");
        if let Some((value, begin)) = knob_write(&ev, level) {
            self.act(Action::SetLevel { value, begin });
        }
    }
}
