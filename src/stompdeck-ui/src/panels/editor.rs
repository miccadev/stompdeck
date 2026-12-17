// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — block editor
// Copyright (C) 2026 Micca Dev
//
// Edits the block selected on the pedalboard. A header holds the model, the ON button, tap tempo
// and block navigation. Below it the block appears as a large pedal with live knobs, next to the
// parameter table and the controller tabs from `controllers.rs`.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! `layout::editor` places the parts. The amp gets no large pedal, as its knobs are on the amp
//! stage. The parameter helpers shared with the amp stage, the pedalboard and the controller tabs
//! live here too, such as `knob_params` and `EditorApp::live_knobs`.

use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, Id, Layout, Painter, Pos2, Rect, ScrollArea, Sense, Stroke,
    StrokeKind, TextEdit, Ui, UiBuilder, Vec2, pos2, vec2,
};
use stompdeck_core::model::{ChainSlot, ModelDef, ParamDef};

use super::board_art::{PedalSwitch, SlotArt, snap_to_pixels};
use super::layout;
use crate::app::{Action, EditorApp, ToggleFrom};
use crate::doc::{DocView, SWEEP_CONTROLLERS, ctrl_badge, ctrl_by_badge, ctrl_name, link_for, slot_param};
use crate::gear::{self, GearKnob, compat};
use crate::theme::{self, alpha, p};
use crate::widgets::controls::{self, BtnKind, IconBtn};
use crate::widgets::icon;
use crate::widgets::knob::{KnobEvent, KnobState, RawRange, interact_value, value_bubble};
use crate::widgets::tooltip::{Tip, TipExt};

/// Parameter table row height.
const ROW_H: f32 = 36.0;
/// Below this table width the label and value columns get narrower.
const TIGHT_W: f32 = 470.0;

/// The parameters a block shows as knobs and table rows. That is all but the on/off switch and
/// the cabinet, which has its own row and picker.
pub(crate) fn knob_params(model: &ModelDef) -> impl Iterator<Item = &ParamDef> {
    model.params.iter().filter(|d| d.address != "ENABLE" && d.address != "CABINET")
}

/// Raw value of `def` in `slot`. Falls back to the catalogue default, then to the minimum.
pub(crate) fn param_raw(slot: &ChainSlot, def: &ParamDef) -> i64 {
    slot_param(slot, &def.address).unwrap_or(def.default.unwrap_or(def.raw_min))
}

/// The write a knob or slider event asks for, as a value and whether it begins a new undo step.
/// The value is `current` when an edit begins before the value changes.
pub(crate) fn knob_write(ev: &KnobEvent, current: Option<i64>) -> Option<(i64, bool)> {
    match ev.value {
        Some(v) => Some((v, ev.begin_edit)),
        None if ev.begin_edit => current.map(|c| (c, true)),
        None => None,
    }
}

/// Look state of a knob from its response. `live` means it takes input.
pub(crate) fn knob_state(resp: &egui::Response, live: bool) -> KnobState {
    if !live {
        KnobState::Disabled
    } else if resp.dragged() {
        KnobState::Active
    } else if resp.hovered() {
        KnobState::Hover
    } else {
        KnobState::Normal
    }
}

/// Label column width of the parameter table at table width `w`.
fn label_width(w: f32) -> f32 {
    if w < TIGHT_W { 104.0 } else { 120.0 }
}

/// State of the inline value editor, opened by clicking a value.
#[derive(Clone, Default)]
struct TypeState {
    param: String,
    text: String,
}

/// Width of a parameter row's assign chip.
const ASSIGN_W: f32 = 62.0;

/// What the cells of one parameter row share.
#[derive(Clone, Copy)]
struct ParamCell<'a> {
    slot: &'a ChainSlot,
    def: &'a ParamDef,
    /// The parameter's raw value.
    raw: i64,
    /// Base id of the row's widgets.
    id: Id,
    /// Edits are allowed.
    enabled: bool,
}

/// The selected block, as the parts of the editor need it.
struct Selected<'a> {
    slot: &'a ChainSlot,
    model: Option<&'a ModelDef>,
    /// Catalogue block name, such as "delay" or "amp".
    block: &'a str,
    /// Controller badges on this block, each with its parameter address.
    badges: &'a [(&'static str, String)],
    /// The block is on.
    on: bool,
    /// Edits are allowed because the unit is not busy.
    enabled: bool,
}

