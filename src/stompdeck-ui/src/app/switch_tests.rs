// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — tests of the block switches, badges and drag marks as drawn
// Copyright (C) 2026 Micca Dev
//
// Clicks where the headless editor draws its pedals and checks what the frame painted. The
// preset is open as the edit buffer on the offline mock port, so whatever would be sent stays in
// the client's queue.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use eframe::egui::{self, Color32, Event, Modifiers, PointerButton, Pos2, Rect, Shape, pos2, vec2};
use serde_json::{Value, json};

use super::tests::{Ui3, clear_sky, click_at, frames, headless_unit, key_event, queued, run_frame, settle};
use super::*;
use crate::gear;
use crate::panels::board_art::{PedalSwitch, SlotArt};
use crate::widgets::controls::{ON_LABEL, ON_LED_DARK, ON_LED_LIT};

/// The editor showing `preset` as the unit's edit buffer, in sync and with nothing queued.
fn unit_with(preset: Value) -> Ui3 {
    let (ctx, mut app, mut frame) = headless_unit();
    app.preview.unit = true;
    show(&ctx, &mut app, &mut frame, preset);
    assert!(app.is_ready());
    (ctx, app, frame)
}

/// Makes `preset` the unit's edit buffer, as after a preset change on the unit.
fn show(ctx: &egui::Context, app: &mut EditorApp, frame: &mut eframe::Frame, preset: Value) {
    app.reread(Reread::Load);
    app.on_reply(Request::ReadContainer("preset".into()), Some(preset));
    frames(ctx, app, frame, 3);
    app.client.as_mut().unwrap().clear_queue();
}

/// Every shape of a frame, groups flattened.
fn shapes(out: &egui::FullOutput) -> Vec<&Shape> {
    fn walk<'a>(s: &'a Shape, all: &mut Vec<&'a Shape>) {
        match s {
            Shape::Vec(v) => v.iter().for_each(|s| walk(s, all)),
            Shape::Noop => {}
            s => all.push(s),
        }
    }
    let mut all = Vec::new();
    out.shapes.iter().for_each(|c| walk(&c.shape, &mut all));
    all
}

/// Every text of a frame with the box it was drawn in.
fn texts(out: &egui::FullOutput) -> Vec<(String, Rect)> {
    shapes(out)
        .into_iter()
        .filter_map(|s| match s {
            Shape::Text(t) => Some((t.galley.text().to_owned(), Rect::from_min_size(t.pos, t.galley.size()))),
            _ => None,
        })
        .collect()
}

/// The fill and stroke colours of a shape, or the vertex colours of a mesh.
fn colours(s: &Shape) -> Vec<Color32> {
    match s {
        Shape::Circle(c) => vec![c.fill, c.stroke.color],
        Shape::Rect(r) => vec![r.fill, r.stroke.color],
        Shape::LineSegment { stroke, .. } => vec![stroke.color],
        Shape::Mesh(m) => m.vertices.iter().map(|v| v.color).collect(),
        _ => Vec::new(),
    }
}

fn enable(app: &EditorApp, key: &str) -> Option<i64> {
    app.doc.as_ref().unwrap().chain().into_iter().find(|s| s.key == key).and_then(|s| s.enabled)
}

/// Clicks at `at` and runs the frame after it, which sends the edit.
fn click(ctx: &egui::Context, app: &mut EditorApp, frame: &mut eframe::Frame, at: Pos2) {
    click_at(ctx, app, frame, at);
    run_frame(ctx, app, frame, vec![]);
}

/// Checks that switching block `key` to `want` sent exactly one write, then empties the queue.
fn one_enable_write(app: &mut EditorApp, key: &str, want: i64, how: &str) {
    assert_eq!(
        queued(app),
        vec![Request::SetProp { path: format!("preset/fxc/{key}/ENABLE"), value: json!(want) }],
        "{how}: one write, to block {key}"
    );
    assert_eq!(enable(app, key), Some(want), "{how}: the editor shows it");
    app.client.as_mut().unwrap().clear_queue();
}

