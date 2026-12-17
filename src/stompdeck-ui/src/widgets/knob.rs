// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — parametric knob
// Copyright (C) 2026 Micca Dev
//
// Draws a knob in any of its six styles at any size, and turns drag, wheel and key input into
// raw parameter values. The gear drawings paint their knobs with it, and the block editor, the
// controllers panel and the sliders share its input handling.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Knob sizes are in the knob's own base units, which [`KnobLook::unit`] maps to screen points.

use eframe::egui::{
    self, Color32, Id, Mesh, Painter, Pos2, Rect, Response, Shape, Stroke, Ui, Vec2, pos2, vec2,
};

use crate::css::{self, Elem};
use crate::gear::parts::stroke_polylines;
use crate::gear::tables::{
    KNOB_BADGE_BG, KNOB_BADGE_INK, KNOB_CHICKEN_BLADE, KNOB_CHICKEN_INLAY, KNOB_CHROME_PTR, KNOB_SKIRT_PTR,
    KNOB_TRACK_DARK, KNOB_TRACK_LIGHT, KNOB_TRIM_PTR, knob_body,
};
use crate::paint::{self, polar};
use crate::theme::{self, CssAlign, Tint, hex, p};

/// Knob cap style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KnobStyle {
    #[default]
    Jewel,
    Skirt,
    Chrome,
    Chicken,
    Trim,
    Bold,
}

impl KnobStyle {
    /// Reads a style key. Unknown keys give the jewel style.
    pub fn parse(s: &str) -> Self {
        match s {
            "skirt" => Self::Skirt,
            "chrome" => Self::Chrome,
            "chicken" => Self::Chicken,
            "trim" => Self::Trim,
            "bold" => Self::Bold,
            _ => Self::Jewel,
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::Jewel => "jewel",
            Self::Skirt => "skirt",
            Self::Chrome => "chrome",
            Self::Chicken => "chicken",
            Self::Trim => "trim",
            Self::Bold => "bold",
        }
    }
}

/// Interaction state, which changes how the knob looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KnobState {
    #[default]
    Normal,
    Hover,
    Active,
    Disabled,
}

/// Everything needed to paint one knob.
#[derive(Debug, Clone)]
pub struct KnobLook {
    /// Cap style.
    pub style: KnobStyle,
    pub state: KnobState,
    /// A centred parameter, whose value arc starts at 12 o'clock.
    pub detent: bool,
    /// Draws a dark arc track, for a knob on a light surface.
    pub light_track: bool,
    /// Value arc colour.
    pub accent: Color32,
    /// Name of the assigned controller, such as "EXP" or "LFO". Empty means none.
    pub badge: String,
    /// Tick count for a rotary selector, or 0 for none. Choice parameters with more than five
    /// options get ticks.
    pub ticks: usize,
    /// Draws the keyboard focus ring.
    pub focused: bool,
    /// Screen points per knob unit, which is the scale of the gear the knob sits on. A
    /// stand-alone knob uses 1. Fixed sizes such as stroke widths and shadows scale with it.
    pub unit: f32,
}

impl Default for KnobLook {
    fn default() -> Self {
        Self {
            style: KnobStyle::Jewel,
            state: KnobState::Normal,
            detent: false,
            light_track: false,
            accent: p().accent,
            badge: String::new(),
            ticks: 0,
            focused: false,
            unit: 1.0,
        }
    }
}

/// An arc of radius `r` around `c` from `a0` to `a1` degrees, as a polyline.
fn arc_line(c: Pos2, r: f32, a0: f32, a1: f32, ppp: f32) -> Vec<Pos2> {
    let n = ((r * ppp * (a1 - a0).to_radians() / 2.0).ceil() as usize).clamp(4, 96);
    (0..=n).map(|i| polar(c, r, a0 + (a1 - a0) * i as f32 / n as f32)).collect()
}

