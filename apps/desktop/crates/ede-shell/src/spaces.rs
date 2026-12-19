//! #EXP-2024 (6b): the live view of the agent spaces on this machine, the
//! shell's side: what the compositor lists, the titles the accounts hold,
//! the pictures the capture loop takes, #EDE-369's Agent spaces window (a
//! grid of every space live, one of them full screen) and what the capture
//! loop photographs. `/spaces` = the rows, `/cuTray` the taskbar's
//! computer-use tray, `/agentSpaces` the window (agent-spaces.express). The
//! rows, the tiles, the grid and the full screen are the `uicore-model`
//! folds (`fixtures/spaces.json`).
//!
//! Nothing here acts inside a space: Take over hands the person's pointer
//! to the compositor's routing (`control_space` with the picture's rect),
//! Stop ends a space (`DestroySpace`) and parks its session, never ends it.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use ede_protocol::SpaceInfo;
use serde_json::{json, Value};
use uicore_model::spaces::{cu_tray, space_full, space_grid, space_rows, space_tiles, space_window, Display, Extent, Rect, SpaceBox, SpaceControl, SpaceFull, SpaceGrid, SpaceInput, SpaceRow, SpaceSession, ReadInput, ScreenInput, StoppedInput, Tray, TrayInput, TraySession};

use crate::captures::{Plan, Shot};

/// The taskbar's hosted Popover that lists the spaces (`taskbar.json`).
pub const LIST: &str = "agent_spaces";
/// #EDE-369: the Agent spaces window's document (a `window` surface, app
/// id [`ede_protocol::SPACE_VIEW_APP_ID`]).
pub const VIEW: &str = "agent-spaces";
/// A list thumbnail's box in logical px (the Row's leading picture).
pub const THUMB: (u32, u32) = (96, 60);
/// #EDE-266: the computer-use tray's popup document (taskbar `cu_tray`).
pub const TRAY: &str = "cu-tray";
/// The tray's live tile in logical px (cu-tray.express `tile`).
pub const TILE: (u32, u32) = (446, 250);
/// #EDE-369: two presses on a tile this close are a double press (full screen).
pub const DOUBLE_PRESS: Duration = Duration::from_millis(400);

/// #EDE-369: the Agent spaces window as the shell wants it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpacesWindow {
    /// The session whose space is full screen (by session: it follows a
    /// session whose space is made anew); `None` = the grid.
    pub full: Option<String>,
}

/// #EDE-310: a tile's state (`starting` until its first picture, then
/// `live`, Image's fallback after 5 s of failed captures included).
pub fn tile_state(pictured: bool) -> &'static str {
    if pictured {
        "live"
    } else {
        "starting"
    }
}

/// What the shell knows of the spaces.
#[derive(Debug, Default)]
pub struct Spaces {
    /// The compositor's spaces (the capture loop's ListSpaces).
    pub list: Vec<SpaceInfo>,
    /// The spaces' sessions as the shell's accounts hold them (titles).
    pub sessions: Vec<SpaceSession>,
    /// Each space's latest picture: a thumbnail (`false`) and the live one
    /// (`true`); "" = Image's fallback (captures failed for 5 s).
    pub pictures: HashMap<(String, bool), String>,
    /// #EDE-369: the window, while it is wanted open.
    pub window: Option<SpacesWindow>,
    /// The window was opened (its frame's close shows as it going).
    pub shown: bool,
    /// The window is minimised (its pictures are not seen).
    pub hidden: bool,
    /// #EDE-352: the window as the compositor lists it: its content size
    /// (logical px, without the frame), whether it is full screen, and
    /// its display's scale.
    pub listed: Option<((u32, u32), bool, f64)>,
    /// #EDE-369: the last press on a tile (a second within [`DOUBLE_PRESS`] = full screen).
    pub tile_pressed: Option<(String, Instant)>,
    /// `EDE_SHELL_DEMO_SPACES` (the goldens): sample spaces nothing lists or captures.
    pub demo: bool,
    /// #EDE-266: the space the person picked in the tray's popup.
    pub selected: Option<String>,
    /// A control the shell asked for and the next list has not shown yet.
    pub asked: HashMap<String, SpaceControl>,
    /// The demo's controls (nothing lists them).
    pub demo_controls: HashMap<String, SpaceControl>,
    /// What the compositor was last told per space (the control and, for
    /// the person, the picture's rect).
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

/// A press in the computer-use tray or the Agent spaces window
/// (`ede_cu {action, space?}`, spaces.json: the action values).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayPress {
    Select(String),
    /// #EDE-369: Open: the window with the space full screen.
    Open,
    /// #EDE-369: All spaces: the window's grid.
    All,
    /// #EDE-369: a tile's Full screen, previous / next in the full screen.
    Full,
    /// #EDE-369: a press on a tile (two close together = full screen).
    Tile,
    /// #EDE-369: back to the grid (All spaces, Exit full screen in the window).
    Grid,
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
        "open" => TrayPress::Open,
        "all" => TrayPress::All,
        "full" => {
            space.as_ref()?;
            TrayPress::Full
        }
        "tile" => {
            space.as_ref()?;
            TrayPress::Tile
        }
        "grid" => TrayPress::Grid,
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
    /// no top layer and none of their popups, so the tray does not show.
    pub fullscreen: bool,
    /// #EDE-369: the window is minimised (its pictures are not seen).
    pub window_hidden: bool,
}

