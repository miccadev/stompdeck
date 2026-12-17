// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — controller tabs
// Copyright (C) 2026 Micca Dev
//
// Draws the card beside the parameter table that links the unit's controllers to blocks and
// parameters. It covers footswitches A, B and C, the expression pedal with its toe switch, LFO 1
// and, when the chain has a wah, the wah's pedal settings.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Footswitches and the V-Switch turn a block on and off. EXP, EXP 2 and the LFO sweep one
//! parameter between MIN and MAX. The Wah tab only appears when a wah is in the chain.
//!
//! The Wah tab's MIN and MAX are the fields of the pedal controller linked to the wah's `PEDAL`.
//! On most factory presets that is EXP 2, `altTreadle`, with the V-Switch on the wah's `ENABLE`.
//! LEVEL and PEDAL are the wah block's own parameters.

use eframe::egui::{
    self, Align2, Color32, CursorIcon, Id, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2,
    vec2,
};
use stompdeck_core::model::{ChainSlot, Controller, ParamDef};

use super::editor::{knob_state, knob_write, param_raw};
use crate::app::{Action, EditorApp, ToggleFrom};
use crate::doc::{DocView, SWITCH_CONTROLLERS, ctrl_name, link_for, parse_target, target_options};
use crate::paint::dashed_rrect;
use crate::theme::{self, no_tint, p};
use crate::widgets::icon;
use crate::widgets::knob::{KnobEvent, KnobLook, KnobStyle, RawRange, interact_value, paint_knob};
use crate::widgets::tooltip::TipExt;
use crate::widgets::{colours, controls};

/// The selected controller tab, kept while the app runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CtrlTab {
    #[default]
    Stomp,
    Expression,
    Lfo,
    Wah,
}

/// Expression tab modes with their controllers, for the pedal, the alternate pedal and the toe
/// switch.
const EXP_MODES: [(&str, &str); 3] = [("EXP", "treadle"), ("EXP 2", "altTreadle"), ("V-Switch", "ctrlVSw")];
const TAB_H: f32 = 36.0;
/// Small knob diameter.
const KNOB_D: f32 = 34.0;
/// Knob range when the target parameter is unknown.
const RANGE_0_99: RawRange = RawRange { min: 0, max: 99, default: 0 };

/// Integer field `k` of controller `c`, such as MIN, MAX, SPEED or WAVEFORM.
fn field(c: Option<&Controller>, k: &str) -> Option<i64> {
    c?.fields.iter().find(|(f, _)| f == k).and_then(|(_, v)| v.as_i64())
}

/// A button that looks like a dropdown. `muted` draws the text as a placeholder.
fn dropdown(
    ui: &mut Ui,
    id: Id,
    r: Rect,
    text: &str,
    color: Color32,
    muted: bool,
    enabled: bool,
) -> Response {
    let t = p();
    let resp = ui.interact(r, id, if enabled { Sense::click() } else { Sense::hover() });
    let pt = ui.painter();
    pt.rect_filled(r, 6.0, if resp.hovered() && enabled { t.bg3 } else { t.inset });
    pt.rect_stroke(r, 6.0, Stroke::new(1.0, t.line_soft), StrokeKind::Inside);
    let font = theme::ui(600, 12.0);
    let tt = theme::ellipsize(pt, text, font.clone(), r.width() - 32.0);
    theme::text(
        pt,
        pos2(r.left() + 9.0, r.center().y),
        Align2::LEFT_CENTER,
        tt,
        font,
        if muted { t.tertiary } else { color },
    );
    icon::paint(
        pt,
        "chevron-down",
        Rect::from_center_size(pos2(r.right() - 13.0, r.center().y), Vec2::splat(12.0)),
        t.tertiary,
        1.4,
    );
    resp.on_hover_cursor(if enabled { CursorIcon::PointingHand } else { CursorIcon::NotAllowed })
}

