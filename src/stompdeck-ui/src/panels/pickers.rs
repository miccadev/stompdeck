// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — model and cabinet pickers
// Copyright (C) 2026 Micca Dev
//
// The windows for choosing an amp, an effect model or a cabinet from a strip of cards. A click
// auditions the choice on the unit while connected. Use keeps it and Cancel restores the original.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Only one picker is open at a time. It floats and snaps to the screen edges, or docks over the
//! editor row. The items come from `crate::picker`, already filtered to what fits the slot. Clicks
//! go through `Action::PickerApply`, and each picker is one undo step.

use std::f32::consts::FRAC_PI_2;

use eframe::egui::{
    self, Align2, Color32, Context, CornerRadius, CursorIcon, Id, Key, Modifiers, Order, Painter, Pos2, Rect,
    Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2, vec2,
};
use stompdeck_core::model::ChainSlot;

use super::board_art::fallback_finish;
use super::editor::knob_params;
use super::layout::PEDAL_BASE_H;
use crate::app::{Action, EditorApp, PickerState};
use crate::doc::slot_param;
use crate::gear::{self, GearKnob, compat};
use crate::picker::{self, PickItem};
use crate::settings::PickerPlace;
use crate::theme::{self, alpha, p};
use crate::widgets::colours;
use crate::widgets::controls::{self, BtnKind};
use crate::widgets::icon;
use crate::widgets::tooltip::{Tip, TipExt};

/// Footer hint while connected, when clicks audition on the unit.
const HINT_LIVE: &str = "Click to audition on the unit · double-click to use · drag the title bar to move";
/// Footer hint while not connected, when clicks only change the editor's copy.
const HINT_OFFLINE: &str = "Click to select · double-click to use (editor only) · drag the title bar to move";

const TITLE_H: f32 = 42.0;
const CHIPS_H: f32 = 44.0;
const FOOTER_H: f32 = 50.0;
const PAD: f32 = 14.0;
const STRIP_PAD: f32 = 8.0;
const CARD_GAP: f32 = 12.0;
const CARD_PAD: f32 = 10.0;
/// Width of the column with each speaker group's upright label in the cabinet strip.
const GROUP_W: f32 = 22.0;
/// Height of the strip's scrollbar.
const BAR_H: f32 = 14.0;
/// A floating window within this distance of a screen edge snaps to it.
const SNAP: f32 = 12.0;
/// Scale of the gear drawings on the cards.
const AMP_ART: f32 = 0.44;
const CAB_ART: f32 = 0.66;
const PEDAL_ART: f32 = 0.5;

/// Art box height of the cards of picker `kind`.
fn art_h(kind: &str) -> f32 {
    match kind {
        "amp" => gear::amp_size(AMP_ART).y,
        "cab" => gear::cab_size(CAB_ART).y,
        _ => PEDAL_BASE_H * PEDAL_ART,
    }
}

/// Card height, from the padding, the art, the name line and the group line.
fn card_h(kind: &str) -> f32 {
    CARD_PAD + art_h(kind) + 8.0 + 18.0 + 14.0 + CARD_PAD
}

/// Keeps a window of `size` inside `screen`, and snaps it to an edge within `SNAP` points.
fn place_window(pos: Pos2, size: Vec2, screen: Rect) -> Pos2 {
    let max = (screen.max - size).max(screen.min);
    let mut x = pos.x.clamp(screen.left(), max.x);
    let mut y = pos.y.clamp(screen.top(), max.y);
    if x - screen.left() < SNAP {
        x = screen.left();
    } else if max.x - x < SNAP {
        x = max.x;
    }
    if y - screen.top() < SNAP {
        y = screen.top();
    } else if max.y - y < SNAP {
        y = max.y;
    }
    pos2(x, y)
}

/// Strip layout in content coordinates.
struct StripLayout {
    /// Left edge and width of each card.
    cards: Vec<(f32, f32)>,
    /// Position and text of the label where a new speaker group starts. Cabinets only.
    labels: Vec<(f32, String)>,
    /// Total width.
    width: f32,
}

/// Lays out cards of `widths` for `items`, with a label column before each group if `groups`.
fn strip_layout(items: &[&PickItem], widths: &[f32], groups: bool) -> StripLayout {
    let mut cards = Vec::with_capacity(items.len());
    let mut labels = Vec::new();
    let mut x = 0.0;
    let mut last: Option<&str> = None;
    for (item, w) in items.iter().zip(widths) {
        if groups && last != Some(item.group.as_str()) {
            if last.is_some() {
                x += CARD_GAP - 4.0;
            }
            labels.push((x, item.group.clone()));
            x += GROUP_W;
            last = Some(item.group.as_str());
        }
        cards.push((x, *w));
        x += w + CARD_GAP;
    }
    let width = if items.is_empty() { 0.0 } else { x - CARD_GAP };
    StripLayout { cards, labels, width }
}

