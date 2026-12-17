// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — effect pedal drawing
// Copyright (C) 2026 Micca Dev
//
// Draws a stomp box or treadle for each effect model, from its finish in effects.json. The
// pedalboard, the editor and the pickers all use it.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::sync::OnceLock;

use eframe::egui::{Color32, FontId, Painter, Pos2, Rect, Vec2, pos2, vec2};

use super::parts::{Polylines, ellipse, ink_is_dark, stroke_polylines};
use super::tables::{
    MOTIF_REPEATS, MOTIFS, PEDAL_CAP_BG, PEDAL_CAP_SHADOW, PEDAL_ENC_BG, PEDAL_ENC_SHADOW, PEDAL_FINISH,
    PEDAL_GAUGE_BG, PEDAL_JACK_L_BG, PEDAL_JACK_R_BG, PEDAL_LED_OFF_BG, PEDAL_LED_OFF_SHADOW,
    PEDAL_LED_ON_BG, PEDAL_LED_ON_SHADOW, PEDAL_SCREW_BG, PEDAL_SCREW_SHADOW, PEDAL_SWITCH_BG,
    PEDAL_SWITCH_SHADOW, PEDAL_TREAD_BG, PEDAL_TREAD_SHADOW, lookup,
};
use super::{EffectFinish, GearKnob, PedalHits, PedalShape, pedal_size};
use crate::css::{self, Elem};
use crate::theme::{self, CssAlign, Tint, alpha, bypass, no_tint, p};
use crate::widgets::icon::parse_path;
use crate::widgets::knob::{KnobLook, KnobStyle, paint_knob};

/// Gap between a knob and its label, and the height of the label line.
const LABEL_GAP: f32 = 4.0;
const LABEL_H: f32 = 14.0;

/// Column count and knob diameter for a pedal shape and knob count.
fn grid_for(shape: PedalShape, n: usize) -> (usize, f32) {
    match shape {
        PedalShape::Wide => (3, if n > 6 { 40.0 } else { 58.0 }),
        _ if n <= 2 => (n.max(1), if n == 1 { 76.0 } else { 62.0 }),
        _ if n == 3 => (3, 50.0),
        _ if n == 4 => (2, 54.0),
        _ => (3, 48.0),
    }
}

/// Centre and diameter of each knob at scale 1. The knobs sit in equal columns, and a partial last
/// row starts at the left. Rows move closer together when there are more than six knobs.
fn knob_cells(shape: PedalShape, n: usize) -> Vec<(Pos2, f32)> {
    let (cols, d) = grid_for(shape, n);
    let w = shape.base().x;
    let col_w = (w - 28.0 - (cols as f32 - 1.0) * 4.0) / cols as f32;
    let row_gap = if n > 6 { 4.0 } else { 10.0 };
    let row_h = d + LABEL_GAP + LABEL_H;
    (0..n)
        .map(|i| {
            let (row, col) = (i / cols, i % cols);
            let cx = 14.0 + col as f32 * (col_w + 4.0) + col_w / 2.0;
            let cy = 28.0 + row as f32 * (row_h + row_gap) + d / 2.0;
            (pos2(cx, cy), d)
        })
        .collect()
}

/// Top of the name area at scale 1. It sits lower on treadles and on pedals with more than six
/// knobs.
fn name_top(shape: PedalShape, n: usize) -> f32 {
    match shape {
        PedalShape::Treadle => 250.0,
        _ if n > 6 => 222.0,
        _ => 206.0,
    }
}

/// Font size of the name, smaller for longer names. `len` counts the characters of the name.
fn name_size(shape: PedalShape, len: usize) -> f32 {
    match shape {
        PedalShape::Treadle => {
            if len > 8 {
                18.0
            } else {
                22.0
            }
        }
        _ if len > 12 => 24.0,
        _ if len > 9 => 28.0,
        _ => 32.0,
    }
}

/// Where the parts of a pedal go, without painting anything. `n_knobs` is the number of knobs to
/// place, and treadles place none.
pub fn layout_pedal(top_left: Pos2, scale: f32, f: &EffectFinish, n_knobs: usize) -> PedalHits {
    let shape = PedalShape::parse(&f.shape);
    let w = shape.base().x;
    let u = |x: f32, y: f32| top_left + vec2(x, y) * scale;
    let knobs = if shape == PedalShape::Treadle {
        Vec::new()
    } else {
        knob_cells(shape, n_knobs).into_iter().map(|(c, d)| (u(c.x, c.y), d * scale)).collect()
    };
    // Treadles have their LED and footswitch lower down.
    let (led_top, fs_top) = if shape == PedalShape::Treadle { (286.0, 298.0) } else { (262.0, 284.0) };
    PedalHits {
        rect: Rect::from_min_size(top_left, pedal_size(f, scale)),
        knobs,
        led: (u(w / 2.0, led_top + 5.0), 10.0 * scale),
        footswitch: (u(w / 2.0, fs_top + 30.0), 60.0 * scale),
    }
}

