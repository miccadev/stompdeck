// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — one running copy at a time
// Copyright (C) 2026 Micca Dev
//
// Keeps the app and the installer to one running copy per user session. A named mutex marks the
// running copy, and the app listens on a named pipe so that a second start can pass it a file to
// open before exiting.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Call [`claim`] at start-up. The first copy keeps the [`Guard`] until it exits, and the app also
//! calls [`serve`]. A later start of the app passes its request on with [`hand_over`] and then
//! calls [`bring_to_front`]. A later start of the installer calls [`bring_titled_to_front`].

use std::time::Duration;

/// Name the app claims its instance under.
pub const APP: &str = "Editor";
/// Name shared by the installer and the uninstaller, which are one program.
pub const SETUP: &str = "Setup";

/// What a second start asks of the running copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Come to the front.
    Focus,
    /// Come to the front and open this file.
    Open(String),
}

impl Request {
    /// Encodes the request as one line for the pipe.
    fn to_line(&self) -> String {
        match self {
            Request::Focus => "focus\n".to_owned(),
            Request::Open(path) => format!("open {path}\n"),
        }
    }

    fn from_line(line: &str) -> Option<Request> {
        let line = line.trim_end_matches(['\r', '\n']);
        match line.split_once(' ') {
            Some(("open", path)) if !path.is_empty() => Some(Request::Open(path.to_owned())),
            None if line == "focus" => Some(Request::Focus),
            _ => None,
        }
    }
}

/// Outcome of [`claim`].
pub enum Claim {
    /// This is the only copy. Keep the guard until the program ends.
    First(Guard),
    /// Another copy is already running.
    Running,
}

/// Marks this copy as running until it is dropped.
pub struct Guard {
    #[cfg(windows)]
    mutex: sys::Handle,
}

/// Replaces anything but ASCII letters, digits, `-`, `_` and `.`, so the user name is safe in a
/// kernel object name.
fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
        .collect()
}

fn user() -> String {
    clean(&std::env::var("USERNAME").unwrap_or_else(|_| "user".to_owned()))
}

/// One mutex per user and program, in the session's own namespace.
fn mutex_name(program: &str) -> String {
    format!(r"Local\Stompdeck-{}-{}", clean(program), user())
}

/// Pipes have no per-session namespace, so the name includes the session id.
fn pipe_name(program: &str) -> String {
    format!(r"\\.\pipe\Stompdeck-{}-{}-{}", clean(program), sys::session_id(), user())
}

/// Checks whether this is the only running copy of `program` in this user session.
///
/// If Windows cannot tell, the program runs anyway. A second window is better than refusing to
/// start.
pub fn claim(program: &str) -> Claim {
    sys::claim(&mutex_name(program))
}

/// Listens for later starts of `program` on a background thread. `deliver` runs on that thread for
/// each request, after the sender has been told it arrived.
pub fn serve(program: &str, deliver: impl Fn(Request) + Send + 'static) -> std::io::Result<()> {
    sys::serve(pipe_name(program), Box::new(deliver))
}

/// Passes `request` to the running copy of `program` and returns its process id. Waits up to `wait`
/// for the pipe, since that copy may still be starting.
pub fn hand_over(program: &str, request: &Request, wait: Duration) -> Result<u32, String> {
    sys::hand_over(&pipe_name(program), request, wait)
}

/// Brings the main window of process `pid` to the front and restores it if minimised. Returns
/// false if the process has no visible window yet. Untitled windows are skipped because the window
/// library keeps a hidden helper window that Windows still counts as visible.
pub fn bring_to_front(pid: u32) -> bool {
    sys::bring_to_front(|win_pid, title| win_pid == pid && !title.is_empty())
}

/// Brings the first visible window of another process whose title is one of `titles` to the front.
pub fn bring_titled_to_front(titles: &[&str]) -> bool {
    let me = std::process::id();
    sys::bring_to_front(|pid, title| pid != me && titles.contains(&title))
}

