//! #AOS-26: the desktop's icons: Home, Trash, the mounted drives and what
//! lies in the desktop folder, on a grid over the primary display.
//!
//! One transparent layer surface on the `bottom` layer (over the ground,
//! under the windows), as large as the work area. The desktop's widgets
//! stand in the same area: the cells under one hold no icon, and the
//! surface takes no input there, so a widget keeps its own clicks. An icon
//! stays where the person put it (`shell.json` `desktopIconPlaces`); one
//! whose place is gone for now (a smaller display, a widget on it) stands
//! on the first free cell and goes back later.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
};

use eui_core::theme::{Mode, ResolvedTheme};
use eui_gpui::paint::parts::theme_color;
use gpui::{
    div, img,
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
    point, prelude::*, px, size, AnyWindowHandle, App, Bounds, Context, DragMoveEvent, Entity, ExternalDragPayload, ExternalPaths, FileDragPaths, FocusHandle, Hsla, InputEvent as _, KeyDownEvent, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels, Point, Subscription, TextRun, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
};
use gpui_component::input::{Input, InputEvent, InputState};
use serde_json::{json, Value};
use uicore_data::apps;

use crate::{desktop_files, mime, settings, SharedShell};

/// A cell's size, a tile's in it, the first cell's corner, an icon's side.
const CELL: (f32, f32) = (120.0, 112.0);
const TILE: (f32, f32) = (112.0, 104.0);
const ORIGIN: (f32, f32) = (24.0, 20.0);
const ICON: f32 = 48.0;
/// The rename field reaches past its tile.
const FIELD: f32 = 208.0;

/// A column and a row, from the top left.
pub type Cell = (i32, i32);
/// x, y, width, height in the surface.
pub type Rect = (f32, f32, f32, f32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Home,
    Trash,
    Drive { volume: String },
    Folder,
    File,
    /// An executable desktop entry: opening it starts the app.
    Launcher { exec: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// What its place is kept under.
    pub key: String,
    pub name: String,
    pub path: PathBuf,
    pub kind: Kind,
    pub icon: Option<PathBuf>,
}

impl Entry {
    /// Something in the desktop folder, to rename, move or throw away.
    pub fn is_file(&self) -> bool {
        matches!(self.kind, Kind::Folder | Kind::File | Kind::Launcher { .. })
    }

    /// Files dropped on it go into it.
    fn takes_files(&self) -> bool {
        !matches!(self.kind, Kind::File | Kind::Launcher { .. })
    }

    fn glyph(&self) -> &'static str {
        match self.kind {
            Kind::Home => "icons/house.svg",
            Kind::Trash => "icons/trash-2.svg",
            Kind::Drive { .. } => "icons/hard-drive.svg",
            Kind::Folder => "icons/folder.svg",
            Kind::File | Kind::Launcher { .. } => "icons/file-text.svg",
        }
    }
}

pub fn file_key(name: &str) -> String {
    format!("file:{name}")
}

/// What Desktop settings switches (`shell.json` `desktopIcons`), all on by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub icons: bool,
    pub home: bool,
    pub trash: bool,
    pub drives: bool,
}

impl Shown {
    pub fn of(saved: &Value) -> Self {
        let on = |key: &str| saved["desktopIcons"][key].as_bool().unwrap_or(true);
        Self { icons: on("icons"), home: on("home"), trash: on("trash"), drives: on("drives") }
    }

    pub fn json(&self) -> Value {
        json!({"icons": self.icons, "home": self.home, "trash": self.trash, "drives": self.drives})
    }

    /// The switch `key` flipped to `on`; `false` = there is no such switch.
    pub fn set(&mut self, key: &str, on: bool) -> bool {
        let field = match key {
            "icons" => &mut self.icons,
            "home" => &mut self.home,
            "trash" => &mut self.trash,
            "drives" => &mut self.drives,
            _ => return false,
        };
        *field = on;
        true
    }
}

pub fn places_of(saved: &Value) -> HashMap<String, Cell> {
    let places = saved["desktopIconPlaces"].as_object().into_iter().flatten();
    places.filter_map(|(k, v)| Some((k.clone(), (v[0].as_i64()?.try_into().ok()?, v[1].as_i64()?.try_into().ok()?)))).collect()
}

/// The cells of an area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grid {
    pub cols: i32,
    pub rows: i32,
}

impl Grid {
    pub fn of((w, h): (f32, f32)) -> Self {
        let fit = |room: f32, origin: f32, cell: f32, tile: f32| (((room - origin - tile) / cell).floor() as i32 + 1).max(1);
        Self { cols: fit(w, ORIGIN.0, CELL.0, TILE.0), rows: fit(h, ORIGIN.1, CELL.1, TILE.1) }
    }

    fn has(&self, (c, r): Cell) -> bool {
        (0..self.cols).contains(&c) && (0..self.rows).contains(&r)
    }

    /// The cell at a point, the nearest one off the grid.
    pub fn at(&self, (x, y): (f32, f32)) -> Cell {
        let of = |v: f32, origin: f32, cell: f32, count: i32| (((v - origin) / cell).floor() as i32).clamp(0, count - 1);
        (of(x, ORIGIN.0, CELL.0, self.cols), of(y, ORIGIN.1, CELL.1, self.rows))
    }

    /// Every cell, down the columns.
    fn cells(self) -> impl Iterator<Item = Cell> {
        (0..self.cols).flat_map(move |c| (0..self.rows).map(move |r| (c, r)))
    }

    /// The cells a widget's rectangle reaches into.
    pub fn reserved(self, widgets: &[Rect]) -> HashSet<Cell> {
        self.cells().filter(|c| widgets.iter().any(|w| meet(tile(*c), *w))).collect()
    }
}

/// A cell's tile.
pub fn tile((c, r): Cell) -> Rect {
    (ORIGIN.0 + c as f32 * CELL.0, ORIGIN.1 + r as f32 * CELL.1, TILE.0, TILE.1)
}

fn meet(a: Rect, b: Rect) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

/// Where each of `keys` stands: on its own place, else on the first free
/// cell down the columns. `None` = the grid is full.
pub fn arrange(keys: &[String], places: &HashMap<String, Cell>, grid: Grid, reserved: &HashSet<Cell>) -> Vec<Option<Cell>> {
    let mut taken: HashSet<Cell> = HashSet::new();
    let mut cells: Vec<Option<Cell>> = keys.iter().map(|k| places.get(k).copied().filter(|c| grid.has(*c) && !reserved.contains(c) && taken.insert(*c))).collect();
    let mut free = grid.cells().filter(|c| !reserved.contains(c) && !taken.contains(c)).collect::<Vec<_>>().into_iter();
    for cell in cells.iter_mut().filter(|c| c.is_none()) {
        *cell = free.next();
    }
    cells
}

/// The cells of `moving` shifted by `by`; one that is off the grid, under a
/// widget or taken by an icon that stays goes to the nearest free one.
pub fn moved(moving: &[Cell], staying: &HashSet<Cell>, by: Cell, grid: Grid, reserved: &HashSet<Cell>) -> Vec<Cell> {
    let mut taken = staying.clone();
    moving
        .iter()
        .map(|&(c, r)| {
            let want = (c + by.0, r + by.1);
            let away = |at: &Cell| (at.0 - want.0).pow(2) + (at.1 - want.1).pow(2);
            let to = grid.cells().filter(|at| !taken.contains(at) && !reserved.contains(at)).min_by_key(away).unwrap_or((c, r));
            taken.insert(to);
            to
        })
        .collect()
}

