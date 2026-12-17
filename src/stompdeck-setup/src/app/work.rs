// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — the installer's work in the background
// Copyright (C) 2026 Micca Dev
//
// Runs the install and the removal on a worker thread once any running copy of the app is closed,
// and waits for the administrator copy that does an install for all users. The window polls both
// every frame.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::PathBuf;
use std::sync::mpsc;

use eframe::egui::{self, ViewportCommand};
use stompdeck_look::brand;
use stompdeck_setup::install::{self, Env, Plan, Progress};
use stompdeck_setup::payload::{self, APP_EXE};
use stompdeck_setup::uninstall::{self, Outcome};
use stompdeck_setup::win::{self, Elevated, ShellLinks, WinRegistry};

use super::{CLOSE_GRACE, PACE, Screen, SetupApp, idle_progress, open_app};
use crate::{EXIT_INSTALLED, EXIT_OPEN_APP, EXIT_VISIT_REPO};

/// The app files this program carries.
pub(crate) struct Carried {
    /// The files, or `None` when they cannot be read.
    pub(crate) files: Option<Vec<payload::File>>,
    /// The program without the files, written out as the uninstaller.
    pub(crate) stub: Vec<u8>,
    /// Why there are no files, such as a damaged download or a build without them.
    pub(crate) problem: Option<String>,
    /// Bytes the install writes.
    pub(crate) size: u64,
}

impl Carried {
    /// Reads the files appended to this program.
    pub(super) fn load() -> Self {
        let exe = std::env::current_exe().and_then(std::fs::read);
        let exe = match exe {
            Ok(b) => b,
            Err(e) => {
                return Carried {
                    files: None,
                    stub: Vec::new(),
                    problem: Some(format!(
                        "The installer file could not be opened: {}.",
                        stompdeck_setup::error_text(&e)
                    )),
                    size: 0,
                };
            }
        };
        let (files, stub, problem) = match payload::split(&exe) {
            Ok(parts) => {
                let stub = parts.stub.to_vec();
                match parts.packed.map(payload::unpack) {
                    Some(Ok(files)) => (Some(files), stub, None),
                    Some(Err(e)) => (None, stub, Some(e)),
                    None => (
                        None,
                        stub,
                        Some("This setup program does not contain the app, so it cannot install it.".into()),
                    ),
                }
            }
            Err(e) => (None, exe, Some(e)),
        };
        let size =
            files.as_ref().map_or(0, |f| f.iter().map(|f| f.data.len() as u64).sum()) + stub.len() as u64;
        Carried { files, stub, problem, size }
    }
}

/// What the worker thread shares with the window.
#[derive(Default)]
pub(crate) struct Shared {
    /// The latest progress, taken by the window.
    pub(crate) progress: Option<Progress>,
    /// The result once the work has finished.
    pub(crate) done: Option<WorkDone>,
}

/// How the work ended.
pub(crate) enum WorkDone {
    /// The install finished, failed or was cancelled.
    Installed(Result<(), install::Error>),
    /// The removal finished, with what it did.
    Removed(Outcome),
    /// The running app could not be closed.
    NotClosed(String),
}

