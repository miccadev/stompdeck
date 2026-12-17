// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — preset summaries of the library
// Copyright (C) 2026 Micca Dev
//
// What the library shows of each bank slot and file, cached and rebuilt only when the name or
// chain changes. Preset files are read when their folder is scanned, so drawing never reads disk.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! Cached summaries of the preset library.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;
use stompdeck_core::model::{ChainSlot, DevicePreset};

use crate::app::{EditorApp, SlotState};
use crate::doc::{Source, model_body_ref};
use crate::theme;

/// What the library shows of one preset, worked out from its name, its chain and the catalogue.
/// It is rebuilt only when the slot's name or [`chain_sig`] changes.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SlotSummary {
    /// Name this summary was built from.
    pub(super) name: Option<String>,
    /// Chain signature this summary was built from, as made by [`chain_sig`].
    pub(super) sig: Vec<(String, Option<String>, Option<i64>)>,
    /// Catalogue block name and on state of each chain slot, in chain order.
    pub(super) dots: Vec<(String, bool)>,
    /// Model display names of `amp.*` slots.
    pub(super) amps: Vec<String>,
    /// Lower-cased slot name, empty when unnamed.
    pub(super) name_lc: String,
    /// Lower-cased model display names, in chain order.
    pub(super) models_lc: Vec<String>,
    /// Row tooltip with the amp model or block family of each slot.
    pub(super) tooltip: String,
}

/// Per-slot summaries of the user and factory banks, and what the Files tab shows of each file.
/// `None` means not built yet.
#[derive(Debug, Default)]
pub struct SummaryCache {
    /// User bank, by slot.
    pub(super) user: Vec<Option<SlotSummary>>,
    /// Factory bank, by slot.
    pub(super) factory: Vec<Option<SlotSummary>>,
    /// Preset files of the Files tab, by path. Read when the folder is scanned, never while drawing.
    pub(super) files: HashMap<PathBuf, FilePreview>,
    /// Expanded bank files of the Files tab, by path and then by preset.
    pub(super) banks: HashMap<PathBuf, Vec<Option<SlotSummary>>>,
}

/// A preset file's contents and summary, with the file time and size they were read at.
#[derive(Debug)]
pub(super) struct FilePreview {
    /// Modification time and size of the file when it was read.
    pub(super) stamp: Option<(SystemTime, u64)>,
    /// The preset, or `None` if the file could not be read.
    pub(super) preset: Option<DevicePreset>,
    /// Summary of `preset`.
    pub(super) summary: Option<SlotSummary>,
}

/// Modification time and size of `path`, which tell whether a cached read is still current.
pub(super) fn file_stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// The parts of each chain slot that the summary depends on, read without copying parameters.
/// Yields the `fxc` key, model wire name and ENABLE of each slot in map order.
fn chain_sig(preset: Option<&DevicePreset>) -> impl Iterator<Item = (&str, Option<&str>, Option<i64>)> {
    preset.and_then(|p| p.as_object().get("fxc")).and_then(Value::as_object).into_iter().flatten().filter_map(
        |(key, v)| {
            let obj = v.as_object()?;
            let enabled = obj.get("ENABLE").and_then(Value::as_i64);
            let body = model_body_ref(obj);
            Some((key.as_str(), body.get("name").and_then(Value::as_str), enabled))
        },
    )
}

impl SlotSummary {
    fn build(
        name: Option<&str>,
        preset: Option<&DevicePreset>,
        block_name: impl Fn(&ChainSlot) -> String,
        model_name: impl Fn(&ChainSlot) -> String,
    ) -> Self {
        let chain = preset.map(|p| p.chain()).unwrap_or_default();
        let mut sum = SlotSummary {
            name: name.map(str::to_owned),
            sig: chain_sig(preset).map(|(k, w, e)| (k.to_owned(), w.map(str::to_owned), e)).collect(),
            dots: Vec::with_capacity(chain.len()),
            amps: Vec::new(),
            name_lc: name.unwrap_or_default().to_lowercase(),
            models_lc: Vec::with_capacity(chain.len()),
            tooltip: String::new(),
        };
        let mut tip: Vec<String> = Vec::with_capacity(chain.len());
        for s in &chain {
            let b = block_name(s);
            let m = model_name(s);
            if s.prefix() == Some("amp") {
                sum.amps.push(m.clone());
            }
            sum.models_lc.push(m.to_lowercase());
            tip.push(if b == "amp" { m } else { theme::family_short(&b).to_owned() });
            sum.dots.push((b, s.enabled != Some(0)));
        }
        sum.tooltip = tip.join(" · ");
        sum
    }

    /// Whether the summary still matches a slot with this name and preset.
    fn is_for(&self, name: Option<&str>, preset: Option<&DevicePreset>) -> bool {
        self.name.as_deref() == name
            && self.sig.iter().map(|(k, w, e)| (k.as_str(), w.as_deref(), *e)).eq(chain_sig(preset))
    }
}

