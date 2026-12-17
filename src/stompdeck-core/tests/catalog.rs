// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — device catalogue tests
// Copyright (C) 2026 Micca Dev
//
// Checks that the device catalogue compiled into the program parses, is consistent and holds
// only the fields of its schema.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Tests for the shipped device catalogue in `assets/catalog/device-catalog.json`.

use serde_json::Value;
use stompdeck_core::model::{CATALOG_JSON, Catalog, ValueFormat};

fn walk<'a>(v: &'a Value, path: &str, out: &mut Vec<(String, &'a Value)>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                out.push((format!("{path}/{k}"), x));
                walk(x, &format!("{path}/{k}"), out);
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                walk(x, &format!("{path}/{i}"), out);
            }
        }
        _ => {}
    }
}

/// The fields each level of the catalogue may have, matching `model::Catalog` and its parts.
fn known_fields(path: &str) -> Option<&'static [&'static str]> {
    let depth: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    Some(match depth.as_slice() {
        [] => &["schema", "about", "chain", "enums", "blocks"],
        ["chain"] => &["max_blocks", "one_block_per_type", "reorderable", "amp_position_movable"],
        ["blocks", _] => &["block", "wire_prefix", "models"],
        ["blocks", _, "models", _] => &[
            "display_name",
            "device_address",
            "wire_name",
            "cabinet_param_value",
            "default_cabinet",
            "params",
        ],
        ["blocks", _, "models", _, "params", _] => &[
            "address",
            "default",
            "raw_min",
            "raw_max",
            "units",
            "enum",
            "format",
            "measured",
            "not_on_unit",
            "hz_table",
        ],
        ["blocks", _, "models", _, "params", _, "format"] => {
            &["kind", "scale", "offset", "decimals", "unit", "bipolar", "hold_at", "center"]
        }
        _ => return None,
    })
}

#[test]
fn shipped_catalog_has_only_known_fields() {
    let v: Value = serde_json::from_str(CATALOG_JSON).unwrap();
    let mut all = vec![(String::new(), &v)];
    walk(&v, "", &mut all);
    for (path, x) in &all {
        let (Some(obj), Some(known)) = (x.as_object(), known_fields(path)) else { continue };
        for key in obj.keys() {
            assert!(known.contains(&key.as_str()), "unknown field {path}/{key}");
        }
    }
}

#[test]
fn shipped_catalog_is_consistent() {
    let c = Catalog::shipped();
    assert_eq!(c.schema.as_deref(), Some("stompdeck-device-catalog/1"));
    assert_eq!(c.blocks.len(), 11);
    assert_eq!(c.model_count(), 167);
    let params: usize = c.blocks.iter().flat_map(|b| &b.models).map(|m| m.params.len()).sum();
    assert_eq!(params, 749);
    for b in &c.blocks {
        for m in &b.models {
            for p in &m.params {
                if let Some(labels) = c.enum_labels(p) {
                    let span = usize::try_from(p.raw_max - p.raw_min + 1).unwrap();
                    assert_eq!(
                        labels.len(),
                        span,
                        "{}/{}: one label per raw value",
                        m.display_name,
                        p.address
                    );
                } else {
                    assert!(p.enum_ref.is_none(), "{}/{}: unknown enum", m.display_name, p.address);
                }
                if p.address == "CABINET" {
                    assert_eq!(p.format, Some(ValueFormat::Cabinet), "{}", m.display_name);
                }
            }
        }
    }
    let cabs = c.blocks.iter().find(|b| b.block == "cabinet").unwrap();
    let idx: Vec<i64> = cabs.models.iter().filter_map(|m| m.cabinet_param_value).collect();
    assert_eq!(idx, (0..27).collect::<Vec<_>>(), "cabinet list 0–26 in order");
    for amp in c.blocks.iter().filter(|b| b.block == "amp").flat_map(|b| &b.models) {
        let cab = amp.param("CABINET").expect("amps list CABINET");
        if cab.not_on_unit {
            assert!(!amp.extra.contains_key("default_cabinet"), "{}", amp.display_name);
        } else {
            let d = amp.extra.get("default_cabinet").and_then(Value::as_str).expect("default cabinet");
            assert!(
                cabs.models.iter().any(|m| m.device_address.as_deref() == Some(d)),
                "{}: {d}",
                amp.display_name
            );
        }
    }
}
