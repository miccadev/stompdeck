// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — CSS background painting
// Copyright (C) 2026 Micca Dev
//
// Turns a parsed CSS `background` into meshes for one element box, with tiled dots drawn
// from small repeating textures.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::f32::consts::TAU;
use std::hash::{Hash, Hasher};

use eframe::egui::{Color32, Context, Id, Mesh, Pos2, Rect, TextureHandle, TextureId, Vec2, pos2, vec2};

use super::parse::{Background, Layer, RadialSize, resolve_stops};
use crate::paint::{
    bands, centroid, circle_points, clip_half, fan, feather_h, feather_outline, in_convex, offset_outline,
    polar_triangles, ring_triangles, rrect4_outline, sample, vertex_normals, winding,
};
use crate::theme::{Tint, mix};

// ---------------------------------------------------------------------------
// Painting backgrounds
// ---------------------------------------------------------------------------

/// Repeating patterns finer than this many physical pixels per repeat are drawn in their mean
/// colour, as a browser shows them when scaled down. It also keeps small thumbnails cheap.
pub const MIN_REPEAT_PX: f32 = 1.9;
/// Smallest dot cell in physical pixels. Finer dot grids are drawn in their mean colour.
pub const MIN_DOT_CELL_PX: f32 = 3.5;

/// A box to fill with a background or shadow.
#[derive(Debug, Clone, Copy)]
pub struct Elem {
    /// The element's box in screen points.
    pub rect: Rect,
    /// Corner radii in points, in CSS order from the top-left corner clockwise.
    pub radii: [f32; 4],
    /// Gear scale, in points per CSS pixel.
    pub s: f32,
}

impl Elem {
    /// A box with per-corner radii at gear scale `s`.
    pub fn new(rect: Rect, radii: [f32; 4], s: f32) -> Self {
        Self { rect, radii, s }
    }
    /// A circle of radius `r` around `c` at gear scale `s`.
    pub fn circle(c: Pos2, r: f32, s: f32) -> Self {
        Self { rect: Rect::from_center_size(c, Vec2::splat(2.0 * r)), radii: [r; 4], s }
    }
    fn outline(&self, ppp: f32) -> Vec<Pos2> {
        if self.is_circle() {
            circle_points(self.rect.center(), self.rect.width() / 2.0, ppp)
        } else {
            rrect4_outline(self.rect, self.radii, ppp)
        }
    }
    /// True for a square box whose radii are all at least half its width. Such a box is drawn as
    /// a true circle.
    pub(super) fn is_circle(&self) -> bool {
        let r = self.rect.width() / 2.0;
        (self.rect.width() - self.rect.height()).abs() < 1e-3 && self.radii.iter().all(|x| *x >= r - 1e-3)
    }
    /// Signed distance from `p` to this box, negative inside.
    #[cfg(test)]
    pub fn sdf(&self, p: Pos2) -> f32 {
        rrect_sdf(p, self.rect, self.radii)
    }
}

/// Signed distance from `p` to a rounded rectangle with per-corner radii, negative inside.
pub fn rrect_sdf(p: Pos2, rect: Rect, radii: [f32; 4]) -> f32 {
    let c = rect.center();
    let d = p - c;
    let r = match (d.x >= 0.0, d.y >= 0.0) {
        (false, false) => radii[0],
        (true, false) => radii[1],
        (true, true) => radii[2],
        (false, true) => radii[3],
    }
    .min(rect.width().min(rect.height()) / 2.0)
    .max(0.0);
    let half = rect.size() / 2.0;
    let q = vec2(d.x.abs() - (half.x - r), d.y.abs() - (half.y - r));
    vec2(q.x.max(0.0), q.y.max(0.0)).length() + q.x.max(q.y).min(0.0) - r
}

/// Splits long edges so per-vertex colours can follow a pattern.
fn subdivide(pts: &[Pos2], max_len: f32) -> Vec<Pos2> {
    let mut out = Vec::with_capacity(pts.len() * 2);
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        out.push(a);
        let n = ((b - a).length() / max_len).floor() as usize;
        for k in 1..=n {
            out.push(a + (b - a) * (k as f32 / (n + 1) as f32));
        }
    }
    out
}

/// Composites `src` over `dst`, both premultiplied.
pub fn over(src: Color32, dst: Color32) -> Color32 {
    let k = 1.0 - src.a() as f32 / 255.0;
    let f = |s: u8, d: u8| (s as f32 + d as f32 * k).round().min(255.0) as u8;
    Color32::from_rgba_premultiplied(
        f(src.r(), dst.r()),
        f(src.g(), dst.g()),
        f(src.b(), dst.b()),
        f(src.a(), dst.a()),
    )
}

/// Average premultiplied colour of one repeat of hard-stop segments.
fn mean_color(segs: &[(f32, f32, Color32)], period: f32) -> Color32 {
    let mut acc = [0.0f32; 4];
    for &(a, b, c) in segs {
        let w = (b - a) / period;
        acc[0] += c.r() as f32 * w;
        acc[1] += c.g() as f32 * w;
        acc[2] += c.b() as f32 * w;
        acc[3] += c.a() as f32 * w;
    }
    let q = |x: f32| x.round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(q(acc[0]), q(acc[1]), q(acc[2]), q(acc[3]))
}