/// The next icon from `at` in the direction of an arrow key.
pub fn neighbour(at: Cell, cells: &[Option<Cell>], key: &str) -> Option<usize> {
    let ahead = |c: Cell| match key {
        "left" => (at.0 - c.0, (at.1 - c.1).abs()),
        "right" => (c.0 - at.0, (at.1 - c.1).abs()),
        "up" => (at.1 - c.1, (at.0 - c.0).abs()),
        "down" => (c.1 - at.1, (at.0 - c.0).abs()),
        _ => (0, 0),
    };
    let found = cells.iter().enumerate().filter_map(|(i, c)| Some((i, ahead((*c)?)))).filter(|(_, (along, _))| *along > 0);
    // Straight on before sideways.
    found.min_by_key(|(_, (along, aside))| along + aside * 4).map(|(i, _)| i)
}

/// `area` without `holes`, as rectangles (the surface's input region).
pub fn without((w, h): (f32, f32), holes: &[Rect]) -> Vec<Rect> {
    let mut ys: Vec<f32> = holes.iter().flat_map(|r| [r.1, r.1 + r.3]).chain([0.0, h]).map(|y| y.clamp(0.0, h)).collect();
    ys.sort_by(f32::total_cmp);
    ys.dedup();
    let mut out = Vec::new();
    for band in ys.windows(2) {
        let (top, bottom) = (band[0], band[1]);
        let mut cuts: Vec<(f32, f32)> = holes.iter().filter(|r| r.1 < bottom && r.1 + r.3 > top).map(|r| (r.0.max(0.0), (r.0 + r.2).min(w))).collect();
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut x = 0.0;
        for (from, to) in cuts {
            if from > x {
                out.push((x, top, from - x, bottom - top));
            }
            x = x.max(to);
        }
        if x < w {
            out.push((x, top, w - x, bottom - top));
        }
    }
    out
}

/// The letters a rename selects: the name without its extension.
pub fn stem_len(name: &str, folder: bool) -> usize {
    match name.rfind('.') {
        Some(at) if at > 0 && !folder => {
            // `.tar.gz` is one extension.
            if name[..at].ends_with(".tar") && at > 4 { at - 4 } else { at }
        }
        _ => name.len(),
    }
}

/// Where `from` stands once it is called `name`, or what is wrong with that
/// name: none at all, no file's, or one that is there already.
fn renamed(from: &Path, name: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Type a name.".into());
    }
    if name == "." || name == ".." || name.contains(['/', '\0']) {
        return Err(format!("“{name}” can't be a name."));
    }
    let to = from.with_file_name(name);
    if to != from && std::fs::symlink_metadata(&to).is_ok() {
        return Err(format!("“{name}” is already there."));
    }
    Ok(to)
}

/// Renames `from` to `name` in its folder; never over a file that is there.
pub fn rename(from: &Path, name: &str) -> Result<PathBuf, String> {
    let to = renamed(from, name)?;
    if to == from {
        return Ok(to);
    }
    std::fs::rename(from, &to).map_err(|e| e.to_string())?;
    Ok(to)
}

/// The preview a file manager made of the file already (the thumbnail
/// specification's cache); the shell makes none itself.
fn thumbnail(path: &Path) -> Option<PathBuf> {
    use md5::{Digest as _, Md5};
    let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| crate::settings_pages::home().join(".cache")).join("thumbnails");
    let digest = Md5::digest(desktop_files::file_uri(path).as_bytes());
    let name = format!("{}.png", digest.iter().map(|b| format!("{b:02x}")).collect::<String>());
    let made = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let changed = made(path)?;
    ["large", "normal", "x-large"].into_iter().map(|d| cache.join(d).join(&name)).find(|p| made(p).is_some_and(|at| at >= changed))
}

fn icon_named(names: &[String]) -> Option<PathBuf> {
    thread_local!(static FOUND: std::cell::RefCell<HashMap<String, Option<PathBuf>>> = Default::default());
    names.iter().find_map(|n| {
        if let Some(known) = FOUND.with_borrow(|f| f.get(n).cloned()) {
            return known;
        }
        let found = apps::icon_file(n);
        FOUND.with_borrow_mut(|f| f.insert(n.clone(), found.clone()));
        found
    })
}

fn entry_of(path: PathBuf) -> Option<Entry> {
    use std::os::unix::fs::PermissionsExt as _;
    let name = path.file_name()?.to_string_lossy().into_owned();
    if name.starts_with('.') || name.ends_with('~') {
        return None;
    }
    let key = file_key(&name);
    if path.is_dir() {
        return Some(Entry { key, name, icon: icon_named(&["folder".into()]), kind: Kind::Folder, path });
    }
    // Only an entry the person made executable starts an app: a downloaded
    // one is a text file like any other.
    let runs = name.ends_with(".desktop") && std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() < 1 << 20 && m.permissions().mode() & 0o100 != 0);
    if runs {
        if let Some(apps::Parsed::Shown(app)) = std::fs::read_to_string(&path).ok().map(|t| apps::parse(&name, &t, "")) {
            return Some(Entry { key, name: app.name, icon: app.icon, kind: Kind::Launcher { exec: app.exec }, path });
        }
    }
    let icon = thumbnail(&path).or_else(|| icon_named(&mime::icon_names(&mime::of(&path))));
    Some(Entry { key, name, icon, kind: Kind::File, path })
}

fn trash_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| crate::settings_pages::home().join(".local/share")).join("Trash/files")
}

/// What the desktop shows: Home, Trash and the drives (`removable` =
/// `/services/disks/removable`), then the folder's folders and files by name.
pub fn scan(dir: &Path, shown: Shown, removable: &Value) -> Vec<Entry> {
    let mut entries = Vec::new();
    if shown.home {
        entries.push(Entry { key: "home".into(), name: "Home".into(), path: crate::settings_pages::home(), kind: Kind::Home, icon: icon_named(&["user-home".into(), "folder".into()]) });
    }
    if shown.trash {
        let full = std::fs::read_dir(trash_dir()).is_ok_and(|mut d| d.next().is_some());
        let names: &[String] = &if full { vec!["user-trash-full".into(), "user-trash".into()] } else { vec!["user-trash".into()] };
        entries.push(Entry { key: "trash".into(), name: "Trash".into(), path: trash_dir(), kind: Kind::Trash, icon: icon_named(names) });
    }
    if shown.drives {
        for d in removable.as_array().into_iter().flatten() {
            let (Some(volume), Some(name), Some(at)) = (d["volume"].as_str(), d["name"].as_str(), d["mountPoint"].as_str()) else { continue };
            entries.push(Entry { key: format!("drive:{at}"), name: name.into(), path: at.into(), kind: Kind::Drive { volume: volume.into() }, icon: icon_named(&["drive-removable-media".into(), "drive-harddisk-usb".into(), "drive-harddisk".into()]) });
        }
    }
    let mut files: Vec<Entry> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| entry_of(e.path())).collect();
    files.sort_by_key(|e| (e.kind != Kind::Folder, e.name.to_lowercase(), e.key.clone()));
    entries.extend(files);
    entries
}

/// The goldens' desktop (`EDE_SHELL_DEMO_ICONS=1`), without a theme's pictures.
fn demo_entries() -> Vec<Entry> {
    let e = |name: &str, kind: Kind| Entry { key: file_key(name), name: name.into(), path: PathBuf::from("/home/alex/Desktop").join(name), kind, icon: None };
    vec![
        Entry { key: "home".into(), ..e("Home", Kind::Home) },
        Entry { key: "trash".into(), ..e("Trash", Kind::Trash) },
        Entry { key: "drive:/media/ssd".into(), ..e("Archive SSD", Kind::Drive { volume: String::new() }) },
        e("Projects", Kind::Folder),
        e("Screenshots", Kind::Folder),
        e("Field notes.txt", Kind::File),
        e("Summer exhibition floor plan.pdf", Kind::File),
    ]
}

fn demo_shown() -> bool {
    std::env::var("EDE_SHELL_DEMO_ICONS").is_ok_and(|v| v == "1")
}

