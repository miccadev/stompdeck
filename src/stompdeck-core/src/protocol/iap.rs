// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — frame link layer
// Copyright (C) 2026 Micca Dev
//
// Builds and parses the 0x55 frames the unit uses on its serial port, and joins the JSON text
// they carry back into messages.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! iAP-style link layer.
//!
//! Frame layouts:
//!
//! ```text
//! host data   55 LEN 00 43 TXh TXl 00 00 DATA[≤249] CK
//! host ack    55 06 00 02 TXh TXl 00 42 CK            (acks the unit's data frame TX)
//! dev data    55 LEN 00 42 TXh TXl SSh SSl DATA CK
//! dev ack     55 06 00 41 TXh TXl 00 43 CK            (acks the host's data frame TX)
//! long form   55 00 LENh LENl <body> CK               (unit to host, LEN over 255)
//! ```
//!
//! The unit may send an `FF` before a frame, which the parser skips. The checksum `CK` makes all
//! bytes after the start byte add up to zero, modulo 256.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};

use super::{Decoded, FrameCodec, OutFrame};

/// Start of every frame.
pub const SOF: u8 = 0x55;
/// A byte the unit may send before a start byte. The parser skips it.
pub const OPTIONAL_PREFIX: u8 = 0xFF;
/// The first body byte of every frame.
pub const LINGO_GENERAL: u8 = 0x00;
/// The host's ack of a unit data frame.
pub const CMD_HOST_ACK: u8 = 0x02;
/// The unit's ack of a host data frame.
pub const CMD_DEVICE_ACK: u8 = 0x41;
/// A data frame from the unit.
pub const CMD_DEVICE_DATA: u8 = 0x42;
/// A data frame from the host.
pub const CMD_HOST_DATA: u8 = 0x43;
/// The most data bytes one host frame carries.
pub const MAX_HOST_DATA: usize = 249;
/// The `SS` field of every host frame, always 0.
pub const SESSION: u16 = 0;
/// The longest long-form length the parser accepts. The unit's frames are at most about 500
/// bytes, so a much larger length means a false start byte.
pub const MAX_FRAME_LEN: usize = 4096;

/// Two's-complement checksum over the bytes from `LEN` to the last data byte.
fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |a, &b| a.wrapping_add(b)).wrapping_neg()
}

/// Wraps a frame body in start byte, length and checksum. A body of up to 255 bytes gets the
/// short length form, a longer one the long form.
fn build_frame(body: &[u8]) -> Vec<u8> {
    let mut f = Vec::with_capacity(body.len() + 5);
    f.push(SOF);
    match u8::try_from(body.len()) {
        Ok(len) if len != 0 => f.push(len),
        _ => {
            let len = u16::try_from(body.len()).expect("iAP frame body exceeds 65535 bytes");
            f.push(0);
            f.extend_from_slice(&len.to_be_bytes());
        }
    }
    f.extend_from_slice(body);
    f.push(checksum(&f[1..]));
    f
}

/// Builds a data frame with the body `LINGO CMD TXh TXl SESSION data…`.
fn build_data(cmd: u8, txid: u16, data: &[u8]) -> Vec<u8> {
    let mut body = vec![LINGO_GENERAL, cmd];
    body.extend_from_slice(&txid.to_be_bytes());
    body.extend_from_slice(&SESSION.to_be_bytes());
    body.extend_from_slice(data);
    build_frame(&body)
}

/// Builds an ack frame with the body `LINGO CMD TXh TXl 00 ACKED_CMD`.
fn build_ack(cmd: u8, txid: u16, acked_cmd: u8) -> Vec<u8> {
    let [h, l] = txid.to_be_bytes();
    build_frame(&[LINGO_GENERAL, cmd, h, l, 0x00, acked_cmd])
}

/// A host data frame carrying `data`, at most [`MAX_HOST_DATA`] bytes.
pub fn host_data_frame(txid: u16, data: &[u8]) -> Vec<u8> {
    debug_assert!(data.len() <= MAX_HOST_DATA);
    build_data(CMD_HOST_DATA, txid, data)
}

