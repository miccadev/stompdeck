// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — settings and the data folder
// Copyright (C) 2026 Micca Dev
//
// The folder where the app keeps its settings, link state and log, and the saving of settings
// when they change. Settings from older builds are copied over once.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::{Path, PathBuf};

use super::{EditorApp, ToastKind};

/// App data folder name under `%LOCALAPPDATA%`.
const DATA_DIR: &str = "Stompdeck";

/// The data folder of older builds, read once by [`migrate_data_dir`] and never changed.
const OLD_DATA_DIR: &str = "RP360XP";

/// Files the migration copies. `settings.json` comes last, so once it is in the new folder the
/// migration is done.
const MIGRATED_FILES: [&str; 2] = ["link-state.json", "settings.json"];

fn local_app_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

/// `%LOCALAPPDATA%\Stompdeck\`, or a folder in the temp directory if that is not set.
pub fn data_dir() -> PathBuf {
    local_app_data().join(DATA_DIR)
}

/// `%LOCALAPPDATA%\Stompdeck\stompdeck.log`.
pub fn log_file_path() -> PathBuf {
    data_dir().join("stompdeck.log")
}

/// Copies the settings and link state from `old` to `new` once, if only `old` has a
/// `settings.json`. The log stays behind and `old` is left as it is. Returns the line to log, or
/// `None` if there was nothing to do.
pub fn migrate_settings(old: &Path, new: &Path) -> Result<Option<String>, String> {
    if new.join("settings.json").exists() || !old.join("settings.json").is_file() {
        return Ok(None);
    }
    std::fs::create_dir_all(new).map_err(|e| format!("create {}: {e}", new.display()))?;
    let mut copied = Vec::new();
    for f in MIGRATED_FILES {
        let (src, dst) = (old.join(f), new.join(f));
        if src.is_file() && !dst.exists() {
            std::fs::copy(&src, &dst).map_err(|e| format!("copy {}: {e}", src.display()))?;
            copied.push(f);
        }
    }
    Ok(Some(format!(
        "settings copied from an older data folder to {} ({}), the older folder is kept",
        new.display(),
        copied.join(", ")
    )))
}

/// Runs [`migrate_settings`] from an older data folder into [`data_dir`]. The app calls it once at
/// start-up, and screenshots and tests never do.
pub fn migrate_data_dir() -> Result<Option<String>, String> {
    migrate_settings(&local_app_data().join(OLD_DATA_DIR), &data_dir())
}

impl EditorApp {
    /// Changes the UI scale setting, where `None` means Auto, and shows the new scale.
    pub fn set_ui_scale(&mut self, scale: Option<f32>) {
        self.ui_scale = scale.map(|z| z.clamp(crate::scale::MIN_ZOOM, crate::scale::MAX_ZOOM));
        let z = crate::scale::effective(&self.ctx, self.ui_scale);
        let what = match self.ui_scale {
            None => format!("Auto ({:.0} %)", z * 100.0),
            Some(s) if (s - z).abs() > 0.01 => format!("{:.0} % (window fits {:.0} %)", s * 100.0, z * 100.0),
            Some(s) => format!("{:.0} %", s * 100.0),
        };
        // Keep one scale toast, as key repeat would stack them.
        self.toasts.retain(|t| t.title != "UI scale");
        self.toast(ToastKind::Info, "UI scale", what, None);
    }

    /// Saves the settings if they changed this frame. Screenshots never save them.
    pub(super) fn save_settings_if_changed(&mut self) {
        fn path_string(p: &Option<PathBuf>) -> Option<String> {
            p.as_ref().map(|p| p.to_string_lossy().into_owned())
        }
        if self.preview().ppp.is_some() {
            return;
        }
        let now = crate::settings::Settings {
            ui_scale: self.ui_scale,
            reduce_motion: self.reduce_motion,
            pickers: self.picker_places.clone(),
            check_updates_at_start: self.update_pref,
            connect_at_start: (!self.connect_at_start).then_some(false),
            skipped_version: self.skipped_version.clone(),
            last_backup_dir: path_string(&self.last_backup_dir),
            last_save_dir: path_string(&self.last_save_dir),
            last_export_dir: path_string(&self.last_export_dir),
            files_folder: path_string(&self.files_folder),
            file_dialogs: self.dialog_places.clone(),
            recent_folders: self.recent_folders.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
        };
        if now != self.saved_settings {
            now.save();
            self.saved_settings = now;
        }
    }
}

/// The file that carries frame ids and other link state from one run to the next.
pub(super) fn link_state_path() -> PathBuf {
    data_dir().join("link-state.json")
}