/// Paints a pedal and returns where its controls landed. When `on` is false the block is off, so
/// the pedal is greyed out and the LED is dark. `led` draws the status LED, which blocks that
/// cannot be switched off, such as Volume, do without.
pub fn paint_pedal_opts(
    painter: &Painter,
    top_left: Pos2,
    scale: f32,
    f: &EffectFinish,
    knobs: &[GearKnob],
    on: bool,
    led: bool,
) -> PedalHits {
    let s = scale;
    let tint: Tint = if on { no_tint } else { bypass };
    let shape = PedalShape::parse(&f.shape);
    let is_t = shape == PedalShape::Treadle;
    let base = shape.base();
    let (w, h) = (base.x, base.y);
    let n = if is_t { 0 } else { knobs.len() };
    let hits = layout_pedal(top_left, s, f, n);
    let u = |x: f32, y: f32| top_left + vec2(x, y) * s;
    let bx = |x: f32, y: f32, bw: f32, bh: f32| Rect::from_min_size(u(x, y), vec2(bw, bh) * s);
    let rad = if is_t { 26.0 } else { 20.0 };
    let ink_c = theme::parse_color(&f.ink).unwrap_or(p().hi);
    let ink = tint(ink_c);

    // The finish overlay shares the enclosure's box and radius.
    let enc = Elem::new(hits.rect, [rad * s; 4], s);
    let enc_bg = PEDAL_ENC_BG.replace("{c1}", &f.c1).replace("{c2}", &f.c2);
    css::element(painter, &enc, &enc_bg, PEDAL_ENC_SHADOW, tint);
    if let Some(fin) = lookup(PEDAL_FINISH, &f.finish) {
        css::fill(painter, &enc, fin, tint);
    }
    // Corner screws, except on treadles.
    if !is_t {
        for (x, y) in [(8.0, 8.0), (w - 15.0, 8.0), (8.0, h - 15.0), (w - 15.0, h - 15.0)] {
            let e = Elem::new(bx(x, y, 7.0, 7.0), [3.5 * s; 4], s);
            css::element(painter, &e, PEDAL_SCREW_BG, PEDAL_SCREW_SHADOW, tint);
        }
    }
    let upper = f.name.to_uppercase();
    let fs = name_size(shape, upper.chars().count());
    let nt = name_top(shape, n);
    // Stripes above and below the name.
    if let Some(sc) = theme::parse_color(&f.stripe) {
        let col = alpha(tint(sc), 0.85);
        for y in [nt - 6.0, nt + fs + 12.0] {
            let r = bx(22.0, y, w - 44.0, 2.0);
            painter.rect_filled(r, 1.0 * s, col);
        }
    }
    // The side jacks overlap the enclosure's edge.
    css::fill(painter, &Elem::new(bx(-5.0, 64.0, 7.0, 24.0), [2.0 * s; 4], s), PEDAL_JACK_L_BG, tint);
    css::fill(painter, &Elem::new(bx(w - 2.0, 64.0, 7.0, 24.0), [2.0 * s; 4], s), PEDAL_JACK_R_BG, tint);
    // The type label at the top, in faded ink.
    if theme::legible(painter, 9.0 * s) && !f.tag.is_empty() {
        theme::css_text(
            painter,
            u(0.0, 0.0).x,
            u(w, 0.0).x,
            u(0.0, 9.0).y,
            CssAlign::Center,
            &f.tag.to_uppercase(),
            theme::ui(700, 9.0 * s),
            12.0 * s,
            0.32,
            alpha(ink, 0.7),
            None,
        );
    }

    if is_t {
        let tread = Elem::new(bx(24.0, 28.0, w - 48.0, 206.0), [16.0 * s; 4], s);
        css::element(painter, &tread, PEDAL_TREAD_BG, PEDAL_TREAD_SHADOW, tint);
        let gauge = bx(w - 16.0, 60.0, 4.0, 140.0);
        css::fill(painter, &Elem::new(gauge, [2.0 * s; 4], s), PEDAL_GAUGE_BG, tint);
        let v = knobs.first().map_or(0.62, |k| k.v.clamp(0.0, 1.0));
        if v > 0.0 {
            let fill = Rect::from_min_max(pos2(gauge.left(), gauge.bottom() - gauge.height() * v), gauge.max);
            let acc = css::hex_color(p().accent);
            css::element(painter, &Elem::new(fill, [2.0 * s; 4], s), &acc, &format!("0 0 6px {acc}"), tint);
        }
    } else {
        let look_base = KnobLook {
            style: KnobStyle::parse(&f.kstyle),
            light_track: ink_is_dark(&f.ink),
            unit: s,
            ..Default::default()
        };
        for (k, &(c, d)) in knobs.iter().zip(&hits.knobs) {
            paint_knob(painter, c, d, k.v, &k.look(&look_base), tint);
            if theme::legible(painter, 12.0 * s) && !k.label.is_empty() {
                let extra = if k.ticks > 1 { 0.18 * d + 3.0 * s } else { 0.0 };
                theme::css_text(
                    painter,
                    c.x,
                    c.x,
                    c.y + d / 2.0 + LABEL_GAP * s + extra,
                    CssAlign::Center,
                    &k.label.to_uppercase(),
                    theme::gear(600, 12.0 * s),
                    LABEL_H * s,
                    0.08,
                    ink,
                    None,
                );
            }
        }
    }

    // The motif is stretched over a band behind the name and drawn faintly.
    paint_motif(painter, &f.motif, bx(20.0, nt - 12.0, w - 40.0, 64.0), s, alpha(ink, 0.24));

    // The name wraps at spaces, as CSS text does.
    if theme::legible(painter, fs * s) {
        let font = theme::gear(800, fs * s);
        let max_w = (w - 16.0) * s;
        let lines = wrap(painter, &upper, &font, 0.04, max_w);
        for (i, line) in lines.iter().enumerate() {
            theme::css_text(
                painter,
                u(8.0, 0.0).x,
                u(w - 8.0, 0.0).x,
                u(0.0, nt + 4.0 + i as f32 * fs).y,
                CssAlign::Center,
                line,
                font.clone(),
                fs * s,
                0.04,
                ink,
                Some((vec2(0.0, 1.0 * s), tint(theme::hex("#00000059")))),
            );
        }
    }

    if led {
        paint_led(painter, hits.led.0, hits.led.1, on, s);
    }
    paint_footswitch(painter, hits.footswitch.0, hits.footswitch.1, tint);
    hits
}

