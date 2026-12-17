// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — JSON message layer
// Copyright (C) 2026 Micca Dev
//
// The requests the editor can send to the unit, their JSON encoding, and the sorting of the
// unit's messages into replies and notifications. Every request passes the write policy here
// before it is queued.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

//! JSON message layer.
//!
//! Requests are compact JSON arrays `[op, reqId, path, value…]`. Replies are
//! `[replyOp, devSeq, reqId, value…]` and match their request by `reqId`, the third element.
//!
//! The write policy has three rules.
//! * A read-only protocol refuses every op that changes state, `sp`, `mc`, `ssc`, `shc` and
//!   `dc`. Read-only is the default. The editor builds its client with writes, diagnostics
//!   without.
//! * The firmware is never touched. There is no `wf` request, and every write that touches
//!   `flash/…` is refused.
//! * Device globals under `system/…` are never written, except the three properties in
//!   [`SYSTEM_WRITABLE`] with an integer in range.

use std::time::Duration;

use serde_json::{Value, json};

/// Reply timeout for most requests.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);
/// Reply timeout for `rp STATE`.
const STATE_TIMEOUT: Duration = Duration::from_secs(2);
/// Reply timeout for `sbs`.
const SUBSCRIBE_TIMEOUT: Duration = Duration::from_secs(3);

/// The only device globals the app may write, each with the raw range it may send. They are the
/// master level and the two USB audio settings. Any other write that touches `system` is refused.
pub const SYSTEM_WRITABLE: [(&str, i64, i64); 3] =
    [("system/MASTERVOL", 0, 99), ("system/USB REC", 0, 36), ("system/USB PBKQ", 0, 100)];

/// Whether the first component of path `p` is `root`, ignoring case and a leading slash.
fn path_root_is(p: &str, root: &str) -> bool {
    p.trim_start_matches('/').split('/').next().is_some_and(|s| s.eq_ignore_ascii_case(root))
}

/// A request to the device.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// `["rp",id,"STATE"]` reads the run state. 0 means the normal firmware is running.
    GetState,
    /// `["rp",id,"VERSION"]` reads the firmware version as an integer, such as 0x01030000.
    GetVersion,
    /// `["sbs",id,"",1|0]` turns change notifications on or off for this connection.
    Subscribe(bool),
    /// `["rp",id,path]` reads one property.
    ReadPath(String),
    /// `["rc",id,path]` reads a component tree.
    ReadContainer(String),
    // Writes, which a read-only protocol refuses.
    /// `["sp",id,path,value]` sets a property.
    SetProp { path: String, value: Value },
    /// `["mc",id,from,to]` moves a component, which is how presets are loaded and stored.
    MoveComp { from: String, to: String },
    /// `["ssc",id,path,object]` sets a sub-component tree.
    SetSubComp { path: String, value: Value },
    /// `["shc",id,path,[order]]` reorders components.
    ShuffleComp { path: String, order: Vec<i64> },
    /// `["dc",id,path]` deletes a component. The app never sends it, but the write policy still
    /// covers it.
    DeleteComp { path: String },
}

