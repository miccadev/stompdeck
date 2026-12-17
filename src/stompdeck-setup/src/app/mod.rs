// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — installer state and flow
// Copyright (C) 2026 Micca Dev
//
// The installer window's state and the flow between its screens. The screens are painted in
// `screens`, and this module reacts to what they report.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{self, Key, ViewportCommand};
use stompdeck_look::brand;
use stompdeck_look::theme;
use stompdeck_setup::install::{self, Progress};
use stompdeck_setup::paths::{self, KnownDirs, Scope};
use stompdeck_setup::payload::APP_EXE;
use stompdeck_setup::registry::{self, Existing};
use stompdeck_setup::uninstall::Outcome;
use stompdeck_setup::win::{self, Elevated, WinRegistry};
use stompdeck_setup::winver::WindowsVersion;

use crate::{EXIT_INSTALLED, EXIT_OPEN_APP, EXIT_VISIT_REPO, ElevatedArgs, Mode, UNINSTALL_TITLE};

mod work;

use work::{Carried, Shared};

/// Shortest time each install or removal step stays on screen, so that it can be read.
const PACE: Duration = Duration::from_millis(300);
/// How long the app gets to close by itself before it is ended.
const CLOSE_GRACE: Duration = Duration::from_secs(8);

/// The screen the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Screen {
    /// Windows is older than 11, so nothing is installed.
    Unsupported,
    /// The same or a newer version is installed, so offer Repair or Uninstall.
    AlreadyInstalled,
    /// The licence, to be agreed to.
    Licence,
    /// Choose who for, the folder, shortcuts and file types.
    Location,
    /// Files being copied, with a progress bar.
    Installing,
    /// The install finished, with a few last choices.
    Done,
    /// The uninstall's first screen, saying what is removed and what is kept.
    Confirm,
    /// Files being removed, with a progress bar.
    Removing,
    /// The uninstall finished or found nothing to remove.
    Removed,
}

/// The choice on the Repair or Uninstall screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    /// Install the carried version again over the installed one.
    Repair,
    /// Remove the installed copy.
    Uninstall,
}

/// What Next does on the Repair or Uninstall screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChoiceStep {
    /// Reinstall in this window.
    Repair,
    /// Reinstall in the administrator copy while this window waits hidden.
    RepairAsAdmin,
    /// The uninstall screens in this window.
    Uninstall,
    /// Run the uninstaller with administrator rights while this window waits hidden.
    UninstallAsAdmin,
}

/// What Next does on the Repair or Uninstall screen. An install for all users needs administrator
/// rights first, whichever is chosen.
fn choice_step(choice: Choice, scope: Scope, elevated: bool) -> ChoiceStep {
    let admin = scope == Scope::AllUsers && !elevated;
    match (choice, admin) {
        (Choice::Repair, false) => ChoiceStep::Repair,
        (Choice::Repair, true) => ChoiceStep::RepairAsAdmin,
        (Choice::Uninstall, false) => ChoiceStep::Uninstall,
        (Choice::Uninstall, true) => ChoiceStep::UninstallAsAdmin,
    }
}

/// What a close request from Windows, such as Alt+F4 or Close on the taskbar, does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseRequest {
    /// Nothing is running, so the window closes.
    Allow,
    /// An install is running. The window stays and asks whether to cancel and roll it back.
    AskToCancel,
    /// A removal is running. The window stays until it has finished.
    Refuse,
}

/// Answers a close request on `screen`, with `busy` set while the worker runs. Closing the window
/// would end the program and the worker with it, half way and without a rollback.
fn close_request(screen: Screen, busy: bool) -> CloseRequest {
    match (screen, busy) {
        (_, false) => CloseRequest::Allow,
        (Screen::Installing, true) => CloseRequest::AskToCancel,
        (_, true) => CloseRequest::Refuse,
    }
}

/// What a screen reports back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// Cancel, the close button or Esc.
    Cancel,
    /// On to the following screen.
    Next,
    /// Back to the previous screen.
    Back,
    /// Install on the Location screen.
    Install,
    /// The Browse button next to the folder field.
    Browse,
    /// Close on a final screen. On Done it also runs the ticked actions.
    Close,
    /// Uninstall on the Confirm screen.
    Uninstall,
    /// The answer to the cancel question, true to stop the install.
    StopInstall(bool),
}