/// Paints a knob of diameter `d` points centred at `c`. `v` is the value scaled from 0 to 1.
pub fn paint_knob(painter: &Painter, c: Pos2, d: f32, v: f32, look: &KnobLook, tint: Tint) {
    let v = v.clamp(0.0, 1.0);
    let painter = &{
        let mut q = painter.clone();
        if look.state == KnobState::Disabled {
            q.multiply_opacity(0.38);
        }
        q
    };
    let ppp = painter.pixels_per_point();
    let u = look.unit.max(1e-3);
    // Diameter in knob units.
    let dc = d / u;
    let deg = -135.0 + 270.0 * v;
    let show_arc = look.style != KnobStyle::Trim;
    let sw0 = if dc >= 48.0 { 3.0 } else { 2.4 };
    let sw = if look.state == KnobState::Active { sw0 + 1.0 } else { sw0 };
    // The radius uses the base stroke width, so the thicker active arc stays centred on it.
    let r_arc = (dc / 2.0 - sw0 / 2.0 - 0.5) * u;
    let acc = tint(look.accent);
    let track = tint(
        theme::parse_color(if look.light_track { KNOB_TRACK_LIGHT } else { KNOB_TRACK_DARK })
            .unwrap_or_default(),
    );

    // Rotary selector ticks on a ring outside the knob.
    if look.ticks > 1 {
        let q = (d / 48.0).clamp(0.25, 1.6);
        let ring = d / 2.0 + 0.18 * d;
        let sel = (v * (look.ticks - 1) as f32).round() as usize;
        for i in 0..look.ticks {
            let a = -135.0 + 270.0 * i as f32 / (look.ticks - 1) as f32;
            let col = if i == sel { look.accent } else { hex("#6B7180") };
            painter.line_segment(
                [polar(c, ring - 3.0 * q, a), polar(c, ring + 3.0 * q, a)],
                Stroke::new((2.0 * q).max(1.0 / ppp), tint(col)),
            );
        }
    }

    if show_arc {
        let id = |p: Pos2| p;
        let glow = matches!(look.state, KnobState::Hover | KnobState::Active);
        let (a0, a1) = if look.detent { (0.0f32.min(deg), 0.0f32.max(deg)) } else { (-135.0, deg) };
        let full = arc_line(c, r_arc, -135.0, 135.0, ppp);
        if glow {
            // A soft accent halo, drawn as wider and fainter strokes.
            for (k, a) in [(4.0, 0.12), (2.5, 0.2), (1.2, 0.3)] {
                let halo = [(full.clone(), false)];
                stroke_polylines(painter, &halo, &id, (sw + 2.0 * k) * u, theme::alpha(acc, a), true);
            }
        }
        stroke_polylines(painter, &[(full, false)], &id, sw * u, track, true);
        if a1 - a0 >= 0.6 {
            stroke_polylines(painter, &[(arc_line(c, r_arc, a0, a1, ppp), false)], &id, sw * u, acc, true);
        }
        if look.detent {
            let len = (dc * 0.1).max(4.0) * u;
            let top = c.y - d / 2.0;
            stroke_polylines(
                painter,
                &[(vec![pos2(c.x, top), pos2(c.x, top + len)], false)],
                &id,
                1.5 * u,
                track,
                false,
            );
        }
    }

    let inset = if show_arc { (dc * 0.14).round() } else { 0.0 };
    let bd = dc - 2.0 * inset;
    let br = bd / 2.0 * u;
    let (bg, sh) = knob_body(look.style.key());
    let body = Elem::circle(c, br, u);
    let mut mesh = Mesh::default();
    css::element_mesh_cached(painter.ctx(), &mut mesh, &body, bg, sh, tint, ppp);
    painter.add(Shape::mesh(mesh));

    // Build the pointer upright at the top of the body, then rotate it.
    let top = c.y - br;
    let bx = |l: f32, t: f32, w: f32, h: f32| {
        Rect::from_min_size(pos2(c.x - w * u / 2.0 + l * u, top + t * bd * u), vec2(w, h * bd) * u)
    };
    let mut mesh = Mesh::default();
    let flat = |mesh: &mut Mesh, r: Rect, rad: f32, col: &str, glow: &str| {
        css::element_mesh_cached(painter.ctx(), mesh, &Elem::new(r, [rad * u; 4], u), col, glow, tint, ppp);
    };
    let acc_s = css::hex_color(look.accent);
    match look.style {
        KnobStyle::Jewel => {
            let w = bd * 0.14;
            let r = Rect::from_min_size(pos2(c.x - w * u / 2.0, top + 0.09 * bd * u), Vec2::splat(w * u));
            flat(&mut mesh, r, w / 2.0, &acc_s, &format!("0 0 6px {acc_s}"));
        }
        KnobStyle::Skirt => flat(&mut mesh, bx(0.0, 0.03, 2.0, 0.42), 1.0, KNOB_SKIRT_PTR, ""),
        KnobStyle::Chrome => flat(&mut mesh, bx(0.0, 0.07, 2.0, 0.32), 1.0, KNOB_CHROME_PTR, ""),
        KnobStyle::Trim => flat(&mut mesh, bx(0.0, 0.12, 2.0, 0.76), 0.0, KNOB_TRIM_PTR, ""),
        KnobStyle::Bold => {
            let w = (bd * 0.11).max(3.0);
            flat(&mut mesh, bx(0.0, 0.04, w, 0.40), 2.0, &acc_s, &format!("0 0 5px {acc_s}"));
        }
        KnobStyle::Chicken => chicken_blade(&mut mesh, c, top, bd * u, tint, ppp),
    }
    css::rotate_mesh(&mut mesh, c, deg);
    painter.add(Shape::mesh(mesh));

    if look.focused {
        painter.circle_stroke(c, d / 2.0 + 3.0, Stroke::new(2.0, p().accent));
    }
    if !look.badge.is_empty() {
        // The badge overlaps the knob's top-right edge.
        let font = theme::ui(700, 8.0 * u);
        let tw = theme::text_width(painter, &look.badge, font.clone(), 0.04) + 0.04 * 8.0 * u;
        let size = vec2(tw + 8.0 * u, 13.0 * u);
        let rect = Rect::from_min_size(pos2(c.x + d / 2.0 + 8.0 * u - size.x, c.y - d / 2.0 - 5.0 * u), size);
        css::element(painter, &Elem::new(rect, [6.0 * u; 4], u), KNOB_BADGE_BG, "", tint);
        theme::css_text(
            painter,
            rect.left() + 4.0 * u,
            rect.right() - 4.0 * u,
            rect.top() + 1.0 * u,
            CssAlign::Left,
            &look.badge,
            font,
            11.0 * u,
            0.04,
            tint(hex(KNOB_BADGE_INK)),
            None,
        );
    }
}

