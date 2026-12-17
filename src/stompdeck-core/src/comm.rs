// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — communication thread
// Copyright (C) 2026 Micca Dev
//
// Runs the link to the unit on a thread of its own, between the byte transport and the device
// client. It frames and acks the traffic and reports everything back as events.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! The background thread that talks to the unit.
//!
//! It reads with a short timeout and feeds the bytes to a [`FrameCodec`]. Every device data frame
//! is acked at once by this thread, never through the client or the UI, because the unit stalls
//! until it gets the ack. Host frames go out stop-and-wait, so the next frame waits for the
//! unit's ack of the previous one, with an ack timeout and one retry. If a message stops half-way
//! and the unit goes quiet, the ack of the last data frame goes out again.
//!
//! The unit's USB serial port delivers a byte or two per read, so nothing here may cost work per
//! byte on the other side of the channel. Raw bytes are reported in batches and only while the
//! raw tap in [`CommConfig::raw`] is on. The [`Notifier`] runs only for events someone must act
//! on.
//!
//! The UI talks to the thread only through channels, so it never blocks on I/O.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::protocol::{Decoded, FrameCodec, OutFrame};
use crate::transport::{self, Transport};

/// Longest wait of one read. 10 ms keeps the unit's frames acked promptly.
pub const DEFAULT_POLL: Duration = Duration::from_millis(10);

/// Largest batch of raw bytes in one event.
const RX_BATCH_MAX: usize = 512;
/// Longest time raw bytes wait before they are reported.
const RX_BATCH_AGE: Duration = Duration::from_millis(30);

/// Dropped bytes are reported together at least this often while they keep coming.
const JUNK_AGE: Duration = Duration::from_millis(100);

/// Marks that no device data frame has been acked yet.
const NO_ACK: u32 = u32::MAX;

/// Requests from the application to the comm thread.
#[derive(Debug, Clone, PartialEq, Eq)]
enum CommCommand {
    /// An application message to encode and send.
    Send(Vec<u8>),
    /// A host ack for device frame `txid`, to release a stalled unit.
    Ack(u16),
    /// Close the transport and stop the thread.
    Shutdown,
}

/// What the comm thread reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommEvent {
    /// The transport is open.
    Connected { port: String },
    /// Bytes written to the wire, reported only while the raw tap is on.
    Tx(Vec<u8>),
    /// Raw bytes read from the wire, in batches and only while the raw tap is on.
    Rx(Vec<u8>),
    /// The unit acked a host frame.
    Acked(u16),
    /// A device data frame arrived and was acked.
    DataFrame { txid: u16, duplicate: bool },
    /// A complete application message.
    Message(Vec<u8>),
    /// Bytes the codec dropped.
    Invalid { bytes: Vec<u8>, reason: String },
    /// A link problem the thread recovers from, such as a retry or a dropped frame.
    Warning(String),
    /// A fatal error. A `Disconnected` follows.
    Error(String),
    /// The thread has finished and the transport is closed.
    Disconnected,
}

/// Called after an event someone must act on is queued. See [`CommEvent::wakes`].
pub type Notifier = Arc<dyn Fn() + Send + Sync>;

impl CommEvent {
    /// Whether this event runs the [`Notifier`]. Byte-level events are only queued and arrive
    /// with the next event that does.
    pub fn wakes(&self) -> bool {
        !matches!(
            self,
            CommEvent::Tx(_) | CommEvent::Rx(_) | CommEvent::Acked(_) | CommEvent::DataFrame { .. }
        )
    }
}

