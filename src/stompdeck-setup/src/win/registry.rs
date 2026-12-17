// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — the Windows registry for the installer
// Copyright (C) 2026 Micca Dev
//
// Implements the installer's `Registry` trait on the real registry through advapi32, always in
// its 64-bit view.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::ffi::c_void;
use std::io;
use std::ptr::{null, null_mut};

use stompdeck_look::win::wide;

use crate::registry::{Registry, Root, Value, Values};

const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
const HKEY_LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
const KEY_READ: u32 = 0x2_0019;
const KEY_WRITE: u32 = 0x2_0006;
const KEY_SET_VALUE: u32 = 0x0002;
const KEY_WOW64_64KEY: u32 = 0x0100;
const KEY_QUERY_VALUE: u32 = 0x0001;
const KEY_ENUMERATE_SUB_KEYS: u32 = 0x0008;
const DELETE: u32 = 0x1_0000;
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const REG_DWORD: u32 = 4;
const ERROR_SUCCESS: i32 = 0;
const ERROR_FILE_NOT_FOUND: i32 = 2;
const ERROR_MORE_DATA: i32 = 234;
const ERROR_NO_MORE_ITEMS: i32 = 259;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegCreateKeyExW(
        key: isize,
        sub_key: *const u16,
        reserved: u32,
        class: *const u16,
        options: u32,
        sam: u32,
        security: *const c_void,
        result: *mut isize,
        disposition: *mut u32,
    ) -> i32;
    fn RegOpenKeyExW(key: isize, sub_key: *const u16, options: u32, sam: u32, result: *mut isize) -> i32;
    fn RegSetValueExW(
        key: isize,
        name: *const u16,
        reserved: u32,
        kind: u32,
        data: *const u8,
        len: u32,
    ) -> i32;
    fn RegEnumValueW(
        key: isize,
        index: u32,
        name: *mut u16,
        name_len: *mut u32,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        data_len: *mut u32,
    ) -> i32;
    fn RegDeleteTreeW(key: isize, sub_key: *const u16) -> i32;
    fn RegDeleteValueW(key: isize, name: *const u16) -> i32;
    fn RegQueryInfoKeyW(
        key: isize,
        class: *mut u16,
        class_len: *mut u32,
        reserved: *mut u32,
        sub_keys: *mut u32,
        max_sub_key_len: *mut u32,
        max_class_len: *mut u32,
        values: *mut u32,
        max_value_name_len: *mut u32,
        max_value_len: *mut u32,
        security_descriptor: *mut u32,
        last_write_time: *mut u64,
    ) -> i32;
    fn RegDeleteKeyExW(key: isize, sub_key: *const u16, sam: u32, reserved: u32) -> i32;
    fn RegCloseKey(key: isize) -> i32;
}

fn win_error(code: i32, what: &str) -> io::Error {
    let e = io::Error::from_raw_os_error(code);
    io::Error::new(e.kind(), format!("{what}: {e}"))
}

/// The real registry, in its 64-bit view.
pub struct WinRegistry;

fn hive(root: Root) -> isize {
    match root {
        Root::CurrentUser => HKEY_CURRENT_USER,
        Root::LocalMachine => HKEY_LOCAL_MACHINE,
    }
}

/// Opens `key` with `access` in the 64-bit view, or returns `None` if it does not exist. The
/// caller closes it with `RegCloseKey`.
fn open_key(root: Root, key: &str, access: u32) -> io::Result<Option<isize>> {
    let mut h = 0isize;
    // SAFETY: valid hive, NUL-terminated key name, `h` receives the opened key.
    let r = unsafe { RegOpenKeyExW(hive(root), wide(key).as_ptr(), 0, access | KEY_WOW64_64KEY, &mut h) };
    match r {
        ERROR_SUCCESS => Ok(Some(h)),
        ERROR_FILE_NOT_FOUND => Ok(None),
        _ => Err(win_error(r, key)),
    }
}

