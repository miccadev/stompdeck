// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — simulated unit for tests and link benchmarks
// Copyright (C) 2026 Micca Dev
//
// The device side of the link as a transport. It answers requests from a preset tree with the
// real unit's timing, so tests can check latency and throughput without the hardware. It is built
// only for tests and with the `sim` feature.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! A simulated unit, [`SimUnit`], behind the [`Transport`] trait.
//!
//! It behaves like an RP360 XP in these ways.
//! * It acks every host data frame at once, then waits before the first reply byte. The wait is
//!   about 35 ms for a property and 85 ms for a write. A component read takes 35 ms plus 0.19 ms
//!   per reply byte, so about 280 ms for a 1.3 KB preset.
//! * It sends a reply in data frames of at most 494 bytes at about 4.1 KB/s, and starts the next
//!   frame only after the host has acked the previous one.
//! * It never puts a notification inside a reply. A knob turned during a slot read is reported
//!   once the read is finished.
//! * It reads components only at the root, `preset`, `system` and single bank slots. Anything
//!   below a slot and any unknown path gets nack 3.
//!
//! The unit's own edits, such as [`SimUnit::turn`] and [`SimUnit::load`], change the tree and
//! queue the notification the unit sends for them.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::model::{FACTORY_PRESET_COUNT, USER_PRESET_COUNT};
use crate::protocol::iap::{
    Assembled, CMD_HOST_ACK, CMD_HOST_DATA, FrameParser, IapFrame, MessageAssembler, ParseItem,
    device_ack_frame, device_data_frame,
};
use crate::transport::{Result, Transport, TransportError};

/// Timings of the simulated unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SimTiming {
    /// Delay before the first reply byte of `rp`, `sbs` and `rc`.
    pub prop_think: Duration,
    /// Delay before the unit's `ack` of a write.
    pub write_think: Duration,
    /// Extra delay per byte of an `rc` reply.
    pub comp_think_per_byte: Duration,
    /// Wire speed inside a frame from the unit, in bytes per second.
    pub bytes_per_sec: f64,
    /// Wire speed from the host to the unit, in bytes per second. 57 600 baud 8N1 gives 5760.
    pub host_bytes_per_sec: f64,
    /// Data bytes per frame from the unit. A full frame is 505 bytes on the wire.
    pub frame_data: usize,
    /// Delay from the host's ack to the start of the unit's next frame.
    pub turnaround: Duration,
}

impl SimTiming {
    /// Timing of a real RP360 XP with firmware 1.3.0.
    pub fn unit() -> Self {
        Self {
            prop_think: Duration::from_millis(35),
            write_think: Duration::from_millis(85),
            comp_think_per_byte: Duration::from_micros(190),
            bytes_per_sec: 4_100.0,
            host_bytes_per_sec: 5_760.0,
            frame_data: 494,
            turnaround: Duration::from_millis(2),
        }
    }

    /// No delays at all, for functional tests.
    pub fn instant() -> Self {
        Self {
            prop_think: Duration::ZERO,
            write_think: Duration::ZERO,
            comp_think_per_byte: Duration::ZERO,
            bytes_per_sec: f64::INFINITY,
            host_bytes_per_sec: f64::INFINITY,
            frame_data: 494,
            turnaround: Duration::ZERO,
        }
    }
}

/// What the simulated unit saw or did, with the time it happened.
#[derive(Debug, Clone, PartialEq)]
pub enum SimRecord {
    /// A complete request from the host, timed when its last frame arrived.
    Request(Value),
    /// A message from the unit, timed when its last byte was on the wire.
    Sent(Value),
}

struct Job {
    ready_at: Instant,
    message: Vec<u8>,
}

struct Sending {
    frames: VecDeque<Vec<u8>>,
    awaiting: u16,
    message: Vec<u8>,
}

