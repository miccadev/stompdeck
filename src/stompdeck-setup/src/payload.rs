// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — the app files carried by the installer
// Copyright (C) 2026 Micca Dev
//
// The installer is the setup program with the app's files appended as one zlib stream, followed
// by a 32-byte trailer that says where the stream starts. Windows ignores data after the program
// image, and the uninstaller is the same program without that data.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! A packed installer is laid out like this.
//!
//! ```text
//! [setup program, `stub_len` bytes][zlib stream, `packed_len` bytes][trailer, 32 bytes]
//! trailer = MAGIC (16 bytes) · packed_len (u64 LE) · stub_len (u64 LE)
//! stream  = count (u32 LE) · count × { name_len (u16 LE) · name (UTF-8) · len (u64 LE) · bytes }
//! ```
//!
//! zlib's Adler-32 check catches a damaged download before anything is installed.

/// Marks the trailer of a packed installer.
const MAGIC: &[u8; 16] = b"STOMPDECK-SETUP1";
const TRAILER_LEN: usize = 32;

/// The app's program file.
pub const APP_EXE: &str = "stompdeck.exe";
/// The files the installer carries, in the order they are installed. The uninstaller removes
/// exactly these names and the few files the installer writes itself, never the whole folder.
pub const FILES: [&str; 3] = ["LICENSE.txt", "THIRD-PARTY-NOTICES.txt", APP_EXE];

/// One carried file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// File name in the install folder.
    pub name: String,
    /// The file's bytes.
    pub data: Vec<u8>,
}

/// The parts of an installer program.
#[derive(Debug, PartialEq, Eq)]
pub struct Parts<'a> {
    /// The setup program alone, which is written as `uninstall.exe`.
    pub stub: &'a [u8],
    /// The packed files, or `None` for a setup program without them, such as the uninstaller.
    pub packed: Option<&'a [u8]>,
}

/// Splits an installer program into the setup program and its packed files.
pub fn split(exe: &[u8]) -> Result<Parts<'_>, String> {
    let Some(trailer_at) = exe.len().checked_sub(TRAILER_LEN) else {
        return Ok(Parts { stub: exe, packed: None });
    };
    let trailer = &exe[trailer_at..];
    if &trailer[..16] != MAGIC {
        return Ok(Parts { stub: exe, packed: None });
    }
    let word = |at: usize| u64::from_le_bytes(trailer[at..at + 8].try_into().unwrap_or([0; 8]));
    let (packed_len, stub_len) = (word(16), word(24));
    let fits = stub_len.checked_add(packed_len).is_some_and(|n| n == trailer_at as u64);
    if !fits {
        return Err(DAMAGED.into());
    }
    let stub_len = stub_len as usize;
    Ok(Parts { stub: &exe[..stub_len], packed: Some(&exe[stub_len..trailer_at]) })
}

/// What the user is told when the files appended to the installer cannot be used.
pub const DAMAGED: &str = "The installer file is damaged. Download it again.";

/// Unpacks the files of [`Parts::packed`]. Fails if the checksum is wrong or the files are not
/// exactly those of [`FILES`].
pub fn unpack(packed: &[u8]) -> Result<Vec<File>, String> {
    let damaged = || DAMAGED.to_owned();
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(packed).map_err(|_| damaged())?;
    let mut at = 0usize;
    let mut take = |n: usize| -> Result<&[u8], String> {
        let end = at.checked_add(n).filter(|&e| e <= raw.len()).ok_or_else(damaged)?;
        let s = &raw[at..end];
        at = end;
        Ok(s)
    };
    let count = u32::from_le_bytes(take(4)?.try_into().map_err(|_| damaged())?) as usize;
    let mut files = Vec::with_capacity(count.min(FILES.len()));
    for _ in 0..count {
        let name_len = u16::from_le_bytes(take(2)?.try_into().map_err(|_| damaged())?) as usize;
        let name = String::from_utf8(take(name_len)?.to_vec()).map_err(|_| damaged())?;
        let len = u64::from_le_bytes(take(8)?.try_into().map_err(|_| damaged())?);
        let len = usize::try_from(len).map_err(|_| damaged())?;
        files.push(File { name, data: take(len)?.to_vec() });
    }
    check_names(&files).map_err(|_| damaged())?;
    Ok(files)
}

/// Checks that every name of [`FILES`] is there exactly once and nothing else is.
fn check_names(files: &[File]) -> Result<(), String> {
    for want in FILES {
        let n = files.iter().filter(|f| f.name == want).count();
        if n != 1 {
            return Err(format!("{want} found {n} times"));
        }
    }
    if let Some(f) = files.iter().find(|f| !FILES.contains(&f.name.as_str())) {
        return Err(format!("unexpected file {}", f.name));
    }
    Ok(())
}

/// Builds the packed installer from `stub`, a setup program without files, and `files`.
pub fn pack(stub: &[u8], files: &[File]) -> Result<Vec<u8>, String> {
    if split(stub)?.packed.is_some() {
        return Err("the setup program already carries files".into());
    }
    check_names(files)?;
    let mut raw = Vec::new();
    raw.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for f in files {
        raw.extend_from_slice(&(f.name.len() as u16).to_le_bytes());
        raw.extend_from_slice(f.name.as_bytes());
        raw.extend_from_slice(&(f.data.len() as u64).to_le_bytes());
        raw.extend_from_slice(&f.data);
    }
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 9);
    let mut out = Vec::with_capacity(stub.len() + packed.len() + TRAILER_LEN);
    out.extend_from_slice(stub);
    out.extend_from_slice(&packed);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(packed.len() as u64).to_le_bytes());
    out.extend_from_slice(&(stub.len() as u64).to_le_bytes());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> Vec<File> {
        FILES.iter().map(|n| File { name: (*n).into(), data: n.repeat(1000).into_bytes() }).collect()
    }

    #[test]
    fn pack_and_unpack_round_trip() {
        let stub = b"MZ setup program".to_vec();
        let exe = pack(&stub, &files()).unwrap();
        let parts = split(&exe).unwrap();
        assert_eq!(parts.stub, &stub[..]);
        assert_eq!(unpack(parts.packed.unwrap()).unwrap(), files());
    }

    #[test]
    fn a_plain_program_carries_nothing() {
        let parts = split(b"MZ setup program").unwrap();
        assert_eq!(parts.packed, None);
        assert_eq!(split(b"").unwrap().packed, None);
    }

    #[test]
    fn damage_is_found() {
        let mut exe = pack(b"MZ", &files()).unwrap();
        let mid = exe.len() / 2;
        exe[mid] ^= 0x55;
        let parts = split(&exe).unwrap();
        assert!(unpack(parts.packed.unwrap()).is_err(), "flipped byte must fail the checksum");
        // A trailer whose lengths do not add up.
        let mut exe = pack(b"MZ", &files()).unwrap();
        let n = exe.len();
        exe[n - 8] ^= 1;
        assert!(split(&exe).is_err());
    }

    #[test]
    fn only_the_known_files_are_packed() {
        let mut f = files();
        f.pop();
        assert!(pack(b"MZ", &f).is_err(), "a missing file");
        let mut f = files();
        f.push(File { name: "other.dll".into(), data: vec![1] });
        assert!(pack(b"MZ", &f).is_err(), "an unknown file");
        let packed = pack(b"MZ", &files()).unwrap();
        assert!(pack(&packed, &files()).is_err(), "packing twice");
    }
}