/// Fixture Sky with model `wire` at its catalogue defaults in the slot of its block type, and the
/// key of that slot.
fn preset_with(prefix: &str, wire: &str, params: &[(String, i64)]) -> (Value, String) {
    let mut v = clear_sky().to_value();
    let fxc = v["fxc"].as_object_mut().unwrap();
    let key = fxc
        .iter()
        .find(|(_, s)| {
            let name = s["fx"]["name"].as_str().or(s["name"].as_str()).unwrap_or_default();
            name.split('.').next() == Some(prefix)
        })
        .map(|(k, _)| k.clone())
        .unwrap_or_else(|| panic!("Fixture Sky has no {prefix} block"));
    let slot = fxc.get_mut(&key).unwrap();
    // EQ and Volume keep their values beside the name, the others in `fx`.
    let body = if slot.get("fx").is_some() { &mut slot["fx"] } else { slot };
    body["name"] = json!(wire);
    for (address, value) in params {
        body[address] = json!(value);
    }
    (v, key)
}

/// Block, wire prefix, wire name and default values of one effect model.
type PedalModel = (String, String, String, Vec<(String, i64)>);

/// Every effect model of the catalogue, from every block but the amp and the cabinets.
fn pedal_models(app: &EditorApp) -> Vec<PedalModel> {
    let catalog = app.catalog.as_ref().expect("the catalogue is not loaded");
    let mut all = Vec::new();
    for b in &catalog.blocks {
        let Some(prefix) = &b.wire_prefix else { continue };
        if b.block == "amp" {
            continue;
        }
        for m in &b.models {
            let Some(wire) = &m.wire_name else { continue };
            let params = m
                .params
                .iter()
                .filter(|d| d.address != "ENABLE")
                .map(|d| (d.address.clone(), d.default.unwrap_or(d.raw_min)))
                .collect();
            all.push((b.block.clone(), prefix.clone(), wire.clone(), params));
        }
    }
    all
}

