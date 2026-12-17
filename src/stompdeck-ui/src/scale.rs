// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — UI scale
// Copyright (C) 2026 Micca Dev
//
// Picks the zoom factor of the whole UI, automatic or a manual step, capped so the layout still
// fits the window.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! egui already applies the Windows display scale. Auto zoom adds to it on large monitors run at a
//! low scale, such as 4K at 100 %, where the UI would otherwise be tiny. Every mode is capped so
//! the minimum layout still fits the window.

use eframe::egui::{Context, Vec2};

/// Smallest window size in points that the layout fits into.
pub const MIN_LAYOUT: Vec2 = Vec2::new(1100.0, 760.0);
/// Monitor height in points above which Auto enlarges the UI. A 4K monitor gets 100 % at 150 %
/// Windows scaling, about 120 % at 125 % and about 150 % at 100 %. Smaller monitors stay at 100 %.
const AUTO_REF_H: f32 = 1450.0;
/// Smallest UI scale.
pub const MIN_ZOOM: f32 = 0.6;
/// Largest UI scale.
pub const MAX_ZOOM: f32 = 2.5;
/// Manual zoom steps for the zoom keys.
pub const STEPS: [f32; 10] = [0.67, 0.75, 0.85, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5];

/// Window size in points at zoom 1, whatever the current zoom.
fn base_size(ctx: &Context) -> Vec2 {
    ctx.content_rect().size() * ctx.zoom_factor()
}

/// The zoom Auto picks before the fit cap. It is 1.0 except on large monitors at low display
/// scaling.
pub fn auto_zoom(ctx: &Context) -> f32 {
    let mon = ctx.input(|i| i.viewport().monitor_size);
    match mon {
        Some(m) if m.y > 0.0 => (m.y / AUTO_REF_H).clamp(1.0, 2.0),
        _ => 1.0,
    }
}

/// Largest zoom at which the minimum layout still fits the window.
pub fn fit_zoom(ctx: &Context) -> f32 {
    let b = base_size(ctx);
    (b.x / MIN_LAYOUT.x).min(b.y / MIN_LAYOUT.y)
}

/// The zoom to use for `setting`, snapped down to steps of 0.05 so resizing does not jitter.
pub fn effective(ctx: &Context, setting: Option<f32>) -> f32 {
    let want = setting.unwrap_or_else(|| auto_zoom(ctx));
    let z = want.min(fit_zoom(ctx)).clamp(MIN_ZOOM, MAX_ZOOM);
    (z * 20.0).floor() / 20.0
}

/// Applies the zoom for this frame. Call it before any panel is laid out.
pub fn apply(ctx: &Context, setting: Option<f32>) {
    let z = effective(ctx, setting);
    if (ctx.zoom_factor() - z).abs() > 0.004 {
        ctx.set_zoom_factor(z);
    }
}

/// The next manual step up or down from the current zoom.
pub fn step(current: f32, up: bool) -> f32 {
    if up {
        STEPS.iter().copied().find(|&s| s > current + 0.01).unwrap_or(MAX_ZOOM)
    } else {
        STEPS.iter().rev().copied().find(|&s| s < current - 0.01).unwrap_or(STEPS[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps() {
        assert_eq!(step(1.0, true), 1.1);
        assert_eq!(step(1.0, false), 0.85);
        assert_eq!(step(1.12, false), 1.1);
        assert_eq!(step(2.5, true), 2.5);
        assert_eq!(step(0.67, false), 0.67);
    }
}
