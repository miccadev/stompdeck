// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — Win32 serial port
// Copyright (C) 2026 Micca Dev
//
// Opens and configures the unit's COM port, and reads and writes it with bounded timeouts. Port
// discovery is in discovery.rs, and both use the few Win32 functions declared in ffi.rs.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! A small Win32 serial-port backend with its own declarations for kernel32, setupapi, cfgmgr32
//! and advapi32.
//!
//! The port is opened for exclusive, synchronous use. It runs at 57600 8N1 with no flow control
//! and with DTR and RTS off. Only the DCB fields this needs are changed, and the rest keep the
//! driver's values. Neither `EscapeCommFunction` nor `PurgeComm` is called.
//!
//! A read returns as soon as a byte is available, or after its timeout with none. A write gives
//! up after its timeout.

use std::io;
use std::mem::size_of;
use std::ptr;
use std::time::Duration;

mod discovery;
mod ffi;

use super::{BAUD_RATE, Result, Transport, TransportError, WRITE_TIMEOUT};
use ffi::{CommTimeouts, Dcb, HANDLE, INVALID_HANDLE_VALUE};

pub(super) use discovery::enumerate_ports;

// ---------------------------------------------------------------------------
// Pure helpers, covered by the unit tests
// ---------------------------------------------------------------------------

/// Sets 8N1, no flow control and DTR and RTS off in a DCB read from the driver.
fn configure_dcb(dcb: &mut Dcb, baud_rate: u32) {
    use ffi::dcb_flags::*;
    dcb.baud_rate = baud_rate;
    dcb.byte_size = 8;
    dcb.parity = ffi::NOPARITY;
    dcb.stop_bits = ffi::ONESTOPBIT;
    dcb.xon_char = 17;
    dcb.xoff_char = 19;
    dcb.error_char = 0;
    dcb.eof_char = 26;
    let cleared = F_PARITY
        | F_OUTX_CTS_FLOW
        | F_OUTX_DSR_FLOW
        | DTR_CONTROL_MASK
        | F_DSR_SENSITIVITY
        | F_OUT_X
        | F_IN_X
        | F_ERROR_CHAR
        | F_NULL
        | RTS_CONTROL_MASK
        | F_ABORT_ON_ERROR;
    dcb.flags = (dcb.flags & !cleared) | F_BINARY;
}

/// Timeouts for one blocking call. A read returns as soon as a byte is buffered, or after
/// `timeout` with none, and a write gives up after `timeout`. The constant stays below
/// `MAXDWORD`, which Windows rejects here.
fn comm_timeouts(timeout: Duration) -> CommTimeouts {
    let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX).min(u32::MAX - 1);
    CommTimeouts {
        read_interval_timeout: u32::MAX,
        read_total_timeout_multiplier: u32::MAX,
        read_total_timeout_constant: ms,
        write_total_timeout_multiplier: 0,
        write_total_timeout_constant: ms,
    }
}

/// Turns `COM3` into `\\.\COM3` as NUL-terminated UTF-16. Ports from COM10 up need the
/// prefix. A name that already starts with `\` is used as given.
fn device_path(port_name: &str) -> Vec<u16> {
    let mut path = String::with_capacity(port_name.len() + 4);
    if !port_name.starts_with('\\') {
        path.push_str(r"\\.\");
    }
    path.push_str(port_name);
    wide(&path)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Decodes UTF-16 up to the first NUL, or the whole slice, and trims it. Bad code units are
/// replaced.
fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_owned()
}

/// Decodes a `REG_SZ` value of `byte_len` bytes from `buf` and trims it. An empty value gives
/// `None`.
fn reg_string(buf: &[u16], byte_len: u32) -> Option<String> {
    let units = (byte_len as usize / 2).min(buf.len());
    Some(from_wide(&buf[..units])).filter(|s| !s.is_empty())
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

fn os_error(op: &'static str, code: u32) -> TransportError {
    TransportError::Os { op, code, message: format_message(code) }
}

fn last_error(op: &'static str) -> TransportError {
    os_error(op, last_error_code())
}

fn last_error_code() -> u32 {
    // `raw_os_error` is `GetLastError()` reinterpreted as i32.
    io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32
}

fn format_message(code: u32) -> String {
    let mut buf = [0u16; 512];
    // SAFETY: FROM_SYSTEM with IGNORE_INSERTS needs no source and no arguments. `buf` is valid
    // for `buf.len()` u16 writes, and the call never writes more.
    let n = unsafe {
        ffi::FormatMessageW(
            ffi::FORMAT_MESSAGE_FROM_SYSTEM | ffi::FORMAT_MESSAGE_IGNORE_INSERTS,
            ptr::null(),
            code,
            0,
            buf.as_mut_ptr(),
            buf.len() as u32,
            ptr::null(),
        )
    };
    if n == 0 {
        return format!("unknown error {code}");
    }
    from_wide(&buf[..(n as usize).min(buf.len())])
}

// ---------------------------------------------------------------------------
// Serial transport
// ---------------------------------------------------------------------------

/// Owned kernel handle, closed on drop.
struct OwnedHandle(HANDLE);

// SAFETY: a file handle is a process-wide kernel object that any thread may use and close.
// `SerialTransport` only uses it through `&mut self`.
unsafe impl Send for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from a successful CreateFileW and is closed
        // exactly once, here.
        unsafe {
            ffi::CloseHandle(self.0);
        }
    }
}

