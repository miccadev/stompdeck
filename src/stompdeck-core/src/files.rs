// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — preset file formats
// Copyright (C) 2026 Micca Dev
//
// Reads and writes .rp360p files, which hold one preset, and .rp360b files, which back up the
// whole user bank.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Preset file formats.
//!
//! * `.rp360p` holds one preset as bare JSON text, with no header or checksum.
//! * `.rp360b` holds the 99 user presets. Each is bare JSON text followed by `\n` and the
//!   separator `##`. There is no header, count or checksum.
//!
//! A preset name may contain `##` itself, so the reader joins sections until the text
//! parses as a JSON object, which also accepts records without the newline. The writer always
//! adds the newline, so readers that rely on it accept its files too. Text is read as UTF-8 and
//! falls back to Latin-1, since files from other tools may use a local 8-bit encoding.

use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

use crate::model::{DevicePreset, PresetError};

/// Ends every record of a `.rp360b` file.
pub const BACKUP_SEPARATOR: &str = "##";

/// A UTF-8 byte-order mark, which some editors put at the start of a text file.
const BOM: char = '\u{feff}';

/// Why a preset or backup file could not be read or written.
#[derive(Debug)]
pub enum FileError {
    /// Reading or writing the file failed.
    Io(std::io::Error),
    /// The text is not valid JSON.
    Json(serde_json::Error),
    /// The JSON is not a preset.
    Preset(PresetError),
    /// A backup record is not a preset. `index` counts from 0.
    BadRecord { index: usize },
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileError::Io(e) => write!(f, "I/O error: {e}"),
            FileError::Json(e) => write!(f, "invalid preset JSON: {e}"),
            FileError::Preset(e) => write!(f, "invalid preset: {e}"),
            FileError::BadRecord { index } => {
                write!(f, "backup record {} is not valid preset JSON", index + 1)
            }
        }
    }
}

impl std::error::Error for FileError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            FileError::Io(e) => Some(e),
            FileError::Json(e) => Some(e),
            FileError::Preset(e) => Some(e),
            FileError::BadRecord { .. } => None,
        }
    }
}

impl From<std::io::Error> for FileError {
    fn from(e: std::io::Error) -> Self {
        FileError::Io(e)
    }
}

impl From<serde_json::Error> for FileError {
    fn from(e: serde_json::Error) -> Self {
        FileError::Json(e)
    }
}

impl From<PresetError> for FileError {
    fn from(e: PresetError) -> Self {
        FileError::Preset(e)
    }
}

/// Writes `bytes` to `path` so that the file is always either the old one or the new one.
///
/// The bytes go to a temporary file next to it, named `<name>.tmp-<pid>-<n>`, which is flushed to
/// disk and then renamed over `path`. On an error the temporary file is removed and `path` is left
/// as it was.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let Some(name) = path.file_name() else {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "the path has no file name"));
    };
    let mut tmp_name = name.to_os_string();
    tmp_name.push(format!(".tmp-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let tmp = path.with_file_name(tmp_name);
    let written = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp).and_then(|mut f| {
        f.write_all(bytes)?;
        f.sync_all()
    });
    let result = written.and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Like [`write_atomic`], and creates the file's folder first. Writes through this function take
/// turns within the process, since saves run on short-lived threads and at exit.
pub fn save_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    write_atomic(path, bytes)
}

/// Parses `.rp360p` text. A leading byte-order mark is ignored.
pub fn parse_preset(text: &str) -> Result<DevicePreset, FileError> {
    let v: Value = serde_json::from_str(text.trim_start_matches(BOM))?;
    Ok(DevicePreset::from_value(v)?)
}

/// Reads a `.rp360p` file as UTF-8, or as Latin-1 if it is not valid UTF-8.
pub fn read_preset_file(path: impl AsRef<Path>) -> Result<DevicePreset, FileError> {
    parse_preset(&crate::utf8_or_latin1(&std::fs::read(path)?))
}

/// Writes a `.rp360p` file through [`write_atomic`].
pub fn write_preset_file(path: impl AsRef<Path>, p: &DevicePreset) -> Result<(), FileError> {
    Ok(write_atomic(path.as_ref(), p.to_json().as_bytes())?)
}

/// Parses `.rp360b` text into presets in slot order. A leading byte-order mark is ignored.
pub fn parse_backup(text: &str) -> Result<Vec<DevicePreset>, FileError> {
    let text = text.trim_start_matches(BOM);
    let mut out = Vec::new();
    let mut acc = String::new();
    for section in text.split(BACKUP_SEPARATOR) {
        if !acc.is_empty() {
            acc.push_str(BACKUP_SEPARATOR);
        }
        acc.push_str(section);
        if acc.trim().is_empty() {
            acc.clear();
            continue;
        }
        if let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(&acc) {
            out.push(DevicePreset::from_value(v)?);
            acc.clear();
        }
    }
    if !acc.trim().is_empty() {
        return Err(FileError::BadRecord { index: out.len() });
    }
    Ok(out)
}

