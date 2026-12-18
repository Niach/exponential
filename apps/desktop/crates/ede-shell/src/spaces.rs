//! #EXP-2024 (6b): the live view of the agent spaces on this machine, the
//! shell's side: what the compositor lists, the titles the accounts hold,
//! the pictures the capture loop takes, the ONE pinned view (by session)
//! and what the capture loop photographs. `/spaces` feeds the taskbar's
//! Agent spaces button (shown while `count` is above 0) and its hosted
//! Popover list; `/spaceView` the pinned view (`space-view.json`). The rows
//! and the view's box are the `uicore-model` folds (`fixtures/spaces.json`).
//!
//! View only: nothing here acts inside a space; the list's Close ends a
//! space (`DestroySpace`), never its session.

use std::collections::HashMap;

use ede_protocol::SpaceInfo;
use serde_json::{json, Value};
use uicore_model::spaces::{cu_tray, space_rows, space_view, Display, Extent, SpaceControl, SpaceInput, SpaceRow, SpaceSession, SpaceView, ReadInput, ScreenInput, StoppedInput, Tray, TrayInput, TraySession};

use crate::captures::{Plan, Shot};

/// The taskbar's hosted Popover that lists the spaces (`taskbar.json`).
pub const LIST: &str = "agent_spaces";
/// The pinned view's on-demand layer document.
pub const VIEW: &str = "space-view";
/// A list thumbnail's box in logical px (the Row's leading picture).
pub const THUMB: (u32, u32) = (96, 60);
/// #EDE-266: the computer-use tray's popup document (taskbar `cu_tray`).
pub const TRAY: &str = "cu-tray";
/// The tray's live tile in logical px (cu-tray.express `tile`).
pub const TILE: (u32, u32) = (446, 250);

/// The pinned view: its session (the pin follows a session whose space is
/// made anew) and its size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    pub session: String,
    pub large: bool,
    /// #EDE-353: the view fills the first display (an overlay layer on all
    /// four edges); leaving it returns it to its corner at `large`.
    pub fullscreen: bool,
    /// A capture found its space gone: the next list says whether the
    /// session has another one (followed) or none (Space closed).
    pub checking: bool,
    /// #EDE-310: its session's space ended and none followed: the view
    /// stays as "Space closed" until the person closes it (or the session
    /// gets a space again, which it follows).
    pub closed: bool,
}

/// #EDE-310: what the pinned view shows (`/spaceView/state`): `starting`
/// until the space's first picture, `live` with one (or Image's fallback
/// after 5 s of failed captures), `closed` once its space ended.
pub fn view_state(has_space: bool, closed: bool, pictured: bool) -> &'static str {
    match (has_space && !closed, pictured) {
        (false, _) => "closed",
        (true, false) => "starting",
        (true, true) => "live",
    }
}

/// What the shell knows of the spaces.
#[derive(Debug, Default)]
pub struct Spaces {
    /// The compositor's spaces (the capture loop's ListSpaces).
    pub list: Vec<SpaceInfo>,
    /// The spaces' sessions as the shell's accounts hold them (titles).
    pub sessions: Vec<SpaceSession>,
    /// Each space's latest picture: the list's thumbnail (`false`) and the
    /// view's (`true`); "" = Image's fallback (captures failed for 5 s).
    pub pictures: HashMap<(String, bool), String>,
    pub pinned: Option<Pinned>,
    /// The view's layer size as last opened or resized.
    pub shown_size: Option<(u32, u32)>,
    /// #EDE-352: the view's window as the compositor lists it: its size
    /// (logical px, without the frame) and whether it is full screen.
    pub window: Option<((u32, u32), bool)>,
    /// `EDE_SHELL_DEMO_SPACES` (the goldens): sample spaces nothing lists or captures.
    pub demo: bool,
    /// #EDE-266: the space the person picked in the tray's popup.
    pub selected: Option<String>,
    /// A control the shell asked for and the next list has not shown yet.
    pub asked: HashMap<String, SpaceControl>,
    /// The demo's controls (nothing lists them).
    pub demo_controls: HashMap<String, SpaceControl>,
    /// What the compositor was last told per space (the control and, for
    /// the person, the view's picture rect).
    pub sent: HashMap<String, (SpaceControl, Option<ede_protocol::SpaceViewRect>)>,
    /// #EDE-340: the stopped chats' roots (the grants service's holds; a
    /// space's Stop holds its chat too), oldest first.
    pub stopped: Vec<String>,
    /// #EDE-340: the chats' runs in force, as the compositor last said them.
    pub screens: Vec<ScreenInput>,
    /// #EDE-340: the chats that read without a run, as the compositor last
    /// said them.
    pub reads: Vec<ReadInput>,
}

/// #EDE-340: one stopped row's place for the compositor's "Allow again"
/// (popup-local, rounded): only where it is drawn whole inside its OWN row
/// (the same session's) and inside the group's scroll area, else none.
pub fn allow_again_place(session: ede_protocol::SessionId, slot: gpui::Bounds<gpui::Pixels>, row: Option<gpui::Bounds<gpui::Pixels>>, clip: Option<gpui::Bounds<gpui::Pixels>>) -> Option<ede_protocol::AllowAgainPlace> {
    let within = |outer: gpui::Bounds<gpui::Pixels>| outer.origin.x <= slot.origin.x && outer.origin.y <= slot.origin.y && slot.origin.x + slot.size.width <= outer.origin.x + outer.size.width && slot.origin.y + slot.size.height <= outer.origin.y + outer.size.height;
    if !row.is_some_and(within) || !clip.is_some_and(within) {
        return None;
    }
    let n = |p: gpui::Pixels| f32::from(p).round() as i32;
    Some(ede_protocol::AllowAgainPlace { session, x: n(slot.origin.x), y: n(slot.origin.y), width: n(slot.size.width), height: n(slot.size.height) })
}

fn permission_key(p: ede_protocol::Permission) -> String {
    serde_json::to_value(p).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}

/// #EDE-340: the compositor's rows as the tray's fold reads them: by root,
/// a read's time as the taskbar's clock writes it. The titles are the
/// roots', read when the tray folds ([`Spaces::tray`]); the compositor
/// names none.
pub fn screen_inputs(rows: &ede_protocol::ScreenRows) -> (Vec<ScreenInput>, Vec<ReadInput>, Vec<String>) {
    let runs = rows.runs.iter().map(|s| ScreenInput { session: s.session.to_string(), title: None, permission: permission_key(s.permission) }).collect();
    let reads = rows.reads.iter().map(|r| ReadInput { session: r.session.to_string(), title: None, permission: permission_key(r.permission), at: uicore_data::clock::time_at(r.at.div_euclid(1000)) }).collect();
    (runs, reads, rows.stopped.iter().map(ToString::to_string).collect())
}

/// The compositor's word for who drives a space, as the fold reads it.
pub fn control_of(control: ede_protocol::SpaceControl) -> SpaceControl {
    match control {
        ede_protocol::SpaceControl::Agent => SpaceControl::Agent,
        ede_protocol::SpaceControl::Paused => SpaceControl::Paused,
        ede_protocol::SpaceControl::Person => SpaceControl::Person,
    }
}

