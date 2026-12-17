// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — device client state machine
// Copyright (C) 2026 Micca Dev
//
// The device client's state machine, without a thread of its own. The handshake and the watch
// live in their own files, and threaded.rs runs the machine on a thread.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::handshake::LEFTOVER_QUIET;
use super::watch::{WATCH_AFTER_NOTIFY, WATCH_TIMEOUT, Watched};
use super::{ClientConfig, ClientEvent, Handshake, Priority};
use crate::comm::{CommEvent, CommHandle};
use crate::protocol::json::parse_json;
use crate::protocol::{DeviceMessage, FrameCodec, JsonProtocol, ProtocolError, ReplyKind, Request};
use crate::transport::{self, Transport};

/// Background requests wait this long after any message from the unit. The editor pauses them
/// for as long again when it handles the message.
pub const BACKGROUND_AFTER_NOTIFY: Duration = Duration::from_secs(1);

/// Why a request failed when the unit gave no complete reply in time.
const NO_ANSWER: &str = "the unit did not answer";

/// Why a request failed when the unit answered it with a `nack`.
fn refused(code: Option<&Value>) -> String {
    match code {
        Some(c) => format!("the unit refused the request (code {c})"),
        None => "the unit refused the request".into(),
    }
}

/// How long [`ClientCore::shutdown_graceful`] waits for the unit to confirm `sbs "",0`.
const UNSUBSCRIBE_WAIT: Duration = Duration::from_millis(500);

/// The request on the wire.
pub(super) struct Pending {
    pub(super) id: u32,
    pub(super) request: Request,
    pub(super) deadline: Instant,
    pub(super) sent: Instant,
    /// A request of the handshake or of closing, not one of the caller's.
    pub(super) internal: bool,
    /// A read of a watched value rather than a request of the caller's.
    pub(super) watch: bool,
    /// The caller asked for a write while this watch read was out, so its reply may hold the
    /// value from before that write.
    pub(super) stale: bool,
}

/// The device client's state machine, without a thread of its own. See [`crate::client`].
pub struct ClientCore {
    pub(super) comm: CommHandle,
    pub(super) protocol: JsonProtocol,
    pub(super) handshake: Handshake,
    /// A graceful close is under way. An internal request that times out then ends nothing, as
    /// the connection is closing anyway.
    pub(super) closing: bool,
    pub(super) internal: VecDeque<Request>,
    /// One queue per [`Priority`].
    pub(super) queues: [VecDeque<Request>; 3],
    pub(super) in_flight: Option<Pending>,
    pub(super) resume_ack: Option<u16>,
    /// `rp STATE` requests sent on this connection.
    pub(super) state_attempts: u32,
    /// When leftovers of an unfinished reply last arrived during `rp STATE`.
    pub(super) leftover_at: Option<Instant>,
    /// Background reads wait until then, for example while the user edits.
    pub(super) background_paused_until: Option<Instant>,
    pub(super) watch: Vec<Watched>,
    /// No watch read starts before then. User input, a message from the unit and a failed read
    /// all set it.
    pub(super) watch_not_before: Option<Instant>,
    pub(super) watch_changed_at: Option<Instant>,
    /// Link events of the watch read in flight, passed on only if it brings a new value.
    pub(super) watch_held: Vec<ClientEvent>,
    /// Set after a watch read that brought nothing new, so its trailing byte-level events are
    /// dropped.
    pub(super) watch_tail: bool,
    pub(super) watch_reads: u64,
}

impl ClientCore {
    /// Starts the comm thread, which calls `open`, and begins the handshake once the transport
    /// is open.
    pub fn spawn<F>(open: F, codec: Box<dyn FrameCodec>, config: ClientConfig) -> Self
    where
        F: FnOnce() -> transport::Result<Box<dyn Transport>> + Send + 'static,
    {
        let protocol = JsonProtocol::with_start_id(config.start_request_id).with_writes(config.writes);
        Self {
            comm: CommHandle::spawn(open, codec, config.comm),
            protocol,
            handshake: Handshake::Opening,
            closing: false,
            internal: VecDeque::new(),
            queues: Default::default(),
            in_flight: None,
            resume_ack: config.resume_ack,
            state_attempts: 0,
            leftover_at: None,
            background_paused_until: None,
            watch: Vec::new(),
            watch_not_before: None,
            watch_changed_at: None,
            watch_held: Vec::new(),
            watch_tail: false,
            watch_reads: 0,
        }
    }