/// Paints the chicken-head pointer upright, before rotation. It is a tapered blade with a
/// gradient across it and a cream inlay stripe near the top.
fn chicken_blade(mesh: &mut Mesh, c: Pos2, top: f32, bd: f32, tint: Tint, ppp: f32) {
    let (w, h) = (0.3 * bd, 0.92 * bd);
    let r = Rect::from_min_size(pos2(c.x - w / 2.0, top + 0.04 * bd), vec2(w, h));
    let at = |fx: f32, fy: f32| pos2(r.left() + fx * w, r.top() + fy * h);
    let poly = vec![at(0.5, 0.0), at(0.72, 0.46), at(0.62, 1.0), at(0.38, 1.0), at(0.28, 0.46)];
    let blade = css_stops(KNOB_CHICKEN_BLADE, w, tint);
    let inlay = css_stops(KNOB_CHICKEN_INLAY, w, tint);
    let tx = move |p: Pos2| p.x - r.left();
    let inner = paint::offset_outline(&poly, -paint::feather_h(ppp));
    paint::bands(mesh, &inner, &tx, &blade);
    // The inlay band covers 40 percent of the blade's height, close to its top.
    let (y0, y1) = (r.top() + 0.06 * 0.6 * h, r.top() + 0.06 * 0.6 * h + 0.4 * h);
    let band = vec![pos2(r.left(), y0), pos2(r.right(), y0), pos2(r.right(), y1), pos2(r.left(), y1)];
    let clip = css::clip_convex(&band, &inner);
    if clip.len() >= 3 {
        paint::bands(mesh, &clip, &tx, &inlay);
    }
    let cols: Vec<Color32> = poly
        .iter()
        .map(|p| {
            let base = paint::sample(&blade, tx(*p));
            if (y0..=y1).contains(&p.y) { css::over(paint::sample(&inlay, tx(*p)), base) } else { base }
        })
        .collect();
    paint::feather_outline(mesh, &poly, &cols, ppp);
}

