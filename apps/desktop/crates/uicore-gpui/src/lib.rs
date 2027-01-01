//! `uicore-gpui` (#EDE-50): the shell's gpui host, shared by Exponential
//! Desktop's shell and the IDE. A [`ShellHost`] says how a
//! document's surface becomes a window: [`LayerShellHost`] = one
//! wlr-layer-shell surface per region (the sidebar, the taskbar, the ground),
//! a popup document and a hosted Popover / Menu layer (VAPP-281) as
//! `xdg_popup`s of their parent surface (Linux); [`WindowedHost`] = normal
//! windows and popup windows (`--windowed`, macOS).
//! [`Surfaces`] owns the open windows: it opens a layer document, toggles a
//! popup document under its anchor, mirrors a surface's hosted layers as
//! popup windows, feeds every open view from a [`uicore_data::Feed`] and
//! redraws a document after an edit. The host plugin (actions, host
//! functions, icons) stays the application's: it is handed in per surface.
//! [`inline`] mounts a document in place inside a host's own window instead
//! (the IDE's regions, #EXP-1725); [`glyphs`] paints the rail's glyphs both
//! hosts share (#EDE-65).

pub mod glyphs;
pub mod inline;

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use ede_ui::surface::Edge;
#[cfg(target_os = "linux")]
use ede_ui::surface::{Keyboard, Layer as DocLayer};
use ede_ui::{
    surface::{Placement, SurfaceHeader},
    Document,
};
use eui_core::{
    overlay::{OverlayAlign, OverlaySide},
    surface::{Layer, SurfaceCommand, SurfaceSettings},
    theme::{Mode, ModeSetting, ResolvedTheme},
};
use eui_gpui::host::HostPlugin;
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
#[cfg(target_os = "linux")]
use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer as ShellLayer, LayerShellOptions};
use gpui::{
    div, point, popup::{PopupAnchor, PopupConstraintAdjustment, PopupGravity, PopupOptions}, prelude::*, px, size, AnyWindowHandle, App, Bounds, DisplayId, Entity, Pixels, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowHandle, WindowKind, WindowOptions,
};
use serde_json::Value;
use uicore_data::Feed;

/// A layer surface stretched on neither axis gets this size.
pub const DEFAULT_SIZE: (f32, f32) = (1280.0, 40.0);

/// The gap between a popup and its anchor.
pub const POPUP_GAP: f32 = 4.0;

/// What a window of the shell shows: a whole document, or one hosted
/// popup layer of a document (VAPP-281) at (0, 0).
pub struct SurfaceRoot {
    pub view: Entity<SurfaceView>,
    /// `Some(owner)` = the hosted Popover / Menu `owner` of `view`.
    pub hosted: Option<String>,
    /// `Some` = the window takes input only where its root's children are
    /// ([`clips_input`]); the input region it was last given.
    pub input: Option<InputRegion>,
    /// #EDE-252: a hosted Menu's popup takes the keyboard (it grabs): its
    /// keys go to the surface's menu (arrows, Home/End, Enter, Escape,
    /// type-ahead), as the in-surface menu takes them.
    pub keys: Option<gpui::FocusHandle>,
    /// #EDE-273: a window document: laid out at the window's height, so a
    /// full-height root fills it whatever its content (and its size).
    pub fill: bool,
    /// #EDE-305: a dialog window: Escape closes it as its frame's × does
    /// (its name joins the closed list [`Surfaces::reap_closed`] reads).
    /// The host's own Escape comes first ([`Surfaces::set_escape`]).
    pub escape: Option<(String, Rc<RefCell<Vec<String>>>, Option<Escape>)>,
}

/// A dialog's Escape as the host takes it (`true` = taken, it stays open).
/// The dialog's window is busy meanwhile: what changes it is deferred.
pub type Escape = Rc<dyn Fn(&str, &mut App) -> bool>;

/// The input region a window was last given.
pub type InputRegion = Rc<RefCell<Option<Vec<Bounds<Pixels>>>>>;

/// #EDE-135: a layer document whose root paints nothing (the toasts' stack
/// in a fixed box) takes input only where its root's children are drawn:
/// the rest of the box belongs to whatever is under it.
pub fn clips_input(doc: &Document) -> bool {
    let SurfaceHeader::Layer { .. } = doc.surface else { return false };
    let ede_ui::Body::Nested(root) = &doc.body else { return false };
    !root.style.as_ref().is_some_and(|s| ["backgroundColor", "background", "backgroundImage", "borderWidth"].iter().any(|k| s.contains_key(*k)))
}

/// #EDE-168: the laid-out height of a surface's root (surface px), `None`
/// before its first pass.
pub fn root_height(view: &SurfaceView) -> Option<f32> {
    let i = view.placed_nodes().iter().position(|n| n.parent.is_none() && !n.hidden)?;
    view.frame(i as u32).map(|f| f.h).filter(|h| *h > 0.0)
}

/// The window rects of the root's children, as last laid out.
pub fn children_region(view: &SurfaceView) -> Vec<Bounds<Pixels>> {
    let nodes = view.placed_nodes();
    let Some(root) = nodes.iter().find(|n| n.parent.is_none() && !n.hidden) else { return Vec::new() };
    let origin = view.origin();
    root.children
        .iter()
        .filter(|&&i| nodes.get(i as usize).is_some_and(|n| !n.hidden))
        .filter_map(|&i| view.frame(i))
        .filter(|f| f.w > 0.0 && f.h > 0.0)
        .map(|f| Bounds { origin: point(origin.x + px(f.x), origin.y + px(f.y)), size: size(px(f.w), px(f.h)) })
        .collect()
}

/// A window document's open hosted Menus close. The compositor tells a press
/// outside only for a panel's popups (`popups.dismiss`), and a window's popup
/// never takes the keyboard: its window closes them itself.
fn close_menus(view: &Entity<SurfaceView>, window: &mut Window, cx: &mut App) {
    view.update(cx, |v, cx| {
        for owner in open_menus(v) {
            v.dismiss_hosted_popup(&owner, window, cx);
        }
    });
}

fn open_menus(view: &SurfaceView) -> Vec<String> {
    view.layers().iter().filter(|l| l.hosted && hosted_grabs(l)).map(|l| l.owner.clone()).collect()
}

impl Render for SurfaceRoot {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        match self.hosted.clone() {
            None => {
                if self.fill {
                    let height = f32::from(window.viewport_size().height);
                    self.view.update(cx, |v, cx| {
                        v.set_viewport_height(height, cx);
                        v.set_fill_height(true, cx);
                    });
                }
                let root = div().size_full().child(self.view.clone());
                // A dialog holds the keyboard: with nothing focused in it (none
                // was yet, or it went with its page) its Escape reached nobody.
                // Any window holds it while a menu of it is open: the menu's
                // item that has the focus is drawn in the popup, not here
                // (once it is drawn: until then the view follows this window's focus).
                let is_window = self.fill || self.escape.is_some();
                let keys = self.view.read(cx).surface_focus_handle();
                let view = self.view.read(cx);
                let menu_open = is_window && open_menus(view).iter().any(|owner| view.hosted_popup_shown(owner).is_some());
                if self.escape.is_some() && window.focused(cx).is_none() || menu_open && !keys.is_focused(window) {
                    keys.focus(window, cx);
                }
                let view = self.view.clone();
                let root = match is_window {
                    // Deferred: a press on the menu's own trigger is the toggle, known once the view had it.
                    true => root.capture_any_mouse_down(move |_, window, cx| {
                        let view = view.clone();
                        window.defer(cx, move |window, cx| close_menus(&view, window, cx));
                    }),
                    false => root,
                };
                // #EDE-305: Escape that nothing inside took (an open Select, a menu) closes a dialog.
                let root = match self.escape.clone() {
                    Some((name, closed, host)) => root.on_key_down(move |ev: &gpui::KeyDownEvent, window, cx| {
                        if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified() {
                            if host.as_ref().is_some_and(|host| host(&name, cx)) {
                                return cx.stop_propagation();
                            }
                            closed.borrow_mut().push(name.clone());
                            window.remove_window();
                            cx.stop_propagation();
                        }
                    }),
                    None => root,
                };
                let Some(input) = self.input.clone() else { return root };
                // After the view's pass: the region follows this frame's cards.
                let view = self.view.clone();
                root.child(
                    gpui::canvas(
                        |_, _, _| {},
                        move |_, _, window, cx| {
                            let rects = children_region(view.read(cx));
                            if input.borrow().as_ref() != Some(&rects) {
                                window.set_input_region(Some(&rects));
                                *input.borrow_mut() = Some(rects);
                            }
                        },
                    )
                    .absolute()
                    .size_full(),
                )
            }
            Some(owner) => {
                let el = self.view.update(cx, |v, cx| v.hosted_popup_element(&owner, window, cx));
                let root = div().size_full().children(el);
                let Some(keys) = self.keys.clone() else { return root };
                let view = self.view.clone();
                root.track_focus(&keys).on_key_down(move |ev: &gpui::KeyDownEvent, window, cx| {
                    let k = &ev.keystroke;
                    if view.update(cx, |v, cx| v.handle_key(&k.key, k.modifiers.shift, k.key_char.as_deref(), window, cx)) {
                        cx.stop_propagation();
                    }
                })
            }
        }
    }
}

