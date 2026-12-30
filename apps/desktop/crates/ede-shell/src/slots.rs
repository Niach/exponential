//! #AOS-3: where the person's widgets are (`shell.json` `slots`; the slots,
//! the file and the carry over of the old taskbar zones =
//! packages/eengine/fixtures/widget-slots.json). A widget is a screen of an
//! app; what runs and paints it is `widgets.rs`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use ede_widgets::places::Place;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

static CONTRACT: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(include_str!("../../../../../packages/eengine/fixtures/widget-slots.json")).expect("widget-slots.json"));

pub const START_MENU: &str = "start-menu";
pub const DOCK_LEFT: &str = "dock-left";
pub const DOCK_RIGHT: &str = "dock-right";
pub const DESKTOP: &str = "desktop";

/// The two sets of apps whose desktop widgets showed by themselves before
/// the slots: a Local desktop's and the login's.
const TARGETS: [&str; 2] = ["local", "login"];

/// One widget in its slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    /// Its own over every slot.
    pub id: String,
    /// The app's key (`EngineApp::key`).
    pub app: String,
    pub screen: String,
    /// Over the screen's own.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub params: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Slots {
    slots: BTreeMap<String, Vec<Placed>>,
    /// The [`TARGETS`] whose desktop widgets are still to be written.
    carry: Vec<String>,
    /// A new setup whose person has not placed anything yet: the wizard
    /// offers the recommended set, and the file has no `slots`.
    untouched: bool,
}

impl Slots {
    /// What `shell.json` says. A setup from before the slots (`existing`)
    /// keeps its widgets: the taskbar's are carried over here, the desktop's
    /// when their apps run ([`Self::carry_desktop`]).
    pub fn open(saved: &Value, existing: bool) -> Slots {
        if let Some(slots) = saved.get("slots") {
            // Entry by entry: one that does not read takes no other with it.
            let read = |v: &Value| Placed::deserialize(v).map_err(|e| tracing::warn!("a placed widget does not read: {e}")).ok();
            let slots = slots.as_object().into_iter().flatten().map(|(slot, placed)| (slot.clone(), placed.as_array().into_iter().flatten().filter_map(read).collect())).collect();
            let carry = saved["slotsCarry"].as_array().into_iter().flatten().filter_map(|t| Some(t.as_str()?.to_string())).collect();
            return Slots { slots, carry, untouched: false };
        }
        if !existing || saved.get("slotsCarry").is_some() {
            return Slots { untouched: true, ..Slots::default() };
        }
        let zones = saved["widgets"]["zones"].as_array().map(Vec::as_slice).unwrap_or_default();
        let taskbar: Vec<Placed> = ["left", "center", "right"].iter().flat_map(|id| zones.iter().filter(move |z| z["id"] == *id)).flat_map(|z| z["widgets"].as_array().into_iter().flatten()).filter_map(carried).collect();
        let slots = if taskbar.is_empty() { BTreeMap::new() } else { BTreeMap::from([(DOCK_RIGHT.to_string(), taskbar)]) };
        Slots { slots, carry: TARGETS.map(String::from).to_vec(), untouched: false }
    }

    /// The set the wizard offers a new setup.
    pub fn recommended() -> Slots {
        let mut slots = Slots::default();
        for w in CONTRACT["recommended"].as_array().into_iter().flatten() {
            let text = |key: &str| w[key].as_str().unwrap_or_default();
            slots.place(text("slot"), text("app"), text("screen"));
        }
        slots
    }

    pub fn untouched(&self) -> bool {
        self.untouched
    }

    /// The same widgets in the same places, whatever their ids.
    pub fn same_as(&self, other: &Slots) -> bool {
        let widgets = |s: &Slots| -> Vec<(String, String, String, Map<String, Value>)> { s.slots.iter().flat_map(|(slot, placed)| placed.iter().map(move |p| (slot.clone(), p.app.clone(), p.screen.clone(), p.params.clone()))).collect() };
        widgets(self) == widgets(other)
    }

    /// The keys of `shell.json` this writes.
    pub fn saved(&self) -> Value {
        if self.untouched {
            return json!({"slotsCarry": self.carry});
        }
        json!({"slots": self.slots, "slotsCarry": self.carry})
    }

    pub fn of(&self, slot: &str) -> &[Placed] {
        self.slots.get(slot).map(Vec::as_slice).unwrap_or_default()
    }