/// Rebuild the cached summaries of `items` whose name or preset changed. Returns how many were
/// rebuilt.
fn refresh_list<'a>(
    cache: &mut Vec<Option<SlotSummary>>,
    items: impl ExactSizeIterator<Item = (Option<&'a str>, Option<&'a DevicePreset>)>,
    build: impl Fn(Option<&str>, Option<&DevicePreset>) -> SlotSummary,
) -> usize {
    cache.resize(items.len(), None);
    let mut rebuilt = 0;
    for (c, (name, preset)) in cache.iter_mut().zip(items) {
        if !c.as_ref().is_some_and(|c| c.is_for(name, preset)) {
            *c = Some(build(name, preset));
            rebuilt += 1;
        }
    }
    rebuilt
}

fn slot_items(bank: &[SlotState]) -> impl ExactSizeIterator<Item = (Option<&str>, Option<&DevicePreset>)> {
    bank.iter().map(|s| (s.name.as_deref(), s.preset.as_ref()))
}

impl EditorApp {
    /// Brings the cached summaries of the user or factory bank up to date.
    pub(super) fn refresh_summaries(&mut self, factory: bool) {
        let mut cache = std::mem::take(&mut self.lib.summaries);
        let build = |name: Option<&str>, preset: Option<&DevicePreset>| self.summarize(name, preset);
        if factory {
            refresh_list(&mut cache.factory, slot_items(&self.lib.factory), build);
        } else {
            refresh_list(&mut cache.user, slot_items(&self.lib.user), build);
        }
        self.lib.summaries = cache;
    }

    /// Brings the summaries of the expanded bank files up to date. Rows of a bank file carry no
    /// name of their own in the summary, as file rows are searched by name elsewhere.
    pub(super) fn refresh_bank_file_summaries(&mut self) {
        let mut banks = std::mem::take(&mut self.lib.summaries.banks);
        banks.retain(|path, _| self.lib.expanded.iter().any(|(p, _)| p == path));
        for (path, presets) in &self.lib.expanded {
            let cache = banks.entry(path.clone()).or_default();
            refresh_list(cache, presets.iter().map(|p| (None, Some(p))), |n, p| self.summarize(n, p));
        }
        self.lib.summaries.banks = banks;
    }

    /// Reads the preset files in `files` that are new or whose time or size changed since they were
    /// last read, and forgets files that are gone. Returns how many files were read.
    pub(super) fn refresh_file_previews(&mut self) -> usize {
        let mut cache = std::mem::take(&mut self.lib.summaries.files);
        cache.retain(|path, _| self.lib.files.iter().any(|f| !f.is_bank && f.path == *path));
        let mut read = 0;
        for f in self.lib.files.iter().filter(|f| !f.is_bank) {
            let stamp = file_stamp(&f.path);
            if stamp.is_some() && cache.get(&f.path).is_some_and(|c| c.stamp == stamp) {
                continue;
            }
            let preset = stompdeck_core::files::read_preset_file(&f.path).ok();
            let summary = preset.as_ref().map(|p| self.summarize(None, Some(p)));
            cache.insert(f.path.clone(), FilePreview { stamp, preset, summary });
            read += 1;
        }
        self.lib.summaries.files = cache;
        read
    }

    /// Builds the summary of one preset with this app's names. `None` stands for an empty slot.
    pub(super) fn summarize(&self, name: Option<&str>, preset: Option<&DevicePreset>) -> SlotSummary {
        SlotSummary::build(name, preset, |s| self.block_name(s), |s| self.model_name(s))
    }