/// What the tray asks the compositor (the fold's word back to the wire's).
pub fn wire_control(control: SpaceControl) -> ede_protocol::SpaceControl {
    match control {
        SpaceControl::Agent => ede_protocol::SpaceControl::Agent,
        SpaceControl::Paused => ede_protocol::SpaceControl::Paused,
        SpaceControl::Person => ede_protocol::SpaceControl::Person,
    }
}

/// A press in the computer-use tray (`ede_cu {action, space?}`, spaces.json
/// `tray`: the action values).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayPress {
    Select(String),
    Watch,
    Unwatch,
    Control(SpaceControl),
    Stop,
    /// #EDE-310: a list row's Close: ends the space (never its session,
    /// nor parks its computer use).
    Close(String),
    /// #EDE-340: a screen permission's Stop: this session's ends at once.
    TakeBack(String),
}

pub fn tray_press(args: &Value) -> Option<(TrayPress, Option<String>)> {
    let text = |key: &str| args.get(key).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(String::from);
    let space = text("space");
    let press = match text("action")?.as_str() {
        "select" => TrayPress::Select(space.clone()?),
        "watch" => TrayPress::Watch,
        "unwatch" => TrayPress::Unwatch,
        "pause" => TrayPress::Control(SpaceControl::Paused),
        "resume" | "handBack" => TrayPress::Control(SpaceControl::Agent),
        "takeOver" => TrayPress::Control(SpaceControl::Person),
        "stop" => TrayPress::Stop,
        "close" => TrayPress::Close(space.clone()?),
        // The popup's button names the session; the applet menu's item
        // carries it in its value. #EDE-340: there is no Allow: only the
        // compositor's own element allows a stopped chat again.
        "takeBack" => TrayPress::TakeBack(text("session")?),
        other => match other.split_once(':').map(|(action, session)| (action, session.trim())).filter(|(_, s)| !s.is_empty()) {
            Some(("takeBack", session)) => TrayPress::TakeBack(session.to_string()),
            _ => return None,
        },
    };
    Some((press, space))
}

/// Why a space's picture cannot be seen now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pause {
    /// The screen is locked: no capture at all (the windows' neither).
    pub locked: bool,
    /// A fullscreen window over the first display: the compositor draws
    /// no top layer and none of their popups, so neither the view nor the
    /// list shows.
    pub fullscreen: bool,
    /// The chat or Settings opened after the view, over it (a later top
    /// layer is drawn above an earlier one). The list, a popup of the
    /// taskbar, is drawn above every top layer: never covered by them.
    pub view_covered: bool,
}

impl Spaces {
    fn inputs(&self) -> Vec<SpaceInput> {
        self.list.iter().map(|s| SpaceInput { id: s.id.to_string(), session: s.session_id.to_string() }).collect()
    }

    /// The list's rows (the fold).
    pub fn rows(&self) -> Vec<SpaceRow> {
        space_rows(&self.inputs(), &self.sessions)
    }

    /// Who drives each space: the compositor's list, the shell's asks over it.
    pub fn controls(&self) -> HashMap<String, SpaceControl> {
        let mut controls: HashMap<String, SpaceControl> = self.list.iter().map(|s| (s.id.to_string(), control_of(s.control))).collect();
        controls.extend(self.demo_controls.iter().map(|(k, v)| (k.clone(), *v)));
        controls.extend(self.asked.iter().map(|(k, v)| (k.clone(), *v)));
        controls
    }

    /// #EDE-266: the tray's fold over the holder's `sessions` feed.
    pub fn tray(&self, sessions: &[TraySession]) -> Tray {
        let watching = self.pinned.as_ref().map(|p| p.session.clone());
        cu_tray(&TrayInput { rows: self.rows(), selected: self.selected.clone(), controls: self.controls(), sessions: sessions.to_vec(), watching, screens: self.titled(&self.screens), reads: self.titled(&self.reads), stopped: self.stopped.iter().map(|s| StoppedInput { session: s.clone(), title: self.title_of(s) }).collect() })
    }

    /// #EDE-340: a root's title as the tray names its chat (its accounts'
    /// session rows; none known = the fold's `chatUntitled`).
    fn title_of(&self, session: &str) -> Option<String> {
        self.sessions.iter().find(|s| s.id == session).and_then(|s| s.title.clone())
    }

    /// The rows with their roots' titles (a title the demo set stays).
    fn titled<T: Clone + HasTitle>(&self, rows: &[T]) -> Vec<T> {
        rows.iter().map(|r| r.with_title(|session| self.title_of(session))).collect()
    }

    /// The tray's selected space.
    pub fn tray_space(&self) -> Option<&SpaceInfo> {
        let rows = self.rows();
        let id = rows.iter().find(|r| Some(&r.id) == self.selected.as_ref()).or(rows.first())?.id.clone();
        self.list.iter().find(|s| s.id.as_str() == id)
    }

    /// Whether the tile takes the view's capture slot: the pinned view is
    /// shut or shows the same space.
    fn tile_is_view(&self, view_open: bool) -> bool {
        let (Some(tile), pinned) = (self.tray_space(), self.pinned_space()) else { return false };
        !view_open || pinned.is_some_and(|p| p.id == tile.id)
    }

    /// `/cuTray`: the fold, plus the tile's picture.
    pub fn tray_feed(&self, sessions: &[TraySession], view_open: bool) -> Value {
        let tray = self.tray(sessions);
        let mut value = serde_json::to_value(&tray).unwrap_or(Value::Null);
        let shot = self.tray_space().and_then(|s| self.pictures.get(&(s.id.to_string(), self.tile_is_view(view_open))));
        value["picture"] = json!(shot.cloned().unwrap_or_default());
        // #EDE-310: Starting… until the tile's first picture.
        value["tileState"] = json!(if shot.is_some() { "live" } else { "starting" });
        value["open"] = json!(false);
        value
    }

    /// The pixels of the tile for a space `w`×`h` at `scale`: the tile's
    /// box, the space's aspect inside it.
    pub fn tile_pixels(space: &SpaceInfo, scale: f64) -> (u32, u32) {
        let (w, h) = (space.width.max(1) as f64, space.height.max(1) as f64);
        let fit = (TILE.0 as f64 / w).min(TILE.1 as f64 / h);
        let device = |v: f64| ((v * fit * scale).round() as u32).max(1);
        (device(w).min(space.width.max(1) as u32), device(h).min(space.height.max(1) as u32))
    }

    /// The session ids whose rows the titles need: the spaces' sessions.
    pub fn wanted_sessions(&self) -> Vec<String> {
        self.list.iter().map(|s| s.session_id.to_string()).chain(self.stopped.iter().cloned()).chain(self.screens.iter().map(|s| s.session.clone())).chain(self.reads.iter().map(|r| r.session.clone())).collect()
    }

    /// `/spaces`: the count (the button) and the rows with their pictures.
    pub fn feed(&self) -> Value {
        let rows: Vec<Value> = self
            .rows()
            .into_iter()
            .map(|row| {
                let picture = self.pictures.get(&(row.id.clone(), false)).cloned().unwrap_or_default();
                json!({"id": row.id, "session": row.session, "title": row.title, "subtitle": row.subtitle, "picture": picture})
            })
            .collect();
        json!({"count": self.list.len(), "rows": rows})
    }