    /// Where the connection stands.
    pub fn handshake(&self) -> &Handshake {
        &self.handshake
    }

    /// True once the handshake is done and the caller's requests go out.
    pub fn is_ready(&self) -> bool {
        self.handshake == Handshake::Ready
    }

    /// Whether the client was built with [`ClientConfig::writes`].
    #[cfg(test)]
    fn can_write(&self) -> bool {
        self.protocol.can_write()
    }

    /// Requests queued or in flight. A watch read does not count.
    pub fn pending(&self) -> usize {
        self.queues.iter().map(VecDeque::len).sum::<usize>()
            + self.internal.len()
            + usize::from(self.in_flight.as_ref().is_some_and(|p| !p.watch))
    }

    /// The next JSON request id. Keep it to continue the sequence after a reconnect.
    pub fn next_request_id(&self) -> u32 {
        self.protocol.next_id()
    }

    /// The last device data frame acked on this link.
    pub fn last_acked(&self) -> Option<u16> {
        self.comm.last_acked()
    }

    /// The request on the wire, if any. A watch read does not count.
    pub fn in_flight(&self) -> Option<&Request> {
        self.in_flight.as_ref().filter(|p| !p.watch).map(|p| &p.request)
    }

    /// Queues a request at the priority [`Priority::default_for`] gives it.
    pub fn request(&mut self, req: Request) -> Result<(), ProtocolError> {
        let p = Priority::default_for(&req);
        self.request_with(req, p)
    }

    /// Queues a request at `priority`. The request policy is checked here, not when the request is
    /// sent.
    ///
    /// A `SetProp` for a path that is still queued replaces the queued value, so a knob drag
    /// costs one round trip per path rather than one per frame. Only an entry after the last
    /// queued structural write such as `ssc` or `mc` takes the new value. Otherwise the value
    /// would go out ahead of a write that overwrites it.
    ///
    /// A read that is already queued is not queued twice. Asking for it at a higher priority
    /// moves it up, so the slot the user opens is read before the rest of the bank.
    ///
    /// Writes always go to the interactive queue.
    pub fn request_with(&mut self, req: Request, priority: Priority) -> Result<(), ProtocolError> {
        self.protocol.check(&req)?;
        let priority = if req.is_write() { Priority::Interactive } else { priority };
        if req.is_write()
            && let Some(p) = &mut self.in_flight
            && p.watch
        {
            p.stale = true;
        }
        if let Request::SetProp { path, value } = &req {
            // Every write is in the interactive queue. Search it from the back.
            for queued in self.queues[Priority::Interactive as usize].iter_mut().rev() {
                let Request::SetProp { path: p, value: v } = queued else {
                    if queued.is_write() {
                        break;
                    }
                    continue;
                };
                if p == path {
                    *v = value.clone();
                    return Ok(());
                }
            }
        }
        if !req.is_write() {
            for (i, q) in self.queues.iter_mut().enumerate() {
                if let Some(pos) = q.iter().position(|r| *r == req) {
                    if i <= priority as usize {
                        return Ok(());
                    }
                    q.remove(pos);
                    break;
                }
            }
        }
        self.queues[priority as usize].push_back(req);
        Ok(())
    }

    /// The caller's requests not yet sent, in the order they will go out.
    pub fn queued(&self) -> impl Iterator<Item = &Request> {
        self.queues.iter().flat_map(|q| q.iter())
    }

    /// The number of queued background requests.
    pub fn background_queued(&self) -> usize {
        self.queues[Priority::Background as usize].len()
    }

