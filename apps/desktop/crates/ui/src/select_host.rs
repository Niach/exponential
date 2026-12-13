//! #EXP-2625 / #EXP-2628: THE genUI Select hosted on the desktop, for every
//! single pick the shared picker ×4 owns (the scope pill, an issue's Status,
//! Priority and Estimate). One genUI surface per Select, kept across frames;
//! its `change {value}` lands on the caller's callback (a multi pick's values
//! joined by `,`), its `change {open: false}` on `on_close`.
//!
//! Three mounts: the Select's own trigger ([`SelectHost::mount`] `None`), a
//! host-drawn trigger with the Select lying invisible under it
//! ([`Hosted::Trigger`], a chip, a row's icon button), or no trigger at all
//! ([`Hosted::Hidden`], a menu item's pick: it opens as it mounts, where the
//! host placed it, [`open_at_pointer`] + [`pending`]).

use std::cell::RefCell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{anchored, div, px, AnyElement, App, EntityId, Global, Pixels, Point, SharedString, Window, WindowId};
use serde_json::{json, Value};

/// The picked value (a multi pick: the values joined by `,`).
pub(crate) type OnSelectChange = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// The popup closed (picked or dismissed).
pub(crate) type OnSelectClose = Rc<dyn Fn(&mut Window, &mut App)>;

/// #EXP-2628: a Select whose trigger is the host's.
pub(crate) enum Hosted {
    /// The host's own trigger (a chip): a press opens the popup under it.
    Trigger(AnyElement),
    /// No trigger: the popup opens as it mounts, where the host placed it
    /// (the row menu's pointer); `on_close` fires as it closes. `open` =
    /// which open this is (each one a fresh surface, opened as it mounts).
    Hidden { on_close: OnSelectClose, open: u64 },
    /// #EXP-2696: the Select's own trigger, HUGGING its content (an inline
    /// value in a row: the New composer's team filter and bottom row). A
    /// genUI surface otherwise takes its parent's whole width, so a row of
    /// them showed only the first ([`hug_width`]).
    Hug,
}

/// #EXP-2696: the width a hugging surface lays out at: wide enough that
/// its content never wraps or clips, the host clipping it to the content
/// ([`hug_width`]).
pub(crate) const HUG_LAYOUT_WIDTH: f32 = 4000.;

/// #EXP-2696: how wide `node` of `view` (laid out at [`HUG_LAYOUT_WIDTH`])
/// painted last frame, its right edge; 0 before its first layout. A change
/// redraws the window once, so the host's box follows its content.
pub(crate) fn hug_width(view: &gpui::Entity<eui_gpui::view::SurfaceView>, node: &str, key: &str, window: &mut Window, cx: &mut App) -> f32 {
    let width = {
        let view = view.read(cx);
        view.index_of(node).and_then(|index| view.frame(index)).map_or(0., |frame| (frame.x + frame.w).ceil())
    };
    let last = window.use_keyed_state(SharedString::from(format!("{key}-hug")), cx, |_, _| -1f32);
    if (*last.read(cx) - width).abs() > 0.5 {
        last.update(cx, |last, _| *last = width);
        window.refresh();
    }
    width
}

/// One Select on screen.
pub(crate) struct SelectHost {
    /// Namespaces the kept state (`{key}-select`, `{key}-opened`).
    pub(crate) key: SharedString,
    /// The element id (test id) of the mount.
    pub(crate) element_id: SharedString,
    /// The genUI Select node's props (`disabled` included).
    pub(crate) props: Value,
    /// `None` = the Select's own trigger.
    pub(crate) mount: Option<Hosted>,
    /// The own trigger's node style (the scope pill's flash).
    pub(crate) style: Option<Value>,
    /// Open the popup this frame (a shortcut).
    pub(crate) open: bool,
    /// Open the popup as the surface first mounts (DEV-ONLY captures).
    pub(crate) open_on_mount: bool,
    pub(crate) on_change: OnSelectChange,
}

/// The Select's change event name.
const SELECT_CHANGE: &str = "select-change";

/// The Select's genUI surface, kept across frames.
struct SelectSlot {
    view: gpui::Entity<eui_gpui::view::SurfaceView>,
    calls: Rc<RefCell<Option<SelectCalls>>>,
    shown: Value,
}

