// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — requests and replies
// Copyright (C) 2026 Micca Dev
//
// Sends requests to the device client and handles whatever comes back, from replies to
// refusals and timeouts.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use serde_json::Value;
use stompdeck_core::client::{ClientEvent, Priority};
use stompdeck_core::comm::CommEvent;
use stompdeck_core::hex;
use stompdeck_core::model::DevicePreset;
use stompdeck_core::protocol::Request;
use stompdeck_core::protocol::json::format_firmware_version;

use super::unit_sync::user_slot_of;
use super::{Action, BACKGROUND_PAUSE, Dir, EditorApp, Reread, SLOTS, SlotState, ToastKind};
use crate::doc::{Doc, Source};
use crate::globals::GlobalId;

impl EditorApp {
    /// Sends `req` at its usual priority.
    pub(super) fn request(&mut self, req: Request) {
        let p = Priority::default_for(&req);
        self.request_at(req, p);
    }

    /// Like [`Self::request`] but at `priority`. The client sends writes as interactive anyway.
    pub(super) fn request_at(&mut self, req: Request, priority: Priority) {
        if self.unit_busy {
            // Any request would pull the unit out of its tuner.
            self.hold_while_busy(req);
            return;
        }
        // The unit answers a requested load with a bare ack and no `cm`, so a `cm` into "preset"
        // always means a preset chosen on the unit. Only stores are remembered, because their
        // `cm` can arrive after the reply.
        if let Request::MoveComp { from, to } = &req
            && to != "preset"
        {
            let now = self.now();
            self.prune_own_moves(now);
            self.own_moves.push((from.clone(), to.clone(), now));
        }
        #[cfg(test)]
        if req.is_write() && self.hooks.write_guard.is_some_and(|allowed| !allowed(&req)) {
            self.log(Dir::Error, format!("test write guard: not sent: {req:?}"));
            self.hooks.refused.push(req);
            return;
        }
        if req.is_write() {
            // A safety read already on its way cannot show what the unit holds after this write.
            self.safety.make_stale();
        }
        let Some(c) = &mut self.client else { return };
        if req.is_write() {
            // While the user edits, no new bulk read starts until a second after the last edit.
            c.pause_background(std::time::Instant::now() + BACKGROUND_PAUSE);
        }
        if let Err(e) = c.request_with(req, priority) {
            self.log(Dir::Error, e.to_string());
        }
    }

    /// Handles one event from the device client.
    pub(super) fn on_client_event(&mut self, e: ClientEvent) {
        #[cfg(test)]
        if let Some(rec) = &mut self.hooks.events
            && !matches!(
                e,
                ClientEvent::Link(
                    CommEvent::Tx(_)
                        | CommEvent::Rx(_)
                        | CommEvent::Acked(_)
                        | CommEvent::DataFrame { .. }
                        | CommEvent::Message(_)
                )
            )
        {
            rec.push((std::time::Instant::now(), e.clone()));
        }
        match e {
            ClientEvent::Link(l) => self.on_link(l),
            ClientEvent::Connected { port } => {
                self.log(Dir::Info, format!("port {port} open, starting the handshake"))
            }
            ClientEvent::FirmwareVersion(v) => {
                self.firmware = Some(v);
                self.log(Dir::Info, format!("firmware {} (0x{v:08X})", format_firmware_version(v)));
            }
            ClientEvent::Ready => self.on_ready(),
            ClientEvent::HandshakeFailed(why) => self.on_handshake_failed(why),
            ClientEvent::Sent { id, request } => {
                if cfg!(feature = "dev-trace") {
                    self.trace(format!("sent #{id} {}", request.to_json(id)));
                }
                self.safety_on_sent(id, &request);
            }
            ClientEvent::Reply { id, request, value, took, .. } => {
                if cfg!(feature = "dev-trace") && request.is_write() {
                    self.trace(format!("ack #{id} {} {:.0} ms", request.opcode(), took.as_secs_f64() * 1e3));
                }
                if self.safety_owns(id) {
                    self.safety_on_answer(Ok(value));
                } else {
                    self.on_reply(request, value)
                }
            }
            ClientEvent::Nack { id, request, code } => self.on_no_reply(id, request, Failure::Refused(code)),
            ClientEvent::Timeout { id, request } => self.on_no_reply(id, request, Failure::TimedOut),
            ClientEvent::Notification { op, path, value } => self.on_notification(op, path, value),
            ClientEvent::Watched { path, value } => self.on_watched(&path, value),
            ClientEvent::WatchFailed { path, why } => self.log(
                Dir::Warn,
                format!("pedal follow: {path} not read ({why}), trying again in a few seconds"),
            ),
            ClientEvent::Unmatched(v) => self.log(Dir::Warn, format!("unmatched: {v}")),
            ClientEvent::Malformed { text, error } => {
                self.log(Dir::Error, format!("malformed ({error}): {text}"))
            }
            ClientEvent::Disconnected => self.log(Dir::Info, "link to the unit closed"),
        }
    }