/// Serial port at 57600 baud, 8N1, with no flow control.
pub struct SerialTransport {
    name: String,
    handle: OwnedHandle,
    /// The timeout last applied to the port, kept so that a poll does not cost a SetCommTimeouts
    /// call each time.
    timeout: Duration,
}

impl SerialTransport {
    /// Opens `port_name`, such as `COM3`, for exclusive use with the unit's line settings.
    pub fn open(port_name: &str) -> Result<Self> {
        if port_name.contains('\0') {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "port name contains NUL").into());
        }
        let path = device_path(port_name);
        // SAFETY: `path` is a NUL-terminated UTF-16 string that outlives the call. Null security
        // attributes and a null template handle are allowed.
        let raw = unsafe {
            ffi::CreateFileW(
                path.as_ptr(),
                ffi::GENERIC_READ | ffi::GENERIC_WRITE,
                0, // no sharing, so access is exclusive
                ptr::null_mut(),
                ffi::OPEN_EXISTING,
                ffi::FILE_ATTRIBUTE_NORMAL,
                ptr::null_mut(),
            )
        };
        if raw == INVALID_HANDLE_VALUE || raw.is_null() {
            return Err(last_error("CreateFileW"));
        }
        // From here on the handle is closed by Drop on every error path.
        let mut port = Self { name: port_name.to_owned(), handle: OwnedHandle(raw), timeout: WRITE_TIMEOUT };

        let mut dcb = Dcb { dcb_length: size_of::<Dcb>() as u32, ..Dcb::default() };
        // SAFETY: the comm handle is open, and `dcb` is a writable DCB with its length set.
        if unsafe { ffi::GetCommState(port.raw(), &mut dcb) } == 0 {
            return Err(last_error("GetCommState"));
        }
        configure_dcb(&mut dcb, BAUD_RATE);
        // SAFETY: the comm handle is open, and `dcb` is fully initialised.
        if unsafe { ffi::SetCommState(port.raw(), &dcb) } == 0 {
            return Err(last_error("SetCommState"));
        }
        port.apply_timeouts(WRITE_TIMEOUT)?;
        Ok(port)
    }

    fn raw(&self) -> HANDLE {
        self.handle.0
    }

    fn apply_timeouts(&mut self, timeout: Duration) -> Result<()> {
        let timeouts = comm_timeouts(timeout);
        // SAFETY: the comm handle is open, and `timeouts` is a live COMMTIMEOUTS.
        if unsafe { ffi::SetCommTimeouts(self.raw(), &timeouts) } == 0 {
            return Err(last_error("SetCommTimeouts"));
        }
        self.timeout = timeout;
        Ok(())
    }

    fn set_timeout_cached(&mut self, timeout: Duration) -> Result<()> {
        if timeout != self.timeout {
            self.apply_timeouts(timeout)?;
        }
        Ok(())
    }
}

impl Transport for SerialTransport {
    fn name(&self) -> &str {
        &self.name
    }

    fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
        // No FlushFileBuffers here. It ignores COMMTIMEOUTS and blocks in the kernel until
        // usbser.sys has drained everything. If the unit stops draining, the thread hangs in a
        // wait nothing can cancel and the process cannot be ended. WriteFile with the write
        // timeout always returns.
        self.set_timeout_cached(WRITE_TIMEOUT)?;
        let mut rest = bytes;
        while !rest.is_empty() {
            let len = u32::try_from(rest.len()).unwrap_or(u32::MAX);
            let mut written = 0u32;
            // SAFETY: the handle is open and synchronous, so it needs no OVERLAPPED. `rest` is
            // readable for `len` bytes and `written` is a live out-pointer.
            let ok = unsafe { ffi::WriteFile(self.raw(), rest.as_ptr(), len, &mut written, ptr::null_mut()) };
            if ok == 0 {
                return Err(last_error("WriteFile"));
            }
            if written == 0 {
                // The write timed out with nothing accepted. Return the error std's
                // `io::Write::write_all` gives in that case.
                return Err(io::Error::new(io::ErrorKind::WriteZero, "failed to write whole buffer").into());
            }
            rest = &rest[(written as usize).min(rest.len())..];
        }
        Ok(())
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout: Duration) -> Result<usize> {
        self.set_timeout_cached(timeout)?;
        let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        let mut read = 0u32;
        // SAFETY: the handle is open and synchronous, so it needs no OVERLAPPED. `buf` is
        // writable for `len` bytes and `read` is a live out-pointer.
        let ok = unsafe { ffi::ReadFile(self.raw(), buf.as_mut_ptr(), len, &mut read, ptr::null_mut()) };
        if ok == 0 {
            let code = last_error_code();
            // A failure of kind TimedOut, such as ERROR_SEM_TIMEOUT or ERROR_OPERATION_ABORTED,
            // is a read timeout with no bytes. Anything else is an error.
            if io::Error::from_raw_os_error(code as i32).kind() == io::ErrorKind::TimedOut {
                return Ok(0);
            }
            return Err(os_error("ReadFile", code));
        }
        Ok((read as usize).min(buf.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::ffi::dcb_flags::*;
    use super::ffi::{Guid, SpDevinfoData};
    use super::*;

    #[test]
    fn ffi_struct_layouts() {
        assert_eq!(size_of::<Dcb>(), 28);
        assert_eq!(size_of::<CommTimeouts>(), 20);
        assert_eq!(size_of::<Guid>(), 16);
        #[cfg(target_pointer_width = "64")]
        assert_eq!(size_of::<SpDevinfoData>(), 32);
        assert_eq!(std::mem::offset_of!(Dcb, flags), 8);
        assert_eq!(std::mem::offset_of!(Dcb, byte_size), 18);
        assert_eq!(std::mem::offset_of!(Dcb, w_reserved1), 26);
    }

    #[test]
    fn dcb_flags_packing() {
        // All zeros give only fBinary.
        let mut dcb = Dcb::default();
        configure_dcb(&mut dcb, BAUD_RATE);
        assert_eq!(dcb.flags, F_BINARY);

        // All ones lose bits 1 to 6 and 8 to 14, which turns DTR and RTS control off. Bit 7,
        // fTXContinueOnXoff, and bits 15 to 31, fDummy2, keep the driver's value.
        let mut dcb = Dcb { flags: u32::MAX, ..Dcb::default() };
        configure_dcb(&mut dcb, BAUD_RATE);
        assert_eq!(dcb.flags, 0xFFFF_8081);
        assert_eq!(dcb.flags & DTR_CONTROL_MASK, 0);
        assert_eq!(dcb.flags & RTS_CONTROL_MASK, 0);
    }

    #[test]
    fn dcb_line_settings() {
        let mut dcb = Dcb { dcb_length: 28, xon_lim: 2048, xoff_lim: 512, evt_char: 7, ..Dcb::default() };
        configure_dcb(&mut dcb, 57_600);
        assert_eq!(dcb.baud_rate, 57_600);
        assert_eq!((dcb.byte_size, dcb.parity, dcb.stop_bits), (8, 0, 0));
        assert_eq!((dcb.xon_char, dcb.xoff_char, dcb.error_char, dcb.eof_char), (17, 19, 0, 26));
        // The driver's other values are left alone.
        assert_eq!((dcb.dcb_length, dcb.xon_lim, dcb.xoff_lim, dcb.evt_char), (28, 2048, 512, 7));
    }

    #[test]
    fn comm_timeouts_for_timeout() {
        let t = comm_timeouts(Duration::from_millis(10));
        assert_eq!(
            t,
            CommTimeouts {
                read_interval_timeout: u32::MAX,
                read_total_timeout_multiplier: u32::MAX,
                read_total_timeout_constant: 10,
                write_total_timeout_multiplier: 0,
                write_total_timeout_constant: 10,
            }
        );
        assert_eq!(comm_timeouts(WRITE_TIMEOUT).write_total_timeout_constant, 200);
        assert_eq!(comm_timeouts(Duration::from_micros(1500)).read_total_timeout_constant, 1);
        assert_eq!(comm_timeouts(Duration::ZERO).read_total_timeout_constant, 0);
        let huge = comm_timeouts(Duration::from_secs(u64::MAX));
        assert_eq!(huge.read_total_timeout_constant, u32::MAX - 1);
        assert_eq!(huge.write_total_timeout_constant, u32::MAX - 1);
    }

    #[test]
    fn device_path_forms() {
        assert_eq!(device_path("COM3"), wide(r"\\.\COM3"));
        assert_eq!(device_path("COM12"), wide(r"\\.\COM12"));
        assert_eq!(device_path(r"\\.\COM4"), wide(r"\\.\COM4"));
        assert_eq!(*device_path("COM3").last().unwrap(), 0);
    }

    #[test]
    fn wide_string_helpers() {
        let w: Vec<u16> = "COM3\0junk".encode_utf16().collect();
        assert_eq!(from_wide(&w), "COM3");
        assert_eq!(from_wide(&wide(" x ")), "x");
    }

    #[test]
    fn os_error_message() {
        // ERROR_FILE_NOT_FOUND
        let e = os_error("CreateFileW", 2);
        let s = e.to_string();
        assert!(s.starts_with("serial port error: "), "{s}");
        assert!(s.contains("CreateFileW, Win32 error 2"), "{s}");
        assert!(matches!(e, TransportError::Os { code: 2, .. }));
    }
}