/// Timing and buffer settings of the comm thread.
#[derive(Clone)]
pub struct CommConfig {
    /// Longest wait of one read, by default [`DEFAULT_POLL`].
    pub poll: Duration,
    /// Size of the read buffer in bytes.
    pub read_buf: usize,
    /// How long to wait for the unit to ack a host frame.
    pub ack_timeout: Duration,
    /// Re-sends of an unacked frame before it is dropped.
    pub max_retries: u32,
    /// Longer ack wait while a device frame is half received. After the last frame of a large
    /// `ssc` the unit sends the first bytes of its ack, `55 06 00 41`, applies the preset for
    /// about 4.7 s and then finishes the ack. No retry may go out in that gap.
    pub busy_ack_timeout: Duration,
    /// Quiet time mid-message before the last ack is re-sent.
    pub stall_timeout: Duration,
    /// Runs on the comm thread after an event someone must act on. See [`CommEvent::wakes`].
    pub notifier: Option<Notifier>,
    /// The raw tap. While it is set, `Tx` and `Rx` byte events go out for the console's raw
    /// view. Otherwise there are no byte events at all.
    pub raw: Option<Arc<AtomicBool>>,
}

impl Default for CommConfig {
    fn default() -> Self {
        Self {
            poll: DEFAULT_POLL,
            read_buf: 4096,
            ack_timeout: Duration::from_millis(1000),
            max_retries: 1,
            busy_ack_timeout: Duration::from_secs(15),
            stall_timeout: Duration::from_millis(1000),
            notifier: None,
            raw: None,
        }
    }
}

impl fmt::Debug for CommConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommConfig")
            .field("poll", &self.poll)
            .field("read_buf", &self.read_buf)
            .field("ack_timeout", &self.ack_timeout)
            .field("max_retries", &self.max_retries)
            .field("busy_ack_timeout", &self.busy_ack_timeout)
            .field("stall_timeout", &self.stall_timeout)
            .field("notifier", &self.notifier.is_some())
            .field("raw", &self.raw.as_ref().map(|r| r.load(Ordering::Relaxed)))
            .finish()
    }
}

/// How long shutting down waits for the comm thread before detaching it. The caller, usually the
/// UI thread, must never block on driver I/O.
pub const SHUTDOWN_GRACE: Duration = Duration::from_millis(500);

/// Handle to a running comm thread. Dropping it shuts the thread down, waiting at most
/// [`SHUTDOWN_GRACE`].
pub struct CommHandle {
    cmd_tx: Sender<CommCommand>,
    evt_rx: Receiver<CommEvent>,
    join: Option<JoinHandle<()>>,
    /// Its sender is dropped when the thread function returns, which wakes a waiting `stop`.
    done_rx: Receiver<()>,
    last_acked: Arc<AtomicU32>,
}

impl CommHandle {
    /// Starts the thread. `open` runs on the comm thread, so a slow port open never blocks the
    /// caller.
    pub fn spawn<F>(open: F, codec: Box<dyn FrameCodec>, config: CommConfig) -> Self
    where
        F: FnOnce() -> transport::Result<Box<dyn Transport>> + Send + 'static,
    {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let last_acked = Arc::new(AtomicU32::new(NO_ACK));
        let acked = last_acked.clone();
        let join = thread::Builder::new()
            .name("stompdeck-comm".into())
            .spawn(move || {
                // Dropped on return or panic, which wakes a waiting `stop()`.
                let _done = done_tx;
                let events = EventSink { tx: evt_tx, notifier: config.notifier.clone() };
                match open() {
                    Ok(t) => Link::new(t, codec, &config, &events, acked).run(&cmd_rx),
                    Err(e) => events.emit(CommEvent::Error(format!("open failed: {e}"))),
                }
                events.emit(CommEvent::Disconnected);
            })
            .expect("spawn comm thread");
        Self { cmd_tx, evt_rx, join: Some(join), done_rx, last_acked }
    }

    /// The last device data frame this link acked. The next connection uses it to release the
    /// unit after a crash, see [`crate::client::ClientConfig::resume_ack`].
    pub fn last_acked(&self) -> Option<u16> {
        u16::try_from(self.last_acked.load(Ordering::Relaxed)).ok()
    }

    /// Starts the thread on a transport that is already open.
    #[cfg(test)]
    fn with_transport(t: Box<dyn Transport>, codec: Box<dyn FrameCodec>, config: CommConfig) -> Self {
        Self::spawn(move || Ok(t), codec, config)
    }