/// What a `change` lands on (the latest frame's).
struct SelectCalls {
    on_change: OnSelectChange,
    on_close: Option<OnSelectClose>,
    window: gpui::AnyWindowHandle,
    /// A host trigger's Select: its [`Armed`] entry.
    armed: Option<(WindowId, SharedString)>,
}

impl SelectHost {
    /// The element, deferred to paint time (a builder runs on `&App`).
    pub(crate) fn render(self) -> AnyElement {
        crate::picker::deferred(move |window, cx| self.build(window, cx)).into_any_element()
    }

    pub(crate) fn build(self, window: &mut Window, cx: &mut App) -> AnyElement {
        // #EXP-2555: a host trigger's Select mounts only once a press arms
        // it (a board's rows built two invisible surfaces each, the bulk of
        // a board switch's frame).
        if let Some(Hosted::Trigger(_)) = &self.mount {
            if !self.open && !self.open_on_mount && !Armed::has(window, &self.key, cx) {
                return self.lazy_trigger(window);
            }
        }
        let mut props = self.props;
        let disabled = props["disabled"].as_bool() == Some(true);
        // `open` is bound to `/open`: a host (a chord, a trigger) opens it.
        props["open"] = json!({"@path": "/open"});
        let on = json!({"change": {"event": {"name": SELECT_CHANGE}}});
        let tree = match &self.mount {
            None | Some(Hosted::Hug) => {
                let mut select = json!({"id": "select", "component": "Select", "props": props, "on": on});
                if let Some(style) = self.style {
                    select["style"] = style;
                }
                json!({"id": "select-root", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "minWidth": 0}, "children": [select]})
            }
            // Hosted: the trigger only anchors the popup (the host's covers it).
            Some(_) => json!({"id": "select-root", "component": "Box", "style": {"display": "flex", "width": "100%", "height": "100%"},
                "children": [{"id": "select", "component": "Select", "props": props, "style": {"opacity": 0, "width": "100%", "height": "100%", "overflow": "hidden"}, "on": on}]}),
        };
        let calls = SelectCalls {
            on_change: self.on_change,
            on_close: match &self.mount {
                Some(Hosted::Hidden { on_close, .. }) => Some(on_close.clone()),
                _ => None,
            },
            window: window.window_handle(),
            armed: matches!(self.mount, Some(Hosted::Trigger(_))).then(|| (window.window_handle().window_id(), self.key.clone())),
        };
        let key = match &self.mount {
            Some(Hosted::Hidden { open, .. }) => format!("{}-{open}", self.key),
            _ => self.key.to_string(),
        };
        let hug = matches!(self.mount, Some(Hosted::Hug));
        let slot = window.use_keyed_state(SharedString::from(format!("{key}-select")), cx, |window, cx| {
            let calls: Rc<RefCell<Option<SelectCalls>>> = Rc::new(RefCell::new(None));
            let plugin = Rc::new(SelectPlugin { inner: Rc::new(crate::exponential_ui_host::IdePlugin { media_origin: String::new(), uploads: None }), calls: calls.clone() });
            let view = cx.new(|cx| {
                let options = eui_gpui::view::SurfaceViewOptions {
                    surface_id: "select".into(),
                    theme: eui_core::themes::builtin_theme(crate::exponential_ui_host::THEME_ID),
                    mode: eui_core::theme::Mode::Dark,
                    host: plugin,
                    lift_layers: true,
                    layer_priority: gpui_base::POPUP_PRIORITY,
                    width: hug.then_some(HUG_LAYOUT_WIDTH),
                    ..Default::default()
                };
                eui_gpui::view::SurfaceView::new(options, window, cx)
            });
            SelectSlot { view, calls, shown: Value::Null }
        });
        let (open, open_on_mount) = (self.open, self.open_on_mount);
        let view = slot.update(cx, |slot, cx| {
            *slot.calls.borrow_mut() = Some(calls);
            let first = slot.shown.is_null();
            if slot.shown != tree {
                slot.shown = tree.clone();
                if let Ok(nested) = serde_json::from_value::<eui_core::types::NestedNode>(tree) {
                    slot.view.update(cx, |view, cx| {
                        view.set_nested(nested, cx);
                    });
                }
            }
            if open || (first && open_on_mount) {
                open_view(&slot.view, cx);
            }
            // A press that landed before the surface existed opens it now.
            let armed = slot.calls.borrow().as_ref().and_then(|c| c.armed.clone());
            if let Some((window, key)) = armed {
                if cx.try_global::<Armed>().is_some_and(|armed| armed.0.get(&(window, key.clone())) == Some(&true)) {
                    cx.global_mut::<Armed>().0.insert((window, key), false);
                    open_view(&slot.view, cx);
                }
            }
            slot.view.clone()
        });
        let id = self.element_id;
        match self.mount {
            None => div().id(id).flex().min_w_0().child(view).into_any_element(),
            Some(Hosted::Hug) => {
                let width = hug_width(&view, "select", &key, window, cx);
                div().id(id).flex_shrink_0().w(px(width)).overflow_hidden().child(view).into_any_element()
            }
            // The invisible Select paints FIRST, under the host's trigger:
            // the trigger takes the pointer and opens the popup.
            Some(Hosted::Trigger(trigger)) => {
                let opener = view.clone();
                div()
                    .relative()
                    .min_w_0()
                    .child(div().absolute().top_0().left_0().size_full().child(view))
                    .child(
                        // The host's trigger inside is the control (its own role + name).
                        // a11y: a click guard, not a control
                        div()
                            .id(id)
                            .on_click({
                                let opener = opener.clone();
                                move |_, _, cx| {
                                    if !disabled {
                                        open_view(&opener, cx);
                                    }
                                }
                            })
                            // #EXP-2700: Enter / Space on the focused trigger.
                            .on_key_down(move |event, _, cx| {
                                if !disabled && activates(event) {
                                    open_view(&opener, cx);
                                    cx.stop_propagation();
                                }
                            })
                            .child(trigger),
                    )
                    .into_any_element()
            }
            // Opened once, as it mounts.
            Some(Hosted::Hidden { .. }) => {
                let opened = window.use_keyed_state(SharedString::from(format!("{key}-opened")), cx, |_, _| false);
                if !*opened.read(cx) {
                    opened.update(cx, |opened, _| *opened = true);
                    let opener = view.clone();
                    window.defer(cx, move |_, cx| open_view(&opener, cx));
                }
                div().id(id).w(px(1.)).h(px(1.)).child(view).into_any_element()
            }
        }
    }
}