/// A background layer laid out for one element. It paints into a clip polygon and gives its
/// colour at any point, which the edge feather needs.
enum Prepared {
    Flat(Color32),
    Bands { t: Box<dyn Fn(Pos2) -> f32>, stops: Vec<(f32, Color32)> },
    Stripes { origin: Pos2, dir: Vec2, period: f32, segs: Vec<(f32, f32, Color32)> },
    Rays { centre: Pos2, metric: Vec2, stops: Vec<(f32, Color32)> },
    Dots { origin: Pos2, cell: Vec2, at: Vec2, stops: Vec<(f32, Color32)>, under: Option<Color32> },
    Conic { centre: Pos2, from: f32, stops: Vec<(f32, Color32)>, repeat: bool },
}

fn prepare(layer: &Layer, e: &Elem, tint: Tint, ppp: f32) -> Prepared {
    let r = e.rect;
    match layer {
        Layer::Solid(c) => Prepared::Flat(tint(*c)),
        Layer::Linear { angle, stops, repeat } => {
            let a = angle.to_radians();
            let dir = vec2(a.sin(), -a.cos());
            // The gradient line spans the box's extent along the angle.
            let len = (r.width() * a.sin()).abs() + (r.height() * a.cos()).abs();
            let st = resolve_stops(stops, len, e.s, tint);
            if !repeat {
                let c = r.center();
                let len = len.max(1e-3);
                return Prepared::Bands {
                    t: Box::new(move |p: Pos2| (p - c).dot(dir) + len / 2.0),
                    stops: st,
                };
            }
            let period = st.last().map_or(0.0, |x| x.0) - st.first().map_or(0.0, |x| x.0);
            // Split one period into solid segments. A soft segment takes the average of its ends.
            let mut segs = Vec::new();
            for w in st.windows(2) {
                if w[1].0 > w[0].0 {
                    segs.push((
                        w[0].0,
                        w[1].0,
                        if w[0].1 == w[1].1 { w[0].1 } else { mix(w[0].1, w[1].1, 0.5) },
                    ));
                }
            }
            let origin = r.center() - dir * len / 2.0;
            if period * ppp < MIN_REPEAT_PX || period <= 0.0 {
                Prepared::Flat(mean_color(&segs, period.max(1e-3)))
            } else {
                Prepared::Stripes { origin, dir, period, segs }
            }
        }
        Layer::Radial { size, at, stops, tile: None } => {
            let centre = r.min + r.size() * *at;
            let (metric, full) = match size {
                RadialSize::Circle => {
                    let far = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()]
                        .iter()
                        .map(|q| (*q - centre).length())
                        .fold(0.0f32, f32::max);
                    (Vec2::splat(1.0), far)
                }
                RadialSize::Ellipse(rx, ry) => {
                    let (rx, ry) = (rx.at(r.width(), e.s).max(1e-3), ry.at(r.height(), e.s).max(1e-3));
                    // Stretch y so the ellipse becomes a circle of radius rx. CSS sizes the stops
                    // along the ray to the right.
                    (vec2(1.0, rx / ry), rx)
                }
            };
            Prepared::Rays { centre, metric, stops: resolve_stops(stops, full, e.s, tint) }
        }
        Layer::Radial { size, at, stops, tile: Some((pos, cell)) } => {
            let cell_s = *cell * e.s;
            let far = (cell_s * vec2(at.x.max(1.0 - at.x), at.y.max(1.0 - at.y))).length();
            let full = match size {
                RadialSize::Circle => far,
                RadialSize::Ellipse(rx, _) => rx.at(cell_s.x, e.s),
            };
            let st = resolve_stops(stops, full, e.s, tint);
            let last = st.last().map_or(Color32::TRANSPARENT, |x| x.1);
            let under = (last.a() > 0).then_some(last);
            if cell_s.x.min(cell_s.y) * ppp < MIN_DOT_CELL_PX {
                // Too fine to draw, so fill with the mean colour of one cell.
                Prepared::Flat(dot_mean(&st, cell_s, under))
            } else {
                Prepared::Dots { origin: r.min + *pos * e.s, cell: cell_s, at: *at, stops: st, under }
            }
        }
        Layer::Conic { from, stops, repeat } => {
            let st = resolve_stops(stops, 360.0, 1.0, tint);
            Prepared::Conic { centre: r.center(), from: *from, stops: st, repeat: *repeat }
        }
    }
}

