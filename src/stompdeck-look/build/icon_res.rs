// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — Windows resource file from an .ico, for the build scripts
// Copyright (C) 2026 Micca Dev
//
// Builds the .res file that gives each exe its icon and application manifest. The MSVC linker
// reads .res files directly, so the build needs no resource compiler. The build scripts of the
// app and the installer pull this file in with `include!`.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

// Inner doc comments are not allowed in an included file, hence no module doc.

/// Appends one resource entry with a numeric type and name. The language is US English and the
/// data is padded to a four-byte boundary.
fn res_entry(out: &mut Vec<u8>, kind: u16, name: u16, flags: u16, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes()); // header size
    out.extend_from_slice(&[0xFF, 0xFF]);
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&[0xFF, 0xFF]);
    out.extend_from_slice(&name.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // data version
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&0x0409u16.to_le_bytes()); // language
    out.extend_from_slice(&0u32.to_le_bytes()); // version
    out.extend_from_slice(&0u32.to_le_bytes()); // characteristics
    out.extend_from_slice(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

/// Builds a .res file with the images of `ico` as icon group 1, which Windows shows as the exe's
/// icon, and `manifest` as the application manifest if given.
pub fn icon_res(ico: &[u8], manifest: Option<&str>) -> Result<Vec<u8>, String> {
    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    const RT_MANIFEST: u16 = 24;
    let u16_at = |at: usize| ico.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |at: usize| ico.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if u16_at(0) != Some(0) || u16_at(2) != Some(1) {
        return Err("not an .ico file".into());
    }
    let count = u16_at(4).ok_or("no image count")?;
    let mut out = Vec::new();
    // A .res file starts with an empty entry.
    res_entry(&mut out, 0, 0, 0, &[]);
    let mut group = vec![0, 0, 1, 0];
    group.extend_from_slice(&count.to_le_bytes());
    for i in 0..count {
        let e = 6 + 16 * i as usize;
        let head = ico.get(e..e + 12).ok_or("directory cut short")?;
        let size = u32_at(e + 8).ok_or("no image size")? as usize;
        let offset = u32_at(e + 12).ok_or("no image offset")? as usize;
        let image = ico.get(offset..offset + size).ok_or("image outside the file")?;
        let id = i + 1;
        res_entry(&mut out, RT_ICON, id, 0x1010, image);
        // The group entry is the .ico entry with the resource id in place of the offset.
        group.extend_from_slice(head);
        group.extend_from_slice(&id.to_le_bytes());
    }
    res_entry(&mut out, RT_GROUP_ICON, 1, 0x1030, &group);
    if let Some(m) = manifest {
        res_entry(&mut out, RT_MANIFEST, 1, 0x1030, m.as_bytes());
    }
    Ok(out)
}

/// The application manifest both programs use, with `extra` XML added inside `<assembly>`.
///
/// The supported-OS entry, which Windows 10 and 11 share, makes Windows report its real version.
/// Per-monitor DPI awareness keeps the start-up error box sharp, as it can open before eframe sets
/// the awareness itself.
pub fn manifest(extra: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
{extra}  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#
    )
}
