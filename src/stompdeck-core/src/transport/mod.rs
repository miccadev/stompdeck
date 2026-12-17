// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — byte transport and device discovery
// Copyright (C) 2026 Micca Dev
//
// The lowest layer of the link. The comm thread reads and writes through the Transport trait,
// and this module also finds the unit's serial port. The real port lives in windows/.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Raw byte transport to the unit, with a scripted mock for tests.
//!
//! The line settings, USB ids and port descriptions below are those of the unit and its Windows
//! driver. The serial port is a small Win32 backend. On other platforms
//! [`SerialTransport::open`] and [`enumerate_ports`] return [`TransportError::Unsupported`].
//! [`MockTransport`] works everywhere.

use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub use windows::SerialTransport;

/// Line speed of the unit's USB serial port, which runs 8N1.
pub const BAUD_RATE: u32 = 57_600;
/// USB vendor id of the unit's serial interface, `USB\VID_1210&PID_0032&MI_00`.
pub const USB_VID: u16 = 0x1210;
/// USB product id of the unit's serial interface.
pub const USB_PID: u16 = 0x0032;
/// Port descriptions the unit's serial port carries on Windows. They identify the port when the
/// USB ids are unknown.
const KNOWN_DESCRIPTIONS: [&str; 2] = ["DigiTech RP360", "DigiTech RP USB Com Device"];
/// Write timeout for each chunk.
pub const WRITE_TIMEOUT: Duration = Duration::from_millis(200);

/// Why the serial port could not be used.
#[derive(Debug)]
pub enum TransportError {
    /// A Win32 call on the serial port or during discovery failed.
    Os {
        /// The API call that failed, such as `CreateFileW`.
        op: &'static str,
        /// The `GetLastError()` or `LSTATUS` code.
        code: u32,
        /// The system message for `code`, from `FormatMessageW`.
        message: String,
    },
    /// Another I/O error.
    Io(io::Error),
    /// Real serial ports are only implemented on Windows.
    Unsupported,
    /// The port or the mock is closed.
    Closed,
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Os { op, code, message } => {
                write!(f, "serial port error: {message} ({op}, Win32 error {code})")
            }
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::Unsupported => f.write_str("serial ports are only supported on Windows"),
            Self::Closed => f.write_str("transport closed"),
        }
    }
}

impl std::error::Error for TransportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for TransportError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// Result of a transport operation.
pub type Result<T> = std::result::Result<T, TransportError>;

/// A two-way byte pipe to the unit.
///
/// Implementations add no framing. Callers pass complete frames.
pub trait Transport: Send {
    /// Readable endpoint name, such as `COM3`.
    fn name(&self) -> &str;
    /// Writes all bytes, blocking until they are written or the write fails.
    fn write_all(&mut self, bytes: &[u8]) -> Result<()>;
    /// Reads whatever is available into `buf`, waiting at most `timeout`. Returns `Ok(0)` on
    /// timeout.
    fn read_timeout(&mut self, buf: &mut [u8], timeout: Duration) -> Result<usize>;
}

// ---------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------

/// A serial port found during enumeration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortCandidate {
    /// Port name, e.g. `COM3`.
    pub port_name: String,
    /// USB vendor id, if the port is a USB device.
    pub vid: Option<u16>,
    /// USB product id, if the port is a USB device.
    pub pid: Option<u16>,
    /// Windows' friendly name or device description.
    pub description: Option<String>,
    /// Whether this port matches [`is_rp360`].
    pub is_rp360: bool,
}

/// Tells whether a port belongs to the unit, by its USB ids or by the description Windows gives
/// the unit's serial port. The ` (COMn)` suffix of Windows friendly names is ignored.
pub fn is_rp360(vid: Option<u16>, pid: Option<u16>, description: Option<&str>) -> bool {
    if vid == Some(USB_VID) && pid == Some(USB_PID) {
        return true;
    }
    description.map(strip_com_suffix).is_some_and(|d| KNOWN_DESCRIPTIONS.contains(&d))
}

fn strip_com_suffix(desc: &str) -> &str {
    let d = desc.trim();
    if let Some(idx) = d.rfind(" (")
        && d.ends_with(')')
        && d[idx + 2..].starts_with("COM")
    {
        return d[..idx].trim_end();
    }
    d
}

