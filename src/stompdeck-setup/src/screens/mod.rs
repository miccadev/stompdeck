// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — installer screens
// Copyright (C) 2026 Micca Dev
//
// Decides which installer screen is shown and paints it, along with the title strip and the
// heading and result rows the screens share.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use eframe::egui::{self, Id, Rect, Ui, pos2, vec2};
use eframe::epaint::text::TextFormat;
use stompdeck_look::brand::app_name_job;
use stompdeck_look::theme::{self, p};
use stompdeck_setup::paths::Scope;

use crate::app::{Action, Screen, SetupApp};
use crate::kit::{self, Dot, GAP, TOP, X0, X1, line};

mod progress;
mod setup;
mod uninstall;

/// Shown while the app is running, because the install or removal closes it first.
const RUNNING: &str = "Stompdeck Editor is running \u{2014} it will be closed first.";

/// Id of the folder field. While it has focus, keys type into it instead of moving on.
pub(crate) fn folder_field_id() -> Id {
    Id::unique("install_folder")
}

fn for_whom(scope: Scope) -> &'static str {
    match scope {
        Scope::User => "for this user",
        Scope::AllUsers => "for all users",
    }
}

/// Paints the current screen and returns what the user did.
pub(crate) fn show(app: &mut SetupApp, ui: &mut Ui) -> Option<Action> {
    let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(kit::W, kit::H));
    kit::window_background(ui, r);
    let (title, steps) = steps(app);
    let mut action = kit::title_strip(ui, r, title, &steps).then_some(Action::Cancel);
    let body = match app.screen {
        Screen::Unsupported => setup::unsupported(app, ui, r),
        Screen::AlreadyInstalled => setup::already_installed(app, ui, r),
        Screen::Licence => setup::licence(app, ui, r),
        Screen::Location => setup::location(app, ui, r),
        Screen::Installing | Screen::Removing => progress::working(app, ui, r),
        Screen::Done => setup::done(app, ui, r),
        Screen::Confirm => uninstall::confirm(app, ui, r),
        Screen::Removed => uninstall::removed(app, ui, r),
    };
    action = action.or(body);
    if app.confirm_cancel {
        action = progress::cancel_question(ui, r).or(action.filter(|a| matches!(a, Action::StopInstall(_))));
    }
    action
}

fn steps(app: &SetupApp) -> (&'static str, Vec<(&'static str, Dot)>) {
    let (title, names, at): (_, &[&str], usize) = if app.screen == Screen::Unsupported {
        (crate::SETUP_TITLE, &[], 0)
    } else if app.is_uninstall() {
        let at = match app.screen {
            Screen::Confirm => 0,
            Screen::Removing => 1,
            _ => 2,
        };
        (crate::UNINSTALL_TITLE, &["Confirm", "Remove", "Done"], at)
    } else if app.screen == Screen::AlreadyInstalled || app.repair {
        let at = match app.screen {
            Screen::AlreadyInstalled => 0,
            Screen::Installing => 1,
            _ => 2,
        };
        (crate::SETUP_TITLE, &["Choose", "Run", "Done"], at)
    } else {
        let at = match app.screen {
            Screen::Licence => 0,
            Screen::Location => 1,
            Screen::Installing => 2,
            _ => 3,
        };
        (crate::SETUP_TITLE, &["Licence", "Location", "Install", "Done"], at)
    };
    let dots = names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            (
                *n,
                if i < at {
                    Dot::Done
                } else if i == at {
                    Dot::Current
                } else {
                    Dot::Next
                },
            )
        })
        .collect();
    (title, dots)
}

/// Paints a screen heading and an optional subtitle. Returns where the content below starts.
fn heading(ui: &Ui, title: &str, subtitle: Option<&str>) -> f32 {
    line(ui, X0, TOP, title, theme::display(700, 20.0), 20.0, p().hi);
    let mut y = TOP + 20.0 + GAP;
    if let Some(s) = subtitle {
        let s = theme::ellipsize(ui.painter(), s, theme::ui(400, 13.0), X1 - X0);
        line(ui, X0, y - 6.0, &s, theme::ui(400, 13.0), 18.0, p().mid);
        y += 18.0 - 6.0 + GAP;
    }
    y
}

