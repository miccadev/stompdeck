// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — compatibility rules for amps, cabinets, blocks and controllers
// Copyright (C) 2026 Micca Dev
//
// Which cabinets an amp may use, which models a block slot may hold and which parameters a
// controller may target. The rules come from the compiled-in `assets/gear/compat.json`, which is
// derived from the device catalogue, and a test checks that the two agree.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Ask these helpers whether an amp has a cabinet or a parameter is a valid target. The
//! catalogue's parameter list is no guide, because it lists CABINET for the acoustic amps,
//! which have no such parameter on the unit.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;

const COMPAT_JSON: &str = include_str!("../../../../assets/gear/compat.json");

/// How an amp model handles cabinets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmpKind {
    /// Takes any of the 27 cabinets. Picking the model loads its `default_cabinet`.
    Electric,
    /// Takes any of the 27 cabinets and defaults to 26, "Direct". Only `amp.A DIRECT` is this kind.
    Direct,
    /// Has no cabinet, and the unit has no CABINET key for it.
    Acoustic,
}

/// One cabinet.
#[derive(Debug, Deserialize)]
pub struct CabEntry {
    /// Value of the CABINET parameter.
    pub index: i64,
    pub name: String,
}

/// The cabinet rules of one amp model.
#[derive(Debug, Deserialize)]
pub struct AmpEntry {
    /// Amp model name as the unit sends it.
    pub wire: String,
    kind: String,
    /// True if the amp has a CABINET key. Acoustic simulations have none.
    pub has_cabinet: bool,
    /// CABINET values this amp accepts.
    pub allowed_cabinets: Vec<i64>,
    /// The amp's own cabinet, if it has one.
    pub default_cabinet: Option<i64>,
}

impl AmpEntry {
    /// Electric, direct or acoustic.
    pub fn kind(&self) -> AmpKind {
        match self.kind.as_str() {
            "acoustic" => AmpKind::Acoustic,
            "direct" => AmpKind::Direct,
            _ => AmpKind::Electric,
        }
    }
}

/// The controller targets of one model.
#[derive(Debug, Deserialize)]
pub struct ModelEntry {
    /// Model name as the unit sends it.
    pub wire: String,
    /// Parameters the expression pedal, the alternative pedal or an LFO may sweep. Choice
    /// parameters and CABINET are never among them.
    pub sweep_targets: Vec<String>,
    /// Parameters a footswitch or the V-Switch may toggle. That is ENABLE, or nothing for Volume.
    pub switch_targets: Vec<String>,
}

/// One block type with its models and rules.
#[derive(Debug, Deserialize)]
pub struct BlockEntry {
    /// Prefix of the block's model names.
    pub wire_prefix: String,
    /// Set for EQ and Volume, which have one model, a flat data shape and no picker, and are
    /// never removed.
    pub fixed_model: bool,
    /// True if the block has an ENABLE switch.
    pub has_enable: bool,
    pub models: Vec<ModelEntry>,
}

/// The whole compatibility data set.
#[derive(Debug, Deserialize)]
pub struct Compat {
    pub cabinets: Vec<CabEntry>,
    /// Cabinet rules per amp model.
    pub amps: Vec<AmpEntry>,
    /// Block types by their catalogue name.
    pub blocks: BTreeMap<String, BlockEntry>,
}

/// The compatibility data, parsed on first use.
pub fn compat() -> &'static Compat {
    static C: OnceLock<Compat> = OnceLock::new();
    C.get_or_init(|| serde_json::from_str(COMPAT_JSON).expect("assets/gear/compat.json is not valid"))
}

// ---- amps and cabinets ------------------------------------------------------

/// Amp entry for a model name as the unit sends it, such as `amp.AC30 TB`.
pub fn amp(wire: &str) -> Option<&'static AmpEntry> {
    compat().amps.iter().find(|a| a.wire == wire)
}

/// Kind of a known amp model, or `None` for anything else.
pub fn amp_kind(wire: &str) -> Option<AmpKind> {
    amp(wire).map(AmpEntry::kind)
}

/// True if this amp model has a CABINET parameter on the unit. Unknown models and other blocks
/// give false, so the app never sends a CABINET the unit may not have.
pub fn has_cabinet(wire: &str) -> bool {
    amp(wire).is_some_and(|a| a.has_cabinet)
}

/// Cabinets this amp may use. The list is empty for acoustic amps, unknown models and other
/// blocks.
pub fn allowed_cabinets(wire: &str) -> &'static [i64] {
    amp(wire).map_or(&[], |a| a.allowed_cabinets.as_slice())
}

