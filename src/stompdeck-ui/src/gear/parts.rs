// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — parts shared by the pedal, amp and cabinet drawings
// Copyright (C) 2026 Micca Dev
//
// Chrome corner caps for amp heads and cabinets, the test for dark ink, and antialiased strokes
// of SVG paths for the pedal motifs and the cabinet icons.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use eframe::egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Vec2, vec2};

use super::tables::{CORNER_BG, CORNER_SHADOW};
use crate::css::{self, Elem};
use crate::paint::{aa_dot, band_triangles, circle_segments, feather_h};
use crate::theme::{Tint, alpha};

/// Parsed SVG path data, as polylines that each know whether they are closed.
pub type Polylines = Vec<(Vec<Pos2>, bool)>;

/// True for ink that sorts below `#888888` as lower-case text. Dark ink sits on a light surface,
/// so its knobs get dark tracks. The test compares text rather than brightness on purpose, which
/// makes saturated red count as light.
pub fn ink_is_dark(ink: &str) -> bool {
    ink.trim().to_lowercase().as_str() < "#888888"
}

/// One chrome corner protector, a square of side `size` at offset `pos` from `origin`. Sizes are
/// at scale 1 and get multiplied by `s`. The offset may be negative.
fn corner_cap(painter: &Painter, origin: Pos2, s: f32, pos: Vec2, size: f32, radii: [f32; 4], tint: Tint) {
    let rect = Rect::from_min_size(origin + pos * s, Vec2::splat(size * s));
    css::element(painter, &Elem::new(rect, radii.map(|r| r * s), s), CORNER_BG, CORNER_SHADOW, tint);
}

/// The four corner caps of a box. `at.min` places the top-left cap and `at.max` the bottom-right
/// one, at scale 1. Each cap has radius `outer` at the box's corner, 6 at the opposite corner and
/// 2 at the other two.
pub fn corner_caps(painter: &Painter, origin: Pos2, s: f32, at: Rect, size: f32, outer: f32, tint: Tint) {
    let (min, max) = (at.min, at.max);
    for (x, y, radii) in [
        (min.x, min.y, [outer, 2.0, 6.0, 2.0]),
        (max.x, min.y, [2.0, outer, 2.0, 6.0]),
        (min.x, max.y, [2.0, 6.0, 2.0, outer]),
        (max.x, max.y, [6.0, 2.0, outer, 2.0]),
    ] {
        corner_cap(painter, origin, s, vec2(x, y), size, radii, tint);
    }
}

/// Strokes polylines as one antialiased mesh, the way SVG `stroke` does. Ends are butt
/// caps unless `round_caps` is set. Every join is a mitre limited to twice the half width, which
/// stands in for both mitre and round joins. `map` turns SVG user units into screen points, and
/// `w` is the stroke width in screen points.
pub fn stroke_polylines(
    painter: &Painter,
    lines: &[(Vec<Pos2>, bool)],
    map: &dyn Fn(Pos2) -> Pos2,
    w: f32,
    color: Color32,
    round_caps: bool,
) {
    if color.a() == 0 || w <= 0.0 {
        return;
    }
    let ppp = painter.pixels_per_point();
    let mut mesh = Mesh::default();
    for (pts, closed) in lines {
        let pts: Vec<Pos2> = pts.iter().map(|p| map(*p)).collect();
        stroke_mesh(&mut mesh, &pts, *closed, w, color, round_caps, ppp);
    }
    if !mesh.is_empty() {
        painter.add(Shape::mesh(mesh));
    }
}

/// Turns sharper than this get a real round join in [`stroke_polylines_round`]. Below it the mitre
/// reaches no more than 1.6 percent past the round join.
const ROUND_JOIN_TURN: f32 = 20.0 * std::f32::consts::PI / 180.0;

