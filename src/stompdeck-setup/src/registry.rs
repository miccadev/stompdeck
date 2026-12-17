// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — the Windows uninstall entry
// Copyright (C) 2026 Micca Dev
//
// The uninstall entry lists the app under Apps in Windows Settings with its name, publisher,
// version, size and icon, and tells Windows how to start the uninstaller. The registry is reached
// through a small trait, so tests can keep it in memory.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

#[cfg(test)]
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use crate::assoc;
use crate::paths::{Scope, UNINSTALLER, same_path};
use crate::payload::APP_EXE;

/// The app's uninstall key, under HKCU for one user and under HKLM for all users.
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\StompdeckEditor";
/// Switch that makes the program remove the app.
pub const UNINSTALL_ARG: &str = "--uninstall";
/// Added to [`UNINSTALL_ARG`] to remove the install for all users.
pub const ALL_USERS_ARG: &str = "--all-users";

/// A registry hive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Root {
    /// `HKEY_CURRENT_USER`, which holds installs for one user.
    CurrentUser,
    /// `HKEY_LOCAL_MACHINE`, which holds installs for all users.
    LocalMachine,
}

impl Scope {
    /// The hive of this scope's uninstall entry.
    pub fn root(self) -> Root {
        match self {
            Scope::User => Root::CurrentUser,
            Scope::AllUsers => Root::LocalMachine,
        }
    }
}

/// A registry value of the kinds the entry uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// `REG_SZ` text.
    Str(String),
    /// `REG_DWORD` number.
    Dword(u32),
}

/// A key's values, in the order they are written.
pub type Values = Vec<(String, Value)>;

/// The few registry operations the installer needs.
pub trait Registry {
    /// All values of `key`, or `None` if the key does not exist.
    fn read(&self, root: Root, key: &str) -> io::Result<Option<Values>>;
    /// Replaces `key` with exactly `values`, creating the key if needed and deleting the keys
    /// under it.
    fn write(&mut self, root: Root, key: &str, values: &Values) -> io::Result<()>;
    /// Deletes `key` and everything under it. A missing key is not an error.
    fn delete(&mut self, root: Root, key: &str) -> io::Result<()>;
    /// Sets one value of `key`, creating the key if needed. The name `""` stands for the key's
    /// default value. The key's other values and the keys under it are kept.
    fn set(&mut self, root: Root, key: &str, name: &str, value: &Value) -> io::Result<()>;
    /// Deletes one value of `key`. A missing value or key is not an error.
    fn delete_value(&mut self, root: Root, key: &str, name: &str) -> io::Result<()>;
    /// Deletes `key` only if it holds no values and no keys. A missing key is not an error.
    fn delete_if_empty(&mut self, root: Root, key: &str) -> io::Result<()>;
    /// Whether `key` exists.
    fn exists(&self, root: Root, key: &str) -> io::Result<bool>;
}

/// One value of `key`, if it and the key exist.
pub fn get(reg: &dyn Registry, root: Root, key: &str, name: &str) -> io::Result<Option<Value>> {
    Ok(reg.read(root, key)?.and_then(|v| v.into_iter().find(|(n, _)| n == name).map(|(_, v)| v)))
}

/// Finds the text value `name` among `values`, or `None` if it is missing or not text. Names
/// ignore letter case, as in Windows.
pub fn text_in<'a>(values: &'a Values, name: &str) -> Option<&'a str> {
    values.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).and_then(|(_, v)| match v {
        Value::Str(s) => Some(s.as_str()),
        Value::Dword(_) => None,
    })
}

/// One text value of `key`, or `None` if the key or value is missing or the value is not text.
pub fn get_str(reg: &dyn Registry, root: Root, key: &str, name: &str) -> io::Result<Option<String>> {
    Ok(reg.read(root, key)?.as_ref().and_then(|v| text_in(v, name)).map(str::to_owned))
}

