// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — uninstalling
// Copyright (C) 2026 Micca Dev
//
// Removes what the installer put on the computer. Files are removed by name, never the whole
// folder, and the settings and log folder goes only if the user asks for it. Preset files, bank
// files and backups the user saved are never touched, and nothing is sent to the unit.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::assoc;
use crate::install::{self, Gate, Progress};
use crate::paths::{self, INSTALL_DEFAULTS, KnownDirs, Scope, UNINSTALLER};
use crate::payload;
use crate::registry::{self, Registry, Root, UNINSTALL_KEY};

/// Every file the installer writes into the install folder.
fn installed_files() -> Vec<&'static str> {
    payload::FILES.iter().copied().chain([INSTALL_DEFAULTS, UNINSTALLER]).collect()
}

/// What to remove.
#[derive(Debug, Clone)]
pub struct Plan {
    /// Who the app is installed for.
    pub scope: Scope,
    /// The install folder.
    pub dir: PathBuf,
    /// Whether to remove the settings and log folder as well. Off by default.
    pub remove_settings: bool,
    /// The running uninstaller. A program cannot delete itself while it runs, so if it is in the
    /// install folder it is left for [`Outcome::delete_after_exit`].
    pub own_exe: Option<PathBuf>,
}

/// What was done.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outcome {
    /// The settings and log folder was removed.
    pub settings_removed: bool,
    /// Files, folders and registry keys that could not be removed, with the reason.
    pub not_removed: Vec<(PathBuf, String)>,
    /// The running uninstaller, to be deleted with the then empty folder after it exits.
    pub delete_after_exit: Option<PathBuf>,
}

/// For each step, the label of the step after it and the share of the bar at its end. The third
/// step removes the settings only when asked to, and otherwise finishes.
const STEPS: [(&str, f32); 3] =
    [("removing shortcuts next", 0.6), ("removing the settings next", 0.85), ("finishing", 1.0)];

fn report(progress: &mut dyn FnMut(&Progress), settings: bool, step: usize, file: &str, within: f32) {
    let mut p = Progress::at(&STEPS, step, file, within);
    if step == 1 && !settings {
        p.next = "finishing next";
    }
    progress(&p);
}

/// Sleeps until `until`. Nothing cancels a removal.
fn pause(until: Instant) {
    install::wait(until, &Gate::default());
}

/// Removes the install of `plan`. A failure does not stop the removal, and every failure is
/// listed in the outcome. `pace` is the shortest time per step, zero in tests.
pub fn uninstall(
    plan: &Plan,
    dirs: &KnownDirs,
    registry: &mut dyn Registry,
    pace: Duration,
    progress: &mut dyn FnMut(&Progress),
) -> Outcome {
    let mut out = Outcome::default();
    remove_files(plan, pace, &mut out, progress);
    remove_links_and_entries(plan, dirs, registry, pace, &mut out, progress);
    // Step 3 removes the settings and log, if asked.
    let t2 = Instant::now();
    let settings = dirs.settings_dir();
    report(progress, plan.remove_settings, 2, "", 0.0);
    if plan.remove_settings && settings.exists() {
        match fs::remove_dir_all(&settings) {
            Ok(()) => out.settings_removed = true,
            Err(e) => out.failed(&settings, e),
        }
    }
    report(progress, plan.remove_settings, 2, "", 1.0);
    pause(t2 + pace);
    out
}

impl Outcome {
    /// `path` could not be removed because of `e`.
    fn failed(&mut self, path: &Path, e: io::Error) {
        self.not_removed.push((path.to_path_buf(), crate::error_text(&e)));
    }

    /// Lists the top key of a file-type key that could not be changed, once only.
    fn key_failed(&mut self, root: Root, key: &str, e: io::Error) {
        let path = PathBuf::from(registry::key_path(root, assoc::top_key(key)));
        if !self.not_removed.iter().any(|(p, _)| *p == path) {
            self.not_removed.push((path, crate::error_text(&e)));
        }
    }
}

