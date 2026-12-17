// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — which values of the unit the expression pedal drives
// Copyright (C) 2026 Micca Dev
//
// The unit sends no message while its expression pedal moves. It only changes the parameter the
// pedal is linked to. This works out from the open preset which values to poll so the editor can
// follow the pedal. They are the active pedal target and the switch of the block the toe switch
// toggles.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! While the wah is on, its `PEDAL` value, the `altTreadle` target, follows the pedal. One read
//! takes about 47 ms. The toe switch changes the wah's `ENABLE` and the unit sends a message for
//! it, but it is still read once a second in case a message is missed. The Volume block's
//! `VOLUME`, the usual `treadle` target, does not change in what the unit reports. It is still
//! watched at the slow rate while the wah is off, and shown if it ever changes.
//!
//! The polling itself is the device client's watch, which runs only while the link is idle and
//! wakes the editor only when a value changes.

use std::time::Duration;

use stompdeck_core::client::WatchItem;
use stompdeck_core::model::DevicePreset;
use stompdeck_core::notify::value_at;

/// How often the toe switch's block switch is read. Its changes also arrive as messages.
pub(crate) const SWITCH_EVERY: Duration = Duration::from_secs(1);
/// No pedal read for this long after the user's last input in the editor.
pub(crate) const INPUT_PAUSE: Duration = Duration::from_millis(300);
/// Seconds the value bubble stays after the pedal last moved a knob.
pub(crate) const BUBBLE_S: f64 = 0.8;

/// The values to poll, as paths from the preset root such as `fxc/0/fx/PEDAL`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Targets {
    /// The value the pedal currently sweeps.
    pub sweep: Option<String>,
    /// `ENABLE` of the block the toe switch toggles.
    pub switch: Option<String>,
}

impl Targets {
    /// Neither a sweep nor a switch target.
    pub fn is_empty(&self) -> bool {
        self.sweep.is_none() && self.switch.is_none()
    }

    /// Whether `rel` is one of the targets.
    pub fn contains(&self, rel: &str) -> bool {
        self.sweep.as_deref() == Some(rel) || self.switch.as_deref() == Some(rel)
    }

    /// The client's watch list. The sweep value is read at the pedal rate and the switch once a
    /// second.
    pub fn watch_items(&self) -> Vec<WatchItem> {
        let item = |rel: &String, every| WatchItem { path: format!("preset/{rel}"), every };
        self.sweep
            .iter()
            .map(|p| item(p, None))
            .chain(self.switch.iter().map(|p| item(p, Some(SWITCH_EVERY))))
            .collect()
    }
}

/// The target of controller `ctrl` relative to the preset root, if the preset has that value. The
/// link `../../fxc/0/fx/PEDAL` gives `fxc/0/fx/PEDAL`.
fn link(preset: &DevicePreset, ctrl: &str) -> Option<String> {
    let lnk = value_at(preset, &format!("ctrls/{ctrl}/LNK"))?.as_str()?;
    let rel = lnk.strip_prefix("../../")?;
    value_at(preset, rel).filter(|v| v.is_i64()).map(|_| rel.to_owned())
}

/// The `ENABLE` path of the block that `rel` lies in, if the block has a switch.
fn block_switch(preset: &DevicePreset, rel: &str) -> Option<String> {
    let mut parts = rel.split('/');
    let path = format!("{}/{}/ENABLE", parts.next()?, parts.next()?);
    value_at(preset, &path).map(|_| path)
}

/// What to poll for `preset`. While the block of the alternative pedal target is on, usually the
/// wah, the pedal sweeps that target and otherwise the normal one. The switch the toe switch
/// toggles is polled too.
pub(crate) fn targets(preset: &DevicePreset) -> Targets {
    let alt = link(preset, "altTreadle");
    let alt_switch = alt.as_deref().and_then(|a| block_switch(preset, a));
    let alt_on = match &alt_switch {
        Some(sw) => value_at(preset, sw).and_then(|v| v.as_i64()) == Some(1),
        // A block without a switch is always on.
        None => alt.is_some(),
    };
    let sweep = if alt_on { alt } else { link(preset, "treadle") };
    let switch = link(preset, "ctrlVSw").filter(|p| p.ends_with("/ENABLE")).or(alt_switch);
    Targets { sweep, switch }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn preset(wah_on: i64) -> DevicePreset {
        DevicePreset::from_value(json!({
            "name": "T", "PRS LEVL": 70,
            "fxc": {
                "0": {"ENABLE": wah_on, "fx": {"name": "wah.CRY WAH", "WAH LEVL": 6, "PEDAL": 0}},
                "6": {"name": "vol.VOLUME", "VOLUME": 99}
            },
            "ctrls": {
                "treadle": {"LNK": "../../fxc/6/VOLUME", "MIN": 0, "MAX": 99},
                "altTreadle": {"LNK": "../../fxc/0/fx/PEDAL", "MIN": 0, "MAX": 99},
                "lfo1": {}, "ctrlVSw": {"LNK": "../../fxc/0/ENABLE"}, "ctrlA": {}, "ctrlB": {}, "ctrlC": {}
            }
        }))
        .unwrap()
    }

    #[test]
    fn wah_off_reads_the_pedal_target_and_wah_on_the_alt_target() {
        let off = targets(&preset(0));
        assert_eq!(
            (off.sweep.as_deref(), off.switch.as_deref()),
            (Some("fxc/6/VOLUME"), Some("fxc/0/ENABLE"))
        );
        let on = targets(&preset(1));
        assert_eq!(
            (on.sweep.as_deref(), on.switch.as_deref()),
            (Some("fxc/0/fx/PEDAL"), Some("fxc/0/ENABLE"))
        );
        let items = on.watch_items();
        assert_eq!(items[0], WatchItem { path: "preset/fxc/0/fx/PEDAL".into(), every: None });
        assert_eq!(items[1], WatchItem { path: "preset/fxc/0/ENABLE".into(), every: Some(SWITCH_EVERY) });
    }

    #[test]
    fn a_preset_without_links_or_with_a_dangling_link_reads_nothing_for_it() {
        let mut v = preset(1).to_value();
        v["ctrls"]["altTreadle"] = json!({});
        v["ctrls"]["ctrlVSw"] = json!({});
        let t = targets(&DevicePreset::from_value(v.clone()).unwrap());
        assert_eq!((t.sweep.as_deref(), t.switch), (Some("fxc/6/VOLUME"), None));
        v["ctrls"]["treadle"]["LNK"] = json!("../../fxc/9/VOLUME");
        assert!(targets(&DevicePreset::from_value(v).unwrap()).is_empty());
    }
}