/// The installer window, with the screen shown, the user's choices and the state of the work.
pub(crate) struct SetupApp {
    /// What the program was started to do.
    pub(crate) mode: Mode,
    /// The screen shown.
    pub(crate) screen: Screen,
    /// The Windows folders the install uses.
    pub(crate) dirs: KnownDirs,
    /// The app's files carried in this program, read at start.
    pub(crate) carried: Carried,
    /// The licence was agreed to.
    pub(crate) agree: bool,
    /// For this user or for all users.
    pub(crate) scope: Scope,
    /// The text of the folder field.
    pub(crate) folder: String,
    folder_edited: bool,
    /// Make a Start menu shortcut.
    pub(crate) start_menu: bool,
    /// Make a desktop shortcut.
    pub(crate) desktop: bool,
    /// Open .rp360p and .rp360b files with the app.
    pub(crate) file_types: bool,
    /// The copy found installed, if any.
    pub(crate) existing: Option<Existing>,
    /// The Windows version found when it is too old.
    pub(crate) old_windows: Option<WindowsVersion>,
    /// The choice on the Repair or Uninstall screen.
    pub(crate) choice: Choice,
    /// The install runs as a repair, which has its own step labels.
    pub(crate) repair: bool,
    /// The folder's drive and its free bytes, checked again when the drive changes.
    pub(crate) free: Option<(String, u64)>,
    /// The drive `free` was read for.
    free_for: Option<String>,
    /// The app in the chosen or installed folder is running.
    pub(crate) app_running: bool,
    running_checked: f64,
    /// A problem line for the Location or the Repair or Uninstall screen.
    pub(crate) note: Option<String>,
    shared: Arc<Mutex<Shared>>,
    gate: Arc<install::Gate>,
    /// Where the running install or removal is.
    pub(crate) progress: Progress,
    /// The worker is running.
    pub(crate) busy: bool,
    /// The cancel question is open, and the worker is held until it is answered.
    pub(crate) confirm_cancel: bool,
    /// Cancel was confirmed and the worker is taking everything back.
    pub(crate) cancelling: bool,
    /// Why the install failed, shown on the Installing screen.
    pub(crate) failure: Option<String>,
    /// Where the app was installed. The Done screen opens it from there.
    pub(crate) installed_dir: PathBuf,
    /// Who the install was for.
    pub(crate) installed_scope: Scope,
    /// Open the app when the Done screen closes.
    pub(crate) open_app: bool,
    /// Open the repository page when the Done screen closes.
    pub(crate) visit_repo: bool,
    /// Whether the app checks for updates at start, chosen on the Done screen.
    pub(crate) check_updates: bool,
    /// Remove the settings and log as well, chosen on the Confirm screen.
    pub(crate) remove_settings: bool,
    /// What the uninstall did.
    pub(crate) outcome: Option<Outcome>,
    /// The uninstall found nothing to remove. The Removed screen says so and nothing is touched.
    pub(crate) not_installed: bool,
    elevation: Option<Receiver<Elevated>>,
    exit: Arc<AtomicU32>,
    /// Screenshot mode, in which nothing runs and nothing on the computer changes.
    pub(crate) preview: bool,
}

fn idle_progress(steps: u8) -> Progress {
    Progress { step: 1, steps, next: "", file: String::new(), fraction: 0.0 }
}

