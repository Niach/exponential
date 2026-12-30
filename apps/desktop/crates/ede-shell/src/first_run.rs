//! #EDE-303: the first-run wizard, a dialog window of the shell
//! (`apps/ede/ui/first-run.express`): Welcome, Import (only when another
//! desktop is installed and has something eDE can take), Appearance (the
//! Themes rows Settings has), Agent (#AOS-2: the daemon's Agent page,
//! Settings' own; it replaced Connect Exponential), Models (#AOS-4: the
//! daemon's Models page, Settings' own), Computer Use, Desktop
//! (#AOS-3: the designer) and Done. It
//! opens at the first login of a new install, in place of the Connect
//! dialog, and again from Settings › General.
//!
//! Import READS the other desktops' settings and never writes them: dconf
//! through `gsettings get`, and Cinnamon's, GNOME's and KDE's own files.
//! What it takes lands only in eDE's own files, through the paths Settings
//! uses: the pins (`shell.json`, which are the start menu's favourites
//! too), `[keyboard]` in `compositor.toml`, and the display layout through
//! the Display page's Keep / Revert countdown (#EDE-250). The wizard's
//! labels are existing copy: the start menu's "Favourites" and the Settings
//! module names (Keyboard, Display).

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::display_confirm::OutputSetting;

/// The wizard's document and its window's app id (first-run.express).
pub const DOCUMENT: &str = "first-run";
pub const APP_ID: &str = "at.exponential.first-run";

/// #AOS-1: the Computer Use step's host leaf, drawing [`CU_PAGE`].
pub const CU_LEAF: &str = "cu_page";

/// #AOS-2: the Agent step's host leaf, drawing [`AGENT_PAGE`].
pub const AGENT_LEAF: &str = "agent_page";

/// #AOS-2: the daemon's Agent page: the agents on this computer, Exponential
/// and an ARC.
pub const AGENT_PAGE: &str = "settings:coding-clis";

/// #AOS-4: the Models step's host leaf, drawing [`MODELS_PAGE`].
pub const MODELS_LEAF: &str = "models_page";

/// #AOS-4: the daemon's Models page, Settings › Models' own.
pub const MODELS_PAGE: &str = "settings:models";

/// The daemon's page `step` shows in its host leaf, if any.
pub fn step_page(step: Step) -> Option<&'static str> {
    match step {
        Step::Agent => Some(AGENT_PAGE),
        Step::Models => Some(MODELS_PAGE),
        Step::ComputerUse => Some(CU_PAGE),
        _ => None,
    }
}

/// Is `component_id` one of the wizard's host leaves (each draws the page
/// its step follows)?
pub fn is_page_leaf(component_id: &str) -> bool {
    [AGENT_LEAF, MODELS_LEAF, CU_LEAF].contains(&component_id)
}

/// #AOS-1: the daemon's Computer use page, Settings › Computer Use's own.
pub const CU_PAGE: &str = "settings:computer-use";

/// Written when the wizard first opens; an install from before the wizard
/// has Connect's marker instead and never gets it at a login.
const SHOWN: &str = "first-run-shown";
const CONNECT_SHOWN: &str = "connect-shown";

/// Did the shell run in this config directory before?
pub fn ran_before(config_dir: &Path) -> bool {
    config_dir.join(SHOWN).exists() || config_dir.join(CONNECT_SHOWN).exists()
}

/// Should the wizard open at this login? Once per install: the first call
/// on a new install leaves the marker and says yes unless an account is
/// signed in already (as Connect's first login did, #EDE-226).
pub fn first_login(config_dir: &Path, signed_in: bool) -> bool {
    if ran_before(config_dir) {
        return false;
    }
    if let Err(e) = std::fs::create_dir_all(config_dir).and_then(|()| std::fs::write(config_dir.join(SHOWN), "")) {
        tracing::warn!(dir = %config_dir.display(), "{e}");
    }
    !signed_in
}

// ---- what another desktop has -----------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The taskbar's pins and the menu's favourites: one list on eDE.
    Favourites,
    Keyboard,
    Display,
}

impl Kind {
    fn id(self) -> &'static str {
        match self {
            Kind::Favourites => "favourites",
            Kind::Keyboard => "keyboard",
            Kind::Display => "display",
        }
    }

    /// One desktop's at a time (a second pick replaces the first); the
    /// favourites of several desktops add up.
    fn exclusive(self) -> bool {
        !matches!(self, Kind::Favourites)
    }

    /// The label and icon: the start menu's group, the Settings modules'.
    fn label(self) -> (String, String) {
        match self {
            Kind::Favourites => {
                let label = uicore_model::START_MENU_GROUPS.iter().find(|(id, _, _)| *id == "favourites").map(|(_, l, _)| l.to_string()).unwrap_or_default();
                (label, "ui-pin".into())
            }
            Kind::Keyboard | Kind::Display => uicore_model::settings::settings_modules().iter().find(|m| m.id == self.id()).map(|m| (m.name.clone(), m.icon.clone())).unwrap_or_default(),
        }
    }
}