impl EditorApp {
    /// Opens the model picker for `slot`. EQ and Volume have one fixed model and get none.
    pub fn open_picker(&mut self, slot: &ChainSlot) {
        let block = self.block_name(slot);
        if self.unit_busy || compat::is_fixed(&block) {
            return;
        }
        self.show_picker(PickerState {
            slot_key: slot.key.clone(),
            block,
            chosen: slot.wire_name.clone(),
            orig: slot.wire_name.clone(),
            orig_cab: slot_param(slot, "CABINET"),
            ..Default::default()
        });
    }

    /// Opens the cabinet picker for amp `slot`. Clicks, menus and keys all come through here, so
    /// this is where amps without a cabinet, such as the acoustic models, are turned away.
    pub fn open_cab_picker(&mut self, slot: &ChainSlot) {
        if self.unit_busy || !slot.wire_name.as_deref().is_some_and(compat::has_cabinet) {
            return;
        }
        let cab = slot_param(slot, "CABINET");
        self.show_picker(PickerState {
            slot_key: slot.key.clone(),
            block: "cabinet".into(),
            cabinet: true,
            chosen: cab.map(|c| c.to_string()),
            orig: cab.map(|c| c.to_string()),
            orig_cab: cab,
            ..Default::default()
        });
    }

    /// Opens `st` in place of any open picker, at the same spot, keeping what the old one
    /// changed. Reopening the same picker leaves it as it is.
    fn show_picker(&mut self, mut st: PickerState) {
        st.opened_at = self.now();
        st.reveal = true;
        match self.picker.take() {
            Some(old) if old.slot_key == st.slot_key && old.cabinet == st.cabinet => {
                self.picker = Some(old);
                return;
            }
            Some(old) => {
                st.pos = old.pos;
                st.docked = old.docked;
                self.picker_summary(&old);
            }
            None => {
                let place = self.picker_places.get(st.kind()).cloned().unwrap_or_default();
                st.pos = place.pos.map(|[x, y]| pos2(x, y));
                st.docked = place.docked;
            }
        }
        self.picker = Some(st);
    }

    /// Knobs at their catalogue defaults for the card art of amps, and of pedals that list no
    /// `knobs`.
    fn catalog_knobs(&self, wire: &str) -> Vec<GearKnob> {
        let Some((_, m)) = self.catalog.as_ref().and_then(|c| c.model_by_wire_name(wire)) else {
            return Vec::new();
        };
        knob_params(m)
            .map(|d| {
                let span = (d.raw_max - d.raw_min).max(1) as f32;
                GearKnob {
                    label: crate::labels::short(&d.address),
                    v: (d.default.unwrap_or(d.raw_min) - d.raw_min) as f32 / span,
                    detent: crate::fmt::is_bipolar(d),
                    ..Default::default()
                }
            })
            .collect()
    }

    /// Remembers where picker `pk` was and whether it was docked, for the next one of its kind.
    fn remember_picker(&mut self, pk: &PickerState) {
        self.picker_places
            .insert(pk.kind().to_owned(), PickerPlace { pos: pk.pos.map(|q| [q.x, q.y]), docked: pk.docked });
    }

    /// Title and context line of picker `pk` for `slot`. The cabinet picker names the amp's
    /// model, `amp_wire`.
    fn picker_title(&self, pk: &PickerState, slot: &ChainSlot, amp_wire: &str) -> (String, String) {
        let at =
            self.doc.as_ref().and_then(|d| d.chain_keys().iter().position(|k| *k == slot.key)).unwrap_or(0)
                + 1;
        match pk.kind() {
            "amp" => {
                let n = self.doc.as_ref().map_or(0, |d| d.chain_keys().len());
                let (lbl, name) = self.doc.as_ref().map_or((String::new(), String::new()), |d| {
                    (d.source.slot_label(), d.buf.name().unwrap_or("").to_owned())
                });
                (
                    "Choose amp".to_owned(),
                    format!("for {lbl} {name} · amp + cab at chain position {at} / {n}"),
                )
            }
            "cab" => (picker::cabinet_title(&self.model_name(slot), amp_wire), String::new()),
            _ => (
                format!("Choose {} pedal", theme::family_label(&pk.block).to_lowercase()),
                format!("for slot {at} · replaces {}", self.model_name(slot)),
            ),
        }
    }

