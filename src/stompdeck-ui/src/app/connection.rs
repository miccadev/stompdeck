// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — finding and connecting to the unit
// Copyright (C) 2026 Micca Dev
//
// Looks for the unit by its USB ids and connects to it. Also handles every way a connection
// ends, from a failed connect to a lost link that reconnects by itself.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use stompdeck_core::client::{ClientConfig, DeviceClient, Handshake, Priority, load_link_state};
use stompdeck_core::comm::CommConfig;
use stompdeck_core::protocol::{IapCodec, Request};
use stompdeck_core::transport::{self, MockTransport, PortCandidate, SerialTransport, Transport};

use super::link::edit_buffer_read;
#[cfg(not(test))]
use super::settings::link_state_path;
use super::{Action, Dialog, Dir, EditorApp, SlotState, ToastKind};
use crate::doc::Source;
use crate::globals::{GlobalId, Globals};

/// Port name for `--connect MOCK`, a mock with no unit behind it for trying the editor without
/// hardware.
pub const MOCK_PORT: &str = "MOCK";

/// A transport that fails once its switch is set, as if the cable were pulled mid-read.
#[cfg(test)]
struct CutTransport {
    inner: Box<dyn Transport>,
    cut: Arc<AtomicBool>,
}

#[cfg(test)]
impl CutTransport {
    /// Wraps `inner` so that it fails once `cut` is set. Without a switch, `inner` is returned
    /// as it is.
    fn wrap(inner: Box<dyn Transport>, cut: Option<Arc<AtomicBool>>) -> Box<dyn Transport> {
        match cut {
            Some(cut) => Box::new(CutTransport { inner, cut }),
            None => inner,
        }
    }
}

#[cfg(test)]
impl Transport for CutTransport {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn write_all(&mut self, bytes: &[u8]) -> transport::Result<()> {
        if self.cut.load(Ordering::Relaxed) {
            return Err(transport::TransportError::Closed);
        }
        self.inner.write_all(bytes)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout: Duration) -> transport::Result<usize> {
        if self.cut.load(Ordering::Relaxed) {
            return Err(transport::TransportError::Closed);
        }
        self.inner.read_timeout(buf, timeout)
    }
}

/// Title of the toast shown when the unit stops answering while another dialog is open.
pub(super) const CONNECTION_LOST: &str = "Connection lost";

/// Seconds between two looks for the unit.
const SCAN_EVERY_S: f64 = 2.0;

/// Seconds between two quiet tries after Continue offline from an error.
const QUIET_RETRY_S: f64 = 5.0;

/// Pause before the next try when a handshake fails while reconnecting after a lost link.
pub(super) const RECOVER_RETRY_S: f64 = 0.5;

#[cfg(test)]
thread_local! {
    /// The simulated unit that `connect()` opens instead of a port in tests and benchmarks.
    pub(crate) static TEST_UNIT: std::cell::RefCell<Option<stompdeck_core::sim::SimUnit>> =
        const { std::cell::RefCell::new(None) };
}

impl EditorApp {
    /// The unit is connected and the handshake is done, or a screenshot shows a unit.
    pub fn is_ready(&self) -> bool {
        self.preview().unit || self.client.as_ref().is_some_and(DeviceClient::is_ready)
    }

    /// The handshake state while a port is open.
    pub fn handshake(&self) -> Option<Handshake> {
        if self.preview().unit {
            return Some(Handshake::Ready);
        }
        self.client.as_ref().map(DeviceClient::handshake)
    }

    /// Starts looking for the unit and connects when it is found. Only the real app calls this.
    pub fn start_auto_connect(&mut self) {
        self.auto_connect_allowed = true;
        self.auto_connect_on = self.connect_at_start;
        self.next_scan_at = 0.0;
        if !self.connect_at_start {
            self.log(Dir::Info, "connect at start is off: starting offline");
        }
    }

    /// Connect, Retry and Reconnect forget the last error and look for the unit at once.
    pub(crate) fn retry_connect(&mut self) {
        if self.client.is_some() && !self.is_ready() {
            self.disconnect();
        }
        self.link_error = None;
        self.not_ready = None;
        self.conn_lost = false;
        self.retry_quietly = false;
        self.last_comm_error = None;
        self.auto_connect_on = self.auto_connect_allowed;
        self.next_scan_at = 0.0;
        if self.mock_connect {
            self.connect(MOCK_PORT.into());
        }
    }