/// Average premultiplied colour of one dot cell, summed ring by ring.
fn dot_mean(st: &[(f32, Color32)], cell: Vec2, under: Option<Color32>) -> Color32 {
    let rmax = st.last().map_or(0.0, |x| x.0);
    let area = (cell.x * cell.y).max(1e-3);
    let mut acc = [0.0f32; 4];
    let n = 24;
    let mut covered = 0.0;
    for i in 0..n {
        let (r0, r1) = (rmax * i as f32 / n as f32, rmax * (i + 1) as f32 / n as f32);
        let a = std::f32::consts::PI * (r1 * r1 - r0 * r0);
        let c = sample(st, (r0 + r1) / 2.0);
        let c = under.map_or(c, |u| over(c, u));
        for (k, v) in [c.r(), c.g(), c.b(), c.a()].into_iter().enumerate() {
            acc[k] += v as f32 * a;
        }
        covered += a;
    }
    if let Some(u) = under {
        let rest = (area - covered).max(0.0);
        for (k, v) in [u.r(), u.g(), u.b(), u.a()].into_iter().enumerate() {
            acc[k] += v as f32 * rest;
        }
    }
    let q = |x: f32| (x / area).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(q(acc[0]), q(acc[1]), q(acc[2]), q(acc[3]))
}

/// Angle of `p` around `c` in degrees, clockwise from straight up and below 360.
fn conic_angle(p: Pos2, c: Pos2) -> f32 {
    let d = p - c;
    d.x.atan2(-d.y).to_degrees().rem_euclid(360.0)
}

impl Prepared {
    /// Premultiplied colour of this layer at `p`.
    fn color_at(&self, p: Pos2) -> Color32 {
        match self {
            Prepared::Flat(c) => *c,
            Prepared::Bands { t, stops } => sample(stops, t(p)),
            Prepared::Stripes { origin, dir, period, segs } => {
                let base = segs.first().map_or(0.0, |s| s.0);
                let x = base + ((p - *origin).dot(*dir) - base).rem_euclid(*period);
                segs.iter().find(|s| x >= s.0 && x < s.1).map_or(Color32::TRANSPARENT, |s| s.2)
            }
            Prepared::Rays { centre, metric, stops } => sample(stops, ((p - *centre) * *metric).length()),
            Prepared::Dots { origin, cell, at, stops, under } => {
                let rel = p - *origin;
                let local = vec2(rel.x.rem_euclid(cell.x), rel.y.rem_euclid(cell.y));
                let c = sample(stops, (local - *cell * *at).length());
                under.map_or(c, |u| over(c, u))
            }
            Prepared::Conic { centre, from, stops, repeat } => {
                conic_color(stops, conic_angle(p, *centre), *from, *repeat)
            }
        }
    }

    fn is_pattern(&self) -> bool {
        matches!(self, Prepared::Stripes { .. } | Prepared::Dots { .. } | Prepared::Conic { .. })
    }

    /// Paints this layer into `clip`, a convex outline already inset by the feather.
    fn paint(&self, mesh: &mut Mesh, clip: &[Pos2], ppp: f32) {
        match self {
            Prepared::Flat(c) => {
                if c.a() > 0 {
                    fan(mesh, clip, &|_| *c);
                }
            }
            Prepared::Bands { t, stops } => bands(mesh, clip, t.as_ref(), stops),
            Prepared::Stripes { origin, dir, period, segs } => {
                let (lo, hi) = clip.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                    let x = (*p - *origin).dot(*dir);
                    (lo.min(x), hi.max(x))
                });
                let base = segs.first().map_or(0.0, |s| s.0);
                let k0 = ((lo - base) / period).floor() as i64;
                let k1 = ((hi - base) / period).ceil() as i64;
                for k in k0..=k1 {
                    for &(a, b, c) in segs {
                        if c.a() == 0 {
                            continue;
                        }
                        let (a, b) = (a + k as f32 * period, b + k as f32 * period);
                        if b < lo || a > hi {
                            continue;
                        }
                        let (o, d) = (*origin, *dir);
                        let band = clip_half(clip, |p| (p - o).dot(d) - a);
                        let band = clip_half(&band, |p| b - (p - o).dot(d));
                        fan(mesh, &band, &|_| c);
                    }
                }
            }
            Prepared::Rays { centre, metric, stops } => rays(mesh, clip, *centre, *metric, stops, ppp),
            Prepared::Dots { origin, cell, at, stops, under } => {
                if let Some(u) = under {
                    fan(mesh, clip, &|_| *u);
                }
                dots(mesh, clip, *origin, *cell, *at, stops, ppp);
            }
            Prepared::Conic { centre, from, stops, repeat } => {
                conic(mesh, clip, *centre, *from, stops, *repeat)
            }
        }
    }
}

fn conic_color(stops: &[(f32, Color32)], angle: f32, from: f32, repeat: bool) -> Color32 {
    let a = (angle - from).rem_euclid(360.0);
    if repeat {
        let period = stops.last().map_or(360.0, |x| x.0).max(1e-3);
        let x = a.rem_euclid(period);
        for w in stops.windows(2) {
            if x >= w[0].0 && x < w[1].0 {
                return if w[0].1 == w[1].1 { w[0].1 } else { sample(stops, x) };
            }
        }
        stops.last().map_or(Color32::TRANSPARENT, |s| s.1)
    } else {
        sample(stops, a)
    }
}