/// The menu of the selected icons (`value`s are `file:<what>`); `openers` =
/// the apps for a single file, (id, name).
pub fn menu(selected: &[&Entry], openers: &[(String, String)], can_paste: bool) -> Value {
    let one = (selected.len() == 1).then(|| selected[0]);
    let files = selected.iter().all(|e| e.is_file());
    let mut items = vec![json!({"label": "Open", "value": "file:open", "icon": "ui-external-link"})];
    if one.is_some_and(|e| e.kind == Kind::File) && !openers.is_empty() {
        let apps: Vec<Value> = openers.iter().map(|(id, name)| json!({"label": name, "value": format!("file:with:{id}")})).collect();
        items.push(json!({"kind": "submenu", "label": "Open with", "icon": "nav-apps", "items": apps}));
    }
    if files {
        items.push(json!({"kind": "separator"}));
        items.push(json!({"label": "Cut", "value": "file:cut", "icon": "scissors"}));
        items.push(json!({"label": "Copy", "value": "file:copy", "icon": "ui-copy"}));
        if one.is_some_and(|e| e.kind == Kind::Folder) {
            items.push(json!({"label": "Paste into folder", "value": "file:paste", "icon": "clipboard-list", "disabled": !can_paste}));
        }
        if one.is_some_and(|e| !matches!(e.kind, Kind::Launcher { .. })) {
            items.push(json!({"label": "Rename", "value": "file:rename", "icon": "ui-edit"}));
        }
        items.push(json!({"label": "Move to trash", "value": "file:trash", "icon": "ui-delete"}));
    }
    if one.is_some_and(|e| matches!(e.kind, Kind::Drive { .. })) {
        items.push(json!({"kind": "separator"}));
        items.push(json!({"label": "Eject", "value": "file:eject", "icon": "upload"}));
    }
    if !selected.iter().any(|e| e.kind == Kind::Trash) {
        items.push(json!({"kind": "separator"}));
        items.push(json!({"label": "Properties", "value": "file:properties", "icon": "ui-info"}));
    }
    Value::Array(items)
}

/// What the surface was opened and filled for.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    output: (i32, i32, i32, i32),
    shown: Shown,
    widgets: Vec<Rect>,
    removable: Value,
}

/// The shell's handle on the icons.
#[derive(Default)]
pub struct Icons {
    seen: Option<Seen>,
    open: Option<(AnyWindowHandle, Entity<View>)>,
    /// Bumped by every scan: an older one's answer is dropped.
    scan: u64,
    watch: Vec<ede_ui::Watcher>,
    watched: Option<PathBuf>,
    /// The file to rename once it is there (a folder just made).
    rename: Option<String>,
}

#[derive(Clone, Copy)]
struct Colours {
    ink: Hsla,
    fill: Hsla,
    line: Hsla,
    field: Hsla,
}

impl Colours {
    fn of(theme: &ResolvedTheme) -> Self {
        let of = |name: &str, or: u32| theme_color(Some(theme), Mode::Dark, name).unwrap_or_else(|| gpui::rgb(or).into());
        Self { ink: of("foreground", 0xf2f2f4), fill: of("primary", 0xededf0), line: of("ring", 0xa1a1aa), field: of("popover", 0x18181b) }
    }
}

struct Renaming {
    key: String,
    input: Entity<InputState>,
    /// Why Enter did not take the name typed; gone with the next key.
    wrong: Option<String>,
    _events: Subscription,
}

/// The dragged icons are the view's selection.
struct Dragged;

/// What follows the pointer over the desktop.
struct Ghost {
    icon: Option<PathBuf>,
    glyph: &'static str,
    ink: Hsla,
    count: usize,
    offset: Point<Pixels>,
}

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let more = (self.count > 1).then(|| div().absolute().top_0().right_0().px_1().rounded_md().bg(gpui::black().opacity(0.7)).text_color(gpui::white()).text_xs().child(self.count.to_string()));
        div().pl(self.offset.x - px(ICON / 2.0)).pt(self.offset.y - px(ICON / 2.0)).child(div().relative().opacity(0.8).child(picture(self.icon.as_deref(), self.glyph, self.ink)).children(more))
    }
}

fn picture(icon: Option<&Path>, glyph: &'static str, ink: Hsla) -> gpui::AnyElement {
    match icon {
        Some(path) => img(path.to_path_buf()).size(px(ICON)).object_fit(ObjectFit::Contain).into_any_element(),
        None => gpui_component::Icon::empty().path(glyph).size(px(ICON)).text_color(ink).into_any_element(),
    }
}

pub struct View {
    shell: SharedShell,
    entries: Vec<Entry>,
    cells: Vec<Option<Cell>>,
    places: HashMap<String, Cell>,
    area: (f32, f32),
    widgets: Vec<Rect>,
    selected: HashSet<String>,
    /// The icon the arrows go on from.
    current: Option<String>,
    /// The band's start and end.
    band: Option<(Point<Pixels>, Point<Pixels>)>,
    /// Where the button went down on an icon, and whether it was selected already.
    pressed: Option<(Point<Pixels>, bool)>,
    renaming: Option<Renaming>,
    /// Each name as it was broken into lines.
    labels: HashMap<String, Vec<String>>,
    /// The names' size ([`NAME`], larger with large text, #AOS-15).
    name: f32,
    focus: FocusHandle,
    colours: Colours,
}

impl View {
    fn grid(&self) -> Grid {
        Grid::of(self.area)
    }

    fn reserved(&self) -> HashSet<Cell> {
        self.grid().reserved(&self.widgets)
    }

    fn hit(&self, at: Point<Pixels>) -> Option<usize> {
        let at = (f32::from(at.x), f32::from(at.y), 0.1, 0.1);
        self.cells.iter().position(|c| c.is_some_and(|c| meet(tile(c), at)))
    }

    fn selection(&self) -> Vec<&Entry> {
        self.entries.iter().filter(|e| self.selected.contains(&e.key)).collect()
    }

    fn select_only(&mut self, key: Option<String>) {
        self.selected = key.iter().cloned().collect();
        self.current = key;
    }

    /// The entries as they are now; each stays on its cell.
    fn fill(&mut self, entries: Vec<Entry>, cx: &mut Context<Self>) {
        self.labels.retain(|name, _| entries.iter().any(|e| e.name == *name));
        self.entries = entries;
        self.settle();
        let there: HashSet<&String> = self.entries.iter().map(|e| &e.key).collect();
        self.selected.retain(|k| there.contains(k));
        if self.renaming.as_ref().is_some_and(|r| !there.contains(&r.key)) {
            self.renaming = None;
        }
        cx.notify();
    }

    /// Lays the icons out. One without a place of its own keeps the cell it
    /// got, so nothing jumps when another icon comes or goes.
    fn settle(&mut self) {
        let keys: Vec<String> = self.entries.iter().map(|e| e.key.clone()).collect();
        self.cells = arrange(&keys, &self.places, self.grid(), &self.reserved());
        let mut new = false;
        for (key, cell) in keys.into_iter().zip(&self.cells) {
            if let (Some(cell), false) = (cell, self.places.contains_key(&key)) {
                self.places.insert(key, *cell);
                new = true;
            }
        }
        if new {
            self.save();
        }
    }

    /// The places, without those of files that are gone (a drive's stay).
    fn save(&mut self) {
        let there: HashSet<&String> = self.entries.iter().map(|e| &e.key).collect();
        self.places.retain(|k, _| there.contains(k) || !k.starts_with("file:"));
        if !self.shell.borrow().demo {
            settings::persist_shell(json!({"desktopIconPlaces": self.places.iter().map(|(k, c)| (k.clone(), json!([c.0, c.1]))).collect::<serde_json::Map<_, _>>()}));
        }
    }

