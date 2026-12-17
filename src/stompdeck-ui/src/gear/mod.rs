// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — gear drawings, model finishes and sizes
// Copyright (C) 2026 Micca Dev
//
// Draws the effect pedals, amp heads and cabinets seen on the pedalboard, in the editor and in
// the pickers. This module loads each model's finish from the compiled-in `assets/gear` files
// and holds the shared sizes. The submodules do the painting.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Painters keep no state. Each takes a painter, a top-left position, a scale and the model, and
//! returns where its controls landed. The `layout_*` functions give the same geometry without
//! painting, so the caller can run `ui.interact` on the knobs first and paint the new states.

use std::sync::OnceLock;

use eframe::egui::{Pos2, Rect, Vec2, vec2};
use serde::{Deserialize, Deserializer};

use crate::widgets::knob::{KnobLook, KnobState};

pub mod amp;
pub mod cab;
pub mod compat;
pub mod parts;
pub mod pedal;
pub mod tables;

const EFFECTS_JSON: &str = include_str!("../../../../assets/gear/effects.json");
const AMPS_JSON: &str = include_str!("../../../../assets/gear/amps.json");
const CABS_JSON: &str = include_str!("../../../../assets/gear/cabs.json");

/// Reads `null` as `T::default()`. Add `#[serde(default)]` for a missing key.
fn null_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

fn default_finish() -> String {
    "gloss".into()
}

/// One printed control of a pedal model, from `knobs` in effects.json.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct EffectKnob {
    /// Short printed label of at most 9 characters.
    pub label: String,
    /// The unit's default value, scaled from 0 to 1.
    #[serde(default)]
    pub v: f32,
}

/// How one effect model's pedal looks, from an entry of effects.json.
#[derive(Debug, Clone, Deserialize)]
pub struct EffectFinish {
    /// Model name printed on the pedal.
    pub name: String,
    /// The unit's name for the model, such as `dly.TAPE`.
    pub wire: String,
    /// Picker group within the block, such as `Chorus` or `Flanger`.
    #[serde(default)]
    pub sub: Option<String>,
    /// Small type label at the top.
    pub tag: String,
    /// Top colour of the enclosure gradient.
    pub c1: String,
    /// Bottom colour of the enclosure gradient.
    pub c2: String,
    /// Colour of the printing.
    pub ink: String,
    /// Graphic behind the name, such as `waves` or `flame`, or `none`.
    pub motif: String,
    /// Knob style, such as `jewel` or `chrome`.
    pub kstyle: String,
    /// Enclosure shape, `std`, `wide` or `treadle`.
    pub shape: String,
    /// Surface overlay, one of `gloss`, `sparkle`, `hammer`, `brushed` and `matte`. Any other
    /// value means none. A missing key means `gloss`.
    #[serde(default = "default_finish", deserialize_with = "null_default")]
    pub finish: String,
    /// Colour of the stripe framing the name. Empty means no stripe.
    #[serde(default, deserialize_with = "null_default")]
    pub stripe: String,
    /// Labels and default values, in the unit's parameter order.
    #[serde(default, deserialize_with = "null_default")]
    pub knobs: Vec<EffectKnob>,
}

/// A plain glossy pedal with jewel knobs and no motif. Set the known fields and fill the rest
/// with `..Default::default()`.
impl Default for EffectFinish {
    fn default() -> Self {
        Self {
            name: String::new(),
            wire: String::new(),
            sub: None,
            tag: String::new(),
            c1: "#6A8AB0".into(),
            c2: "#2C3F57".into(),
            ink: "#FFF4E8".into(),
            motif: "none".into(),
            kstyle: "jewel".into(),
            shape: "std".into(),
            finish: default_finish(),
            stripe: String::new(),
            knobs: Vec::new(),
        }
    }
}

