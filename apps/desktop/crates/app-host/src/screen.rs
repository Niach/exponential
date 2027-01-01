//! The hours face on a round screen, as A2UI messages (#ARC-67, plan pages
//! 3 and 4): the title, today's hours with −/+ 0,25 h (0–24 h), what is
//! left, and "Heute eintragen". Pure: [`HoursScreen`] takes the taps and
//! what the computer learned, and says what to do and what to send.

use eui_core::catalog::CORE_MICRO_CATALOG_ID;
use serde_json::{json, Map, Value};

/// Quarter hours: the screen's step.
const MAX_QUARTERS: i32 = 24 * 4;

/// What the screen is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// The app's rows are being read.
    Loading,
    /// Today's hours, editable.
    Ready,
    /// A save is out.
    Saving,
    /// A save's answer was lost: the stored hours are read again before
    /// another save is offered.
    Checking,
    /// The computer confirmed it.
    Saved,
    /// It didn't land: the edit stays.
    Failed,
    /// Back with unsaved hours: discard them?
    Confirm,
    /// Exponential can't be reached from the computer.
    Offline,
}

/// What the host does next.
#[derive(Debug, Clone, PartialEq)]
pub enum Do {
    /// Read the app's rows again ([`HoursScreen::loaded`] or
    /// [`HoursScreen::offline`] then).
    Load,
    /// Store `hours` for today with `write_id`, the same one for every try
    /// of the same edit (the server lands it once).
    Save { hours: f64, write_id: String },
    /// Run the app's `action` ([`crate::slot`]).
    Run { action: String, args: Value },
    /// The person left the app.
    Close,
}

/// The hours face on one ARC.
#[derive(Debug, Clone)]
pub struct HoursScreen {
    surface: String,
    title: String,
    phase: Phase,
    /// On the screen and stored, in quarter hours.
    shown: i32,
    stored: i32,
    remaining: f64,
    /// The edit a save is for, and its id.
    write: Option<(i32, String)>,
    /// What was sent last.
    sent: Option<Map<String, Value>>,
}

