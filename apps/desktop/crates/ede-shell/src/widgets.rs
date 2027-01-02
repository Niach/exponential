//! #AOS-3: the placed widgets on screen. `slots.rs` says where a person's
//! widgets are, the apps on the Engine paint them ([`follow`] keeps their
//! surfaces to what is on screen), `readings.rs` gives the shipped ones this
//! computer's readings. A dock widget and one in the start menu are leaves
//! of those documents, a desktop widget is a layer surface on the `bottom`
//! layer (over the ground, under the windows), stacked down the top right.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

use ede_ui::{Document, SurfaceHeader};
use eengine_runner::paint::Ctx;
use eui_core::host::{package_widgets, ParsedSource};
use eui_gpui::runtime::Emit;
use eui_gpui::view::SurfaceView;
use gpui::{
    canvas, div,
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
    point, prelude::*, px, size, AnyElement, AnyWindowHandle, App, Bounds, Context, Entity, Subscription, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
};
use serde_json::{json, Map, Value};

use crate::engine::{self, details_surface, widget_surface, Running, SharedEngine};
use crate::computer::{self, Computer};
use crate::designer::{self, Designer};
use crate::slots::{Placed, Slots, DESKTOP, DOCK_LEFT, DOCK_RIGHT, START_MENU};
use crate::readings::{self, System};
use crate::SharedShell;

/// The details popup, anchored at the pressed widget.
pub const DETAIL: &str = "applet-widget";
/// The package whose widgets carry the agent's name.
const ASK_APP: &str = "at-exponential-ask";
/// How often the agent and the devices are looked at while a widget shows them.
const COMPUTER_EVERY: Duration = Duration::from_secs(5);
/// A dock widget's frame in the taskbar: `widget_button.<placement>`.
const BUTTON: &str = "widget_button";
/// A widget's leaf in the taskbar and the start menu, the details' in their popup.
const LEAF: &str = "widget_leaf";
const DETAILS_LEAF: &str = "details_leaf";
/// A dock widget is laid out from the left at this width and takes its content's.
const DOCK_MAX: f32 = 240.0;
const DOCK_HEIGHT: f32 = 32.0;
const DETAILS_SIZE: (f32, f32) = (380.0, 420.0);
/// The colour picker starts this soon after a press in the widget, or not at all.
const PRESS: Duration = Duration::from_secs(1);

pub type Shared = Rc<RefCell<Widgets>>;
/// A colour pick's end: the app, its placement, the colour (None: cancelled).
pub type Picked = (String, String, Result<Option<(u8, u8, u8)>, String>);

/// A surface as an app paints it now.
struct Painted {
    ctx: Weak<Ctx>,
    template: String,
    params: Map<String, Value>,
    size: String,
}

/// The screen open beside a widget.
#[derive(Clone)]
struct Details {
    id: String,
    screen: String,
    params: Map<String, Value>,
}

pub struct Widgets {
    pub slots: Slots,
    painted: HashMap<String, Painted>,
    /// The desktop's widgets as they stand (surface, app instance, size) and their windows.
    desktop: Vec<(String, usize, String)>,
    windows: Vec<AnyWindowHandle>,
    /// The dock widgets' own widths, by painted leaf.
    widths: HashMap<String, f32>,
    details: Option<Details>,
    /// The details of a widget outside the taskbar.
    details_window: Option<AnyWindowHandle>,
    details_height: Rc<Cell<f32>>,
    /// The start menu is on screen (or about to be).
    menu_open: bool,
    pub designer: Designer,
    /// The agent and the devices were last looked at then.
    computer_at: Option<Instant>,
    /// The last press in a widget.
    pressed: Rc<Cell<Option<Instant>>>,
}

impl Widgets {
    pub fn new(slots: Slots) -> Shared {
        Rc::new(RefCell::new(Widgets {
            slots,
            painted: HashMap::new(),
            desktop: Vec::new(),
            windows: Vec::new(),
            widths: HashMap::new(),
            details: None,
            details_window: None,
            details_height: Rc::default(),
            menu_open: false,
            designer: Designer::default(),
            computer_at: None,
            pressed: Rc::default(),
        }))
    }