/// For every effect model, a click on the footswitch or LED of either pedal and Space each send
/// one `ENABLE` write for that block, and both pedals are drawn to match. Volume has no `ENABLE`,
/// so its footswitch sends nothing.
#[test]
fn every_pedal_type_is_switched_by_its_footswitch_on_the_board_and_in_the_editor() {
    let (ctx, mut app, mut frame) = unit_with(clear_sky().to_value());
    settle(&ctx, &mut app, &mut frame);
    let models = pedal_models(&app);
    let mut blocks: std::collections::BTreeMap<String, usize> = Default::default();
    for (block, prefix, wire, params) in &models {
        let (preset, key) = preset_with(prefix, wire, params);
        let key = key.as_str();
        show(&ctx, &mut app, &mut frame, preset);
        let pos = app.doc.as_ref().unwrap().chain().iter().position(|s| s.key == *key).unwrap();
        app.doc.as_mut().unwrap().selected = pos;
        frames(&ctx, &mut app, &mut frame, 2);
        app.client.as_mut().unwrap().clear_queue();
        let slot = app.doc.as_ref().unwrap().chain()[pos].clone();
        assert_eq!(slot.wire_name.as_deref(), Some(wire.as_str()));
        let SlotArt::Pedal(finish) = app.slot_art(&slot) else { panic!("{wire}: not a pedal") };
        let painted = |app: &EditorApp| {
            let board = app
                .hooks
                .board_pedals
                .iter()
                .find(|p| p.key == *key)
                .cloned()
                .unwrap_or_else(|| panic!("{wire}: not on the pedalboard"));
            let big = app
                .hooks
                .big_pedal
                .clone()
                .filter(|p| p.key == *key)
                .unwrap_or_else(|| panic!("{wire}: no large pedal"));
            (board, big)
        };
        let (board, big) = painted(&app);
        let base = gear::pedal_size(&finish, 1.0);
        let big_sw = PedalSwitch::of(big.rect.min, big.rect.width() / base.x, &finish);
        let board_foot = app.hooks.board_switches.iter().find(|(k, _)| k == key).map(|(_, r)| *r);
        let board_led = app.hooks.board_leds.iter().find(|(k, _)| k == key).map(|(_, r)| *r);

        if block == "volume" {
            // Without an ENABLE there is no LED or switch, and a click on the footswitch writes
            // nothing.
            assert_eq!(slot.enabled, None);
            assert!(!board.led && !big.led, "{wire}: no LED");
            assert!(
                board_foot.is_none() && board_led.is_none(),
                "{wire}: nothing to switch on the pedalboard"
            );
            let on_board = PedalSwitch::of(board.rect.min, board.rect.width() / base.x, &finish);
            for at in [on_board.foot.0, big_sw.foot.0, big_sw.led.center()] {
                click(&ctx, &mut app, &mut frame, at);
                assert!(
                    queued(&app).is_empty(),
                    "{wire}: the footswitch does nothing, sent {:?}",
                    queued(&app)
                );
            }
            assert!(
                ctx.read_response(egui::Id::unique(("bigfs", key))).is_none(),
                "{wire}: no switch on the large pedal"
            );
            assert!(ctx.read_response(egui::Id::unique(("onsw", key))).is_none(), "{wire}: no ON button");
            *blocks.entry(block.clone()).or_default() += 1;
            continue;
        }

        let was = slot.enabled.unwrap_or_else(|| panic!("{wire}: has an ENABLE"));
        assert!(board.led && big.led, "{wire}: a LED on both pedals");
        assert_eq!((board.on, big.on), (was == 1, was == 1), "{wire}: painted as the preset has it");
        // The footswitch sits inside the pedal, where the art draws it.
        let foot = board_foot.unwrap_or_else(|| panic!("{wire}: no footswitch on the pedalboard"));
        let led = board_led.unwrap_or_else(|| panic!("{wire}: no LED on the pedalboard"));
        assert!(
            board.rect.expand(1.0).contains_rect(foot) && board.rect.expand(1.0).contains_rect(led),
            "{wire}: {foot:?} {led:?} in {:?}",
            board.rect
        );
        assert!(big.rect.contains_rect(big_sw.foot_rect()), "{wire}: large pedal's footswitch");
        let places = [
            ("board footswitch", foot.center()),
            // Off-centre, still on the round switch.
            ("board footswitch (edge)", foot.center() + vec2(foot.width() * 0.3, foot.width() * 0.3)),
            ("board LED", led.center()),
            ("editor footswitch", big_sw.foot.0),
            ("editor footswitch (edge)", big_sw.foot.0 - vec2(big_sw.foot.1 * 0.6, big_sw.foot.1 * 0.6)),
            ("editor LED", big_sw.led.center()),
        ];
        let mut now = was;
        for (how, at) in places {
            let how = format!("{wire} {how}");
            click(&ctx, &mut app, &mut frame, at);
            now = 1 - now;
            one_enable_write(&mut app, key, now, &how);
            let (board, big) = painted(&app);
            assert_eq!(
                (board.on, big.on),
                (now == 1, now == 1),
                "{how}: both pedals painted {}",
                if now == 1 { "on" } else { "bypassed" }
            );
            assert!(app.picker.is_none(), "{how}: no picker");
            assert_eq!(app.doc.as_ref().unwrap().selected, pos, "{how}: the selection stays");
        }
        run_frame(&ctx, &mut app, &mut frame, vec![key_event(egui::Key::Space, Modifiers::NONE)]);
        run_frame(&ctx, &mut app, &mut frame, vec![]);
        one_enable_write(&mut app, key, 1 - now, &format!("{wire} Space"));
        // The other blocks never moved.
        let rest = |p: &DevicePreset| -> Vec<(String, Option<i64>)> {
            p.chain().into_iter().filter(|s| s.key != *key).map(|s| (s.key, s.enabled)).collect()
        };
        assert_eq!(
            rest(&app.doc.as_ref().unwrap().buf),
            rest(&clear_sky()),
            "{wire}: only its own block changed"
        );
        *blocks.entry(block.clone()).or_default() += 1;
    }
    let counted: Vec<(&str, usize)> = blocks.iter().map(|(b, n)| (b.as_str(), *n)).collect();
    println!("pedal models switched: {counted:?} ({} in all)", models.len());
    for b in ["wah", "compressor", "distortion", "eq", "gate", "mod", "delay", "reverb", "volume"] {
        assert!(blocks.get(b).is_some_and(|n| *n > 0), "no {b} model was tested");
    }
}

/// A click on the body of a pedalboard pedal, away from its switch, only selects it.
#[test]
fn a_click_beside_the_footswitch_selects_and_does_not_switch() {
    let (ctx, mut app, mut frame) = unit_with(clear_sky().to_value());
    settle(&ctx, &mut app, &mut frame);
    app.client.as_mut().unwrap().clear_queue();
    let wah = app.hooks.board_pedals.iter().find(|p| p.key == "0").cloned().unwrap();
    app.doc.as_mut().unwrap().selected = 5;
    run_frame(&ctx, &mut app, &mut frame, vec![]);
    click(&ctx, &mut app, &mut frame, pos2(wah.rect.center().x, wah.rect.top() + wah.rect.height() * 0.3));
    assert!(queued(&app).is_empty(), "the treadle is not a switch: {:?}", queued(&app));
    assert_eq!(app.doc.as_ref().unwrap().selected, 0, "the wah is selected");
}