impl Request {
    /// The op name on the wire, such as `rp` or `sp`.
    pub fn opcode(&self) -> &'static str {
        match self {
            Request::GetState | Request::GetVersion | Request::ReadPath(_) => "rp",
            Request::Subscribe(_) => "sbs",
            Request::ReadContainer(_) => "rc",
            Request::SetProp { .. } => "sp",
            Request::MoveComp { .. } => "mc",
            Request::SetSubComp { .. } => "ssc",
            Request::ShuffleComp { .. } => "shc",
            Request::DeleteComp { .. } => "dc",
        }
    }

    /// The op and what it acts on, for log lines, such as `sp preset/PRS LEVL` or
    /// `mc preset to banks/user/3`. Values are left out, as a whole preset would fill the line.
    pub fn summary(&self) -> String {
        let op = self.opcode();
        match self {
            Request::GetState => format!("{op} STATE"),
            Request::GetVersion => format!("{op} VERSION"),
            Request::Subscribe(on) => format!("{op} {}", if *on { "on" } else { "off" }),
            Request::ReadPath(p) | Request::ReadContainer(p) => format!("{op} {p}"),
            Request::SetProp { path, .. }
            | Request::SetSubComp { path, .. }
            | Request::ShuffleComp { path, .. }
            | Request::DeleteComp { path } => format!("{op} {path}"),
            Request::MoveComp { from, to } => format!("{op} {from} to {to}"),
        }
    }

    /// Whether the request changes the edit buffer or the stored presets.
    pub fn is_write(&self) -> bool {
        matches!(
            self,
            Request::SetProp { .. }
                | Request::MoveComp { .. }
                | Request::SetSubComp { .. }
                | Request::ShuffleComp { .. }
                | Request::DeleteComp { .. }
        )
    }

    /// How long the reply may take. `rp STATE` gets 2 s, `sbs` 3 s and everything else 15 s.
    pub fn timeout(&self) -> Duration {
        match self {
            Request::GetState => STATE_TIMEOUT,
            Request::Subscribe(_) => SUBSCRIBE_TIMEOUT,
            _ => DEFAULT_TIMEOUT,
        }
    }

    /// Whether the request touches the firmware updater under `flash/…`.
    fn touches_firmware(&self) -> bool {
        self.touches_root("flash")
    }

    /// Whether the request touches the device globals under `system/…`.
    fn touches_system(&self) -> bool {
        self.touches_root("system")
    }

    fn touches_root(&self, root: &str) -> bool {
        let is = |p: &str| path_root_is(p, root);
        match self {
            Request::GetState | Request::GetVersion | Request::Subscribe(_) => false,
            Request::ReadPath(p) | Request::ReadContainer(p) | Request::DeleteComp { path: p } => is(p),
            Request::SetProp { path, .. } | Request::ShuffleComp { path, .. } => is(path),
            Request::MoveComp { from, to } => is(from) || is(to),
            Request::SetSubComp { path, value } => {
                is(path) || value.as_object().is_some_and(|o| o.keys().any(|k| is(k)))
            }
        }
    }

    /// Whether this is a write to one of [`SYSTEM_WRITABLE`] with an integer in its range.
    fn is_allowed_system_write(&self) -> bool {
        let Request::SetProp { path, value } = self else { return false };
        SYSTEM_WRITABLE
            .iter()
            .any(|(p, lo, hi)| p == path && value.as_i64().is_some_and(|v| (*lo..=*hi).contains(&v)))
    }

    /// What the request acts on, for error messages. That is its path, `"the root"` for the empty
    /// path, or both paths of a move.
    fn target(&self) -> String {
        let path = |p: &str| if p.is_empty() { "the root".to_owned() } else { p.to_owned() };
        match self {
            Request::GetState => "STATE".into(),
            Request::GetVersion => "VERSION".into(),
            Request::Subscribe(_) => path(""),
            Request::ReadPath(p) | Request::ReadContainer(p) | Request::DeleteComp { path: p } => path(p),
            Request::SetProp { path: p, .. }
            | Request::SetSubComp { path: p, .. }
            | Request::ShuffleComp { path: p, .. } => path(p),
            Request::MoveComp { from, to } => format!("{} to {}", path(from), path(to)),
        }
    }

    /// The JSON array for request id `id`.
    pub fn to_json(&self, id: u32) -> Value {
        let op = self.opcode();
        match self {
            Request::GetState => json!([op, id, "STATE"]),
            Request::GetVersion => json!([op, id, "VERSION"]),
            Request::Subscribe(on) => json!([op, id, "", i32::from(*on)]),
            Request::ReadPath(p) | Request::ReadContainer(p) => json!([op, id, p]),
            Request::SetProp { path, value } | Request::SetSubComp { path, value } => {
                json!([op, id, path, value])
            }
            Request::MoveComp { from, to } => json!([op, id, from, to]),
            Request::ShuffleComp { path, order } => json!([op, id, path, order]),
            Request::DeleteComp { path } => json!([op, id, path]),
        }
    }
}

