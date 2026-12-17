// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — device protocol
// Copyright (C) 2026 Micca Dev
//
// The link layer and the JSON message layer spoken over the unit's serial port, and the codec
// interface the comm thread drives.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The device protocol, in two layers.
//!
//! * [`iap`] is the link layer. It sends iAP-style frames of the form `55 LEN 00 CMD …` with a
//!   checksum, acks every frame and joins the payloads back into messages.
//! * [`json`] is the message layer. Requests are `[op, reqId, path, value…]` arrays and replies
//!   are `["rpr"|"rcr", devSeq, reqId, value]`.
//!
//! The comm thread drives the link layer through [`FrameCodec`], so tests can swap it out.

pub mod iap;
pub mod json;

pub use iap::IapCodec;
pub use json::{DeviceMessage, JsonProtocol, ProtocolError, ReplyKind, Request};

/// A wire frame ready to be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutFrame {
    /// The whole frame as it goes on the wire.
    pub bytes: Vec<u8>,
    /// The transaction id the unit must ack before the next frame may go out. `None` for frames
    /// the unit does not ack, such as the host's acks of its frames.
    pub await_ack: Option<u16>,
}

/// Something decoded from the received byte stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decoded {
    /// The unit acked host frame `txid`.
    Acked { txid: u16 },
    /// The unit sent data frame `txid`. Write `ack` at once, or the unit stalls its output. A
    /// `duplicate` frame was not passed to the message assembler again.
    Data { txid: u16, ack: OutFrame, duplicate: bool },
    /// A complete message as JSON text.
    Message(Vec<u8>),
    /// Dropped bytes, such as junk before a frame start, a bad checksum, an unknown command or a
    /// payload that is not JSON.
    Invalid { bytes: Vec<u8>, reason: String },
}

/// Link-layer codec used by the comm thread.
pub trait FrameCodec: Send {
    /// Cuts a message into wire frames.
    fn encode(&mut self, message: &[u8]) -> Vec<OutFrame>;
    /// Takes received bytes and returns everything they complete.
    fn feed(&mut self, bytes: &[u8]) -> Vec<Decoded>;
    /// True while a message has started but is not complete yet.
    fn has_partial_message(&self) -> bool;
    /// True while only the start of a wire frame has arrived. The unit can pause mid-frame while
    /// it is busy.
    fn has_partial_frame(&self) -> bool {
        false
    }
    /// The frame to send when the unit seems stuck mid-message. It re-acks the last data frame
    /// received.
    fn recovery_frame(&self) -> Option<OutFrame>;
    /// An ack for the unit's frame `txid`, sent on demand. It frees a unit that still waits for
    /// the ack of a reply cut short when the last connection died. `None` if the codec has no acks.
    fn ack_frame(&self, _txid: u16) -> Option<OutFrame> {
        None
    }
}
