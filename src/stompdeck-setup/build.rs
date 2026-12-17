// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — build script of the installer
// Copyright (C) 2026 Micca Dev
//
// Gives stompdeck-setup.exe its icon and application manifest. The uninstaller is the same
// program, so it gets them too.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

include!("../stompdeck-look/build/icon_res.rs");

const ICO: &[u8] = include_bytes!("../../assets/icons/app/stompdeck-setup.ico");

/// Starts with the user's normal rights. The installer asks for administrator rights itself, and
/// only for an install for all users.
const TRUST: &str = r#"  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
"#;

fn main() {
    println!("cargo:rerun-if-changed=../stompdeck-look/build/icon_res.rs");
    println!("cargo:rerun-if-changed=../../assets/icons/app/stompdeck-setup.ico");
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("windows") && target.contains("msvc") {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR is set by cargo"));
        let res = out.join("stompdeck-setup.res");
        let data = icon_res(ICO, Some(&manifest(TRUST))).expect("stompdeck-setup.ico is a valid icon file");
        std::fs::write(&res, data).expect("write the icon resource");
        println!("cargo:rustc-link-arg-bin=stompdeck-setup={}", res.display());
    }
}