/// True if amp `wire` may use cabinet `cab`.
pub fn cabinet_allowed(wire: &str, cab: i64) -> bool {
    allowed_cabinets(wire).contains(&cab)
}

/// Cabinet loaded when this amp is picked. Direct loads 26, and acoustic amps load none.
pub fn default_cabinet(wire: &str) -> Option<i64> {
    amp(wire).and_then(|a| a.default_cabinet)
}

/// Finds a cabinet by its CABINET value.
pub fn cabinet(index: i64) -> Option<&'static CabEntry> {
    compat().cabinets.iter().find(|c| c.index == index)
}

/// Display name of a cabinet, such as "2x12: AC British".
pub fn cabinet_name(index: i64) -> Option<&'static str> {
    cabinet(index).map(|c| c.name.as_str())
}

/// What happens to CABINET when the model in a slot changes to another amp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CabTransition {
    /// The new CABINET value. `None` means the key must not exist, as for acoustic amps.
    pub cab: Option<i64>,
    /// The old cabinet, when it was the user's own choice and can be offered to keep.
    pub keep_offer: Option<i64>,
}

/// Works out CABINET when the slot's model `old` with cabinet `old_cab` becomes amp `new`. The
/// new amp's default comes first, then the old cabinet if `new` allows it, then the first allowed
/// one. An old cabinet the user chose is offered to keep.
pub fn cab_transition(old: Option<&str>, old_cab: Option<i64>, new: &str) -> CabTransition {
    if !has_cabinet(new) {
        return CabTransition { cab: None, keep_offer: None };
    }
    let allowed = allowed_cabinets(new);
    let cab =
        default_cabinet(new).or(old_cab.filter(|c| allowed.contains(c))).or_else(|| allowed.first().copied());
    // The user chose the old cabinet if it was not the old amp's own default.
    let custom = match (old, old_cab) {
        (Some(o), Some(c)) if has_cabinet(o) => default_cabinet(o) != Some(c),
        _ => false,
    };
    let keep_offer = old_cab.filter(|c| custom && Some(*c) != cab && allowed.contains(c));
    CabTransition { cab, keep_offer }
}

// ---- blocks and models -----------------------------------------------------

/// Block entry for a block type such as `delay` or `amp`.
pub fn block(block_type: &str) -> Option<&'static BlockEntry> {
    compat().blocks.get(block_type)
}

/// Block type for a model name prefix, such as `reverb` for `rvb`.
pub fn block_of_prefix(prefix: &str) -> Option<&'static str> {
    compat().blocks.iter().find(|(_, b)| b.wire_prefix == prefix).map(|(k, _)| k.as_str())
}

/// Block type of a model name, such as `delay` for `dly.TAPE`.
pub fn block_of_wire(wire: &str) -> Option<&'static str> {
    block_of_prefix(wire.split_once('.')?.0)
}

/// Models a slot of this block type may hold. A picker offers no others.
pub fn models_for_block(block_type: &str) -> &'static [ModelEntry] {
    block(block_type).map_or(&[], |b| b.models.as_slice())
}

/// Model entry for a model name as the unit sends it.
pub fn model(wire: &str) -> Option<&'static ModelEntry> {
    models_for_block(block_of_wire(wire)?).iter().find(|m| m.wire == wire)
}

/// True for EQ and Volume, which have no model picker or "Change model" and are never removed.
pub fn is_fixed(block_type: &str) -> bool {
    block(block_type).is_some_and(|b| b.fixed_model)
}

/// True if the block has an ENABLE, which gives it an LED, an on switch and a footswitch target.
/// Volume has none.
pub fn has_enable(block_type: &str) -> bool {
    block(block_type).is_some_and(|b| b.has_enable)
}

/// [`has_enable`] for a model name.
pub fn wire_has_enable(wire: &str) -> bool {
    block_of_wire(wire).is_some_and(has_enable)
}

/// Parameters of this model the expression pedal, the alternative pedal or an LFO may target.
pub fn sweep_targets(wire: &str) -> &'static [String] {
    model(wire).map_or(&[], |m| m.sweep_targets.as_slice())
}

/// Parameters of this model a footswitch or the V-Switch may target, which is ENABLE or nothing.
pub fn switch_targets(wire: &str) -> &'static [String] {
    model(wire).map_or(&[], |m| m.switch_targets.as_slice())
}

