// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — pedalboard
// Copyright (C) 2026 Micca Dev
//
// Draws the pedalboard, which shows the preset's effect chain as pedals with an amp marker
// between the IN and OUT jacks. Blocks are selected, switched and reordered here, by drag or by
// arrow key, and each slot has its context menu.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The row sizes come from `layout::main_layout`, and `main_area` places the pedalboard between the
//! amp stage and the editor. The slot drawings come from `board_art`.

use eframe::egui::{
    self, Align2, Color32, CursorIcon, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use stompdeck_core::model::ChainSlot;

use super::board_art::snap_to_pixels;
use super::layout;
use crate::app::{Action, EditorApp, ToggleFrom};
use crate::css::{self, Elem};
use crate::doc::{DocView, SWITCH_CONTROLLERS, ctrl_name, link_for};
use crate::gear::{self, GearKnob, compat};
use crate::paint::{glow_rect, radial_rect, shadow};
use crate::theme::{self, alpha, p};
use crate::widgets::controls;
use crate::widgets::tooltip::{Tip, TipExt};

pub(crate) use super::board_art::{PedalSwitch, SlotArt};

/// Auto-scroll speed in points per second while a drag is near a pedalboard edge.
const EDGE_SCROLL: f32 = 600.0;
/// Seconds the other pedals take to slide to their new places while a slot is dragged.
const SLIDE_S: f64 = 0.15;
/// Styles of the IN and OUT jacks for `css::element`, a socket gradient and a signal-coloured ring.
const JACK_BG: &str = "radial-gradient(circle, #0C0D12 0 32%, #9aa1ab 34% 58%, #2B2F3A 60%)";
const JACK_RING: &str = "0 0 0 2px #3FD8FF";
/// Fill and ring of the landing slot, which shows where a dragged item will drop.
const LANDING_FILL: Color32 = Color32::from_rgba_premultiplied(6, 6, 6, 6);
const LANDING_RING: &str = "#2B2F3A";
/// Corner radii of the landing slot at scale 1, for a pedal and for the amp marker.
const LANDING_R_PEDAL: f32 = 12.0;
const LANDING_R_MARKER: f32 = 10.0;

/// Style of the signal cable for `css::element`, a vertical gradient with a soft drop shadow.
const CABLE_BG: &str = "linear-gradient(180deg, #6B7180 0%, #3A3F4C 55%, #22252E 100%)";
const CABLE_SHADOW: &str = "0 2px 3px rgba(0,0,0,.55)";

/// Eases a displayed value towards `target` over `SLIDE_S` and returns the value to draw. Nothing
/// slides while `active` is false or with Reduce motion on.
fn slide(ctx: &egui::Context, id: Id, target: f32, active: bool, reduce_motion: bool) -> f32 {
    #[derive(Clone, Copy)]
    struct Slide {
        from: f32,
        to: f32,
        t0: f64,
    }
    if !active || reduce_motion {
        ctx.data_mut(|d| d.remove::<Slide>(id));
        return target;
    }
    let now = ctx.input(|i| i.time);
    let at = |s: &Slide| {
        let t = ((now - s.t0) / SLIDE_S).clamp(0.0, 1.0) as f32;
        s.from + (s.to - s.from) * (1.0 - (1.0 - t) * (1.0 - t))
    };
    let mut st = ctx.data(|d| d.get_temp::<Slide>(id)).unwrap_or(Slide { from: target, to: target, t0: now });
    if (st.to - target).abs() > 0.01 {
        st = Slide { from: at(&st), to: target, t0: now };
    }
    ctx.data_mut(|d| d.insert_temp(id, st));
    let v = at(&st);
    if (v - target).abs() > 0.01 {
        ctx.request_repaint();
    }
    v
}

/// Drop position for dragged slot `from`, which is the number of other slot centres left of the
/// pointer `px`. `centers` is in chain order.
fn drop_index(centers: &[f32], from: usize, px: f32) -> usize {
    centers.iter().enumerate().filter(|(j, c)| *j != from && px > **c).count()
}

/// The left edge of each slot after moving slot `from` to position `to`, and the centre of the
/// gap the moved slot will fill, which is where the landing slot goes.
fn drag_preview(slots: &[Rect], connector: f32, from: usize, to: usize) -> (Vec<f32>, f32) {
    let mut order: Vec<usize> = (0..slots.len()).filter(|j| *j != from).collect();
    order.insert(to.min(order.len()), from);
    let mut lefts = vec![0.0; slots.len()];
    let mut x = slots.first().map_or(0.0, |r| r.left());
    for j in order {
        lefts[j] = x;
        x += slots[j].width() + connector;
    }
    let gap = lefts.get(from).map_or(x, |l| l + slots[from].width() / 2.0);
    (lefts, gap)
}

/// Tooltip of the amp marker, listing the blocks after the amp.
fn marker_tip(post_amp: &[String]) -> String {
    if post_amp.is_empty() {
        "Drag to move the amp and cabinet. Nothing comes after them.".to_owned()
    } else {
        format!("Drag to move the amp and cabinet. After them: {}.", post_amp.join(", "))
    }
}

/// The pedalboard background, a radial gradient with a dot grid and a soft line at the bottom.
/// The dots snap to whole physical pixels so they stay crisp.
fn paint_board_background(pt: &egui::Painter, rect: Rect) {
    let t = p();
    radial_rect(
        pt,
        rect,
        0.0,
        pos2(rect.center().x, rect.top()),
        vec2(rect.width() * 0.9, rect.height() * 1.2),
        &[(0.0, t.board_top), (1.0, t.board_bottom)],
    );
    let pitch = 18.0;
    let ppp = pt.pixels_per_point();
    let dot = ppp.round().max(1.0) / ppp; // whole physical pixels
    let mut y = rect.top() + pitch / 2.0;
    while y < rect.bottom() {
        let mut x = rect.left() + pitch / 2.0;
        while x < rect.right() {
            let at = pos2(crate::paint::snap(pt, x), crate::paint::snap(pt, y));
            pt.rect_filled(Rect::from_min_size(at, Vec2::splat(dot)), 0.0, t.board_dot);
            x += pitch;
        }
        y += pitch;
    }
    pt.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, t.line_soft));
}