    fn mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let hit = self.hit(ev.position).map(|i| self.entries[i].key.clone());
        if self.renaming.as_ref().is_some_and(|r| hit.as_ref() == Some(&r.key)) {
            return;
        }
        self.rename_done(true, window, cx);
        window.focus(&self.focus, cx);
        let adds = ev.modifiers.control || ev.modifiers.shift;
        match (ev.button, hit) {
            (MouseButton::Left, Some(key)) => {
                let was = self.selected.contains(&key);
                if ev.click_count == 2 && !adds {
                    self.select_only(Some(key));
                    self.pressed = None;
                    self.act("open", cx);
                } else if adds && was {
                    self.selected.remove(&key);
                } else {
                    if !adds && !was {
                        self.selected.clear();
                    }
                    self.selected.insert(key.clone());
                    self.current = Some(key);
                    self.pressed = Some((ev.position, was && !adds));
                }
            }
            (MouseButton::Left, None) => {
                if !adds {
                    self.select_only(None);
                }
                self.pressed = None;
                self.band = Some((ev.position, ev.position));
            }
            (MouseButton::Right, hit) => {
                match &hit {
                    Some(key) if self.selected.contains(key) => {}
                    _ => self.select_only(hit.clone()),
                }
                let shell = self.shell.clone();
                let at = (f32::from(ev.position.x) as i32, f32::from(ev.position.y) as i32);
                // After this update: the menu reads the selection.
                cx.defer(move |cx| open_menu(&shell, hit.is_some(), at, cx));
            }
            _ => {}
        }
        cx.notify();
    }

    fn mouse_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some((from, to)) = self.band.as_mut() else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.band = None;
        } else {
            *to = ev.position;
            let band = band_rect(*from, *to);
            // Ctrl keeps what was selected before the band.
            if !ev.modifiers.control && !ev.modifiers.shift {
                self.selected.clear();
            }
            for (e, cell) in self.entries.iter().zip(&self.cells) {
                if cell.is_some_and(|c| meet(tile(c), band)) {
                    self.selected.insert(e.key.clone());
                }
            }
        }
        cx.notify();
    }

    fn mouse_up(&mut self, ev: &MouseUpEvent, cx: &mut Context<Self>) {
        self.band = None;
        // A press on one of several selected icons that dragged nothing picks that one.
        if let Some((at, true)) = self.pressed.take() {
            let near = (ev.position.x - at.x).abs() < px(3.0) && (ev.position.y - at.y).abs() < px(3.0);
            if let (true, Some(i)) = (near, self.hit(ev.position)) {
                self.select_only(Some(self.entries[i].key.clone()));
            }
        }
        cx.notify();
    }

    /// The selected icons dropped at `at`: into a folder, the trash or a
    /// drive, else to new places.
    fn dropped(&mut self, at: Point<Pixels>, keys: Modifiers, cx: &mut Context<Self>) {
        let from = self.pressed.take().map(|(p, _)| p);
        let onto = self.hit(at).map(|i| self.entries[i].clone()).filter(|e| !self.selected.contains(&e.key));
        if let Some(onto) = onto.filter(Entry::takes_files) {
            let files: Vec<PathBuf> = self.selection().into_iter().filter(|e| e.is_file()).map(|e| e.path.clone()).collect();
            // To another disk a drop copies, as file managers do; Ctrl copies, Shift moves.
            let cut = match (keys.control, keys.shift) {
                (true, false) => false,
                (false, true) => true,
                _ => !matches!(onto.kind, Kind::Drive { .. }),
            };
            return self.give(&onto, files, cut, cx);
        }
        let Some(from) = from else { return };
        let grid = self.grid();
        let (a, b) = (grid.at((f32::from(from.x), f32::from(from.y))), grid.at((f32::from(at.x), f32::from(at.y))));
        let by = (b.0 - a.0, b.1 - a.1);
        if by == (0, 0) {
            return;
        }
        let (mut keys, mut cells, mut staying) = (Vec::new(), Vec::new(), HashSet::new());
        for (e, cell) in self.entries.iter().zip(&self.cells) {
            match cell {
                Some(cell) if self.selected.contains(&e.key) => {
                    keys.push(e.key.clone());
                    cells.push(*cell);
                }
                Some(cell) => drop(staying.insert(*cell)),
                None => {}
            }
        }
        let to = moved(&cells, &staying, by, grid, &self.reserved());
        self.places.extend(keys.into_iter().zip(to));
        self.settle();
        self.save();
        cx.notify();
    }

    /// Files given to `onto` (or, `None`, to the desktop folder) by a drop.
    fn give(&mut self, onto: &Entry, files: Vec<PathBuf>, cut: bool, cx: &mut Context<Self>) {
        if files.is_empty() {
            return;
        }
        let (shell, kind, dir) = (self.shell.clone(), onto.kind.clone(), onto.path.clone());
        cx.defer(move |cx| match kind {
            Kind::Trash => trash(&shell, files, cx),
            _ => put(&shell, dir, files, cut, cx),
        });
    }

    /// Files of another app over `at`: within one disk they would be moved,
    /// else copied; Ctrl copies, Shift moves (the compositor's choice).
    fn files_over(&mut self, paths: &ExternalPaths, at: Point<Pixels>) {
        let onto = self.hit(at).map(|i| &self.entries[i]).filter(|e| e.takes_files());
        let moves = match onto {
            Some(onto) if onto.kind == Kind::Trash => true,
            onto => desktop_files::on_one_disk(paths.paths(), &onto.map_or_else(desktop_files::dir, |e| e.path.clone())),
        };
        gpui_linux::prefer_drop_move(moves);
    }

    fn files_dropped(&mut self, paths: &ExternalPaths, at: Point<Pixels>, cx: &mut Context<Self>) {
        let files: Vec<PathBuf> = paths.paths().to_vec();
        let cut = gpui_linux::dropped_as_move();
        match self.hit(at).map(|i| self.entries[i].clone()).filter(Entry::takes_files) {
            Some(onto) => self.give(&onto, files, cut, cx),
            None => {
                // They stand where they were dropped.
                let mut taken: HashSet<Cell> = self.cells.iter().flatten().copied().collect();
                let at = self.grid().at((f32::from(at.x), f32::from(at.y)));
                for file in &files {
                    let key = file_key(&file.file_name().unwrap_or_default().to_string_lossy());
                    if self.entries.iter().any(|e| e.key == key) {
                        continue;
                    }
                    let to = moved(&[at], &taken, (0, 0), self.grid(), &self.reserved())[0];
                    taken.insert(to);
                    self.places.insert(key, to);
                }
                let shell = self.shell.clone();
                cx.defer(move |cx| put(&shell, desktop_files::dir(), files, cut, cx));
            }
        }
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        if self.renaming.is_some() {
            if k.key == "escape" {
                self.rename_done(false, window, cx);
                window.focus(&self.focus, cx);
                cx.stop_propagation();
            }
            return;
        }
        let plain = !k.modifiers.control && !k.modifiers.alt && !k.modifiers.platform;
        match (k.key.as_str(), k.modifiers.control) {
            ("enter", false) if plain => self.act("open", cx),
            ("f2", false) if plain => self.act("rename", cx),
            ("delete", false) if plain && !k.modifiers.shift => self.act("trash", cx),
            ("c", true) => self.act("copy", cx),
            ("x", true) => self.act("cut", cx),
            ("v", true) => {
                let shell = self.shell.clone();
                cx.defer(move |cx| crate::desktop_menu_pick(&shell, "paste", cx));
            }
            ("a", true) => self.selected = self.entries.iter().map(|e| e.key.clone()).collect(),
            ("escape", _) => self.select_only(None),
            (arrow @ ("left" | "right" | "up" | "down"), false) if plain => {
                let at = self.current.as_ref().and_then(|c| self.entries.iter().position(|e| &e.key == c)).and_then(|i| self.cells[i]);
                let next = match at {
                    Some(at) => neighbour(at, &self.cells, arrow),
                    None => (!self.entries.is_empty()).then_some(0),
                };
                if let Some(i) = next {
                    let key = self.entries[i].key.clone();
                    if k.modifiers.shift {
                        self.selected.insert(key.clone());
                        self.current = Some(key);
                    } else {
                        self.select_only(Some(key));
                    }
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn act(&self, what: &str, cx: &mut Context<Self>) {
        let (shell, what) = (self.shell.clone(), what.to_string());
        cx.defer(move |cx| act(&shell, &what, cx));
    }

    fn rename_start(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.entries.iter().find(|e| e.key == key && matches!(e.kind, Kind::Folder | Kind::File)).cloned() else { return };
        self.select_only(Some(e.key.clone()));
        let input = cx.new(|cx| InputState::new(window, cx).default_value(e.name.clone()));
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.set_selected_range(0..stem_len(&e.name, e.kind == Kind::Folder), cx);
        });
        let events = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => {
                if this.rename_refused(cx) {
                    return;
                }
                this.rename_done(true, window, cx);
                window.focus(&this.focus, cx);
            }
            InputEvent::Blur => this.rename_done(true, window, cx),
            InputEvent::Change => {
                if this.renaming.as_mut().is_some_and(|r| r.wrong.take().is_some()) {
                    cx.notify();
                }
            }
            _ => {}
        });
        self.renaming = Some(Renaming { key: e.key, input, wrong: None, _events: events });
        cx.notify();
    }

    /// Enter on a name that cannot be: it stays open and says why.
    fn rename_refused(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(r) = self.renaming.as_mut() else { return false };
        let Some(e) = self.entries.iter().find(|e| e.key == r.key) else { return false };
        r.wrong = renamed(&e.path, &r.input.read(cx).value()).err();
        cx.notify();
        r.wrong.is_some()
    }

    fn rename_done(&mut self, keep: bool, _: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.renaming.take() else { return };
        cx.notify();
        let name = r.input.read(cx).value().to_string();
        let Some(i) = self.entries.iter().position(|e| e.key == r.key).filter(|_| keep) else { return };
        if name.trim() == self.entries[i].name {
            return;
        }
        match rename(&self.entries[i].path, &name) {
            Ok(path) => {
                // It stays selected, on its place, before the folder is read again.
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let key = file_key(&name);
                if let Some(cell) = self.places.remove(&r.key) {
                    self.places.insert(key.clone(), cell);
                }
                let e = &mut self.entries[i];
                (e.key, e.name, e.path) = (key.clone(), name, path);
                self.select_only(Some(key));
                self.save();
                let shell = self.shell.clone();
                cx.defer(move |cx| rescan(&shell, cx));
            }
            Err(why) => {
                let shell = self.shell.clone();
                cx.defer(move |cx| crate::failed_action(&shell, "rename", "the file", &why, cx));
            }
        }
    }
}

