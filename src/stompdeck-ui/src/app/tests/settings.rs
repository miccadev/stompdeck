// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tests of the data folder
// Copyright (C) 2026 Micca Dev
//
// Tests of the data folder and the one-time copy of the settings from the former folder, which
// is left as it was.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use super::super::settings::{link_state_path, migrate_settings};
use super::super::startup::txid_seed;
use super::*;

/// Settings and link state are copied once from an older data folder to `Stompdeck\`, and the
/// older folder stays as it was.
#[test]
fn settings_migrate_once_and_keep_the_old_folder() {
    let root = std::env::temp_dir().join(format!("stompdeck-migrate-{}-{}", std::process::id(), txid_seed()));
    let (old, new) = (root.join("Older"), root.join("Stompdeck"));
    std::fs::create_dir_all(&old).unwrap();
    let settings = r#"{"ui_scale":1.25,"reduce_motion":true,"pickers":{"amp":{"pos":[457.5,369.25],"docked":false},"pedal":{"pos":null,"docked":true}}}"#;
    let old_files = [
        ("settings.json", settings),
        ("link-state.json", r#"{"last_rx_txid":869}"#),
        ("stompdeck.log", "old log\n"),
    ];
    for (f, text) in old_files {
        std::fs::write(old.join(f), text).unwrap();
    }
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap();

    // The first start copies the files with picker places intact and leaves the log behind.
    let line = migrate_settings(&old, &new).unwrap().expect("migration due");
    assert!(
        line.contains("link-state.json, settings.json") && line.contains("older folder is kept"),
        "{line}"
    );
    assert_eq!(read(new.join("settings.json")), settings);
    assert_eq!(read(new.join("link-state.json")), r#"{"last_rx_txid":869}"#);
    assert!(!new.join("stompdeck.log").exists());
    let s: crate::settings::Settings = serde_json::from_str(&read(new.join("settings.json"))).unwrap();
    assert_eq!((s.ui_scale, s.reduce_motion), (Some(1.25), true));
    assert_eq!(s.pickers["amp"].pos, Some([457.5, 369.25]));
    assert!(s.pickers["pedal"].docked);
    // The old folder is unchanged.
    for (f, text) in old_files {
        assert_eq!(read(old.join(f)), text, "{f}");
    }

    // Later starts copy nothing, and the new settings win.
    std::fs::write(new.join("settings.json"), "{}").unwrap();
    assert_eq!(migrate_settings(&old, &new).unwrap(), None);
    assert_eq!(read(new.join("settings.json")), "{}");

    // Without old settings nothing happens and no folder is created.
    let fresh = root.join("Fresh");
    assert_eq!(migrate_settings(&root.join("missing"), &fresh).unwrap(), None);
    assert!(!fresh.exists());

    // A new folder that holds only a log, as a screenshot run leaves it, still gets the settings.
    let early = root.join("Early");
    std::fs::create_dir_all(&early).unwrap();
    std::fs::write(early.join("stompdeck.log"), "x").unwrap();
    assert!(migrate_settings(&old, &early).unwrap().is_some());
    assert_eq!(read(early.join("settings.json")), settings);

    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn data_folder_is_stompdeck() {
    assert!(data_dir().ends_with("Stompdeck"));
    assert_eq!(log_file_path(), data_dir().join("stompdeck.log"));
    assert_eq!(crate::settings::settings_path(), data_dir().join("settings.json"));
    assert_eq!(link_state_path(), data_dir().join("link-state.json"));
}