/// What one frame of the pedalboard is drawn from.
struct BoardFrame<'a> {
    g: &'a layout::Board,
    arts: &'a [SlotArt],
    v: &'a DocView,
    /// For each slot, whether it is the amp marker rather than a pedal.
    is_amp: Vec<bool>,
    /// Slots never draw over the jacks or the scrollbar.
    clip: Rect,
    ppp: f32,
}

/// What the interaction pass found, with one response per slot and the slots clicked.
struct BoardInput {
    responses: Vec<egui::Response>,
    clicked: Option<usize>,
    led_clicked: Option<usize>,
    dbl: Option<usize>,
}

/// Where the slots are drawn this frame.
struct BoardPositions {
    shown: Vec<Rect>,
    /// The landing slot of a dragged item and its corner radius.
    landing: Option<(Rect, f32)>,
    dragging_from: Option<usize>,
    drag_x: Option<f32>,
}

impl EditorApp {
    /// Menu items assigning `slot`'s on/off to a footswitch. Blocks without an on/off switch,
    /// such as Volume, get none.
    fn assign_switch_items(&mut self, ui: &mut Ui, slot: &ChainSlot) {
        if !slot.wire_name.as_deref().is_some_and(compat::wire_has_enable) {
            return;
        }
        for c in SWITCH_CONTROLLERS {
            if ui.button(ctrl_name(c)).clicked() {
                self.act(Action::Assign { ctrl: c.into(), link: Some(link_for(slot, "ENABLE")) });
            }
        }
    }