    fn on_link(&mut self, e: CommEvent) {
        let now = self.now();
        match e {
            CommEvent::Tx(b) => {
                self.last_tx = now;
                if self.console.raw {
                    self.log(Dir::Tx, hex(&b));
                }
            }
            CommEvent::Rx(b) => {
                self.last_rx = now;
                if self.console.raw {
                    self.log(Dir::Rx, hex(&b));
                }
            }
            CommEvent::Acked(t) => {
                if self.console.link {
                    self.log(Dir::Link, format!("device ack tx {t}"));
                }
            }
            CommEvent::DataFrame { txid, duplicate } => {
                if self.console.link {
                    let dup = if duplicate { " (duplicate)" } else { "" };
                    self.log(Dir::Link, format!("data frame tx {txid}{dup}"));
                }
            }
            CommEvent::Message(m) => {
                if self.console.link {
                    self.log(Dir::Link, String::from_utf8_lossy(&m).into_owned());
                }
            }
            CommEvent::Invalid { bytes, reason } => {
                self.log(Dir::Warn, format!("dropped ({reason}): {}", hex(&bytes)))
            }
            CommEvent::Warning(w) => self.log(Dir::Warn, w),
            CommEvent::Error(e) => {
                if self.last_comm_error.as_deref() != Some(e.as_str()) {
                    self.log(Dir::Error, e.clone());
                }
                self.last_comm_error = Some(e);
            }
            CommEvent::Connected { .. } | CommEvent::Disconnected => {}
        }
    }

    /// Handles a reply to one of the editor's requests, either a read's value or a write's ack.
    pub(super) fn on_reply(&mut self, request: Request, value: Option<Value>) {
        if self.on_reply_special(&request, &value) {
            return;
        }
        let Request::ReadContainer(p) = &request else { return };
        let preset = match value.map(DevicePreset::from_value) {
            Some(Ok(preset)) => preset,
            // An answer the editor cannot use counts as no answer.
            Some(Err(e)) => return self.on_bad_reply(&request, e.to_string()),
            None => return self.on_bad_reply(&request, "no value".into()),
        };
        if p == "preset" {
            self.on_edit_buffer_reply(preset);
        } else {
            self.on_slot_reply(p, preset);
        }
    }

    /// A read was answered with something that is not a preset.
    fn on_bad_reply(&mut self, request: &Request, error: String) {
        let failure = Failure::BadReply(error);
        self.log(Dir::Error, format!("{request:?}: {}", failure.detail()));
        self.on_failed(request, failure);
    }

