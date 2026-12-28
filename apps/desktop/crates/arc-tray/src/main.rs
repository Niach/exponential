//! ARC in the menu bar or tray: the popup behind the icon, and the setup
//! window that connects this computer to the user's ARC. It paints the genUI
//! templates the runner sends (`exponential __tray`, [`arc_tray::runner`]);
//! what is in them and what a button does is the runner's too.

#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod login;
mod tray;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use arc_tray::{assets, runner, POPUP_WIDTH, SETUP};
use eui_core::theme::{Mode, ResolvedTheme};
use eui_core::themes::default_theme;
use eui_gpui::host::HostPlugin;
use eui_gpui::runtime::{resolve_surface_theme, ExponentialHost, HostOptions};
use eui_gpui::view::SurfaceView;
use gpui::{
    div, point, prelude::*, px, size, AnyWindowHandle, App, Bounds, ClipboardItem, Context, Entity, Hsla, Pixels, Point, SharedString, Window,
    WindowAppearance,
    WindowBounds, WindowDecorations, WindowKind, WindowOptions,
};
use serde_json::{json, Value};

/// Everything that reaches the main thread.
enum Inbound {
    Runner(Option<Value>),
    /// A pressed button's event.
    Action(Value),
    /// The tray icon, pressed at this screen position (when it is known).
    Icon(Option<(f32, f32)>),
    /// Quit in the menu Linux panels draw themselves.
    #[cfg(target_os = "linux")]
    Quit,
}

/// How long the copied code's button says so.
const COPIED: Duration = Duration::from_secs(2);
/// A press on the icon closes the popup by taking its focus; the same press
/// must not open it again.
const REOPEN: Duration = Duration::from_millis(300);
/// The runner ended by itself: start it again after this long.
const RESTART: Duration = Duration::from_secs(2);

struct Icons;

impl HostPlugin for Icons {
    fn icon(&self, name: &str) -> Option<SharedString> {
        assets::icon_path(name)
    }
}

/// One of the app's two windows: what it shows.
struct Pane {
    host: Entity<ExponentialHost>,
    /// The surface on screen and its template.
    shown: RefCell<Option<(String, String)>>,
    window: Cell<Option<AnyWindowHandle>>,
    background: Cell<Hsla>,
    /// The screens' look.
    theme: RefCell<Arc<ResolvedTheme>>,
    /// The screens.
    package: RefCell<Value>,
    /// The ARC's look is dark; Exponential's follows the system.
    dark: Cell<bool>,
}

impl Pane {
    fn new(host: Entity<ExponentialHost>) -> Self {
        Pane {
            host,
            shown: RefCell::default(),
            window: Cell::default(),
            background: Cell::new(gpui::black()),
            theme: RefCell::new(default_theme()),
            package: RefCell::new(Value::Null),
            dark: Cell::new(true),
        }
    }

    fn mode(&self, cx: &App) -> Mode {
        let light = matches!(cx.window_appearance(), WindowAppearance::Light | WindowAppearance::VibrantLight);
        if light && !self.dark.get() { Mode::Light } else { Mode::Dark }
    }

    /// The system went dark or light, or the screens' look is another.
    fn follow_mode(&self, cx: &mut App) {
        let mode = self.mode(cx);
        let theme = self.theme.borrow().clone();
        self.background.set(eui_gpui::paint::parts::theme_color(Some(&theme), mode, "background").unwrap_or_else(gpui::black));
        self.host.update(cx, |host, cx| host.set_mode(mode, cx));
    }

    /// The runner's screens: from a new one too, after an update. Without a
    /// theme they are Exponential's.
    fn install(&self, package: &Value, dark: bool, cx: &mut App) {
        if *self.package.borrow() == *package && self.dark.get() == dark {
            return;
        }
        let theme = match package.get("theme").map(resolve_surface_theme).transpose() {
            Ok(theme) => theme.unwrap_or_else(default_theme),
            Err(issues) => return log::error!("the screens' theme: {issues:?}"),
        };
        let issues = self.host.update(cx, |host, cx| {
            host.set_theme(Some(theme.clone()), cx);
            host.install_package(package)
        });
        self.theme.replace(theme);
        self.dark.set(dark);
        self.follow_mode(cx);
        if !issues.is_empty() {
            log::error!("the screens: {issues:?}");
        }
        *self.package.borrow_mut() = package.clone();
        // The next state opens it anew.
        if let Some((id, _)) = self.shown.take() {
            let close = json!({"version": eui_core::catalog::A2UI_VERSION, "deleteSurface": {"surfaceId": id}});
            self.host.update(cx, |host, cx| host.receive_trusted(&close, cx));
        }
    }
}

