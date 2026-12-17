// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — helpers of the installer's tests
// Copyright (C) 2026 Micca Dev
//
// Shared by the install and uninstall tests. Temporary folders remove themselves, the Windows
// folders sit inside one, and shortcuts are written as text files.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::fs;
use std::io;
use std::ops::Deref;
use std::path::{Path, PathBuf};

use crate::install::{Plan, Shortcuts};
use crate::paths::{KnownDirs, Scope};
use crate::payload;

/// The user's `.rp360p\OpenWithProgids` key, which other programs add to as well.
pub const OTHER_KEY: &str = r"Software\Classes\.rp360p\OpenWithProgids";

/// Writes shortcuts as small text files holding `target|workdir`.
#[derive(Default)]
pub struct FileShortcuts {
    /// Fail when asked to create this link.
    pub fail_on: Option<PathBuf>,
}

impl Shortcuts for FileShortcuts {
    fn create(&mut self, link: &Path, target: &Path, workdir: &Path, _: &str) -> io::Result<()> {
        if self.fail_on.as_deref() == Some(link) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "test failure"));
        }
        fs::write(link, format!("{}|{}", target.display(), workdir.display()))
    }
}

/// A fresh folder in the system's temporary folder. Dropping it removes everything in it, even
/// when a test fails.
pub struct TempDir(PathBuf);

impl Deref for TempDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A fresh, empty [`TempDir`] named after the test.
pub fn temp_root(name: &str) -> TempDir {
    let root = std::env::temp_dir().join(format!("stompdeck-setup-test-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    TempDir(root)
}

/// Known folders under `root`. Nothing is created.
pub fn dirs_under(root: &Path) -> KnownDirs {
    KnownDirs {
        local_app_data: root.join("Local"),
        program_files: root.join("Program Files"),
        user_programs: root.join("StartUser"),
        common_programs: root.join("StartAll"),
        user_desktop: root.join("DesktopUser"),
        common_desktop: root.join("DesktopAll"),
        windows: root.join("Windows"),
    }
}

/// Plans an install into the default folder of `scope`, with a Start menu shortcut and the file
/// types. Each file is about a megabyte of text naming `version_text`.
pub fn plan(dirs: &KnownDirs, scope: Scope, version_text: &str) -> Plan {
    Plan {
        scope,
        dir: dirs.default_dir(scope),
        start_menu: true,
        desktop: false,
        file_types: true,
        files: payload::FILES
            .iter()
            .map(|n| payload::File {
                name: (*n).into(),
                data: format!("{n} {version_text}").repeat(50_000).into_bytes(),
            })
            .collect(),
        uninstaller: b"MZ uninstaller".to_vec(),
        install_date: "20261216".into(),
    }
}

/// Lists every file and folder under `root` with its content. Paths are relative to `root`, and
/// folder paths end in `\`.
pub fn snapshot(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, d: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        let mut entries: Vec<_> = fs::read_dir(d).unwrap().flatten().collect();
        entries.sort_by_key(|e| e.path());
        for e in entries {
            let p = e.path();
            let rel = p.strip_prefix(root).unwrap().display().to_string();
            if p.is_dir() {
                out.push((format!("{rel}\\"), Vec::new()));
                walk(root, &p, out);
            } else {
                out.push((rel, fs::read(&p).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out
}
