//! #EXP-2024: the live view of an agent's space on Exponential Desktop: the
//! rows (`/spaces`), the computer-use tray (`/cuTray`) and #EDE-369's Agent
//! spaces window (`/agentSpaces`: its grid of live tiles and one space full
//! screen), pure projections of what the compositor lists and the session
//! rows the shell's accounts hold. Locked by
//! `packages/uicore/fixtures/spaces.json` (its `$comment` is the spec; the
//! TypeScript reference is `packages/uicore/src/spaces.ts`).

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::layout::shell_layout;

const SOURCE: &str = include_str!("../../../../../packages/uicore/fixtures/spaces.json");

fn fixture() -> &'static Value {
    static FIXTURE: OnceLock<Value> = OnceLock::new();
    FIXTURE.get_or_init(|| serde_json::from_str(SOURCE).expect("spaces.json"))
}

fn constant(key: &str) -> u32 {
    fixture()["constants"][key].as_u64().unwrap_or_else(|| panic!("spaces.json constants.{key}")) as u32
}

/// A space the compositor lists: its id (`space-<n>`) and its grant's session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceInput {
    pub id: String,
    pub session: String,
}

/// A session row one of the shell's signed-in accounts holds, its title
/// resolved from what this machine can read; `None` = no title can be read
/// (#EDE-194: a sealed title no keyring here opens and nothing else that
/// yields one; never session-title.json's `Untitled`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceSession {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub root_id: Option<String>,
}

/// One row of the list: the space, its session, the compositor's number,
/// the session's title (or `Agent space n`) and a child's chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceRow {
    pub id: String,
    pub session: String,
    pub number: Option<u64>,
    pub title: String,
    pub subtitle: Option<String>,
}

/// A space's number: the `n` of `space-<n>`, 1 to 15 digits (beyond that
/// it is no number: the TS twin's are exact to 15).
pub fn space_number(id: &str) -> Option<u64> {
    id.strip_prefix("space-").filter(|n| (1..=15).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit())).and_then(|n| n.parse().ok())
}

/// Trimmed of white space as both twins read it (Unicode's White_Space and
/// JavaScript's: U+FEFF too).
fn trimmed(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

fn untitled(id: &str, number: Option<u64>) -> String {
    let copy = fixture()["copy"]["untitled"].as_str().expect("spaces.json copy.untitled");
    copy.replace("{n}", &number.map_or_else(|| id.to_string(), |n| n.to_string()))
}

/// The list's rows in the order of the spaces' numbers.
pub fn space_rows(spaces: &[SpaceInput], sessions: &[SpaceSession]) -> Vec<SpaceRow> {
    let by_id: HashMap<&str, &SpaceSession> = sessions.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut rows: Vec<SpaceRow> = spaces
        .iter()
        .map(|space| {
            let number = space_number(&space.id);
            let session = by_id.get(space.session.as_str());
            let title = session.and_then(|s| s.title.as_deref()).map(trimmed).filter(|t| !t.is_empty()).map_or_else(|| untitled(&space.id, number), str::to_string);
            let subtitle = session
                .filter(|s| s.parent_id.as_deref().is_some_and(|p| !p.is_empty()))
                .and_then(|s| s.root_id.as_deref())
                .and_then(|root| by_id.get(root))
                .and_then(|root| root.title.as_deref())
                .map(trimmed)
                .filter(|t| !t.is_empty())
                .map(str::to_string);
            SpaceRow { id: space.id.clone(), session: space.session.clone(), number, title, subtitle }
        })
        .collect();
    rows.sort_by(|a, b| match (a.number, b.number) {
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.id.cmp(&b.id),
    });
    rows
}

/// A width and a height in logical px (or, for `pixels`, device px).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Extent {
    pub width: u32,
    pub height: u32,
}

/// The first display: its logical size and scale.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Display {
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

/// #EDE-369: the window's content box (logical px) and its display's scale.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpaceBox {
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

/// A picture's box in the window (logical px from the content's top left).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// #EDE-369: the grid of live tiles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceGrid {
    pub columns: u32,
    pub rows: u32,
    pub scroll: bool,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub tile: Extent,
    pub picture: Extent,
    pub pixels: Extent,
    pub rects: Vec<Rect>,
}

/// #EDE-369: one space full screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceFull {
    pub index: usize,
    pub count: usize,
    pub position: String,
    pub previous: Option<String>,
    pub next: Option<String>,
    pub picture: Rect,
    pub pixels: Extent,
}

