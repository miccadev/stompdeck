// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — device client watch
// Copyright (C) 2026 Micca Dev
//
// Values the device client reads again and again while the link is idle, because the unit
// changes them without sending a message. The parameter the expression pedal drives is one of
// them. A read makes an event only when the value changed, so an idle link wakes nobody.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::time::{Duration, Instant};

use serde_json::Value;

use super::ClientEvent;
use super::core::ClientCore;
use crate::comm::CommEvent;
use crate::protocol::Request;

/// A value read again and again while the link has nothing else to do. See
/// [`ClientCore::set_watch`]. One `rp` takes about 47 ms on the unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchItem {
    /// Property path for `rp`, e.g. `preset/fxc/0/fx/PEDAL`.
    pub path: String,
    /// Time from one read to the next. `None` reads at [`WATCH_FAST`] while watched values
    /// change and at [`WATCH_SLOW`] once they rest.
    pub every: Option<Duration>,
}

/// Period of a watched value for a few seconds after any watched value changed.
pub const WATCH_FAST: Duration = Duration::from_millis(100);
/// Period of a watched value at rest.
pub const WATCH_SLOW: Duration = Duration::from_millis(300);
/// How long watched values are read at [`WATCH_FAST`] after one of them changed.
const WATCH_FAST_FOR: Duration = Duration::from_secs(3);
/// No watch read starts for this long after a message from the unit. Someone is using a control
/// on it, and the caller gets time to react, for example by stopping the watch.
pub const WATCH_AFTER_NOTIFY: Duration = Duration::from_millis(300);
/// A watch read with no answer after this long has failed. The caller's requests wait behind it
/// meanwhile.
pub const WATCH_TIMEOUT: Duration = Duration::from_secs(2);
/// How long the watch rests after a failed read.
pub const WATCH_FAIL_PAUSE: Duration = Duration::from_secs(5);

/// A watched value, the value read last and when it is due again.
pub(super) struct Watched {
    item: WatchItem,
    last: Option<Value>,
    pub(super) next_at: Instant,
}

impl ClientCore {
    /// Sets the values to read while the link is idle, with no request queued or in flight and
    /// no pause. Each is read with `rp` at its own period. [`ClientEvent::Watched`] comes only
    /// when a value differs from the read before, and always for the first read. Reads that
    /// bring nothing new make no event at all.
    ///
    /// An item already watched keeps its last value. An empty list ends the watch, though a read
    /// in flight still finishes.
    pub fn set_watch(&mut self, items: Vec<WatchItem>) {
        let now = Instant::now();
        let mut old = std::mem::take(&mut self.watch);
        self.watch = items
            .into_iter()
            .map(|item| match old.iter().position(|w| w.item == item) {
                Some(i) => old.swap_remove(i),
                None => Watched { item, last: None, next_at: now },
            })
            .collect();
    }

    /// Holds watch reads back until `until`. A later call can only extend the pause.
    pub fn pause_watch(&mut self, until: Instant) {
        self.watch_not_before = Some(self.watch_not_before.map_or(until, |t| t.max(until)));
    }

    /// Watch reads sent on this connection.
    pub fn watch_reads(&self) -> u64 {
        self.watch_reads
    }

    /// Passes a link event on for the caller's log. Events of a watch read wait for its result,
    /// so the reads that bring nothing new, up to ten a second, leave no trace and wake nobody.
    pub(super) fn push_link(&mut self, e: CommEvent, out: &mut Vec<ClientEvent>) {
        let quiet_kind = !e.wakes() || matches!(e, CommEvent::Message(_));
        if quiet_kind && self.in_flight.as_ref().is_some_and(|p| p.watch) {
            self.watch_held.push(ClientEvent::Link(e));
            if self.watch_held.len() > 64 {
                out.append(&mut self.watch_held);
            }
        } else if self.watch_tail && self.in_flight.is_none() && !e.wakes() {
            // Drop the ack of a watch reply that brought nothing new.
        } else {
            out.push(ClientEvent::Link(e));
        }
    }

    pub(super) fn watch_failed(
        &mut self,
        request: &Request,
        why: String,
        now: Instant,
        out: &mut Vec<ClientEvent>,
    ) {
        out.append(&mut self.watch_held);
        self.pause_watch(now + WATCH_FAIL_PAUSE);
        if let Request::ReadPath(path) = request {
            out.push(ClientEvent::WatchFailed { path: path.clone(), why });
        }
    }

    /// Handles the reply to a watch read, which makes an event only if the value changed. A
    /// `stale` reply was on the wire when a write was asked for. It is dropped and the value read
    /// again, because it may hold the value from before the write, and passing it on would undo
    /// the caller's change on screen.
    pub(super) fn on_watch_reply(
        &mut self,
        request: &Request,
        value: Option<Value>,
        stale: bool,
        now: Instant,
        out: &mut Vec<ClientEvent>,
    ) {
        let Request::ReadPath(path) = request else { return };
        let value = value.unwrap_or(Value::Null);
        match self.watch.iter_mut().find(|w| w.item.path == *path) {
            Some(w) if stale => {
                w.next_at = now;
                self.watch_held.clear();
                self.watch_tail = true;
            }
            Some(w) if w.last.as_ref() != Some(&value) => {
                w.last = Some(value.clone());
                self.watch_changed_at = Some(now);
                out.append(&mut self.watch_held);
                out.push(ClientEvent::Watched { path: path.clone(), value });
            }
            // Nothing new, or the path is not watched any more.
            _ => {
                self.watch_held.clear();
                self.watch_tail = true;
            }
        }
    }

    /// The watched value that is due for a read, if the link is free for it.
    pub(super) fn next_watch(&mut self, now: Instant) -> Option<Request> {
        if self.watch.is_empty()
            || !self.is_ready()
            || !self.internal.is_empty()
            || self.queues.iter().any(|q| !q.is_empty())
            || self.watch_not_before.is_some_and(|t| now < t)
        {
            return None;
        }
        let fast = self.watch_changed_at.is_some_and(|t| now.saturating_duration_since(t) < WATCH_FAST_FOR);
        let w = self.watch.iter_mut().filter(|w| w.next_at <= now).min_by_key(|w| w.next_at)?;
        w.next_at = now + w.item.every.unwrap_or(if fast { WATCH_FAST } else { WATCH_SLOW });
        Some(Request::ReadPath(w.item.path.clone()))
    }
}