/// Why a request was refused or a message could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    /// A write sent through a read-only protocol, as diagnostic clients use. Holds the op.
    ReadOnly(&'static str),
    /// A write that touches the firmware updater under `flash/…`. Holds what it acts on.
    Firmware(String),
    /// A write to a device global outside [`SYSTEM_WRITABLE`] or out of its range. Holds what it
    /// acts on.
    System(String),
    /// A message from the unit that is not valid JSON.
    Malformed(String),
}

impl std::fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProtocolError::ReadOnly(op) => {
                write!(f, "not sent: this connection only reads from the unit ('{op}' is a write)")
            }
            ProtocolError::Firmware(what) => {
                write!(f, "refused: the unit's firmware is never changed ({what})")
            }
            ProtocolError::System(what) => {
                write!(f, "refused: this device setting is never written ({what})")
            }
            ProtocolError::Malformed(msg) => write!(f, "malformed device message: {msg}"),
        }
    }
}

impl std::error::Error for ProtocolError {}

/// Builds request messages and assigns request ids.
#[derive(Debug, Clone, Default)]
pub struct JsonProtocol {
    /// Whether writes may be sent. Fixed when the protocol is built, read-only by default.
    writes: bool,
    next_id: u32,
}

impl JsonProtocol {
    /// A read-only protocol whose ids start at 0.
    pub fn new() -> Self {
        Self::default()
    }

    /// A read-only protocol that carries on an id sequence. Ids never start over on reconnect.
    pub fn with_start_id(next_id: u32) -> Self {
        Self { next_id, ..Self::default() }
    }

    /// Lets this protocol send writes, or keeps it read-only.
    pub fn with_writes(mut self, writes: bool) -> Self {
        self.writes = writes;
        self
    }

    /// Whether writes may be sent.
    pub fn can_write(&self) -> bool {
        self.writes
    }

    /// The id the next request gets.
    pub fn next_id(&self) -> u32 {
        self.next_id
    }

    /// Applies the write policy without using up an id.
    pub fn check(&self, req: &Request) -> Result<(), ProtocolError> {
        if req.touches_firmware() && req.is_write() {
            return Err(ProtocolError::Firmware(req.target()));
        }
        if req.touches_system() && req.is_write() && !req.is_allowed_system_write() {
            return Err(ProtocolError::System(req.target()));
        }
        if req.is_write() && !self.writes {
            return Err(ProtocolError::ReadOnly(req.opcode()));
        }
        Ok(())
    }

    /// Encodes `req` with a fresh id and returns the id with the compact JSON bytes.
    pub fn encode(&mut self, req: &Request) -> Result<(u32, Vec<u8>), ProtocolError> {
        self.check(req)?;
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        let bytes = serde_json::to_vec(&req.to_json(id)).expect("JSON value serialises");
        Ok((id, bytes))
    }
}

/// The kind of a reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyKind {
    /// `rpr`, the value of one property.
    Prop,
    /// `rcr`, a component tree.
    Comp,
    /// `ack`, a write or `sbs` went through.
    Ack,
    /// `nack`, an error. The value is an error code, and 3 means an invalid path.
    Nack,
}

/// A decoded device message.
#[derive(Debug, Clone, PartialEq)]
pub enum DeviceMessage {
    /// `[replyOp, devSeq, reqId, value]`, the reply to request `req_id`.
    Reply {
        /// Which reply op.
        kind: ReplyKind,
        /// The unit's own message counter.
        dev_seq: Option<i64>,
        /// Id of the request it answers.
        req_id: u32,
        /// The value at index 3, if present.
        value: Option<Value>,
    },
    /// A message the unit sends unasked, shaped `[op, x, path, value]`.
    Notification { op: String, path: Option<String>, value: Option<Value> },
    /// Valid JSON that fits neither shape.
    Unknown(Value),
}