impl HoursScreen {
    pub fn new(surface: &str, title: &str) -> HoursScreen {
        HoursScreen {
            surface: surface.into(),
            title: title.into(),
            phase: Phase::Loading,
            shown: 0,
            stored: 0,
            remaining: 0.0,
            write: None,
            sent: None,
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The hours on the screen.
    pub fn hours(&self) -> f64 {
        f64::from(self.shown) / 4.0
    }

    fn dirty(&self) -> bool {
        self.shown != self.stored
    }

    fn can_save(&self) -> bool {
        matches!(self.phase, Phase::Ready | Phase::Failed | Phase::Saved) && self.dirty() && self.shown > 0
    }

    /// The stored hours (read now) and what is left at the hours shown.
    /// While checking a lost save: landed = saved, else failed.
    pub fn loaded(&mut self, stored: f64, remaining: f64) {
        let stored = quarters(stored);
        match self.phase {
            Phase::Checking => {
                let landed = self.write.as_ref().is_some_and(|(q, _)| *q == stored);
                self.stored = stored;
                if landed {
                    self.write = None;
                    self.phase = Phase::Saved;
                } else {
                    self.phase = Phase::Failed;
                }
            }
            Phase::Saving => {
                self.stored = stored;
                self.write = None;
                self.phase = Phase::Saved;
            }
            Phase::Loading | Phase::Offline => {
                self.stored = stored;
                self.shown = stored;
                self.phase = Phase::Ready;
            }
            // A change made elsewhere doesn't overwrite an edit.
            _ => {
                if !self.dirty() {
                    self.shown = stored;
                }
                self.stored = stored;
            }
        }
        self.remaining = remaining;
    }

    /// What is left at the hours shown (after a step).
    pub fn remaining(&mut self, remaining: f64) {
        self.remaining = remaining;
    }

    /// Reading failed: Exponential can't be reached. While checking a lost
    /// save it stays unknown whether it landed: no save is offered.
    pub fn offline(&mut self) {
        if self.phase != Phase::Checking {
            self.phase = Phase::Offline;
        }
    }

    /// The save landed (the host reads again to show it).
    pub fn saved(&mut self) -> Do {
        Do::Load
    }

    /// The app refused it: the edit stays, it can be tried again.
    pub fn refused(&mut self) {
        self.phase = Phase::Failed;
    }

    /// The save's answer was lost: read again before offering another.
    pub fn lost(&mut self) -> Do {
        self.phase = Phase::Checking;
        Do::Load
    }

    /// A tap's event name on this screen.
    pub fn tap(&mut self, name: &str) -> Option<Do> {
        match (self.phase, name) {
            (Phase::Ready | Phase::Failed | Phase::Saved, "minus" | "plus") => {
                let step = if name == "plus" { 1 } else { -1 };
                self.shown = (self.shown + step).clamp(0, MAX_QUARTERS);
                if self.phase == Phase::Saved {
                    self.phase = Phase::Ready;
                }
                None
            }
            (_, "save") if self.can_save() => {
                let id = match &self.write {
                    Some((q, id)) if *q == self.shown => id.clone(),
                    _ => uuid::Uuid::new_v4().to_string(),
                };
                self.write = Some((self.shown, id.clone()));
                self.phase = Phase::Saving;
                Some(Do::Save { hours: self.hours(), write_id: id })
            }
            (Phase::Confirm, "keep") => {
                self.phase = Phase::Ready;
                None
            }
            (Phase::Confirm, "discard") => {
                self.shown = self.stored;
                self.phase = Phase::Ready;
                Some(Do::Close)
            }
            (Phase::Offline, "retry") => {
                self.phase = Phase::Loading;
                Some(Do::Load)
            }
            _ => None,
        }
    }

    /// The orange key: saves when it can.
    pub fn key_save(&mut self) -> Option<Do> {
        self.tap("save")
    }

    /// The blue key (back): asks first when hours are unsaved.
    pub fn back(&mut self) -> Option<Do> {
        match self.phase {
            Phase::Ready | Phase::Failed if self.dirty() => {
                self.phase = Phase::Confirm;
                None
            }
            Phase::Confirm => {
                self.phase = Phase::Ready;
                None
            }
            // A save in flight finishes; the screen stays until it is known.
            Phase::Saving | Phase::Checking => None,
            _ => Some(Do::Close),
        }
    }

    /// The data model now.
    pub fn data(&self) -> Map<String, Value> {
        let p = self.phase;
        let main = matches!(p, Phase::Ready | Phase::Saving | Phase::Checking | Phase::Saved | Phase::Failed);
        let editing = matches!(p, Phase::Ready | Phase::Saved | Phase::Failed);
        let unsaved = p == Phase::Ready && self.dirty();
        // A status line takes the place of "Stunden heute": the round screen
        // has room for one of them.
        let status = unsaved || matches!(p, Phase::Saving | Phase::Checking | Phase::Saved | Phase::Failed);
        let m = json!({
            "title": self.title,
            "loading": p == Phase::Loading,
            "main": main,
            "confirm": p == Phase::Confirm,
            "offline": p == Phase::Offline,
            "hours": format!("{} h", hours_text(self.hours())),
            "remaining": hours_text(self.remaining),
            "negative": self.remaining < 0.0,
            "positive": self.remaining >= 0.0,
            "todayLabel": main && !status,
            "unsaved": unsaved,
            "saving": matches!(p, Phase::Saving | Phase::Checking),
            "saved": p == Phase::Saved,
            "failed": p == Phase::Failed,
            "noSave": !self.can_save(),
            "canSave": self.can_save(),
            "noMinus": !editing || self.shown == 0,
            "noPlus": !editing || self.shown == MAX_QUARTERS,
        });
        m.as_object().cloned().unwrap_or_default()
    }

    /// The messages that bring the ARC up to date: the whole surface the
    /// first time (and after [`Self::reset`]), then the data that changed.
    pub fn messages(&mut self) -> Vec<Value> {
        let data = self.data();
        let out = match &self.sent {
            None => vec![json!({
                "version": eui_core::catalog::A2UI_VERSION,
                "createSurface": {
                    "surfaceId": self.surface,
                    "catalogId": CORE_MICRO_CATALOG_ID,
                    "components": components(),
                    "dataModel": data,
                },
            })],
            Some(sent) => data
                .iter()
                .filter(|(k, v)| sent.get(*k) != Some(v))
                .map(|(k, v)| {
                    json!({
                        "version": eui_core::catalog::A2UI_VERSION,
                        "updateDataModel": { "surfaceId": self.surface, "path": format!("/{k}"), "value": v },
                    })
                })
                .collect(),
        };
        self.sent = Some(data);
        out
    }

    /// The next [`Self::messages`] starts over (a new screen, a reconnect).
    pub fn reset(&mut self) {
        self.sent = None;
    }
}

fn quarters(hours: f64) -> i32 {
    ((hours * 4.0).round() as i32).clamp(0, MAX_QUARTERS)
}

/// `7,50`, `-1,25`: German, two decimals.
/// The theme's amber, like the orange key, and dark ink on it.
const KEY_AMBER: &str = "$color.warning";
const INK: &str = "$color.background";

pub fn hours_text(hours: f64) -> String {
    let cents = (hours * 100.0).round() as i64;
    let sign = if cents < 0 { "-" } else { "" };
    let cents = cents.abs();
    format!("{sign}{},{:02}", cents / 100, cents % 100)
}

fn bound(path: &str) -> Value {
    json!({ "@path": path })
}

fn press(name: &str) -> Value {
    json!({ "press": { "event": { "name": name } } })
}

/// The screen's components (core-micro), laid out for a round 466 px face.
fn components() -> Vec<Value> {
    vec![
        json!({"id": "root", "component": "Stack", "direction": "vertical", "gap": "xs", "align": "center", "justify": "center",
               "style": {"width": "100%", "height": "100%", "padding": 44},
               "children": ["title", "loading", "main", "confirm", "offline"]}),
        json!({"id": "title", "component": "Text", "text": bound("/title"), "variant": "muted", "align": "center"}),
        json!({"id": "loading", "component": "Text", "text": "Wird geladen…", "variant": "caption", "visible": bound("/loading")}),
        // Today's hours.
        json!({"id": "main", "component": "Stack", "direction": "vertical", "gap": "xs", "align": "center", "visible": bound("/main"),
               "children": ["today", "hours", "steps", "left", "unsaved", "saving", "saved", "failed", "save", "saveOff"]}),
        json!({"id": "today", "component": "Text", "text": "Stunden heute", "variant": "caption", "visible": bound("/todayLabel")}),
        json!({"id": "hours", "component": "Heading", "text": bound("/hours"), "level": "h2"}),
        json!({"id": "steps", "component": "Stack", "direction": "horizontal", "gap": "sm", "align": "center", "children": ["minus", "plus"]}),
        json!({"id": "minus", "component": "Button", "label": "−0,25 h", "variant": "secondary", "size": "sm", "disabled": bound("/noMinus"), "on": press("minus")}),
        json!({"id": "plus", "component": "Button", "label": "+0,25 h", "variant": "secondary", "size": "sm", "disabled": bound("/noPlus"), "on": press("plus")}),
        json!({"id": "left", "component": "Stack", "direction": "horizontal", "gap": "xs", "align": "center", "children": ["leftLabel", "leftValue", "leftNegative"]}),
        json!({"id": "leftLabel", "component": "Text", "text": "Stunden verbleibend", "variant": "caption"}),
        json!({"id": "leftValue", "component": "Text", "text": bound("/remaining"), "variant": "label", "visible": bound("/positive")}),
        json!({"id": "leftNegative", "component": "Text", "text": bound("/remaining"), "variant": "label", "tone": "danger", "visible": bound("/negative")}),
        json!({"id": "unsaved", "component": "Text", "text": "Nicht gespeichert", "variant": "caption", "tone": "warning", "visible": bound("/unsaved")}),
        json!({"id": "saving", "component": "Text", "text": "Wird gespeichert…", "variant": "caption", "visible": bound("/saving")}),
        json!({"id": "saved", "component": "Text", "text": "Gespeichert", "variant": "caption", "tone": "success", "visible": bound("/saved")}),
        json!({"id": "failed", "component": "Text", "text": "Speichern fehlgeschlagen", "variant": "caption", "tone": "danger", "visible": bound("/failed")}),
        // Amber like the orange key, which does the same; grey while off.
        json!({"id": "save", "component": "Button", "label": "Heute eintragen", "variant": "default", "size": "sm", "visible": bound("/canSave"), "on": press("save"),
               "style": {"backgroundColor": KEY_AMBER, "color": INK}}),
        json!({"id": "saveOff", "component": "Button", "label": "Heute eintragen", "variant": "secondary", "size": "sm", "disabled": true, "visible": bound("/noSave")}),
        // Back with unsaved hours.
        json!({"id": "confirm", "component": "Stack", "direction": "vertical", "gap": "sm", "align": "center", "visible": bound("/confirm"),
               "children": ["confirmText", "keep", "discard"]}),
        json!({"id": "confirmText", "component": "Text", "text": "Änderungen verwerfen?", "variant": "title", "align": "center"}),
        json!({"id": "keep", "component": "Button", "label": "Weiter bearbeiten", "variant": "secondary", "on": press("keep")}),
        json!({"id": "discard", "component": "Button", "label": "Verwerfen", "variant": "destructive", "on": press("discard")}),
        // Exponential can't be reached from the computer.
        json!({"id": "offline", "component": "Stack", "direction": "vertical", "gap": "sm", "align": "center", "visible": bound("/offline"),
               "children": ["offlineText", "offlineLine", "retry"]}),
        json!({"id": "offlineText", "component": "Text", "text": "Nicht verbunden", "variant": "title", "align": "center"}),
        json!({"id": "offlineLine", "component": "Text", "text": "Öffne ARC auf deinem Computer.", "variant": "muted", "align": "center"}),
        json!({"id": "retry", "component": "Button", "label": "Erneut versuchen", "variant": "secondary", "on": press("retry")}),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_read_in_german() {
        assert_eq!(hours_text(7.5), "7,50");
        assert_eq!(hours_text(0.25), "0,25");
        assert_eq!(hours_text(-1.25), "-1,25");
        assert_eq!(hours_text(0.0), "0,00");
    }

    #[test]
    fn a_save_is_offered_only_for_a_change_and_never_twice() {
        let mut s = HoursScreen::new("hours", "Time tracker");
        assert_eq!(s.tap("plus"), None);
        s.loaded(7.5, 10.0);
        assert_eq!(s.tap("save"), None, "no change");
        s.tap("plus");
        assert!(s.data()["unsaved"].as_bool().unwrap());
        let Some(Do::Save { hours, write_id }) = s.tap("save") else { panic!() };
        assert_eq!(hours, 7.75);
        assert_eq!(s.tap("save"), None, "one at a time");
        assert_eq!(s.tap("plus"), None, "no edits while saving");
        // The answer is lost; the stored hours are read again first.
        assert_eq!(s.lost(), Do::Load);
        assert_eq!(s.tap("save"), None);
        s.loaded(7.5, 10.0);
        assert_eq!(s.phase(), Phase::Failed);
        assert_eq!(s.hours(), 7.75, "the edit stays");
        // Another try of the same edit keeps its id: it lands once.
        assert_eq!(s.tap("save"), Some(Do::Save { hours: 7.75, write_id: write_id.clone() }));
        s.lost();
        s.loaded(7.75, 9.75);
        assert_eq!(s.phase(), Phase::Saved);
        assert!(s.data()["saved"].as_bool().unwrap());
    }

    #[test]
    fn zero_and_the_bounds_are_kept() {
        let mut s = HoursScreen::new("hours", "Time tracker");
        s.loaded(0.25, 0.0);
        s.tap("minus");
        assert_eq!(s.hours(), 0.0);
        s.tap("minus");
        assert_eq!(s.hours(), 0.0);
        assert_eq!(s.tap("save"), None, "0 hours is no save");
        s.loaded(24.0, 0.0);
        assert_eq!(s.hours(), 0.0, "an edit isn't overwritten");
    }

    #[test]
    fn back_asks_before_unsaved_hours_go() {
        let mut s = HoursScreen::new("hours", "Time tracker");
        s.loaded(2.0, 1.0);
        assert_eq!(s.back(), Some(Do::Close));
        s.tap("plus");
        assert_eq!(s.back(), None);
        assert_eq!(s.phase(), Phase::Confirm);
        assert_eq!(s.tap("keep"), None);
        assert_eq!(s.hours(), 2.25);
        s.back();
        assert_eq!(s.tap("discard"), Some(Do::Close));
        assert_eq!(s.hours(), 2.0);
    }

    #[test]
    fn offline_offers_a_retry() {
        let mut s = HoursScreen::new("hours", "Time tracker");
        s.offline();
        assert_eq!(s.tap("plus"), None);
        assert_eq!(s.tap("retry"), Some(Do::Load));
        assert_eq!(s.phase(), Phase::Loading);
    }

    #[test]
    fn after_the_first_screen_only_changes_go_out() {
        let mut s = HoursScreen::new("hours", "Time tracker");
        let first = s.messages();
        assert_eq!(first.len(), 1);
        assert!(first[0].get("createSurface").is_some());
        s.loaded(1.0, 3.0);
        let next = s.messages();
        assert!(next.iter().all(|m| m.get("updateDataModel").is_some()));
        assert!(next.iter().any(|m| m["updateDataModel"]["path"] == "/hours"));
        assert!(s.messages().is_empty());
    }
}