/// How one amp model's head looks, from an entry of amps.json. The era supplies the defaults.
#[derive(Debug, Clone, Deserialize)]
pub struct AmpFinish {
    /// Model name on the head.
    pub name: String,
    /// The unit's name for the model, such as `amp.AC30 TB`.
    pub wire: String,
    /// Family of looks, such as `chime`, `plexi` or `tweed`.
    pub era: String,
    /// Overrides the piping colour.
    #[serde(default)]
    pub pipe: Option<String>,
    /// Overrides the control plate with a CSS `linear-gradient(180deg, ...)`.
    #[serde(default)]
    pub plate: Option<String>,
    /// Overrides the plate's label colour, which also decides between light and dark knob tracks.
    #[serde(default)]
    pub ink: Option<String>,
}

/// How one cabinet looks, from an entry of cabs.json.
#[derive(Debug, Clone, Deserialize)]
pub struct CabFinish {
    /// Value of the CABINET parameter.
    pub index: i64,
    /// Speaker layout such as `1x12` or `4x12`, or `digi` or `direct`.
    pub cfg: String,
    /// Frame finish.
    pub finish: String,
    /// Grille cloth.
    pub grille: String,
}

#[derive(Deserialize)]
struct List<T> {
    models: Vec<T>,
}

/// Finishes of every effect model from effects.json, parsed on first use.
pub fn effects() -> &'static [EffectFinish] {
    static V: OnceLock<Vec<EffectFinish>> = OnceLock::new();
    V.get_or_init(|| {
        serde_json::from_str::<List<EffectFinish>>(EFFECTS_JSON)
            .expect("assets/gear/effects.json is not valid")
            .models
    })
}

/// Finishes of every amp model from amps.json, parsed on first use.
pub fn amps() -> &'static [AmpFinish] {
    static V: OnceLock<Vec<AmpFinish>> = OnceLock::new();
    V.get_or_init(|| {
        serde_json::from_str::<List<AmpFinish>>(AMPS_JSON).expect("assets/gear/amps.json is not valid").models
    })
}

/// Finishes of every cabinet from cabs.json, parsed on first use.
pub fn cabs() -> &'static [CabFinish] {
    static V: OnceLock<Vec<CabFinish>> = OnceLock::new();
    V.get_or_init(|| {
        serde_json::from_str::<List<CabFinish>>(CABS_JSON).expect("assets/gear/cabs.json is not valid").models
    })
}

/// Finish of an effect model by its name on the unit.
pub fn effect_by_wire(wire: &str) -> Option<&'static EffectFinish> {
    effects().iter().find(|e| e.wire == wire)
}

/// Finish of an amp model by its name on the unit.
pub fn amp_by_wire(wire: &str) -> Option<&'static AmpFinish> {
    amps().iter().find(|a| a.wire == wire)
}

/// Finish of a cabinet by its CABINET value.
pub fn cab_by_index(index: i64) -> Option<&'static CabFinish> {
    cabs().iter().find(|c| c.index == index)
}

/// Pedal enclosure shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PedalShape {
    Std,
    Wide,
    Treadle,
}

impl PedalShape {
    /// Reads the shape key. Anything but `wide` and `treadle` is standard.
    pub fn parse(s: &str) -> Self {
        match s {
            "wide" => Self::Wide,
            "treadle" => Self::Treadle,
            _ => Self::Std,
        }
    }
    /// Size at scale 1.
    pub fn base(self) -> Vec2 {
        match self {
            Self::Std => vec2(220.0, 360.0),
            Self::Wide => vec2(300.0, 360.0),
            Self::Treadle => vec2(150.0, 360.0),
        }
    }
}

/// Size of an amp head at scale 1, handle included.
pub const AMP_BASE: Vec2 = Vec2 { x: 572.0, y: 194.0 };
/// Width and height of a cabinet at scale 1.
pub const CAB_BASE: f32 = 176.0;
/// Height of the amp head's body at scale 1, without the handle.
pub const AMP_BODY_H: f32 = 184.0;