impl EditorApp {
    /// Draws the editor row for the selected block. `geo` comes from `layout::editor`.
    pub fn editor(&mut self, ui: &mut Ui, geo: &layout::Editor, v: &DocView) {
        let Some(doc) = &self.doc else { return };
        let chain = &v.chain;
        let idx = doc.selected_index(chain.len());
        let Some(slot) = chain.get(idx).cloned() else { return };
        let model = self.model_of(&slot).map(|(_, m)| m.clone());
        let block = self.block_name(&slot);
        let badges = v.badges(&slot.key);
        let sel = Selected {
            slot: &slot,
            model: model.as_ref(),
            block: &block,
            badges: &badges,
            on: slot.enabled != Some(0),
            enabled: !self.unit_busy,
        };
        self.editor_header(ui, geo.header, &sel, idx, chain.len());
        // The amp's knobs are on its head on the amp stage, so the layout gives it no pedal.
        if let Some((col, art, s)) = geo.pedal {
            self.big_pedal(ui, col, art, s, &sel);
        }
        self.param_table(ui, geo.table, &sel);
        self.controller_tabs(ui, geo.tabs, v);
    }

    /// The header, with the block's family and slot, the model dropdown and the ON button on the
    /// left, and tap tempo, Reset and block navigation on the right.
    fn editor_header(&mut self, ui: &mut Ui, header: Rect, sel: &Selected, idx: usize, n: usize) {
        let Selected { slot, model, block, on, enabled, .. } = *sel;
        let t = p();
        let mut h =
            ui.new_child(UiBuilder::new().max_rect(header).layout(Layout::left_to_right(Align::Center)));
        h.spacing_mut().item_spacing.x = 10.0;
        let (chip_r, _) = h.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
        h.painter().rect_filled(chip_r, 3.0, t.family(block));
        let ctx_label = format!("{} · SLOT {}", theme::family_label(block).to_uppercase(), idx + 1);
        let (lr, _) = h.allocate_exact_size(
            vec2(theme::text_width(h.painter(), &ctx_label, theme::ui(700, 11.0), 0.14) + 4.0, 20.0),
            Sense::hover(),
        );
        theme::text_sp(
            h.painter(),
            pos2(lr.left(), lr.center().y),
            Align2::LEFT_CENTER,
            &ctx_label,
            theme::ui(700, 11.0),
            t.family_text(block),
            0.14,
        );
        // EQ and Volume have one fixed model, so they get a plain label instead of a picker.
        let mname = self.model_name(slot);
        let font = theme::display(600, 15.0);
        if compat::is_fixed(block) {
            let mw = theme::text_width(h.painter(), &mname, font.clone(), 0.0) + 4.0;
            let (mr, _) = h.allocate_exact_size(vec2(mw, 30.0), Sense::hover());
            theme::text(h.painter(), pos2(mr.left(), mr.center().y), Align2::LEFT_CENTER, &mname, font, t.hi);
        } else {
            let mw = theme::text_width(h.painter(), &mname, font.clone(), 0.0) + 12.0 * 2.0 + 20.0;
            let (mr, mresp) =
                h.allocate_exact_size(vec2(mw, 30.0), if enabled { Sense::click() } else { Sense::hover() });
            h.painter().rect_filled(mr, 8.0, if mresp.hovered() { t.bg3 } else { t.bg2 });
            h.painter().rect_stroke(mr, 8.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
            theme::text(
                h.painter(),
                pos2(mr.left() + 12.0, mr.center().y),
                Align2::LEFT_CENTER,
                &mname,
                font,
                t.hi,
            );
            icon::paint(
                h.painter(),
                "chevron-down",
                Rect::from_center_size(pos2(mr.right() - 16.0, mr.center().y), Vec2::splat(14.0)),
                t.tertiary,
                1.4,
            );
            let tip = if block == "amp" { "Change amp…" } else { "Change model…" };
            if mresp.tip(tip).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.open_picker(slot);
            }
        }
        // Volume has no on/off.
        if compat::has_enable(block)
            && slot.enabled.is_some()
            && controls::on_button(&mut h, Id::unique(("onsw", &slot.key)), on, enabled).clicked()
        {
            self.act(Action::ToggleBlock(slot.key.clone(), ToggleFrom::Editor));
        }
        let has_tap = model.is_some_and(|m| m.param("TIME").is_some() && m.param("TAP DIV").is_some());
        h.with_layout(Layout::right_to_left(Align::Center), |h| {
            h.spacing_mut().item_spacing.x = 6.0;
            if controls::icon_button_sized(
                h,
                "chevron-right",
                "Next block",
                "Ctrl+→",
                IconBtn { enabled: idx + 1 < n, ..Default::default() },
                30.0,
                16.0,
            )
            .clicked()
            {
                self.act(Action::SelectBlock(idx + 1));
            }
            if controls::icon_button_sized(
                h,
                "chevron-left",
                "Previous block",
                "Ctrl+←",
                IconBtn { enabled: idx > 0, ..Default::default() },
                30.0,
                16.0,
            )
            .clicked()
            {
                self.act(Action::SelectBlock(idx.saturating_sub(1)));
            }
            h.add_space(4.0);
            if controls::button(h, BtnKind::Ghost, Some("restore"), "Reset", 30.0, enabled && model.is_some())
                .tip("Set every knob of this block to its default")
                .clicked()
            {
                self.act(Action::ResetBlock(slot.key.clone()));
            }
            if has_tap {
                self.tap_pill(h, slot, model, enabled);
            }
        });
    }