    /// The pinned session's space (its lowest number when it has two).
    pub fn pinned_space(&self) -> Option<&SpaceInfo> {
        let pinned = self.pinned.as_ref()?;
        let rows = self.rows();
        let id = rows.iter().find(|r| r.session == pinned.session)?.id.clone();
        self.list.iter().find(|s| s.id.as_str() == id)
    }

    /// #EDE-353: the pinned view fills the display (Escape and its button leave).
    pub fn fullscreen(&self) -> bool {
        self.pinned.as_ref().is_some_and(|p| p.fullscreen)
    }

    /// #EDE-352: the size the view's window opens at: the corner's box
    /// (spaces.json), from where the person moves and resizes it.
    pub fn opening_size(&self, display: Display) -> Option<(u32, u32)> {
        let pinned = self.pinned.as_ref()?;
        let space = self.pinned_space()?;
        let size = Extent { width: space.width.max(0) as u32, height: space.height.max(0) as u32 };
        let view = space_view(size, display, pinned.large, false);
        Some((view.width, view.height))
    }

    /// #EDE-352: the compositor's word on the view's window (`None` = not
    /// listed): its size and its full screen, whoever set it (the button,
    /// Escape, a key binding). `true` = the box, its picture or the full
    /// screen moved.
    pub fn window_seen(&mut self, window: Option<((u32, u32), bool)>) -> bool {
        let moved = self.window != window;
        self.window = window;
        if let (Some((_, fullscreen)), Some(p)) = (window, self.pinned.as_mut()) {
            p.fullscreen = fullscreen;
        }
        moved
    }

    /// The pinned view's box on `display` (`None` = nothing pinned, or its
    /// session has no space now).
    pub fn view(&self, display: Display) -> Option<(&SpaceInfo, SpaceView)> {
        let pinned = self.pinned.as_ref()?;
        let space = self.pinned_space()?;
        let size = Extent { width: space.width.max(0) as u32, height: space.height.max(0) as u32 };
        // #EDE-352: the window the person moved, resized or made full screen:
        // its box is theirs, the picture all of it under the header
        // (spaces.json FULL SCREEN's rule on the window's box).
        if let Some(((width, height), _)) = self.window.filter(|((w, h), _)| *w > 0 && *h > 0) {
            let fit = space_view(size, Display { width, height, scale: display.scale }, false, true);
            let corner = space_view(size, display, pinned.large, false);
            return Some((space, SpaceView { large: corner.large, can_grow: corner.can_grow, fullscreen: pinned.fullscreen, ..fit }));
        }
        Some((space, space_view(size, display, pinned.large, pinned.fullscreen)))
    }

    /// Whether the view's layer should be open: pinned, and its session has
    /// a space (or the loop is checking a gone one, or it shows Space
    /// closed).
    pub fn view_wanted(&self) -> bool {
        self.pinned.as_ref().is_some_and(|p| p.checking || p.closed || self.pinned_space().is_some())
    }

    /// `/spaceView`: the pinned view's title, picture and box.
    pub fn view_feed(&self, display: Display) -> Value {
        let Some(pinned) = self.pinned.as_ref() else { return json!({"open": false}) };
        let view = self.view(display).filter(|_| !pinned.closed);
        let Some((space, view)) = view else {
            // Its space ended (or a capture found it gone): Space closed,
            // under the session's title as last known.
            let title = self.sessions.iter().find(|s| s.id == pinned.session).and_then(|s| s.title.clone()).unwrap_or_default();
            return json!({"open": self.view_wanted(), "session": pinned.session, "title": title, "picture": "", "state": view_state(false, true, false)});
        };
        let row = self.rows().into_iter().find(|r| r.id == space.id.as_str());
        let shot = self.pictures.get(&(space.id.to_string(), true));
        let picture = shot.cloned().unwrap_or_default();
        json!({
            "open": true,
            "state": view_state(true, false, shot.is_some()),
            "session": pinned.session,
            "space": space.id.as_str(),
            "title": row.as_ref().map(|r| r.title.clone()).unwrap_or_default(),
            "subtitle": row.and_then(|r| r.subtitle),
            "picture": picture,
            "large": view.large,
            "canGrow": view.can_grow,
            "fullscreen": view.fullscreen,
            "size": {"width": view.width, "height": view.height},
            "pictureSize": view.picture,
        })
    }

    /// The compositor's new list: the pictures of spaces that went go, the
    /// pin follows its session's (new) space or ends with it.
    pub fn listed(&mut self, list: Vec<SpaceInfo>) {
        if self.demo {
            return;
        }
        self.list = list;
        let shown: HashMap<String, SpaceControl> = self.list.iter().map(|s| (s.id.to_string(), control_of(s.control))).collect();
        self.asked.retain(|space, control| shown.get(space).is_some_and(|c| c != control));
        let ids: Vec<String> = self.list.iter().map(|s| s.id.to_string()).collect();
        self.pictures.retain(|(space, _), _| ids.contains(space));
        self.sent.retain(|space, _| ids.contains(space));
        if self.selected.as_ref().is_some_and(|s| !ids.contains(s)) {
            self.selected = None;
        }
        // #EDE-310: a pinned session left without a space shows Space
        // closed; one that has a space (again) is followed.
        let has_space = self.pinned_space().is_some();
        if let Some(p) = self.pinned.as_mut() {
            p.checking = false;
            p.closed = !has_space;
        }
    }

    /// A capture found `space` gone: it leaves the list at once; a pinned
    /// view on it waits for the next list.
    pub fn gone(&mut self, space: &str) {
        self.list.retain(|s| s.id.as_str() != space);
        self.pictures.retain(|(s, _), _| s != space);
        if self.pinned.is_some() && self.pinned_space().is_none() {
            if let Some(p) = self.pinned.as_mut() {
                p.checking = true;
            }
        }
    }

    /// #EDE-340: the compositor's permissions group (the demo keeps its own).
    pub fn held(&mut self, rows: &ede_protocol::ScreenRows) {
        if !self.demo {
            (self.screens, self.reads, self.stopped) = screen_inputs(rows);
        }
    }

    /// The status icon shows: a space, a stopped session or a screen permission.
    pub fn tray_shown(&self) -> bool {
        self.tray(&[]).shown
    }


    /// `ede_space {session | null, size?}`: pins a session's view (one at a
    /// time: another session replaces it), sets its size (`large`,
    /// `default`; #EDE-353 `fullscreen`, left by `default` for the corner
    /// it came from), or unpins.
    pub fn pin(&mut self, session: Option<&str>, size: Option<&str>) {
        self.pinned = match session {
            None => None,
            Some(s) => match self.pinned.take() {
                Some(p) if p.session == s => Some(match size {
                    Some("fullscreen") => Pinned { fullscreen: true, ..p },
                    Some("default") if p.fullscreen => Pinned { fullscreen: false, ..p },
                    Some(size) => Pinned { large: size == "large", fullscreen: false, ..p },
                    None => p,
                }),
                _ => Some(Pinned { session: s.to_string(), large: size == Some("large"), fullscreen: size == Some("fullscreen"), checking: false, closed: false }),
            },
        };
        if self.pinned.is_some() && !self.view_wanted() {
            self.pinned = None;
        }
    }