    pub fn save(&self) {
        if !crate::clipboard::demo() {
            crate::settings::persist_shell(self.slots.saved());
        }
    }

    /// The live view of a painted surface.
    /// Where the desktop's widgets stand on a display `width` wide.
    pub fn desktop_rects(&self, width: f32) -> Vec<(f32, f32, f32, f32)> {
        let sizes: Vec<String> = self.desktop.iter().map(|(_, _, size)| size.clone()).collect();
        (0..sizes.len())
            .map(|n| {
                let (size, top, right) = engine::widget_slot(n, &sizes);
                (width - (right + size.width) as f32, top as f32, size.width as f32, size.height as f32)
            })
            .collect()
    }

    fn view(&self, surface: &str, cx: &App) -> Option<Entity<SurfaceView>> {
        let ctx = self.painted.get(surface)?.ctx.upgrade()?;
        let live = ctx.surfaces.borrow().live(surface).to_string();
        ctx.host.read(cx).surface(&live)
    }
}

/// What the shell does for the apps on its engines.
pub struct ShellDesk {
    pub shell: SharedShell,
    pub system: Rc<RefCell<System>>,
}

impl engine::Desk for ShellDesk {
    fn navigate(&self, app: &str, placement: &str, details: bool, screen: &str, params: &Map<String, Value>, cx: &mut App) -> bool {
        let windowed = with_running(&self.shell, app, |r| !r.app.reads_system()).unwrap_or(true);
        // The surface is mid-press: after it.
        if windowed {
            let (shell, app) = (self.shell.clone(), app.to_string());
            cx.defer(move |cx| {
                menu_close(&shell, cx);
                crate::bring_forward(&shell, &[&app]);
            });
            return false;
        }
        let (shell, id, to) = (self.shell.clone(), placement.to_string(), Details { id: placement.to_string(), screen: screen.to_string(), params: params.clone() });
        cx.defer(move |cx| {
            let same = shell.borrow().widgets.borrow().details.as_ref().is_some_and(|d| d.id == id && d.screen == to.screen);
            if same && !details {
                details_close(&shell, cx);
            } else {
                details_show(&shell, to, cx);
            }
        });
        true
    }

    fn bind(&self, app: &str, source: &ParsedSource, emit: Emit) -> Option<u64> {
        self.system.borrow_mut().bind(app, source, emit)
    }

    fn unbind(&self, id: u64) {
        self.system.borrow_mut().unbind(id);
    }

    fn mailbox(&self) -> crate::mailbox::Shared {
        self.shell.borrow().mailbox.clone()
    }

    fn call(&self, app: &str, placement: &str, call: &str, cx: &mut App) -> Result<(), String> {
        if !just_pressed(&self.shell.borrow().widgets.borrow().pressed) {
            return Err(format!("{call} runs from a press"));
        }
        let shell = self.shell.clone();
        if call == "ask" {
            cx.defer(move |cx| {
                menu_close(&shell, cx);
                crate::assistant_open(&shell, cx);
            });
            return Ok(());
        }
        let (app, placement) = (app.to_string(), placement.to_string());
        cx.defer(move |cx| {
            // The crosshair is over everything: the details make way.
            details_close(&shell, cx);
            menu_close(&shell, cx);
            let tx = shell.borrow().picked_tx.clone();
            std::thread::spawn(move || {
                let picked = crate::control::connect().and_then(|mut ede| readings::pick_color(&mut ede)).map_err(|e| e.to_string());
                let _ = tx.send((app, placement, picked));
            });
        });
        Ok(())
    }
}

/// A press in the start menu that opened something closes the menu.
fn menu_close(shell: &SharedShell, cx: &mut App) {
    if shell.borrow().surfaces.is_open("start-menu") {
        crate::close(shell, "start-menu", cx);
        crate::dispatch(shell, uicore_model::ShellEvent::StartMenuClose, cx);
    }
}

/// Did a person just press a widget? Each press counts once.
fn just_pressed(pressed: &Cell<Option<Instant>>) -> bool {
    pressed.take().is_some_and(|at| at.elapsed() < PRESS)
}

