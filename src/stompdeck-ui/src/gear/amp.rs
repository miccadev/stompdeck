// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — amp head drawing
// Copyright (C) 2026 Micca Dev
//
// Draws an amp head with its knobs, pilot light and power toggle, for the amp stage and the amp
// picker.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Each head takes its colours from its era, and a model may override the piping, the plate and
//! the ink.

use eframe::egui::{Painter, Pos2, Rect, pos2, vec2};

use super::parts::{corner_caps, ink_is_dark};
use super::tables::{
    AMP_CAP_BG, AMP_FRAME_SHADOW, AMP_HANDLE_BG, AMP_HANDLE_SHADOW, AMP_LEVER_BG, AMP_PILOT_OFF_BG,
    AMP_PILOT_OFF_SHADOW, AMP_PILOT_ON_BG, AMP_PILOT_ON_SHADOW, AMP_PLATE_SHADOW, AMP_TOGGLE_BG,
    AMP_TOGGLE_SHADOW, Era, NameFace, amp_era,
};
use super::{AmpFinish, AmpHits, GearKnob};
use crate::css::{self, Elem};
use crate::theme::{self, CssAlign, Tint, bypass, hex, no_tint};
use crate::widgets::colours;
use crate::widgets::knob::{KnobLook, KnobStyle, paint_knob};

/// The knob row inside the control plate, at scale 1.
const KNOB_TOP: f32 = 76.0;
const KNOB_D: f32 = 56.0;
const CELL_X0: f32 = 38.0;
const CELL_W: f32 = 74.0;
const CELL_PITCH: f32 = 80.0;
/// Right edge of the column that holds the pilot, the toggle and the POWER label.
const CLUSTER_RIGHT: f32 = 532.0;
/// Width of the POWER label, including the letter spacing after the last letter.
const POWER_W: f32 = 35.4;

/// Centre of the right-hand column, which is as wide as the POWER label or the pilot.
fn cluster_cx() -> f32 {
    CLUSTER_RIGHT - POWER_W.max(18.0) / 2.0
}

/// The era's colours with the model's own overrides applied.
struct Look {
    era: &'static Era,
    pipe: String,
    plate: String,
    ink: String,
    name: String,
    light: bool,
}

fn look(f: &AmpFinish) -> Look {
    let era = amp_era(&f.era);
    let pipe = f.pipe.clone().unwrap_or_else(|| era.pipe.to_owned());
    let name = if f.pipe.is_some() && era.key == "house" { pipe.clone() } else { era.name.to_owned() };
    let light = match &f.ink {
        Some(ink) => ink_is_dark(ink),
        None => matches!(era.key, "plexi" | "tweed" | "solid" | "acoustic"),
    };
    Look {
        era,
        pipe,
        plate: f.plate.clone().unwrap_or_else(|| era.plate.to_owned()),
        ink: f.ink.clone().unwrap_or_else(|| era.ink.to_owned()),
        name,
        light,
    }
}

/// Where the knobs and the pilot of an amp head go, without painting anything. Every era shares
/// this layout.
pub fn layout_amp(top_left: Pos2, scale: f32, n_knobs: usize) -> AmpHits {
    let u = |x: f32, y: f32| top_left + vec2(x, y) * scale;
    AmpHits {
        knobs: (0..n_knobs)
            .map(|i| {
                (u(CELL_X0 + i as f32 * CELL_PITCH + CELL_W / 2.0, KNOB_TOP + KNOB_D / 2.0), KNOB_D * scale)
            })
            .collect(),
        pilot: (u(cluster_cx(), KNOB_TOP + 9.0), 18.0 * scale),
    }
}