struct Tray {
    runner: RefCell<Option<runner::Runner>>,
    tx: flume::Sender<Inbound>,
    state: RefCell<Value>,
    setup: Pane,
    popup: Pane,
    /// The popup's page, the runner's word: its template and its data's key.
    page: RefCell<String>,
    icon: tray::Icon,
    /// The icon as last drawn.
    drawn: RefCell<Value>,
    popup_closed: Cell<Option<Instant>>,
    /// Where the icon was when the popup opened.
    popup_at: Cell<Option<(f32, f32)>>,
    copied: Cell<Option<Instant>>,
    quitting: Cell<bool>,
    /// The system started the app ([`HIDDEN`]).
    hidden: bool,
}

/// Started by the system at sign-in: nothing opens by itself.
const HIDDEN: &str = "--hidden";

impl Tray {
    fn start_runner(&self, start: runner::Start) {
        let tx = self.tx.clone();
        let started = runner::start(start, move |state| {
            let _ = tx.send(Inbound::Runner(state));
        });
        match started {
            Ok(runner) => *self.runner.borrow_mut() = Some(runner),
            Err(err) => {
                log::error!("start the runner: {err}");
                let _ = self.tx.send(Inbound::Runner(None));
            }
        }
    }

    fn send(&self, press: Value) {
        if let Some(runner) = self.runner.borrow().as_ref() {
            runner.send(press);
        }
    }

    fn pane(&self, setup: bool) -> &Pane {
        if setup { &self.setup } else { &self.popup }
    }

    /// Paints `template` with `data` in `pane`: the same screen only takes
    /// the new data, so nothing on it jumps.
    fn paint(pane: &Pane, template: &str, data: &Value, cx: &mut App) {
        let same = pane.shown.borrow().as_ref().filter(|(_, shown)| shown == template).map(|(id, _)| id.clone());
        pane.host.update(cx, |host, cx| {
            let mut messages = Vec::new();
            match same {
                Some(id) => messages.push(json!({"version": eui_core::catalog::A2UI_VERSION, "updateDataModel": {"surfaceId": id, "path": "/", "value": data}})),
                None => {
                    let id = host.mint_surface_id(template);
                    messages.extend(eui_core::host::package::template_messages(&pane.package.borrow(), template, &id, Some(data)).unwrap_or_default());
                    let before = pane.shown.borrow_mut().replace((id, template.to_string()));
                    messages.extend(before.map(|(id, _)| json!({"version": eui_core::catalog::A2UI_VERSION, "deleteSurface": {"surfaceId": id}})));
                }
            }
            for message in &messages {
                host.receive_trusted(message, cx);
            }
        });
    }

    fn surface(pane: &Pane, cx: &App) -> Option<Entity<SurfaceView>> {
        let shown = pane.shown.borrow();
        pane.host.read(cx).surface(&shown.as_ref()?.0)
    }

    fn close(&self, pane: &Pane, cx: &mut App) {
        if let Some(window) = pane.window.take() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    }

    /// The state changed: both windows follow.
    fn show(self: &Rc<Self>, cx: &mut App) {
        let state = self.state.borrow().clone();
        match state["setup"]["screen"].as_str() {
            Some(screen) => {
                let mut data = state["setup"]["data"].clone();
                if screen == "scan" {
                    let copied = self.copied.get().is_some_and(|at| at.elapsed() < COPIED);
                    data["copyLabel"] = if copied { "Copied" } else { "Can’t scan? Copy the code" }.into();
                }
                Self::paint(&self.setup, screen, &data, cx);
                if self.setup.window.get().is_none() {
                    self.open_setup(cx);
                }
            }
            None => self.close(&self.setup, cx),
        }
        let page = state["page"].as_str().unwrap_or("tray").to_string();
        let height = self.height();
        let turned = self.page.replace(page.clone()) != page;
        self.paint_popup(cx);
        if turned || self.height() != height {
            self.resize_popup(self.height(), cx);
        }
        self.draw_icon(&state["icon"]);
        if state["front"] == true {
            match self.setup.window.get() {
                Some(window) => {
                    let _ = window.update(cx, |_, window, _| window.activate_window());
                    cx.activate(true);
                }
                None => self.open_popup(None, cx),
            }
        }
    }

    fn paint_popup(&self, cx: &mut App) {
        let state = self.state.borrow().clone();
        let page = self.page.borrow().clone();
        if state[&page].is_object() {
            Self::paint(&self.popup, &page, &state[&page], cx);
        }
    }

