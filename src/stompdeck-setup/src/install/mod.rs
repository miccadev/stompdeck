// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — installing, with rollback
// Copyright (C) 2026 Micca Dev
//
// Runs the install in four steps and keeps a journal of every change. Cancelling or an error
// replays the journal backwards, which leaves the computer exactly as it was, including an older
// install that was being upgraded. The app's settings folder is never touched.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! A file that is replaced is first renamed to `<name>.stompdeck-old` in the same folder. The
//! backups are deleted only in the last step, after which there is nothing left to cancel.
//!
//! The window controls a running install through a [`Gate`]. Hold the gate while asking whether
//! to cancel, so the install cannot finish while the question is open.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use stompdeck_look::brand;

use crate::assoc;
use crate::paths::{INSTALL_DEFAULTS, KnownDirs, Scope, UNINSTALLER};
use crate::payload::{self, APP_EXE};
use crate::registry::{self, EntryInfo, Registry, UNINSTALL_KEY};

mod journal;

use journal::{Journal, registry_error, with_path};

/// Publisher of the uninstall entry.
const PUBLISHER: &str = brand::AUTHOR;

/// Creates Windows .lnk shortcuts.
pub trait Shortcuts {
    /// Writes the shortcut `link` that starts `target` in `workdir`.
    fn create(&mut self, link: &Path, target: &Path, workdir: &Path, description: &str) -> io::Result<()>;
}

/// What to install where.
#[derive(Debug, Clone)]
pub struct Plan {
    /// For this user or for all users.
    pub scope: Scope,
    /// The install folder.
    pub dir: PathBuf,
    /// Make a Start menu shortcut.
    pub start_menu: bool,
    /// Make a desktop shortcut.
    pub desktop: bool,
    /// Open .rp360p and .rp360b files with the app.
    pub file_types: bool,
    /// The app's files, as listed in [`payload::FILES`].
    pub files: Vec<payload::File>,
    /// The uninstaller program, written as `uninstall.exe`.
    pub uninstaller: Vec<u8>,
    /// Install date for the uninstall entry, as `YYYYMMDD`.
    pub install_date: String,
}

impl Plan {
    /// Bytes written to the install folder.
    fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.data.len() as u64).sum::<u64>() + self.uninstaller.len() as u64
    }
}

/// The computer as the installer sees it.
pub struct Env<'a> {
    /// The Windows folders for shortcuts and settings.
    pub dirs: &'a KnownDirs,
    /// The registry, for the uninstall entry and the file types.
    pub registry: &'a mut dyn Registry,
    /// Where shortcuts are written.
    pub shortcuts: &'a mut dyn Shortcuts,
    /// Shortest time each step stays on screen, so the progress can be read and Cancel pressed.
    /// Copying the files takes three times as long. Tests set it to zero.
    pub pace: Duration,
}

/// Where the work is, for the progress screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    /// Step number from 1.
    pub step: u8,
    /// Number of steps.
    pub steps: u8,
    /// What comes after this step, such as "creating shortcuts next".
    pub next: &'static str,
    /// Name of the file being worked on, without its folder.
    pub file: String,
    /// Overall progress from 0 to 1.
    pub fraction: f32,
}