    pub fn get(&self, id: &str) -> Option<(&str, &Placed)> {
        self.slots.iter().find_map(|(slot, placed)| Some((slot.as_str(), placed.iter().find(|p| p.id == id)?)))
    }

    /// At the end of `slot`; its id.
    pub fn place(&mut self, slot: &str, app: &str, screen: &str) -> String {
        let id = (1..).map(|n| format!("{screen}-{n}")).find(|id| self.get(id).is_none()).unwrap_or_default();
        self.slots.entry(slot.to_string()).or_default().push(Placed { id: id.clone(), app: app.to_string(), screen: screen.to_string(), params: Map::new() });
        self.untouched = false;
        id
    }

    /// A person's pick of a place: a new widget, or `id`, one that moves
    /// there with its params (into the slot it is in already: it stays).
    pub fn put(&mut self, id: Option<&str>, slot: &str, app: &str, screen: &str) {
        let moved = id.and_then(|id| self.get(id)).map(|(from, p)| (from.to_string(), p.clone()));
        if moved.as_ref().is_some_and(|(from, _)| from == slot) {
            return;
        }
        if let Some((_, old)) = &moved {
            self.remove(&old.id);
        }
        let id = self.place(slot, app, screen);
        if let Some((_, old)) = moved {
            self.set_params(&id, &old.params);
        }
    }

    pub fn remove(&mut self, id: &str) -> bool {
        self.slots.values_mut().any(|placed| {
            let at = placed.iter().position(|p| p.id == id);
            at.map(|at| placed.remove(at)).is_some()
        })
    }

    /// One place to the left (`by` -1) or right in its slot; false = it stays.
    pub fn move_by(&mut self, id: &str, by: isize) -> bool {
        self.slots.values_mut().any(|placed| {
            let Some(at) = placed.iter().position(|p| p.id == id) else { return false };
            let Some(to) = at.checked_add_signed(by).filter(|to| *to < placed.len()) else { return false };
            placed.swap(at, to);
            true
        })
    }

    /// The params a person's pick gave the widget (the weather's place).
    pub fn set_params(&mut self, id: &str, params: &Map<String, Value>) -> bool {
        let Some(placed) = self.slots.values_mut().flatten().find(|p| p.id == id) else { return false };
        let was = placed.params.clone();
        placed.params.extend(params.clone());
        placed.params != was
    }

    /// The desktop widgets `target`'s running apps showed by themselves
    /// (`(app, screen)`), written into the desktop, once.
    pub fn carry_desktop(&mut self, target: &str, shown: &[(String, String)]) -> bool {
        let Some(at) = self.carry.iter().position(|t| t == target).filter(|_| !shown.is_empty()) else { return false };
        self.carry.remove(at);
        for (app, screen) in shown {
            if !self.of(DESKTOP).iter().any(|p| p.app == *app && p.screen == *screen) {
                self.place(DESKTOP, app, screen);
            }
        }
        true
    }
}

