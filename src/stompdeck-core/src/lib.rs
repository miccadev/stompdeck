// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — device library root
// Copyright (C) 2026 Micca Dev
//
// The device library the editor builds on. It talks to the unit over its serial port, models
// presets and reads and writes preset files.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Device library for a DigiTech RP360 and RP360 XP preset editor. It contains no UI code.
//!
//! The modules, lowest layer first.
//!
//! * [`transport`] moves raw bytes over the serial port and finds the unit.
//! * [`protocol`] cuts messages into link frames and builds the JSON requests.
//! * [`comm`] runs the link on a background thread and acks the unit's frames.
//! * [`client`] queues requests, matches replies and runs the connect handshake.
//! * [`model`] holds the effect catalogue and a lossless preset model.
//! * [`files`] reads and writes `.rp360p` and `.rp360b` files.
//! * [`bank`] compares user banks for backup and restore.
//! * [`notify`] works out what the unit's own notifications mean for the editor.
//! * `sim` is a simulated unit with realistic timing, for tests and the `sim` feature.

use std::borrow::Cow;

pub mod bank;
pub mod client;
pub mod comm;
pub mod files;
pub mod model;
pub mod notify;
pub mod protocol;
#[cfg(any(test, feature = "sim"))]
pub mod sim;
#[cfg(test)]
mod test_util;
pub mod transport;

/// Formats bytes as space-separated upper-case hex, such as `F0 00 7F`.
pub fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s.push_str(&format!("{b:02X}"));
    }
    s
}

/// Decodes bytes as UTF-8 if they are valid, otherwise as Latin-1 with one character per byte.
pub(crate) fn utf8_or_latin1(bytes: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(bytes) {
        Ok(s) => Cow::Borrowed(s),
        Err(_) => Cow::Owned(bytes.iter().map(|&b| char::from(b)).collect()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn hex_formats() {
        assert_eq!(super::hex(&[]), "");
        assert_eq!(super::hex(&[0xF0, 0x01, 0xF7]), "F0 01 F7");
    }
}
