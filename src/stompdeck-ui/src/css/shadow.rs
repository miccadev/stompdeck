// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — CSS box-shadow painting
// Copyright (C) 2026 Micca Dev
//
// Builds meshes for outer and inset CSS box shadows, with Gaussian blur, spread and offset on
// rounded rectangles and discs.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::f32::consts::TAU;

use eframe::egui::{Color32, Mesh, Pos2, Rect, Vec2, vec2};

use super::background::{Elem, rrect_sdf};
use super::parse::BoxShadow;
use crate::paint::{
    band_triangles, circle_segments, corner_segments, fan, feather_h, feather_outline, offset_outline,
    polar_triangles, rrect4_outline_segs, vertex_normals,
};
use crate::theme::{Tint, alpha};

// ---------------------------------------------------------------------------
// Shadows
// ---------------------------------------------------------------------------

/// Gaussian sigma per pixel of `box-shadow` blur. CSS defines it as half the blur radius. The
/// gear drawings use a slightly tighter blur.
pub const BLUR_SIGMA: f32 = 0.45;

/// Cumulative distribution function of the standard normal distribution.
fn phi(x: f32) -> f32 {
    0.5 * (1.0 + erf(x / std::f32::consts::SQRT_2))
}

/// The error function, by the Abramowitz and Stegun approximation 7.1.26. Its error stays below
/// 1.5e-7.
fn erf(x: f32) -> f32 {
    let s = x.signum();
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let y = 1.0
        - (((((1.061_405_4 * t - 1.453_152_1) * t) + 1.421_413_7) * t - 0.284_496_74) * t + 0.254_829_6)
            * t
            * (-x * x).exp();
    s * y
}

/// Strength of a blurred disc of radius `r` at distance `rho` from its centre. This is the share
/// of a 2D Gaussian centred there that falls inside the disc.
fn disc_coverage(r: f32, sigma: f32, rho: f32) -> f32 {
    if sigma < 1e-4 {
        return if rho < r { 1.0 } else { 0.0 };
    }
    // Integrate across the disc with Simpson's rule, over the part within 5 sigma of rho. Each
    // slice adds the Gaussian weight times the share of the chord it covers. The chord length has
    // a square-root edge, so it takes 64 steps.
    let n = 64;
    let (a, b) = ((-r).max(rho - 5.0 * sigma), r.min(rho + 5.0 * sigma));
    if b <= a {
        return 0.0;
    }
    let h = (b - a) / n as f32;
    let f = |x: f32| {
        let g = (-(x - rho).powi(2) / (2.0 * sigma * sigma)).exp() / (sigma * (TAU).sqrt());
        let half = (r * r - x * x).max(0.0).sqrt();
        g * (phi(half / sigma) - phi(-half / sigma))
    };
    let mut acc = f(a) + f(b);
    for k in 1..n {
        let x = a + k as f32 * h;
        acc += f(x) * if k % 2 == 1 { 4.0 } else { 2.0 };
    }
    (acc * h / 3.0).clamp(0.0, 1.0)
}

/// Coverage of a rounded rectangle blurred by a Gaussian. With corners no larger than sigma it
/// treats the box as sharp and uses the exact separable product. With larger corners it uses the
/// straight-edge profile of the signed distance, which is close enough there.
fn blurred_rrect(rect: Rect, radii: [f32; 4], sigma: f32) -> impl Fn(Pos2) -> f32 {
    let rmax = radii.iter().fold(0.0f32, |a, b| a.max(*b));
    let sharp = rmax <= sigma;
    move |p: Pos2| {
        if sharp {
            let ax = phi((p.x - rect.left()) / sigma) - phi((p.x - rect.right()) / sigma);
            let ay = phi((p.y - rect.top()) / sigma) - phi((p.y - rect.bottom()) / sigma);
            ax * ay
        } else {
            1.0 - phi(rrect_sdf(p, rect, radii) / sigma)
        }
    }
}

/// A lookup table of [`disc_coverage`] up to `max_rho`, interpolated linearly.
fn disc_lut(r: f32, sigma: f32, max_rho: f32) -> impl Fn(f32) -> f32 {
    let n = 64;
    let step = (max_rho / n as f32).max(1e-4);
    let t: Vec<f32> = (0..=n).map(|k| disc_coverage(r, sigma, k as f32 * step)).collect();
    move |rho: f32| {
        let x = (rho / step).clamp(0.0, n as f32);
        let i = (x.floor() as usize).min(n - 1);
        let f = x - i as f32;
        t[i] + (t[i + 1] - t[i]) * f
    }
}