/// One monitor of a saved layout, in eDE's terms.
#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    pub connector: String,
    pub width: i32,
    pub height: i32,
    pub refresh: f64,
    pub scale: f64,
    pub x: i32,
    pub y: i32,
    /// `normal`, `90`, `180` or `270` (the Display page's rotations).
    pub transform: &'static str,
    pub primary: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// Desktop entry ids without `.desktop`, installed here, in order.
    Apps(Vec<String>),
    /// xkb lists, comma separated (`us,de` and `,nodeadkeys`).
    Keyboard { layout: String, variant: String },
    Display(Vec<Monitor>),
}

impl Found {
    pub fn kind(&self) -> Kind {
        match self {
            Found::Apps(_) => Kind::Favourites,
            Found::Keyboard { .. } => Kind::Keyboard,
            Found::Display(_) => Kind::Display,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub found: Found,
    /// What the row shows beside its label (the apps', layouts' or screens' names).
    pub value: String,
    pub checked: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Desktop {
    pub id: &'static str,
    pub name: &'static str,
    pub items: Vec<Item>,
}

/// Where the other desktops keep their settings, and what this machine has
/// (all of it read only).
pub struct Sources<'a> {
    pub config_home: PathBuf,
    pub data_home: PathBuf,
    pub data_dirs: Vec<PathBuf>,
    /// `gsettings get <schema> <key>`'s output (a GVariant text).
    pub gsettings: &'a dyn Fn(&str, &str) -> Option<String>,
    /// An installed app's name by its desktop id.
    pub app_name: &'a dyn Fn(&str) -> Option<String>,
    /// An xkb layout's name by its code (`de` → German).
    pub layout_name: &'a dyn Fn(&str) -> Option<String>,
    /// The outputs connected now: a saved layout counts only for exactly these.
    pub connected: Vec<String>,
}

impl Sources<'_> {
    fn schema_installed(&self, schema: &str) -> bool {
        self.data_dirs.iter().any(|d| d.join("glib-2.0/schemas").join(format!("{schema}.gschema.xml")).is_file())
    }

    fn read(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }
}

/// The installed desktops with something eDE can take, Cinnamon, GNOME, KDE
/// in that order; one with nothing to take is left out.
pub fn scan(src: &Sources) -> Vec<Desktop> {
    let mut out = Vec::new();
    if src.schema_installed("org.cinnamon") {
        let mut apps = cinnamon_pins(src);
        apps.extend(gvariant_strings(&(src.gsettings)("org.cinnamon", "panel-launchers").unwrap_or_default()));
        apps.extend(gvariant_strings(&(src.gsettings)("org.cinnamon", "favorite-apps").unwrap_or_default()));
        let keyboard = gnome_keyboard(src).or_else(|| libgnomekbd_keyboard(src));
        let display = src.read(&src.config_home.join("cinnamon-monitors.xml")).and_then(|x| monitors_xml(&x, &src.connected));
        out.push(desktop(src, "cinnamon", "Cinnamon", apps, keyboard, display));
    }
    if src.schema_installed("org.gnome.shell") {
        let apps = gvariant_strings(&(src.gsettings)("org.gnome.shell", "favorite-apps").unwrap_or_default());
        let display = src.read(&src.config_home.join("monitors.xml")).and_then(|x| monitors_xml(&x, &src.connected));
        out.push(desktop(src, "gnome", "GNOME", apps, gnome_keyboard(src), display));
    }
    let appletsrc = src.config_home.join("plasma-org.kde.plasma.desktop-appletsrc");
    let plasma = appletsrc.is_file() || (src.config_home.join("kdeglobals").is_file() && src.data_dirs.iter().any(|d| d.join("plasma").is_dir()));
    if plasma {
        let apps = src.read(&appletsrc).map(|t| plasma_launchers(&t)).unwrap_or_default();
        let keyboard = src.read(&src.config_home.join("kxkbrc")).and_then(|t| kxkbrc(&t));
        let display = kscreen(&src.data_home.join("kscreen"), &src.connected);
        out.push(desktop(src, "kde", "KDE Plasma", apps, keyboard, display));
    }
    out.retain(|d| !d.items.is_empty());
    out
}

fn desktop(src: &Sources, id: &'static str, name: &'static str, apps: Vec<String>, keyboard: Option<(String, String)>, display: Option<Vec<Monitor>>) -> Desktop {
    let mut items = Vec::new();
    let mut ids: Vec<String> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for app in apps {
        let app = app.strip_suffix(".desktop").unwrap_or(&app).to_string();
        if ids.contains(&app) {
            continue;
        }
        if let Some(n) = (src.app_name)(&app) {
            ids.push(app);
            names.push(n);
        }
    }
    if !ids.is_empty() {
        items.push(Item { found: Found::Apps(ids), value: names.join(", "), checked: false });
    }
    if let Some((layout, variant)) = keyboard {
        let variants: Vec<&str> = variant.split(',').collect();
        let value = layout
            .split(',')
            .enumerate()
            .map(|(i, code)| {
                let name = (src.layout_name)(code).unwrap_or_else(|| code.to_string());
                match variants.get(i).filter(|v| !v.is_empty()) {
                    Some(v) => format!("{name} ({v})"),
                    None => name,
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        items.push(Item { found: Found::Keyboard { layout, variant }, value, checked: false });
    }
    if let Some(monitors) = display {
        let value = monitors.iter().map(|m| format!("{} {}×{}", m.connector, m.width, m.height)).collect::<Vec<_>>().join(", ");
        items.push(Item { found: Found::Display(monitors), value, checked: false });
    }
    Desktop { id, name, items }
}

/// The quoted strings of a GVariant text (`['a.desktop', 'b.desktop']`,
/// `@as []`, `[('xkb', 'us')]`), escapes undone.
pub fn gvariant_strings(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\'' && c != '"' {
            continue;
        }
        let mut s = String::new();
        while let Some(d) = chars.next() {
            match d {
                '\\' => match chars.next() {
                    Some('t') => s.push('\t'),
                    Some('n') => s.push('\n'),
                    Some(e) => s.push(e),
                    None => break,
                },
                d if d == c => break,
                d => s.push(d),
            }
        }
        out.push(s);
    }
    out
}

/// Cinnamon's grouped window list keeps its pins in its applet's settings
/// (`~/.config/cinnamon/spices/grouped-window-list@cinnamon.org/<n>.json`).
fn cinnamon_pins(src: &Sources) -> Vec<String> {
    let dir = src.config_home.join("cinnamon/spices/grouped-window-list@cinnamon.org");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    files.sort();
    files
        .iter()
        .filter_map(|p| src.read(p))
        .filter_map(|t| serde_json::from_str::<Value>(&t).ok())
        .flat_map(|v| v["pinned-apps"]["value"].as_array().cloned().unwrap_or_default())
        .filter_map(|v| v.as_str().map(String::from))
        .collect()
}

/// `org.gnome.desktop.input-sources sources`: the xkb ones (`de+nodeadkeys`).
fn gnome_keyboard(src: &Sources) -> Option<(String, String)> {
    let strings = gvariant_strings(&(src.gsettings)("org.gnome.desktop.input-sources", "sources")?);
    let pairs: Vec<&str> = strings.chunks(2).filter(|p| p.len() == 2 && p[0] == "xkb").map(|p| p[1].as_str()).collect();
    xkb_lists(pairs.iter().map(|s| s.split_once('+').unwrap_or((s, ""))))
}

/// libgnomekbd's `layouts` (`de\tnodeadkeys`), Cinnamon's before 6.
fn libgnomekbd_keyboard(src: &Sources) -> Option<(String, String)> {
    let strings = gvariant_strings(&(src.gsettings)("org.gnome.libgnomekbd.keyboard", "layouts")?);
    xkb_lists(strings.iter().map(|s| s.split_once('\t').unwrap_or((s, ""))))
}

fn xkb_lists<'a>(pairs: impl Iterator<Item = (&'a str, &'a str)>) -> Option<(String, String)> {
    let (layouts, variants): (Vec<&str>, Vec<&str>) = pairs.filter(|(l, _)| !l.is_empty()).unzip();
    if layouts.is_empty() {
        return None;
    }
    let variant = if variants.iter().all(|v| v.is_empty()) { String::new() } else { variants.join(",") };
    Some((layouts.join(","), variant))
}

/// One `[group]`'s keys of a KDE ini file, by the group's full header.
fn ini_groups(text: &str) -> Vec<(String, Vec<(String, String)>)> {
    let mut out: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            out.push((line.to_string(), Vec::new()));
        } else if let (Some((k, v)), Some(group)) = (line.split_once('='), out.last_mut()) {
            group.1.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    out
}

/// The task manager's `launchers` in Plasma's panel
/// (`applications:firefox.desktop`, `file:///…/x.desktop`).
pub fn plasma_launchers(text: &str) -> Vec<String> {
    let groups = ini_groups(text);
    let tasks: Vec<&String> = groups.iter().filter(|(_, keys)| keys.iter().any(|(k, v)| k == "plugin" && matches!(v.as_str(), "org.kde.plasma.icontasks" | "org.kde.plasma.taskmanager"))).map(|(h, _)| h).collect();
    let mut out = Vec::new();
    for task in tasks {
        let general = format!("{task}[Configuration][General]");
        let Some((_, keys)) = groups.iter().find(|(h, _)| *h == general) else { continue };
        let Some((_, launchers)) = keys.iter().find(|(k, _)| k == "launchers") else { continue };
        for l in launchers.split(',') {
            let id = l.strip_prefix("applications:").or_else(|| l.strip_prefix("file://").and_then(|p| Path::new(p).file_name()?.to_str()));
            if let Some(id) = id.filter(|id| id.ends_with(".desktop")) {
                out.push(id.to_string());
            }
        }
    }
    out
}

/// `kxkbrc`'s `[Layout]` `LayoutList` and `VariantList`.
pub fn kxkbrc(text: &str) -> Option<(String, String)> {
    let groups = ini_groups(text);
    let (_, keys) = groups.iter().find(|(h, _)| h == "[Layout]")?;
    let get = |k: &str| keys.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone()).unwrap_or_default();
    let layouts = get("LayoutList");
    let variants = get("VariantList");
    xkb_lists(layouts.split(',').zip(variants.split(',').chain(std::iter::repeat("")))).filter(|_| !layouts.is_empty())
}

/// The inner text of each `<tag>…</tag>` in `s` (not nested in itself).
fn tags<'a>(s: &'a str, tag: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(start) = rest.find(&open) {
        let after = &rest[start + open.len()..];
        let Some(end) = after.find(&close) else { break };
        out.push(&after[..end]);
        rest = &after[end + close.len()..];
    }
    out
}