    /// Draws the open picker window, if any. It sits above the main area and is not modal.
    pub fn picker_window(&mut self, ctx: &Context) {
        let Some(mut pk) = self.picker.clone() else { return };
        let Some(cat) = &self.catalog else { return };
        let t = p();
        let kind = pk.kind();
        // A reorder, an undo or a switch to an amp without a cabinet can take the slot away from
        // the picker. Close it then, keeping what was applied.
        let slot = self.doc.as_ref().and_then(|d| d.chain().into_iter().find(|s| s.key == pk.slot_key));
        let valid = slot.as_ref().is_some_and(|s| {
            let block = self.block_name(s);
            if pk.cabinet {
                block == "amp" && s.wire_name.as_deref().is_some_and(compat::has_cabinet)
            } else {
                block == pk.block
            }
        });
        let Some(slot) = slot.filter(|_| valid) else {
            self.picker = None;
            self.picker_summary(&pk);
            return;
        };
        let amp_wire = slot.wire_name.clone().unwrap_or_default();
        let items =
            if pk.cabinet { picker::cabinet_items(&amp_wire) } else { picker::model_items(cat, &pk.block) };
        let groups = picker::groups(&items);
        let shown = picker::filter(&items, &pk.search, pk.sub.as_deref());
        let current = self.picker_current(&pk);
        let default_cab =
            pk.cabinet.then(|| compat::default_cabinet(&amp_wire).map(|c| c.to_string())).flatten();
        let live = self.is_ready();

        let ch = card_h(kind);
        let (pos, size, screen) = self.picker_geometry(ctx, &mut pk, ch);
        let pf = PickerFrame {
            kind,
            slot: &slot,
            amp_wire: &amp_wire,
            items: &items,
            groups: &groups,
            shown: &shown,
            current,
            default_cab,
            live,
            ch,
            search_id: Id::unique("pk_search"),
            pos,
            size,
            screen,
        };
        let (mut cancel, mut use_it) = picker_keys(ctx, &mut pk, &pf, self.dialog.is_none());

        let rise = if self.reduce_motion {
            1.0
        } else {
            ((self.now() - pk.opened_at) / 0.16).clamp(0.0, 1.0) as f32
        };
        egui::Area::new(Id::unique("picker_win"))
            .order(Order::Foreground)
            .fixed_pos(pos)
            .constrain(false)
            .show(ctx, |ui| {
                ui.multiply_opacity(rise);
                let (win, _) = ui.allocate_exact_size(size, Sense::click());
                let pt = ui.painter().clone();
                crate::paint::shadow(&pt, win, 14.0, 30.0, 70.0, 0.0, Color32::from_black_alpha(178));
                pt.rect_filled(win, 14.0, t.bg1);

                let title = self.picker_title_bar(ui, &pt, win, &mut pk, &pf, &mut cancel);
                let chips = self.picker_chips(ui, &pt, win, title.bottom(), &mut pk, &pf);
                if self.picker_strip(ui, &pt, win, chips.bottom(), &mut pk, &pf) {
                    use_it = true;
                }
                let (used, cancelled) = picker_footer(ui, &pt, win, &pk, &pf);
                use_it |= used;
                cancel |= cancelled;
                pt.rect_stroke(win, 14.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
            });
        if rise < 1.0 {
            ctx.request_repaint();
        }
        if self.picker.is_some() {
            self.picker = Some(pk);
        }
        if cancel {
            self.act(Action::PickerCancel);
        } else if use_it {
            self.act(Action::PickerUse);
        }
    }

    /// Size and place of the window. A docked picker covers the editor row at full width. A
    /// floating one stays on the screen and remembers its place in `pk`.
    fn picker_geometry(&self, ctx: &Context, pk: &mut PickerState, ch: f32) -> (Pos2, Vec2, Rect) {
        let screen = ctx.content_rect();
        let h = TITLE_H + CHIPS_H + ch + 2.0 * STRIP_PAD + BAR_H + 10.0 + FOOTER_H;
        let dock = self.dock_rect.filter(|_| pk.docked);
        let w = match dock {
            Some(d) => d.width(),
            None => 1240.0_f32.min(screen.width() - 40.0).max(720.0_f32.min(screen.width())),
        };
        let size = vec2(w, h);
        let pos = match dock {
            Some(d) => pos2(d.left(), d.top().min(screen.bottom() - h).max(screen.top())),
            None => place_window(
                pk.pos.unwrap_or(pos2(screen.center().x - w / 2.0, screen.bottom() - h - 72.0)),
                size,
                screen,
            ),
        };
        if dock.is_none() {
            pk.pos = Some(pos);
        }
        (pos, size, screen)
    }

    /// Draws the title bar with its grip, title, search field, Dock and close buttons. Dragging
    /// it moves the window and floats a docked picker. Returns its rect.
    fn picker_title_bar(
        &mut self,
        ui: &mut Ui,
        pt: &Painter,
        win: Rect,
        pk: &mut PickerState,
        pf: &PickerFrame,
        cancel: &mut bool,
    ) -> Rect {
        let t = p();
        let (w, pos, size, screen) = (pf.size.x, pf.pos, pf.size, pf.screen);
        let (slot, amp_wire, items, search_id) = (pf.slot, pf.amp_wire, pf.items, pf.search_id);
        let title = Rect::from_min_size(win.min, vec2(w, TITLE_H));
        let drag = ui.interact(title, Id::unique("pk_title"), Sense::drag());
        pt.rect_filled(title, CornerRadius { nw: 14, ne: 14, sw: 0, se: 0 }, t.bg2);
        pt.hline(title.x_range(), title.bottom() - 0.5, Stroke::new(1.0, t.line_soft));
        for (dx, dy) in [(0.0, -4.0), (0.0, 0.0), (0.0, 4.0), (4.0, -4.0), (4.0, 0.0), (4.0, 4.0)] {
            pt.circle_filled(pos2(title.left() + 16.0 + dx, title.center().y + dy), 1.2, t.tertiary);
        }
        let (ttl, ctx_text) = self.picker_title(pk, slot, amp_wire);
        let tr = theme::text(
            pt,
            pos2(title.left() + 30.0, title.center().y),
            Align2::LEFT_CENTER,
            &ttl,
            theme::display(700, 15.0),
            t.hi,
        );
        // Close, Dock and search, laid out from the right.
        let close_r = Rect::from_center_size(pos2(title.right() - 24.0, title.center().y), Vec2::splat(28.0));
        let cresp = ui
            .interact(close_r, Id::unique("pk_close"), Sense::click())
            .tip(Tip::new("Close").keys(&["Esc"]).detail("Restores the original"));
        if cresp.hovered() {
            pt.rect_filled(close_r, 6.0, t.bg3);
        }
        icon::paint(pt, "close", close_r.shrink(7.0), t.icon, 1.6);
        if cresp.clicked() {
            *cancel = true;
        }
        let dock_label = if pk.docked { "Float" } else { "Dock" };
        let dw = theme::text_width(pt, dock_label, theme::ui(600, 12.0), 0.0) + 22.0;
        let dock_r =
            Rect::from_min_size(pos2(close_r.left() - 8.0 - dw, title.center().y - 14.0), vec2(dw, 28.0));
        let dresp = ui.interact(dock_r, Id::unique("pk_dock"), Sense::click());
        pt.rect_stroke(
            dock_r,
            7.0,
            Stroke::new(1.0, if dresp.hovered() { t.mid } else { t.line }),
            StrokeKind::Inside,
        );
        theme::text(
            pt,
            dock_r.center(),
            Align2::CENTER_CENTER,
            dock_label,
            theme::ui(600, 12.0),
            if dresp.hovered() { t.hi } else { t.mid },
        );
        let dtip = if pk.docked { "Float the picker" } else { "Dock under the pedalboard, full width" };
        if dresp.tip(dtip).on_hover_cursor(CursorIcon::PointingHand).clicked() {
            pk.docked = !pk.docked;
            if !pk.docked {
                pk.pos = None; // back to its default floating place
            }
            self.remember_picker(pk);
        }
        let sr = Rect::from_min_size(
            pos2(dock_r.left() - 10.0 - 220.0, title.center().y - 14.0),
            vec2(220.0, 28.0),
        );
        pt.rect_filled(sr, 7.0, t.inset);
        pt.rect_stroke(sr, 7.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
        icon::paint(
            pt,
            "search",
            Rect::from_center_size(pos2(sr.left() + 14.0, sr.center().y), Vec2::splat(14.0)),
            t.tertiary,
            1.4,
        );
        let te = TextEdit::singleline(&mut pk.search)
            .id(search_id)
            .frame(egui::Frame::NONE)
            .hint_text(theme::rt(format!("Search {} models", items.len()), theme::ui(400, 12.5), t.tertiary))
            .font(theme::ui(400, 12.5))
            .align(Align2::LEFT_CENTER);
        let sresp = ui.put(Rect::from_min_max(sr.min + vec2(26.0, 3.0), sr.max - vec2(6.0, 3.0)), te);
        if self.now() - pk.opened_at < 0.05 {
            sresp.request_focus();
        }
        if sresp.changed() {
            pk.scroll = 0.0;
        }
        if !ctx_text.is_empty() {
            let maxw = sr.left() - 16.0 - (tr.right() + 12.0);
            let ct = theme::ellipsize(pt, &ctx_text, theme::ui(400, 12.0), maxw.max(0.0));
            theme::text(
                pt,
                pos2(tr.right() + 12.0, title.center().y),
                Align2::LEFT_CENTER,
                ct,
                theme::ui(400, 12.0),
                t.mid,
            );
        }
        if drag.drag_started() && pk.docked {
            pk.docked = false;
            pk.pos = Some(pos);
        }
        if drag.dragged() {
            pk.pos = Some(place_window(pk.pos.unwrap_or(pos) + drag.drag_delta(), size, screen));
        }
        if drag.drag_stopped() {
            self.remember_picker(pk);
        }
        let _ = drag.on_hover_cursor(CursorIcon::Grab);
        title
    }

    /// Draws the filter chips, and a reset button when a cabinet differs from the amp's default.
    /// Returns the row's rect.
    fn picker_chips(
        &mut self,
        ui: &mut Ui,
        pt: &Painter,
        win: Rect,
        top: f32,
        pk: &mut PickerState,
        pf: &PickerFrame,
    ) -> Rect {
        let t = p();
        let (w, items, groups) = (pf.size.x, pf.items, pf.groups);
        let (current, default_cab) = (&pf.current, &pf.default_cab);
        let chips = Rect::from_min_size(pos2(win.left(), top), vec2(w, CHIPS_H));
        let mut x = chips.left() + PAD;
        let all = format!("All {}", items.len());
        let mut chip_list: Vec<(Option<String>, String)> = vec![(None, all)];
        chip_list.extend(groups.iter().map(|g| (Some(g.clone()), g.clone())));
        for (val, label) in chip_list {
            let font = theme::ui(600, 11.5);
            let cw = theme::text_width(pt, &label, font.clone(), 0.0) + 24.0;
            let r = Rect::from_min_size(pos2(x, chips.center().y - 13.0), vec2(cw, 26.0));
            if r.right() > chips.right() - 160.0 {
                break;
            }
            let resp = ui.interact(r, Id::unique(("pk_chip", &label)), Sense::click());
            let sel = pk.sub == val;
            if sel {
                pt.rect_filled(r, 13.0, t.hi);
            } else {
                pt.rect_filled(r, 13.0, if resp.hovered() { t.bg3 } else { t.bg2 });
                pt.rect_stroke(r, 13.0, Stroke::new(1.0, t.line_soft), StrokeKind::Inside);
            }
            theme::text(
                pt,
                r.center(),
                Align2::CENTER_CENTER,
                &label,
                font,
                if sel {
                    t.bg0
                } else if resp.hovered() {
                    t.hi
                } else {
                    t.mid
                },
            );
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                pk.sub = val;
                pk.scroll = 0.0;
            }
            x = r.right() + 6.0;
        }
        // Offer a reset when the cabinet is not the amp's default.
        if pk.cabinet
            && let Some(d) = &default_cab
            && current.as_ref() != Some(d)
        {
            let label = format!(
                "Reset to default · {}",
                d.parse::<i64>().ok().and_then(compat::cabinet_name).unwrap_or("?")
            );
            let font = theme::ui(600, 11.5);
            let bw = theme::text_width(pt, &label, font.clone(), 0.0) + 22.0;
            let r =
                Rect::from_min_size(pos2(chips.right() - PAD - bw, chips.center().y - 13.0), vec2(bw, 26.0));
            let resp = ui.interact(r, Id::unique("pk_reset_cab"), Sense::click());
            pt.rect_stroke(
                r,
                7.0,
                Stroke::new(1.0, if resp.hovered() { t.accent } else { t.line }),
                StrokeKind::Inside,
            );
            theme::text(pt, r.center(), Align2::CENTER_CENTER, &label, font, t.accent_light);
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                pk.chosen = Some(d.clone());
                pk.reveal = true;
                self.act(Action::PickerApply(d.clone()));
            }
        }
        chips
    }