/// Where a space's picture is on screen in the window (for Take over).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Grid(Rect),
    Full(Rect),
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

    fn tray_input(&self, sessions: &[TraySession]) -> TrayInput {
        TrayInput { rows: self.rows(), selected: self.selected.clone(), controls: self.controls(), sessions: sessions.to_vec(), screens: self.titled(&self.screens), reads: self.titled(&self.reads), stopped: self.stopped.iter().map(|s| StoppedInput { session: s.clone(), title: self.title_of(s) }).collect() }
    }

    /// #EDE-266: the tray's fold over the holder's `sessions` feed.
    pub fn tray(&self, sessions: &[TraySession]) -> Tray {
        cu_tray(&self.tray_input(sessions))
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
        self.space(&id)
    }

    pub fn space(&self, id: &str) -> Option<&SpaceInfo> {
        self.list.iter().find(|s| s.id.as_str() == id)
    }

    /// Whether the window, open, shows `space`'s live picture (every tile
    /// in the grid; the one full screen).
    fn window_shows(&self, window_open: bool, space: &str) -> bool {
        window_open && self.window.is_some() && self.full_space().is_none_or(|f| f.id.as_str() == space)
    }

    /// Whether the tray's tile takes a live slot: the window does not show
    /// that space (shut, or another space full screen) or shows it (then
    /// they share the picture).
    fn tile_is_view(&self, window_open: bool) -> bool {
        let Some(tile) = self.tray_space() else { return false };
        !window_open || self.window.is_none() || self.window_shows(window_open, tile.id.as_str())
    }

    /// `/cuTray`: the fold, plus the tile's picture.
    pub fn tray_feed(&self, sessions: &[TraySession], window_open: bool) -> Value {
        let tray = self.tray(sessions);
        let mut value = serde_json::to_value(&tray).unwrap_or(Value::Null);
        let shot = self.tray_space().and_then(|s| self.pictures.get(&(s.id.to_string(), self.tile_is_view(window_open))));
        value["picture"] = json!(shot.cloned().unwrap_or_default());
        // #EDE-310: Starting… until the tile's first picture.
        value["tileState"] = json!(tile_state(shot.is_some()));
        value["open"] = json!(false);
        value
    }

    /// The pixels of the tray's tile for a space at `scale`: the tile's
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

    /// `/spaces`: the count and the rows with their pictures.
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

    /// #EDE-369: the space full screen (its session's, the lowest number
    /// when it has two); `None` = the grid, or its session has no space now.
    pub fn full_space(&self) -> Option<&SpaceInfo> {
        let session = self.window.as_ref()?.full.as_ref()?;
        let id = self.rows().into_iter().find(|r| &r.session == session)?.id;
        self.space(&id)
    }

    /// #EDE-369: the window shows one space full screen.
    pub fn fullscreen(&self) -> bool {
        self.full_space().is_some()
    }

    /// #EDE-369: the size the window opens at (spaces.json `window`).
    pub fn opening_size(display: Display) -> (u32, u32) {
        let size = space_window(display);
        (size.width, size.height)
    }

    /// The window's content box: as the compositor lists it, else the size
    /// it opens at on `display`.
    pub fn content(&self, display: Display) -> SpaceBox {
        match self.listed.filter(|((w, h), _, _)| *w > 0 && *h > 0) {
            Some(((width, height), _, scale)) => SpaceBox { width, height, scale },
            None => {
                let (width, height) = Self::opening_size(display);
                SpaceBox { width, height, scale: display.scale }
            }
        }
    }

    /// #EDE-352: the compositor's word on the window (`None` = not listed):
    /// its content size, its full screen and its display's scale. Leaving
    /// the compositor's full screen (a key binding, the frame) leaves the
    /// space's full screen. `true` = the box or its full screen moved.
    pub fn window_seen(&mut self, listed: Option<((u32, u32), bool, f64)>) -> bool {
        let was_full = self.listed.is_some_and(|(_, full, _)| full);
        let moved = self.listed != listed;
        self.listed = listed;
        if let (true, Some((_, false, _)), Some(w)) = (was_full, listed, self.window.as_mut()) {
            w.full = None;
        }
        moved
    }

    /// #EDE-369: the grid of the window.
    pub fn grid(&self, display: Display) -> SpaceGrid {
        space_grid(self.list.len(), self.content(display))
    }

    /// #EDE-369: the full screen of the window (`None` = the grid).
    pub fn full(&self, display: Display) -> Option<(&SpaceInfo, SpaceFull)> {
        let space = self.full_space()?;
        let ids: Vec<String> = self.rows().into_iter().map(|r| r.id).collect();
        Some((space, space_full(&ids, space.id.as_str(), self.content(display))?))
    }

    /// #EDE-369: where `space`'s picture is in the open window: its tile in
    /// a grid that does not scroll, or the full screen of it.
    pub fn shown(&self, window_open: bool, space: &str, display: Display) -> Option<Shown> {
        if !window_open || self.window.is_none() {
            return None;
        }
        if let Some((full, f)) = self.full(display) {
            return (full.id.as_str() == space).then_some(Shown::Full(f.picture));
        }
        let at = self.rows().iter().position(|r| r.id == space)?;
        self.grid(display).rects.get(at).copied().map(Shown::Grid)
    }

    /// Whether the window should be open.
    pub fn window_wanted(&self) -> bool {
        self.window.is_some()
    }

    /// `/agentSpaces`: the window's title, grid, tiles and full screen.
    pub fn window_feed(&self, sessions: &[TraySession], display: Display) -> Value {
        let Some(_) = self.window.as_ref() else { return json!({"open": false}) };
        let input = self.tray_input(sessions);
        let count = input.rows.len();
        let grid = self.grid(display);
        let live = |id: &str| self.pictures.get(&(id.to_string(), true));
        let tiles: Vec<Value> = space_tiles(&input)
            .into_iter()
            .map(|t| {
                let shot = live(&t.id);
                let mut v = serde_json::to_value(&t).unwrap_or(Value::Null);
                v["picture"] = json!(shot.cloned().unwrap_or_default());
                v["tileState"] = json!(tile_state(shot.is_some()));
                v["filler"] = json!(false);
                v
            })
            .collect();
        // The document's rows: `columns` cells each, the last padded with
        // fillers (an empty cell keeps every tile the same width).
        let columns = grid.columns.max(1) as usize;
        let rows: Vec<Value> = tiles
            .chunks(columns)
            .enumerate()
            .map(|(i, row)| {
                let mut cells = row.to_vec();
                cells.extend((row.len()..columns).map(|k| json!({"id": format!("filler-{k}"), "filler": true})));
                json!({"id": format!("row-{i}"), "tiles": cells})
            })
            .collect();
        let full = self.full(display);
        let current = full.as_ref().and_then(|(space, _)| tiles.iter().find(|t| t["id"] == space.id.as_str()).cloned());
        let title = match count {
            0 => copy("windowNone"),
            n => copy("window").replace("{n}", &n.to_string()),
        };
        json!({
            "open": true,
            "title": title,
            "count": count,
            "fullscreen": full.is_some(),
            "grid": grid,
            "tiles": tiles,
            "rows": rows,
            "current": current,
            "full": full.map(|(_, f)| f),
        })
    }

    /// The compositor's new list: the pictures of spaces that went go.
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
        self.unfull_gone();
    }

    /// #EDE-369: a full-screen space that ended (and its session has none
    /// again) goes back to the grid.
    fn unfull_gone(&mut self) {
        if self.window.as_ref().is_some_and(|w| w.full.is_some()) && self.full_space().is_none() {
            if let Some(w) = self.window.as_mut() {
                w.full = None;
            }
        }
    }

    /// A capture found `space` gone: it leaves the list at once.
    pub fn gone(&mut self, space: &str) {
        self.list.retain(|s| s.id.as_str() != space);
        self.pictures.retain(|(s, _), _| s != space);
        self.unfull_gone();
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

    /// #EDE-369: opens the window: the grid, or `space` full screen.
    pub fn open(&mut self, space: Option<&str>) {
        let full = space.and_then(|id| self.space(id)).map(|s| s.session_id.to_string());
        self.window = Some(SpacesWindow { full });
    }

    /// #EDE-369: the window shuts (its frame's close, Super+G).
    pub fn shut(&mut self) {
        self.window = None;
        self.tile_pressed = None;
    }

    /// #EDE-369: a press on a tile at `now`: `true` = the second of a
    /// double press (that space goes full screen).
    pub fn tile_press(&mut self, space: &str, now: Instant) -> bool {
        let double = self.tile_pressed.as_ref().is_some_and(|(s, at)| s == space && now.saturating_duration_since(*at) <= DOUBLE_PRESS);
        self.tile_pressed = if double { None } else { Some((space.to_string(), now)) };
        double
    }

    /// A picture arrived (or the fallback, "").
    pub fn picture(&mut self, space: &str, view: bool, url: String) {
        if self.list.iter().any(|s| s.id.as_str() == space) {
            self.pictures.insert((space.to_string(), view), url);
        }
    }

    /// The pixels a capture of `space` is shrunk to for a picture of
    /// `pixels`: never more than the space's own output.
    fn capped(space: &SpaceInfo, pixels: Extent) -> (u32, u32) {
        let cap = |v: u32, at: i32| if at > 0 { v.min(at as u32) } else { v };
        (cap(pixels.width, space.width).max(1), cap(pixels.height, space.height).max(1))
    }

    /// What the capture loop photographs of the spaces: the open window's
    /// live pictures (every tile, or the one full screen) at their pixels,
    /// the open list's thumbnails; nothing while paused.
    /// #EDE-266: the open tray's tile is a live picture of its own unless
    /// the window shows that space; beside a full screen of another space
    /// it is a thumbnail at the tile's size.
    pub fn targets(&self, window_open: bool, list_open: bool, tray_open: bool, pause: Pause, display: Display) -> (Vec<Shot>, Vec<Shot>) {
        if pause.locked || self.demo {
            return (Vec::new(), Vec::new());
        }
        let mut views: Vec<Shot> = Vec::new();
        if window_open && self.window.is_some() && !pause.window_hidden {
            match self.full(display) {
                Some((space, f)) => views.push(Shot { space: space.id.to_string(), pixels: Self::capped(space, f.pixels) }),
                None => {
                    let grid = self.grid(display);
                    for row in self.rows() {
                        if let Some(space) = self.space(&row.id) {
                            views.push(Shot { space: row.id, pixels: Self::capped(space, grid.pixels) });
                        }
                    }
                }
            }
        }
        if pause.fullscreen {
            return (views, Vec::new());
        }
        let device = |v: u32| (v as f64 * display.scale).round() as u32;
        let mut thumbs: Vec<Shot> = if list_open { self.rows().into_iter().map(|r| Shot { space: r.id, pixels: (device(THUMB.0), device(THUMB.1)) }).collect() } else { Vec::new() };
        if let (true, Some(tile)) = (tray_open, self.tray_space()) {
            let shot = Shot { space: tile.id.to_string(), pixels: Self::tile_pixels(tile, display.scale) };
            let shown = views.iter().any(|v| v.space == shot.space);
            if !shown && self.tile_is_view(window_open) {
                views.push(shot);
            } else if !shown {
                thumbs.retain(|t| t.space != shot.space);
                thumbs.push(shot);
            }
        }
        (views, thumbs)
    }
}