struct State {
    timing: SimTiming,
    tree: Value,
    parser: FrameParser,
    assembler: MessageAssembler,
    /// Bytes on the wire towards the host, each readable from its instant.
    wire: VecDeque<(Instant, u8)>,
    /// When the last queued byte is on the wire.
    wire_free: Instant,
    /// When the last byte the host wrote has arrived at the unit.
    host_free: Instant,
    jobs: Vec<Job>,
    sending: Option<Sending>,
    next_tx: u16,
    seq: i64,
    log: Vec<(Instant, SimRecord)>,
    closed: bool,
    /// The host went away in the middle of a reply. See [`SimUnit::host_lost`].
    host_lost: bool,
    /// Nothing the host writes arrives. See [`SimUnit::deaf`].
    deaf: bool,
}

/// The simulated unit. Clones share one unit, so a test keeps a handle while the comm thread
/// owns the transport.
#[derive(Clone)]
pub struct SimUnit {
    state: Arc<Mutex<State>>,
}

impl SimUnit {
    /// A unit holding `tree` as its root component, with `preset`, `banks`, `system` and so on.
    pub fn new(tree: Value, timing: SimTiming) -> Self {
        let now = Instant::now();
        Self {
            state: Arc::new(Mutex::new(State {
                timing,
                tree,
                parser: FrameParser::new(),
                assembler: MessageAssembler::new(),
                wire: VecDeque::new(),
                wire_free: now,
                host_free: now,
                jobs: Vec::new(),
                sending: None,
                next_tx: 0x0100,
                seq: 0,
                log: Vec::new(),
                closed: false,
                host_lost: false,
                deaf: false,
            })),
        }
    }