    /// Holds background requests back until `until`. A later call can only extend the pause.
    pub fn pause_background(&mut self, until: Instant) {
        self.background_paused_until = Some(self.background_paused_until.map_or(until, |t| t.max(until)));
    }

    /// Drops the queued background requests and returns them. The one in flight finishes.
    #[cfg(test)]
    fn cancel_background(&mut self) -> Vec<Request> {
        self.queues[Priority::Background as usize].drain(..).collect()
    }

    /// Drops the caller's queued requests and returns them in send order. The request already on
    /// the wire still finishes.
    pub fn clear_queue(&mut self) -> Vec<Request> {
        self.queues.iter_mut().flat_map(|q| q.drain(..)).collect()
    }

    /// Takes `req` out of the queue if it has not been sent yet, and says whether it was queued.
    /// A request already on the wire still gets its reply.
    pub fn cancel_queued(&mut self, req: &Request) -> bool {
        for q in &mut self.queues {
            if let Some(pos) = q.iter().position(|r| r == req) {
                q.remove(pos);
                return true;
            }
        }
        false
    }

    /// Drops the queued requests, lets the one in flight finish and ends the subscription before
    /// it stops. Every frame of that last reply is acked, so the unit is not left waiting. Waits
    /// at most `max` in all and returns the next request id.
    pub fn shutdown_graceful(self, max: Duration) -> u32 {
        self.close_graceful(max).0
    }