    /// Draws the strip of cards with its scrollbar, which is always shown. A click selects a card
    /// and auditions it while connected. Returns true on a double-click, which means use it.
    fn picker_strip(
        &mut self,
        ui: &mut Ui,
        pt: &Painter,
        win: Rect,
        top: f32,
        pk: &mut PickerState,
        pf: &PickerFrame,
    ) -> bool {
        let t = p();
        let (w, kind, shown, ch, live) = (pf.size.x, pf.kind, pf.shown, pf.ch, pf.live);
        let current = &pf.current;
        let mut use_it = false;
        let strip = Rect::from_min_size(pos2(win.left(), top), vec2(w, ch + 2.0 * STRIP_PAD));
        let view = Rect::from_min_max(
            pos2(strip.left() + PAD, strip.top()),
            pos2(strip.right() - PAD, strip.bottom()),
        );
        let finishes: Vec<Option<gear::EffectFinish>> = shown
            .iter()
            .map(|it| {
                (kind == "pedal").then(|| {
                    gear::effect_by_wire(&it.id)
                        .cloned()
                        .unwrap_or_else(|| fallback_finish(&pk.block, &it.name, it.controls))
                })
            })
            .collect();
        let widths: Vec<f32> = finishes
            .iter()
            .map(|f| match (kind, f) {
                ("amp", _) => gear::amp_size(AMP_ART).x + 2.0 * CARD_PAD,
                ("cab", _) => 150.0,
                (_, Some(f)) => (gear::pedal_size(f, PEDAL_ART).x + 2.0 * CARD_PAD).max(132.0),
                _ => 132.0,
            })
            .collect();
        let StripLayout { cards, labels, width: content } = strip_layout(shown, &widths, pk.cabinet);
        if pk.reveal {
            if let Some(i) = pk.chosen.as_ref().and_then(|c| shown.iter().position(|it| &it.id == c)) {
                let (cx, cw) = cards[i];
                if cx < pk.scroll {
                    pk.scroll = cx - 8.0;
                } else if cx + cw > pk.scroll + view.width() {
                    pk.scroll = cx + cw - view.width() + 8.0;
                }
            }
            pk.reveal = false;
        }
        if ui.rect_contains_pointer(strip) {
            let d = ui.input(|i| i.smooth_scroll_delta);
            pk.scroll -= d.x + d.y;
        }
        let (off, _, _) = controls::hscroll(content, view.width(), pk.scroll);
        let spt = pt.with_clip_rect(view.intersect(pt.clip_rect()));
        if shown.is_empty() {
            theme::text(
                pt,
                view.center(),
                Align2::CENTER_CENTER,
                "No match",
                theme::ui(500, 13.0),
                t.tertiary,
            );
        }
        for (lx, text) in &labels {
            let x = view.left() + lx - off;
            if x + GROUP_W < view.left() || x > view.right() {
                continue;
            }
            let g = theme::galley(&spt, text.to_uppercase(), theme::ui(700, 10.0), t.tertiary, 0.1);
            let (gw, gh) = (g.size().x, g.size().y);
            let c = pos2(x + GROUP_W / 2.0, view.top() + STRIP_PAD + ch / 2.0);
            spt.add(
                egui::epaint::TextShape::new(pos2(c.x - gh / 2.0, c.y + gw / 2.0), g, t.tertiary)
                    .with_angle(-FRAC_PI_2),
            );
            spt.vline(
                x + GROUP_W - 3.0,
                (view.top() + STRIP_PAD + 8.0)..=(view.top() + STRIP_PAD + ch - 8.0),
                Stroke::new(1.0, t.line_soft),
            );
        }
        let mut clicked: Option<String> = None;
        let mut dbl: Option<String> = None;
        for (i, it) in shown.iter().enumerate() {
            let (cx, cw) = cards[i];
            let r = Rect::from_min_size(pos2(view.left() + cx - off, view.top() + STRIP_PAD), vec2(cw, ch));
            if r.right() < view.left() || r.left() > view.right() {
                continue;
            }
            let hit = r.intersect(view);
            let resp = ui.interact(hit, Id::unique(("pkc", &it.id)), Sense::click());
            let in_use = current.as_deref() == Some(it.id.as_str());
            let chosen = pk.chosen.as_deref() == Some(it.id.as_str());
            let hot = resp.hovered();
            let card = Card { r, cw, in_use, chosen, hot };
            self.paint_picker_card(&spt, &card, it, finishes[i].as_ref(), &pk.block, pf);
            let tip = if live {
                "Click to audition on the unit · double-click to use"
            } else {
                "Click to select · double-click to use"
            };
            let resp = resp.tip(format!("{}\n{tip}", it.name)).on_hover_cursor(CursorIcon::PointingHand);
            if resp.double_clicked() {
                dbl = Some(it.id.clone());
            } else if resp.clicked() {
                clicked = Some(it.id.clone());
            }
        }
        // Fade the right edge while more cards follow.
        if content - off > view.width() + 1.0 {
            let fr = Rect::from_min_max(
                pos2(view.right() - 70.0, strip.top()),
                pos2(view.right(), strip.bottom()),
            );
            crate::paint::linear_rect_h(pt, fr, 0.0, &[(0.0, alpha(t.bg1, 0.0)), (1.0, t.bg1)]);
        }
        let bar = Rect::from_min_size(pos2(view.left(), strip.bottom() + 2.0), vec2(view.width(), BAR_H));
        let prev = cards.iter().rev().map(|c| c.0).find(|x| *x < off - 1.0).unwrap_or(0.0);
        let next = cards.iter().map(|c| c.0).find(|x| *x > off + 1.0).unwrap_or(content);
        pk.scroll =
            controls::hscrollbar(ui, Id::unique("pk_bar"), bar, content, view.width(), off, prev, next);
        if let Some(id) = clicked {
            pk.chosen = Some(id.clone());
            if live {
                self.act(Action::PickerApply(id));
            }
        }
        if let Some(id) = dbl {
            pk.chosen = Some(id);
            use_it = true;
        }
        use_it
    }