fn tag<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    tags(s, name).into_iter().next().map(str::trim)
}

fn same_set(a: &[String], b: &[String]) -> bool {
    !a.is_empty() && a.len() == b.len() && a.iter().all(|x| b.contains(x))
}

/// Mutter's `monitors.xml` (GNOME; Cinnamon's `cinnamon-monitors.xml`): the
/// configuration for exactly the outputs connected now.
pub fn monitors_xml(text: &str, connected: &[String]) -> Option<Vec<Monitor>> {
    tags(text, "configuration").into_iter().find_map(|conf| {
        let mut monitors = Vec::new();
        for logical in tags(conf, "logicalmonitor") {
            let num = |k: &str| tag(logical, k).and_then(|v| v.parse::<f64>().ok());
            let transform = match tags(logical, "transform").first().filter(|t| tag(t, "flipped") != Some("yes")).and_then(|t| tag(t, "rotation")) {
                Some("left") => "90",
                Some("upside_down") => "180",
                Some("right") => "270",
                _ => "normal",
            };
            for monitor in tags(logical, "monitor") {
                let mode = tag(monitor, "mode").unwrap_or_default();
                let n = |k: &str| tag(mode, k).and_then(|v| v.parse::<f64>().ok());
                monitors.push(Monitor {
                    connector: tag(monitor, "connector")?.to_string(),
                    width: n("width")? as i32,
                    height: n("height")? as i32,
                    refresh: n("rate").unwrap_or(60.0),
                    scale: num("scale").unwrap_or(1.0),
                    x: num("x").unwrap_or(0.0) as i32,
                    y: num("y").unwrap_or(0.0) as i32,
                    transform,
                    primary: tag(logical, "primary") == Some("yes"),
                });
            }
        }
        let names: Vec<String> = monitors.iter().map(|m| m.connector.clone()).collect();
        same_set(&names, connected).then_some(monitors)
    })
}