/// True if `param` of model `wire` is a valid target for controller `ctrl`. The pedals and the
/// LFO sweep a value, and the footswitch controllers toggle one.
pub fn is_target(ctrl: &str, wire: &str, param: &str) -> bool {
    let list = if crate::doc::SWITCH_CONTROLLERS.contains(&ctrl) {
        switch_targets(wire)
    } else {
        sweep_targets(wire)
    };
    list.iter().any(|p| p == param)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DREAD: &str = "amp.DREAD AC";
    const JUMBO: &str = "amp.JUMBO AC";
    const DIRECT: &str = "amp.A DIRECT";

    #[test]
    fn every_amp_has_consistent_cabinet_rules() {
        let c = compat();
        assert_eq!(c.cabinets.len(), 27);
        assert_eq!(c.amps.len(), 55);
        let all: Vec<i64> = (0..=26).collect();
        let mut kinds = [0; 3];
        for a in &c.amps {
            match a.kind() {
                AmpKind::Acoustic => {
                    kinds[2] += 1;
                    assert!(!has_cabinet(&a.wire), "{}", a.wire);
                    assert!(allowed_cabinets(&a.wire).is_empty(), "{}", a.wire);
                    assert_eq!(default_cabinet(&a.wire), None, "{}", a.wire);
                }
                k => {
                    kinds[if k == AmpKind::Direct { 1 } else { 0 }] += 1;
                    assert!(has_cabinet(&a.wire), "{}", a.wire);
                    assert_eq!(allowed_cabinets(&a.wire), all.as_slice(), "{}", a.wire);
                    let d =
                        default_cabinet(&a.wire).unwrap_or_else(|| panic!("{} has no default cab", a.wire));
                    assert!(cabinet_allowed(&a.wire, d), "{}", a.wire);
                    assert!(cabinet_name(d).is_some());
                }
            }
        }
        assert_eq!(kinds, [52, 1, 2]);
        assert_eq!(amp_kind(DREAD), Some(AmpKind::Acoustic));
        assert_eq!(amp_kind(JUMBO), Some(AmpKind::Acoustic));
        assert_eq!(amp_kind(DIRECT), Some(AmpKind::Direct));
        assert_eq!(default_cabinet(DIRECT), Some(26));
        assert_eq!(cabinet_name(26), Some("Direct"));
        assert_eq!(amp_kind("dly.TAPE"), None);
        assert!(!has_cabinet("amp.NOT A MODEL"));
    }

    #[test]
    fn cab_transitions() {
        let brit30 = "amp.AC30 TB";
        let champ = "amp.57 CHAMP";
        let d30 = default_cabinet(brit30).expect("electric default");
        let dch = default_cabinet(champ).expect("electric default");
        assert_ne!(d30, dch);
        // Between electric amps, an old default cabinet gives way to the new default.
        assert_eq!(
            cab_transition(Some(champ), Some(dch), brit30),
            CabTransition { cab: Some(d30), keep_offer: None }
        );
        // A cabinet the user chose gives way to the new default but is offered to keep.
        assert_eq!(
            cab_transition(Some(champ), Some(19), brit30),
            CabTransition { cab: Some(d30), keep_offer: Some(19) }
        );
        // A chosen cabinet that equals the new default leaves nothing to keep.
        assert_eq!(cab_transition(Some(champ), Some(d30), brit30).keep_offer, None);
        // An acoustic amp has no cabinet at all.
        for ac in [DREAD, JUMBO] {
            assert_eq!(
                cab_transition(Some(brit30), Some(19), ac),
                CabTransition { cab: None, keep_offer: None }
            );
        }
        // From an acoustic amp to an electric or direct one, the new default applies.
        assert_eq!(cab_transition(Some(DREAD), None, brit30).cab, Some(d30));
        assert_eq!(cab_transition(Some(JUMBO), None, DIRECT).cab, Some(26));
        // Direct always gets 26.
        assert_eq!(cab_transition(Some(brit30), Some(d30), DIRECT).cab, Some(26));
    }

    #[test]
    fn blocks_models_and_fixed() {
        assert_eq!(compat().blocks.len(), 10);
        for t in compat().blocks.keys() {
            let b = block(t).unwrap();
            assert!(!b.models.is_empty(), "{t}");
            for m in &b.models {
                assert_eq!(block_of_wire(&m.wire), Some(t.as_str()), "{}", m.wire);
                assert!(!m.sweep_targets.iter().any(|p| p == "CABINET"), "{}", m.wire);
            }
            assert_eq!(is_fixed(t), matches!(t.as_str(), "eq" | "volume"), "{t}");
        }
        assert_eq!(models_for_block("mod").len(), 37);
        assert_eq!(models_for_block("distortion").len(), 23);
        assert_eq!(models_for_block("amp").len(), 55);
        assert!(models_for_block("distortion").iter().all(|m| m.wire.starts_with("dist.")));
        assert_eq!(block_of_prefix("rvb"), Some("reverb"));
        assert_eq!(block_of_wire("vol.VOLUME"), Some("volume"));
        assert!(has_enable("eq"));
        assert!(!has_enable("volume"));
        assert!(!wire_has_enable("vol.VOLUME"));
        assert!(wire_has_enable("eq.EQ"));
    }

    #[test]
    fn controller_targets() {
        assert!(switch_targets("vol.VOLUME").is_empty());
        assert_eq!(sweep_targets("vol.VOLUME"), ["VOLUME".to_owned()]);
        assert_eq!(switch_targets("dly.TAPE"), ["ENABLE".to_owned()]);
        assert!(is_target("treadle", "vol.VOLUME", "VOLUME"));
        assert!(!is_target("ctrlA", "vol.VOLUME", "ENABLE"));
        assert!(is_target("ctrlVSw", "dly.TAPE", "ENABLE"));
        assert!(!is_target("ctrlB", "dly.TAPE", "TIME"));
        assert!(!is_target("lfo1", "dly.TAPE", "ENABLE"));
        for a in &compat().amps {
            assert!(!is_target("treadle", &a.wire, "CABINET"));
        }
    }

    /// The compatibility data follows from the shipped device catalogue alone. That covers the
    /// cabinets, the cabinet rules of the amps and every model's controller targets.
    #[test]
    fn compat_json_matches_the_device_catalog() {
        use serde_json::Value;
        let cat: Value = serde_json::from_str(stompdeck_core::model::CATALOG_JSON).unwrap();
        let compat: Value = serde_json::from_str(COMPAT_JSON).unwrap();
        let blocks = cat["blocks"].as_array().unwrap();
        let block = |name: &str| blocks.iter().find(|b| b["block"] == name).unwrap();
        let cabs = block("cabinet")["models"].as_array().unwrap();
        let cab_index = |addr: &Value| {
            cabs.iter().find(|c| c["device_address"] == *addr).map(|c| c["cabinet_param_value"].clone())
        };
        assert_eq!(compat["cabinets"].as_array().unwrap().len(), cabs.len());
        for (d, c) in compat["cabinets"].as_array().unwrap().iter().zip(cabs) {
            assert_eq!((&d["index"], &d["name"]), (&c["cabinet_param_value"], &c["display_name"]));
        }
        let amps = block("amp")["models"].as_array().unwrap();
        assert_eq!(compat["amps"].as_array().unwrap().len(), amps.len());
        for (d, m) in compat["amps"].as_array().unwrap().iter().zip(amps) {
            let cab = m["params"].as_array().unwrap().iter().find(|p| p["address"] == "CABINET").unwrap();
            let has_cab = cab["not_on_unit"] != true;
            assert_eq!(d["wire"], m["wire_name"]);
            assert_eq!(d["has_cabinet"], has_cab, "{}", d["wire"]);
            let default = if has_cab { cab_index(&m["default_cabinet"]).unwrap() } else { Value::Null };
            assert_eq!(d["default_cabinet"], default, "{}", d["wire"]);
        }
        for (name, d) in compat["blocks"].as_object().unwrap() {
            let models = block(name)["models"].as_array().unwrap();
            assert_eq!(d["models"].as_array().unwrap().len(), models.len(), "{name}");
            for (dm, m) in d["models"].as_array().unwrap().iter().zip(models) {
                let params = m["params"].as_array().unwrap();
                let addr = |p: &&Value| p["address"].as_str().unwrap().to_owned();
                let sweep: Vec<String> = params
                    .iter()
                    .filter(|p| {
                        p["address"] != "ENABLE" && p["address"] != "CABINET" && p.get("enum").is_none()
                    })
                    .map(|p| addr(&p))
                    .collect();
                let switch: Vec<String> =
                    params.iter().filter(|p| p["address"] == "ENABLE").map(|p| addr(&p)).collect();
                assert_eq!(dm["wire"], m["wire_name"]);
                assert_eq!(dm["sweep_targets"], serde_json::json!(sweep), "{}", dm["wire"]);
                assert_eq!(dm["switch_targets"], serde_json::json!(switch), "{}", dm["wire"]);
            }
        }
    }
}