/// Ops of the messages the unit sends unasked. `np` reports a changed property, `cm` a moved
/// component, `ndc` a deleted one, `nac` an added one and `nsc` a new order. On `rsync` the editor
/// reads the whole preset again.
const NOTIFICATION_OPS: [&str; 6] = ["np", "cm", "ndc", "nac", "nsc", "rsync"];

/// Parses JSON text bytes, UTF-8 or else Latin-1, into a value.
pub fn parse_json(bytes: &[u8]) -> Result<Value, ProtocolError> {
    serde_json::from_str(&crate::utf8_or_latin1(bytes)).map_err(|e| ProtocolError::Malformed(e.to_string()))
}

impl DeviceMessage {
    /// Parses and classifies message bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, ProtocolError> {
        Ok(Self::classify(parse_json(bytes)?))
    }

    /// Sorts a parsed message into reply, notification or unknown.
    pub fn classify(v: Value) -> Self {
        let Some(arr) = v.as_array() else {
            return DeviceMessage::Unknown(v);
        };
        let Some(op) = arr.first().and_then(Value::as_str) else {
            return DeviceMessage::Unknown(v);
        };
        let kind = match op {
            "rpr" => Some(ReplyKind::Prop),
            "rcr" => Some(ReplyKind::Comp),
            "ack" => Some(ReplyKind::Ack),
            "nack" => Some(ReplyKind::Nack),
            _ => None,
        };
        if let Some(kind) = kind {
            if let Some(req_id) = arr.get(2).and_then(Value::as_u64).and_then(|i| u32::try_from(i).ok()) {
                return DeviceMessage::Reply {
                    kind,
                    dev_seq: arr.get(1).and_then(Value::as_i64),
                    req_id,
                    value: arr.get(3).cloned(),
                };
            }
            return DeviceMessage::Unknown(v);
        }
        if NOTIFICATION_OPS.contains(&op) {
            return DeviceMessage::Notification {
                op: op.to_owned(),
                path: arr.get(2).and_then(Value::as_str).map(str::to_owned),
                value: arr.get(3).cloned(),
            };
        }
        DeviceMessage::Unknown(v)
    }
}

/// Formats the `VERSION` integer, so 0x01030000 becomes `1.3.0.0`.
pub fn format_firmware_version(v: u32) -> String {
    let [a, b, c, d] = v.to_be_bytes();
    format!("{a}.{b}.{c}.{d}")
}

/// The `VERSION` integer as users see it. 0x01030000 becomes `1.3.0`, and a non-zero fourth part
/// is kept.
pub fn firmware_display(v: u32) -> String {
    let [a, b, c, d] = v.to_be_bytes();
    if d == 0 { format!("{a}.{b}.{c}") } else { format_firmware_version(v) }
}

/// The device `ID` from the reply to `["rc",n,""]`, which looks like
/// `{"": {"ID": "RP360XP", "STATE": 0, …}}`. The unit nacks `rp ID` with code 3, so this is the
/// only way to read it.
pub fn root_id(root: &Value) -> Option<&str> {
    root.get("").unwrap_or(root).get("ID")?.as_str()
}