/// KScreen's saved configurations (`~/.local/share/kscreen/<hash>`, a JSON
/// list of outputs), the newest for exactly the outputs connected now.
pub fn kscreen(dir: &Path, connected: &[String]) -> Option<Vec<Monitor>> {
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok).filter(|e| e.path().is_file()).map(|e| (e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), e.path())).collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.iter().find_map(|(_, p)| kscreen_config(&std::fs::read_to_string(p).ok()?, connected))
}

pub fn kscreen_config(text: &str, connected: &[String]) -> Option<Vec<Monitor>> {
    let outputs: Vec<Value> = serde_json::from_str(text).ok()?;
    let monitors: Vec<Monitor> = outputs
        .iter()
        .filter(|o| o["enabled"].as_bool().unwrap_or(false))
        .map(|o| {
            Some(Monitor {
                connector: o["metadata"]["name"].as_str()?.to_string(),
                width: o["mode"]["size"]["width"].as_i64()? as i32,
                height: o["mode"]["size"]["height"].as_i64()? as i32,
                refresh: o["mode"]["refresh"].as_f64().unwrap_or(60.0),
                scale: o["scale"].as_f64().unwrap_or(1.0),
                x: o["pos"]["x"].as_i64().unwrap_or(0) as i32,
                y: o["pos"]["y"].as_i64().unwrap_or(0) as i32,
                transform: match o["rotation"].as_i64() {
                    Some(2) => "90",
                    Some(4) => "180",
                    Some(8) => "270",
                    _ => "normal",
                },
                primary: o["primary"].as_bool().unwrap_or(false),
            })
        })
        .collect::<Option<_>>()?;
    let names: Vec<String> = monitors.iter().map(|m| m.connector.clone()).collect();
    same_set(&names, connected).then_some(monitors)
}

/// A saved layout as the Display page's changes, by `/outputs`: each
/// output's mode when it offers that size (the nearest refresh), its
/// scale, position and rotation.
pub fn display_changes(monitors: &[Monitor], outputs: &[Value]) -> Vec<(String, OutputSetting)> {
    monitors
        .iter()
        .filter_map(|m| {
            let o = outputs.iter().find(|o| o["name"].as_str() == Some(m.connector.as_str()))?;
            let size = format!("{}x{}@", m.width, m.height);
            let mode = o["modeOptions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|opt| opt["value"].as_str())
                .filter_map(|v| Some((v, v.strip_prefix(&size)?.parse::<f64>().ok()?)))
                .min_by(|a, b| (a.1 - m.refresh).abs().total_cmp(&(b.1 - m.refresh).abs()))
                .map(|(v, _)| v.to_string());
            Some((m.connector.clone(), OutputSetting { mode, scale: Some(m.scale), position: Some((m.x, m.y)), transform: Some(m.transform.to_string()) }))
        })
        .collect()
}

// ---- the wizard ----------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Welcome,
    Import,
    Appearance,
    /// #AOS-2: the agents (the daemon's Agent page).
    Agent,
    /// #AOS-4: one model per job (the daemon's Models page).
    Models,
    /// Exponential's one screen permission (#EXP-2898), Settings › Computer
    /// Use's switch.
    ComputerUse,
    /// #AOS-3: the designer (`crate::designer`).
    Desktop,
    Done,
}