/// Opens `key` for writing, creating it and the keys above it if needed. The caller closes it with
/// `RegCloseKey`.
fn create_key(root: Root, key: &str) -> io::Result<isize> {
    let mut h = 0isize;
    // SAFETY: valid hive, NUL-terminated key name, `h` receives the created key.
    let r = unsafe {
        RegCreateKeyExW(
            hive(root),
            wide(key).as_ptr(),
            0,
            null(),
            0,
            KEY_WRITE | KEY_WOW64_64KEY,
            null(),
            &mut h,
            null_mut(),
        )
    };
    if r != ERROR_SUCCESS {
        return Err(win_error(r, key));
    }
    Ok(h)
}

/// Sets value `name` of the open key `h`. The name `""` stands for the default value.
fn set_value(h: isize, name: &str, value: &Value) -> io::Result<()> {
    let (kind, data): (u32, Vec<u8>) = match value {
        Value::Str(s) => (REG_SZ, wide(s).iter().flat_map(|u| u.to_le_bytes()).collect()),
        Value::Dword(d) => (REG_DWORD, d.to_le_bytes().to_vec()),
    };
    // SAFETY: `h` is open, the name is NUL-terminated and `data` holds the length passed.
    let r = unsafe { RegSetValueExW(h, wide(name).as_ptr(), 0, kind, data.as_ptr(), data.len() as u32) };
    if r != ERROR_SUCCESS {
        return Err(win_error(r, name));
    }
    Ok(())
}