    /// Draws one card of the strip with its outlines, gear art, chips, name and family or group.
    fn paint_picker_card(
        &self,
        spt: &Painter,
        card: &Card,
        it: &PickItem,
        finish: Option<&gear::EffectFinish>,
        block: &str,
        pf: &PickerFrame,
    ) {
        let t = p();
        let Card { r, cw, in_use, chosen, hot } = *card;
        let (kind, default_cab) = (pf.kind, &pf.default_cab);
        if hot {
            crate::paint::shadow(spt, r, 12.0, 10.0, 24.0, 0.0, Color32::from_black_alpha(115));
        }
        if in_use && kind == "amp" {
            crate::paint::glow_rect(spt, r, 12.0, alpha(t.accent, 0.3), 16.0);
        }
        spt.rect_filled(r, 12.0, if hot { theme::hex("#1D2029") } else { theme::hex("#181B23") });
        spt.rect_stroke(
            r,
            12.0,
            Stroke::new(1.0, if hot { colours::SECONDARY_RING } else { t.line_soft }),
            StrokeKind::Inside,
        );
        if chosen || in_use {
            spt.rect_stroke(
                r,
                12.0,
                Stroke::new(2.0, if in_use { t.accent } else { alpha(t.accent, 0.6) }),
                StrokeKind::Inside,
            );
        }
        // Art, centred in its box.
        let art = Rect::from_min_size(
            pos2(r.left() + CARD_PAD, r.top() + CARD_PAD),
            vec2(cw - 2.0 * CARD_PAD, art_h(kind)),
        );
        let apt = spt.with_clip_rect(art.expand(2.0).intersect(spt.clip_rect()));
        match kind {
            "amp" => {
                if let Some(a) = gear::amp_by_wire(&it.id) {
                    let s = gear::amp_size(AMP_ART);
                    gear::amp::paint_amp(
                        &apt,
                        art.center() - s / 2.0,
                        AMP_ART,
                        a,
                        &self.catalog_knobs(&it.id),
                        true,
                    );
                }
            }
            "cab" => {
                let s = gear::cab_size(CAB_ART);
                let f = it.id.parse().ok().and_then(gear::cab_by_index);
                gear::cab::paint_cab_opts(&apt, art.center() - s / 2.0, CAB_ART, f, true, true);
            }
            _ => {
                if let Some(f) = finish {
                    let s = gear::pedal_size(f, PEDAL_ART);
                    let mut knobs = gear::finish_knobs(f);
                    if knobs.is_empty() {
                        knobs = self.catalog_knobs(&it.id);
                    }
                    let led = compat::has_enable(block);
                    gear::pedal::paint_pedal_opts(
                        &apt,
                        pos2(art.center().x - s.x / 2.0, art.bottom() - s.y),
                        PEDAL_ART,
                        f,
                        &knobs,
                        true,
                        led,
                    );
                }
            }
        }
        if in_use {
            controls::chip(
                spt,
                art.min + vec2(2.0, 2.0),
                Align2::LEFT_TOP,
                "IN USE",
                theme::ui(700, 9.0),
                t.on_accent,
                t.accent,
                None,
                vec2(6.0, 2.0),
                8.0,
            );
        }
        if default_cab.as_deref() == Some(it.id.as_str()) {
            controls::chip(
                spt,
                pos2(art.right() - 2.0, art.top() + 2.0),
                Align2::RIGHT_TOP,
                "DEFAULT",
                theme::ui(700, 9.0),
                t.signal,
                t.signal_tint,
                None,
                vec2(6.0, 2.0),
                4.0,
            );
        }
        let ny = art.bottom() + 8.0;
        let font = theme::ui(600, if kind == "amp" { 12.5 } else { 12.0 });
        let name = theme::ellipsize(spt, &it.name, font.clone(), cw - 2.0 * CARD_PAD);
        theme::text(spt, pos2(r.left() + CARD_PAD, ny), Align2::LEFT_TOP, name, font, t.hi);
        let sub = if it.group.is_empty() { theme::family_label(block).to_owned() } else { it.group.clone() };
        let sub = theme::ellipsize(spt, &sub, theme::ui(400, 11.0), cw - 2.0 * CARD_PAD);
        theme::text(
            spt,
            pos2(r.left() + CARD_PAD, ny + 18.0),
            Align2::LEFT_TOP,
            sub,
            theme::ui(400, 11.0),
            t.mid,
        );
    }
}