impl Step {
    fn id(self) -> &'static str {
        match self {
            Step::Welcome => "welcome",
            Step::Import => "import",
            Step::Appearance => "appearance",
            Step::Agent => "agent",
            Step::Models => "models",
            Step::ComputerUse => "computer-use",
            Step::Desktop => "desktop",
            Step::Done => "done",
        }
    }

    pub fn parse(id: &str) -> Option<Step> {
        [Step::Welcome, Step::Import, Step::Appearance, Step::Agent, Step::Models, Step::ComputerUse, Step::Desktop, Step::Done].into_iter().find(|s| s.id() == id)
    }
}

#[derive(Debug)]
pub struct Wizard {
    pub step: Step,
    pub desktops: Vec<Desktop>,
    /// What the Import step took: the kind and the desktop it came from.
    pub imported: Vec<(Kind, &'static str)>,
}

impl Default for Wizard {
    fn default() -> Self {
        Self { step: Step::Welcome, desktops: Vec::new(), imported: Vec::new() }
    }
}

impl Wizard {
    /// From the start with what the scan found: the first desktop's items
    /// ticked, the others' not.
    pub fn start(&mut self, desktops: Vec<Desktop>) {
        *self = Self::default();
        self.found(desktops);
    }

    /// The scan's result, when it can still count: nothing listed or taken
    /// yet and the wizard before Agent (pressed past Welcome early, Back
    /// reaches Import). The first desktop's items ticked, the others' not.
    pub fn found(&mut self, mut desktops: Vec<Desktop>) -> bool {
        if !self.desktops.is_empty() || !self.imported.is_empty() || !matches!(self.step, Step::Welcome | Step::Appearance) {
            return false;
        }
        for (i, d) in desktops.iter_mut().enumerate() {
            for item in &mut d.items {
                item.checked = i == 0;
            }
        }
        self.desktops = desktops;
        true
    }

    fn steps(&self) -> Vec<Step> {
        let mut steps = vec![Step::Welcome];
        if !self.desktops.is_empty() {
            steps.push(Step::Import);
        }
        steps.extend([Step::Appearance, Step::Agent, Step::Models, Step::ComputerUse, Step::Desktop, Step::Done]);
        steps
    }

    fn index(&self) -> usize {
        self.steps().iter().position(|s| *s == self.step).unwrap_or(0)
    }

    /// The step after this one; leaving Import returns what to take (its
    /// ticked items), and the step remembers them for Done.
    pub fn next(&mut self) -> Vec<Found> {
        let mut take = Vec::new();
        if self.step == Step::Import {
            self.imported.clear();
            for d in &self.desktops {
                for item in d.items.iter().filter(|i| i.checked) {
                    self.imported.push((item.found.kind(), d.name));
                    take.push(item.found.clone());
                }
            }
        }
        let steps = self.steps();
        self.step = steps.get(self.index() + 1).copied().unwrap_or(Step::Done);
        take
    }

    pub fn back(&mut self) {
        let i = self.index();
        if i > 0 {
            self.step = self.steps()[i - 1];
        }
    }

    /// A row's checkbox (`<desktop>:<kind>`); ticking an exclusive kind
    /// unticks the same kind of the other desktops.
    pub fn toggle(&mut self, id: &str, on: bool) {
        let Some((desktop, kind)) = id.split_once(':') else { return };
        let Some(kind) = [Kind::Favourites, Kind::Keyboard, Kind::Display].into_iter().find(|k| k.id() == kind) else { return };
        for d in &mut self.desktops {
            for item in d.items.iter_mut().filter(|i| i.found.kind() == kind) {
                if d.id == desktop {
                    item.checked = on;
                } else if on && kind.exclusive() {
                    item.checked = false;
                }
            }
        }
    }