/// Fills a convex clip with a radial gradient around `centre` by fanning rays out to the outline.
/// Each ray has a vertex at every stop distance, so the colour rings stay exact and circular. A
/// centre outside the clip fans from slightly inside the edge or from the centroid. `metric`
/// scales y for ellipses.
fn rays(mesh: &mut Mesh, clip: &[Pos2], centre: Pos2, metric: Vec2, stops: &[(f32, Color32)], ppp: f32) {
    if clip.len() < 3 {
        return;
    }
    let tm = |p: Pos2| ((p - centre) * metric).length();
    let centroid = centroid(clip);
    let (origin, exact) = if in_convex(centre, clip) {
        (centre, true)
    } else {
        // A centre within 2 points of the edge fans from slightly inside the nearest edge point,
        // which keeps the stop rings exact. Further out, fall back to the centroid.
        let n = clip.len();
        let mut best = (f32::INFINITY, centroid);
        for i in 0..n {
            let (a, b) = (clip[i], clip[(i + 1) % n]);
            let ab = b - a;
            let f = ((centre - a).dot(ab) / ab.length_sq().max(1e-9)).clamp(0.0, 1.0);
            let q = a + ab * f;
            let d = (q - centre).length();
            if d < best.0 {
                best = (d, q);
            }
        }
        if best.0 <= 2.0 {
            let q = best.1;
            (q + (centroid - q).normalized() * 0.02, true)
        } else {
            (centroid, false)
        }
    };
    let ts = ring_radii(stops);
    let tmax =
        clip.iter().map(|p| tm(*p)).fold(0.0f32, f32::max).max(ts.last().copied().unwrap_or(0.0).min(1e4));
    // Angular step that keeps ring chords within a quarter pixel of the true ring.
    let step = (8.0 * 0.25 / (tmax * ppp).max(1.0)).sqrt().clamp(3f32.to_radians(), 20f32.to_radians());
    let mut pts = Vec::with_capacity(clip.len() * 2);
    for i in 0..clip.len() {
        let (a, b) = (clip[i], clip[(i + 1) % clip.len()]);
        pts.push(a);
        let (da, db) = (a - origin, b - origin);
        let ang = angle_between(da, db).max(if exact { 0.0 } else { angle_between(a - centre, b - centre) });
        let k = ((ang / step).ceil() as usize).min(64);
        for j in 1..k {
            pts.push(a + (b - a) * (j as f32 / k as f32));
        }
    }
    let m = |v: Vec2| v * metric;
    // Where a ray from the origin to `q` crosses each stop ring, as fractions of its length. An
    // inexact origin gets even steps instead.
    let fracs = |q: Pos2| -> Vec<f32> {
        if exact {
            let (a, b0) = (m(q - origin), m(origin - centre));
            let (aa, ab, bb) = (a.length_sq().max(1e-12), a.dot(b0), b0.length_sq());
            let mut f: Vec<f32> = ts
                .iter()
                .map(|t| {
                    let disc = ab * ab - aa * (bb - t * t);
                    if disc <= 0.0 { 0.0 } else { ((-ab + disc.sqrt()) / aa).clamp(0.0, 1.0) }
                })
                .collect();
            f.push(1.0);
            f
        } else {
            (1..=12).map(|i| i as f32 / 12.0).collect()
        }
    };
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(origin, sample(stops, tm(origin)));
    let per = (if exact { ts.len() + 1 } else { 12 }) as u32;
    for q in &pts {
        for f in fracs(*q) {
            let v = origin + (*q - origin) * f;
            mesh.colored_vertex(v, sample(stops, tm(v)));
        }
    }
    polar_triangles(mesh, base, pts.len() as u32, per);
}

/// Distinct positive stop positions of a radial gradient. Each needs a ring of vertices.
fn ring_radii(stops: &[(f32, Color32)]) -> Vec<f32> {
    let mut t: Vec<f32> = stops.iter().map(|s| s.0).filter(|t| *t > 0.0).collect();
    t.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    t
}

/// Unsigned angle between two vectors, in radians.
fn angle_between(a: Vec2, b: Vec2) -> f32 {
    let (la, lb) = (a.length(), b.length());
    if la < 1e-6 || lb < 1e-6 {
        return 0.0;
    }
    (a.dot(b) / (la * lb)).clamp(-1.0, 1.0).acos()
}

