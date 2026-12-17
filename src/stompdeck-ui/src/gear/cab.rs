// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — cabinet drawing
// Copyright (C) 2026 Micca Dev
//
// Draws a speaker cabinet, or the icon of a digital or direct cabinet, for the amp stage, the
// editor and the cabinet picker.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::sync::OnceLock;

use eframe::egui::{Painter, Pos2, Rect, Vec2, pos2, vec2};

use super::parts::{Polylines, corner_caps, stroke_polylines, stroke_polylines_round};
use super::tables::{
    CAB_BADGE_BG, CAB_BADGE_INK, CAB_DUSTCAP_BG, CAB_DUSTCAP_SHADOW, CAB_FINISH, CAB_FRAME_SHADOW,
    CAB_GRILLE, CAB_GRILLE_SHADOW, CAB_ICON_DIGI, CAB_ICON_DIGI_INK, CAB_ICON_DIGI_STROKE, CAB_ICON_DIRECT,
    CAB_ICON_DIRECT_INK, CAB_ICON_DIRECT_RECT, CAB_ICON_DIRECT_STROKE, CAB_PIPE, CAB_PLATE_BG,
    CAB_PLATE_SHADOW, CAB_SPEAKER_BG, CAB_SPEAKER_SHADOW, CAB_SPEAKERS, lookup,
};
use super::{CabFinish, cab_size};
use crate::css::{self, Elem};
use crate::theme::{self, CssAlign, Tint, bypass, hex, no_tint};
use crate::widgets::icon::parse_path;

/// Text of the configuration badge.
fn badge_label(cfg: &str) -> String {
    match cfg {
        "digi" => "SPKR".into(),
        "direct" => "DI".into(),
        _ => cfg.to_uppercase(),
    }
}

/// Paints a cabinet with its nameplate and returns its rectangle. Without a finish it draws a
/// generic cabinet.
pub fn paint_cab(painter: &Painter, top_left: Pos2, scale: f32, f: Option<&CabFinish>, on: bool) -> Rect {
    paint_cab_opts(painter, top_left, scale, f, on, true)
}

/// Turns an SVG `<rect>`, given as x, y, width, height and corner radius, into the same closed
/// path. The path starts on the top edge.
pub(crate) fn rect_path([x, y, w, h, r]: [f32; 5]) -> String {
    format!(
        "M{} {y}h{}a{r} {r} 0 0 1 {r} {r}v{}a{r} {r} 0 0 1 -{r} {r}h-{}a{r} {r} 0 0 1 -{r} -{r}v-{}a{r} {r} 0 0 1 {r} -{r}z",
        x + r,
        w - 2.0 * r,
        h - 2.0 * r,
        w - 2.0 * r,
        h - 2.0 * r
    )
}

/// Parsed icon strokes. The first part holds the digital speaker's body and its waves, the second
/// the jack plug with its body first.
fn icons() -> &'static (Vec<Polylines>, Polylines) {
    static I: OnceLock<(Vec<Polylines>, Polylines)> = OnceLock::new();
    I.get_or_init(|| {
        let digi = CAB_ICON_DIGI.iter().map(|d| parse_path(d)).collect();
        let mut plug = parse_path(&rect_path(CAB_ICON_DIRECT_RECT));
        plug.extend(CAB_ICON_DIRECT.iter().flat_map(|d| parse_path(d)));
        (digi, plug)
    })
}