/// Breaks `text` at spaces into lines that fit `max_w` where they can, as CSS does.
fn wrap(painter: &Painter, text: &str, font: &FontId, ls: f32, max_w: f32) -> Vec<String> {
    let width = |s: &str| theme::text_width(painter, s, font.clone(), ls) + ls * font.size;
    if width(text) <= max_w + 0.01 {
        return vec![text.to_owned()];
    }
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.split(' ') {
        let cand = if cur.is_empty() { word.to_owned() } else { format!("{cur} {word}") };
        if !cur.is_empty() && width(&cand) > max_w + 0.01 {
            lines.push(std::mem::replace(&mut cur, word.to_owned()));
        } else {
            cur = cand;
        }
    }
    lines.push(cur);
    lines
}

/// Paints the green status LED with diameter `d`. `s` is the gear scale.
pub fn paint_led(painter: &Painter, c: Pos2, d: f32, on: bool, s: f32) {
    let (bg, shadow) =
        if on { (PEDAL_LED_ON_BG, PEDAL_LED_ON_SHADOW) } else { (PEDAL_LED_OFF_BG, PEDAL_LED_OFF_SHADOW) };
    css::element(painter, &Elem::circle(c, d / 2.0, s), bg, shadow, no_tint);
}

/// Paints a stomp footswitch of diameter `d`, a metal nut with a domed cap inside it.
pub fn paint_footswitch(painter: &Painter, c: Pos2, d: f32, tint: Tint) {
    let s = d / 60.0;
    css::element(painter, &Elem::circle(c, d / 2.0, s), PEDAL_SWITCH_BG, PEDAL_SWITCH_SHADOW, tint);
    css::element(painter, &Elem::circle(c, d / 2.0 * 0.72, s), PEDAL_CAP_BG, PEDAL_CAP_SHADOW, tint);
}

/// The strokes of a motif, with the polylines and stroke width of each SVG path.
type Motif = Vec<(Polylines, f32)>;