    /// A picture arrived (or the fallback, "").
    pub fn picture(&mut self, space: &str, view: bool, url: String) {
        if self.list.iter().any(|s| s.id.as_str() == space) {
            self.pictures.insert((space.to_string(), view), url);
        }
    }

    /// What the capture loop photographs of the spaces: the open list's
    /// thumbnails and the open view's space, at the display's scale;
    /// nothing while paused.
    /// #EDE-266: the open tray's tile takes the view's slot while the view
    /// is shut (at the tile's pixels), else a thumbnail at the tile's size.
    pub fn targets(&self, view_open: bool, list_open: bool, tray_open: bool, pause: Pause, display: Display) -> (Option<Shot>, Vec<Shot>) {
        if pause.locked || pause.fullscreen || self.demo {
            return (None, Vec::new());
        }
        let mut view = (view_open && !pause.view_covered).then(|| self.view(display)).flatten().map(|(space, view)| Shot { space: space.id.to_string(), pixels: (view.pixels.width, view.pixels.height) });
        let device = |v: u32| (v as f64 * display.scale).round() as u32;
        let mut thumbs: Vec<Shot> = if list_open { self.rows().into_iter().map(|r| Shot { space: r.id, pixels: (device(THUMB.0), device(THUMB.1)) }).collect() } else { Vec::new() };
        if let (true, Some(tile)) = (tray_open, self.tray_space()) {
            let shot = Shot { space: tile.id.to_string(), pixels: Self::tile_pixels(tile, display.scale) };
            if !view_open {
                view = Some(shot);
            } else if !self.tile_is_view(view_open) {
                thumbs.retain(|t| t.space != shot.space);
                thumbs.push(shot);
            }
        }
        (view, thumbs)
    }
}

/// `EDE_SHELL_DEMO_SPACES=list|view|fullscreen|starting|closed` (the goldens, with
/// `EDE_SHELL_DEMO`): three sample spaces (a chat's, a child's under its
/// chat, one no account holds) with drawn pictures; `view` pins the first,
/// `fullscreen` pins it full screen (#EDE-353), `starting` pins it before
/// its first picture, `closed` after its space ended (#EDE-310).
pub fn demo_mode() -> Option<String> {
    std::env::var("EDE_SHELL_DEMO_SPACES").ok().filter(|v| matches!(v.as_str(), "list" | "view" | "fullscreen" | "starting" | "closed"))
}

impl Spaces {
    pub fn demo(mode: &str) -> Self {
        let space = |id: &str, session: &str| SpaceInfo { id: ede_protocol::SpaceId::new(id).unwrap(), session_id: ede_protocol::SessionId::new(session).unwrap(), output: id.into(), width: 1280, height: 800, wayland_display: String::new(), control: Default::default() };
        let session = |id: &str, title: &str, parent: Option<&str>, root: &str| SpaceSession { id: id.into(), title: Some(title.into()), parent_id: parent.map(String::from), root_id: Some(root.into()) };
        let mut s = Spaces {
            list: vec![space("space-1", "demo-chat"), space("space-2", "demo-child"), space("space-4", "exponential-ctl-4242")],
            sessions: vec![
                session("demo-chat", "Fix the sign-in page", None, "demo-chat"),
                session("demo-root", "Release 1.4", None, "demo-root"),
                session("demo-child", "Check the store pictures", Some("demo-root"), "demo-root"),
                session("demo-stopped", "Fill the store listing", None, "demo-stopped"),
            ],
            // #EDE-340: a chat the person stopped, waiting for the compositor's Allow again.
            stopped: vec!["demo-stopped".into()],
            // #EDE-340: the Assistant's run may use the screen.
            screens: vec![ScreenInput { session: "demo-assistant".into(), title: Some("Your Assistant".into()), permission: "computerUse".into() }],
            demo: true,
            ..Default::default()
        };
        for (i, id) in ["space-1", "space-2", "space-4"].into_iter().enumerate() {
            s.pictures.insert((id.to_string(), false), demo_picture(THUMB.0, THUMB.1, i).unwrap_or_default());
        }
        // #EDE-266: the computer-use tray's live tile of the first space.
        let tile = Self::tile_pixels(&s.list[0], 1.0);
        s.pictures.insert(("space-1".to_string(), true), demo_picture(tile.0, tile.1, 0).unwrap_or_default());
        match mode {
            "view" => {
                s.pin(Some("demo-chat"), None);
                s.pictures.insert(("space-1".to_string(), true), demo_picture(640, 400, 0).unwrap_or_default());
            }
            "fullscreen" => {
                s.pin(Some("demo-chat"), Some("fullscreen"));
                s.pictures.insert(("space-1".to_string(), true), demo_picture(1280, 800, 0).unwrap_or_default());
            }
            // #EDE-310: no frame yet, then a space that ended.
            "starting" | "closed" => {
                s.pin(Some("demo-chat"), None);
                s.pictures.remove(&("space-1".to_string(), true));
                if let (true, Some(p)) = (mode == "closed", s.pinned.as_mut()) {
                    p.closed = true;
                }
            }
            _ => {}
        }
        s
    }
}

/// #EDE-266: the demo's steps of its first space's session (the holder's
/// `sessions` feed shape), for the computer-use tray's golden.
pub fn demo_tray_sessions() -> Vec<TraySession> {
    let line = |title: &str, status: &str| uicore_model::spaces::TraceLine { title: title.into(), icon: "trace-tool".into(), status: status.into() };
    vec![TraySession {
        id: "demo-chat".into(),
        stop: vec!["demo-chat".into()],
        trace: vec![line("Opened Firefox in the agent space", "done"), line("Signed in with the saved passkey", "done"), line("Typing the new password twice", "running")],
    }]
}

/// A drawn sample of a space's screen: its background, a window with a
/// title bar and lines of text, in one of three tones.
fn demo_picture(w: u32, h: u32, tone: usize) -> Option<String> {
    let ground = [[30u8, 41, 59], [39, 39, 42], [20, 48, 46]][tone % 3];
    let accent = [[59u8, 130, 246], [234, 179, 8], [16, 185, 129]][tone % 3];
    let (wx0, wy0, wx1, wy1) = (w / 8, h / 8, w * 7 / 8, h * 7 / 8);
    let bar = wy0 + (h / 14).max(2);
    let (step, thick) = ((h / 10).max(3), (h / 40).max(1));
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let inside = x >= wx0 && x < wx1 && y >= wy0 && y < wy1;
            // Lines of text, each its own length.
            let row = y.saturating_sub(bar + step / 2);
            let end = wx1 - (wx1 - wx0) * [10u32, 30, 18, 42, 24, 36][(row / step) as usize % 6] / 100;
            let line = inside && y > bar + step / 2 && row % step < thick && x > wx0 + w / 20 && x < end;
            let px = match (inside, y < bar, line) {
                (false, _, _) => ground,
                (true, true, _) => accent,
                (true, false, true) => [113, 113, 122],
                (true, false, false) => [244, 244, 245],
            };
            rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
        }
    }
    crate::thumbs::rgba_data_url(w, h, &rgba)
}

