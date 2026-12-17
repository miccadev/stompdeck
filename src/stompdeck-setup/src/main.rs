// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — installer and uninstaller program
// Copyright (C) 2026 Micca Dev
//
// Installs Stompdeck Editor on Windows 11 or newer, and removes it again when started with
// --uninstall or as uninstall.exe. If the same or a newer version is already installed, it offers
// Repair or Uninstall first. It runs as one small frameless window, one copy at a time, and never
// touches the network.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Usage:
//!
//! ```text
//! stompdeck-setup                              install
//! stompdeck-setup --uninstall [--all-users]    uninstall (what the Apps entry runs)
//! uninstall.exe                                uninstall (the copy in the install folder)
//! ```
//!
//! A build with the `dev-tools` feature also takes `--screenshot OUT.png --screen NAME`, which saves
//! one screen as a PNG. The names are in `shot::SCREENS`.
//!
//! An install for all users starts a second copy with `--elevated-install`, and Windows asks for
//! administrator rights first. This window hides until that copy has finished, then opens the app
//! or the link as the normal user. The second copy, like any started with `--child`, skips the
//! one-copy check because the first copy holds it and waits.

#![cfg_attr(all(not(debug_assertions), not(test)), windows_subsystem = "windows")]

mod app;
mod kit;
mod screens;
#[cfg(any(test, feature = "dev-tools"))]
mod shot;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use eframe::egui;
use stompdeck_look::instance::{self, Claim};
use stompdeck_setup::paths::Scope;
use stompdeck_setup::registry::{ALL_USERS_ARG, UNINSTALL_ARG, uninstaller_scope};

/// Marks a copy started by another copy of this program, which already holds the one-copy check.
const CHILD_ARG: &str = "--child";
/// Window title of the installer.
pub(crate) const SETUP_TITLE: &str = "Stompdeck Editor Setup";
/// Window title of the uninstaller.
pub(crate) const UNINSTALL_TITLE: &str = "Stompdeck Editor Uninstall";

/// What the program was started to do.
#[derive(Debug, Clone)]
pub(crate) enum Mode {
    /// Install, repair, or offer to remove what is already there.
    Setup,
    /// Remove the install of `scope`.
    Uninstall { scope: Scope },
    /// The administrator copy of an install for all users.
    Elevated(ElevatedArgs),
}

/// The choices the normal-user window passes to its administrator copy.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ElevatedArgs {
    /// The install folder.
    pub(crate) dir: PathBuf,
    /// Make a Start menu shortcut.
    pub(crate) start_menu: bool,
    /// Make a desktop shortcut.
    pub(crate) desktop: bool,
    /// Open .rp360p and .rp360b files with the app.
    pub(crate) file_types: bool,
    /// Started from the Repair choice, which has its own step labels.
    pub(crate) repair: bool,
    /// Where the first window was, so the second one opens on the same spot.
    pub(crate) at: Option<(f32, f32)>,
}

/// Bit in the administrator copy's exit code, set when the install finished.
pub(crate) const EXIT_INSTALLED: u32 = 0x10;
/// Exit code bit asking the normal-user window to open the app.
pub(crate) const EXIT_OPEN_APP: u32 = 0x01;
/// Exit code bit asking the normal-user window to open the repository page.
pub(crate) const EXIT_VISIT_REPO: u32 = 0x02;

impl ElevatedArgs {
    /// Command line for the administrator copy, read back by `parse`.
    pub(crate) fn to_args(&self) -> String {
        let flag = |b: bool| if b { "1" } else { "0" };
        let mut s = format!(
            "--elevated-install --dir {} --start-menu {} --desktop {} --file-types {}",
            quote_arg(&self.dir.to_string_lossy()),
            flag(self.start_menu),
            flag(self.desktop),
            flag(self.file_types)
        );
        if self.repair {
            s.push_str(" --repair");
        }
        if let Some((x, y)) = self.at {
            s.push_str(&format!(" --at {x:.0},{y:.0}"));
        }
        s
    }
}

/// Quotes `arg` the way Windows splits a command line. Backslashes are literal except before a
/// quote, so a run of them before any quote is doubled, the closing one included, as in `C:\`.
fn quote_arg(arg: &str) -> String {
    let mut out = String::from("\"");
    // Backslashes written since the last other character.
    let mut slashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                // Double the run and escape the quote itself.
                out.extend(std::iter::repeat_n('\\', slashes + 1));
                slashes = 0;
            }
            _ => slashes = 0,
        }
        out.push(c);
    }
    out.extend(std::iter::repeat_n('\\', slashes));
    out.push('"');
    out
}