impl Registry for WinRegistry {
    fn read(&self, root: Root, key: &str) -> io::Result<Option<Values>> {
        let Some(h) = open_key(root, key, KEY_READ)? else { return Ok(None) };
        let mut values = Vec::new();
        // A value name has at most 16,383 characters. The data buffer grows when a value needs
        // more.
        let (mut name, mut data) = (vec![0u16; 16_384], vec![0u8; 65_536]);
        let mut index = 0;
        loop {
            let (mut name_len, mut data_len, mut kind) = (name.len() as u32, data.len() as u32, 0u32);
            // SAFETY: the buffers are as large as the lengths passed, and Windows writes within
            // them.
            let r = unsafe {
                RegEnumValueW(
                    h,
                    index,
                    name.as_mut_ptr(),
                    &mut name_len,
                    null_mut(),
                    &mut kind,
                    data.as_mut_ptr(),
                    &mut data_len,
                )
            };
            if r == ERROR_NO_MORE_ITEMS {
                break;
            }
            if r == ERROR_MORE_DATA && data_len as usize > data.len() {
                // Windows has said how much this value needs, so read the same value again.
                data.resize(data_len as usize, 0);
                continue;
            }
            index += 1;
            if r != ERROR_SUCCESS {
                // SAFETY: `h` was opened above and is closed once.
                unsafe { RegCloseKey(h) };
                return Err(win_error(r, key));
            }
            let value_name = String::from_utf16_lossy(&name[..name_len as usize]);
            let bytes = &data[..data_len as usize];
            let value = match kind {
                REG_SZ | REG_EXPAND_SZ => {
                    let units: Vec<u16> =
                        bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
                    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
                    Some(Value::Str(String::from_utf16_lossy(&units[..end])))
                }
                REG_DWORD if bytes.len() == 4 => {
                    Some(Value::Dword(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])))
                }
                _ => None,
            };
            if let Some(v) = value {
                values.push((value_name, v));
            }
        }
        // SAFETY: `h` was opened above and is closed once.
        unsafe { RegCloseKey(h) };
        Ok(Some(values))
    }

    fn write(&mut self, root: Root, key: &str, values: &Values) -> io::Result<()> {
        self.delete(root, key)?;
        let h = create_key(root, key)?;
        let result = values.iter().try_for_each(|(name, value)| set_value(h, name, value));
        // SAFETY: `h` was created above and is closed once.
        unsafe { RegCloseKey(h) };
        result
    }

    fn set(&mut self, root: Root, key: &str, name: &str, value: &Value) -> io::Result<()> {
        let h = create_key(root, key)?;
        let result = set_value(h, name, value);
        // SAFETY: `h` was created above and is closed once.
        unsafe { RegCloseKey(h) };
        result
    }

    fn delete_value(&mut self, root: Root, key: &str, name: &str) -> io::Result<()> {
        let Some(h) = open_key(root, key, KEY_SET_VALUE)? else { return Ok(()) };
        // SAFETY: `h` is open and the name is NUL-terminated.
        let r = unsafe { RegDeleteValueW(h, wide(name).as_ptr()) };
        // SAFETY: `h` was opened above and is closed once.
        unsafe { RegCloseKey(h) };
        if r != ERROR_SUCCESS && r != ERROR_FILE_NOT_FOUND {
            return Err(win_error(r, &format!("{key}\\{name}")));
        }
        Ok(())
    }

    fn delete_if_empty(&mut self, root: Root, key: &str) -> io::Result<()> {
        let Some(h) = open_key(root, key, KEY_READ)? else { return Ok(()) };
        let (mut sub_keys, mut values) = (0u32, 0u32);
        // SAFETY: `h` is open. Only the two counts are asked for, and every other pointer is null.
        let r = unsafe {
            RegQueryInfoKeyW(
                h,
                null_mut(),
                null_mut(),
                null_mut(),
                &mut sub_keys,
                null_mut(),
                null_mut(),
                &mut values,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        // SAFETY: `h` was opened above and is closed once.
        unsafe { RegCloseKey(h) };
        if r != ERROR_SUCCESS {
            return Err(win_error(r, key));
        }
        if sub_keys > 0 || values > 0 {
            return Ok(());
        }
        // SAFETY: valid hive and NUL-terminated key name.
        let r = unsafe { RegDeleteKeyExW(hive(root), wide(key).as_ptr(), KEY_WOW64_64KEY, 0) };
        if r != ERROR_SUCCESS && r != ERROR_FILE_NOT_FOUND {
            return Err(win_error(r, key));
        }
        Ok(())
    }

    fn exists(&self, root: Root, key: &str) -> io::Result<bool> {
        let h = open_key(root, key, KEY_READ)?;
        if let Some(h) = h {
            // SAFETY: `h` was opened by `open_key` and is closed once.
            unsafe { RegCloseKey(h) };
        }
        Ok(h.is_some())
    }

    fn delete(&mut self, root: Root, key: &str) -> io::Result<()> {
        // RegDeleteTreeW has no view flag and would use this program's own view when given a key
        // name. Opened here in the 64-bit view, the key's tree is emptied in that view.
        let Some(h) = open_key(root, key, DELETE | KEY_ENUMERATE_SUB_KEYS | KEY_QUERY_VALUE | KEY_SET_VALUE)?
        else {
            return Ok(());
        };
        // SAFETY: `h` was opened by `open_key`. A null sub-key name empties `h` itself.
        let r = unsafe { RegDeleteTreeW(h, null()) };
        // SAFETY: `h` was opened by `open_key` and is closed once.
        unsafe { RegCloseKey(h) };
        if r != ERROR_SUCCESS && r != ERROR_FILE_NOT_FOUND {
            return Err(win_error(r, key));
        }
        // SAFETY: valid hive and NUL-terminated key name.
        let r = unsafe { RegDeleteKeyExW(hive(root), wide(key).as_ptr(), KEY_WOW64_64KEY, 0) };
        if r != ERROR_SUCCESS && r != ERROR_FILE_NOT_FOUND {
            return Err(win_error(r, key));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key with values and sub-keys goes completely. The scratch key lives under the current
    /// user's Software key and is removed by the test itself.
    #[test]
    fn delete_removes_the_whole_tree() {
        let base = format!(r"Software\Stompdeck-registry-test-{}", std::process::id());
        let deep = format!(r"{base}\one\two");
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = WinRegistry.delete(Root::CurrentUser, &self.0);
            }
        }
        let _cleanup = Cleanup(base.clone());
        let mut reg = WinRegistry;
        let values: Values = vec![("Name".into(), Value::Str("x".into())), ("Count".into(), Value::Dword(3))];
        reg.write(Root::CurrentUser, &base, &values).unwrap();
        reg.write(Root::CurrentUser, &deep, &values).unwrap();
        assert!(reg.exists(Root::CurrentUser, &deep).unwrap());
        reg.delete(Root::CurrentUser, &base).unwrap();
        assert!(!reg.exists(Root::CurrentUser, &base).unwrap());
        reg.delete(Root::CurrentUser, &base).unwrap();
    }
}
