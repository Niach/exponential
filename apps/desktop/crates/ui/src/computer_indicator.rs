//! EXP-1196/1273 — the IDE's side of the device's Computer use switch, and
//! THE banner (`computer-use-banner.json`).
//!
//! The switch's edge: each time the device's switch reads ON after reading
//! off (the app starting with it on, a toggle here, a synced one from another
//! client), the OS permissions are asked NOW, not mid-run; each time it reads
//! off, every grant ends and the person's input is theirs again.
//!
//! The banner: while a session drives the screen the person's keyboard and
//! pointer are held (`computer::set_presence_observer` says when); a small
//! top-most window floating over the bottom of the run's current display
//! (the work screen, EXP-1916: it follows the run to another one; the
//! primary without one) shows
//! the bar ([`banner_bar`], the bulk bar's capsule) for exactly that long.
//! The window is exactly the bar's size (EXP-1372: a fixed 560 x 64 cut a
//! long label off on both sides and showed a strip above the bar): the
//! words are shaped before the window opens ([`banner_size`]).
//! It takes no focus and no click: Esc is the way out, and the hold ends
//! on the key itself. EXP-1912: on Wayland it is a layer-shell surface
//! (overlay layer, no keyboard) with an empty input region, so the window
//! the agent drives keeps the keyboard and gets the click under the bar;
//! the same region is click-through on X11 and Windows, and macOS ignores
//! the banner's mouse events (EXP-1923).

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use etalk_gpui::bar::{
    item, rem_size, shaped_width, value, BAR_GAP_REMS, BAR_SIDE_REMS, BAR_SLACK, BAR_STROKE, BAR_TOP_REMS, ITEM_SIDE, LABEL_SIDE,
};
use gpui::{
    div, point, px, size, App, AppContext as _, Bounds, Context, Div, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, SharedString, Size, Stateful, Styled as _, Window, WindowBounds, WindowKind, WindowOptions,
};
use gpui_component::{ActiveTheme as _, Icon, Sizable as _};

use crate::icons::registry;
use crate::surface::glass_bar;

/// #EXP-2805 (c): the OS prompt's outcome, from its thread to the loop.
type PromptAnswer = std::sync::Arc<Mutex<Option<Result<(), coding::computer_switch::Refused>>>>;

/// #EXP-2805 (c): one look at the held switch: drop the confirmation on an
/// off, raise the OS prompt on an ON edge (its own thread; the answer comes
/// back through `answer`), and turn an ask that may not be confirmed now
/// back off.
fn held_switch(control: &mut coding::computer_switch::Controller, answer: &PromptAnswer, asked: bool, cx: &mut App) {
    use coding::computer_switch::{self as switch, Step};
    let now = std::time::SystemTime::now();
    let mut step = match answer.lock().unwrap_or_else(|p| p.into_inner()).take() {
        Some(outcome) => {
            match &outcome {
                Ok(()) => log::info!("[computer] the switch was confirmed on this Mac"),
                Err(why) => log::info!("[computer] the switch was not confirmed: {why:?}"),
            }
            let step = control.answered(&outcome, now);
            switch::save_backoff(control.backoff());
            step
        }
        None => Step::Nothing,
    };
    if step == Step::Nothing {
        let held = switch::store().held();
        // Nothing is decided before this process's first reconcile (a server
        // off may still be on its way).
        step = control.tick(asked, held, switch::reconciled(), switch::take_person_switched_on(), now);
    }
    match step {
        Step::Nothing => {}
        Step::Clear => switch::settle(false),
        Step::Revert => {
            switch::settle(false);
            crate::device_readiness::set_local_computer_use(false, cx);
        }
        Step::Prompt => {
            let slot = answer.clone();
            let spawned = std::thread::Builder::new().name("exp-computer-confirm".to_string()).spawn(move || {
                let outcome = switch::store().request_on();
                *slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(outcome);
            });
            if let Err(err) = spawned {
                *answer.lock().unwrap_or_else(|p| p.into_inner()) = Some(Err(switch::Refused::Failed(err.to_string())));
            }
        }
    }
    // An off drops the record; a clear still due is retried either way.
    switch::settle(asked);
}

/// How often the switch (and the presence channel) is read.
const TICK: Duration = Duration::from_millis(400);

/// #EXP-2842: a banner not on screen for this many ticks opens again (a
/// call waits 5 s for it).
const REOPEN_TICKS: u32 = 5;

/// The banner's window floats 16 px above the display's visible bottom
/// (the bulk bar's place over a list), and never wider than the display
/// less that air on both sides.
const BANNER_BOTTOM: f32 = 16.;

/// EXP-1912: the banner's layer-shell namespace on Wayland.
const BANNER_NAMESPACE: &str = "exponential-overlay:computer-use-banner";

/// The bar's boxes (`etalk_gpui::bar`, THE bar's parts the voice overlay
/// shares): the item's height, gaps, the key chip's sides and the glyph.
const ITEM_HEIGHT: f32 = 32.;
const ITEM_GAP: f32 = 6.;
const KEY_SIDE: f32 = 6.;
const GLYPH: f32 = 16.;

/// X11 without a screen layout (no RandR answer): the toolkit's display is
/// the whole X screen, every monitor side by side, so its width is no cap a
/// banner may take; this one keeps a long label off the monitors' seam.
const X11_FALLBACK_ROOM: f32 = 1200.;

/// The bar's height at `rem`: one item between the padding and the
/// stroke, whole pixels up.
fn bar_height(rem: f32) -> f32 {
    (ITEM_HEIGHT + 2. * (BAR_TOP_REMS * rem + BAR_STROKE)).ceil()
}