/// The result row of a final screen, with a disc beside the app's name and `title_rest`, a
/// subtitle and an optional folder chip. A title too long for one line gets a smaller font, then
/// wraps. Returns the bottom of the row.
fn result_row(
    ui: &Ui,
    disc: fn(&Ui, egui::Pos2),
    title_rest: &str,
    subtitle: &str,
    chip: Option<&str>,
) -> f32 {
    let tx = X0 + 68.0 + 18.0;
    let title = |size: f32| {
        let mut job = app_name_job(size, -size / 100.0);
        job.append(
            title_rest,
            0.0,
            TextFormat {
                font_id: theme::display(700, size),
                color: p().hi,
                extra_letter_spacing: -size / 100.0,
                ..Default::default()
            },
        );
        job.wrap.max_width = X1 - tx;
        ui.painter().layout_job(job)
    };
    let mut g = title(24.0);
    if g.rows.len() > 1 {
        g = title(20.0);
    }
    let title_h = g.size().y.max(24.0);
    let col_h: f32 = title_h + 8.0 + 12.5 + chip.map_or(0.0, |_| 8.0 + 26.0);
    let row_h = col_h.max(68.0);
    disc(ui, pos2(X0, TOP + (row_h - 68.0) / 2.0));
    let ty = TOP + (row_h - col_h) / 2.0;
    ui.painter().galley(pos2(tx, ty + (title_h - g.size().y) / 2.0), g, p().hi);
    line(ui, tx, ty + title_h + 8.0, subtitle, theme::ui(400, 12.5), 12.5, p().mid);
    if let Some(c) = chip {
        kit::folder_chip(ui, tx, ty + title_h + 28.5, c);
    }
    TOP + row_h
}

#[cfg(test)]
mod tests {
    use eframe::egui::{self, Context, RawInput, Rect, Shape, pos2, vec2};

    use crate::kit::{H, W};

    /// Every shape one frame of screen `name` paints, nested lists flattened.
    fn painted(name: &str) -> Vec<Shape> {
        painted_app(crate::shot::preview(name).expect("known screen"))
    }