    /// "Continue offline" on the splash opens the app with what it has. It keeps looking for the
    /// unit, quietly every few seconds after an error.
    pub(crate) fn continue_offline(&mut self) {
        if self.link_error.take().is_some() || self.not_ready.take().is_some() {
            self.retry_quietly = true;
            if self.client.as_ref().is_some_and(|c| !c.is_ready()) {
                self.close_client();
            }
            self.next_scan_at = self.now() + QUIET_RETRY_S;
        }
        self.auto_connect_on = self.auto_connect_allowed;
    }

    /// Looks for the unit every [`SCAN_EVERY_S`] while auto-connect is on and nothing is
    /// connected. Called every frame.
    pub(super) fn auto_connect_tick(&mut self) {
        if !self.auto_connect_allowed
            || !self.auto_connect_on
            || self.client.is_some()
            || self.link_error.is_some()
            || self.scanning()
        {
            return;
        }
        let now = self.now();
        if now >= self.next_scan_at {
            self.next_scan_at = now + if self.retry_quietly { QUIET_RETRY_S } else { SCAN_EVERY_S };
            self.start_scan();
        } else {
            self.ctx.request_repaint_after(Duration::from_secs_f64(self.next_scan_at - now));
        }
    }

    /// Title and help text for a connection that ended before it was ready. `None` means the
    /// unit went away between the scan and the open, so the app keeps looking.
    fn connect_failure(&self) -> Option<(String, String)> {
        let e = self.last_comm_error.as_deref().unwrap_or_default();
        if e.contains("Win32 error 2)") || e.contains("Win32 error 3)") {
            return None;
        }
        if e.contains("Win32 error 5)") {
            return Some((
                "The unit is in use by another program".into(),
                "Close other programs using the unit, then Retry.".into(),
            ));
        }
        if e.starts_with("open failed") {
            return Some((
                "The unit's USB connection could not be opened".into(),
                "Unplug the unit, plug it in again, then Retry.".into(),
            ));
        }
        Some(("The unit did not answer".into(), "Switch the unit off and on again, then Retry.".into()))
    }