/// Asks Windows 11 to round the corners of this thread's window titled `title`, which the installer
/// uses for its frameless window. Older versions keep square corners. Returns false if no such
/// window was found.
pub fn round_corners(title: &str) -> bool {
    sys::round_corners(title)
}

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;
    use std::io;
    use std::ptr::{null, null_mut};
    use std::time::{Duration, Instant};

    use super::{Claim, Guard, Request};
    pub use crate::win::Handle;
    use crate::win::{CloseHandle, EnumWindows, GetWindowThreadProcessId, Hwnd, IsWindowVisible, wide};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(attrs: *const c_void, initial_owner: i32, name: *const u16) -> Handle;
        fn CreateNamedPipeW(
            name: *const u16,
            open_mode: u32,
            pipe_mode: u32,
            max_instances: u32,
            out_size: u32,
            in_size: u32,
            timeout_ms: u32,
            attrs: *const c_void,
        ) -> Handle;
        fn ConnectNamedPipe(h: Handle, overlapped: *mut c_void) -> i32;
        fn DisconnectNamedPipe(h: Handle) -> i32;
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            attrs: *const c_void,
            disposition: u32,
            flags: u32,
            template: Handle,
        ) -> Handle;
        fn WaitNamedPipeW(name: *const u16, timeout_ms: u32) -> i32;
        fn GetNamedPipeServerProcessId(h: Handle, pid: *mut u32) -> i32;
        fn ReadFile(h: Handle, buf: *mut u8, len: u32, read: *mut u32, overlapped: *mut c_void) -> i32;
        fn WriteFile(h: Handle, buf: *const u8, len: u32, written: *mut u32, overlapped: *mut c_void) -> i32;
        fn FlushFileBuffers(h: Handle) -> i32;
        fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
        fn GetCurrentProcessId() -> u32;
        fn GetCurrentThreadId() -> u32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn AllowSetForegroundWindow(pid: u32) -> i32;
        fn EnumThreadWindows(thread: u32, f: crate::win::EnumProc, data: isize) -> i32;
        fn GetWindow(w: Hwnd, cmd: u32) -> Hwnd;
        fn GetWindowTextW(w: Hwnd, buf: *mut u16, len: i32) -> i32;
        fn IsIconic(w: Hwnd) -> i32;
        fn ShowWindow(w: Hwnd, cmd: i32) -> i32;
        fn SetForegroundWindow(w: Hwnd) -> i32;
        fn BringWindowToTop(w: Hwnd) -> i32;
    }

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(w: Hwnd, attr: u32, value: *const c_void, size: u32) -> i32;
    }

    const ERROR_FILE_NOT_FOUND: i32 = 2;
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_ALREADY_EXISTS: i32 = 183;
    const ERROR_PIPE_BUSY: i32 = 231;
    const ERROR_PIPE_CONNECTED: i32 = 535;
    const PIPE_ACCESS_DUPLEX: u32 = 0x3;
    const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
    const PIPE_TYPE_BYTE: u32 = 0x0;
    const PIPE_WAIT: u32 = 0x0;
    const PIPE_REJECT_REMOTE_CLIENTS: u32 = 0x8;
    const PIPE_UNLIMITED_INSTANCES: u32 = 255;
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const OPEN_EXISTING: u32 = 3;
    const GW_OWNER: u32 = 4;
    const SW_RESTORE: i32 = 9;
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_ROUND: u32 = 2;
    /// Longest request line accepted. A real path is far shorter.
    const MAX_LINE: usize = 64 * 1024;

    fn invalid(h: Handle) -> bool {
        h.is_null() || h as isize == -1
    }

    fn last_error() -> i32 {
        io::Error::last_os_error().raw_os_error().unwrap_or(0)
    }

    pub fn session_id() -> u32 {
        let mut s = 0;
        // SAFETY: `s` is a valid out pointer.
        unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut s) };
        s
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            if !invalid(self.mutex) {
                // SAFETY: the handle came from CreateMutexW and is closed only here.
                unsafe { CloseHandle(self.mutex) };
            }
        }
    }

    /// Creates the named mutex, or finds that another copy already has it.
    pub fn claim(name: &str) -> Claim {
        let name = wide(name);
        // SAFETY: `name` is NUL-terminated UTF-16 and outlives the call.
        let h = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
        let err = last_error();
        if invalid(h) {
            // Access denied means the mutex exists, so another copy holds it.
            return if err == ERROR_ACCESS_DENIED {
                Claim::Running
            } else {
                Claim::First(Guard { mutex: h })
            };
        }
        if err == ERROR_ALREADY_EXISTS {
            // SAFETY: `h` is our own handle to the existing mutex, closed once.
            unsafe { CloseHandle(h) };
            return Claim::Running;
        }
        Claim::First(Guard { mutex: h })
    }

    /// An open pipe handle, closed when dropped.
    struct Pipe(Handle);

    // SAFETY: pipe handles work from any thread, and each `Pipe` has a single owner.
    unsafe impl Send for Pipe {}

    impl Drop for Pipe {
        fn drop(&mut self) {
            // SAFETY: the handle was checked when the `Pipe` was made and is closed only here.
            unsafe { CloseHandle(self.0) };
        }
    }

    impl Pipe {
        fn write_all(&self, bytes: &[u8]) -> io::Result<()> {
            let mut done = 0;
            while done < bytes.len() {
                let mut n = 0u32;
                let rest = &bytes[done..];
                // SAFETY: `rest` is valid for its length and `n` is a valid out pointer.
                if unsafe { WriteFile(self.0, rest.as_ptr(), rest.len() as u32, &mut n, null_mut()) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                done += n as usize;
            }
            Ok(())
        }

        /// Reads up to and including the first newline, or to the end of the input.
        fn read_line(&self) -> io::Result<String> {
            let mut out = Vec::new();
            let mut buf = [0u8; 512];
            while !out.contains(&b'\n') && out.len() < MAX_LINE {
                let mut n = 0u32;
                // SAFETY: `buf` is valid for its length and `n` is a valid out pointer.
                if unsafe { ReadFile(self.0, buf.as_mut_ptr(), buf.len() as u32, &mut n, null_mut()) } == 0 {
                    if out.is_empty() {
                        return Err(io::Error::last_os_error());
                    }
                    break;
                }
                if n == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..n as usize]);
            }
            Ok(String::from_utf8_lossy(&out).into_owned())
        }
    }

    /// Creates the pipe and answers later starts on a background thread.
    pub fn serve(name: String, deliver: Box<dyn Fn(Request) + Send>) -> io::Result<()> {
        let first = make_pipe(&name)?;
        std::thread::Builder::new().name("stompdeck-instance".into()).spawn(move || {
            let mut next = Some(first);
            loop {
                let pipe = match next.take().map_or_else(|| make_pipe(&name), Ok) {
                    Ok(p) => p,
                    // Someone else took the pipe name. Stop serving and let the app run on.
                    Err(_) => return,
                };
                // SAFETY: `pipe.0` is a valid pipe handle, and the connect blocks without overlapped I/O.
                let ok = unsafe { ConnectNamedPipe(pipe.0, null_mut()) } != 0;
                if !ok && last_error() != ERROR_PIPE_CONNECTED {
                    continue;
                }
                let request = pipe.read_line().ok().as_deref().and_then(Request::from_line);
                let _ = pipe.write_all(if request.is_some() { b"ok\n" } else { b"?\n" });
                // SAFETY: valid pipe handle. The flush waits until the client has read the answer.
                unsafe {
                    FlushFileBuffers(pipe.0);
                    DisconnectNamedPipe(pipe.0);
                }
                drop(pipe);
                if let Some(r) = request {
                    deliver(r);
                }
            }
        })?;
        Ok(())
    }

    fn make_pipe(name: &str) -> io::Result<Pipe> {
        let w = wide(name);
        // SAFETY: `w` is NUL-terminated UTF-16 and outlives the call. The default security lets only
        // this user and administrators write to the pipe, and remote clients are rejected.
        let h = unsafe {
            CreateNamedPipeW(
                w.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                4096,
                4096,
                0,
                null(),
            )
        };
        if invalid(h) { Err(io::Error::last_os_error()) } else { Ok(Pipe(h)) }
    }

    /// Connects to the running copy's pipe and gives it `request`.
    pub fn hand_over(name: &str, request: &Request, wait: Duration) -> Result<u32, String> {
        let w = wide(name);
        let until = Instant::now() + wait;
        let pipe = loop {
            // SAFETY: `w` is NUL-terminated UTF-16 and outlives the call.
            let h = unsafe {
                CreateFileW(w.as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, null(), OPEN_EXISTING, 0, null_mut())
            };
            if !invalid(h) {
                break Pipe(h);
            }
            let err = last_error();
            if Instant::now() >= until {
                return Err(format!(
                    "the running copy does not answer ({})",
                    io::Error::from_raw_os_error(err)
                ));
            }
            match err {
                // SAFETY: `w` as above. Waits at most 500 ms for a free pipe instance.
                ERROR_PIPE_BUSY => unsafe {
                    WaitNamedPipeW(w.as_ptr(), 500);
                },
                // No pipe yet, so the other copy is still starting.
                ERROR_FILE_NOT_FOUND => std::thread::sleep(Duration::from_millis(100)),
                _ => return Err(io::Error::from_raw_os_error(err).to_string()),
            }
        };
        let mut pid = 0;
        // SAFETY: valid pipe handle and out pointer.
        let known = unsafe { GetNamedPipeServerProcessId(pipe.0, &mut pid) } != 0 && pid != 0;
        if known {
            // Windows lets the program the user has just started take the foreground, and this copy
            // can pass that right on to the running one.
            // SAFETY: takes only a process id.
            unsafe { AllowSetForegroundWindow(pid) };
        }
        pipe.write_all(request.to_line().as_bytes()).map_err(|e| e.to_string())?;
        match pipe.read_line() {
            Ok(a) if a.trim_end() == "ok" && known => Ok(pid),
            Ok(a) if a.trim_end() == "ok" => {
                Err("the running copy took the request, but Windows did not name its process".into())
            }
            Ok(a) => Err(format!("the running copy did not take the request ({})", a.trim_end())),
            Err(e) => Err(e.to_string()),
        }
    }

    fn title_of(w: Hwnd) -> String {
        let mut buf = [0u16; 256];
        // SAFETY: `buf` is valid for its length.
        let n = unsafe { GetWindowTextW(w, buf.as_mut_ptr(), buf.len() as i32) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    struct Search<'a> {
        wanted: &'a dyn Fn(u32, &str) -> bool,
        found: Hwnd,
    }

    unsafe extern "system" fn visit(w: Hwnd, data: isize) -> i32 {
        // SAFETY: `data` is the `Search` that `bring_to_front` passed in. It lives for the whole
        // enumeration, and Windows calls back on the same thread.
        let s = unsafe { &mut *(data as *mut Search) };
        // SAFETY: `w` comes from `EnumWindows`, and these calls only read it.
        let (visible, owned) = unsafe { (IsWindowVisible(w) != 0, !GetWindow(w, GW_OWNER).is_null()) };
        if !visible || owned {
            return 1;
        }
        let mut pid = 0;
        // SAFETY: as above, and `pid` is a valid out pointer.
        unsafe { GetWindowThreadProcessId(w, &mut pid) };
        if (s.wanted)(pid, &title_of(w)) {
            s.found = w;
            return 0;
        }
        1
    }

    /// Brings to the front the first visible, unowned top-level window that `wanted` accepts.
    pub fn bring_to_front(wanted: impl Fn(u32, &str) -> bool) -> bool {
        let mut s = Search { wanted: &wanted, found: null_mut() };
        // SAFETY: `visit` only uses `s` during the call.
        unsafe { EnumWindows(visit, &mut s as *mut Search as isize) };
        if s.found.is_null() {
            return false;
        }
        // SAFETY: `s.found` was found just now. If it has closed since, these calls fail harmlessly.
        unsafe {
            if IsIconic(s.found) != 0 {
                ShowWindow(s.found, SW_RESTORE);
            }
            BringWindowToTop(s.found);
            SetForegroundWindow(s.found);
        }
        true
    }

    struct Titled<'a> {
        title: &'a str,
        found: Vec<Hwnd>,
    }

    unsafe extern "system" fn visit_thread(w: Hwnd, data: isize) -> i32 {
        // SAFETY: `data` is the `Titled` that `round_corners` passed in, alive for the enumeration.
        let t = unsafe { &mut *(data as *mut Titled) };
        if title_of(w) == t.title {
            t.found.push(w);
        }
        1
    }

    pub fn round_corners(title: &str) -> bool {
        let mut t = Titled { title, found: Vec::new() };
        // SAFETY: `visit_thread` only uses `t` during the call.
        unsafe { EnumThreadWindows(GetCurrentThreadId(), visit_thread, &mut t as *mut Titled as isize) };
        for &w in &t.found {
            // SAFETY: `w` is this thread's window and the value is a 4-byte corner preference. Older
            // Windows versions reject the attribute, and the error is ignored.
            unsafe {
                DwmSetWindowAttribute(
                    w,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    &DWMWCP_ROUND as *const u32 as *const c_void,
                    4,
                );
            }
        }
        !t.found.is_empty()
    }
}