/// Scale for a cabinet shown beside an amp at `amp_scale`. The cabinet is as tall as the amp body
/// without its handle, so their bottoms line up.
pub fn cab_scale_for_amp(amp_scale: f32) -> f32 {
    AMP_BODY_H * amp_scale / CAB_BASE
}

/// Knobs of a pedal model at the unit's default values, for the pickers and the catalogue.
/// Treadles draw no knobs, and their gauge shows the first knob's value.
pub fn finish_knobs(f: &EffectFinish) -> Vec<GearKnob> {
    f.knobs
        .iter()
        .map(|k| GearKnob { label: k.label.clone(), v: k.v.clamp(0.0, 1.0), ..Default::default() })
        .collect()
}

/// One control drawn on a piece of gear.
#[derive(Debug, Clone, Default)]
pub struct GearKnob {
    /// Short label of at most 9 characters, drawn in capitals.
    pub label: String,
    /// Value scaled from 0 to 1.
    pub v: f32,
    /// A centred control whose arc starts at 12 o'clock.
    pub detent: bool,
    /// Tick count for a rotary selector, or 0 for a plain knob.
    pub ticks: usize,
    /// Name of the controller assigned to it, such as "EXP" or "LFO". Empty means none.
    pub badge: String,
    pub state: KnobState,
    /// Draws the keyboard focus ring.
    pub focused: bool,
}

impl GearKnob {
    /// The finish's base look with this knob's own state applied.
    pub fn look(&self, base: &KnobLook) -> KnobLook {
        KnobLook {
            state: self.state,
            detent: self.detent,
            badge: self.badge.clone(),
            ticks: self.ticks,
            focused: self.focused,
            ..base.clone()
        }
    }
}

/// Where the parts of a painted pedal landed on screen.
#[derive(Debug, Clone)]
pub struct PedalHits {
    pub rect: Rect,
    /// Centre and diameter of each knob, in the order of the `knobs` slice.
    pub knobs: Vec<(Pos2, f32)>,
    /// Centre and diameter of the LED.
    pub led: (Pos2, f32),
    /// Centre and diameter of the footswitch.
    pub footswitch: (Pos2, f32),
}

/// Where the parts of a painted amp head landed on screen.
#[derive(Debug, Clone)]
pub struct AmpHits {
    /// Centre and diameter of each knob, in the order of the `knobs` slice.
    pub knobs: Vec<(Pos2, f32)>,
    /// Centre and diameter of the pilot jewel, which serves as the on LED.
    pub pilot: (Pos2, f32),
}

/// Painted size of a pedal at `scale`.
pub fn pedal_size(f: &EffectFinish, scale: f32) -> Vec2 {
    PedalShape::parse(&f.shape).base() * scale
}

/// Painted size of an amp head at `scale`.
pub fn amp_size(scale: f32) -> Vec2 {
    AMP_BASE * scale
}