/// The engines with widgets: the installed apps', the login's team apps'.
pub fn engines(shell: &SharedShell) -> Vec<SharedEngine> {
    let s = shell.borrow();
    s.system_engine.iter().chain(&s.engine).cloned().collect()
}

/// The app a placement names by its key: a team's app and the same one
/// installed here are two.
fn with_running<R>(shell: &SharedShell, app: &str, f: impl FnOnce(&Running) -> R) -> Option<R> {
    engines(shell).iter().find_map(|e| e.borrow().running.iter().position(|r| r.app.key() == app).map(|i| (e.clone(), i))).map(|(e, i)| f(&e.borrow().running[i]))
}

/// A widget of the running apps that is to be on screen.
struct Wanted {
    surface: String,
    ctx: Rc<Ctx>,
    template: String,
    params: Map<String, Value>,
    size: String,
}

/// The placed widget as its running app has it, and its title.
fn wanted(shell: &SharedShell, placed: &Placed) -> Option<(Wanted, String)> {
    with_running(shell, &placed.app, |r| {
        let widget = package_widgets(&r.package()).into_iter().find(|w| w.screen == placed.screen)?;
        let screen = r.screen(&placed.screen, &placed.params)?;
        let params = with_placement(screen.params, &placed.id);
        let title = named(shell, &placed.app, screen.title, screen.icon).0;
        Some((Wanted { surface: widget_surface(&placed.id), ctx: r.ctx.clone(), template: widget.template, params, size: widget.size }, title))
    })?
}

/// A widget's title and icon as a person reads them: the Ask widget is
/// called after the agent that answers.
pub fn named(shell: &SharedShell, app: &str, title: String, icon: Option<String>) -> (String, Option<String>) {
    if app != ASK_APP {
        return (title, icon);
    }
    let system = shell.borrow().system.clone();
    let (title, icon) = system.borrow().computer().ask();
    (title.into(), Some(icon.into()))
}

/// The placed widget's title and icon, while its app runs.
pub fn label(shell: &SharedShell, placed: &Placed) -> Option<(String, Option<String>)> {
    let screen = with_running(shell, &placed.app, |r| r.screen(&placed.screen, &placed.params))??;
    Some(named(shell, &placed.app, screen.title, screen.icon))
}

fn with_placement(mut params: Map<String, Value>, id: &str) -> Map<String, Value> {
    params.insert("placement".into(), json!(id));
    params
}

/// The details' screen, and its title.
fn wanted_details(shell: &SharedShell, placed: &Placed, details: &Details) -> Option<(Wanted, String)> {
    with_running(shell, &placed.app, |r| {
        let mut params = placed.params.clone();
        params.extend(details.params.clone());
        let screen = r.screen(&details.screen, &params)?;
        Some((Wanted { surface: details_surface(&placed.id), ctx: r.ctx.clone(), template: screen.screen, params: with_placement(screen.params, &placed.id), size: String::new() }, screen.title))
    })?
}