/// A ribbon between the outer loop `p` and the inner loop `q`, which have the same length. Both
/// edges are feathered. Where the loops come closer than a pixel, the ribbon fades with its width.
fn ribbon(mesh: &mut Mesh, p: &[Pos2], q: &[Pos2], col: Color32, ppp: f32) {
    let n = p.len();
    if n < 3 || q.len() != n || col.a() == 0 {
        return;
    }
    let h = feather_h(ppp);
    let np = vertex_normals(p);
    let base = mesh.vertices.len() as u32;
    for i in 0..n {
        let d = q[i] - p[i];
        let t = d.length();
        // Direction from the outer loop into the ribbon.
        let u = if t > 1e-5 { d / t } else { -np[i] };
        if t >= 2.0 * h {
            mesh.colored_vertex(p[i] - u * h, Color32::TRANSPARENT);
            mesh.colored_vertex(p[i] + u * h, col);
            mesh.colored_vertex(q[i] - u * h, col);
            mesh.colored_vertex(q[i] + u * h, Color32::TRANSPARENT);
        } else {
            let m = p[i] + d * 0.5;
            let c = alpha(col, t / (2.0 * h));
            mesh.colored_vertex(p[i] - u * h, Color32::TRANSPARENT);
            mesh.colored_vertex(m, c);
            mesh.colored_vertex(m, c);
            mesh.colored_vertex(q[i] + u * h, Color32::TRANSPARENT);
        }
    }
    band_triangles(mesh, base, n as u32, n as u32);
}

/// Grows each corner radius by `d`, or shrinks it when `d` is negative, but never below zero.
fn grow(radii: [f32; 4], d: f32) -> [f32; 4] {
    radii.map(|r| (r + d).max(0.0))
}

