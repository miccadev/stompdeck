// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — low-level painting helpers
// Copyright (C) 2026 Micca Dev
//
// Mesh building blocks for the gear drawings and the knob, plus simple painter helpers for
// gradients, glows, shadows, arcs and dashed lines.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Gradients are meshes with a colour per vertex. Every hand-built fill gets a feather ring, so its
//! edge is antialiased like egui's own shapes. Arc angles are in degrees, clockwise from 12 o'clock.

use std::f32::consts::TAU;

use egui::epaint::{PathShape, PathStroke, Shadow};
use egui::{Color32, CornerRadius, Mesh, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

use crate::theme::{alpha, mix};

// ---------------------------------------------------------------------------
// Antialiasing
// ---------------------------------------------------------------------------

/// Half the feather width in points. egui feathers over one physical pixel by default.
pub fn feather_h(ppp: f32) -> f32 {
    0.5 / ppp.max(0.1)
}

/// Segments for a rounded corner of radius `r`, about one per 2.5 physical pixels of arc.
pub fn corner_segments(r: f32, ppp: f32) -> usize {
    ((r * ppp * std::f32::consts::FRAC_PI_2 / 2.5).ceil().max(0.0) as usize).clamp(4, 32)
}

/// Segments for a full circle of radius `r`, about one per 2.5 physical pixels of arc.
pub fn circle_segments(r: f32, ppp: f32) -> usize {
    ((TAU * r * ppp / 2.5).ceil().max(0.0) as usize).clamp(24, 128)
}

/// Outline of a rounded rectangle with radii `[nw, ne, se, sw]`. The points run clockwise on
/// screen from the top-left arc.
pub fn rrect4_outline(rect: Rect, radii: [f32; 4], ppp: f32) -> Vec<Pos2> {
    let segs = radii.map(|r| corner_segments(r, ppp));
    rrect4_outline_segs(rect, radii, segs)
}

/// Like [`rrect4_outline`] with fixed segment counts, so an inset or outset copy of a shape has
/// matching vertices to join with a ribbon.
pub fn rrect4_outline_segs(rect: Rect, radii: [f32; 4], segs: [usize; 4]) -> Vec<Pos2> {
    let max_r = (rect.width().min(rect.height()) / 2.0).max(0.0);
    let corners = [
        (rect.left_top(), vec2(1.0, 1.0), 180.0f32),
        (rect.right_top(), vec2(-1.0, 1.0), 270.0),
        (rect.right_bottom(), vec2(-1.0, -1.0), 0.0),
        (rect.left_bottom(), vec2(1.0, -1.0), 90.0),
    ];
    let mut pts = Vec::with_capacity(segs.iter().sum::<usize>() + 4);
    for (((corner, inward, start), r), n) in corners.into_iter().zip(radii).zip(segs) {
        let r = r.clamp(0.0, max_r);
        let c = corner + inward * r;
        for i in 0..=n {
            let a = (start + 90.0 * i as f32 / n as f32).to_radians();
            pts.push(c + vec2(a.cos(), a.sin()) * r);
        }
    }
    pts
}

fn rrect_points(rect: Rect, r: f32, ppp: f32) -> Vec<Pos2> {
    rrect4_outline(rect, [r; 4], ppp)
}

/// Circle outline, clockwise on screen from 3 o'clock.
pub fn circle_points(c: Pos2, r: f32, ppp: f32) -> Vec<Pos2> {
    let n = circle_segments(r, ppp);
    (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * TAU;
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect()
}

/// Twice the signed area. Positive means clockwise on screen.
pub fn winding(pts: &[Pos2]) -> f32 {
    let n = pts.len();
    (0..n)
        .map(|i| {
            let (p, q) = (pts[i], pts[(i + 1) % n]);
            p.x * q.y - q.x * p.y
        })
        .sum()
}

/// Mean of the points, used as the hub of a fan over a convex polygon.
pub fn centroid(pts: &[Pos2]) -> Pos2 {
    (pts.iter().fold(Vec2::ZERO, |a, p| a + p.to_vec2()) / pts.len() as f32).to_pos2()
}

/// Outward normals at each vertex of a closed outline of either winding. They are mitred like
/// egui's feathering, so a vertex moved by its normal moves both adjacent edges by exactly 1. The
/// mitre is limited at sharp corners.
pub fn vertex_normals(pts: &[Pos2]) -> Vec<Vec2> {
    let n = pts.len();
    let sgn = if winding(pts) >= 0.0 { 1.0 } else { -1.0 };
    // For a clockwise loop the outward normal of edge i, from pts[i] to pts[i + 1], is (dy, -dx).
    let edge_n = |i: usize| -> Vec2 {
        let d = pts[(i + 1) % n] - pts[i];
        let l = d.length();
        if l < 1e-6 { Vec2::ZERO } else { vec2(d.y, -d.x) * (sgn / l) }
    };
    (0..n)
        .map(|i| {
            let mut a = edge_n((i + n - 1) % n);
            let mut b = edge_n(i);
            if a == Vec2::ZERO {
                a = b;
            }
            if b == Vec2::ZERO {
                b = a;
            }
            let m = (a + b) * 0.5;
            let l2 = m.length_sq();
            if l2 < 1e-6 { a } else { m / l2.max(0.25) }
        })
        .collect()
}

/// Moves a closed outline outwards by `d`. A negative `d` insets it.
pub fn offset_outline(pts: &[Pos2], d: f32) -> Vec<Pos2> {
    vertex_normals(pts).into_iter().zip(pts).map(|(n, p)| *p + n * d).collect()
}

/// Adds a feather ring that fades `outline` from `colors` to transparent over one physical pixel.
/// The fill itself must cover the outline inset by [`feather_h`], for example a [`fan`] or
/// [`bands`] over [`offset_outline`] with `-feather_h`.
pub fn feather_outline(mesh: &mut Mesh, outline: &[Pos2], colors: &[Color32], ppp: f32) {
    let n = outline.len();
    if n < 3 || colors.len() != n {
        return;
    }
    let h = feather_h(ppp);
    let base = mesh.vertices.len() as u32;
    for ((p, nrm), c) in outline.iter().zip(vertex_normals(outline)).zip(colors) {
        mesh.colored_vertex(*p - nrm * h, *c);
        mesh.colored_vertex(*p + nrm * h, Color32::TRANSPARENT);
    }
    ring_triangles(mesh, base, n as u32);
}

// ---------------------------------------------------------------------------
// Triangle layouts
//
// The index order matters, because overlapping translucent triangles blend in that order.
// ---------------------------------------------------------------------------

/// Triangulates a closed ring of `n` inner and outer vertex pairs stored from `base`.
pub fn ring_triangles(mesh: &mut Mesh, base: u32, n: u32) {
    for i in 0..n {
        let j = (i + 1) % n;
        let (ai, ao, bi, bo) = (base + 2 * i, base + 2 * i + 1, base + 2 * j, base + 2 * j + 1);
        mesh.add_triangle(ai, ao, bo);
        mesh.add_triangle(ai, bo, bi);
    }
}

/// Triangulates a polar grid. The hub vertex comes first, then `rings` vertices from the inside out
/// for each of the `spokes`. The last spoke joins up with the first.
pub fn polar_triangles(mesh: &mut Mesh, hub: u32, spokes: u32, rings: u32) {
    let v = |i: u32, j: u32| hub + 1 + (i % spokes) * rings + j;
    for i in 0..spokes {
        mesh.add_triangle(hub, v(i, 0), v(i + 1, 0));
        for j in 0..rings.saturating_sub(1) {
            mesh.add_triangle(v(i, j), v(i + 1, j), v(i + 1, j + 1));
            mesh.add_triangle(v(i, j), v(i + 1, j + 1), v(i, j + 1));
        }
    }
}

/// Triangulates a band with four vertices across it at each of `n` points stored from `base`. Pass
/// `segs = n` to close the loop or `n - 1` to leave it open.
pub fn band_triangles(mesh: &mut Mesh, base: u32, n: u32, segs: u32) {
    for i in 0..segs {
        let j = (i + 1) % n;
        for k in 0..3 {
            let (a, b, c, d) =
                (base + 4 * i + k, base + 4 * j + k, base + 4 * j + k + 1, base + 4 * i + k + 1);
            mesh.add_triangle(a, b, c);
            mesh.add_triangle(a, c, d);
        }
    }
}

/// Fills a convex polygon with a triangle fan, without a feather ring.
pub fn fan(mesh: &mut Mesh, pts: &[Pos2], color_at: &dyn Fn(Pos2) -> Color32) {
    if pts.len() < 3 {
        return;
    }
    let c = centroid(pts);
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(c, color_at(c));
    for p in pts {
        mesh.colored_vertex(*p, color_at(*p));
    }
    let k = pts.len() as u32;
    for i in 0..k {
        mesh.add_triangle(base, base + 1 + i, base + 1 + (i + 1) % k);
    }
}

/// Fills a convex outline with a gradient along `t`, which must be linear in the position. One
/// feather ring goes round the whole outline, so the bands show no seams.
fn fill_bands(painter: &Painter, pts: &[Pos2], t: &dyn Fn(Pos2) -> f32, stops: &[(f32, Color32)]) {
    if pts.len() < 3 {
        return;
    }
    let ppp = painter.pixels_per_point();
    let inner = offset_outline(pts, -feather_h(ppp));
    let mut mesh = Mesh::default();
    bands(&mut mesh, &inner, t, stops);
    let cols: Vec<Color32> = pts.iter().map(|p| sample(stops, t(*p))).collect();
    feather_outline(&mut mesh, pts, &cols, ppp);
    painter.add(Shape::mesh(mesh));
}

/// Fills a convex polygon with one fan per gradient interval, so the colour is exact between stops.
/// Vertices on a hard stop take the colour of their own band. No feather ring.
pub fn bands(mesh: &mut Mesh, clip: &[Pos2], t: &dyn Fn(Pos2) -> f32, stops: &[(f32, Color32)]) {
    if stops.len() <= 2 {
        fan(mesh, clip, &|p| sample(stops, t(p)));
        return;
    }
    let mut edges = vec![f32::NEG_INFINITY];
    edges.extend(stops.iter().map(|s| s.0));
    edges.push(f32::INFINITY);
    edges.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
    for w in edges.windows(2) {
        let (lo, hi) = (w[0], w[1]);
        let mut band = clip.to_vec();
        if lo.is_finite() {
            band = clip_half(&band, |p| t(p) - lo);
        }
        if hi.is_finite() {
            band = clip_half(&band, |p| hi - t(p));
        }
        let eps = if lo.is_finite() && hi.is_finite() { (hi - lo) * 1e-3 } else { 1e-4 };
        let (a, b) = (
            if lo.is_finite() { lo + eps } else { f32::NEG_INFINITY },
            if hi.is_finite() { hi - eps } else { f32::INFINITY },
        );
        fan(mesh, &band, &|p| sample(stops, t(p).clamp(a, b)));
    }
}

/// Vertical linear gradient in a rounded rect.
pub fn linear_rect(painter: &Painter, rect: Rect, r: f32, top: Color32, bottom: Color32) {
    linear_rect_stops(painter, rect, r, &[(0.0, top), (1.0, bottom)]);
}

/// Vertical gradient with stops from 0 at the top to 1 at the bottom.
fn linear_rect_stops(painter: &Painter, rect: Rect, r: f32, stops: &[(f32, Color32)]) {
    let pts = rrect_points(rect, r, painter.pixels_per_point());
    let h = rect.height().max(1e-3);
    fill_bands(painter, &pts, &|p: Pos2| (p.y - rect.top()) / h, stops);
}

/// Horizontal linear gradient in a rounded rect.
pub fn linear_rect_h(painter: &Painter, rect: Rect, r: f32, stops: &[(f32, Color32)]) {
    let pts = rrect_points(rect, r, painter.pixels_per_point());
    let w = rect.width().max(1e-3);
    fill_bands(painter, &pts, &|p: Pos2| (p.x - rect.left()) / w, stops);
}

/// Clips a polygon to the half-plane where `d` is not negative, Sutherland–Hodgman style. `d` must
/// be linear.
pub fn clip_half(pts: &[Pos2], d: impl Fn(Pos2) -> f32) -> Vec<Pos2> {
    let mut out = Vec::with_capacity(pts.len() + 2);
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        let (da, db) = (d(a), d(b));
        if da >= 0.0 {
            out.push(a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            out.push(a + (b - a) * (da / (da - db)));
        }
    }
    out
}

/// Colour of a multi-stop gradient at `t`.
pub fn sample(stops: &[(f32, Color32)], t: f32) -> Color32 {
    let Some(first) = stops.first() else {
        return Color32::TRANSPARENT;
    };
    if t <= first.0 {
        return first.1;
    }
    for w in stops.windows(2) {
        if t <= w[1].0 {
            let span = w[1].0 - w[0].0;
            if span <= 1e-6 {
                return w[1].1;
            }
            return mix(w[0].1, w[1].1, (t - w[0].0) / span);
        }
    }
    stops.last().map_or(Color32::TRANSPARENT, |s| s.1)
}

/// Fills `outline` with rings around `focus`, placed at the fractions `fracs` of each ray from the
/// focus to the outline. Every point of the outline must be visible from the focus.
fn ray_fill(
    painter: &Painter,
    outline: &[Pos2],
    focus: Pos2,
    fracs: &[f32],
    color_at: &dyn Fn(Pos2) -> Color32,
) {
    let n = outline.len();
    if n < 3 {
        return;
    }
    let ppp = painter.pixels_per_point();
    let inner = offset_outline(outline, -feather_h(ppp));
    let mut mesh = Mesh::default();
    mesh.colored_vertex(focus, color_at(focus));
    for p in &inner {
        for &f in fracs {
            let q = focus + (*p - focus) * f;
            mesh.colored_vertex(q, color_at(q));
        }
    }
    polar_triangles(&mut mesh, 0, n as u32, fracs.len() as u32);
    let cols: Vec<Color32> = outline.iter().map(|p| color_at(*p)).collect();
    feather_outline(&mut mesh, outline, &cols, ppp);
    painter.add(Shape::mesh(mesh));
}

/// Ring positions for a radial fill, at even steps and at every stop.
fn ring_fracs(stops: &[f32], steps: usize) -> Vec<f32> {
    let mut f: Vec<f32> = (1..=steps).map(|i| i as f32 / steps as f32).collect();
    f.extend(stops.iter().copied().filter(|t| *t > 0.0 && *t < 1.0));
    f.sort_by(f32::total_cmp);
    f.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    f
}

/// Fills a disc with a radial gradient from 0 at the centre to 1 at the rim. `focus` moves the
/// centre of the gradient by a fraction of `r`, to light the disc from one side.
pub fn radial_disc(painter: &Painter, c: Pos2, r: f32, stops: &[(f32, Color32)], focus: Vec2) {
    if r <= 0.0 {
        return;
    }
    let outline = circle_points(c, r, painter.pixels_per_point());
    let fc = c + focus * r;
    // The stop position is the fraction of the way from the focus to the rim along each ray.
    let fracs = ring_fracs(&stops.iter().map(|s| s.0).collect::<Vec<_>>(), 1);
    let color_at = |p: Pos2| {
        let d = p - fc;
        // Distance from the focus to the rim along this ray.
        let l = d.length();
        if l < 1e-5 {
            return sample(stops, 0.0);
        }
        let u = d / l;
        let o = fc - c;
        let b = o.dot(u);
        let rim = -b + (b * b - (o.length_sq() - r * r)).max(0.0).sqrt();
        sample(stops, (l / rim.max(1e-5)).min(1.0))
    };
    ray_fill(painter, &outline, fc, &fracs, &color_at);
}

/// Fills a rounded rectangle with an elliptical gradient centred on `centre`. The stops run from 0
/// at the centre to 1 at `radii`.
pub fn radial_rect(
    painter: &Painter,
    rect: Rect,
    r: f32,
    centre: Pos2,
    radii: Vec2,
    stops: &[(f32, Color32)],
) {
    let outline = rrect_points(rect, r, painter.pixels_per_point());
    let radii = radii.max(Vec2::splat(1.0));
    let col_at = |p: Pos2| sample(stops, ((p - centre) / radii).length());
    let fc = pos2(centre.x.clamp(rect.left(), rect.right()), centre.y.clamp(rect.top(), rect.bottom()));
    ray_fill(painter, &outline, fc, &ring_fracs(&[], 8), &col_at);
}

/// Cheap glow made of concentric circles that fade outwards.
pub fn glow(painter: &Painter, c: Pos2, r: f32, color: Color32, spread: f32) {
    let steps = 5;
    for i in (1..=steps).rev() {
        let f = i as f32 / steps as f32;
        let a = (1.0 - f) * 0.35 + 0.02;
        painter.circle_filled(c, r + spread * f, color.gamma_multiply(a * 0.6));
    }
}

/// Soft glow around a rounded rect.
pub fn glow_rect(painter: &Painter, rect: Rect, r: f32, color: Color32, spread: f32) {
    painter.add(
        Shadow { offset: [0, 0], blur: spread.round().clamp(0.0, 255.0) as u8, spread: 0, color }
            .as_shape(rect, CornerRadius::same(r.round().clamp(0.0, 255.0) as u8)),
    );
}

/// Drop shadow under a rounded rect.
pub fn shadow(painter: &Painter, rect: Rect, r: f32, dy: f32, blur: f32, spread: f32, color: Color32) {
    let rect = rect.expand(spread);
    painter.add(
        Shadow {
            offset: [0, dy.round().clamp(-128.0, 127.0) as i8],
            blur: blur.round().clamp(0.0, 255.0) as u8,
            spread: 0,
            color,
        }
        .as_shape(rect, CornerRadius::same(r.max(0.0).round().clamp(0.0, 255.0) as u8)),
    );
}

/// Point on a circle at `deg` degrees clockwise from 12 o'clock.
pub fn polar(c: Pos2, r: f32, deg: f32) -> Pos2 {
    let a = deg.to_radians();
    c + vec2(a.sin(), -a.cos()) * r
}

/// Points along an arc from `a0` to `a1` degrees, about one every 3 degrees.
pub fn arc_points(c: Pos2, r: f32, a0: f32, a1: f32) -> Vec<Pos2> {
    let n = (((a1 - a0).abs() / 3.0).ceil() as usize).max(2);
    (0..=n).map(|i| polar(c, r, a0 + (a1 - a0) * i as f32 / n as f32)).collect()
}

/// Stroked arc with round caps.
pub fn arc(painter: &Painter, c: Pos2, r: f32, a0: f32, a1: f32, width: f32, color: Color32) {
    if (a1 - a0).abs() < 0.01 {
        return;
    }
    let pts = arc_points(c, r, a0, a1);
    if let (Some(first), Some(last)) = (pts.first().copied(), pts.last().copied()) {
        painter.add(PathShape::line(pts, PathStroke::new(width, color)));
        painter.circle_filled(first, width / 2.0, color);
        painter.circle_filled(last, width / 2.0, color);
    }
}

/// Strokes an open polyline. It has no caps, so callers add them where needed.
pub fn polyline(painter: &Painter, pts: Vec<Pos2>, width: f32, color: Color32) {
    if pts.len() < 2 {
        return;
    }
    painter.add(PathShape::line(pts, PathStroke::new(width, color)));
}

/// Dashed outline of a rounded rectangle. The dashes follow the flattened outline.
pub fn dashed_rrect(painter: &Painter, rect: Rect, r: f32, on: f32, off: f32, width: f32, color: Color32) {
    let mut pts = rrect_points(rect, r, painter.pixels_per_point());
    if let Some(f) = pts.first().copied() {
        pts.push(f);
    }
    let mut carry = 0.0f32; // distance into the current period
    let period = on + off;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = (b - a).length();
        let dir = (b - a) / len.max(1e-6);
        let mut s = 0.0;
        while s < len {
            let phase = carry % period;
            let remaining_in_phase = if phase < on { on - phase } else { period - phase };
            let step = remaining_in_phase.min(len - s);
            if phase < on {
                painter.line_segment([a + dir * s, a + dir * (s + step)], Stroke::new(width, color));
            }
            s += step;
            carry += step;
        }
    }
}

// ---------------------------------------------------------------------------
// Geometry, pixel snapping and dots
// ---------------------------------------------------------------------------

/// Whether `p` lies inside the convex polygon `poly`.
pub fn in_convex(p: Pos2, poly: &[Pos2]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut sign = 0.0f32;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let c = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        if c.abs() < 1e-6 {
            continue;
        }
        if sign == 0.0 {
            sign = c.signum();
        } else if c.signum() != sign {
            return false;
        }
    }
    true
}