/// On other systems every start is the first copy and nothing is handed over.
#[cfg(not(windows))]
mod sys {
    use std::io;
    use std::time::Duration;

    use super::{Claim, Guard, Request};

    pub fn session_id() -> u32 {
        0
    }
    pub fn claim(_name: &str) -> Claim {
        Claim::First(Guard {})
    }
    pub fn serve(_name: String, _deliver: Box<dyn Fn(Request) + Send>) -> io::Result<()> {
        Ok(())
    }
    pub fn hand_over(_name: &str, _request: &Request, _wait: Duration) -> Result<u32, String> {
        Err("not supported on this system".into())
    }
    pub fn bring_to_front(_wanted: impl Fn(u32, &str) -> bool) -> bool {
        false
    }
    pub fn round_corners(_title: &str) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_survive_the_pipe_line() {
        for r in [Request::Focus, Request::Open(r"C:\Users\me\Documents\Copper Sky #2.rp360p".into())] {
            assert_eq!(Request::from_line(&r.to_line()), Some(r));
        }
        assert_eq!(Request::from_line("open \n"), None);
        assert_eq!(Request::from_line("rm -rf\n"), None);
    }

    #[test]
    fn names_are_per_program_and_user() {
        assert!(mutex_name(APP).starts_with(r"Local\Stompdeck-Editor-"));
        assert_ne!(mutex_name(APP), mutex_name(SETUP));
        assert!(pipe_name("a b/c").starts_with(r"\\.\pipe\Stompdeck-a_b_c-"));
    }