/// A card of the strip and its state.
#[derive(Clone, Copy)]
struct Card {
    r: Rect,
    /// Card width.
    cw: f32,
    in_use: bool,
    chosen: bool,
    hot: bool,
}

/// What one frame of the picker window draws from.
struct PickerFrame<'a> {
    kind: &'static str,
    slot: &'a ChainSlot,
    amp_wire: &'a str,
    /// Every item of the picker, the filter groups and the items the filters let through.
    items: &'a [PickItem],
    groups: &'a [String],
    shown: &'a [&'a PickItem],
    /// The model or cabinet in use, and the amp's default cabinet.
    current: Option<String>,
    default_cab: Option<String>,
    /// Set while connected, when clicks audition on the unit.
    live: bool,
    /// Card height.
    ch: f32,
    search_id: Id,
    pos: Pos2,
    size: Vec2,
    screen: Rect,
}

/// Handles the picker's keys. The search field keeps the focus, but the arrow keys and Enter move
/// through the strip. Returns whether to cancel and whether to use the choice.
fn picker_keys(ctx: &Context, pk: &mut PickerState, pf: &PickerFrame, no_dialog: bool) -> (bool, bool) {
    let (search_id, shown) = (pf.search_id, pf.shown);
    let searching = ctx.memory(|m| m.has_focus(search_id));
    let (left, right, enter) = if searching {
        ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowLeft),
                i.consume_key(Modifiers::NONE, Key::ArrowRight),
                i.consume_key(Modifiers::NONE, Key::Enter),
            )
        })
    } else {
        (false, false, false)
    };
    let escape = no_dialog && ctx.input(|i| i.key_pressed(Key::Escape)) && !egui::Popup::is_any_open(ctx);
    let cancel = escape;
    let mut use_it = false;
    if left || right {
        let i = pk.chosen.as_ref().and_then(|c| shown.iter().position(|it| &it.id == c));
        let next = match (i, left) {
            (Some(i), true) => i.saturating_sub(1),
            (Some(i), false) => (i + 1).min(shown.len().saturating_sub(1)),
            (None, _) => 0,
        };
        if let Some(it) = shown.get(next) {
            pk.chosen = Some(it.id.clone());
            pk.reveal = true;
        }
    }
    if enter && pk.chosen.is_some() {
        use_it = true;
    }
    (cancel, use_it)
}