/// Strokes with round caps and round joins. Each polyline is split at its sharp turns and every
/// piece gets round caps, which then form the joins. The caps overlap, so only an opaque `color`
/// comes out exact.
pub fn stroke_polylines_round(
    painter: &Painter,
    lines: &[(Vec<Pos2>, bool)],
    map: &dyn Fn(Pos2) -> Pos2,
    w: f32,
    color: Color32,
) {
    if color.a() == 0 || w <= 0.0 {
        return;
    }
    let ppp = painter.pixels_per_point();
    let mut mesh = Mesh::default();
    for (pts, closed) in lines {
        let pts: Vec<Pos2> = pts.iter().map(|p| map(*p)).collect();
        for (piece, closed) in split_at_corners(&pts, *closed, ROUND_JOIN_TURN) {
            stroke_mesh(&mut mesh, &piece, closed, w, color, true, ppp);
        }
    }
    if !mesh.is_empty() {
        painter.add(Shape::mesh(mesh));
    }
}

/// Splits a polyline at the vertices where it turns by more than `max_turn` radians. A closed
/// polyline with no such corner stays closed. Otherwise it is opened at its first corner.
fn split_at_corners(pts: &[Pos2], closed: bool, max_turn: f32) -> Polylines {
    let mut pts = dedup(pts);
    if closed && pts.len() > 2 && pts.first() == pts.last() {
        pts.pop();
    }
    let n = pts.len();
    if n < 3 {
        return vec![(pts, false)];
    }
    let closed = closed && n > 2;
    let turn = |i: usize| {
        let (a, b, c) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        let (u, v) = ((b - a).normalized(), (c - b).normalized());
        u.dot(v).clamp(-1.0, 1.0).acos()
    };
    let inner = if closed { 0..n } else { 1..n - 1 };
    let corners: Vec<usize> = inner.filter(|i| turn(*i) > max_turn).collect();
    if closed && corners.is_empty() {
        return vec![(pts, true)];
    }
    // A closed polyline becomes an open run that starts and ends at its first corner.
    let (seq, cuts): (Vec<Pos2>, Vec<usize>) = if closed {
        let c0 = corners[0];
        let seq: Vec<Pos2> = (0..=n).map(|j| pts[(c0 + j) % n]).collect();
        (seq, corners[1..].iter().map(|c| c - c0).collect())
    } else {
        (pts, corners)
    };
    let mut out = Vec::with_capacity(cuts.len() + 1);
    let mut start = 0;
    for c in cuts.into_iter().chain(std::iter::once(seq.len() - 1)) {
        out.push((seq[start..=c].to_vec(), false));
        start = c;
    }
    out
}

/// Appends a feathered stroke of width `w` along `pts` to `mesh`, with mitre joins and round or
/// butt ends. A stroke thinner than a physical pixel is drawn one pixel wide and faded to match
/// its coverage.
fn stroke_mesh(
    mesh: &mut Mesh,
    pts: &[Pos2],
    closed: bool,
    w: f32,
    color: Color32,
    round_caps: bool,
    ppp: f32,
) {
    if w <= 0.0 {
        return;
    }
    let h = feather_h(ppp);
    let (hw, cover) = if w * ppp < 1.0 { (0.5 / ppp, w * ppp) } else { (w / 2.0, 1.0) };
    let c = if cover < 1.0 { alpha(color, cover) } else { color };
    let mut pts = dedup(pts);
    if pts.len() < 2 {
        return;
    }
    let closed = closed && pts.len() > 2;
    if closed && pts.first() == pts.last() {
        pts.pop();
    }
    if round_caps && !closed {
        for p in [pts[0], pts[pts.len() - 1]] {
            aa_dot(mesh, p, hw, circle_segments(hw, ppp).min(24), c, ppp);
        }
    }
    let n = pts.len();
    let dir = |i: usize, j: usize| (pts[j] - pts[i]).normalized();
    let normals: Vec<Vec2> = (0..n)
        .map(|i| {
            let (prev, next) = if closed {
                (Some(dir((i + n - 1) % n, i)), Some(dir(i, (i + 1) % n)))
            } else {
                ((i > 0).then(|| dir(i - 1, i)), (i + 1 < n).then(|| dir(i, i + 1)))
            };
            let a = prev.or(next).unwrap_or(Vec2::X);
            let b = next.or(prev).unwrap_or(Vec2::X);
            let na = a.rot90();
            let nb = b.rot90();
            let m = (na + nb) * 0.5;
            let l2 = m.length_sq();
            if l2 < 1e-6 { na } else { m / l2.max(0.25) }
        })
        .collect();
    let base = mesh.vertices.len() as u32;
    for (p, nrm) in pts.iter().zip(&normals) {
        // Outer left, inner left, inner right and outer right.
        mesh.colored_vertex(*p + *nrm * (hw + h), Color32::TRANSPARENT);
        mesh.colored_vertex(*p + *nrm * (hw - h).max(0.0), c);
        mesh.colored_vertex(*p - *nrm * (hw - h).max(0.0), c);
        mesh.colored_vertex(*p - *nrm * (hw + h), Color32::TRANSPARENT);
    }
    let segs = if closed { n } else { n - 1 };
    band_triangles(mesh, base, n as u32, segs as u32);
    if !closed {
        // Feathered butt ends.
        for (i, d) in [(0usize, -dir(0, 1)), (n - 1, dir(n - 2, n - 1))] {
            let i0 = base + 4 * i as u32;
            let e = d * h;
            let k = mesh.vertices.len() as u32;
            for v in 0..4 {
                let p = mesh.vertices[(i0 + v) as usize].pos;
                mesh.colored_vertex(p + e, Color32::TRANSPARENT);
            }
            for v in 0..3 {
                mesh.add_triangle(i0 + v, i0 + v + 1, k + v + 1);
                mesh.add_triangle(i0 + v, k + v + 1, k + v);
            }
        }
    }
}