/// Step 1 removes the app's files, then the install folder if it is empty. The running
/// uninstaller is left until it exits.
fn remove_files(plan: &Plan, pace: Duration, out: &mut Outcome, progress: &mut dyn FnMut(&Progress)) {
    let t0 = Instant::now();
    let names = installed_files();
    for (i, name) in names.iter().enumerate() {
        let path = plan.dir.join(name);
        report(progress, plan.remove_settings, 0, name, i as f32 / names.len() as f32);
        if plan.own_exe.as_deref().is_some_and(|own| paths::same_path(own, &path)) {
            out.delete_after_exit = Some(path);
            continue;
        }
        if path.exists()
            && let Err(e) = fs::remove_file(&path)
        {
            out.failed(&path, e);
        }
        pause(t0 + pace.mul_f64((i + 1) as f64 * 2.0 / names.len() as f64));
    }
    if out.delete_after_exit.is_none() && plan.dir.exists() {
        // Only an empty folder is removed, so anything the user put there stays.
        let _ = fs::remove_dir(&plan.dir);
    }
}

/// Step 2 removes the shortcuts, the file types and the uninstall entry. The file types go first
/// because the entry records which of them belong to the app.
fn remove_links_and_entries(
    plan: &Plan,
    dirs: &KnownDirs,
    registry: &mut dyn Registry,
    pace: Duration,
    out: &mut Outcome,
    progress: &mut dyn FnMut(&Progress),
) {
    let t1 = Instant::now();
    for (i, link) in
        [dirs.start_menu_shortcut(plan.scope), dirs.desktop_shortcut(plan.scope)].iter().enumerate()
    {
        let name = link.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        report(progress, plan.remove_settings, 1, &name, i as f32 / 3.0);
        if link.exists()
            && let Err(e) = fs::remove_file(link)
        {
            out.failed(link, e);
        }
    }
    report(progress, plan.remove_settings, 1, "", 2.0 / 3.0);
    let root = plan.scope.root();
    if let Some(record) = assoc::recorded(registry, root) {
        match assoc::unregister(registry, root, &record) {
            Ok(ops) => {
                for op in &ops {
                    if let Err(e) = assoc::apply(registry, root, op) {
                        out.key_failed(root, assoc::op_key(op), e);
                    }
                }
            }
            Err(e) => out.key_failed(root, assoc::CLASSES, e),
        }
    }
    if let Err(e) = registry.delete(root, UNINSTALL_KEY) {
        out.failed(Path::new(&registry::key_path(root, UNINSTALL_KEY)), e);
    }
    report(progress, plan.remove_settings, 1, "", 1.0);
    pause(t1 + pace);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::{Env, install, write_install_defaults};
    use crate::registry::{MemoryRegistry, Root, Value};
    use crate::test_support::{
        FileShortcuts, OTHER_KEY, TempDir, dirs_under, plan as install_plan, snapshot, temp_root,
    };

    fn installed(name: &str, scope: Scope) -> (TempDir, KnownDirs, MemoryRegistry) {
        let root = temp_root(name);
        let dirs = dirs_under(&root);
        let mut p = install_plan(&dirs, scope, "v1");
        p.desktop = true;
        let (mut reg, mut sc) = (MemoryRegistry::default(), FileShortcuts::default());
        let mut env = Env { dirs: &dirs, registry: &mut reg, shortcuts: &mut sc, pace: Duration::ZERO };
        install(&p, &mut env, &crate::install::Gate::default(), &mut |_| {}).unwrap();
        write_install_defaults(&p.dir, true).unwrap();
        fs::create_dir_all(dirs.settings_dir()).unwrap();
        fs::write(dirs.settings_dir().join("stompdeck.log"), "log").unwrap();
        (root, dirs, reg)
    }

    fn plan(dirs: &KnownDirs, scope: Scope, remove_settings: bool, own_exe: bool) -> Plan {
        let dir = dirs.default_dir(scope);
        Plan { scope, own_exe: own_exe.then(|| dir.join(UNINSTALLER)), dir, remove_settings }
    }

    #[test]
    fn removes_the_install_and_keeps_settings_by_default() {
        let (root, dirs, mut reg) = installed("uninstall-keep", Scope::User);
        let user_file = root.join("Documents").join("My preset.rp360p");
        fs::create_dir_all(user_file.parent().unwrap()).unwrap();
        fs::write(&user_file, "preset").unwrap();
        let out =
            uninstall(&plan(&dirs, Scope::User, false, false), &dirs, &mut reg, Duration::ZERO, &mut |_| {});
        assert_eq!(out, Outcome::default());
        assert!(!dirs.default_dir(Scope::User).exists(), "empty install folder removed");
        assert!(!dirs.start_menu_shortcut(Scope::User).exists());
        assert!(!dirs.desktop_shortcut(Scope::User).exists());
        assert!(reg.read(Root::CurrentUser, UNINSTALL_KEY).unwrap().is_none());
        assert!(reg.keys.is_empty(), "file types and entry gone: {:?}", reg.keys);
        assert!(dirs.settings_dir().join("stompdeck.log").is_file(), "settings kept");
        assert!(user_file.is_file(), "user files kept");
    }

    /// The progress line names the settings only when they are being removed.
    #[test]
    fn step_labels_follow_the_settings_choice() {
        for remove in [false, true] {
            let (_root, dirs, mut reg) = installed(&format!("uninstall-labels-{remove}"), Scope::User);
            let mut labels = Vec::new();
            uninstall(&plan(&dirs, Scope::User, remove, false), &dirs, &mut reg, Duration::ZERO, &mut |p| {
                if p.step == 2 && labels.last() != Some(&p.next) {
                    labels.push(p.next);
                }
            });
            let want = if remove { "removing the settings next" } else { "finishing next" };
            assert_eq!(labels, [want], "remove settings {remove}");
        }
    }

    /// The app's file types go, while another program's values in the shared keys stay and an
    /// extension the app had taken over goes back to its program.
    #[test]
    fn removes_only_our_file_types() {
        let root = temp_root("uninstall-types");
        let dirs = dirs_under(&root);
        let mut reg = MemoryRegistry::default();
        let hive = Root::CurrentUser;
        let str = |s: &str| Value::Str(s.into());
        reg.set(hive, OTHER_KEY, "Other.Preset", &str("")).unwrap();
        reg.set(hive, r"Software\Classes\.rp360b", "", &str("Other.Bank")).unwrap();
        reg.set(hive, r"Software\Classes\Other.Bank\shell\open\command", "", &str("other.exe %1")).unwrap();
        let before = reg.keys.clone();
        let p = install_plan(&dirs, Scope::User, "v1");
        let mut sc = FileShortcuts::default();
        let mut env = Env { dirs: &dirs, registry: &mut reg, shortcuts: &mut sc, pace: Duration::ZERO };
        install(&p, &mut env, &crate::install::Gate::default(), &mut |_| {}).unwrap();
        // assoc::tests covers taking over and giving back the extension itself.
        let out =
            uninstall(&plan(&dirs, Scope::User, false, false), &dirs, &mut reg, Duration::ZERO, &mut |_| {});
        assert_eq!(out.not_removed, Vec::new());
        assert_eq!(reg.keys, before, "exactly the other program's values are left");
    }

    /// A registry that refuses to delete values under one key.
    struct Refusing {
        inner: MemoryRegistry,
        refuse: &'static str,
    }

    impl Registry for Refusing {
        fn read(&self, root: Root, key: &str) -> std::io::Result<Option<crate::registry::Values>> {
            self.inner.read(root, key)
        }
        fn write(&mut self, root: Root, key: &str, values: &crate::registry::Values) -> std::io::Result<()> {
            self.inner.write(root, key, values)
        }
        fn delete(&mut self, root: Root, key: &str) -> std::io::Result<()> {
            self.inner.delete(root, key)
        }
        fn set(&mut self, root: Root, key: &str, name: &str, value: &Value) -> std::io::Result<()> {
            self.inner.set(root, key, name, value)
        }
        fn delete_value(&mut self, root: Root, key: &str, name: &str) -> std::io::Result<()> {
            if key.starts_with(self.refuse) {
                return Err(std::io::Error::from_raw_os_error(5));
            }
            self.inner.delete_value(root, key, name)
        }
        fn delete_if_empty(&mut self, root: Root, key: &str) -> std::io::Result<()> {
            self.inner.delete_if_empty(root, key)
        }
        fn exists(&self, root: Root, key: &str) -> std::io::Result<bool> {
            self.inner.exists(root, key)
        }
    }

    /// Whatever could not be removed is listed once for the Removed screen, and the rest is
    /// removed all the same.
    #[test]
    fn what_could_not_be_removed_is_listed() {
        let (_root, dirs, reg) = installed("uninstall-left", Scope::User);
        let dir = dirs.default_dir(Scope::User);
        // A folder in place of the app's program file cannot be removed as a file.
        let exe = dir.join("stompdeck.exe");
        fs::remove_file(&exe).unwrap();
        fs::create_dir_all(exe.join("held")).unwrap();
        let mut reg = Refusing { inner: reg, refuse: r"Software\Classes\StompdeckEditor.Bank" };
        let out =
            uninstall(&plan(&dirs, Scope::User, false, false), &dirs, &mut reg, Duration::ZERO, &mut |_| {});
        let left: Vec<String> = out.not_removed.iter().map(|(p, _)| p.display().to_string()).collect();
        assert_eq!(
            left,
            [
                exe.display().to_string(),
                r"HKEY_CURRENT_USER\Software\Classes\StompdeckEditor.Bank".to_owned()
            ]
        );
        assert!(!dir.join("uninstall.exe").exists(), "the rest was removed");
        assert!(!reg.inner.exists(Root::CurrentUser, r"Software\Classes\StompdeckEditor.Preset").unwrap());
        assert!(reg.inner.read(Root::CurrentUser, UNINSTALL_KEY).unwrap().is_none());
    }

    #[test]
    fn removes_settings_when_asked() {
        let (_root, dirs, mut reg) = installed("uninstall-settings", Scope::User);
        let out =
            uninstall(&plan(&dirs, Scope::User, true, false), &dirs, &mut reg, Duration::ZERO, &mut |_| {});
        assert!(out.settings_removed);
        assert!(!dirs.settings_dir().exists());
    }

    #[test]
    fn never_removes_files_it_did_not_install() {
        let (_root, dirs, mut reg) = installed("uninstall-foreign", Scope::AllUsers);
        let dir = dirs.default_dir(Scope::AllUsers);
        fs::write(dir.join("notes.txt"), "mine").unwrap();
        let out = uninstall(
            &plan(&dirs, Scope::AllUsers, false, false),
            &dirs,
            &mut reg,
            Duration::ZERO,
            &mut |_| {},
        );
        assert!(out.not_removed.is_empty());
        let left: Vec<_> = snapshot(&dir).into_iter().map(|(p, _)| p).collect();
        assert_eq!(left, vec!["notes.txt".to_owned()]);
        assert!(reg.read(Root::LocalMachine, UNINSTALL_KEY).unwrap().is_none());
    }

    #[test]
    fn the_running_uninstaller_is_left_for_after_exit() {
        let (_root, dirs, mut reg) = installed("uninstall-self", Scope::User);
        let p = plan(&dirs, Scope::User, false, true);
        let mut steps = Vec::new();
        let out = uninstall(&p, &dirs, &mut reg, Duration::ZERO, &mut |pr| steps.push(pr.step));
        assert_eq!(out.delete_after_exit, Some(p.dir.join(UNINSTALLER)));
        let left: Vec<_> = snapshot(&p.dir).into_iter().map(|(p, _)| p).collect();
        assert_eq!(left, vec!["uninstall.exe".to_owned()]);
        assert_eq!((steps.first(), steps.last()), (Some(&1), Some(&3)));
    }
}
