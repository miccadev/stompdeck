// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — opening preset and bank files with the app
// Copyright (C) 2026 Micca Dev
//
// Registers .rp360p and .rp360b files so that Explorer opens them with the app. Each type gets a
// program id with a name, an icon and an open command, and the extension points at it. Values are
// written one at a time under Software\Classes, so other programs keep their values in shared keys.
// The uninstall entry records what was registered and which program owned each extension before,
// so removal takes away exactly that and hands the extension back.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::io;
use std::path::Path;

use crate::payload::APP_EXE;
use crate::registry::{self, Registry, Root, Value, Values};

/// A file type the app opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileType {
    /// The extension with its dot, such as `.rp360p`.
    pub ext: &'static str,
    /// The program id the extension points at.
    pub prog_id: &'static str,
    /// The type name Explorer shows.
    pub name: &'static str,
}

/// The preset and bank files.
pub const FILE_TYPES: [FileType; 2] = [
    FileType { ext: ".rp360p", prog_id: "StompdeckEditor.Preset", name: "Stompdeck preset" },
    FileType { ext: ".rp360b", prog_id: "StompdeckEditor.Bank", name: "Stompdeck bank" },
];

/// Where file types live, in HKCU for one user and in HKLM for all users.
pub const CLASSES: &str = r"Software\Classes";

/// Uninstall entry value that lists the registered extensions, separated by semicolons. It is
/// empty when the user chose not to register them.
const RECORD_VALUE: &str = "StompdeckFileTypes";
/// Prefix of the uninstall entry values that hold each extension's previous program id. The
/// extension follows the prefix.
const PREVIOUS_VALUE: &str = "StompdeckFileTypePrevious";

fn class_key(sub: &str) -> String {
    format!(r"{CLASSES}\{sub}")
}

fn type_of(ext: &str) -> Option<&'static FileType> {
    FILE_TYPES.iter().find(|t| t.ext.eq_ignore_ascii_case(ext))
}

/// What an install registered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Record {
    /// Each registered extension with the program id it had before, if any.
    pub types: Vec<(String, Option<String>)>,
}

impl Record {
    /// The values this record adds to the uninstall entry.
    pub fn values(&self) -> Values {
        let list = self.types.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>().join(";");
        let mut v = vec![(RECORD_VALUE.to_owned(), Value::Str(list))];
        for (ext, prev) in &self.types {
            if let Some(p) = prev {
                v.push((format!("{PREVIOUS_VALUE}{ext}"), Value::Str(p.clone())));
            }
        }
        v
    }

    /// Reads the record back from an uninstall entry. Entries written by a setup that did not
    /// offer file types have none.
    fn from_values(values: &Values) -> Option<Record> {
        let list = registry::text_in(values, RECORD_VALUE)?;
        let types = list
            .split(';')
            .filter_map(type_of)
            .map(|t| {
                let previous = registry::text_in(values, &format!("{PREVIOUS_VALUE}{}", t.ext));
                (t.ext.to_owned(), previous.filter(|p| !p.is_empty()).map(str::to_owned))
            })
            .collect();
        Some(Record { types })
    }

    /// Whether the files are opened with the app.
    pub fn registered(&self) -> bool {
        !self.types.is_empty()
    }
}

/// The record in `root`'s uninstall entry, if there is one.
pub fn recorded(reg: &dyn Registry, root: Root) -> Option<Record> {
    Record::from_values(&reg.read(root, registry::UNINSTALL_KEY).ok()??)
}

/// One change of the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// Sets value `name` of `key`, a key under `Software\Classes`, to `value`.
    Set { key: String, name: String, value: Value },
    /// Removes value `name` of `key`.
    Remove { key: String, name: String },
    /// Deletes the key if nothing is left in it.
    Prune { key: String },
}

