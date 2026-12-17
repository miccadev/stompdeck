// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — product details and brand artwork
// Copyright (C) 2026 Micca Dev
//
// Product name, version and contact details, plus the app mark, the two-tone name, the warm
// background glow and the splash waves that both programs draw.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Product details and the brand artwork shared by the editor and its installer.

use egui::epaint::CubicBezierShape;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, pos2};

use crate::theme::{self, p};
use crate::{icon, paint};

/// The product name shown to users.
pub const APP_NAME: &str = "Stompdeck Editor";
/// One-line description for the splash screen, the installer and the shortcut tooltip.
pub const TAGLINE: &str = "Preset librarian & editor for DigiTech RP360 / RP360 XP";
/// The version shared by every crate in the workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The source repository, from the workspace `repository` key.
pub const REPO_URL: &str = env!("CARGO_PKG_REPOSITORY");
/// Set when the repository is not published, so the update check sends no request.
pub const REPO_IS_PLACEHOLDER: bool = false;
/// The author, also shown as the publisher in the Windows uninstall entry.
pub const AUTHOR: &str = "Micca Dev";
pub const AUTHOR_URL: &str = "https://github.com/miccadev";
/// Contact address for questions and reports.
pub const CONTACT_EMAIL: &str = "developer@micca.dev";

/// The warm glow at the bottom of the splash and installer backgrounds.
const EMBER: Color32 = Color32::from_rgb(0x2A, 0x14, 0x08);

/// Draws the app mark, a wave on an accent-coloured square, scaled from its 28-unit grid to fit `r`.
pub fn paint_app_mark(pt: &Painter, r: Rect) {
    let t = p();
    let s = r.width() / 28.0;
    pt.rect_filled(r, 8.0 * s, t.accent);
    // Round caps at both ends of the wave.
    let lines = icon::parse_path("M5 15c2.5 0 2.5-6 5-6s2.5 10 5 10 2.5-10 5-10 1.5 6 3 6");
    for (pts, _) in lines {
        let pts: Vec<_> = pts.iter().map(|q| r.min + q.to_vec2() * s).collect();
        if let (Some(a), Some(b)) = (pts.first().copied(), pts.last().copied()) {
            paint::polyline(pt, pts, 2.4 * s, t.bg0);
            pt.circle_filled(a, 1.2 * s, t.bg0);
            pt.circle_filled(b, 1.2 * s, t.bg0);
        }
    }
}

/// Lays out the product name with the first word bold and the rest lighter. `letter_spacing` is
/// in points.
pub fn app_name_job(size: f32, letter_spacing: f32) -> LayoutJob {
    let t = p();
    let (first, rest) = APP_NAME.split_once(' ').unwrap_or((APP_NAME, ""));
    let fmt = |font: FontId, color| TextFormat {
        font_id: font,
        color,
        extra_letter_spacing: letter_spacing,
        ..Default::default()
    };
    let mut job = LayoutJob::default();
    job.append(&format!("{first} "), 0.0, fmt(theme::display(700, size), t.hi));
    job.append(rest, 0.0, fmt(theme::display(500, size), t.mid));
    job
}

/// Position and size of the background glow, as fractions of the window.
#[derive(Debug, Clone, Copy)]
pub struct Ember {
    /// Height of the centre. 1.0 is the bottom edge.
    pub centre_y: f32,
    /// Horizontal radius, relative to the window width.
    pub rx: f32,
    /// Vertical radius, relative to the window height.
    pub ry: f32,
}