/// An edited block gets no orange dot on the pedalboard.
#[test]
fn no_edited_dot_on_the_board() {
    let (ctx, mut app, mut frame) = unit_with(clear_sky().to_value());
    settle(&ctx, &mut app, &mut frame);
    app.apply(Action::ToggleBlock("5".into(), ToggleFrom::Board));
    app.apply(Action::ToggleBlock("0".into(), ToggleFrom::Board));
    run_frame(&ctx, &mut app, &mut frame, vec![]);
    let out = run_frame(&ctx, &mut app, &mut frame, vec![]);
    let d = app.doc.as_ref().unwrap();
    assert!(d.dirty() && d.block_dirty("5") && d.block_dirty("0"), "the preset is modified");
    let board = app.hooks.board_pedals.iter().fold(Rect::NOTHING, |r, p| r.union(p.rect)).expand(12.0);
    assert!(board.is_positive());
    let warn = crate::theme::p().warn;
    let dots = |inside: bool| -> Vec<Pos2> {
        shapes(&out)
            .into_iter()
            .filter_map(|s| match s {
                Shape::Circle(c) if c.fill == warn && board.contains(c.center) == inside => Some(c.center),
                _ => None,
            })
            .collect()
    };
    assert!(dots(true).is_empty(), "orange dots on the board: {:?}", dots(true));
    // As a control, the title bar's modified dot is still found.
    assert!(!dots(false).is_empty(), "the preset badge keeps its dot");
}

const BADGES: [&str; 7] = ["EXP", "EXP2", "VSW", "LFO", "A", "B", "C"];

/// On the pedalboard each badge row is centred on its pedal, even when it is wider than the pedal.
/// The large pedal in the editor shows no badges.
#[test]
fn board_badges_are_centred_and_the_editor_pedal_has_none() {
    let (ctx, mut app, mut frame) = unit_with(clear_sky().to_value());
    settle(&ctx, &mut app, &mut frame);
    for (key, want) in [("0", vec!["EXP2", "VSW"]), ("6", vec!["EXP"]), ("7", vec!["A"]), ("8", vec!["B"])] {
        let pos = app.doc.as_ref().unwrap().chain().iter().position(|s| s.key == key).unwrap();
        app.doc.as_mut().unwrap().selected = pos;
        run_frame(&ctx, &mut app, &mut frame, vec![]);
        let out = run_frame(&ctx, &mut app, &mut frame, vec![]);
        let pedal = app.hooks.board_pedals.iter().find(|p| p.key == key).unwrap().rect;
        let big = app.hooks.big_pedal.clone().unwrap();
        assert_eq!(big.key, key);
        let all = texts(&out);
        // The badge row is the badge texts right above this pedal.
        let above = Rect::from_min_max(
            pos2(pedal.center().x - 44.0, pedal.top() - 30.0),
            pos2(pedal.center().x + 44.0, pedal.top()),
        );
        let mut row: Vec<&(String, Rect)> =
            all.iter().filter(|(t, r)| BADGES.contains(&t.as_str()) && above.contains(r.center())).collect();
        row.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
        let names: Vec<&str> = row.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(names, want, "badges over block {key}");
        // A chip is the text box plus 5 px of padding on each side.
        let (left, right) = (row[0].1.left() - 5.0, row[row.len() - 1].1.right() + 5.0);
        let centre = (left + right) / 2.0;
        assert!(
            (centre - pedal.center().x).abs() <= 0.75,
            "block {key}: badge row centred at {centre}, pedal at {}",
            pedal.center().x
        );
        if key == "0" {
            let (over_l, over_r) = (pedal.left() - left, right - pedal.right());
            assert!(over_l > 0.0 && over_r > 0.0, "the wah's row is wider than the wah: {over_l} / {over_r}");
            assert!((over_l - over_r).abs() <= 1.5, "and hangs over equally: {over_l} / {over_r}");
        }
        // Nothing of the kind on or around the large pedal.
        let stage = big.rect.expand(24.0);
        let on_big: Vec<&(String, Rect)> = all
            .iter()
            .filter(|(t, r)| {
                stage.contains(r.center()) && (BADGES.contains(&t.as_str()) || t.starts_with("FS "))
            })
            .collect();
        assert!(on_big.is_empty(), "badges on the large pedal of block {key}: {on_big:?}");
    }
}

