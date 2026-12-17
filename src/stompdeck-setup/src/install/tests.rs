// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tests of installing
// Copyright (C) 2026 Micca Dev
//
// Installs into a temporary folder, with the registry kept in memory and shortcuts written as
// small text files. Covers fresh installs, upgrades, file types, and cancelling or failing at
// every step.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use super::*;
use std::fs;
use std::path::PathBuf;

use crate::registry::{Existing, MemoryRegistry, Root, Value, Values, find_existing};
use crate::test_support::{FileShortcuts, OTHER_KEY, dirs_under, plan, snapshot, temp_root};

fn run(
    plan: &Plan,
    dirs: &KnownDirs,
    reg: &mut MemoryRegistry,
    sc: &mut FileShortcuts,
    cancel_at: Option<(u8, f32)>,
) -> Result<Vec<Progress>, Error> {
    let gate = Gate::default();
    let mut seen = Vec::new();
    let mut env = Env { dirs, registry: reg, shortcuts: sc, pace: Duration::ZERO };
    let r = install(plan, &mut env, &gate, &mut |p| {
        seen.push(p.clone());
        if let Some((step, at)) = cancel_at
            && p.step == step
            && p.fraction >= at
        {
            gate.cancel();
        }
    });
    r.map(|()| seen)
}

#[test]
fn fresh_install_writes_files_shortcut_and_entry() {
    let root = temp_root("fresh");
    let dirs = dirs_under(&root);
    let plan = plan(&dirs, Scope::User, "v1");
    let (mut reg, mut sc) = (MemoryRegistry::default(), FileShortcuts::default());
    let seen = run(&plan, &dirs, &mut reg, &mut sc, None).unwrap();
    for f in &plan.files {
        assert_eq!(fs::read(plan.dir.join(&f.name)).unwrap(), f.data);
    }
    assert_eq!(fs::read(plan.dir.join("uninstall.exe")).unwrap(), b"MZ uninstaller");
    let link = fs::read_to_string(dirs.start_menu_shortcut(Scope::User)).unwrap();
    assert_eq!(link, format!("{}|{}", plan.dir.join("stompdeck.exe").display(), plan.dir.display()));
    assert!(!dirs.desktop_shortcut(Scope::User).exists(), "desktop shortcut is off by default");
    let e = find_existing(&reg).unwrap();
    assert_eq!((e.scope, e.dir, e.version.as_str()), (Scope::User, plan.dir.clone(), brand::VERSION));
    let values = reg.read(Root::CurrentUser, UNINSTALL_KEY).unwrap().unwrap();
    let size = values.iter().find(|(k, _)| k == "EstimatedSize").unwrap();
    assert_eq!(size.1, Value::Dword(plan.total_bytes().div_ceil(1024) as u32));
    // The steps run from 1 to 4 in order, and the bar never goes back and ends full.
    let steps: Vec<u8> = seen.iter().map(|p| p.step).collect();
    assert!(steps.windows(2).all(|w| w[0] <= w[1]) && steps.first() == Some(&1) && steps.last() == Some(&4));
    assert!(seen.windows(2).all(|w| w[0].fraction <= w[1].fraction));
    assert_eq!(seen.last().unwrap().fraction, 1.0);
    assert!(seen.iter().any(|p| p.file == "stompdeck.exe"));
    // No backups left behind.
    assert!(snapshot(&root).iter().all(|(p, _)| !p.ends_with(".stompdeck-old")));
}

#[test]
fn all_users_install_uses_its_own_places() {
    let root = temp_root("allusers");
    let dirs = dirs_under(&root);
    let mut plan = plan(&dirs, Scope::AllUsers, "v1");
    plan.desktop = true;
    let (mut reg, mut sc) = (MemoryRegistry::default(), FileShortcuts::default());
    run(&plan, &dirs, &mut reg, &mut sc, None).unwrap();
    assert!(dirs.default_dir(Scope::AllUsers).join("stompdeck.exe").is_file());
    assert!(dirs.start_menu_shortcut(Scope::AllUsers).is_file());
    assert!(dirs.desktop_shortcut(Scope::AllUsers).is_file());
    assert!(reg.read(Root::LocalMachine, UNINSTALL_KEY).unwrap().is_some());
    assert!(reg.read(Root::CurrentUser, UNINSTALL_KEY).unwrap().is_none());
}

