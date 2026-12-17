// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — screenshot modes for the visual tests
// Copyright (C) 2026 Micca Dev
//
// The `--render-gear` and `--screenshot-main` command-line modes, built only with the `dev-tools`
// feature. They draw gear or the whole editor window with the real renderer, save PNG
// screenshots and exit. The visual tests compare the PNGs with reference images.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Both modes use the real glow renderer and the editor's own painters.
//!
//! `--render-gear <out_dir> --manifest PATH [--kind pedals|amps|cabs|all]` draws every item of
//! the manifest at `PATH` at scale 1, each in a cell of its reference size. It writes one PNG per
//! item under `out_dir`, named like the reference.
//!
//! `--screenshot-main <png> [--show ...] [--preview-unit ...]` draws the editor window offline at
//! 1440 by 900 pixels, with preset 3 of the test fixture bank open as the user bank. See
//! [`ShotOptions`] for the other flags.
//!
//! Neither mode connects to a unit or saves settings. `--screenshot-main` reads the user's
//! settings as the editor does.
//!
//! `--show` takes settings, settings-app, about, splash, update, file-open, file-save or
//! file-folder. `--preview-update` takes available, up-to-date, checking, failed, not-checked,
//! placeholder or live.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, ViewportCommand, vec2};
use serde::Deserialize;
use serde_json::Value;

use crate::gear::{self, AmpFinish, CabFinish, EffectFinish, GearKnob};

/// Runs an offscreen mode if `args` ask for one and returns its exit code. Returns `None` for an
/// ordinary start.
pub fn dev_mode(mut args: impl Iterator<Item = String>) -> Option<i32> {
    let (mut gear_out, mut shot_out) = (None, None);
    let (mut kind, mut manifest) = ("all".to_owned(), None);
    let mut shot = ShotOptions::default();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--render-gear" => gear_out = args.next(),
            "--screenshot-main" => shot_out = args.next(),
            "--kind" => kind = args.next().unwrap_or(kind),
            "--manifest" => manifest = args.next().map(PathBuf::from),
            "--show" => shot.show = args.next(),
            "--preview-unit" => shot.unit = args.next(),
            "--preview-update" => shot.update = args.next(),
            "--select" => shot.select = args.next(),
            "--preview-drag" => shot.drag = args.next(),
            _ => {}
        }
    }
    if let Some(out) = shot_out {
        return Some(screenshot_main(out.into(), shot));
    }
    gear_out.map(|out| run(out.into(), &kind, manifest))
}

/// Background of every reference cell.
pub const BG: Color32 = Color32::from_rgb(0x0C, 0x0D, 0x12);

/// One gear item of the manifest, with its properties and the size of its cell.
#[derive(Debug, Clone, Deserialize)]
pub struct Item {
    /// `pedals`, `amps` or `cabs`.
    pub kind: String,
    /// Name of the model or cabinet.
    pub name: String,
    /// Output file name, relative to the output directory.
    pub file: String,
    /// Cell width in pixels.
    pub w: u32,
    /// Cell height in pixels.
    pub h: u32,
    /// Offset of the item inside its cell.
    pub margin: f32,
    /// Finish and knob properties.
    pub props: Value,
}

#[derive(Deserialize)]
struct Manifest {
    items: Vec<Item>,
}

/// Reads the manifest at `p`.
pub fn load_manifest(p: &Path) -> Result<Vec<Item>, String> {
    let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let m: Manifest = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(m.items)
}