/// Painted size of a cabinet at `scale`.
pub fn cab_size(scale: f32) -> Vec2 {
    Vec2::splat(CAB_BASE * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn height_rule() {
        assert!((cab_scale_for_amp(0.92) - 0.962).abs() < 0.001);
        assert!((cab_scale_for_amp(0.66) - 0.69).abs() < 0.001);
        assert!((cab_scale_for_amp(0.55) - 0.575).abs() < 0.001);
        // The cabinet is as tall as the amp body.
        let s = 0.92;
        assert!((cab_size(cab_scale_for_amp(s)).y - AMP_BODY_H * s).abs() < 1e-3);
    }

    #[test]
    fn every_amp_plate_and_ink_parses() {
        let mut n = 0;
        for a in amps() {
            if let Some(p) = &a.plate {
                assert!(crate::css::parse_background(p).is_some(), "{}: plate {p:?}", a.name);
                n += 1;
            }
            for c in [&a.ink, &a.pipe].into_iter().flatten() {
                assert!(crate::theme::parse_color(c).is_some(), "{}: {c:?}", a.name);
            }
        }
        assert!(n >= 20, "expected per-model plates in amps.json, got {n}");
    }

    #[test]
    fn every_effect_finish_parses() {
        assert_eq!(effects().len(), 85);
        for e in effects() {
            assert!(
                matches!(e.finish.as_str(), "gloss" | "sparkle" | "hammer" | "brushed" | "matte"),
                "{}: finish {:?}",
                e.name,
                e.finish
            );
            assert!(
                e.stripe.is_empty() || crate::theme::parse_color(&e.stripe).is_some(),
                "{}: stripe",
                e.name
            );
            for c in [&e.c1, &e.c2, &e.ink] {
                assert!(crate::theme::parse_color(c).is_some(), "{}: {c:?}", e.name);
            }
            let k = finish_knobs(e);
            assert_eq!(k.len(), e.knobs.len());
            assert!(k.iter().all(|k| !k.label.is_empty() && (0.0..=1.0).contains(&k.v)), "{}", e.name);
        }
        // Entries without finish, stripe or knobs still parse, with a gloss finish.
        let old: EffectFinish = serde_json::from_str(
            r##"{"name":"X","wire":"x.X","block":"delay","tag":"DELAY","c1":"#111111","c2":"#222222",
                "ink":"#FFFFFF","motif":"none","kstyle":"jewel","shape":"std","controls":2}"##,
        )
        .unwrap();
        assert_eq!(old.finish, "gloss");
        assert!(old.stripe.is_empty() && old.knobs.is_empty());
        let nulls: EffectFinish = serde_json::from_str(
            r##"{"name":"X","wire":"x.X","block":"delay","tag":"DELAY","c1":"#111111","c2":"#222222",
                "ink":"#FFFFFF","motif":"none","kstyle":"jewel","shape":"std","controls":2,
                "finish":null,"stripe":null,"knobs":null}"##,
        )
        .unwrap();
        assert!(nulls.finish.is_empty() && nulls.stripe.is_empty());
    }

    #[test]
    fn cabs_parse() {
        assert_eq!(cabs().len(), 27);
        assert!(cabs().iter().enumerate().all(|(i, c)| c.index == i as i64 && !c.cfg.is_empty()));
    }
}

/// Paints and tessellates every model, on and off, small and large, at two display scales. Nothing
/// may panic and the geometry must make sense.
#[cfg(test)]
mod paint_smoke {
    use super::*;
    use eframe::egui::{self, RawInput, pos2};

    #[test]
    fn every_model_paints() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        for ppp in [1.0, 2.0] {
            ctx.set_pixels_per_point(ppp);
            let mut out = ctx.run_ui(RawInput::default(), |ui| {
                let pt = ui.painter();
                for (on, scale) in [(true, 0.262), (false, 0.44), (true, 0.85)] {
                    for e in effects() {
                        let knobs = finish_knobs(e);
                        let h = pedal::paint_pedal_opts(pt, pos2(10.0, 10.0), scale, e, &knobs, on, true);
                        let n =
                            if PedalShape::parse(&e.shape) == PedalShape::Treadle { 0 } else { knobs.len() };
                        assert_eq!(h.knobs.len(), n, "{}", e.name);
                        assert!(h.knobs.iter().all(|(c, _)| h.rect.contains(*c)), "{}", e.name);
                    }
                    for a in amps() {
                        let knobs = vec![GearKnob { label: "Gain".into(), v: 0.4, ..Default::default() }; 5];
                        let h = amp::paint_amp(pt, pos2(10.0, 10.0), scale, a, &knobs, on);
                        assert_eq!(h.knobs.len(), 5);
                    }
                    for c in cabs().iter().map(Some).chain([None]) {
                        let r = cab::paint_cab(pt, pos2(10.0, 10.0), scale, c, on);
                        assert_eq!(r.size(), cab_size(scale));
                        cab::paint_cab_opts(pt, pos2(10.0, 10.0), scale, c, on, false);
                    }
                }
            });
            out.textures_delta.clear(); // no renderer to upload to
            let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
            assert!(!prims.is_empty());
        }
    }
}