    /// The TAP pill, which shows the tempo and taps it on a click.
    fn tap_pill(&mut self, ui: &mut Ui, slot: &ChainSlot, model: Option<&ModelDef>, enabled: bool) {
        let t = p();
        let bpm = self.tap.bpm.map_or("— BPM".to_owned(), |b| format!("{b:.0} BPM"));
        let f1 = theme::display(700, 12.5);
        let f2 = theme::mono(600, 12.0);
        let w1 = theme::text_width(ui.painter(), "TAP", f1.clone(), 0.04);
        let w2 = theme::text_width(ui.painter(), &bpm, f2.clone(), 0.0);
        let (r, resp) = ui.allocate_exact_size(
            vec2(14.0 + w1 + 8.0 + w2 + 14.0, 30.0),
            if enabled { Sense::click() } else { Sense::hover() },
        );
        let pt = ui.painter();
        let down = resp.is_pointer_button_down_on();
        let fill = if !enabled {
            alpha(t.accent, 0.4)
        } else if down {
            theme::hex("#C8471A")
        } else if resp.hovered() {
            theme::hex("#FF7A40")
        } else {
            t.accent
        };
        if enabled {
            crate::paint::glow_rect(pt, r, 15.0, alpha(t.accent, 0.25), 8.0);
        }
        pt.rect_filled(r, 15.0, fill);
        theme::text_sp(
            pt,
            pos2(r.left() + 14.0, r.center().y),
            Align2::LEFT_CENTER,
            "TAP",
            f1,
            t.on_accent,
            0.04,
        );
        theme::text(pt, pos2(r.right() - 14.0, r.center().y), Align2::RIGHT_CENTER, &bpm, f2, t.on_accent);
        let div = model
            .and_then(|m| m.param("TAP DIV"))
            .and_then(|d| Some(self.fmt_raw(d, slot_param(slot, "TAP DIV")?)))
            .unwrap_or_default();
        let time = model
            .and_then(|m| m.param("TIME"))
            .and_then(|d| Some(self.fmt_raw(d, slot_param(slot, "TIME")?)))
            .unwrap_or_default();
        if resp
            .tip(Tip::new("Tap tempo").keys(&["T"]).detail(format!("{div} · {time}")))
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
        {
            self.tap_tempo();
        }
    }