impl SetupApp {
    /// Sets up the window and looks at what is installed already.
    pub(crate) fn new(ctx: &egui::Context, mode: Mode, exit: Arc<AtomicU32>) -> Self {
        theme::install_fonts(ctx);
        theme::install_style(ctx);
        let dirs = win::known_dirs().unwrap_or_else(|_| fallback_dirs());
        let mut app = Self::blank(mode.clone(), dirs, exit, false);
        match mode {
            Mode::Setup => {
                // Check the Windows version first. On an older one nothing else is looked at.
                if let Some(v) = win::windows_version().filter(|v| !v.supported()) {
                    app.old_windows = Some(v);
                    app.screen = Screen::Unsupported;
                    return app;
                }
                app.carried = Carried::load();
                app.existing = registry::find_existing(&WinRegistry);
                if let Some(e) = app.existing.clone() {
                    app.scope = e.scope;
                    app.folder = e.dir.display().to_string();
                    app.desktop = app.dirs.desktop_shortcut(e.scope).exists();
                    app.file_types = e.file_types_for_upgrade();
                }
                // A repair keeps the folder, scope, desktop shortcut and file types it finds,
                // and puts back the Start menu entry.
                if registry::install_state(app.existing.clone(), brand::VERSION)
                    .repair_or_uninstall()
                    .is_some()
                {
                    app.screen = Screen::AlreadyInstalled;
                }
            }
            Mode::Elevated(args) => {
                app.carried = Carried::load();
                app.repair = args.repair;
                app.scope = Scope::AllUsers;
                app.folder = args.dir.display().to_string();
                app.start_menu = args.start_menu;
                app.desktop = args.desktop;
                app.file_types = args.file_types;
                app.start_install(ctx);
            }
            Mode::Uninstall { scope } => {
                app.scope = scope;
                let own_exe = std::env::current_exe().ok();
                match registry::uninstall_dir(&WinRegistry, scope, own_exe.as_deref()) {
                    Some(dir) => {
                        app.folder = dir.display().to_string();
                        app.screen = Screen::Confirm;
                    }
                    None => {
                        app.not_installed = true;
                        app.screen = Screen::Removed;
                    }
                }
            }
        }
        app
    }

    /// A window with every choice at its default and nothing loaded.
    pub(crate) fn blank(mode: Mode, dirs: KnownDirs, exit: Arc<AtomicU32>, preview: bool) -> Self {
        let folder = dirs.default_dir(Scope::User).display().to_string();
        let steps = if matches!(mode, Mode::Uninstall { .. }) { 3 } else { 4 };
        SetupApp {
            mode,
            screen: Screen::Licence,
            carried: Carried { files: None, stub: Vec::new(), problem: None, size: 0 },
            agree: false,
            scope: Scope::User,
            folder,
            folder_edited: false,
            start_menu: true,
            desktop: false,
            file_types: true,
            existing: None,
            old_windows: None,
            choice: Choice::Repair,
            repair: false,
            free: None,
            free_for: None,
            app_running: false,
            running_checked: -10.0,
            note: None,
            shared: Arc::default(),
            gate: Arc::default(),
            progress: idle_progress(steps),
            busy: false,
            confirm_cancel: false,
            cancelling: false,
            failure: None,
            installed_dir: PathBuf::new(),
            installed_scope: Scope::User,
            open_app: true,
            visit_repo: false,
            check_updates: true,
            remove_settings: false,
            outcome: None,
            not_installed: false,
            elevation: None,
            exit,
            dirs,
            preview,
        }
    }

    /// The window was started to uninstall.
    pub(crate) fn is_uninstall(&self) -> bool {
        matches!(self.mode, Mode::Uninstall { .. })
    }

    /// Sets who the app is for. The folder follows unless the user typed one.
    pub(crate) fn set_scope(&mut self, scope: Scope) {
        if self.scope == scope {
            return;
        }
        self.scope = scope;
        self.note = None;
        if !self.folder_edited {
            self.folder = match &self.existing {
                Some(e) if e.scope == scope => e.dir.display().to_string(),
                _ => self.dirs.default_dir(scope).display().to_string(),
            };
        }
    }

    /// Called when the user edits the folder, which then stops following the scope.
    pub(crate) fn folder_typed(&mut self) {
        self.folder_edited = true;
        self.note = None;
    }