/// Draws a tiled radial gradient as dots, each clipped to its tile and to the element.
fn dots(
    mesh: &mut Mesh,
    clip: &[Pos2],
    origin: Pos2,
    cell: Vec2,
    at: Vec2,
    stops: &[(f32, Color32)],
    ppp: f32,
) {
    let rmax = stops.last().map_or(0.0, |x| x.0);
    if rmax <= 0.0 || clip.len() < 3 {
        return;
    }
    let b = clip.iter().fold(Rect::NOTHING, |r, p| r.union(Rect::from_min_max(*p, *p)));
    let i0 = ((b.left() - origin.x) / cell.x).floor() as i64;
    let i1 = ((b.right() - origin.x) / cell.x).ceil() as i64;
    let j0 = ((b.top() - origin.y) / cell.y).floor() as i64;
    let j1 = ((b.bottom() - origin.y) / cell.y).ceil() as i64;
    // Keep the chord sagitta within 0.04 physical pixels. Browsers sample the exact circle at
    // pixel centres, and tiny dots would lose their half-covered outer ring otherwise.
    let step = (0.32 / (rmax * ppp).max(1e-3)).sqrt();
    let sides = ((TAU / step).ceil() as usize).clamp(8, 64);
    let dirs: Vec<Vec2> = (0..sides)
        .map(|k| {
            let a = k as f32 / sides as f32 * TAU;
            vec2(a.cos(), a.sin())
        })
        .collect();
    let ts = ring_radii(stops);
    for j in j0..j1 {
        for i in i0..i1 {
            let tile = Rect::from_min_size(origin + vec2(i as f32 * cell.x, j as f32 * cell.y), cell);
            let c = tile.min + cell * at;
            let disc = Rect::from_center_size(c, Vec2::splat(2.0 * rmax));
            if !disc.intersects(b) {
                continue;
            }
            let needs_tile = !tile.contains_rect(disc);
            let near_edge = !clip_contains_disc(clip, c, rmax);
            if needs_tile || near_edge {
                // Only dots cut by a tile or the element edge need exact clipping.
                let mut poly: Vec<Pos2> = dirs.iter().map(|d| c + *d * rmax).collect();
                if needs_tile {
                    poly = clip_rect(&poly, tile);
                }
                if near_edge {
                    poly = clip_convex(&poly, clip);
                }
                rays(mesh, &poly, c, Vec2::splat(1.0), stops, ppp);
                continue;
            }
            let base = mesh.vertices.len() as u32;
            mesh.colored_vertex(c, sample(stops, 0.0));
            for d in &dirs {
                for &t in &ts {
                    mesh.colored_vertex(c + *d * t, sample(stops, t));
                }
            }
            polar_triangles(mesh, base, sides as u32, ts.len() as u32);
        }
    }
}

/// True if the disc of radius `r` around `c` lies inside the convex `clip`.
fn clip_contains_disc(clip: &[Pos2], c: Pos2, r: f32) -> bool {
    let n = clip.len();
    let sgn = if winding(clip) >= 0.0 { 1.0 } else { -1.0 };
    (0..n).all(|i| {
        let (a, b) = (clip[i], clip[(i + 1) % n]);
        let e = b - a;
        let l = e.length().max(1e-6);
        // Distance from the edge, positive inside whichever way the outline winds.
        let d = (e.x * (c.y - a.y) - e.y * (c.x - a.x)) / l * sgn;
        d >= r
    })
}

/// Clips a polygon to an axis-aligned rectangle.
fn clip_rect(poly: &[Pos2], r: Rect) -> Vec<Pos2> {
    let p = clip_half(poly, |p| p.x - r.left());
    let p = clip_half(&p, |p| r.right() - p.x);
    let p = clip_half(&p, |p| p.y - r.top());
    clip_half(&p, |p| r.bottom() - p.y)
}

/// Clips a convex polygon by another convex polygon.
pub fn clip_convex(poly: &[Pos2], by: &[Pos2]) -> Vec<Pos2> {
    let n = by.len();
    let sgn = if winding(by) >= 0.0 { 1.0 } else { -1.0 };
    let mut out = poly.to_vec();
    for i in 0..n {
        let (a, b) = (by[i], by[(i + 1) % n]);
        let e = b - a;
        out = clip_half(&out, |p| (e.x * (p.y - a.y) - e.y * (p.x - a.x)) * sgn);
        if out.len() < 3 {
            return Vec::new();
        }
    }
    out
}

/// Fills a convex clip with a conic gradient, using rays at every stop angle and every 3 degrees.
pub(super) fn conic(
    mesh: &mut Mesh,
    clip: &[Pos2],
    centre: Pos2,
    from: f32,
    stops: &[(f32, Color32)],
    repeat: bool,
) {
    if clip.len() < 3 {
        return;
    }
    let mut angles: Vec<f32> = (0..120).map(|i| i as f32 * 3.0).collect();
    if repeat {
        let period = stops.last().map_or(360.0, |x| x.0).max(1e-3);
        let mut k = 0.0;
        while k < 360.0 {
            for s in stops {
                angles.push((from + k + s.0).rem_euclid(360.0));
            }
            k += period;
        }
    } else {
        angles.extend(stops.iter().map(|s| (from + s.0).rem_euclid(360.0)));
    }
    angles.sort_by(f32::total_cmp);
    angles.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    let hit = |deg: f32| -> Pos2 {
        let a = deg.to_radians();
        let d = vec2(a.sin(), -a.cos());
        // Where the ray leaves the convex clip.
        let mut best = 0.0f32;
        let n = clip.len();
        for i in 0..n {
            let (p, q) = (clip[i], clip[(i + 1) % n]);
            let e = q - p;
            let den = d.x * e.y - d.y * e.x;
            if den.abs() < 1e-9 {
                continue;
            }
            let w = p - centre;
            let t = (w.x * e.y - w.y * e.x) / den;
            let u = (w.x * d.y - w.y * d.x) / den;
            if t > 0.0 && (-1e-4..=1.0 + 1e-4).contains(&u) {
                best = best.max(t);
            }
        }
        centre + d * best
    };
    let pts: Vec<Pos2> = angles.iter().map(|a| hit(*a)).collect();
    let n = angles.len();
    for i in 0..n {
        let (a0, a1) = (angles[i], if i + 1 < n { angles[i + 1] } else { angles[0] + 360.0 });
        let eps = ((a1 - a0) * 0.01).min(1e-2);
        let c0 = conic_color(stops, a0 + eps, from, repeat);
        let c1 = conic_color(stops, a1 - eps, from, repeat);
        let cm = conic_color(stops, (a0 + a1) / 2.0, from, repeat);
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(centre, cm);
        mesh.colored_vertex(pts[i], c0);
        mesh.colored_vertex(pts[(i + 1) % n], c1);
        mesh.add_triangle(base, base + 1, base + 2);
    }
}