/// One document on screen.
#[derive(Clone)]
pub struct Region {
    pub name: String,
    pub handle: WindowHandle<SurfaceRoot>,
    pub view: Entity<SurfaceView>,
    /// What the view was last given of the feed.
    pushed: Rc<RefCell<Pushed>>,
    /// The input region its window was last given ([`clips_input`]).
    pub input: Option<InputRegion>,
    /// #EDE-252: a panel's edge and thickness ([`panel_of`]): its hosted
    /// popups open off that edge into the screen.
    pub panel: Option<(Edge, f32)>,
}

/// What one view was last given of the feed (#EDE-65): the data roots its
/// document binds and the value of every path pushed into it, so a refresh
/// gives each view only the paths it binds that moved, and an unchanged
/// view never lays out and redraws (every refresh redrew every bar).
#[derive(Default)]
pub struct Pushed {
    roots: std::collections::BTreeSet<String>,
    last: HashMap<String, Value>,
    /// #EDE-316: the feed's roots this view may not have
    /// ([`Surfaces::withhold`]): never pushed, whatever the document binds.
    hidden: std::collections::BTreeSet<String>,
}

impl Pushed {
    /// For a document of `source` (its JSON as written).
    pub fn for_source(source: &Value) -> Self {
        Self { roots: bound_roots(source), last: HashMap::new(), hidden: Default::default() }
    }

    /// The same, never given the roots in `hidden` (#EDE-316).
    pub fn hiding(mut self, hidden: std::collections::BTreeSet<String>) -> Self {
        self.hidden = hidden;
        self
    }

    /// The roots this view may not have.
    pub fn hidden(&self) -> Vec<String> {
        self.hidden.iter().cloned().collect()
    }

    /// `feed` without the roots this view may not have.
    pub fn visible(&self, feed: &Feed) -> Feed {
        let mut out = feed.clone();
        for (path, _) in feed.entries() {
            if self.hidden.contains(root_of(path)) {
                out.remove(path);
            }
        }
        out
    }

    /// The paths of `feed` this view binds whose value moved since the last
    /// call, recorded as given.
    pub fn changes(&mut self, feed: &Feed) -> Vec<(String, Value)> {
        let mut out = Vec::new();
        for (path, value) in feed.entries() {
            if !self.roots.contains(root_of(path)) || self.hidden.contains(root_of(path)) || self.last.get(path) == Some(value) {
                continue;
            }
            self.last.insert(path.to_string(), value.clone());
            out.push((path.to_string(), value.clone()));
        }
        out
    }

    /// The whole feed was just given (a document (re)loaded).
    pub fn given_all(&mut self, feed: &Feed) {
        self.last = feed.entries().map(|(p, v)| (p.to_string(), v.clone())).collect();
    }
}

/// `/shell/rail` -> `shell`.
fn root_of(path: &str) -> &str {
    path.trim_start_matches('/').split('/').next().unwrap_or_default()
}

/// The data roots a document can read: the first segment of every absolute
/// path written anywhere in it (`@path`, templates, function arguments; a
/// string that only looks like one costs a needless push, never a missed one).
pub fn bound_roots(source: &Value) -> std::collections::BTreeSet<String> {
    fn walk(v: &Value, out: &mut std::collections::BTreeSet<String>) {
        match v {
            Value::String(s) if s.starts_with('/') && s.len() > 1 => {
                out.insert(root_of(s).to_string());
            }
            Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
            Value::Object(o) => o.values().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    let mut out = std::collections::BTreeSet::new();
    walk(source, &mut out);
    out
}

/// A window of the host: its kind and the bounds to ask for.
pub struct Placed {
    pub kind: WindowKind,
    pub bounds: Bounds<Pixels>,
    /// A popup's name for the compositor, sent as the window's app id
    /// (#EXP-2041: eDE reads it as the popup's namespace, as a layer has
    /// one; gpui's Wayland client names the `xdg_popup` with it). `None`:
    /// the application's app id.
    pub namespace: Option<String>,
}

/// How a document's surface becomes a window.
pub trait ShellHost {
    /// A layer document (`surface.layer`) named `name`.
    fn layer(&self, name: &str, header: &SurfaceHeader) -> Placed;
    /// A popup document (`surface.popup`) named `name` under `anchor_rect` of `parent`.
    fn popup(&self, name: &str, parent: &Region, anchor_rect: Bounds<Pixels>, placement: Placement, size: (u32, u32), cx: &mut App) -> Placed;
    /// A hosted Popover / Menu layer of `parent` (VAPP-281).
    fn hosted(&self, parent: &Region, layer: &Layer, cx: &mut App) -> Option<Placed>;
    /// Hosted layers go to the host (true) or stay painted inside their surface.
    fn hosts_popups(&self) -> bool {
        true
    }
}

/// Exponential Desktop: layer-shell surfaces, popups as `xdg_popup`s.
#[cfg(target_os = "linux")]
pub struct LayerShellHost {
    /// The layer-shell namespace prefix; the document's name is appended
    /// (`exponential-shell:sidebar`), so a compositor rule can tell them apart.
    pub namespace: String,
}

#[cfg(target_os = "linux")]
impl Default for LayerShellHost {
    fn default() -> Self {
        Self { namespace: "exponential-shell".into() }
    }
}

/// A layer document's layer-shell namespace: the host's prefix and the
/// document's name (`exponential-shell:space-view`, the name the compositor
/// keeps out of captures of the person's output, #EXP-2024).
pub fn layer_namespace(prefix: &str, name: &str) -> String {
    format!("{prefix}:{name}")
}

/// A hosted layer's popup name: the host's prefix, its document's name and
/// its owner (`exponential-shell:taskbar:agent_spaces`, the Agent spaces
/// list the compositor keeps out of captures of the person's output,
/// #EXP-2041). A popup document is named as a layer is ([`layer_namespace`]).
pub fn hosted_namespace(prefix: &str, document: &str, owner: &str) -> String {
    format!("{prefix}:{document}:{owner}")
}

/// Normal windows: `--windowed`, macOS.
pub struct WindowedHost;

/// The size a layer header asks for.
pub fn layer_bounds(header: &SurfaceHeader) -> Bounds<Pixels> {
    if let SurfaceHeader::Window { window, .. } = header {
        return Bounds { origin: point(px(0.0), px(0.0)), size: size(px(window.size.width as f32), px(window.size.height as f32)) };
    }
    let SurfaceHeader::Layer { size: s, .. } = header else {
        unreachable!("a layer header");
    };
    let width = s.width.map(|w| w as f32).unwrap_or(DEFAULT_SIZE.0);
    let height = s.height.map(|h| h as f32).unwrap_or(DEFAULT_SIZE.1);
    Bounds { origin: point(px(0.0), px(0.0)), size: size(px(width), px(height)) }
}

/// The layer-shell options a layer header asks for.
#[cfg(target_os = "linux")]
pub fn layer_options(namespace: &str, header: &SurfaceHeader) -> (WindowKind, Bounds<Pixels>) {
    let SurfaceHeader::Layer { layer, anchor, exclusive_zone, margin, keyboard, .. } = header else {
        unreachable!("a layer header");
    };
    let mut anchors = Anchor::empty();
    for edge in anchor {
        anchors |= match edge {
            Edge::Top => Anchor::TOP,
            Edge::Bottom => Anchor::BOTTOM,
            Edge::Left => Anchor::LEFT,
            Edge::Right => Anchor::RIGHT,
        };
    }
    let kind = WindowKind::LayerShell(LayerShellOptions {
        namespace: namespace.into(),
        layer: match layer {
            DocLayer::Background => ShellLayer::Background,
            DocLayer::Bottom => ShellLayer::Bottom,
            DocLayer::Top => ShellLayer::Top,
            DocLayer::Overlay => ShellLayer::Overlay,
        },
        anchor: anchors,
        exclusive_zone: (*exclusive_zone != 0).then(|| px(*exclusive_zone as f32)),
        exclusive_edge: None,
        margin: Some((px(margin.top as f32), px(margin.right as f32), px(margin.bottom as f32), px(margin.left as f32))),
        keyboard_interactivity: match keyboard {
            Keyboard::None => KeyboardInteractivity::None,
            Keyboard::OnDemand => KeyboardInteractivity::OnDemand,
            Keyboard::Exclusive => KeyboardInteractivity::Exclusive,
        },
    });
    (kind, layer_bounds(header))
}

/// A popup document's placement as an `xdg_positioner` anchor + gravity.
pub fn placement_anchor(p: Placement) -> (PopupAnchor, PopupGravity) {
    match p {
        Placement::BottomStart => (PopupAnchor::BottomLeft, PopupGravity::BottomRight),
        Placement::BottomEnd => (PopupAnchor::BottomRight, PopupGravity::BottomLeft),
        Placement::TopStart => (PopupAnchor::TopLeft, PopupGravity::TopRight),
        Placement::TopEnd => (PopupAnchor::TopRight, PopupGravity::TopLeft),
        Placement::LeftStart => (PopupAnchor::TopLeft, PopupGravity::BottomLeft),
        Placement::RightStart => (PopupAnchor::TopRight, PopupGravity::BottomRight),
    }
}

/// A hosted layer's side + (physical) alignment as an `xdg_positioner`
/// anchor + gravity: the popup sits on `side` of its anchor, aligned at
/// `align` along that side.
pub fn side_anchor(side: OverlaySide, align: OverlayAlign) -> (PopupAnchor, PopupGravity) {
    match (side, align) {
        (OverlaySide::Top, OverlayAlign::Start) => (PopupAnchor::TopLeft, PopupGravity::TopRight),
        (OverlaySide::Top, OverlayAlign::Center) => (PopupAnchor::Top, PopupGravity::Top),
        (OverlaySide::Top, OverlayAlign::End) => (PopupAnchor::TopRight, PopupGravity::TopLeft),
        (OverlaySide::Bottom, OverlayAlign::Start) => (PopupAnchor::BottomLeft, PopupGravity::BottomRight),
        (OverlaySide::Bottom, OverlayAlign::Center) => (PopupAnchor::Bottom, PopupGravity::Bottom),
        (OverlaySide::Bottom, OverlayAlign::End) => (PopupAnchor::BottomRight, PopupGravity::BottomLeft),
        (OverlaySide::Left, OverlayAlign::Start) => (PopupAnchor::TopLeft, PopupGravity::BottomLeft),
        (OverlaySide::Left, OverlayAlign::Center) => (PopupAnchor::Left, PopupGravity::Left),
        (OverlaySide::Left, OverlayAlign::End) => (PopupAnchor::BottomLeft, PopupGravity::TopLeft),
        (OverlaySide::Right, OverlayAlign::Start) => (PopupAnchor::TopRight, PopupGravity::BottomRight),
        (OverlaySide::Right, OverlayAlign::Center) => (PopupAnchor::Right, PopupGravity::Right),
        (OverlaySide::Right, OverlayAlign::End) => (PopupAnchor::BottomRight, PopupGravity::TopRight),
    }
}

/// The hosted layer's root frame (its unclipped size and where the core
/// would put it, surface coordinates) and its anchor frame.
pub fn hosted_frames(layer: &Layer) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
    let root = layer.frames.iter().find(|f| f.index == layer.root).or_else(|| layer.frames.first())?;
    let anchor = layer.anchor_frame?;
    let to_bounds = |x: f32, y: f32, w: f32, h: f32| Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) };
    Some((to_bounds(root.x, root.y, root.w, root.h), to_bounds(anchor.x, anchor.y, anchor.w, anchor.h)))
}