/// Property `k` as text. Numbers are written out, and a missing property gives an empty string.
fn s(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(x)) => x.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// Pedal finish and knobs from the manifest properties. Treadles draw no knobs, so their gauge is
/// fixed at 62 percent.
pub fn pedal_from(item: &Item) -> (EffectFinish, Vec<GearKnob>) {
    let p = &item.props;
    let f = EffectFinish {
        name: item.name.clone(),
        tag: s(p, "tag"),
        c1: s(p, "c1"),
        c2: s(p, "c2"),
        ink: s(p, "ink"),
        motif: s(p, "motif"),
        kstyle: s(p, "kstyle"),
        shape: s(p, "shape"),
        finish: s(p, "finish"),
        stripe: s(p, "stripe"),
        ..Default::default()
    };
    let knobs = if f.shape == "treadle" {
        vec![GearKnob { v: 0.62, ..Default::default() }]
    } else {
        p.get("knobs")
            .and_then(Value::as_array)
            .map(|ks| {
                ks.iter()
                    .map(|k| GearKnob {
                        label: s(k, "label"),
                        v: k.get("v").and_then(Value::as_f64).unwrap_or(0.5) as f32,
                        detent: k.get("detent").and_then(Value::as_bool).unwrap_or(false),
                        ..Default::default()
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    (f, knobs)
}

/// Amp finish and knobs from the manifest properties. The labels depend on the era, the values
/// come from `vals`, and Mid is a centred control.
pub fn amp_from(item: &Item) -> (AmpFinish, Vec<GearKnob>) {
    let p = &item.props;
    let opt = |k: &str| Some(s(p, k)).filter(|x| !x.is_empty());
    let era = s(p, "era");
    let f = AmpFinish {
        name: item.name.clone(),
        wire: String::new(),
        era: era.clone(),
        pipe: opt("pipe"),
        plate: opt("plate"),
        ink: opt("ink"),
    };
    let labels: &[&str] = match era.as_str() {
        "direct" => &["Level"],
        "acoustic" => &["Bass", "Mid", "Treble", "Level"],
        _ => &["Gain", "Bass", "Mid", "Treble", "Level"],
    };
    let vals: Vec<f32> = p
        .get("vals")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.5) as f32).collect())
        .unwrap_or_else(|| vec![0.39, 0.45, 0.26, 0.6, 0.86]);
    let knobs = labels
        .iter()
        .enumerate()
        .map(|(i, l)| GearKnob {
            label: (*l).into(),
            v: vals.get(i).copied().unwrap_or(0.5),
            detent: *l == "Mid",
            ..Default::default()
        })
        .collect();
    (f, knobs)
}

/// Cabinet finish from the manifest properties.
pub fn cab_from(item: &Item) -> CabFinish {
    let p = &item.props;
    CabFinish {
        index: s(p, "index").parse().unwrap_or(-1),
        cfg: s(p, "cfg"),
        finish: s(p, "finish"),
        grille: s(p, "grille"),
    }
}

/// Paints one manifest item in the cell at `origin`. The gear starts `margin` in from the cell's
/// corner.
pub fn paint_item(painter: &egui::Painter, origin: Pos2, item: &Item) {
    let at = origin + vec2(item.margin, item.margin);
    match item.kind.as_str() {
        "pedals" => {
            let (f, knobs) = pedal_from(item);
            gear::pedal::paint_pedal_opts(painter, at, 1.0, &f, &knobs, true, true);
        }
        "amps" => {
            let (f, knobs) = amp_from(item);
            gear::amp::paint_amp(painter, at, 1.0, &f, &knobs, true);
        }
        "cabs" => {
            let f = cab_from(item);
            gear::cab::paint_cab_opts(painter, at, 1.0, Some(&f), true, true);
        }
        _ => {}
    }
}

/// Crops a screenshot to its top-left `w` by `h` pixels.
pub fn crop(img: &ColorImage, w: usize, h: usize) -> ColorImage {
    let [iw, ih] = img.resolution();
    img.region_by_pixels([0, 0], [w.min(iw), h.min(ih)])
}

/// Writes an RGB PNG. Screenshots have no meaningful alpha, so it is dropped.
pub fn write_png(path: &Path, img: &ColorImage) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let [w, h] = img.resolution();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    let data: Vec<u8> = img.pixels().iter().flat_map(|c| [c.r(), c.g(), c.b()]).collect();
    w.write_image_data(&data).map_err(|e| e.to_string())
}

/// Asks for a screenshot of the next frame. `slot` receives `wrap(image)`, and a repaint then
/// wakes the app to save it.
fn request_shot<T: Send + 'static>(
    ctx: &egui::Context,
    slot: &Arc<Mutex<Option<T>>>,
    wrap: impl FnOnce(Arc<ColorImage>) -> T + Send + 'static,
) {
    let (slot, c2) = (slot.clone(), ctx.clone());
    ctx.request_screenshot(move |img| {
        if let Ok(mut s) = slot.lock() {
            *s = Some(wrap(img));
        }
        c2.request_repaint();
    });
}

/// Native options for a screenshot mode, with `viewport` hidden and the editor's renderer settings.
fn render_options(viewport: egui::ViewportBuilder) -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: viewport.with_visible(false),
        renderer: eframe::Renderer::Glow,
        dithering: crate::DITHERING,
        multisampling: crate::MULTISAMPLING,
        ..Default::default()
    }
}