    fn open_setup(self: &Rc<Self>, cx: &mut App) {
        self.close(&self.popup, cx);
        let bounds = Bounds::centered(None, size(px(SETUP.0), px(SETUP.1)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui::TitlebarOptions { title: Some("ARC".into()), appears_transparent: cfg!(target_os = "macos"), ..Default::default() }),
            is_resizable: false,
            app_id: Some(tray::APP_ID.into()),
            window_decorations: Some(WindowDecorations::Server),
            ..Default::default()
        };
        let opened = cx.open_window(options, |window, cx| {
            let tray = self.clone();
            window.on_window_should_close(cx, move |_, _| {
                tray.setup.window.take();
                tray.send(json!({"do": "later"}));
                true
            });
            cx.new(|cx| View::new(self.clone(), true, window, cx))
        });
        match opened {
            Ok(window) => self.setup.window.set(Some(window.into())),
            Err(err) => log::error!("the setup window: {err:#}"),
        }
        cx.activate(true);
    }

    fn open_popup(self: &Rc<Self>, at: Option<(f32, f32)>, cx: &mut App) {
        if self.popup.window.get().is_some() {
            self.send(json!({"do": "closed"}));
            return self.close(&self.popup, cx);
        }
        if self.popup_closed.get().is_some_and(|closed| closed.elapsed() < REOPEN) {
            return;
        }
        self.popup_at.set(at);
        self.paint_popup(cx);
        self.show_popup(cx);
    }

    /// The popup's window, its page's height tall, at the icon.
    fn show_popup(self: &Rc<Self>, cx: &mut App) {
        let height = self.height();
        let (kind, bounds) = place(self.popup_at.get(), size(px(POPUP_WIDTH), px(height)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            kind,
            is_resizable: false,
            is_movable: false,
            is_minimizable: false,
            app_id: Some(tray::APP_ID.into()),
            window_decorations: Some(WindowDecorations::Client),
            ..Default::default()
        };
        match cx.open_window(options, |window, cx| cx.new(|cx| View::new(self.clone(), false, window, cx))) {
            Ok(window) => self.popup.window.set(Some(window.into())),
            Err(err) => log::error!("the popup: {err:#}"),
        }
        cx.activate(true);
    }

    /// The page's height, once it is on screen: `state` may be ahead of it.
    fn height(&self) -> f32 {
        self.state.borrow()["height"][&*self.page.borrow()].as_f64().unwrap_or(480.0) as f32
    }

    /// Exponential's icon, with a dot while the microphone is open.
    fn draw_icon(&self, icon: &Value) {
        if *self.drawn.borrow() == *icon {
            return;
        }
        self.icon.draw(icon["title"].as_str(), icon["svg"].as_str(), icon["tint"] != false);
        *self.drawn.borrow_mut() = icon.clone();
    }

    /// The page changed: a popup that hangs above the icon (a taskbar at the
    /// bottom) keeps its bottom edge, so it opens again at its new top; one
    /// below the icon grows down.
    fn resize_popup(self: &Rc<Self>, height: f32, cx: &mut App) {
        let Some(window) = self.popup.window.get() else { return };
        let (kind, bounds) = place(self.popup_at.get(), size(px(POPUP_WIDTH), px(height)), cx);
        let same_top = window.update(cx, |_, window, _| window.bounds().origin.y == bounds.origin.y).unwrap_or(true);
        if same_top || !matches!(kind, WindowKind::Normal) {
            let _ = window.update(cx, |_, window, _| window.resize(size(px(POPUP_WIDTH), px(height))));
            return;
        }
        self.popup.window.take();
        let _ = window.update(cx, |_, window, _| window.remove_window());
        self.show_popup(cx);
    }

    fn act(self: &Rc<Self>, action: &Value, cx: &mut App) {
        let name = action["name"].as_str().unwrap_or_default();
        match name {
            "copy_code" => {
                let ticket = self.state.borrow()["setup"]["data"]["ticket"].as_str().unwrap_or_default().to_string();
                cx.write_to_clipboard(ClipboardItem::new_string(ticket));
                self.copied.set(Some(Instant::now()));
                self.show(cx);
                let tray = self.clone();
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(COPIED).await;
                    cx.update(|cx| tray.show(cx));
                })
                .detach();
            }
            "quit" => {
                self.quitting.set(true);
                self.send(json!({"do": "quit"}));
            }
            _ => {
                let mut press = action["context"].as_object().cloned().unwrap_or_default();
                press.insert("do".into(), name.into());
                self.send(press.into());
            }
        }
    }

    fn handle(self: &Rc<Self>, event: Inbound, cx: &mut App) {
        match event {
            Inbound::Runner(Some(state)) => {
                // A second start: the first app came to the front instead.
                if state["already"] == true {
                    return cx.quit();
                }
                if state["package"].is_object() {
                    let dark = state["dark"] != false;
                    self.popup.install(&state["package"], dark, cx);
                    // The setup's own look. An older runner names one for both.
                    match &state["setupPackage"] {
                        own if own.is_object() => self.setup.install(own, true, cx),
                        _ => self.setup.install(&state["package"], dark, cx),
                    }
                    return;
                }
                // Set up: from now on it opens at sign-in, unless "Run in
                // the background" is off (#EXP-2931).
                #[cfg(target_os = "macos")]
                {
                    let settings = &state["settings"];
                    let off = settings["hasBackground"] == true && settings["background"] == false;
                    if off {
                        login::keep_closed_at_login();
                    } else if settings["paired"] == true {
                        login::open_at_login();
                    }
                }
                *self.state.borrow_mut() = state;
                self.show(cx);
            }
            Inbound::Runner(None) if self.quitting.get() => cx.quit(),
            Inbound::Runner(None) => {
                self.runner.take();
                let tray = self.clone();
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(RESTART).await;
                    let start = if tray.hidden { runner::Start::Hidden } else { runner::Start::Again };
                    tray.start_runner(start);
                })
                .detach();
            }
            Inbound::Action(action) => self.act(&action, cx),
            // Opened again: the popup hangs from the icon all the same.
            #[cfg(not(target_os = "linux"))]
            Inbound::Icon(None) if self.setup.window.get().is_none() => self.open_popup(tray::at(), cx),
            Inbound::Icon(at) => match self.setup.window.get() {
                Some(window) => {
                    let _ = window.update(cx, |_, window, _| window.activate_window());
                    cx.activate(true);
                }
                None => self.open_popup(at, cx),
            },
            #[cfg(target_os = "linux")]
            Inbound::Quit => self.act(&json!({"name": "quit"}), cx),
        }
    }
}

