//! #AOS-15: Settings › Applets: which of the panel's own icons show, and in
//! which order (`shell.json` `applets`). The panel's document stays as it
//! is: the shell takes the hidden ones out of its `right` row and puts the
//! others in the person's order as it draws it ([`arrange`]). What is not
//! in the list keeps its place: the sessions, the apps' widgets, the
//! computer use icon (it says that an agent has the screen) and the strip
//! that shows the desktop.

use std::path::Path;
use std::sync::Mutex;

use ede_ui::{Body, Document};
use eui_core::types::NestedNode;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The panel's document and its row on the right.
pub const PANEL: &str = "taskbar";
const ROW: &str = "right";

struct Applet {
    id: &'static str,
    name: &'static str,
    icon: &'static str,
    /// Its components in the row, in their order.
    parts: &'static [&'static str],
}

const fn applet(id: &'static str, name: &'static str, icon: &'static str, parts: &'static [&'static str]) -> Applet {
    Applet { id, name, icon, parts }
}

/// In the order the panel comes with (`taskbar.express`).
const APPLETS: [Applet; 14] = [
    applet("tray", "System tray", "nav-apps", &["tray", "tray_entry"]),
    applet("bluetooth", "Bluetooth", "ede-bluetooth", &["applet_bluetooth_tip"]),
    applet("needs-you", "Needs you", "nav-needs-you", &["needs_you_tip", "needs_you_count"]),
    applet("voice", "Voice", "settings-voice", &["voice_tray_menu"]),
    applet("notifications", "Notifications", "nav-notifications", &["bell_tip", "bell_count"]),
    applet("clipboard", "Clipboard", "clipboard-list", &["applet_clipboard_tip"]),
    applet("printers", "Printers", "printer", &["applet_printers_tip"]),
    applet("drives", "Removable drives", "hard-drive", &["applet_drives_tip"]),
    applet("keyboard", "Keyboard layout", "a-large-small", &["applet_keyboard"]),
    applet("device", "Exponential", "ui-device", &["applet_device_tip"]),
    applet("network", "Network", "ede-wifi", &["applet_network_tip"]),
    applet("sound", "Sound", "media-volume-up", &["applet_sound_tip"]),
    applet("battery", "Battery", "ede-battery", &["applet_battery_tip"]),
    applet("clock", "Date & Time", "ui-clock", &["session"]),
];

fn get(id: &str) -> Option<&'static Applet> {
    APPLETS.iter().find(|a| a.id == id)
}

/// The person's pick.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Applets {
    /// The ids in their order; one it does not name comes where it stands
    /// without a pick.
    order: Vec<String>,
    hidden: Vec<String>,
}

impl Applets {
    pub fn open(saved: &Value) -> Applets {
        saved.get("applets").and_then(|a| Applets::deserialize(a).map_err(|e| tracing::warn!("shell.json applets: {e}")).ok()).unwrap_or_default()
    }

    pub fn saved(&self) -> Value {
        json!({"applets": self})
    }

