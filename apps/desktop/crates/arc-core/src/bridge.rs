//! What the ARC bridge (`apps/bridge`, #ARC-8) and the phone exchange: a
//! layer above the ARC's BLE frames (#ARC-3), which end at the phone.
//!
//! - Phone → bridge: a [`VoiceTurn`] (`POST /v1/turns`), after speech to text
//!   on the phone. The bridge emits it as the MCP event [`VOICE_TURN_EVENT`].
//!   An ask's answer (`ask.answer {ask, option}` from the ARC) is a turn with
//!   `inReplyTo` = the ask id and `text` = the option.
//! - Field mapping to the ARC wire's sealed EVENTs (`docs/proto.md`): the
//!   phone turns `reply {turnId, text}` into `reply {turn, text}`, `ask
//!   {askId, text, options}` into `ask {ask, text, options[]}` and `notify
//!   {title, text, priority}` into `notify {title?, text, priority}`; the
//!   ARC's numeric `turn` becomes the string `turnId`, `ask.answer`'s option
//!   index becomes the option's text, [`Priority::wire`] the number.
//! - Bridge → phone: an [`ArcMessage`] (`reply`, `ask`, `notify`, `show`,
//!   `clear`), sealed to the phone's push key and sent through the push
//!   relay, and also kept in the bridge's outbox (`GET /v1/outbox`). The
//!   phone turns `reply`/`ask`/`notify` into the ARC's sealed EVENT frames.
//! - Drawing (#ARC-10): `show` carries a [`Surface`] (genUI, catalog
//!   [`CORE_MICRO_CATALOG`]). The bridge does not lay it out: the phone
//!   renders it with eui-micro (`MicroSurface`) and writes DISPLAY (link
//!   kind 0x06) messages to the ARC. The bridge keeps the latest `show` or
//!   `clear` per account (`GET /v1/surface`, the keyframe source). A `show`
//!   without `surface` (the push was over the relay's size, or an outbox
//!   entry) means: fetch `GET /v1/surface`. The phone fetches it on app
//!   start and reconnect and calls `MicroSurface::reset()` for a keyframe
//!   (a LOCAL `display.refresh` only needs the reset). A `clear` makes the
//!   phone send the ARC a LOCAL `display.clear {}` (#ARC-3 amendments 4),
//!   not a blank DISPLAY; the next `show` puts the ARC on its app screen.
//!
//! The fixture `fixtures/bridge/messages.json` is the contract; both apps
//! and the bridge parse it in their tests.

use serde::{Deserialize, Serialize};

/// [`ArcMessage::v`] of this format.
pub const MESSAGE_VERSION: u32 = 1;
/// The MCP event a voice turn is delivered as.
pub const VOICE_TURN_EVENT: &str = "arc.voice_turn";
/// The longest text ARC shows or speaks (bytes of UTF-8): the ARC wire's
/// EVENT text cap, and small enough that a sealed push stays under the
/// relay's 3072 bytes.
pub const MAX_TEXT_BYTES: usize = 1000;
/// The longest transcript a voice turn carries (bytes of UTF-8).
pub const MAX_TURN_TEXT_BYTES: usize = 4000;
/// An ask's options: at most this many (the ARC's screen has room for three
/// buttons)…
pub const MAX_OPTIONS: usize = 3;
/// …of at most this many bytes each (the ARC keeps no more of a button).
pub const MAX_OPTION_BYTES: usize = 27;
/// The longest an outbox read waits for a new message (`wait=<seconds>`).
pub const MAX_OUTBOX_WAIT_S: u64 = 25;
/// A notification title's cap (bytes).
pub const MAX_TITLE_BYTES: usize = 80;
/// Ids (`turnId`, `askId`, message ids): `[A-Za-z0-9_-]{1,64}`.
pub const MAX_ID_LEN: usize = 64;
/// The genUI catalog a [`Surface`] is written against: eui-core's
/// `core-micro` profile, which the phone lays out for the ARC's screen.
pub const CORE_MICRO_CATALOG: &str = "https://ui.exponential.at/catalogs/core-micro/v1";
/// The components of [`CORE_MICRO_CATALOG`].
pub const CORE_MICRO_COMPONENTS: [&str; 13] = [
    "Stack",
    "Text",
    "Heading",
    "Icon",
    "Badge",
    "Progress",
    "Ring",
    "Row",
    "List",
    "Button",
    "Spinner",
    "VoiceWave",
    "Image",
];
/// [`Surface::version`] of this format (genUI's surface version).
pub const SURFACE_VERSION: &str = "1.0";
/// A surface's cap: compact JSON bytes…
pub const MAX_SURFACE_BYTES: usize = 8192;
/// …nodes…
pub const MAX_SURFACE_NODES: usize = 128;
/// …and depth (the root is depth 1).
pub const MAX_SURFACE_DEPTH: usize = 16;

