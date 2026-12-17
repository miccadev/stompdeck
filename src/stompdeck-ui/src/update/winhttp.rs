// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — update check over WinHTTP
// Copyright (C) 2026 Micca Dev
//
// Makes the update check's GET request with Windows' own HTTP stack. TLS, certificates and the
// proxy come from Windows, so no HTTP library or OpenSSL is linked.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Each request opens a fresh WinHTTP session, so nothing is kept between checks. Cookies are off
//! and automatic logon is refused, so the user's Windows credentials are never sent. Redirects
//! follow WinHTTP's default, which never goes from https to http.
//!
//! Each phase of the request may take up to the time limit, and the body reads together get what
//! is left of it. `Updates::deadline` ends the wait for an answer in any case.

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use super::{UrlParts, append_limited};
use crate::win::wide;

type Hinternet = *mut c_void;
type Bool = i32;

const ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
const ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
const FLAG_SECURE: u32 = 0x0080_0000;
const QUERY_STATUS_CODE: u32 = 19;
const QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
const OPTION_RECEIVE_TIMEOUT: u32 = 7;
const OPTION_DISABLE_FEATURE: u32 = 63;
const DISABLE_COOKIES: u32 = 0x1;
const OPTION_AUTOLOGON_POLICY: u32 = 77;
const AUTOLOGON_SECURITY_LEVEL_HIGH: u32 = 2;

#[link(name = "winhttp")]
unsafe extern "system" {
    fn WinHttpOpen(
        agent: *const u16,
        access_type: u32,
        proxy: *const u16,
        bypass: *const u16,
        flags: u32,
    ) -> Hinternet;
    fn WinHttpSetTimeouts(handle: Hinternet, resolve: i32, connect: i32, send: i32, receive: i32) -> Bool;
    fn WinHttpConnect(session: Hinternet, server: *const u16, port: u16, reserved: u32) -> Hinternet;
    fn WinHttpOpenRequest(
        connect: Hinternet,
        verb: *const u16,
        object: *const u16,
        version: *const u16,
        referrer: *const u16,
        accept_types: *const *const u16,
        flags: u32,
    ) -> Hinternet;
    fn WinHttpSetOption(handle: Hinternet, option: u32, buffer: *const c_void, length: u32) -> Bool;
    fn WinHttpSendRequest(
        request: Hinternet,
        headers: *const u16,
        headers_length: u32,
        optional: *const c_void,
        optional_length: u32,
        total_length: u32,
        context: usize,
    ) -> Bool;
    fn WinHttpReceiveResponse(request: Hinternet, reserved: *mut c_void) -> Bool;
    fn WinHttpQueryHeaders(
        request: Hinternet,
        info_level: u32,
        name: *const u16,
        buffer: *mut c_void,
        buffer_length: *mut u32,
        index: *mut u32,
    ) -> Bool;
    fn WinHttpReadData(request: Hinternet, buffer: *mut c_void, to_read: u32, read: *mut u32) -> Bool;
    fn WinHttpCloseHandle(handle: Hinternet) -> Bool;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
}

/// An open WinHTTP handle, closed on drop.
struct Handle(Hinternet);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from WinHTTP, is not null and is closed exactly once.
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

impl Handle {
    fn new(h: Hinternet, what: &str) -> Result<Self, String> {
        if h.is_null() {
            // SAFETY: plain FFI call without arguments, right after the failed WinHTTP call.
            Err(describe(what, unsafe { GetLastError() }))
        } else {
            Ok(Handle(h))
        }
    }

    fn set_u32(&self, option: u32, value: u32) -> Result<(), String> {
        // SAFETY: a valid handle and a pointer to a live u32 with its exact size.
        check(
            unsafe { WinHttpSetOption(self.0, option, (&raw const value).cast(), 4) },
            "setting a connection option",
        )
    }
}

fn check(ok: Bool, what: &str) -> Result<(), String> {
    if ok != 0 {
        Ok(())
    } else {
        // SAFETY: plain FFI call without arguments, right after the failed WinHTTP call.
        Err(describe(what, unsafe { GetLastError() }))
    }
}

/// Describes a WinHTTP error in words for the log.
fn describe(what: &str, code: u32) -> String {
    let why = match code {
        12002 => "timed out",
        12007 => "the server name could not be resolved",
        12029 => "could not connect",
        12030 => "the connection was dropped",
        12175 => "the secure connection failed",
        _ => "",
    };
    if why.is_empty() {
        format!("{what} failed with WinHTTP error {code}")
    } else {
        format!("{what} failed: {why}")
    }
}

