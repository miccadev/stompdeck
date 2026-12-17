// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — rights and processes for the installer
// Copyright (C) 2026 Micca Dev
//
// Asks Windows for administrator rights, finds and closes a running copy of the app, and deletes
// the uninstaller after it has exited.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::ffi::c_void;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::Duration;

use stompdeck_look::win::{
    CloseHandle, EnumWindows, GetWindowThreadProcessId, Handle, IsWindowVisible, wide,
};

use super::SW_SHOWNORMAL;

const ERROR_CANCELLED: i32 = 1223;
const SEE_MASK_NOCLOSEPROCESS: u32 = 0x40;
const SEE_MASK_NOASYNC: u32 = 0x100;
const INFINITE: u32 = 0xFFFF_FFFF;
const WAIT_OBJECT_0: u32 = 0;
const TH32CS_SNAPPROCESS: u32 = 2;
const PROCESS_TERMINATE: u32 = 0x0001;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const SYNCHRONIZE: u32 = 0x0010_0000;
const WM_CLOSE: u32 = 0x0010;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[repr(C)]
struct ShellExecuteInfoW {
    size: u32,
    mask: u32,
    hwnd: Handle,
    verb: *const u16,
    file: *const u16,
    parameters: *const u16,
    directory: *const u16,
    show: i32,
    inst_app: Handle,
    id_list: *mut c_void,
    class: *const u16,
    hkey_class: Handle,
    hot_key: u32,
    icon_or_monitor: Handle,
    process: Handle,
}

#[repr(C)]
struct ProcessEntry32W {
    size: u32,
    usage: u32,
    process_id: u32,
    default_heap_id: usize,
    module_id: u32,
    threads: u32,
    parent_process_id: u32,
    pri_class_base: i32,
    flags: u32,
    exe_file: [u16; 260],
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteExW(info: *mut ShellExecuteInfoW) -> i32;
    fn IsUserAnAdmin() -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> Handle;
    fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry32W) -> i32;
    fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry32W) -> i32;
    fn OpenProcess(access: u32, inherit: i32, process_id: u32) -> Handle;
    fn QueryFullProcessImageNameW(process: Handle, flags: u32, name: *mut u16, size: *mut u32) -> i32;
    fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
    fn GetExitCodeProcess(process: Handle, code: *mut u32) -> i32;
    fn TerminateProcess(process: Handle, code: u32) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn PostMessageW(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> i32;
}

/// Whether this process runs with administrator rights.
pub fn is_elevated() -> bool {
    // SAFETY: plain call without arguments.
    unsafe { IsUserAnAdmin() != 0 }
}

/// How running with administrator rights ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Elevated {
    /// The elevated copy ran and exited with this code.
    Exited(u32),
    /// The user said No in the Windows prompt.
    Declined,
    /// Windows could not start it. The reason is worded to fit inside a sentence.
    Failed(String),
}

/// Runs this program again with administrator rights and waits for it. Windows shows its own
/// prompt first.
pub fn run_elevated(args: &str) -> Elevated {
    let Ok(exe) = std::env::current_exe() else {
        return Elevated::Failed("Windows could not tell where the installer file is".into());
    };
    let (verb, file, params) = (wide("runas"), wide(&exe), wide(args));
    let mut info = ShellExecuteInfoW {
        size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
        mask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        hwnd: null_mut(),
        verb: verb.as_ptr(),
        file: file.as_ptr(),
        parameters: params.as_ptr(),
        directory: null(),
        show: SW_SHOWNORMAL,
        inst_app: null_mut(),
        id_list: null_mut(),
        class: null(),
        hkey_class: null_mut(),
        hot_key: 0,
        icon_or_monitor: null_mut(),
        process: null_mut(),
    };
    // SAFETY: `info` is fully initialised and its strings live across the call.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let e = io::Error::last_os_error();
        return if e.raw_os_error() == Some(ERROR_CANCELLED) {
            Elevated::Declined
        } else {
            Elevated::Failed(crate::error_text(&e))
        };
    }
    if info.process.is_null() {
        return Elevated::Failed("Windows started the installer but gave no way to wait for it".into());
    }
    let mut code = 0u32;
    // SAFETY: `info.process` is the handle of the started process, closed once here.
    unsafe {
        WaitForSingleObject(info.process, INFINITE);
        GetExitCodeProcess(info.process, &mut code);
        CloseHandle(info.process);
    }
    Elevated::Exited(code)
}