fn pointer(at: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

/// While a pedal or the amp marker is dragged, the neighbours make room for a landing slot of its
/// size and no caret is drawn. Esc cancels and sends nothing.
#[test]
fn dragging_shows_a_landing_slot_of_the_items_size_and_no_caret() {
    for reduce_motion in [false, true] {
        let (ctx, mut app, mut frame) = unit_with(clear_sky().to_value());
        app.reduce_motion = reduce_motion;
        settle(&ctx, &mut app, &mut frame);
        let accent = crate::theme::p().accent;
        // No caret between two slots on the pedalboard row.
        let row = app
            .hooks
            .board_pedals
            .iter()
            .fold(Rect::NOTHING, |r, p| r.union(p.rect))
            .expand2(vec2(60.0, 4.0));
        let dashes = |out: &egui::FullOutput| {
            shapes(out)
                .into_iter()
                .filter(|s| matches!(s, Shape::LineSegment { points, stroke } if stroke.color == accent && row.contains(points[0])))
                .count()
        };
        // At rest the row has a few orange knob detent marks of its own, and dragging must add
        // none.
        let at_rest = dashes(&run_frame(&ctx, &mut app, &mut frame, vec![]));
        let marker = ctx.read_response(egui::Id::unique("amp_marker")).expect("amp marker").rect;
        let wah = app.hooks.board_pedals.iter().find(|p| p.key == "0").unwrap().rect;
        let dly = app.hooks.board_pedals.iter().find(|p| p.key == "8").unwrap().rect;
        // What is dragged, where it is grabbed, its size and how far the pointer moves.
        let cases = [
            ("the wah", pos2(wah.center().x, wah.top() + 20.0), wah.size(), 260.0),
            ("the delay", pos2(dly.center().x, dly.top() + 20.0), dly.size(), -300.0),
            ("the amp marker", marker.center(), marker.size(), 200.0),
        ];
        for (what, grab, size, dx) in cases {
            let rest: Vec<Rect> = app.hooks.board_pedals.iter().map(|p| p.rect).collect();
            run_frame(&ctx, &mut app, &mut frame, vec![Event::PointerMoved(grab)]);
            run_frame(&ctx, &mut app, &mut frame, vec![pointer(grab, true)]);
            let (mut seen, mut last) = (0, None);
            for step in 1..=10 {
                let at = grab + vec2(dx * step as f32 / 10.0, 0.0);
                let out = run_frame(&ctx, &mut app, &mut frame, vec![Event::PointerMoved(at)]);
                assert_eq!(dashes(&out), at_rest, "{what}: dashed accent lines while dragging");
                if let Some(slot) = app.hooks.landing_slot {
                    seen += 1;
                    assert!(
                        (slot.size() - size).abs().max_elem() <= 0.51,
                        "{what}: landing slot {:?}, the item is {size:?}",
                        slot.size()
                    );
                    last = Some(slot);
                }
            }
            assert!(
                app.board_drag.is_some() && seen >= 8,
                "{what}: dragged, landing slot seen in {seen} frames"
            );
            let slot = last.unwrap();
            assert!(
                (slot.center().x - grab.x).abs() > 40.0,
                "{what}: the slot moved with the pointer ({slot:?})"
            );
            let moved = app
                .hooks
                .board_pedals
                .iter()
                .zip(&rest)
                .filter(|(p, r)| (p.rect.left() - r.left()).abs() > 0.5)
                .count();
            assert!(moved > 0, "{what}: the neighbours make room");
            // The landing slot is drawn faintly, with a thin grey ring and an almost clear fill.
            let out = run_frame(&ctx, &mut app, &mut frame, vec![]);
            let ring = crate::theme::hex("#2B2F3A");
            let fill = Color32::from_rgba_premultiplied(6, 6, 6, 6);
            let drawn = shapes(&out).into_iter().any(
                |s| matches!(s, Shape::Rect(r) if r.rect == slot && r.stroke.color == ring && r.stroke.width == 1.0),
            );
            let filled = shapes(&out)
                .into_iter()
                .any(|s| matches!(s, Shape::Rect(r) if r.rect == slot && r.fill == fill));
            assert!(drawn && filled, "{what}: landing slot painted (ring {drawn}, fill {filled})");
            // Esc cancels, so nothing moves or is sent and the slot is gone.
            run_frame(&ctx, &mut app, &mut frame, vec![key_event(egui::Key::Escape, Modifiers::NONE)]);
            run_frame(&ctx, &mut app, &mut frame, vec![pointer(grab + vec2(dx, 0.0), false)]);
            let out = run_frame(&ctx, &mut app, &mut frame, vec![Event::PointerMoved(pos2(5.0, 5.0))]);
            assert!(app.board_drag.is_none() && app.hooks.landing_slot.is_none(), "{what}: no slot at rest");
            assert_eq!(dashes(&out), at_rest);
            assert!(queued(&app).is_empty(), "{what}: a cancelled drag sends nothing");
            frames(&ctx, &mut app, &mut frame, 3);
        }
    }
}

/// The neighbours of a dragged pedal slide to their new places, or jump there at once with Reduce
/// motion.
#[test]
fn neighbours_slide_unless_reduce_motion() {
    let first_step = |reduce_motion: bool| -> f32 {
        let (ctx, mut app, mut frame) = unit_with(clear_sky().to_value());
        app.reduce_motion = reduce_motion;
        settle(&ctx, &mut app, &mut frame);
        let wah = app.hooks.board_pedals.iter().find(|p| p.key == "0").unwrap().rect;
        let next = app.hooks.board_pedals.iter().find(|p| p.key == "1").unwrap().rect;
        let grab = pos2(wah.center().x, wah.top() + 20.0);
        run_frame(&ctx, &mut app, &mut frame, vec![Event::PointerMoved(grab)]);
        run_frame(&ctx, &mut app, &mut frame, vec![pointer(grab, true)]);
        run_frame(&ctx, &mut app, &mut frame, vec![Event::PointerMoved(grab + vec2(30.0, 0.0))]);
        // Past the middle of the next pedal, which has to move left by the wah's width and a gap.
        run_frame(&ctx, &mut app, &mut frame, vec![Event::PointerMoved(pos2(next.center().x + 6.0, grab.y))]);
        let now = app.hooks.board_pedals.iter().find(|p| p.key == "1").unwrap().rect;
        assert!(app.board_drag.is_some());
        next.left() - now.left()
    };
    let jump = first_step(true);
    let slide = first_step(false);
    assert!(jump > 20.0, "Reduce motion: the neighbour is at its new place at once (moved {jump})");
    assert!(slide < jump - 5.0, "else it is still sliding there (moved {slide} of {jump})");
}

/// The ON button keeps its label in both states and shows the state with its LED. A click and
/// Space switch the block, and the window never says "BYPASS".
#[test]
fn the_on_button_shows_a_led_and_never_says_bypass() {
    let (ctx, mut app, mut frame) = unit_with(clear_sky().to_value());
    settle(&ctx, &mut app, &mut frame);
    let lit: Vec<Color32> = ON_LED_LIT.iter().map(|h| crate::theme::hex(h)).collect();
    let dark = crate::theme::hex(ON_LED_DARK);
    let no_bypass = |all: &[(String, Rect)], when: &str| {
        let said: Vec<&(String, Rect)> =
            all.iter().filter(|(t, _)| t.to_uppercase().contains("BYPASS")).collect();
        assert!(said.is_empty(), "{when}: BYPASS drawn: {said:?}");
        assert!(all.iter().any(|(t, _)| t == "AMP ON"), "{when}: the amp column says AMP ON");
    };
    // Block 8 is the delay, off and on footswitch B, and block 9 the reverb, which is on.
    for key in ["8", "9"] {
        let pos = app.doc.as_ref().unwrap().chain().iter().position(|s| s.key == key).unwrap();
        app.doc.as_mut().unwrap().selected = pos;
        run_frame(&ctx, &mut app, &mut frame, vec![]);
        for round in 0..3 {
            let out = run_frame(&ctx, &mut app, &mut frame, vec![]);
            let on = enable(&app, key) == Some(1);
            let state = if on { "on" } else { "bypassed" };
            let button = ctx.read_response(egui::Id::unique(("onsw", key))).expect("ON button").rect;
            assert!((button.height() - 30.0).abs() < 0.01, "h30: {button:?}");
            let all = texts(&out);
            let label: Vec<&str> =
                all.iter().filter(|(_, r)| button.contains(r.center())).map(|(t, _)| t.as_str()).collect();
            assert_eq!(label, [ON_LABEL], "block {key} {state}: the label");
            no_bypass(&all, &format!("block {key} {state}"));
            // The LED sits at the button's left.
            let led = Rect::from_center_size(pos2(button.left() + 17.0, button.center().y), vec2(12.0, 12.0));
            let in_led: Vec<Color32> = shapes(&out)
                .into_iter()
                .filter(|s| {
                    let b = s.visual_bounding_rect();
                    led.contains(b.center()) && b.width() <= 14.0
                })
                .flat_map(colours)
                .collect();
            let (has_lit, has_dark) = (in_led.iter().any(|c| lit.contains(c)), in_led.contains(&dark));
            assert_eq!(
                (has_lit, has_dark),
                (on, !on),
                "block {key} {state}: LED lit {has_lit}, dark {has_dark}"
            );
            match round {
                0 => {
                    click(&ctx, &mut app, &mut frame, button.center());
                    one_enable_write(&mut app, key, i64::from(!on), "ON button");
                }
                1 => {
                    run_frame(&ctx, &mut app, &mut frame, vec![key_event(egui::Key::Space, Modifiers::NONE)]);
                    run_frame(&ctx, &mut app, &mut frame, vec![]);
                    one_enable_write(&mut app, key, i64::from(!on), "Space");
                }
                _ => {}
            }
        }
        // Switching the amp off and on again keeps "AMP ON" and never shows "BYPASS".
        app.apply(Action::ToggleBlock("3".into(), ToggleFrom::Stage));
        run_frame(&ctx, &mut app, &mut frame, vec![]);
        let out = run_frame(&ctx, &mut app, &mut frame, vec![]);
        no_bypass(&texts(&out), &format!("amp ENABLE {:?}", enable(&app, "3")));
        app.client.as_mut().unwrap().clear_queue();
    }
}

/// The toe switch and the pedal's value leave the preset unmodified, with no undo step and nothing
/// to send. The editor's own switch of the same block is still an edit.
#[test]
fn the_toe_switch_and_the_pedal_are_never_edits() {
    let (ctx, mut app, mut frame) = unit_with(clear_sky().to_value());
    settle(&ctx, &mut app, &mut frame);
    let state = |app: &EditorApp| {
        let d = app.doc.as_ref().unwrap();
        (d.dirty(), d.undo_depth())
    };
    // The toe switch, from the unit's message.
    app.on_notification("np".into(), Some("preset/fxc/0/ENABLE".into()), Some(json!(1)));
    assert_eq!(enable(&app, "0"), Some(1), "shown");
    assert_eq!(state(&app), (false, 0), "toe switch on: not an edit");
    // The pedal, read while the wah is on, and the switch read without a message.
    app.pedal_watch = crate::pedal_poll::targets(&app.doc.as_ref().unwrap().buf);
    app.on_watched("preset/fxc/0/fx/PEDAL", json!(57));
    app.on_watched("preset/fxc/0/ENABLE", json!(0));
    assert_eq!(enable(&app, "0"), Some(0));
    assert_eq!(state(&app), (false, 0), "pedal moved, toe switch off: not an edit");
    app.sync_device();
    assert!(queued(&app).is_empty(), "nothing is sent for it: {:?}", queued(&app));
    let out = run_frame(&ctx, &mut app, &mut frame, vec![]);
    assert!(!texts(&out).iter().any(|(t, _)| t.starts_with("Edited")), "no Edited mark");
    // A footswitch the pedal does not own, such as A on block 7, still changes the preset.
    app.on_notification("np".into(), Some("preset/fxc/7/ENABLE".into()), Some(json!(0)));
    assert!(state(&app).0, "footswitch A: the preset differs from the stored one");
    app.on_notification("np".into(), Some("preset/fxc/7/ENABLE".into()), Some(json!(1)));
    assert_eq!(state(&app), (false, 0));
    // The editor's own switch of the wah is an edit, and stays one when the unit confirms it.
    app.apply(Action::ToggleBlock("0".into(), ToggleFrom::Board));
    app.sync_device();
    one_enable_write(&mut app, "0", 1, "the editor's switch");
    app.on_watched("preset/fxc/0/ENABLE", json!(1));
    assert_eq!(state(&app), (true, 1), "the editor's own switch is an edit");
    // Pressing the toe switch after that turns the wah off again, as stored.
    app.on_notification("np".into(), Some("preset/fxc/0/ENABLE".into()), Some(json!(0)));
    assert_eq!((enable(&app, "0"), state(&app).0), (Some(0), false));
}

/// The string literals of Rust source `text` before its test module, skipping comments.
fn string_literals(text: &str) -> Vec<String> {
    let text = text.split("\n#[cfg(test)]\nmod ").next().unwrap_or_default();
    let c: Vec<char> = text.chars().collect();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < c.len() {
        match c[i] {
            '/' if c.get(i + 1) == Some(&'/') => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
            }
            '/' if c.get(i + 1) == Some(&'*') => {
                while i < c.len() && !(c[i] == '*' && c.get(i + 1) == Some(&'/')) {
                    i += 1;
                }
                i += 2;
            }
            // A char literal such as 'x', '\n' or '"', or a lifetime.
            '\'' if c.get(i + 1) == Some(&'\\') => {
                i += 3;
                while i < c.len() && c[i] != '\'' {
                    i += 1;
                }
                i += 1;
            }
            '\'' if c.get(i + 2) == Some(&'\'') => i += 3,
            'r' if matches!(c.get(i + 1), Some('"' | '#'))
                && (i == 0 || !(c[i - 1].is_alphanumeric() || c[i - 1] == '_')) =>
            {
                let hashes = c[i + 1..].iter().take_while(|x| **x == '#').count();
                if c.get(i + 1 + hashes) != Some(&'"') {
                    i += 1;
                    continue;
                }
                let from = i + 2 + hashes;
                let mut j = from;
                while j < c.len()
                    && !(c[j] == '"'
                        && c[j + 1..].iter().take(hashes).filter(|x| **x == '#').count() == hashes)
                {
                    j += 1;
                }
                out.push(c[from..j.min(c.len())].iter().collect());
                i = j + 1 + hashes;
            }
            '"' => {
                let from = i + 1;
                let mut j = from;
                while j < c.len() && c[j] != '"' {
                    j += if c[j] == '\\' { 2 } else { 1 };
                }
                out.push(c[from..j.min(c.len())].iter().collect());
                i = j + 1;
            }
            _ => i += 1,
        }
    }
    out
}

