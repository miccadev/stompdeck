// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — effect catalogue and preset model
// Copyright (C) 2026 Micca Dev
//
// The effect catalogue, which lists every block, model and parameter with its range and display
// rule, and a lossless wrapper around the preset JSON the unit sends.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The effect catalogue and the preset model.
//!
//! * [`Catalog`] parses the device catalogue in `assets/catalog/device-catalog.json`, which is
//!   compiled into the program. Unknown fields are kept in `extra`, and no effect data is
//!   hard-coded here.
//! * [`DevicePreset`] wraps the preset JSON exactly as the unit sends it. The JSON stays the
//!   source of truth, so a round trip is lossless down to the key order.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The shipped device catalogue, compiled in so the app needs no data files next to the exe.
/// [`Catalog::shipped`] parses it.
pub const CATALOG_JSON: &str = include_str!("../../../assets/catalog/device-catalog.json");
/// Number of user presets on the unit, `banks/user/0` to `banks/user/98`.
pub const USER_PRESET_COUNT: u16 = 99;
/// Number of factory presets on the unit, `banks/factory/0` to `banks/factory/98`.
pub const FACTORY_PRESET_COUNT: u16 = 99;

type Extra = BTreeMap<String, Value>;

// ---------------------------------------------------------------------------
// Catalogue
// ---------------------------------------------------------------------------

/// One parameter of a model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamDef {
    /// Wire parameter key, such as `PREDELAY`.
    pub address: String,
    /// The model's default raw value, if known.
    #[serde(default)]
    pub default: Option<i64>,
    /// Lowest raw value.
    pub raw_min: i64,
    /// Highest raw value.
    pub raw_max: i64,
    /// Unit shown after the number, such as `dB` or `ms`.
    #[serde(default)]
    pub units: Option<String>,
    /// Name of an entry in [`Catalog::enums`]. Its labels start at `raw_min`.
    #[serde(default, rename = "enum")]
    pub enum_ref: Option<String>,
    /// How a raw value is shown. `None` shows the integer with `units`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<ValueFormat>,
    /// The raw range and default were confirmed on the unit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub measured: bool,
    /// Listed for the model, but the unit has no such key, like `CABINET` on the acoustic amps.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_on_unit: bool,
    /// For frequency knobs, the frequency in Hz of each raw step. See [`ParamDef::frequency_hz`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hz_table: Option<Vec<u32>>,
    /// Fields this version does not know, kept as they are.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Display rule of a parameter, the catalogue's `format` object tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ValueFormat {
    /// `raw × scale + offset`, shown with `decimals` places and the `unit` suffix.
    Linear {
        /// Factor, 1 by default.
        #[serde(default = "one")]
        scale: f64,
        /// Added after scaling.
        #[serde(default)]
        offset: f64,
        /// Places after the decimal point.
        #[serde(default)]
        decimals: usize,
        /// Suffix after the number.
        #[serde(default)]
        unit: String,
        /// The knob has a centre detent and its arc starts at 12 o'clock.
        #[serde(default)]
        bipolar: bool,
    },
    /// The amp's cabinet index. The names come from the cabinet block.
    Cabinet,
    /// Values below `hold_at` show as plain numbers. The value `hold_at` itself holds the repeats.
    Hold { hold_at: i64 },
    /// Left, centre or right around `center`.
    Pan { center: i64 },
}

fn one() -> f64 {
    1.0
}

impl ParamDef {
    /// `v` clamped to the raw range.
    pub fn clamp(&self, v: i64) -> i64 {
        v.clamp(self.raw_min, self.raw_max.max(self.raw_min))
    }

    /// The Hz table, but only if it has an entry for every raw value. A partial table gives
    /// `None`, so the raw step is shown instead of a guessed frequency.
    pub fn frequency_table(&self) -> Option<&[u32]> {
        let t = self.hz_table.as_deref()?;
        let span = self.raw_max.checked_sub(self.raw_min).and_then(|d| d.checked_add(1));
        (i64::try_from(t.len()).ok() == span).then_some(t)
    }