/// Meshes built for one element. It holds the dot textures too, so they live as long as the
/// meshes that use them.
#[derive(Default)]
pub(super) struct Built {
    /// The meshes, back to front.
    pub(super) meshes: Vec<Mesh>,
    textures: Vec<TextureHandle>,
}

impl Built {
    /// Adds `mesh` unless it is empty.
    pub(super) fn push(&mut self, mesh: Mesh) {
        if !mesh.is_empty() {
            self.meshes.push(mesh);
        }
    }
}

/// Builds the meshes of `bg` over `e`. Runs of plain layers share a feathered mesh, and each dot
/// layer becomes a repeating texture sampled at pixel centres, as browsers draw gradient tiles.
pub(super) fn background_meshes(
    ctx: &Context,
    e: &Elem,
    bg: &Background,
    tint: Tint,
    ppp: f32,
    out: &mut Built,
) {
    let prepared: Vec<Prepared> = bg.0.iter().rev().map(|l| prepare(l, e, tint, ppp)).collect();
    if !prepared.iter().any(|l| matches!(l, Prepared::Dots { .. })) {
        out.push(background_mesh(e, bg, tint, ppp));
        return;
    }
    let outline = e.outline(ppp);
    let inner = offset_outline(&outline, -feather_h(ppp));
    let sub = subdivide(&outline, 1.5 / ppp);
    let mut group: Vec<&Prepared> = Vec::new();
    let flush = |group: &mut Vec<&Prepared>, out: &mut Built| {
        if group.is_empty() {
            return;
        }
        let mut mesh = Mesh::default();
        for l in group.iter() {
            l.paint(&mut mesh, &inner, ppp);
        }
        let cols: Vec<Color32> = sub
            .iter()
            .map(|p| group.iter().fold(Color32::TRANSPARENT, |acc, l| over(l.color_at(*p), acc)))
            .collect();
        feather_outline(&mut mesh, &sub, &cols, ppp);
        out.push(mesh);
        group.clear();
    };
    for l in &prepared {
        match l {
            Prepared::Dots { origin, cell, at, stops, under } => {
                flush(&mut group, out);
                let tex = dot_texture(ctx, stops, *under, *at, *cell, *origin, ppp);
                out.push(textured_fill(&inner, &outline, *origin, *cell, tex.id(), ppp));
                out.textures.push(tex);
            }
            _ => group.push(l),
        }
    }
    flush(&mut group, out);
}

/// A repeating texture of one dot tile, each texel sampled at its centre. A tile that is a whole
/// number of pixels and starts on a pixel uses nearest filtering and is exact. Any other tile
/// is filtered linearly. Textures are cached in egui memory.
fn dot_texture(
    ctx: &Context,
    stops: &[(f32, Color32)],
    under: Option<Color32>,
    at: Vec2,
    cell: Vec2,
    origin: Pos2,
    ppp: f32,
) -> TextureHandle {
    use eframe::egui::{ColorImage, TextureFilter, TextureOptions, TextureWrapMode};
    let px = cell * ppp;
    let n = [px.x.round().max(1.0) as usize, px.y.round().max(1.0) as usize];
    let aligned = |v: f32| (v - v.round()).abs() < 1e-3;
    let exact = aligned(px.x) && aligned(px.y) && aligned(origin.x * ppp) && aligned(origin.y * ppp);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (t, c) in stops {
        t.to_bits().hash(&mut h);
        c.to_array().hash(&mut h);
    }
    under.map(|c| c.to_array()).hash(&mut h);
    (at.x.to_bits(), at.y.to_bits(), cell.x.to_bits(), cell.y.to_bits(), n, exact).hash(&mut h);
    let key = h.finish();
    let id = Id::unique(("css-dot-tile", key));
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return t;
    }
    let centre = cell * at;
    let pixels: Vec<Color32> = (0..n[1])
        .flat_map(|j| (0..n[0]).map(move |i| (i, j)))
        .map(|(i, j)| {
            let p = vec2((i as f32 + 0.5) / n[0] as f32 * cell.x, (j as f32 + 0.5) / n[1] as f32 * cell.y);
            let c = sample(stops, (p - centre).length());
            under.map_or(c, |u| over(c, u))
        })
        .collect();
    let filter = if exact { TextureFilter::Nearest } else { TextureFilter::Linear };
    let opts = TextureOptions {
        magnification: filter,
        minification: filter,
        wrap_mode: TextureWrapMode::Repeat,
        mipmap_mode: None,
    };
    let t = ctx.load_texture(format!("css-dot-tile-{key:016x}"), ColorImage::new(n, pixels), opts);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// A textured fill of the inset outline with a feather ring that fades from white to clear.