/// Draws the footer with its hint and the Cancel and Use buttons. Returns whether to use the
/// choice and whether to cancel.
fn picker_footer(ui: &mut Ui, pt: &Painter, win: Rect, pk: &PickerState, pf: &PickerFrame) -> (bool, bool) {
    let t = p();
    let (live, items) = (pf.live, pf.items);
    let (mut use_it, mut cancel) = (false, false);
    let footer = Rect::from_min_max(pos2(win.left(), win.bottom() - FOOTER_H), win.max);
    pt.hline(footer.x_range(), footer.top() + 0.5, Stroke::new(1.0, t.line_soft));
    let hint = if live { HINT_LIVE } else { HINT_OFFLINE };
    let chosen_name =
        pk.chosen.as_ref().and_then(|c| items.iter().find(|i| &i.id == c)).map(|i| i.name.clone());
    let use_label = chosen_name.as_ref().map_or("Use".to_owned(), |n| format!("Use {n}"));
    let mut fb = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(footer.shrink2(vec2(PAD, 9.0)))
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    fb.spacing_mut().item_spacing.x = 10.0;
    if controls::button(&mut fb, BtnKind::Primary, None, &use_label, 32.0, pk.chosen.is_some()).clicked() {
        use_it = true;
    }
    if controls::button(&mut fb, BtnKind::Ghost, None, "Cancel", 32.0, true)
        .tip(Tip::new("Cancel").keys(&["Esc"]).detail("Restore the original and close"))
        .clicked()
    {
        cancel = true;
    }
    let hint_w = fb.min_rect().left() - footer.left() - PAD - 12.0;
    let ht = theme::ellipsize(pt, hint, theme::ui(400, 12.0), hint_w.max(0.0));
    theme::text(
        pt,
        pos2(footer.left() + PAD, footer.center().y),
        Align2::LEFT_CENTER,
        ht,
        theme::ui(400, 12.0),
        t.mid,
    );
    (use_it, cancel)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, group: &str) -> PickItem {
        PickItem { id: id.into(), name: id.into(), group: group.into(), controls: 0 }
    }

    #[test]
    fn windows_stay_inside_and_snap() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0));
        let size = vec2(1240.0, 320.0);
        assert_eq!(place_window(pos2(-50.0, 2000.0), size, screen), pos2(0.0, 580.0));
        assert_eq!(place_window(pos2(8.0, 100.0), size, screen), pos2(0.0, 100.0), "snaps to the left edge");
        assert_eq!(place_window(pos2(100.0, 100.0), size, screen), pos2(100.0, 100.0));
        assert_eq!(
            place_window(pos2(195.0, 575.0), size, screen),
            pos2(200.0, 580.0),
            "snaps to right and bottom"
        );
        // A window larger than the screen is pinned to the top left.
        assert_eq!(place_window(pos2(30.0, 30.0), vec2(2000.0, 1000.0), screen), pos2(0.0, 0.0));
    }

    #[test]
    fn cabinet_strip_marks_each_speaker_group() {
        let items = [item("5", "2x12"), item("6", "2x12"), item("9", "4x12")];
        let refs: Vec<&PickItem> = items.iter().collect();
        let StripLayout { cards, labels, width: total } = strip_layout(&refs, &[150.0; 3], true);
        assert_eq!(labels.iter().map(|l| l.1.as_str()).collect::<Vec<_>>(), ["2x12", "4x12"]);
        assert_eq!(cards[0].0, GROUP_W);
        assert_eq!(cards[1].0, GROUP_W + 150.0 + CARD_GAP);
        assert!(labels[1].0 > cards[1].0 + 150.0 && cards[2].0 == labels[1].0 + GROUP_W);
        assert_eq!(total, cards[2].0 + 150.0);
        // Pedal strips have no group columns.
        let StripLayout { cards, labels, width: total } = strip_layout(&refs, &[132.0, 170.0, 132.0], false);
        assert!(labels.is_empty());
        assert_eq!(cards.iter().map(|c| c.0).collect::<Vec<_>>(), [0.0, 144.0, 326.0]);
        assert_eq!(total, 458.0);
    }
}
