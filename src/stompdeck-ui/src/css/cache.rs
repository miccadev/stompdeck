// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — mesh cache for the gear drawings
// Copyright (C) 2026 Micca Dev
//
// Keeps built element meshes between frames, keyed by everything they depend on, and moves them
// into place when drawn.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::hash::{Hash, Hasher};

use eframe::egui::{Context, Id, Mesh};

use super::background::{Built, Elem};
use crate::theme::Tint;

// ------------------------------------------------------------------- mesh cache

/// Built element meshes, stored relative to the element's top-left corner. Only knob pointers and
/// arcs are rebuilt every frame.
#[derive(Default)]
struct MeshCache {
    map: std::collections::HashMap<u64, (Built, u64)>,
    swept: u64,
}

/// Entries unused for this many passes are dropped.
const CACHE_KEEP_PASSES: u64 = 600;

/// Hashes everything an element's meshes depend on. Moving an element does not change its meshes,
/// except for the sub-pixel phase of its position, because dot tiles snap to pixels.
pub(super) fn cache_key(e: &Elem, background: &str, box_shadow: &str, tint: Tint, ppp: f32) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    background.hash(&mut h);
    box_shadow.hash(&mut h);
    let size = e.rect.size();
    (size.x.to_bits(), size.y.to_bits(), e.s.to_bits(), ppp.to_bits()).hash(&mut h);
    e.radii.map(f32::to_bits).hash(&mut h);
    (tint as usize).hash(&mut h);
    let phase = |v: f32| ((v * ppp).rem_euclid(1.0) * 64.0).round() as u32 % 64;
    (phase(e.rect.min.x), phase(e.rect.min.y)).hash(&mut h);
    h.finish()
}

/// Hands each mesh stored under `key` to `emit`, moved to `e`'s position. Missing meshes are
/// built and stored first.
pub(super) fn cached(
    ctx: &Context,
    e: &Elem,
    key: u64,
    build: impl FnOnce(&mut Built),
    mut emit: impl FnMut(Mesh),
) {
    use std::sync::{Arc, Mutex};
    let origin = e.rect.min.to_vec2();
    let pass = ctx.cumulative_pass_nr();
    let cache = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Arc<Mutex<MeshCache>>>(Id::unique("css-mesh-cache")).clone()
    });
    let mut cache = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if pass >= cache.swept + CACHE_KEEP_PASSES {
        cache.map.retain(|_, (_, used)| *used + CACHE_KEEP_PASSES > pass);
        cache.swept = pass;
    }
    let entry = cache.map.entry(key).or_insert_with(|| {
        let mut out = Built::default();
        build(&mut out);
        for m in &mut out.meshes {
            m.translate(-origin);
        }
        (out, pass)
    });
    entry.1 = pass;
    for m in &entry.0.meshes {
        let mut m = m.clone();
        m.translate(origin);
        emit(m);
    }
}