/// Two frames within half a pixel of each other (the core's own tolerance).
fn same_bounds(a: &Bounds<Pixels>, b: &Bounds<Pixels>) -> bool {
    let near = |x: Pixels, y: Pixels| (f32::from(x) - f32::from(y)).abs() < 0.5;
    near(a.origin.x, b.origin.x) && near(a.origin.y, b.origin.y) && near(a.size.width, b.size.width) && near(a.size.height, b.size.height)
}

/// #EDE-252: the edge a layer document stands on as a panel (anchored to
/// that edge and along it, not to the opposite one) and its thickness.
pub fn panel_of(header: &SurfaceHeader) -> Option<(Edge, f32)> {
    let SurfaceHeader::Layer { anchor, .. } = header else { return None };
    let has = |e: Edge| anchor.contains(&e);
    let size = layer_bounds(header).size;
    let (h, w) = (f32::from(size.height), f32::from(size.width));
    let along_x = has(Edge::Left) && has(Edge::Right);
    let along_y = has(Edge::Top) && has(Edge::Bottom);
    match () {
        _ if along_x && has(Edge::Bottom) && !has(Edge::Top) => Some((Edge::Bottom, h)),
        _ if along_x && has(Edge::Top) && !has(Edge::Bottom) => Some((Edge::Top, h)),
        _ if along_y && has(Edge::Left) && !has(Edge::Right) => Some((Edge::Left, w)),
        _ if along_y && has(Edge::Right) && !has(Edge::Left) => Some((Edge::Right, w)),
        _ => None,
    }
}

/// A hosted Menu takes the keyboard while it is open (#EDE-252: arrows,
/// Enter and Escape, Cinnamon's panel menus); a Popover never does (a hover
/// preview must not steal the focused window's keys).
pub fn hosted_grabs(layer: &Layer) -> bool {
    layer.kind == "Menu"
}

/// A hosted popup's `xdg_positioner`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HostedPositioner {
    pub anchor_rect: Bounds<Pixels>,
    pub anchor: PopupAnchor,
    pub gravity: PopupGravity,
    pub adjustment: PopupConstraintAdjustment,
    pub offset: gpui::Point<Pixels>,
}

/// Where a hosted layer opens against its anchor (VAPP-281). #EDE-252: in a
/// panel (`panel` = its edge and thickness) every popup anchored in the
/// panel opens off the panel's edge INTO the screen (above a bottom panel,
/// below a top one), whatever side its document asked for and wherever in
/// the panel it was opened (a context menu at the pointer): standing on the
/// panel's edge, aligned at its anchor, sliding only along the panel (the
/// compositor keeps it on the output; it never flips into or off the
/// panel). Elsewhere: `side` + `align`, flipping when it runs out of room.
pub fn hosted_positioner(panel: Option<(Edge, f32)>, side: OverlaySide, align: OverlayAlign, anchor_rect: Bounds<Pixels>) -> HostedPositioner {
    let gap = POPUP_GAP;
    let (ax, ay, aw, ah) = (anchor_rect.origin.x, anchor_rect.origin.y, anchor_rect.size.width, anchor_rect.size.height);
    let in_band = |start: Pixels, thickness: f32| f32::from(start) >= -0.5 && f32::from(start) <= thickness + 0.5;
    let panel = panel.filter(|(edge, thickness)| match edge {
        Edge::Top | Edge::Bottom => in_band(ay, *thickness),
        Edge::Left | Edge::Right => in_band(ax, *thickness),
    });
    if let Some((edge, thickness)) = panel {
        let t = px(thickness);
        let (side, rect, adjustment) = match edge {
            Edge::Bottom => (OverlaySide::Top, Bounds { origin: point(ax, px(0.0)), size: size(aw, t) }, PopupConstraintAdjustment::SLIDE_X),
            Edge::Top => (OverlaySide::Bottom, Bounds { origin: point(ax, px(0.0)), size: size(aw, t) }, PopupConstraintAdjustment::SLIDE_X),
            Edge::Left => (OverlaySide::Right, Bounds { origin: point(px(0.0), ay), size: size(t, ah) }, PopupConstraintAdjustment::SLIDE_Y),
            Edge::Right => (OverlaySide::Left, Bounds { origin: point(px(0.0), ay), size: size(t, ah) }, PopupConstraintAdjustment::SLIDE_Y),
        };
        // Along a horizontal panel the menu keeps the author's alignment; a
        // vertical panel's opens from its anchor's top.
        let align = if matches!(edge, Edge::Left | Edge::Right) { OverlayAlign::Start } else { align };
        let (anchor, gravity) = side_anchor(side, align);
        return HostedPositioner { anchor_rect: rect, anchor, gravity, adjustment, offset: side_offset(side, gap) };
    }
    let (anchor, gravity) = side_anchor(side, align);
    let adjustment = match side {
        OverlaySide::Top | OverlaySide::Bottom => PopupConstraintAdjustment::SLIDE_X | PopupConstraintAdjustment::FLIP_Y,
        OverlaySide::Left | OverlaySide::Right => PopupConstraintAdjustment::SLIDE_Y | PopupConstraintAdjustment::FLIP_X,
    };
    HostedPositioner { anchor_rect, anchor, gravity, adjustment, offset: side_offset(side, gap) }
}