    /// Why the folder cannot be used, if it cannot.
    pub(crate) fn folder_problem(&self) -> Option<&'static str> {
        paths::check_folder(&self.install_dir(), &self.dirs).err().map(|p| p.message())
    }

    /// Free space on the folder's drive, read again only when the drive changes, not on every
    /// key typed in the folder field.
    fn refresh_free(&mut self) {
        if self.preview {
            return;
        }
        let drive = paths::drive_of(&self.install_dir());
        if drive == self.free_for {
            return;
        }
        self.free_for = drive.clone();
        self.free = drive.and_then(|d| {
            let free = win::free_bytes(Path::new(&format!("{d}\\")))?;
            Some((d, free))
        });
    }

    /// Checks once a second whether the app in the folder is running.
    fn refresh_running(&mut self, now: f64) {
        if self.preview || now - self.running_checked < 1.0 {
            return;
        }
        self.running_checked = now;
        let exe = self.install_dir().join(APP_EXE);
        self.app_running = exe.is_file() && win::is_running(&exe);
    }

    /// The install folder as typed in the folder field.
    fn install_dir(&self) -> PathBuf {
        paths::folder_from_text(&self.folder)
    }

    /// Install pressed on the Location screen.
    fn install_pressed(&mut self, ctx: &egui::Context) {
        if let Some(why) = self.folder_problem() {
            self.note = Some(why.to_owned());
            return;
        }
        if self.carried.files.is_none() {
            return;
        }
        if self.scope == Scope::AllUsers && !win::is_elevated() {
            // A second copy with administrator rights does the install while this one waits hidden.
            let at = ctx.input(|i| i.viewport().outer_rect).map(|r| (r.left(), r.top()));
            let args = ElevatedArgs {
                dir: self.install_dir(),
                start_menu: self.start_menu,
                desktop: self.desktop,
                file_types: self.file_types,
                repair: self.repair,
                at,
            };
            self.run_as_admin(ctx, args.to_args());
            return;
        }
        self.start_install(ctx);
    }
    /// Next on the Repair or Uninstall screen.
    fn choice_made(&mut self, ctx: &egui::Context) {
        let Some(e) = self.existing.clone() else { return };
        self.note = None;
        self.scope = e.scope;
        self.folder = e.dir.display().to_string();
        match choice_step(self.choice, e.scope, win::is_elevated()) {
            ChoiceStep::Repair | ChoiceStep::RepairAsAdmin => {
                self.repair = true;
                self.start_menu = true;
                self.file_types = e.file_types_for_repair();
                self.install_pressed(ctx);
            }
            ChoiceStep::Uninstall => {
                self.mode = Mode::Uninstall { scope: e.scope };
                self.progress = idle_progress(3);
                self.screen = Screen::Confirm;
                ctx.send_viewport_cmd(ViewportCommand::Title(UNINSTALL_TITLE.into()));
            }
            ChoiceStep::UninstallAsAdmin => {
                self.run_as_admin(ctx, crate::admin_uninstall_args());
            }
        }
    }
    /// Keeps the window open while the worker runs, even when Windows asks it to close.
    fn on_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        match close_request(self.screen, self.busy) {
            CloseRequest::Allow => {}
            CloseRequest::AskToCancel => {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.handle(ctx, Action::Cancel);
            }
            CloseRequest::Refuse => ctx.send_viewport_cmd(ViewportCommand::CancelClose),
        }
    }

    fn close(&mut self, ctx: &egui::Context, code: u32) {
        self.exit.store(code, Ordering::Relaxed);
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    /// Close on the Done screen. Saves the update-check choice and, if `run` is set, runs the
    /// ticked actions.
    fn finish_install(&mut self, ctx: &egui::Context, run: bool) {
        // The app reads this at its first start. If it cannot be written, the app falls back to
        // checking, which is no reason to keep the user here.
        let _ = install::write_install_defaults(&self.installed_dir, self.check_updates);
        let mut code = EXIT_INSTALLED;
        if run {
            if self.open_app {
                code |= EXIT_OPEN_APP;
            }
            if self.visit_repo {
                code |= EXIT_VISIT_REPO;
            }
        }
        if !matches!(self.mode, Mode::Elevated(_)) {
            // The normal-user window acts itself. The administrator copy leaves it to that window.
            if code & EXIT_OPEN_APP != 0 {
                open_app(&self.installed_dir);
            }
            if code & EXIT_VISIT_REPO != 0 {
                win::open_url(brand::REPO_URL);
            }
        }
        self.close(ctx, code);
    }

    fn finish_uninstall(&mut self, ctx: &egui::Context) {
        if let Some(own) = self.outcome.as_ref().and_then(|o| o.delete_after_exit.clone()) {
            let dir = own.parent().map(Path::to_path_buf).unwrap_or_default();
            let _ = win::delete_after_exit(&own, &dir, &self.dirs.windows);
        }
        self.close(ctx, 0);
    }

    fn handle(&mut self, ctx: &egui::Context, action: Action) {
        if self.preview {
            return;
        }
        match (self.screen, action) {
            // Nothing was installed.
            (Screen::Unsupported, Action::Close | Action::Cancel) => self.close(ctx, 1),
            (Screen::AlreadyInstalled, Action::Next) => self.choice_made(ctx),
            (Screen::Licence, Action::Next) if self.agree => self.screen = Screen::Location,
            (
                Screen::AlreadyInstalled | Screen::Licence | Screen::Location | Screen::Confirm,
                Action::Cancel,
            ) => self.close(ctx, 0),
            (Screen::Location, Action::Back) => self.screen = Screen::Licence,
            (Screen::Location, Action::Install) => self.install_pressed(ctx),
            (Screen::Location, Action::Browse) => {
                if let Some(dir) = win::pick_folder(&self.install_dir()) {
                    // A folder chosen by the user gets the app's own folder inside it, unless
                    // it is already one.
                    let dir = if dir
                        .file_name()
                        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(paths::FOLDER_NAME))
                    {
                        dir
                    } else {
                        dir.join(paths::FOLDER_NAME)
                    };
                    self.folder = dir.display().to_string();
                    self.folder_typed();
                }
            }
            // The install waits while the question is open.
            (Screen::Installing, Action::Cancel) if self.busy => {
                self.confirm_cancel = true;
                self.gate.hold(true);
            }
            (Screen::Installing, Action::StopInstall(stop)) => {
                self.confirm_cancel = false;
                if stop && self.busy {
                    self.cancelling = true;
                    self.gate.cancel();
                }
                self.gate.hold(false);
            }
            (Screen::Installing, Action::Close | Action::Cancel) if !self.busy => self.close(ctx, 1),
            (Screen::Done, Action::Close) => self.finish_install(ctx, true),
            (Screen::Done, Action::Cancel) => self.finish_install(ctx, false),
            (Screen::Confirm, Action::Uninstall) => self.start_uninstall(ctx),
            (Screen::Removing, Action::Close | Action::Cancel) if !self.busy => self.close(ctx, 1),
            (Screen::Removed, Action::Close | Action::Cancel) => self.finish_uninstall(ctx),
            _ => {}
        }
    }

    /// Enter and Esc for the current screen, with `typing` set while a text field has the
    /// keyboard. The arrow keys move the choice on the Repair or Uninstall screen.
    fn keys(&mut self, ctx: &egui::Context, typing: bool) -> Option<Action> {
        let (enter, esc) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if self.screen == Screen::AlreadyInstalled {
            ctx.input(|i| {
                if i.key_pressed(Key::ArrowUp) {
                    self.choice = Choice::Repair;
                } else if i.key_pressed(Key::ArrowDown) {
                    self.choice = Choice::Uninstall;
                }
            });
        }
        if self.confirm_cancel {
            return esc.then_some(Action::StopInstall(false));
        }
        if esc {
            return Some(Action::Cancel);
        }
        if !enter || typing {
            return None;
        }
        match self.screen {
            Screen::AlreadyInstalled => Some(Action::Next),
            Screen::Licence if self.agree => Some(Action::Next),
            Screen::Location if self.carried.files.is_some() => Some(Action::Install),
            Screen::Unsupported | Screen::Done | Screen::Removed => Some(Action::Close),
            Screen::Confirm => Some(Action::Uninstall),
            _ => None,
        }
    }
}