/// Prints the run's failure or the collected errors, each after the mode's name. Returns true
/// when there were none.
fn report(mode: &str, res: eframe::Result, errors: &Mutex<Vec<String>>) -> bool {
    if let Err(e) = res {
        eprintln!("{mode}: {e}");
        return false;
    }
    let errors = errors.lock().map(|v| v.clone()).unwrap_or_default();
    for e in &errors {
        eprintln!("{mode}: {e}");
    }
    errors.is_empty()
}

/// A finished screenshot and the index of the manifest item it shows.
type Shot = Arc<Mutex<Option<(usize, Arc<ColorImage>)>>>;

struct GearRender {
    items: Vec<Item>,
    out: PathBuf,
    ppp: f32,
    next: usize,
    /// Frames drawn for the current item. The screenshot waits for the second one.
    frames: u32,
    requested: Option<usize>,
    shot: Shot,
    errors: Arc<Mutex<Vec<String>>>,
}

impl eframe::App for GearRender {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if (ctx.pixels_per_point() - self.ppp).abs() > 1e-4 {
            ctx.set_pixels_per_point(self.ppp);
            ctx.request_repaint();
            return;
        }
        // Save a finished screenshot of the current item and move on.
        let done = self.shot.lock().ok().and_then(|mut s| s.take());
        if let Some((i, img)) = done
            && i == self.next
        {
            let item = &self.items[i];
            let px = |v: u32| (v as f32 * self.ppp).round() as usize;
            let cell = crop(&img, px(item.w), px(item.h));
            if let Err(e) = write_png(&self.out.join(&item.file), &cell) {
                self.errors.lock().map(|mut v| v.push(e)).ok();
            }
            self.next += 1;
            self.frames = 0;
            self.requested = None;
        }
        if self.next >= self.items.len() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let item = &self.items[self.next];
        let painter = ui.painter();
        painter.rect_filled(ctx.content_rect().expand(4.0), 0.0, BG);
        let origin = Pos2::ZERO;
        let cell = Rect::from_min_size(origin, vec2(item.w as f32, item.h as f32));
        paint_item(&painter.with_clip_rect(cell), origin, item);
        self.frames += 1;
        if self.frames >= 2 && self.requested != Some(self.next) {
            self.requested = Some(self.next);
            let i = self.next;
            request_shot(&ctx, &self.shot, move |img| (i, img));
        }
        ctx.request_repaint();
    }
}

/// Entry point of `--render-gear`. Returns the process exit code.
pub fn run(out: PathBuf, kind: &str, manifest: Option<PathBuf>) -> i32 {
    let ppp = 1.0f32;
    let Some(manifest) = manifest else {
        eprintln!("render-gear: --manifest PATH is required");
        return 2;
    };
    let items = match load_manifest(&manifest) {
        Ok(v) => v.into_iter().filter(|i| kind == "all" || i.kind == kind).collect::<Vec<_>>(),
        Err(e) => {
            eprintln!("render-gear: {e}");
            return 2;
        }
    };
    if items.is_empty() {
        eprintln!("render-gear: no items for --kind {kind}");
        return 2;
    }
    let n = items.len();
    let errors = Arc::new(Mutex::new(Vec::new()));
    let max_w = items.iter().map(|i| i.w).max().unwrap_or(640) as f32;
    let max_h = items.iter().map(|i| i.h).max().unwrap_or(400) as f32;
    let options = render_options(
        egui::ViewportBuilder::default()
            .with_title("Stompdeck gear render")
            // Large enough for the biggest cell on any display scale up to two pixels per point.
            .with_inner_size([max_w * ppp.max(1.0) + 32.0, max_h * ppp.max(1.0) + 32.0])
            .with_resizable(false),
    );
    let errs = errors.clone();
    let res = eframe::run_native(
        "stompdeck-render-gear",
        options,
        Box::new(move |cc| {
            crate::theme::install_fonts(&cc.egui_ctx);
            crate::theme::install_style(&cc.egui_ctx);
            cc.egui_ctx.set_pixels_per_point(ppp);
            Ok(Box::new(GearRender {
                items,
                out,
                ppp,
                next: 0,
                frames: 0,
                requested: None,
                shot: Arc::new(Mutex::new(None)),
                errors: errs,
            }))
        }),
    );
    if report("render-gear", res, &errors) {
        println!("render-gear: {n} items written");
        0
    } else {
        1
    }
}