/// A small knob with its label above and its value below. With `raw` at `None` it is disabled
/// and shows a dash.
// The arguments are independent inputs, and a struct would only rename them.
#[allow(clippy::too_many_arguments)]
fn small_knob(
    ui: &mut Ui,
    id: Id,
    c: Pos2,
    label: &str,
    raw: Option<i64>,
    range: RawRange,
    text: &dyn Fn(i64) -> String,
    enabled: bool,
) -> KnobEvent {
    let t = p();
    let pt = ui.painter().clone();
    theme::text_sp(
        &pt,
        pos2(c.x, c.y - KNOB_D / 2.0 - 5.0),
        Align2::CENTER_BOTTOM,
        label,
        theme::ui(700, 9.5),
        t.tertiary,
        0.1,
    );
    let r = Rect::from_center_size(c, Vec2::splat(KNOB_D));
    let live = enabled && raw.is_some();
    let resp = ui.interact(r, id, if live { Sense::click_and_drag() } else { Sense::hover() });
    let cur = raw.unwrap_or(range.min);
    let ev = if live { interact_value(ui, &resp, cur, range, 200.0, true) } else { KnobEvent::default() };
    let shown = ev.value.unwrap_or(cur);
    let look = KnobLook {
        style: KnobStyle::Skirt,
        state: knob_state(&resp, live),
        focused: resp.has_focus(),
        ..Default::default()
    };
    paint_knob(&pt, c, KNOB_D, range.norm(shown), &look, no_tint);
    let vt = if raw.is_some() { text(shown) } else { "—".into() };
    theme::text(
        &pt,
        pos2(c.x, c.y + KNOB_D / 2.0 + 5.0),
        Align2::CENTER_TOP,
        &vt,
        theme::mono(500, 11.5),
        if raw.is_some() { t.hi } else { t.tertiary },
    );
    let _ = resp.on_hover_cursor(if live { CursorIcon::ResizeVertical } else { CursorIcon::Default });
    ev
}