/// Reads the USB vendor and product ids from a Windows device instance or hardware id, such as
/// `USB\VID_1210&PID_0032&MI_00\6&2B3C...` or `FTDIBUS\VID_0403+PID_6001+A7\0000`. Case is
/// ignored, and both ids must be four hex digits.
pub fn parse_usb_ids(hardware_id: &str) -> Option<(u16, u16)> {
    let id = hardware_id.to_ascii_uppercase();
    let rest = &id[id.find("VID_")? + 4..];
    let vid = parse_hex4(rest)?;
    let rest = &rest[4..];
    let rest = rest.strip_prefix("&PID_").or_else(|| rest.strip_prefix("+PID_"))?;
    let pid = parse_hex4(rest)?;
    Some((vid, pid))
}

fn parse_hex4(s: &str) -> Option<u16> {
    let digits = s.get(..4)?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u16::from_str_radix(digits, 16).ok()
}

/// Lists all serial ports and flags those that may be the unit. Opens none of them.
pub fn enumerate_ports() -> Result<Vec<PortCandidate>> {
    #[cfg(windows)]
    {
        windows::enumerate_ports()
    }
    #[cfg(not(windows))]
    {
        Err(TransportError::Unsupported)
    }
}

/// Lists only the ports that match [`is_rp360`].
pub fn discover_devices() -> Result<Vec<PortCandidate>> {
    Ok(enumerate_ports()?.into_iter().filter(|p| p.is_rp360).collect())
}

// ---------------------------------------------------------------------------
// Serial transport stub for other platforms. The real one is in windows/.
// ---------------------------------------------------------------------------

/// Serial port at 57600 baud, 8N1, with no flow control. Only Windows has a real one, so here
/// [`SerialTransport::open`] always fails.
#[cfg(not(windows))]
pub struct SerialTransport {
    name: String,
}

#[cfg(not(windows))]
impl SerialTransport {
    /// Always fails with [`TransportError::Unsupported`] on this platform.
    pub fn open(_port_name: &str) -> Result<Self> {
        Err(TransportError::Unsupported)
    }
}

#[cfg(not(windows))]
impl Transport for SerialTransport {
    fn name(&self) -> &str {
        &self.name
    }

    fn write_all(&mut self, _bytes: &[u8]) -> Result<()> {
        Err(TransportError::Unsupported)
    }

    fn read_timeout(&mut self, _buf: &mut [u8], _timeout: Duration) -> Result<usize> {
        Err(TransportError::Unsupported)
    }
}

// ---------------------------------------------------------------------------
// Mock transport
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct MockState {
    /// Chunks returned by successive reads, independent of writes.
    unsolicited: VecDeque<Vec<u8>>,
    /// Scripted requests and their response chunks, taken in order as matching writes arrive.
    script: VecDeque<(Vec<u8>, Vec<Vec<u8>>)>,
    /// Response chunks queued by matched writes.
    pending: VecDeque<Vec<u8>>,
    writes: Vec<Vec<u8>>,
    closed: bool,
}

/// In-memory transport for offline tests. Clones share their state, so a test can keep one to
/// inspect the writes after the transport has moved into the comm thread.
#[derive(Debug, Clone, Default)]
pub struct MockTransport {
    state: Arc<Mutex<MockState>>,
}

impl MockTransport {
    /// A mock with no script and nothing to read.
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues a chunk for a later read. Each read returns at most one chunk.
    pub fn push_read(&self, chunk: impl Into<Vec<u8>>) {
        self.lock().unsolicited.push_back(chunk.into());
    }

    /// Scripts a reply. When `request` is written in its turn, the `response` chunks are queued.
    /// Each comes back from a read of its own, so a test can split frames.
    pub fn expect(&self, request: impl Into<Vec<u8>>, response: Vec<Vec<u8>>) {
        self.lock().script.push_back((request.into(), response));
    }

    /// Every write so far.
    pub fn writes(&self) -> Vec<Vec<u8>> {
        self.lock().writes.clone()
    }