    /// Draws the large pedal at scale `s` in the `art` rectangle of column `col`. Its footswitch
    /// and LED switch the block, as on the pedalboard. Controller badges are left to the
    /// pedalboard and the controller tabs.
    fn big_pedal(&mut self, ui: &mut Ui, col: Rect, art: Rect, s: f32, sel: &Selected) {
        let Selected { slot, model, block, on, enabled, .. } = *sel;
        let SlotArt::Pedal(f) = self.slot_art(slot) else { return };
        // Snap to whole physical pixels, so the cached gear meshes are reused frame to frame.
        let tl = snap_to_pixels(art.min, ui.ctx().pixels_per_point());
        let defs: Vec<ParamDef> = model.map(|m| knob_params(m).cloned().collect()).unwrap_or_default();
        let mut gk: Vec<GearKnob> = self.gear_knobs(&[], slot, model).into_iter().map(|(_, g)| g).collect();
        let hits = gear::pedal::layout_pedal(tl, s, &f, gk.len()).knobs;
        let bubble = self.live_knobs(ui, slot, &defs, &hits, &mut gk, enabled);
        let pt = ui.painter_at(col.expand(4.0));
        let has_switch = compat::has_enable(block) && slot.enabled.is_some();
        gear::pedal::paint_pedal_opts(&pt, tl, s, &f, &gk, on, compat::has_enable(block));
        #[cfg(test)]
        {
            self.hooks.big_pedal = Some(crate::app::PaintedPedal {
                key: slot.key.clone(),
                on,
                led: compat::has_enable(block),
                rect: Rect::from_min_size(tl, art.size()),
            });
        }
        // Volume has no on/off, so its footswitch does nothing and the cursor stays as it is.
        if has_switch {
            let sw = PedalSwitch::of(tl, s, &f);
            let sense = if enabled { Sense::click() } else { Sense::hover() };
            let name = self.model_name(slot);
            let tip = if on { "On — click to turn off" } else { "Off — click to turn on" };
            let parts = [("bigfs", sw.foot_rect(), Some(sw.foot)), ("bigled", sw.led.expand(6.0), None)];
            for (what, rect, circle) in parts {
                let resp = ui.interact(rect, Id::unique((what, &slot.key)), sense);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, on, &name));
                // The footswitch is circular, so the corners of its box do not count.
                let inside = |pos: Option<Pos2>| match (circle, pos) {
                    (Some((c, r)), Some(pos)) => pos.distance(c) <= r,
                    _ => true,
                };
                let hot = resp.hovered() && inside(resp.hover_pos());
                let clicked = resp.clicked() && inside(resp.interact_pointer_pos());
                if hot && enabled {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if hot {
                    resp.tip(Tip::new(tip).keys(&["Space"]));
                }
                if clicked {
                    self.act(Action::ToggleBlock(slot.key.clone(), ToggleFrom::EditorPedal));
                }
            }
        }
        if let Some((c, d, text)) = bubble {
            value_bubble(ui.painter(), c - vec2(0.0, d / 2.0), &text);
        }
    }

    /// Makes the gear knobs live, so dragging, the wheel or the keys write the parameter.
    /// `hits[i]` is the knob for `defs[i]`, and `gk` is updated in place. Returns the centre,
    /// diameter and text of the value bubble for the knob being dragged, or for the one the
    /// expression pedal is moving.
    pub(crate) fn live_knobs(
        &mut self,
        ui: &mut Ui,
        slot: &ChainSlot,
        defs: &[ParamDef],
        hits: &[(Pos2, f32)],
        gk: &mut [GearKnob],
        enabled: bool,
    ) -> Option<(Pos2, f32, String)> {
        let mut bubble = None;
        for (i, (c, d)) in hits.iter().enumerate() {
            let Some(def) = defs.get(i) else { continue };
            let Some(g) = gk.get_mut(i) else { continue };
            let r = Rect::from_center_size(*c, Vec2::splat(*d));
            let id = Id::unique(("gk", &slot.key, &def.address));
            let resp = ui.interact(r, id, if enabled { Sense::click_and_drag() } else { Sense::hover() });
            let raw = param_raw(slot, def);
            let range = RawRange::from(def);
            if enabled {
                let ev = interact_value(ui, &resp, raw, range, 200.0, true);
                if let Some((value, begin)) = knob_write(&ev, Some(raw)) {
                    self.act(Action::SetParam {
                        key: slot.key.clone(),
                        param: def.address.clone(),
                        value,
                        begin,
                    });
                }
                if let Some(v) = ev.value {
                    g.v = range.norm(v);
                }
            }
            g.state = knob_state(&resp, enabled);
            g.focused = resp.has_focus();
            let shown = range.at(g.v);
            let text = self.fmt_raw(def, shown);
            resp.widget_info(|| {
                egui::WidgetInfo::slider(enabled, shown as f64, crate::labels::label(&def.address))
            });
            if resp.dragged() || (bubble.is_none() && self.pedal_moving(&slot.key, &def.address)) {
                // Dragged here, or moved by the unit's expression pedal.
                bubble = Some((*c, *d, text.clone()));
            }
            let tip = Tip::new(format!("{} · {text}", crate::labels::label(&def.address)))
                .detail(format!(
                    "{}–{} · drag, wheel or ←/→",
                    self.fmt_raw(def, def.raw_min),
                    self.fmt_raw(def, def.raw_max)
                ))
                .above();
            let resp = resp.tip(tip).on_hover_cursor(if enabled {
                CursorIcon::ResizeVertical
            } else {
                CursorIcon::NotAllowed
            });
            self.param_context_menu(&resp, slot, def);
        }
        bubble
    }

    /// Formats `raw` the way `def` displays it, or as a plain number without a catalogue.
    pub(crate) fn fmt_raw(&self, def: &ParamDef, raw: i64) -> String {
        self.catalog.as_ref().map_or(raw.to_string(), |c| crate::fmt::value(c, def, raw))
    }

    /// Whether a pedal or the LFO can sweep parameter `address` of `slot`.
    fn sweepable(slot: &ChainSlot, address: &str) -> bool {
        slot.wire_name.as_deref().is_some_and(|w| compat::sweep_targets(w).iter().any(|p| p == address))
    }

    /// Menu items assigning parameter `address` of `slot` to a pedal or the LFO.
    fn assign_sweep_items(&mut self, ui: &mut Ui, slot: &ChainSlot, address: &str, prefix: &str) {
        if !Self::sweepable(slot, address) {
            return;
        }
        for c in SWEEP_CONTROLLERS {
            if ui.button(format!("{prefix}{} ({})", ctrl_name(c), ctrl_badge(c))).clicked() {
                self.act(Action::Assign { ctrl: c.into(), link: Some(link_for(slot, address)) });
            }
        }
    }

    /// Context menu of a knob or table row, to assign, reset or copy the value.
    fn param_context_menu(&mut self, resp: &egui::Response, slot: &ChainSlot, def: &ParamDef) {
        let s2 = slot.clone();
        let d2 = def.clone();
        let sweepable = Self::sweepable(slot, &def.address);
        resp.context_menu(|ui| {
            if sweepable {
                self.assign_sweep_items(ui, &s2, &d2.address, "Assign to ");
                ui.separator();
            }
            if ui.add_enabled(d2.default.is_some(), egui::Button::new("Reset parameter")).clicked()
                && let Some(dv) = d2.default
            {
                self.act(Action::SetParam {
                    key: s2.key.clone(),
                    param: d2.address.clone(),
                    value: dv,
                    begin: true,
                });
            }
            if ui.button("Copy value").clicked() {
                let raw = slot_param(&s2, &d2.address).unwrap_or(0);
                ui.ctx().copy_text(self.fmt_raw(&d2, raw));
            }
        });
    }

    /// The parameter table card, with one row per knob parameter and a cabinet row for amps.
    fn param_table(&mut self, ui: &mut Ui, rect: Rect, sel: &Selected) {
        let t = p();
        ui.painter().rect_filled(rect, 12.0, t.bg1);
        ui.painter().rect_stroke(rect, 12.0, Stroke::new(1.0, t.line_soft), StrokeKind::Inside);
        let inner = rect.shrink2(vec2(16.0, 6.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)));
        let Some(model) = sel.model else {
            child.add_space(16.0);
            child.label(theme::rt(
                "This model is unknown to the editor. Its values are shown on the pedalboard only.",
                theme::ui(400, 13.0),
                t.tertiary,
            ));
            return;
        };
        let defs: Vec<ParamDef> = knob_params(model).cloned().collect();
        // Not from the parameter list, because the catalogue lists CABINET on acoustic amps too.
        let has_cab = sel.slot.wire_name.as_deref().is_some_and(compat::has_cabinet);
        let fill = t.family(sel.block);
        ScrollArea::vertical().id_salt(("ptable", &sel.slot.key)).auto_shrink([false, false]).show(
            &mut child,
            |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for def in &defs {
                    self.param_row(ui, sel, def, fill);
                }
                if has_cab {
                    self.cab_row(ui, sel.slot, sel.enabled);
                }
            },
        );
    }

    /// One table row with the label, the control, the typed value and the assign chip.
    fn param_row(&mut self, ui: &mut Ui, sel: &Selected, def: &ParamDef, fill: Color32) {
        let Selected { slot, badges, enabled, .. } = *sel;
        let t = p();
        let w = ui.available_width();
        let (r, row_resp) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::click());
        let pt = ui.painter().clone();
        pt.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, t.line_row));
        // The label cell. The row's tooltip shows the device key.
        let tight = w < TIGHT_W;
        let label_w = label_width(w);
        let label =
            theme::ellipsize(&pt, &crate::labels::label(&def.address), theme::ui(600, 13.0), label_w - 8.0);
        theme::text(
            &pt,
            pos2(r.left(), r.center().y),
            Align2::LEFT_CENTER,
            label,
            theme::ui(600, 13.0),
            t.hi,
        );
        let row_resp = row_resp.tip(Tip::new(crate::labels::label(&def.address)).detail(def.address.clone()));
        let raw = param_raw(slot, def);
        let assign_w = ASSIGN_W;
        let value_w = if tight { 66.0 } else { 78.0 };
        let labels: Option<Vec<String>> =
            self.catalog.as_ref().and_then(|c| c.enum_labels(def)).map(<[String]>::to_vec);
        // Choice controls already show the value, so they get no value cell and take its width.
        let is_enum = labels.is_some();
        let ctrl_right =
            if is_enum { r.right() - assign_w - 12.0 } else { r.right() - value_w - assign_w - 16.0 };
        let ctrl = Rect::from_min_max(pos2(r.left() + label_w, r.top()), pos2(ctrl_right, r.bottom()));
        let id = Id::unique(("prow", &slot.key, &def.address));
        let cell = ParamCell { slot, def, raw, id, enabled };
        self.param_control(ui, &cell, labels, ctrl, fill);
        // Continuous parameters get a value cell that takes a typed value on a click.
        if !is_enum {
            let vr = Rect::from_min_size(
                pos2(r.right() - assign_w - 8.0 - value_w, r.top()),
                vec2(value_w, r.height()),
            );
            self.param_value_cell(ui, &pt, &cell, vr, value_w);
        }
        self.param_assign_chip(ui, &pt, &cell, r, badges);
        self.param_context_menu(&row_resp, slot, def);
    }

    /// The control cell of a parameter row. Up to five options get a segmented choice, more get a
    /// dropdown, and a continuous value gets a slider.
    fn param_control(
        &mut self,
        ui: &mut Ui,
        cell: &ParamCell,
        labels: Option<Vec<String>>,
        ctrl: Rect,
        fill: Color32,
    ) {
        let ParamCell { slot, def, raw, id, enabled } = *cell;
        let t = p();
        let pt = ui.painter().clone();
        let range = RawRange::from(def);
        match labels {
            Some(l) if l.len() <= 5 => {
                let sel = usize::try_from(raw - def.raw_min).ok();
                let seg_r = Rect::from_center_size(ctrl.center(), vec2(ctrl.width(), 26.0));
                let mut c = ui.new_child(UiBuilder::new().max_rect(seg_r));
                if let Some(i) = controls::segmented(&mut c, id, &l, sel, seg_r.size(), t.inset, enabled) {
                    self.act(Action::SetParam {
                        key: slot.key.clone(),
                        param: def.address.clone(),
                        value: def.raw_min + i as i64,
                        begin: true,
                    });
                }
            }
            Some(l) => {
                let sel = usize::try_from(raw - def.raw_min)
                    .ok()
                    .and_then(|i| l.get(i).cloned())
                    .unwrap_or_default();
                // Fit the longest option plus the chevron and padding.
                let font = egui::TextStyle::Button.resolve(ui.style());
                let longest =
                    l.iter().map(|s| theme::text_width(&pt, s, font.clone(), 0.0)).fold(0.0f32, f32::max);
                let dd_w = (longest + 48.0).clamp(140.0, 320.0).min(ctrl.width());
                let dd = Rect::from_min_size(pos2(ctrl.left(), ctrl.center().y - 13.0), vec2(dd_w, 26.0));
                let mut c = ui.new_child(UiBuilder::new().max_rect(dd));
                c.add_enabled_ui(enabled, |c| {
                    egui::ComboBox::from_id_salt(id)
                        .selected_text(sel)
                        .width(dd_w - c.spacing().icon_width - c.spacing().button_padding.x * 2.0)
                        .truncate()
                        .show_ui(c, |ui| {
                            for (i, name) in l.iter().enumerate() {
                                if ui.selectable_label(raw - def.raw_min == i as i64, name).clicked() {
                                    self.act(Action::SetParam {
                                        key: slot.key.clone(),
                                        param: def.address.clone(),
                                        value: def.raw_min + i as i64,
                                        begin: true,
                                    });
                                }
                            }
                        });
                });
            }
            None => {
                let sr = Rect::from_center_size(ctrl.center(), vec2(ctrl.width(), 20.0));
                let (_, ev) = controls::slider(
                    ui,
                    id,
                    sr,
                    raw,
                    range,
                    fill,
                    6.0,
                    14.0,
                    enabled,
                    crate::fmt::is_bipolar(def),
                );
                if let Some(v) = ev.value {
                    self.act(Action::SetParam {
                        key: slot.key.clone(),
                        param: def.address.clone(),
                        value: v,
                        begin: ev.begin_edit,
                    });
                }
            }
        }
    }

    /// The value cell of a continuous parameter, which becomes a text field while a value is typed.
    /// Enter sets the value, and Esc or leaving the field cancels. A value that cannot be read
    /// flashes.
    fn param_value_cell(&mut self, ui: &mut Ui, pt: &Painter, cell: &ParamCell, vr: Rect, value_w: f32) {
        let ParamCell { slot, def, raw, id, enabled } = *cell;
        let t = p();
        let type_id = Id::unique("typing");
        let mut typing: Option<TypeState> = ui.data(|d| d.get_temp(type_id));
        let editing_this = typing.as_mut().filter(|s| s.param == format!("{}/{}", slot.key, def.address));
        if let Some(st) = editing_this {
            let er = Rect::from_center_size(vr.center(), vec2(value_w, 24.0));
            let resp = ui.put(
                er,
                TextEdit::singleline(&mut st.text)
                    .font(theme::mono(600, 13.0))
                    .align(Align2::RIGHT_CENTER)
                    .desired_width(value_w),
            );
            resp.request_focus();
            let (enter, esc) =
                ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
            if enter {
                if let Some(v) = self.catalog.as_ref().and_then(|c| crate::fmt::parse(c, def, &st.text)) {
                    self.act(Action::SetParam {
                        key: slot.key.clone(),
                        param: def.address.clone(),
                        value: v,
                        begin: true,
                    });
                } else {
                    ui.data_mut(|d| d.insert_temp(Id::unique(("flash", &def.address)), ui.input(|i| i.time)));
                }
                ui.data_mut(|d| d.remove::<TypeState>(type_id));
            } else if esc || resp.lost_focus() {
                ui.data_mut(|d| d.remove::<TypeState>(type_id));
            } else {
                let st = st.clone();
                ui.data_mut(|d| d.insert_temp(type_id, st));
            }
        } else {
            let text = self.fmt_raw(def, raw);
            let flash_t: Option<f64> = ui.data(|d| d.get_temp(Id::unique(("flash", &def.address))));
            let now = ui.input(|i| i.time);
            let col = if flash_t.is_some_and(|f| now - f < 0.3) { t.danger } else { t.hi };
            theme::text(
                pt,
                pos2(vr.right(), vr.center().y),
                Align2::RIGHT_CENTER,
                &text,
                theme::mono(600, 13.0),
                col,
            );
            let vresp =
                ui.interact(vr, id.with("val"), if enabled { Sense::click() } else { Sense::hover() });
            if vresp.tip("Click to type a value").on_hover_cursor(CursorIcon::Text).clicked() {
                ui.data_mut(|d| {
                    d.insert_temp(
                        type_id,
                        TypeState {
                            param: format!("{}/{}", slot.key, def.address),
                            text: text
                                .trim_end_matches(|c: char| c.is_alphabetic() || c == ' ' || c == '%')
                                .to_owned(),
                        },
                    )
                });
            }
        }
    }

    /// The assign chip of a parameter row. It shows the controller's badge, or "Assign" on a
    /// parameter a controller can sweep, and its menu assigns or unassigns. Other parameters get
    /// no chip.
    fn param_assign_chip(
        &mut self,
        ui: &mut Ui,
        pt: &Painter,
        cell: &ParamCell,
        r: Rect,
        badges: &[(&'static str, String)],
    ) {
        let ParamCell { slot, def, id, enabled, .. } = *cell;
        let t = p();
        let assigned = badges.iter().find(|(_, p)| *p == def.address).map(|(b, _)| *b);
        if assigned.is_none() && !Self::sweepable(slot, &def.address) {
            // Choice parameters and others that no controller can target get no chip.
            return;
        }
        let assign_w = ASSIGN_W;
        let ar = Rect::from_center_size(pos2(r.right() - assign_w / 2.0, r.center().y), vec2(assign_w, 22.0));
        let aresp = ui.interact(ar, id.with("assign"), if enabled { Sense::click() } else { Sense::hover() });
        match assigned {
            Some(b) => {
                pt.rect_filled(ar, 11.0, t.signal_tint);
                theme::text(pt, ar.center(), Align2::CENTER_CENTER, b, theme::ui(600, 10.5), t.signal);
            }
            None => {
                pt.rect_stroke(
                    ar,
                    11.0,
                    Stroke::new(1.0, if aresp.hovered() { t.mid } else { t.line }),
                    StrokeKind::Inside,
                );
                theme::text(
                    pt,
                    ar.center(),
                    Align2::CENTER_CENTER,
                    "Assign",
                    theme::ui(600, 10.5),
                    t.tertiary,
                );
            }
        }
        let s2 = slot.clone();
        let d2 = def.clone();
        egui::Popup::menu(&aresp).show(|ui| {
            self.assign_sweep_items(ui, &s2, &d2.address, "");
            if let Some(b) = assigned {
                ui.separator();
                if let Some(c) = ctrl_by_badge(b)
                    && ui.button(format!("Unassign {b}")).clicked()
                {
                    self.act(Action::Assign { ctrl: c.into(), link: None });
                }
            }
        });
    }

    /// The cabinet row of an amp, with a thumbnail, the name and a DEFAULT or CUSTOM chip. A click
    /// opens the picker.
    fn cab_row(&mut self, ui: &mut Ui, slot: &ChainSlot, enabled: bool) {
        let t = p();
        let w = ui.available_width();
        let (r, resp) =
            ui.allocate_exact_size(vec2(w, ROW_H), if enabled { Sense::click() } else { Sense::hover() });
        let pt = ui.painter().clone();
        if resp.hovered() {
            pt.rect_filled(r, 6.0, t.bg2);
        }
        pt.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, t.line_row));
        theme::text(
            &pt,
            pos2(r.left(), r.center().y),
            Align2::LEFT_CENTER,
            "Cabinet",
            theme::ui(600, 13.0),
            t.hi,
        );
        let cab = slot_param(slot, "CABINET");
        let label_w = label_width(w);
        let thumb = Rect::from_min_size(pos2(r.left() + label_w, r.center().y - 14.0), Vec2::splat(28.0));
        gear::cab::paint_cab(&pt, thumb.min, 28.0 / gear::CAB_BASE, cab.and_then(gear::cab_by_index), true);
        let name = cab.and_then(compat::cabinet_name).unwrap_or("—");
        let nr = theme::text(
            &pt,
            pos2(thumb.right() + 10.0, r.center().y),
            Align2::LEFT_CENTER,
            name,
            theme::ui(600, 13.0),
            t.hi,
        );
        let wire = slot.wire_name.as_deref().unwrap_or_default();
        let default = compat::default_cabinet(wire);
        let (chip, fg, bg) = if default.is_some() && default == cab {
            ("DEFAULT", t.signal, t.signal_tint)
        } else {
            ("CUSTOM", t.mid, t.bg3)
        };
        controls::chip(
            &pt,
            pos2(nr.right() + 8.0, r.center().y),
            Align2::LEFT_CENTER,
            chip,
            theme::ui(700, 9.0),
            fg,
            bg,
            None,
            vec2(6.0, 2.0),
            4.0,
        );
        icon::paint(
            &pt,
            "chevron-right",
            Rect::from_center_size(pos2(r.right() - 12.0, r.center().y), Vec2::splat(16.0)),
            t.tertiary,
            1.4,
        );
        if resp.on_hover_cursor(CursorIcon::PointingHand).tip("Change cabinet…").clicked() {
            self.open_cab_picker(slot);
        }
    }
}