    /// Frequency in Hz of a raw value, from a complete [`ParamDef::frequency_table`].
    pub fn frequency_hz(&self, raw: i64) -> Option<u32> {
        self.frequency_table()?.get(self.index(raw)?).copied()
    }

    /// Offset of a raw value from `raw_min`. `None` below it or if it does not fit.
    fn index(&self, raw: i64) -> Option<usize> {
        usize::try_from(raw.checked_sub(self.raw_min)?).ok()
    }
}

/// Formats a frequency the way the unit's display does, such as "60 Hz", "1.06 kHz" or "4 kHz".
pub fn format_hz(hz: u32) -> String {
    if hz < 1000 {
        return format!("{hz} Hz");
    }
    let khz = format!("{:.2}", f64::from(hz) / 1000.0);
    format!("{} kHz", khz.trim_end_matches('0').trim_end_matches('.'))
}

/// One model of a block, such as an amp, a reverb type or a cabinet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelDef {
    /// Name shown in the editor.
    pub display_name: String,
    /// Name on the unit's display, such as `LEX HALL`.
    #[serde(default)]
    pub device_address: Option<String>,
    /// Name as it appears in preset JSON, such as `rvb.LEX HALL`. Cabinets have none.
    #[serde(default)]
    pub wire_name: Option<String>,
    /// For a cabinet, the value stored in the amp's `CABINET` parameter.
    #[serde(default)]
    pub cabinet_param_value: Option<i64>,
    /// Parameters in device order.
    #[serde(default)]
    pub params: Vec<ParamDef>,
    /// Fields this version does not know, such as `default_cabinet`, kept as they are.
    #[serde(flatten)]
    pub extra: Extra,
}

impl ModelDef {
    /// The parameter with wire key `address`.
    pub fn param(&self, address: &str) -> Option<&ParamDef> {
        self.params.iter().find(|p| p.address == address)
    }
}

/// One block type of the signal chain and its models.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockDef {
    /// Block name, such as `reverb`.
    pub block: String,
    /// Wire prefix, such as `rvb`. The cabinet pseudo-block has none.
    #[serde(default)]
    pub wire_prefix: Option<String>,
    /// The block's models.
    #[serde(default)]
    pub models: Vec<ModelDef>,
    /// Fields this version does not know, kept as they are.
    #[serde(flatten)]
    pub extra: Extra,
}

/// The device catalogue, with every block, model and parameter the unit has.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    /// Schema name and version, such as `stompdeck-device-catalog/1`.
    #[serde(default)]
    pub schema: Option<String>,
    /// Value labels by name, one per raw value from `raw_min`. [`ParamDef::enum_ref`] names them.
    #[serde(default)]
    pub enums: BTreeMap<String, Vec<String>>,
    /// Block types in catalogue order.
    pub blocks: Vec<BlockDef>,
    /// Fields this version does not know, such as `about` and `chain`, kept as they are.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Why the catalogue could not be loaded.
#[derive(Debug)]
pub enum CatalogError {
    /// The text is not valid catalogue JSON.
    Json(serde_json::Error),
}

impl std::fmt::Display for CatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CatalogError::Json(e) => write!(f, "the catalogue is not valid JSON: {e}"),
        }
    }
}

impl std::error::Error for CatalogError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            CatalogError::Json(e) => Some(e),
        }
    }
}

impl From<serde_json::Error> for CatalogError {
    fn from(e: serde_json::Error) -> Self {
        CatalogError::Json(e)
    }
}

impl Catalog {
    /// Parses catalogue JSON text.
    pub fn from_json(json: &str) -> Result<Self, CatalogError> {
        Ok(serde_json::from_str(json)?)
    }

    /// The catalogue compiled into the program from [`CATALOG_JSON`]. A test checks that it parses.
    pub fn shipped() -> Self {
        Self::from_json(CATALOG_JSON).expect("the built-in catalogue is not valid")
    }

    /// The number of models across all blocks.
    pub fn model_count(&self) -> usize {
        self.blocks.iter().map(|b| b.models.len()).sum()
    }