impl eframe::App for SetupApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_work(ctx);
        self.poll_elevation(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.on_close_request(&ctx);
        let now = ctx.input(|i| i.time);
        if matches!(self.screen, Screen::AlreadyInstalled | Screen::Location | Screen::Confirm) {
            self.refresh_running(now);
            self.refresh_free();
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        let action = crate::screens::show(self, ui);
        let typing = ctx.memory(|m| m.focused()).is_some_and(|id| id == crate::screens::folder_field_id());
        if let Some(a) = action.or_else(|| self.keys(&ctx, typing)) {
            self.handle(&ctx, a);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::from(theme::p().bg0).to_array()
    }
}

/// Starts the installed app as the current user.
fn open_app(dir: &Path) {
    let _ = std::process::Command::new(dir.join(APP_EXE)).current_dir(dir).spawn();
}

/// Folders to use if Windows cannot name its own. That should never happen, but it keeps the
/// window usable.
pub(crate) fn fallback_dirs() -> KnownDirs {
    let env = |k: &str, d: &str| PathBuf::from(std::env::var_os(k).unwrap_or_else(|| d.into()));
    let local = env("LOCALAPPDATA", r"C:\Users\Default\AppData\Local");
    let appdata = env("APPDATA", r"C:\Users\Default\AppData\Roaming");
    let programs = r"Microsoft\Windows\Start Menu\Programs";
    KnownDirs {
        user_programs: appdata.join(programs),
        common_programs: env("ProgramData", r"C:\ProgramData").join(programs),
        user_desktop: env("USERPROFILE", r"C:\Users\Default").join("Desktop"),
        common_desktop: env("PUBLIC", r"C:\Users\Public").join("Desktop"),
        program_files: env("ProgramFiles", r"C:\Program Files"),
        windows: env("SystemRoot", r"C:\Windows"),
        local_app_data: local,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Repair and Uninstall go on in this window for a per-user install. An install for all users
    /// asks for administrator rights first, unless the setup has them already.
    #[test]
    fn next_on_the_repair_or_uninstall_screen() {
        use ChoiceStep::*;
        let cases = [
            (Choice::Repair, Scope::User, false, Repair),
            (Choice::Repair, Scope::User, true, Repair),
            (Choice::Repair, Scope::AllUsers, false, RepairAsAdmin),
            (Choice::Repair, Scope::AllUsers, true, Repair),
            (Choice::Uninstall, Scope::User, false, Uninstall),
            (Choice::Uninstall, Scope::User, true, Uninstall),
            (Choice::Uninstall, Scope::AllUsers, false, UninstallAsAdmin),
            (Choice::Uninstall, Scope::AllUsers, true, Uninstall),
        ];
        for (choice, scope, elevated, want) in cases {
            assert_eq!(
                choice_step(choice, scope, elevated),
                want,
                "{choice:?} {scope:?} elevated {elevated}"
            );
        }
    }

    /// Alt+F4 or Close on the taskbar must not end the worker half way. During an install the
    /// window asks whether to cancel and roll back, during a removal it refuses, and otherwise it
    /// closes.
    #[test]
    fn a_close_request_never_ends_running_work() {
        use CloseRequest::*;
        for screen in [Screen::Licence, Screen::Location, Screen::Installing, Screen::Done, Screen::Removing]
        {
            assert_eq!(close_request(screen, false), Allow, "{screen:?}");
        }
        assert_eq!(close_request(Screen::Installing, true), AskToCancel);
        assert_eq!(close_request(Screen::Removing, true), Refuse);

        // In the window itself the close is cancelled and the question opens.
        let mut app = crate::shot::preview("installing").expect("installing preview");
        app.preview = false;
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        let viewport = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.events.push(egui::ViewportEvent::Close);
        let mut out = ctx.run_ui(input, |ui| app.on_close_request(ui.ctx()));
        out.textures_delta.clear();
        let commands = &out.viewport_output[&egui::ViewportId::ROOT].commands;
        assert!(commands.contains(&ViewportCommand::CancelClose), "{commands:?}");
        assert!(app.confirm_cancel, "the Cancel question is open");
    }

    /// The screen opens on Repair, and the arrow keys and Enter work on it.
    #[test]
    fn repair_is_the_default_and_keys_move_the_choice() {
        let mut app = crate::shot::preview("repair").expect("repair preview");
        assert_eq!((app.screen, app.choice), (Screen::AlreadyInstalled, Choice::Repair));
        let ctx = egui::Context::default();
        let key = |k: Key| egui::RawInput {
            events: vec![egui::Event::Key {
                key: k,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
            ..Default::default()
        };
        let mut got = None;
        let mut out = ctx.run_ui(key(Key::ArrowDown), |ui| got = app.keys(ui.ctx(), false));
        out.textures_delta.clear();
        assert_eq!((app.choice, got), (Choice::Uninstall, None));
        let mut out = ctx.run_ui(key(Key::ArrowUp), |ui| got = app.keys(ui.ctx(), false));
        out.textures_delta.clear();
        assert_eq!(app.choice, Choice::Repair);
        let mut out = ctx.run_ui(key(Key::Enter), |ui| got = app.keys(ui.ctx(), false));
        out.textures_delta.clear();
        assert_eq!(got, Some(Action::Next));
        let mut out = ctx.run_ui(key(Key::Escape), |ui| got = app.keys(ui.ctx(), false));
        out.textures_delta.clear();
        assert_eq!(got, Some(Action::Cancel));
    }
}