    /// A second start finds the first copy, hands over a focus request and a file, and learns the
    /// first copy's process id. The mark goes away with the first copy.
    #[cfg(windows)]
    #[test]
    fn second_start_hands_over_to_the_first() {
        use std::sync::mpsc;
        let program = format!("Test-{}", std::process::id());
        let Claim::First(guard) = claim(&program) else { panic!("nothing else runs under this name") };
        assert!(matches!(claim(&program), Claim::Running), "a second start sees the first");
        // The second start may arrive before the first one listens, and then it waits.
        let (tx, rx) = mpsc::channel();
        let p = program.clone();
        let early = std::thread::spawn(move || hand_over(&p, &Request::Focus, Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(300));
        serve(&program, move |r| {
            let _ = tx.send(r);
        })
        .unwrap();
        assert_eq!(early.join().unwrap(), Ok(std::process::id()), "the first copy's process id");
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(Request::Focus));
        let file = r"C:\Users\me\Documents\Stompdeck\Copper Sky.rp360p".to_owned();
        assert_eq!(
            hand_over(&program, &Request::Open(file.clone()), Duration::from_secs(5)),
            Ok(std::process::id())
        );
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(Request::Open(file)));
        drop(guard);
        assert!(matches!(claim(&program), Claim::First(_)), "the mark ends with the first copy");
        assert!(
            hand_over("Nobody-runs-this", &Request::Focus, Duration::from_millis(300)).is_err(),
            "no running copy: the second start gives up after the wait"
        );
    }
}
