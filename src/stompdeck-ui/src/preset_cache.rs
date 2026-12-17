// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — saved copies of the unit's preset banks
// Copyright (C) 2026 Micca Dev
//
// Keeps the unit's user and factory banks on disk, so the app can show them at once on the next
// start instead of reading 99 presets from the unit every time. The factory bank never changes,
// so it is saved once per model and firmware version. The user bank is checked against the unit
// on every connect, and only changed presets are read again.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Saved banks in `%LOCALAPPDATA%\Stompdeck\cache\`: `user-bank.json` and
//! `factory-<model>-<firmware>.json`.
//!
//! The file format is `{"format":1,"kind":"user"|"factory","model":"RP360XP","firmware":"1.3.0",
//! "slots":[<preset>|null, …]}` with each preset as the unit sends it.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use stompdeck_core::files::save_atomic;
use stompdeck_core::model::DevicePreset;

const FORMAT: u64 = 1;

/// One saved bank.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SavedBank {
    /// Root `ID` of the unit it came from, such as `RP360XP`.
    pub model: Option<String>,
    /// Firmware version, such as `1.3.0`.
    pub firmware: Option<String>,
    /// Presets by slot, `None` where the preset is not known.
    pub slots: Vec<Option<DevicePreset>>,
}

impl SavedBank {
    /// How many slots hold a preset.
    pub fn known(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }
}

pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("cache")
}

/// The saved user bank.
pub fn user_path(dir: &Path) -> PathBuf {
    dir.join("user-bank.json")
}

/// The saved factory bank of `model` with firmware `firmware`.
pub fn factory_path(dir: &Path, model: &str, firmware: &str) -> PathBuf {
    dir.join(format!("factory-{}-{}.json", file_part(model), file_part(firmware)))
}

/// Keeps only letters, digits, `.` and `-`, as the model and version come from the unit.
fn file_part(s: &str) -> String {
    let out: String =
        s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
    if out.is_empty() { "unknown".into() } else { out }
}

/// The file text for `bank`, with `kind` either "user" or "factory".
pub fn to_json(kind: &str, bank: &SavedBank) -> String {
    let slots: Vec<Value> =
        bank.slots.iter().map(|s| s.as_ref().map_or(Value::Null, DevicePreset::to_value)).collect();
    json!({
        "format": FORMAT,
        "kind": kind,
        "model": bank.model,
        "firmware": bank.firmware,
        "slots": slots,
    })
    .to_string()
}

/// Reads a file written by [`to_json`] and checks its kind. A slot that does not parse is `None`.
pub fn parse(kind: &str, text: &str) -> Result<SavedBank, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if v.get("format").and_then(Value::as_u64) != Some(FORMAT) {
        return Err("the file has an unknown format".into());
    }
    if v.get("kind").and_then(Value::as_str) != Some(kind) {
        return Err(format!("the file is not a saved {kind} bank"));
    }
    let text_of = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let slots = v
        .get("slots")
        .and_then(Value::as_array)
        .ok_or("the file has no slots")?
        .iter()
        .map(|s| if s.is_null() { None } else { DevicePreset::from_value(s.clone()).ok() })
        .collect();
    Ok(SavedBank { model: text_of("model"), firmware: text_of("firmware"), slots })
}

/// Reads the file at `path` with [`parse`].
pub fn load(kind: &str, path: &Path) -> Result<SavedBank, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse(kind, &text)
}

/// The next snapshot number for [`write_latest`]. Numbers count up within the process.
pub fn next_seq() -> u64 {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Writes snapshot `seq` of `path` unless a later snapshot is already on disk, so writes from
/// several threads never leave an older copy behind.
pub fn write_latest(path: &Path, text: &str, seq: u64) -> std::io::Result<bool> {
    static LATEST: std::sync::Mutex<Vec<(PathBuf, u64)>> = std::sync::Mutex::new(Vec::new());
    let mut latest = LATEST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match latest.iter_mut().find(|(p, _)| p == path) {
        Some((_, s)) if *s > seq => return Ok(false),
        Some((_, s)) => *s = seq,
        None => latest.push((path.to_path_buf(), seq)),
    }
    save_atomic(path, text.as_bytes()).map(|()| true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(name: &str, fm: i64) -> DevicePreset {
        DevicePreset::from_value(
            json!({"name": name, "PRS LEVL": 99, "FACTMODIFY": fm, "fxc": {}, "ctrls": {}}),
        )
        .expect("preset")
    }

    #[test]
    fn round_trip_keeps_slots_model_and_firmware() {
        let bank = SavedBank {
            model: Some("RP360XP".into()),
            firmware: Some("1.3.0".into()),
            slots: vec![Some(preset("Porch Light", 2)), None, Some(preset("Cool Sky", 0))],
        };
        let back = parse("user", &to_json("user", &bank)).expect("parse");
        assert_eq!(back, bank);
        assert_eq!(back.known(), 2);
        assert!(parse("factory", &to_json("user", &bank)).is_err(), "kind is checked");
        assert!(parse("user", "{\"format\":9}").is_err());
        // A file with a key this version does not write is still read.
        let older = to_json("user", &bank).replacen('{', "{\"sync_token\":null,", 1);
        assert_eq!(parse("user", &older).expect("older file"), bank);
    }

    #[test]
    fn factory_file_name_is_safe() {
        let d = Path::new("c");
        assert_eq!(factory_path(d, "RP360XP", "1.3.0"), d.join("factory-RP360XP-1.3.0.json"));
        assert_eq!(factory_path(d, "a/b\\c:", ""), d.join("factory-a_b_c_-unknown.json"));
    }

    #[test]
    fn atomic_write_replaces_the_file() {
        let dir = std::env::temp_dir().join(format!("stompdeck-cache-test-{}", std::process::id()));
        let path = user_path(&dir);
        save_atomic(&path, b"one").expect("write");
        save_atomic(&path, b"two").expect("write");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "two");
        assert!(!path.with_extension("json.tmp").exists());
        // An older snapshot written after a newer one is skipped.
        let (old, new) = (next_seq(), next_seq());
        assert!(write_latest(&path, "new", new).expect("write"));
        assert!(!write_latest(&path, "old", old).expect("write"));
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "new");
        let _ = std::fs::remove_dir_all(dir);
    }
}
