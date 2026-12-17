// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — device globals
// Copyright (C) 2026 Micca Dev
//
// The unit's own settings the editor can change, such as master level and the USB levels. Values
// come from the unit, and edits go out as debounced writes.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::time::Duration;

use serde_json::Value;
use stompdeck_core::protocol::Request;

use super::{Dir, EditorApp};
use crate::globals::GlobalId;

impl EditorApp {
    /// Takes a device global's value from a read reply or a notification.
    pub(super) fn on_global_value(&mut self, id: GlobalId, value: Option<&Value>, how: &str) {
        let Some(raw) = value.and_then(Value::as_i64) else {
            self.log(Dir::Warn, format!("{} ({how}): not a number: {value:?}", id.path()));
            return;
        };
        if id.clamp(raw) != raw {
            self.log(
                Dir::Warn,
                format!("{} is {raw} ({how}), outside {} to {}", id.path(), id.range().0, id.range().1),
            );
        }
        self.log(Dir::Info, format!("{} is {raw} ({how}), shown as {}", id.path(), id.label(raw)));
        self.globals.get_mut(id).on_unit(raw);
    }

    /// Sets device global `id` to `raw` for [`Self::flush_globals`] to send. `release` marks the
    /// final value of a drag.
    pub fn set_global(&mut self, id: GlobalId, raw: i64, release: bool) {
        if !self.is_ready() || self.unit_busy {
            return;
        }
        let now = self.now();
        self.globals.get_mut(id).set(id.clamp(raw), now, release);
    }

    /// The control of `id` was let go, so its final value goes out next.
    pub fn release_global(&mut self, id: GlobalId) {
        self.globals.get_mut(id).release();
    }

    /// Sends the device global edits that are due. Each global waits 80 ms after the last change
    /// or until release, and has at most one `sp` waiting for its ack. Nothing goes out while the
    /// unit is busy.
    pub(super) fn flush_globals(&mut self) {
        let (now, ready) = (self.now(), self.is_ready());
        self.flush_globals_at(now, ready);
    }

    /// Like [`Self::flush_globals`], with the time and link state passed in.
    pub(super) fn flush_globals_at(&mut self, now: f64, ready: bool) {
        if self.unit_busy || !ready {
            return;
        }
        for id in GlobalId::ALL {
            let Some(raw) = self.globals.get_mut(id).due(now) else { continue };
            let req = Request::SetProp { path: id.path().into(), value: Value::from(raw) };
            let sent = match &mut self.client {
                Some(c) => c.request(req),
                None => continue,
            };
            match sent {
                Ok(()) => self.log(Dir::Info, format!("sp {} {raw} ({})", id.path(), id.label(raw))),
                Err(e) => {
                    // A read-only client refused it or it could not be queued, so go back to the
                    // unit's value.
                    self.log(Dir::Warn, format!("{} not sent: {e}", id.path()));
                    self.globals.get_mut(id).on_fail();
                }
            }
        }
        if let Some(w) = self.globals.wake_in(now) {
            self.ctx.request_repaint_after(Duration::from_secs_f64(w));
        }
    }
}