impl SetupApp {
    /// Runs a copy of this program with administrator rights and waits for it hidden.
    /// [`Self::poll_elevation`] takes over when it ends.
    pub(super) fn run_as_admin(&mut self, ctx: &egui::Context, args: String) {
        let (tx, rx) = mpsc::channel();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(win::run_elevated(&args));
            c.request_repaint();
        });
        self.elevation = Some(rx);
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    }

    /// Starts installing on a worker thread.
    pub(super) fn start_install(&mut self, ctx: &egui::Context) {
        let Some(files) = self.carried.files.clone() else {
            self.screen = Screen::Installing;
            self.failure = self.carried.problem.clone();
            return;
        };
        let dir = self.install_dir();
        self.check_updates = install::read_install_defaults(&dir).unwrap_or(true);
        self.installed_dir = dir.clone();
        self.installed_scope = self.scope;
        self.screen = Screen::Installing;
        self.busy = true;
        self.progress = idle_progress(4);
        let plan = Plan {
            scope: self.scope,
            dir,
            start_menu: self.start_menu,
            desktop: self.desktop,
            file_types: self.file_types,
            files,
            uninstaller: self.carried.stub.clone(),
            install_date: win::today(),
        };
        let (dirs, gate) = (self.dirs.clone(), self.gate.clone());
        self.spawn_work(ctx, plan.dir.clone(), move |progress| {
            let (mut reg, mut links) = (WinRegistry, ShellLinks);
            let mut env = Env { dirs: &dirs, registry: &mut reg, shortcuts: &mut links, pace: PACE };
            WorkDone::Installed(install::install(&plan, &mut env, &gate, progress))
        });
    }

    /// Starts removing on a worker thread.
    pub(super) fn start_uninstall(&mut self, ctx: &egui::Context) {
        self.screen = Screen::Removing;
        self.busy = true;
        self.progress = idle_progress(3);
        let plan = uninstall::Plan {
            scope: self.scope,
            dir: self.install_dir(),
            remove_settings: self.remove_settings,
            own_exe: std::env::current_exe().ok(),
        };
        let dirs = self.dirs.clone();
        self.spawn_work(ctx, plan.dir.clone(), move |progress| {
            WorkDone::Removed(uninstall::uninstall(&plan, &dirs, &mut WinRegistry, PACE, progress))
        });
    }

    /// Runs `work` on a worker thread once the app in `dir` is closed, reporting to
    /// [`Self::poll_work`]. Explorer then hears that the file types may have changed, even after a
    /// rollback, which may have changed them back.
    fn spawn_work(
        &self,
        ctx: &egui::Context,
        dir: PathBuf,
        work: impl FnOnce(&mut dyn FnMut(&Progress)) -> WorkDone + Send + 'static,
    ) {
        let (shared, c) = (self.shared.clone(), ctx.clone());
        std::thread::spawn(move || {
            // The shortcuts are made through COM.
            win::com_init();
            let done = match win::close_app(&dir.join(APP_EXE), CLOSE_GRACE) {
                Err(e) => WorkDone::NotClosed(e),
                Ok(()) => {
                    let done = work(&mut |p| {
                        if let Ok(mut s) = shared.lock() {
                            s.progress = Some(p.clone());
                        }
                        c.request_repaint();
                    });
                    win::file_types_changed();
                    done
                }
            };
            if let Ok(mut s) = shared.lock() {
                s.done = Some(done);
            }
            c.request_repaint();
        });
    }

    /// Picks up what the worker reported.
    pub(super) fn poll_work(&mut self, ctx: &egui::Context) {
        let (progress, done) = match self.shared.lock() {
            Ok(mut s) => (s.progress.take(), s.done.take()),
            Err(_) => return,
        };
        if let Some(p) = progress {
            self.progress = p;
        }
        let Some(done) = done else { return };
        self.busy = false;
        self.confirm_cancel = false;
        match done {
            WorkDone::Installed(Ok(())) => self.screen = Screen::Done,
            WorkDone::Installed(Err(install::Error::Cancelled { rollback: Ok(()) })) => self.close(ctx, 0),
            WorkDone::Installed(Err(install::Error::Cancelled { rollback: Err(e) })) => {
                self.failure = Some(format!("Cancelled. Some changes could not be taken back: {e}."));
            }
            WorkDone::Installed(Err(install::Error::Failed { message, rollback })) => {
                self.failure = Some(match rollback {
                    Ok(()) => format!("The installation failed: {message}. Nothing was changed."),
                    Err(e) => format!(
                        "The installation failed: {message}. Some changes could not be taken back: {e}."
                    ),
                });
            }
            WorkDone::Removed(outcome) => {
                self.outcome = Some(outcome);
                self.screen = Screen::Removed;
            }
            WorkDone::NotClosed(e) => self.failure = Some(e),
        }
    }

    /// Handles the end of the administrator copy, or Windows refusing to start it.
    pub(super) fn poll_elevation(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.elevation else { return };
        let Ok(result) = rx.try_recv() else { return };
        self.elevation = None;
        match result {
            Elevated::Exited(code) => {
                if code & EXIT_INSTALLED != 0 {
                    let dir = self.install_dir();
                    if code & EXIT_OPEN_APP != 0 {
                        open_app(&dir);
                    }
                    if code & EXIT_VISIT_REPO != 0 {
                        win::open_url(brand::REPO_URL);
                    }
                }
                self.close(ctx, 0);
            }
            Elevated::Declined => {
                self.note = Some(if self.screen == Screen::AlreadyInstalled {
                    "Windows did not give administrator rights. Press Next to ask again.".into()
                } else {
                    "Windows did not give administrator rights. Press Install to ask again, or choose \u{201c}Only for me\u{201d}.".into()
                });
                ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            }
            Elevated::Failed(e) => {
                self.note = Some(format!("The installer could not start with administrator rights: {e}."));
                ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            }
        }
    }
}