fn constant_f64(key: &str) -> f64 {
    fixture()["constants"][key].as_f64().unwrap_or_else(|| panic!("spaces.json constants.{key}"))
}

/// #EDE-369: the size the Agent spaces window opens at on `display`.
pub fn space_window(display: Display) -> Extent {
    let layout = shell_layout();
    let window = &fixture()["constants"]["window"];
    let (w, h) = (window["width"].as_u64().unwrap_or(0) as u32, window["height"].as_u64().unwrap_or(0) as u32);
    let room_w = display.width.saturating_sub(2 * layout.panel_margin);
    let room_h = display.height.saturating_sub(layout.taskbar_height + 2 * layout.panel_margin);
    Extent { width: w.min(room_w), height: h.min(room_h) }
}

fn device(v: u32, scale: f64) -> u32 {
    (v as f64 * scale).round() as u32
}

/// #EDE-369: the grid of `count` live tiles in the window's `content`.
pub fn space_grid(count: usize, content: SpaceBox) -> SpaceGrid {
    let (pad, gap, border, footer, most) = (constant("gridPadding"), constant("gridGap"), constant("tileBorder"), constant("tileFooter"), constant("gridColumns"));
    let aspect = constant_f64("tileAspect");
    if count == 0 {
        return SpaceGrid { columns: 0, rows: 0, scroll: false, x: 0, y: 0, width: 0, height: 0, tile: Extent::default(), picture: Extent::default(), pixels: Extent::default(), rects: Vec::new() };
    }
    let room_w = content.width.saturating_sub(2 * pad);
    let room_h = content.height.saturating_sub(2 * pad);
    let count32 = count as u32;
    // (columns, rows, picture, tile, height) at `columns`.
    let sized = |columns: u32| {
        let width = room_w.saturating_sub((columns - 1) * gap) / columns;
        let inner = width.saturating_sub(2 * border);
        let picture = Extent { width: inner, height: (inner as f64 * aspect).round() as u32 };
        let rows = count32.div_ceil(columns);
        let tile = Extent { width, height: picture.height + footer + 2 * border };
        (columns, rows, picture, tile, rows * tile.height + (rows - 1) * gap)
    };
    let last = count32.min(most);
    let (columns, rows, picture, tile, height) = (1..=last).map(sized).find(|s| s.4 <= room_h).unwrap_or_else(|| sized(last));
    let scroll = height > room_h;
    let width = columns * tile.width + (columns - 1) * gap;
    let (x, y) = (pad as i32, pad as i32);
    let rects = if scroll {
        Vec::new()
    } else {
        (0..count32)
            .map(|i| Rect {
                x: x + ((i % columns) * (tile.width + gap) + border) as i32,
                y: y + ((i / columns) * (tile.height + gap) + border) as i32,
                width: picture.width,
                height: picture.height,
            })
            .collect()
    };
    let pixels = Extent { width: device(picture.width, content.scale), height: device(picture.height, content.scale) };
    SpaceGrid { columns, rows, scroll, x, y, width, height, tile, picture, pixels, rects }
}

/// #EDE-369: space `current` of `ids` (the rows' order) full screen in the
/// window's `content`; `None` = it is no longer listed.
pub fn space_full(ids: &[String], current: &str, content: SpaceBox) -> Option<SpaceFull> {
    let at = ids.iter().position(|id| id == current)?;
    let bar = constant("fullBar");
    let picture = Rect { x: 0, y: bar as i32, width: content.width, height: content.height.saturating_sub(bar) };
    Some(SpaceFull {
        index: at + 1,
        count: ids.len(),
        position: copy("position").replace("{i}", &(at + 1).to_string()).replace("{n}", &ids.len().to_string()),
        previous: at.checked_sub(1).map(|i| ids[i].clone()),
        next: ids.get(at + 1).cloned(),
        picture,
        pixels: Extent { width: device(picture.width, content.scale), height: device(picture.height, content.scale) },
    })
}

/// #EDE-266: who drives a space (the compositor's `control`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SpaceControl {
    #[default]
    Agent,
    Paused,
    Person,
}

impl SpaceControl {
    fn key(self) -> &'static str {
        match self {
            SpaceControl::Agent => "agent",
            SpaceControl::Paused => "paused",
            SpaceControl::Person => "person",
        }
    }
}

/// A trace line of the holder's session feed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceLine {
    pub title: String,
    pub icon: String,
    pub status: String,
}