fn copy(key: &str) -> String {
    static FIXTURE: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    let fixture = FIXTURE.get_or_init(|| serde_json::from_str(include_str!("../../../../../packages/uicore/fixtures/spaces.json")).expect("spaces.json"));
    fixture["copy"][key].as_str().unwrap_or_default().to_string()
}

/// `EDE_SHELL_DEMO_SPACES=list|window|full` (the goldens, with
/// `EDE_SHELL_DEMO`): four sample spaces (a chat's, a child's under its
/// chat taken over, one paused, one no account holds) with drawn pictures;
/// `window` opens the Agent spaces window, `full` with the first space
/// full screen (#EDE-369).
pub fn demo_mode() -> Option<String> {
    std::env::var("EDE_SHELL_DEMO_SPACES").ok().filter(|v| matches!(v.as_str(), "list" | "window" | "full"))
}

impl Spaces {
    pub fn demo(mode: &str) -> Self {
        let space = |id: &str, session: &str| SpaceInfo { id: ede_protocol::SpaceId::new(id).unwrap(), session_id: ede_protocol::SessionId::new(session).unwrap(), output: id.into(), width: 1280, height: 800, wayland_display: String::new(), control: Default::default(), service: None, memory_current: None };
        let session = |id: &str, title: &str, parent: Option<&str>, root: &str| SpaceSession { id: id.into(), title: Some(title.into()), parent_id: parent.map(String::from), root_id: Some(root.into()) };
        let mut s = Spaces {
            list: vec![space("space-1", "demo-chat"), space("space-2", "demo-child"), space("space-3", "demo-gate"), space("space-4", "exponential-ctl-4242")],
            sessions: vec![
                session("demo-chat", "Fix the sign-in page", None, "demo-chat"),
                session("demo-root", "Release 1.4", None, "demo-root"),
                session("demo-child", "Check the store pictures", Some("demo-root"), "demo-root"),
                session("demo-gate", "Watch the gate run", None, "demo-gate"),
                session("demo-stopped", "Fill the store listing", None, "demo-stopped"),
            ],
            // #EDE-340: a chat the person stopped, waiting for the compositor's Allow again.
            stopped: vec!["demo-stopped".into()],
            // #EDE-340: the Assistant's run may use the screen.
            screens: vec![ScreenInput { session: "demo-assistant".into(), title: Some("Your Assistant".into()), permission: "computerUse".into() }],
            demo_controls: HashMap::from([("space-2".to_string(), SpaceControl::Person), ("space-3".to_string(), SpaceControl::Paused)]),
            demo: true,
            ..Default::default()
        };
        for (i, id) in ["space-1", "space-2", "space-3", "space-4"].into_iter().enumerate() {
            s.pictures.insert((id.to_string(), false), demo_picture(THUMB.0, THUMB.1, i).unwrap_or_default());
        }
        let live = match mode {
            "window" => (640, 400),
            "full" => (1280, 800),
            _ => Self::tile_pixels(&s.list[0], 1.0),
        };
        for (i, id) in ["space-1", "space-2", "space-3", "space-4"].into_iter().enumerate() {
            s.pictures.insert((id.to_string(), true), demo_picture(live.0, live.1, i).unwrap_or_default());
        }
        match mode {
            "window" => s.open(None),
            "full" => s.open(Some("space-1")),
            _ => {}
        }
        s
    }
}

