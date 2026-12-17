// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — device client test helpers
// Copyright (C) 2026 Micca Dev
//
// Helpers for the device client's unit tests, built around a scripted mock unit. Built only for
// tests.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::time::Duration;

use super::{ClientConfig, ClientCore, ClientEvent};
use crate::protocol::IapCodec;
use crate::protocol::iap::{device_ack_frame, device_data_frame, host_data_frame};
use crate::test_util::poll_until;
use crate::transport::MockTransport;

/// Scripts one request and its reply on the mock unit.
pub fn exchange(mock: &MockTransport, txid: u16, req: &str, reply_txid: u16, reply: &str) {
    mock.expect(
        host_data_frame(txid, req.as_bytes()),
        vec![device_ack_frame(txid), device_data_frame(reply_txid, reply.as_bytes())],
    );
}

/// Scripts the unit's side of the handshake, with frame and request ids counting from 0.
pub fn script_handshake(mock: &MockTransport) {
    exchange(mock, 0, r#"["rp",0,"STATE"]"#, 0, r#"["rpr",0,0,0]"#);
    exchange(mock, 1, r#"["rp",1,"VERSION"]"#, 1, r#"["rpr",1,1,16973824]"#);
    exchange(mock, 2, r#"["sbs",2,"",1]"#, 2, r#"["ack",2,2]"#);
}

/// Starts a client on `mock`. The test keeps `mock` to script and inspect it.
pub fn client_with(mock: &MockTransport, config: ClientConfig) -> ClientCore {
    let m = mock.clone();
    ClientCore::spawn(move || Ok(Box::new(m)), Box::new(IapCodec::new()), config)
}

/// Starts a read-only client on `mock`.
pub fn client(mock: &MockTransport) -> ClientCore {
    client_with(mock, ClientConfig::default())
}

/// Polls `c` for up to 5 s until `f` accepts an event, and returns every event up to it.
pub fn run_until(c: &mut ClientCore, f: impl FnMut(&ClientEvent) -> bool) -> Vec<ClientEvent> {
    poll_until(Duration::from_secs(5), || c.poll(), f)
        .unwrap_or_else(|all| panic!("condition not reached; events: {all:#?}"))
}