/// The shaped widths of the bar's words, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Words {
    title: f32,
    label: Option<f32>,
    key: f32,
    abort: f32,
    /// #EXP-2842: the key and the way out show only under the hold.
    holds: bool,
}

impl Words {
    /// The bar's width around these words at `rem`, whole pixels up.
    fn bar_width(&self, rem: f32) -> f32 {
        let gap = BAR_GAP_REMS * rem;
        let title = ITEM_SIDE + GLYPH + ITEM_GAP + self.title + ITEM_SIDE;
        let label = self.label.map_or(0., |label| gap + LABEL_SIDE + label + LABEL_SIDE);
        let key = if self.holds {
            gap + ITEM_SIDE + (KEY_SIDE + self.key + KEY_SIDE + 2. * BAR_STROKE) + ITEM_GAP + self.abort + ITEM_SIDE
        } else {
            0.
        };
        (2. * (BAR_SIDE_REMS * rem + BAR_STROKE) + title + label + key).ceil()
    }
}

/// The banner window's size: the bar around these words plus
/// [`BAR_SLACK`], capped at `max_width` (a longer label ellipsizes).
pub(crate) fn banner_size(label: Option<&str>, holds: bool, max_width: f32, cx: &App) -> Size<Pixels> {
    let words = copy();
    let rem = rem_size(cx);
    // `text_sm` and `text_xs`.
    let (sm, xs) = (rem * 0.875, rem * 0.75);
    let measured = Words {
        title: shaped_width(&words.title, sm, FontWeight::NORMAL, cx),
        label: label.map(|label| shaped_width(label, sm, FontWeight::SEMIBOLD, cx)),
        key: shaped_width(&words.key, xs, FontWeight::NORMAL, cx),
        abort: shaped_width(&words.abort, sm, FontWeight::NORMAL, cx),
        holds,
    };
    let rem = f32::from(rem);
    size(px((measured.bar_width(rem) + BAR_SLACK).min(max_width.max(0.))), px(bar_height(rem)))
}

const FIXTURE: &str =
    include_str!("../../../../../packages/domain-contract/fixtures/computer-use-banner.json");

// ---------------------------------------------------------------------------
// #EXP-2827 + #EXP-2805 (c): why macOS is about to ask (`updateNotice`)
// ---------------------------------------------------------------------------

/// The app reset its own permissions for a new epoch at this start: say why
/// before anything asks; until the person dismissed it, nothing asks.
static NOTICE_DUE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static NOTICE_SHOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Called by the app at start when it reset its permissions for a new
/// permission epoch (macOS).
pub fn note_permissions_epoch_reset() {
    NOTICE_DUE.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Whether the notice still holds the permission flow and the password
/// question back.
fn notice_holds() -> bool {
    NOTICE_DUE.load(std::sync::atomic::Ordering::SeqCst)
}

/// The notice's words (`updateNotice`); the body names the password only in
/// a build that holds the switch (`held_switch`: switching on asks for it).
fn notice_copy(held_switch: bool) -> (String, String, String) {
    let fixture: serde_json::Value = serde_json::from_str(FIXTURE).expect("computer-use-banner.json parses");
    let notice = &fixture["updateNotice"];
    let word = |value: &serde_json::Value| value.as_str().expect("notice copy").to_string();
    let body = &notice["body"][if held_switch { "heldSwitch" } else { "plainSwitch" }];
    (word(&notice["title"]), word(body), word(&notice["ok"]))
}

/// Show the notice once, over the first window there is (none yet = the next
/// look tries again); dismissing it (OK, the ✕, Escape) lets the asking go on.
fn show_notice_once(cx: &mut App) {
    use std::sync::atomic::Ordering;
    if !notice_holds() || NOTICE_SHOWN.load(Ordering::SeqCst) {
        return;
    }
    let Some(handle) = cx.windows().into_iter().next() else { return };
    let (title, body, ok) = notice_copy(coding::computer_switch::ENFORCED);
    let shown = handle.update(cx, |_, window, cx| {
        let spec = crate::native_dialog::AlertSpec::new(title, body, ok)
            .without_cancel()
            .on_closed(|_| {
                coding::tcc_epoch::notice_dismissed();
                coding::screen::hold_starts(false);
                NOTICE_DUE.store(false, std::sync::atomic::Ordering::SeqCst);
            });
        crate::native_dialog::open_alert(window, cx, spec);
    });
    if shown.is_ok() {
        NOTICE_SHOWN.store(true, Ordering::SeqCst);
        log::info!("[computer] the update's permission notice is shown");
    }
}

/// One tick of the switch, decided before anything is shown (#EXP-2827
/// review): an off stops every run at once and the banner is always handled,
/// whatever notice is open; the notice holds back only what ASKS (the held
/// switch's password prompt, the permission flow before the first grant).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct SwitchTick {
    /// The switch went off: end every running grant now.
    shutdown: bool,
    /// The switch is on and the permission flow may ask now.
    prepare: bool,
}

/// `switch_on` = the switch as the last tick saw it, `prepare_pending` = an
/// on the notice held back; both are updated for the next tick.
fn switch_tick(notice: bool, on: bool, switch_on: &mut bool, prepare_pending: &mut bool) -> SwitchTick {
    let shutdown = !on && *switch_on;
    if on && !*switch_on {
        *prepare_pending = true;
    }
    if !on {
        *prepare_pending = false;
    }
    let prepare = *prepare_pending && !notice;
    if prepare {
        *prepare_pending = false;
    }
    *switch_on = on;
    SwitchTick { shutdown, prepare }
}