/// Like [`paint_cab`], but draws the blank nameplate in the top-left corner only when `plate` is
/// set.
pub fn paint_cab_opts(
    painter: &Painter,
    top_left: Pos2,
    scale: f32,
    f: Option<&CabFinish>,
    on: bool,
    plate: bool,
) -> Rect {
    let s = scale;
    let tint: Tint = if on { no_tint } else { bypass };
    let (cfg, finish, grille) = match f {
        Some(f) => (f.cfg.as_str(), f.finish.as_str(), f.grille.as_str()),
        None => ("1x12", "graphite", "mesh"),
    };
    let rect = Rect::from_min_size(top_left, cab_size(s));
    let u = |x: f32, y: f32| top_left + vec2(x, y) * s;
    let bx = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(u(x, y), vec2(w, h) * s);

    // An unknown finish falls back to cream.
    let fin = if lookup(CAB_FINISH, finish).is_some() { finish } else { "cream" };
    let pipe = lookup(CAB_PIPE, fin).unwrap_or("#3A2518");
    let frame = Elem::new(rect, [12.0 * s; 4], s);
    css::element(
        painter,
        &frame,
        lookup(CAB_FINISH, fin).unwrap_or_default(),
        &CAB_FRAME_SHADOW.replace("{pipe}", pipe),
        tint,
    );
    // Only the dark finishes get chrome corners.
    if matches!(fin, "black" | "mesh" | "graphite") {
        let at = Rect::from_min_max(pos2(-2.0, -2.0), pos2(160.0, 160.0));
        corner_caps(painter, top_left, s, at, 18.0, 9.0, tint);
    }
    // Paint the grille's inset shadows before the speakers. In CSS an element's children cover its
    // own box shadow.
    let g0 = u(14.0, 14.0);
    let grille_bg = lookup(CAB_GRILLE, grille).or_else(|| lookup(CAB_GRILLE, "diamond")).unwrap_or_default();
    css::element(
        painter,
        &Elem::new(bx(14.0, 14.0, 148.0, 148.0), [6.0 * s; 4], s),
        grille_bg,
        CAB_GRILLE_SHADOW,
        tint,
    );
    if let Some((_, spk)) = CAB_SPEAKERS.iter().find(|(k, _)| *k == cfg) {
        for [x, y, r] in spk.iter() {
            let c = g0 + vec2(*x, *y) * s;
            css::element(painter, &Elem::circle(c, r * s, s), CAB_SPEAKER_BG, CAB_SPEAKER_SHADOW, tint);
            css::element(
                painter,
                &Elem::circle(c, 0.38 * r * s, s),
                CAB_DUSTCAP_BG,
                CAB_DUSTCAP_SHADOW,
                tint,
            );
        }
    }
    // The icons are drawn on a 48-unit grid and shown 64 units wide in the middle of the grille.
    let k = 64.0 / 48.0;
    let o = g0 + vec2(42.0, 42.0) * s;
    let map = |p: Pos2| o + p.to_vec2() * k * s;
    match cfg {
        "digi" => {
            // The closed speaker body has butt caps and the waves have round caps.
            for (i, lines) in icons().0.iter().enumerate() {
                stroke_polylines(
                    painter,
                    lines,
                    &map,
                    CAB_ICON_DIGI_STROKE * k * s,
                    tint(hex(CAB_ICON_DIGI_INK)),
                    i == 1,
                );
            }
        }
        // The jack plug has round caps and round joins.
        "direct" => stroke_polylines_round(
            painter,
            &icons().1,
            &map,
            CAB_ICON_DIRECT_STROKE * k * s,
            tint(hex(CAB_ICON_DIRECT_INK)),
        ),
        _ => {}
    }
    if plate && cfg != "digi" && cfg != "direct" {
        css::element(
            painter,
            &Elem::new(bx(22.0, 20.0, 34.0, 9.0), [2.0 * s; 4], s),
            CAB_PLATE_BG,
            CAB_PLATE_SHADOW,
            tint,
        );
    }
    // The configuration badge sits in the bottom-right corner.
    let label = badge_label(cfg);
    if theme::legible(painter, 9.0 * s) && !label.is_empty() {
        let font = theme::ui(700, 9.0 * s);
        let tw = theme::text_width(painter, &label, font.clone(), 0.1) + 0.9 * s;
        let size = Vec2::new(tw + 10.0 * s, 14.0 * s);
        let br = Rect::from_min_size(pos2(u(156.0, 0.0).x - size.x, u(0.0, 142.0).y), size);
        css::fill(painter, &Elem::new(br, [3.0 * s; 4], s), CAB_BADGE_BG, tint);
        theme::css_text(
            painter,
            br.left() + 5.0 * s,
            br.right() - 5.0 * s,
            br.top() + 1.0 * s,
            CssAlign::Left,
            &label,
            font,
            12.0 * s,
            0.1,
            tint(hex(CAB_BADGE_INK)),
            None,
        );
    }
    rect
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badges() {
        assert_eq!(badge_label("digi"), "SPKR");
        assert_eq!(badge_label("direct"), "DI");
        assert_eq!(badge_label("4x12"), "4X12");
    }

    /// The plug body rect becomes one closed outline inside its box, with rounded corners.
    #[test]
    fn plug_body_rect_path() {
        assert_eq!(
            rect_path(CAB_ICON_DIRECT_RECT),
            "M14 17h8a3 3 0 0 1 3 3v8a3 3 0 0 1 -3 3h-8a3 3 0 0 1 -3 -3v-8a3 3 0 0 1 3 -3z"
        );
        let (body, plug) = (parse_path(&rect_path(CAB_ICON_DIRECT_RECT)), &icons().1);
        assert_eq!(body.len(), 1);
        assert!(body[0].1, "closed");
        let r = Rect::from_points(&body[0].0);
        assert!(
            (r.min - pos2(11.0, 17.0)).length() < 1e-3 && (r.max - pos2(25.0, 31.0)).length() < 1e-3,
            "{r:?}"
        );
        // The radius cuts off the corner at (11, 17), so no point lies near it.
        assert!(body[0].0.iter().all(|p| (*p - pos2(11.0, 17.0)).length() > 1.0));
        // Lead, body, two grips, collar, sleeve and tip.
        assert_eq!(plug.len(), 7);
    }

    #[test]
    fn icons_parse() {
        let (digi, plug) = icons();
        assert_eq!(digi.len(), 2);
        assert!(digi[0].iter().any(|(_, closed)| *closed), "speaker body is closed (z)");
        // The body, sleeve and tip are closed. The lead, grips and collar are open.
        assert_eq!(plug.iter().filter(|(_, closed)| *closed).count(), 3);
    }
}