/// Bank shown by `--screenshot-main`, relative to the workspace root. It holds made-up presets,
/// and number 3 has a full chain of ten blocks.
const SHOT_SIZE: [f32; 2] = [1440.0, 900.0];

/// The real editor app for `--screenshot-main`, offline, at a fixed 1440 by 900 pixels.
struct MainShot {
    app: crate::app::EditorApp,
    out: PathBuf,
    stable: u32,
    requested: bool,
    shot: Arc<Mutex<Option<Arc<ColorImage>>>>,
    errors: Arc<Mutex<Vec<String>>>,
}

impl eframe::App for MainShot {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let done = self.shot.lock().ok().and_then(|mut s| s.take());
        if let Some(img) = done {
            let cell = crop(&img, SHOT_SIZE[0] as usize, SHOT_SIZE[1] as usize);
            if let Err(e) = write_png(&self.out, &cell) {
                self.errors.lock().map(|mut v| v.push(e)).ok();
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        eframe::App::ui(&mut self.app, ui, frame);
        // Once the app has set one pixel per point, size the window to the screenshot size.
        let size = ctx.content_rect().size();
        let ppp_ok = (ctx.pixels_per_point() - 1.0).abs() < 1e-3;
        if ppp_ok && (size.x - SHOT_SIZE[0]).abs() + (size.y - SHOT_SIZE[1]).abs() > 0.5 {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(SHOT_SIZE.into()));
            self.stable = 0;
        } else if ppp_ok {
            self.stable += 1;
        }
        if self.app.updates.in_flight() {
            // With `--preview-update live`, wait for the reply. The check's own deadline ends it.
            self.stable = self.stable.min(1);
        }
        if self.app.preview.drag.is_some() && ctx.input(|i| i.time) < 0.6 {
            // With `--preview-drag`, let the neighbours finish their slide.
            self.stable = self.stable.min(1);
        }
        // Let fonts, textures and layout settle for a few frames, then take one screenshot.
        if self.stable >= 6 && !self.requested {
            self.requested = true;
            request_shot(&ctx, &self.shot, |img| img);
        }
        ctx.request_repaint();
    }
}

/// Extra state for `--screenshot-main` previews. The default adds nothing and gives the
/// screenshot the visual test expects.
#[derive(Debug, Clone, Default)]
pub struct ShotOptions {
    /// `--show settings|settings-app|about|splash|update|file-open|file-save|file-folder` opens
    /// that sheet, dialog or overlay. `settings-app` scrolls the settings to the App rows at the
    /// end, and `splash` also comes as `splash-reading`, `splash-nounit` and `splash-error`.
    pub show: Option<String>,
    /// `--preview-update available|up-to-date|checking|failed|not-checked|placeholder|live` sets
    /// the update check's state, with a sample release 0.0.2 checked at 14:02 today. `live` runs
    /// the real check and waits for it. A debug build may point it at `STOMPDECK_UPDATE_API`.
    pub update: Option<String>,
    /// `--preview-unit set|factory` draws the window as if an RP360 XP with firmware 1.3.0 were
    /// connected. `set` shows changed device-wide settings and `factory` the defaults.
    pub unit: Option<String>,
    /// `--select N` selects the block in chain slot N, counting from 1.
    pub select: Option<String>,
    /// `--preview-drag FROM:TO` shows the pedalboard while slot FROM is dragged to place TO,
    /// counting from 1.
    pub drag: Option<String>,
}