/// Key, value name and value of each entry under `t`'s program id, for the app in `dir`.
fn prog_id_values(t: &FileType, dir: &Path) -> [(String, &'static str, String); 3] {
    let exe = dir.join(APP_EXE);
    let id = class_key(t.prog_id);
    [
        (id.clone(), "", t.name.to_owned()),
        (format!(r"{id}\DefaultIcon"), "", format!("{},0", exe.display())),
        (format!(r"{id}\shell\open\command"), "", format!("\"{}\" \"%1\"", exe.display())),
    ]
}

/// A text value that is set and not empty.
fn text(reg: &dyn Registry, root: Root, key: &str, name: &str) -> io::Result<Option<String>> {
    Ok(registry::get_str(reg, root, key, name)?.filter(|s| !s.is_empty()))
}

/// Works out how to register both file types for the app in `dir`, without changing anything.
/// `previous` is the record of the install being replaced. An extension that already points at the
/// app keeps the previous owner recorded there.
pub fn register(
    reg: &dyn Registry,
    root: Root,
    dir: &Path,
    previous: Option<&Record>,
) -> io::Result<(Vec<Op>, Record)> {
    let mut ops = Vec::new();
    let mut record = Record::default();
    for t in &FILE_TYPES {
        for (key, name, value) in prog_id_values(t, dir) {
            ops.push(Op::Set { key, name: name.into(), value: Value::Str(value) });
        }
        let ext = class_key(t.ext);
        ops.push(Op::Set {
            key: format!(r"{ext}\OpenWithProgids"),
            name: t.prog_id.into(),
            value: Value::Str(String::new()),
        });
        let owner = text(reg, root, &ext, "")?;
        let owner_before = match owner {
            Some(o) if o.eq_ignore_ascii_case(t.prog_id) => previous
                .and_then(|r| r.types.iter().find(|(e, _)| e.eq_ignore_ascii_case(t.ext)))
                .and_then(|(_, p)| p.clone()),
            other => other,
        };
        ops.push(Op::Set { key: ext, name: String::new(), value: Value::Str(t.prog_id.into()) });
        record.types.push((t.ext.to_owned(), owner_before));
    }
    Ok((ops, record))
}

/// Works out how to take away what `record` registered. An extension that still points at the app
/// goes back to its previous owner if that program id still exists. One the user has pointed
/// elsewhere since keeps its owner. Keys are deleted only when nothing else is left in them.
pub fn unregister(reg: &dyn Registry, root: Root, record: &Record) -> io::Result<Vec<Op>> {
    let mut ops = Vec::new();
    for (ext_name, previous) in &record.types {
        let Some(t) = type_of(ext_name) else { continue };
        let ext = class_key(t.ext);
        if text(reg, root, &ext, "")?.is_some_and(|o| o.eq_ignore_ascii_case(t.prog_id)) {
            let back = match previous {
                Some(p) if reg.exists(root, &class_key(p))? => Some(p.clone()),
                _ => None,
            };
            ops.push(match back {
                Some(p) => Op::Set { key: ext.clone(), name: String::new(), value: Value::Str(p) },
                None => Op::Remove { key: ext.clone(), name: String::new() },
            });
        }
        let open_with = format!(r"{ext}\OpenWithProgids");
        ops.push(Op::Remove { key: open_with.clone(), name: t.prog_id.into() });
        ops.push(Op::Prune { key: open_with });
        ops.push(Op::Prune { key: ext });
        let id = class_key(t.prog_id);
        for (key, name, _) in prog_id_values(t, Path::new("")).into_iter().rev() {
            ops.push(Op::Remove { key, name: name.into() });
        }
        for key in [r"\shell\open\command", r"\shell\open", r"\shell", r"\DefaultIcon", ""] {
            ops.push(Op::Prune { key: format!("{id}{key}") });
        }
    }
    Ok(ops)
}

/// Applies `op` straight to the registry. The uninstaller uses this, while the installer goes
/// through its journal.
pub fn apply(reg: &mut dyn Registry, root: Root, op: &Op) -> io::Result<()> {
    match op {
        Op::Set { key, name, value } => reg.set(root, key, name, value),
        Op::Remove { key, name } => reg.delete_value(root, key, name),
        Op::Prune { key } => reg.delete_if_empty(root, key),
    }
}

/// The key an op changes, for messages.
pub fn op_key(op: &Op) -> &str {
    match op {
        Op::Set { key, .. } | Op::Remove { key, .. } | Op::Prune { key } => key,
    }
}

/// Cuts `key` back to the file type or program id key it belongs to, so that a list of what was
/// left names each one once.
pub fn top_key(key: &str) -> &str {
    let mut seps = key.match_indices('\\').map(|(i, _)| i);
    match (seps.next(), seps.next(), seps.next()) {
        (Some(_), Some(_), Some(end)) => &key[..end],
        _ => key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::MemoryRegistry;

    fn run(reg: &mut MemoryRegistry, root: Root, ops: &[Op]) {
        for op in ops {
            apply(reg, root, op).unwrap();
        }
    }

    fn value(reg: &MemoryRegistry, root: Root, key: &str, name: &str) -> Option<Value> {
        registry::get(reg, root, key, name).unwrap()
    }

    fn s(v: &str) -> Option<Value> {
        Some(Value::Str(v.into()))
    }

    /// Type names, icon and open command go under HKCU for one user and under HKLM for all.
    #[test]
    fn registration_values_per_scope() {
        for (root, dir) in [
            (Root::CurrentUser, Path::new(r"C:\Users\someone\AppData\Local\Programs\Stompdeck Editor")),
            (Root::LocalMachine, Path::new(r"C:\Program Files\Stompdeck Editor")),
        ] {
            let mut reg = MemoryRegistry::default();
            let (ops, record) = register(&reg, root, dir, None).unwrap();
            run(&mut reg, root, &ops);
            let other = if root == Root::CurrentUser { Root::LocalMachine } else { Root::CurrentUser };
            assert!(reg.keys.keys().all(|(r, _)| *r == root), "nothing in {other:?}");
            let exe = format!(r"{}\stompdeck.exe", dir.display());
            for (ext, id, name) in [
                (".rp360p", "StompdeckEditor.Preset", "Stompdeck preset"),
                (".rp360b", "StompdeckEditor.Bank", "Stompdeck bank"),
            ] {
                let c = |k: &str| format!(r"Software\Classes\{k}");
                assert_eq!(value(&reg, root, &c(ext), ""), s(id));
                assert_eq!(value(&reg, root, &c(&format!(r"{ext}\OpenWithProgids")), id), s(""));
                assert_eq!(value(&reg, root, &c(id), ""), s(name));
                assert_eq!(value(&reg, root, &c(&format!(r"{id}\DefaultIcon")), ""), s(&format!("{exe},0")));
                assert_eq!(
                    value(&reg, root, &c(&format!(r"{id}\shell\open\command")), ""),
                    s(&format!("\"{exe}\" \"%1\""))
                );
            }
            assert_eq!(record, Record { types: vec![(".rp360p".into(), None), (".rp360b".into(), None)] });
        }
    }

    #[test]
    fn top_keys_name_each_type_once() {
        assert_eq!(
            top_key(r"Software\Classes\StompdeckEditor.Bank\shell\open\command"),
            r"Software\Classes\StompdeckEditor.Bank"
        );
        assert_eq!(top_key(r"Software\Classes\.rp360p"), r"Software\Classes\.rp360p");
        assert_eq!(top_key(r"Software\Classes"), r"Software\Classes");
    }

    #[test]
    fn record_round_trips_through_the_uninstall_entry() {
        let r =
            Record { types: vec![(".rp360p".into(), Some("Other.Preset".into())), (".rp360b".into(), None)] };
        let v = r.values();
        assert_eq!(v[0], (RECORD_VALUE.into(), Value::Str(".rp360p;.rp360b".into())));
        assert_eq!(Record::from_values(&v), Some(r));
        let none = Record::default();
        assert_eq!(none.values(), vec![(RECORD_VALUE.into(), Value::Str(String::new()))]);
        assert_eq!(Record::from_values(&none.values()), Some(Record::default()));
        assert!(!Record::default().registered());
        assert_eq!(Record::from_values(&Vec::new()), None, "an entry without a record");
    }

    /// Another program's extension is taken over on registering and given back on removal. Its
    /// own values in the shared keys are never touched.
    #[test]
    fn another_programs_extension_is_given_back() {
        let root = Root::CurrentUser;
        let mut reg = MemoryRegistry::default();
        let c = |k: &str| format!(r"Software\Classes\{k}");
        reg.set(root, &c(".rp360p"), "", &Value::Str("Other.Preset".into())).unwrap();
        reg.set(root, &c(".rp360p"), "Content Type", &Value::Str("application/x-other".into())).unwrap();
        reg.set(root, &c(r".rp360p\OpenWithProgids"), "Other.Preset", &Value::Str(String::new())).unwrap();
        reg.set(root, &c(r"Other.Preset\shell\open\command"), "", &Value::Str("other.exe %1".into()))
            .unwrap();
        let before = reg.keys.clone();

        let dir = Path::new(r"C:\Apps\Stompdeck Editor");
        let (ops, record) = register(&reg, root, dir, None).unwrap();
        run(&mut reg, root, &ops);
        assert_eq!(value(&reg, root, &c(".rp360p"), ""), s("StompdeckEditor.Preset"));
        assert_eq!(record.types[0], (".rp360p".into(), Some("Other.Preset".into())));
        // An upgrade registers again and must keep the previous owner rather than record the app.
        let (again, record2) = register(&reg, root, dir, Some(&record)).unwrap();
        run(&mut reg, root, &again);
        assert_eq!(record2, record);

        let ops = unregister(&reg, root, &record2).unwrap();
        run(&mut reg, root, &ops);
        assert_eq!(reg.keys, before, "exactly the other program's values are left");
    }

    /// If the previous owner has been uninstalled since, the extension is left without one.
    #[test]
    fn a_vanished_previous_owner_is_not_restored() {
        let root = Root::LocalMachine;
        let mut reg = MemoryRegistry::default();
        let record = Record { types: vec![(".rp360b".into(), Some("Gone.Bank".into()))] };
        let (ops, _) = register(&reg, root, Path::new(r"C:\Program Files\Stompdeck Editor"), None).unwrap();
        run(&mut reg, root, &ops);
        let ops = unregister(&reg, root, &record).unwrap();
        run(&mut reg, root, &ops);
        assert_eq!(value(&reg, root, r"Software\Classes\.rp360b", ""), None);
    }

    /// Removal leaves an extension alone once the user has pointed it at another program.
    #[test]
    fn an_extension_moved_on_since_is_left_alone() {
        let root = Root::CurrentUser;
        let mut reg = MemoryRegistry::default();
        let (ops, record) = register(&reg, root, Path::new(r"C:\Apps\Stompdeck Editor"), None).unwrap();
        run(&mut reg, root, &ops);
        reg.set(root, r"Software\Classes\.rp360p", "", &Value::Str("Newer.Preset".into())).unwrap();
        let ops = unregister(&reg, root, &record).unwrap();
        run(&mut reg, root, &ops);
        assert_eq!(value(&reg, root, r"Software\Classes\.rp360p", ""), s("Newer.Preset"));
        assert!(!reg.exists(root, r"Software\Classes\StompdeckEditor.Preset").unwrap());
        assert!(!reg.exists(root, r"Software\Classes\.rp360b").unwrap(), "our own extension key goes");
    }
}