    /// Simulates unplugging the unit. Any later I/O fails with [`TransportError::Closed`].
    pub fn close(&self) {
        self.lock().closed = true;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MockState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl Transport for MockTransport {
    fn name(&self) -> &str {
        "MOCK"
    }

    fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
        let mut s = self.lock();
        if s.closed {
            return Err(TransportError::Closed);
        }
        s.writes.push(bytes.to_vec());
        if s.script.front().is_some_and(|(req, _)| req == bytes) {
            let (_, resp) = s.script.pop_front().expect("the mock has no reply left");
            s.pending.extend(resp);
        }
        Ok(())
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout: Duration) -> Result<usize> {
        let chunk = {
            let mut s = self.lock();
            if s.closed {
                return Err(TransportError::Closed);
            }
            s.pending.pop_front().or_else(|| s.unsolicited.pop_front())
        };
        match chunk {
            Some(mut c) => {
                let n = c.len().min(buf.len());
                buf[..n].copy_from_slice(&c[..n]);
                if n < c.len() {
                    // Put the remainder back at the front.
                    c.drain(..n);
                    self.lock().pending.push_front(c);
                }
                Ok(n)
            }
            None => {
                std::thread::sleep(timeout.min(Duration::from_millis(1)));
                Ok(0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rp360_matching_rule() {
        assert!(is_rp360(Some(0x1210), Some(0x0032), None));
        assert!(is_rp360(None, None, Some("DigiTech RP360")));
        assert!(is_rp360(None, None, Some("DigiTech RP USB Com Device")));
        assert!(is_rp360(None, None, Some("DigiTech RP USB Com Device (COM3)")));
        assert!(!is_rp360(Some(0x1210), Some(0x0033), Some("Other")));
        assert!(!is_rp360(None, None, Some("DigiTech RP360 In/Out")));
        assert!(!is_rp360(None, None, None));
    }

    #[test]
    fn usb_ids_from_hardware_ids() {
        assert_eq!(parse_usb_ids(r"USB\VID_1210&PID_0032&MI_00\6&2B3C1A2&0&0000"), Some((0x1210, 0x0032)));
        assert_eq!(parse_usb_ids(r"USB\VID_1210&PID_0032\5&1234"), Some((0x1210, 0x0032)));
        assert_eq!(parse_usb_ids(r"usb\vid_10c4&pid_ea60\0001"), Some((0x10C4, 0xEA60)));
        assert_eq!(parse_usb_ids(r"FTDIBUS\VID_0403+PID_6001+A702TB52A\0000"), Some((0x0403, 0x6001)));
        assert_eq!(parse_usb_ids(r"ACPI\PNP0501\1"), None);
        assert_eq!(parse_usb_ids(r"USB\VID_12G0&PID_0032"), None);
        assert_eq!(parse_usb_ids(r"USB\VID_1210&PID_003"), None);
        assert_eq!(parse_usb_ids(r"USB\VID_1210\PID_0032"), None);
        assert_eq!(parse_usb_ids("VID_"), None);
    }

    #[test]
    fn error_messages() {
        assert_eq!(TransportError::Closed.to_string(), "transport closed");
        let io_err: TransportError = io::Error::other("boom").into();
        assert_eq!(io_err.to_string(), "I/O error: boom");
        let os = TransportError::Os { op: "CreateFileW", code: 5, message: "Access is denied.".into() };
        assert_eq!(os.to_string(), "serial port error: Access is denied. (CreateFileW, Win32 error 5)");
    }

    #[test]
    fn mock_replies_and_records_writes() {
        let mock = MockTransport::new();
        mock.expect(vec![1, 2], vec![vec![0xAA], vec![0xBB, 0xCC]]);
        let mut t = mock.clone();
        let mut buf = [0u8; 8];
        assert_eq!(t.read_timeout(&mut buf, Duration::ZERO).unwrap(), 0);
        t.write_all(&[1, 2]).unwrap();
        assert_eq!(t.read_timeout(&mut buf, Duration::ZERO).unwrap(), 1);
        assert_eq!(buf[0], 0xAA);
        assert_eq!(t.read_timeout(&mut buf, Duration::ZERO).unwrap(), 2);
        assert_eq!(&buf[..2], &[0xBB, 0xCC]);
        assert_eq!(mock.writes(), vec![vec![1, 2]]);
    }

    #[test]
    fn mock_partial_read_keeps_remainder() {
        let mock = MockTransport::new();
        mock.push_read(vec![1, 2, 3]);
        let mut t = mock.clone();
        let mut buf = [0u8; 2];
        assert_eq!(t.read_timeout(&mut buf, Duration::ZERO).unwrap(), 2);
        assert_eq!(t.read_timeout(&mut buf, Duration::ZERO).unwrap(), 1);
        assert_eq!(buf[0], 3);
    }

    #[test]
    fn mock_close_fails_io() {
        let mock = MockTransport::new();
        let mut t = mock.clone();
        mock.close();
        assert!(matches!(t.write_all(&[0]), Err(TransportError::Closed)));
    }
}