    /// A unit whose user and factory banks repeat `presets` over [`USER_PRESET_COUNT`] and
    /// [`FACTORY_PRESET_COUNT`] slots. User slot 0 is in the edit buffer.
    pub fn with_bank(presets: &[Value], timing: SimTiming) -> Self {
        assert!(!presets.is_empty());
        let slots = |prefix: &str, count: u16| -> Value {
            let mut m = Map::new();
            for (n, p) in presets.iter().cycle().take(usize::from(count)).enumerate() {
                let mut p = p.clone();
                if let Some(name) = p.get("name").and_then(Value::as_str) {
                    p["name"] = json!(format!("{prefix}{name} {n}").chars().take(16).collect::<String>());
                }
                m.insert(n.to_string(), p);
            }
            Value::Object(m)
        };
        let user = slots("", USER_PRESET_COUNT);
        let tree = json!({
            "ID": "RP360XP",
            "STATE": 0,
            "VERSION": 0x0103_0000,
            "SUBSCRIBE": 0,
            "preset": user["0"].clone(),
            "banks": {"user": user, "factory": slots("F ", FACTORY_PRESET_COUNT)},
            "system": {
                "LAST PRES": 0, "MASTERVOL": 99, "USB REC": 12, "USB PBKQ": 50,
                "FSWMODE": 0, "MODE": 0,
                "PRESETDIRTY": 0
            }
        });
        Self::new(tree, timing)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// A value in the unit's tree.
    pub fn get(&self, path: &str) -> Option<Value> {
        node(&self.lock().tree, path).cloned()
    }

    /// Everything seen and sent so far.
    pub fn log(&self) -> Vec<(Instant, SimRecord)> {
        self.lock().log.clone()
    }

    /// Requests from the host whose op is `op`, with their arrival times.
    pub fn requests(&self, op: &str) -> Vec<(Instant, Value)> {
        self.lock()
            .log
            .iter()
            .filter_map(|(t, r)| match r {
                SimRecord::Request(v) if v[0] == op => Some((*t, v.clone())),
                _ => None,
            })
            .collect()
    }

    /// Turns a knob or presses a switch on the unit. The value changes and the unit sends `np`.
    pub fn turn(&self, path: &str, value: Value) {
        let mut s = self.lock();
        set(&mut s.tree, path, value.clone());
        s.notify(json!(["np", 0, path, value]));
    }

    /// Chooses a preset on the unit. The slot goes into the edit buffer and the unit sends `cm`.
    pub fn load(&self, bank: &str, slot: u8) {
        let mut s = self.lock();
        let from = format!("banks/{bank}/{slot}");
        if let Some(p) = node(&s.tree, &from).cloned() {
            s.tree["preset"] = p;
        }
        if bank == "user" {
            s.tree["system"]["LAST PRES"] = json!(slot);
        }
        s.notify(json!(["cm", 0, from, "preset"]));
    }

    /// Stores on the unit. The edit buffer goes into user slot `slot` with its modification
    /// counter `FACTMODIFY` one up, and the unit sends `cm preset "banks/user/<slot>"`.
    pub fn store(&self, slot: u8) {
        let mut s = self.lock();
        let to = format!("banks/user/{slot}");
        let mut p = s.tree["preset"].clone();
        let fm = node(&s.tree, &format!("{to}/FACTMODIFY")).and_then(Value::as_i64).unwrap_or(0);
        p["FACTMODIFY"] = json!(fm + 1);
        set(&mut s.tree, &to, p);
        s.notify(json!(["cm", 0, "preset", to]));
    }

    /// Changes a value on the unit without a message, like a store with no host listening or a
    /// setting changed before connecting.
    pub fn set_quietly(&self, path: &str, value: Value) {
        set(&mut self.lock().tree, path, value);
    }

    /// Sends any other message from the unit.
    pub fn send(&self, message: Value) {
        self.lock().notify(message);
    }

    /// Unplugs the unit, so every later read or write fails.
    pub fn unplug(&self) {
        self.lock().closed = true;
    }

    /// The host goes away without a word, as when the cable is pulled or the program killed.
    ///
    /// While the unit still waits for the ack of a frame of the reply it was sending, it link-acks
    /// every new request and drops it. It goes on once that frame is acked. The bytes already on
    /// the wire stay there, because the driver hands them to the next program that opens the port.
    pub fn host_lost(&self) {
        let mut s = self.lock();
        s.host_lost = s.sending.is_some();
    }

    /// The port opens, but the unit takes nothing the host writes and answers nothing. A real
    /// unit does this for the first seconds after its cable is plugged back in.
    pub fn deaf(&self, on: bool) {
        self.lock().deaf = on;
    }

    /// Whether a frame of a reply with more frames to come is on the wire at this moment.
    pub fn mid_reply(&self) -> bool {
        let s = self.lock();
        let now = Instant::now();
        s.sending.as_ref().is_some_and(|x| !x.frames.is_empty()) && s.wire.iter().any(|(t, _)| *t > now)
    }

    /// Whether nothing is in flight or queued and the host has read everything on the wire.
    pub fn idle(&self) -> bool {
        let s = self.lock();
        s.jobs.is_empty() && s.sending.is_none() && s.wire.is_empty()
    }
}

impl State {
    fn notify(&mut self, mut message: Value) {
        self.seq += 1;
        message[1] = json!(self.seq);
        let now = Instant::now();
        self.queue(now, message.to_string().into_bytes());
        self.pump(now);
    }

    /// Queues a message from the unit. Jobs go out in the order they become ready.
    fn queue(&mut self, ready_at: Instant, message: Vec<u8>) {
        let at = self.jobs.partition_point(|j| j.ready_at <= ready_at);
        self.jobs.insert(at, Job { ready_at, message });
    }

    /// Puts bytes on the wire after `start`, at the wire speed.
    fn put(&mut self, start: Instant, bytes: &[u8]) {
        let mut t = start.max(self.wire_free);
        let step = if self.timing.bytes_per_sec.is_finite() {
            Duration::from_secs_f64(1.0 / self.timing.bytes_per_sec)
        } else {
            Duration::ZERO
        };
        for &b in bytes {
            t += step;
            self.wire.push_back((t, b));
        }
        self.wire_free = t;
    }

    /// Starts the next message when the line is free and its delay is over.
    fn pump(&mut self, now: Instant) {
        if self.sending.is_some() {
            return;
        }
        let Some(first) = self.jobs.first() else { return };
        if first.ready_at > now {
            return;
        }
        let job = self.jobs.remove(0);
        let frames: VecDeque<Vec<u8>> =
            job.message.chunks(self.timing.frame_data.max(1)).map(<[u8]>::to_vec).collect();
        self.sending = Some(Sending { frames, awaiting: 0, message: job.message });
        self.next_frame(job.ready_at.max(now));
    }