/// What the command line asks for.
#[derive(Debug)]
struct Start {
    mode: Mode,
    /// `--screenshot OUT --screen NAME`.
    #[cfg(feature = "dev-tools")]
    shot: Option<(PathBuf, String)>,
    /// Started by another copy of this program.
    child: bool,
}

fn parse(args: &[String]) -> Result<Start, String> {
    let mut mode = Mode::Setup;
    #[cfg(feature = "dev-tools")]
    let mut shot = None;
    let mut child = false;
    let mut repair = false;
    let mut elevated: Option<ElevatedArgs> = None;
    let mut all_users = false;
    let mut uninstall = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            UNINSTALL_ARG => uninstall = true,
            ALL_USERS_ARG => all_users = true,
            CHILD_ARG => child = true,
            "--repair" => repair = true,
            #[cfg(feature = "dev-tools")]
            "--screenshot" => {
                let out = PathBuf::from(value()?);
                shot = Some((out, String::new()));
            }
            #[cfg(feature = "dev-tools")]
            "--screen" => {
                let name = value()?;
                match &mut shot {
                    Some((_, s)) => *s = name,
                    None => return Err("--screen needs --screenshot".into()),
                }
            }
            "--elevated-install" => {
                elevated = Some(ElevatedArgs {
                    dir: PathBuf::new(),
                    start_menu: true,
                    desktop: false,
                    file_types: true,
                    repair: false,
                    at: None,
                })
            }
            "--dir" | "--start-menu" | "--desktop" | "--file-types" | "--at" => {
                let v = value()?;
                let e = elevated.as_mut().ok_or_else(|| format!("{a} belongs to --elevated-install"))?;
                match a.as_str() {
                    "--dir" => e.dir = PathBuf::from(v),
                    "--start-menu" => e.start_menu = v == "1",
                    "--desktop" => e.desktop = v == "1",
                    "--file-types" => e.file_types = v == "1",
                    _ => e.at = v.split_once(',').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))),
                }
            }
            _ => return Err(format!("unknown argument {a}")),
        }
    }
    if uninstall {
        mode = Mode::Uninstall { scope: if all_users { Scope::AllUsers } else { Scope::User } };
    } else if let Some(mut e) = elevated {
        if e.dir.as_os_str().is_empty() {
            return Err("--elevated-install needs --dir".into());
        }
        e.repair = repair;
        mode = Mode::Elevated(e);
        child = true;
    } else if repair {
        return Err("--repair belongs to --elevated-install".into());
    }
    Ok(Start {
        mode,
        #[cfg(feature = "dev-tools")]
        shot,
        child,
    })
}

/// The command line of the administrator copy that uninstalls an install for all users.
fn admin_uninstall_args() -> String {
    format!("{UNINSTALL_ARG} {ALL_USERS_ARG} {CHILD_ARG}")
}

/// An all-users uninstall needs administrator rights before anything is shown. A copy started for
/// that never asks again, even without the rights, or it could start copies of itself without end.
/// It carries on and reports whatever fails.
fn asks_for_admin(mode: &Mode, child: bool, elevated: bool) -> bool {
    matches!(mode, Mode::Uninstall { scope: Scope::AllUsers }) && !child && !elevated
}

/// What to tell the user when the administrator copy of an all-users uninstall never ran. Nothing
/// is shown when it ran, because it reports for itself.
fn elevation_failure(result: &stompdeck_setup::win::Elevated) -> Option<String> {
    use stompdeck_setup::win::Elevated;
    match result {
        Elevated::Exited(_) => None,
        Elevated::Declined => Some(
            "Stompdeck Editor was not removed.\n\n\
             It is installed for all users, so removing it needs administrator rights, and Windows \
             did not give them. Start the uninstall again and choose Yes when Windows asks."
                .into(),
        ),
        Elevated::Failed(e) => Some(format!(
            "Stompdeck Editor was not removed.\n\n\
             The uninstaller could not start with administrator rights: {e}."
        )),
    }
}

/// The installer icon, for the window and the taskbar.
fn window_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icons/app/stompdeck-setup-256.png"))
        .unwrap_or_default()
}