/// The host's ack of unit data frame `txid`, which reads `55 06 00 02 TXh TXl 00 42 CK`.
pub fn host_ack_frame(txid: u16) -> Vec<u8> {
    build_ack(CMD_HOST_ACK, txid, CMD_DEVICE_DATA)
}

/// A unit data frame, for the simulated unit and tests.
pub fn device_data_frame(txid: u16, data: &[u8]) -> Vec<u8> {
    build_data(CMD_DEVICE_DATA, txid, data)
}

/// The unit's ack of host frame `txid`, for the simulated unit and tests.
pub fn device_ack_frame(txid: u16) -> Vec<u8> {
    build_ack(CMD_DEVICE_ACK, txid, CMD_HOST_DATA)
}

/// A checksum-valid frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IapFrame {
    /// The unit acked host data frame `txid`.
    DeviceAck {
        /// Transaction id of the acked frame.
        txid: u16,
    },
    /// A data frame from the unit, carrying a piece of the JSON text it sends.
    DeviceData {
        /// Transaction id, which the host acks.
        txid: u16,
        /// The data bytes.
        data: Vec<u8>,
    },
    /// A valid frame with a command this codec does not handle, such as an echoed host command.
    Other {
        /// Command byte.
        cmd: u8,
        /// The whole body, starting with lingo, command and txid.
        body: Vec<u8>,
    },
}

/// Output of [`FrameParser::feed`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseItem {
    /// A frame, with its bytes as received.
    Frame { frame: IapFrame, raw: Vec<u8> },
    /// Bytes dropped while looking for a frame, and why.
    Invalid { bytes: Vec<u8>, reason: String },
}

/// Splits a byte stream into frames and finds the next frame again after junk.
#[derive(Debug, Default)]
pub struct FrameParser {
    buf: Vec<u8>,
}

impl FrameParser {
    /// An empty parser.
    pub fn new() -> Self {
        Self::default()
    }

    /// Bytes received but not yet part of a complete frame.
    pub fn buffered(&self) -> usize {
        self.buf.len()
    }

    /// Adds received bytes and returns the frames and dropped bytes they complete.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<ParseItem> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        loop {
            // Skip to the next start byte. An FF right before it goes without a report.
            match self.buf.iter().position(|&b| b == SOF) {
                None => {
                    let keep_prefix = self.buf.last() == Some(&OPTIONAL_PREFIX);
                    let drop_to = self.buf.len() - usize::from(keep_prefix);
                    self.drop_junk(drop_to, &mut out);
                    break;
                }
                Some(0) => {}
                Some(i) => {
                    let start = if self.buf[i - 1] == OPTIONAL_PREFIX { i - 1 } else { i };
                    self.drop_junk(start, &mut out);
                    if self.buf[0] == OPTIONAL_PREFIX {
                        self.buf.remove(0);
                    }
                }
            }
            // A short length of zero means a two-byte long-form length follows.
            if self.buf.len() < 2 {
                break;
            }
            let (len, header) = if self.buf[1] != 0 {
                (usize::from(self.buf[1]), 2)
            } else {
                if self.buf.len() < 4 {
                    break;
                }
                (usize::from(u16::from_be_bytes([self.buf[2], self.buf[3]])), 4)
            };
            if !(4..=MAX_FRAME_LEN).contains(&len) {
                self.reject_start(format!("implausible length {len}"), &mut out);
                continue;
            }
            let total = header + len + 1;
            if self.buf.len() < total {
                break;
            }
            if self.buf[1..total].iter().fold(0u8, |a, &b| a.wrapping_add(b)) != 0 {
                self.reject_start(format!("bad checksum in a frame of {total} bytes"), &mut out);
                continue;
            }
            let body = &self.buf[header..header + len];
            if body[0] != LINGO_GENERAL {
                self.reject_start(format!("unexpected lingo 0x{:02X}", body[0]), &mut out);
                continue;
            }
            let cmd = body[1];
            let txid = u16::from_be_bytes([body[2], body[3]]);
            let frame = match cmd {
                CMD_DEVICE_ACK => IapFrame::DeviceAck { txid },
                CMD_DEVICE_DATA if len >= 6 => IapFrame::DeviceData { txid, data: body[6..].to_vec() },
                _ => IapFrame::Other { cmd, body: body.to_vec() },
            };
            let raw: Vec<u8> = self.buf.drain(..total).collect();
            out.push(ParseItem::Frame { frame, raw });
        }
        out
    }

    fn drop_junk(&mut self, n: usize, out: &mut Vec<ParseItem>) {
        if n > 0 {
            let bytes: Vec<u8> = self.buf.drain(..n).collect();
            out.push(ParseItem::Invalid { bytes, reason: "no start byte".into() });
        }
    }

    /// Drops only the start byte, so a real frame hidden behind a false start is still found on
    /// the rescan.
    fn reject_start(&mut self, reason: String, out: &mut Vec<ParseItem>) {
        let b = self.buf.remove(0);
        out.push(ParseItem::Invalid { bytes: vec![b], reason });
    }
}