/// Where the popup goes: at the icon, inside its screen. Wayland places no
/// windows for an app: there it is a layer in the corner the panel is in.
fn place(at: Option<(f32, f32)>, size: gpui::Size<Pixels>, cx: &App) -> (WindowKind, Bounds<Pixels>) {
    const GAP: f32 = 8.0;
    let at = at.filter(|at| *at != (0.0, 0.0));
    let (screens, primary) = screens(cx);
    let screen = at.and_then(|(x, y)| screens.iter().find(|screen| screen.contains(&point(px(x), px(y)))).copied()).or(primary);
    let Some(screen) = screen else {
        return (WindowKind::Normal, Bounds { origin: Point::default(), size });
    };
    let top = match at {
        Some((_, y)) => px(y) < screen.center().y,
        None => cfg!(target_os = "macos") || std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| desktop.to_lowercase().contains("gnome")),
    };
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
        let layer = LayerShellOptions {
            namespace: tray::APP_ID.into(),
            layer: Layer::Top,
            anchor: Anchor::RIGHT | if top { Anchor::TOP } else { Anchor::BOTTOM },
            margin: Some((px(GAP), px(GAP), px(GAP), px(GAP))),
            keyboard_interactivity: KeyboardInteractivity::OnDemand,
            ..Default::default()
        };
        return (WindowKind::LayerShell(layer), Bounds { origin: Point::default(), size });
    }
    // The panel's own height, when the icon's place isn't known.
    const PANEL: f32 = 40.0;
    let x = at.map_or(screen.right() - size.width, |(x, _)| px(x) - size.width / 2.0);
    let y = match at {
        Some((_, y)) if top => px(y + GAP),
        Some((_, y)) => px(y - GAP) - size.height,
        None if top => screen.top() + px(PANEL),
        None => screen.bottom() - px(PANEL) - size.height,
    };
    let x = x.min(screen.right() - size.width - px(GAP)).max(screen.left() + px(GAP));
    let y = y.min(screen.bottom() - size.height - px(GAP)).max(screen.top() + px(GAP));
    (WindowKind::Normal, Bounds { origin: point(x, y), size })
}

/// Every screen, and the main one. A window without a display is placed
/// on the main one, at these coordinates.
#[cfg(not(target_os = "macos"))]
fn screens(cx: &App) -> (Vec<Bounds<Pixels>>, Option<Bounds<Pixels>>) {
    (cx.displays().iter().map(|screen| screen.bounds()).collect(), cx.primary_display().map(|screen| screen.bounds()))
}

/// gpui's displays on macOS each have their origin at 0; a window without a
/// display takes these, the screen with the menu bar's top left at 0.
#[cfg(target_os = "macos")]
fn screens(_: &App) -> (Vec<Bounds<Pixels>>, Option<Bounds<Pixels>>) {
    let screens: Vec<_> = tray::screens().into_iter().map(|(bounds, _)| bounds).collect();
    let primary = screens.first().copied();
    (screens, primary)
}