/// A WinHTTP timeout in milliseconds, at least 1.
fn millis(t: Duration) -> i32 {
    i32::try_from(t.as_millis()).unwrap_or(i32::MAX).max(1)
}

/// Fetches `u` and fails unless the status is 200 and the body fits in `limit` bytes. `timeout`
/// applies as the module notes describe.
pub fn get(
    u: &UrlParts<'_>,
    user_agent: &str,
    headers: &[(&str, &str)],
    timeout: Duration,
    limit: usize,
) -> Result<Vec<u8>, String> {
    let start = Instant::now();
    let left = || timeout.saturating_sub(start.elapsed());
    let agent = wide(user_agent);
    // The handles stay open until the end of this function and close in reverse order.
    let session = Handle::new(
        // SAFETY: `agent` is NUL-terminated UTF-16 that outlives the call. The null pointers mean
        // no proxy names.
        unsafe { WinHttpOpen(agent.as_ptr(), ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0) },
        "opening the connection",
    )
    .or_else(|_| {
        // Windows before 8.1 has no automatic proxy mode.
        Handle::new(
            // SAFETY: as above.
            unsafe { WinHttpOpen(agent.as_ptr(), ACCESS_TYPE_DEFAULT_PROXY, null(), null(), 0) },
            "opening the connection",
        )
    })?;
    let t = millis(timeout);
    // SAFETY: a valid session handle and plain integer arguments.
    check(unsafe { WinHttpSetTimeouts(session.0, t, t, t, t) }, "setting the time limits")?;
    let host = wide(u.host);
    // SAFETY: a valid session handle, and `host` is NUL-terminated UTF-16 that outlives the call.
    let connect = Handle::new(unsafe { WinHttpConnect(session.0, host.as_ptr(), u.port, 0) }, "connecting")?;
    let (verb, path) = (wide("GET"), wide(u.path));
    let flags = if u.secure { FLAG_SECURE } else { 0 };
    let request = Handle::new(
        // SAFETY: a valid connection handle, and `verb` and `path` are NUL-terminated UTF-16 that
        // outlive the call. The null pointers select HTTP/1.1, no referrer and no accept types.
        unsafe { WinHttpOpenRequest(connect.0, verb.as_ptr(), path.as_ptr(), null(), null(), null(), flags) },
        "preparing the request",
    )?;
    request.set_u32(OPTION_DISABLE_FEATURE, DISABLE_COOKIES)?;
    request.set_u32(OPTION_AUTOLOGON_POLICY, AUTOLOGON_SECURITY_LEVEL_HIGH)?;
    let head: Vec<u16> =
        headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect::<String>().encode_utf16().collect();
    let head_ptr = if head.is_empty() { null() } else { head.as_ptr() };
    // SAFETY: a valid request handle, and `head` is null or holds `head.len()` UTF-16 units and
    // outlives the call. There is no request body.
    check(
        unsafe { WinHttpSendRequest(request.0, head_ptr, head.len() as u32, null(), 0, 0, 0) },
        "sending the request",
    )?;
    // SAFETY: a valid request handle, and the reserved argument is null.
    check(unsafe { WinHttpReceiveResponse(request.0, null_mut()) }, "receiving the reply")?;
    let (mut status, mut len) = (0u32, 4u32);
    check(
        // SAFETY: a valid request handle, `status` is a live u32 and `len` holds its size.
        unsafe {
            WinHttpQueryHeaders(
                request.0,
                QUERY_STATUS_CODE | QUERY_FLAG_NUMBER,
                null(),
                (&raw mut status).cast(),
                &raw mut len,
                null_mut(),
            )
        },
        "reading the reply status",
    )?;
    if status != 200 {
        return Err(format!("HTTP {status}"));
    }
    let mut body = Vec::new();
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        let rest = left();
        if rest.is_zero() {
            return Err("timed out".into());
        }
        request.set_u32(OPTION_RECEIVE_TIMEOUT, millis(rest) as u32)?;
        let mut n = 0u32;
        check(
            // SAFETY: a valid request handle, `buf` has `buf.len()` writable bytes and `n` is live.
            unsafe { WinHttpReadData(request.0, buf.as_mut_ptr().cast(), buf.len() as u32, &raw mut n) },
            "reading the reply",
        )?;
        if n == 0 {
            break;
        }
        append_limited(&mut body, &buf[..n as usize], limit)?;
    }
    Ok(body)
}