/// Spells out a key the way Registry Editor shows it, with the full hive name, for messages.
pub fn key_path(root: Root, key: &str) -> String {
    let hive = match root {
        Root::CurrentUser => "HKEY_CURRENT_USER",
        Root::LocalMachine => "HKEY_LOCAL_MACHINE",
    };
    format!("{hive}\\{key}")
}

/// A registry kept in memory, for tests. Like Windows it keeps a key's values apart from the keys
/// under it. A key exists when it has an entry of its own or a key under it has one.
#[cfg(test)]
#[derive(Debug, Default, Clone)]
pub struct MemoryRegistry {
    /// Each key's values by hive and path.
    pub keys: HashMap<(Root, String), Values>,
}

#[cfg(test)]
impl MemoryRegistry {
    fn under(root: Root, key: &str) -> impl Fn(&(Root, String)) -> bool + '_ {
        let prefix = format!("{key}\\");
        move |(r, k): &(Root, String)| *r == root && k.starts_with(&prefix)
    }
}

#[cfg(test)]
impl Registry for MemoryRegistry {
    fn read(&self, root: Root, key: &str) -> io::Result<Option<Values>> {
        Ok(match self.keys.get(&(root, key.to_owned())) {
            Some(v) => Some(v.clone()),
            None => self.exists(root, key)?.then(Vec::new),
        })
    }
    fn write(&mut self, root: Root, key: &str, values: &Values) -> io::Result<()> {
        self.delete(root, key)?;
        self.keys.insert((root, key.to_owned()), values.clone());
        Ok(())
    }
    fn delete(&mut self, root: Root, key: &str) -> io::Result<()> {
        let under = Self::under(root, key);
        self.keys.retain(|k, _| !under(k));
        self.keys.remove(&(root, key.to_owned()));
        Ok(())
    }
    fn set(&mut self, root: Root, key: &str, name: &str, value: &Value) -> io::Result<()> {
        let values = self.keys.entry((root, key.to_owned())).or_default();
        match values.iter_mut().find(|(n, _)| n == name) {
            Some((_, v)) => *v = value.clone(),
            None => values.push((name.to_owned(), value.clone())),
        }
        Ok(())
    }
    fn delete_value(&mut self, root: Root, key: &str, name: &str) -> io::Result<()> {
        if let Some(values) = self.keys.get_mut(&(root, key.to_owned())) {
            values.retain(|(n, _)| n != name);
            // A key with no values but keys under it exists through them. Dropping its empty
            // entry lets equal registries compare equal.
            if values.is_empty() && self.keys.keys().any(Self::under(root, key)) {
                self.keys.remove(&(root, key.to_owned()));
            }
        }
        Ok(())
    }
    fn delete_if_empty(&mut self, root: Root, key: &str) -> io::Result<()> {
        let under = Self::under(root, key);
        let empty = self.keys.get(&(root, key.to_owned())).is_none_or(Vec::is_empty);
        if empty && !self.keys.keys().any(under) {
            self.keys.remove(&(root, key.to_owned()));
        }
        Ok(())
    }
    fn exists(&self, root: Root, key: &str) -> io::Result<bool> {
        let under = Self::under(root, key);
        Ok(self.keys.contains_key(&(root, key.to_owned())) || self.keys.keys().any(under))
    }
}

/// What the entry describes.
#[derive(Debug, Clone)]
pub struct EntryInfo<'a> {
    /// Who the app is installed for, which decides the hive.
    pub scope: Scope,
    /// The install folder.
    pub dir: &'a Path,
    /// The installed version.
    pub version: &'a str,
    /// Size of the installed files in bytes, which Windows shows as the app's size.
    pub size_bytes: u64,
    /// The install date as `YYYYMMDD`.
    pub install_date: &'a str,
    /// The repository link, which Windows shows as the support link.
    pub url: &'a str,
    /// Who made the app.
    pub publisher: &'a str,
    /// The name Windows lists the app under.
    pub display_name: &'a str,
    /// The file types registered with this install. An empty record means none.
    pub file_types: &'a assoc::Record,
}