/// A window's content.
struct View {
    tray: Rc<Tray>,
    setup: bool,
    _subscriptions: Vec<gpui::Subscription>,
}

impl View {
    fn new(tray: Rc<Tray>, setup: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let host = if setup { &tray.setup.host } else { &tray.popup.host };
        let mut subscriptions = vec![
            cx.observe(host, |_, _, cx| cx.notify()),
            cx.observe_window_appearance(window, |view: &mut Self, _, cx| view.tray.clone().pane(view.setup).follow_mode(cx)),
        ];
        if !setup {
            // A press anywhere else puts the popup away.
            let was = Cell::new(false);
            subscriptions.push(cx.observe_window_activation(window, move |view: &mut Self, window, _| {
                if window.is_window_active() {
                    was.set(true);
                } else if was.get() {
                    // Not one that made way for the same popup at a new size.
                    if view.tray.popup.window.get() == Some(window.window_handle()) {
                        view.tray.popup.window.take();
                        view.tray.popup_closed.set(Some(Instant::now()));
                        // It opens on its first page again.
                        view.tray.send(json!({"do": "closed"}));
                    }
                    window.remove_window();
                }
            }));
        }
        View { tray, setup, _subscriptions: subscriptions }
    }
}

impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = self.tray.pane(self.setup);
        let surface = Tray::surface(pane, cx);
        if let Some(surface) = &surface {
            let height = f32::from(window.viewport_size().height);
            surface.update(cx, |view, cx| view.set_viewport_height(height, cx));
        }
        div().id("page").size_full().overflow_y_scroll().bg(pane.background.get()).children(surface)
    }
}

/// What went wrong, on stderr.
struct Stderr;

impl log::Log for Stderr {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("arc-tray {}: {}", record.level(), record.args());
        }
    }

    fn flush(&self) {}
}

fn main() {
    disclaim::run_trampoline_if_asked();
    if log::set_logger(&Stderr).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    let (tx, rx) = flume::unbounded::<Inbound>();
    // The setup window and the popup come and go; the icon stays.
    let application = gpui_platform::application().with_assets(assets::Assets).with_quit_mode(gpui::QuitMode::Explicit);
    // In the menu bar only: no Dock icon, from the start (LSUIElement says so
    // too, but gpui would make it a regular app once it launched).
    #[cfg(target_os = "macos")]
    let application = application.with_windowing(gpui::WindowingRequest::Headless);
    {
        let tx = tx.clone();
        // macOS: the app opened again from Finder.
        application.on_reopen(move |_| {
            let _ = tx.send(Inbound::Icon(None));
        });
    }
    application.run(move |cx: &mut App| {
        gpui_component::init(cx);
        let _ = cx.text_system().add_fonts(assets::fonts());
        let mut host = || {
            let actions = tx.clone();
            let options = HostOptions {
                mode: Mode::Dark,
                plugin: Rc::new(Icons),
                on_send: Some(Rc::new(move |message: &Value| {
                    if let Some(action) = message.get("action") {
                        let _ = actions.send(Inbound::Action(action.clone()));
                    }
                })),
                on_issue: Some(Rc::new(|issue| log::error!("genUI: {issue:?}"))),
                ..Default::default()
            };
            cx.new(|cx| ExponentialHost::new(options, cx))
        };
        let (setup, popup) = (Pane::new(host()), Pane::new(host()));
        let clicks = tx.clone();
        let icon = tray::start(move |event| {
            let _ = clicks.send(match event {
                tray::Event::Press(at) => Inbound::Icon(at),
                #[cfg(target_os = "linux")]
                tray::Event::Quit => Inbound::Quit,
            });
        });
        let tray = Rc::new(Tray {
            runner: RefCell::new(None),
            tx,
            state: RefCell::new(json!({})),
            setup,
            popup,
            page: RefCell::new("tray".into()),
            icon,
            drawn: RefCell::new(Value::Null),
            popup_closed: Cell::new(None),
            popup_at: Cell::new(None),
            copied: Cell::new(None),
            quitting: Cell::new(false),
            hidden: std::env::args().any(|arg| arg == HIDDEN),
        });
        tray.start_runner(if tray.hidden { runner::Start::Hidden } else { runner::Start::Opened });
        cx.spawn(async move |cx| {
            while let Ok(event) = rx.recv_async().await {
                cx.update(|cx| tray.handle(event, cx));
            }
        })
        .detach();
    });
}