/// A popup document's (the calendar, the start menu): over a bottom panel it
/// stands on the panel's edge as the hosted ones do ([`hosted_positioner`]),
/// never down over the buttons.
pub fn popup_positioner(panel: Option<(Edge, f32)>, placement: Placement, anchor_rect: Bounds<Pixels>) -> HostedPositioner {
    let align = match placement {
        Placement::TopStart => Some(OverlayAlign::Start),
        Placement::TopEnd => Some(OverlayAlign::End),
        _ => None,
    };
    if let (Some((Edge::Bottom, _)), Some(align)) = (panel, align) {
        return hosted_positioner(panel, OverlaySide::Top, align, anchor_rect);
    }
    let (anchor, gravity) = placement_anchor(placement);
    let adjustment = PopupConstraintAdjustment::SLIDE_X | PopupConstraintAdjustment::SLIDE_Y | PopupConstraintAdjustment::FLIP_Y;
    HostedPositioner { anchor_rect, anchor, gravity, adjustment, offset: point(px(0.0), px(POPUP_GAP)) }
}

fn side_offset(side: OverlaySide, gap: f32) -> gpui::Point<Pixels> {
    match side {
        OverlaySide::Top => point(px(0.0), px(-gap)),
        OverlaySide::Bottom => point(px(0.0), px(gap)),
        OverlaySide::Left => point(px(-gap), px(0.0)),
        OverlaySide::Right => point(px(gap), px(0.0)),
    }
}

fn popup_bounds(anchor_rect: Bounds<Pixels>, size_px: (f32, f32)) -> Bounds<Pixels> {
    Bounds { origin: point(anchor_rect.origin.x, anchor_rect.origin.y + anchor_rect.size.height + px(POPUP_GAP)), size: size(px(size_px.0), px(size_px.1)) }
}

#[cfg(target_os = "linux")]
impl ShellHost for LayerShellHost {
    fn layer(&self, name: &str, header: &SurfaceHeader) -> Placed {
        // #EDE-273: a window document is a normal toplevel, the compositor centres it.
        if let SurfaceHeader::Window { .. } = header {
            return Placed { kind: WindowKind::Normal, bounds: layer_bounds(header), namespace: None };
        }
        let (kind, bounds) = layer_options(&layer_namespace(&self.namespace, name), header);
        Placed { kind, bounds, namespace: None }
    }

    fn popup(&self, name: &str, parent: &Region, anchor_rect: Bounds<Pixels>, placement: Placement, size: (u32, u32), _cx: &mut App) -> Placed {
        let p = popup_positioner(parent.panel, placement, anchor_rect);
        let parent_handle: AnyWindowHandle = parent.handle.into();
        // A popup document grabs: it takes the keyboard as it maps, whatever
        // its parent layer does (#EDE-86: the start menu under the taskbar).
        // A hosted popover (a hover preview) never does.
        let kind = WindowKind::AnchoredPopup(PopupOptions { parent: parent_handle, anchor_rect: p.anchor_rect, anchor: p.anchor, gravity: p.gravity, constraint_adjustment: p.adjustment, offset: p.offset, grab: true });
        Placed { kind, bounds: popup_bounds(anchor_rect, (size.0 as f32, size.1 as f32)), namespace: Some(layer_namespace(&self.namespace, name)) }
    }

    fn hosted(&self, parent: &Region, layer: &Layer, _cx: &mut App) -> Option<Placed> {
        let (root, anchor_rect) = hosted_frames(layer)?;
        let side = layer.placement.map(|p| p.side).unwrap_or(OverlaySide::Bottom);
        let p = hosted_positioner(parent.panel, side, layer.align.unwrap_or_default(), anchor_rect);
        let parent_handle: AnyWindowHandle = parent.handle.into();
        let kind = WindowKind::AnchoredPopup(PopupOptions { parent: parent_handle, anchor_rect: p.anchor_rect, anchor: p.anchor, gravity: p.gravity, constraint_adjustment: p.adjustment, offset: p.offset, grab: hosted_grabs(layer) });
        let mut namespace = hosted_namespace(&self.namespace, &parent.name, &layer.owner);
        // `ede_protocol::TOOLTIP_NAMESPACE_SUFFIX`: the compositor leaves Escape to the window.
        if layer.kind == "Tooltip" {
            namespace.push_str(":tooltip");
        }
        Some(Placed { kind, bounds: Bounds { origin: root.origin, size: root.size }, namespace: Some(namespace) })
    }
}

impl ShellHost for WindowedHost {
    fn layer(&self, _name: &str, header: &SurfaceHeader) -> Placed {
        Placed { kind: WindowKind::Normal, bounds: layer_bounds(header), namespace: None }
    }

    fn popup(&self, _name: &str, parent: &Region, anchor_rect: Bounds<Pixels>, _placement: Placement, size: (u32, u32), cx: &mut App) -> Placed {
        let origin = parent.handle.update(cx, |_, window, _| window.bounds().origin).unwrap_or_default();
        let mut bounds = popup_bounds(anchor_rect, (size.0 as f32, size.1 as f32));
        bounds.origin = point(origin.x + bounds.origin.x, origin.y + bounds.origin.y);
        Placed { kind: WindowKind::PopUp, bounds, namespace: None }
    }

    fn hosted(&self, parent: &Region, layer: &Layer, cx: &mut App) -> Option<Placed> {
        let (root, _) = hosted_frames(layer)?;
        let origin = parent.handle.update(cx, |_, window, _| window.bounds().origin).unwrap_or_default();
        Some(Placed { kind: WindowKind::PopUp, bounds: Bounds { origin: point(origin.x + root.origin.x, origin.y + root.origin.y), size: root.size }, namespace: None })
    }
}

/// Makes the host plugin of one surface (the application's actions and
/// functions router, told which document it serves).
pub type PluginFor = Rc<dyn Fn(&str) -> Rc<dyn HostPlugin>>;

/// Hears that a document's frame was drawn (eDE: the supervisor's frame line).
pub type OnFrame = Rc<dyn Fn(&str, &str)>;

/// The open windows of the shell.
pub struct Surfaces {
    host: Box<dyn ShellHost>,
    theme: std::sync::Arc<ResolvedTheme>,
    plugin_for: PluginFor,
    on_frame: OnFrame,
    app_id: String,
    open: HashMap<String, Region>,
    /// Hosted popup windows by (document, owner).
    hosted: HashMap<(String, String), WindowHandle<SurfaceRoot>>,
    /// The size each hosted popup window was last given.
    hosted_sizes: HashMap<(String, String), gpui::Size<Pixels>>,
    /// #EXP-2047: the anchor frame each hosted popup window was placed
    /// against (surface coordinates).
    hosted_anchors: HashMap<(String, String), Bounds<Pixels>>,
    /// #AOS-64: when each hosted popup window opened (epoch ms).
    hosted_opened: HashMap<(String, String), i64>,
    /// #EDE-273: the window documents the person closed from their frame
    /// since the last [`Surfaces::reap_closed`].
    closed: Rc<RefCell<Vec<String>>>,
    /// #EDE-305: the window documents that are dialogs ([`Surfaces::set_dialogs`]).
    dialogs: std::collections::HashSet<String>,
    /// [`Surfaces::set_escape`].
    escape: Option<Escape>,
    /// #EDE-316: feed roots only the documents a rule allows see
    /// ([`Surfaces::withhold`]).
    withheld: Vec<(String, Sees)>,
    /// [`Surfaces::set_hosted_room`].
    hosted_room: Option<f32>,
}

/// Whether a document may see a withheld feed root.
pub type Sees = Rc<dyn Fn(&Document) -> bool>;

impl Surfaces {
    /// #EDE-305: these window documents are dialogs: a fixed-size window
    /// that hugs its content ([`Surfaces::fit_popup`] sizes it), not
    /// resizable, closed by Escape as by its frame's ×.
    pub fn set_dialogs(&mut self, names: &[&str]) {
        self.dialogs = names.iter().map(|n| n.to_string()).collect();
    }

    /// #AOS-3: asked at a dialog's Escape before it closes (a step back
    /// inside it).
    pub fn set_escape(&mut self, escape: Escape) {
        self.escape = Some(escape);
    }

    pub fn new(host: Box<dyn ShellHost>, theme: std::sync::Arc<ResolvedTheme>, plugin_for: PluginFor, on_frame: OnFrame, app_id: &str) -> Self {
        Self { host, theme, plugin_for, on_frame, app_id: app_id.into(), open: HashMap::new(), hosted: HashMap::new(), hosted_sizes: HashMap::new(), hosted_anchors: HashMap::new(), hosted_opened: HashMap::new(), closed: Rc::default(), dialogs: Default::default(), escape: None, withheld: Vec::new(), hosted_room: None }
    }

    /// #EDE-316: the feed's `root` (`/personOnly`) reaches only the
    /// documents `sees` allows, checked again at every (re)load of a
    /// document: every other view never gets it, bound or not.
    pub fn withhold(&mut self, root: &str, sees: Sees) {
        self.withheld.push((root.trim_start_matches('/').to_string(), sees));
    }