    /// `/firstRun`.
    pub fn feed(&self) -> Value {
        let desktops: Vec<Value> = self
            .desktops
            .iter()
            .map(|d| {
                let items: Vec<Value> = d
                    .items
                    .iter()
                    .map(|i| {
                        let kind = i.found.kind();
                        let (label, icon) = kind.label();
                        json!({"id": format!("{}:{}", d.id, kind.id()), "label": label, "icon": icon, "value": i.value, "checked": i.checked})
                    })
                    .collect();
                json!({"id": d.id, "name": d.name, "items": items})
            })
            .collect();
        let imported: Vec<Value> = self
            .imported
            .iter()
            .map(|(kind, from)| {
                let (label, icon) = kind.label();
                json!({"id": kind.id(), "label": label, "icon": icon, "value": from})
            })
            .collect();
        json!({
            "step": self.step.id(),
            "index": self.index(),
            "first": self.index() == 0,
            "hasImport": !self.desktops.is_empty(),
            "desktops": desktops,
            "anyChecked": self.desktops.iter().any(|d| d.items.iter().any(|i| i.checked)),
            "imported": imported,
        })
    }
}

/// The goldens' sample: Cinnamon and KDE installed, Cinnamon's ticked.
pub fn demo_desktops() -> Vec<Desktop> {
    let monitor = |connector: &str, width, height, x, primary| Monitor { connector: connector.into(), width, height, refresh: 60.0, scale: 1.0, x, y: 0, transform: "normal", primary };
    vec![
        Desktop {
            id: "cinnamon",
            name: "Cinnamon",
            items: vec![
                Item { found: Found::Apps(vec!["firefox".into(), "nemo".into(), "org.gnome.Terminal".into(), "org.gnome.Calculator".into()]), value: "Firefox Web Browser, Files, Terminal, Calculator".into(), checked: true },
                Item { found: Found::Keyboard { layout: "us,de".into(), variant: ",nodeadkeys".into() }, value: "English (US), German (nodeadkeys)".into(), checked: true },
                Item { found: Found::Display(vec![monitor("DP-1", 2560, 1440, 0, true), monitor("HDMI-A-1", 1920, 1080, 2560, false)]), value: "DP-1 2560×1440, HDMI-A-1 1920×1080".into(), checked: true },
            ],
        },
        Desktop {
            id: "kde",
            name: "KDE Plasma",
            items: vec![
                Item { found: Found::Apps(vec!["org.kde.dolphin".into(), "org.kde.konsole".into()]), value: "Dolphin, Konsole".into(), checked: false },
                Item { found: Found::Keyboard { layout: "us".into(), variant: String::new() }, value: "English (US)".into(), checked: false },
            ],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources<'a>(root: &Path, gsettings: &'a dyn Fn(&str, &str) -> Option<String>, connected: &[&str]) -> Sources<'a> {
        static APP: fn(&str) -> Option<String> = |id| ["firefox", "nemo", "org.gnome.Nautilus", "org.kde.dolphin", "org.kde.konsole"].contains(&id).then(|| id.to_uppercase());
        static LAYOUT: fn(&str) -> Option<String> = |code| match code {
            "us" => Some("English (US)".into()),
            "de" => Some("German".into()),
            _ => None,
        };
        Sources { config_home: root.join("config"), data_home: root.join("data"), data_dirs: vec![root.join("share")], gsettings, app_name: &APP, layout_name: &LAYOUT, connected: connected.iter().map(|s| s.to_string()).collect() }
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    const MONITORS: &str = r#"<monitors version="2">
  <configuration>
    <logicalmonitor><x>0</x><y>0</y><scale>1</scale><primary>yes</primary>
      <monitor><monitorspec><connector>eDP-1</connector></monitorspec><mode><width>1920</width><height>1080</height><rate>60.000</rate></mode></monitor>
    </logicalmonitor>
  </configuration>
  <configuration>
    <logicalmonitor><x>0</x><y>0</y><scale>1.25</scale><primary>yes</primary>
      <monitor><monitorspec><connector>DP-1</connector></monitorspec><mode><width>2560</width><height>1440</height><rate>143.912</rate></mode></monitor>
    </logicalmonitor>
    <logicalmonitor><x>2048</x><y>0</y><scale>1</scale>
      <transform><rotation>left</rotation><flipped>no</flipped></transform>
      <monitor><monitorspec><connector>HDMI-A-1</connector></monitorspec><mode><width>1920</width><height>1080</height><rate>60.000</rate></mode></monitor>
    </logicalmonitor>
  </configuration>
</monitors>"#;

    #[test]
    fn only_installed_desktops_with_something_to_take_are_listed() {
        let dir = tempfile::tempdir().unwrap();
        let none = |_: &str, _: &str| None;
        assert!(scan(&sources(dir.path(), &none, &[])).is_empty(), "nothing installed");
        write(&dir.path().join("share/glib-2.0/schemas/org.gnome.shell.gschema.xml"), "");
        assert!(scan(&sources(dir.path(), &none, &[])).is_empty(), "GNOME installed, nothing to take");
        let gs = |schema: &str, key: &str| (schema == "org.gnome.shell" && key == "favorite-apps").then(|| "['firefox.desktop', 'gone.desktop', 'org.gnome.Nautilus.desktop']".to_string());
        let found = scan(&sources(dir.path(), &gs, &[]));
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].id, found[0].items.len()), ("gnome", 1));
        assert_eq!(found[0].items[0].found, Found::Apps(vec!["firefox".into(), "org.gnome.Nautilus".into()]), "only installed apps");
        assert_eq!(found[0].items[0].value, "FIREFOX, ORG.GNOME.NAUTILUS");
    }

    #[test]
    fn cinnamon_pins_favourites_and_keyboard() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("share/glib-2.0/schemas/org.cinnamon.gschema.xml"), "");
        write(&dir.path().join("config/cinnamon/spices/grouped-window-list@cinnamon.org/2.json"), r#"{"pinned-apps": {"type": "generic", "value": ["nemo.desktop", "firefox.desktop"]}}"#);
        let gs = |schema: &str, key: &str| match (schema, key) {
            ("org.cinnamon", "favorite-apps") => Some("['firefox.desktop', 'org.kde.konsole.desktop']".into()),
            ("org.gnome.libgnomekbd.keyboard", "layouts") => Some("['us', 'de\\tnodeadkeys']".into()),
            ("org.gnome.desktop.input-sources", "sources") => Some("@a(ss) []".into()),
            _ => None,
        };
        let found = scan(&sources(dir.path(), &gs, &[]));
        let items = &found[0].items;
        assert_eq!(items[0].found, Found::Apps(vec!["nemo".into(), "firefox".into(), "org.kde.konsole".into()]), "the pins, then the favourites, each once");
        assert_eq!(items[1].found, Found::Keyboard { layout: "us,de".into(), variant: ",nodeadkeys".into() });
        assert_eq!(items[1].value, "English (US), German (nodeadkeys)");
    }

    #[test]
    fn gnome_input_sources_skip_input_methods() {
        let dir = tempfile::tempdir().unwrap();
        let gs = |_: &str, _: &str| Some("[('xkb', 'de+nodeadkeys'), ('ibus', 'anthy'), ('xkb', 'us')]".to_string());
        let src = sources(dir.path(), &gs, &[]);
        assert_eq!(gnome_keyboard(&src), Some(("de,us".into(), "nodeadkeys,".into())));
        let plain = |_: &str, _: &str| Some("[('xkb', 'us')]".to_string());
        assert_eq!(gnome_keyboard(&sources(dir.path(), &plain, &[])), Some(("us".into(), String::new())));
    }

    #[test]
    fn a_saved_display_layout_counts_only_for_the_outputs_connected() {
        assert_eq!(monitors_xml(MONITORS, &["DP-1".into()]), None, "no configuration for DP-1 alone");
        let two = monitors_xml(MONITORS, &["HDMI-A-1".into(), "DP-1".into()]).unwrap();
        assert_eq!(two.len(), 2);
        assert_eq!((two[0].scale, two[0].primary, two[0].refresh), (1.25, true, 143.912));
        assert_eq!((two[1].x, two[1].transform, two[1].primary), (2048, "90", false));
        let laptop = monitors_xml(MONITORS, &["eDP-1".into()]).unwrap();
        assert_eq!(laptop[0].connector, "eDP-1");
    }

    #[test]
    fn the_layout_becomes_display_changes_on_the_modes_offered() {
        let monitors = monitors_xml(MONITORS, &["DP-1".into(), "HDMI-A-1".into()]).unwrap();
        let outputs = vec![
            json!({"name": "DP-1", "modeOptions": [{"value": "2560x1440@60"}, {"value": "2560x1440@144"}, {"value": "1920x1080@60"}]}),
            json!({"name": "HDMI-A-1", "modeOptions": [{"value": "1280x720@60"}]}),
        ];
        let changes = display_changes(&monitors, &outputs);
        assert_eq!(changes[0], ("DP-1".into(), OutputSetting { mode: Some("2560x1440@144".into()), scale: Some(1.25), position: Some((0, 0)), transform: Some("normal".into()) }));
        assert_eq!(changes[1].1.mode, None, "a size the output doesn't offer keeps its mode");
        assert_eq!(changes[1].1.transform.as_deref(), Some("90"));
    }

    #[test]
    fn plasma_launchers_keyboard_and_screens() {
        let rc = "[Containments][1][Applets][2]\nplugin=org.kde.plasma.kickoff\n\n[Containments][1][Applets][3]\nimmutability=1\nplugin=org.kde.plasma.icontasks\n\n[Containments][1][Applets][3][Configuration][General]\nlaunchers=applications:org.kde.dolphin.desktop,preferred://browser,file:///usr/share/applications/org.kde.konsole.desktop\n";
        assert_eq!(plasma_launchers(rc), ["org.kde.dolphin.desktop", "org.kde.konsole.desktop"]);
        assert_eq!(kxkbrc("[Layout]\nLayoutList=us,de\nUse=true\nVariantList=,nodeadkeys\n"), Some(("us,de".into(), ",nodeadkeys".into())));
        assert_eq!(kxkbrc("[Layout]\nLayoutList=us\n"), Some(("us".into(), String::new())));
        assert_eq!(kxkbrc("[Layout]\nUse=false\n"), None);
        let config = r#"[{"enabled": true, "metadata": {"name": "DP-2"}, "mode": {"refresh": 59.95, "size": {"width": 3840, "height": 2160}}, "pos": {"x": 0, "y": 0}, "primary": true, "rotation": 1, "scale": 1.5},
            {"enabled": false, "metadata": {"name": "HDMI-A-1"}, "mode": {"size": {"width": 1920, "height": 1080}}}]"#;
        let screens = kscreen_config(config, &["DP-2".into()]).unwrap();
        assert_eq!((screens[0].width, screens[0].scale, screens[0].primary), (3840, 1.5, true));
        assert_eq!(kscreen_config(config, &["DP-2".into(), "HDMI-A-1".into()]), None);
    }

    #[test]
    fn plasma_needs_its_panel_file_or_kdeglobals_with_plasma_installed() {
        let dir = tempfile::tempdir().unwrap();
        let none = |_: &str, _: &str| None;
        write(&dir.path().join("config/kdeglobals"), "[General]\n");
        write(&dir.path().join("config/kxkbrc"), "[Layout]\nLayoutList=de\n");
        assert!(scan(&sources(dir.path(), &none, &[])).is_empty(), "a KDE app's kdeglobals alone is no Plasma");
        std::fs::create_dir_all(dir.path().join("share/plasma")).unwrap();
        let found = scan(&sources(dir.path(), &none, &[]));
        assert_eq!((found[0].id, found[0].items[0].value.as_str()), ("kde", "German"));
    }

    #[test]
    fn the_wizard_walks_its_steps_and_takes_the_ticked_items() {
        let mut w = Wizard::default();
        w.start(demo_desktops());
        assert_eq!(w.feed()["step"], "welcome");
        assert_eq!(w.feed()["first"], true);
        assert!(w.next().is_empty());
        assert_eq!(w.step, Step::Import);
        // KDE's keyboard replaces Cinnamon's; favourites add up.
        w.toggle("kde:keyboard", true);
        w.toggle("kde:favourites", true);
        let feed = w.feed();
        assert_eq!(feed["desktops"][0]["items"][1]["checked"], false);
        assert_eq!(feed["desktops"][0]["items"][0]["checked"], true);
        assert_eq!(feed["desktops"][0]["items"][0]["label"], "Favourites");
        assert_eq!(feed["desktops"][0]["items"][1]["label"], "Keyboard");
        assert_eq!(feed["desktops"][0]["items"][2]["label"], "Display");
        let take = w.next();
        assert_eq!(take.iter().map(Found::kind).collect::<Vec<_>>(), [Kind::Favourites, Kind::Display, Kind::Favourites, Kind::Keyboard]);
        assert_eq!(w.step, Step::Appearance);
        assert_eq!(w.feed()["imported"][3]["value"], "KDE Plasma");
        w.back();
        assert_eq!(w.step, Step::Import);
        w.next();
        w.next();
        assert_eq!((w.step, w.feed()["step"].as_str()), (Step::Agent, Some("agent")));
        w.next();
        assert_eq!((w.step, w.feed()["step"].as_str(), step_page(w.step)), (Step::Models, Some("models"), Some("settings:models")));
        w.next();
        assert_eq!((w.step, w.feed()["step"].as_str()), (Step::ComputerUse, Some("computer-use")));
        assert_eq!(Step::parse("computer-use"), Some(Step::ComputerUse));
        w.next();
        assert_eq!((w.step, Step::parse("desktop")), (Step::Desktop, Some(Step::Desktop)));
        w.next();
        assert_eq!((w.step, w.feed()["index"].as_u64()), (Step::Done, Some(7)));
        w.next();
        assert_eq!(w.step, Step::Done, "Done is the last");
    }

    /// The scan came back after Next: Import still comes (Back reaches it);
    /// after Agent, or once something was taken, it no longer counts.
    #[test]
    fn a_late_scan_still_lists_its_desktops() {
        let mut w = Wizard::default();
        w.start(Vec::new());
        w.next();
        assert_eq!(w.step, Step::Appearance);
        assert!(w.found(demo_desktops()));
        assert_eq!(w.step, Step::Appearance);
        assert_eq!(w.feed()["index"], 2, "Import is before it now");
        w.back();
        assert_eq!(w.step, Step::Import);
        assert_eq!(w.feed()["desktops"][0]["items"][0]["checked"], true);
        let mut late = Wizard::default();
        late.start(Vec::new());
        late.next();
        late.next();
        assert_eq!(late.step, Step::Agent);
        assert!(!late.found(demo_desktops()), "past Appearance");
    }

    #[test]
    fn without_another_desktop_there_is_no_import_step() {
        let mut w = Wizard::default();
        w.start(Vec::new());
        w.next();
        assert_eq!(w.step, Step::Appearance);
        assert_eq!(w.feed()["hasImport"], false);
        assert_eq!(w.feed()["index"], 1);
    }

    #[test]
    fn the_wizard_opens_once_and_never_on_an_older_install() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("exponential-desktop");
        assert!(first_login(&config, false));
        assert!(!first_login(&config, false), "once");
        let older = dir.path().join("older");
        write(&older.join(CONNECT_SHOWN), "");
        assert!(!first_login(&older, false), "an install that showed Connect already");
        let signed = dir.path().join("signed");
        assert!(!first_login(&signed, true), "an existing install gets no prompt");
        assert!(!first_login(&signed, false), "nor after a sign-out");
    }

    #[test]
    fn gvariant_strings_undo_escapes() {
        assert_eq!(gvariant_strings("@as []"), Vec::<String>::new());
        assert_eq!(gvariant_strings(r"['a.desktop', 'it\'s', 'de\tx']"), ["a.desktop", "it's", "de\tx"]);
    }
}
