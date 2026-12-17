// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — build script of the app
// Copyright (C) 2026 Micca Dev
//
// Embeds the app icon and the application manifest in stompdeck.exe. Windows shows the icon for
// the program, its shortcuts and the preset and bank files. The manifest makes the program
// DPI-aware and lets Windows report its real version.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

include!("../stompdeck-look/build/icon_res.rs");

const ICO: &[u8] = include_bytes!("../../assets/icons/app/stompdeck.ico");

fn main() {
    println!("cargo:rerun-if-changed=../stompdeck-look/build/icon_res.rs");
    println!("cargo:rerun-if-changed=../../assets/icons/app/stompdeck.ico");
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("windows") && target.contains("msvc") {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR is set by cargo"));
        let res = out.join("stompdeck.res");
        let data = icon_res(ICO, Some(&manifest(""))).expect("stompdeck.ico is a valid icon file");
        std::fs::write(&res, data).expect("write the icon resource");
        println!("cargo:rustc-link-arg-bin=stompdeck={}", res.display());
    }
}