/// What a message asks the ARC to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageKind {
    /// Speak or show an answer (to `turnId` when set).
    Reply,
    /// Ask the user; the answer comes back as a turn with `inReplyTo`.
    Ask,
    /// A notification the assistant raised on its own.
    Notify,
    /// Draw a surface on the ARC's display (replaces the one before).
    Show,
    /// Clear the display back to the ARC's own screen.
    Clear,
}

/// How urgently a message should reach the user: the ARC wire's EVENT
/// `priority` (`docs/proto.md`: 0 low, 1 normal, 2 high) as a string.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    Low,
    #[default]
    Normal,
    High,
}

impl Priority {
    /// The ARC wire's number.
    pub fn wire(self) -> u8 {
        match self {
            Priority::Low => 0,
            Priority::Normal => 1,
            Priority::High => 2,
        }
    }
}

/// Bridge → phone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArcMessage {
    /// [`MESSAGE_VERSION`].
    pub v: u32,
    /// Per account, strictly increasing: the outbox cursor.
    pub seq: u64,
    pub id: String,
    pub kind: MessageKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    /// Required for `reply`, `ask` and `notify`; for `show` the optional
    /// alt text (what the surface says); empty for `clear`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// `ask` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask_id: Option<String>,
    /// `ask` only; empty = a free answer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// `notify` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default)]
    pub priority: Priority,
    /// `show` only: the surface. Absent on a `show` = fetch
    /// `GET /v1/surface` (the push was too big, or an outbox entry).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<Surface>,
    /// Who sent it: the assistant's name (its OAuth client's name).
    pub source: String,
    /// …and its OAuth client id: what an answer's [`VoiceTurn::to`] names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    /// RFC 3339, UTC.
    pub created_at: String,
}

impl ArcMessage {
    /// This message without its surface: what the outbox keeps, and what
    /// a push carries when the whole message is over the relay's size.
    pub fn without_surface(&self) -> ArcMessage {
        ArcMessage {
            surface: None,
            ..self.clone()
        }
    }
}

/// What an assistant draws on the ARC: genUI's surface shape (the same as
/// Exponential's `exponential_show` surface), on [`CORE_MICRO_CATALOG`].
/// The phone applies it with eui-core `Surface::set_nested(root)` plus the
/// data model, and eui-micro turns it into DISPLAY messages.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Surface {
    /// [`SURFACE_VERSION`].
    pub version: String,
    /// The node tree: `{id, component, props?, style?, children?, …}`.
    pub root: serde_json::Value,
    /// The data model that `{"@path": "/x"}` bindings read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Map<String, serde_json::Value>>,
}

impl Eq for Surface {}

impl Surface {
    /// The checks the bridge applies (shape only: no layout).
    pub fn check(&self) -> Result<(), String> {
        if self.version != SURFACE_VERSION {
            return Err(format!("surface.version must be \"{SURFACE_VERSION}\""));
        }
        let size = serde_json::to_vec(self).map_err(|e| e.to_string())?.len();
        if size > MAX_SURFACE_BYTES {
            return Err(format!(
                "the surface is {size} bytes of JSON; at most {MAX_SURFACE_BYTES} (the ARC's screen is small: keep it short)"
            ));
        }
        let mut ids = std::collections::BTreeSet::new();
        check_node(&self.root, "surface.root", 1, &mut ids)
    }
}