    /// Finds the block and model for a preset JSON name such as `rvb.LEX HALL`.
    pub fn model_by_wire_name(&self, wire_name: &str) -> Option<(&BlockDef, &ModelDef)> {
        self.blocks
            .iter()
            .find_map(|b| b.models.iter().find(|m| m.wire_name.as_deref() == Some(wire_name)).map(|m| (b, m)))
    }

    /// The block with wire prefix `prefix`, such as `rvb`.
    pub fn block_by_prefix(&self, prefix: &str) -> Option<&BlockDef> {
        self.blocks.iter().find(|b| b.wire_prefix.as_deref() == Some(prefix))
    }

    /// The cabinet model for an amp's `CABINET` value.
    pub fn cabinet(&self, value: i64) -> Option<&ModelDef> {
        self.blocks.iter().flat_map(|b| &b.models).find(|m| m.cabinet_param_value == Some(value))
    }

    /// The value labels of `p`, if it has an enum.
    pub fn enum_labels(&self, p: &ParamDef) -> Option<&[String]> {
        p.enum_ref.as_ref().and_then(|e| self.enums.get(e)).map(Vec::as_slice)
    }

    /// Display text for a raw value. That is an enum label, a cabinet name, a frequency or the
    /// number with its units.
    pub fn display_value(&self, p: &ParamDef, v: i64) -> String {
        if p.address == "CABINET"
            && let Some(c) = self.cabinet(v)
        {
            return c.display_name.clone();
        }
        if let Some(labels) = self.enum_labels(p)
            && let Some(l) = p.index(v).and_then(|i| labels.get(i))
        {
            return l.clone();
        }
        if let Some(hz) = p.frequency_hz(v) {
            return format_hz(hz);
        }
        if p.hz_table.is_some() {
            return v.to_string(); // A partial Hz table shows the raw step, not a guess.
        }
        match p.units.as_deref() {
            Some(u) if !u.is_empty() => format!("{v} {u}"),
            _ => v.to_string(),
        }
    }
}

// ---------------------------------------------------------------------------
// Device preset
// ---------------------------------------------------------------------------

/// Why a preset could not be read or edited.
#[derive(Debug, PartialEq, Eq)]
pub enum PresetError {
    /// The preset JSON is not an object.
    NotObject,
    /// No chain slot with this key.
    NoSlot(String),
    /// The slot named first has no parameter named second.
    NoParam(String, String),
}

impl std::fmt::Display for PresetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PresetError::NotObject => f.write_str("preset JSON is not an object"),
            PresetError::NoSlot(slot) => write!(f, "no such chain slot {slot}"),
            PresetError::NoParam(slot, param) => write!(f, "slot {slot} has no parameter {param}"),
        }
    }
}

impl std::error::Error for PresetError {}

/// How a chain slot holds its model. A fixed slot carries `{name, ENABLE?, PARAMS…}` directly,
/// a swappable one wraps the model as `{ENABLE, fx: {name, PARAMS…}}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotKind {
    /// The block's model is fixed, as for the EQ or volume, and its parameters sit on the slot.
    Fixed,
    /// The slot can hold any model of its block, and the model sits in `fx`.
    Swappable,
}

/// A read-only view of one chain slot.
#[derive(Debug, Clone, PartialEq)]
pub struct ChainSlot {
    /// Key under `fxc`, such as `"0"`.
    pub key: String,
    /// Where the model sits.
    pub kind: SlotKind,
    /// Model wire name, such as `rvb.LEX HALL`.
    pub wire_name: Option<String>,
    /// `ENABLE` if the slot has one, 1 for on and 0 for off.
    pub enabled: Option<i64>,
    /// Model parameters in device order, without `name` and `ENABLE`.
    pub params: Vec<(String, Value)>,
}

impl ChainSlot {
    /// The wire prefix of the model name, such as `rvb`.
    pub fn prefix(&self) -> Option<&str> {
        self.wire_name.as_deref().and_then(|n| n.split_once('.')).map(|(p, _)| p)
    }