/// The surfaces, the desktop's windows and `/widgets` follow the slots, the
/// running apps and what is open. What is gone paints nothing any more, so
/// nothing is read for it.
pub fn follow(shell: &SharedShell, cx: &mut App) {
    let widgets = shell.borrow().widgets.clone();
    carry(shell, &widgets);
    let mut wants: Vec<Wanted> = Vec::new();
    let mut feed = Map::new();
    let slots = widgets.borrow().slots.clone();
    let menu_open = widgets.borrow().menu_open;
    let mut desktop = Vec::new();
    for (slot, key) in [(DOCK_LEFT, "left"), (DOCK_RIGHT, "right"), (START_MENU, "startMenu"), (DESKTOP, "")] {
        let shown: Vec<(Wanted, String)> = slots.of(slot).iter().filter(|_| slot != START_MENU || menu_open).filter_map(|p| wanted(shell, p)).collect();
        if slot == DESKTOP {
            desktop = shown.iter().map(|(w, _)| (w.surface.clone(), Rc::as_ptr(&w.ctx) as usize, w.size.clone())).collect();
        } else {
            let entry = |(w, label): &(Wanted, String)| json!({"id": w.params["placement"], "label": label});
            feed.insert(key.into(), shown.iter().map(entry).collect());
        }
        wants.extend(shown.into_iter().map(|(w, _)| w));
    }
    let details = widgets.borrow().details.clone();
    let details = details.and_then(|d| Some((d.id.clone(), wanted_details(shell, slots.get(&d.id)?.1, &d)?)));
    feed.insert("detail".into(), json!({"id": details.as_ref().map(|(id, _)| id)}));
    wants.extend(details.map(|(_, (w, _))| w));

    // No borrow is held while a surface goes or comes: its sources bind.
    let gone: Vec<(String, Painted)> = {
        let mut w = widgets.borrow_mut();
        let gone: Vec<String> = w.painted.iter().filter(|(surface, p)| !wants.iter().any(|w| w.surface == **surface && Weak::as_ptr(&p.ctx) == Rc::as_ptr(&w.ctx))).map(|(surface, _)| surface.clone()).collect();
        gone.into_iter().filter_map(|surface| w.painted.remove_entry(&surface)).collect()
    };
    for (surface, painted) in gone {
        if let Some(ctx) = painted.ctx.upgrade() {
            ctx.receive(&eengine_runner::runner::delete_message(&surface), cx);
        }
    }
    for w in wants {
        let same = widgets.borrow().painted.get(&w.surface).is_some_and(|p| p.template == w.template && p.params == w.params);
        if !same {
            engine::paint(&w.ctx, &w.surface, &w.template, &w.params, cx);
            widgets.borrow_mut().painted.insert(w.surface, Painted { ctx: Rc::downgrade(&w.ctx), template: w.template, params: w.params, size: w.size });
        }
    }
    desktop_follow(&widgets, desktop, cx);
    shell.borrow_mut().feed.set("/widgets", Value::Object(feed));
    designer::feed(shell);
    crate::refresh(shell, cx);
    crate::wake_loop();
}

/// The desktop widgets that showed by themselves before the slots, written
/// into the desktop the first time their apps run.
fn carry(shell: &SharedShell, widgets: &Shared) {
    let Some(target) = shell.borrow().engine_on.as_deref().and_then(|on| on.split(':').next()).map(String::from) else { return };
    let engine = if target == "local" { shell.borrow().system_engine.clone() } else { shell.borrow().engine.clone() };
    let Some(engine) = engine else { return };
    let shown: Vec<(String, String)> = engine.borrow().running.iter().filter(|r| target != "local" || r.app.keeps_records()).flat_map(|r| package_widgets(&r.package()).into_iter().map(|w| (r.app.key().to_string(), w.screen))).collect();
    let mut w = widgets.borrow_mut();
    if w.slots.carry_desktop(&target, &shown) {
        w.save();
    }
}

/// The desktop's widgets, a window each.
fn desktop_follow(widgets: &Shared, desktop: Vec<(String, usize, String)>, cx: &mut App) {
    if widgets.borrow().desktop == desktop {
        return;
    }
    let up = std::mem::take(&mut widgets.borrow_mut().windows);
    for handle in up {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
    let sizes: Vec<String> = desktop.iter().map(|(_, _, size)| size.clone()).collect();
    for (n, (surface, ..)) in desktop.iter().enumerate() {
        let (sz, top, right) = engine::widget_slot(n, &sizes);
        let options = WindowOptions {
            kind: WindowKind::LayerShell(LayerShellOptions {
                namespace: "exponential-shell:widget".into(),
                layer: Layer::Bottom,
                anchor: Anchor::TOP | Anchor::RIGHT,
                exclusive_zone: None,
                exclusive_edge: None,
                margin: Some((px(top as f32), px(right as f32), px(0.0), px(0.0))),
                keyboard_interactivity: KeyboardInteractivity::OnDemand,
            }),
            window_bounds: Some(WindowBounds::Windowed(Bounds { origin: point(px(0.0), px(0.0)), size: size(px(sz.width as f32), px(sz.height as f32)) })),
            titlebar: None,
            focus: false,
            is_resizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        if let Some(handle) = window_of(widgets, surface, options, cx) {
            tracing::info!(%surface, "widget opened");
            widgets.borrow_mut().windows.push(handle);
        }
    }
    widgets.borrow_mut().desktop = desktop;
}

/// A window that shows one painted surface.
struct SurfaceWindow {
    widgets: Shared,
    surface: String,
    _host: Subscription,
}

impl Render for SurfaceWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = self.widgets.borrow().view(&self.surface, cx);
        let pressed = self.widgets.borrow().pressed.clone();
        let height = f32::from(window.viewport_size().height);
        div().size_full().children(view.map(|view| {
            view.update(cx, |v, cx| {
                v.set_viewport_height(height, cx);
                v.set_fill_height(true, cx);
            });
            pressable(view, pressed)
        }))
    }
}

