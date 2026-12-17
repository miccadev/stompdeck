// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — app settings
// Copyright (C) 2026 Micca Dev
//
// The app's settings, such as zoom, motion, start options and remembered folders, and the file
// they are kept in.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Settings live in `%LOCALAPPDATA%\Stompdeck\settings.json`. A copy in an older data folder is
//! copied over once by `app::migrate_settings`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The app's settings as saved in `settings.json`. Unknown keys are ignored and missing ones take
/// their defaults.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// `None` means automatic.
    pub ui_scale: Option<f32>,
    /// Skips fades, pulses and sweeps or holds them still.
    pub reduce_motion: bool,
    /// Picker window places, keyed by "amp", "cab" or "pedal".
    pub pickers: std::collections::BTreeMap<String, PickerPlace>,
    /// Ask GitHub for a newer version once at start. Until the user chooses, the installer's
    /// `install-defaults.json` decides, and without that file the check is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check_updates_at_start: Option<bool>,
    /// Look for the unit and connect at start. On unless the user turns it off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connect_at_start: Option<bool>,
    /// The version the user chose to skip. A later version shows the update pill again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped_version: Option<String>,
    /// Where the last backup went. "Backup all" starts there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_backup_dir: Option<String>,
    /// Where Save as wrote last. Its dialog starts there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_save_dir: Option<String>,
    /// Where Export wrote last. Its dialog starts there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_export_dir: Option<String>,
    /// The default folder for files chosen in the settings. `None` means `Documents\Stompdeck`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files_folder: Option<String>,
    /// Last folder and window size of the file dialog, keyed by action such as "open".
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub file_dialogs: std::collections::BTreeMap<String, DialogPlace>,
    /// The folders the file dialogs used last, newest first. The sidebar shows five.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent_folders: Vec<String>,
}

/// Remembered folder and window size of the file dialog of one action.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DialogPlace {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    /// Window size in points.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<[f32; 2]>,
}

/// Remembered place of a picker window.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PickerPlace {
    /// Top-left corner in points.
    pub pos: Option<[f32; 2]>,
    /// Docked over the editor row rather than floating.
    pub docked: bool,
}

/// `settings.json` in the app's data folder.
pub fn settings_path() -> PathBuf {
    crate::app::data_dir().join("settings.json")
}

#[cfg(test)]
thread_local! {
    /// The settings file of the current test thread. Tests never touch the user's file, and
    /// with `None` they get the defaults and nothing is saved.
    pub static TEST_FILE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// The user's settings file, or in tests the one set in `TEST_FILE`.
fn settings_file() -> Option<PathBuf> {
    #[cfg(test)]
    return TEST_FILE.with(|f| f.borrow().clone());
    #[cfg(not(test))]
    Some(settings_path())
}

impl Settings {
    /// Loads the saved settings, or the defaults if there are none. A damaged file is first kept
    /// as `settings.json.bad`, unless one is already there, so the next save does not destroy
    /// what the user had.
    pub fn load() -> Self {
        settings_file().map_or_else(Self::default, |path| Self::load_from(&path))
    }

    /// [`Settings::load`] from `path`.
    fn load_from(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else { return Self::default() };
        serde_json::from_str(&text).unwrap_or_else(|_| {
            let bad = path.with_extension("json.bad");
            if !bad.exists() {
                let _ = std::fs::copy(path, bad);
            }
            Self::default()
        })
    }

    /// Writes the settings file through a temporary file, so a crash or a full disk never
    /// leaves half a file. A failed write is not reported because the next change saves again.
    pub fn save(&self) {
        if let Some(path) = settings_file() {
            let _ = self.save_to(&path);
        }
    }

    /// [`Settings::save`] to `path`.
    fn save_to(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        stompdeck_core::files::save_atomic(path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip() {
        let s = Settings { ui_scale: Some(1.25), reduce_motion: true, ..Default::default() };
        let j = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&j).unwrap(), s);
        assert_eq!(serde_json::from_str::<Settings>("{}").unwrap(), Settings::default());
        // Unknown keys are read without error and not written back.
        for old in [r#"{"reduce_motion":true,"allow_writes":false}"#, r#"{"allow_writes":true}"#] {
            let s: Settings = serde_json::from_str(old).unwrap();
            assert!(!serde_json::to_string(&s).unwrap().contains("allow_writes"), "{old}");
        }
        // The update check keys stay out of the file until they are set.
        let s = Settings {
            check_updates_at_start: Some(false),
            skipped_version: Some("0.0.2".into()),
            ..Default::default()
        };
        let j = serde_json::to_string(&s).unwrap();
        assert!(
            j.contains(r#""check_updates_at_start":false"#) && j.contains(r#""skipped_version":"0.0.2""#)
        );
        assert_eq!(serde_json::from_str::<Settings>(&j).unwrap(), s);
        let j = serde_json::to_string(&Settings::default()).unwrap();
        assert!(!j.contains("check_updates_at_start") && !j.contains("skipped_version"), "{j}");
    }

    /// A damaged settings file is kept once as `settings.json.bad`, and saves are atomic.
    #[test]
    fn damaged_settings_file_is_kept_and_saves_are_atomic() {
        let dir = std::env::temp_dir().join(format!("stompdeck-settings-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        let bad = dir.join("settings.json.bad");
        let set = |p: Option<PathBuf>| TEST_FILE.with(|f| *f.borrow_mut() = p);
        set(Some(path.clone()));

        assert_eq!(Settings::load(), Settings::default(), "no file: defaults");
        let s = Settings { ui_scale: Some(1.5), ..Default::default() };
        s.save();
        assert_eq!(Settings::load(), s);
        assert!(!path.with_extension("json.tmp").exists());

        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(Settings::load(), Settings::default());
        assert_eq!(std::fs::read_to_string(&bad).unwrap(), "{ not json", "the damaged file is kept");
        std::fs::write(&path, "second damage").unwrap();
        assert_eq!(Settings::load(), Settings::default());
        assert_eq!(std::fs::read_to_string(&bad).unwrap(), "{ not json", "the first copy stays");

        s.save();
        assert_eq!(Settings::load(), s, "a save replaces the damaged file");
        set(None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
