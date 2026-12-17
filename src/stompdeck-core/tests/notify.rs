// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — notification replay tests
// Copyright (C) 2026 Micca Dev
//
// Replays the messages a unit sends while its knobs, footswitches, expression pedal and preset
// selector are used, and checks that each one is understood and applies to a preset with the
// same chain.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::collections::BTreeSet;

use serde_json::Value;
use stompdeck_core::model::DevicePreset;
use stompdeck_core::notify::{Applied, UnitChange, apply_value, classify, value_at};

const RECORDING: &str = include_str!("fixtures/unit-to-app-sync.jsonl");
const PRESET: &str = include_str!("fixtures/unit-sync-preset.json");

fn recording() -> Vec<(String, String, Option<Value>)> {
    RECORDING
        .lines()
        .map(|l| {
            let v: Value = serde_json::from_str(l).expect("each recorded line is JSON");
            let op = v["op"].as_str().expect("op").to_owned();
            let path = v["path"].as_str().unwrap_or_default().to_owned();
            (op, path, v.get("value").cloned())
        })
        .collect()
}

/// Replaces every numeric path segment with `N`, so `fxc/4` becomes `fxc/N`.
fn pattern(path: &str) -> String {
    path.split('/').map(|s| if s.parse::<u32>().is_ok() { "N" } else { s }).collect::<Vec<_>>().join("/")
}

/// Every path pattern in the recorded messages has a fixed meaning.
#[test]
fn every_recorded_pattern_is_understood() {
    let mut seen = BTreeSet::new();
    for (op, path, value) in recording() {
        let pat = format!("{op} {}", pattern(&path));
        let change = classify(&op, &path, value.as_ref());
        let ok = match pat.as_str() {
            "np preset/fxc/N/ENABLE"
            | "np preset/fxc/N/fx/RVB LEVL"
            | "np preset/fxc/N/fx/PREDELAY"
            | "np preset/fxc/N/fx/CABINET"
            | "np preset/fxc/N/fx/GAIN"
            | "np preset/fxc/N/fx/LEVEL"
            | "np preset/fxc/N/fx/TONE"
            | "np preset/fxc/N/fx/WAH LEVL"
            | "np preset/PRS LEVL" => {
                matches!(&change, UnitChange::Value { value, .. } if value.is_i64())
            }
            "np preset/fxc/N/fx/name" => change == UnitChange::Reread("model"),
            "np system/MASTERVOL" | "np system/FSWMODE" => matches!(change, UnitChange::System { .. }),
            "cm banks/N/N" | "cm banks/user/N" | "cm banks/factory/N" => {
                matches!(change, UnitChange::Loaded { .. })
            }
            "cm preset" => matches!(change, UnitChange::Stored { .. }),
            other => panic!("pattern not covered by this test: {other}"),
        };
        assert!(ok, "{op} {path} {value:?} → {change:?}");
        seen.insert(pat);
    }
    // The recording covers knobs, footswitches, model changes, loads and stores.
    for must in [
        "np preset/fxc/N/ENABLE",
        "np preset/fxc/N/fx/name",
        "np preset/PRS LEVL",
        "np system/MASTERVOL",
        "cm banks/user/N",
        "cm banks/factory/N",
        "cm preset",
    ] {
        assert!(seen.contains(must), "the recording has no {must}");
    }
}

/// Replayed on a preset with the same chain, every value lands on an existing parameter, and the
/// preset ends with the last value the unit sent for each.
#[test]
fn replay_applies_every_value() {
    let mut preset = DevicePreset::from_value(serde_json::from_str(PRESET).unwrap()).unwrap();
    let mut last = std::collections::BTreeMap::new();
    let (mut changed, mut same) = (0, 0);
    for (op, path, value) in recording() {
        match classify(&op, &path, value.as_ref()) {
            UnitChange::Value { path, value } => {
                match apply_value(&mut preset, &path, &value) {
                    Applied::Changed => changed += 1,
                    Applied::Same => same += 1,
                    Applied::Missing => panic!("{path} is not in the preset"),
                }
                last.insert(path, value);
            }
            // The editor reads the buffer again. This test keeps the parameters and takes the name.
            UnitChange::Reread("model") => {
                let rel = path.trim_start_matches("preset/");
                let v = value.expect("model name");
                assert_eq!(apply_value(&mut preset, rel, &v), Applied::Changed, "{rel}");
            }
            _ => {}
        }
    }
    assert!(changed > 100, "changed {changed}, same {same}");
    for (path, v) in &last {
        assert_eq!(value_at(&preset, path), Some(v), "{path}");
    }
    assert_eq!(value_at(&preset, "fxc/5/fx/name"), Some(&Value::from("amp.DIG FUZZ")));
}