    /// What `doc` may see of the feed's roots: a fresh [`Pushed`].
    fn pushed_for(&self, doc: &Document) -> Pushed {
        let hidden = self.withheld.iter().filter(|(_, sees)| !sees(doc)).map(|(root, _)| root.clone()).collect();
        Pushed::for_source(&doc.source).hiding(hidden)
    }

    pub fn is_open(&self, name: &str) -> bool {
        self.open.contains_key(name) && !self.closed.borrow().iter().any(|n| n == name)
    }

    /// Is an open document's window still there (the compositor closes the
    /// ones of an output that went)?
    pub fn is_alive(&self, name: &str, cx: &mut App) -> bool {
        self.open.get(name).is_some_and(|region| region.handle.update(cx, |_, _, _| ()).is_ok())
    }

    /// #EDE-273: forgets the window documents closed from their frame (the
    /// window is gone already) and names them.
    pub fn reap_closed(&mut self) -> Vec<String> {
        let names: Vec<String> = self.closed.borrow_mut().drain(..).collect();
        for n in &names {
            self.open.remove(n);
            self.hosted.retain(|(doc, _), _| doc != n);
            self.hosted_sizes.retain(|(doc, _), _| doc != n);
            self.hosted_anchors.retain(|(doc, _), _| doc != n);
            self.hosted_opened.retain(|(doc, _), _| doc != n);
        }
        names
    }

    /// #EDE-273: an open window document comes to the front (false = not open).
    pub fn activate(&self, name: &str, cx: &mut App) -> bool {
        if !self.is_open(name) {
            return false;
        }
        let Some(region) = self.open.get(name) else { return false };
        region.handle.update(cx, |_, window, _| window.activate_window()).is_ok()
    }

    /// #EDE-273: a window document's title (the module it shows).
    pub fn set_title(&self, name: &str, title: &str, cx: &mut App) {
        if let Some(region) = self.open.get(name) {
            let _ = region.handle.update(cx, |_, window, _| window.set_window_title(title));
        }
    }

    /// #EDE-235: the theme every surface paints in from now on: the open
    /// ones redraw in it (their hosted popups share their view), the next
    /// ones open in it.
    /// Colours and overlays change at once (`on`) or softly, on what is open
    /// and what opens later.
    pub fn set_reduced_motion(&mut self, on: bool, cx: &mut App) {
        cx.set_reduce_motion(on);
        for region in self.open.values() {
            let _ = region.handle.update(cx, |_, window, cx| {
                region.view.update(cx, |v, cx| {
                    let settings = SurfaceSettings { reduced_motion: on, ..v.surface().settings().clone() };
                    v.set_settings(settings, window, cx);
                })
            });
        }
    }

    pub fn set_theme(&mut self, theme: std::sync::Arc<ResolvedTheme>, cx: &mut App) {
        self.theme = theme.clone();
        for region in self.open.values() {
            let theme = theme.clone();
            let _ = region.handle.update(cx, |_, _, cx| region.view.update(cx, |v, cx| v.set_theme(Some(theme), cx)));
        }
    }

    /// The tallest a hosted Menu may stand (the screen's room for it, eDE:
    /// the output above the panel): a taller one stops there and its rows
    /// scroll, on every open surface and the ones that open later.
    pub fn set_hosted_room(&mut self, height: Option<f32>, cx: &mut App) {
        if self.hosted_room == height {
            return;
        }
        self.hosted_room = height;
        for region in self.open.values() {
            let _ = region.handle.update(cx, |_, _, cx| region.view.update(cx, |v, cx| v.set_hosted_max_height(height, cx)));
        }
    }

    /// The theme the surfaces paint in.
    pub fn theme(&self) -> &std::sync::Arc<ResolvedTheme> {
        &self.theme
    }

    pub fn region(&self, name: &str) -> Option<&Region> {
        self.open.get(name)
    }

    pub fn open_names(&self) -> impl Iterator<Item = &str> {
        self.open.keys().map(String::as_str)
    }

    /// Opens `doc` in a window of `kind`; the view records bounds so popups
    /// can anchor at a component.
    fn open_window(&mut self, doc: &Document, placed: Placed, display: Option<DisplayId>, feed: &Feed, cx: &mut App) -> Option<Region> {
        let theme = self.theme.clone();
        let plugin = (self.plugin_for)(&doc.name);
        let hosted_popups = self.host.hosts_popups();
        let hosted_room = self.hosted_room;
        let name = doc.name.clone();
        let digest = doc.digest.clone();
        let on_frame = self.on_frame.clone();
        let doc_name = doc.name.clone();
        let doc = doc.clone();
        let mut pushed = self.pushed_for(&doc);
        let feed = pushed.visible(feed);
        let feed_now = feed.clone();
        let view_out: Rc<RefCell<Option<Entity<SurfaceView>>>> = Rc::new(RefCell::new(None));
        let out = view_out.clone();
        let input: Option<InputRegion> = clips_input(&doc).then(Default::default);
        let panel = panel_of(&doc.surface);
        let hosted_tooltips = hosted_popups && panel.is_some();
        let is_window = matches!(doc.surface, SurfaceHeader::Window { .. });
        let dialog = is_window && self.dialogs.contains(&doc.name);
        let window_input = input.clone();
        let options = match &doc.surface {
            // #EDE-273: a normal toplevel: the compositor's frame, its own
            // title and app id (the taskbar's entry), focused as it maps.
            SurfaceHeader::Window { window, .. } => WindowOptions {
                kind: WindowKind::Normal,
                window_bounds: Some(WindowBounds::Windowed(placed.bounds)),
                titlebar: Some(TitlebarOptions { title: Some(window.title.clone().into()), ..Default::default() }),
                app_id: Some(window.app_id.clone()),
                focus: true,
                is_resizable: !dialog,
                window_min_size: (!dialog).then(|| size(px(640.0), px(420.0))),
                window_decorations: Some(WindowDecorations::Server),
                window_background: WindowBackgroundAppearance::Opaque,
                ..Default::default()
            },
            _ => WindowOptions {
                kind: placed.kind,
                window_bounds: Some(WindowBounds::Windowed(placed.bounds)),
                titlebar: None,
                app_id: Some(placed.namespace.unwrap_or_else(|| self.app_id.clone())),
                display_id: display,
                focus: false,
                is_resizable: false,
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            },
        };
        let fill = is_window && !dialog;
        let closed = is_window.then(|| self.closed.clone());
        let escape = dialog.then(|| (doc.name.clone(), self.closed.clone(), self.escape.clone()));
        let opened = cx.open_window(
            options,
            move |window, cx| {
                if let Some(closed) = closed {
                    let n = name.clone();
                    window.on_window_should_close(cx, move |_, _| {
                        closed.borrow_mut().push(n.clone());
                        true
                    });
                }
                let view = cx.new(|cx| {
                    // #EDE-297: a panel's tooltips open off its edge (a 40 px taskbar has no room for them inside).
                    let settings = SurfaceSettings { locale: "en-US".into(), mode: ModeSetting::Dark, hosted_popups, hosted_tooltips, reduced_motion: cx.reduce_motion(), ..SurfaceSettings::default() };
                    let mut v = SurfaceView::new(SurfaceViewOptions { surface_id: name.clone(), theme: Some(theme), mode: Mode::Dark, host: plugin, settings: Some(settings), ..Default::default() }, window, cx);
                    v.record_bounds(true);
                    v.set_hosted_max_height(hosted_room, cx);
                    load(&mut v, &doc, &feed, cx);
                    v
                });
                *out.borrow_mut() = Some(view.clone());
                let n = name.clone();
                window.on_next_frame(move |window, _| {
                    on_frame(&n, &digest);
                    // #EDE-106: that frame is drawn and presented when the next
                    // one starts; the eDE goldens wait for this line, not for time.
                    window.on_next_frame(move |_, _| tracing::info!(document = %n, "drawn"));
                });
                cx.new(|cx| {
                    if is_window {
                        // A press on another window or the desktop.
                        cx.observe_window_activation(window, |this: &mut SurfaceRoot, window, cx| {
                            if !window.is_window_active() {
                                close_menus(&this.view, window, cx);
                            }
                        })
                        .detach();
                    }
                    SurfaceRoot { view, hosted: None, input: window_input, keys: None, fill, escape }
                })
            },
        );
        match opened {
            Ok(handle) => view_out.borrow().clone().map(|view| {
                pushed.given_all(&feed_now);
                Region { name: doc_name, handle, view, pushed: Rc::new(RefCell::new(pushed)), input, panel }
            }),
            Err(e) => {
                tracing::warn!(document = %doc_name, "window: {e}");
                None
            }
        }
    }