    /// Full device path of a parameter. `ENABLE` always sits on the slot itself.
    pub fn param_path(&self, param: &str) -> String {
        slot_param_path(&self.key, self.kind == SlotKind::Swappable, param)
    }
}

/// The object that holds a chain slot's model `name` and parameters. That is `fx` in a swappable
/// slot and the slot itself in a fixed one.
pub fn model_body(slot: &Map<String, Value>) -> &Map<String, Value> {
    slot.get("fx").and_then(Value::as_object).unwrap_or(slot)
}

/// Runs `f` on the model body of `slot`, as [`model_body`] finds it, and returns its result.
pub fn with_model_body_mut<R>(
    slot: &mut Map<String, Value>,
    f: impl FnOnce(&mut Map<String, Value>) -> R,
) -> R {
    match slot.get_mut("fx") {
        Some(Value::Object(fx)) => f(fx),
        _ => f(slot),
    }
}

/// Whether a chain slot is swappable, with its model in `fx`.
fn is_swappable(slot: &Map<String, Value>) -> bool {
    slot.get("fx").is_some_and(Value::is_object)
}

/// Device path of `param` in chain slot `key`. In a swappable slot it sits under `fx`, except
/// `ENABLE`, which is on the slot itself.
fn slot_param_path(key: &str, swappable: bool, param: &str) -> String {
    if swappable && param != "ENABLE" {
        format!("preset/fxc/{key}/fx/{param}")
    } else {
        format!("preset/fxc/{key}/{param}")
    }
}

/// A controller under `preset/ctrls/<name>`.
#[derive(Debug, Clone, PartialEq)]
pub struct Controller {
    /// Controller name, such as `treadle` or `ctrlA`.
    pub name: String,
    /// `LNK` as stored, a path relative to `preset/ctrls/<name>`.
    pub link: Option<String>,
    /// `link` resolved to an absolute device path, such as `preset/fxc/0/VOLUME`.
    pub target: Option<String>,
    /// All other fields, such as `MIN`, `MAX` and `SPEED`.
    pub fields: Vec<(String, Value)>,
}