fn textured_fill(
    inner: &[Pos2],
    outline: &[Pos2],
    origin: Pos2,
    cell: Vec2,
    tex: TextureId,
    ppp: f32,
) -> Mesh {
    use eframe::epaint::Vertex;
    let uv = |p: Pos2| pos2((p.x - origin.x) / cell.x, (p.y - origin.y) / cell.y);
    let mut mesh = Mesh::with_texture(tex);
    let n = inner.len() as u32;
    if n < 3 {
        return mesh;
    }
    let c = centroid(inner);
    mesh.vertices.push(Vertex { pos: c, uv: uv(c), color: Color32::WHITE });
    for p in inner {
        mesh.vertices.push(Vertex { pos: *p, uv: uv(*p), color: Color32::WHITE });
    }
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    let h = feather_h(ppp);
    let base = mesh.vertices.len() as u32;
    for (p, nrm) in outline.iter().zip(vertex_normals(outline)) {
        let (a, b) = (*p - nrm * h, *p + nrm * h);
        mesh.vertices.push(Vertex { pos: a, uv: uv(a), color: Color32::WHITE });
        mesh.vertices.push(Vertex { pos: b, uv: uv(b), color: Color32::TRANSPARENT });
    }
    ring_triangles(&mut mesh, base, outline.len() as u32);
    mesh
}