/// A widget of the old taskbar zones as the app that shows it now.
fn carried(old: &Value) -> Option<Placed> {
    let to = CONTRACT["kinds"].get(old["kind"].as_str()?)?;
    let settings = &old["settings"];
    let place = || serde_json::from_value::<Place>(settings["place"].clone()).ok().map(|p| p.key());
    let text = |key: &str| settings[key].as_str().map(String::from);
    let params = [("sensor", text("sensor")), ("card", text("gpu")), ("place", place())];
    Some(Placed {
        id: old["id"].as_str()?.to_string(),
        app: to["app"].as_str()?.to_string(),
        screen: to["screen"].as_str()?.to_string(),
        params: params.into_iter().filter_map(|(key, value)| Some((key.to_string(), Value::String(value?)))).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_zones_carry_over() {
        for case in CONTRACT["carryCases"].as_array().unwrap() {
            let slots = Slots::open(&case["saved"], true);
            let saved = slots.saved();
            assert_eq!(json!({"slots": saved["slots"], "carry": saved["slotsCarry"]}), case["expect"], "{}", case["id"]);
            assert_eq!(Slots::open(&saved, true), slots, "{}: read back", case["id"]);
        }
    }

    /// A new setup is offered the recommended set until its person placed
    /// something, over any number of logins; an emptied one never is.
    #[test]
    fn a_new_setup_stays_one_until_a_person_places() {
        let mut slots = Slots::open(&json!({}), false);
        assert!(slots.untouched() && slots.same_as(&Slots::default()));
        assert_eq!(slots.saved(), json!({"slotsCarry": []}));
        slots = Slots::open(&slots.saved(), true);
        assert!(slots.untouched(), "the next login");
        let id = slots.place(DOCK_LEFT, "a", "b");
        slots.remove(&id);
        assert_eq!(slots.saved(), json!({"slots": {"dock-left": []}, "slotsCarry": []}));
        assert!(!Slots::open(&slots.saved(), true).untouched(), "emptied");
        assert!(!Slots::open(&json!({}), true).untouched(), "a setup from before the slots");
    }

    #[test]
    fn the_recommended_set_is_placed_once_each() {
        let set = Slots::recommended();
        assert_eq!([START_MENU, DOCK_LEFT, DOCK_RIGHT, DESKTOP].map(|slot| set.of(slot).len()), [1, 1, 1, 1]);
        assert!(set.same_as(&Slots::open(&set.saved(), true)) && !set.same_as(&Slots::default()));
    }

    #[test]
    fn one_bad_entry_takes_no_other_with_it() {
        let good = json!({"id": "cpu-1", "app": "sys", "screen": "cpu"});
        let slots = Slots::open(&json!({"slots": {"dock-right": [{"id": 1}, good, "x"], "desktop": 5}, "slotsCarry": [7, "login"]}), true);
        assert_eq!(slots.saved(), json!({"slots": {"dock-right": [good], "desktop": []}, "slotsCarry": ["login"]}));
    }

    #[test]
    fn the_slots_are_the_packages() {
        let named: Vec<(&str, Vec<&str>)> = CONTRACT["slots"].as_array().unwrap().iter().map(|s| (s["id"].as_str().unwrap(), s["sizes"].as_array().unwrap().iter().filter_map(Value::as_str).collect())).collect();
        assert_eq!(named, eui_core::host::WIDGET_SLOTS.iter().map(|(slot, sizes)| (*slot, sizes.to_vec())).collect::<Vec<_>>());
    }

    #[test]
    fn a_person_places_moves_and_removes() {
        let mut s = Slots::default();
        let (a, b) = (s.place(DOCK_RIGHT, "sys", "cpu"), s.place(DOCK_RIGHT, "sys", "cpu"));
        assert_eq!((a.as_str(), b.as_str()), ("cpu-1", "cpu-2"));
        assert!(s.move_by(&b, -1) && !s.move_by(&b, -1) && !s.move_by(&a, 1));
        assert_eq!(s.of(DOCK_RIGHT).iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["cpu-2", "cpu-1"]);
        let place = Map::from_iter([("place".to_string(), json!("x"))]);
        assert!(s.set_params(&a, &place) && !s.set_params(&a, &place) && !s.set_params("gone", &place));
        s.put(Some(&a), DESKTOP, "sys", "tile");
        let moved = s.of(DESKTOP)[0].clone();
        assert_eq!((moved.screen.as_str(), &moved.params, s.of(DOCK_RIGHT).len()), ("tile", &place, 1), "moved with its place");
        s.put(Some(&moved.id), DESKTOP, "sys", "tile");
        assert_eq!(s.of(DESKTOP), [moved], "where it is already");
        s.put(None, DOCK_RIGHT, "sys", "cpu");
        let a = s.of(DOCK_RIGHT)[1].id.clone();
        assert!(s.remove(&b) && !s.remove(&b));
        assert_eq!(s.get(&a).unwrap().0, DOCK_RIGHT);
    }

    #[test]
    fn the_desktops_widgets_are_written_once() {
        let mut s = Slots::open(&json!({}), true);
        let shown = [("notes".to_string(), "notes".to_string())];
        assert!(!s.carry_desktop("local", &[]), "no app runs yet");
        assert!(s.carry_desktop("local", &shown));
        assert_eq!(s.of(DESKTOP).len(), 1);
        assert!(s.remove("notes-1"));
        assert!(!s.carry_desktop("local", &shown), "a removed widget stays away");
        assert!(s.carry_desktop("login", &shown));
        assert!(!Slots::default().carry_desktop("local", &shown), "nor on a new setup");
    }
}