    /// Handles every reply that is not a preset read. Returns true if it took the reply.
    fn on_reply_special(&mut self, request: &Request, value: &Option<Value>) -> bool {
        if let Some(id) = global_read(request) {
            self.on_global_value(id, value.as_ref(), "read");
            return true;
        }
        if let Some(id) = global_write(request) {
            if let Request::SetProp { value: v, .. } = request
                && let Some(raw) = v.as_i64()
            {
                self.globals.get_mut(id).on_ack(raw);
            }
            return true;
        }
        if let Some(n) = restore_slot(request) {
            self.on_restored(n);
            return true;
        }
        if let Request::SetProp { path, .. } = request
            && path.starts_with("preset/ctrls/")
            && path.ends_with("/LNK")
        {
            // The unit sets the controller's MIN and MAX itself for a new target but does not
            // report them after a host write, so read the edit buffer once to show them.
            self.log(Dir::Info, format!("{path} acked: reading the edit buffer for the unit's MIN / MAX"));
            self.reread_later(Reread::Refresh);
            return true;
        }
        if let Request::MoveComp { from, to } = request {
            if from == "preset"
                && let Some((_, n)) = bank_slot(to)
            {
                self.on_stored(n);
            } else if to == "preset"
                && let Some((bank, n)) = bank_slot(from)
            {
                self.unit_slot = (bank == "user").then_some(n);
            }
            return true;
        }
        if let Request::ReadContainer(p) = request
            && p.is_empty()
        {
            match value.as_ref().and_then(stompdeck_core::protocol::json::root_id) {
                Some(id) => {
                    match stompdeck_core::protocol::json::model_label(id) {
                        Some(m) => self.log(Dir::Info, format!("unit ID \"{id}\" is the {m}")),
                        None => self.log(Dir::Warn, format!("unknown unit ID \"{id}\" (shown as is)")),
                    }
                    self.unit_id = Some(id.to_owned());
                }
                None => self.log(Dir::Warn, format!("unit ID missing in the root reply {value:?}")),
            }
            self.start_bank_sync();
            return true;
        }
        if let Request::ReadPath(p) = request
            && let Some(n) = check_path(p)
        {
            self.on_slot_check(n, value.as_ref());
            return true;
        }
        if let (Request::ReadPath(p), Some(v)) = (request, value)
            && p == "system/LAST PRES"
        {
            self.unit_slot = user_slot_of(v);
            return true;
        }
        false
    }

    /// Passes a fresh read of the edit buffer to a pending re-read, or shows it.
    fn on_edit_buffer_reply(&mut self, preset: DevicePreset) {
        self.log(Dir::Info, format!("edit buffer: {}", preset.name().unwrap_or("?")));
        self.edit_buffer_shown = true;
        if let Some(why) = self.reread.take() {
            self.note_unit_only(&preset);
            // `synced` takes the normalised copy, so the fixes are not written back.
            let preset = self.normalized("edit buffer", preset);
            self.on_reread(why, preset);
            if let Some(next) = self.reread_next.take() {
                self.reread(next);
            }
            return;
        }
        // If the open preset only differs by changes made on the unit, replace it after a
        // reconnect. Keeping it would show a different preset from the unit's and send nothing.
        let mirrors = std::mem::take(&mut self.doc_mirrors_unit);
        let replace = match &self.doc {
            None => true,
            Some(d) => d.source == Source::EditBuffer && (!d.dirty() || mirrors),
        };
        if replace {
            // `synced` takes the normalised copy too, so a fix made on load reaches the unit only
            // if the user edits that block.
            let preset = self.normalized("edit buffer", preset);
            self.doc = Some(Doc::new(Source::EditBuffer, preset.clone()));
            self.synced = Some(preset);
        }
    }

    /// Keeps a freshly read bank slot, then opens, refreshes or finishes whatever waited for it.
    fn on_slot_reply(&mut self, p: &str, preset: DevicePreset) {
        let Some((bank, n)) = bank_slot(p) else { return };
        let slot = &mut self.lib.bank_mut(bank)[n];
        let changed = slot.preset.as_ref() != Some(&preset);
        *slot =
            SlotState { requested: slot.requested, fresh: true, ..SlotState::from_preset(preset.clone()) };
        let src = bank_source(bank, n);
        if bank == "user" {
            if changed {
                self.user_bank_changed();
            }
            if self.lib.reading_all && self.lib.user.iter().all(SlotState::done) {
                self.lib.reading_all = false;
            }
        } else {
            self.save_factory_if_complete();
        }
        if self.open_after_read.as_ref() == Some(&src) {
            self.open_after_read = None;
            self.act(Action::Open(src));
            return;
        }
        // Refresh the slot's preset if it is open without edits.
        if self.doc.as_ref().is_some_and(|d| d.source == src && !d.dirty()) {
            let preset = self.normalized(p, preset);
            let d = self.doc.as_mut().expect("no preset is open");
            let sel = d.selected;
            *d = Doc::new(src, preset);
            d.selected = sel;
        }
        if bank == "user" {
            self.finish_backup_if_done();
        }
    }