/// Output of [`MessageAssembler`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Assembled {
    /// One complete top-level JSON array.
    Message(Vec<u8>),
    /// Bytes outside any array.
    Junk(Vec<u8>),
}

/// Joins the data stream back into top-level JSON arrays by counting brackets and braces.
/// Brackets inside string literals do not count.
#[derive(Debug)]
pub struct MessageAssembler {
    cur: Vec<u8>,
    depth: usize,
    in_string: bool,
    escape: bool,
    max_len: usize,
}

impl Default for MessageAssembler {
    fn default() -> Self {
        Self { cur: Vec::new(), depth: 0, in_string: false, escape: false, max_len: 1 << 20 }
    }
}

impl MessageAssembler {
    /// An empty assembler.
    pub fn new() -> Self {
        Self::default()
    }

    /// True when a message has started but is not complete yet.
    pub fn in_progress(&self) -> bool {
        !self.cur.is_empty()
    }

    /// Drops a message in progress.
    pub fn reset(&mut self) {
        *self = Self { max_len: self.max_len, ..Self::default() };
    }

    /// Adds data bytes and returns the messages and junk they complete.
    pub fn push(&mut self, data: &[u8]) -> Vec<Assembled> {
        let mut out = Vec::new();
        let mut junk = Vec::new();
        for &b in data {
            if self.cur.is_empty() {
                match b {
                    b' ' | b'\t' | b'\r' | b'\n' => {}
                    b'[' => {
                        if !junk.is_empty() {
                            out.push(Assembled::Junk(std::mem::take(&mut junk)));
                        }
                        self.cur.push(b);
                        self.depth = 1;
                    }
                    _ => junk.push(b),
                }
                continue;
            }
            self.cur.push(b);
            if self.in_string {
                if self.escape {
                    self.escape = false;
                } else if b == b'\\' {
                    self.escape = true;
                } else if b == b'"' {
                    self.in_string = false;
                }
            } else {
                match b {
                    b'"' => self.in_string = true,
                    b'[' | b'{' => self.depth += 1,
                    b']' | b'}' => {
                        self.depth -= 1;
                        if self.depth == 0 {
                            out.push(Assembled::Message(std::mem::take(&mut self.cur)));
                            self.reset();
                        }
                    }
                    _ => {}
                }
            }
            if self.cur.len() > self.max_len {
                out.push(Assembled::Junk(std::mem::take(&mut self.cur)));
                self.reset();
            }
        }
        if !junk.is_empty() {
            out.push(Assembled::Junk(junk));
        }
        out
    }
}

/// A transaction id counter that lives across reconnects. The unit drops a frame that repeats
/// a txid, so the count must not start over.
pub type TxIdCounter = Arc<AtomicU16>;

/// How many of the latest device txids are remembered to spot a retransmission.
const RECENT_RX: usize = 8;

/// The unit's link codec.
#[derive(Debug)]
pub struct IapCodec {
    parser: FrameParser,
    assembler: MessageAssembler,
    next_txid: TxIdCounter,
    /// The latest device data txids, newest last.
    recent_rx: VecDeque<u16>,
}

impl Default for IapCodec {
    fn default() -> Self {
        Self::with_counter(Arc::new(AtomicU16::new(0)))
    }
}

impl IapCodec {
    /// A codec whose host frames count from txid 0.
    pub fn new() -> Self {
        Self::default()
    }