    /// Draws the pedalboard. The background goes first, then the cable, the slots and the IN and
    /// OUT jacks on top. The scrollbar is always visible.
    pub(super) fn pedalboard(&mut self, ui: &mut Ui, g: &layout::Board, arts: &[SlotArt], v: &DocView) {
        let t = p();
        let rect = g.rect;
        let pt = ui.painter_at(rect);
        paint_board_background(&pt, rect);

        let Some(doc) = &self.doc else { return };
        let selected = doc.selected_index(v.chain.len());
        // Slots never draw over the jacks or the scrollbar.
        let clip = Rect::from_min_max(
            pos2(g.row.left() - 4.0, rect.top()),
            pos2(g.row.right() + 4.0, g.scrollbar.top() - 2.0),
        );
        let f = BoardFrame {
            g,
            arts,
            v,
            is_amp: arts.iter().map(|a| !matches!(a, SlotArt::Pedal(_))).collect(),
            clip,
            ppp: pt.pixels_per_point(),
        };
        let spt = pt.with_clip_rect(clip);
        let input = self.board_interact(ui, &f);
        let (pointer, drag_target) = self.board_drag_and_scroll(ui, g);
        let pos = self.board_positions(ui, &f, pointer, drag_target);

        // The cable runs from jack to jack behind the slots. It does not scroll and shows through
        // the gaps.
        css::element(&pt, &Elem::new(g.cable, [g.cable_r; 4], g.k), CABLE_BG, CABLE_SHADOW, theme::no_tint);
        // The landing slot sits on the cable where the pedal will go, drawn in quiet colours.
        if let Some((slot, radius)) = pos.landing {
            spt.rect_filled(slot, radius, LANDING_FILL);
            spt.rect_stroke(slot, radius, Stroke::new(1.0, theme::hex(LANDING_RING)), StrokeKind::Inside);
            #[cfg(test)]
            {
                self.hooks.landing_slot = Some(slot);
            }
        }
        self.paint_board_slots(ui, &spt, &f, &input, &pos, selected);
        // The IN and OUT jacks cover the cable ends, with their labels underneath.
        for (c, label) in [(g.jack_in, "IN"), (g.jack_out, "OUT")] {
            css::element(&pt, &Elem::circle(c, g.jack_r, g.k), JACK_BG, JACK_RING, theme::no_tint);
            controls::caps(&pt, pos2(c.x, c.y + g.jack_r + 8.0), Align2::CENTER_TOP, label, t.tertiary);
        }
        self.board_scrollbar(ui, g);
        self.board_clicks(&input, &v.chain);
        self.board_tips_and_menus(input.responses, &f);
    }