/// #EDE-266: the demo's steps of its spaces' sessions (the holder's
/// `sessions` feed shape), for the tray's and the window's goldens.
pub fn demo_tray_sessions() -> Vec<TraySession> {
    let line = |title: &str, status: &str| uicore_model::spaces::TraceLine { title: title.into(), icon: "trace-tool".into(), status: status.into() };
    vec![
        TraySession {
            id: "demo-chat".into(),
            stop: vec!["demo-chat".into()],
            trace: vec![line("Opened Firefox in the agent space", "done"), line("Signed in with the saved passkey", "done"), line("Typing the new password twice", "running")],
        },
        TraySession { id: "demo-root".into(), stop: vec!["demo-child".into()], trace: vec![line("Uploading screenshot 6 of 10", "running")] },
        TraySession { id: "demo-gate".into(), stop: vec!["demo-gate".into()], trace: vec![line("Waiting for web unit 3/4", "running")] },
    ]
}

/// A drawn sample of a space's screen: its background, a window with a
/// title bar and lines of text, in one of four tones, and the agent's
/// pointer (#EDE-369: the compositor draws it into a space's captures).
fn demo_picture(w: u32, h: u32, tone: usize) -> Option<String> {
    let ground = [[30u8, 41, 59], [39, 39, 42], [20, 48, 46], [46, 32, 52]][tone % 4];
    let accent = [[59u8, 130, 246], [234, 179, 8], [16, 185, 129], [168, 85, 247]][tone % 4];
    let (wx0, wy0, wx1, wy1) = (w / 8, h / 8, w * 7 / 8, h * 7 / 8);
    let bar = wy0 + (h / 14).max(2);
    let (step, thick) = ((h / 10).max(3), (h / 40).max(1));
    // The pointer: an arrow of `size` px with its tip at (px, py).
    let (px, py, size) = (w * (5 + tone as u32) / 12, h * (6 + tone as u32 % 2) / 12, (h / 16).max(4));
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let inside = x >= wx0 && x < wx1 && y >= wy0 && y < wy1;
            // Lines of text, each its own length.
            let row = y.saturating_sub(bar + step / 2);
            let end = wx1 - (wx1 - wx0) * [10u32, 30, 18, 42, 24, 36][(row / step) as usize % 6] / 100;
            let line = inside && y > bar + step / 2 && row % step < thick && x > wx0 + w / 20 && x < end;
            let (dx, dy) = (x as i64 - px as i64, y as i64 - py as i64);
            let arrow = dy >= 0 && dy < size as i64 && dx >= 0 && dx <= dy / 2 + dy / 4;
            let edge = arrow && (dx == 0 || dx == dy / 2 + dy / 4 || dy == size as i64 - 1);
            let pixel = match (arrow, edge, inside, y < bar, line) {
                (true, true, ..) => [24, 24, 27],
                (true, false, ..) => [250, 250, 250],
                (false, _, false, _, _) => ground,
                (false, _, true, true, _) => accent,
                (false, _, true, false, true) => [113, 113, 122],
                (false, _, true, false, false) => [244, 244, 245],
            };
            rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
        }
    }
    crate::thumbs::rgba_data_url(w, h, &rgba)
}

