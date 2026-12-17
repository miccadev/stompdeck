// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — saved link state
// Copyright (C) 2026 Micca Dev
//
// Keeps the number of the last device frame acked in a small file. If the app stops in the
// middle of a reply, the next connection uses it to release the reply the unit still holds.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::Path;

use serde_json::Value;

use crate::files::write_atomic;

/// Writes `{"last_rx_txid":N}`, replacing the file in one step. A failed write is ignored.
pub fn save_link_state(path: &Path, txid: u16) {
    let _ = write_atomic(path, format!("{{\"last_rx_txid\":{txid}}}").as_bytes());
}

/// Reads the frame number [`save_link_state`] wrote.
pub fn load_link_state(path: &Path) -> Option<u16> {
    let text = std::fs::read_to_string(path).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    u16::try_from(v.get("last_rx_txid")?.as_u64()?).ok()
}