/// Builds a background as one untextured mesh, with any dots drawn as polygons.
pub fn background_mesh(e: &Elem, bg: &Background, tint: Tint, ppp: f32) -> Mesh {
    let prepared: Vec<Prepared> = bg.0.iter().rev().map(|l| prepare(l, e, tint, ppp)).collect();
    if prepared.is_empty() {
        return Mesh::default();
    }
    let mut outline = e.outline(ppp);
    // The fill is clipped to the plain inset outline. The feather ring follows a subdivided copy
    // of the outline, so its colours can follow a pattern.
    let inner = offset_outline(&outline, -feather_h(ppp));
    if prepared.iter().any(Prepared::is_pattern) {
        outline = subdivide(&outline, 1.5 / ppp);
    }
    let mut mesh = Mesh::default();
    for l in &prepared {
        l.paint(&mut mesh, &inner, ppp);
    }
    let cols: Vec<Color32> = outline
        .iter()
        .map(|p| prepared.iter().fold(Color32::TRANSPARENT, |acc, l| over(l.color_at(*p), acc)))
        .collect();
    feather_outline(&mut mesh, &outline, &cols, ppp);
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::parse_background;
    use crate::paint::{circle_segments, corner_segments};
    use crate::theme::no_tint;

    #[test]
    fn sdf_rrect() {
        let r = Rect::from_min_size(Pos2::ZERO, vec2(100.0, 50.0));
        assert!((rrect_sdf(pos2(50.0, 25.0), r, [10.0; 4]) + 25.0).abs() < 1e-4);
        assert!(rrect_sdf(pos2(0.0, 0.0), r, [10.0; 4]) > 4.0);
        assert!(rrect_sdf(pos2(0.0, 0.0), r, [0.0; 4]).abs() < 1e-4);
    }

    /// A gradient rounded rectangle and a radial disc get a transparent feather ring outside the
    /// outline, half a physical pixel wide.
    #[test]
    fn mesh_fills_are_feathered() {
        for ppp in [1.0, 1.5, 2.0] {
            let e = Elem::new(Rect::from_min_size(pos2(10.0, 10.0), vec2(120.0, 80.0)), [14.0; 4], 1.0);
            let bg = |s: &str| parse_background(s).unwrap();
            let m = background_mesh(&e, &bg("linear-gradient(180deg,#f1e7cf,#d6c49f)"), no_tint, ppp);
            let outside: Vec<_> = m.vertices.iter().filter(|v| e.sdf(v.pos) > 0.2 / ppp).collect();
            assert!(!outside.is_empty(), "feather ring exists at ppp {ppp}");
            assert!(outside.iter().all(|v| v.color.a() == 0), "outer vertices are transparent");
            assert!(m.vertices.iter().all(|v| e.sdf(v.pos) <= 0.55 / ppp), "ring is ½ px wide");
            let d = Elem::circle(pos2(50.0, 50.0), 20.0, 1.0);
            let m = background_mesh(
                &d,
                &bg("radial-gradient(circle at 40% 35%, #fff3c2, #ff9a2e 55%, #a2360d)"),
                no_tint,
                ppp,
            );
            assert!(m.vertices.iter().any(|v| d.sdf(v.pos) > 0.2 / ppp && v.color.a() == 0));
        }
    }

    /// Colour of a mesh at `p`, compositing every triangle that covers `p` in drawing order.
    pub fn mesh_color_at(m: &Mesh, p: Pos2) -> Color32 {
        let mut acc = Color32::TRANSPARENT;
        for t in m.indices.chunks(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| m.vertices[i as usize]);
            let d = (b.pos - a.pos).x * (c.pos - a.pos).y - (b.pos - a.pos).y * (c.pos - a.pos).x;
            if d.abs() < 1e-9 {
                continue;
            }
            let w1 = ((p - a.pos).x * (c.pos - a.pos).y - (p - a.pos).y * (c.pos - a.pos).x) / d;
            let w2 = ((b.pos - a.pos).x * (p - a.pos).y - (b.pos - a.pos).y * (p - a.pos).x) / d;
            let w0 = 1.0 - w1 - w2;
            if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                continue;
            }
            let ch = |f: fn(&Color32) -> u8| {
                (f(&a.color) as f32 * w0 + f(&b.color) as f32 * w1 + f(&c.color) as f32 * w2).round() as u8
            };
            let col = Color32::from_rgba_premultiplied(
                ch(Color32::r),
                ch(Color32::g),
                ch(Color32::b),
                ch(Color32::a),
            );
            acc = over(col, acc);
        }
        acc
    }

    fn close(a: Color32, b: Color32, tol: i32) -> bool {
        a.to_array().iter().zip(b.to_array()).all(|(x, y)| (*x as i32 - y as i32).abs() <= tol)
    }

    /// Inside the outline, the mesh shows the colour the CSS layers give at each point. The cases
    /// cover a layered highlight, a radial disc, a conic gradient and linear gradients.
    #[test]
    fn mesh_matches_css_evaluation() {
        let cases: &[(Elem, &str)] = &[
            (
                Elem::new(Rect::from_min_size(Pos2::ZERO, vec2(220.0, 360.0)), [20.0; 4], 1.0),
                "radial-gradient(120% 60% at 30% 0%, rgba(255,255,255,.22), rgba(255,255,255,0) 60%), linear-gradient(180deg,#1E1F24,#050507)",
            ),
            (
                Elem::circle(pos2(30.0, 30.0), 20.0, 1.0),
                "radial-gradient(circle at 40% 35%, #fff3c2, #ff9a2e 55%, #a2360d)",
            ),
            (
                Elem::circle(pos2(30.0, 30.0), 30.0, 1.0),
                "conic-gradient(from 30deg, #2b2e35, #4b4f58, #22252b, #4b4f58, #2b2e35)",
            ),
            (
                Elem::new(Rect::from_min_size(Pos2::ZERO, vec2(148.0, 148.0)), [6.0; 4], 1.0),
                "linear-gradient(180deg,#4a3a2e,#2e241c)",
            ),
            (
                Elem::new(Rect::from_min_size(Pos2::ZERO, vec2(20.0, 20.0)), [10.0, 2.0, 6.0, 2.0], 1.0),
                "linear-gradient(135deg, #f2f4f6, #8d939c 55%, #50555e)",
            ),
        ];
        for (e, bg) in cases {
            let b = parse_background(bg).unwrap();
            let mesh = background_mesh(e, &b, no_tint, 1.0);
            let prepared: Vec<Prepared> = b.0.iter().rev().map(|l| prepare(l, e, no_tint, 1.0)).collect();
            let r = e.rect;
            for i in 1..12 {
                for j in 1..12 {
                    let p = r.min + r.size() * vec2(i as f32 / 12.0, j as f32 / 12.0);
                    // Skip the rim and a conic's undefined centre.
                    if e.sdf(p) > -1.5 || (p - r.center()).length() < 2.0 {
                        continue;
                    }
                    let want = prepared.iter().fold(Color32::TRANSPARENT, |acc, l| over(l.color_at(p), acc));
                    let got = mesh_color_at(&mesh, p);
                    assert!(close(want, got, 2), "{bg} at {p:?}: mesh {got:?} css {want:?}");
                }
            }
        }
    }

    #[test]
    fn segment_counts_scale_with_ppp() {
        assert_eq!(corner_segments(20.0, 1.0), 13);
        assert!(corner_segments(20.0, 2.0) > corner_segments(20.0, 1.0));
        assert_eq!(corner_segments(1.0, 1.0), 4, "never fewer than 4 per corner");
        assert_eq!(corner_segments(500.0, 2.0), 32);
        assert_eq!(circle_segments(4.0, 1.0), 24);
        assert!(circle_segments(30.0, 1.5) > circle_segments(30.0, 1.0));
        assert_eq!(circle_segments(200.0, 2.0), 128);
    }
}