/// Paints an amp head at `top_left` and returns where its controls landed. `scale` multiplies the
/// base size. When `on` is false the amp block is off, so the head is greyed out and the pilot is
/// dark.
pub fn paint_amp(
    painter: &Painter,
    top_left: Pos2,
    scale: f32,
    f: &AmpFinish,
    knobs: &[GearKnob],
    on: bool,
) -> AmpHits {
    let s = scale;
    let tint: Tint = if on { no_tint } else { bypass };
    let l = look(f);
    let hits = layout_amp(top_left, s, knobs.len());
    let u = |x: f32, y: f32| top_left + vec2(x, y) * s;
    let bx = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(u(x, y), vec2(w, h) * s);
    let r4 = |a: f32, b: f32, c: f32, d: f32| [a * s, b * s, c * s, d * s];

    // The handle and its end caps go first, so the frame covers their lower edges.
    css::element(
        painter,
        &Elem::new(bx(202.0, 0.0, 168.0, 16.0), r4(8.0, 8.0, 3.0, 3.0), s),
        AMP_HANDLE_BG,
        AMP_HANDLE_SHADOW,
        tint,
    );
    for x in [194.0, 364.0] {
        css::fill(painter, &Elem::new(bx(x, 6.0, 14.0, 12.0), [3.0 * s; 4], s), AMP_CAP_BG, tint);
    }
    let frame = Elem::new(bx(0.0, 10.0, 572.0, 184.0), [14.0 * s; 4], s);
    css::element(painter, &frame, l.era.frame, &AMP_FRAME_SHADOW.replace("{pipe}", &l.pipe), tint);
    if !matches!(l.era.key, "tweed" | "acoustic" | "chime") {
        let at = Rect::from_min_max(pos2(-2.0, 8.0), pos2(554.0, 176.0));
        corner_caps(painter, top_left, s, at, 20.0, 10.0, tint);
    }
    let (font, fs) = match l.era.face {
        NameFace::Shoulders => (theme::gear(800, 30.0 * s), 30.0),
        NameFace::Damion => (theme::script(34.0 * s), 34.0),
    };
    if theme::legible(painter, fs * s) {
        theme::css_text(
            painter,
            u(26.0, 0.0).x,
            u(572.0, 0.0).x,
            u(0.0, 20.0).y,
            CssAlign::Left,
            &f.name,
            font,
            fs * s,
            0.02,
            tint(theme::parse_color(&l.name).unwrap_or(colours::LIGHT_TEXT)),
            Some((vec2(0.0, 1.0 * s), tint(hex("#0000004d")))),
        );
    }
    let plate = Elem::new(bx(20.0, 62.0, 532.0, 116.0), [8.0 * s; 4], s);
    css::element(painter, &plate, &l.plate, &AMP_PLATE_SHADOW.replace("{pipe}", &l.pipe), tint);

    let ink = tint(theme::parse_color(&l.ink).unwrap_or(colours::LIGHT_TEXT));
    let look_base =
        KnobLook { style: KnobStyle::parse(l.era.ks), light_track: l.light, unit: s, ..Default::default() };
    for (k, &(c, d)) in knobs.iter().zip(&hits.knobs) {
        paint_knob(painter, c, d, k.v, &k.look(&look_base), tint);
        if theme::legible(painter, 10.0 * s) && !k.label.is_empty() {
            theme::css_text(
                painter,
                c.x,
                c.x,
                c.y + d / 2.0 + 5.0 * s,
                CssAlign::Center,
                &k.label.to_uppercase(),
                theme::ui(700, 10.0 * s),
                12.0 * s,
                0.14,
                ink,
                None,
            );
        }
    }
    // The right-hand column holds the pilot, the power toggle and the POWER label.
    let cx = cluster_cx();
    let (pc, pd) = hits.pilot;
    let (pilot_bg, pilot_shadow) =
        if on { (AMP_PILOT_ON_BG, AMP_PILOT_ON_SHADOW) } else { (AMP_PILOT_OFF_BG, AMP_PILOT_OFF_SHADOW) };
    css::element(painter, &Elem::circle(pc, pd / 2.0, s), pilot_bg, pilot_shadow, no_tint);
    let toggle = bx(cx - 7.0, KNOB_TOP + 28.0, 14.0, 30.0);
    css::element(painter, &Elem::new(toggle, [7.0 * s; 4], s), AMP_TOGGLE_BG, AMP_TOGGLE_SHADOW, tint);
    let lever = Rect::from_min_size(toggle.min + vec2(2.0, 2.0) * s, vec2(10.0, 14.0) * s);
    css::fill(painter, &Elem::new(lever, [5.0 * s; 4], s), AMP_LEVER_BG, tint);
    if theme::legible(painter, 8.0 * s) {
        theme::css_text(
            painter,
            u(cx, 0.0).x,
            u(cx, 0.0).x,
            u(0.0, KNOB_TOP + 68.0).y,
            CssAlign::Center,
            "POWER",
            theme::ui(700, 8.0 * s),
            10.0 * s,
            0.14,
            ink,
            None,
        );
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn amp(era: &str) -> AmpFinish {
        AmpFinish {
            name: "X".into(),
            wire: String::new(),
            era: era.into(),
            pipe: None,
            plate: None,
            ink: None,
        }
    }

    #[test]
    fn knob_cells_sit_in_their_columns() {
        let h = layout_amp(Pos2::ZERO, 1.0, 5);
        let xs: Vec<f32> = h.knobs.iter().map(|k| k.0.x).collect();
        assert_eq!(xs, vec![75.0, 155.0, 235.0, 315.0, 395.0]);
        assert!(h.knobs.iter().all(|k| k.0.y == 104.0 && k.1 == 56.0));
        // The pilot sits at the top of the right-hand column.
        assert_eq!(h.pilot.0.y, 85.0);
        assert!((h.pilot.0.x - 514.3).abs() < 0.5);
    }

    #[test]
    fn model_overrides() {
        let mut a = amp("house");
        a.pipe = Some("#3FD8FF".into());
        let l = look(&a);
        assert_eq!(l.name, "#3FD8FF", "house + pipe → name = pipe");
        assert!(!l.light);
        a.ink = Some("#1f2126".into());
        assert!(look(&a).light);
        assert!(look(&amp("tweed")).light);
        assert!(!look(&amp("modern")).light);
    }
}