/// Stops of a single left-to-right `linear-gradient` across width `w`.
fn css_stops(s: &str, w: f32, tint: Tint) -> Vec<(f32, Color32)> {
    match css::parse_background(s).as_ref().and_then(|b| b.0.first()) {
        Some(css::Layer::Linear { stops, .. }) => css::resolve_stops(stops, w, 1.0, tint),
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Interaction
// ---------------------------------------------------------------------------

/// Raw integer range of a knob or slider, shared by every continuous control.
#[derive(Debug, Clone, Copy)]
pub struct RawRange {
    /// Lowest raw value.
    pub min: i64,
    /// Highest raw value.
    pub max: i64,
    /// Default raw value, which Ctrl+click restores.
    pub default: i64,
}

impl From<&stompdeck_core::model::ParamDef> for RawRange {
    fn from(d: &stompdeck_core::model::ParamDef) -> Self {
        Self { min: d.raw_min, max: d.raw_max, default: d.default.unwrap_or(d.raw_min) }
    }
}

impl RawRange {
    /// `raw` as a fraction of the range, from 0 to 1. An empty range gives 0.
    pub fn norm(&self, raw: i64) -> f32 {
        if self.max <= self.min { 0.0 } else { (raw - self.min) as f32 / (self.max - self.min) as f32 }
    }
    /// `raw` kept inside the range.
    pub fn clamp(&self, raw: i64) -> i64 {
        raw.clamp(self.min, self.max)
    }
    /// Number of steps in the range, at least 1.
    pub fn span(&self) -> i64 {
        (self.max - self.min).max(1)
    }
    /// Raw value at fraction `f` of the range, rounded to the nearest step and kept inside the
    /// range, even when the range holds a single value.
    pub fn at(&self, f: f32) -> i64 {
        self.clamp(self.min + (f * self.span() as f32).round() as i64)
    }
}

/// Outcome of one frame of knob interaction.
#[derive(Debug, Default)]
pub struct KnobEvent {
    /// The new raw value, set only when it changed.
    pub value: Option<i64>,
    /// Set when a new undo step should begin. That happens when a drag starts and on the first
    /// wheel or key step of a burst.
    pub begin_edit: bool,
}

/// Drag, wheel and keyboard handling shared by knobs and sliders. Dragging `drag_px_full` points
/// covers the whole range. With `vertical` set the control drags up and down, as knobs and
/// vertical sliders do. Shift gives finer drag steps and turns each wheel step into a tenth of the
/// range. Ctrl+click restores the default.
pub fn interact_value(
    ui: &Ui,
    resp: &Response,
    raw: i64,
    range: RawRange,
    drag_px_full: f32,
    vertical: bool,
) -> KnobEvent {
    let mut ev = KnobEvent::default();
    let id = resp.id.with("acc");
    let mut new = raw;
    if resp.drag_started() {
        ev.begin_edit = true;
        ui.data_mut(|d| d.insert_temp(id, raw as f32));
    }
    if resp.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let delta = resp.drag_delta();
        let d = if vertical { -delta.y } else { delta.x };
        let per_px = range.span() as f32 / drag_px_full * if fine { 0.1 } else { 1.0 };
        let acc: f32 = ui.data(|m| m.get_temp(id)).unwrap_or(raw as f32);
        let acc = (acc + d * per_px).clamp(range.min as f32, range.max as f32);
        ui.data_mut(|m| m.insert_temp(id, acc));
        new = acc.round() as i64;
    }
    if resp.hovered() && !resp.dragged() {
        let shift = ui.input(|i| i.modifiers.shift);
        let notch: f32 = ui.input(|i| {
            i.events
                .iter()
                .map(|e| match e {
                    egui::Event::MouseWheel { delta, .. } => delta.y.signum() * (delta.y != 0.0) as u8 as f32,
                    _ => 0.0,
                })
                .sum()
        });
        if notch != 0.0 {
            let step = if shift { (range.span() as f32 * 0.1).max(1.0) as i64 } else { 1 };
            new = range.clamp(raw + notch as i64 * step);
            ev.begin_edit = burst_start(ui, resp.id);
        }
    }
    if resp.has_focus() {
        let (up, down, pgup, pgdn, home, end) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowUp) || i.key_pressed(egui::Key::ArrowRight),
                i.key_pressed(egui::Key::ArrowDown) || i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::PageUp),
                i.key_pressed(egui::Key::PageDown),
                i.key_pressed(egui::Key::Home),
                i.key_pressed(egui::Key::End),
            )
        });
        let big = (range.span() as f32 * 0.1).max(1.0) as i64;
        let k = if up {
            Some(raw + 1)
        } else if down {
            Some(raw - 1)
        } else if pgup {
            Some(raw + big)
        } else if pgdn {
            Some(raw - big)
        } else if home {
            Some(range.min)
        } else if end {
            Some(range.max)
        } else {
            None
        };
        if let Some(k) = k {
            new = range.clamp(k);
            ev.begin_edit = burst_start(ui, resp.id);
        }
    }
    // Ctrl+click restores the default.
    if resp.clicked() && ui.input(|i| i.modifiers.command) {
        new = range.default;
        ev.begin_edit = true;
    }
    if new != raw {
        ev.value = Some(new);
    } else if !resp.drag_started() {
        ev.begin_edit = false;
    }
    ev
}

