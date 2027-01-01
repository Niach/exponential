//! Linux: a StatusNotifierItem over zbus, like etalk-gpui's voice tray (no
//! GTK; not `ksni`, whose Unlicense is off deny.toml's allow-list). A press
//! opens the popup; panels that only draw menus (GNOME's AppIndicator) get
//! Open and Quit.

use std::collections::HashMap;
use std::time::Duration;

use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::{Event, TITLE};

const ITEM: &str = "/StatusNotifierItem";
const MENU: &str = "/MenuBar";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
/// How often a panel that came back (or came late) is looked for.
const LOOK: Duration = Duration::from_secs(3);

const OPEN: i32 = 1;
const QUIT: i32 = 2;

/// (width, height, ARGB32 big-endian).
type Pixmap = (i32, i32, Vec<u8>);
type Press = std::sync::Arc<dyn Fn(Event) + Send + Sync>;

/// How the item looks now.
struct Look {
    title: String,
    /// What Quit is called in the menu.
    quit: String,
    /// The menu's layout: one higher each time `quit` changes.
    layout: u32,
    icon: Vec<Pixmap>,
}

type Shown = std::sync::Arc<std::sync::Mutex<Look>>;

fn locked(shown: &Shown) -> std::sync::MutexGuard<'_, Look> {
    shown.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The icon lives as long as the process.
pub struct Icon {
    shown: Shown,
    /// Tells the panel to look again.
    changed: flume::Sender<()>,
}

impl Icon {
    /// Draws `svg` (`None`: the ARC's) under `title`; panels tint nothing.
    /// `quit`: what Quit is called in the menu.
    pub fn draw(&self, title: Option<&str>, svg: Option<&str>, _tint: bool, quit: Option<&str>) {
        let icon = pixmaps(svg);
        let quit = quit.unwrap_or("Quit");
        let mut look = locked(&self.shown);
        look.title = title.unwrap_or(TITLE).to_string();
        look.icon = icon;
        if look.quit != quit {
            look.quit = quit.to_string();
            look.layout += 1;
        }
        drop(look);
        let _ = self.changed.send(());
    }
}

pub fn start(id: &'static str, on: impl Fn(Event) + Send + Sync + 'static) -> Icon {
    let shown = Shown::new(std::sync::Mutex::new(Look { title: TITLE.into(), quit: "Quit".into(), layout: 1, icon: pixmaps(None) }));
    let (changed, changes) = flume::unbounded();
    serve(id, on, shown.clone(), changes);
    Icon { shown, changed }
}

fn serve(id: &'static str, on: impl Fn(Event) + Send + Sync + 'static, shown: Shown, changes: flume::Receiver<()>) {
    let on: Press = std::sync::Arc::new(on);
    let spawned = std::thread::Builder::new().name("tray".into()).spawn(move || {
        if let Err(err) = run(id, on.clone(), &shown, &changes) {
            log::error!("the tray icon: {err}");
            on(Event::Hosted(false));
        }
    });
    if let Err(err) = spawned {
        log::error!("the tray thread: {err}");
    }
}

fn run(id: &'static str, on: Press, shown: &Shown, changes: &flume::Receiver<()>) -> zbus::Result<()> {
    let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    let connection = zbus::blocking::connection::Builder::session()?
        .name(name.as_str())?
        .serve_at(ITEM, Item { id, shown: shown.clone(), on: on.clone() })?
        .serve_at(MENU, Menu { shown: shown.clone(), on: on.clone() })?
        .build()?;
    // Register with every panel that takes over the watcher's name.
    let mut registered = None;
    let mut layout = locked(shown).layout;
    let mut told = None;
    loop {
        let owner = owner(&connection);
        if owner != registered {
            let done = owner.is_some()
                && connection.call_method(Some(WATCHER), "/StatusNotifierWatcher", Some(WATCHER), "RegisterStatusNotifierItem", &(name.as_str(),)).is_ok();
            registered = owner.filter(|_| done);
        }
        if told != Some(registered.is_some()) {
            told = Some(registered.is_some());
            on(Event::Hosted(registered.is_some()));
        }
        if changes.recv_timeout(LOOK).is_ok() {
            // One look for all of a burst.
            while changes.try_recv().is_ok() {}
            for signal in ["NewIcon", "NewTitle", "NewToolTip"] {
                connection.emit_signal(None::<&str>, ITEM, "org.kde.StatusNotifierItem", signal, &())?;
            }
            let now = locked(shown).layout;
            if now != layout {
                layout = now;
                connection.emit_signal(None::<&str>, MENU, "com.canonical.dbusmenu", "LayoutUpdated", &(layout, 0i32))?;
            }
        }
    }
}

