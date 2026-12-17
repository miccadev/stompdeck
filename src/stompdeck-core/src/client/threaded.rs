// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — threaded device client
// Copyright (C) 2026 Micca Dev
//
// Runs the device client's state machine on a thread of its own, so the next request goes out
// the moment the previous reply is complete whatever the UI is doing. The caller takes the
// events from a channel and is told when there are new ones.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU16;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::link_state::save_link_state;
use super::{ClientConfig, ClientCore, ClientEvent, Handshake, Priority, WatchItem};
use crate::comm::Notifier;
use crate::protocol::{FrameCodec, ProtocolError, Request};
use crate::transport::{self, Transport};

enum Wake {
    Poke,
    Stop,
}

/// Longest the client thread sleeps when nothing is scheduled.
const IDLE_WAIT: Duration = Duration::from_millis(500);
/// `link_state` is written at most this often.
const LINK_STATE_EVERY: Duration = Duration::from_secs(1);

/// Runs a [`ClientCore`] on a thread of its own, so the next request goes out the moment the
/// previous reply is complete. Events wait in a channel for [`Self::poll`], and
/// [`ClientConfig::notifier`] says when there are new ones.
pub struct DeviceClient {
    /// `None` only after [`Self::into_core`] has taken it out, which consumes the client.
    core: Arc<Mutex<Option<ClientCore>>>,
    events: Receiver<ClientEvent>,
    wake: Sender<Wake>,
    worker: Option<JoinHandle<()>>,
    link_state: Option<PathBuf>,
}

fn lock(core: &Mutex<Option<ClientCore>>) -> MutexGuard<'_, Option<ClientCore>> {
    core.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The locked state machine of a live [`DeviceClient`].
struct CoreGuard<'a>(MutexGuard<'a, Option<ClientCore>>);

/// The core is taken out only by [`DeviceClient::into_core`], which consumes the client.
const CORE_TAKEN: &str = "the client core was used after it was taken out";

impl Deref for CoreGuard<'_> {
    type Target = ClientCore;
    fn deref(&self) -> &ClientCore {
        self.0.as_ref().expect(CORE_TAKEN)
    }
}

impl DerefMut for CoreGuard<'_> {
    fn deref_mut(&mut self) -> &mut ClientCore {
        self.0.as_mut().expect(CORE_TAKEN)
    }
}

impl DeviceClient {
    /// Starts the comm thread, which calls `open`, and the client thread. The handshake begins
    /// once the transport is open.
    pub fn spawn<F>(open: F, codec: Box<dyn FrameCodec>, mut config: ClientConfig) -> Self
    where
        F: FnOnce() -> transport::Result<Box<dyn Transport>> + Send + 'static,
    {
        let (wake_tx, wake_rx) = mpsc::channel();
        let poke = wake_tx.clone();
        // The comm thread only wakes the client thread. The caller's notifier runs once the
        // client has turned the comm events into client events.
        config.comm.notifier = Some(Arc::new(move || {
            let _ = poke.send(Wake::Poke);
        }));
        let notifier = config.notifier.take();
        let link_state = config.link_state.take();
        let core = Arc::new(Mutex::new(Some(ClientCore::spawn(open, codec, config))));
        let (evt_tx, events) = mpsc::channel();
        let shared = core.clone();
        let state_file = link_state.clone();
        let worker = thread::Builder::new()
            .name("stompdeck-client".into())
            .spawn(move || run_client(&shared, &wake_rx, &evt_tx, notifier.as_ref(), state_file.as_deref()))
            .expect("spawn client thread");
        Self { core, events, wake: wake_tx, worker: Some(worker), link_state }
    }

    /// Like [`spawn`](Self::spawn), on a serial port and with a frame txid counter starting at
    /// `start_txid`. Pass a non-zero value that differs between runs, because the unit drops a
    /// frame whose txid repeats one from the previous connection.
    pub fn spawn_serial(port: &str, start_txid: u16, config: ClientConfig) -> Self {
        let name = port.to_owned();
        let open = move || -> transport::Result<Box<dyn Transport>> {
            Ok(Box::new(transport::SerialTransport::open(&name)?))
        };
        let counter = Arc::new(AtomicU16::new(start_txid));
        Self::spawn(open, Box::new(crate::protocol::IapCodec::with_counter(counter)), config)
    }