/// Serialises presets as `.rp360b` text.
pub fn backup_to_text(presets: &[DevicePreset]) -> String {
    let mut s = String::new();
    for p in presets {
        s.push_str(&p.to_json());
        s.push('\n');
        s.push_str(BACKUP_SEPARATOR);
    }
    s
}

/// Reads a `.rp360b` file as UTF-8, or as Latin-1 if it is not valid UTF-8.
pub fn read_backup_file(path: impl AsRef<Path>) -> Result<Vec<DevicePreset>, FileError> {
    parse_backup(&crate::utf8_or_latin1(&std::fs::read(path)?))
}

/// Writes a `.rp360b` file through [`write_atomic`].
pub fn write_backup_file(path: impl AsRef<Path>, presets: &[DevicePreset]) -> Result<(), FileError> {
    Ok(write_atomic(path.as_ref(), backup_to_text(presets).as_bytes())?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Catalog;

    /// A hand-made bank of made-up presets, as `bank.rp360b` and the same presets as `bank.json`.
    fn fixture(ext: &str) -> std::path::PathBuf {
        crate::test_util::fixture(&format!("bank.{ext}"))
    }

    fn fixture_json_presets() -> Vec<Value> {
        let text = std::fs::read_to_string(fixture("json")).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        v["presets"].as_array().unwrap().clone()
    }

    #[test]
    fn backup_rp360b_loads_and_round_trips() {
        let presets = read_backup_file(fixture("rp360b")).unwrap();
        assert_eq!(presets.len(), 5);
        let expected = fixture_json_presets();
        for (p, e) in presets.iter().zip(&expected) {
            assert_eq!(&p.to_value(), e, "preset {:?}", p.name());
        }
        // Writing and reading back is lossless.
        let again = parse_backup(&backup_to_text(&presets)).unwrap();
        assert_eq!(again, presets);
    }

    #[test]
    fn backup_presets_round_trip_and_map_to_catalog() {
        let catalog = Catalog::shipped();
        for v in fixture_json_presets() {
            let p = DevicePreset::from_value(v.clone()).unwrap();
            assert_eq!(p.to_value(), v);
            // .rp360p text round trip.
            assert_eq!(parse_preset(&p.to_json()).unwrap(), p);
            for slot in p.chain() {
                let wire = slot.wire_name.as_deref().expect("every slot has a model name");
                let (_, m) = catalog.model_by_wire_name(wire).unwrap_or_else(|| panic!("unmapped {wire}"));
                for (k, _) in &slot.params {
                    let def =
                        m.param(k).unwrap_or_else(|| panic!("{wire}: parameter {k} is not in the catalogue"));
                    assert!(!def.not_on_unit, "{wire}: {k} is not on the unit");
                }
            }
            for c in p.controllers() {
                if let Some(t) = c.target {
                    assert!(t.starts_with("preset/fxc/"), "{t}");
                }
            }
        }
    }

    #[test]
    fn separator_inside_name_and_newline_records() {
        let a = parse_preset(r#"{"name":"A##B","fxc":{}}"#).unwrap();
        let b = parse_preset(r#"{"name":"C","fxc":{}}"#).unwrap();
        let text = backup_to_text(&[a.clone(), b.clone()]);
        assert_eq!(text, "{\"name\":\"A##B\",\"fxc\":{}}\n##{\"name\":\"C\",\"fxc\":{}}\n##");
        assert_eq!(parse_backup(&text).unwrap(), vec![a.clone(), b]);
        assert!(matches!(parse_backup("{\"name\":"), Err(FileError::BadRecord { index: 0 })));
    }

    /// A backup saved by an editor that adds a byte-order mark still loads.
    #[test]
    fn backup_with_a_byte_order_mark() {
        let text = backup_to_text(&[parse_preset(r#"{"name":"A","fxc":{}}"#).unwrap()]);
        let with_bom = format!("\u{feff}{text}");
        assert_eq!(parse_backup(&with_bom).unwrap(), parse_backup(&text).unwrap());
        assert_eq!(parse_backup(&with_bom).unwrap().len(), 1);
    }

    #[test]
    fn error_display_and_source() {
        use std::error::Error as _;
        let e = FileError::from(PresetError::NotObject);
        assert_eq!(e.to_string(), "invalid preset: preset JSON is not an object");
        assert!(e.source().is_some());
        let e = FileError::BadRecord { index: 3 };
        assert_eq!(e.to_string(), "backup record 4 is not valid preset JSON");
        assert!(e.source().is_none());
    }

    #[test]
    fn write_atomic_replaces_the_file_and_leaves_no_temporary_file() {
        let dir = std::env::temp_dir().join(format!("stompdeck-write-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.rp360p");
        write_atomic(&path, b"old").unwrap();
        write_atomic(&path, b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        let names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from("a.rp360p")]);
        // A missing folder gives an error and leaves nothing behind.
        assert!(write_atomic(&dir.join("missing").join("b.rp360p"), b"x").is_err());
        assert!(write_atomic(Path::new(""), b"x").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn latin1_fallback() {
        assert_eq!(crate::utf8_or_latin1(&[b'a', 0xE9]), "a\u{e9}");
    }
}