/// THE capture loop's plan: the windows (the switcher, the previews, Expo)
/// unless the screen is locked, and the spaces' targets.
pub fn plan(windows: Vec<String>, spaces: &Spaces, view_open: bool, list_open: bool, tray_open: bool, pause: Pause, display: Display) -> Plan {
    let (view, thumbs) = spaces.targets(view_open, list_open, tray_open, pause, display);
    Plan { windows: if pause.locked { Vec::new() } else { windows }, view, thumbs }
}

/// A fullscreen person window, not minimised, on the active workspace,
/// over the first display (`output` = its x, y, width, height): the view
/// on that display is not drawn (the compositor draws no top layer over a
/// fullscreen window), so it is not captured.
pub fn fullscreen_over(windows: &[ede_protocol::WindowInfo], active: usize, output: Option<(i32, i32, i32, i32)>) -> bool {
    // #EDE-352: the view's own window full screen is the view, not over it.
    windows.iter().filter(|w| w.fullscreen && !w.minimized && w.workspace == active && w.is_persons() && w.app_id.as_deref() != Some(ede_protocol::SPACE_VIEW_APP_ID)).any(|w| match output {
        Some((x, y, width, height)) => w.x < x + width && x < w.x + w.width && w.y < y + height && y < w.y + w.height,
        None => true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ede_protocol::{SessionId, SpaceId, WindowId, WindowInfo};

    fn space(id: &str, session: &str) -> SpaceInfo {
        SpaceInfo { id: SpaceId::new(id).unwrap(), session_id: SessionId::new(session).unwrap(), output: id.into(), width: 1280, height: 800, wayland_display: format!("/run/user/1000/{id}"), control: Default::default() }
    }

    const DISPLAY: Display = Display { width: 1920, height: 1080, scale: 1.0 };

    fn spaces() -> Spaces {
        let mut s = Spaces { list: vec![space("space-1", "s1"), space("space-2", "s2")], ..Default::default() };
        s.sessions = vec![SpaceSession { id: "s1".into(), title: Some("Fix the login page".into()), parent_id: None, root_id: Some("s1".into()) }];
        s
    }

    /// #EDE-340: the permissions group with no space: the icon shows; a
    /// chat's run, a reader and a stopped chat are rows by their roots,
    /// named by their titles once known ("A session" before), a read at
    /// its minute; the menu has a Stop per chat using the screen and no
    /// Allow; the rows go with the compositor's word.
    #[test]
    fn the_permissions_group_is_the_compositors_rows_named_by_their_roots() {
        let id = |s: &str| SessionId::new(s).unwrap();
        let mut s = Spaces::default();
        assert!(!s.tray_shown());
        // 59 s into a minute: that minute, not the next.
        let at = 1_781_620_379_000;
        s.held(&ede_protocol::ScreenRows {
            runs: vec![ede_protocol::ScreenRunInfo { session: id("talk"), permission: ede_protocol::Permission::ComputerUse, spoken: false }],
            reads: vec![ede_protocol::ScreenReadInfo { session: id("notes"), permission: ede_protocol::Permission::ScreenMemoryRead, at }],
            stopped: vec![id("root")],
        });
        s.sessions = vec![SpaceSession { id: "root".into(), title: Some(" Release round ".into()), parent_id: None, root_id: Some("root".into()) }];
        let tray = s.tray(&[]);
        assert!(s.tray_shown() && tray.count == 0 && tray.selected.is_none());
        let minute = uicore_data::clock::time_at(at / 1000 - 59);
        let rows: Vec<(String, String)> = tray.screens.iter().map(|r| (r.title.clone(), r.subtitle.clone())).collect();
        assert_eq!(rows, [("A session".to_string(), "Screen allowed".to_string()), ("A session".to_string(), format!("Read Screen memory at {minute}"))]);
        assert_eq!(tray.stopped.iter().map(|r| (r.title.as_str(), r.subtitle.as_str())).collect::<Vec<_>>(), [("Release round", "Stopped")]);
        assert_eq!(tray.menu.iter().map(|m| m["value"].as_str().unwrap_or_default()).collect::<Vec<_>>(), ["takeBack:talk", "takeBack:notes"]);
        assert!(tray.scope.is_some());
        for wanted in ["talk", "notes", "root"] {
            assert!(s.wanted_sessions().contains(&wanted.to_string()), "{wanted}'s title is read");
        }
        s.held(&Default::default());
        assert!(!s.tray_shown() && s.tray(&[]).screens.is_empty(), "gone with the compositor's word");
    }

    /// #EDE-340 (the VM rows): the tray popup stays open while the
    /// compositor's rows change (`screen_runs.changed` makes the shell read
    /// them again, `captures`; each answer feeds `/cuTray` anew, `main.rs`
    /// `Out::Screens`): a second chat's run gets its row in the open
    /// document, and its Stop turns that row stopped with its button
    /// place. That place is new, so the compositor makes it stand anew
    /// (the half second starts again for it), as it should.
    #[test]
    fn the_open_popup_follows_the_rows() {
        use eui_core::measure::FixedMeasure;
        let id = |s: &str| SessionId::new(s).unwrap();
        let run = |s: &str| ede_protocol::ScreenRunInfo { session: id(s), permission: ede_protocol::Permission::ComputerUse, spoken: false };
        let source = ede_ui::compile_document("cu-tray", include_str!("../../../../ede/ui/cu-tray.express")).expect("cu-tray compiles");
        let document = ede_ui::validate_document("cu-tray", &source).expect("cu-tray validates");
        let mut popup = document.surface(eui_core::themes::builtin_theme("exponential").expect("theme"));
        let mut m = FixedMeasure { sizes: Default::default(), wrap: true };
        let mut s = Spaces::default();
        let mut show = |s: &Spaces, popup: &mut eui_core::surface::Surface| {
            popup.set_data("/cuTray", Some(s.tray_feed(&[], false))).unwrap();
            popup.layout(&mut m);
        };
        let drawn = |popup: &eui_core::surface::Surface, node: &str| popup.index_of(node).and_then(|i| popup.layout_node(i)).is_some();
        s.held(&ede_protocol::ScreenRows { runs: vec![run("chat-a")], ..Default::default() });
        show(&s, &mut popup);
        assert!(drawn(&popup, "screen_row.chat-a") && !drawn(&popup, "screen_row.chat-b"));
        // A second chat registers while the popup is open.
        s.held(&ede_protocol::ScreenRows { runs: vec![run("chat-a"), run("chat-b")], ..Default::default() });
        show(&s, &mut popup);
        assert!(drawn(&popup, "screen_row.chat-a") && drawn(&popup, "screen_row.chat-b"), "its row appears in the open popup");
        // A Stop elsewhere (Escape, the agent space's Stop): the row turns stopped.
        s.held(&ede_protocol::ScreenRows { runs: vec![run("chat-a")], stopped: vec![id("chat-b")], ..Default::default() });
        show(&s, &mut popup);
        assert!(drawn(&popup, "screen_row.chat-a") && !drawn(&popup, "screen_row.chat-b"));
        assert!(drawn(&popup, "stopped_row.chat-b") && drawn(&popup, "stopped_allow.chat-b"), "stopped, with its button place");
    }

    /// #EDE-340: a stopped row's button place is sent only inside that
    /// row and the group's scroll area.
    #[test]
    fn the_allow_again_place_lies_in_its_own_row() {
        let b = |x: f32, y: f32, w: f32, h: f32| gpui::Bounds { origin: gpui::point(gpui::px(x), gpui::px(y)), size: gpui::size(gpui::px(w), gpui::px(h)) };
        let (slot, row, clip) = (b(300.0, 100.0, 132.0, 32.0), b(16.0, 92.0, 448.0, 48.0), b(16.0, 40.0, 448.0, 200.0));
        let place = allow_again_place(SessionId::new("a").unwrap(), slot, Some(row), Some(clip)).expect("in its row");
        assert_eq!((place.x, place.y, place.width, place.height), (300, 100, 132, 32));
        assert!(allow_again_place(SessionId::new("a").unwrap(), slot, Some(b(16.0, 150.0, 448.0, 48.0)), Some(clip)).is_none(), "another row's place");
        assert!(allow_again_place(SessionId::new("a").unwrap(), slot, None, Some(clip)).is_none(), "no row of its own drawn");
        assert!(allow_again_place(SessionId::new("a").unwrap(), slot, Some(row), Some(b(16.0, 40.0, 448.0, 70.0))).is_none(), "scrolled out of the group");
    }

    /// #EDE-340: a screen permission without any space shows the icon and
    /// its row: one per chat (its pinned root), named by the root's title
    /// once this machine reads it, "A session" until then.
    #[test]
    fn a_screen_permission_has_its_row_named_by_its_root() {
        let info = |session: &str, permission| ede_protocol::ScreenRunInfo { session: SessionId::new(session).unwrap(), permission, spoken: false };
        let mut s = Spaces::default();
        assert!(!s.tray_shown());
        s.held(&ede_protocol::ScreenRows { runs: vec![info("talk", ede_protocol::Permission::ComputerUse), info("talk", ede_protocol::Permission::VoiceScreenRead), info("s7", ede_protocol::Permission::ComputerUse)], ..Default::default() });
        s.sessions = vec![SpaceSession { id: "s7".into(), title: Some(" Fix the login page ".into()), parent_id: None, root_id: Some("s7".into()) }];
        let tray = s.tray(&[]);
        assert!(s.tray_shown() && tray.count == 0 && tray.selected.is_none());
        let rows: Vec<(&str, &str, &str)> = tray.screens.iter().map(|r| (r.session.as_str(), r.title.as_str(), r.subtitle.as_str())).collect();
        assert_eq!(rows, [("talk", "A session", "Screen allowed"), ("s7", "Fix the login page", "Screen allowed")], "one row per chat");
        assert!(s.wanted_sessions().contains(&"talk".to_string()), "its root's title is read");
        assert_eq!(tray.menu[0]["value"], "takeBack:talk");
        s.held(&Default::default());
        assert!(!s.tray_shown() && s.tray(&[]).screens.is_empty(), "gone with the permission");
    }

    fn open_everything() -> Spaces {
        let mut s = spaces();
        s.pin(Some("s1"), None);
        s
    }

    fn targets(s: &Spaces, list_open: bool, pause: Pause) -> (Option<String>, Vec<String>) {
        let (view, thumbs) = s.targets(true, list_open, false, pause, DISPLAY);
        (view.map(|v| v.space), thumbs.into_iter().map(|t| t.space).collect())
    }

    /// The feed: the count, the rows in order, a picture or "" (the fallback).
    #[test]
    fn the_feed_counts_the_spaces_and_carries_their_pictures() {
        let mut s = spaces();
        s.picture("space-2", false, "data:image/png;base64,AA".into());
        s.picture("space-9", false, "data:image/png;base64,BB".into());
        assert_eq!(
            s.feed(),
            json!({"count": 2, "rows": [
                {"id": "space-1", "session": "s1", "title": "Fix the login page", "subtitle": null, "picture": ""},
                {"id": "space-2", "session": "s2", "title": "Agent space 2", "subtitle": null, "picture": "data:image/png;base64,AA"}
            ]})
        );
        assert_eq!(Spaces::default().feed(), json!({"count": 0, "rows": []}), "no space: no button");
    }

    /// Section 8, 6b: every close path ends the space targets.
    #[test]
    fn every_close_path_ends_the_space_targets() {
        let s = open_everything();
        assert_eq!(targets(&s, true, Pause::default()), (Some("space-1".into()), vec!["space-1".into(), "space-2".into()]));
        // The list's Popover closed: its thumbnails stop, the view stays.
        assert_eq!(targets(&s, false, Pause::default()), (Some("space-1".into()), vec![]));
        // The view's close button.
        let mut closed = open_everything();
        closed.pin(None, None);
        assert_eq!(targets(&closed, false, Pause::default()), (None, vec![]));
        // The view's layer not open (the document missing, the layer gone).
        assert_eq!(s.targets(false, false, false, Pause::default(), DISPLAY), (None, vec![]));
        // Locked; under a fullscreen window.
        assert_eq!(targets(&s, true, Pause { locked: true, ..Pause::default() }), (None, vec![]));
        assert_eq!(targets(&s, true, Pause { fullscreen: true, ..Pause::default() }), (None, vec![]));
        // The chat or Settings opened over the view: the view stops, the
        // list (a popup above every top layer) does not.
        assert_eq!(targets(&s, true, Pause { view_covered: true, ..Pause::default() }), (None, vec!["space-1".into(), "space-2".into()]));
        // The pinned session's space ended (Close on its row, its session's end).
        let mut ended = open_everything();
        ended.listed(vec![space("space-2", "s2")]);
        assert!(ended.pinned.as_ref().is_some_and(|p| p.closed), "#EDE-310: Space closed until its Close");
        assert_eq!(targets(&ended, false, Pause::default()), (None, vec![]));
        ended.pin(None, None);
        assert!(!ended.view_wanted());
        // The last space ended: nothing to list.
        let mut none = open_everything();
        none.listed(vec![]);
        assert_eq!(targets(&none, true, Pause::default()), (None, vec![]));
        assert_eq!(none.feed()["count"], 0);
    }

    /// Closing the switcher, the previews and Expo empties the windows'
    /// targets and keeps a pinned view's; the lock empties both.
    #[test]
    fn closing_the_switcher_previews_and_expo_keeps_a_pinned_views_target() {
        let s = open_everything();
        let open = plan(vec!["w1".into(), "w2".into()], &s, true, false, false, Pause::default(), DISPLAY);
        assert_eq!(open.windows.len(), 2);
        let closed = plan(Vec::new(), &s, true, false, false, Pause::default(), DISPLAY);
        assert!(closed.windows.is_empty());
        assert_eq!(closed.view, open.view, "the pinned view goes on");
        assert!(closed.view.is_some());
        let locked = plan(vec!["w1".into()], &s, true, true, false, Pause { locked: true, ..Pause::default() }, DISPLAY);
        assert_eq!(locked, Plan::default(), "no capture between lock and unlock");
        let fullscreen = plan(vec!["w1".into()], &s, true, true, false, Pause { fullscreen: true, ..Pause::default() }, DISPLAY);
        assert_eq!((fullscreen.windows.len(), fullscreen.view, fullscreen.thumbs.len()), (1, None, 0), "under a fullscreen window: the spaces stop, Alt+Tab's windows not");
    }

    /// The pin is by session: a session whose space id changes is followed;
    /// a space that is gone (`not_found`) closes its view at the next list
    /// unless its session has another one.
    #[test]
    fn a_session_whose_space_id_changes_is_followed_and_not_found_closes_the_view() {
        let mut s = open_everything();
        s.listed(vec![space("space-2", "s2"), space("space-3", "s1")]);
        assert_eq!(s.pinned_space().map(|p| p.id.to_string()), Some("space-3".into()), "followed");
        assert_eq!(targets(&s, false, Pause::default()).0, Some("space-3".into()));
        s.gone("space-3");
        assert!(s.view_wanted(), "the view waits for the next list");
        assert_eq!(targets(&s, false, Pause::default()).0, None, "nothing to capture meanwhile");
        s.listed(vec![space("space-2", "s2"), space("space-4", "s1")]);
        assert_eq!(s.pinned_space().map(|p| p.id.to_string()), Some("space-4".into()), "made anew: followed");
        s.gone("space-4");
        s.listed(vec![space("space-2", "s2")]);
        assert!(s.pinned.as_ref().is_some_and(|p| p.closed), "gone for good: Space closed");
        assert!(s.view_wanted(), "the view stays until the person closes it");
        assert_eq!(s.view_feed(DISPLAY)["state"], "closed");
        assert_eq!(targets(&s, false, Pause::default()).0, None, "nothing to capture");
        s.pin(None, None);
        assert!(!s.view_wanted());
    }

    /// One view at a time: another row replaces it; the size button keeps
    /// the session; a session without a space pins nothing.
    #[test]
    fn one_pinned_view_by_session() {
        let mut s = spaces();
        s.pin(Some("s1"), None);
        s.pin(Some("s1"), Some("large"));
        assert_eq!(s.pinned, Some(Pinned { session: "s1".into(), large: true, fullscreen: false, checking: false, closed: false }));
        s.pin(Some("s2"), None);
        assert_eq!(s.pinned, Some(Pinned { session: "s2".into(), large: false, fullscreen: false, checking: false, closed: false }), "replaced");
        s.pin(Some("nobody"), None);
        assert_eq!(s.pinned, None);
        let mut big = Spaces { list: vec![space("space-1", "s1")], ..Default::default() };
        big.pin(Some("s1"), Some("large"));
        let wide = Display { width: 2560, height: 1440, scale: 2.0 };
        let feed = big.view_feed(wide);
        assert_eq!((feed["size"].clone(), feed["pictureSize"].clone(), feed["large"].clone()), (json!({"width": 1282, "height": 842}), json!({"width": 1280, "height": 800}), json!(true)));
        let (view, thumbs) = big.targets(true, true, false, Pause::default(), wide);
        assert_eq!(view.map(|v| v.pixels), Some((1280, 800)), "at scale 2, never above the space");
        assert_eq!(thumbs[0].pixels, (192, 120), "the thumbnails at the display's scale");
    }

    /// #EDE-353: Full screen fills the display, its capture the space's
    /// whole output; Exit full screen returns the corner it came from.
    #[test]
    fn full_screen_fills_the_display_and_returns_to_its_corner() {
        let mut s = Spaces { list: vec![space("space-1", "s1")], ..Default::default() };
        s.pin(Some("s1"), Some("large"));
        s.pin(Some("s1"), Some("fullscreen"));
        assert!(s.fullscreen());
        let wide = Display { width: 2560, height: 1440, scale: 1.0 };
        let feed = s.view_feed(wide);
        assert_eq!((feed["size"].clone(), feed["pictureSize"].clone(), feed["fullscreen"].clone()), (json!({"width": 2560, "height": 1440}), json!({"width": 2558, "height": 1398}), json!(true)));
        assert_eq!(s.targets(true, false, false, Pause::default(), wide).0.map(|v| v.pixels), Some((1280, 800)), "the space's whole output");
        s.pin(Some("s1"), Some("default"));
        assert!(!s.fullscreen());
        assert_eq!(s.view_feed(wide)["size"], json!({"width": 1282, "height": 842}), "back in its corner, large as it was");
        s.pin(Some("s1"), Some("fullscreen"));
        s.pin(Some("s2"), None);
        assert!(!s.fullscreen(), "another session's view starts in the corner");
    }

    /// #EDE-352: the view's window, moved and resized by the person: the
    /// picture is its box under the header, the capture that box's pixels
    /// (never above the space); the compositor's full screen is the view's.
    #[test]
    fn the_views_window_sets_its_box_and_its_full_screen() {
        let mut s = Spaces { list: vec![space("space-1", "s1")], ..Default::default() };
        s.pin(Some("s1"), None);
        assert_eq!(s.opening_size(DISPLAY), Some((642, 442)), "opens at the corner's box");
        assert!(s.window_seen(Some(((900, 600), false))));
        assert!(!s.window_seen(Some(((900, 600), false))), "nothing moved");
        let feed = s.view_feed(DISPLAY);
        assert_eq!((feed["size"].clone(), feed["pictureSize"].clone(), feed["fullscreen"].clone()), (json!({"width": 900, "height": 600}), json!({"width": 898, "height": 558}), json!(false)));
        assert_eq!(s.targets(true, false, false, Pause::default(), DISPLAY).0.map(|v| v.pixels), Some((898, 558)));
        s.window_seen(Some(((1920, 1080), true)));
        assert!(s.fullscreen(), "full screen however it got there");
        assert_eq!(s.targets(true, false, false, Pause::default(), DISPLAY).0.map(|v| v.pixels), Some((1280, 800)), "the space's whole output");
        s.window_seen(Some(((900, 600), false)));
        assert!(!s.fullscreen());
    }

    /// #EXP-2024 (6c): the view's layer carries the namespace the compositor
    /// keeps out of every capture of the person's output.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_views_layer_has_the_namespace_captures_black_out() {
        assert_eq!(uicore_gpui::layer_namespace(&uicore_gpui::LayerShellHost::default().namespace, VIEW), ede_protocol::SPACE_VIEW_NAMESPACE);
    }

    /// #EXP-2041: the taskbar's Agent spaces list, a hosted Popover, names
    /// its popup with the namespace the compositor keeps out of every
    /// capture of the person's output; the taskbar's other hosted layers (the
    /// window previews, its menus) and its popup documents (Needs you)
    /// have names of their own.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_lists_popup_has_the_namespace_captures_black_out() {
        let prefix = uicore_gpui::LayerShellHost::default().namespace;
        assert_eq!(uicore_gpui::hosted_namespace(&prefix, "taskbar", LIST), ede_protocol::SPACE_LIST_NAMESPACE);
        for other in [uicore_gpui::hosted_namespace(&prefix, "taskbar", "previews"), uicore_gpui::hosted_namespace(&prefix, "taskbar", "group"), uicore_gpui::layer_namespace(&prefix, "needs-you")] {
            assert_ne!(other, ede_protocol::SPACE_LIST_NAMESPACE);
        }
    }

    fn window(fullscreen: bool, minimized: bool, workspace: usize, x: i32) -> WindowInfo {
        WindowInfo { id: WindowId::new("w1").unwrap(), title: None, app_id: Some("mpv".into()), x, y: 0, width: 1920, height: 1080, focused: true, fullscreen, protected: false, x11: false, workspace, minimized, maximized: false, sticky: false, urgent: false, space: None }
    }

    #[test]
    fn a_fullscreen_window_over_the_first_display_covers_the_view() {
        let first = Some((0, 0, 1920, 1080));
        assert!(fullscreen_over(&[window(true, false, 0, 0)], 0, first));
        assert!(!fullscreen_over(&[window(false, false, 0, 0)], 0, first), "not fullscreen");
        assert!(!fullscreen_over(&[window(true, true, 0, 0)], 0, first), "minimised");
        assert!(!fullscreen_over(&[window(true, false, 1, 0)], 0, first), "another workspace");
        assert!(!fullscreen_over(&[window(true, false, 0, 1920)], 0, first), "the second display");
        let view = WindowInfo { app_id: Some(ede_protocol::SPACE_VIEW_APP_ID.into()), ..window(true, false, 0, 0) };
        assert!(!fullscreen_over(&[view], 0, first), "#EDE-352: the view's own window full screen");
    }

    /// #EDE-266: the open tray's tile takes the view's slot while the view
    /// is shut, shares it when the view shows the same space, and is a
    /// thumbnail at the tile's size beside a view of another space.
    #[test]
    fn the_trays_tile_is_captured_at_the_views_rate() {
        let mut s = spaces();
        let (view, thumbs) = s.targets(false, false, true, Pause::default(), DISPLAY);
        assert_eq!(view.map(|v| (v.space, v.pixels)), Some(("space-1".to_string(), (400, 250))), "1280×800 inside 446×250");
        assert!(thumbs.is_empty());
        s.pin(Some("s1"), None);
        let (view, thumbs) = s.targets(true, false, true, Pause::default(), DISPLAY);
        assert_eq!(view.map(|v| v.space), Some("space-1".to_string()), "the view's own capture");
        assert!(thumbs.is_empty());
        s.selected = Some("space-2".into());
        let (view, thumbs) = s.targets(true, false, true, Pause::default(), DISPLAY);
        assert_eq!(view.map(|v| v.space), Some("space-1".to_string()));
        assert_eq!(thumbs.into_iter().map(|t| (t.space, t.pixels)).collect::<Vec<_>>(), vec![("space-2".to_string(), (400, 250))]);
        assert_eq!(s.targets(false, false, true, Pause { locked: true, ..Pause::default() }, DISPLAY), (None, vec![]), "never while locked");
    }

    /// #EDE-266: an ask the list does not show yet wins; the list showing it
    /// ends the ask; a space that went drops its pick.
    #[test]
    fn the_trays_asks_hold_until_the_list_shows_them() {
        let mut s = spaces();
        s.asked.insert("space-1".into(), SpaceControl::Paused);
        assert_eq!(s.controls()["space-1"], SpaceControl::Paused);
        s.listed(vec![space("space-1", "s1"), space("space-2", "s2")]);
        assert_eq!(s.controls()["space-1"], SpaceControl::Paused, "the compositor has not shown it yet");
        let mut paused = space("space-1", "s1");
        paused.control = ede_protocol::SpaceControl::Paused;
        s.selected = Some("space-2".into());
        s.listed(vec![paused]);
        assert!(s.asked.is_empty(), "shown");
        assert_eq!(s.controls()["space-1"], SpaceControl::Paused);
        assert_eq!(s.selected, None, "space-2 went");
        let tray = s.tray(&[]);
        assert_eq!(tray.selected.map(|t| t.control), Some(SpaceControl::Paused));
    }

    /// #EDE-310: the pinned view says Starting… until its space's first
    /// picture, then shows it live; Image's fallback ("" after failed
    /// captures) stays live; the space ending shows Space closed with the
    /// session's title, and a new space of the session is followed.
    #[test]
    fn the_view_starts_goes_live_and_says_when_its_space_closed() {
        let mut s = open_everything();
        assert_eq!(s.view_feed(DISPLAY)["state"], "starting");
        s.picture("space-1", true, "data:image/png;base64,AA".into());
        assert_eq!(s.view_feed(DISPLAY)["state"], "live");
        s.picture("space-1", true, String::new());
        assert_eq!(s.view_feed(DISPLAY)["state"], "live", "the fallback is no first frame");
        s.listed(vec![space("space-2", "s2")]);
        let feed = s.view_feed(DISPLAY);
        assert_eq!((feed["open"].clone(), feed["state"].clone(), feed["title"].clone()), (json!(true), json!("closed"), json!("Fix the login page")));
        s.listed(vec![space("space-2", "s2"), space("space-5", "s1")]);
        assert_eq!(s.view_feed(DISPLAY)["state"], "starting", "made anew: followed, before its first frame");
        assert_eq!(view_state(true, false, true), "live");
    }

    /// #EDE-310: a list row's context menu (Menu pick: `{space, action}`)
    /// opens, takes over and closes that row's space.
    #[test]
    fn a_rows_menu_names_its_space() {
        let pick = |action: &str| tray_press(&json!({"action": action, "space": "space-2"}));
        assert_eq!(pick("watch"), Some((TrayPress::Watch, Some("space-2".into()))));
        assert_eq!(pick("takeOver"), Some((TrayPress::Control(SpaceControl::Person), Some("space-2".into()))));
        assert_eq!(pick("close"), Some((TrayPress::Close("space-2".into()), Some("space-2".into()))));
        assert_eq!(tray_press(&json!({"action": "close"})), None, "Close names its space");
    }

    /// #EDE-310: the tray's tile says Starting… until its first picture.
    #[test]
    fn the_trays_tile_starts_before_its_first_picture() {
        let mut s = spaces();
        assert_eq!(s.tray_feed(&[], false)["tileState"], "starting");
        s.picture("space-1", true, "data:image/png;base64,AA".into());
        assert_eq!(s.tray_feed(&[], false)["tileState"], "live");
    }

    /// #EDE-310: the demo's view before its first frame and after its space ended.
    #[test]
    fn the_demo_shows_starting_and_closed_views() {
        assert_eq!(Spaces::demo("starting").view_feed(DISPLAY)["state"], "starting");
        let closed = Spaces::demo("closed").view_feed(DISPLAY);
        assert_eq!((closed["state"].clone(), closed["title"].clone()), (json!("closed"), json!("Fix the sign-in page")));
        assert_eq!(Spaces::demo("view").view_feed(DISPLAY)["state"], "live");
    }
}

/// A row the tray names by its root's title.
trait HasTitle {
    fn with_title(&self, title: impl Fn(&str) -> Option<String>) -> Self;
}

impl HasTitle for ScreenInput {
    fn with_title(&self, title: impl Fn(&str) -> Option<String>) -> Self {
        Self { title: self.title.clone().or_else(|| title(&self.session)), ..self.clone() }
    }
}

impl HasTitle for ReadInput {
    fn with_title(&self, title: impl Fn(&str) -> Option<String>) -> Self {
        Self { title: self.title.clone().or_else(|| title(&self.session)), ..self.clone() }
    }
}