/// Options for the frameless installer window. Its top-left corner goes at `at`, or the window is
/// centred when that is `None`.
fn window_options(title: &str, at: Option<(f32, f32)>) -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title)
        .with_inner_size([kit::W, kit::H])
        .with_resizable(false)
        .with_maximize_button(false)
        // Opaque and frameless, so Windows draws the only outline and shadow. The corners are
        // rounded once the window is open.
        .with_decorations(false)
        .with_icon(window_icon());
    if let Some((x, y)) = at {
        viewport = viewport.with_position([x, y]);
    }
    eframe::NativeOptions {
        viewport,
        centered: at.is_none(),
        renderer: eframe::Renderer::Glow,
        dithering: false,
        ..Default::default()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let start = match parse(&args) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("stompdeck-setup: {e}");
            std::process::exit(2);
        }
    };
    #[cfg(feature = "dev-tools")]
    if let Some((out, screen)) = start.shot {
        std::process::exit(shot::run(out, &screen));
    }
    let Start { mode, child, .. } = start;
    // uninstall.exe in the install folder is the uninstaller even without arguments.
    let mode = match mode {
        Mode::Setup => std::env::current_exe()
            .ok()
            .and_then(|exe| uninstaller_scope(&exe, &stompdeck_setup::win::WinRegistry))
            .map_or(Mode::Setup, |scope| Mode::Uninstall { scope }),
        m => m,
    };
    // One setup or uninstaller at a time. A second start brings the first to the front. The
    // guard lives until the program ends.
    let _one_copy = if child {
        None
    } else {
        match instance::claim(instance::SETUP) {
            Claim::First(guard) => Some(guard),
            Claim::Running => {
                instance::bring_titled_to_front(&[SETUP_TITLE, UNINSTALL_TITLE]);
                std::process::exit(0);
            }
        }
    };
    if asks_for_admin(&mode, child, stompdeck_setup::win::is_elevated()) {
        let result = stompdeck_setup::win::run_elevated(&admin_uninstall_args());
        if let Some(text) = elevation_failure(&result) {
            stompdeck_look::startup::report_error(UNINSTALL_TITLE, &text);
        }
        std::process::exit(match result {
            stompdeck_setup::win::Elevated::Exited(code) => code as i32,
            _ => 1,
        });
    }
    // Stay out of the install folder, so that it can be removed.
    let _ = std::env::set_current_dir(std::env::temp_dir());
    let at = match &mode {
        Mode::Elevated(e) => e.at,
        _ => None,
    };
    let title = match mode {
        Mode::Uninstall { .. } => UNINSTALL_TITLE,
        _ => SETUP_TITLE,
    };
    let options = window_options(title, at);
    let exit = Arc::new(AtomicU32::new(0));
    let exit_code = exit.clone();
    let res = eframe::run_native(
        "stompdeck-setup",
        options,
        Box::new(move |cc| {
            instance::round_corners(title);
            Ok(Box::new(app::SetupApp::new(&cc.egui_ctx, mode, exit_code)))
        }),
    );
    if let Err(e) = res {
        stompdeck_look::startup::report_window_error(title, &e.to_string());
        std::process::exit(1);
    }
    std::process::exit(exit.load(Ordering::Relaxed) as i32);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &[&str]) -> Vec<String> {
        s.iter().map(|a| (*a).to_owned()).collect()
    }

    #[test]
    fn command_lines() {
        let first = parse(&[]).unwrap();
        assert!(matches!(first.mode, Mode::Setup) && !first.child);
        assert!(matches!(
            parse(&args(&["--uninstall"])).unwrap().mode,
            Mode::Uninstall { scope: Scope::User }
        ));
        let child = parse(&args(&["--uninstall", "--all-users", "--child"])).unwrap();
        assert!(matches!(child.mode, Mode::Uninstall { scope: Scope::AllUsers }) && child.child);
        assert!(parse(&args(&["--bogus"])).is_err());
        assert!(parse(&args(&["--elevated-install"])).is_err(), "needs --dir");
        assert!(parse(&args(&["--repair"])).is_err(), "only for the administrator copy");
        #[cfg(feature = "dev-tools")]
        {
            let s = parse(&args(&["--screenshot", "a.png", "--screen", "done"])).unwrap();
            assert_eq!(s.shot, Some((PathBuf::from("a.png"), "done".to_owned())));
        }
        #[cfg(not(feature = "dev-tools"))]
        assert!(parse(&args(&["--screenshot", "a.png"])).is_err(), "developer builds only");
    }

    /// Splits a command line the way Windows does for a program. Outside quotes a space ends an
    /// argument. Before a quote, 2n backslashes give n and the quote toggles quoting, while 2n + 1
    /// give n and a literal quote. Other backslashes are literal.
    fn split_like_windows(line: &str) -> Vec<String> {
        let chars: Vec<char> = line.chars().collect();
        let mut parts = Vec::new();
        let mut i = 0;
        loop {
            while i < chars.len() && matches!(chars[i], ' ' | '\t') {
                i += 1;
            }
            if i == chars.len() {
                return parts;
            }
            let mut cur = String::new();
            let mut quoted = false;
            while i < chars.len() {
                match chars[i] {
                    '\\' => {
                        let start = i;
                        while i < chars.len() && chars[i] == '\\' {
                            i += 1;
                        }
                        let n = i - start;
                        if chars.get(i) == Some(&'"') {
                            cur.extend(std::iter::repeat_n('\\', n / 2));
                            if n % 2 == 1 {
                                cur.push('"');
                                i += 1;
                            }
                        } else {
                            cur.extend(std::iter::repeat_n('\\', n));
                        }
                    }
                    '"' => {
                        quoted = !quoted;
                        i += 1;
                    }
                    ' ' | '\t' if !quoted => break,
                    c => {
                        cur.push(c);
                        i += 1;
                    }
                }
            }
            parts.push(cur);
        }
    }

    /// The administrator copy gets exactly the first window's choices, even for a path with
    /// spaces, a drive root ending in a backslash, or backslashes in a name.
    #[test]
    fn elevated_arguments_round_trip() {
        for dir in [r"C:\Program Files\Stompdeck Editor", r"D:\", r"E:\Apps\\Two\\\"] {
            let e = ElevatedArgs {
                dir: PathBuf::from(dir),
                start_menu: true,
                desktop: true,
                file_types: false,
                repair: true,
                at: Some((120.0, 80.0)),
            };
            let s = parse(&split_like_windows(&e.to_args())).unwrap();
            assert!(s.child, "the administrator copy skips the one-copy check");
            match s.mode {
                Mode::Elevated(back) => {
                    assert_eq!(back.dir.as_os_str(), dir, "the folder text is unchanged");
                    assert_eq!(back, e);
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(quote_arg(r#"a\"b"#), r#""a\\\"b""#, "a quote inside is escaped");
        assert_eq!(split_like_windows(&quote_arg(r#"a\"b\"#)), [r#"a\"b\"#]);
    }

    /// Only the first copy of an all-users uninstall asks Windows for administrator rights.
    #[test]
    fn only_the_first_copy_asks_for_admin_rights() {
        let all = Mode::Uninstall { scope: Scope::AllUsers };
        assert!(asks_for_admin(&all, false, false));
        assert!(!asks_for_admin(&all, false, true), "has the rights already");
        assert!(!asks_for_admin(&all, true, false), "a child never asks again");
        assert!(!asks_for_admin(&Mode::Uninstall { scope: Scope::User }, false, false));
        assert!(
            !asks_for_admin(&Mode::Setup, false, false),
            "the setup asks when Install or Next is pressed"
        );
    }

    /// An all-users uninstall that never got its administrator copy running says so, instead of
    /// ending without a word.
    #[test]
    fn a_refused_admin_uninstall_is_reported() {
        use stompdeck_setup::win::Elevated;
        assert_eq!(elevation_failure(&Elevated::Exited(0)), None);
        assert_eq!(elevation_failure(&Elevated::Exited(5)), None, "the copy reports its own failures");
        let declined = elevation_failure(&Elevated::Declined).unwrap();
        assert!(declined.starts_with("Stompdeck Editor was not removed."));
        assert!(declined.contains("administrator rights"));
        let failed = elevation_failure(&Elevated::Failed("the file is missing".into())).unwrap();
        assert!(failed.starts_with("Stompdeck Editor was not removed."));
        assert!(failed.ends_with("the file is missing."));
    }

    #[test]
    fn window_icon_is_the_installer_icon() {
        let icon = window_icon();
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }
}