    /// Queues an application message. Returns `false` if the thread has stopped.
    pub fn send(&self, message: Vec<u8>) -> bool {
        self.cmd_tx.send(CommCommand::Send(message)).is_ok()
    }

    /// Asks the thread to send a host ack for device frame `txid`.
    pub fn send_ack(&self, txid: u16) -> bool {
        self.cmd_tx.send(CommCommand::Ack(txid)).is_ok()
    }

    /// Takes the next event, if any, without blocking.
    pub fn try_recv(&self) -> Option<CommEvent> {
        self.evt_rx.try_recv().ok()
    }

    /// Stops the thread, waiting at most [`SHUTDOWN_GRACE`]. Returns `false` if the thread did not
    /// exit in time and was detached, for example because it is stuck in driver I/O.
    pub fn shutdown(mut self) -> bool {
        self.stop()
    }

    fn stop(&mut self) -> bool {
        let Some(j) = self.join.take() else {
            return true;
        };
        let _ = self.cmd_tx.send(CommCommand::Shutdown);
        match self.done_rx.recv_timeout(SHUTDOWN_GRACE) {
            // Nothing is ever sent. Disconnected means the thread function returned.
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                let _ = j.join();
                true
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // Dropping the JoinHandle detaches the thread, which finishes on its own.
                drop(j);
                false
            }
        }
    }
}

impl Drop for CommHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

struct EventSink {
    tx: Sender<CommEvent>,
    notifier: Option<Notifier>,
}

impl EventSink {
    fn emit(&self, e: CommEvent) {
        let wakes = e.wakes();
        if self.tx.send(e).is_ok()
            && wakes
            && let Some(n) = &self.notifier
        {
            n();
        }
    }
}

struct InFlight {
    frame: OutFrame,
    txid: u16,
    sent: Instant,
    retries: u32,
}

/// A fatal transport failure. The thread exits.
struct Fatal;

struct Link<'a> {
    transport: Box<dyn Transport>,
    codec: Box<dyn FrameCodec>,
    config: &'a CommConfig,
    events: &'a EventSink,
    queue: VecDeque<OutFrame>,
    in_flight: Option<InFlight>,
    last_rx: Instant,
    /// Raw bytes read but not yet reported while the raw tap is on, and when the first came.
    rx_batch: Vec<u8>,
    rx_batch_since: Option<Instant>,
    /// Bytes dropped in a row for the same reason, reported as one event rather than one per
    /// byte. The tail of a frame cut off by a lost connection arrives a byte at a time.
    junk: Vec<u8>,
    junk_reason: String,
    junk_since: Option<Instant>,
    last_acked: Arc<AtomicU32>,
}

impl<'a> Link<'a> {
    fn new(
        transport: Box<dyn Transport>,
        codec: Box<dyn FrameCodec>,
        config: &'a CommConfig,
        events: &'a EventSink,
        last_acked: Arc<AtomicU32>,
    ) -> Self {
        Self {
            transport,
            codec,
            config,
            events,
            queue: VecDeque::new(),
            in_flight: None,
            last_rx: Instant::now(),
            rx_batch: Vec::new(),
            rx_batch_since: None,
            junk: Vec::new(),
            junk_reason: String::new(),
            junk_since: None,
            last_acked,
        }
    }

    fn raw_on(&self) -> bool {
        self.config.raw.as_ref().is_some_and(|r| r.load(Ordering::Relaxed))
    }

    /// Reports the batched raw bytes, if any.
    fn flush_rx(&mut self) {
        if !self.rx_batch.is_empty() {
            self.events.emit(CommEvent::Rx(std::mem::take(&mut self.rx_batch)));
        }
        self.rx_batch_since = None;
    }

    /// Reports the dropped bytes collected so far as one event.
    fn flush_junk(&mut self) {
        if !self.junk.is_empty() {
            let (bytes, reason) = (std::mem::take(&mut self.junk), std::mem::take(&mut self.junk_reason));
            self.events.emit(CommEvent::Invalid { bytes, reason });
        }
        self.junk_since = None;
    }