fn owner(connection: &Connection) -> Option<String> {
    let reply = connection.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetNameOwner", &(WATCHER,));
    reply.ok()?.body().deserialize().ok()
}

/// The panel sizes at 1x and 2x, so no panel scales it.
fn pixmaps(svg: Option<&str>) -> Vec<Pixmap> {
    [16u32, 22, 24, 32, 48, 64]
        .into_iter()
        .filter_map(|size| {
            let rgba = svg.map_or_else(|| crate::glyph::tray_icon(size), |svg| crate::glyph::rasterize(svg, size))?;
            Some((size as i32, size as i32, rgba.chunks_exact(4).flat_map(|p| [p[3], p[0], p[1], p[2]]).collect()))
        })
        .collect()
}

struct Item {
    id: &'static str,
    shown: Shown,
    on: Press,
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    fn activate(&self, x: i32, y: i32) {
        (self.on)(Event::Press(Some((x as f32, y as f32))));
    }

    fn secondary_activate(&self, x: i32, y: i32) {
        self.activate(x, y);
    }

    fn context_menu(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: String) {}

    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        self.id
    }

    #[zbus(property)]
    fn title(&self) -> String {
        locked(&self.shown).title.clone()
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<Pixmap> {
        locked(&self.shown).icon.clone()
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (String, Vec<Pixmap>, String, String) {
        (String::new(), Vec::new(), locked(&self.shown).title.clone(), String::new())
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from(MENU).expect("a valid object path")
    }
}

/// `com.canonical.dbusmenu`: Open and Quit.
struct Menu {
    shown: Shown,
    on: Press,
}

type Props = HashMap<String, OwnedValue>;
/// `(ia{sv}av)`.
type Layout = (i32, Props, Vec<OwnedValue>);

fn owned<'a>(value: impl Into<Value<'a>>) -> OwnedValue {
    OwnedValue::try_from(value.into()).expect("no file descriptors in menu values")
}

fn props(id: i32, quit: &str) -> Option<Props> {
    let (key, value) = match id {
        0 => ("children-display", "submenu"),
        OPEN => ("label", "Open"),
        QUIT => ("label", quit),
        _ => return None,
    };
    Some(Props::from([(key.to_string(), owned(value))]))
}

impl Menu {
    fn props(&self, id: i32) -> Option<Props> {
        props(id, &locked(&self.shown).quit)
    }

    fn clicked(&self, id: i32, event: &str) -> bool {
        if event == "clicked" {
            match id {
                OPEN => (self.on)(Event::Press(None)),
                QUIT => (self.on)(Event::Quit),
                _ => {}
            }
        }
        self.props(id).is_some()
    }
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    fn get_layout(&self, parent_id: i32, _recursion_depth: i32, _property_names: Vec<String>) -> zbus::fdo::Result<(u32, Layout)> {
        let layout = locked(&self.shown).layout;
        let own = self.props(parent_id).ok_or_else(|| zbus::fdo::Error::InvalidArgs(format!("no menu item {parent_id}")))?;
        let children = [OPEN, QUIT].into_iter().filter(|_| parent_id == 0);
        let children = children.map(|id| owned((id, self.props(id).unwrap_or_default(), Vec::<OwnedValue>::new()))).collect();
        Ok((layout, (parent_id, own, children)))
    }

    fn get_group_properties(&self, ids: Vec<i32>, _property_names: Vec<String>) -> Vec<(i32, Props)> {
        let ids = if ids.is_empty() { vec![0, OPEN, QUIT] } else { ids };
        ids.into_iter().filter_map(|id| Some((id, self.props(id)?))).collect()
    }

    fn get_property(&self, id: i32, name: String) -> zbus::fdo::Result<OwnedValue> {
        self.props(id).and_then(|mut props| props.remove(&name)).ok_or_else(|| zbus::fdo::Error::InvalidArgs(format!("no property {name} on {id}")))
    }

    fn event(&self, id: i32, event_id: String, _data: OwnedValue, _timestamp: u32) {
        self.clicked(id, &event_id);
    }

    /// Returns the ids that were not found.
    fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>) -> Vec<i32> {
        events.into_iter().filter(|(id, event_id, _, _)| !self.clicked(*id, event_id)).map(|(id, ..)| id).collect()
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }
}
