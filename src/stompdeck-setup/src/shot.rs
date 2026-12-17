// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — screenshots of the installer screens
// Copyright (C) 2026 Micca Dev
//
// Draws one installer screen with example values in a hidden window, saves it as a PNG and exits.
// The window mode is built only with the `dev-tools` feature. Tests use the example screens.
// The folders are this computer's real ones, but nothing is installed or removed and the registry
// is not read.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::path::PathBuf;
use std::sync::Arc;
#[cfg(feature = "dev-tools")]
use std::sync::Mutex;
use std::sync::atomic::AtomicU32;

#[cfg(feature = "dev-tools")]
use eframe::egui::{self, ColorImage, ViewportCommand};
#[cfg(feature = "dev-tools")]
use stompdeck_look::theme;
use stompdeck_setup::install::Progress;
use stompdeck_setup::paths::Scope;
use stompdeck_setup::registry::Existing;
use stompdeck_setup::uninstall::Outcome;
use stompdeck_setup::winver::WindowsVersion;

use crate::Mode;
use crate::app::{Screen, SetupApp};

/// Names accepted by `--screen`.
pub(crate) const SCREENS: [&str; 12] = [
    "unsupported",
    "repair",
    "licence",
    "location",
    "location-update",
    "installing",
    "done",
    "uninstall",
    "removing",
    "removed",
    "removed-problems",
    "not-installed",
];

/// A window set up with example values to show screen `name`, or `None` for an unknown name.
pub(crate) fn preview(name: &str) -> Option<SetupApp> {
    let dirs = stompdeck_setup::win::known_dirs().unwrap_or_else(|_| crate::app::fallback_dirs());
    let uninstall =
        matches!(name, "uninstall" | "removing" | "removed" | "removed-problems" | "not-installed");
    let mode = if uninstall { Mode::Uninstall { scope: Scope::User } } else { Mode::Setup };
    let mut app = SetupApp::blank(mode, dirs, Arc::new(AtomicU32::new(0)), true);
    app.carried.size = 12_300_000;
    app.carried.files = Some(Vec::new());
    let dir = app.dirs.default_dir(Scope::User);
    app.installed_dir = dir.clone();
    app.agree = true;
    app.screen = match name {
        "unsupported" => {
            app.old_windows = Some(WindowsVersion { major: 10, minor: 0, build: 19045 });
            Screen::Unsupported
        }
        "repair" => {
            // The same version installed for this user, and the app running.
            app.existing = Some(Existing {
                scope: Scope::User,
                dir: dir.clone(),
                version: stompdeck_look::brand::VERSION.to_owned(),
                file_types: Some(true),
            });
            app.app_running = true;
            Screen::AlreadyInstalled
        }
        "licence" => Screen::Licence,
        "location" | "location-update" => {
            if name == "location-update" {
                // An older version in the same folder and the app running, so both notes show.
                app.existing = Some(Existing {
                    scope: Scope::User,
                    dir: dir.clone(),
                    version: "0.0.0".into(),
                    file_types: None,
                });
                app.folder = dir.display().to_string();
                app.app_running = true;
            }
            app.free = stompdeck_setup::paths::drive_of(&dir)
                .and_then(|d| Some((d, stompdeck_setup::win::free_bytes(&dir)?)));
            Screen::Location
        }
        "installing" => {
            app.busy = true;
            app.progress = Progress {
                step: 1,
                steps: 4,
                next: "creating shortcuts next",
                file: "stompdeck.exe".into(),
                fraction: 0.64,
            };
            Screen::Installing
        }
        "done" => Screen::Done,
        "uninstall" => Screen::Confirm,
        "removing" => {
            app.busy = true;
            app.progress = Progress {
                step: 1,
                steps: 3,
                next: "removing shortcuts next",
                file: "stompdeck.exe".into(),
                fraction: 0.4,
            };
            Screen::Removing
        }
        "removed" => {
            app.outcome = Some(Outcome::default());
            Screen::Removed
        }
        "removed-problems" => {
            // A file the app still held and a registry key without the rights to delete it.
            let denied = "Access is denied".to_owned();
            app.outcome = Some(Outcome {
                not_removed: vec![
                    (dir.join("install-defaults.json"), denied.clone()),
                    (PathBuf::from(r"HKEY_CURRENT_USER\Software\Classes\StompdeckEditor.Bank"), denied),
                ],
                ..Outcome::default()
            });
            Screen::Removed
        }
        "not-installed" => {
            app.not_installed = true;
            Screen::Removed
        }
        _ => return None,
    };
    Some(app)
}

#[cfg(feature = "dev-tools")]
struct Shot {
    app: SetupApp,
    out: PathBuf,
    frames: u32,
    requested: bool,
    image: Arc<Mutex<Option<Arc<ColorImage>>>>,
    error: Arc<Mutex<Option<String>>>,
}

#[cfg(feature = "dev-tools")]
impl eframe::App for Shot {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if (ctx.pixels_per_point() - 1.0).abs() > 1e-3 {
            ctx.set_pixels_per_point(1.0);
            ctx.request_repaint();
            return;
        }
        let taken = self.image.lock().ok().and_then(|mut s| s.take());
        if let Some(img) = taken {
            if let Err(e) = write_png(&self.out, &img) {
                self.error.lock().map(|mut s| *s = Some(e)).ok();
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        eframe::App::ui(&mut self.app, ui, frame);
        self.frames += 1;
        if self.frames >= 6 && !self.requested {
            self.requested = true;
            let (slot, c) = (self.image.clone(), ctx.clone());
            ctx.request_screenshot(move |img| {
                if let Ok(mut s) = slot.lock() {
                    *s = Some(img);
                }
                c.request_repaint();
            });
        }
        ctx.request_repaint();
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        self.app.clear_color(visuals)
    }
}

/// Saves the window-sized top-left corner of `img` as an RGB PNG.
#[cfg(feature = "dev-tools")]
fn write_png(path: &PathBuf, img: &ColorImage) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let [iw, ih] = img.resolution();
    let (w, h) = ((crate::kit::W as usize).min(iw), (crate::kit::H as usize).min(ih));
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    let mut data = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for c in &img.pixels()[y * iw..y * iw + w] {
            data.extend_from_slice(&[c.r(), c.g(), c.b()]);
        }
    }
    writer.write_image_data(&data).map_err(|e| e.to_string())
}

/// Entry point of `--screenshot`. Returns the exit code.
#[cfg(feature = "dev-tools")]
pub(crate) fn run(out: PathBuf, screen: &str) -> i32 {
    let Some(app) = preview(screen) else {
        eprintln!("stompdeck-setup: unknown screen {screen:?}, expected one of {}", SCREENS.join(", "));
        return 2;
    };
    let error = Arc::new(Mutex::new(None));
    let err = error.clone();
    let mut options = crate::window_options("Stompdeck Editor Setup screenshot", None);
    options.viewport = options.viewport.with_visible(false);
    let res = eframe::run_native(
        "stompdeck-setup-screenshot",
        options,
        Box::new(move |cc| {
            theme::install_fonts(&cc.egui_ctx);
            theme::install_style(&cc.egui_ctx);
            Ok(Box::new(Shot { app, out, frames: 0, requested: false, image: Arc::default(), error: err }))
        }),
    );
    if let Err(e) = res {
        eprintln!("stompdeck-setup: {e}");
        return 1;
    }
    match error.lock().ok().and_then(|mut e| e.take()) {
        Some(e) => {
            eprintln!("stompdeck-setup: {e}");
            1
        }
        None => 0,
    }
}