    fn run(mut self, cmd_rx: &Receiver<CommCommand>) {
        self.events.emit(CommEvent::Connected { port: self.transport.name().to_owned() });
        let mut buf = vec![0u8; self.config.read_buf.max(1)];
        loop {
            loop {
                match cmd_rx.try_recv() {
                    Ok(CommCommand::Send(msg)) => {
                        let frames = self.codec.encode(&msg);
                        self.queue.extend(frames);
                    }
                    Ok(CommCommand::Ack(t)) => {
                        if let Some(f) = self.codec.ack_frame(t) {
                            self.queue.push_front(f);
                        }
                    }
                    Ok(CommCommand::Shutdown) | Err(TryRecvError::Disconnected) => return,
                    Err(TryRecvError::Empty) => break,
                }
            }
            if self.step(&mut buf).is_err() {
                return;
            }
        }
    }

    fn step(&mut self, buf: &mut [u8]) -> Result<(), Fatal> {
        self.pump_tx()?;
        self.check_ack_timeout()?;
        match self.transport.read_timeout(buf, self.config.poll) {
            Ok(0) => {
                self.flush_rx();
                self.flush_junk();
            }
            Ok(n) => {
                self.last_rx = Instant::now();
                if self.raw_on() {
                    self.rx_batch.extend_from_slice(&buf[..n]);
                    self.rx_batch_since.get_or_insert(self.last_rx);
                }
                let decoded = self.codec.feed(&buf[..n]);
                if !decoded.is_empty() || self.rx_batch.len() >= RX_BATCH_MAX {
                    // Report the bytes before what they decode to, so the console keeps the order.
                    self.flush_rx();
                }
                for d in decoded {
                    self.on_decoded(d)?;
                }
                if self.rx_batch_since.is_some_and(|t| t.elapsed() >= RX_BATCH_AGE) {
                    self.flush_rx();
                }
                if self.junk.len() >= RX_BATCH_MAX || self.junk_since.is_some_and(|t| t.elapsed() >= JUNK_AGE)
                {
                    self.flush_junk();
                }
            }
            Err(e) => {
                self.events.emit(CommEvent::Error(format!("read failed: {e}")));
                return Err(Fatal);
            }
        }
        self.check_stall()
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), Fatal> {
        if let Err(e) = self.transport.write_all(bytes) {
            self.events.emit(CommEvent::Error(format!("write failed: {e}")));
            return Err(Fatal);
        }
        if self.raw_on() {
            self.flush_rx();
            self.events.emit(CommEvent::Tx(bytes.to_vec()));
        }
        Ok(())
    }

    /// Sends queued frames until one needs an ack, which the next frame then waits for.
    fn pump_tx(&mut self) -> Result<(), Fatal> {
        while self.in_flight.is_none() {
            let Some(frame) = self.queue.pop_front() else {
                break;
            };
            self.write(&frame.bytes)?;
            if let Some(txid) = frame.await_ack {
                self.in_flight = Some(InFlight { frame, txid, sent: Instant::now(), retries: 0 });
            }
        }
        Ok(())
    }

    fn check_ack_timeout(&mut self) -> Result<(), Fatal> {
        let Some(f) = &mut self.in_flight else {
            return Ok(());
        };
        if f.sent.elapsed() < self.config.ack_timeout {
            return Ok(());
        }
        // The unit is part-way through a frame, possibly the ack itself. It is busy, not lost,
        // so wait up to the busy limit.
        if self.codec.has_partial_frame() && f.sent.elapsed() < self.config.busy_ack_timeout {
            return Ok(());
        }
        if f.retries < self.config.max_retries {
            f.retries += 1;
            f.sent = Instant::now();
            let (txid, bytes) = (f.txid, f.frame.bytes.clone());
            self.events.emit(CommEvent::Warning(format!("no ack for tx {txid}, sending it again")));
            self.write(&bytes)
        } else {
            let txid = f.txid;
            self.in_flight = None;
            self.events.emit(CommEvent::Warning(format!("no ack for tx {txid}, frame given up")));
            Ok(())
        }
    }