/// Resolves a controller `LNK`, which is relative to `preset/ctrls/<ctrl>`. `None` if it climbs
/// past the root.
pub fn resolve_link(ctrl: &str, link: &str) -> Option<String> {
    let mut parts: Vec<&str> = vec!["preset", "ctrls", ctrl];
    for seg in link.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

/// A preset object exactly as the unit sends it, kept losslessly. `rc preset` replies
/// `{"preset": {…}}` and `rc banks/user/N` replies `{"<N>": {…}}`.
#[derive(Debug, Clone, PartialEq)]
pub struct DevicePreset {
    root: Map<String, Value>,
}

impl DevicePreset {
    /// Accepts a bare preset object or a wrapper with one member around it.
    pub fn from_value(v: Value) -> Result<Self, PresetError> {
        let Value::Object(mut obj) = v else {
            return Err(PresetError::NotObject);
        };
        if !obj.contains_key("fxc")
            && obj.len() == 1
            && let Some(Value::Object(inner)) = obj.values_mut().next()
        {
            obj = std::mem::take(inner);
        }
        Ok(Self { root: obj })
    }

    /// Takes `root` as the preset object exactly as it is. Unlike [`Self::from_value`] it never
    /// unwraps a single member.
    pub fn from_object(root: Map<String, Value>) -> Self {
        Self { root }
    }

    /// The preset object.
    pub fn as_object(&self) -> &Map<String, Value> {
        &self.root
    }

    /// The mutable root, for in-place value changes by [`crate::notify::apply_value`].
    pub(crate) fn root_mut(&mut self) -> &mut Map<String, Value> {
        &mut self.root
    }

    /// The preset object as a JSON value.
    pub fn to_value(&self) -> Value {
        Value::Object(self.root.clone())
    }

    /// Compact JSON text, as the unit and `.rp360p` files use it.
    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.root).expect("the preset could not be written as JSON")
    }

    /// The preset's name.
    pub fn name(&self) -> Option<&str> {
        self.root.get("name").and_then(Value::as_str)
    }

    /// The preset level, `PRS LEVL`.
    pub fn level(&self) -> Option<i64> {
        self.root.get("PRS LEVL").and_then(Value::as_i64)
    }

    fn fxc(&self) -> Option<&Map<String, Value>> {
        self.root.get("fxc").and_then(Value::as_object)
    }

    /// Chain slots in numeric key order.
    pub fn chain(&self) -> Vec<ChainSlot> {
        let Some(fxc) = self.fxc() else {
            return Vec::new();
        };
        let mut slots: Vec<ChainSlot> = fxc
            .iter()
            .filter_map(|(key, v)| {
                let obj = v.as_object()?;
                let enabled = obj.get("ENABLE").and_then(Value::as_i64);
                let kind = if is_swappable(obj) { SlotKind::Swappable } else { SlotKind::Fixed };
                let body = model_body(obj);
                let wire_name = body.get("name").and_then(Value::as_str).map(str::to_owned);
                let params = body
                    .iter()
                    .filter(|(k, _)| !matches!(k.as_str(), "name" | "ENABLE" | "fx"))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                Some(ChainSlot { key: key.clone(), kind, wire_name, enabled, params })
            })
            .collect();
        slots.sort_by_key(|s| (s.key.parse::<u32>().unwrap_or(u32::MAX), s.key.clone()));
        slots
    }

    /// The controllers in preset order.
    pub fn controllers(&self) -> Vec<Controller> {
        let Some(ctrls) = self.root.get("ctrls").and_then(Value::as_object) else {
            return Vec::new();
        };
        ctrls
            .iter()
            .map(|(name, v)| {
                let obj = v.as_object();
                let link = obj.and_then(|o| o.get("LNK")).and_then(Value::as_str).map(str::to_owned);
                let target = link.as_deref().and_then(|l| resolve_link(name, l));
                let fields = obj
                    .map(|o| {
                        o.iter().filter(|(k, _)| *k != "LNK").map(|(k, v)| (k.clone(), v.clone())).collect()
                    })
                    .unwrap_or_default();
                Controller { name: name.clone(), link, target, fields }
            })
            .collect()
    }

    /// Sets an existing parameter to an integer in this local copy and returns its device path.
    pub fn set_param(&mut self, slot_key: &str, param: &str, value: i64) -> Result<String, PresetError> {
        let no_slot = || PresetError::NoSlot(slot_key.to_owned());
        let slot = self
            .root
            .get_mut("fxc")
            .and_then(Value::as_object_mut)
            .and_then(|f| f.get_mut(slot_key))
            .and_then(Value::as_object_mut)
            .ok_or_else(no_slot)?;
        let swappable = is_swappable(slot);
        let set = |body: &mut Map<String, Value>| body.get_mut(param).map(|v| *v = Value::from(value));
        let found = if param == "ENABLE" { set(slot) } else { with_model_body_mut(slot, set) };
        found.ok_or_else(|| PresetError::NoParam(slot_key.into(), param.into()))?;
        Ok(slot_param_path(slot_key, swappable, param))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hand-made `rc preset` reply with made-up values.
    fn fixture_preset() -> (Value, DevicePreset) {
        let text = std::fs::read_to_string(crate::test_util::fixture("rc-preset-reply.json")).unwrap();
        let reply: Value = serde_json::from_str(&text).unwrap();
        let obj = reply[3].clone();
        (obj["preset"].clone(), DevicePreset::from_value(obj).unwrap())
    }

    #[test]
    fn frequency_knobs_map_raw_to_hz() {
        assert_eq!(format_hz(60), "60 Hz");
        assert_eq!(format_hz(999), "999 Hz");
        assert_eq!(format_hz(1000), "1 kHz");
        assert_eq!(format_hz(1060), "1.06 kHz");
        assert_eq!(format_hz(2500), "2.5 kHz");
        assert_eq!(format_hz(8000), "8 kHz");
        let c = Catalog::shipped();
        let (_, eq) = c.model_by_wire_name("eq.EQ").unwrap();
        let mid = eq.param("MID FREQ").unwrap();
        assert_eq!(mid.frequency_table().map(<[u32]>::len), Some(46));
        assert_eq!(
            (mid.frequency_hz(0), mid.frequency_hz(45), mid.frequency_hz(46)),
            (Some(300), Some(4000), None)
        );
        assert_eq!(c.display_value(mid, 22), "1.06 kHz");
        // Every complete table must rise strictly, because the parser snaps to the nearest entry.
        let tables = c
            .blocks
            .iter()
            .flat_map(|b| &b.models)
            .flat_map(|m| &m.params)
            .filter_map(ParamDef::frequency_table);
        let mut n = 0;
        for t in tables {
            assert!(t.windows(2).all(|w| w[0] < w[1]));
            n += 1;
        }
        assert_eq!(n, 3, "the EQ's LOW, MID and HIGH frequency");
    }

    #[test]
    fn fixture_preset_structure() {
        let (orig, p) = fixture_preset();
        assert_eq!(p.name(), Some("Fixture Direct"));
        assert_eq!(p.level(), Some(80));
        let chain = p.chain();
        let names: Vec<_> = chain.iter().map(|s| s.wire_name.clone().unwrap()).collect();
        assert_eq!(
            names,
            ["vol.VOLUME", "gate.GATE", "cmpr.CS COMP", "eq.EQ", "rvb.LEX HALL", "amp.A DIRECT"]
        );
        assert_eq!(chain[0].kind, SlotKind::Fixed);
        assert_eq!(chain[0].enabled, None);
        assert_eq!(chain[4].kind, SlotKind::Swappable);
        assert_eq!(chain[4].param_path("PREDELAY"), "preset/fxc/4/fx/PREDELAY");
        assert_eq!(chain[4].param_path("ENABLE"), "preset/fxc/4/ENABLE");
        assert_eq!(chain[3].param_path("LOW FREQ"), "preset/fxc/3/LOW FREQ");
        // Lossless, key order included.
        assert_eq!(p.to_value(), orig);
        assert_eq!(p.to_json(), serde_json::to_string(&orig).unwrap());
    }

    #[test]
    fn controller_links_resolve() {
        let (_, p) = fixture_preset();
        let c = p.controllers();
        assert_eq!(c.len(), 7);
        assert_eq!(c[0].name, "treadle");
        assert_eq!(c[0].target.as_deref(), Some("preset/fxc/0/VOLUME"));
        assert_eq!(c[0].fields, vec![("MIN".into(), Value::from(0)), ("MAX".into(), Value::from(99))]);
        let ctrl_c = c.iter().find(|c| c.name == "ctrlC").unwrap();
        assert_eq!(ctrl_c.target.as_deref(), Some("preset/fxc/4/ENABLE"));
        assert_eq!(resolve_link("x", "../../../../.."), None);
    }

    #[test]
    fn set_param_edits_in_place() {
        let (_, mut p) = fixture_preset();
        assert_eq!(p.set_param("4", "PREDELAY", 7).unwrap(), "preset/fxc/4/fx/PREDELAY");
        assert_eq!(p.set_param("4", "ENABLE", 0).unwrap(), "preset/fxc/4/ENABLE");
        assert_eq!(p.set_param("0", "VOLUME", 50).unwrap(), "preset/fxc/0/VOLUME");
        let s = &p.chain()[4];
        assert_eq!(s.enabled, Some(0));
        assert!(s.params.contains(&("PREDELAY".into(), Value::from(7))));
        assert!(matches!(p.set_param("4", "NOPE", 1), Err(PresetError::NoParam(..))));
        assert!(matches!(p.set_param("9", "X", 1), Err(PresetError::NoSlot(_))));
    }

    /// Ranges and defaults that do not fit together.
    fn range_warnings(c: &Catalog) -> Vec<String> {
        let mut w = Vec::new();
        for m in c.blocks.iter().flat_map(|b| &b.models) {
            for p in &m.params {
                if p.raw_min > p.raw_max {
                    w.push(format!("{}/{}: raw_min > raw_max", m.display_name, p.address));
                }
                if let Some(d) = p.default
                    && (d < p.raw_min || d > p.raw_max)
                {
                    w.push(format!("{}/{}: default {d} outside raw range", m.display_name, p.address));
                }
            }
        }
        w
    }

    #[test]
    fn shipped_catalog_maps_fixture_models() {
        let c = Catalog::shipped();
        assert!(range_warnings(&c).is_empty(), "{:?}", range_warnings(&c));
        let (b, m) = c.model_by_wire_name("rvb.LEX HALL").unwrap();
        assert_eq!(b.block, "reverb");
        assert!(m.param("PREDELAY").is_some());
        let (_, amp) = c.model_by_wire_name("amp.A DIRECT").unwrap();
        let cab = amp.param("CABINET").unwrap();
        // The CABINET value is the index in the cabinet block, and 26 is `C DIRECT`.
        assert_eq!(c.cabinet(26).and_then(|m| m.device_address.as_deref()), Some("C DIRECT"));
        assert_eq!(cab.format, Some(ValueFormat::Cabinet));
        assert_eq!(c.display_value(cab, 26), c.cabinet(26).unwrap().display_name);
        let (_, gate) = c.model_by_wire_name("gate.GATE").unwrap();
        assert_eq!(c.display_value(gate.param("ENABLE").unwrap(), 1), "On");
        assert_eq!(c.display_value(gate.param("ENABLE").unwrap(), 0), "Off");
        // The catalogue lists CABINET for the acoustic amps, but the unit has no such key.
        let (_, dread) = c.model_by_wire_name("amp.DREAD AC").unwrap();
        assert!(dread.param("CABINET").unwrap().not_on_unit);
        assert!(!amp.param("CABINET").unwrap().not_on_unit);
    }

    /// Values from a crafted file or catalogue far outside every range give no label and no
    /// frequency, and never overflow.
    #[test]
    fn crafted_values_do_not_overflow() {
        let c = Catalog::from_json(
            r#"{"enums":{"e":["A","B"]},"blocks":[{"block":"b","models":[{"display_name":"M","params":[
            {"address":"P","raw_min":1,"raw_max":2,"enum":"e"},
            {"address":"F","raw_min":-9223372036854775808,"raw_max":9223372036854775807,"hz_table":[1]}
            ]}]}]}"#,
        )
        .unwrap();
        let m = &c.blocks[0].models[0];
        let (p, f) = (m.param("P").unwrap(), m.param("F").unwrap());
        assert_eq!(c.display_value(p, 2), "B");
        assert_eq!(c.display_value(p, i64::MIN), i64::MIN.to_string());
        assert_eq!(p.frequency_hz(i64::MIN), None);
        assert_eq!(f.frequency_table(), None);
        assert_eq!(f.frequency_hz(i64::MAX), None);
        assert_eq!(c.display_value(f, i64::MAX), i64::MAX.to_string());
    }

    #[test]
    fn catalog_tolerates_unknown_fields() {
        let c = Catalog::from_json(
            r#"{"blocks":[{"block":"b","new":1,"models":[{"display_name":"M","params":[
            {"address":"P","raw_min":0,"raw_max":5,"future":true}]}]}],"other":{}}"#,
        )
        .unwrap();
        assert!(c.extra.contains_key("other"));
        assert_eq!(c.blocks[0].models[0].params[0].clamp(9), 5);
    }

    #[test]
    fn error_display_and_source() {
        use std::error::Error as _;
        assert_eq!(PresetError::NoParam("4".into(), "X".into()).to_string(), "slot 4 has no parameter X");
        assert_eq!(PresetError::NoSlot("9".into()).to_string(), "no such chain slot 9");
        let e = Catalog::from_json("{").unwrap_err();
        assert!(matches!(e, CatalogError::Json(_)));
        assert!(e.to_string().starts_with("the catalogue is not valid JSON: "));
        assert!(e.source().is_some());
    }
}