    /// Every applet, in the person's order.
    fn ordered(&self) -> Vec<&'static Applet> {
        let mut out: Vec<&'static Applet> = Vec::new();
        for a in self.order.iter().filter_map(|id| get(id)) {
            if !out.iter().any(|o| o.id == a.id) {
                out.push(a);
            }
        }
        // A new one (an update's) after the one it comes after.
        for (i, a) in APPLETS.iter().enumerate() {
            if out.iter().any(|o| o.id == a.id) {
                continue;
            }
            let at = APPLETS[..i].iter().rev().find_map(|before| out.iter().position(|o| o.id == before.id)).map_or(0, |p| p + 1);
            out.insert(at, a);
        }
        out
    }

    fn shown(&self, id: &str) -> bool {
        !self.hidden.iter().any(|h| h == id)
    }

    /// The same with `id` shown or not.
    pub fn with_shown(mut self, id: &str, on: bool) -> Result<Applets, String> {
        get(id).ok_or_else(|| format!("{id}: no such applet"))?;
        self.hidden.retain(|h| h != id);
        if !on {
            self.hidden.push(id.to_string());
        }
        Ok(self)
    }

    /// The same with `id` right before or after another one (the List's `move`).
    pub fn with_move(mut self, id: &str, before: Option<&str>, after: Option<&str>) -> Result<Applets, String> {
        let mut order: Vec<String> = self.ordered().iter().map(|a| a.id.to_string()).collect();
        let from = order.iter().position(|o| o == id).ok_or_else(|| format!("{id}: no such applet"))?;
        let moved = order.remove(from);
        let at = |of: &str| order.iter().position(|o| o == of);
        let to = before.and_then(at).or_else(|| after.and_then(at).map(|p| p + 1)).ok_or("a move names the applet it goes beside")?;
        order.insert(to, moved);
        self.order = order;
        Ok(self)
    }

    /// The page's rows, without the applets of hardware that is not there.
    pub fn page_json(&self, missing: &[&str]) -> Value {
        let rows: Vec<Value> = self.ordered().iter().filter(|a| !missing.contains(&a.id)).map(|a| json!({"id": a.id, "name": a.name, "icon": a.icon, "shown": self.shown(a.id)})).collect();
        json!({"list": rows})
    }

    /// The panel as the person wants it.
    pub fn arrange(&self, doc: &mut Document) {
        if doc.name != PANEL || *self == Applets::default() {
            return;
        }
        let Body::Nested(root) = &mut doc.body else { return };
        let Some(children) = row(root).and_then(|r| r.children.as_mut()) else { return };
        // Each applet's parts as the panel has them (one the person wrote may
        // have only some), and the row with a gap where an applet stood.
        let mut parts: Vec<(&str, Vec<NestedNode>)> = Vec::new();
        let mut places: Vec<Option<NestedNode>> = Vec::new();
        for child in std::mem::take(children) {
            let Some(a) = APPLETS.iter().find(|a| a.parts.contains(&child.id.as_str())) else {
                places.push(Some(child));
                continue;
            };
            match parts.iter_mut().find(|(id, _)| *id == a.id) {
                Some((_, has)) => has.push(child),
                None => {
                    parts.push((a.id, vec![child]));
                    places.push(None);
                }
            }
        }
        let mut next = self.ordered().into_iter().filter_map(|a| parts.iter().position(|(id, _)| *id == a.id).map(|at| parts.swap_remove(at))).collect::<Vec<_>>().into_iter();
        for place in places {
            match place {
                Some(child) => children.push(child),
                None => children.extend(next.next().filter(|(id, _)| self.shown(id)).into_iter().flat_map(|(_, has)| has)),
            }
        }
    }
}

/// The node of the panel's row.
fn row(node: &mut NestedNode) -> Option<&mut NestedNode> {
    if node.id == ROW {
        return Some(node);
    }
    node.children.iter_mut().flatten().find_map(row)
}

static NOW: Mutex<Option<Applets>> = Mutex::new(None);

/// The person's pick, as the panel is drawn with; none in the goldens.
pub fn now() -> Applets {
    NOW.lock().unwrap_or_else(|p| p.into_inner()).clone().unwrap_or_default()
}

pub fn set(applets: Applets) {
    *NOW.lock().unwrap_or_else(|p| p.into_inner()) = Some(applets);
}

/// The applets whose hardware this computer does not have.
pub fn missing() -> Vec<&'static str> {
    missing_in(Path::new("/sys/class"))
}