/// #EXP-2827: ask the permission canary once more right before the OS is
/// asked for either permission (a grant re-seeded since the start resets
/// first; at most one reset per start), then ask.
pub(crate) fn prepare_after_epoch_check() {
    let spawned = std::thread::Builder::new().name("exp-permission-check".to_string()).spawn(|| {
        coding::tcc_epoch::check();
        coding::computer::prepare_in_background();
    });
    if spawned.is_err() {
        coding::computer::prepare_in_background();
    }
}

/// The fixture's words.
struct Copy {
    title: String,
    key: String,
    abort: String,
}

fn copy() -> &'static Copy {
    static COPY: OnceLock<Copy> = OnceLock::new();
    COPY.get_or_init(|| {
        let fixture: serde_json::Value = serde_json::from_str(FIXTURE).expect("computer-use-banner.json parses");
        let word = |key: &str| fixture["copy"][key].as_str().expect("banner copy").to_string();
        Copy { title: word("title"), key: word("key"), abort: word("abort") }
    })
}

/// THE bar (the bulk bar's capsule): the glyph and the title as one item,
/// the session's label as the bold value, then the key and the way out
/// while the hold lasts (#EXP-2842: a run that only looks shows no Esc,
/// which is caught only under the hold).
pub(crate) fn banner_bar(label: Option<SharedString>, holds: bool, cx: &App) -> Stateful<Div> {
    let words = copy();
    let foreground = cx.theme().foreground;
    let hairline = cx.theme().border;
    let mut bar = glass_bar(cx).id("computer-use-banner").flex_shrink_0().max_w_full().justify_center().child(
        item(cx)
            .child(Icon::new(registry::NAV_COMPUTER).with_size(px(16.)))
            .child(SharedString::from(words.title.clone())),
    );
    if let Some(label) = label {
        bar = bar.child(value(label, cx));
    }
    if !holds {
        return bar;
    }
    bar.child(
        item(cx)
            .child(
                div()
                    .h(px(20.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(hairline)
                    .text_xs()
                    .text_color(foreground)
                    .child(SharedString::from(words.key.clone())),
            )
            .child(SharedString::from(words.abort.clone())),
    )
}

/// The banner window's one view.
struct Banner {
    label: Option<SharedString>,
    holds: bool,
    /// #EXP-2842: the desktop asked for another frame after the first one
    /// it was given: the bar is on screen, not only drawn (gpui draws a
    /// window once before it opens; on Wayland nothing asks for a frame
    /// before the surface is configured, nor again before it was shown).
    presented: bool,
}

/// #EXP-2842: set [`Banner::presented`] once it is true.
fn note_presented(window: &Window) {
    window.on_next_frame(move |window, _| {
        window.refresh();
        window.on_next_frame(move |window, cx| {
            if let Some(Some(view)) = window.root::<Banner>() {
                view.update(cx, |view, _| view.presented = true);
            }
        });
    });
}

impl Render for Banner {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "Banner").entered();
        // The window has no `Root`: its rem and font are set here, the ones
        // [`banner_size`] shaped the words in.
        window.set_rem_size(rem_size(cx));
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .font_family(cx.theme().font_family.clone())
            .text_size(cx.theme().font_size)
            // The bar is the window: its air (`BAR_SLACK`) stays inside the
            // capsule, whatever ground the window has.
            .child(banner_bar(self.label.clone(), self.holds, cx).w_full())
    }
}

/// Where the host's threads leave what the banner is; the foreground loop
/// drains it.
static PRESENCE: OnceLock<Mutex<std::sync::mpsc::Receiver<Option<coding::computer::Banner>>>> = OnceLock::new();

/// #EXP-1938: computer use holds the person's keyboard and pointer right
/// now (the presence observer's last word).
static INPUT_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether a key that arrives now can only be an agent's.
pub(crate) fn input_held() -> bool {
    INPUT_HELD.load(std::sync::atomic::Ordering::SeqCst)
}

/// NEW-59: the toolkit display the epilot crate's `target` is (`None` =
/// no counterpart, e.g. X11's one whole-screen display).
fn toolkit_display(target: &coding::computer::Display, cx: &App) -> Option<std::rc::Rc<dyn gpui::PlatformDisplay>> {
    let screens = coding::computer::displays();
    // #FEED-161: by the stable id, the same display however the list moved.
    let index = screens.iter().position(|screen| screen.id == target.id)?;
    let displays = cx.displays();
    let map = etalk_gpui::push_to_talk::overlay::display_map(&displays, &screens);
    map.iter().position(|mapped| *mapped == Some(index)).and_then(|ix| displays.get(ix).cloned())
}

/// NEW-59: on X11 the banner's monitor is the run's work screen when it has
/// one (the same scaling as the primary's, `ScreenLayout::banner_origin`).
fn on_work_screen(layout: coding::computer::ScreenLayout, target: Option<&coding::computer::Display>) -> coding::computer::ScreenLayout {
    match target {
        Some(display) => coding::computer::ScreenLayout {
            primary: coding::computer::ScreenRect {
                x: display.x,
                y: display.y,
                width: display.width,
                height: display.height,
            },
            ..layout
        },
        None => layout,
    }
}

/// EXP-1912: the banner's window kind: on Wayland a layer surface that never
/// takes the keyboard, [`BANNER_BOTTOM`] above the bottom centre of what the
/// panel leaves free (where [`banner_options`] puts the PopUp elsewhere).
fn banner_kind(wayland: bool) -> WindowKind {
    etalk_gpui::push_to_talk::overlay::overlay_kind(wayland, BANNER_NAMESPACE, BANNER_BOTTOM)
}

