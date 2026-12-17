// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — window regions
// Copyright (C) 2026 Micca Dev
//
// One module per region of the main window, plus the layout geometry they share. The app calls
// into them every frame.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Each module except [`layout`] adds `impl EditorApp` methods that draw one part of the window
//! and handle its input. [`layout`] is pure geometry.

pub mod about;
pub mod board;
pub mod board_art;
pub mod chrome;
pub mod console;
pub mod controllers;
pub mod editor;
pub mod layout;
pub mod library;
pub mod library_summary;
pub mod main_area;
pub mod pickers;
pub mod settings;
pub mod splash;
pub mod stage;
pub mod updates;