fn check_node(
    node: &serde_json::Value,
    at: &str,
    depth: usize,
    ids: &mut std::collections::BTreeSet<String>,
) -> Result<(), String> {
    use serde_json::Value;
    if depth > MAX_SURFACE_DEPTH {
        return Err(format!("{at}: the surface is nested deeper than {MAX_SURFACE_DEPTH}"));
    }
    let node = node.as_object().ok_or_else(|| format!("{at} must be a node object"))?;
    let id = node.get("id").and_then(Value::as_str).unwrap_or("");
    if !valid_id(id) {
        return Err(format!("{at}.id must match [A-Za-z0-9_-]{{1,64}}"));
    }
    if !ids.insert(id.to_string()) {
        return Err(format!("{at}: the id {id} is used twice"));
    }
    if ids.len() > MAX_SURFACE_NODES {
        return Err(format!("the surface has more than {MAX_SURFACE_NODES} nodes"));
    }
    let component = node.get("component").and_then(Value::as_str).unwrap_or("");
    if !CORE_MICRO_COMPONENTS.contains(&component) {
        return Err(format!(
            "{at} ({id}): component {component:?} is not on the ARC's catalog; use one of {}",
            CORE_MICRO_COMPONENTS.join(", ")
        ));
    }
    for key in ["props", "style"] {
        if !matches!(node.get(key), None | Some(Value::Object(_))) {
            return Err(format!("{at} ({id}).{key} must be an object"));
        }
    }
    match node.get("children") {
        None => {}
        Some(Value::Array(children)) => {
            for (i, child) in children.iter().enumerate() {
                check_node(child, &format!("{at}.children[{i}]"), depth + 1, ids)?;
            }
        }
        Some(_) => return Err(format!("{at} ({id}).children must be an array of nodes")),
    }
    match node.get("slots") {
        None => {}
        Some(Value::Object(slots)) => {
            for (name, slot) in slots {
                let nodes = match slot {
                    Value::Array(nodes) => nodes.iter().collect::<Vec<_>>(),
                    other => vec![other],
                };
                for (i, child) in nodes.into_iter().enumerate() {
                    check_node(child, &format!("{at}.slots.{name}[{i}]"), depth + 1, ids)?;
                }
            }
        }
        Some(_) => return Err(format!("{at} ({id}).slots must be an object")),
    }
    Ok(())
}

/// `GET /v1/surface`: the latest `show` (with its surface) or `clear`;
/// `None` = nothing was shown yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatestSurface {
    pub message: Option<ArcMessage>,
}

/// Phone → bridge: one voice turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceTurn {
    /// The phone's id for the turn (the bridge makes one when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    pub text: String,
    /// The ask this turn answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<String>,
    /// BCP 47 language of the transcript.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// The one assistant it is for (its OAuth client id, as
    /// `GET /v1/connections` lists it); absent = every connected one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// Whether `id` is a valid id (`[A-Za-z0-9_-]{1,64}`).
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID_LEN && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Checks a text against a byte cap (non-blank, at most `max` bytes).
pub fn check_text(field: &str, text: &str, max: usize) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err(format!("{field} must not be empty"));
    }
    if text.len() > max {
        return Err(format!(
            "{field} is {} bytes; at most {max} (it is spoken on a small remote: keep it short)",
            text.len()
        ));
    }
    Ok(())
}

/// Checks an ask's options.
pub fn check_options(options: &[String]) -> Result<(), String> {
    if options.len() > MAX_OPTIONS {
        return Err(format!("at most {MAX_OPTIONS} options"));
    }
    for option in options {
        check_text("an option", option, MAX_OPTION_BYTES)?;
    }
    Ok(())
}