fn window_of(widgets: &Shared, surface: &str, options: WindowOptions, cx: &mut App) -> Option<AnyWindowHandle> {
    let ctx = widgets.borrow().painted.get(surface)?.ctx.upgrade()?;
    let app_id = ctx.runner.borrow().as_ref().map(|r| r.app_id().to_string());
    let (host, options) = (ctx.host.clone(), WindowOptions { app_id, ..options });
    let (widgets, surface) = (widgets.clone(), surface.to_string());
    match cx.open_window(options, |_, cx| cx.new(|cx| SurfaceWindow { widgets, surface, _host: cx.observe(&host, |_, _, cx| cx.notify()) })) {
        Ok(handle) => Some(handle.into()),
        Err(e) => {
            tracing::warn!("widget: {e}");
            None
        }
    }
}

/// A widget's view; a press in it is remembered ([`PRESS`]).
fn pressable(view: Entity<SurfaceView>, pressed: Rc<Cell<Option<Instant>>>) -> impl IntoElement {
    let keyed = pressed.clone();
    div()
        .size_full()
        .capture_any_mouse_up(move |_, _, _| pressed.set(Some(Instant::now())))
        .capture_key_down(move |_, _, _| keyed.set(Some(Instant::now())))
        .child(view)
}

/// The surface a claimed leaf of `document` shows.
fn leaf_surface(widgets: &Widgets, component_id: &str) -> Option<String> {
    if component_id == DETAILS_LEAF {
        return widgets.details.as_ref().map(|d| details_surface(&d.id));
    }
    component_id.strip_prefix(LEAF).and_then(|rest| rest.strip_prefix('.')).map(|seg| widget_surface(&crate::instance_key(seg)))
}

/// Is this Embed one of the widgets' leaves?
pub fn is_leaf(component_id: &str) -> bool {
    component_id == DETAILS_LEAF || component_id.strip_prefix(LEAF).is_some_and(|rest| rest.starts_with('.'))
}

pub fn leaf_height(widgets: &Shared, document: &str, component_id: &str, width: f32, window: &mut Window, cx: &mut App) -> Option<f32> {
    let w = widgets.borrow();
    let surface = leaf_surface(&w, component_id);
    if component_id == DETAILS_LEAF {
        let view = surface.and_then(|surface| w.view(&surface, cx));
        let height = view.map_or(0.0, |view| f32::from(view.update(cx, |v, cx| v.measure_at(Some(width), window, cx)).height));
        w.details_height.set(height);
        return Some(height);
    }
    if document == "taskbar" {
        return Some(DOCK_HEIGHT);
    }
    Some(menu_height(&w, component_id))
}

/// The start menu's room for a widget, by its size class.
fn menu_height(widgets: &Widgets, component_id: &str) -> f32 {
    let size = leaf_surface(widgets, component_id).and_then(|surface| Some(widgets.painted.get(&surface)?.size.as_str()));
    if size == Some("m") { 96.0 } else { 40.0 }
}

/// A dock's widget is as wide as what it shows (square until it is laid out).
pub fn leaf_width(widgets: &Shared, document: &str, component_id: &str) -> Option<f32> {
    let dock = document == "taskbar" && component_id != DETAILS_LEAF && is_leaf(component_id);
    dock.then(|| widgets.borrow().widths.get(component_id).copied().unwrap_or(DOCK_HEIGHT))
}