    /// A layer document on screen (not twice).
    pub fn open_layer(&mut self, doc: &Document, feed: &Feed, cx: &mut App) -> bool {
        self.open_layer_at(doc, None, feed, cx)
    }

    /// [`Self::open_layer`] on `display`, wherever the primary output is.
    pub fn open_layer_on(&mut self, doc: &Document, display: DisplayId, feed: &Feed, cx: &mut App) -> bool {
        self.open_layer_at(doc, Some(display), feed, cx)
    }

    fn open_layer_at(&mut self, doc: &Document, display: Option<DisplayId>, feed: &Feed, cx: &mut App) -> bool {
        self.reap_closed();
        if self.open.contains_key(&doc.name) || !matches!(doc.surface, SurfaceHeader::Layer { .. } | SurfaceHeader::Window { .. }) {
            return false;
        }
        let placed = self.host.layer(&doc.name, &doc.surface);
        match self.open_window(doc, placed, display, feed, cx) {
            Some(region) => {
                tracing::info!(document = %doc.name, "surface opened");
                self.open.insert(doc.name.clone(), region);
                true
            }
            None => false,
        }
    }

    /// A popup document under its anchor in its parent; `false` when the
    /// parent is not open.
    pub fn open_popup(&mut self, doc: &Document, feed: &Feed, cx: &mut App) -> bool {
        if self.open.contains_key(&doc.name) {
            return true;
        }
        let SurfaceHeader::Popup { popup, .. } = &doc.surface else { return false };
        let Some(parent) = self.open.get(&popup.parent).cloned() else {
            tracing::warn!(document = %doc.name, parent = %popup.parent, "popup: parent surface not open");
            return false;
        };
        // #EDE-305: an anchor that is not drawn (the computer-use or Needs
        // you button while hidden) opens nothing: no popup at the corner.
        let Some(anchor_rect) = parent.view.read(cx).painted_bounds(&popup.anchor) else {
            tracing::warn!(document = %doc.name, anchor = %popup.anchor, "popup: its anchor is not drawn");
            return false;
        };
        let placed = self.host.popup(&doc.name, &parent, anchor_rect, popup.placement, (popup.size.width, popup.size.height), cx);
        match self.open_window(doc, placed, None, feed, cx) {
            Some(region) => {
                tracing::info!(document = %doc.name, "popup opened");
                self.open.insert(doc.name.clone(), region);
                true
            }
            None => false,
        }
    }

    /// Closes a document's window (and its hosted popups).
    pub fn close(&mut self, name: &str, cx: &mut App) -> bool {
        let hosted: Vec<(String, String)> = self.hosted.keys().filter(|(doc, _)| doc == name).cloned().collect();
        for key in hosted {
            self.hosted_sizes.remove(&key);
            self.hosted_anchors.remove(&key);
            self.hosted_opened.remove(&key);
            if let Some(h) = self.hosted.remove(&key) {
                let _ = h.update(cx, |_, window, _| window.remove_window());
            }
        }
        match self.open.remove(name) {
            Some(region) => {
                let _ = region.handle.update(cx, |_, window, _| window.remove_window());
                true
            }
            None => false,
        }
    }

    /// The open popup documents (by `is_popup`), closed.
    pub fn close_popups(&mut self, is_popup: impl Fn(&str) -> bool, cx: &mut App) -> Vec<String> {
        let names: Vec<String> = self.open.keys().filter(|n| is_popup(n)).cloned().collect();
        for n in &names {
            self.close(n, cx);
        }
        names
    }

    /// A surface's hosted Popover / Menu layers as popup windows: opened
    /// for the new ones, closed for the gone ones (VAPP-281).
    pub fn sync_hosted(&mut self, document: &str, layers: &[Layer], cx: &mut App) {
        let Some(parent) = self.open.get(document).cloned() else { return };
        let wanted: Vec<&Layer> = layers.iter().filter(|l| l.hosted).collect();
        let gone: Vec<(String, String)> = self.hosted.keys().filter(|(doc, owner)| doc == document && !wanted.iter().any(|l| &l.owner == owner)).cloned().collect();
        for key in gone {
            self.hosted_sizes.remove(&key);
            self.hosted_anchors.remove(&key);
            self.hosted_opened.remove(&key);
            if let Some(h) = self.hosted.remove(&key) {
                let _ = h.update(cx, |_, window, _| window.remove_window());
            }
        }
        for layer in wanted {
            let key = (document.to_string(), layer.owner.clone());
            let Some(placed) = self.host.hosted(&parent, layer, cx) else { continue };
            let anchor = hosted_frames(layer).map(|(_, a)| a);
            // #EXP-2047: its anchor moved (a tray icon appeared left of it, a
            // badge widened its button): the core keeps a hosted layer open
            // and places it against the new frame, and so does the window
            // system: the popup window opens again there (an xdg_popup's
            // positioner is fixed once it maps).
            let moved = self.hosted_anchors.get(&key).zip(anchor).is_some_and(|(was, now)| !same_bounds(was, &now));
            if moved {
                self.hosted_sizes.remove(&key);
                self.hosted_anchors.remove(&key);
                if let Some(h) = self.hosted.remove(&key) {
                    tracing::info!(document, owner = %layer.owner, "hosted popup follows its anchor");
                    let _ = h.update(cx, |_, window, _| window.remove_window());
                }
            }
            if let Some(handle) = self.hosted.get(&key) {
                // #EDE-65: the layer laid out again (its data arrived after
                // it opened, the taskbar previews' thumbnails): the window
                // follows, else it stays at its first, clipped size. A popup
                // the compositor has not configured yet cannot reposition, so
                // the size goes again once it has drawn.
                if self.hosted_sizes.get(&key) != Some(&placed.bounds.size) {
                    let size = placed.bounds.size;
                    let _ = handle.update(cx, |_, window, _| {
                        window.resize(size);
                        window.on_next_frame(move |window, _| {
                            if window.bounds().size != size {
                                window.resize(size);
                            }
                        });
                    });
                    self.hosted_sizes.insert(key, placed.bounds.size);
                }
                continue;
            }
            let view = parent.view.clone();
            let owner = layer.owner.clone();
            let grabs = hosted_grabs(layer);
            let opened = cx.open_window(
                WindowOptions { kind: placed.kind, window_bounds: Some(WindowBounds::Windowed(placed.bounds)), titlebar: None, app_id: Some(placed.namespace.unwrap_or_else(|| self.app_id.clone())), focus: false, is_resizable: false, window_background: WindowBackgroundAppearance::Transparent, ..Default::default() },
                move |window, cx| {
                    let keys = grabs.then(|| {
                        let focus = cx.focus_handle();
                        window.focus(&focus, cx);
                        focus
                    });
                    cx.new(|_| SurfaceRoot { view, hosted: Some(owner), input: None, keys, fill: false, escape: None })
                },
            );
            match opened {
                Ok(handle) => {
                    tracing::info!(document, owner = %layer.owner, "hosted popup opened");
                    self.hosted_sizes.insert(key.clone(), placed.bounds.size);
                    if let Some(anchor) = anchor {
                        self.hosted_anchors.insert(key.clone(), anchor);
                    }
                    // One that follows its anchor is the same popup still.
                    self.hosted_opened.entry(key.clone()).or_insert_with(epoch_ms);
                    self.hosted.insert(key, handle);
                }
                Err(e) => tracing::warn!(document, owner = %layer.owner, "hosted popup: {e}"),
            }
        }
    }

    /// #EDE-168: an open popup document's window at its root's laid-out
    /// height (at most `max`), so a root that hugs its content stands on its anchor with no
    /// empty height (an `xdg_popup` reposition keeps the anchor). `true`
    /// when it was resized.
    pub fn fit_popup(&mut self, name: &str, max: f32, cx: &mut App) -> bool {
        let Some(region) = self.open.get(name).cloned() else { return false };
        let Some(h) = root_height(region.view.read(cx)) else { return false };
        let target = px(h.min(max).ceil());
        region
            .handle
            .update(cx, |_, window, _| {
                let now = window.bounds().size;
                if (f32::from(now.height) - f32::from(target)).abs() < 0.5 {
                    return false;
                }
                let wanted = size(now.width, target);
                window.resize(wanted);
                // A popup the compositor has not configured yet cannot
                // reposition: the size goes again once it has drawn.
                window.on_next_frame(move |window, _| {
                    if window.bounds().size != wanted {
                        window.resize(wanted);
                    }
                });
                true
            })
            .unwrap_or(false)
    }

    /// The popup window that shows `document`'s hosted layer `owner`.
    pub fn hosted_window(&self, document: &str, owner: &str) -> Option<gpui::AnyWindowHandle> {
        self.hosted.get(&(document.to_string(), owner.to_string())).map(|h| (*h).into())
    }