    fn core(&self) -> CoreGuard<'_> {
        CoreGuard(lock(&self.core))
    }

    fn poke(&self) {
        let _ = self.wake.send(Wake::Poke);
    }

    /// Blocks until the handshake completes, polling every 5 ms. Events seen meanwhile go to
    /// `on_event`. Fails if the handshake fails or `timeout` passes first.
    pub fn wait_ready(
        &mut self,
        timeout: Duration,
        mut on_event: impl FnMut(&ClientEvent),
    ) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            for ev in self.poll() {
                on_event(&ev);
                match ev {
                    ClientEvent::HandshakeFailed(e) => return Err(format!("handshake failed: {e}")),
                    ClientEvent::Ready => return Ok(()),
                    _ => {}
                }
            }
            if Instant::now() >= deadline {
                return Err("handshake timeout".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Where the connection stands.
    pub fn handshake(&self) -> Handshake {
        self.core().handshake().clone()
    }

    /// True once the handshake is done and the caller's requests go out.
    pub fn is_ready(&self) -> bool {
        self.core().is_ready()
    }

    /// Requests queued or in flight.
    pub fn pending(&self) -> usize {
        self.core().pending()
    }

    /// The next JSON request id. Keep it to continue the sequence after a reconnect.
    pub fn next_request_id(&self) -> u32 {
        self.core().next_request_id()
    }

    /// The request on the wire, if any.
    pub fn in_flight(&self) -> Option<Request> {
        self.core().in_flight().cloned()
    }

    /// See [`ClientCore::request`].
    pub fn request(&mut self, req: Request) -> Result<(), ProtocolError> {
        self.core().request(req)?;
        self.poke();
        Ok(())
    }

    /// See [`ClientCore::request_with`].
    pub fn request_with(&mut self, req: Request, priority: Priority) -> Result<(), ProtocolError> {
        self.core().request_with(req, priority)?;
        self.poke();
        Ok(())
    }

    /// Requests not yet sent, in send order.
    pub fn queued(&self) -> Vec<Request> {
        self.core().queued().cloned().collect()
    }

    /// See [`ClientCore::background_queued`].
    pub fn background_queued(&self) -> usize {
        self.core().background_queued()
    }

    /// See [`ClientCore::pause_background`].
    pub fn pause_background(&mut self, until: Instant) {
        self.core().pause_background(until);
        self.poke();
    }

    /// See [`ClientCore::set_watch`].
    pub fn set_watch(&mut self, items: Vec<WatchItem>) {
        self.core().set_watch(items);
        self.poke();
    }

    /// See [`ClientCore::pause_watch`].
    pub fn pause_watch(&mut self, until: Instant) {
        self.core().pause_watch(until);
        self.poke();
    }

    /// See [`ClientCore::watch_reads`].
    pub fn watch_reads(&self) -> u64 {
        self.core().watch_reads()
    }

    /// See [`ClientCore::clear_queue`].
    pub fn clear_queue(&mut self) -> Vec<Request> {
        self.core().clear_queue()
    }

    /// See [`ClientCore::cancel_queued`].
    pub fn cancel_queued(&mut self, req: &Request) -> bool {
        self.core().cancel_queued(req)
    }

    /// Takes the events since the last call without blocking.
    pub fn poll(&mut self) -> Vec<ClientEvent> {
        self.events.try_iter().collect()
    }

    /// Stops the client thread and hands back the state machine.
    fn into_core(mut self) -> Option<ClientCore> {
        self.stop_worker();
        lock(&self.core).take()
    }

    fn stop_worker(&mut self) {
        let _ = self.wake.send(Wake::Stop);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }

    /// See [`ClientCore::shutdown_graceful`]. Also writes the link state one last time.
    pub fn shutdown_graceful(self, max: Duration) -> u32 {
        let link_state = self.link_state.clone();
        let Some(core) = self.into_core() else { return 0 };
        let (id, acked) = core.close_graceful(max);
        if let (Some(path), Some(t)) = (link_state, acked) {
            save_link_state(&path, t);
        }
        id
    }

    /// Stops at once. Queued requests are dropped and a reply in progress is cut off.
    pub fn shutdown(self) -> u32 {
        self.into_core().map_or(0, ClientCore::shutdown)
    }
}

impl Drop for DeviceClient {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

fn run_client(
    core: &Mutex<Option<ClientCore>>,
    wake: &Receiver<Wake>,
    events: &Sender<ClientEvent>,
    notifier: Option<&Notifier>,
    link_state: Option<&Path>,
) {
    let mut saved: Option<u16> = None;
    let mut saved_at: Option<Instant> = None;
    loop {
        let now = Instant::now();
        let deadline = lock(core).as_ref().and_then(ClientCore::next_deadline);
        let wait = deadline.map_or(IDLE_WAIT, |d| d.saturating_duration_since(now)).min(IDLE_WAIT);
        let mut stop = match wake.recv_timeout(wait) {
            Ok(Wake::Stop) | Err(RecvTimeoutError::Disconnected) => true,
            Ok(Wake::Poke) | Err(RecvTimeoutError::Timeout) => false,
        };
        for w in wake.try_iter() {
            stop |= matches!(w, Wake::Stop);
        }
        if stop {
            break;
        }
        let (out, acked) = {
            let mut guard = lock(core);
            let Some(c) = guard.as_mut() else { return };
            (c.poll(), c.last_acked())
        };
        if let Some(path) = link_state
            && let Some(last) = acked
            && acked != saved
            && saved_at.is_none_or(|t| t.elapsed() >= LINK_STATE_EVERY)
        {
            save_link_state(path, last);
            saved = acked;
            saved_at = Some(Instant::now());
        }
        if !out.is_empty() {
            for e in out {
                if events.send(e).is_err() {
                    return;
                }
            }
            if let Some(n) = notifier {
                n();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::load_link_state;
    use super::super::test_util::{exchange, script_handshake};
    use super::*;
    use crate::protocol::IapCodec;
    use crate::protocol::iap::{device_ack_frame, device_data_frame, host_ack_frame, host_data_frame};
    use crate::transport::MockTransport;
    use serde_json::Value;

    #[test]
    fn threaded_client_runs_without_the_caller() {
        let mock = MockTransport::new();
        script_handshake(&mock);
        exchange(&mock, 3, r#"["rp",3,"banks/user/0/name"]"#, 3, r#"["rpr",3,3,"Fixture A"]"#);
        exchange(&mock, 4, r#"["rp",4,"banks/user/1/name"]"#, 4, r#"["rpr",4,4,"Fixture B"]"#);
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let w = wakes.clone();
        let config = ClientConfig {
            notifier: Some(Arc::new(move || {
                w.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            })),
            ..Default::default()
        };
        let m = mock.clone();
        let mut c = DeviceClient::spawn(move || Ok(Box::new(m)), Box::new(IapCodec::new()), config);
        c.request(Request::ReadPath("banks/user/0/name".into())).unwrap();
        c.request(Request::ReadPath("banks/user/1/name".into())).unwrap();
        // Nobody polls, so the client thread runs the handshake and both reads on its own.
        let end = Instant::now() + Duration::from_secs(5);
        while c.pending() > 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(c.pending(), 0);
        let evs = c.poll();
        let names: Vec<&Value> = evs
            .iter()
            .filter_map(|e| if let ClientEvent::Reply { value: Some(v), .. } = e { Some(v) } else { None })
            .filter(|v| v.is_string())
            .collect();
        assert_eq!(names, vec!["Fixture A", "Fixture B"]);
        assert!(wakes.load(std::sync::atomic::Ordering::Relaxed) >= 1);
        c.shutdown();
    }

    #[test]
    fn graceful_close_finishes_the_reply_then_unsubscribes() {
        let mock = MockTransport::new();
        script_handshake(&mock);
        // A preset read is in flight when the app closes. Its frames are acked before `sbs "",0`.
        let reply = format!(r#"["rcr",3,3,{{"preset":{{"name":"{}","fxc":{{}}}}}}]"#, "x".repeat(400));
        let (a, b) = reply.as_bytes().split_at(240);
        mock.expect(
            host_data_frame(3, br#"["rc",3,"preset"]"#),
            vec![device_ack_frame(3), device_data_frame(3, a)],
        );
        mock.expect(host_ack_frame(3), vec![device_data_frame(4, b)]);
        exchange(&mock, 4, r#"["sbs",4,"",0]"#, 5, r#"["ack",5,4]"#);
        let dir = std::env::temp_dir().join(format!("stompdeck-link-state-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let state = dir.join("link-state.json");
        let m = mock.clone();
        let config = ClientConfig { link_state: Some(state.clone()), ..Default::default() };
        let mut c = DeviceClient::spawn(move || Ok(Box::new(m)), Box::new(IapCodec::new()), config);
        c.wait_ready(Duration::from_secs(5), |_| {}).unwrap();
        c.request(Request::ReadContainer("preset".into())).unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while c.in_flight().is_none() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(c.shutdown_graceful(Duration::from_secs(3)), 5);
        let w = mock.writes();
        let unsub = host_data_frame(4, br#"["sbs",4,"",0]"#);
        let pos = |f: &Vec<u8>| w.iter().position(|x| x == f);
        assert!(pos(&host_ack_frame(4)).unwrap() < pos(&unsub).unwrap(), "reply finished first: {w:02X?}");
        assert!(w.contains(&host_ack_frame(5)), "the unsubscribe reply is acked too");
        assert_eq!(load_link_state(&state), Some(5));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