pub fn leaf(shell: &SharedShell, widgets: &Shared, document: &str, component_id: &str, cx: &mut App) -> Option<AnyElement> {
    let (view, pressed) = {
        let w = widgets.borrow();
        (w.view(&leaf_surface(&w, component_id)?, cx)?, w.pressed.clone())
    };
    if component_id != DETAILS_LEAF {
        // The screen is as high as its slot, so it centres itself.
        let height = if document == "taskbar" { DOCK_HEIGHT } else { menu_height(&widgets.borrow(), component_id) };
        view.update(cx, |v, cx| {
            v.set_viewport_height(height, cx);
            v.set_fill_height(true, cx);
        });
    }
    if component_id != DETAILS_LEAF && document != "taskbar" {
        return Some(pressable(view, pressed).into_any_element());
    }
    // Once laid out, the slot follows: a dock widget's width, the details' height.
    let (shell, widgets, laid_out) = (shell.clone(), widgets.clone(), view.clone());
    let (region, id) = (if component_id == DETAILS_LEAF { DETAIL } else { "taskbar" }, component_id.to_string());
    let followed = canvas(
        move |_, _, cx| {
            let moved = if region == DETAIL {
                (laid_out.read(cx).surface_height() - widgets.borrow().details_height.get()).abs() > 0.5
            } else {
                own_width(laid_out.read(cx)).is_some_and(|width| widgets.borrow_mut().widths.insert(id.clone(), width) != Some(width))
            };
            if moved {
                cx.defer(move |cx| {
                    let view = shell.borrow().surfaces.region(region).map(|r| r.view.clone());
                    if let Some(view) = view {
                        uicore_gpui::inline::host_leaf_resized(&view, &id, cx);
                    }
                });
            }
        },
        |_, _, _, _| {},
    );
    let shown = if component_id == DETAILS_LEAF { div().size_full() } else { div().w(px(DOCK_MAX)).h_full() };
    Some(div().relative().size_full().overflow_hidden().child(shown.child(pressable(view, pressed))).child(followed.absolute().size_full()).into_any_element())
}

/// What a widget laid out from the left takes of its room: its content, and
/// after it the space it left before it; none while it shows nothing.
fn own_width(view: &SurfaceView) -> Option<f32> {
    let frames = view.placed_nodes().iter().filter(|n| n.parent.is_some() && !n.hidden).filter_map(|n| view.frame(n.index)).filter(|f| f.w > 0.0);
    let (left, right) = frames.fold((f32::MAX, 0.0f32), |(left, right), f| (left.min(f.x), right.max(f.x + f.w)));
    if right > 0.0 {
        return Some((right + left).ceil().min(DOCK_MAX));
    }
    (!view.placed_nodes().is_empty()).then_some(0.0)
}

/// A person's pick in the widget: `to`'s screen beside it; the params a
/// widget's own screen opens with stay with the widget (the weather's place).
fn details_show(shell: &SharedShell, mut to: Details, cx: &mut App) {
    let widgets = shell.borrow().widgets.clone();
    let Some((slot, placed)) = widgets.borrow().slots.get(&to.id).map(|(slot, placed)| (slot.to_string(), placed.clone())) else { return };
    let own = with_running(shell, &placed.app, |r| package_widgets(&r.package()).iter().any(|w| w.screen == to.screen)).unwrap_or(false);
    if own && !to.params.is_empty() {
        let params = std::mem::take(&mut to.params);
        let mut w = widgets.borrow_mut();
        if w.slots.set_params(&to.id, &params) {
            w.save();
        }
    }
    let moved = widgets.borrow().details.as_ref().is_some_and(|d| d.id != to.id);
    if moved {
        details_close(shell, cx);
    }
    let docked = [DOCK_LEFT, DOCK_RIGHT].contains(&slot.as_str());
    let id = to.id.clone();
    let title = wanted_details(shell, &placed, &to).map(|(_, title)| title).unwrap_or_default();
    widgets.borrow_mut().details = Some(to);
    follow(shell, cx);
    if docked {
        if !shell.borrow().surfaces.is_open(DETAIL) {
            popup_open(shell, &id, cx);
        }
        return;
    }
    if widgets.borrow().details_window.is_some() {
        return;
    }
    menu_close(shell, cx);
    crate::bring_forward(shell, &[&placed.app]);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(DETAILS_SIZE.0), px(DETAILS_SIZE.1)), cx))),
        titlebar: Some(TitlebarOptions { title: Some(title.into()), ..Default::default() }),
        ..Default::default()
    };
    let opened = window_of(&widgets, &details_surface(&id), options, cx);
    if let Some(handle) = opened {
        let shell = shell.clone();
        let _ = handle.update(cx, |_, window, cx| {
            window.on_window_should_close(cx, move |_, cx| {
                let shell = shell.clone();
                cx.defer(move |cx| details_close(&shell, cx));
                false
            });
            window.activate_window();
        });
        widgets.borrow_mut().details_window = Some(handle);
    }
}

