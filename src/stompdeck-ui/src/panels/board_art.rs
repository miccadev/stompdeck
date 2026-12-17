// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — slot drawings shared by the pedalboard, amp stage and editor
// Copyright (C) 2026 Micca Dev
//
// Decides how a chain slot is drawn, builds its gear knobs and finds the on/off controls of a
// drawn pedal for hit-testing. Models without a finish of their own get a made-up one.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use eframe::egui::{Color32, Pos2, Rect, Vec2, pos2};
use stompdeck_core::model::{ChainSlot, ModelDef};

use super::editor::{knob_params, param_raw};
use crate::app::EditorApp;
use crate::gear::{self, EffectFinish, GearKnob};
use crate::theme::{self, p};

/// A click this close to the small LED still counts as a click on it.
const LED_SLOP: f32 = 8.0;

/// The on/off controls of a drawn pedal, for hit-testing.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PedalSwitch {
    /// The status LED.
    pub led: Rect,
    /// Centre and radius of the footswitch, which on a wah is the toe button.
    pub foot: (Pos2, f32),
}

impl PedalSwitch {
    /// The controls of pedal `f` drawn at `top_left` with `scale`.
    pub fn of(top_left: Pos2, scale: f32, f: &EffectFinish) -> Self {
        let hits = gear::pedal::layout_pedal(top_left, scale, f, 0);
        Self {
            led: Rect::from_center_size(hits.led.0, Vec2::splat(hits.led.1.max(6.0))),
            foot: (hits.footswitch.0, hits.footswitch.1 / 2.0),
        }
    }

    /// True if `pos` is on the footswitch, or on or right beside the LED.
    pub fn contains(&self, pos: Pos2) -> bool {
        self.led.expand(LED_SLOP).contains(pos) || pos.distance(self.foot.0) <= self.foot.1
    }

    /// The footswitch's bounding square.
    pub fn foot_rect(&self) -> Rect {
        Rect::from_center_size(self.foot.0, Vec2::splat(self.foot.1 * 2.0))
    }
}

/// Snaps `p` to whole physical pixels, so cached gear meshes are reused from frame to frame.
/// `ppp` is pixels per point.
pub(crate) fn snap_to_pixels(p: Pos2, ppp: f32) -> Pos2 {
    pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp)
}

/// A made-up finish for models missing from `assets/gear/effects.json`.
pub fn fallback_finish(block: &str, name: &str, controls: usize) -> EffectFinish {
    let hue = p().family(block);
    let c2 = theme::mix(hue, Color32::BLACK, 0.55);
    let hexs = |c: Color32| format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b());
    let luma = 0.2126 * hue.r() as f32 + 0.7152 * hue.g() as f32 + 0.0722 * hue.b() as f32;
    EffectFinish {
        name: name.to_owned(),
        wire: String::new(),
        sub: None,
        tag: theme::family_label(block).to_uppercase(),
        c1: hexs(hue),
        c2: hexs(c2),
        ink: if luma > 150.0 { "#14161A".into() } else { "#FFF4E8".into() },
        motif: "none".into(),
        kstyle: "jewel".into(),
        shape: if matches!(block, "wah" | "volume") {
            "treadle".into()
        } else if controls >= 6 {
            "wide".into()
        } else {
            "std".into()
        },
        ..Default::default()
    }
}

/// What a chain slot looks like on the pedalboard.
#[derive(Clone)]
pub enum SlotArt {
    /// An effect pedal with its finish. The finish is boxed because it is much larger than the
    /// amp variant.
    Pedal(Box<EffectFinish>),
    /// The amp, drawn on the amp stage and as a marker on the pedalboard.
    Amp,
}

impl EditorApp {
    /// The gear knobs for a slot's knob parameters, keyed by address. `preset_key_badges` pairs
    /// each controller badge with the parameter whose knob shows it.
    pub fn gear_knobs(
        &self,
        preset_key_badges: &[(&'static str, String)],
        slot: &ChainSlot,
        model: Option<&ModelDef>,
    ) -> Vec<(String, GearKnob)> {
        let Some(model) = model else {
            return Vec::new();
        };
        knob_params(model)
            .map(|d| {
                let raw = param_raw(slot, d);
                let span = (d.raw_max - d.raw_min).max(1) as f32;
                let n_enum = self.catalog.as_ref().and_then(|c| c.enum_labels(d)).map_or(0, <[String]>::len);
                let badge = preset_key_badges
                    .iter()
                    .find(|(_, param)| *param == d.address)
                    .map(|(b, _)| (*b).to_owned())
                    .unwrap_or_default();
                (
                    d.address.clone(),
                    GearKnob {
                        label: crate::labels::short(&d.address),
                        v: (raw - d.raw_min) as f32 / span,
                        detent: crate::fmt::is_bipolar(d),
                        ticks: if n_enum > 5 { n_enum } else { 0 },
                        badge,
                        ..Default::default()
                    },
                )
            })
            .collect()
    }

    /// How `slot` is drawn, as the amp, its own pedal finish or a made-up one.
    pub fn slot_art(&self, slot: &ChainSlot) -> SlotArt {
        let block = self.block_name(slot);
        let wire = slot.wire_name.clone().unwrap_or_default();
        if block == "amp" {
            return SlotArt::Amp;
        }
        match gear::effect_by_wire(&wire) {
            Some(f) => SlotArt::Pedal(Box::new(f.clone())),
            None => {
                let n = self.model_of(slot).map_or(slot.params.len(), |(_, m)| {
                    m.params.iter().filter(|p| p.address != "ENABLE").count()
                });
                SlotArt::Pedal(Box::new(fallback_finish(&block, &self.model_name(slot), n)))
            }
        }
    }
}