    /// The hosted layers [`dismiss_hosted`] closes, each with its surface.
    pub fn hosted_layers(&self) -> Vec<(Region, String)> {
        self.hosted.keys().filter_map(|(doc, owner)| Some((self.open.get(doc)?.clone(), owner.clone()))).collect()
    }

    /// #AOS-64: those of them open when a press at `pressed_at` (epoch ms)
    /// was made: a menu that press itself opened stays.
    pub fn hosted_layers_before(&self, pressed_at: i64) -> Vec<(Region, String)> {
        self.hosted_layers().into_iter().filter(|(region, owner)| self.hosted_opened.get(&(region.name.clone(), owner.clone())).is_none_or(|at| *at < pressed_at)).collect()
    }

    /// Redraws an open document from its (edited) source and data.
    pub fn redraw(&mut self, doc: &Document, feed: &Feed, cx: &mut App) -> bool {
        let Some(region) = self.open.get(&doc.name).cloned() else { return false };
        let digest = doc.digest.clone();
        let n = doc.name.clone();
        let on_frame = self.on_frame.clone();
        let pushed = self.pushed_for(doc);
        let feed = pushed.visible(feed);
        let hidden = pushed.hidden();
        let doc = doc.clone();
        *region.pushed.borrow_mut() = pushed;
        region.pushed.borrow_mut().given_all(&feed);
        let _ = region.handle.update(cx, |_, window, cx| {
            region.view.update(cx, |v, cx| load_hiding(v, &doc, &feed, &hidden, cx));
            window.on_next_frame(move |_, _| on_frame(&n, &digest));
        });
        true
    }

    /// An open layer document at its header's new size and exclusive zone
    /// (the output changed under it, the rail): the same window resized in
    /// place, so the bar never leaves the screen for a frame (#EDE-65).
    pub fn resize_layer(&mut self, doc: &Document, feed: &Feed, cx: &mut App) -> bool {
        let Some(region) = self.open.get(&doc.name).cloned() else { return false };
        let SurfaceHeader::Layer { exclusive_zone, .. } = &doc.surface else { return false };
        let zone = *exclusive_zone;
        let bounds = layer_bounds(&doc.surface);
        let pushed = self.pushed_for(doc);
        let feed = pushed.visible(feed);
        let hidden = pushed.hidden();
        let doc = doc.clone();
        // The reload gives the view the whole feed: what it was given starts over.
        *region.pushed.borrow_mut() = pushed;
        region.pushed.borrow_mut().given_all(&feed);
        let _ = region.handle.update(cx, |_, window, cx| {
            window.resize(bounds.size);
            if zone != 0 {
                window.set_exclusive_zone(px(zone as f32));
            }
            region.view.update(cx, |v, cx| load_hiding(v, &doc, &feed, &hidden, cx));
        });
        true
    }

    /// #EDE-352: an open window document into or out of full screen (the
    /// compositor's `xdg_toplevel` fullscreen; `false` = not open).
    pub fn set_fullscreen(&self, name: &str, on: bool, cx: &mut App) -> bool {
        let Some(region) = self.open.get(name) else { return false };
        region
            .handle
            .update(cx, |_, window, _| {
                if window.is_fullscreen() != on {
                    window.toggle_fullscreen();
                }
            })
            .is_ok()
    }

    /// Gives every open view the paths it binds that moved; a view with
    /// none is left alone (no layout, no frame).
    pub fn feed_all(&self, feed: &Feed, cx: &mut App) {
        for region in self.open.values() {
            let changes = region.pushed.borrow_mut().changes(feed);
            if changes.is_empty() {
                continue;
            }
            let _ = region.handle.update(cx, |_, _, cx| {
                region.view.update(cx, |v, cx| {
                    for (path, value) in changes {
                        let _ = v.set_data(&path, Some(value), cx);
                    }
                })
            });
        }
    }

    /// Keyboard focus into a component of an open document (a search box).
    pub fn focus_component(&self, document: &str, component: &str, cx: &mut App) {
        self.command(document, SurfaceCommand::Focus { id: component.to_string() }, cx);
    }

    /// #EDE-92: brings row `index` of the List `list` into view inside its
    /// scroll container `scroll`; `false` (and nothing moves) when `scroll`
    /// is no scroll container. Asked of a list that cannot scroll, the
    /// core's `scrollToIndex` moves the list's own row window instead, and
    /// the rows above that offset are drawn blank (the start menu's long
    /// list in the VM): a reveal there does nothing.
    pub fn reveal_row(&self, document: &str, scroll: &str, list: &str, index: usize, cx: &mut App) -> bool {
        let Some(region) = self.open.get(document) else { return false };
        if region.view.read(cx).scroll_extent(scroll).is_none() {
            return false;
        }
        self.command(document, SurfaceCommand::ScrollToIndex { id: list.to_string(), index: index as u32, align: None }, cx);
        true
    }

    /// #EDE-133: the scroll container `scroll` back at its very top (the
    /// first result row selected: the group heading above it shows too);
    /// `false` when it is no scroll container.
    pub fn reveal_top(&self, document: &str, scroll: &str, cx: &mut App) -> bool {
        let Some(region) = self.open.get(document).cloned() else { return false };
        if region.view.read(cx).scroll_extent(scroll).is_none() {
            return false;
        }
        let _ = region.handle.update(cx, |_, _, cx| {
            region.view.update(cx, |v, cx| {
                v.surface_mut().scroll(scroll, 0.0);
                cx.notify();
            })
        });
        true
    }

    /// A surface command for an open document (the focus, #EDE-92: a list's
    /// selected row brought into view).
    pub fn command(&self, document: &str, command: SurfaceCommand, cx: &mut App) {
        let Some(region) = self.open.get(document).cloned() else { return };
        let _ = region.handle.update(cx, |_, _, cx| {
            region.view.update(cx, |v, cx| {
                v.command(&command, cx);
                cx.notify();
            })
        });
    }
}

impl Surfaces {
    /// #EDE-129: a list of an open document scrolled to row `index`
    /// (`align` center | start | end), find in chat's landing.
    pub fn scroll_to_index(&self, document: &str, list: &str, index: u32, align: &str, cx: &mut App) {
        let Some(region) = self.open.get(document).cloned() else { return };
        let (id, align) = (list.to_string(), align.to_string());
        let _ = region.handle.update(cx, |_, _, cx| {
            region.view.update(cx, |v, cx| {
                v.command(&SurfaceCommand::ScrollToIndex { id, index, align: Some(align) }, cx);
                cx.notify();
            })
        });
    }
}

/// The chat document's rows (`apps/ede/ui/chat.express`).
pub const CHAT_SCROLL: &str = "chat_scroll";

/// #EXP-1780: the chat's rows scroll above its composer, held at the newest
/// row until the reader scrolls up (the IDE's FOLLOW, `keep_list_place`).
pub fn follow_chat(view: &mut SurfaceView, cx: &mut gpui::Context<SurfaceView>) {
    view.keep_list_place(CHAT_SCROLL, true, 0, cx);
}

/// [`load`] into a view that may hold what an earlier document was given
/// (a redraw reuses the view, #EDE-316): each root in `hidden` is emptied
/// first, so an edited document never finds what its trusted predecessor
/// was fed.
pub fn load_hiding(view: &mut SurfaceView, doc: &Document, feed: &Feed, hidden: &[String], cx: &mut gpui::Context<SurfaceView>) {
    for root in hidden {
        let _ = view.set_data(&format!("/{root}"), None, cx);
    }
    load(view, doc, feed, cx);
}

/// The document's tree and data into a view, then the feed on top.
pub fn load(view: &mut SurfaceView, doc: &Document, feed: &Feed, cx: &mut gpui::Context<SurfaceView>) {
    if let Some(obj) = doc.data.as_ref().and_then(Value::as_object) {
        for (k, val) in obj {
            if let Err(e) = view.set_data(&format!("/{k}"), Some(val.clone()), cx) {
                tracing::warn!(document = %doc.name, "data /{k}: {e}");
            }
        }
    }
    match &doc.body {
        ede_ui::Body::Nested(tree) => {
            view.set_nested(tree.clone(), cx);
        }
        ede_ui::Body::Flat(components) => {
            view.set_components(components.clone(), cx);
        }
    }
    push_feed(view, feed, cx);
}

fn epoch_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// The compositor dismissed every popup (a press outside): the hosted layers
/// ([`Surfaces::hosted_layers`]) close in their surfaces (which then tells
/// [`Surfaces::sync_hosted`]). A closing Popover fires its `change` into the
/// host plugin, which reads the shell: the caller collects the layers under
/// a short borrow and calls this with the shell free (#EDE-75: under the
/// borrow it was a `RefCell` panic, the shell died with a press).
pub fn dismiss_hosted(layers: Vec<(Region, String)>, cx: &mut App) {
    for (region, owner) in layers {
        let _ = region.handle.update(cx, |_, window, cx| region.view.update(cx, |v, cx| v.dismiss_hosted_popup(&owner, window, cx)));
    }
}