fn missing_in(class: &Path) -> Vec<&'static str> {
    let any = |dir: &str, is: &dyn Fn(&Path) -> bool| std::fs::read_dir(class.join(dir)).is_ok_and(|d| d.flatten().any(|e| is(&e.path())));
    let mut out = Vec::new();
    if !any("bluetooth", &|_| true) {
        out.push("bluetooth");
    }
    // A mouse's or a headset's battery is no battery of the computer's.
    let own = |p: &Path| std::fs::read_to_string(p.join("type")).is_ok_and(|t| t.trim() == "Battery") && !std::fs::read_to_string(p.join("scope")).is_ok_and(|s| s.trim() == "Device");
    if !any("power_supply", &own) {
        out.push("battery");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel() -> Document {
        ede_ui::validate_document(PANEL, &uicore_docs::doc(PANEL).unwrap().json()).unwrap()
    }

    fn ids(doc: &mut Document) -> Vec<String> {
        let Body::Nested(root) = &mut doc.body else { panic!("nested") };
        row(root).unwrap().children.iter().flatten().map(|c| c.id.clone()).collect()
    }

    /// The list and the panel's document say the same, in the same order.
    #[test]
    fn every_applet_is_in_the_panel_in_this_order() {
        let has = ids(&mut panel());
        let listed: Vec<&str> = APPLETS.iter().flat_map(|a| a.parts).copied().collect();
        let fixed = ["sessions", "dock_right", "widget_menu", "cu_tray_menu_tip", "corner_bar"];
        assert_eq!(has.iter().map(String::as_str).filter(|id| !fixed.contains(id)).collect::<Vec<_>>(), listed);
        assert!(fixed.iter().all(|id| has.iter().any(|h| h == id)));
    }

    #[test]
    fn the_panel_shows_what_the_person_picked_where_they_put_it() {
        let factory = ids(&mut panel());
        let mut doc = panel();
        Applets::default().arrange(&mut doc);
        assert_eq!(ids(&mut doc), factory);

        let pick = Applets::default().with_shown("sound", false).unwrap().with_move("clock", Some("tray"), None).unwrap().with_move("notifications", None, Some("network")).unwrap();
        let mut doc = panel();
        pick.arrange(&mut doc);
        let has = ids(&mut doc);
        let at = |id: &str| has.iter().position(|h| h == id);
        assert_eq!(at("applet_sound_tip"), None);
        assert!(at("session") < at("tray") && at("dock_right") < at("session"), "{has:?}");
        assert_eq!(at("bell_tip"), at("applet_network_tip").map(|p| p + 1));
        assert_eq!(at("bell_count"), at("bell_tip").map(|p| p + 1), "its count stays on it");
        assert_eq!(has.last().map(String::as_str), Some("corner_bar"));
        assert!(at("cu_tray_menu_tip").is_some(), "who has the screen is always told");
        assert_eq!(has.len(), factory.len() - 1);

        // On again: nothing is lost.
        let mut doc = panel();
        pick.with_shown("sound", true).unwrap().arrange(&mut doc);
        assert_eq!(ids(&mut doc).len(), factory.len());
    }

    #[test]
    fn a_pick_is_kept_and_an_applet_it_does_not_know_comes_where_it_belongs() {
        let pick = Applets::default().with_shown("clipboard", false).unwrap().with_move("clock", Some("network"), None).unwrap();
        assert_eq!(Applets::open(&pick.saved()), pick);
        assert_eq!(Applets::open(&json!({"applets": {"order": 3}})), Applets::default());

        let old = Applets::open(&json!({"applets": {"order": ["clock", "gone", "network", "clock"], "hidden": ["gone"]}}));
        let order: Vec<&str> = old.ordered().iter().map(|a| a.id).collect();
        assert_eq!(order.len(), APPLETS.len());
        let at = |id: &str| order.iter().position(|o| *o == id);
        assert!(at("clock") < at("network"));
        assert_eq!(at("sound"), at("network").map(|p| p + 1));

        assert!(Applets::default().with_shown("nothing", true).is_err());
        assert!(Applets::default().with_move("clock", Some("nothing"), None).is_err());
    }

    #[test]
    fn hardware_that_is_not_there_has_no_row() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(missing_in(dir.path()), ["bluetooth", "battery"]);
        std::fs::create_dir_all(dir.path().join("bluetooth/hci0")).unwrap();
        let mouse = dir.path().join("power_supply/mouse");
        std::fs::create_dir_all(&mouse).unwrap();
        std::fs::write(mouse.join("type"), "Battery\n").unwrap();
        std::fs::write(mouse.join("scope"), "Device\n").unwrap();
        assert_eq!(missing_in(dir.path()), ["battery"]);
        let own = dir.path().join("power_supply/BAT0");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("type"), "Battery\n").unwrap();
        assert!(missing_in(dir.path()).is_empty());
        let rows = Applets::default().page_json(&["battery"]);
        assert!(rows["list"].as_array().unwrap().iter().all(|r| r["id"] != "battery"));
    }
}
