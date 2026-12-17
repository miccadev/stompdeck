// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — COM objects of the installer
// Copyright (C) 2026 Micca Dev
//
// Creates Start menu and desktop shortcuts with the Shell Link object and shows the folder picker
// with the File Open dialog. Both are called through their vtables, without a Windows crate.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::ffi::c_void;
use std::io;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use stompdeck_look::win::{Guid, Handle, take_co_string, wide};

use super::guid;
use crate::install::Shortcuts;

type Hresult = i32;

// COM classes and interfaces.
const CLSID_SHELL_LINK: Guid = guid(0x0002_1401, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_ISHELL_LINK_W: Guid = guid(0x0002_14F9, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IPERSIST_FILE: Guid = guid(0x0000_010B, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const CLSID_FILE_OPEN_DIALOG: Guid =
    guid(0xDC1C_5A9C, 0xE88A, 0x4DDE, [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7]);
const IID_IFILE_OPEN_DIALOG: Guid =
    guid(0xD57C_7288, 0xD4AD, 0x4768, [0xBE, 0x02, 0x9D, 0x96, 0x95, 0x32, 0xD9, 0x60]);
const IID_ISHELL_ITEM: Guid =
    guid(0x4382_6D1E, 0xE718, 0x42EE, [0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE]);
const CLSCTX_INPROC_SERVER: u32 = 1;
const COINIT_APARTMENTTHREADED: u32 = 2;
const FOS_PICKFOLDERS: u32 = 0x20;
const FOS_FORCEFILESYSTEM: u32 = 0x40;
const SIGDN_FILESYSPATH: u32 = 0x8005_8000;

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> Hresult;
    fn CoCreateInstance(
        clsid: *const Guid,
        outer: *mut c_void,
        context: u32,
        iid: *const Guid,
        out: *mut *mut c_void,
    ) -> Hresult;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHCreateItemFromParsingName(
        path: *const u16,
        ctx: *mut c_void,
        iid: *const Guid,
        out: *mut *mut c_void,
    ) -> Hresult;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetActiveWindow() -> Handle;
}

/// Function `index` of a COM object's vtable.
///
/// # Safety
/// `obj` must be a live COM interface pointer whose vtable has more than `index` entries, and
/// `F` must be the exact function type of that entry.
unsafe fn method<F: Copy>(obj: *mut c_void, index: usize) -> F {
    // SAFETY: a COM object starts with a pointer to its vtable of function pointers.
    unsafe {
        let vtable = *(obj as *const *const usize);
        std::mem::transmute_copy(&*vtable.add(index))
    }
}

type FnRelease = unsafe extern "system" fn(*mut c_void) -> u32;
type FnQueryInterface = unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> Hresult;
type FnSetText = unsafe extern "system" fn(*mut c_void, *const u16) -> Hresult;

/// A COM interface pointer released on drop.
struct Com(*mut c_void);

impl Drop for Com {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the pointer is live, and IUnknown::Release is entry 2.
            unsafe { method::<FnRelease>(self.0, 2)(self.0) };
        }
    }
}

/// Turns a failed HRESULT into an error saying that Windows could not `what`.
fn check(hr: Hresult, what: &str) -> io::Result<()> {
    if hr >= 0 {
        Ok(())
    } else {
        Err(io::Error::other(format!("Windows could not {what} (error 0x{hr:08X}).")))
    }
}

/// Starts COM on this thread in a single-threaded apartment, as the shell objects require.
pub fn com_init() {
    // SAFETY: no pointers are passed. COM already running on this thread, in this mode or in the
    // one eframe chose, does no harm.
    unsafe { CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED) };
}

fn create(clsid: &Guid, iid: &Guid) -> io::Result<Com> {
    let mut p = null_mut();
    // SAFETY: the GUIDs and the out pointer are valid. On success `p` is an interface pointer that
    // the returned `Com` releases.
    let hr = unsafe { CoCreateInstance(clsid, null_mut(), CLSCTX_INPROC_SERVER, iid, &mut p) };
    check(hr, "start its shortcut and folder service")?;
    Ok(Com(p))
}

/// Shortcuts through the Shell Link object.
pub struct ShellLinks;