impl SelectHost {
    /// The host's trigger alone, no Select under it (it lies invisible,
    /// so the pixels are the same): a press arms the Select and repaints
    /// the view drawing it, which mounts the surface; a click before it
    /// mounted opens it as it mounts.
    fn lazy_trigger(self, window: &mut Window) -> AnyElement {
        let Some(Hosted::Trigger(trigger)) = self.mount else { unreachable!("a trigger mount") };
        let disabled = self.props["disabled"].as_bool() == Some(true);
        let host = window.current_view();
        let window_id = window.window_handle().window_id();
        let (key, click_key, key_key) = (self.key.clone(), self.key.clone(), self.key);
        div()
            .relative()
            .min_w_0()
            .child(
                // The host's trigger inside is the control (its own role + name).
                // a11y: a click guard, not a control
                div()
                    .id(self.element_id)
                    .capture_any_mouse_down(move |_, _, cx| {
                        let armed = cx.default_global::<Armed>();
                        if !armed.0.contains_key(&(window_id, key.clone())) {
                            armed.0.insert((window_id, key.clone()), false);
                            cx.notify(host);
                        }
                    })
                    .on_click(move |_, _, cx| {
                        if !disabled {
                            cx.default_global::<Armed>().0.insert((window_id, click_key.clone()), true);
                            cx.notify(host);
                        }
                    })
                    // #EXP-2700: Enter / Space on the focused trigger arm and
                    // open it as the click does (a keyboard click reaches
                    // only the focused Button, never this guard).
                    .on_key_down(move |event, _, cx| {
                        if !disabled && activates(event) {
                            cx.default_global::<Armed>().0.insert((window_id, key_key.clone()), true);
                            cx.notify(host);
                            cx.stop_propagation();
                        }
                    })
                    .child(trigger),
            )
            .into_any_element()
    }
}

/// #EXP-2555: the host-trigger Selects a press armed (mounted), per window
/// and key; `true` = open it as it mounts. A close disarms it.
#[derive(Default)]
struct Armed(std::collections::HashMap<(WindowId, SharedString), bool>);

impl Global for Armed {}

impl Armed {
    fn has(window: &Window, key: &SharedString, cx: &App) -> bool {
        cx.try_global::<Armed>().is_some_and(|armed| armed.0.contains_key(&(window.window_handle().window_id(), key.clone())))
    }
}