/// The command Windows runs to uninstall. It starts the uninstaller in the install folder with
/// the switches that tell it which hive its entry is in.
fn uninstall_command(dir: &Path, scope: Scope) -> String {
    let exe = dir.join(UNINSTALLER);
    match scope {
        Scope::User => format!("\"{}\" {UNINSTALL_ARG}", exe.display()),
        Scope::AllUsers => format!("\"{}\" {UNINSTALL_ARG} {ALL_USERS_ARG}", exe.display()),
    }
}

/// The values of the uninstall entry.
pub fn uninstall_entry(info: &EntryInfo) -> Values {
    let s = |k: &str, v: String| (k.to_owned(), Value::Str(v));
    let d = |k: &str, v: u32| (k.to_owned(), Value::Dword(v));
    let mut values = vec![
        s("DisplayName", info.display_name.to_owned()),
        s("DisplayVersion", info.version.to_owned()),
        s("Publisher", info.publisher.to_owned()),
        s("InstallLocation", info.dir.display().to_string()),
        s("InstallDate", info.install_date.to_owned()),
        s("DisplayIcon", format!("{},0", info.dir.join(APP_EXE).display())),
        s("UninstallString", uninstall_command(info.dir, info.scope)),
        s("URLInfoAbout", info.url.to_owned()),
        // Windows reads EstimatedSize in KiB.
        d("EstimatedSize", u32::try_from(info.size_bytes.div_ceil(1024)).unwrap_or(u32::MAX)),
        d("NoModify", 1),
        d("NoRepair", 1),
    ];
    values.extend(info.file_types.values());
    values
}

/// An install that is already there, found before an upgrade or a repair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Existing {
    /// Who it is installed for.
    pub scope: Scope,
    /// Its folder.
    pub dir: PathBuf,
    /// Its version as the entry gives it.
    pub version: String,
    /// Whether it registered the file types, or `None` if its entry does not say.
    pub file_types: Option<bool>,
}

impl Existing {
    /// The file-type choice an upgrade starts from on the Location screen. It is the previous
    /// choice, or ticked if the entry does not record one.
    pub fn file_types_for_upgrade(&self) -> bool {
        self.file_types.unwrap_or(true)
    }

    /// The file-type choice a repair keeps. File types are registered only if the install is
    /// known to have registered them.
    pub fn file_types_for_repair(&self) -> bool {
        self.file_types.unwrap_or(false)
    }
}

/// A text value of `scope`'s uninstall entry.
fn entry_text(reg: &dyn Registry, scope: Scope, name: &str) -> Option<String> {
    get_str(reg, scope.root(), UNINSTALL_KEY, name).ok().flatten()
}

/// The folder `scope`'s uninstall entry names, if there is an entry.
pub fn install_location(reg: &dyn Registry, scope: Scope) -> Option<PathBuf> {
    entry_text(reg, scope, "InstallLocation").filter(|s| !s.is_empty()).map(PathBuf::from)
}

/// The folder an uninstall for `scope` removes. That is the folder its uninstall entry names, or
/// else the folder of `own_exe` if it holds an installed copy, meaning the program is
/// `uninstall.exe` or has one next to it. Returns `None` otherwise, so a folder that shows no sign
/// of an install is never removed.
pub fn uninstall_dir(reg: &dyn Registry, scope: Scope, own_exe: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = install_location(reg, scope) {
        return Some(dir);
    }
    let exe = own_exe?;
    let dir = exe.parent()?;
    let is_uninstaller =
        exe.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(UNINSTALLER));
    (is_uninstaller || dir.join(UNINSTALLER).is_file()).then(|| dir.to_path_buf())
}

/// Finds the installed copy, looking at the per-user entry before the all-users one.
pub fn find_existing(reg: &dyn Registry) -> Option<Existing> {
    [Scope::User, Scope::AllUsers].into_iter().find_map(|scope| {
        let dir = install_location(reg, scope)?;
        Some(Existing {
            scope,
            dir,
            version: entry_text(reg, scope, "DisplayVersion").unwrap_or_default(),
            file_types: assoc::recorded(reg, scope.root()).map(|r| r.registered()),
        })
    })
}