/// EXP-1916: whether the open banner (its label, the display it opened
/// for) is still the one to show: another label is another size, and a run
/// that went on to another display takes its banner along. #EXP-2842: the
/// hold's way out is another size too.
fn banner_is_current(
    shown: (&Option<SharedString>, bool, Option<usize>),
    label: &Option<SharedString>,
    holds: bool,
    display: Option<usize>,
) -> bool {
    shown.0 == label && shown.1 == holds && shown.2 == display
}

fn banner_options(kind: WindowKind, label: Option<&str>, holds: bool, cx: &App) -> WindowOptions {
    // NEW-59: the banner floats on the run's work screen (its current
    // display), else the primary as before.
    let target = coding::computer::banner_display();
    let display = target
        .as_ref()
        .and_then(|target| toolkit_display(target, cx))
        .or_else(|| cx.primary_display());
    // The visible bounds leave the panel or dock out, like the bulk bar
    // floats above the list's bottom, not over the composer.
    let display_bounds = display.as_ref().map(|display| display.visible_bounds());
    // On X11 the toolkit's display is the whole X screen (every monitor
    // side by side): the primary monitor and the panel come from the
    // server, scaled by the root's logical width (EXP-1273).
    let layout = coding::computer::screen_layout().map(|layout| on_work_screen(layout, target.as_ref()));
    let room = display_bounds
        .map(|bounds| {
            let logical_root_width = f32::from(bounds.size.width);
            match layout.and_then(|layout| layout.primary_logical_width(logical_root_width)) {
                Some(width) => width,
                None if cfg!(target_os = "linux") => logical_root_width.min(X11_FALLBACK_ROOM),
                None => logical_root_width,
            }
        })
        .unwrap_or(f32::MAX);
    let banner = banner_size(label, holds, room - 2. * BANNER_BOTTOM, cx);
    let (width, height) = (f32::from(banner.width), f32::from(banner.height));
    let on_primary_monitor = display_bounds.and_then(|bounds| {
        let (x, y) = layout?.banner_origin(f32::from(bounds.size.width), width, height, BANNER_BOTTOM)?;
        Some(point(px(x), px(y)))
    });
    let origin = on_primary_monitor
        .or_else(|| {
            display_bounds.map(|bounds| {
                point(
                    bounds.origin.x + (bounds.size.width - banner.width) / 2.,
                    bounds.origin.y + bounds.size.height - banner.height - px(BANNER_BOTTOM),
                )
            })
        })
        .unwrap_or_else(|| point(px(0.), px(0.)));
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds { origin, size: banner })),
        titlebar: None,
        focus: false,
        show: true,
        // Above every other window, never activated: a notification, not a
        // dialog (X11: override-redirect; macOS: a floating panel; Wayland:
        // a layer surface at the bottom centre, EXP-1912).
        kind,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: display.map(|display| display.id()),
        window_background: gpui::WindowBackgroundAppearance::Transparent,
        app_id: Some(crate::undock::CHANNEL_APP_ID.to_string()),
        #[cfg(target_os = "linux")]
        window_decorations: Some(gpui::WindowDecorations::Client),
        ..Default::default()
    }
}