#[test]
fn upgrade_replaces_the_app_and_keeps_settings_and_choices() {
    let root = temp_root("upgrade");
    let dirs = dirs_under(&root);
    let (mut reg, mut sc) = (MemoryRegistry::default(), FileShortcuts::default());
    let mut old = plan(&dirs, Scope::User, "v1");
    old.desktop = true;
    run(&old, &dirs, &mut reg, &mut sc, None).unwrap();
    write_install_defaults(&old.dir, false).unwrap();
    let settings = dirs.settings_dir();
    fs::create_dir_all(settings.join("cache")).unwrap();
    fs::write(settings.join("settings"), "user settings").unwrap();
    fs::write(settings.join("cache").join("user.bank"), "bank").unwrap();
    let settings_before = snapshot(&settings);

    let new = plan(&dirs, Scope::User, "v2");
    run(&new, &dirs, &mut reg, &mut sc, None).unwrap();
    for f in &new.files {
        assert_eq!(fs::read(new.dir.join(&f.name)).unwrap(), f.data, "{} replaced", f.name);
    }
    assert_eq!(snapshot(&settings), settings_before, "settings folder untouched");
    assert_eq!(
        read_install_defaults(&new.dir),
        Some(false),
        "the earlier choice is kept until Done writes it"
    );
    assert!(!dirs.desktop_shortcut(Scope::User).exists(), "an unchosen shortcut of the earlier install goes");
    assert!(snapshot(&root).iter().all(|(p, _)| !p.ends_with(".stompdeck-old")), "no backups left");
}

/// A held gate stops the install at its next check, as while the cancel question is open. Once
/// released the install carries on, and cancelling while held takes everything back.
#[test]
fn a_held_install_waits_and_can_still_be_cancelled() {
    for cancel in [false, true] {
        let root = temp_root(&format!("hold-{cancel}"));
        let dirs = dirs_under(&root);
        let p = plan(&dirs, Scope::User, "v1");
        let gate = std::sync::Arc::new(Gate::default());
        gate.hold(true);
        let worker = {
            let (gate, dirs, p) = (gate.clone(), dirs.clone(), p.clone());
            std::thread::spawn(move || {
                let (mut reg, mut sc) = (MemoryRegistry::default(), FileShortcuts::default());
                let mut env =
                    Env { dirs: &dirs, registry: &mut reg, shortcuts: &mut sc, pace: Duration::ZERO };
                install(&p, &mut env, &gate, &mut |_| {})
            })
        };
        std::thread::sleep(Duration::from_millis(200));
        assert!(!worker.is_finished(), "held install must wait (cancel {cancel})");
        assert!(!p.dir.join(APP_EXE).exists(), "nothing copied while held");
        if cancel {
            gate.cancel();
        } else {
            gate.hold(false);
        }
        let r = worker.join().unwrap();
        if cancel {
            assert_eq!(r, Err(Error::Cancelled { rollback: Ok(()) }));
            assert!(!p.dir.exists());
        } else {
            assert_eq!(r, Ok(()));
            assert!(p.dir.join(APP_EXE).exists());
        }
    }
}

/// Cancelling at any step of a fresh install or an upgrade leaves the folders and the registry
/// exactly as they were.
#[test]
fn cancel_rolls_back_everything() {
    for (upgrade, file_types) in [(false, true), (false, false), (true, true), (true, false)] {
        for (step, at) in [(1u8, 0.0f32), (1, 0.35), (2, 0.0), (3, 0.0), (4, 0.0)] {
            let name = format!("cancel-{upgrade}-{file_types}-{step}-{}", (at * 100.0) as u32);
            let root = temp_root(&name);
            let dirs = dirs_under(&root);
            let (mut reg, mut sc) = (MemoryRegistry::default(), FileShortcuts::default());
            // Another program's values in a shared key are put back as they were, too.
            reg.set(Root::CurrentUser, OTHER_KEY, "Other.Preset", &Value::Str(String::new())).unwrap();
            if upgrade {
                let mut old = plan(&dirs, Scope::User, "v1");
                old.desktop = true;
                run(&old, &dirs, &mut reg, &mut sc, None).unwrap();
                write_install_defaults(&old.dir, false).unwrap();
            }
            fs::create_dir_all(dirs.settings_dir()).unwrap();
            fs::write(dirs.settings_dir().join("settings"), "kept").unwrap();
            let (files_before, reg_before) = (snapshot(&root), reg.keys.clone());
            let mut new = plan(&dirs, Scope::User, "v2");
            new.file_types = file_types;
            let r = run(&new, &dirs, &mut reg, &mut sc, Some((step, at)));
            assert_eq!(r, Err(Error::Cancelled { rollback: Ok(()) }), "{name}");
            assert_eq!(snapshot(&root), files_before, "files after cancel (upgrade {upgrade}, step {step})");
            assert_eq!(reg.keys, reg_before, "registry after cancel (upgrade {upgrade}, step {step})");
        }
    }
}