/// Rounds a coordinate in points to the nearest physical pixel.
pub fn snap(painter: &Painter, v: f32) -> f32 {
    let ppp = painter.pixels_per_point();
    (v * ppp).round() / ppp
}

/// Small antialiased dot, built from an inset fan and a feather ring.
pub fn aa_dot(mesh: &mut Mesh, c: Pos2, r: f32, sides: usize, col: Color32, ppp: f32) {
    let h = feather_h(ppp);
    let (ri, ro) = ((r - h).max(0.0), r + h);
    // A dot smaller than a pixel fades with its area instead of shrinking further.
    let col = if r < h { alpha(col, (r / h).powi(2)) } else { col };
    let i0 = mesh.vertices.len() as u32;
    mesh.colored_vertex(c, col);
    for k in 0..sides {
        let t = k as f32 / sides as f32 * TAU;
        let d = vec2(t.cos(), t.sin());
        mesh.colored_vertex(c + d * ri, col);
        mesh.colored_vertex(c + d * ro, Color32::TRANSPARENT);
    }
    let s = sides as u32;
    for k in 0..s {
        let (a, b) = (i0 + 1 + 2 * k, i0 + 1 + 2 * ((k + 1) % s));
        mesh.add_triangle(i0, a, b);
        mesh.add_triangle(a, a + 1, b + 1);
        mesh.add_triangle(a, b + 1, b);
    }
}
