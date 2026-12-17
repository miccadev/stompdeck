// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — device client
// Copyright (C) 2026 Micca Dev
//
// The app's handle on a connected unit. It sends JSON requests one at a time in priority order,
// matches the replies and runs the connect handshake. It works on a thread of its own, so the link
// keeps its pace whatever the UI is doing.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The device client, on top of the comm thread.
//!
//! The unit answers one request before it takes the next, so only one request is in flight at a
//! time. Requests wait in three queues by [`Priority`]. Background reads go out only when nothing
//! else is queued, and [`DeviceClient::pause_background`] holds them back while the user edits.
//! Replies are matched on the request id at index 2, and a `nack` is an error reply.
//!
//! The handshake sends `rp STATE`, which must return 0, then `rp VERSION` and `sbs "",1`. The
//! caller's requests wait until it is done.
//!
//! If the previous connection was cut in the middle of a reply, the unit still holds a frame of
//! that reply and waits for its ack. It link-acks `rp STATE` but drops it while it is busy with the
//! old reply, and the serial driver may still deliver the tail of the frame that was on the wire.
//! So any bytes or frames that arrive during `rp STATE` belong to the old reply. The client
//! releases it at once by acking the frames after the last one acked before. It acks a few extra,
//! because the saved number can be up to a second old. Once the line has been quiet for
//! [`LEFTOVER_QUIET`] it asks for the state again, up to [`STATE_ATTEMPTS`] times in all.
//!
//! [`DeviceClient::shutdown_graceful`] drops the queued requests, lets the one in flight finish
//! and acks every frame of its reply, then ends the subscription with `sbs "",0`. The unit is never
//! left waiting for an ack.
//!
//! [`ClientCore`] is the state machine. It is driven by [`ClientCore::poll_at`], so tests can pass
//! their own clock. [`DeviceClient`] runs it on a thread of its own and hands its events over a
//! channel.

mod core;
mod handshake;
mod link_state;
#[cfg(test)]
mod test_util;
mod threaded;
mod watch;

use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use crate::comm::{CommConfig, CommEvent, Notifier};
use crate::protocol::{ReplyKind, Request};

pub use self::core::{BACKGROUND_AFTER_NOTIFY, ClientCore};
pub use handshake::{LEFTOVER_QUIET, STATE_ATTEMPTS};
pub use link_state::{load_link_state, save_link_state};
pub use threaded::DeviceClient;
pub use watch::{WATCH_AFTER_NOTIFY, WATCH_FAIL_PAUSE, WATCH_FAST, WATCH_SLOW, WATCH_TIMEOUT, WatchItem};

/// Where the connection stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handshake {
    /// The port is being opened.
    Opening,
    /// `rp STATE` is sent. The unit must report 0, which is normal mode.
    ReadingState,
    /// `rp VERSION` is sent.
    ReadingVersion,
    /// `sbs "",1` is sent to subscribe to the unit's change messages.
    Subscribing,
    /// The handshake is done and the caller's requests go out.
    Ready,
    /// The handshake failed for the reason given. Nothing more is sent.
    Failed(String),
    /// The link is gone.
    Disconnected,
}

/// The queue a request goes into. Lower values are sent first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    /// Something the user waits for, such as a write, the preset the user opens or the edit
    /// buffer after a change on the unit.
    Interactive = 0,
    /// Ordinary reads such as names, device settings and the reads made on connecting.
    Normal = 1,
    /// Bulk reads of bank slots. They go out only when nothing else is queued and no pause holds
    /// them back.
    Background = 2,
}

impl Priority {
    /// Writes are interactive and reads are normal.
    pub fn default_for(req: &Request) -> Self {
        if req.is_write() { Priority::Interactive } else { Priority::Normal }
    }
}

/// What the client reports to its caller.
#[derive(Debug, Clone, PartialEq)]
pub enum ClientEvent {
    /// A link-level event for the log, such as an ack, a warning or raw bytes while the raw tap
    /// is on.
    Link(CommEvent),
    /// The port is open and the handshake starts.
    Connected {
        /// Port name, e.g. `COM3`.
        port: String,
    },
    /// The firmware version the unit reports, for example 0x01030000.
    FirmwareVersion(u32),
    /// The handshake has finished and the caller's requests go out.
    Ready,
    /// The handshake failed, for the reason given.
    HandshakeFailed(String),
    /// A request of the caller's went on the wire, after any merging in the queue. Useful for
    /// traces.
    Sent { id: u32, request: Request },
    /// The reply to a user request.
    Reply {
        /// JSON request id.
        id: u32,
        /// The request it belongs to.
        request: Request,
        /// `rpr`, `rcr` or `ack`.
        kind: ReplyKind,
        /// The reply's value at index 3, if it has one.
        value: Option<Value>,
        /// Time from sending the request to the end of its reply.
        took: Duration,
    },
    /// An error reply, `["nack",devSeq,reqId,code]`. Code 3 means the path is invalid.
    Nack {
        /// JSON request id.
        id: u32,
        /// The request it belongs to.
        request: Request,
        /// The unit's error code.
        code: Option<Value>,
    },
    /// A request of the caller's got no complete reply within [`Request::timeout`].
    Timeout {
        /// JSON request id.
        id: u32,
        /// The request it belongs to.
        request: Request,
    },
    /// A message the unit sent on its own, such as `np` or `cm`. See [`crate::notify`].
    Notification { op: String, path: Option<String>, value: Option<Value> },
    /// A value watched with [`ClientCore::set_watch`] reads differently from last time.
    Watched { path: String, value: Value },
    /// A watched value could not be read. The watch rests for [`WATCH_FAIL_PAUSE`].
    WatchFailed { path: String, why: String },
    /// A well-formed message not matching the request in flight.
    Unmatched(Value),
    /// A message that is not valid JSON, or a request that could not be sent.
    Malformed {
        /// The message text, or the request.
        text: String,
        /// What is wrong with it.
        error: String,
    },
    /// The link is gone. Connecting again needs a new client.
    Disconnected,
}

/// How a client is built.
#[derive(Clone, Default)]
pub struct ClientConfig {
    /// Settings of the comm thread.
    pub comm: CommConfig,
    /// Lets the client send writes. Without it the client is read-only, which suits diagnostics.
    /// The editor always builds its client with writes.
    pub writes: bool,
    /// The first JSON request id, carried over between connections.
    pub start_request_id: u32,
    /// The last device data frame the previous connection acked, if known. Each time the
    /// handshake asks for the state again, the client first acks the eight frames after it, so a
    /// unit still waiting for one of those acks goes on.
    pub resume_ack: Option<u16>,
    /// File that keeps the last acked device frame for the next connection's `resume_ack`. The
    /// client thread writes it at most once a second and on close.
    pub link_state: Option<PathBuf>,
    /// Runs on the client thread once per batch of events ready for [`DeviceClient::poll`], for
    /// example to ask the UI to repaint.
    pub notifier: Option<Notifier>,
}

impl std::fmt::Debug for ClientConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientConfig")
            .field("comm", &self.comm)
            .field("writes", &self.writes)
            .field("start_request_id", &self.start_request_id)
            .field("resume_ack", &self.resume_ack)
            .field("link_state", &self.link_state)
            .field("notifier", &self.notifier.is_some())
            .finish()
    }
}