    fn next_frame(&mut self, start: Instant) {
        let tx = self.next_tx;
        let Some(sending) = &mut self.sending else { return };
        let Some(data) = sending.frames.pop_front() else { return };
        sending.awaiting = tx;
        self.next_tx = self.next_tx.wrapping_add(1);
        self.put(start, &device_data_frame(tx, &data));
    }

    fn on_host_ack(&mut self, txid: u16, now: Instant) {
        let Some(sending) = &self.sending else { return };
        if sending.awaiting != txid {
            return;
        }
        if sending.frames.is_empty() {
            let message = self.sending.take().map(|s| s.message).unwrap_or_default();
            let sent = serde_json::from_slice(&message).unwrap_or(Value::Null);
            self.log.push((self.wire_free, SimRecord::Sent(sent)));
            self.pump(now);
        } else {
            self.next_frame(now + self.timing.turnaround);
        }
    }

    fn on_request(&mut self, req: Value, now: Instant) {
        if self.host_lost {
            if self.sending.is_some() {
                // The unit waits for an ack the lost host never sent, so it drops the request.
                return;
            }
            self.host_lost = false;
        }
        self.log.push((now, SimRecord::Request(req.clone())));
        let op = req[0].as_str().unwrap_or_default().to_owned();
        let id = req[1].clone();
        let path = req[2].as_str().unwrap_or_default().to_owned();
        self.seq += 1;
        let seq = self.seq;
        let t = self.timing;
        let nack = |code: i64| (t.prop_think, json!(["nack", seq, id, code]));
        let (think, reply) = match op.as_str() {
            "rp" => match node(&self.tree, &path) {
                Some(v) if !v.is_object() => (t.prop_think, json!(["rpr", seq, id, v])),
                _ => nack(3),
            },
            "rc" => match component(&self.tree, &path) {
                Some(v) => {
                    let reply = json!(["rcr", seq, id, v]);
                    let n = reply.to_string().len() as u32;
                    (t.prop_think + t.comp_think_per_byte * n, reply)
                }
                None => nack(3),
            },
            "sbs" => {
                self.tree["SUBSCRIBE"] = req[3].clone();
                (t.prop_think, json!(["ack", seq, id]))
            }
            "sp" if node(&self.tree, &path).is_some_and(|v| !v.is_object()) => {
                set(&mut self.tree, &path, req[3].clone());
                (t.write_think, json!(["ack", seq, id]))
            }
            "mc" => {
                let to = req[3].as_str().unwrap_or_default().to_owned();
                match node(&self.tree, &path).cloned() {
                    Some(v) if node(&self.tree, &to).is_some() => {
                        set(&mut self.tree, &to, v);
                        (t.write_think, json!(["ack", seq, id]))
                    }
                    _ => nack(3),
                }
            }
            // `ssc <path> {"<key>": component}` replaces each named component below `path`, such
            // as a whole preset in the edit buffer or a bank slot.
            "ssc"
                if node(&self.tree, &path).is_some_and(Value::is_object)
                    && req[3].as_object().is_some_and(|o| {
                        o.keys().all(|k| node(&self.tree, &format!("{path}/{k}")).is_some())
                    }) =>
            {
                for (k, v) in req[3].as_object().expect("the ssc value is not an object").clone() {
                    set(&mut self.tree, &format!("{path}/{k}"), v);
                }
                (t.write_think, json!(["ack", seq, id]))
            }
            "ssc" | "shc" | "dc" => (t.write_think, json!(["ack", seq, id])),
            _ => nack(3),
        };
        self.queue(now + think, reply.to_string().into_bytes());
        if op == "mc" && req[3] != "preset" {
            // A load the host asks for gets only the ack, with no `cm`. A store is assumed to be
            // reported like a store made on the unit, with `cm preset banks/user/N`.
            let to = req[3].clone();
            self.seq += 1;
            let cm = json!(["cm", self.seq, path, to]);
            self.queue(now + think, cm.to_string().into_bytes());
        }
    }
}

impl Transport for SimUnit {
    fn name(&self) -> &str {
        "SIM"
    }

    fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
        let mut s = self.lock();
        if s.closed {
            return Err(TransportError::Closed);
        }
        if s.deaf {
            return Ok(());
        }
        // The bytes reach the unit at the host's wire speed, and the unit acts on a frame only
        // once all of it is there.
        let t = s.timing.host_bytes_per_sec;
        let wire =
            if t.is_finite() { Duration::from_secs_f64(bytes.len() as f64 / t) } else { Duration::ZERO };
        let now = Instant::now().max(s.host_free) + wire;
        s.host_free = now;
        for item in s.parser.feed(bytes) {
            let ParseItem::Frame { frame: IapFrame::Other { cmd, body }, .. } = item else { continue };
            let txid = u16::from_be_bytes([body[2], body[3]]);
            match cmd {
                CMD_HOST_DATA => {
                    // The frame ack goes out ahead of any reply bytes still to come.
                    let ack = device_ack_frame(txid);
                    s.put(now, &ack);
                    for a in s.assembler.push(&body[6..]) {
                        if let Assembled::Message(m) = a
                            && let Ok(v) = serde_json::from_slice::<Value>(&m)
                        {
                            s.on_request(v, now);
                        }
                    }
                }
                CMD_HOST_ACK => s.on_host_ack(txid, now),
                _ => {}
            }
        }
        s.pump(Instant::now());
        Ok(())
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout: Duration) -> Result<usize> {
        let end = Instant::now() + timeout;
        loop {
            let wait = {
                let mut s = self.lock();
                if s.closed {
                    return Err(TransportError::Closed);
                }
                let now = Instant::now();
                s.pump(now);
                let mut n = 0;
                while n < buf.len() && s.wire.front().is_some_and(|(t, _)| *t <= now) {
                    buf[n] = s.wire.pop_front().map(|(_, b)| b).unwrap_or_default();
                    n += 1;
                }
                if n > 0 {
                    return Ok(n);
                }
                if now >= end {
                    return Ok(0);
                }
                let next = s.wire.front().map(|(t, _)| *t).or_else(|| s.jobs.first().map(|j| j.ready_at));
                next.unwrap_or(end).min(end).saturating_duration_since(now)
            };
            std::thread::sleep(wait.clamp(Duration::from_micros(200), Duration::from_millis(1)));
        }
    }
}

fn node<'a>(tree: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('/').filter(|s| !s.is_empty()).try_fold(tree, |v, k| v.get(k))
}

fn set(tree: &mut Value, path: &str, value: Value) {
    let mut v = tree;
    for k in path.split('/').filter(|s| !s.is_empty()) {
        if !v.is_object() {
            return;
        }
        v = &mut v[k];
    }
    *v = value;
}