    /// Every shape one frame of `app`'s screen paints, nested lists flattened.
    fn painted_app(mut app: crate::app::SetupApp) -> Vec<Shape> {
        let ctx = Context::default();
        stompdeck_look::theme::install_fonts(&ctx);
        stompdeck_look::theme::install_style(&ctx);
        let input = || RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))),
            ..Default::default()
        };
        // The first frame loads the fonts, so only the second one counts.
        let mut out = egui::FullOutput::default();
        for _ in 0..2 {
            out.textures_delta.clear();
            out = ctx.run_ui(input(), |ui| {
                super::show(&mut app, ui);
            });
        }
        out.textures_delta.clear();
        let mut shapes: Vec<Shape> = out.shapes.into_iter().map(|c| c.shape).collect();
        let mut flat = Vec::new();
        while let Some(s) = shapes.pop() {
            match s {
                Shape::Vec(v) => shapes.extend(v),
                s => flat.push(s),
            }
        }
        flat
    }

    /// All text one frame of screen `name` paints, joined.
    fn text_of(name: &str) -> String {
        painted(name)
            .iter()
            .filter_map(|s| match s {
                Shape::Text(t) => Some(t.galley.job.text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// A clean removal shows success. Anything left behind turns the screen amber, with a list.
    #[test]
    fn removed_screen_turns_amber_when_something_was_left() {
        let ok = text_of("removed");
        assert!(ok.contains(" has been removed"), "{ok}");
        assert!(!ok.contains("with problems") && !ok.contains("delete these yourself"));
        let left = text_of("removed-problems");
        assert!(left.contains(" was removed, with problems"), "{left}");
        assert!(left.contains("You can delete these yourself."));
        assert!(left.contains(r"HKEY_CURRENT_USER\Software\Classes\StompdeckEditor.Bank"));
        assert!(left.contains("install-defaults.json"));
        assert!(!left.contains("has been removed"));
    }

    /// An uninstall that finds no install says so, removes nothing and offers only Close.
    #[test]
    fn uninstall_without_an_install_removes_nothing() {
        let t = text_of("not-installed");
        assert!(t.contains(" is not installed here."), "{t}");
        assert!(t.contains("Nothing was removed."));
        assert!(!t.contains("has been removed") && !t.contains("with problems"));
        assert!(t.lines().any(|l| l == "Close") && !t.lines().any(|l| l == "Uninstall"), "{t}");
    }

    /// A long path in the amber list keeps its file name.
    #[test]
    fn long_paths_keep_their_file_name() {
        let ctx = Context::default();
        stompdeck_look::theme::install_fonts(&ctx);
        let long = r"C:\Users\someone\AppData\Local\Programs\Stompdeck Editor\install-defaults.json";
        let mut got = (String::new(), String::new());
        for _ in 0..2 {
            let mut out = ctx.run_ui(RawInput::default(), |ui| {
                let font = stompdeck_look::theme::mono(400, 11.5);
                got = (
                    super::uninstall::ellipsize_path(ui.painter(), long, font.clone(), 300.0),
                    super::uninstall::ellipsize_path(ui.painter(), long, font, 2000.0),
                );
            });
            out.textures_delta.clear();
        }
        assert!(
            got.0.starts_with(r"C:\Users") && got.0.ends_with("\u{2026}\\install-defaults.json"),
            "{}",
            got.0
        );
        assert_eq!(got.1, long, "a path that fits is shown whole");
    }

    /// The Windows message names the version found and has only Close.
    #[test]
    fn old_windows_screen_says_what_was_found() {
        let t = text_of("unsupported");
        assert!(t.contains(" needs Windows 11 or newer."), "{t}");
        assert!(t.contains("Windows 10 (version 10.0, build 19045)"));
        assert!(t.contains("Nothing was installed."));
        assert!(t.contains("Close") && !t.contains("Install") && !t.contains("Next"));
    }

    /// The file-type box sits on the Location screen, ticked by default, and shows the choice.
    #[test]
    fn location_offers_the_file_types_ticked() {
        assert!(text_of("location").contains("Open .rp360p and .rp360b files with Stompdeck Editor"));
        let ticked = crate::shot::preview("location").expect("location");
        assert!(ticked.file_types, "a new install starts with the box ticked");
        let mut unticked = crate::shot::preview("location").expect("location");
        unticked.file_types = false;
        let (on, off) = (painted_app(ticked), painted_app(unticked));
        assert_ne!(on, off, "the box shows whether it is ticked");
        let mut also_on = crate::shot::preview("location").expect("location");
        also_on.file_types = true;
        assert_eq!(painted_app(also_on), on, "only the tick differs");
    }

    /// Windows draws the window's outline and rounded corners, so no screen may paint a second
    /// outline along the edge or a rounded panel the size of the window.
    #[test]
    fn no_screen_paints_an_outline_inside_the_window() {
        let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H));
        let near = |a: Rect, b: Rect| (a.min - b.min).length() <= 2.0 && (a.max - b.max).length() <= 2.0;
        for name in crate::shot::SCREENS {
            let shapes = painted(name);
            assert!(shapes.len() > 20, "{name}: the screen was painted");
            for s in &shapes {
                if let Shape::Rect(r) = s
                    && near(r.rect, window)
                {
                    assert!(r.stroke.width == 0.0, "{name}: an outline along the window edge: {r:?}");
                    assert!(
                        r.corner_radius == egui::CornerRadius::ZERO,
                        "{name}: a rounded window-sized card: {r:?}"
                    );
                }
            }
        }
    }
}