    /// Cached summary of a bank slot or a file row, as built by the refresh functions above.
    pub(super) fn slot_summary(&self, source: &Source) -> Option<&SlotSummary> {
        match source {
            Source::User(n) => self.lib.summaries.user.get(*n)?.as_ref(),
            Source::Factory(n) => self.lib.summaries.factory.get(*n)?.as_ref(),
            Source::File(path, None) => self.lib.summaries.files.get(Path::new(path))?.summary.as_ref(),
            Source::File(path, Some(i)) => self.lib.summaries.banks.get(Path::new(path))?.get(*i)?.as_ref(),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn preset(v: Value) -> DevicePreset {
        DevicePreset::from_value(v).unwrap()
    }

    fn sample() -> Value {
        json!({
            "name": "Lead",
            "fxc": {
                "10": {"ENABLE": 1, "fx": {"name": "rvb.HALL", "MIX": 20}},
                "2": {"ENABLE": 0, "fx": {"name": "dly.TAPE", "TIME": 300}},
                "1": {"name": "amp.BRIT", "GAIN": 7},
                "x": 5
            }
        })
    }

    fn block(s: &ChainSlot) -> String {
        match s.prefix() {
            Some("rvb") => "reverb".into(),
            Some("dly") => "delay".into(),
            p => p.unwrap_or("").into(),
        }
    }

    fn model(s: &ChainSlot) -> String {
        s.wire_name.as_deref().map_or("?".into(), |w| w.split_once('.').map_or(w, |(_, m)| m).to_owned())
    }

    fn build(name: Option<&str>, p: Option<&DevicePreset>) -> SlotSummary {
        SlotSummary::build(name, p, block, model)
    }

    #[test]
    fn chain_sig_agrees_with_chain() {
        let p = preset(sample());
        let mut sig: Vec<_> =
            chain_sig(Some(&p)).map(|(k, w, e)| (k.to_owned(), w.map(str::to_owned), e)).collect();
        sig.sort_by_key(|(k, ..)| (k.parse::<u32>().unwrap_or(u32::MAX), k.clone()));
        let chain: Vec<_> = p.chain().into_iter().map(|s| (s.key, s.wire_name, s.enabled)).collect();
        assert_eq!(sig, chain);
        assert_eq!(chain_sig(None).count(), 0);
    }

    #[test]
    fn summary_contents_follow_chain_order() {
        let p = preset(sample());
        let s = build(Some("My Lead"), Some(&p));
        assert_eq!(s.dots, vec![("amp".into(), true), ("delay".into(), false), ("reverb".into(), true)]);
        assert_eq!(s.amps, vec!["BRIT".to_owned()]);
        assert_eq!(s.name_lc, "my lead");
        assert_eq!(s.models_lc, vec!["brit", "tape", "hall"]);
        assert_eq!(
            s.tooltip,
            format!("BRIT · {} · {}", theme::family_short("delay"), theme::family_short("reverb"))
        );
        let empty = build(None, None);
        assert!(empty.dots.is_empty() && empty.tooltip.is_empty() && empty.name_lc.is_empty());
    }

    #[test]
    fn summary_invalidates_on_any_relevant_change() {
        let base = preset(sample());
        let s = build(Some("Lead"), Some(&base));
        assert!(s.is_for(Some("Lead"), Some(&base)));
        assert!(s.is_for(Some("Lead"), Some(&base.clone())));
        // Name, and whether there is a preset.
        assert!(!s.is_for(Some("Lead2"), Some(&base)));
        assert!(!s.is_for(None, Some(&base)));
        assert!(!s.is_for(Some("Lead"), None));
        // ENABLE, model, slot key, added slot.
        let mut v = sample();
        v["fxc"]["2"]["ENABLE"] = json!(1);
        assert!(!s.is_for(Some("Lead"), Some(&preset(v))));
        let mut v = sample();
        v["fxc"]["10"]["fx"]["name"] = json!("rvb.ROOM");
        assert!(!s.is_for(Some("Lead"), Some(&preset(v))));
        let mut v = sample();
        v["fxc"]["1"]["name"] = json!("amp.USA");
        assert!(!s.is_for(Some("Lead"), Some(&preset(v))));
        let mut v = sample();
        let slot = v["fxc"]["2"].take();
        v["fxc"]["3"] = slot;
        v["fxc"].as_object_mut().unwrap().remove("2");
        assert!(!s.is_for(Some("Lead"), Some(&preset(v))));
        let mut v = sample();
        v["fxc"]["4"] = json!({"ENABLE": 1, "fx": {"name": "cho.CE"}});
        assert!(!s.is_for(Some("Lead"), Some(&preset(v))));
        // Parameter values do not affect the summary.
        let mut v = sample();
        v["fxc"]["10"]["fx"]["MIX"] = json!(80);
        v["fxc"]["1"]["GAIN"] = json!(1);
        assert!(s.is_for(Some("Lead"), Some(&preset(v))));
    }

    #[test]
    fn refresh_list_rebuilds_only_changed_slots() {
        let p = preset(sample());
        let slot = |name: &str, pr: Option<DevicePreset>| SlotState {
            name: Some(name.into()),
            preset: pr,
            requested: true,
            fresh: true,
            ..Default::default()
        };
        let mut bank = vec![slot("A", Some(p.clone())), slot("B", None), SlotState::default()];
        let mut cache = Vec::new();
        let b = |n: Option<&str>, p: Option<&DevicePreset>| build(n, p);
        assert_eq!(refresh_list(&mut cache, slot_items(&bank), b), 3);
        assert_eq!(refresh_list(&mut cache, slot_items(&bank), b), 0);
        // Slot 1 is read, slot 0 is overwritten with another chain.
        bank[1].preset = Some(p.clone());
        let mut v = sample();
        v["fxc"]["1"]["name"] = json!("amp.USA");
        bank[0].preset = Some(preset(v));
        assert_eq!(refresh_list(&mut cache, slot_items(&bank), b), 2);
        assert_eq!(cache[0].as_ref().unwrap().amps, vec!["USA".to_owned()]);
        assert_eq!(cache[1].as_ref().unwrap().amps, vec!["BRIT".to_owned()]);
        // Renamed in place.
        bank[2].name = Some("C".into());
        assert_eq!(refresh_list(&mut cache, slot_items(&bank), b), 1);
        assert_eq!(cache[2].as_ref().unwrap().name_lc, "c");
        assert!(
            cache
                .iter()
                .zip(&bank)
                .all(|(c, s)| *c.as_ref().unwrap() == b(s.name.as_deref(), s.preset.as_ref()))
        );
    }
}