/// The value of an `rc` reply, `{"<last segment>": component}`. The root reply holds only the
/// root's own properties.
fn component(tree: &Value, path: &str) -> Option<Value> {
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let readable = match segs.as_slice() {
        [] | ["preset"] | ["system"] => true,
        ["banks", "user", n] => n.parse::<u16>().is_ok_and(|n| n < USER_PRESET_COUNT),
        ["banks", "factory", n] => n.parse::<u16>().is_ok_and(|n| n < FACTORY_PRESET_COUNT),
        _ => false,
    };
    let v = node(tree, path).filter(|v| readable && v.is_object())?;
    if segs.is_empty() {
        let props: Map<String, Value> = v
            .as_object()?
            .iter()
            .filter(|(_, v)| !v.is_object())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        return Some(json!({"": props}));
    }
    Some(json!({ *segs.last()?: v }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::{ClientConfig, ClientEvent, DeviceClient};
    use crate::protocol::{IapCodec, Request};
    use crate::test_util::poll_until;

    fn preset(name: &str) -> Value {
        json!({"name": name, "PRS LEVL": 80, "FACTMODIFY": 0, "fxc": {
            "0": {"ENABLE": 1, "fx": {"name": "dist.SCREAMER", "DRIVE": "x".repeat(900)}}}, "ctrls": {}})
    }

    fn client(sim: &SimUnit, writes: bool) -> DeviceClient {
        let s = sim.clone();
        let config = ClientConfig { writes, ..Default::default() };
        let mut c = DeviceClient::spawn(move || Ok(Box::new(s)), Box::new(IapCodec::new()), config);
        c.wait_ready(Duration::from_secs(5), |_| {}).unwrap();
        c
    }

    /// The next reply. A refusal gives no value.
    fn reply(c: &mut DeviceClient) -> (Request, Option<Value>, Duration) {
        let is_reply = |e: &ClientEvent| matches!(e, ClientEvent::Reply { .. } | ClientEvent::Nack { .. });
        match poll_until(Duration::from_secs(10), || c.poll(), is_reply).expect("no reply").pop() {
            Some(ClientEvent::Reply { request, value, took, .. }) => (request, value, took),
            Some(ClientEvent::Nack { request, .. }) => (request, None, Duration::ZERO),
            other => unreachable!("{other:?}"),
        }
    }

    /// The next event that `f` accepts, within `max`.
    fn next_event(
        c: &mut DeviceClient,
        max: Duration,
        f: impl FnMut(&ClientEvent) -> bool,
    ) -> Option<ClientEvent> {
        poll_until(max, || c.poll(), f).ok().and_then(|mut all| all.pop())
    }

    #[test]
    fn answers_reads_and_writes_like_the_unit() {
        let sim = SimUnit::with_bank(&[preset("Clean"), preset("Lead")], SimTiming::instant());
        let mut c = client(&sim, true);
        c.request(Request::ReadPath("banks/user/1/name".into())).unwrap();
        assert_eq!(reply(&mut c).1, Some(json!("Lead 1")));
        c.request(Request::ReadContainer("banks/user/1/fxc".into())).unwrap();
        assert_eq!(reply(&mut c).1, None, "below a slot: refused");
        c.request(Request::ReadContainer("banks/user/2".into())).unwrap();
        let (_, v, _) = reply(&mut c);
        assert_eq!(v.unwrap()["2"]["name"], "Clean 2");
        c.request(Request::SetProp { path: "preset/fxc/0/ENABLE".into(), value: json!(0) }).unwrap();
        reply(&mut c);
        assert_eq!(sim.get("preset/fxc/0/ENABLE"), Some(json!(0)));
        assert_eq!(sim.requests("sp").len(), 1);
        c.shutdown();
    }

    /// A slot read takes as long as on the unit, and a knob turned meanwhile is sent after the
    /// reply, never inside it.
    #[test]
    fn real_timings_and_no_notification_inside_a_reply() {
        let sim = SimUnit::with_bank(&[preset("Clean")], SimTiming::unit());
        let mut c = client(&sim, false);
        let asked = Instant::now();
        c.request(Request::ReadContainer("banks/user/3".into())).unwrap();
        // After the think time the reply frames are on the wire.
        std::thread::sleep(Duration::from_millis(330));
        sim.turn("preset/fxc/0/fx/DRIVE", json!(5));
        let (mut replied, mut notified) = (None, None);
        let _ = poll_until(
            Duration::from_secs(10),
            || c.poll(),
            |e| {
                match e {
                    ClientEvent::Reply { took, .. } => replied = Some((Instant::now(), *took)),
                    ClientEvent::Notification { .. } => notified = Some(Instant::now()),
                    _ => {}
                }
                replied.is_some() && notified.is_some()
            },
        );
        let ((reply_at, took), np_at) = (replied.expect("reply"), notified.expect("np"));
        // About 0.5 s on the unit. The upper bound only leaves room for a busy test machine.
        assert!((450..3000).contains(&took.as_millis()), "slot read {took:?}");
        assert!(np_at >= reply_at, "the knob is reported after the reply");
        assert!(asked.elapsed() < Duration::from_secs(5));
        c.shutdown();
    }

    /// A value the unit changes without a message is read while the link is idle. An event and a
    /// wake-up come only when it changed, and requests go first. A pause or a value that cannot
    /// be read stops the reads.
    #[test]
    fn a_watched_value_is_reported_only_when_it_changes() {
        use crate::client::{WATCH_SLOW, WatchItem};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let timing = SimTiming { prop_think: Duration::from_millis(10), ..SimTiming::instant() };
        let sim = SimUnit::with_bank(&[preset("Clean")], timing);
        let wakes = Arc::new(AtomicUsize::new(0));
        let (s, w) = (sim.clone(), wakes.clone());
        let config = ClientConfig {
            notifier: Some(Arc::new(move || {
                w.fetch_add(1, Ordering::Relaxed);
            })),
            ..Default::default()
        };
        let mut c = DeviceClient::spawn(move || Ok(Box::new(s)), Box::new(IapCodec::new()), config);
        c.wait_ready(Duration::from_secs(5), |_| {}).unwrap();
        let path = "preset/fxc/0/ENABLE";
        let watched = |c: &mut DeviceClient, max: Duration| -> Option<(String, Value)> {
            match next_event(c, max, |e| matches!(e, ClientEvent::Watched { .. }))? {
                ClientEvent::Watched { path, value } => Some((path, value)),
                _ => None,
            }
        };
        c.set_watch(vec![WatchItem { path: path.into(), every: None }]);
        assert_eq!(
            watched(&mut c, Duration::from_secs(2)),
            Some((path.into(), json!(1))),
            "the first read reports"
        );

        // While the value stays put, reads go on with no event, wake-up or pending request.
        std::thread::sleep(Duration::from_millis(50));
        let _ = c.poll();
        let (reads, woken) = (c.watch_reads(), wakes.load(Ordering::Relaxed));
        std::thread::sleep(WATCH_SLOW * 6);
        assert!(c.watch_reads() >= reads + 2, "{} reads", c.watch_reads() - reads);
        assert_eq!(c.poll(), Vec::new(), "no events for reads without news");
        assert_eq!(wakes.load(Ordering::Relaxed), woken, "nobody woken");
        assert_eq!((c.pending(), c.in_flight()), (0, None));

        // A change on the unit without a message is reported.
        sim.set_quietly(path, json!(0));
        assert_eq!(watched(&mut c, Duration::from_secs(2)), Some((path.into(), json!(0))));

        // A request is answered as ever while the watch runs.
        c.request(Request::ReadPath("banks/user/1/name".into())).unwrap();
        assert_eq!(reply(&mut c).1, Some(json!("Clean 1")));

        // While paused, no read starts.
        c.pause_watch(Instant::now() + Duration::from_millis(1500));
        std::thread::sleep(Duration::from_millis(100));
        let reads = c.watch_reads();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(c.watch_reads(), reads, "paused");

        // A message from the unit holds the reads back for a moment.
        std::thread::sleep(Duration::from_millis(1200));
        sim.turn("preset/PRS LEVL", json!(50));
        let got =
            next_event(&mut c, Duration::from_secs(5), |e| matches!(e, ClientEvent::Notification { .. }));
        assert!(got.is_some(), "the notification arrives");

        // A value the unit refuses gives one failure, then a rest.
        c.set_watch(vec![WatchItem { path: "preset/fxc/9/ENABLE".into(), every: None }]);
        let failed =
            next_event(&mut c, Duration::from_secs(5), |e| matches!(e, ClientEvent::WatchFailed { .. }));
        assert!(
            matches!(failed, Some(ClientEvent::WatchFailed { ref path, .. }) if path == "preset/fxc/9/ENABLE"),
            "{failed:?}"
        );
        let reads = c.watch_reads();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(c.watch_reads(), reads, "resting after a failure");
        c.shutdown_graceful(Duration::from_secs(2));
    }
}