impl Shortcuts for ShellLinks {
    fn create(&mut self, link: &Path, target: &Path, workdir: &Path, description: &str) -> io::Result<()> {
        com_init();
        let sl = create(&CLSID_SHELL_LINK, &IID_ISHELL_LINK_W)?;
        // IShellLinkW entries: 7 SetDescription, 9 SetWorkingDirectory, 17 SetIconLocation,
        // 20 SetPath.
        // SAFETY: `sl` is an IShellLinkW and each entry has the type given. The strings are
        // NUL-terminated and live across each call.
        unsafe {
            check(method::<FnSetText>(sl.0, 20)(sl.0, wide(target).as_ptr()), "set the shortcut's target")?;
            check(method::<FnSetText>(sl.0, 9)(sl.0, wide(workdir).as_ptr()), "set the shortcut's folder")?;
            check(
                method::<FnSetText>(sl.0, 7)(sl.0, wide(description).as_ptr()),
                "set the shortcut's tooltip",
            )?;
            type FnSetIcon = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> Hresult;
            check(method::<FnSetIcon>(sl.0, 17)(sl.0, wide(target).as_ptr(), 0), "set the shortcut's icon")?;
        }
        let mut pf = null_mut();
        // SAFETY: IUnknown::QueryInterface is entry 0 of every interface. `pf` is a valid out
        // pointer and on success holds an IPersistFile, released by `Com` below.
        let hr = unsafe { method::<FnQueryInterface>(sl.0, 0)(sl.0, &IID_IPERSIST_FILE, &mut pf) };
        check(hr, "save the shortcut")?;
        let pf = Com(pf);
        type FnSave = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> Hresult;
        let link = wide(link);
        // SAFETY: `pf` is an IPersistFile, whose Save is entry 6. `link` is NUL-terminated and
        // lives across the call.
        let hr = unsafe { method::<FnSave>(pf.0, 6)(pf.0, link.as_ptr(), 1) };
        check(hr, "save the shortcut")
    }
}

/// Lets the user pick a folder, starting at `start`. Returns `None` if the user cancels or the
/// dialog fails.
pub fn pick_folder(start: &Path) -> Option<PathBuf> {
    com_init();
    let dialog = create(&CLSID_FILE_OPEN_DIALOG, &IID_IFILE_OPEN_DIALOG).ok()?;
    let d = dialog.0;
    // IFileOpenDialog entries: 3 Show, 9 SetOptions, 10 GetOptions, 12 SetFolder, 17 SetTitle,
    // 20 GetResult.
    type FnGetOptions = unsafe extern "system" fn(*mut c_void, *mut u32) -> Hresult;
    type FnSetOptions = unsafe extern "system" fn(*mut c_void, u32) -> Hresult;
    type FnSetFolder = unsafe extern "system" fn(*mut c_void, *mut c_void) -> Hresult;
    type FnShow = unsafe extern "system" fn(*mut c_void, Handle) -> Hresult;
    type FnGetResult = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> Hresult;
    type FnDisplayName = unsafe extern "system" fn(*mut c_void, u32, *mut *mut u16) -> Hresult;
    // SAFETY: `d` is an IFileOpenDialog with the vtable entries named above. Every pointer passed
    // lives across its call, and returned interfaces are wrapped in `Com` and released.
    unsafe {
        // Without its options read, the dialog starts from none of them, which is harmless. Without
        // the folder option set it would pick files, so it is not shown then.
        let mut options = 0u32;
        if method::<FnGetOptions>(d, 10)(d, &mut options) < 0 {
            options = 0;
        }
        if method::<FnSetOptions>(d, 9)(d, options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM) < 0 {
            return None;
        }
        // A missing title leaves Windows' own, which is harmless.
        let _ = method::<FnSetText>(d, 17)(d, wide("Choose the install folder").as_ptr());
        // Open at the nearest folder that exists.
        if let Some(existing) = start.ancestors().find(|p| p.is_dir()) {
            let mut item = null_mut();
            if SHCreateItemFromParsingName(wide(existing).as_ptr(), null_mut(), &IID_ISHELL_ITEM, &mut item)
                >= 0
            {
                let item = Com(item);
                method::<FnSetFolder>(d, 12)(d, item.0);
            }
        }
        if method::<FnShow>(d, 3)(d, GetActiveWindow()) < 0 {
            return None;
        }
        let mut item = null_mut();
        if method::<FnGetResult>(d, 20)(d, &mut item) < 0 {
            return None;
        }
        let item = Com(item);
        let mut name = null_mut();
        if method::<FnDisplayName>(item.0, 5)(item.0, SIGDN_FILESYSPATH, &mut name) < 0 {
            return None;
        }
        take_co_string(name)
    }
}