impl VoiceTurn {
    /// The checks the bridge applies to a posted turn.
    pub fn check(&self) -> Result<(), String> {
        check_text("text", &self.text, MAX_TURN_TEXT_BYTES)?;
        for (field, id) in [("turnId", &self.turn_id), ("inReplyTo", &self.in_reply_to)] {
            if let Some(id) = id {
                if !valid_id(id) {
                    return Err(format!("{field} must match [A-Za-z0-9_-]{{1,64}}"));
                }
            }
        }
        if self.to.as_ref().is_some_and(|to| to.is_empty() || to.len() > 2048) {
            return Err("to must be a client id".into());
        }
        if let Some(lang) = &self.lang {
            if lang.is_empty() || lang.len() > 35 || !lang.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                return Err("lang must be a BCP 47 tag".into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const FIXTURE: &str = include_str!("../../../arc/fixtures/bridge/messages.json");

    #[test]
    fn fixture_messages_round_trip() {
        let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
        for case in fixture["messages"].as_array().unwrap() {
            let message: ArcMessage = serde_json::from_value(case["message"].clone()).unwrap();
            assert_eq!(message.v, MESSAGE_VERSION);
            assert_eq!(
                serde_json::to_value(&message).unwrap(),
                case["message"],
                "{}",
                case["name"]
            );
        }
    }

    #[test]
    fn fixture_turns_check() {
        let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
        for case in fixture["turns"].as_array().unwrap() {
            let turn: Result<VoiceTurn, _> = serde_json::from_value(case["turn"].clone());
            let ok = matches!(&turn, Ok(t) if t.check().is_ok());
            assert_eq!(ok, case["valid"].as_bool().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn fixture_surfaces_check() {
        let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
        for case in fixture["surfaces"].as_array().unwrap() {
            let surface: Result<Surface, _> = serde_json::from_value(case["surface"].clone());
            let ok = matches!(&surface, Ok(s) if s.check().is_ok());
            assert_eq!(ok, case["valid"].as_bool().unwrap(), "{}", case["name"]);
        }
        for case in fixture["messages"].as_array().unwrap() {
            let message: ArcMessage = serde_json::from_value(case["message"].clone()).unwrap();
            if let Some(surface) = &message.surface {
                assert_eq!(message.kind, MessageKind::Show);
                surface.check().unwrap();
            }
        }
        let latest: LatestSurface = serde_json::from_value(fixture["latestSurface"].clone()).unwrap();
        assert!(latest.message.unwrap().surface.is_some());
    }

    #[test]
    fn surface_caps() {
        let node =
            |i: usize| serde_json::json!({ "id": format!("n{i}"), "component": "Text", "props": { "text": "x" } });
        let wide = Surface {
            version: SURFACE_VERSION.into(),
            root: serde_json::json!({ "id": "root", "component": "Stack", "children": (0..MAX_SURFACE_NODES).map(node).collect::<Vec<_>>() }),
            data: None,
        };
        assert!(wide.check().unwrap_err().contains("nodes"));
        let mut deep = node(0);
        for i in 1..=MAX_SURFACE_DEPTH {
            deep = serde_json::json!({ "id": format!("d{i}"), "component": "Stack", "children": [deep] });
        }
        let deep = Surface {
            version: SURFACE_VERSION.into(),
            root: deep,
            data: None,
        };
        assert!(deep.check().unwrap_err().contains("deeper"));
        let big = Surface {
            version: SURFACE_VERSION.into(),
            root: serde_json::json!({ "id": "t", "component": "Text", "props": { "text": "a".repeat(MAX_SURFACE_BYTES) } }),
            data: None,
        };
        assert!(big.check().unwrap_err().contains("bytes"));
    }

    #[test]
    fn text_caps() {
        assert!(check_text("text", "hi", MAX_TEXT_BYTES).is_ok());
        assert!(check_text("text", "  ", MAX_TEXT_BYTES).is_err());
        assert!(check_text("text", &"ä".repeat(501), MAX_TEXT_BYTES).is_err());
        assert!(check_options(&["Yes".into(), "No".into()]).is_ok());
        assert!(check_options(&vec!["a".into(); MAX_OPTIONS + 1]).is_err());
        assert_eq!(
            [Priority::Low.wire(), Priority::Normal.wire(), Priority::High.wire()],
            [0, 1, 2]
        );
    }
}
