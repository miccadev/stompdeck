// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — icons embedded in the built programs
// Copyright (C) 2026 Micca Dev
//
// Reads the resources back from the built stompdeck-setup.exe and stompdeck.exe. Icon group 1,
// which Windows shows for a program, must hold all ten sizes of the matching .ico file, image for
// image. Both programs must also carry their application manifest.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::{Path, PathBuf};

const RT_ICON: u32 = 3;
const RT_GROUP_ICON: u32 = 14;
const RT_MANIFEST: u32 = 24;
const SIZES: [u32; 10] = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The resources of a PE file, looked up by type and name. Only the first language is read.
struct Resources {
    exe: Vec<u8>,
    /// File offset of the resource section.
    base: usize,
    /// Virtual address of the resource section.
    rva: usize,
}

impl Resources {
    fn read(path: &Path) -> Resources {
        let exe = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let pe = u32_at(&exe, 0x3C) as usize;
        assert_eq!(&exe[pe..pe + 4], b"PE\0\0", "PE signature");
        let sections = u16_at(&exe, pe + 6) as usize;
        let opt = pe + 24;
        let opt_size = u16_at(&exe, pe + 20) as usize;
        assert_eq!(u16_at(&exe, opt), 0x20B, "PE32+");
        // Data directory 2 holds the resources. In PE32+ the directories start at offset 112.
        let res_rva = u32_at(&exe, opt + 112 + 2 * 8) as usize;
        assert!(res_rva != 0, "no resource section");
        let table = opt + opt_size;
        for i in 0..sections {
            let s = table + i * 40;
            let (va, raw_size, raw_ptr) =
                (u32_at(&exe, s + 12) as usize, u32_at(&exe, s + 16) as usize, u32_at(&exe, s + 20) as usize);
            if (va..va + raw_size).contains(&res_rva) {
                return Resources { base: raw_ptr + (res_rva - va), rva: res_rva, exe };
            }
        }
        panic!("resource section not found");
    }

    /// Entries of the directory at section offset `dir`, each with its id, its offset and whether
    /// it is a directory.
    fn entries(&self, dir: usize) -> Vec<(u32, usize, bool)> {
        let at = self.base + dir;
        let n = u16_at(&self.exe, at + 12) as usize + u16_at(&self.exe, at + 14) as usize;
        (0..n)
            .map(|i| {
                let e = at + 16 + i * 8;
                let off = u32_at(&self.exe, e + 4);
                (u32_at(&self.exe, e), (off & 0x7FFF_FFFF) as usize, off & 0x8000_0000 != 0)
            })
            .collect()
    }

    fn get(&self, kind: u32, name: u32) -> Option<&[u8]> {
        let (_, types, _) = self.entries(0).into_iter().find(|e| e.0 == kind)?;
        let (_, names, _) = self.entries(types).into_iter().find(|e| e.0 == name)?;
        let (_, data, is_dir) = *self.entries(names).first()?;
        assert!(!is_dir);
        let d = self.base + data;
        let (rva, size) = (u32_at(&self.exe, d) as usize, u32_at(&self.exe, d + 4) as usize);
        let start = self.base + (rva - self.rva);
        Some(&self.exe[start..start + size])
    }
}

/// The images of an .ico file by size.
fn ico_images(ico: &[u8]) -> Vec<(u32, Vec<u8>)> {
    (0..u16_at(ico, 4) as usize)
        .map(|i| {
            let e = 6 + 16 * i;
            let side = if ico[e] == 0 { 256 } else { u32::from(ico[e]) };
            let (size, off) = (u32_at(ico, e + 8) as usize, u32_at(ico, e + 12) as usize);
            (side, ico[off..off + size].to_vec())
        })
        .collect()
}

fn check_icons(exe: &Path, ico: &str) {
    let res = Resources::read(exe);
    let group = res.get(RT_GROUP_ICON, 1).expect("icon group 1");
    let count = u16_at(group, 4) as usize;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let want = ico_images(&std::fs::read(root.join("assets/icons/app").join(ico)).expect("ico file"));
    let mut sides = Vec::new();
    for i in 0..count {
        let e = 6 + 14 * i;
        let side = if group[e] == 0 { 256 } else { u32::from(group[e]) };
        let id = u32::from(u16_at(group, e + 12));
        let image = res.get(RT_ICON, id).unwrap_or_else(|| panic!("icon {id} of {}", exe.display()));
        let (_, expected) = want.iter().find(|(s, _)| *s == side).expect("size in the .ico");
        assert_eq!(image, &expected[..], "{} px image of {}", side, exe.display());
        sides.push(side);
    }
    sides.sort_unstable();
    assert_eq!(sides, SIZES, "icon sizes of {}", exe.display());
}

#[test]
fn installer_has_its_icon_and_manifest() {
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_stompdeck-setup"));
    check_icons(&exe, "stompdeck-setup.ico");
    let manifest = Resources::read(&exe).get(RT_MANIFEST, 1).map(|m| String::from_utf8_lossy(m).into_owned());
    let manifest = manifest.expect("application manifest");
    assert!(manifest.contains("level=\"asInvoker\""), "starts with the user's normal rights");
    check_manifest(&manifest);
}

/// Both manifests declare real version reporting and per-monitor DPI awareness, and never ask for
/// administrator rights.
fn check_manifest(manifest: &str) {
    assert!(manifest.contains("{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"), "supported OS");
    assert!(manifest.contains(">PerMonitorV2<"), "per-monitor DPI awareness");
    assert!(!manifest.contains("requireAdministrator"));
}

#[test]
fn app_has_its_icon_and_manifest() {
    // `cargo test --workspace` builds stompdeck.exe from the stompdeck-ui crate as well.
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_stompdeck-setup")).with_file_name("stompdeck.exe");
    if !exe.is_file() {
        eprintln!("app icon: skipped ({} not built; run cargo test --workspace)", exe.display());
        return;
    }
    check_icons(&exe, "stompdeck.ico");
    let manifest = Resources::read(&exe).get(RT_MANIFEST, 1).map(|m| String::from_utf8_lossy(m).into_owned());
    let manifest = manifest.expect("application manifest");
    assert!(!manifest.contains("trustInfo"), "the app declares no rights");
    check_manifest(&manifest);
}