/// What the setup finds installed, compared with the version it carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallState {
    /// Nothing is installed, so the normal screens follow.
    None,
    /// An older version, or one whose number cannot be read. The normal screens follow and
    /// update it in place.
    Older(Existing),
    /// The same version, which leads to the Repair or Uninstall screen.
    Same(Existing),
    /// A newer version, which also leads to the Repair or Uninstall screen.
    Newer(Existing),
}

impl InstallState {
    /// The install the Repair or Uninstall screen is about, if that screen is shown.
    pub fn repair_or_uninstall(&self) -> Option<&Existing> {
        match self {
            InstallState::Same(e) | InstallState::Newer(e) => Some(e),
            InstallState::None | InstallState::Older(_) => None,
        }
    }
}

/// Compares dotted version numbers part by part, so 0.0.10 is newer than 0.0.9. Missing parts
/// count as 0 and anything after `-` or `+` is ignored. Returns `None` if either is not a version
/// number.
fn compare_versions(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    let parts = |v: &str| -> Option<Vec<u64>> {
        let core = v.trim().split(['-', '+']).next()?;
        core.split('.').map(|p| p.parse::<u64>().ok()).collect()
    };
    let (mut a, mut b) = (parts(a)?, parts(b)?);
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    Some(a.cmp(&b))
}

/// Decides what the setup shows, given the install from [`find_existing`] and the version `ours`
/// that the setup carries.
pub fn install_state(existing: Option<Existing>, ours: &str) -> InstallState {
    use std::cmp::Ordering;
    let Some(e) = existing else { return InstallState::None };
    match compare_versions(&e.version, ours) {
        Some(Ordering::Equal) => InstallState::Same(e),
        Some(Ordering::Greater) => InstallState::Newer(e),
        Some(Ordering::Less) | None => InstallState::Older(e),
    }
}