fn band_rect(a: Point<Pixels>, b: Point<Pixels>) -> Rect {
    let (ax, ay, bx, by) = (f32::from(a.x), f32::from(a.y), f32::from(b.x), f32::from(b.y));
    (ax.min(bx), ay.min(by), (ax - bx).abs(), (ay - by).abs())
}

/// The font of the names, embedded in the shell.
const FONT: &str = "Inter";
const NAME: f32 = 14.0;
const LINE: f32 = 18.0 / 14.0;

/// A name on at most two lines of `width`: broken after a space or a mark,
/// and cut in the middle of the second, so a file's ending stays.
fn label(name: &str, width: f32, measure: &dyn Fn(&str) -> f32) -> Vec<String> {
    let name: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let fits = |t: &str| measure(t) <= width;
    if fits(&name) {
        return vec![name];
    }
    let ends: Vec<usize> = name.char_indices().map(|(i, c)| i + c.len_utf8()).collect();
    let fitting = |from: usize| ends.iter().copied().filter(|&e| e > from).take_while(|&e| fits(name[from..e].trim_end())).collect::<Vec<_>>();
    let first = fitting(0);
    let mark = |e: &&usize| name[..**e].ends_with([' ', '-', '_']) && **e > 1;
    let cut = first.iter().rev().find(mark).or(first.last()).copied().unwrap_or(ends[0]);
    let (head, rest) = (name[..cut].trim_end().to_string(), name[cut..].trim_start());
    if fits(rest) {
        return vec![head, rest.to_string()];
    }
    let chars: Vec<char> = rest.chars().collect();
    let tail: String = chars[chars.len().saturating_sub(8)..].iter().collect();
    let mut second = format!("…{tail}");
    for n in 1..chars.len().saturating_sub(8) {
        let longer = format!("{}…{tail}", chars[..n].iter().collect::<String>().trim_end());
        if !fits(&longer) {
            break;
        }
        second = longer;
    }
    vec![head, second]
}

fn measured(text: &str, size: f32, window: &Window) -> f32 {
    let run = TextRun { len: text.len(), font: gpui::font(FONT), color: gpui::white(), background_color: None, underline: None, strikethrough: None };
    f32::from(window.text_system().shape_line(text.to_string().into(), px(size), &[run], None).width)
}

fn placed(r: Rect) -> gpui::Div {
    div().absolute().left(px(r.0)).top(px(r.1)).w(px(r.2)).h(px(r.3))
}

impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let region: Vec<Bounds<Pixels>> = without(self.area, &self.widgets).into_iter().map(|r| Bounds { origin: point(px(r.0), px(r.1)), size: size(px(r.2), px(r.3)) }).collect();
        window.set_input_region(Some(&region));
        let Colours { ink, fill, line, field } = self.colours;
        let name = NAME * crate::look::now(cx).font_scale;
        if std::mem::replace(&mut self.name, name) != name {
            self.labels.clear();
        }
        for e in &self.entries {
            if !self.labels.contains_key(&e.name) {
                self.labels.insert(e.name.clone(), label(&e.name, TILE.0 - 8.0, &|t| measured(t, name, window)));
            }
        }
        let icons = self.entries.iter().zip(&self.cells).enumerate().filter_map(|(i, (e, cell))| {
            let at = tile((*cell)?);
            let selected = self.selected.contains(&e.key);
            let input = self.renaming.as_ref().filter(|r| r.key == e.key).map(|r| (r.input.clone(), r.wrong.clone()));
            let view = cx.entity().downgrade();
            let renaming = input.is_some();
            let mut icon = placed(at).id(("desktop-icon", i)).flex().flex_col().items_center().gap(px(6.0)).pt(px(8.0)).rounded(px(10.0)).border_1();
            icon = if selected && !renaming { icon.bg(fill.opacity(0.14)).border_color(line) } else { icon.border_color(gpui::transparent_black()) };
            icon = icon.child(picture(e.icon.as_deref(), e.glyph(), ink));
            icon = match input {
                Some((input, wrong)) => {
                    // As wide as a long name needs, and never past the display's edges.
                    let middle = at.0 + at.2 / 2.0;
                    let left = (middle - FIELD / 2.0).min(self.area.0 - FIELD - 4.0).max(4.0);
                    icon.child(
                        div().relative().w_full().h(px(32.0)).child(
                            div().absolute().top_0().left(px(left - at.0 - 1.0)).w(px(FIELD)).h(px(32.0)).rounded(px(10.0)).border_2().border_color(line).bg(field).flex().items_center()
                                .child(Input::new(&input).appearance(false).text_size(px(name)).text_color(ink).caret_color(ink)),
                        )
                        .children(wrong.map(|why| {
                            div().absolute().top(px(36.0)).left(px(left - at.0 - 1.0)).w(px(FIELD)).px(px(10.0)).py(px(6.0)).rounded(px(10.0)).border_1().border_color(line).bg(field).text_size(px(name)).line_height(px((name * LINE).round())).text_color(ink).child(why)
                        })),
                    )
                }
                None => icon.child(div().flex().flex_col().items_center().whitespace_nowrap().text_size(px(name)).line_height(px((name * LINE).round())).text_color(ink).children(self.labels[&e.name].iter().map(|l| div().child(l.clone())))),
            };
            if !renaming {
                let (dragged, picture_of, glyph) = (view.clone(), e.icon.clone(), e.glyph());
                icon = icon
                    .on_drag(Rc::new(Dragged), move |_, offset, window, cx| {
                        let files = dragged.upgrade().is_some_and(|v| v.read(cx).selection().iter().any(|e| e.is_file()));
                        if files {
                            hand_to_compositor(window, cx);
                        }
                        let count = dragged.upgrade().map_or(1, |v| v.read(cx).selected.len());
                        cx.new(|_| Ghost { icon: picture_of.clone(), glyph, ink, count, offset })
                    })
                    .external_drag_payload(move |_: &Rc<Dragged>, _, cx| {
                        let view = view.upgrade()?;
                        let files: Vec<(PathBuf, bool)> = view.read(cx).selection().into_iter().filter(|e| e.is_file()).map(|e| (e.path.clone(), e.kind == Kind::Folder)).collect();
                        (!files.is_empty()).then(|| ExternalDragPayload::Files(FileDragPaths::new(files)))
                    });
            }
            Some((renaming, icon))
        });
        // The name being typed lies over its neighbours.
        let mut icons: Vec<_> = icons.collect();
        icons.sort_by_key(|(renaming, _)| *renaming);
        let icons = icons.into_iter().map(|(_, icon)| icon);
        let band = self.band.filter(|(a, b)| a != b).map(|(a, b)| placed(band_rect(a, b)).border_1().border_color(line).bg(fill.opacity(0.1)));
        div()
            .id("desktop-icons")
            .relative()
            .size_full()
            .font_family(FONT)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev, window, cx| this.key(ev, window, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev, window, cx| this.mouse_down(ev, window, cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(|this, ev, window, cx| this.mouse_down(ev, window, cx)))
            .on_mouse_move(cx.listener(|this, ev, _, cx| this.mouse_move(ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, ev, _, cx| this.mouse_up(ev, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, ev, _, cx| this.mouse_up(ev, cx)))
            .on_drop(cx.listener(|this, _: &Rc<Dragged>, window, cx| this.dropped(window.mouse_position(), window.modifiers(), cx)))
            .on_drag_move::<ExternalPaths>(cx.listener(|this, ev: &DragMoveEvent<ExternalPaths>, _, cx| {
                let paths = ev.drag(cx).clone();
                this.files_over(&paths, ev.event.position);
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| this.files_dropped(paths, window.mouse_position(), cx)))
            .children(icons)
            .children(band)
    }
}

/// gpui gives a drag to the compositor once the pointer leaves the window.
/// This surface is as large as the display, so it never does: a move past
/// the edge says so at once, and a drop on another app's window is that app's.
fn hand_to_compositor(window: &mut Window, cx: &mut App) {
    window.defer(cx, |window, cx| {
        let past = MouseMoveEvent { position: point(px(-1.0), px(-1.0)), pressed_button: Some(MouseButton::Left), ..Default::default() };
        window.dispatch_event(past.to_platform_input(), cx);
    });
}

/// Copies or moves `files` into `dir` off the main loop.
fn put(shell: &SharedShell, dir: PathBuf, files: Vec<PathBuf>, cut: bool, cx: &mut App) {
    let what = desktop_files::Transfer { cut, files };
    crate::file_work(shell, if cut { "move" } else { "copy" }, "the files", cx, move || desktop_files::paste(&dir, &what));
}

fn trash(shell: &SharedShell, files: Vec<PathBuf>, cx: &mut App) {
    crate::file_work(shell, "move", "the files to the trash", cx, move || {
        let out = eagent::process::background_command("gio").args(["trash", "--"]).args(&files).output().map_err(|e| e.to_string())?;
        if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
    });
}

/// The menu at `at` (the surface's coordinates): the selected icons', or the desktop's.
fn open_menu(shell: &SharedShell, on_icon: bool, at: (i32, i32), cx: &mut App) {
    let items = {
        let s = shell.borrow();
        let Some((_, view)) = s.desktop_icons.open.as_ref() else { return };
        if on_icon {
            let view = view.read(cx);
            let selected = view.selection();
            let openers: Vec<(String, String)> = match selected[..] {
                [one] if one.kind == Kind::File && !s.demo => mime::openers_of(&mime::of(&one.path))
                    .into_iter()
                    .filter_map(|id| s.installed.iter().find(|a| a.id == id).map(|a| (id, a.name.clone())))
                    .collect(),
                _ => Vec::new(),
            };
            menu(&selected, &openers, s.files_copied)
        } else {
            desktop_files::menu(&desktop_files::templates(), s.files_copied)
        }
    };
    let (x, y) = shell.borrow().first_output.map_or((0, 0), |o| (o.0, o.1));
    crate::desktop_menu_open(shell, items, ede_protocol::DesktopMenu { x: x + at.0, y: y + at.1 }, cx);
}

/// What the selected icons are asked for, by a key or their menu.
pub fn act(shell: &SharedShell, what: &str, cx: &mut App) {
    let Some((window, view)) = shell.borrow().desktop_icons.open.clone() else { return };
    let selected: Vec<Entry> = view.read(cx).selection().into_iter().cloned().collect();
    let files: Vec<PathBuf> = selected.iter().filter(|e| e.is_file()).map(|e| e.path.clone()).collect();
    let one = (selected.len() == 1).then(|| selected[0].clone());
    match (what, one) {
        ("open", _) => {
            for e in &selected {
                match &e.kind {
                    Kind::Launcher { exec } => crate::person_launch(shell, exec),
                    Kind::Trash => crate::person_launch(shell, "xdg-open trash:///"),
                    _ => crate::person_launch(shell, &format!("xdg-open {}", desktop_files::quoted(&desktop_files::file_uri(&e.path)))),
                }
            }
        }
        ("rename", Some(e)) => {
            let _ = window.update(cx, |_, window, cx| view.update(cx, |v, cx| v.rename_start(&e.key, window, cx)));
        }
        ("trash", _) if !files.is_empty() => trash(shell, files, cx),
        ("cut" | "copy", _) if !files.is_empty() => {
            let taken = crate::with_ede(shell, |ede| ede.clipboard_set(desktop_files::clipboard_items(&files, what == "cut"), false));
            match taken {
                Some(_) => shell.borrow_mut().files_copied = true,
                None => crate::failed_action(shell, what, "the files", "The clipboard did not take them.", cx),
            }
        }
        ("paste", Some(e)) if e.kind == Kind::Folder => crate::paste_files(shell, e.path, cx),
        ("eject", Some(Entry { kind: Kind::Drive { volume }, .. })) => crate::service_call(shell, "disks".into(), "eject".into(), json!({"volume": volume}), cx),
        ("properties", _) if !selected.is_empty() => {
            let paths: Vec<PathBuf> = selected.into_iter().map(|e| e.path).collect();
            crate::properties(shell, paths, cx);
        }
        (other, Some(e)) => match other.strip_prefix("with:").and_then(crate::entry_path) {
            Some(app) => crate::person_launch(shell, &format!("gio launch {} {}", desktop_files::quoted(&app.to_string_lossy()), desktop_files::quoted(&e.path.to_string_lossy()))),
            None => tracing::warn!(what = other, "nothing of an icon"),
        },
        _ => {}
    }
}

/// A folder the desktop's menu just made at `at` (global): it stands there
/// and its name is typed in place.
pub fn made(shell: &SharedShell, path: &Path, at: Option<ede_protocol::DesktopMenu>, cx: &mut App) {
    let key = file_key(&path.file_name().unwrap_or_default().to_string_lossy());
    let Some((_, view)) = shell.borrow().desktop_icons.open.clone() else { return };
    let origin = shell.borrow().first_output.map_or((0, 0), |o| (o.0, o.1));
    if let Some(at) = at {
        view.update(cx, |v, _| {
            let grid = v.grid();
            let taken: HashSet<Cell> = v.cells.iter().flatten().copied().collect();
            let cell = grid.at(((at.x - origin.0) as f32, (at.y - origin.1) as f32));
            let to = moved(&[cell], &taken, (0, 0), grid, &v.reserved())[0];
            v.places.insert(key.clone(), to);
        });
    }
    shell.borrow_mut().desktop_icons.rename = Some(key);
    rescan(shell, cx);
}

/// The switches Desktop settings shows.
pub fn feed(shell: &SharedShell) {
    let json = shell.borrow().desktop_shown.json();
    shell.borrow_mut().feed.set("/desktopIcons", json);
}

/// Follows the display, the widgets, the drives and the switches: opens,
/// closes or fills the surface when one of them changed. Cheap otherwise.
pub fn follow(shell: &SharedShell, cx: &mut App) {
    let seen = {
        let s = shell.borrow();
        let output = s.first_output.filter(|o| o.2 > 0 && o.3 > 0);
        output.filter(|_| s.desktop_shown.icons && (!s.demo || demo_shown())).map(|output| Seen {
            output,
            shown: s.desktop_shown,
            widgets: s.widgets.borrow().desktop_rects(output.2 as f32),
            removable: s.feed.get("/services/disks/removable").cloned().unwrap_or(Value::Null),
        })
    };
    let before = shell.borrow().desktop_icons.seen.clone();
    if before == seen {
        return;
    }
    shell.borrow_mut().desktop_icons.seen = seen.clone();
    let Some(seen) = seen else {
        let open = shell.borrow_mut().desktop_icons.open.take();
        if let Some((window, _)) = open {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
        return;
    };
    let same_output = before.is_some_and(|b| b.output == seen.output);
    if !same_output || shell.borrow().desktop_icons.open.is_none() {
        let open = shell.borrow_mut().desktop_icons.open.take();
        if let Some((window, _)) = open {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
        open_surface(shell, &seen, cx);
    } else if let Some((_, view)) = shell.borrow().desktop_icons.open.clone() {
        view.update(cx, |v, cx| {
            v.widgets = seen.widgets.clone();
            v.settle();
            cx.notify();
        });
    }
    watch(shell);
    rescan(shell, cx);
}

fn open_surface(shell: &SharedShell, seen: &Seen, cx: &mut App) {
    let taskbar = uicore_model::layout::shell_layout().taskbar_height as f32;
    let area = (seen.output.2 as f32, (seen.output.3 as f32 - taskbar).max(1.0));
    let options = WindowOptions {
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: ede_protocol::DESKTOP_ICONS_NAMESPACE.into(),
            layer: Layer::Bottom,
            anchor: Anchor::TOP | Anchor::LEFT,
            exclusive_zone: None,
            exclusive_edge: None,
            margin: None,
            keyboard_interactivity: KeyboardInteractivity::OnDemand,
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds { origin: point(px(0.0), px(0.0)), size: size(px(area.0), px(area.1)) })),
        titlebar: None,
        focus: false,
        is_resizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    let (colours, demo) = {
        let s = shell.borrow();
        (Colours::of(s.surfaces.theme()), s.demo)
    };
    let places = if demo { HashMap::new() } else { places_of(&settings::shell_json()) };
    let (owner, widgets) = (shell.clone(), seen.widgets.clone());
    let mut view = None;
    let opened = cx.open_window(options, |_, cx| {
        let made = cx.new(|cx| {
            cx.observe_global::<crate::look::Look>(|_, cx| cx.notify()).detach();
            View { shell: owner, entries: Vec::new(), cells: Vec::new(), places, area, widgets, selected: HashSet::new(), current: None, band: None, pressed: None, renaming: None, labels: HashMap::new(), name: NAME * crate::look::now(cx).font_scale, focus: cx.focus_handle(), colours }
        });
        view = Some(made.clone());
        made
    });
    match (opened, view) {
        (Ok(window), Some(view)) => shell.borrow_mut().desktop_icons.open = Some((window.into(), view)),
        (Err(e), _) => tracing::warn!("the desktop's icons: {e}"),
        _ => {}
    }
}

/// Watches the desktop folder and the trash.
fn watch(shell: &SharedShell) {
    let dir = desktop_files::dir();
    if shell.borrow().demo || shell.borrow().desktop_icons.watched.as_ref() == Some(&dir) {
        return;
    }
    let tell = shell.borrow().desktop_changed.clone();
    let on = |dir: &Path| {
        let tell = tell.clone();
        ede_ui::watch_dir(dir, |_, _| true, move || {
            let _ = tell.send(());
        })
    };
    let folder = match on(&dir) {
        Ok(w) => w,
        // Not there (yet): the next change of anything tries again.
        Err(e) => return tracing::warn!(dir = %dir.display(), "the desktop folder is not watched: {e}"),
    };
    let mut s = shell.borrow_mut();
    s.desktop_icons.watch = std::iter::once(folder).chain(on(&trash_dir()).ok()).collect();
    s.desktop_icons.watched = Some(dir);
}

/// Reads the folder again, off the main loop.
pub fn rescan(shell: &SharedShell, cx: &mut App) {
    let (scan_no, seen, demo) = {
        let mut s = shell.borrow_mut();
        s.desktop_icons.scan += 1;
        (s.desktop_icons.scan, s.desktop_icons.seen.clone(), s.demo)
    };
    let Some(seen) = seen else { return };
    let shell = shell.clone();
    cx.spawn(async move |cx| {
        let entries = if demo { demo_entries() } else { blocking::unblock(move || scan(&desktop_files::dir(), seen.shown, &seen.removable)).await };
        cx.update(|cx| {
            let (open, rename) = {
                let mut s = shell.borrow_mut();
                if s.desktop_icons.scan != scan_no {
                    return;
                }
                let there = s.desktop_icons.rename.as_ref().is_some_and(|k| entries.iter().any(|e| &e.key == k));
                (s.desktop_icons.open.clone(), if there { s.desktop_icons.rename.take() } else { None })
            };
            let Some((window, view)) = open else { return };
            view.update(cx, |v, cx| v.fill(entries, cx));
            if demo {
                view.update(cx, |v, cx| {
                    v.select_only(v.entries.last().map(|e| e.key.clone()));
                    cx.notify();
                });
            }
            if let Some(key) = rename {
                let _ = window.update(cx, |_, window, cx| view.update(cx, |v, cx| v.rename_start(&key, window, cx)));
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn a_long_name_takes_two_lines_and_keeps_its_ending() {
        let ten = |t: &str| t.chars().count() as f32;
        let lines = |name: &str| label(name, 14.0, &ten);
        assert_eq!(lines("Home"), ["Home"]);
        assert_eq!(lines("Sound check.wav"), ["Sound", "check.wav"]);
        assert_eq!(lines("Summer exhibition floor plan.pdf"), ["Summer", "exhib…plan.pdf"]);
        assert_eq!(lines("2026-12-31_report"), ["2026-12-31_", "report"]);
        assert_eq!(lines("abcdefghijklmnopqr"), ["abcdefghijklmn", "opqr"], "nothing to break at");
        assert_eq!(lines("Größenübersichtstabelle.ods"), ["Größenübersich", "tstabelle.ods"]);
        assert_eq!(label("ab", 0.5, &ten).len(), 2, "a width nothing fits in still ends");
    }

    #[test]
    fn the_grid_fills_the_work_area() {
        assert_eq!(Grid::of((1600.0, 952.0)), Grid { cols: 13, rows: 8 });
        assert_eq!(Grid::of((10.0, 10.0)), Grid { cols: 1, rows: 1 }, "never empty");
        let g = Grid { cols: 13, rows: 8 };
        assert_eq!((g.at((30.0, 25.0)), g.at((150.0, 140.0)), g.at((-5.0, 9999.0))), ((0, 0), (1, 1), (0, 7)));
        // A widget at the top right keeps the cells it reaches into.
        assert_eq!(g.reserved(&[(1344.0, 20.0, 232.0, 216.0)]), [(11, 0), (11, 1), (12, 0), (12, 1)].into());
    }

    #[test]
    fn an_icon_stands_on_its_place_or_the_first_free_cell() {
        let g = Grid { cols: 2, rows: 2 };
        let places: HashMap<String, Cell> = [("b".to_string(), (0, 0)), ("c".to_string(), (9, 9)), ("d".to_string(), (0, 0))].into();
        let none = HashSet::new();
        assert_eq!(arrange(&keys(&["a", "b", "c"]), &places, g, &none), [Some((0, 1)), Some((0, 0)), Some((1, 0))]);
        assert_eq!(arrange(&keys(&["b", "d"]), &places, g, &none), [Some((0, 0)), Some((0, 1))], "one place, one icon");
        assert_eq!(arrange(&keys(&["b"]), &places, g, &[(0, 0)].into()), [Some((0, 1))], "a widget is on it");
        assert_eq!(arrange(&keys(&["a", "b", "c", "e", "f"]), &places, g, &none).iter().filter(|c| c.is_none()).count(), 1);
    }

    #[test]
    fn dropped_icons_keep_their_shape_and_never_cover_another() {
        let g = Grid { cols: 4, rows: 4 };
        let none = HashSet::new();
        assert_eq!(moved(&[(0, 0), (0, 1)], &none, (2, 1), g, &none), [(2, 1), (2, 2)]);
        assert_eq!(moved(&[(0, 0), (0, 1)], &none, (0, 1), g, &none), [(0, 1), (0, 2)], "their old cells are free");
        let to = moved(&[(0, 0)], &[(1, 1)].into(), (1, 1), g, &[(1, 2)].into())[0];
        assert!(to != (1, 1) && to != (1, 2) && (to.0 - 1).abs() + (to.1 - 1).abs() == 1, "{to:?} is beside the taken cell");
        assert_eq!(moved(&[(3, 3)], &none, (5, 5), g, &none), [(3, 3)], "off the grid");
    }

    #[test]
    fn the_arrows_go_to_the_next_icon() {
        let cells = [Some((0, 0)), Some((0, 2)), Some((2, 0)), None, Some((1, 2))];
        assert_eq!(neighbour((0, 0), &cells, "down"), Some(1));
        assert_eq!(neighbour((0, 0), &cells, "right"), Some(2));
        assert_eq!(neighbour((0, 2), &cells, "right"), Some(4));
        assert_eq!(neighbour((0, 0), &cells, "left"), None);
    }

    #[test]
    fn a_widgets_place_takes_no_input() {
        assert_eq!(without((100.0, 50.0), &[]), [(0.0, 0.0, 100.0, 50.0)]);
        let holes = [(60.0, 10.0, 30.0, 10.0), (60.0, 30.0, 30.0, 10.0)];
        let left = without((100.0, 50.0), &holes);
        let area: f32 = left.iter().map(|r| r.2 * r.3).sum();
        assert_eq!(area, 100.0 * 50.0 - 2.0 * 300.0);
        assert!(left.iter().all(|r| holes.iter().all(|h| !meet(*r, *h))), "{left:?}");
    }

    #[test]
    fn a_rename_selects_the_name_and_never_covers_a_file() {
        assert_eq!(stem_len("plan.pdf", false), 4);
        assert_eq!(stem_len("a.tar.gz", false), 1);
        assert_eq!(stem_len("v1.2", true), 4, "a folder has no extension");
        assert_eq!(stem_len("README", false), 6);
        let t = tempfile::tempdir().unwrap();
        let (a, b) = (t.path().join("a.txt"), t.path().join("b.txt"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        assert!(rename(&a, "b.txt").unwrap_err().contains("already there"));
        assert!(rename(&a, "x/y").is_err() && rename(&a, " ").is_err() && rename(&a, "..").is_err());
        assert_eq!(renamed(&a, " ").unwrap_err(), "Type a name.");
        assert_eq!(renamed(&a, "a.txt").unwrap(), a, "its own name is no other file's");
        assert_eq!(rename(&a, " c.txt ").unwrap(), t.path().join("c.txt"));
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "b");
    }

    #[test]
    fn only_an_executable_entry_starts_an_app() {
        use std::os::unix::fs::PermissionsExt as _;
        let t = tempfile::tempdir().unwrap();
        let entry = t.path().join("notes.desktop");
        std::fs::write(&entry, "[Desktop Entry]\nType=Application\nName=Notes\nExec=notes %U\n").unwrap();
        let got = entry_of(entry.clone()).unwrap();
        assert_eq!((got.name.as_str(), &got.kind), ("notes.desktop", &Kind::File), "a downloaded one");
        std::fs::set_permissions(&entry, std::fs::Permissions::from_mode(0o755)).unwrap();
        let got = entry_of(entry).unwrap();
        assert_eq!((got.name.as_str(), got.kind), ("Notes", Kind::Launcher { exec: "notes".into() }));
        std::fs::write(t.path().join(".hidden"), "").unwrap();
        std::fs::write(t.path().join("a.txt"), "").unwrap();
        std::fs::create_dir(t.path().join("Z")).unwrap();
        let off = Shown { icons: true, home: false, trash: false, drives: true };
        let names: Vec<String> = scan(t.path(), off, &json!([{"volume": "/v", "name": "STICK", "mountPoint": "/media/STICK"}])).into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["STICK", "Z", "a.txt", "Notes"]);
    }

    #[test]
    fn the_menu_offers_what_the_selection_can() {
        let labels = |v: Value| v.as_array().unwrap().iter().filter_map(|i| i["label"].as_str().map(String::from)).collect::<Vec<_>>();
        let demo = demo_entries();
        let with = [("xed.desktop".to_string(), "Text Editor".to_string())];
        assert_eq!(labels(menu(&[&demo[5]], &with, false)), ["Open", "Open with", "Cut", "Copy", "Rename", "Move to trash", "Properties"]);
        assert_eq!(labels(menu(&[&demo[3]], &[], true)), ["Open", "Cut", "Copy", "Paste into folder", "Rename", "Move to trash", "Properties"]);
        assert_eq!(labels(menu(&[&demo[3], &demo[5]], &[], true)), ["Open", "Cut", "Copy", "Move to trash", "Properties"]);
        assert_eq!(labels(menu(&[&demo[0]], &[], true)), ["Open", "Properties"]);
        assert_eq!(labels(menu(&[&demo[1]], &[], true)), ["Open"]);
        assert_eq!(labels(menu(&[&demo[2]], &[], true)), ["Open", "Eject", "Properties"]);
    }

    #[test]
    fn the_switches_and_places_are_kept() {
        let mut shown = Shown::of(&json!({"desktopIcons": {"trash": false}}));
        assert!(shown.icons && shown.home && !shown.trash && shown.drives);
        assert!(shown.set("home", false) && !shown.set("other", true));
        assert_eq!(Shown::of(&json!({"desktopIcons": shown.json()})), shown);
        assert_eq!(places_of(&json!({"desktopIconPlaces": {"home": [1, 2], "x": ["a", 1]}})), [("home".to_string(), (1, 2))].into());
    }
}