fn popup_open(shell: &SharedShell, id: &str, cx: &mut App) {
    let Some(mut doc) = crate::document(&shell.borrow(), DETAIL) else { return };
    // Anchored at this widget's frame, not the template's.
    if let SurfaceHeader::Popup { popup, .. } = &mut doc.surface {
        popup.anchor = format!("{BUTTON}.{}", id.replace('~', "~0").replace('.', "~1"));
    }
    let doc: Document = crate::drawn_now(&shell.borrow(), &doc);
    if let SurfaceHeader::Popup { popup, .. } = &doc.surface {
        shell.borrow_mut().popup_rooms.insert(DETAIL.to_string(), (popup.size.width, popup.size.height));
    }
    let feed = shell.borrow().feed.clone();
    shell.borrow_mut().popups_opened.insert(DETAIL.to_string(), crate::now_ms());
    shell.borrow_mut().surfaces.open_popup(&doc, &feed, cx);
    crate::wake_loop();
}

/// The open details go when their widget is no longer placed.
pub fn details_check(shell: &SharedShell, cx: &mut App) {
    let gone = {
        let s = shell.borrow();
        let w = s.widgets.borrow();
        w.details.as_ref().is_some_and(|d| w.slots.get(&d.id).is_none())
    };
    if gone {
        details_close(shell, cx);
    }
}

fn details_close(shell: &SharedShell, cx: &mut App) {
    if shell.borrow().surfaces.is_open(DETAIL) {
        // Its `closed` follows.
        crate::close(shell, DETAIL, cx);
        return;
    }
    let window = shell.borrow().widgets.borrow_mut().details_window.take();
    if let Some(window) = window {
        let _ = window.update(cx, |_, window, _| window.remove_window());
    }
    closed(shell, DETAIL, cx);
}

/// What a press on the first dock widget opens (the goldens: the processor's).
pub fn details_first(shell: &SharedShell, cx: &mut App) {
    let first = shell.borrow().widgets.borrow().slots.of(DOCK_RIGHT).first().map(|p| Details { id: p.id.clone(), screen: "details".into(), params: Map::from_iter([("reading".to_string(), json!(p.screen))]) });
    if let Some(first) = first {
        details_show(shell, first, cx);
    }
}

/// The start menu opens: its widgets with it.
pub fn menu_opening(shell: &SharedShell, cx: &mut App) {
    shell.borrow().widgets.borrow_mut().menu_open = true;
    follow(shell, cx);
}

/// A popup or the start menu closed: what it showed goes with it.
pub fn closed(shell: &SharedShell, name: &str, cx: &mut App) {
    let changed = {
        let s = shell.borrow();
        let mut w = s.widgets.borrow_mut();
        match name {
            DETAIL => w.details.take().is_some(),
            "start-menu" => std::mem::take(&mut w.menu_open) && !w.slots.of(START_MENU).is_empty(),
            _ => false,
        }
    };
    if name == crate::first_run::DOCUMENT {
        designer::expire(shell, cx);
    }
    if changed {
        let shell = shell.clone();
        cx.defer(move |cx| follow(&shell, cx));
    }
}