/// No string in the app and core sources and no label of the shipped catalogue says "bypass".
/// Identifiers, comments and tests may still use the word.
#[test]
fn no_visible_string_says_bypass() {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).expect("read_dir").flatten() {
            let p = e.path();
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            if p.is_dir() {
                if name != "tests" && name != "examples" && name != "benches" {
                    walk(&p, out);
                }
            } else if name.ends_with(".rs") && !name.ends_with("tests.rs") && name != "link_bench.rs" {
                out.push(p);
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    walk(&root.join("stompdeck-ui/src"), &mut files);
    walk(&root.join("stompdeck-core/src"), &mut files);
    assert!(files.len() > 40, "found {} source files", files.len());
    let mut said = Vec::new();
    let mut strings = 0;
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap().replace("\r\n", "\n");
        for s in string_literals(&text) {
            strings += 1;
            if s.to_lowercase().contains("bypass") {
                said.push(format!("{}: {s:?}", f.file_name().unwrap().to_string_lossy()));
            }
        }
    }
    assert!(strings > 2000, "only {strings} strings found: the scan is broken");
    assert!(said.is_empty(), "\"bypass\" in a string the user can see:\n{}", said.join("\n"));

    // The scan finds strings and skips comments, chars and the test module.
    let found = string_literals(
        "let a = \"Bypass\"; // \"x\"\nlet q = '\"'; let r = r#\"By \"pass\"#;\n#[cfg(test)]\nmod tests { \"t\" }",
    );
    assert_eq!(found, vec!["Bypass".to_owned(), "By \"pass".to_owned()]);

    // The shipped catalogue's block and model names and its value labels.
    let cat = stompdeck_core::model::Catalog::shipped();
    let mut labels: Vec<&str> = cat.enums.values().flatten().map(String::as_str).collect();
    for b in &cat.blocks {
        labels.push(&b.block);
        labels.extend(b.models.iter().map(|m| m.display_name.as_str()));
    }
    assert!(labels.len() > 200);
    let said: Vec<&&str> = labels.iter().filter(|l| l.to_lowercase().contains("bypass")).collect();
    assert!(said.is_empty(), "\"bypass\" in the catalogue's labels: {said:?}");

    // What the app says instead.
    let chain = cat
        .blocks
        .iter()
        .flat_map(|b| &b.models)
        .find_map(|m| m.param("ENABLE"))
        .expect("a block with ENABLE");
    assert_eq!(
        (cat.display_value(chain, 0), cat.display_value(chain, 1)),
        ("Off".to_owned(), "On".to_owned())
    );
}