/// Fills the window with the ember glow. The mesh follows the rounded corners so the glow does not
/// leak past them.
pub fn ember_background(pt: &Painter, r: Rect, radius: f32, e: Ember) {
    let t = p();
    let (w, h) = (r.width(), r.height());
    let centre = pos2(r.center().x, r.top() + e.centre_y * h);
    let (rx, ry) = (e.rx * w, e.ry * h);
    let colour = |at: Pos2| {
        let d = (((at.x - centre.x) / rx).powi(2) + ((at.y - centre.y) / ry).powi(2)).sqrt();
        theme::mix(EMBER, t.bg0, (d / 0.7).clamp(0.0, 1.0))
    };
    let inset = |y: f32| {
        let dy = if y < r.top() + radius {
            r.top() + radius - y
        } else if y > r.bottom() - radius {
            y - (r.bottom() - radius)
        } else {
            0.0
        };
        radius - (radius * radius - dy * dy).max(0.0).sqrt()
    };
    // Fine rows in the corners, coarse in between.
    let corner_rows = radius.ceil() as usize;
    let mut ys: Vec<f32> = (0..=corner_rows).map(|i| r.top() + (i as f32).min(radius)).collect();
    let mid = h - 2.0 * radius;
    let steps = (mid / 10.0).ceil() as usize;
    ys.extend((1..steps).map(|i| r.top() + radius + i as f32 * mid / steps as f32));
    ys.extend((0..=corner_rows).map(|i| r.bottom() - radius + (i as f32).min(radius)));
    let cols = 48;
    let mut mesh = Mesh::default();
    for (row, &y) in ys.iter().enumerate() {
        let (x0, x1) = (r.left() + inset(y), r.right() - inset(y));
        for c in 0..=cols {
            let at = pos2(x0 + (x1 - x0) * c as f32 / cols as f32, y);
            mesh.colored_vertex(at, colour(at));
        }
        if row > 0 {
            let (a, b) = (((row - 1) * (cols + 1)) as u32, (row * (cols + 1)) as u32);
            for c in 0..cols as u32 {
                mesh.add_triangle(a + c, a + c + 1, b + c);
                mesh.add_triangle(a + c + 1, b + c + 1, b + c);
            }
        }
    }
    pt.add(Shape::mesh(mesh));
}

/// Opacity of each wave line, from 0 to 1.
#[derive(Debug, Clone, Copy)]
pub struct WaveStyle {
    /// The wide cyan halo.
    pub halo: f32,
    /// The cyan line.
    pub cyan: f32,
    /// The orange line.
    pub orange: f32,
}

/// Draws the two splash waves. They are defined on a 600-unit wide grid, and `at` maps each point
/// onto the screen.
pub fn waves(pt: &Painter, at: impl Fn(f32, f32) -> Pos2, style: WaveStyle) {
    let t = p();
    // Each segment's first control point mirrors the previous segment's second one, so the curve
    // is smooth at the joins.
    let cyan = [
        [at(-10.0, 300.0), at(90.0, 300.0), at(110.0, 230.0), at(170.0, 230.0)],
        [at(170.0, 230.0), at(230.0, 230.0), at(250.0, 330.0), at(320.0, 330.0)],
        [at(320.0, 330.0), at(390.0, 330.0), at(420.0, 200.0), at(470.0, 200.0)],
        [at(470.0, 200.0), at(520.0, 200.0), at(560.0, 280.0), at(620.0, 280.0)],
    ];
    let orange = [
        [at(-10.0, 318.0), at(100.0, 318.0), at(120.0, 270.0), at(180.0, 270.0)],
        [at(180.0, 270.0), at(240.0, 270.0), at(260.0, 352.0), at(330.0, 352.0)],
        [at(330.0, 352.0), at(400.0, 352.0), at(430.0, 250.0), at(480.0, 250.0)],
        [at(480.0, 250.0), at(530.0, 250.0), at(560.0, 300.0), at(620.0, 300.0)],
    ];
    let path = |segs: &[[Pos2; 4]], width: f32, color: Color32| {
        let mut pts: Vec<Pos2> = Vec::new();
        for seg in segs {
            let curve = CubicBezierShape::from_points_stroke(*seg, false, Color32::TRANSPARENT, Stroke::NONE);
            let flat = curve.flatten(Some(0.1));
            pts.extend(if pts.is_empty() { &flat[..] } else { &flat[1..] });
        }
        pt.add(Shape::line(pts, Stroke::new(width, color)));
    };
    path(&cyan, 12.0, t.signal.gamma_multiply(style.halo));
    path(&cyan, 3.0, t.signal.gamma_multiply(style.cyan));
    path(&orange, 2.0, t.accent.gamma_multiply(style.orange));
}
