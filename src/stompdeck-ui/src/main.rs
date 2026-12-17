// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — program entry point
// Copyright (C) 2026 Micca Dev
//
// Parses the command line, hands over to a copy that is already running and opens the editor
// window. All traffic with the unit runs on the comm thread in `stompdeck-core`, and this crate
// draws the state and sends requests.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Stompdeck Editor, a preset librarian and editor for the DigiTech RP360 / RP360 XP.
//!
//! Usage: stompdeck [--connect PORT] [--open FILE[#N] | FILE]
//!
//! A build with the `dev-tools` feature also has two offscreen modes for the visual tests,
//! `--render-gear` and `--screenshot-main`. The `render_gear` module describes them.
//!
//! Settings and the log file `stompdeck.log` live in `%LOCALAPPDATA%\Stompdeck\`. Only one copy
//! runs per user. A later start brings the running window to the front, passes on its preset or
//! bank file and exits.

// Release builds start without a console window. Debug builds and tests keep it for their output.
#![cfg_attr(all(not(debug_assertions), not(test)), windows_subsystem = "windows")]

mod app;
mod clock;
mod css;
mod doc;
mod file_dialog;
mod fmt;
mod folders;
mod gear;
mod globals;
mod labels;
mod licences;
mod overlays;
mod panels;
mod pedal_poll;
mod picker;
mod preset_cache;
#[cfg(feature = "dev-tools")]
mod render_gear;
mod scale;
mod settings;
mod sync;
mod update;
mod widgets;
#[cfg(windows)]
mod win;

use std::sync::mpsc;
use std::time::Duration;

// The look shared with the installer, reachable as `crate::theme` and `crate::paint`.
use stompdeck_look::instance::{self, Claim, Request as Handover};
use stompdeck_look::{paint, theme};

/// egui's output dithering, shared with `--render-gear` so the gear images match the window. It
/// stays off because the noise softens thin rims and dot grilles.
pub const DITHERING: bool = false;

/// MSAA sample count for the GL surface, shared with `--render-gear`. The meshes are already
/// anti-aliased, and MSAA on top would thin out their one-pixel rims.
pub const MULTISAMPLING: u16 = 0;

// Product details shared with the installer.
pub use stompdeck_look::brand::{APP_NAME, AUTHOR, AUTHOR_URL, CONTACT_EMAIL, REPO_IS_PLACEHOLDER, REPO_URL};

/// The app icon at 256 px. Windows scales it down for the title bar and the taskbar.
fn window_icon() -> eframe::egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icons/app/stompdeck-256.png"))
        .unwrap_or_default()
}

/// True for a plain argument naming a preset or bank file, which is how Windows passes a
/// double-clicked file. A bank file may carry a `#N` suffix.
fn is_preset_file(arg: &str) -> bool {
    let lower = app::split_file_arg(arg).0.to_ascii_lowercase();
    lower.ends_with(".rp360p") || lower.ends_with(".rp360b")
}

/// What a later start asks the running copy to do.
fn handover_request(startup_open: Option<String>) -> Handover {
    startup_open.map_or(Handover::Focus, Handover::Open)
}

/// The message shown when the running copy does not answer. It names `file` if there was one.
fn handover_failed_text(file: Option<&str>, details: &str) -> String {
    match file {
        Some(f) => format!(
            "{APP_NAME} is running but did not answer. Open the file from its Files tab.\n\n{f}\n\n\
             Details: {details}"
        ),
        None => format!("{APP_NAME} is running but did not answer.\n\nDetails: {details}"),
    }
}

/// Claims the single instance and returns the guard to keep. If another copy is running, it gets
/// the request instead and this returns `None`, so this copy exits without a window. A message
/// box reports a copy that does not answer, as the release build has no console.
fn claim_or_hand_over(startup_open: Option<String>) -> Option<instance::Guard> {
    match instance::claim(instance::APP) {
        Claim::First(guard) => Some(guard),
        Claim::Running => {
            // The other copy may still be starting, so give it time to listen.
            let request = handover_request(startup_open.clone());
            match instance::hand_over(instance::APP, &request, Duration::from_secs(10)) {
                Ok(pid) => {
                    instance::bring_to_front(pid);
                }
                Err(e) => {
                    let text = handover_failed_text(startup_open.as_deref(), &e);
                    eprintln!("{text}");
                    #[cfg(windows)]
                    win::message_box(APP_NAME, &text);
                }
            }
            None
        }
    }
}