/// Appends one box shadow of `e` to `mesh`.
pub fn shadow_mesh(mesh: &mut Mesh, e: &Elem, sh: &BoxShadow, tint: Tint, ppp: f32) {
    let s = e.s;
    let col = tint(sh.color);
    if col.a() == 0 {
        return;
    }
    let off = sh.offset * s;
    let blur = sh.blur * s;
    let spread = sh.spread * s;
    let sigma = blur * BLUR_SIGMA;
    let circle = e.is_circle();
    // Every loop of one shadow needs the same vertex count per corner, so they can be joined.
    let corner_segs = |radii: [f32; 4]| radii.map(|r| corner_segments(r.max(1.0), ppp));
    if !sh.inset {
        let base = Rect::from_center_size(e.rect.center() + off, e.rect.size() + Vec2::splat(2.0 * spread));
        if base.width() <= 0.0 || base.height() <= 0.0 {
            return;
        }
        let radii = grow(e.radii, spread);
        if blur * ppp < 0.5 {
            // A hard shadow is the offset and spread shape with the element's own shape cut out.
            let segs = corner_segs(radii);
            let outer = rrect4_outline_segs(base, radii, segs);
            let mut inner = rrect4_outline_segs(e.rect, e.radii, segs);
            for (q, p) in inner.iter_mut().zip(&outer) {
                if rrect_sdf(*p, e.rect, e.radii) < 0.0 {
                    *q = *p;
                }
            }
            ribbon(mesh, &outer, &inner, col, ppp);
        } else if circle {
            // Blur a disc exactly in 2D. A Gaussian ring profile is too strong for small discs
            // such as LEDs and knobs.
            let r = base.width() / 2.0;
            let c = base.center();
            let ext = 3.0 * sigma;
            let (r0, r1) = ((r - ext).max(0.0), r + ext);
            let rings = (((r1 - r0) * ppp) / 1.5).ceil().clamp(4.0, 16.0) as usize;
            let ring: Vec<(f32, Color32)> = (0..=rings)
                .map(|k| {
                    let rr = r0 + (r1 - r0) * k as f32 / rings as f32;
                    (rr, alpha(col, disc_coverage(r, sigma, rr)))
                })
                .collect();
            let segs = circle_segments(r1, ppp);
            let base_i = mesh.vertices.len() as u32;
            mesh.colored_vertex(c, alpha(col, disc_coverage(r, sigma, 0.0)));
            for k in 0..segs {
                let a = k as f32 / segs as f32 * TAU;
                let d = vec2(a.cos(), a.sin());
                for &(rr, cc) in &ring {
                    mesh.colored_vertex(c + d * rr, cc);
                }
            }
            polar_triangles(mesh, base_i, segs as u32, ring.len() as u32);
        } else {
            // Gaussian rings at signed distances from the shadow shape.
            let ext = 3.0 * sigma;
            let half = base.width().min(base.height()) / 2.0;
            let dmin = (-ext).max(-half + 0.01);
            let rings = ((ext - dmin) * ppp / 1.5).ceil().clamp(4.0, 18.0) as usize;
            let ds: Vec<f32> = (0..=rings).map(|k| dmin + (ext - dmin) * k as f32 / rings as f32).collect();
            let segs = corner_segs(grow(radii, ext));
            let cov = blurred_rrect(base, radii, sigma);
            let loops: Vec<Vec<Pos2>> =
                ds.iter().map(|d| rrect4_outline_segs(base.expand(*d), grow(radii, *d), segs)).collect();
            fan(mesh, &loops[0], &|p| alpha(col, cov(p)));
            for w in 0..loops.len() - 1 {
                strip_fn(mesh, &loops[w], &loops[w + 1], &|p| alpha(col, cov(p)));
            }
        }
    } else {
        // An inset shadow covers the element outside its offset inner shape.
        let inner_rect = e.rect.shrink(spread);
        let iradii = grow(e.radii, -spread);
        if blur * ppp < 0.5 {
            let segs = corner_segs(e.radii);
            let outer = rrect4_outline_segs(e.rect, e.radii, segs);
            let mut inner: Vec<Pos2> = if inner_rect.width() > 0.0 && inner_rect.height() > 0.0 {
                rrect4_outline_segs(inner_rect, iradii, segs).into_iter().map(|p| p + off).collect()
            } else {
                vec![e.rect.center(); outer.len()]
            };
            for (q, p) in inner.iter_mut().zip(&outer) {
                if rrect_sdf(*q, e.rect, e.radii) > 0.0 {
                    *q = *p;
                }
            }
            ribbon(mesh, &outer, &inner, col, ppp);
        } else {
            // Opacity follows the normal distribution of the offset point's distance outside the
            // inner shape.
            let ext = 3.0 * sigma + off.length() + spread;
            let half = e.rect.width().min(e.rect.height()) / 2.0;
            let depth = ext.min(half - 0.01).max(0.0);
            let rings = (depth * ppp / 1.5).ceil().clamp(3.0, 16.0) as usize;
            let es: Vec<f32> = (0..=rings).map(|k| depth * k as f32 / rings as f32).collect();
            let segs = corner_segs(e.radii);
            let empty = inner_rect.width() <= 0.0 || inner_rect.height() <= 0.0;
            let cov: Box<dyn Fn(Pos2) -> f32> = if empty {
                Box::new(|_| 0.0)
            } else if circle {
                let lut = disc_lut(inner_rect.width() / 2.0, sigma.max(1e-4), e.rect.width() + off.length());
                let c = inner_rect.center() + off;
                Box::new(move |p: Pos2| lut((p - c).length()))
            } else {
                let f = blurred_rrect(inner_rect, iradii, sigma.max(1e-4));
                Box::new(move |p: Pos2| f(p - off))
            };
            let a_at = |p: Pos2| 1.0 - cov(p);
            let loops: Vec<Vec<Pos2>> =
                es.iter().map(|d| rrect4_outline_segs(e.rect.shrink(*d), grow(e.radii, -*d), segs)).collect();
            let h = feather_h(ppp);
            // The first loop is the element outline, so feather it.
            let outer_in = offset_outline(&loops[0], -h);
            let cols0: Vec<Color32> = loops[0].iter().map(|p| alpha(col, a_at(*p))).collect();
            feather_outline(mesh, &loops[0], &cols0, ppp);
            let mut prev = outer_in;
            for l in loops.iter().skip(1) {
                strip_fn(mesh, &prev, l, &|p| alpha(col, a_at(p)));
                prev = l.clone();
            }
            if ext >= half - 0.01 {
                // The blur reaches the middle of the element, so fill the rest.
                fan(mesh, &prev, &|p| alpha(col, a_at(p)));
            }
        }
    }
}

/// A strip between two closed loops of the same length, coloured by `f` at every vertex.
fn strip_fn(mesh: &mut Mesh, a: &[Pos2], b: &[Pos2], f: &dyn Fn(Pos2) -> Color32) {
    let n = a.len();
    if n < 3 || b.len() != n {
        return;
    }
    let base = mesh.vertices.len() as u32;
    for i in 0..n {
        mesh.colored_vertex(a[i], f(a[i]));
        mesh.colored_vertex(b[i], f(b[i]));
    }
    let n32 = n as u32;
    for i in 0..n32 {
        let j = (i + 1) % n32;
        let (a0, b0, a1, b1) = (base + 2 * i, base + 2 * i + 1, base + 2 * j, base + 2 * j + 1);
        mesh.add_triangle(a0, a1, b1);
        mesh.add_triangle(a0, b1, b0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blurred_disc_profile() {
        // Full strength deep inside a big disc, about half on the rim and none far outside.
        assert!((disc_coverage(100.0, 2.0, 0.0) - 1.0).abs() < 1e-3);
        assert!((disc_coverage(100.0, 2.0, 100.0) - 0.5).abs() < 0.02);
        assert!(disc_coverage(100.0, 2.0, 110.0) < 1e-3);
        // A small disc blurred hard never reaches full strength.
        assert!(disc_coverage(5.0, 5.0, 0.0) < 0.45);
    }
}