    /// Logs a request the unit refused or did not answer, then deals with the failure.
    fn on_no_reply(&mut self, id: u32, request: Request, why: Failure) {
        if self.safety_owns(id) {
            self.safety_on_answer(Err(why.detail()));
            return;
        }
        // A device global that cannot be read gets its own warning later on.
        if global_read(&request).is_none() {
            self.log(Dir::Error, format!("{request:?}: {}", why.detail()));
        }
        self.on_failed(&request, why);
    }

    /// Undoes whatever waited for a failed request and tells the user where it matters. The
    /// request may have been refused, unanswered, or held back while the unit was busy.
    pub(super) fn on_failed(&mut self, request: &Request, failure: Failure) {
        let why = failure.detail();
        if *request == Request::ReadContainer(String::new()) {
            // The model stays unknown, but the banks are read all the same.
            self.start_bank_sync();
            return;
        }
        if let Some(id) = global_read(request) {
            self.log(Dir::Warn, format!("{} not read ({why}): shown as —", id.path()));
            return;
        }
        if let Some(id) = global_write(request) {
            // Go back to the last confirmed value. This is not a preset write, so the preset
            // stays in sync.
            if self.globals.get_mut(id).on_fail() || failure != Failure::Busy {
                let body =
                    format!("{} The {} shows the unit's value again.", failure.sentence(), global_label(id));
                self.toast(ToastKind::Error, id.refused_title(), body, None);
            }
            return;
        }
        if let Some(n) = restore_slot(request) {
            // A write to a bank slot never touches the edit buffer, so the sync still holds.
            self.log(Dir::Error, format!("restore slot {:02} failed: {why}", n + 1));
            if let Some(job) = &mut self.restore {
                job.failed.push(n);
                job.current = None;
            }
            self.restore_next();
            return;
        }
        if *request == edit_buffer_read() && self.reread.take().is_some() {
            // The paths this read was to check wait for the next one.
            let unchecked = std::mem::take(&mut self.missing_checking);
            self.missing_paths.extend(unchecked);
            if let Some(next) = self.reread_next.take() {
                self.reread(next);
            }
            return;
        }
        if *request == edit_buffer_read() && !self.edit_buffer_shown {
            // The splash waits for the first read after the handshake. Try once more, then
            // start without it.
            if std::mem::replace(&mut self.edit_buffer_retried, true) {
                self.log(Dir::Error, format!("edit buffer not read ({why}): starting without it"));
                self.edit_buffer_shown = true;
            } else {
                self.log(Dir::Warn, format!("edit buffer not read ({why}): trying once more"));
                self.request_at(edit_buffer_read(), Priority::Interactive);
            }
            return;
        }
        if request.is_write() {
            self.on_write_failed(request, &failure);
            return;
        }
        if let Request::ReadPath(p) = request
            && let Some(n) = check_path(p)
        {
            // The check failed, so read the whole slot instead.
            if self.lib.user[n].checking {
                self.lib.user[n].checking = false;
                self.read_user_slot_at(n, Priority::Background);
            }
            return;
        }
        if let Request::ReadContainer(p) = request
            && let Some((bank, n)) = bank_slot(p)
        {
            self.on_slot_read_failed(bank, n, why);
        }
    }

    /// After a failed preset write the unit's state is unknown, so read what it has rather than
    /// guess.
    fn on_write_failed(&mut self, request: &Request, failure: &Failure) {
        let (title, then) = if is_store(request) {
            self.store_pending = None;
            ("Store failed", "The editor reads the unit's preset again.")
        } else {
            ("Change not confirmed", "The editor shows the unit's preset again.")
        };
        self.toast(ToastKind::Error, title, format!("{} {then}", failure.sentence()), None);
        self.reread(Reread::Refresh);
    }