    fn on_decoded(&mut self, d: Decoded) -> Result<(), Fatal> {
        match &d {
            Decoded::Invalid { bytes, reason } if self.junk.is_empty() || *reason == self.junk_reason => {
                self.junk.extend_from_slice(bytes);
                self.junk_reason.clone_from(reason);
                self.junk_since.get_or_insert_with(Instant::now);
                return Ok(());
            }
            _ => self.flush_junk(),
        }
        match d {
            Decoded::Acked { txid } => {
                if self.in_flight.as_ref().is_some_and(|f| f.txid == txid) {
                    self.in_flight = None;
                }
                self.events.emit(CommEvent::Acked(txid));
            }
            Decoded::Data { txid, ack, duplicate } => {
                // Ack at once, outside stop-and-wait, so the unit keeps sending.
                self.write(&ack.bytes)?;
                self.last_acked.store(u32::from(txid), Ordering::Relaxed);
                self.events.emit(CommEvent::DataFrame { txid, duplicate });
            }
            Decoded::Message(m) => self.events.emit(CommEvent::Message(m)),
            Decoded::Invalid { bytes, reason } => self.events.emit(CommEvent::Invalid { bytes, reason }),
        }
        Ok(())
    }

    fn check_stall(&mut self) -> Result<(), Fatal> {
        if self.codec.has_partial_message()
            && self.last_rx.elapsed() >= self.config.stall_timeout
            && let Some(f) = self.codec.recovery_frame()
        {
            self.last_rx = Instant::now();
            self.events
                .emit(CommEvent::Warning("the unit stopped mid-message, sending the last ack again".into()));
            self.write(&f.bytes)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::IapCodec;
    use crate::protocol::iap::{device_ack_frame, device_data_frame, host_ack_frame, host_data_frame};
    use crate::test_util::poll_until;
    use crate::transport::{MockTransport, TransportError};

    const T: Duration = Duration::from_secs(3);

    fn raw_tap() -> Option<Arc<AtomicBool>> {
        Some(Arc::new(AtomicBool::new(true)))
    }

    fn fast() -> CommConfig {
        CommConfig {
            ack_timeout: Duration::from_millis(200),
            stall_timeout: Duration::from_millis(200),
            raw: raw_tap(),
            ..Default::default()
        }
    }

    /// Collects events up to the first one `stop` accepts, or all events within [`T`].
    fn collect_until(h: &CommHandle, stop: impl FnMut(&CommEvent) -> bool) -> Vec<CommEvent> {
        poll_until(T, || std::iter::from_fn(|| h.try_recv()).collect(), stop).unwrap_or_else(|all| all)
    }

    /// A transport stuck in driver I/O, whose read blocks far longer than asked.
    struct HungTransport;
    impl Transport for HungTransport {
        fn name(&self) -> &str {
            "HUNG"
        }
        fn write_all(&mut self, _: &[u8]) -> transport::Result<()> {
            Ok(())
        }
        fn read_timeout(&mut self, _: &mut [u8], _: Duration) -> transport::Result<usize> {
            thread::sleep(Duration::from_secs(5));
            Ok(0)
        }
    }

    #[test]
    fn shutdown_never_blocks_on_hung_transport() {
        let h = CommHandle::with_transport(Box::new(HungTransport), Box::new(IapCodec::new()), fast());
        thread::sleep(Duration::from_millis(50)); // Let it enter the hung read.
        let t0 = Instant::now();
        let clean = h.shutdown();
        assert!(!clean, "hung thread must be detached, not joined");
        assert!(t0.elapsed() < SHUTDOWN_GRACE + Duration::from_millis(300));
    }

    #[test]
    fn shutdown_joins_healthy_thread() {
        let h = CommHandle::with_transport(Box::new(MockTransport::new()), Box::new(IapCodec::new()), fast());
        assert!(h.shutdown());
    }

    #[test]
    fn request_ack_reply_with_auto_ack() {
        let mock = MockTransport::new();
        let req = host_data_frame(0, br#"["rp",0,"STATE"]"#);
        let reply = device_data_frame(0, br#"["rpr",0,0,0]"#);
        let (r1, r2) = reply.split_at(7);
        mock.expect(req.clone(), vec![device_ack_frame(0), r1.to_vec(), r2.to_vec()]);
        let h = CommHandle::with_transport(Box::new(mock.clone()), Box::new(IapCodec::new()), fast());
        assert!(h.send(br#"["rp",0,"STATE"]"#.to_vec()));
        let evs = collect_until(&h, |e| matches!(e, CommEvent::Message(_)));
        assert!(evs.contains(&CommEvent::Acked(0)));
        assert_eq!(evs.last(), Some(&CommEvent::Message(br#"["rpr",0,0,0]"#.to_vec())));
        h.shutdown();
        assert_eq!(mock.writes(), vec![req, host_ack_frame(0)]);
    }

    #[test]
    fn stop_and_wait_until_device_ack() {
        let mock = MockTransport::new();
        let msg = vec![b'['; 300]; // two frames
        let h = CommHandle::with_transport(
            Box::new(mock.clone()),
            Box::new(IapCodec::new()),
            CommConfig { ack_timeout: Duration::from_secs(10), raw: raw_tap(), ..Default::default() },
        );
        h.send(msg);
        collect_until(&h, |e| matches!(e, CommEvent::Tx(_)));
        thread::sleep(Duration::from_millis(50));
        assert_eq!(mock.writes().len(), 1, "second frame must wait for the ack");
        mock.push_read(device_ack_frame(0));
        collect_until(&h, |e| matches!(e, CommEvent::Tx(_)));
        let w = mock.writes();
        assert_eq!(w.len(), 2);
        assert_eq!(&w[1][4..6], &[0, 1], "txid 1");
    }

    #[test]
    fn ack_timeout_retries_once_then_drops() {
        let mock = MockTransport::new();
        let h = CommHandle::with_transport(Box::new(mock.clone()), Box::new(IapCodec::new()), fast());
        h.send(b"[1]".to_vec());
        h.send(b"[2]".to_vec());
        let evs = collect_until(&h, |e| matches!(e, CommEvent::Warning(w) if w.contains("dropped")));
        assert!(evs.iter().any(|e| matches!(e, CommEvent::Warning(w) if w.contains("sending it again"))));
        collect_until(&h, |e| matches!(e, CommEvent::Tx(_)));
        let w = mock.writes();
        assert_eq!(w[0], host_data_frame(0, b"[1]"));
        assert_eq!(w[1], w[0], "retry resends the same frame");
        assert_eq!(w[2], host_data_frame(1, b"[2]"), "next frame after drop");
    }

    #[test]
    fn half_received_ack_is_waited_for_not_resent() {
        // After a large ssc the unit sends `55 06 00 41`, pauses about 4.7 s, then finishes
        // the ack. No retry may go out meanwhile.
        let mock = MockTransport::new();
        let h = CommHandle::with_transport(Box::new(mock.clone()), Box::new(IapCodec::new()), fast());
        h.send(b"[1]".to_vec());
        collect_until(&h, |e| matches!(e, CommEvent::Tx(_)));
        let ack = device_ack_frame(0);
        mock.push_read(ack[..4].to_vec());
        thread::sleep(Duration::from_millis(600)); // three times ack_timeout
        assert_eq!(mock.writes().len(), 1, "no retry while the ack is half received");
        mock.push_read(ack[4..].to_vec());
        let evs = collect_until(&h, |e| matches!(e, CommEvent::Acked(0)));
        assert!(evs.iter().any(|e| matches!(e, CommEvent::Acked(0))));
        assert!(!evs.iter().any(|e| matches!(e, CommEvent::Warning(_))));
    }

    #[test]
    fn stall_recovery_reacks_last_frame() {
        // The unit sends the first half of a message and goes quiet, as when an ack is lost.
        // After the stall timeout the thread acks tx 13 again and the unit releases tx 14.
        let mock = MockTransport::new();
        mock.push_read(device_data_frame(13, br#"["rpr",12,21,"#));
        mock.expect(host_ack_frame(13), vec![]); // The unit misses the first ack.
        mock.expect(host_ack_frame(13), vec![device_data_frame(14, br#""Fixture A"]"#)]);
        let h = CommHandle::with_transport(Box::new(mock.clone()), Box::new(IapCodec::new()), fast());
        let evs = collect_until(&h, |e| matches!(e, CommEvent::Message(_)));
        assert!(evs.iter().any(|e| matches!(e, CommEvent::Warning(w) if w.contains("stopped mid-message"))));
        assert_eq!(evs.last(), Some(&CommEvent::Message(br#"["rpr",12,21,"Fixture A"]"#.to_vec())));
        h.shutdown();
        assert_eq!(mock.writes(), vec![host_ack_frame(13), host_ack_frame(13), host_ack_frame(14)]);
    }

    /// The unit's port delivers one byte per read. The raw tap reports them in batches. Without
    /// the tap there are no byte events and the notifier runs once per message.
    #[test]
    fn byte_at_a_time_reads_cost_one_event_per_batch() {
        let reply = device_data_frame(7, br#"["rpr",7,3,"Fixture A"]"#);
        for raw in [false, true] {
            let mock = MockTransport::new();
            for b in &reply {
                mock.push_read(vec![*b]);
            }
            let wakes = Arc::new(AtomicU32::new(0));
            let w = wakes.clone();
            let config = CommConfig {
                notifier: Some(Arc::new(move || {
                    w.fetch_add(1, Ordering::Relaxed);
                })),
                raw: Some(Arc::new(AtomicBool::new(raw))),
                ..fast()
            };
            let h = CommHandle::with_transport(Box::new(mock.clone()), Box::new(IapCodec::new()), config);
            let evs = collect_until(&h, |e| matches!(e, CommEvent::Message(_)));
            let rx: Vec<&Vec<u8>> =
                evs.iter().filter_map(|e| if let CommEvent::Rx(b) = e { Some(b) } else { None }).collect();
            if raw {
                // A batch is cut after 30 ms, so a slow test machine may see two.
                assert!(rx.len() <= 2, "{} batches for {} single-byte reads", rx.len(), reply.len());
                assert_eq!(rx.iter().flat_map(|b| b.iter().copied()).collect::<Vec<u8>>(), reply);
            } else {
                assert!(rx.is_empty() && !evs.iter().any(|e| matches!(e, CommEvent::Tx(_))));
            }
            // Only Connected and Message wake anyone, not the ack write or DataFrame. The notifier
            // runs right after the send, so give it a moment.
            let end = Instant::now() + T;
            while wakes.load(Ordering::Relaxed) < 2 && Instant::now() < end {
                thread::sleep(Duration::from_millis(1));
            }
            thread::sleep(Duration::from_millis(20));
            assert_eq!(wakes.load(Ordering::Relaxed), 2, "raw {raw}: {evs:?}");
            assert_eq!(h.last_acked(), Some(7));
            h.shutdown();
            assert_eq!(mock.writes(), vec![host_ack_frame(7)]);
        }
    }

    #[test]
    fn transport_failure_disconnects() {
        let mock = MockTransport::new();
        let h = CommHandle::with_transport(
            Box::new(mock.clone()),
            Box::new(IapCodec::new()),
            CommConfig::default(),
        );
        assert!(matches!(collect_until(&h, |_| true)[..], [CommEvent::Connected { .. }]));
        mock.close();
        let evs = collect_until(&h, |e| *e == CommEvent::Disconnected);
        assert!(matches!(evs.first(), Some(CommEvent::Error(_))));
    }

    #[test]
    fn open_failure_reported() {
        let h = CommHandle::spawn(
            || Err(TransportError::Closed),
            Box::new(IapCodec::new()),
            CommConfig::default(),
        );
        let evs = collect_until(&h, |e| *e == CommEvent::Disconnected);
        assert!(matches!(evs[0], CommEvent::Error(_)));
        assert_eq!(evs.len(), 2);
    }
}