/// An entry of the holder's `sessions` feed: the chat `id`, its working
/// sessions (`stop`) and their `trace`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraySession {
    pub id: String,
    #[serde(default)]
    pub stop: Vec<String>,
    #[serde(default)]
    pub trace: Vec<TraceLine>,
}

/// What the computer-use tray folds (`cuTray`'s input).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayInput {
    pub rows: Vec<SpaceRow>,
    #[serde(default)]
    pub selected: Option<String>,
    #[serde(default)]
    pub controls: HashMap<String, SpaceControl>,
    #[serde(default)]
    pub sessions: Vec<TraySession>,
    /// #EDE-340: the chats' runs in force (one per root and permission, the
    /// compositor's order).
    #[serde(default)]
    pub screens: Vec<ScreenInput>,
    /// #EDE-340: the chats that read without a run, first read first.
    #[serde(default)]
    pub reads: Vec<ReadInput>,
    /// #EDE-340: the stopped chats (the grants service's holds), oldest first.
    #[serde(default)]
    pub stopped: Vec<StoppedInput>,
}

/// #EDE-340: a chat's run in force, by its pinned root; `title` as the shell
/// resolved it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenInput {
    pub session: String,
    #[serde(default)]
    pub title: Option<String>,
    pub permission: String,
}

/// #EDE-340: a chat's newest read without a run (`at` = `HH:MM`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadInput {
    pub session: String,
    #[serde(default)]
    pub title: Option<String>,
    pub permission: String,
    pub at: String,
}

/// #EDE-340: a chat's row in the permissions group, with Stop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayScreen {
    pub session: String,
    pub short: String,
    pub title: String,
    pub subtitle: String,
    pub stop: TrayAction,
}

/// #EDE-340: a stopped chat, by its pinned root.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoppedInput {
    pub session: String,
    #[serde(default)]
    pub title: Option<String>,
}