/// Start the watcher: one foreground loop for the app's lifetime. The read
/// is a settings field; nothing starts until the switch is on.
pub(crate) fn init(cx: &mut App) {
    let (tx, rx) = std::sync::mpsc::channel::<Option<coding::computer::Banner>>();
    let _ = PRESENCE.set(Mutex::new(rx));
    let tx = Mutex::new(tx);
    coding::computer::set_presence_observer(move |banner| {
        // #EXP-1938: told on the hold's own thread before its first
        // synthetic key, so a chord that follows is known as the agent's.
        INPUT_HELD.store(banner.as_ref().is_some_and(|banner| banner.holds), std::sync::atomic::Ordering::SeqCst);
        if let Ok(tx) = tx.lock() {
            let _ = tx.send(banner);
        }
    });
    cx.spawn(async move |cx| {
        let mut switch_on = false;
        let mut prepare_pending = false;
        // #EXP-2805 (c): the backoff a previous run left still holds.
        let mut switch_control = coding::computer_switch::Controller::with_backoff(
            if coding::computer_switch::ENFORCED { coding::computer_switch::load_backoff() } else { None },
        );
        let answer: PromptAnswer = Default::default();
        let mut banner: Option<gpui::WindowHandle<Banner>> = None;
        // EXP-1916: the banner's last word and the display it opened for
        // (`banner_index`).
        let mut engaged: Option<coding::computer::Banner> = None;
        let mut shown_on: Option<usize> = None;
        // #EXP-2842: ticks the banner was due and not on screen.
        let mut hidden = 0;
        loop {
            cx.background_executor().timer(TICK).await;
            let asked = cx.update(|cx| {
                crate::coding_flow::CodingHub::global_ref(cx)
                    .is_some_and(|hub| hub.read(cx).settings.computer_use)
            });
            // #EXP-2805 (c): where the switch is held, an ask is confirmed
            // with the OS password prompt; the grants follow the switch as
            // it works here.
            // #EXP-2827: after a permission epoch's reset, the notice first:
            // nothing ASKS the OS or the person until it is dismissed. An off
            // still stops every run at once and the banner below is still
            // handled while it is open ([`switch_tick`]).
            let notice = notice_holds();
            if notice {
                cx.update(show_notice_once);
            }
            if coding::computer_switch::ENFORCED {
                if notice {
                    // Never asks, only drops the confirmation on an off.
                    coding::computer_switch::settle(asked);
                } else {
                    cx.update(|cx| held_switch(&mut switch_control, &answer, asked, cx));
                }
            }
            let on = coding::computer_switch::effective(asked);
            coding::computer::set_switch(on);
            let tick = switch_tick(notice, on, &mut switch_on, &mut prepare_pending);
            if tick.shutdown {
                cx.background_executor().spawn(async { coding::computer::shutdown() }).detach();
            }
            if tick.prepare {
                prepare_after_epoch_check();
            }

            // #EXP-2842: the host waits for our word that the banner is on
            // screen before any call reaches it: said every tick, from the
            // window itself (mapped and not hidden, and a frame of it shown).
            if let Some(told) = engaged.as_ref() {
                let on_screen = cx.update(|cx| {
                    banner.as_ref().is_some_and(|handle| {
                        handle.update(cx, |view, window, _| view.presented && window.visibility().is_visible()).unwrap_or(false)
                    })
                });
                told.visible(on_screen);
                hidden = if on_screen { 0 } else { hidden + 1 };
            }
            // The last word wins: the banner (with its label) or gone.
            let mut latest: Option<Option<coding::computer::Banner>> = None;
            if let Some(rx) = PRESENCE.get() {
                if let Ok(rx) = rx.lock() {
                    while let Ok(label) = rx.try_recv() {
                        latest = Some(label);
                    }
                }
            }
            // EXP-1916: the hold goes on and the run works on another
            // display now: the banner opens again there.
            let display = coding::computer::banner_index();
            let moved = banner.is_some() && display.is_some() && display != shown_on;
            // #EXP-2842: something hid or closed it, or it never opened: it
            // opens again, within the time a call waits for it.
            let lost = engaged.is_some() && hidden >= REOPEN_TICKS;
            let Some(presence) = latest.or_else(|| (moved || lost).then(|| engaged.clone())) else { continue };
            engaged = presence.clone();
            let _ = cx.update(|cx| match presence {
                Some(told) => {
                    let (label, holds) = (told.label.clone(), told.holds);
                    // #EXP-1938: a push-to-talk key held into the hold
                    // never gets its release. A look takes no input: the
                    // person's talk goes on (#EXP-2842).
                    if holds {
                        etalk_gpui::push_to_talk::input_taken(cx);
                    }
                    let label = (!label.is_empty()).then(|| SharedString::from(label));
                    // The window is the bar's size, so another label is
                    // another window (no move in the toolkit).
                    let same = banner.as_ref().is_some_and(|handle| {
                        handle
                            .read_with(cx, |view, _| banner_is_current((&view.label, view.holds, shown_on), &label, holds, display))
                            .unwrap_or(false)
                    });
                    if same && !lost {
                        return;
                    }
                    hidden = 0;
                    shown_on = display;
                    if let Some(handle) = banner.take() {
                        // #EXP-2842: no call goes through until the new
                        // window is on screen.
                        told.visible(false);
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                    let kind = banner_kind(etalk_gpui::push_to_talk::overlay::on_wayland(cx));
                    let opened = etalk_gpui::push_to_talk::overlay::open_overlay(
                        kind,
                        cx,
                        |kind, cx| banner_options(kind, label.as_deref(), holds, cx),
                        |_, _, cx| cx.new(|_| Banner { label: label.clone(), holds, presented: false }),
                    );
                    match opened {
                        Ok(handle) => {
                            // EXP-1912: no click is the banner's; what is
                            // under it gets them.
                            let _ = handle.update(cx, |_, window, _| {
                                window.set_input_region(Some(&[]));
                                note_presented(window);
                                // EXP-1923: gpui's input region is Linux and
                                // Windows only.
                                #[cfg(target_os = "macos")]
                                match crate::macos_window::ignore_mouse(window) {
                                    true => log::debug!("[computer] the banner ignores mouse events"),
                                    false => log::warn!("[computer] the banner could not be made click-through"),
                                }
                            });
                            banner = Some(handle);
                        }
                        Err(err) => log::warn!("[computer] the banner window did not open: {err}"),
                    }
                }
                None => {
                    if let Some(handle) = banner.take() {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                }
            });
        }
    })
    .detach();
}

#[cfg(test)]
mod notice_tests {
    use super::{switch_tick, SwitchTick};

    /// Ticks in order: (notice open, switch on) → what each tick did.
    fn run(ticks: &[(bool, bool)]) -> Vec<SwitchTick> {
        let (mut switch_on, mut pending) = (false, false);
        ticks.iter().map(|&(notice, on)| switch_tick(notice, on, &mut switch_on, &mut pending)).collect()
    }

    /// #EXP-2827 review: an off stops the runs at once while the notice is
    /// open, whether the switch went on before the notice or under it.
    #[test]
    fn an_off_stops_every_run_while_the_notice_is_open() {
        // On before the notice, off under it.
        let ticks = run(&[(false, true), (true, true), (true, false)]);
        assert!(ticks[2].shutdown);
        // On and off both under the notice.
        let ticks = run(&[(true, true), (true, false)]);
        assert!(ticks[1].shutdown);
        // Off after the notice closed, the same.
        let ticks = run(&[(true, true), (false, true), (false, false)]);
        assert!(ticks[2].shutdown);
    }

    /// A run using the screen while the notice is open is shown: the loop's
    /// notice branch never skips the switch's tick or the banner (no
    /// `continue` between the notice and the presence drain).
    #[test]
    fn the_notice_never_skips_the_off_or_the_banner() {
        let source = include_str!("computer_indicator.rs");
        let start = source.find("let notice = notice_holds();").expect("the loop reads the notice");
        let end = start + source[start..].find("PRESENCE.get()").expect("the loop drains the presence after it");
        let between = &source[start..end];
        assert!(!between.contains("continue"), "the notice must not skip the off or the banner");
        assert!(between.contains("computer::shutdown()"), "the off is handled before the banner");
        assert!(between.contains("computer_switch::settle(asked)"), "an off drops the held confirmation under the notice");
    }

    /// The notice holds back only what asks: the held switch's prompt and the
    /// permission flow, which follows once it is dismissed.
    #[test]
    fn the_notice_holds_back_only_the_asking() {
        let ticks = run(&[(true, true), (true, true), (false, true), (false, true)]);
        assert!(!ticks[0].prepare && !ticks[1].prepare);
        assert!(ticks[2].prepare, "the permission flow once the notice is dismissed");
        assert!(!ticks[3].prepare, "once");
        // An on the notice held back and an off before it closed: nothing asks after.
        let ticks = run(&[(true, true), (true, false), (false, false)]);
        assert!(!ticks[2].prepare);
        // Without a notice: as before.
        let ticks = run(&[(false, true), (false, true), (false, false)]);
        assert!(ticks[0].prepare && !ticks[1].prepare && ticks[2].shutdown);
    }

    /// #EXP-2827: the notice's words come from the fixture, no subtitle.
    #[test]
    fn the_update_notice_reads_its_fixture() {
        for held_switch in [false, true] {
            let (title, body, ok) = super::notice_copy(held_switch);
            assert_eq!(title, "Computer use");
            assert!(body.starts_with("This update protects Computer use better.") && body.contains("Screen Recording and Accessibility"));
            assert_eq!(ok, "Continue");
        }
    }

    /// A build without `held-computer-switch` asks for no password, so its
    /// notice announces none.
    #[test]
    fn a_build_with_a_plain_switch_announces_no_password() {
        let (_, body, _) = super::notice_copy(false);
        assert_eq!(body, "This update protects Computer use better. macOS will ask you once more for Screen Recording and Accessibility.");
    }

    /// A build that holds the switch asks for the password when Computer use
    /// is on, and says so.
    #[test]
    fn a_build_that_holds_the_switch_announces_the_password() {
        let (_, body, _) = super::notice_copy(true);
        assert_eq!(
            body,
            "This update protects Computer use better. macOS will ask you once more for Screen Recording and Accessibility, and for your password if Computer use is on."
        );
    }

    /// The notice shown follows this build's switch.
    #[test]
    fn the_shown_notice_follows_this_build() {
        let (_, body, _) = super::notice_copy(coding::computer_switch::ENFORCED);
        assert_eq!(body.contains("password"), coding::computer_switch::ENFORCED);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::{IntoElement, ParentElement as _, Styled as _};

    use super::*;

    /// The label of EXP-1372's picture, cut off on both sides by the old
    /// fixed 560 px window.
    const LONG: &str = "Razer Synapse: Basilisk V3 Pro mappings (retry)";

    /// Labels whose words shape to fractions: the first window (the bare
    /// sum, whole pixels up once) was 1 px narrower than the drawn bar for
    /// these, and the label ellipsized. Under the test platform's
    /// NoopTextSystem every glyph is 0.6 em whatever its weight, so here they
    /// only exercise the box arithmetic (rounding, slack, sides), not the
    /// real semibold-vs-normal measurement.
    const FRACTIONS: [&str; 3] = ["iii", "Razer Synapse: Basilisk", "WWWW mmmm"];

    /// NEW-59 (X11): the banner centres on the run's work screen, not the
    /// primary, through the same scaling.
    #[test]
    fn the_x11_banner_floats_on_the_work_screen() {
        use coding::computer::{Display, ScreenLayout, ScreenRect};
        let layout = ScreenLayout {
            root: (5120, 1440),
            primary: ScreenRect { x: 0, y: 0, width: 2560, height: 1440 },
            work_area: None,
        };
        let work = Display { id: "edid:0123456789abcdef".into(), number: 2, x: 2560, y: 0, width: 2560, height: 1440, primary: false };
        let (x, _) = on_work_screen(layout, Some(&work)).banner_origin(5120., 400., 40., 24.).unwrap();
        assert_eq!(x, 2560. + 1280. - 200.);
        let (x, _) = on_work_screen(layout, None).banner_origin(5120., 400., 40., 24.).unwrap();
        assert_eq!(x, 1280. - 200.);
    }

    /// EXP-1912: on Wayland the banner is a layer surface that never takes
    /// the keyboard (an ordinary toplevel takes it from the window the
    /// agent drives), 16 px above the bottom centre; elsewhere the PopUp.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_wayland_banner_is_a_layer_surface_without_the_keyboard() {
        use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer};
        let WindowKind::LayerShell(layer) = banner_kind(true) else {
            panic!("an ordinary window on Wayland takes the keyboard");
        };
        assert_eq!(layer.keyboard_interactivity, KeyboardInteractivity::None);
        assert_eq!((layer.layer, layer.anchor), (Layer::Overlay, Anchor::BOTTOM));
        assert_eq!(layer.margin, Some((px(0.), px(0.), px(BANNER_BOTTOM), px(0.))));
        assert_eq!(layer.namespace, "exponential-overlay:computer-use-banner");
        assert_eq!(banner_kind(false), WindowKind::PopUp);
    }

    /// EXP-1916: the banner opens again when the run goes on to another
    /// display under the same label (it stayed on the first one), and for
    /// another label; never while both stand.
    #[test]
    fn the_banner_follows_the_run_to_another_display() {
        let label = Some(SharedString::from("EXP-1916"));
        assert!(banner_is_current((&label, true, Some(0)), &label, true, Some(0)));
        assert!(!banner_is_current((&label, true, Some(0)), &label, true, Some(1)), "the banner stayed on the display the run left");
        assert!(!banner_is_current((&label, true, Some(0)), &Some(SharedString::from("EXP-1")), true, Some(0)));
        assert!(!banner_is_current((&label, true, None), &label, true, Some(0)));
        // #EXP-2842: the hold engaging or going is another bar.
        assert!(!banner_is_current((&label, false, Some(0)), &label, true, Some(0)));
    }

    /// The banner's view with a probe on the bar: the drawn bar's size.
    struct Probe {
        label: Option<SharedString>,
        holds: bool,
        drawn: Rc<Cell<(f32, f32)>>,
    }

    impl Render for Probe {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let _span = tracing::trace_span!("render", view = "Probe").entered();
            window.set_rem_size(rem_size(cx));
            let drawn = self.drawn.clone();
            // Unconstrained (an 8000 px row), so the bar takes its own width.
            div().w(px(8000.)).flex().items_start().font_family(cx.theme().font_family.clone()).text_size(cx.theme().font_size).child(
                div().relative().flex_shrink_0().child(banner_bar(self.label.clone(), self.holds, cx)).child(
                    gpui::canvas(
                        move |bounds, _, _| drawn.set((f32::from(bounds.size.width), f32::from(bounds.size.height))),
                        |_, _: (), _, _| {},
                    )
                    .absolute()
                    .size_full(),
                ),
            )
        }
    }

    #[test]
    fn the_bar_width_adds_every_box_around_the_words() {
        let words = Words { title: 100., label: None, key: 20., abort: 40., holds: true };
        // At 16: 22 bar sides + 138 title item + 100 key item (4 gap + 8
        // + 34 chip + 6 + 40 + 8).
        assert_eq!(words.bar_width(16.), 22. + 138. + 100.);
        assert_eq!(Words { label: Some(50.), ..words }.bar_width(16.), 260. + 62.);
        assert_eq!(Words { title: 100.2, ..words }.bar_width(16.), 261.);
        // At 14 the bar's own spacing shrinks: 19.5 sides, a 3.5 gap.
        assert_eq!(words.bar_width(14.), (19.5 + 138. + 99.5_f32).ceil());
        // #EXP-2842: no hold, no key item.
        assert_eq!(Words { holds: false, ..words }.bar_width(16.), 22. + 138.);
        assert_eq!(bar_height(16.), 50.);
        assert_eq!(bar_height(14.), 48.);
    }

    /// EXP-1372: the window holds the bar the banner draws (never narrower,
    /// at most the slack wider), for no label, a short one, the long one
    /// of the issue's picture and the fractional ones.
    #[gpui::test]
    async fn the_banner_window_holds_the_drawn_bar(cx: &mut gpui::TestAppContext) {
        // NOTE: gpui's test platform shapes with the NoopTextSystem (every
        // glyph 0.6 em, semibold or normal alike), so this checks the box
        // arithmetic around the measured words, never real font metrics.
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let labels = [None, Some("EXP-1273"), Some(LONG)].into_iter().chain(FRACTIONS.map(Some));
        for (label, holds) in labels.flat_map(|label| [(label, true), (label, false)]) {
            let drawn = Rc::new(Cell::new((0., 0.)));
            let probe = Probe { label: label.map(SharedString::from), holds, drawn: drawn.clone() };
            let (_view, window) = cx.add_window_view(|_, _| probe);
            window.update(|window, cx| window.draw(cx).clear(cx));
            let size = window.update(|_, cx| banner_size(label, holds, f32::MAX, cx));
            let (width, height) = drawn.get();
            assert!(width > 0., "{label:?}: the bar draws");
            let window_width = f32::from(size.width);
            assert!(
                window_width >= width && window_width <= width + BAR_SLACK + 1.,
                "{label:?}: the window is {window_width} wide, the bar {width}"
            );
            assert_eq!(f32::from(size.height), height, "{label:?}: the window is the bar's height");
        }
        // The old fixed window could not hold the issue's label.
        let long = cx.update(|cx| banner_size(Some(LONG), true, f32::MAX, cx));
        assert!(f32::from(long.width) > 560., "{}", f32::from(long.width));
        // The capped window leaves the label to ellipsize.
        let capped = cx.update(|cx| banner_size(Some(LONG), true, 300., cx));
        assert_eq!(f32::from(capped.width), 300.);
    }

    /// #EXP-2842, with the real window, hold and endpoint: a look is
    /// answered only with the banner mapped, a click turns it into the one
    /// with the way out, and a banner something hid is back before the next
    /// answer: the picture itself shows the bar. Needs a private desktop
    /// (never a person's) and one 1600x1000 display, named twice:
    /// `EXP_BANNER_TEST_DISPLAY=:191 DISPLAY=:191 cargo test -p ui --lib
    /// the_real_banner -- --ignored --nocapture` on an Xvfb, or under
    /// `exponential-compositor --headless 1600x1000 --no-xwayland
    /// --safe-mode -- …` with its `WAYLAND_DISPLAY` (the person's yes to a
    /// run, #EXP-2804, has to be answered there; and no window can be hidden
    /// from outside, so that step is X11's).
    /// `EXP_BANNER_TEST_OUT` = a dir for the pictures the run got.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "needs a private desktop (EXP_BANNER_TEST_DISPLAY)"]
    fn the_real_banner_is_mapped_before_any_call_is_answered() {
        use x11rb::connection::Connection as _;
        use x11rb::protocol::xproto::{self, ConnectionExt as _};
        use x11rb::wrapper::ConnectionExt as _;

        let display = std::env::var("EXP_BANNER_TEST_DISPLAY").expect("EXP_BANNER_TEST_DISPLAY");
        let wayland = std::env::var("WAYLAND_DISPLAY").ok();
        assert_eq!(wayland.clone().or_else(|| std::env::var("DISPLAY").ok()), Some(display.clone()), "the private desktop is not the one in use");
        assert!(![":0", ":0.0", "wayland-0"].contains(&display.as_str()), "never the person's display");

        let x11 = wayland.is_none().then(|| {
            let (x, screen) = x11rb::connect(None).unwrap();
            let root = x.setup().roots[screen].root;
            // No window manager here: the window list the gate reads is ours.
            let window = x.generate_id().unwrap();
            let look = xproto::CreateWindowAux::new().background_pixel(0x404040);
            x.create_window(0, window, root, 100, 100, 400, 300, 0, xproto::WindowClass::INPUT_OUTPUT, 0, &look).unwrap();
            x.map_window(window).unwrap();
            let list = x.intern_atom(false, b"_NET_CLIENT_LIST_STACKING").unwrap().reply().unwrap().atom;
            x.change_property32(xproto::PropMode::REPLACE, root, list, xproto::AtomEnum::WINDOW, &[window]).unwrap();
            x.sync().unwrap();
            (x, root)
        });

        let outcome = std::sync::Arc::new(Mutex::new(None));
        let result = outcome.clone();
        // Between two banners there is no window.
        gpui_platform::application().with_quit_mode(gpui::QuitMode::Explicit).with_assets(crate::shell_bench::Assets).run(move |cx| {
            gpui_component::init(cx);
            theme::init(cx);
            // The app's own window: the renderer is up before the first
            // banner, as in the IDE.
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds { origin: point(px(900.), px(100.)), size: size(px(300.), px(200.)) })),
                ..Default::default()
            };
            cx.open_window(options, |_, cx| cx.new(|_| Banner { label: None, holds: false, presented: false })).unwrap();
            init(cx);
            let drive = move || {
                // X11: the banner's window and its width, when it is mapped.
                let banner = || {
                    let (x, root) = x11.as_ref()?;
                    let tree = x.query_tree(*root).unwrap().reply().unwrap();
                    tree.children.into_iter().find_map(|id| {
                        let seen = x.get_window_attributes(id).ok()?.reply().ok()?;
                        let size = x.get_geometry(id).ok()?.reply().ok()?;
                        (seen.override_redirect && seen.map_state == xproto::MapState::VIEWABLE && size.width > 100).then_some((id, size.width))
                    })
                };
                let grant = coding::computer::grant("banner-test", "EXP-2842").unwrap();
                let call = |tool: &str, args: serde_json::Value| {
                    let upstream = emcp::Upstream {
                        name: coding::computer::SERVER_NAME.into(),
                        url: grant.url.clone(),
                        headers: vec![("Authorization".into(), emcp::ecore::bearer_header(&grant.token))],
                    };
                    let started = std::time::Instant::now();
                    let reply = emcp::client::call_once(&upstream, "banner-test", tool, args, Duration::from_secs(60)).unwrap();
                    eprintln!("{tool}: {} ms, banner {:?}", started.elapsed().as_millis(), banner());
                    reply
                };
                // The run's own picture shows the bar at the bottom centre.
                let picture = |reply: &serde_json::Value, name: &str| {
                    use base64::Engine as _;
                    let image = reply["content"].as_array().unwrap().iter().find(|item| item["type"] == "image");
                    let data = image.unwrap_or_else(|| panic!("{name}: no picture: {reply}"))["data"].as_str().unwrap();
                    let png = base64::engine::general_purpose::STANDARD.decode(data).unwrap();
                    if let Some(dir) = std::env::var_os("EXP_BANNER_TEST_OUT") {
                        std::fs::write(std::path::Path::new(&dir).join(format!("{name}.png")), &png).unwrap();
                    }
                    let shot = image::load_from_memory(&png).unwrap().to_rgb8();
                    let middle = (f64::from(shot.height()) * (1. - 41. / 1000.)) as u32;
                    let (bar, ground) = (shot.get_pixel(shot.width() / 2, middle), shot.get_pixel(2, middle));
                    let apart: i32 = (0..3).map(|at| (i32::from(bar[at]) - i32::from(ground[at])).abs()).sum();
                    assert!(apart > 20, "{name}: the picture was taken without the banner");
                };
                assert_eq!(banner(), None);
                picture(&call("screenshot", serde_json::json!({})), "looking");
                let first = banner();
                assert_eq!(first.is_some(), x11.is_some());
                assert!(!input_held(), "a look held the person's input");
                let clicked = call("left_click", serde_json::json!({ "x": 200, "y": 200 }));
                assert_ne!(clicked["isError"], true, "{clicked}");
                assert!(input_held());
                picture(&call("wait", serde_json::json!({ "seconds": 2 })), "holding");
                if let Some((x, _)) = &x11 {
                    let ((first, looking), (second, holding)) = (first.unwrap(), banner().expect("no banner under the hold"));
                    assert!(second != first && holding > looking, "the way out shows under the hold only");
                    x.unmap_window(second).unwrap();
                    x.sync().unwrap();
                    std::thread::sleep(TICK * 2);
                    picture(&call("screenshot", serde_json::json!({})), "again");
                    let (third, _) = banner().expect("a look was answered with the banner hidden");
                    assert_ne!(third, second);
                }
                coding::computer::shutdown();
                std::thread::sleep(TICK * 3);
                assert_eq!(banner(), None, "the banner outlived computer use");
            };
            let driven = cx.background_executor().spawn(async move {
                std::thread::spawn(drive).join().map_err(|panic| {
                    panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(|text| text.to_string())).unwrap_or_default()
                })
            });
            cx.spawn(async move |cx| {
                *outcome.lock().unwrap() = Some(driven.await);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        let ended = result.lock().unwrap().take();
        assert_eq!(ended, Some(Ok(())));
    }
}