    /// Marks slot `n` of `bank` as unreadable and lets whatever waited for it go on.
    fn on_slot_read_failed(&mut self, bank: &str, n: usize, why: String) {
        let src = bank_source(bank, n);
        if self.open_after_read.as_ref() == Some(&src) {
            self.open_after_read = None;
        }
        self.lib.bank_mut(bank)[n].error = Some(why);
        if bank == "user" {
            if self.lib.reading_all && self.lib.user.iter().all(SlotState::done) {
                self.lib.reading_all = false;
            }
            self.finish_backup_if_done();
        }
    }
}

/// Why a request got no reply the editor can use.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Failure {
    /// The unit sent a nack, with its error code if it gave one.
    Refused(Option<Value>),
    /// The unit did not answer in time.
    TimedOut,
    /// Not sent because the unit was busy with its tuner.
    Busy,
    /// The answer had no value or was not a preset.
    BadReply(String),
}

impl Failure {
    /// The reason for the console log, with the unit's error code if it sent one.
    pub(super) fn detail(&self) -> String {
        match self {
            Failure::Refused(Some(code)) => format!("refused by the unit (code {code})"),
            Failure::Refused(None) => "refused by the unit".into(),
            Failure::TimedOut => "no answer in time".into(),
            Failure::Busy => "not sent: the unit was busy".into(),
            Failure::BadReply(e) => format!("unusable reply: {e}"),
        }
    }

    /// The reason in plain words, for a notice.
    fn sentence(&self) -> &'static str {
        match self {
            Failure::Refused(_) => "The unit did not accept the change.",
            Failure::TimedOut => "The unit did not answer.",
            Failure::Busy => "The unit was busy, so the change was not sent.",
            Failure::BadReply(_) => "The unit's answer could not be read.",
        }
    }
}

/// A device global's name in a sentence.
fn global_label(id: GlobalId) -> &'static str {
    match id {
        GlobalId::Master => "master level",
        GlobalId::UsbRec => "USB record level",
        GlobalId::UsbMix => "USB play mix",
    }
}

/// The device global an `rp system/<global>` read is for.
fn global_read(request: &Request) -> Option<GlobalId> {
    match request {
        Request::ReadPath(p) => GlobalId::from_path(p),
        _ => None,
    }
}

/// The device global an `sp system/<global>` write is for.
pub(super) fn global_write(request: &Request) -> Option<GlobalId> {
    match request {
        Request::SetProp { path, .. } => GlobalId::from_path(path),
        _ => None,
    }
}

/// Slot index of a restore write, `ssc banks/user {"<n>": preset}`.
pub(super) fn restore_slot(request: &Request) -> Option<usize> {
    let Request::SetSubComp { path, value } = request else { return None };
    if path != "banks/user" {
        return None;
    }
    let obj = value.as_object()?;
    if obj.len() != 1 {
        return None;
    }
    obj.keys().next()?.parse().ok().filter(|&n| n < SLOTS)
}

/// The document source for slot `n` of the "user" or "factory" bank.
fn bank_source(bank: &str, n: usize) -> Source {
    if bank == "user" { Source::User(n) } else { Source::Factory(n) }
}

/// A store moves the edit buffer into a bank slot with `mc preset banks/user/<n>`.
pub(super) fn is_store(request: &Request) -> bool {
    matches!(request, Request::MoveComp { to, .. } if to.starts_with("banks/"))
}

/// Reads the unit's whole edit buffer with `rc preset`.
pub(super) fn edit_buffer_read() -> Request {
    Request::ReadContainer("preset".into())
}

/// Splits `banks/<bank>/<n>` into bank and slot.
pub(super) fn bank_slot(path: &str) -> Option<(&str, usize)> {
    let rest = path.strip_prefix("banks/")?;
    let (bank, n) = rest.split_once('/')?;
    let n: usize = n.parse().ok()?;
    (n < SLOTS && (bank == "user" || bank == "factory")).then_some((bank, n))
}

/// Slot of a slot check read, `banks/user/N/FACTMODIFY`.
fn check_path(path: &str) -> Option<usize> {
    let n = path.strip_prefix("banks/user/")?.strip_suffix("/FACTMODIFY")?;
    n.parse().ok().filter(|&n| n < SLOTS)
}
