// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — packs the app into the installer
// Copyright (C) 2026 Micca Dev
//
// Builds the downloadable installer by appending the app, its licence and the third-party
// notices to stompdeck-setup.exe. Run it from the workspace root after both release builds.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Usage, with each option's default:
//!
//! ```text
//! stompdeck-pack [--stub target\release\stompdeck-setup.exe] [--app target\release\stompdeck.exe]
//!                [--licence LICENSE] [--notices THIRD-PARTY-NOTICES.txt]
//!                [--out target\dist\stompdeck-setup-<version>.exe]
//! ```

use std::path::PathBuf;

use stompdeck_setup::payload::{self, File};

fn main() {
    if let Err(e) = run() {
        eprintln!("stompdeck-pack: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut stub = PathBuf::from(r"target\release\stompdeck-setup.exe");
    let mut app = PathBuf::from(r"target\release\stompdeck.exe");
    let mut licence = PathBuf::from("LICENSE");
    let mut notices = PathBuf::from("THIRD-PARTY-NOTICES.txt");
    let mut out =
        PathBuf::from(format!(r"target\dist\stompdeck-setup-{}.exe", stompdeck_look::brand::VERSION));
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let value = args.next().map(PathBuf::from).ok_or_else(|| format!("{a} needs a value"))?;
        match a.as_str() {
            "--stub" => stub = value,
            "--app" => app = value,
            "--licence" => licence = value,
            "--notices" => notices = value,
            "--out" => out = value,
            _ => return Err(format!("unknown option {a}")),
        }
    }
    let read = |p: &PathBuf| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
    let files = vec![
        File { name: "LICENSE.txt".into(), data: read(&licence)? },
        File { name: "THIRD-PARTY-NOTICES.txt".into(), data: read(&notices)? },
        File { name: payload::APP_EXE.into(), data: read(&app)? },
    ];
    let packed = payload::pack(&read(&stub)?, &files)?;
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(&out, &packed).map_err(|e| format!("{}: {e}", out.display()))?;
    let carried: usize = files.iter().map(|f| f.data.len()).sum();
    println!("{} ({} bytes, carries {} files, {} bytes)", out.display(), packed.len(), files.len(), carried);
    Ok(())
}