    /// A codec that draws txids from a counter the caller keeps across reconnects.
    pub fn with_counter(next_txid: TxIdCounter) -> Self {
        Self {
            parser: FrameParser::new(),
            assembler: MessageAssembler::new(),
            next_txid,
            recent_rx: VecDeque::with_capacity(RECENT_RX),
        }
    }

    /// The txid of the next host frame.
    pub fn next_txid(&self) -> u16 {
        self.next_txid.load(Ordering::SeqCst)
    }
}

impl FrameCodec for IapCodec {
    fn encode(&mut self, message: &[u8]) -> Vec<OutFrame> {
        message
            .chunks(MAX_HOST_DATA)
            .map(|chunk| {
                let txid = self.next_txid.fetch_add(1, Ordering::SeqCst);
                OutFrame { bytes: host_data_frame(txid, chunk), await_ack: Some(txid) }
            })
            .collect()
    }

    fn feed(&mut self, bytes: &[u8]) -> Vec<Decoded> {
        let mut out = Vec::new();
        for item in self.parser.feed(bytes) {
            match item {
                ParseItem::Invalid { bytes, reason } => out.push(Decoded::Invalid { bytes, reason }),
                ParseItem::Frame { frame, raw } => match frame {
                    IapFrame::DeviceAck { txid } => out.push(Decoded::Acked { txid }),
                    IapFrame::DeviceData { txid, data } => {
                        // A txid seen among the latest few is a retransmission, even with another
                        // frame in between. Ack it again but do not append its data twice.
                        let duplicate = self.recent_rx.contains(&txid);
                        out.push(Decoded::Data {
                            txid,
                            ack: OutFrame { bytes: host_ack_frame(txid), await_ack: None },
                            duplicate,
                        });
                        if !duplicate {
                            if self.recent_rx.len() == RECENT_RX {
                                self.recent_rx.pop_front();
                            }
                            self.recent_rx.push_back(txid);
                            for a in self.assembler.push(&data) {
                                out.push(match a {
                                    Assembled::Message(m) => Decoded::Message(m),
                                    Assembled::Junk(bytes) => {
                                        Decoded::Invalid { bytes, reason: "non-JSON payload".into() }
                                    }
                                });
                            }
                        }
                    }
                    IapFrame::Other { cmd, .. } => out.push(Decoded::Invalid {
                        bytes: raw,
                        reason: format!("unhandled iAP command 0x{cmd:02X}"),
                    }),
                },
            }
        }
        out
    }

    fn has_partial_message(&self) -> bool {
        self.assembler.in_progress()
    }

    fn has_partial_frame(&self) -> bool {
        self.parser.buffered() > 0
    }

    fn ack_frame(&self, txid: u16) -> Option<OutFrame> {
        Some(OutFrame { bytes: host_ack_frame(txid), await_ack: None })
    }

