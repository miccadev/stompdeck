// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tests of Backup all
// Copyright (C) 2026 Micca Dev
//
// Tests of the Backup all dialog and the files it writes. A backup never overwrites a file, and
// a slot that cannot be read is reported.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::Path;

use super::super::link::Failure;
use super::*;

/// Each step of the backup dialog shows its own buttons, and Close is the primary one.
#[test]
fn backup_buttons_per_step() {
    use crate::overlays::{BackupStep, backup_buttons};
    let labels = |s, r| backup_buttons(s, r).iter().map(|b| b.1.label()).collect::<Vec<_>>();
    assert_eq!(labels(BackupStep::Ready, true), ["Cancel", "Start backup"]);
    assert!(!backup_buttons(BackupStep::Ready, false)[1].2, "no unit: Start backup disabled");
    assert_eq!(labels(BackupStep::Reading, true), ["Cancel"]);
    assert_eq!(labels(BackupStep::Done, true), ["Show in folder", "Close"]);
    assert_eq!(labels(BackupStep::Failed, true), ["Retry failed", "Close"]);
    assert_eq!(labels(BackupStep::WriteError, true), ["Close"]);
    for step in [BackupStep::Done, BackupStep::Failed, BackupStep::WriteError] {
        let b = backup_buttons(step, true);
        assert_eq!(
            b.last().map(|b| (b.0, b.1)),
            Some((crate::widgets::controls::BtnKind::Primary, crate::overlays::BackupButton::Close))
        );
    }
}

/// A backup never overwrites a file and remembers its folder. A slot that cannot be read fails
/// the backup before anything is written.
#[test]
fn backup_dialog_steps_and_naming() {
    let (ctx, mut app, mut frame) = headless_with_preset();
    ctx.enable_accesskit();
    // Fill the bank, as the fixture file has fewer than 99 presets.
    let any = app.lib.user.iter().find_map(|s| s.preset.clone()).unwrap();
    for slot in app.lib.user.iter_mut().filter(|s| s.preset.is_none()) {
        slot.preset = Some(any.clone());
        slot.fresh = true;
    }
    let dir = std::env::temp_dir().join(format!("stompdeck-backup-dlg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("user-bank-2026-03-07.rp360b").to_string_lossy().into_owned();

    app.dialog = Some(Dialog::Backup { path: path.clone(), started: false });
    let out = frames(&ctx, &mut app, &mut frame, 3);
    let b = button_labels(&out);
    assert!(b.contains(&"Start backup".into()) && b.contains(&"Cancel".into()), "{b:?}");
    assert_eq!(app.backup_step(false), crate::overlays::BackupStep::Ready);

    // With every slot cached the backup finishes at once.
    app.dialog = Some(Dialog::Backup { path: path.clone(), started: true });
    app.apply(Action::StartBackup(path.clone()));
    assert_eq!(app.backup_step(true), crate::overlays::BackupStep::Done);
    assert!(Path::new(&path).is_file());
    assert_eq!(app.last_backup_dir.as_deref(), Some(dir.as_path()));
    assert!(app.toasts.is_empty(), "the dialog shows it (no toast)");
    let out = frames(&ctx, &mut app, &mut frame, 3);
    let b = button_labels(&out);
    assert!(b.contains(&"Show in folder".into()) && b.contains(&"Close".into()), "{b:?}");
    assert!(!b.contains(&"Start backup".into()), "never again after done: {b:?}");

    // The same name again leaves the first file alone.
    let before = std::fs::read(&path).unwrap();
    app.apply(Action::StartBackup(path.clone()));
    let second = dir.join("user-bank-2026-03-07 (2).rp360b");
    assert_eq!(app.backup_done.as_ref().map(|d| d.0.clone()), Some(second.to_string_lossy().into_owned()));
    assert!(second.is_file());
    assert_eq!(std::fs::read(&path).unwrap(), before);

    // The next backup proposes a free dated name in the remembered folder.
    let proposal = PathBuf::from(app.default_backup_path());
    assert_eq!(proposal.parent(), Some(dir.as_path()));
    assert!(!proposal.exists());
    let name = proposal.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("user-bank-20") && name.ends_with(".rp360b"), "{name}");

    // A slot that cannot be read leads to the failed step, and nothing is written.
    app.lib.user[4].preset = None;
    app.lib.user[4].error = Some("timed out".into());
    let third = dir.join("user-bank-2026-03-07 (3).rp360b");
    app.apply(Action::StartBackup(path.clone()));
    // The editor is offline, so fail the slot read as a timeout would.
    app.on_failed(&Request::ReadContainer("banks/user/4".into()), Failure::TimedOut);
    assert_eq!(app.backup_step(true), crate::overlays::BackupStep::Failed);
    assert_eq!(app.backup_failed.as_deref(), Some(&[4][..]));
    assert!(!third.exists(), "nothing written");
    let out = frames(&ctx, &mut app, &mut frame, 3);
    let b = button_labels(&out);
    assert!(b.contains(&"Retry failed".into()) && b.contains(&"Close".into()), "{b:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