    fn start_scan(&mut self) {
        let (tx, rx) = mpsc::channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(transport::enumerate_ports().map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
        self.scan_rx = Some(rx);
    }

    /// A port scan is running.
    pub(super) fn scanning(&self) -> bool {
        self.scan_rx.is_some()
    }

    /// Clears the "Connection lost" notices after a handshake and starts the first reads. The
    /// unit ID, device globals and current preset come first, then the banks.
    pub(super) fn on_ready(&mut self) {
        self.was_ready = true;
        self.recovering = false;
        self.retry_quietly = false;
        self.last_comm_error = None;
        // The unit is back, so the "Connection lost" dialog and toast go away. `connect()` has
        // already cleared `conn_lost`, so check what is on screen instead.
        let lost_dialog = matches!(self.dialog, Some(Dialog::ConnectionLost));
        if lost_dialog {
            self.dialog = None;
        }
        let toasts = self.toasts.len();
        self.toasts.retain(|t| t.title != CONNECTION_LOST);
        if std::mem::take(&mut self.conn_lost) || lost_dialog || toasts != self.toasts.len() {
            self.log(Dir::Info, "the unit is back: reconnected");
        }
        self.log(Dir::Info, "handshake complete, reading the unit ID, the current preset and the user bank");
        // The model for the status pill and About comes from the root container, as the unit
        // nacks `rp ID`. If the read fails, the model stays unknown.
        self.request(Request::ReadContainer(String::new()));
        // A failed read of a device global only leaves a dash in its place.
        for id in GlobalId::ALL {
            self.request(Request::ReadPath(id.path().into()));
        }
        self.request(Request::ReadPath("system/LAST PRES".into()));
        // The edit buffer goes ahead of reads the user is not waiting for.
        self.request_at(edit_buffer_read(), Priority::Interactive);
        // The banks wait for the root reply, as the saved copies are kept per model.
    }

    /// Tries again shortly if the handshake failed while reconnecting, else shows why it failed.
    pub(super) fn on_handshake_failed(&mut self, why: String) {
        self.log(Dir::Error, format!("handshake failed: {why}"));
        if self.recovering {
            // The unit may not answer yet right after the cable is back. Close the port and try
            // again, leaving the "Connection lost" dialog up until it works.
            self.log(Dir::Info, "the unit is not answering yet: trying again");
            self.close_client();
            self.port = None;
            self.conn_lost = true;
            self.next_scan_at = self.now() + RECOVER_RETRY_S;
        } else if self.port.as_deref() != Some(MOCK_PORT) {
            self.not_ready = Some(why);
        }
    }

    /// Connects to the unit at `port`, found by its USB ids or named with `--connect PORT`.
    pub(super) fn connect(&mut self, port: String) {
        self.disconnect();
        self.mock_connect = port == MOCK_PORT;
        self.was_ready = false;
        self.edit_buffer_shown = false;
        self.edit_buffer_retried = false;
        self.offline = false;
        self.conn_lost = false;
        self.not_ready = None;
        let ctx = self.ctx.clone();
        let comm = CommConfig { raw: Some(self.console.raw_tap.clone()), ..Default::default() };
        // The client thread saves the last acked frame at most once a second and on close.
        // Tests use a file of their own.
        #[cfg(not(test))]
        let link_state = Some(link_state_path());
        #[cfg(test)]
        let link_state = self.hooks.link_state.clone();
        #[cfg(test)]
        let (wakes, cut, wake_times) =
            (self.hooks.wakes.clone(), self.hooks.cut.clone(), self.hooks.wake_times.clone());
        let config = ClientConfig {
            comm,
            // The editor can always write while connected, except in read-only test runs.
            #[cfg(not(test))]
            writes: true,
            #[cfg(test)]
            writes: !self.hooks.read_only,
            start_request_id: self.next_request_id,
            resume_ack: link_state.as_deref().and_then(load_link_state),
            link_state,
            notifier: Some(Arc::new(move || {
                #[cfg(test)]
                {
                    wakes.fetch_add(1, Ordering::Relaxed);
                    if let Some(tx) = &wake_times {
                        let _ = tx.send(std::time::Instant::now());
                    }
                }
                ctx.request_repaint()
            })),
        };
        let name = port.clone();
        #[cfg(test)]
        let sim = TEST_UNIT.with(|u| u.borrow().clone());
        let open = move || -> transport::Result<Box<dyn Transport>> {
            #[cfg(test)]
            if let Some(sim) = &sim {
                return Ok(CutTransport::wrap(Box::new(sim.clone()), cut));
            }
            if name == MOCK_PORT {
                return Ok(Box::new(MockTransport::new()));
            }
            let port: Box<dyn Transport> = Box::new(SerialTransport::open(&name)?);
            #[cfg(test)]
            let port = CutTransport::wrap(port, cut);
            Ok(port)
        };
        self.log(Dir::Info, format!("connecting to {port} @ {} 8N1", transport::BAUD_RATE));
        let codec = Box::new(IapCodec::with_counter(self.txid.clone()));
        self.client = Some(DeviceClient::spawn(open, codec, config));
        self.port = Some(port);
        self.firmware = None;
        self.unit_id = None;
    }

    /// Hands the client to a background thread to close, and carries its request ids on to the
    /// next connection. Returns whether there was a client.
    pub(super) fn close_client(&mut self) -> bool {
        let Some(c) = self.client.take() else { return false };
        self.next_request_id = c.next_request_id();
        shutdown_in_background(c);
        true
    }

    /// Forgets what was known about the unit that was connected.
    fn forget_unit_state(&mut self) {
        if let Some(synced) = &self.synced {
            self.doc_mirrors_unit =
                self.doc.as_ref().is_some_and(|d| d.source == Source::EditBuffer && d.buf == *synced);
        }
        self.synced = None;
        self.reread = None;
        self.reread_next = None;
        self.writes_after_reread = false;
        self.gesture = None;
        self.deferred.clear();
        self.pedal_watch = Default::default();
        self.pedal_moved = None;
        self.safety.forget();
        self.store_pending = None;
        self.unit_busy = false;
        self.unit_held = false;
        self.held_reads.clear();
        self.globals = Globals::default();
        self.reread_due = None;
        self.missing_paths.clear();
        self.missing_checking.clear();
        self.unit_only.clear();
        // The library keeps what it knows, but none of it is confirmed any more.
        for s in &mut self.lib.user {
            s.requested = false;
            s.checking = false;
            s.fresh = false;
        }
        for s in &mut self.lib.factory {
            s.requested = false;
        }
        self.lib.factory_requested = false;
        self.lib.reading_all = false;
        self.bank_sync_started = false;
        self.bank_check_due = false;
        self.open_after_read = None;
        self.save_user_cache(false);
    }

    /// Closes the link at the user's request, from Disconnect, Work offline or a new Connect.
    pub(super) fn disconnect(&mut self) {
        if self.close_client() {
            self.log(Dir::Info, "disconnected");
        }
        self.port = None;
        self.end_unit_session("disconnected");
    }

    /// Forgets the unit's state once the link is gone and stops any backup or restore.
    fn end_unit_session(&mut self, why: &str) {
        self.forget_unit_state();
        if self.backup.take().is_some() {
            self.log(Dir::Warn, format!("backup aborted ({why})"));
        }
        self.abort_restore(why);
    }

    /// Picks up port scan results and client events, and notices a link that has gone. Called
    /// once per frame.
    pub(super) fn poll_background(&mut self) {
        if let Some(rx) = &self.scan_rx
            && let Ok(res) = rx.try_recv()
        {
            self.scan_rx = None;
            self.on_scan_result(res);
        }
        let events = self.client.as_mut().map(DeviceClient::poll).unwrap_or_default();
        for e in events {
            self.on_client_event(e);
        }
        if self.client.as_ref().is_some_and(|c| c.handshake() == Handshake::Disconnected) {
            self.close_client();
            self.on_link_dropped();
        }
    }

    /// Connects to the unit if the scan found it and auto-connect is on.
    fn on_scan_result(&mut self, res: Result<Vec<PortCandidate>, String>) {
        match res {
            Ok(ports) => {
                let found = ports.iter().find(|p| p.is_rp360).map(|p| p.port_name.clone());
                // The scan repeats every two seconds, so log it only when something changed.
                if found.is_some() || ports.len() != self.last_port_count {
                    let n = ports.iter().filter(|p| p.is_rp360).count();
                    self.log(
                        Dir::Info,
                        format!(
                            "scan: {}, {} that may be an RP360",
                            crate::fmt::count(ports.len(), "port"),
                            crate::fmt::count(n, "port")
                        ),
                    );
                }
                self.last_port_count = ports.len();
                if let Some(port) = found
                    && self.auto_connect_on
                    && self.client.is_none()
                    && self.link_error.is_none()
                {
                    self.connect(port);
                }
            }
            Err(e) => self.log(Dir::Error, format!("scan failed: {e}")),
        }
    }

    /// Handles a client that stopped because the unit went away or never answered. Before Ready
    /// that is a failed connect, after it a lost connection that reconnects by itself.
    fn on_link_dropped(&mut self) {
        let port = self.port.take().unwrap_or_default();
        if self.was_ready && self.lib.reading_all {
            self.resume_read_all = Some(self.lib.user.iter().map(SlotState::done).collect());
        }
        self.end_unit_session("connection lost");
        // Look again soon, so a unit that is plugged back in reconnects by itself.
        self.next_scan_at = self.now() + SCAN_EVERY_S;
        if port == MOCK_PORT {
            // Nothing to report for the mock port.
        } else if !self.was_ready {
            // Either the connect failed or the unit went away between the scan and the open.
            if let Some((title, help)) = self.connect_failure() {
                if self.retry_quietly {
                    self.next_scan_at = self.now() + QUIET_RETRY_S;
                } else {
                    self.log(Dir::Error, format!("could not connect to {port}: {title}"));
                    if self.splash.is_none() {
                        self.toast(
                            ToastKind::Error,
                            title.clone(),
                            help.clone(),
                            Some(("Retry".into(), Action::Connect)),
                        );
                    }
                    self.link_error = Some((title, help));
                }
            }
        } else if !self.conn_lost {
            self.conn_lost = true;
            self.recovering = true;
            self.log(Dir::Error, format!("connection lost: {port} stopped answering"));
            // Use a toast if another dialog is already open.
            if self.dialog.is_none() {
                self.dialog = Some(Dialog::ConnectionLost);
            } else {
                self.toast(
                    ToastKind::Error,
                    CONNECTION_LOST,
                    "The unit stopped answering.",
                    Some(("Reconnect".into(), Action::Connect)),
                );
            }
        }
    }
}

/// Stops a client on a background thread so the UI never waits on the port. The reply in
/// flight may finish first, so the unit is not left waiting for an ack.
fn shutdown_in_background(c: DeviceClient) {
    std::thread::spawn(move || {
        c.shutdown_graceful(GRACEFUL_CLOSE);
    });
}

/// How long a client may take to end its last exchange when it is closed.
pub(super) const GRACEFUL_CLOSE: Duration = Duration::from_secs(3);