/// Process ids whose program is `exe`.
fn processes_of(exe: &Path) -> Vec<u32> {
    let want = exe.to_string_lossy().to_lowercase();
    let file = exe.file_name().map(|f| f.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut found = Vec::new();
    // SAFETY: plain call. The snapshot handle is closed below.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap.is_null() || snap as isize == -1 {
        return found;
    }
    // SAFETY: all zeros is a valid PROCESSENTRY32W.
    let mut entry: ProcessEntry32W = unsafe { std::mem::zeroed() };
    entry.size = std::mem::size_of::<ProcessEntry32W>() as u32;
    // SAFETY: `snap` is open, and `entry` is zeroed with its size set as the API requires.
    let mut more = unsafe { Process32FirstW(snap, &mut entry) } != 0;
    while more {
        let end = entry.exe_file.iter().position(|&c| c == 0).unwrap_or(260);
        if String::from_utf16_lossy(&entry.exe_file[..end]).to_lowercase() == file {
            // SAFETY: plain call asking for query rights only. The handle is closed below.
            let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.process_id) };
            if !h.is_null() {
                let mut buf = [0u16; 1024];
                let mut len = buf.len() as u32;
                // SAFETY: `buf` holds `len` units, and Windows writes the path into it.
                if unsafe { QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) } != 0
                    && String::from_utf16_lossy(&buf[..len as usize]).to_lowercase() == want
                {
                    found.push(entry.process_id);
                }
                // SAFETY: the handle was opened above and is closed only here.
                unsafe { CloseHandle(h) };
            }
        }
        // SAFETY: as for Process32FirstW.
        more = unsafe { Process32NextW(snap, &mut entry) } != 0;
    }
    // SAFETY: the snapshot was opened above and is closed only here.
    unsafe { CloseHandle(snap) };
    found
}

/// Whether the app at `exe` is running.
pub fn is_running(exe: &Path) -> bool {
    !processes_of(exe).is_empty()
}

unsafe extern "system" fn close_windows_of(hwnd: Handle, pid: isize) -> i32 {
    let mut owner = 0u32;
    // SAFETY: `hwnd` comes from EnumWindows and `owner` is a valid out pointer. WM_CLOSE only asks
    // the app to close itself.
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut owner);
        if owner as isize == pid && IsWindowVisible(hwnd) != 0 {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
    }
    1
}

/// Closes every running copy of the app at `exe`. Its windows are asked to close first, so the app
/// saves its settings as on a normal exit. Whatever still runs after `grace` is ended. A copy that
/// cannot be opened does not stop the others from being closed.
pub fn close_app(exe: &Path, grace: Duration) -> Result<(), String> {
    let mut problems = Vec::new();
    let mut open = Vec::new();
    for pid in processes_of(exe) {
        // SAFETY: plain call asking for wait and terminate rights. The handle is closed below.
        let h = unsafe { OpenProcess(SYNCHRONIZE | PROCESS_TERMINATE, 0, pid) };
        if h.is_null() {
            problems.push(format!(
                "Stompdeck Editor (process {pid}) could not be closed: {}.",
                crate::error_text(&io::Error::last_os_error())
            ));
            continue;
        }
        // SAFETY: the callback only reads window data and posts WM_CLOSE.
        unsafe { EnumWindows(close_windows_of, pid as isize) };
        open.push(h);
    }
    // Every copy was asked to close before the first wait, so they all share one grace period.
    let deadline = std::time::Instant::now() + grace;
    for h in open {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let ms = u32::try_from(left.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: `h` is open and is closed once at the end.
        unsafe {
            if WaitForSingleObject(h, ms) != WAIT_OBJECT_0 {
                TerminateProcess(h, 1);
                WaitForSingleObject(h, 5_000);
            }
            CloseHandle(h);
        }
    }
    if processes_of(exe).is_empty() {
        Ok(())
    } else if problems.is_empty() {
        Err("Stompdeck Editor is still running. Close it and try again.".into())
    } else {
        Err(problems.join(" "))
    }
}

/// Deletes `file`, then its folder `dir` if it is empty, a moment after this program has exited.
/// A running program cannot delete itself, so a hidden command prompt does it.
pub fn delete_after_exit(file: &Path, dir: &Path, windows: &Path) -> io::Result<()> {
    let cmd = windows.join("System32").join("cmd.exe");
    let line = format!(
        "/d /s /c \"ping -n 3 127.0.0.1 >nul & del /f /q \"{f}\" 2>nul & if exist \"{f}\" (ping -n 3 127.0.0.1 >nul & del /f /q \"{f}\" 2>nul) & rmdir \"{d}\" 2>nul\"",
        f = file.display(),
        d = dir.display()
    );
    std::process::Command::new(cmd)
        .raw_arg(line)
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every running copy is closed, not just the first, and they share one grace period. Two
    /// copies of a window-less system program stand in for the app.
    #[test]
    fn close_app_ends_every_copy() {
        let dir = std::env::temp_dir().join(format!("stompdeck-close-app-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("close-test-app.exe");
        let windows = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap();
        std::fs::copy(windows.join("System32").join("ping.exe"), &exe).unwrap();
        let mut copies: Vec<_> = (0..2)
            .map(|_| {
                std::process::Command::new(&exe)
                    .args(["-n", "60", "127.0.0.1"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .stdout(std::process::Stdio::null())
                    .spawn()
                    .unwrap()
            })
            .collect();
        assert_eq!(processes_of(&exe).len(), 2);
        let started = std::time::Instant::now();
        assert_eq!(close_app(&exe, Duration::from_millis(300)), Ok(()));
        assert!(started.elapsed() < Duration::from_secs(5), "one grace period for all copies");
        for c in &mut copies {
            assert!(c.try_wait().unwrap().is_some());
        }
        assert!(!is_running(&exe));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