    /// Like [`Self::shutdown_graceful`], but also returns the last device frame acked.
    pub(super) fn close_graceful(mut self, max: Duration) -> (u32, Option<u16>) {
        self.closing = true;
        self.watch.clear();
        self.clear_queue();
        self.internal.clear();
        let end = Instant::now() + max;
        let subscribed = self.is_ready();
        let settle = |c: &mut Self, until: Instant| {
            while (c.in_flight.is_some() || !c.internal.is_empty())
                && c.handshake != Handshake::Disconnected
                && Instant::now() < until
            {
                let _ = c.poll();
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        settle(&mut self, end);
        if subscribed && self.in_flight.is_none() && self.handshake != Handshake::Disconnected {
            self.internal.push_back(Request::Subscribe(false));
            let _ = self.poll();
            settle(&mut self, end.min(Instant::now() + UNSUBSCRIBE_WAIT));
        }
        let acked = self.last_acked();
        (self.shutdown(), acked)
    }

    /// Stops the comm thread and returns the next request id.
    pub fn shutdown(self) -> u32 {
        let id = self.protocol.next_id();
        self.comm.shutdown();
        id
    }

    /// The earliest time at which [`Self::poll_at`] could change state without a new comm event,
    /// or `None` if only a comm event can move it on.
    ///
    /// With a request in flight this is its reply deadline, and a request ready to send is due at
    /// once. Paused background requests give the end of the pause, and watched values the time
    /// the next one is due.
    pub fn next_deadline(&self) -> Option<Instant> {
        if let Some(p) = &self.in_flight {
            let quiet = self.leftover_at.filter(|_| self.handshake == Handshake::ReadingState);
            return Some(quiet.map_or(p.deadline, |t| p.deadline.min(t + LEFTOVER_QUIET)));
        }
        if self.handshake == Handshake::Disconnected {
            return None;
        }
        let now = Instant::now();
        if !self.internal.is_empty() {
            return Some(now);
        }
        if !self.is_ready() {
            return None;
        }
        if !self.queues[0].is_empty() || !self.queues[1].is_empty() {
            return Some(now);
        }
        if !self.queues[2].is_empty() {
            return Some(self.background_paused_until.map_or(now, |t| t.max(now)));
        }
        let due = self.watch.iter().map(|w| w.next_at).min()?;
        Some(self.watch_not_before.map_or(due, |t| t.max(due)).max(now))
    }

    /// Handles the comm thread's events and timeouts, sends the next request and returns what
    /// happened since the last call.
    pub fn poll(&mut self) -> Vec<ClientEvent> {
        self.poll_at(Instant::now())
    }

    /// Like [`Self::poll`], with the clock passed in for tests.
    pub fn poll_at(&mut self, now: Instant) -> Vec<ClientEvent> {
        let mut out = Vec::new();
        self.drain_comm_events(now, &mut out);
        if !self.retry_state(now, &mut out) {
            self.on_deadline(now, &mut out);
        }
        self.dispatch(now, &mut out);
        out
    }

    /// Turns the comm thread's events into client events.
    fn drain_comm_events(&mut self, now: Instant, out: &mut Vec<ClientEvent>) {
        while let Some(e) = self.comm.try_recv() {
            match &e {
                CommEvent::Connected { port } => {
                    out.push(ClientEvent::Link(e.clone()));
                    out.push(ClientEvent::Connected { port: port.clone() });
                    self.handshake = Handshake::ReadingState;
                    self.state_attempts = 1;
                    self.leftover_at = None;
                    self.internal.push_back(Request::GetState);
                    continue;
                }
                // During `rp STATE` only its reply is expected. Anything else is left over from an
                // unfinished reply.
                CommEvent::DataFrame { .. } | CommEvent::Invalid { .. }
                    if self.handshake == Handshake::ReadingState =>
                {
                    self.leftover_at = Some(now);
                }
                CommEvent::Message(bytes) => {
                    self.push_link(e.clone(), out);
                    self.on_message(bytes, now, out);
                    continue;
                }
                CommEvent::Disconnected => {
                    self.handshake = Handshake::Disconnected;
                    self.in_flight = None;
                    self.internal.clear();
                    out.append(&mut self.watch_held);
                    out.push(ClientEvent::Link(e));
                    out.push(ClientEvent::Disconnected);
                    continue;
                }
                _ => {}
            }
            self.push_link(e, out);
        }
    }

    /// The request in flight got no complete reply in time.
    fn on_deadline(&mut self, now: Instant, out: &mut Vec<ClientEvent>) {
        let Some(p) = self.in_flight.take_if(|p| now >= p.deadline) else { return };
        if self.state_timed_out(&p, out) {
            return;
        }
        if p.watch {
            self.watch_failed(&p.request, NO_ANSWER.into(), now, out);
            return;
        }
        if p.internal && !self.closing {
            self.fail(NO_ANSWER.into(), out);
        }
        out.push(ClientEvent::Timeout { id: p.id, request: p.request });
    }

    fn next_request(&mut self, now: Instant) -> Option<(Request, bool)> {
        if let Some(r) = self.internal.pop_front() {
            return Some((r, true));
        }
        if !self.is_ready() {
            return None;
        }
        for (i, q) in self.queues.iter_mut().enumerate() {
            if i == Priority::Background as usize && self.background_paused_until.is_some_and(|t| now < t) {
                return None;
            }
            if let Some(r) = q.pop_front() {
                return Some((r, false));
            }
        }
        None
    }

    /// Sends the next request or watch read if nothing is in flight.
    fn dispatch(&mut self, now: Instant, out: &mut Vec<ClientEvent>) {
        if self.in_flight.is_some() || self.handshake == Handshake::Disconnected {
            return;
        }
        let (req, internal, watch) = match self.next_request(now) {
            Some((req, internal)) => (req, internal, false),
            None => match self.next_watch(now) {
                Some(req) => (req, false, true),
                None => return,
            },
        };
        match self.protocol.encode(&req) {
            Ok((id, bytes)) => {
                self.comm.send(bytes);
                if watch {
                    self.watch_reads += 1;
                } else {
                    self.watch_tail = false;
                    if !internal {
                        out.push(ClientEvent::Sent { id, request: req.clone() });
                    }
                }
                let deadline = now + if watch { WATCH_TIMEOUT } else { req.timeout() };
                self.in_flight =
                    Some(Pending { id, deadline, sent: now, request: req, internal, watch, stale: false });
            }
            Err(e) => {
                // Requests are checked when they are queued, and the handshake and the watch only
                // read, so the policy never refuses one here.
                debug_assert!(false, "a queued request was refused: {e}");
                out.push(ClientEvent::Malformed {
                    text: format!("{} request not sent", req.opcode()),
                    error: e.to_string(),
                });
            }
        }
    }

    fn on_message(&mut self, bytes: &[u8], now: Instant, out: &mut Vec<ClientEvent>) {
        let value = match parse_json(bytes) {
            Ok(v) => v,
            Err(e) => {
                out.push(ClientEvent::Malformed {
                    text: String::from_utf8_lossy(bytes).into_owned(),
                    error: e.to_string(),
                });
                return;
            }
        };
        match DeviceMessage::classify(value.clone()) {
            DeviceMessage::Reply { kind, req_id, value: v, .. }
                if self.in_flight.as_ref().is_some_and(|p| p.id == req_id) =>
            {
                let p = self.in_flight.take().expect("the request in flight is missing");
                if p.watch {
                    if kind == ReplyKind::Nack {
                        self.watch_failed(&p.request, refused(v.as_ref()), now, out);
                    } else {
                        self.on_watch_reply(&p.request, v, p.stale, now, out);
                    }
                    return;
                }
                if kind == ReplyKind::Nack {
                    if p.internal {
                        self.fail(refused(v.as_ref()), out);
                    }
                    out.push(ClientEvent::Nack { id: p.id, request: p.request, code: v });
                    return;
                }
                if p.internal {
                    self.advance_handshake(&p.request, v.as_ref(), out);
                }
                let took = now.saturating_duration_since(p.sent);
                out.push(ClientEvent::Reply { id: p.id, request: p.request, kind, value: v, took });
            }
            DeviceMessage::Notification { op, path, value } => {
                out.append(&mut self.watch_held);
                self.pause_watch(now + WATCH_AFTER_NOTIFY);
                // Someone is playing the unit, so hold background reads back even before the
                // editor sees the message.
                self.pause_background(now + BACKGROUND_AFTER_NOTIFY);
                out.push(ClientEvent::Notification { op, path, value });
            }
            _ => out.push(ClientEvent::Unmatched(value)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_util::{client, client_with, exchange, run_until, script_handshake};
    use super::*;
    use crate::protocol::iap::{device_ack_frame, device_data_frame, host_data_frame};
    use crate::transport::MockTransport;

    /// The unsubscribe of a graceful close that gets no answer ends nothing. During the handshake
    /// a request without an answer still fails it.
    #[test]
    fn an_unanswered_request_while_closing_does_not_fail_the_handshake() {
        for closing in [true, false] {
            let mock = MockTransport::new();
            script_handshake(&mock);
            let mut c = client(&mock);
            run_until(&mut c, |e| *e == ClientEvent::Ready);
            c.closing = closing;
            let past = Instant::now() - Duration::from_secs(1);
            c.in_flight = Some(Pending {
                id: 9,
                request: Request::Subscribe(false),
                deadline: past,
                sent: past,
                internal: true,
                watch: false,
                stale: false,
            });
            let mut out = Vec::new();
            c.on_deadline(Instant::now(), &mut out);
            let failed = out.iter().any(|e| matches!(e, ClientEvent::HandshakeFailed(_)));
            assert_eq!(failed, !closing, "closing {closing}: {out:?}");
            assert_eq!(c.is_ready(), closing);
            c.shutdown();
        }
    }

    #[test]
    fn set_prop_coalesces_while_queued() {
        let config = ClientConfig { writes: true, ..Default::default() };
        let mut c = client_with(&MockTransport::new(), config);
        let sp = |p: &str, v: i64| Request::SetProp { path: p.into(), value: Value::from(v) };
        c.request(sp("preset/fxc/0/fx/A", 1)).unwrap();
        c.request(sp("preset/fxc/0/fx/B", 2)).unwrap();
        c.request(sp("preset/fxc/0/fx/A", 3)).unwrap();
        let q: Vec<Request> = c.queued().cloned().collect();
        assert_eq!(q, vec![sp("preset/fxc/0/fx/A", 3), sp("preset/fxc/0/fx/B", 2)]);
        // Writes jump ahead of reads, in order.
        c.request(Request::ReadContainer("banks/user/0".into())).unwrap();
        c.request(Request::ShuffleComp { path: "preset/fxc".into(), order: vec![1, 0] }).unwrap();
        let q: Vec<Request> = c.queued().cloned().collect();
        assert_eq!(q[2], Request::ShuffleComp { path: "preset/fxc".into(), order: vec![1, 0] });
        assert_eq!(q[3], Request::ReadContainer("banks/user/0".into()));
        c.shutdown();
    }

    /// A value set after a structural write is queued goes after it. Merged into a queued `sp` of
    /// the same path, it would be sent first and then overwritten by the `ssc`.
    #[test]
    fn a_set_prop_never_overtakes_a_queued_structural_write() {
        let config = ClientConfig { writes: true, ..Default::default() };
        let mut c = client_with(&MockTransport::new(), config);
        let sp = |v: i64| Request::SetProp { path: "preset/fxc/0/fx/A".into(), value: Value::from(v) };
        let ssc = Request::SetSubComp { path: "".into(), value: serde_json::json!({"preset": {}}) };
        c.request(sp(1)).unwrap();
        c.request(ssc.clone()).unwrap();
        c.request(sp(3)).unwrap();
        assert_eq!(c.queued().cloned().collect::<Vec<_>>(), vec![sp(1), ssc.clone(), sp(3)]);
        // The entry after the structural write still takes later values.
        c.request(sp(4)).unwrap();
        assert_eq!(c.queued().cloned().collect::<Vec<_>>(), vec![sp(1), ssc, sp(4)]);
        c.shutdown();
    }

    /// A client built without writes, as for a diagnostic, refuses every write. One built with
    /// writes queues them.
    #[test]
    fn writes_are_fixed_when_the_client_is_built() {
        let sp = Request::SetProp { path: "preset/PRS LEVL".into(), value: Value::from(5) };
        for writes in [false, true] {
            let mut c = client_with(&MockTransport::new(), ClientConfig { writes, ..Default::default() });
            assert_eq!(c.can_write(), writes);
            assert_eq!(c.request(sp.clone()).is_ok(), writes);
            assert_eq!(c.queued().count(), usize::from(writes));
            c.shutdown();
        }
    }

    /// A switch is turned on, then off while a watch read of it is on the wire. That read's reply
    /// still says on, so it is dropped and the value read again. The caller never sees its own
    /// change undone.
    #[test]
    fn a_watch_reply_older_than_a_write_is_dropped() {
        use super::super::WatchItem;
        let mock = MockTransport::new();
        script_handshake(&mock);
        let path = "preset/fxc/0/ENABLE";
        exchange(&mock, 3, &format!(r#"["rp",3,"{path}"]"#), 3, r#"["rpr",3,3,0]"#);
        exchange(&mock, 4, &format!(r#"["sp",4,"{path}",1]"#), 4, r#"["ack",4,4]"#);
        // The unit acks the next watch read. Its reply is pushed by hand below.
        mock.expect(
            host_data_frame(5, format!(r#"["rp",5,"{path}"]"#).as_bytes()),
            vec![device_ack_frame(5)],
        );
        exchange(&mock, 6, &format!(r#"["sp",6,"{path}",0]"#), 6, r#"["ack",6,6]"#);
        exchange(&mock, 7, &format!(r#"["rp",7,"{path}"]"#), 7, r#"["rpr",7,7,0]"#);
        let mut c = client_with(&mock, ClientConfig { writes: true, ..Default::default() });
        c.set_watch(vec![WatchItem { path: path.into(), every: None }]);
        let watched = |e: &ClientEvent| matches!(e, ClientEvent::Watched { .. });
        let first = run_until(&mut c, watched);
        assert!(first.contains(&ClientEvent::Watched { path: path.into(), value: Value::from(0) }));

        let sp = |v: i64| Request::SetProp { path: path.into(), value: Value::from(v) };
        c.request(sp(1)).unwrap();
        run_until(&mut c, |e| matches!(e, ClientEvent::Reply { request, .. } if *request == sp(1)));

        // Polls for up to 5 s until the condition holds, keeping every event.
        let mut events = Vec::new();
        let mut poll_until_done = |c: &mut ClientCore, mut done: Box<dyn FnMut(&ClientCore) -> bool>| {
            let until = Instant::now() + Duration::from_secs(5);
            while !done(c) {
                assert!(Instant::now() < until, "not reached; events: {events:#?}");
                events.extend(c.poll());
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        // The switch is turned off while the second watch read is on the wire.
        poll_until_done(&mut c, Box::new(|c| c.in_flight.as_ref().is_some_and(|p| p.watch && p.id == 5)));
        c.request(sp(0)).unwrap();
        mock.push_read(device_data_frame(5, br#"["rpr",5,5,1]"#));
        // The write is answered and the value read again with `rp` 7.
        poll_until_done(
            &mut c,
            Box::new(|c| c.watch_reads() >= 4 || (c.watch_reads() == 3 && c.in_flight.is_none())),
        );
        assert!(
            !events.iter().any(|e| matches!(e, ClientEvent::Watched { .. })),
            "the old value is not reported: {events:#?}"
        );
        assert!(events.iter().any(|e| matches!(e, ClientEvent::Reply { request, .. } if *request == sp(0))));
        c.shutdown();
    }

    #[test]
    fn next_deadline_tracks_in_flight_and_sendable_requests() {
        let mock = MockTransport::new();
        script_handshake(&mock);
        exchange(&mock, 3, r#"["rp",3,"banks/user/0/name"]"#, 3, r#"["rpr",3,3,"Fixture A"]"#);
        let mut c = client(&mock);
        // While the port opens, only the comm thread's `Connected` can move it on.
        assert_eq!(c.next_deadline(), None);
        // A user request queued before the handshake is not sendable yet.
        c.request(Request::ReadPath("banks/user/0/name".into())).unwrap();
        assert_eq!(c.next_deadline(), None);

        // After `Connected`, `rp STATE` is in flight and its timeout is the deadline.
        let before = Instant::now();
        run_until(&mut c, |e| matches!(e, ClientEvent::Connected { .. }));
        let after = Instant::now();
        let d = c.next_deadline().expect("rp STATE in flight");
        assert!(d >= before + Request::GetState.timeout() && d <= after + Request::GetState.timeout());

        // Once ready, the queued read is sent and answered and the client is idle again.
        run_until(&mut c, |e| matches!(e, ClientEvent::Reply { value: Some(v), .. } if v == "Fixture A"));
        assert_eq!(c.next_deadline(), None);

        // A request queued while ready is due at once, before any poll,
        c.request(Request::ReadPath("banks/user/1/name".into())).unwrap();
        let d = c.next_deadline().expect("sendable request");
        assert!(d <= Instant::now());
        // and once it is sent, its reply deadline takes over.
        let now = Instant::now();
        let _ = c.poll_at(now);
        assert_eq!(c.next_deadline(), Some(now + Request::ReadPath(String::new()).timeout()));
        // No reply is scripted, so it times out and nothing is left to do.
        let _ = c.poll_at(now + Duration::from_secs(60));
        assert_eq!(c.next_deadline(), None);
        c.shutdown();
    }

    #[test]
    fn notifications_surface() {
        let mock = MockTransport::new();
        mock.push_read(device_data_frame(9, br#"["np",9,"preset/fxc/0/VOLUME",50]"#));
        let mut c = client(&mock);
        let evs = run_until(&mut c, |e| matches!(e, ClientEvent::Notification { .. }));
        assert!(evs.contains(&ClientEvent::Notification {
            op: "np".into(),
            path: Some("preset/fxc/0/VOLUME".into()),
            value: Some(Value::from(50)),
        }));
    }

    #[test]
    fn priorities_background_waits_and_promotion() {
        let config = ClientConfig { writes: true, ..Default::default() };
        let mut c = client_with(&MockTransport::new(), config);
        let rc = |p: &str| Request::ReadContainer(p.into());
        for n in 0..3 {
            c.request_with(rc(&format!("banks/user/{n}")), Priority::Background).unwrap();
        }
        c.request(Request::ReadPath("banks/user/0/name".into())).unwrap();
        c.request(Request::SetProp { path: "preset/fxc/1/ENABLE".into(), value: Value::from(0) }).unwrap();
        // The slot the user opens moves up rather than being queued twice.
        c.request_with(rc("banks/user/2"), Priority::Interactive).unwrap();
        c.request_with(rc("banks/user/1"), Priority::Background).unwrap();
        let q: Vec<Request> = c.queued().cloned().collect();
        assert_eq!(
            q,
            vec![
                Request::SetProp { path: "preset/fxc/1/ENABLE".into(), value: Value::from(0) },
                rc("banks/user/2"),
                Request::ReadPath("banks/user/0/name".into()),
                rc("banks/user/0"),
                rc("banks/user/1"),
            ]
        );
        assert_eq!(c.background_queued(), 2);
        assert_eq!(c.cancel_background(), vec![rc("banks/user/0"), rc("banks/user/1")]);
        assert_eq!(c.pending(), 3, "the rp STATE of the handshake is not queued yet");
        c.shutdown();
    }

    #[test]
    fn paused_background_reads_wait_for_the_pause() {
        let mock = MockTransport::new();
        script_handshake(&mock);
        exchange(&mock, 3, r#"["rc",3,"banks/user/0"]"#, 3, r#"["rcr",3,3,{"0":{"name":"A","fxc":{}}}]"#);
        let mut c = client(&mock);
        run_until(&mut c, |e| *e == ClientEvent::Ready);
        let now = Instant::now();
        c.pause_background(now + Duration::from_secs(30));
        c.request_with(Request::ReadContainer("banks/user/0".into()), Priority::Background).unwrap();
        let _ = c.poll_at(now);
        assert!(c.in_flight().is_none(), "paused: nothing sent");
        assert_eq!(c.next_deadline(), Some(now + Duration::from_secs(30)));
        let _ = c.poll_at(now + Duration::from_secs(31));
        assert_eq!(c.in_flight(), Some(&Request::ReadContainer("banks/user/0".into())));
        run_until(&mut c, |e| matches!(e, ClientEvent::Reply { .. }));
        c.shutdown();
    }

    /// A message from the unit holds background reads back at once, on the client's own thread
    /// before the editor sees it. A queued read can also be taken back.
    #[test]
    fn a_unit_message_pauses_background_reads_and_a_queued_read_can_be_cancelled() {
        let mock = MockTransport::new();
        script_handshake(&mock);
        let mut c = client(&mock);
        run_until(&mut c, |e| *e == ClientEvent::Ready);
        mock.push_read(device_data_frame(3, br#"["np",3,"system/MODE",2]"#));
        run_until(&mut c, |e| matches!(e, ClientEvent::Notification { .. }));
        let now = Instant::now();
        let preset = Request::ReadContainer("preset".into());
        c.request_with(preset.clone(), Priority::Background).unwrap();
        let _ = c.poll_at(now);
        assert!(c.in_flight().is_none(), "a background read waits after a unit message");
        assert!(c.cancel_queued(&preset));
        assert!(!c.cancel_queued(&preset), "taken out once");
        assert_eq!(c.queued().count(), 0);
        let _ = c.poll_at(now + BACKGROUND_AFTER_NOTIFY + Duration::from_millis(10));
        assert!(c.in_flight().is_none(), "nothing left to send");
        c.shutdown();
    }
}