fn main() -> eframe::Result {
    let mut ignored = Vec::new();
    let mut auto_connect = None;
    let mut startup_open = None;
    // The offscreen modes need neither the unit nor the settings.
    #[cfg(feature = "dev-tools")]
    if let Some(code) = render_gear::dev_mode(std::env::args().skip(1)) {
        std::process::exit(code);
    }
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--connect" => auto_connect = args.next(),
            "--open" => startup_open = args.next(),
            _ if startup_open.is_none() && is_preset_file(&a) => startup_open = Some(a),
            _ => ignored.push(a),
        }
    }
    let Some(_one_copy) = claim_or_hand_over(startup_open.clone()) else { return Ok(()) };
    // Copy the settings and log from the app's former data folder, once.
    let migration = app::migrate_data_dir();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([960.0, 600.0])
            .with_icon(window_icon()),
        // glow is the only renderer built in.
        renderer: eframe::Renderer::Glow,
        dithering: DITHERING,
        multisampling: MULTISAMPLING,
        ..Default::default()
    };
    let res = eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| {
            let mut app = app::EditorApp::new(cc, auto_connect, startup_open);
            // Later starts hand over to this window.
            let (tx, rx) = mpsc::channel();
            let ctx = cc.egui_ctx.clone();
            let served = instance::serve(instance::APP, move |r| {
                let _ = tx.send(r);
                ctx.request_repaint();
            });
            app.set_handover(rx);
            // Show the saved user bank at once. The unit is checked for changes later.
            app.load_saved_bank();
            // Find the unit by its USB ids and connect, unless the settings turn this off.
            app.start_auto_connect();
            for a in ignored {
                app.log(app::Dir::Warn, format!("unknown command-line argument ignored: {a}"));
            }
            if let Err(e) = served {
                app.log(
                    app::Dir::Warn,
                    format!("files opened from Explorer while the app runs cannot reach this window: {e}"),
                );
            }
            match migration {
                Ok(Some(line)) => app.log(app::Dir::Info, line),
                Ok(None) => {}
                Err(e) => app.log(app::Dir::Warn, format!("settings migration failed: {e}")),
            }
            Ok(Box::new(app))
        }),
    );
    if let Err(e) = &res {
        stompdeck_look::startup::report_window_error(APP_NAME, &e.to_string());
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A later start hands over its file, with or without `--open`, and otherwise asks for focus.
    #[test]
    fn later_start_hands_over_its_file() {
        assert!(is_preset_file(r"C:\Users\me\Documents\Copper Sky.rp360p"));
        assert!(is_preset_file(r"C:\Backups\All.RP360B#12"));
        assert!(!is_preset_file("--bogus") && !is_preset_file("notes.txt") && !is_preset_file("a.rp360b#x"));
        assert_eq!(app::split_file_arg(r"C:\b.rp360b#3"), (r"C:\b.rp360b", Some(2)));
        assert_eq!(app::split_file_arg("a#b.rp360p"), ("a#b.rp360p", None));
        assert_eq!(handover_request(None), Handover::Focus);
        assert_eq!(handover_request(Some("a.rp360p".into())), Handover::Open("a.rp360p".into()));
    }

    /// When the running copy does not answer, the message names the file it did not open.
    #[test]
    fn failed_handover_names_the_file() {
        let t = handover_failed_text(Some(r"C:\Presets\Copper Sky.rp360p"), "timed out");
        assert!(t.starts_with(
            "Stompdeck Editor is running but did not answer. Open the file from its Files tab."
        ));
        assert!(t.contains(r"C:\Presets\Copper Sky.rp360p") && t.ends_with("Details: timed out"));
        let t = handover_failed_text(None, "timed out");
        assert_eq!(t, "Stompdeck Editor is running but did not answer.\n\nDetails: timed out");
    }

    /// The window and taskbar icon is the app icon at 256 px.
    #[test]
    fn window_icon_is_the_app_icon() {
        let icon = super::window_icon();
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }
}
