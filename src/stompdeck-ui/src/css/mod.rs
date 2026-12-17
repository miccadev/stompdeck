// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — CSS backgrounds and box shadows for the gear drawings
// Copyright (C) 2026 Micca Dev
//
// Parses CSS `background` and `box-shadow` strings and draws them as antialiased egui meshes,
// cached between frames. The gear drawings and the knobs are built from them.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Only the subset of CSS the gear drawings use is supported. A background is a comma-separated
//! stack of linear, radial and conic gradients, their repeating forms and plain colours, with the
//! first layer on top. A box shadow is outer or inset, with blur, spread and offset.
//!
//! An element is a rectangle in screen points with its own radius per corner. CSS pixel lengths
//! are multiplied by the gear scale `s`, and every colour passes through the gear's `tint`.

mod background;
mod cache;
mod parse;
mod shadow;

use crate::theme::Tint;
use eframe::egui::{Context, Mesh, Painter, Pos2, Shape, vec2};

use background::{Built, background_meshes};
pub use background::{Elem, background_mesh, clip_convex, over};
use cache::{cache_key, cached};
pub use parse::{Background, BoxShadow, Layer, parse_background, parse_box_shadow, resolve_stops};
pub use shadow::shadow_mesh;

/// `c` as a CSS colour, `#rrggbbaa` with straight alpha.
pub fn hex_color(c: eframe::egui::Color32) -> String {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
}

/// Draws a background with no shadows.
pub fn fill(painter: &Painter, e: &Elem, background: &str, tint: Tint) {
    element(painter, e, background, "", tint);
}

/// Parses a `box-shadow` list. An empty string means no shadow, and the first shadow is on top.
fn shadow_list(box_shadow: &str) -> Vec<BoxShadow> {
    let shadows =
        if box_shadow.is_empty() { Vec::new() } else { parse_box_shadow(box_shadow).unwrap_or_default() };
    debug_assert!(box_shadow.is_empty() || !shadows.is_empty(), "unsupported box-shadow: {box_shadow}");
    shadows
}

/// Parses a `background`. An empty string gives none, and so does an unsupported value, which
/// also trips a debug assertion.
fn background_of(background: &str) -> Option<Background> {
    if background.is_empty() {
        return None;
    }
    let bg = parse_background(background);
    debug_assert!(bg.is_some(), "unsupported background: {background}");
    bg
}

/// Draws an element with its outer shadows, background and inset shadows.
pub fn element(painter: &Painter, e: &Elem, background: &str, box_shadow: &str, tint: Tint) {
    let ppp = painter.pixels_per_point();
    cached(
        painter.ctx(),
        e,
        cache_key(e, background, box_shadow, tint, ppp),
        |out| build_element(painter.ctx(), e, background, box_shadow, tint, ppp, out),
        |m| {
            painter.add(Shape::mesh(m));
        },
    );
}

/// Builds the outer shadows, background and inset shadows of an element as separate meshes.
fn build_element(
    ctx: &Context,
    e: &Elem,
    background: &str,
    box_shadow: &str,
    tint: Tint,
    ppp: f32,
    out: &mut Built,
) {
    let shadows = shadow_list(box_shadow);
    let mut mesh = Mesh::default();
    for sh in shadows.iter().rev().filter(|s| !s.inset) {
        shadow_mesh(&mut mesh, e, sh, tint, ppp);
    }
    out.push(std::mem::take(&mut mesh));
    if let Some(bg) = background_of(background) {
        background_meshes(ctx, e, &bg, tint, ppp, out);
    }
    for sh in shadows.iter().rev().filter(|s| s.inset) {
        shadow_mesh(&mut mesh, e, sh, tint, ppp);
    }
    out.push(mesh);
}

/// Like [`element`], but appends to `mesh` so the caller can transform it, for example rotate it.
pub fn element_mesh(mesh: &mut Mesh, e: &Elem, background: &str, box_shadow: &str, tint: Tint, ppp: f32) {
    let shadows = shadow_list(box_shadow);
    for sh in shadows.iter().rev().filter(|s| !s.inset) {
        shadow_mesh(mesh, e, sh, tint, ppp);
    }
    if let Some(bg) = background_of(background) {
        mesh.append(background_mesh(e, &bg, tint, ppp));
    }
    for sh in shadows.iter().rev().filter(|s| s.inset) {
        shadow_mesh(mesh, e, sh, tint, ppp);
    }
}

/// Like [`element_mesh`], through the mesh cache.
pub fn element_mesh_cached(
    ctx: &Context,
    mesh: &mut Mesh,
    e: &Elem,
    background: &str,
    box_shadow: &str,
    tint: Tint,
    ppp: f32,
) {
    cached(
        ctx,
        e,
        cache_key(e, background, box_shadow, tint, ppp),
        |out| {
            let mut m = Mesh::default();
            element_mesh(&mut m, e, background, box_shadow, tint, ppp);
            out.push(m);
        },
        |m| mesh.append(m),
    );
}

/// Rotates `mesh` about `c` by `deg` degrees, clockwise on screen.
pub fn rotate_mesh(mesh: &mut Mesh, c: Pos2, deg: f32) {
    let (sn, cs) = deg.to_radians().sin_cos();
    for v in &mut mesh.vertices {
        let d = v.pos - c;
        v.pos = c + vec2(d.x * cs - d.y * sn, d.x * sn + d.y * cs);
    }
}