/// The model name for a root `ID`, or `None` if it is unknown. Both models run the same firmware
/// and share the USB ids, so only this ID tells them apart. The RP360 XP is the one with the
/// expression pedal.
pub fn model_label(id: &str) -> Option<&'static str> {
    match id {
        "RP360XP" => Some("RP360 XP"),
        "RP360" => Some("RP360"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_and_firmware_labels() {
        assert_eq!(model_label("RP360XP"), Some("RP360 XP"));
        assert_eq!(model_label("RP360"), Some("RP360"));
        assert_eq!(model_label("RP500"), None);
        // The unit's reply to `rc ""`.
        let root =
            serde_json::json!({"": {"ID": "RP360XP", "STATE": 0, "VERSION": 16973824, "SUBSCRIBE": 1}});
        assert_eq!(root_id(&root), Some("RP360XP"));
        assert_eq!(root_id(&serde_json::json!({"ID": "RP360"})), Some("RP360"));
        assert_eq!(root_id(&serde_json::json!({"": {"STATE": 0}})), None);
        assert_eq!(firmware_display(0x0103_0000), "1.3.0");
        assert_eq!(firmware_display(0x0103_0002), "1.3.0.2");
        assert_eq!(format_firmware_version(0x0103_0000), "1.3.0.0");
    }

    #[test]
    fn summaries_name_the_op_and_the_path() {
        let sp = Request::SetProp { path: "preset/PRS LEVL".into(), value: Value::from(5) };
        assert_eq!(sp.summary(), "sp preset/PRS LEVL");
        let mc = Request::MoveComp { from: "preset".into(), to: "banks/user/3".into() };
        assert_eq!(mc.summary(), "mc preset to banks/user/3");
        assert_eq!(Request::GetState.summary(), "rp STATE");
        assert_eq!(Request::Subscribe(false).summary(), "sbs off");
    }

    #[test]
    fn encodes_the_handshake_requests() {
        let mut p = JsonProtocol::new();
        assert_eq!(p.encode(&Request::GetState).unwrap(), (0, br#"["rp",0,"STATE"]"#.to_vec()));
        assert_eq!(p.encode(&Request::GetVersion).unwrap(), (1, br#"["rp",1,"VERSION"]"#.to_vec()));
        assert_eq!(p.encode(&Request::Subscribe(true)).unwrap(), (2, br#"["sbs",2,"",1]"#.to_vec()));
        let mut p = JsonProtocol::with_start_id(21);
        assert_eq!(
            p.encode(&Request::ReadPath("banks/user/0/name".into())).unwrap().1,
            br#"["rp",21,"banks/user/0/name"]"#.to_vec()
        );
        assert_eq!(
            p.encode(&Request::ReadContainer("preset".into())).unwrap().1,
            br#"["rc",22,"preset"]"#.to_vec()
        );
    }

    #[test]
    fn read_only_by_default() {
        let p = JsonProtocol::new();
        let writes = [
            Request::SetProp { path: "preset/PRS LEVL".into(), value: json!(50) },
            Request::MoveComp { from: "banks/user/0".into(), to: "preset".into() },
            Request::SetSubComp { path: "preset/fxc".into(), value: json!({}) },
            Request::ShuffleComp { path: "preset/fxc".into(), order: vec![1, 0] },
            Request::DeleteComp { path: "preset/fxc/1".into() },
        ];
        for w in &writes {
            assert!(w.is_write());
            assert_eq!(p.clone().encode(w), Err(ProtocolError::ReadOnly(w.opcode())));
        }
        assert_eq!(p.next_id(), 0, "refused requests consume no id");
        let mut p = p.with_writes(true);
        assert_eq!(p.encode(&writes[3]).unwrap().1, br#"["shc",0,"preset/fxc",[1,0]]"#.to_vec());
    }

    #[test]
    fn firmware_ops_always_refused() {
        let mut p = JsonProtocol::new().with_writes(true);
        for r in [
            Request::SetProp { path: "flash/ENTER BANK".into(), value: json!("1") },
            Request::SetProp { path: "/FLASH/COMPLETE".into(), value: json!("1") },
            Request::SetSubComp { path: "".into(), value: json!({"flash": {}}) },
        ] {
            assert!(matches!(p.encode(&r), Err(ProtocolError::Firmware(_))));
        }
    }

    #[test]
    fn system_writes_only_for_the_allowed_globals() {
        let sp = |path: &str, v: Value| Request::SetProp { path: path.into(), value: v };
        // A read-only protocol refuses them too.
        assert_eq!(
            JsonProtocol::new().encode(&sp("system/MASTERVOL", json!(75))),
            Err(ProtocolError::ReadOnly("sp"))
        );
        let mut p = JsonProtocol::new().with_writes(true);
        assert_eq!(
            p.encode(&sp("system/MASTERVOL", json!(75))).unwrap().1,
            br#"["sp",0,"system/MASTERVOL",75]"#.to_vec()
        );
        assert!(p.encode(&sp("system/USB REC", json!(36))).is_ok());
        assert!(p.encode(&sp("system/USB PBKQ", json!(0))).is_ok());
        for r in [
            sp("system/MASTERVOL", json!(100)),
            sp("system/MASTERVOL", json!(-1)),
            sp("system/MASTERVOL", json!("75")),
            sp("system/USB REC", json!(37)),
            sp("system/USB PBKQ", json!(101)),
            sp("system/MODE", json!(0)),
            sp("system/SYNC", json!("0123456789ABCDEF0123456789ABCDEF")),
            sp("/SYSTEM/MASTERVOL", json!(1)),
            Request::SetSubComp { path: "system".into(), value: json!({"MASTERVOL": 1}) },
            Request::SetSubComp { path: "".into(), value: json!({"system": {}}) },
            Request::MoveComp { from: "system".into(), to: "preset".into() },
            Request::DeleteComp { path: "system/LAST PRES".into() },
        ] {
            assert!(matches!(p.encode(&r), Err(ProtocolError::System(_))), "{r:?}");
        }
        // Reads are not affected.
        assert!(p.encode(&Request::ReadPath("system/MODE".into())).is_ok());
        assert!(p.encode(&Request::ReadPath("system/SYNC".into())).is_ok());
    }

    #[test]
    fn classifies_replies_and_notifications() {
        assert_eq!(
            DeviceMessage::parse(br#"["rpr",1,1,16973824]"#).unwrap(),
            DeviceMessage::Reply {
                kind: ReplyKind::Prop,
                dev_seq: Some(1),
                req_id: 1,
                value: Some(json!(16973824))
            }
        );
        assert_eq!(
            DeviceMessage::parse(br#"["rpr",12,21,"Fixture A"]"#).unwrap(),
            DeviceMessage::Reply {
                kind: ReplyKind::Prop,
                dev_seq: Some(12),
                req_id: 21,
                value: Some(json!("Fixture A"))
            }
        );
        assert!(matches!(
            DeviceMessage::parse(br#"["nack",5,40,3]"#).unwrap(),
            DeviceMessage::Reply { kind: ReplyKind::Nack, req_id: 40, value: Some(v), .. } if v == json!(3)
        ));
        assert_eq!(
            DeviceMessage::parse(br#"["np",3,"preset/fxc/0/VOLUME",50]"#).unwrap(),
            DeviceMessage::Notification {
                op: "np".into(),
                path: Some("preset/fxc/0/VOLUME".into()),
                value: Some(json!(50))
            }
        );
        assert!(matches!(DeviceMessage::parse(b"{}").unwrap(), DeviceMessage::Unknown(_)));
        assert!(DeviceMessage::parse(b"[").is_err());
    }

    #[test]
    fn error_display() {
        assert_eq!(
            ProtocolError::ReadOnly("sp").to_string(),
            "not sent: this connection only reads from the unit ('sp' is a write)"
        );
        assert_eq!(
            ProtocolError::Firmware("x".into()).to_string(),
            "refused: the unit's firmware is never changed (x)"
        );
        let mut p = JsonProtocol::new().with_writes(true);
        let r = Request::SetProp { path: "system/MODE".into(), value: json!(0) };
        assert_eq!(p.encode(&r), Err(ProtocolError::System("system/MODE".into())));
        let r = Request::SetSubComp { path: "".into(), value: json!({"flash": {}}) };
        assert_eq!(p.encode(&r), Err(ProtocolError::Firmware("the root".into())));
        assert_eq!(ProtocolError::Malformed("eof".into()).to_string(), "malformed device message: eof");
    }
}