/// Wheel and key steps on one control less than 600 ms apart make a single undo step.
fn burst_start(ui: &Ui, id: Id) -> bool {
    let key = id.with("burst");
    let now = ui.input(|i| i.time);
    let last: Option<f64> = ui.data(|d| d.get_temp(key));
    ui.data_mut(|d| d.insert_temp(key, now));
    last.is_none_or(|t| now - t > 0.6)
}

/// The value bubble shown above a knob while it is dragged.
pub fn value_bubble(painter: &Painter, above: Pos2, text: &str) {
    let g = theme::galley(painter, text.to_owned(), theme::mono(500, 12.0), p().hi, 0.0);
    let size = g.size() + vec2(12.0, 6.0);
    let rect = Rect::from_center_size(above - vec2(0.0, size.y / 2.0 + 4.0), size);
    paint::shadow(painter, rect, 6.0, 4.0, 10.0, 0.0, Color32::from_black_alpha(120));
    painter.rect_filled(rect, 6.0, p().bg2);
    painter.rect_stroke(rect, 6.0, Stroke::new(1.0, p().line), egui::StrokeKind::Inside);
    painter.galley(rect.center() - g.size() / 2.0, g, p().hi);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `at` rounds to the nearest step and never leaves the range, even for a range of one value.
    #[test]
    fn raw_range_at_stays_in_range() {
        let r = RawRange { min: 0, max: 10, default: 0 };
        assert_eq!((r.at(0.0), r.at(0.44), r.at(0.46), r.at(1.0)), (0, 4, 5, 10));
        assert_eq!((r.at(-0.5), r.at(1.5)), (0, 10));
        let one = RawRange { min: 3, max: 3, default: 3 };
        assert_eq!((one.at(0.0), one.at(0.7), one.at(1.0)), (3, 3, 3));
    }
}