/// #EDE-340: a stopped chat's row; its Allow again is the compositor's
/// (Tier A), so the shell leaves the place empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayStopped {
    pub session: String,
    pub short: String,
    pub title: String,
    pub subtitle: String,
    pub allow: Sealed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sealed {
    pub sealed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayAction {
    pub label: String,
    pub icon: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayState {
    pub label: String,
    pub icon: String,
    pub variant: String,
}

/// #EDE-369: a space's tile (the window's grid, its full screen, the tray's selection).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceTile {
    pub id: String,
    pub session: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub control: SpaceControl,
    pub state: TrayState,
    pub now: Option<String>,
    pub pause: Option<TrayAction>,
    pub take: TrayAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraySelected {
    #[serde(flatten)]
    pub tile: SpaceTile,
    pub trace: Vec<TraceLine>,
    pub open: TrayAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayRow {
    #[serde(flatten)]
    pub row: SpaceRow,
    pub selected: bool,
}

/// The computer-use tray: its popup and its applet menu (a Menu's items).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tray {
    pub count: usize,
    pub shown: bool,
    pub badge: String,
    pub list: bool,
    pub rows: Vec<TrayRow>,
    pub selected: Option<TraySelected>,
    pub menu: Vec<Value>,
    pub screens: Vec<TrayScreen>,
    pub stopped: Vec<TrayStopped>,
    /// Danny's Stop sentence at the group's head, while it has a row.
    pub scope: Option<String>,
}

fn copy(key: &str) -> String {
    fixture()["copy"][key].as_str().unwrap_or_else(|| panic!("spaces.json copy.{key}")).to_string()
}

fn tray_action(key: &str) -> TrayAction {
    let icon = fixture()["constants"]["trayIcons"][key].as_str().unwrap_or_else(|| panic!("spaces.json trayIcons.{key}"));
    TrayAction { label: copy(key), icon: icon.to_string(), value: key.to_string() }
}

/// The holder's steps of a row's session: its entry's last `trayTrace` lines.
fn trace_of(row: &SpaceRow, sessions: &[TraySession]) -> Vec<TraceLine> {
    let keep = constant("trayTrace") as usize;
    sessions.iter().find(|s| s.id == row.session || s.stop.contains(&row.session)).map(|e| e.trace[e.trace.len().saturating_sub(keep)..].to_vec()).unwrap_or_default()
}

fn tile_of(row: &SpaceRow, input: &TrayInput) -> SpaceTile {
    let control = input.controls.get(&row.id).copied().unwrap_or_default();
    let now = trace_of(row, &input.sessions).iter().rev().find(|line| line.status == "running").map(|line| line.title.clone());
    let key = control.key();
    let constants = &fixture()["constants"];
    let state = TrayState {
        label: copy(key),
        icon: constants["trayIcons"][key].as_str().unwrap_or_default().to_string(),
        variant: constants["trayVariants"][key].as_str().unwrap_or_default().to_string(),
    };
    SpaceTile {
        id: row.id.clone(),
        session: row.session.clone(),
        title: row.title.clone(),
        subtitle: row.subtitle.clone(),
        control,
        state,
        now,
        pause: match control {
            SpaceControl::Agent => Some(tray_action("pause")),
            SpaceControl::Paused => Some(tray_action("resume")),
            SpaceControl::Person => None,
        },
        take: tray_action(if control == SpaceControl::Person { "handBack" } else { "takeOver" }),
    }
}

/// #EDE-369: every space's tile in the rows' order (`selected` is not read).
pub fn space_tiles(input: &TrayInput) -> Vec<SpaceTile> {
    input.rows.iter().map(|row| tile_of(row, input)).collect()
}

/// #EDE-266: the computer-use tray (`cuTray`).
pub fn cu_tray(input: &TrayInput) -> Tray {
    let rows = &input.rows;
    let pick = rows.iter().find(|r| Some(&r.id) == input.selected.as_ref()).or(rows.first());
    let count = rows.len();
    let badge = match count {
        0 => String::new(),
        1 => copy("spaceOne"),
        n => copy("spaceMany").replace("{n}", &n.to_string()),
    };
    let selected = pick.map(|pick| TraySelected { tile: tile_of(pick, input), trace: trace_of(pick, &input.sessions), open: tray_action("open") });
    let item = |a: &TrayAction| serde_json::json!({"label": a.label, "value": a.value, "icon": a.icon});
    let mut menu = match &selected {
        None => Vec::new(),
        Some(s) => {
            let mut menu = vec![item(&s.open)];
            menu.extend(s.tile.pause.as_ref().map(item));
            menu.push(item(&s.tile.take));
            menu.push(serde_json::json!({"kind": "separator"}));
            let mut stop = item(&tray_action("stop"));
            stop["destructive"] = Value::Bool(true);
            menu.push(stop);
            menu
        }
    };
    // #EDE-340: the permissions group, one row per chat (its pinned root):
    // the runs, then the chats that only read, then the stopped chats.
    let title = |t: &Option<String>| t.as_deref().map(trimmed).filter(|t| !t.is_empty()).map_or_else(|| copy("chatUntitled"), str::to_string);
    let short = |s: &str| s.chars().take(8).collect::<String>();
    let mut screens: Vec<TrayScreen> = Vec::new();
    let runs = input.screens.iter().map(|s| (&s.session, &s.title, if s.permission == "voiceScreenRead" { copy("screenReads") } else { copy("screenAllowed") }));
    let reads = input.reads.iter().map(|r| (&r.session, &r.title, copy(if r.permission == "voiceScreenRead" { "readVoice" } else { "readMemory" }).replace("{time}", &r.at)));
    for (session, t, subtitle) in runs.chain(reads) {
        if input.stopped.iter().any(|s| &s.session == session) || screens.iter().any(|s| &s.session == session) {
            continue;
        }
        screens.push(TrayScreen { session: session.clone(), short: short(session), title: title(t), subtitle, stop: TrayAction { value: "takeBack".into(), ..tray_action("stop") } });
    }
    if !screens.is_empty() && !menu.is_empty() {
        menu.push(serde_json::json!({"kind": "separator"}));
    }
    for s in &screens {
        menu.push(serde_json::json!({"label": s.stop.label, "value": format!("takeBack:{}", s.session), "icon": s.stop.icon, "destructive": true, "detail": s.title}));
    }
    let stopped: Vec<TrayStopped> = input.stopped.iter().map(|s| TrayStopped { session: s.session.clone(), short: short(&s.session), title: title(&s.title), subtitle: copy("stopped"), allow: Sealed { sealed: true } }).collect();
    let group = !screens.is_empty() || !stopped.is_empty();
    let rows = rows.iter().map(|r| TrayRow { row: r.clone(), selected: selected.as_ref().is_some_and(|s| s.tile.id == r.id) }).collect();
    Tray { count, shown: count > 0 || group, badge, list: count > 1, rows, selected, menu, screens, stopped, scope: group.then(|| copy("stopScope")) }
}