impl EditorApp {
    /// Draws the controller tabs card in the editor.
    pub fn controller_tabs(&mut self, ui: &mut Ui, rect: Rect, v: &DocView) {
        let t = p();
        self.hover_ctrl_target = None;
        let pt = ui.painter().clone();
        pt.rect_filled(rect, 12.0, t.bg1);
        pt.rect_stroke(rect, 12.0, Stroke::new(1.0, t.line_soft), StrokeKind::Inside);
        let wah = v.chain.iter().find(|s| self.block_name(s) == "wah").cloned();
        let mut tabs =
            vec![(CtrlTab::Stomp, "Stomp"), (CtrlTab::Expression, "Expression"), (CtrlTab::Lfo, "LFO")];
        if wah.is_some() {
            tabs.push((CtrlTab::Wah, "Wah"));
        } else if self.ctrl_tab == CtrlTab::Wah {
            self.ctrl_tab = CtrlTab::Stomp;
        }
        // Equal-width tabs. The selected one is bold with an accent underline.
        let bar = Rect::from_min_size(rect.min, vec2(rect.width(), TAB_H));
        pt.hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, t.line_soft));
        let w = (bar.width() - 16.0) / tabs.len() as f32;
        for (i, (tab, label)) in tabs.iter().enumerate() {
            let r = Rect::from_min_size(pos2(bar.left() + 8.0 + i as f32 * w, bar.top()), vec2(w, TAB_H));
            let resp = ui
                .interact(r, Id::unique(("ctab", i)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let sel = self.ctrl_tab == *tab;
            let (font, col) = if sel {
                (theme::ui(600, 12.5), t.hi)
            } else if resp.hovered() {
                (theme::ui(500, 12.5), t.hi)
            } else {
                (theme::ui(500, 12.5), t.mid)
            };
            theme::text(&pt, r.center(), Align2::CENTER_CENTER, *label, font, col);
            if sel {
                pt.rect_filled(
                    Rect::from_min_max(
                        pos2(r.left() + 10.0, r.bottom() - 2.0),
                        pos2(r.right() - 10.0, r.bottom()),
                    ),
                    1.0,
                    t.accent,
                );
            }
            if resp.clicked() {
                self.ctrl_tab = *tab;
            }
        }
        let body = Rect::from_min_max(
            pos2(rect.left() + 12.0, bar.bottom() + 10.0),
            pos2(rect.right() - 12.0, rect.bottom() - 10.0),
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
        child.set_clip_rect(body.expand(2.0).intersect(ui.clip_rect()));
        let ui = &mut child;
        match self.ctrl_tab {
            CtrlTab::Stomp => self.stomp_tab(ui, body, v),
            CtrlTab::Expression => self.expression_tab(ui, body, v),
            CtrlTab::Lfo => self.lfo_tab(ui, body, v),
            CtrlTab::Wah => {
                if let Some(w) = &wah {
                    self.wah_tab(ui, body, v, w);
                }
            }
        }
    }

    /// Target menu with "No link" first, then the blocks in chain order. Sweep controllers get
    /// each model's `sweep_targets`, which never include CABINET. Footswitches and the V-Switch
    /// get the blocks that have an on/off switch, so never Volume.
    fn target_menu(&mut self, ui: &mut Ui, v: &DocView, ctrl: &str) {
        if ui.button("No link").clicked() {
            self.act(Action::Assign { ctrl: ctrl.into(), link: None });
        }
        ui.separator();
        let switch = SWITCH_CONTROLLERS.contains(&ctrl);
        for (slot, targets) in target_options(&v.chain, ctrl) {
            let name = self.model_name(slot);
            let hue = p().family(&self.block_name(slot));
            if switch {
                if ui.button(theme::rt(format!("■ {name} · On / Off"), theme::ui(500, 13.0), hue)).clicked()
                {
                    self.act(Action::Assign { ctrl: ctrl.into(), link: Some(link_for(slot, "ENABLE")) });
                }
                continue;
            }
            ui.menu_button(theme::rt(format!("■ {name}"), theme::ui(500, 13.0), hue), |ui| {
                for a in targets {
                    if ui.button(crate::labels::label(a)).clicked() {
                        self.act(Action::Assign { ctrl: ctrl.into(), link: Some(link_for(slot, a)) });
                    }
                }
            });
        }
    }

    /// The chain slot and parameter that controller `c` targets.
    fn ctrl_target(v: &DocView, c: Option<&Controller>) -> Option<(ChainSlot, String)> {
        let (k, param) = parse_target(c?.target.as_deref()?)?;
        Some((v.slot(&k)?.clone(), param))
    }

    /// Catalogue definition of parameter `param` of `slot`'s model.
    fn param_def(&self, slot: &ChainSlot, param: &str) -> Option<ParamDef> {
        self.model_of(slot).and_then(|(_, m)| m.param(param).cloned())
    }

    /// Formats `raw` the way `def` displays it, or as a plain number without a definition.
    fn fmt_def(&self, def: Option<&ParamDef>, raw: i64) -> String {
        def.map_or_else(|| raw.to_string(), |d| self.fmt_raw(d, raw))
    }

    /// Block and parameter dropdowns for the sweep controller `ctrl`.
    fn target_dropdowns(&mut self, ui: &mut Ui, r: Rect, v: &DocView, ctrl: &str, c: Option<&Controller>) {
        let target = Self::ctrl_target(v, c);
        let enabled = !self.unit_busy;
        let bw = (r.width() - 8.0) * 0.55;
        let br = Rect::from_min_size(r.min, vec2(bw, r.height()));
        let prr = Rect::from_min_max(pos2(br.right() + 8.0, r.top()), r.max);
        let (btext, bcol) = match &target {
            Some((s, _)) => (self.model_name(s), p().family(&self.block_name(s))),
            None => ("No link".to_owned(), p().tertiary),
        };
        let resp = dropdown(ui, Id::unique(("tblock", ctrl)), br, &btext, bcol, target.is_none(), enabled)
            .tip(format!("Target block{}", pedal_note(ctrl, target.as_ref().map(|(_, p)| p.as_str()))));
        let cur_param = target.as_ref().map(|(_, p)| p.clone());
        egui::Popup::menu(&resp).show(|ui| {
            if ui.button("No link").clicked() {
                self.act(Action::Assign { ctrl: ctrl.into(), link: None });
            }
            ui.separator();
            for (slot, targets) in target_options(&v.chain, ctrl) {
                let hue = p().family(&self.block_name(slot));
                if ui
                    .button(theme::rt(format!("■ {}", self.model_name(slot)), theme::ui(500, 13.0), hue))
                    .clicked()
                {
                    // Keep the parameter when the new block has it, else its first target.
                    let param = cur_param.as_ref().filter(|p| targets.contains(p)).or(targets.first());
                    if let Some(param) = param {
                        self.act(Action::Assign { ctrl: ctrl.into(), link: Some(link_for(slot, param)) });
                    }
                }
            }
        });
        let ptext = cur_param.as_deref().map_or("Parameter".to_owned(), crate::labels::label);
        let resp = dropdown(
            ui,
            Id::unique(("tparam", ctrl)),
            prr,
            &ptext,
            p().hi,
            target.is_none(),
            enabled && target.is_some(),
        )
        .tip(format!("Target parameter{}", pedal_note(ctrl, cur_param.as_deref())));
        if let Some((slot, _)) = &target {
            let opts: Vec<String> = target_options(&v.chain, ctrl)
                .into_iter()
                .find(|(s, _)| s.key == slot.key)
                .map(|(_, t)| t.to_vec())
                .unwrap_or_default();
            egui::Popup::menu(&resp).show(|ui| {
                for a in &opts {
                    if ui
                        .selectable_label(cur_param.as_deref() == Some(a.as_str()), crate::labels::label(a))
                        .clicked()
                    {
                        self.act(Action::Assign { ctrl: ctrl.into(), link: Some(link_for(slot, a)) });
                    }
                }
            });
        }
        if ui.rect_contains_pointer(r)
            && let Some((s, _)) = &target
        {
            self.hover_ctrl_target = Some(s.key.clone());
        }
    }

    /// MIN / MAX knobs of sweep controller `ctrl`, in the target's display format.
    fn min_max_knobs(&mut self, ui: &mut Ui, cs: [Pos2; 2], v: &DocView, ctrl: &str, c: Option<&Controller>) {
        let target = Self::ctrl_target(v, c);
        let def = target.as_ref().and_then(|(s, p)| self.param_def(s, p));
        let range = def.as_ref().map_or(RANGE_0_99, |d| RawRange {
            min: d.raw_min,
            max: d.raw_max,
            default: d.raw_min,
        });
        let live = !self.unit_busy;
        for (which, at) in ["MIN", "MAX"].into_iter().zip(cs) {
            let raw = if target.is_some() { field(c, which) } else { None };
            let ev = small_knob(
                ui,
                Id::unique(("mm", ctrl, which)),
                at,
                which,
                raw,
                range,
                &|x| self.fmt_def(def.as_ref(), x),
                live,
            );
            if let Some((value, begin)) = knob_write(&ev, raw) {
                self.act(Action::CtrlField { ctrl: ctrl.into(), field: which.into(), value, begin });
            }
        }
    }

    // ---- Stomp ----------------------------------------------------------------------------------

    /// One row per footswitch, with its cap, the block it switches and that block's LED.
    fn stomp_tab(&mut self, ui: &mut Ui, body: Rect, v: &DocView) {
        let t = p();
        let gap = 8.0;
        let row_h = ((body.height() - 2.0 * gap) / 3.0).clamp(30.0, 50.0);
        for (i, letter) in ["A", "B", "C"].into_iter().enumerate() {
            let ctrl = format!("ctrl{letter}");
            let c = v.ctrl(&ctrl).cloned();
            let r = Rect::from_min_size(
                pos2(body.left(), body.top() + i as f32 * (row_h + gap)),
                vec2(body.width(), row_h),
            );
            let target = Self::ctrl_target(v, c.as_ref());
            let row = ui.interact(
                r,
                Id::unique(("fsrow", letter)),
                if self.unit_busy { Sense::hover() } else { Sense::click() },
            );
            let pt = ui.painter().clone();
            pt.rect_filled(r, 10.0, if row.hovered() { t.bg3 } else { t.bg2 });
            let cap_d = (row_h - 16.0).min(34.0);
            let cap_c = pos2(r.left() + 8.0 + cap_d / 2.0, r.center().y);
            let cap = ui.interact(
                Rect::from_center_size(cap_c, Vec2::splat(cap_d)),
                Id::unique(("fs", letter)),
                if self.unit_busy { Sense::hover() } else { Sense::click() },
            );
            controls::footswitch(&pt, cap_c, cap_d, letter, cap.is_pointer_button_down_on());
            let tx = cap_c.x + cap_d / 2.0 + 12.0;
            let led_c = pos2(r.right() - 16.0, r.center().y);
            let maxw = led_c.x - 12.0 - tx;
            let (name, on) = match &target {
                Some((s, _)) => (self.model_name(s), s.enabled != Some(0)),
                None => ("Not assigned".to_owned(), false),
            };
            let nt = theme::ellipsize(&pt, &name, theme::ui(600, 13.0), maxw);
            theme::text(
                &pt,
                pos2(tx, r.center().y - 8.0),
                Align2::LEFT_CENTER,
                nt,
                theme::ui(600, 13.0),
                if target.is_some() { t.hi } else { t.tertiary },
            );
            let sub = if target.is_some() { "On / Off" } else { "Click to assign" };
            theme::text(
                &pt,
                pos2(tx, r.center().y + 9.0),
                Align2::LEFT_CENTER,
                sub,
                theme::ui(400, 11.5),
                t.mid,
            );
            controls::led(&pt, led_c, 8.0, t.on, on && target.is_some());
            if (row.hovered() || cap.hovered())
                && let Some((s, _)) = &target
            {
                self.hover_ctrl_target = Some(s.key.clone());
            }
            let cap = cap
                .tip(format!("{} — {name}\nClick: toggle the target block.", ctrl_name(&ctrl)))
                .on_hover_cursor(CursorIcon::PointingHand);
            if cap.clicked()
                && let Some((s, _)) = &target
                && s.enabled.is_some()
            {
                self.act(Action::ToggleBlock(s.key.clone(), ToggleFrom::Controllers));
            }
            let row = row
                .tip(format!("{}: choose the block it switches", ctrl_name(&ctrl)))
                .on_hover_cursor(CursorIcon::PointingHand);
            egui::Popup::menu(&row).show(|ui| self.target_menu(ui, v, &ctrl));
        }
    }

    // ---- Expression -----------------------------------------------------------------------------

    fn expression_tab(&mut self, ui: &mut Ui, body: Rect, v: &DocView) {
        let t = p();
        let seg = Rect::from_min_size(body.min, vec2(body.width(), 26.0));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(seg));
        let opts: Vec<String> = EXP_MODES.iter().map(|(l, _)| (*l).to_owned()).collect();
        if let Some(i) = controls::segmented(
            &mut c,
            Id::unique("exp_mode"),
            &opts,
            Some(self.exp_mode),
            seg.size(),
            theme::hex("#0A0B0E"),
            true,
        ) {
            self.exp_mode = i;
        }
        let ctrl = EXP_MODES[self.exp_mode.min(2)].1;
        let cc = v.ctrl(ctrl).cloned();
        let row = Rect::from_min_size(pos2(body.left(), seg.bottom() + 10.0), vec2(body.width(), 28.0));
        if ctrl == "ctrlVSw" {
            // The toe switch has one on/off target.
            let target = Self::ctrl_target(v, cc.as_ref());
            let (text, col) = match &target {
                Some((s, _)) => {
                    (format!("{} · On / Off", self.model_name(s)), p().family(&self.block_name(s)))
                }
                None => ("No link".to_owned(), t.tertiary),
            };
            let resp =
                dropdown(ui, Id::unique("vsw_target"), row, &text, col, target.is_none(), !self.unit_busy)
                    .tip("Block the V-Switch toggles");
            egui::Popup::menu(&resp).show(|ui| self.target_menu(ui, v, ctrl));
            let on = target.as_ref().is_some_and(|(s, _)| s.enabled != Some(0));
            let pt = ui.painter().clone();
            let y = row.bottom() + 18.0;
            controls::led(&pt, pos2(body.left() + 4.0, y), 8.0, t.on, on);
            theme::text(
                &pt,
                pos2(body.left() + 14.0, y),
                Align2::LEFT_CENTER,
                if on { "Target is on" } else { "Target is off" },
                theme::ui(400, 11.5),
                t.mid,
            );
            let note = "Press the toe switch to turn the target on or off. The pedal then drives EXP 2.";
            let g = pt.layout(note.to_owned(), theme::ui(400, 11.5), t.tertiary, body.width());
            pt.galley(pos2(body.left(), y + 14.0), g, t.tertiary);
            if ui.rect_contains_pointer(row)
                && let Some((s, _)) = &target
            {
                self.hover_ctrl_target = Some(s.key.clone());
            }
            return;
        }
        self.target_dropdowns(ui, row, v, ctrl, cc.as_ref());
        let ky = row.bottom() + 16.0 + 12.0 + KNOB_D / 2.0;
        let cs = [pos2(body.left() + body.width() * 0.3, ky), pos2(body.left() + body.width() * 0.7, ky)];
        self.min_max_knobs(ui, cs, v, ctrl, cc.as_ref());
    }

    // ---- LFO ------------------------------------------------------------------------------------

    fn lfo_tab(&mut self, ui: &mut Ui, body: Rect, v: &DocView) {
        let t = p();
        let c = v.ctrl("lfo1").cloned();
        let assigned = c.as_ref().and_then(|c| c.target.as_ref()).is_some();
        if !assigned {
            // Without a link, show a dashed button to assign a parameter.
            let r = Rect::from_min_size(body.min, vec2(body.width(), 56.0));
            let resp = ui.interact(
                r,
                Id::unique("lfo_assign"),
                if self.unit_busy { Sense::hover() } else { Sense::click() },
            );
            let pt = ui.painter().clone();
            if resp.hovered() {
                pt.rect_filled(r, 10.0, t.bg2);
            }
            dashed_rrect(&pt, r, 10.0, 6.0, 4.0, 1.5, colours::SECONDARY_RING);
            icon::paint(
                &pt,
                "lfo",
                Rect::from_center_size(pos2(r.left() + 22.0, r.center().y), Vec2::splat(16.0)),
                t.tertiary,
                1.8,
            );
            theme::text(
                &pt,
                pos2(r.left() + 40.0, r.center().y),
                Align2::LEFT_CENTER,
                "+ Assign a parameter…",
                theme::ui(600, 12.5),
                t.accent_light,
            );
            let g = pt.layout(
                "LFO 1 sweeps one parameter of a block between MIN and MAX.".to_owned(),
                theme::ui(400, 11.5),
                t.tertiary,
                body.width(),
            );
            pt.galley(pos2(body.left(), r.bottom() + 10.0), g, t.tertiary);
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            egui::Popup::menu(&resp).show(|ui| self.target_menu(ui, v, "lfo1"));
            return;
        }
        let row = Rect::from_min_size(body.min, vec2(body.width(), 28.0));
        self.target_dropdowns(ui, row, v, "lfo1", c.as_ref());
        let ky = row.bottom() + 16.0 + 12.0 + KNOB_D / 2.0;
        let xs = [0.18, 0.5, 0.82].map(|f| body.left() + body.width() * f);
        self.min_max_knobs(ui, [pos2(xs[0], ky), pos2(xs[1], ky)], v, "lfo1", c.as_ref());
        // SPEED shows its raw value from 0 to 199, as its mapping to Hz is not known.
        let speed = field(c.as_ref(), "SPEED");
        let ev = small_knob(
            ui,
            Id::unique("lfo_speed"),
            pos2(xs[2], ky),
            "SPEED",
            speed,
            RawRange { min: 0, max: 199, default: 0 },
            &|x| x.to_string(),
            !self.unit_busy,
        );
        if let Some((value, begin)) = knob_write(&ev, speed) {
            self.act(Action::CtrlField { ctrl: "lfo1".into(), field: "SPEED".into(), value, begin });
        }
        if let Some(w) = field(c.as_ref(), "WAVEFORM") {
            let wr =
                Rect::from_min_size(pos2(body.left(), ky + KNOB_D / 2.0 + 26.0), vec2(body.width(), 26.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(wr));
            let opts = vec!["Triangle".to_owned(), "Sine".into(), "Square".into()];
            if let Some(i) = controls::segmented(
                &mut child,
                Id::unique("lfo_wave"),
                &opts,
                usize::try_from(w).ok(),
                wr.size(),
                theme::hex("#0A0B0E"),
                !self.unit_busy,
            ) {
                self.act(Action::CtrlField {
                    ctrl: "lfo1".into(),
                    field: "WAVEFORM".into(),
                    value: i as i64,
                    begin: true,
                });
            }
        }
    }

    // ---- Wah ------------------------------------------------------------------------------------

    fn wah_tab(&mut self, ui: &mut Ui, body: Rect, v: &DocView, wah: &ChainSlot) {
        let t = p();
        // The pedal controller that drives the wah's PEDAL, which is EXP 2 on most factory presets.
        let driver = ["altTreadle", "treadle"]
            .into_iter()
            .find(|c| Self::ctrl_target(v, v.ctrl(c)).is_some_and(|(s, p)| s.key == wah.key && p == "PEDAL"));
        let pt = ui.painter().clone();
        let cap_y = body.top() + 8.0;
        match driver {
            Some(d) => {
                let label =
                    if d == "altTreadle" { "Driven by EXP 2 (alt pedal)" } else { "Driven by EXP (pedal)" };
                theme::text(
                    &pt,
                    pos2(body.left(), cap_y),
                    Align2::LEFT_CENTER,
                    label,
                    theme::ui(500, 11.5),
                    t.mid,
                );
            }
            None => {
                theme::text(
                    &pt,
                    pos2(body.left(), cap_y),
                    Align2::LEFT_CENTER,
                    "No pedal drives the wah",
                    theme::ui(500, 11.5),
                    t.tertiary,
                );
                let br = Rect::from_min_size(pos2(body.right() - 96.0, cap_y - 11.0), vec2(96.0, 22.0));
                let resp = ui.interact(
                    br,
                    Id::unique("wah_link"),
                    if self.unit_busy { Sense::hover() } else { Sense::click() },
                );
                pt.rect_stroke(
                    br,
                    11.0,
                    Stroke::new(1.0, if resp.hovered() { t.accent } else { t.line }),
                    StrokeKind::Inside,
                );
                theme::text(
                    &pt,
                    br.center(),
                    Align2::CENTER_CENTER,
                    "Link EXP 2",
                    theme::ui(600, 11.0),
                    t.accent_light,
                );
                if resp
                    .tip("Assign the alt pedal (EXP 2) to the wah's PEDAL")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    self.act(Action::Assign {
                        ctrl: "altTreadle".into(),
                        link: Some(link_for(wah, "PEDAL")),
                    });
                }
            }
        }
        let ky = cap_y + 14.0 + 14.0 + KNOB_D / 2.0;
        let xs = [0.125, 0.375, 0.625, 0.875].map(|f| body.left() + body.width() * f);
        match driver {
            Some(d) => {
                let dc = v.ctrl(d).cloned();
                self.min_max_knobs(ui, [pos2(xs[0], ky), pos2(xs[1], ky)], v, d, dc.as_ref());
            }
            None => {
                for (i, l) in ["MIN", "MAX"].into_iter().enumerate() {
                    let _ = small_knob(
                        ui,
                        Id::unique(("wah_mm", l)),
                        pos2(xs[i], ky),
                        l,
                        None,
                        RANGE_0_99,
                        &|x| x.to_string(),
                        false,
                    );
                }
            }
        }
        // LEVEL, in dB, and PEDAL are the wah block's own parameters.
        for (i, (label, param)) in [("LEVEL", "WAH LEVL"), ("PEDAL", "PEDAL")].into_iter().enumerate() {
            let def = self.param_def(wah, param);
            let raw = def.as_ref().map(|d| param_raw(wah, d));
            let range = def.as_ref().map_or(RANGE_0_99, RawRange::from);
            let ev = small_knob(
                ui,
                Id::unique(("wah_p", param)),
                pos2(xs[2 + i], ky),
                label,
                raw,
                range,
                &|x| self.fmt_def(def.as_ref(), x),
                !self.unit_busy,
            );
            if let Some((value, begin)) = knob_write(&ev, raw) {
                self.act(Action::SetParam { key: wah.key.clone(), param: param.into(), value, begin });
            }
        }
        // The V-Switch row, which usually turns the wah on and off.
        let vy = ky + KNOB_D / 2.0 + 30.0;
        let vsw = Self::ctrl_target(v, v.ctrl("ctrlVSw"));
        let linked = vsw.as_ref().is_some_and(|(s, p)| s.key == wah.key && p == "ENABLE");
        let r = Rect::from_min_size(pos2(body.left(), vy), vec2(body.width(), 30.0));
        let resp = ui.interact(
            r,
            Id::unique("wah_vsw"),
            if self.unit_busy { Sense::hover() } else { Sense::click() },
        );
        pt.rect_filled(r, 8.0, if resp.hovered() { t.bg3 } else { t.bg2 });
        controls::led(&pt, pos2(r.left() + 14.0, r.center().y), 8.0, t.on, wah.enabled != Some(0));
        let text = match (&vsw, linked) {
            (_, true) => "V-Switch toggles the wah".to_owned(),
            (Some((s, _)), false) => format!("V-Switch toggles {}", self.model_name(s)),
            (None, _) => "V-Switch not linked".to_owned(),
        };
        theme::text(
            &pt,
            pos2(r.left() + 28.0, r.center().y),
            Align2::LEFT_CENTER,
            text,
            theme::ui(500, 12.0),
            if linked { t.hi } else { t.mid },
        );
        icon::paint(
            &pt,
            "chevron-down",
            Rect::from_center_size(pos2(r.right() - 14.0, r.center().y), Vec2::splat(12.0)),
            t.tertiary,
            1.4,
        );
        let resp =
            resp.tip("Block the V-Switch (pedal toe) toggles").on_hover_cursor(CursorIcon::PointingHand);
        egui::Popup::menu(&resp).show(|ui| self.target_menu(ui, v, "ctrlVSw"));
        if ui.rect_contains_pointer(body) {
            self.hover_ctrl_target = Some(wah.key.clone());
        }
    }
}