impl ShotOptions {
    fn apply(&self, app: &mut crate::app::EditorApp) -> Result<(), String> {
        use crate::globals::GlobalId;
        match self.unit.as_deref() {
            None => {}
            Some(w @ ("set" | "factory")) => {
                let on = w == "set";
                app.preview.unit = true;
                app.unit_id = Some("RP360XP".into());
                app.firmware = Some(0x0103_0000);
                let (rec, mix) = if on { (18, 85) } else { (12, 50) };
                for (id, v) in [(GlobalId::Master, 75), (GlobalId::UsbRec, rec), (GlobalId::UsbMix, mix)] {
                    app.globals.get_mut(id).on_unit(v);
                }
            }
            Some(other) => return Err(format!("--preview-unit {other}: expected set or factory")),
        }
        if let Some(state) = self.update.as_deref() {
            app.updates = preview_updates(state)?;
        }
        let slot = |flag: &str, v: &str| -> Result<usize, String> {
            v.parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .ok_or(format!("{flag} {v}: expected a slot number from 1"))
        };
        if let Some(n) = self.select.as_deref() {
            app.act(crate::app::Action::SelectBlock(slot("--select", n)?));
        }
        if let Some(d) = self.drag.as_deref() {
            let (from, to) = d.split_once(':').ok_or(format!("--preview-drag {d}: expected FROM:TO"))?;
            app.preview.drag = Some((slot("--preview-drag", from)?, slot("--preview-drag", to)?));
        }
        // Screenshots show the splash only when `--show` asks for one of its four states, which
        // then stays frozen.
        app.splash = None;
        match self.show.as_deref() {
            None => {}
            Some("settings") => app.settings_open = true,
            Some("settings-app") => {
                app.settings_open = true;
                app.preview.settings_scroll_end = true;
            }
            Some("about") => app.dialog = Some(crate::app::Dialog::About),
            Some(state @ ("splash" | "splash-reading" | "splash-nounit" | "splash-error")) => {
                use crate::panels::splash::{Phase, Splash};
                let phase = match state {
                    "splash-reading" => Phase::Reading { model: "RP360 XP".into(), done: 37 },
                    "splash-nounit" => Phase::NoUnit,
                    "splash-error" => Phase::Error {
                        title: "The unit is in use by another program".into(),
                        help: "Close other programs using the unit, then Retry.".into(),
                    },
                    _ => Phase::Looking { connecting: false },
                };
                app.splash = Some(Splash::preview(phase));
            }
            Some("update") => app.dialog = Some(crate::app::Dialog::Update),
            Some(which @ ("file-open" | "file-save" | "file-folder")) => file_dialog_preview(app, which)?,
            Some(other) => {
                return Err(format!(
                    "--show {other}: expected settings, settings-app, about, splash[-reading|-nounit|-error], \
                     update, file-open, file-save or file-folder"
                ));
            }
        }
        Ok(())
    }
}