/// Every motif by key, parsed on first use.
fn motifs() -> &'static [(&'static str, Motif)] {
    static M: OnceLock<Vec<(&'static str, Motif)>> = OnceLock::new();
    M.get_or_init(|| {
        MOTIFS
            .iter()
            .map(|(k, paths)| (*k, paths.iter().map(|(d, w)| (parse_path(d), *w)).collect()))
            .collect()
    })
}

/// Stretches a motif over `band`, ignoring its aspect ratio. Motifs are drawn on a 200 by 64
/// grid. `col` already carries the motif's opacity.
fn paint_motif(painter: &Painter, motif: &str, band: Rect, s: f32, col: Color32) {
    let sx = band.width() / 200.0;
    let sy = band.height() / 64.0;
    let map = |p: Pos2| pos2(band.left() + p.x * sx, band.top() + p.y * sy);
    if motif == "repeats" {
        for [cx, cy, r, sw] in MOTIF_REPEATS {
            let n = crate::paint::circle_segments(r * sx.max(sy), painter.pixels_per_point()).min(96);
            let line = ellipse(pos2(*cx, *cy), Vec2::splat(*r), n);
            stroke_polylines(painter, &[(line, true)], &map, sw * s, col, false);
        }
        return;
    }
    if let Some((_, paths)) = motifs().iter().find(|(k, _)| *k == motif) {
        for (lines, sw) in paths {
            stroke_polylines(painter, lines, &map, sw * s, col, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finish(shape: &str) -> EffectFinish {
        EffectFinish {
            name: "Test".into(),
            wire: "dly.TEST".into(),
            tag: "DELAY".into(),
            shape: shape.into(),
            ..Default::default()
        }
    }

    #[test]
    fn grid_layouts() {
        let h = layout_pedal(Pos2::ZERO, 1.0, &finish("std"), 3);
        assert_eq!(h.knobs.len(), 3);
        assert!(h.knobs.iter().all(|(_, d)| (*d - 50.0).abs() < 1e-3));
        let h = layout_pedal(Pos2::ZERO, 1.0, &finish("wide"), 9);
        assert_eq!(h.knobs.len(), 9);
        assert!(h.knobs.iter().all(|(_, d)| (*d - 40.0).abs() < 1e-3));
        assert!(h.knobs.iter().all(|(c, d)| c.x - d / 2.0 >= 14.0 && c.x + d / 2.0 <= 286.0));
        let t = layout_pedal(Pos2::ZERO, 1.0, &finish("treadle"), 2);
        assert!(t.knobs.is_empty());
        assert_eq!(t.rect.size(), vec2(150.0, 360.0));
    }

    /// A partial last row starts in the first column.
    #[test]
    fn partial_rows_are_left_aligned() {
        let h = layout_pedal(Pos2::ZERO, 1.0, &finish("std"), 5);
        assert!((h.knobs[3].0.x - h.knobs[0].0.x).abs() < 1e-3);
        assert!((h.knobs[4].0.x - h.knobs[1].0.x).abs() < 1e-3);
        // Three columns share 184 units of the 220-wide enclosure, with 48-unit knobs.
        assert!((h.knobs[0].0.x - (14.0 + 184.0 / 6.0)).abs() < 1e-3);
        assert!((h.knobs[3].0.y - (28.0 + 48.0 + 18.0 + 10.0 + 24.0)).abs() < 1e-3);
    }

    #[test]
    fn led_and_footswitch_sit_at_their_heights() {
        let h = layout_pedal(Pos2::ZERO, 1.0, &finish("std"), 3);
        assert_eq!(h.led, (pos2(110.0, 267.0), 10.0));
        assert_eq!(h.footswitch, (pos2(110.0, 314.0), 60.0));
        let t = layout_pedal(Pos2::ZERO, 1.0, &finish("treadle"), 2);
        assert_eq!(t.led, (pos2(75.0, 291.0), 10.0));
        assert_eq!(t.footswitch, (pos2(75.0, 328.0), 60.0));
    }

    #[test]
    fn long_names_get_smaller_type() {
        assert_eq!(name_size(PedalShape::Std, 9), 32.0);
        assert_eq!(name_size(PedalShape::Std, 10), 28.0);
        assert_eq!(name_size(PedalShape::Std, 13), 24.0);
        assert_eq!(name_size(PedalShape::Treadle, 8), 22.0);
        assert_eq!(name_size(PedalShape::Treadle, 9), 18.0);
        assert_eq!(name_top(PedalShape::Wide, 9), 222.0);
    }

    #[test]
    fn motif_paths_parse() {
        for (k, paths) in motifs() {
            assert!(!paths.is_empty() && paths.iter().all(|(l, _)| !l.is_empty()), "{k}");
        }
        // The sweep motif uses quadratic curves, which flatten into many points.
        let sweep = &motifs().iter().find(|(k, _)| *k == "sweep").unwrap().1;
        assert!(sweep[0].0[0].0.len() > 4);
    }
}