fn dedup(pts: &[Pos2]) -> Vec<Pos2> {
    let mut out: Vec<Pos2> = Vec::with_capacity(pts.len());
    for p in pts {
        if out.last().is_none_or(|q| (*q - *p).length_sq() > 1e-6) {
            out.push(*p);
        }
    }
    out
}

/// A closed ellipse polyline, for an SVG `<circle>` under a stretched viewBox.
pub fn ellipse(c: Pos2, r: Vec2, n: usize) -> Vec<Pos2> {
    (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            c + vec2(a.cos() * r.x, a.sin() * r.y)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ink_test_is_a_string_compare() {
        assert!(ink_is_dark("#14161A"));
        assert!(ink_is_dark("#24170A"));
        assert!(!ink_is_dark("#FFF4E8"));
        // As text, saturated red sorts above '#888888'.
        assert!(!ink_is_dark("#FF3B3B"));
        assert!(ink_is_dark("#7f7f7f"));
    }

    /// Round joins split at sharp corners only, and closed shapes open at their first corner.
    #[test]
    fn round_joins_split_at_sharp_corners() {
        use eframe::egui::pos2;
        let lens = |v: &[(Vec<Pos2>, bool)]| v.iter().map(|(p, c)| (p.len(), *c)).collect::<Vec<_>>();
        // The collar "M25 20h4v8h-4" has two right angles, so it makes three straight pieces.
        let collar = [pos2(25.0, 20.0), pos2(29.0, 20.0), pos2(29.0, 28.0), pos2(25.0, 28.0)];
        assert_eq!(
            lens(&split_at_corners(&collar, false, ROUND_JOIN_TURN)),
            [(2, false), (2, false), (2, false)]
        );
        // The sleeve "M29 21.5h8v5h-8z" has four corners, so it makes four sides that end where
        // they began.
        let sleeve =
            [pos2(29.0, 21.5), pos2(37.0, 21.5), pos2(37.0, 26.5), pos2(29.0, 26.5), pos2(29.0, 21.5)];
        let sides = split_at_corners(&sleeve, true, ROUND_JOIN_TURN);
        assert_eq!(lens(&sides), [(2, false); 4]);
        assert_eq!(sides[0].0[0], sides[3].0[1]);
        // A circle in 15 degree steps has no corner, so it stays one closed polyline.
        let circle: Vec<Pos2> = (0..24)
            .map(|i| pos2(0.0, 0.0) + eframe::egui::Vec2::angled(i as f32 * 15f32.to_radians()) * 3.0)
            .collect();
        assert_eq!(lens(&split_at_corners(&circle, true, ROUND_JOIN_TURN)), [(24, true)]);
        // The rounded body has its arcs in 15 degree steps, so it stays one closed outline.
        let body = crate::widgets::icon::parse_path(&super::super::cab::rect_path(
            super::super::tables::CAB_ICON_DIRECT_RECT,
        ));
        assert_eq!(body.len(), 1);
        assert_eq!(split_at_corners(&body[0].0, body[0].1, ROUND_JOIN_TURN).len(), 1);
    }
}