    /// Collects one response per slot before drawing, so the drag state is known. Also handles
    /// clicks on a pedal, its LED or footswitch, double-clicks and the amp marker's arrow keys.
    fn board_interact(&mut self, ui: &mut Ui, f: &BoardFrame) -> BoardInput {
        let (g, arts, chain, is_amp, clip) = (f.g, f.arts, &f.v.chain, &f.is_amp, f.clip);
        let n = chain.len();
        let (art_top, art_bottom) = (g.art_top, g.art_bottom());
        let art_rect = |i: usize, r: Rect| -> Rect {
            match &arts[i] {
                SlotArt::Amp => g.marker_btn_at(r.center().x),
                SlotArt::Pedal(_) => Rect::from_min_max(pos2(r.left(), art_top), pos2(r.right(), art_bottom)),
            }
        };

        let ui_enabled = !self.unit_busy;
        let responses: Vec<egui::Response> = is_amp
            .iter()
            .enumerate()
            .map(|(i, &amp)| {
                let hit = art_rect(i, g.slots[i]).intersect(clip);
                let sense =
                    if ui_enabled && hit.is_positive() { Sense::click_and_drag() } else { Sense::hover() };
                // The marker keeps one id, so keyboard focus follows the amp as the arrows move it.
                let id = if amp { Id::unique("amp_marker") } else { Id::unique(("bslot", i)) };
                ui.interact(hit, id, sense)
            })
            .collect();
        // Tell screen readers and the UI tests each pedal's name and on/off state.
        for (i, resp) in responses.iter().enumerate() {
            let name = self.model_name(&chain[i]);
            match chain[i].enabled {
                Some(en) if !is_amp[i] => resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::CheckBox, ui_enabled, en != 0, &name)
                }),
                _ => resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui_enabled, &name)),
            }
        }
        // The LED and footswitch of every pedal that has them.
        let switches: Vec<Option<PedalSwitch>> =
            (0..n).map(|i| self.board_switch(g, &arts[i], &chain[i], i)).collect();
        // Tests click the LEDs and footswitches where they are drawn.
        #[cfg(test)]
        {
            self.hooks.board_leds =
                (0..n).filter_map(|i| Some((chain[i].key.clone(), switches[i]?.led))).collect();
            self.hooks.board_switches =
                (0..n).filter_map(|i| Some((chain[i].key.clone(), switches[i]?.foot_rect()))).collect();
            self.hooks.board_pedals.clear();
            self.hooks.landing_slot = None;
        }
        let mut clicked: Option<usize> = None;
        let mut led_clicked: Option<usize> = None;
        let mut dbl: Option<usize> = None;
        self.marker_focused = false;
        for (i, resp) in responses.iter().enumerate() {
            if !ui_enabled {
                continue;
            }
            if resp.drag_started() {
                self.board_drag = Some(crate::app::BoardDrag { from: i });
            }
            // A click on the LED or the footswitch, which is the toe button on a wah, switches
            // the block. Anywhere else on the pedal it selects the block, and a double-click
            // opens the model picker. Two quick clicks on the switch are two switches, never the
            // picker, which would open over the pedalboard and take the next clicks as models.
            let on_led = (resp.clicked() || resp.double_clicked())
                && matches!((switches[i], resp.interact_pointer_pos()), (Some(sw), Some(pos)) if sw.contains(pos));
            if resp.clicked() {
                if on_led {
                    led_clicked = Some(i);
                } else {
                    clicked = Some(i);
                }
                if is_amp[i] {
                    resp.request_focus();
                }
            }
            if resp.double_clicked() && !on_led {
                dbl = Some(i);
            }
            // The focused amp marker moves one place per arrow key press.
            if is_amp[i] && resp.has_focus() {
                self.marker_focused = true;
                // Keep the left and right arrows for the marker rather than focus navigation.
                ui.memory_mut(|m| {
                    m.set_focus_lock_filter(
                        resp.id,
                        egui::EventFilter { horizontal_arrows: true, ..Default::default() },
                    )
                });
                let (l, r) = ui.input(|inp| {
                    (inp.key_pressed(egui::Key::ArrowLeft), inp.key_pressed(egui::Key::ArrowRight))
                });
                if l && i > 0 {
                    self.act(Action::Reorder(i, i - 1));
                } else if r && i + 1 < n {
                    self.act(Action::Reorder(i, i + 1));
                }
            }
        }
        BoardInput { responses, clicked, led_clicked, dbl }
    }

    /// Tracks a drag in progress, with auto-scroll near the edges, the drop on release and a
    /// cancel on Esc. The wheel scrolls the pedalboard sideways. Returns the pointer and the drop
    /// position.
    fn board_drag_and_scroll(&mut self, ui: &mut Ui, g: &layout::Board) -> (Option<Pos2>, Option<usize>) {
        let (row, rect) = (g.row, g.rect);
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let mut drag_target: Option<usize> = None;
        if let Some(drag) = self.board_drag {
            if let Some(px) = pointer.map(|p| p.x) {
                let centers: Vec<f32> = g.slots.iter().map(|r| r.center().x).collect();
                drag_target = Some(drop_index(&centers, drag.from, px));
                // Auto-scroll near the edges while dragging.
                if g.content > row.width() {
                    let dt = ui.input(|i| i.stable_dt).min(0.05);
                    if px < row.left() + 30.0 {
                        self.board_scroll -= EDGE_SCROLL * dt;
                        ui.ctx().request_repaint();
                    } else if px > row.right() - 30.0 {
                        self.board_scroll += EDGE_SCROLL * dt;
                        ui.ctx().request_repaint();
                    }
                }
            }
            if ui.input(|i| i.pointer.any_released()) {
                if let Some(to) = drag_target
                    && to != drag.from
                {
                    self.act(Action::Reorder(drag.from, to));
                }
                self.board_drag = None;
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.board_drag = None;
            }
        }
        // The wheel, with or without Shift, scrolls the pedalboard sideways when the chain
        // overflows.
        if g.content > row.width() && ui.rect_contains_pointer(rect) {
            let d = ui.input(|i| i.smooth_scroll_delta);
            if d != Vec2::ZERO {
                self.board_scroll -= d.x + d.y;
            }
        }
        (pointer, drag_target)
    }

    /// Where each slot is drawn. During a drag the other slots slide to their places after the
    /// drop and the dragged one follows the pointer. `--preview-drag FROM:TO` freezes a drag
    /// half-way for screenshots.
    fn board_positions(
        &self,
        ui: &Ui,
        f: &BoardFrame,
        pointer: Option<Pos2>,
        drag_target: Option<usize>,
    ) -> BoardPositions {
        let (g, arts, ppp) = (f.g, f.arts, f.ppp);
        let (n, row, art_bottom) = (f.v.chain.len(), g.row, g.art_bottom());
        let preview = self.preview().drag.filter(|(from, to)| *from < n && *to < n);
        let dragging_from = self.board_drag.map(|d| d.from).or(preview.map(|p| p.0));
        let drag_target = drag_target.or(preview.map(|p| p.1));
        let mut drag_x = pointer.map(|p| p.x);
        let mut shown: Vec<Rect> = g.slots.clone();
        // The landing slot shows where the dragged item lands, at the item's own size.
        let mut landing: Option<(Rect, f32)> = None;
        if let (Some(from), Some(to)) = (dragging_from, drag_target) {
            let (lefts, gap) = drag_preview(&g.slots, g.connector, from, to);
            for (j, l) in lefts.into_iter().enumerate() {
                if j != from {
                    shown[j] = shown[j].translate(vec2(l - shown[j].left(), 0.0));
                }
            }
            if self.board_drag.is_none() {
                // The lifted item of a frozen drag hangs a little right of its landing slot.
                drag_x = Some(gap + 17.0 * g.k);
            }
            landing = Some(match &arts[from] {
                SlotArt::Amp => (g.marker_btn_at(gap), LANDING_R_MARKER * g.k),
                SlotArt::Pedal(f) => {
                    let size = gear::pedal_size(f, g.scale);
                    let tl = snap_to_pixels(pos2(gap - size.x / 2.0, art_bottom - size.y), ppp);
                    (Rect::from_min_size(tl, size), LANDING_R_PEDAL * g.k)
                }
            });
        }
        let x0 = g.slots.first().map_or(row.left(), |r| r.left());
        for (i, r) in shown.iter_mut().enumerate() {
            if Some(i) == dragging_from {
                continue;
            }
            // Slide in chain coordinates, so scrolling does not lag behind.
            let rel = slide(
                ui.ctx(),
                Id::unique(("slot_slide", i)),
                r.left() - x0,
                dragging_from.is_some(),
                self.reduce_motion,
            );
            *r = r.translate(vec2(x0 + rel - r.left(), 0.0));
        }
        BoardPositions { shown, landing, dragging_from, drag_x }
    }

    /// Draws every slot with its badges, labels and outlines. The dragged slot goes on top.
    fn paint_board_slots(
        &mut self,
        ui: &Ui,
        spt: &egui::Painter,
        f: &BoardFrame,
        input: &BoardInput,
        pos: &BoardPositions,
        selected: usize,
    ) {
        let t = p();
        let (g, arts, v, chain, is_amp, ppp) = (f.g, f.arts, f.v, &f.v.chain, &f.is_amp, f.ppp);
        let (art_top, art_bottom) = (g.art_top, g.art_bottom());
        let (responses, dragging_from, drag_x) = (&input.responses, pos.dragging_from, pos.drag_x);
        let shown = &pos.shown;
        let hover_target = self.hover_ctrl_target.clone();
        for (i, slot) in chain.iter().enumerate() {
            let dragging = dragging_from == Some(i);
            let mut r = shown[i];
            if dragging && let Some(px) = drag_x {
                r = r.translate(vec2(px - r.center().x, -4.0));
            }
            let painter = if dragging {
                let mut q = ui.painter().clone();
                q.set_layer_id(egui::LayerId::new(egui::Order::Tooltip, Id::unique("board_drag")));
                q.multiply_opacity(0.9);
                q
            } else {
                spt.clone()
            };
            if is_amp[i] {
                self.paint_amp_marker(
                    &painter,
                    g,
                    r,
                    responses[i].hovered() || dragging,
                    responses[i].has_focus(),
                );
                continue;
            }
            let hovered = responses[i].hovered() && !dragging;
            let lift = if hovered { -2.0 } else { 0.0 };
            let on = slot.enabled != Some(0);
            let block = self.block_name(slot);
            let mini = Rect::from_min_max(pos2(r.left(), art_top + lift), pos2(r.right(), art_bottom + lift));
            // The model name takes up to two lines and at least 92 points of width.
            let name = self.model_name(slot);
            let gal = {
                let mut job = egui::text::LayoutJob::simple(
                    name.clone(),
                    theme::ui(600, 11.5),
                    if on { t.hi } else { t.tertiary },
                    r.width().max(92.0),
                );
                job.wrap.max_rows = 2;
                job.wrap.break_anywhere = false;
                job.halign = egui::Align::Center;
                painter.layout_job(job)
            };
            let ly = art_bottom + 8.0;
            if i == selected {
                // The selection outline goes around the whole slot, badges and labels included.
                let sel = Rect::from_min_max(
                    pos2(r.left(), r.top()),
                    pos2(r.right(), ly + gal.size().y + 3.0 + 9.0),
                )
                .expand(6.0);
                glow_rect(&painter, sel, 14.0, t.accent_glow, 34.0);
                painter.rect_stroke(sel, 14.0, Stroke::new(2.0, t.accent), StrokeKind::Outside);
            }
            if hover_target.as_deref() == Some(slot.key.as_str()) {
                painter.rect_stroke(mini.expand(4.0), 12.0, Stroke::new(1.0, t.signal), StrokeKind::Outside);
            }
            if dragging {
                shadow(&painter, mini, 14.0, 16.0, 28.0, 0.0, Color32::from_black_alpha(153));
            }
            // Controller badges above the pedal.
            let badges = v.badges(&slot.key);
            let badge_texts: Vec<&str> = badges
                .iter()
                .map(|(b, _)| *b)
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            // The row is centred on the pedal, so a row wider than the pedal overflows equally on
            // both sides.
            let (pad, gap) = (vec2(5.0, 2.0), 4.0);
            let font = theme::ui(700, 9.0);
            let row_w: f32 = badge_texts
                .iter()
                .map(|b| {
                    theme::galley(&painter, (*b).to_owned(), font.clone(), t.on_signal, 0.0).size().x
                        + pad.x * 2.0
                })
                .sum::<f32>()
                + gap * badge_texts.len().saturating_sub(1) as f32;
            let mut bx = r.center().x - row_w / 2.0;
            for b in badge_texts {
                let br = controls::chip(
                    &painter,
                    pos2(bx, r.top() + 8.0),
                    Align2::LEFT_CENTER,
                    b,
                    font.clone(),
                    t.on_signal,
                    t.signal,
                    None,
                    pad,
                    4.0,
                );
                bx = br.right() + gap;
            }
            // The pedal stands on the bottom of its art box.
            if let SlotArt::Pedal(f) = &arts[i] {
                let model = self.model_of(slot).map(|(_, m)| m.clone());
                let knobs: Vec<GearKnob> =
                    self.gear_knobs(&[], slot, model.as_ref()).into_iter().map(|(_, g)| g).collect();
                let size = gear::pedal_size(f, g.scale);
                let led = compat::has_enable(&block);
                // Snap to whole physical pixels so cached meshes are reused while the pedalboard
                // scrolls.
                let tl = snap_to_pixels(pos2(mini.center().x - size.x / 2.0, mini.bottom() - size.y), ppp);
                gear::pedal::paint_pedal_opts(&painter, tl, g.scale, f, &knobs, on, led);
                #[cfg(test)]
                self.hooks.board_pedals.push(crate::app::PaintedPedal {
                    key: slot.key.clone(),
                    on,
                    led,
                    rect: Rect::from_min_size(tl, size),
                });
            }
            painter.galley(pos2(r.center().x, ly), gal.clone(), t.hi);
            // The short family name in capitals under every pedal, such as "COMP".
            let fam = theme::family_short(&block).to_uppercase();
            let fc = if on { t.family_text(&block) } else { alpha(t.family_text(&block), 0.6) };
            theme::text_sp(
                &painter,
                pos2(r.center().x, ly + gal.size().y + 3.0),
                Align2::CENTER_TOP,
                fam,
                theme::ui(700, 9.0),
                fc,
                0.12,
            );
        }
    }

    /// The always-visible scrollbar. Its arrow buttons step one slot at a time.
    fn board_scrollbar(&mut self, ui: &mut Ui, g: &layout::Board) {
        let off = g.scroll;
        let prev = g.lefts.iter().rev().copied().find(|l| *l < off - 1.0).unwrap_or(0.0);
        let next = g.lefts.iter().copied().find(|l| *l > off + 1.0).unwrap_or(g.content);
        self.board_scroll = controls::hscrollbar(
            ui,
            Id::unique("board_hbar"),
            g.scrollbar,
            g.content,
            g.row.width(),
            off,
            prev,
            next,
        );
    }

    /// Turns clicks into actions that switch or select a block or open the model picker.
    fn board_clicks(&mut self, input: &BoardInput, chain: &[ChainSlot]) {
        let (clicked, led_clicked, dbl) = (input.clicked, input.led_clicked, input.dbl);
        if let Some(i) = led_clicked
            && chain[i].enabled.is_some()
        {
            self.act(Action::ToggleBlock(chain[i].key.clone(), ToggleFrom::Board));
        }
        if let Some(i) = clicked {
            self.act(Action::SelectBlock(i));
        }
        if let Some(i) = dbl {
            self.open_picker(&chain[i]);
        }
    }

    /// Tooltips and context menus of every slot.
    fn board_tips_and_menus(&mut self, responses: Vec<egui::Response>, f: &BoardFrame) {
        let (v, chain, is_amp) = (f.v, &f.v.chain, &f.is_amp);
        let n = chain.len();
        for (i, resp) in responses.into_iter().enumerate() {
            let slot = &chain[i];
            let s2 = slot.clone();
            let cursor = if self.unit_busy {
                CursorIcon::NotAllowed
            } else if is_amp[i] {
                CursorIcon::Grab
            } else {
                CursorIcon::PointingHand
            };
            if is_amp[i] {
                let post: Vec<String> = chain[i + 1..]
                    .iter()
                    .map(|s| theme::family_label(&self.block_name(s)).to_owned())
                    .collect();
                let has_cab = slot.wire_name.as_deref().is_some_and(compat::has_cabinet);
                let resp = resp.tip(marker_tip(&post)).on_hover_cursor(cursor);
                resp.context_menu(|ui| {
                    if ui.button("Change amp…").clicked() {
                        self.open_picker(&s2);
                    }
                    if has_cab && ui.button("Change cabinet…").clicked() {
                        self.open_cab_picker(&s2);
                    }
                    if ui.add_enabled(i > 0, egui::Button::new("Move left")).clicked() {
                        self.act(Action::Reorder(i, i - 1));
                    }
                    if ui.add_enabled(i + 1 < n, egui::Button::new("Move right")).clicked() {
                        self.act(Action::Reorder(i, i + 1));
                    }
                });
                continue;
            }
            let on = slot.enabled != Some(0);
            let block = self.block_name(slot);
            let badges = v.badges(&slot.key);
            let assigned: Vec<String> =
                badges.iter().map(|(b, p)| format!("{b} controls {}", crate::labels::label(p))).collect();
            // The tooltip names the model with its family colour and on/off state, and lists the
            // controller assignments.
            let mut lines = vec![format!(
                "{} · slot {}{}",
                theme::family_label(&block),
                i + 1,
                if slot.enabled.is_none() { " · always on" } else { "" }
            )];
            lines.extend(assigned);
            let tip = Tip::new(self.model_name(slot))
                .chain(p().family(&block), slot.enabled.map(|_| on))
                .detail(lines.join("\n"));
            let resp = resp.tip(tip).on_hover_cursor(cursor);
            let fixed = compat::is_fixed(&block);
            let switchable = compat::has_enable(&block) && s2.enabled.is_some();
            resp.context_menu(|ui| {
                // EQ and Volume have no model picker, and Volume has no on/off. Removing a block
                // is not offered, as the unit's response to it is not known.
                if !fixed && ui.button("Change model…").clicked() {
                    self.open_picker(&s2);
                }
                if switchable && ui.button(if on { "Turn off" } else { "Turn on" }).clicked() {
                    self.act(Action::ToggleBlock(s2.key.clone(), ToggleFrom::BoardMenu));
                }
                if ui.add_enabled(i > 0, egui::Button::new("Move left")).clicked() {
                    self.act(Action::Reorder(i, i - 1));
                }
                if ui.add_enabled(i + 1 < n, egui::Button::new("Move right")).clicked() {
                    self.act(Action::Reorder(i, i + 1));
                }
                if switchable {
                    ui.menu_button("Assign on/off to", |ui| self.assign_switch_items(ui, &s2));
                }
                if ui.button("Reset to defaults").clicked() {
                    self.act(Action::ResetBlock(s2.key.clone()));
                }
            });
        }
    }

    /// LED and footswitch of a pedal on the pedalboard, for hit-testing. `None` for the amp marker
    /// and for blocks without an on/off switch, such as Volume.
    fn board_switch(
        &self,
        g: &layout::Board,
        art: &SlotArt,
        slot: &ChainSlot,
        i: usize,
    ) -> Option<PedalSwitch> {
        slot.enabled?;
        let SlotArt::Pedal(f) = art else { return None };
        if !compat::has_enable(&self.block_name(slot)) {
            return None;
        }
        let r = g.pedal_rect(i, gear::pedal_size(f, 1.0));
        Some(PedalSwitch::of(r.min, g.scale, f))
    }

    /// Draws the amp marker, a button with an accent ring, an amp glyph and a grip, labelled
    /// "AMP + CAB". It is centred on the signal line and scales with the pedalboard.
    fn paint_amp_marker(&self, pt: &egui::Painter, g: &layout::Board, r: Rect, hot: bool, focused: bool) {
        let t = p();
        let amp_hue = t.family("amp");
        let k = g.k;
        let b = g.marker_btn_at(r.center().x);
        shadow(pt, b, 10.0 * k, 6.0 * k, 14.0 * k, 0.0, Color32::from_black_alpha(153));
        glow_rect(pt, b, 10.0 * k, alpha(t.accent, if hot { 0.5 } else { 0.35 }), 18.0 * k);
        pt.rect_filled(b, 10.0 * k, if hot { t.bg3 } else { t.bg2 });
        pt.rect_stroke(b, 10.0 * k, Stroke::new(2.0, t.accent), StrokeKind::Inside);
        if focused {
            pt.rect_stroke(b.expand(3.0), 12.0 * k, Stroke::new(1.5, t.hi), StrokeKind::Outside);
        }
        // The amp glyph, with a handle, a cream body and a wine-red plate.
        let gl = Rect::from_center_size(b.center() - vec2(0.0, 5.0 * k), vec2(30.0, 24.0) * k);
        pt.rect_filled(
            Rect::from_center_size(pos2(gl.center().x, gl.top() + 1.5 * k), vec2(12.0, 3.0) * k),
            1.5 * k,
            theme::hex("#2C2E33"),
        );
        let body =
            Rect::from_min_max(pos2(gl.left(), gl.top() + 4.0 * k), pos2(gl.right(), gl.top() + 20.0 * k));
        pt.rect_filled(body, 3.0 * k, theme::hex("#F1E7CF"));
        pt.rect_filled(
            Rect::from_min_max(body.min + vec2(3.0, 8.0) * k, body.max - vec2(3.0, 3.0) * k),
            1.5 * k,
            theme::hex("#6B2533"),
        );
        for j in 0..3 {
            pt.circle_filled(
                pos2(body.left() + (9.0 + j as f32 * 6.0) * k, body.top() + 11.5 * k),
                1.3 * k,
                theme::hex("#F3E5C4"),
            );
        }
        // A grip of two columns of three dots.
        for (cx, cy) in [(-3.0, 0.0), (3.0, 0.0)].iter().flat_map(|(x, _)| [(*x, 0.0), (*x, 4.0), (*x, 8.0)])
        {
            pt.circle_filled(pos2(b.center().x + cx * k, b.bottom() - (13.0 - cy) * k), 1.1 * k, t.tertiary);
        }
        // The "AMP" and "+ CAB" labels under the art box.
        let ly = g.art_bottom() + 6.0;
        theme::text(pt, pos2(r.center().x, ly), Align2::CENTER_TOP, "AMP", theme::ui(700, 11.5), t.hi);
        theme::text_sp(
            pt,
            pos2(r.center().x, ly + 16.0),
            Align2::CENTER_TOP,
            "+ CAB",
            theme::ui(700, 9.0),
            amp_hue,
            0.12,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_index_counts_slots_left_of_pointer() {
        let c = [10.0, 30.0, 50.0, 70.0];
        // Drag slot 1 to the far right, the far left and between slots 2 and 3.
        assert_eq!(drop_index(&c, 1, 100.0), 3);
        assert_eq!(drop_index(&c, 1, 0.0), 0);
        assert_eq!(drop_index(&c, 1, 60.0), 2);
        // Its own centre never counts.
        assert_eq!(drop_index(&c, 1, 31.0), 1);
    }

    #[test]
    fn drag_preview_slides_the_others_and_opens_a_gap() {
        // Slots 10, 20, 30 wide with 5 px connectors, starting at x 100.
        let r = |x: f32, w: f32| Rect::from_min_size(pos2(x, 0.0), vec2(w, 10.0));
        let slots = [r(100.0, 10.0), r(115.0, 20.0), r(140.0, 30.0)];
        // Moving slot 0 to the end gives the order 20, 30, 10.
        let (lefts, gap) = drag_preview(&slots, 5.0, 0, 2);
        assert_eq!(lefts, vec![160.0, 100.0, 125.0]);
        assert_eq!(gap, 165.0);
        // Without a move everything stays.
        let (lefts, _) = drag_preview(&slots, 5.0, 1, 1);
        assert_eq!(lefts, vec![100.0, 115.0, 140.0]);
    }

    #[test]
    fn marker_tip_lists_post_amp_blocks() {
        assert_eq!(
            marker_tip(&["EQ".into(), "Reverb".into()]),
            "Drag to move the amp and cabinet. After them: EQ, Reverb."
        );
        assert_eq!(marker_tip(&[]), "Drag to move the amp and cabinet. Nothing comes after them.");
    }
}