/// Tooltip detail for the expression pedal links. The unit sends nothing while the pedal moves,
/// so the editor polls the linked value itself with `pedal_poll`. The wah's PEDAL holds the pedal
/// position and is followed. Other targets may not report their value, so the tooltip says that
/// the editor may not show it.
pub(crate) fn pedal_note(ctrl: &str, param: Option<&str>) -> &'static str {
    match (ctrl, param) {
        ("treadle" | "altTreadle", Some("PEDAL")) => {
            "\nThe pedal sweeps it between MIN and MAX on the unit, and the editor follows it."
        }
        ("treadle" | "altTreadle", _) => {
            "\nThe pedal sweeps it between MIN and MAX on the unit. The knob in the editor may \
             stay still while the pedal moves."
        }
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::pedal_note;

    /// The wah's PEDAL is followed and its tooltip says so. The tooltips of other pedal targets
    /// warn that the editor may not show them, and switches add nothing.
    #[test]
    fn pedal_tooltips_say_what_the_editor_can_show() {
        for ctrl in ["treadle", "altTreadle"] {
            assert!(pedal_note(ctrl, Some("PEDAL")).contains("the editor follows it"));
            assert!(!pedal_note(ctrl, Some("PEDAL")).contains("cannot"));
            assert!(pedal_note(ctrl, Some("VOLUME")).contains("may stay still"));
            assert!(pedal_note(ctrl, None).contains("may stay still"));
        }
        assert_eq!(pedal_note("ctrlVSw", Some("ENABLE")), "");
        assert_eq!(pedal_note("lfo1", Some("SPEED")), "");
    }
}