/// #EXP-2700: a plain Enter or Space (not a repeat) on the focused trigger.
pub(crate) fn activates(event: &gpui::KeyDownEvent) -> bool {
    !event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") && !event.keystroke.modifiers.modified()
}

fn open_view(view: &gpui::Entity<eui_gpui::view::SurfaceView>, cx: &mut App) {
    view.update(cx, |view, cx| {
        let _ = view.set_data("/open", Some(json!(true)), cx);
    });
}

struct SelectPlugin {
    inner: Rc<dyn eui_gpui::host::HostPlugin>,
    calls: Rc<RefCell<Option<SelectCalls>>>,
}

impl eui_gpui::host::HostPlugin for SelectPlugin {
    fn icon(&self, name: &str) -> Option<SharedString> {
        self.inner.icon(name)
    }

    fn on_unknown(&self, node: &eui_core::surface::PlacedNode) {
        self.inner.on_unknown(node)
    }

    fn on_action(&self, event: &eui_gpui::host::ActionEvent, cx: &mut App) {
        if event.name != SELECT_CHANGE {
            return;
        }
        // The popup's open / close fires `change {open}` with no value.
        if event.payload.as_ref().and_then(|p| p.get("open")).and_then(Value::as_bool) == Some(false) {
            if let Some(entry) = self.calls.borrow().as_ref().and_then(|c| c.armed.clone()) {
                cx.defer(move |cx| {
                    cx.default_global::<Armed>().0.remove(&entry);
                });
            }
            let closed = self.calls.borrow().as_ref().and_then(|c| c.on_close.clone().map(|f| (f, c.window)));
            if let Some((on_close, window)) = closed {
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, cx| on_close(window, cx));
                });
            }
        }
        let Some(payload) = event.payload.as_ref().filter(|p| p.get("value").is_some()) else { return };
        let raw = match &payload["value"] {
            Value::Array(values) => values.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(","),
            value => value.as_str().unwrap_or_default().to_string(),
        };
        let Some((on_change, window)) = self.calls.borrow().as_ref().map(|c| (c.on_change.clone(), c.window)) else { return };
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| on_change(raw, window, cx));
        });
    }
}

// ---------------------------------------------------------------------------
// At the pointer (a menu item's pick)
// ---------------------------------------------------------------------------

/// Builds the hidden Select ([`Hosted::Hidden`], the pending pick's).
pub(crate) type BuildHidden = Rc<dyn Fn(Hosted, &App) -> AnyElement>;

/// A menu item's Select in flight: it opens at the pointer, over the view
/// that asked (`host` repaints it).
struct PendingSelect {
    at: Point<Pixels>,
    window: WindowId,
    host: EntityId,
    build: BuildHidden,
    /// Which open this is: a late close of an older one clears nothing.
    seq: u64,
}

#[derive(Default)]
struct Pending(Option<PendingSelect>, u64);

impl Global for Pending {}

/// A menu item opens `build`'s Select where the menu was (the pointer); the
/// `host` view paints it through [`pending`].
pub(crate) fn open_at_pointer(host: EntityId, build: BuildHidden, window: &mut Window, cx: &mut App) {
    let at = window.mouse_position();
    let pending = cx.default_global::<Pending>();
    pending.1 += 1;
    pending.0 = Some(PendingSelect { at, window: window.window_handle().window_id(), host, build, seq: pending.1 });
    cx.notify(host);
}

/// The pending Select's popup, for the view that opened it (`host`).
pub(crate) fn pending(host: EntityId, window: &Window, cx: &App) -> Option<AnyElement> {
    let pending = cx.try_global::<Pending>()?.0.as_ref()?;
    if pending.host != host || pending.window != window.window_handle().window_id() {
        return None;
    }
    let seq = pending.seq;
    let on_close: OnSelectClose = Rc::new(move |_, cx| {
        let pending = cx.default_global::<Pending>();
        if pending.0.as_ref().is_some_and(|p| p.seq == seq) {
            pending.0 = None;
        }
        cx.notify(host);
    });
    let select = (pending.build)(Hosted::Hidden { on_close, open: seq }, cx);
    Some(gpui::deferred(anchored().position(pending.at).child(select)).with_priority(gpui_base::POPUP_PRIORITY).into_any_element())
}