/// THE capture loop's plan: the windows (the switcher, the previews, Expo)
/// unless the screen is locked, and the spaces' targets.
pub fn plan(windows: Vec<String>, spaces: &Spaces, window_open: bool, list_open: bool, tray_open: bool, pause: Pause, display: Display) -> Plan {
    let (views, thumbs) = spaces.targets(window_open, list_open, tray_open, pause, display);
    Plan { windows: if pause.locked { Vec::new() } else { windows }, views, thumbs }
}

/// A fullscreen person window, not minimised, on the active workspace,
/// over the first display (`output` = its x, y, width, height): the tray
/// on that display is not drawn (the compositor draws no top layer over a
/// fullscreen window), so it is not captured.
pub fn fullscreen_over(windows: &[ede_protocol::WindowInfo], active: usize, output: Option<(i32, i32, i32, i32)>) -> bool {
    // #EDE-352: the Agent spaces window full screen is the window, not over it.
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
        SpaceInfo { id: SpaceId::new(id).unwrap(), session_id: SessionId::new(session).unwrap(), output: id.into(), width: 1280, height: 800, wayland_display: format!("/run/user/1000/{id}"), control: Default::default(), service: None, memory_current: None }
    }

    const DISPLAY: Display = Display { width: 1920, height: 1080, scale: 1.0 };

    fn spaces() -> Spaces {
        let mut s = Spaces { list: vec![space("space-1", "s1"), space("space-2", "s2")], ..Default::default() };
        s.sessions = vec![SpaceSession { id: "s1".into(), title: Some("Fix the login page".into()), parent_id: None, root_id: Some("s1".into()) }];
        s
    }

    fn ids(shots: &[Shot]) -> Vec<String> {
        shots.iter().map(|s| s.space.clone()).collect()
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

    /// #EDE-369: the open window captures every tile live at the grid's
    /// pixels; its space full screen alone at the full screen's (never
    /// above the space's own output); shut, nothing.
    #[test]
    fn the_window_captures_every_tile_or_its_full_screen_space() {
        let mut s = spaces();
        s.open(None);
        let (views, thumbs) = s.targets(true, false, false, Pause::default(), DISPLAY);
        assert_eq!(ids(&views), ["space-1", "space-2"]);
        assert_eq!(views[0].pixels, (550, 344), "the grid's pixels for two side by side in 1160×860");
        assert!(thumbs.is_empty());
        s.window = Some(SpacesWindow { full: Some("s2".into()) });
        let (views, _) = s.targets(true, false, false, Pause::default(), DISPLAY);
        assert_eq!(views.iter().map(|v| (v.space.clone(), v.pixels)).collect::<Vec<_>>(), [("space-2".to_string(), (1160, 788))], "1160 × (860 - 72)");
        let big = Display { width: 2560, height: 1440, scale: 2.0 };
        assert_eq!(s.targets(true, false, false, Pause::default(), big).0[0].pixels, (1280, 800), "never above the space");
        assert_eq!(s.targets(false, false, false, Pause::default(), DISPLAY), (vec![], vec![]), "the window's document not open");
        assert_eq!(s.targets(true, false, false, Pause { window_hidden: true, ..Pause::default() }, DISPLAY).0, vec![], "minimised");
        assert_eq!(s.targets(true, false, false, Pause { locked: true, ..Pause::default() }, DISPLAY).0, vec![], "locked");
        s.shut();
        assert_eq!(s.targets(true, false, false, Pause::default(), DISPLAY).0, vec![]);
    }

    /// #EDE-369: the full screen follows its session; a space that ended
    /// (its session without another) goes back to the grid.
    #[test]
    fn a_full_screen_follows_its_session_and_ends_with_it() {
        let mut s = spaces();
        s.open(Some("space-1"));
        assert_eq!(s.full_space().map(|f| f.id.to_string()), Some("space-1".into()));
        s.listed(vec![space("space-2", "s2"), space("space-3", "s1")]);
        assert_eq!(s.full_space().map(|f| f.id.to_string()), Some("space-3".into()), "made anew: followed");
        let full = s.full(DISPLAY).unwrap().1;
        assert_eq!((full.index, full.position.as_str(), full.previous.as_deref(), full.next.as_deref()), (2, "2 of 2", Some("space-2"), None));
        s.gone("space-3");
        assert!(!s.fullscreen(), "gone: the grid");
        assert!(s.window_wanted(), "the window stays");
    }

    /// #EDE-369: where Take over drives through: a tile of a grid that does
    /// not scroll, the full screen of that space; nowhere else.
    #[test]
    fn take_over_drives_through_the_tile_or_the_full_screen() {
        let mut s = spaces();
        assert_eq!(s.shown(true, "space-2", DISPLAY), None, "the window shut");
        s.open(None);
        assert_eq!(s.shown(true, "space-2", DISPLAY), Some(Shown::Grid(Rect { x: 589, y: 21, width: 550, height: 344 })));
        assert_eq!(s.shown(false, "space-2", DISPLAY), None, "its document not open");
        s.window = Some(SpacesWindow { full: Some("s1".into()) });
        assert_eq!(s.shown(true, "space-1", DISPLAY), Some(Shown::Full(Rect { x: 0, y: 72, width: 1160, height: 788 })));
        assert_eq!(s.shown(true, "space-2", DISPLAY), None, "another space full screen");
        s.window = Some(SpacesWindow { full: None });
        s.list = (1..=20).map(|n| space(&format!("space-{n}"), &format!("s{n}"))).collect();
        assert_eq!(s.shown(true, "space-2", DISPLAY), None, "a scrolling grid");
    }

    /// #EDE-369: the compositor's window: its box sets the grid, leaving its
    /// full screen (a key, the frame) leaves the space's.
    #[test]
    fn the_listed_window_sets_the_box_and_ends_its_full_screen() {
        let mut s = spaces();
        s.open(Some("space-1"));
        assert!(s.window_seen(Some(((1920, 1080), false, 1.0))), "not full screen yet: the space's stays");
        assert!(s.fullscreen());
        s.window_seen(Some(((1920, 1080), true, 1.0)));
        assert!(!s.window_seen(Some(((1920, 1080), true, 1.0))), "nothing moved");
        assert_eq!(s.content(DISPLAY), SpaceBox { width: 1920, height: 1080, scale: 1.0 });
        s.window_seen(Some(((900, 600), false, 1.0)));
        assert!(!s.fullscreen(), "left by the compositor");
        assert_eq!(s.grid(DISPLAY).columns, 2);
    }

    /// #EDE-369: two presses on a tile within 400 ms are a double press.
    #[test]
    fn a_double_press_on_a_tile() {
        let mut s = spaces();
        let t0 = Instant::now();
        assert!(!s.tile_press("space-1", t0));
        assert!(s.tile_press("space-1", t0 + Duration::from_millis(300)));
        assert!(!s.tile_press("space-1", t0 + Duration::from_millis(400)), "a third starts over");
        assert!(!s.tile_press("space-2", t0 + Duration::from_millis(500)), "another tile");
        assert!(!s.tile_press("space-2", t0 + Duration::from_millis(1000)), "too slow");
    }

    /// #EDE-369: `/agentSpaces`: the title, the tiles with their pictures
    /// and states, the grid; full screen its current tile and i of n.
    #[test]
    fn the_window_feed() {
        let mut s = spaces();
        assert_eq!(s.window_feed(&[], DISPLAY), json!({"open": false}));
        s.open(None);
        s.picture("space-1", true, "data:image/png;base64,AA".into());
        s.asked.insert("space-2".into(), SpaceControl::Person);
        let feed = s.window_feed(&[], DISPLAY);
        assert_eq!((feed["title"].clone(), feed["count"].clone(), feed["fullscreen"].clone()), (json!("Agent spaces · 2"), json!(2), json!(false)));
        assert_eq!((feed["tiles"][0]["tileState"].clone(), feed["tiles"][1]["tileState"].clone()), (json!("live"), json!("starting")));
        assert_eq!((feed["tiles"][1]["state"]["label"].clone(), feed["tiles"][1]["take"]["value"].clone()), (json!("Taken over"), json!("handBack")));
        assert_eq!(feed["grid"]["columns"], 2);
        s.window = Some(SpacesWindow { full: Some("s2".into()) });
        let feed = s.window_feed(&[], DISPLAY);
        assert_eq!((feed["current"]["id"].clone(), feed["full"]["position"].clone(), feed["full"]["previous"].clone()), (json!("space-2"), json!("2 of 2"), json!("space-1")));
        let none = Spaces { window: Some(SpacesWindow::default()), ..Default::default() };
        assert_eq!((none.window_feed(&[], DISPLAY)["title"].clone(), none.window_feed(&[], DISPLAY)["tiles"].clone()), (json!("Agent spaces"), json!([])));
    }

    /// Closing the switcher, the previews and Expo empties the windows'
    /// targets and keeps the window's; the lock empties both.
    #[test]
    fn closing_the_switcher_previews_and_expo_keeps_the_windows_targets() {
        let mut s = spaces();
        s.open(None);
        let open = plan(vec!["w1".into(), "w2".into()], &s, true, false, false, Pause::default(), DISPLAY);
        assert_eq!(open.windows.len(), 2);
        let closed = plan(Vec::new(), &s, true, false, false, Pause::default(), DISPLAY);
        assert!(closed.windows.is_empty());
        assert_eq!(closed.views, open.views, "the window goes on");
        let locked = plan(vec!["w1".into()], &s, true, true, false, Pause { locked: true, ..Pause::default() }, DISPLAY);
        assert_eq!(locked, Plan::default(), "no capture between lock and unlock");
    }

    /// #EDE-369: the tray's selected space: its own live picture while the
    /// window is shut, the window's while it shows it, a thumbnail at the
    /// tile's size beside a full screen of another space.
    #[test]
    fn the_trays_tile_shares_the_windows_pictures() {
        let mut s = spaces();
        let (views, thumbs) = s.targets(false, false, true, Pause::default(), DISPLAY);
        assert_eq!(views.into_iter().map(|v| (v.space, v.pixels)).collect::<Vec<_>>(), [("space-1".to_string(), (400, 250))], "1280×800 inside 446×250");
        assert!(thumbs.is_empty());
        s.open(None);
        let (views, thumbs) = s.targets(true, false, true, Pause::default(), DISPLAY);
        assert_eq!(ids(&views), ["space-1", "space-2"], "the grid's own capture");
        assert!(thumbs.is_empty());
        s.window = Some(SpacesWindow { full: Some("s2".into()) });
        let (views, thumbs) = s.targets(true, false, true, Pause::default(), DISPLAY);
        assert_eq!(ids(&views), ["space-2"]);
        assert_eq!(thumbs.into_iter().map(|t| (t.space, t.pixels)).collect::<Vec<_>>(), [("space-1".to_string(), (400, 250))]);
        assert_eq!(s.tray_feed(&[], true)["tileState"], "starting");
        s.picture("space-1", false, "data:image/png;base64,AA".into());
        assert_eq!(s.tray_feed(&[], true)["tileState"], "live");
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
    fn a_fullscreen_window_over_the_first_display_covers_the_tray() {
        let first = Some((0, 0, 1920, 1080));
        assert!(fullscreen_over(&[window(true, false, 0, 0)], 0, first));
        assert!(!fullscreen_over(&[window(false, false, 0, 0)], 0, first), "not fullscreen");
        assert!(!fullscreen_over(&[window(true, true, 0, 0)], 0, first), "minimised");
        assert!(!fullscreen_over(&[window(true, false, 1, 0)], 0, first), "another workspace");
        assert!(!fullscreen_over(&[window(true, false, 0, 1920)], 0, first), "the second display");
        let own = WindowInfo { app_id: Some(ede_protocol::SPACE_VIEW_APP_ID.into()), ..window(true, false, 0, 0) };
        assert!(!fullscreen_over(&[own], 0, first), "the Agent spaces window's own full screen");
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
        assert_eq!(tray.selected.map(|t| t.tile.control), Some(SpaceControl::Paused));
    }

    /// #EDE-310, #EDE-369: a row's menu and the window's presses name their space.
    #[test]
    fn presses_name_their_space() {
        let pick = |action: &str| tray_press(&json!({"action": action, "space": "space-2"}));
        assert_eq!(pick("open"), Some((TrayPress::Open, Some("space-2".into()))));
        assert_eq!(pick("takeOver"), Some((TrayPress::Control(SpaceControl::Person), Some("space-2".into()))));
        assert_eq!(pick("close"), Some((TrayPress::Close("space-2".into()), Some("space-2".into()))));
        assert_eq!(pick("full"), Some((TrayPress::Full, Some("space-2".into()))));
        assert_eq!(pick("tile"), Some((TrayPress::Tile, Some("space-2".into()))));
        assert_eq!(tray_press(&json!({"action": "all"})), Some((TrayPress::All, None)));
        assert_eq!(tray_press(&json!({"action": "grid"})), Some((TrayPress::Grid, None)));
        assert_eq!(tray_press(&json!({"action": "close"})), None, "Close names its space");
        assert_eq!(tray_press(&json!({"action": "full"})), None, "Full screen names its space");
    }

    /// The demo: the window's grid and its first space full screen.
    #[test]
    fn the_demo_opens_the_window_and_its_full_screen() {
        let window = Spaces::demo("window");
        let feed = window.window_feed(&demo_tray_sessions(), DISPLAY);
        assert_eq!((feed["count"].clone(), feed["fullscreen"].clone(), feed["tiles"][1]["control"].clone(), feed["tiles"][0]["now"].clone()), (json!(4), json!(false), json!("person"), json!("Typing the new password twice")));
        let full = Spaces::demo("full").window_feed(&demo_tray_sessions(), DISPLAY);
        assert_eq!((full["fullscreen"].clone(), full["full"]["position"].clone()), (json!(true), json!("1 of 4")));
        assert!(Spaces::demo("list").window.is_none());
    }

    /// #EDE-369: agent-spaces.express lays every tile's picture where the
    /// fold says (within a pixel) (the rect Take over drives through), and the
    /// full screen's picture under its bar.
    #[test]
    fn the_window_lays_its_pictures_where_take_over_drives() {
        let source = uicore_docs::doc(VIEW).expect(VIEW).source;
        let doc = ede_ui::compile_document(VIEW, source).unwrap_or_else(|e| panic!("{e:?}"));
        let document = ede_ui::validate_document(VIEW, &doc).expect("valid");
        let picture_frames = |s: &mut eui_core::surface::Surface, prefix: &str| -> Vec<(i32, i32, i32, i32)> {
            let mut m = eui_core::measure::FixedMeasure { sizes: Default::default(), wrap: true };
            let out = s.layout(&mut m);
            let mut found: Vec<(i32, i32, i32, i32)> = out
                .frames
                .iter()
                .filter(|f| s.layout_node(f.index).is_some_and(|n| n.id == prefix || n.id.starts_with(&format!("{prefix}.")) || n.id.starts_with(&format!("{prefix}#"))))
                .map(|f| (f.x.round() as i32, f.y.round() as i32, f.w.round() as i32, f.h.round() as i32))
                .collect();
            found.sort_by_key(|f| (f.1, f.0));
            found
        };
        for (count, w, h) in [(1, 1160, 860), (2, 1160, 860), (4, 1160, 860), (5, 1160, 860), (6, 1580, 832), (9, 1160, 860)] {
            let mut s = Spaces { list: (1..=count).map(|n| space(&format!("space-{n}"), &format!("s{n}"))).collect(), window: Some(SpacesWindow::default()), listed: Some(((w, h), false, 1.0)), ..Default::default() };
            for n in 1..=count {
                s.picture(&format!("space-{n}"), true, "data:image/png;base64,AA".into());
            }
            let feed = s.window_feed(&[], DISPLAY);
            let mut surface = document.surface(uicore_docs::factory_theme());
            surface.set_viewport(w as f32, h as f32, None);
            for (key, value) in feed.as_object().unwrap() {
                surface.set_data(&format!("/agentSpaces/{key}"), Some(value.clone())).unwrap();
            }
            let want: Vec<(i32, i32, i32, i32)> = s.grid(DISPLAY).rects.iter().map(|r| (r.x, r.y, r.width as i32, r.height as i32)).collect();
            // The document's grid splits the width in exact fractions, the fold floors: within a pixel.
            let got = picture_frames(&mut surface, "tile_picture_box");
            let near = got.len() == want.len() && got.iter().zip(&want).all(|(a, b)| (a.0 - b.0).abs() <= 1 && (a.1 - b.1).abs() <= 2 && (a.2 - b.2).abs() <= 1 && (a.3 - b.3).abs() <= 1);
            assert!(near, "{count} spaces in {w}×{h}: {got:?} vs {want:?}");
        }
        let mut s = spaces();
        s.open(Some("space-2"));
        s.listed = Some(((1920, 1080), true, 1.0));
        s.picture("space-2", true, "data:image/png;base64,AA".into());
        let mut surface = document.surface(uicore_docs::factory_theme());
        surface.set_viewport(1920.0, 1080.0, None);
        for (key, value) in s.window_feed(&[], DISPLAY).as_object().unwrap() {
            surface.set_data(&format!("/agentSpaces/{key}"), Some(value.clone())).unwrap();
        }
        let Some(Shown::Full(rect)) = s.shown(true, "space-2", DISPLAY) else { panic!("full screen") };
        assert_eq!(picture_frames(&mut surface, "full_picture"), [(rect.x, rect.y, rect.width as i32, rect.height as i32)]);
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
