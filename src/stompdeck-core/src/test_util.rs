// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — shared test helpers
// Copyright (C) 2026 Micca Dev
//
// Helpers shared by the crate's unit tests, such as the path of a test fixture and a loop that
// waits for a given event. Built only for tests.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The path of a file in this crate's `tests/fixtures/`.
pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

/// Calls `poll` every millisecond until `stop` accepts one of its events or `max` has passed.
/// `Ok` holds every event up to and including the accepted one, `Err` every event seen.
pub fn poll_until<E>(
    max: Duration,
    mut poll: impl FnMut() -> Vec<E>,
    mut stop: impl FnMut(&E) -> bool,
) -> Result<Vec<E>, Vec<E>> {
    let end = Instant::now() + max;
    let mut all = Vec::new();
    while Instant::now() < end {
        for e in poll() {
            let done = stop(&e);
            all.push(e);
            if done {
                return Ok(all);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Err(all)
}