impl Progress {
    /// Progress of step `step`, counted from 0, when the fraction `within` of it is done. Each
    /// entry of `steps` holds the label of the step after it and the share of the bar at its end.
    pub(crate) fn at(steps: &[(&'static str, f32)], step: usize, file: &str, within: f32) -> Progress {
        let start = if step == 0 { 0.0 } else { steps[step - 1].1 };
        Progress {
            step: step as u8 + 1,
            steps: steps.len() as u8,
            next: steps[step].0,
            file: file.to_owned(),
            fraction: start + (steps[step].1 - start) * within.clamp(0.0, 1.0),
        }
    }
}

/// Why the install did not finish. `rollback` says whether everything could be put back.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// The user cancelled.
    Cancelled { rollback: Result<(), String> },
    /// A step failed for the reason in `message`.
    Failed { message: String, rollback: Result<(), String> },
}

/// For each step, the label of the step after it and the share of the bar at its end.
const STEPS: [(&str, f32); 4] = [
    ("creating shortcuts next", 0.70),
    ("registering the uninstaller next", 0.80),
    ("finishing next", 0.90),
    ("finishing", 1.0),
];

/// Cancel and hold switches of a running install, shared between the window and the worker.
#[derive(Debug, Default)]
pub struct Gate {
    cancel: AtomicBool,
    hold: AtomicBool,
}

impl Gate {
    /// Asks the install to stop and take everything back.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Pauses the install at its next check, or resumes it when `on` is false.
    pub fn hold(&self, on: bool) {
        self.hold.store(on, Ordering::Relaxed);
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn held(&self) -> bool {
        self.hold.load(Ordering::Relaxed) && !self.cancelled()
    }
}

/// Sleeps until `until` and for as long as the gate is held. Returns true as soon as the install
/// is cancelled.
pub(crate) fn wait(until: Instant, gate: &Gate) -> bool {
    loop {
        if gate.cancelled() {
            return true;
        }
        let now = Instant::now();
        if now >= until && !gate.held() {
            return false;
        }
        let left = until.saturating_duration_since(now);
        let step = Duration::from_millis(15);
        std::thread::sleep(if left.is_zero() { step } else { left.min(step) });
    }
}

struct Run<'p> {
    gate: &'p Gate,
    progress: &'p mut dyn FnMut(&Progress),
}

/// Why a step stopped.
enum Stop {
    Cancelled,
    Io(io::Error),
}

impl From<io::Error> for Stop {
    fn from(e: io::Error) -> Self {
        Stop::Io(e)
    }
}

impl Run<'_> {
    fn report(&mut self, step: usize, file: &str, within: f32) {
        (self.progress)(&Progress::at(&STEPS, step, file, within));
    }

    /// Waits until `until`, or longer while the gate is held, and stops if cancelled.
    fn wait_until(&self, until: Instant) -> Result<(), Stop> {
        if wait(until, self.gate) { Err(Stop::Cancelled) } else { Ok(()) }
    }

    /// Stops here if cancelled and waits here while the gate is held.
    fn check(&self) -> Result<(), Stop> {
        self.wait_until(Instant::now())
    }
}

/// Installs `plan`. On `Err` nothing of the install is left, unless putting things back failed
/// too, which [`Error`] reports.
pub fn install(
    plan: &Plan,
    env: &mut Env,
    gate: &Gate,
    progress: &mut dyn FnMut(&Progress),
) -> Result<(), Error> {
    let mut journal = Journal::default();
    let mut run = Run { gate, progress };
    match steps(plan, env, &mut journal, &mut run) {
        Ok(()) => {
            run.report(3, "", 0.5);
            journal.commit();
            run.report(3, "", 1.0);
            Ok(())
        }
        Err(stop) => {
            let rollback = journal.rollback(env.registry);
            Err(match stop {
                Stop::Cancelled => Error::Cancelled { rollback },
                Stop::Io(e) => Error::Failed { message: crate::error_text(&e), rollback },
            })
        }
    }
}

fn steps(plan: &Plan, env: &mut Env, journal: &mut Journal, run: &mut Run) -> Result<(), Stop> {
    copy_files(plan, env.pace, journal, run)?;
    shortcuts(plan, env, journal, run)?;
    register(plan, env, journal, run)?;
    // Step 4 is the last chance to cancel. `install` commits once it returns.
    let t3 = Instant::now();
    run.check()?;
    run.report(3, "", 0.0);
    run.wait_until(t3 + env.pace)
}

/// Step 1 copies the files, slowed down so that the step takes at least three times `pace`.
fn copy_files(plan: &Plan, pace: Duration, journal: &mut Journal, run: &mut Run) -> Result<(), Stop> {
    let t0 = Instant::now();
    let budget = pace * 3;
    run.report(0, "", 0.0);
    journal.create_dir(&plan.dir)?;
    let total = plan.total_bytes().max(1);
    let mut done = 0u64;
    let files = plan
        .files
        .iter()
        .map(|f| (f.name.as_str(), &f.data[..]))
        .chain([(UNINSTALLER, &plan.uninstaller[..])]);
    for (name, data) in files {
        run.check()?;
        let path = plan.dir.join(name);
        journal.make_room(&path)?;
        let mut out = fs::File::create(&path).map_err(|e| with_path(e, &path))?;
        for chunk in data.chunks(256 * 1024) {
            out.write_all(chunk).map_err(|e| with_path(e, &path))?;
            done += chunk.len() as u64;
            run.report(0, name, done as f32 / total as f32);
            run.wait_until(t0 + budget.mul_f64(done as f64 / total as f64))?;
        }
        out.sync_all().map_err(|e| with_path(e, &path))?;
    }
    Ok(())
}