fn classes(reg: &MemoryRegistry, root: Root) -> Vec<(String, Values)> {
    let mut v: Vec<_> = reg
        .keys
        .iter()
        .filter(|((r, k), _)| *r == root && k.starts_with(assoc::CLASSES))
        .map(|((_, k), v)| (k.clone(), v.clone()))
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

/// With the box ticked, both file types go under the scope's hive and into its uninstall entry.
/// Unticked, nothing is written under Software\Classes.
#[test]
fn file_types_follow_the_choice_and_the_scope() {
    for scope in [Scope::User, Scope::AllUsers] {
        for ticked in [true, false] {
            let root = temp_root(&format!("types-{scope:?}-{ticked}"));
            let dirs = dirs_under(&root);
            let mut p = plan(&dirs, scope, "v1");
            p.file_types = ticked;
            let (mut reg, mut sc) = (MemoryRegistry::default(), FileShortcuts::default());
            run(&p, &dirs, &mut reg, &mut sc, None).unwrap();
            let (hive, other) = match scope {
                Scope::User => (Root::CurrentUser, Root::LocalMachine),
                Scope::AllUsers => (Root::LocalMachine, Root::CurrentUser),
            };
            // assoc::tests::registration_values_per_scope checks the values themselves.
            assert!(classes(&reg, other).is_empty(), "{scope:?}: nothing in the other hive");
            assert_eq!(classes(&reg, hive).is_empty(), !ticked, "{scope:?} ticked {ticked}");
            let e = find_existing(&reg).unwrap();
            assert_eq!(e.file_types, Some(ticked));
            assert_eq!(e.file_types_for_repair(), ticked);
            assert_eq!(e.file_types_for_upgrade(), ticked);
        }
    }
}

/// A repair takes the previous choice from the uninstall entry and leaves the registry as it was.
/// An install with no recorded choice is repaired without file types and upgraded with them.
#[test]
fn repair_keeps_the_earlier_file_type_choice() {
    for earlier in [true, false] {
        let root = temp_root(&format!("repair-types-{earlier}"));
        let dirs = dirs_under(&root);
        let (mut reg, mut sc) = (MemoryRegistry::default(), FileShortcuts::default());
        let mut first = plan(&dirs, Scope::User, "v1");
        first.file_types = earlier;
        run(&first, &dirs, &mut reg, &mut sc, None).unwrap();
        let before = reg.keys.clone();
        let mut repair = plan(&dirs, Scope::User, "v1");
        repair.file_types = find_existing(&reg).unwrap().file_types_for_repair();
        run(&repair, &dirs, &mut reg, &mut sc, None).unwrap();
        assert_eq!(reg.keys, before, "earlier choice {earlier}");
    }
    let old = Existing { scope: Scope::User, dir: PathBuf::new(), version: "0.0.0".into(), file_types: None };
    assert!(!old.file_types_for_repair());
    assert!(old.file_types_for_upgrade());
}

/// Unticking on an upgrade removes the previous install's file types but keeps another program's
/// values in the shared keys.
#[test]
fn unticking_on_upgrade_removes_only_ours() {
    let root = temp_root("untick");
    let dirs = dirs_under(&root);
    let (mut reg, mut sc) = (MemoryRegistry::default(), FileShortcuts::default());
    reg.set(Root::CurrentUser, OTHER_KEY, "Other.Preset", &Value::Str(String::new())).unwrap();
    let foreign = classes(&reg, Root::CurrentUser);
    run(&plan(&dirs, Scope::User, "v1"), &dirs, &mut reg, &mut sc, None).unwrap();
    assert_ne!(classes(&reg, Root::CurrentUser), foreign);
    let mut new = plan(&dirs, Scope::User, "v2");
    new.file_types = false;
    run(&new, &dirs, &mut reg, &mut sc, None).unwrap();
    assert_eq!(classes(&reg, Root::CurrentUser), foreign);
    assert_eq!(find_existing(&reg).unwrap().file_types, Some(false));
}

#[test]
fn an_error_rolls_back_and_says_what_failed() {
    let root = temp_root("error");
    let dirs = dirs_under(&root);
    let (mut reg, mut sc) = (MemoryRegistry::default(), FileShortcuts::default());
    sc.fail_on = Some(dirs.start_menu_shortcut(Scope::User));
    let before = snapshot(&root);
    let r = run(&plan(&dirs, Scope::User, "v1"), &dirs, &mut reg, &mut sc, None);
    match r {
        Err(Error::Failed { message, rollback: Ok(()) }) => {
            assert!(message.contains("Stompdeck Editor.lnk"), "{message}")
        }
        other => panic!("expected a failure, got {other:?}"),
    }
    assert_eq!(snapshot(&root), before);
    assert!(reg.keys.is_empty());
}

#[test]
fn install_defaults_file() {
    assert_eq!(install_defaults_json(true), "{\"check_updates_at_start\": true}\n");
    assert_eq!(install_defaults_json(false), "{\"check_updates_at_start\": false}\n");
    let root = temp_root("defaults");
    assert_eq!(read_install_defaults(&root), None);
    write_install_defaults(&root, true).unwrap();
    assert_eq!(read_install_defaults(&root), Some(true));
    write_install_defaults(&root, false).unwrap();
    assert_eq!(read_install_defaults(&root), Some(false));
    let names: Vec<_> = fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, [INSTALL_DEFAULTS], "no temporary file is left");
}