/// Every path of the feed into the view.
pub fn push_feed(view: &mut SurfaceView, feed: &Feed, cx: &mut gpui::Context<SurfaceView>) {
    for (path, value) in feed.entries() {
        let _ = view.set_data(path, Some(value.clone()), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #EDE-65: a refresh gives a view only the paths its document binds
    /// that moved; the taskbar never hears the ground's data.
    #[test]
    fn a_view_gets_only_the_bound_paths_that_moved() {
        let taskbar = uicore_docs::DOCS.iter().find(|d| d.name == "taskbar").unwrap();
        let mut pushed = Pushed::for_source(&taskbar.json());
        assert!(pushed.roots.contains("shell") && pushed.roots.contains("previews") && pushed.roots.contains("time"), "{:?}", pushed.roots);
        let mut feed = Feed::new();
        feed.set("/shell", serde_json::json!({"rail": false}));
        feed.set("/time", serde_json::json!("12:00"));
        feed.set("/unbound", serde_json::json!(1));
        pushed.given_all(&feed);
        assert!(pushed.changes(&feed).is_empty(), "nothing moved");
        feed.set("/time", serde_json::json!("12:01"));
        feed.set("/unbound", serde_json::json!(2));
        let moved: Vec<String> = pushed.changes(&feed).into_iter().map(|(p, _)| p).collect();
        assert_eq!(moved, vec!["/time".to_string()]);
        assert!(pushed.changes(&feed).is_empty(), "given once");
    }

    /// #EDE-316: a withheld root never reaches a view, on load or after,
    /// even one whose document binds it.
    #[test]
    fn a_hidden_root_is_never_given() {
        let source = serde_json::json!({"a": {"@path": "/personOnly/secrets/files"}, "b": {"@path": "/time"}});
        let mut pushed = Pushed::for_source(&source).hiding(["personOnly".to_string()].into());
        let mut feed = Feed::new();
        feed.set("/personOnly", serde_json::json!({"secrets": {"files": []}}));
        feed.set("/time", serde_json::json!("12:00"));
        let visible = pushed.visible(&feed);
        assert!(visible.get("/personOnly").is_none() && visible.get("/time").is_some());
        pushed.given_all(&visible);
        feed.set("/personOnly", serde_json::json!({"secrets": {"files": ["a"]}}));
        assert!(pushed.changes(&feed).is_empty(), "the hidden root moved, nothing given");
        let mut open = Pushed::for_source(&source);
        assert_eq!(open.changes(&feed).len(), 2, "without the rule both are given");
    }

    #[test]
    fn bound_roots_are_the_first_segments_of_absolute_paths() {
        let roots = bound_roots(&serde_json::json!({"a": {"@path": "/shell/rail"}, "b": [{"path": "/previews/windows"}, "relative", "/"]}));
        assert_eq!(roots.into_iter().collect::<Vec<_>>(), vec!["previews".to_string(), "shell".to_string()]);
    }

    #[test]
    fn a_hosted_layer_above_a_panel_anchors_at_its_top_edge() {
        let (anchor, gravity) = side_anchor(OverlaySide::Top, OverlayAlign::End);
        assert!(matches!(anchor, PopupAnchor::TopRight));
        assert!(matches!(gravity, PopupGravity::TopLeft));
        let (anchor, gravity) = side_anchor(OverlaySide::Bottom, OverlayAlign::Start);
        assert!(matches!(anchor, PopupAnchor::BottomLeft));
        assert!(matches!(gravity, PopupGravity::BottomRight));
    }

    fn at(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) }
    }

    /// #EDE-252: the factory taskbar is a bottom panel 40 px thick.
    #[test]
    fn the_taskbar_is_a_bottom_panel() {
        let taskbar = uicore_docs::DOCS.iter().find(|d| d.name == "taskbar").unwrap();
        let header = ede_ui::surface::normalize_surface(&taskbar.json()["surface"]).expect("the taskbar's header");
        assert_eq!(panel_of(&header), Some((Edge::Bottom, 40.0)));
    }

    /// #EDE-252: a context menu opened at the pointer in a bottom panel
    /// (the core asks for `bottom` of the point) opens UPWARDS, standing on
    /// the panel's top edge, sliding only along it: never down off the screen.
    #[test]
    fn a_bottom_panels_context_menu_opens_upwards_on_the_panel() {
        let p = hosted_positioner(Some((Edge::Bottom, 48.0)), OverlaySide::Bottom, OverlayAlign::Start, at(600.0, 30.0, 0.0, 0.0));
        assert_eq!(p.anchor_rect, at(600.0, 0.0, 0.0, 48.0), "the panel's whole height at the pointer");
        assert_eq!((p.anchor, p.gravity), (PopupAnchor::TopLeft, PopupGravity::TopRight), "above it, growing right");
        assert_eq!(p.adjustment, PopupConstraintAdjustment::SLIDE_X, "slides along the panel, never flips down");
        assert_eq!(p.offset, point(px(0.0), px(-POPUP_GAP)));
        // A button's menu (side top, align start) and a right-hand popover
        // (align end) keep their alignment on the panel's edge.
        let p = hosted_positioner(Some((Edge::Bottom, 48.0)), OverlaySide::Top, OverlayAlign::End, at(1800.0, 4.0, 40.0, 40.0));
        assert_eq!(p.anchor_rect, at(1800.0, 0.0, 40.0, 48.0));
        assert_eq!((p.anchor, p.gravity), (PopupAnchor::TopRight, PopupGravity::TopLeft));
    }

    #[test]
    fn a_top_panels_context_menu_opens_downwards_under_the_panel() {
        let p = hosted_positioner(Some((Edge::Top, 32.0)), OverlaySide::Top, OverlayAlign::Start, at(10.0, 12.0, 0.0, 0.0));
        assert_eq!(p.anchor_rect, at(10.0, 0.0, 0.0, 32.0));
        assert_eq!((p.anchor, p.gravity), (PopupAnchor::BottomLeft, PopupGravity::BottomRight));
        assert_eq!(p.adjustment, PopupConstraintAdjustment::SLIDE_X);
        assert_eq!(p.offset, point(px(0.0), px(POPUP_GAP)));
    }

    #[test]
    fn a_side_panels_menu_opens_into_the_screen() {
        let p = hosted_positioner(Some((Edge::Left, 56.0)), OverlaySide::Bottom, OverlayAlign::Center, at(20.0, 300.0, 0.0, 0.0));
        assert_eq!(p.anchor_rect, at(0.0, 300.0, 56.0, 0.0));
        assert_eq!((p.anchor, p.gravity), (PopupAnchor::TopRight, PopupGravity::BottomRight));
        assert_eq!(p.adjustment, PopupConstraintAdjustment::SLIDE_Y);
    }

    /// A layer anchored OUTSIDE the panel's band (a submenu beside its
    /// row) and a surface that is no panel keep the document's side, and may flip.
    #[test]
    fn a_layer_off_the_panel_keeps_its_side() {
        let anchor = at(600.0, 120.0, 200.0, 28.0);
        let p = hosted_positioner(Some((Edge::Bottom, 48.0)), OverlaySide::Right, OverlayAlign::Start, anchor);
        assert_eq!(p.anchor_rect, anchor);
        assert_eq!((p.anchor, p.gravity), (PopupAnchor::TopRight, PopupGravity::BottomRight));
        let p = hosted_positioner(None, OverlaySide::Bottom, OverlayAlign::Start, at(5.0, 5.0, 0.0, 0.0));
        assert_eq!((p.anchor, p.gravity), (PopupAnchor::BottomLeft, PopupGravity::BottomRight));
        assert_eq!(p.adjustment, PopupConstraintAdjustment::SLIDE_X | PopupConstraintAdjustment::FLIP_Y);
    }

    /// #AOS-28: the calendar hangs over the clock's panel, clear of it.
    #[test]
    fn a_popup_document_stands_on_its_bottom_panel() {
        let p = popup_positioner(Some((Edge::Bottom, 48.0)), Placement::TopEnd, at(1800.0, 8.0, 60.0, 32.0));
        assert_eq!(p.anchor_rect, at(1800.0, 0.0, 60.0, 48.0));
        assert_eq!((p.anchor, p.gravity), (PopupAnchor::TopRight, PopupGravity::TopLeft));
        assert_eq!(p.offset, point(px(0.0), px(-POPUP_GAP)));
    }

    #[test]
    fn a_popup_document_below_its_anchor_grows_down_and_right() {
        let (anchor, gravity) = placement_anchor(Placement::BottomStart);
        assert!(matches!(anchor, PopupAnchor::BottomLeft));
        assert!(matches!(gravity, PopupGravity::BottomRight));
    }
}