/// The scope to remove when the program runs as `uninstall.exe` without arguments, as when it is
/// started from its folder. It is all users if the all-users entry names the exe's folder, and
/// per user otherwise.
pub fn uninstaller_scope(exe: &Path, reg: &dyn Registry) -> Option<Scope> {
    let name = exe.file_name()?.to_str()?;
    if !name.eq_ignore_ascii_case(UNINSTALLER) {
        return None;
    }
    let here = exe.parent()?;
    let all_users = install_location(reg, Scope::AllUsers).is_some_and(|d| same_path(&d, here));
    Some(if all_users { Scope::AllUsers } else { Scope::User })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    static NO_TYPES: assoc::Record = assoc::Record { types: Vec::new() };

    fn info(scope: Scope, dir: &Path) -> EntryInfo<'_> {
        EntryInfo {
            scope,
            dir,
            version: "0.0.1",
            size_bytes: 12_345_678,
            install_date: "20261216",
            url: "https://github.com/miccadev/stompdeck",
            publisher: "Micca Dev",
            display_name: "Stompdeck Editor",
            file_types: &NO_TYPES,
        }
    }

    fn get<'a>(v: &'a Values, k: &str) -> &'a Value {
        &v.iter().find(|(n, _)| n == k).unwrap_or_else(|| panic!("{k} missing")).1
    }

    /// `uninstall.exe` without arguments uninstalls, and the entry naming its folder says for whom.
    #[test]
    fn uninstall_exe_knows_its_scope() {
        let mut reg = MemoryRegistry::default();
        let user = Path::new(r"C:\Users\someone\AppData\Local\Programs\Stompdeck Editor");
        let all = Path::new(r"C:\Program Files\Stompdeck Editor");
        for (scope, dir) in [(Scope::User, user), (Scope::AllUsers, all)] {
            reg.write(scope.root(), UNINSTALL_KEY, &uninstall_entry(&info(scope, dir))).unwrap();
        }
        assert_eq!(uninstaller_scope(&user.join("uninstall.exe"), &reg), Some(Scope::User));
        assert_eq!(uninstaller_scope(&all.join("Uninstall.EXE"), &reg), Some(Scope::AllUsers));
        assert_eq!(
            uninstaller_scope(Path::new(r"C:\PROGRAM FILES\Stompdeck Editor\uninstall.exe"), &reg),
            Some(Scope::AllUsers)
        );
        assert_eq!(uninstaller_scope(Path::new(r"D:\copy\uninstall.exe"), &reg), Some(Scope::User));
        assert_eq!(uninstaller_scope(Path::new(r"C:\Downloads\stompdeck-setup-0.0.1.exe"), &reg), None);
    }

    /// The uninstall removes the folder its entry names. Without an entry it removes only a folder
    /// that holds an installed copy, never the folder a downloaded setup was started from.
    #[test]
    fn uninstall_folder_is_an_installed_copy_or_none() {
        let mut reg = MemoryRegistry::default();
        let root = crate::test_support::temp_root("uninstall-dir");
        let downloads = root.join("Downloads");
        let copy = root.join("Copy");
        fs::create_dir_all(&downloads).unwrap();
        fs::create_dir_all(&copy).unwrap();
        fs::write(copy.join(UNINSTALLER), b"MZ").unwrap();
        let setup = downloads.join("stompdeck-setup-0.0.1.exe");

        assert_eq!(uninstall_dir(&reg, Scope::User, Some(&setup)), None, "a download is no install");
        assert_eq!(uninstall_dir(&reg, Scope::User, None), None);
        assert_eq!(
            uninstall_dir(&reg, Scope::User, Some(&downloads.join("Uninstall.exe"))),
            Some(downloads.clone()),
            "the uninstaller itself"
        );
        assert_eq!(
            uninstall_dir(&reg, Scope::User, Some(&copy.join("stompdeck-setup.exe"))),
            Some(copy.clone()),
            "a setup next to an uninstaller"
        );

        let all = Path::new(r"C:\Program Files\Stompdeck Editor");
        reg.write(Scope::AllUsers.root(), UNINSTALL_KEY, &uninstall_entry(&info(Scope::AllUsers, all)))
            .unwrap();
        assert_eq!(
            uninstall_dir(&reg, Scope::AllUsers, Some(&setup)),
            Some(all.to_path_buf()),
            "the entry first"
        );
        assert_eq!(
            uninstall_dir(&reg, Scope::User, Some(&setup)),
            None,
            "the other scope's entry is not ours"
        );
    }

    #[test]
    fn entry_holds_what_windows_settings_shows() {
        let dir = Path::new(r"C:\Users\someone\AppData\Local\Programs\Stompdeck Editor");
        let v = uninstall_entry(&info(Scope::User, dir));
        let s = |k| match get(&v, k) {
            Value::Str(s) => s.clone(),
            Value::Dword(d) => d.to_string(),
        };
        assert_eq!(s("DisplayName"), "Stompdeck Editor");
        assert_eq!(s("Publisher"), "Micca Dev");
        assert_eq!(s("DisplayVersion"), "0.0.1");
        assert_eq!(s("InstallLocation"), dir.display().to_string());
        assert_eq!(s("InstallDate"), "20261216");
        assert_eq!(s("URLInfoAbout"), "https://github.com/miccadev/stompdeck");
        assert_eq!(s("DisplayIcon"), format!("{}\\stompdeck.exe,0", dir.display()));
        assert_eq!(s("UninstallString"), format!("\"{}\\uninstall.exe\" --uninstall", dir.display()));
        assert_eq!(get(&v, "EstimatedSize"), &Value::Dword(12_057), "KiB, rounded up");
        assert_eq!(get(&v, "NoModify"), &Value::Dword(1));
        assert_eq!(get(&v, "NoRepair"), &Value::Dword(1));
    }

    /// The all-users entry lives in HKLM, and its uninstall command tells the uninstaller so.
    /// `entry_holds_what_windows_settings_shows` checks the rest of the entry.
    #[test]
    fn all_users_entry_is_in_hklm_and_says_so() {
        assert_eq!(Scope::AllUsers.root(), Root::LocalMachine);
        let dir = Path::new(r"C:\Program Files\Stompdeck Editor");
        assert_eq!(
            get(&uninstall_entry(&info(Scope::AllUsers, dir)), "UninstallString"),
            &Value::Str(
                "\"C:\\Program Files\\Stompdeck Editor\\uninstall.exe\" --uninstall --all-users".into()
            )
        );
    }

    #[test]
    fn existing_install_is_found() {
        let mut reg = MemoryRegistry::default();
        assert_eq!(find_existing(&reg), None);
        let dir = Path::new(r"D:\Apps\Stompdeck");
        reg.write(Root::LocalMachine, UNINSTALL_KEY, &uninstall_entry(&info(Scope::AllUsers, dir))).unwrap();
        let e = find_existing(&reg).unwrap();
        assert_eq!((e.scope, e.dir.as_path(), e.version.as_str()), (Scope::AllUsers, dir, "0.0.1"));
        let mine = Path::new(r"C:\Mine\Stompdeck");
        reg.write(Root::CurrentUser, UNINSTALL_KEY, &uninstall_entry(&info(Scope::User, mine))).unwrap();
        assert_eq!(find_existing(&reg).unwrap().scope, Scope::User, "the user's own install first");
    }

    #[test]
    fn versions_compare_by_number() {
        use std::cmp::Ordering::*;
        assert_eq!(compare_versions("0.0.1", "0.0.1"), Some(Equal));
        assert_eq!(compare_versions("0.0.10", "0.0.9"), Some(Greater));
        assert_eq!(compare_versions("0.1", "0.1.0"), Some(Equal));
        assert_eq!(compare_versions("1.0.0", "0.9.9"), Some(Greater));
        assert_eq!(compare_versions("0.0.2-beta", "0.0.2"), Some(Equal));
        assert_eq!(compare_versions("0.0.1", "0.0.2"), Some(Less));
        assert_eq!(compare_versions("", "0.0.1"), None);
        assert_eq!(compare_versions("v1", "0.0.1"), None);
    }

    /// In either scope, nothing or an older version leads to the normal screens, and the same or a
    /// newer version to Repair or Uninstall.
    #[test]
    fn install_state_decides_the_first_screen() {
        let ours = "0.0.2";
        for (scope, dir) in [
            (Scope::User, Path::new(r"C:\Users\someone\AppData\Local\Programs\Stompdeck Editor")),
            (Scope::AllUsers, Path::new(r"C:\Program Files\Stompdeck Editor")),
        ] {
            let mut reg = MemoryRegistry::default();
            assert_eq!(install_state(find_existing(&reg), ours), InstallState::None);
            for (installed, want) in [
                ("0.0.1", "older"),
                ("0.0.2", "same"),
                ("0.0.3", "newer"),
                ("0.1.0", "newer"),
                ("", "older"),
                ("garbage", "older"),
            ] {
                let mut i = info(scope, dir);
                i.version = installed;
                reg.write(scope.root(), UNINSTALL_KEY, &uninstall_entry(&i)).unwrap();
                let state = install_state(find_existing(&reg), ours);
                let (got, e) = match &state {
                    InstallState::None => panic!("{installed}: found nothing"),
                    InstallState::Older(e) => ("older", e),
                    InstallState::Same(e) => ("same", e),
                    InstallState::Newer(e) => ("newer", e),
                };
                assert_eq!(got, want, "{scope:?} {installed:?}");
                assert_eq!((e.scope, e.dir.as_path()), (scope, dir), "{scope:?}: location and scope kept");
                assert_eq!(state.repair_or_uninstall().is_some(), matches!(want, "same" | "newer"));
            }
        }
    }
}