/// Opens a sample file dialog for `--show file-open|file-save|file-folder`. Open has a preset
/// selected, Save as shows the Replace question and Folder has a folder selected. The files live
/// in memory, so the screenshot shows no real folder of this computer.
fn file_dialog_preview(app: &mut crate::app::EditorApp, which: &str) -> Result<(), String> {
    use crate::file_dialog::Purpose;
    use crate::file_dialog::fs::{MemFs, Place, PlaceIcon, Places};
    let home = PathBuf::from(r"C:\Users\you");
    let docs = home.join("Documents");
    let sd = docs.join("Stompdeck");
    let fs = MemFs::new();
    fs.dir_at(sd.join("Backups"), (2025, 5, 17, 10, 12))
        .dir_at(sd.join("Gig 2025"), (2025, 4, 2, 19, 40))
        .dir_at(sd.join("Acoustic set"), (2025, 3, 28, 21, 5))
        .file(sd.join("user-bank-2025-05-15.rp360b"), 421_000, (2025, 5, 15, 21, 22))
        .file(sd.join("user-bank-2025-05-16.rp360b"), 421_000, (2025, 5, 16, 18, 3))
        .file(sd.join("Attic Echo.rp360p"), 3_900, (2025, 5, 16, 22, 41))
        .file(sd.join("Copper Sky.rp360p"), 3_900, (2025, 5, 16, 9, 15))
        .file(sd.join("Porch Light.rp360p"), 3_900, (2025, 5, 16, 14, 52))
        .file(sd.join("Slow River.rp360p"), 3_900, (2025, 5, 15, 20, 30))
        .hidden_file(sd.join("desktop.ini"));
    let known = [
        ("Desktop", PlaceIcon::Desktop),
        ("Documents", PlaceIcon::Documents),
        ("Downloads", PlaceIcon::Downloads),
        ("Music", PlaceIcon::Music),
    ]
    .map(|(n, icon)| {
        fs.dir(home.join(n));
        Place { label: n.into(), path: home.join(n), icon }
    })
    .to_vec();
    fs.dir(r"D:\").dir(home.join("OneDrive"));
    fs.set_places(Places {
        known,
        drives: vec![
            Place { label: "Local Disk (C:)".into(), path: PathBuf::from(r"C:\"), icon: PlaceIcon::Drive },
            Place { label: "Data (D:)".into(), path: PathBuf::from(r"D:\"), icon: PlaceIcon::Drive },
            Place { label: "OneDrive".into(), path: home.join("OneDrive"), icon: PlaceIcon::Cloud },
        ],
    });
    app.file_system = Arc::new(fs);
    app.files_folder = Some(sd.clone());
    app.recent_folders = vec![sd.join("Backups"), sd.join("Gig 2025")];
    app.dialog_places.clear();
    let (purpose, pick) = match which {
        "file-open" => (Purpose::OpenFile, "Copper Sky.rp360p"),
        "file-save" => (Purpose::SaveAs, "Attic Echo.rp360p"),
        _ => (Purpose::DefaultFolder, "Gig 2025"),
    };
    app.open_file_dialog(purpose.clone());
    let d = app.file_dialog.as_mut().ok_or("file dialog preview: the dialog did not open")?;
    if !d.settle(std::time::Duration::from_secs(2)) {
        return Err("file dialog preview: listing did not arrive".into());
    }
    d.select(pick);
    if purpose == Purpose::SaveAs {
        d.name = pick.to_owned();
        d.commit();
        if d.replace.is_none() {
            return Err("file dialog preview: no Replace question".into());
        }
    }
    Ok(())
}

/// The update check for `--preview-update STATE`.
fn preview_updates(state: &str) -> Result<crate::update::Updates, String> {
    use crate::update::{self, LocalTime, Release, Repo, Status, Updates, Version};
    let repo = Repo::from_url(crate::REPO_URL);
    let today = update::local_now();
    let at = LocalTime { hour: 14, minute: 2, ..today };
    let release = || {
        let url = match &repo {
            Some(r) => update::release_page(None, "v0.0.2", r),
            None => String::new(),
        };
        Release {
            version: Version::parse("0.0.2").expect("0.0.2 is not a valid version"),
            url,
            released: Some("12 Jan 2027".into()),
            notes: "- Bug fixes and small improvements\n- Faster start\n- Clearer messages\n- \u{2026}"
                .into(),
        }
    };
    let status = match state {
        "available" => Status::Available { release: release(), at },
        "up-to-date" => Status::UpToDate { at },
        "checking" => Status::Checking,
        "failed" => Status::Failed,
        "not-checked" => Status::NotChecked,
        "placeholder" => return Ok(Updates::new(None, repo, std::sync::Arc::new(update::NoNetwork))),
        "live" => {
            let mut u = crate::panels::updates::session_updates();
            u.start_done = true;
            if !u.start(true, None) {
                return Err("--preview-update live: no check possible (placeholder repository and no \
                            STOMPDECK_UPDATE_API in a debug build)"
                    .into());
            }
            return Ok(u);
        }
        other => {
            return Err(format!(
                "--preview-update {other}: expected available, up-to-date, checking, failed, not-checked, \
                 placeholder or live"
            ));
        }
    };
    Ok(Updates::preview(status, repo))
}

/// Entry point of `--screenshot-main`. Returns the process exit code.
pub fn screenshot_main(out: PathBuf, opts: ShotOptions) -> i32 {
    let backup = PathBuf::from(crate::app::FIXTURE_BANK);
    if !backup.is_file() {
        eprintln!("screenshot-main: {} not found (run from the workspace root)", backup.display());
        return 2;
    }
    let errors = Arc::new(Mutex::new(Vec::new()));
    let options = render_options(
        egui::ViewportBuilder::default()
            .with_title("Stompdeck main-window screenshot")
            .with_inner_size(SHOT_SIZE),
    );
    let errs = errors.clone();
    let res = eframe::run_native(
        "stompdeck-screenshot-main",
        options,
        Box::new(move |cc| {
            let open = format!("{}#3", backup.display());
            let mut app = crate::app::EditorApp::new(cc, None, Some(open));
            app.preview.ppp = Some(1.0);
            if let Err(e) = app.fill_library_from_backup(&backup).and_then(|()| opts.apply(&mut app)) {
                errs.lock().map(|mut v| v.push(e)).ok();
            }
            Ok(Box::new(MainShot {
                app,
                out,
                stable: 0,
                requested: false,
                shot: Arc::new(Mutex::new(None)),
                errors: errs,
            }))
        }),
    );
    if report("screenshot-main", res, &errors) { 0 } else { 1 }
}