/// Step 2 creates the chosen shortcuts and removes the others, which a previous install may
/// have left.
fn shortcuts(plan: &Plan, env: &mut Env, journal: &mut Journal, run: &mut Run) -> Result<(), Stop> {
    let t1 = Instant::now();
    run.check()?;
    let target = plan.dir.join(APP_EXE);
    let links = [
        (env.dirs.start_menu_shortcut(plan.scope), plan.start_menu),
        (env.dirs.desktop_shortcut(plan.scope), plan.desktop),
    ];
    for (i, (link, wanted)) in links.iter().enumerate() {
        let name = link.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        run.report(1, &name, i as f32 / 2.0);
        if *wanted {
            if let Some(parent) = link.parent() {
                journal.create_dir(parent)?;
            }
            journal.make_room(link)?;
            env.shortcuts.create(link, &target, &plan.dir, brand::TAGLINE).map_err(|e| with_path(e, link))?;
        } else {
            journal.remove(link)?;
        }
    }
    run.report(1, "", 1.0);
    run.wait_until(t1 + env.pace)
}

/// Step 3 registers the file types if chosen, or takes away those of a previous install. Then it
/// writes the uninstall entry that Windows lists under Apps, which records the file types too.
fn register(plan: &Plan, env: &mut Env, journal: &mut Journal, run: &mut Run) -> Result<(), Stop> {
    let t2 = Instant::now();
    run.check()?;
    let root = plan.scope.root();
    run.report(2, "", 0.0);
    let earlier = assoc::recorded(env.registry, root);
    let (ops, file_types) = if plan.file_types {
        assoc::register(env.registry, root, &plan.dir, earlier.as_ref())?
    } else {
        let ops = match &earlier {
            Some(r) => assoc::unregister(env.registry, root, r)?,
            None => Vec::new(),
        };
        (ops, assoc::Record::default())
    };
    for op in &ops {
        journal.registry_op(env.registry, root, op)?;
    }
    run.report(2, "", 0.5);
    let old = env.registry.read(root, UNINSTALL_KEY).map_err(|e| registry_error(e, root, UNINSTALL_KEY))?;
    journal.entry_replaced(root, old);
    let info = EntryInfo {
        scope: plan.scope,
        dir: &plan.dir,
        version: brand::VERSION,
        size_bytes: plan.total_bytes(),
        install_date: &plan.install_date,
        url: brand::REPO_URL,
        publisher: PUBLISHER,
        display_name: brand::APP_NAME,
        file_types: &file_types,
    };
    env.registry
        .write(root, UNINSTALL_KEY, &registry::uninstall_entry(&info))
        .map_err(|e| registry_error(e, root, UNINSTALL_KEY))?;
    run.report(2, "", 1.0);
    run.wait_until(t2 + env.pace)
}

/// The text of `install-defaults.json`.
fn install_defaults_json(check_updates_at_start: bool) -> String {
    format!("{{\"check_updates_at_start\": {check_updates_at_start}}}\n")
}

/// Saves the update-check choice from the Done screen next to the app, which follows it until the
/// user changes the setting. The file is written under a temporary name and then renamed, so the
/// app never reads half a file.
pub fn write_install_defaults(dir: &Path, check_updates_at_start: bool) -> io::Result<()> {
    let path = dir.join(INSTALL_DEFAULTS);
    let temp = dir.join(format!("{INSTALL_DEFAULTS}.new"));
    fs::write(&temp, install_defaults_json(check_updates_at_start))
        .and_then(|()| fs::rename(&temp, &path))
        .map_err(|e| {
            let _ = fs::remove_file(&temp);
            with_path(e, &path)
        })
}

/// Reads the update-check choice of a previous install. The Done screen starts from it on an
/// upgrade.
pub fn read_install_defaults(dir: &Path) -> Option<bool> {
    let text = fs::read_to_string(dir.join(INSTALL_DEFAULTS)).ok()?;
    serde_json::from_str::<serde_json::Value>(&text).ok()?.get("check_updates_at_start")?.as_bool()
}

#[cfg(test)]
mod tests;