/// `ede_widgets {action, …}` (a Menu's pick names its action in `value`).
pub fn press(shell: &SharedShell, args: &Value, cx: &mut App) {
    let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
    let action = args.get("action").and_then(Value::as_str).unwrap_or(text("value"));
    let id = text("id");
    let widgets = shell.borrow().widgets.clone();
    match action {
        "move_left" | "move_right" => {
            if !widgets.borrow_mut().slots.move_by(id, if action == "move_left" { -1 } else { 1 }) {
                return;
            }
        }
        "remove" => {
            let title = widgets.borrow().slots.get(id).and_then(|(_, p)| wanted(shell, p)).map(|(_, title)| title);
            if !widgets.borrow_mut().slots.remove(id) {
                return;
            }
            details_check(shell, cx);
            if let Some(title) = title {
                crate::toast(shell, &format!("{title} removed"), "", cx);
            }
        }
        other => return tracing::warn!(action = other, "unknown widgets action"),
    }
    widgets.borrow().save();
    follow(shell, cx);
}

/// The colour a person clicked is the widget's that asked, and on the clipboard.
pub fn picked(shell: &SharedShell, (app, placement, color): Picked, cx: &mut App) {
    match color {
        Ok(Some(color)) => {
            let system = shell.borrow().system.clone();
            system.borrow_mut().picked(app, placement, color);
            crate::clipboard_text(shell, &ede_widgets::color::hex(color));
        }
        Ok(None) => {}
        Err(e) => crate::failed_action(shell, "pick", "a colour", &e, cx),
    }
}

/// The agent and the devices, looked at every [`COMPUTER_EVERY`] while a
/// widget or the designer (`shown`) names them, and once at the start.
pub fn computer_follow(shell: &SharedShell, shown: bool, cx: &mut App) {
    let (system, widgets) = (shell.borrow().system.clone(), shell.borrow().widgets.clone());
    let at = widgets.borrow().computer_at;
    let due = at.is_none_or(|at| at.elapsed() >= COMPUTER_EVERY && (shown || system.borrow().computer_shown()));
    if !due {
        return;
    }
    widgets.borrow_mut().computer_at = Some(Instant::now());
    let now = if crate::demo() { Computer::demo() } else { computer_read(shell) };
    let moved = system.borrow_mut().computer_is(now);
    if moved && at.is_some() {
        follow(shell, cx);
    }
}

fn computer_read(shell: &SharedShell) -> Computer {
    let s = shell.borrow();
    let account = s.workspaces.session_account();
    let rows = account.as_ref().and_then(|a| s.workspaces.store(&a.id)).and_then(|store| store.read_all(sync::shapes::shape_by_name("devices")?).ok()).unwrap_or_default();
    let account = account.as_ref().zip(s.device_id.as_deref()).map(|(a, device)| computer::Account { rows: &rows, user: &a.user_id, device });
    Computer::read(&api::default_data_dir(), account, crate::now_ms())
}

/// What is read follows what is on screen; a weather fetch starts when due.
pub fn tick(shell: &SharedShell) {
    let (system, shown) = {
        let s = shell.borrow();
        (s.system.clone(), s.surfaces.is_open("taskbar") && !s.locked)
    };
    system.borrow_mut().follow(!shown);
    if !shown || crate::demo() {
        return;
    }
    let now = crate::now_ms().max(0) as u64;
    let due = system.borrow_mut().weather_due(now);
    for (key, place, cached) in due {
        let tx = shell.borrow().weather_tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send((key, readings::fetch(&place, cached.as_ref(), now)));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_picked_by_one_fresh_press() {
        let pressed = Cell::new(None);
        assert!(!just_pressed(&pressed), "no press, no picker");
        pressed.set(Some(Instant::now()));
        assert!(just_pressed(&pressed));
        assert!(!just_pressed(&pressed), "a press counts once");
        pressed.set(Instant::now().checked_sub(PRESS));
        assert!(!just_pressed(&pressed), "an old press does not count");
    }
}