    fn recovery_frame(&self) -> Option<OutFrame> {
        self.recent_rx.back().map(|&t| OutFrame { bytes: host_ack_frame(t), await_ack: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parses space-separated hex such as "55 16 00" into bytes.
    fn h(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    /// Builds a frame from a hex header, ASCII data and a checksum, in the order a wire dump shows
    /// them.
    fn dump_frame(header: &str, data: &str, ck: u8) -> Vec<u8> {
        let mut f = h(header);
        f.extend_from_slice(data.as_bytes());
        f.push(ck);
        f
    }

    // --- frames as the unit sends and expects them ---------------------------

    #[test]
    fn host_frames_match_the_unit_s_bytes() {
        let mut c = IapCodec::new();
        let f0 = c.encode(br#"["rp",0,"STATE"]"#);
        assert_eq!(f0[0].bytes, dump_frame("55 16 00 43 00 00 00 00", r#"["rp",0,"STATE"]"#, 0x7C));
        assert_eq!(f0[0].await_ack, Some(0));
        let f1 = c.encode(br#"["rp",1,"VERSION"]"#);
        assert_eq!(f1[0].bytes, dump_frame("55 18 00 43 00 01 00 00", r#"["rp",1,"VERSION"]"#, 0xD3));
        assert_eq!(f1[0].await_ack, Some(1));
    }

    #[test]
    fn worked_examples_of_host_frames() {
        // A subscribe request and a host ack, worked out byte by byte.
        assert_eq!(
            host_data_frame(2, br#"["sbs",2,"",1]"#),
            h("55 14 00 43 00 02 00 00 5b 22 73 62 73 22 2c 32 2c 22 22 2c 31 5d 38")
        );
        assert_eq!(host_ack_frame(1), h("55 06 00 02 00 01 00 42 b5"));
    }

    #[test]
    fn device_frames_match_the_unit_s_bytes() {
        let ack = h("55 06 00 41 00 00 00 43 76");
        let d0 = dump_frame("55 13 00 42 00 00 00 00", r#"["rpr",0,0,0]"#, 0x47);
        let d1 = dump_frame("55 1A 00 42 00 01 00 00", r#"["rpr",1,1,16973824]"#, 0xC5);
        assert_eq!(device_ack_frame(0), ack);
        assert_eq!(device_data_frame(0, br#"["rpr",0,0,0]"#), d0);
        assert_eq!(device_data_frame(1, br#"["rpr",1,1,16973824]"#), d1);

        let mut c = IapCodec::new();
        let mut stream = ack.clone();
        stream.extend(&d0);
        stream.extend(&d1);
        let out = c.feed(&stream);
        assert_eq!(
            out,
            vec![
                Decoded::Acked { txid: 0 },
                Decoded::Data {
                    txid: 0,
                    ack: OutFrame { bytes: h("55 06 00 02 00 00 00 42 B6"), await_ack: None },
                    duplicate: false
                },
                Decoded::Message(br#"["rpr",0,0,0]"#.to_vec()),
                Decoded::Data {
                    txid: 1,
                    ack: OutFrame { bytes: host_ack_frame(1), await_ack: None },
                    duplicate: false
                },
                Decoded::Message(br#"["rpr",1,1,16973824]"#.to_vec()),
            ]
        );
    }

    #[test]
    fn checksum_property_sum_is_zero() {
        for f in [host_ack_frame(0x1234), host_data_frame(7, b"[1]"), device_data_frame(9, &[0u8; 300])] {
            assert_eq!(f[1..].iter().fold(0u8, |a, &b| a.wrapping_add(b)), 0);
        }
    }

    #[test]
    fn host_split_at_249_bytes_with_increasing_txids() {
        let mut c = IapCodec::with_counter(Arc::new(AtomicU16::new(0xFFFF)));
        let msg = vec![b'x'; 600];
        let frames = c.encode(&msg);
        assert_eq!(frames.len(), 3);
        assert_eq!(
            frames.iter().map(|f| f.await_ack).collect::<Vec<_>>(),
            vec![Some(0xFFFF), Some(0), Some(1)]
        );
        assert_eq!(frames[0].bytes[1], 249 + 6);
        assert_eq!(frames[2].bytes[1], (600 - 498 + 6) as u8);
        assert_eq!(c.next_txid(), 2);
    }

    #[test]
    fn long_form_frame_parses() {
        // A 500-byte body takes the long form, `55 00 01 F4 00 42 TXh TXl 00 00 DATA CK`.
        let data = {
            let mut d = br#"["rcr",14,32,{"x":""#.to_vec();
            d.resize(500 - 6 - 3, b'a');
            d.extend_from_slice(br#""}]"#);
            d
        };
        let f = device_data_frame(14, &data);
        assert_eq!(&f[..8], &h("55 00 01 F4 00 42 00 0E")[..]);
        let mut p = FrameParser::new();
        // A leading FF is skipped.
        let mut s = vec![0xFF];
        s.extend(&f);
        let out = p.feed(&s);
        assert_eq!(out.len(), 1);
        assert!(matches!(
            &out[0],
            ParseItem::Frame { frame: IapFrame::DeviceData { txid: 14, data: d, .. }, .. } if *d == data
        ));
    }

    #[test]
    fn json_split_across_frames_and_reads() {
        let msg = br#"["rcr",14,32,{"preset":{"name":"A [b]","fxc":{}}}]"#;
        let (a, b) = msg.split_at(17);
        let mut stream = device_data_frame(14, a);
        stream.extend(device_data_frame(15, b));
        let mut c = IapCodec::new();
        let mut out = Vec::new();
        for chunk in stream.chunks(5) {
            out.extend(c.feed(chunk));
            if out.len() == 1 {
                assert!(c.has_partial_message());
            }
        }
        let msgs: Vec<_> = out
            .iter()
            .filter_map(|d| if let Decoded::Message(m) = d { Some(m.clone()) } else { None })
            .collect();
        assert_eq!(msgs, vec![msg.to_vec()]);
        let acks: Vec<_> = out
            .iter()
            .filter_map(|d| if let Decoded::Data { ack, .. } = d { Some(ack.bytes.clone()) } else { None })
            .collect();
        assert_eq!(acks, vec![host_ack_frame(14), host_ack_frame(15)]);
        assert!(!c.has_partial_message());
        assert_eq!(c.recovery_frame().unwrap().bytes, host_ack_frame(15));
    }

    #[test]
    fn bad_checksum_and_junk_resync() {
        // The unit can send short non-JSON bytes such as `83 00 00 09 2C 22 05`.
        let mut bad = device_data_frame(3, b"[1]");
        *bad.last_mut().unwrap() ^= 0xFF;
        let mut s = h("83 00 00 09 2C 22 05");
        s.extend(&bad);
        s.extend(device_data_frame(4, b"[2]"));
        let mut c = IapCodec::new();
        let out = c.feed(&s);
        assert!(matches!(&out[0], Decoded::Invalid { bytes, .. } if *bytes == h("83 00 00 09 2C 22 05")));
        assert!(
            out.iter().any(|d| matches!(d, Decoded::Invalid { reason, .. } if reason.contains("checksum")))
        );
        assert!(out.contains(&Decoded::Message(b"[2]".to_vec())));
        assert!(!out.iter().any(|d| matches!(d, Decoded::Data { txid: 3, .. })));
    }

    #[test]
    fn duplicate_data_frame_is_reacked_not_reappended() {
        let f = device_data_frame(5, br#"["np",1,"#);
        let mut c = IapCodec::new();
        c.feed(&f);
        let out = c.feed(&f);
        assert_eq!(out.len(), 1);
        assert!(matches!(&out[0], Decoded::Data { txid: 5, duplicate: true, .. }));
        let out = c.feed(&device_data_frame(6, br#""a",2]"#));
        assert!(out.contains(&Decoded::Message(br#"["np",1,"a",2]"#.to_vec())));
    }

    /// A retransmission that arrives after another frame is still caught, so its data is not
    /// appended twice. The ack for it is sent again all the same.
    #[test]
    fn a_late_retransmission_is_not_appended_twice() {
        let mut c = IapCodec::new();
        c.feed(&device_data_frame(5, br#"["np",1,"#));
        c.feed(&device_data_frame(6, br#""a","#));
        let out = c.feed(&device_data_frame(5, br#"["np",1,"#));
        assert_eq!(out.len(), 1);
        assert!(matches!(&out[0], Decoded::Data { txid: 5, duplicate: true, .. }));
        let out = c.feed(&device_data_frame(7, br#"2]"#));
        assert!(out.contains(&Decoded::Message(br#"["np",1,"a",2]"#.to_vec())));
        assert_eq!(c.recovery_frame().map(|f| f.bytes), Some(host_ack_frame(7)));
        // Only the latest few are remembered, so a txid that is used again much later counts as new.
        for t in 8..8 + RECENT_RX as u16 {
            c.feed(&device_data_frame(t, b" "));
        }
        let out = c.feed(&device_data_frame(5, b" "));
        assert!(matches!(&out[0], Decoded::Data { txid: 5, duplicate: false, .. }));
    }

    #[test]
    fn assembler_handles_escapes_and_junk() {
        let mut a = MessageAssembler::new();
        let out = a.push(br#"zz ["a\"]",{"k":[1]}] ["b"#);
        assert_eq!(
            out,
            vec![Assembled::Junk(b"zz".to_vec()), Assembled::Message(br#"["a\"]",{"k":[1]}]"#.to_vec())]
        );
        assert!(a.in_progress());
        assert_eq!(a.push(b"\"]"), vec![Assembled::Message(br#"["b"]"#.to_vec())]);
    }
}
