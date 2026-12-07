//! The per-window Shell — a gpui-component `DockArea` (masterplan-v3
//! §3.3 / §3.6 / §3.10).
//!
//! Shell layout (EXP-269 glass): the in-app **titlebar** (34px drag strip
//! with embedded window controls, `crate::app_title_bar`) above everything,
//! the **left column** (the rail, or the settings nav in Settings — EXP-1192:
//! it never folds) left of the dock area, and the dock area filling
//! the rest — all over the page gradient. The dock area's **center** is the
//! [`ScreensPanel`] — ONE main view, full width (EXP-851 retired the
//! sidebar/screens split); UNDER the cutout panel, on the bare ground, sits
//! the **session bar** (`crate::session_bar`, EXP-769 — session + terminal
//! tabs, Chat, `+`). EXP-771 moved it OUT of the card: it is the content
//! column's last child now, the bottom twin of the decoration band the
//! titlebar rides. Because the sidebar lives inside the center (not a left
//! dock), the bar spans the full width right of the rail, running beneath
//! the sidebar. (The old EXP-253 top bar is gone — boards live in the rail.)
//!
//! Every window gets its own `Root → Shell → DockArea`, but they all read
//! the same global `Store` (§3.6 multi-window) — the sidebar's window counter
//! is the Phase-1 proof.
//!
//! Persistence (§3.3): each window persists its `DockAreaState` (sizes, which
//! panels are open) to a per-window JSON file and cold-restores panel identity
//! by name via the `ui::init` panel registry. v1 scope: layout only — no
//! per-panel inner-state round-trip.

use std::{path::PathBuf, time::Duration};

use anyhow::{anyhow, bail, Context as _, Result};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, AppContext as _, ClickEvent,
    Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement, Pixels, Render, SharedString, Size, StyleRefinement, Styled, Task,
    Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    dock::{panel_handle, DockArea, DockAreaState, DockEvent, DockLayout, DockSkin},
    h_flex, v_flex, ActiveTheme as _, Icon, Sizable as _,
};
use sync::{SessionPhase, Store};

use crate::{
    resize_edge::{EdgeAnchor, ResizeDrag, ResizeHost, SidebarPanel},
    debug_board::DebugBoardPanel, icons::ExpIcon, login::LoginView, navigation,
    navigation::Screen,
    screens::ScreensPanel,
    settings::SettingsNavPanel,
    sidebar::RailView,
    slide_swap::{self, SwapAnim},
    update::{self, UpdatePhase, UpdateState},
    window_size::SizeFrame,
};
use crate::icons::registry;

/// Bump when the default layout shape changes so stale persisted layouts are
/// discarded and rebuilt (mirrors the gpui-component dock example's version
/// check; we silently reset instead of prompting).
/// v2: the Phase-2 debug board landed in the center tabs.
/// v3: the Phase-3 screens panel replaced the debug board as the default
///     center (debug board only behind `EXP_DEV_BOARD=1`).
/// v4: the center is a chrome-less `DockItem::panel` (no redundant "Shell"
///     TabPanel title bar) — rebuilt fresh each launch in `install_fixed_chrome`
///     (a persisted panel rehydrates wrapped in a TabPanel, growing the bar
///     back), exactly like the sidebar.
/// v5: the sidebar grew the JetBrains-style tool-window rail — persisted
///     240px left docks would leave a cramped tool window next to the rail.
/// v6: the left dock is GONE — the sidebar moved inside the center panel's
///     resizable split so the bottom terminal dock spans beneath it; a
///     persisted left dock would render a second, dead sidebar.
/// v7: the top bar is GONE (EXP-253) — boards moved into the rail as icon
///     entries and the git bar became the headless trunk-sync engine; the
///     freed header height changes every persisted pane size.
/// v8: the in-app titlebar (EXP-269) reserves 34px above the dock area on
///     every platform — persisted pane sizes shift again.
/// v9: EXP-723's cutout panel — the dock area is inset by a 10px margin on
///     every side (6px under the decoration band) and the terminal dock grew
///     its own 28px header row, so every persisted pane size shifts once more.
/// v10: the bottom terminal dock is GONE (EXP-769) — terminals are center
///     screens and the session bar under the dock area is the Shell's own
///     36px strip; a persisted bottom dock would rehydrate a dead panel.
/// v11: the CENTER SPLIT is gone (EXP-851) — there is one sidebar and one
///     main view, so the dock's center is the screens panel itself and the
///     persisted split size names a pane that no longer exists.
const LAYOUT_VERSION: usize = 11;

const DOCK_AREA_ID: &str = "exp-workspace";

/// EXP-723 cutout: the gap between the working panel and the window edges —
/// the same 10px the web shell uses (`app-shell.ts` `md:m-[10px]`).
pub(crate) const PANEL_MARGIN: f32 = 10.;

/// The panel's TOP gap under the decoration band — 0 since EXP-877: the band
/// is the web's 44px work-tabs band (`app_title_bar::WORK_TABS_BAND_H`) and
/// the panel starts flush under it (`md:mt-0`). Tighter than
/// [`PANEL_MARGIN`] because the band already supplies breathing room above
/// it; the full margin there reads as a hole. Windows without client chrome
/// (the Linux server-decoration fallback) have no band and take
/// [`PANEL_MARGIN`] on all four sides.
const PANEL_MARGIN_TOP: f32 = 0.;

/// EXP-771: the panel's BOTTOM gap once the session bar renders under it.
/// The bar left the card (it used to be the panel's last child, on a
/// hairline) and is a bare band on the ground now, exactly like the
/// decoration band above — so the gap between card and band is the same
/// tighter [`PANEL_MARGIN_TOP`] value, and the band itself ends flush at the
/// window bottom. Only inside eDE now: the standalone IDE draws its tabs on
/// top ([`tab_placement`]) and the card takes the plain [`PANEL_MARGIN`].
const PANEL_MARGIN_BOTTOM_BAR: f32 = 6.;

/// The tab bar's left inset in the top band (the pre-#EXP-1726 titlebar's
/// `BAR_INSET`): the strip starts 8px right of the left column.
const TAB_BAND_INSET: f32 = 8.;

/// Where this process draws the tab bar (`ide-sidebar.json` `placement`):
/// on top in the standalone IDE, at the bottom inside Exponential Desktop.
pub(crate) fn tab_placement() -> uicore_model::ide::IdeTabPlacement {
    uicore_model::ide::ide_tab_placement(crate::local_desktops::available())
}

/// EXP-1163: the content card's gaps to the body row's top and bottom — the
/// card's own `mt`/`mb` plus, above, the decoration band (`client_chrome`;
/// the 44px tab band while the tabs are on top, `tabs_top`) and, below, the
/// bottom tab band (eDE, which clears the CSD resize band by
/// `bottom_resize_inset`). The left column's edge handle is pinned to
/// exactly this span.
fn card_vertical_gaps(client_chrome: bool, tabs_top: bool, bottom_resize_inset: f32) -> (f32, f32) {
    let top = if tabs_top {
        crate::app_title_bar::WORK_TABS_BAND_H + PANEL_MARGIN_TOP
    } else if client_chrome {
        crate::app_title_bar::WINDOW_BAND_H + PANEL_MARGIN_TOP
    } else {
        PANEL_MARGIN
    };
    let bottom = if tabs_top {
        PANEL_MARGIN
    } else {
        PANEL_MARGIN_BOTTOM_BAR + crate::app_title_bar::WORK_TABS_BAND_H + bottom_resize_inset
    };
    (top, bottom)
}

/// EXP-851: who owns the window's leftmost column — the rail (the default)
/// or the settings nav (Settings replaces the rail outright, EXP-456).
/// EXP-1192: nothing else; the lists a detail was opened from and a run's
/// file tree moved INTO the content card (`ScreensPanel`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LeftOccupant {
    Rail,
    Settings,
}

/// EXP-851: the pure occupant rule — Settings, else the rail.
pub(crate) fn left_occupant_for(screen: Option<&Screen>) -> LeftOccupant {
    if matches!(screen, Some(Screen::Settings)) {
        LeftOccupant::Settings
    } else {
        LeftOccupant::Rail
    }
}

/// EXP-456/EXP-851: which occupant this window's left column shows.
pub(crate) fn window_left_occupant(window: &Window, cx: &App) -> LeftOccupant {
    let screen = crate::navigation::nav_for_window_id(window.window_handle().window_id(), cx)
        .and_then(|nav| crate::navigation::resolved_screen(&nav, cx));
    left_occupant_for(screen.as_ref())
}

impl LeftOccupant {
    /// EXP-1156: the panel whose remembered width this occupant renders at —
    /// the rail's is the FIXED `main` panel's.
    pub(crate) const fn panel(self) -> SidebarPanel {
        match self {
            LeftOccupant::Rail => SidebarPanel::Main,
            LeftOccupant::Settings => SidebarPanel::Settings,
        }
    }
}

/// EXP-1156: the window width the left column's clamp is measured against —
/// the viewport less the Linux CSD frame (shadow + border are not content).
pub(crate) fn window_extent(window: &Window) -> f32 {
    f32::from(window.viewport_size().width - crate::window_frame::frame_horizontal_chrome(window))
}

/// EXP-870: the left column's width for `occupant` — its panel's width.
/// EXP-1156: a dragged width, clamped into `extent` (the window width,
/// [`window_extent`]) at read time.
pub(crate) fn left_column_width_for(occupant: LeftOccupant, extent: f32) -> f32 {
    crate::resize_edge::panel_width(occupant.panel(), extent)
}

/// EXP-456: duration of the left-column occupant swap. The shared `standard`
/// motion token — every client's default duration — rather than the 200ms it
/// was hand-set to when this was the app's only animation.
const LEFT_COL_ANIM_DURATION: Duration = theme::motion::STANDARD;

/// Debounce for persisting layout changes (`DockEvent::LayoutChanged` fires on
/// every drag tick).
const SAVE_DEBOUNCE: Duration = Duration::from_secs(2);

pub struct Shell {
    dock_area: Entity<DockArea>,
    /// EXP-769: the bottom session bar — the strip of terminal tabs
    /// (EXP-870: runs are top tabs). EXP-771: the CONTENT COLUMN's last
    /// child, under the cutout panel on the bare ground (no fill, no
    /// hairline), sharing the panel's horizontal margins. It owns this
    /// window's `TerminalManager`; a terminal's content renders in the
    /// center as `Screen::Terminal`.
    session_bar: Entity<crate::session_bar::SessionBar>,
    /// #EXP-1726: the tab bar: work tabs and terminals, one strip (top in the IDE, bottom in eDE).
    /// #EDE-237: none in eDE mode (every page is a window).
    #[allow(dead_code)]
    tab_bar: Option<Entity<crate::shell_regions::TabBarRegion>>,
    /// #EXP-1725: the left column's fixed header, the shared document's.
    header: Entity<crate::shell_regions::HeaderRegion>,
    /// #EXP-1837: THE Assistant FAB bottom-right of the content card.
    assistant_fab: Entity<crate::assistant_fab::AssistantFab>,
    /// The JetBrains-style tool-window rail — rendered LEFT of the dock area
    /// (so the session bar spans everything right of it).
    /// #EDE-237: none in eDE mode (the desktop is the navigation).
    #[allow(dead_code)]
    rail: Option<Entity<RailView>>,
    /// #LOGS-4: the cached regions around the rail, the tab band and the
    /// dock, and the layer that paints their animated glyphs: a working
    /// mark's frame repaints the mark, not the region around it.
    rail_region: Entity<eui_gpui::controls::GlyphRegion>,
    band_region: Entity<eui_gpui::controls::GlyphRegion>,
    dock_region: Entity<eui_gpui::controls::GlyphRegion>,
    glyph_layer: Entity<eui_gpui::controls::GlyphLayer>,
    /// EXP-456: the settings navigation — it takes the RAIL's slot (the
    /// window's leftmost column) while `Screen::Settings` is up, sliding in
    /// as the rail slides out; the settings detail fills everything right of
    /// it.
    settings_nav: Entity<SettingsNavPanel>,
    /// #EXP-2549: THE Settings dialog over the window (built on first open).
    settings_dialog: Option<Entity<crate::settings::dialog::SettingsDialog>>,
    /// EXP-456/EXP-851: the left column's occupant-swap transition state.
    left_anim: SwapAnim<LeftOccupant>,
    _left_anim_task: Option<Task<()>>,
    /// EXP-1156: the left column's live edge drag (the settings nav's — the
    /// rail has no handle), `None` at rest. The Shell
    /// hosts it because the column, its handle and the capture are all
    /// rendered here ([`crate::resize_edge`]).
    resize_drag: Option<ResizeDrag>,
    /// EXP-863: the left column's titlebar strip is the SHELL's now (the
    /// fixed header rides it), so its window-drag latch (the vendored
    /// `TitleBar` `should_move` pattern) lives here, not on the occupants.
    left_strip_should_move: bool,
    /// The functional Phase-2 login surface — rendered INSTEAD of the dock
    /// whenever the session machine is not `Synced` (§5: a dead token routes
    /// to login, never an empty board).
    login: Entity<LoginView>,
    /// The EXP-367 first-run wizard — rendered INSTEAD of the dock while a
    /// step applies (team → board → tools). Long-lived like `login`; inert
    /// whenever `is_active` says no.
    onboarding: Entity<crate::onboarding::OnboardingView>,
    /// Which per-window layout slot this window persists to (window 0 = the
    /// main window; further windows get the next ordinal at open time).
    ordinal: usize,
    last_saved: Option<DockAreaState>,
    _save_task: Option<Task<()>>,
    /// EXP-210: the MAIN window's last observed size, pending persist —
    /// debounced to disk on resize, flushed on quit; the next launch opens
    /// at it (`window_size::load_last_size`). Always `None` on ordinal > 0.
    pending_window_size: Option<Size<Pixels>>,
    _size_save_task: Option<Task<()>>,
    /// EXP-263: this window's min-size clamp budget (see
    /// [`crate::window_size::MinSizeClamp`]).
    min_size_clamp: crate::window_size::MinSizeClamp,
    /// EXP-276/EXP-278: the launch ↔ persist round trip for the main
    /// window's size (see [`crate::window_size::WindowSizeTracker`]). Only
    /// ordinal 0 observes bounds, so it is inert on further windows.
    size_tracker: crate::window_size::WindowSizeTracker,
}

/// The OS app icon (`nav_badges::app_icon_badge`): Needs you's total of the
/// signed-in account (the desktop syncs one at a time), none = cleared.
/// #PERF-20: a store write's icon refresh, coalesced and run after the
/// frame: inside the write's `sync.apply` it folded Needs you for every
/// member team on each sessions, PRs, agents or devices delta (the rail's
/// own derive then finds the fold memoised).
#[derive(Default)]
struct AppIconPending(bool);

impl gpui::Global for AppIconPending {}

const APP_ICON_SETTLE: Duration = Duration::from_millis(750);

fn schedule_app_icon(cx: &mut App) {
    if std::mem::replace(&mut cx.default_global::<AppIconPending>().0, true) {
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(APP_ICON_SETTLE).await;
        cx.update(|cx| {
            cx.global_mut::<AppIconPending>().0 = false;
            refresh_app_icon(cx);
        });
    })
    .detach();
}

fn refresh_app_icon(cx: &mut App) {
    let _span = tracing::trace_span!("app_icon.refresh").entered();
    let account = crate::queries::active_account(cx).map(|_| crate::needs_you::counts(cx).total as i64);
    crate::app_badge::set(domain::nav_badges::app_icon_badge(account));
}

impl Shell {
    pub fn new(ordinal: usize, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        // The bare area draws its panels and no chrome (the chrome-less
        // center, EXP-851); only the `EXP_DEV_BOARD=1` tabs wear the skin.
        let dock_area = cx.new(|cx| {
            let area = DockArea::new(DOCK_AREA_ID, Some(LAYOUT_VERSION), window, cx);
            if dev_board_enabled() {
                area.with_renderer(DockSkin::new(cx))
            } else {
                area
            }
        });
        let login = cx.new(|cx| LoginView::new(window, cx));
        // EXP-367: the first-run wizard drives the Synced-arm switch below;
        // its own observers (collections, coding hub) notify it, we just
        // re-render when it does.
        let onboarding = cx.new(|cx| crate::onboarding::OnboardingView::new(window, cx));
        cx.observe(&onboarding, |_, _, cx| cx.notify()).detach();

        // Per-window navigation state (§4.2): create it before any panel so
        // every `nav_for_window` lookup (sidebar, screens, cold-restored
        // panels) resolves to the same entity; the registry entry dies with
        // the window (release hook below).
        let nav = navigation::nav_for_window(window, cx);
        // EXP-456: the left column swaps on the active screen (rail ⇄
        // settings nav) — the Shell must re-render when navigation moves.
        cx.observe(&nav, |_, _, cx| cx.notify()).detach();
        let window_id = window.window_handle().window_id();

        // ---- Shared-store window accounting (§3.10 multi-window gate) ------
        // Also drives the login-vs-board switch: re-render on session-phase
        // changes.
        let shared = Store::global(cx).state();
        cx.observe(&shared, |_, _, cx| cx.notify()).detach();
        // A sign-out clears the app icon.
        cx.observe(&shared, |_, _, cx| refresh_app_icon(cx)).detach();

        // The OS app icon = Needs you: all it reads.
        let collections = Store::global(cx).collections().clone();
        cx.observe(&collections.sessions, |_, _, cx| schedule_app_icon(cx)).detach();
        cx.observe(&collections.pull_requests, |_, _, cx| schedule_app_icon(cx)).detach();
        cx.observe(&collections.agents, |_, _, cx| schedule_app_icon(cx)).detach();
        cx.observe(&collections.teams, |_, _, cx| schedule_app_icon(cx)).detach();
        cx.observe(&collections.devices, |_, _, cx| schedule_app_icon(cx)).detach();
        // #EXP-1950: installs waiting for approval count in Needs you.
        cx.observe_global::<crate::install_approval::InstallTrustTick>(|_, cx| refresh_app_icon(cx)).detach();
        // Stuck PRs age with the clock.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(60)).await;
            if this.update(cx, |_: &mut Self, cx| refresh_app_icon(cx)).is_err() {
                break;
            }
        })
        .detach();
        // EXP-1326: the dock area (every screen) renders as a CACHED view
        // (see `render`), reused until it or a view inside it is notified.
        // A screen that reads a collection without observing it would go
        // stale behind that cache, so every synced change notifies the dock
        // area outright — the whole-window re-render such a screen relied
        // on until now, confined to the dock.
        for subscription in collections.observe_all_with(cx, |this: &mut Self, cx| {
            this.dock_area.update(cx, |_, cx| cx.notify());
        }) {
            subscription.detach();
        }
        refresh_app_icon(cx);

        // Re-render when the launch-time update check flips the "update
        // available" flag (§11.2) so the dismissible banner appears without a
        // navigation.
        let update_state = UpdateState::global(cx);
        cx.observe(&update_state, |_, _, cx| cx.notify()).detach();

        shared.update(cx, |state, cx| {
            state.windows_open += 1;
            cx.notify();
        });
        cx.on_release({
            let shared = shared.clone();
            move |_, cx| {
                navigation::remove_window(window_id, cx);
                crate::ede_windows::unregister(window_id, cx);
                crate::repo_resolver::remove_window(window_id, cx);
                crate::sidebar::remove_window(window_id, cx);
                crate::screens::remove_window(window_id, cx);
                crate::session_bar::remove_window(window_id, cx);
                shared.update(cx, |state, cx| {
                    state.windows_open = state.windows_open.saturating_sub(1);
                    cx.notify();
                });
                // EXP-65: close this window's undocked terminal windows (their
                // manager died with the session bar), and ALL undocked windows
                // once no shell window remains — nothing left to reattach
                // to, and non-macOS is about to quit.
                crate::undock::on_shell_released(window_id, cx);
                // EXP-287: same for the dialogs this window opened. A dialog
                // is an independent `WindowKind::Normal` window now — its own
                // taskbar button, no auto-dismissal — so nothing else would
                // take it down, and an orphan would linger pointing at a dead
                // opener (its `close_then` result path included).
                crate::native_dialog::on_opener_released(window_id, cx);
                // Non-macOS: the app quits when the last window closes.
                // macOS keeps running (standard platform behavior; the dock
                // icon / File ▸ New Window reopens a shell). NEW-68: while
                // the voice tray is up it keeps running too, so the speech
                // worker stays resident (the tray's Quit is the way out).
                // #EDE-64: so does the eDE session's device.
                #[cfg(not(target_os = "macos"))]
                if shared.read(cx).windows_open == 0 && !etalk_gpui::voice_tray::keeps_running(cx) && !crate::window_hooks::resident_device(cx) {
                    crate::quit_reason::quit("the last window closed", cx);
                }
            }
        })
        .detach();

        // ---- Layout: restore or build the default -------------------------
        if let Err(err) = Self::load_layout(&dock_area, ordinal, window, cx) {
            // First run / stale version / unreadable file → default layout.
            log_layout(&format!("window {ordinal}: building default layout ({err:#})"));
            Self::reset_default_layout(&dock_area, window, cx);
        }
        Self::install_fixed_chrome(&dock_area, window, cx);
        // #EDE-237: eDE mode: a page window, landing on what it was opened for.
        crate::ede_windows::register(window, cx);

        // ---- Persistence wiring (§3.3) -------------------------------------
        cx.subscribe_in(&dock_area, window, |this, dock_area, event: &DockEvent, window, cx| {
            if let DockEvent::LayoutChanged = event {
                this.queue_save_layout(dock_area.clone(), window, cx);
            }
        })
        .detach();

        cx.on_app_quit({
            let dock_area = dock_area.clone();
            move |this: &mut Self, cx| {
                // #EDE-237: quitting keeps eDE mode's windows for the next start.
                crate::ede_windows::quitting(cx);
                let state = dock_area.read(cx).dump(cx);
                // EXP-210: flush a resize the debounce hasn't landed yet.
                let pending_size = this.pending_window_size.take();
                cx.background_executor().spawn(async move {
                    if let Err(err) = save_layout_state(ordinal, &state) {
                        log_layout(&format!("window {ordinal}: save on quit failed ({err:#})"));
                    }
                    if let Some(last) = pending_size {
                        if let Err(err) = crate::window_size::save_last_size(last) {
                            log_layout(&format!("window size save on quit failed ({err:#})"));
                        }
                    }
                })
            }
        })
        .detach();
        // #FEED-219: composer drafts not written yet go out on quit.
        cx.on_app_quit(|_: &mut Self, cx| crate::composer_drafts::on_quit(cx)).detach();

        // ---- EXP-263: enforce the minimum window size ourselves ------------
        // macOS enforces `window_min_size` natively; on Linux the option is
        // only a hint the WM/compositor may ignore, so every shell window
        // clamps itself back to the floor (no-op where the OS enforces it).
        // A WM that refuses the request (tiling WMs answer with a synthetic
        // ConfigureNotify at the unchanged size) wins after a few tries
        // instead of spinning this observer at frame rate.
        cx.observe_window_bounds(window, |this, window, cx| {
            crate::window_size::enforce_min_size(&mut this.min_size_clamp, window, cx);
        })
        .detach();

        // ---- EXP-210: remember the MAIN window's last used size ------------
        // `load_last_size` feeds the next launch's `open_shell_window`. Local
        // file only — never synced.
        //
        // EXP-292: what survives a maximized session is the last WINDOWED
        // frame, because the tracker ignores every frame observed while
        // maximized/fullscreen. `window_bounds()` is NOT the restore size
        // there (this comment used to claim it was): X11 reports the current
        // maximized surface, and Wayland the pre-maximize OUTER bounds while
        // `window_paddings` reads zero (maximizing tiles every edge).
        //
        // EXP-269/EXP-276/EXP-278: what we persist is the VISIBLE frame size
        // (the outer surface minus the Linux CSD shadow), but the two Linux
        // backends disagree about what the number we hand back to
        // `WindowOptions.window_bounds` means — Wayland's compositor echo
        // re-adds the inset, X11's `ConfigureNotify` does not. So the decision
        // lives in `WindowSizeTracker`, which suppresses launch echoes under
        // EITHER convention and asks for one compensating resize when the
        // window opened 24px short. See its docs for the full mechanism.
        if ordinal == 0 {
            cx.observe_window_bounds(window, |this, window, cx| {
                let outer = window.window_bounds().get_bounds().size;
                let edges = gpui_component::window_paddings(window);
                let pad = Size {
                    width: edges.left + edges.right,
                    height: edges.top + edges.bottom,
                };
                let wm_sized = window.is_fullscreen() || window.is_maximized();
                match this.size_tracker.observe(outer, pad, wm_sized) {
                    SizeFrame::Ignore => {}
                    SizeFrame::Persist(last) => {
                        if this.pending_window_size != Some(last) {
                            this.pending_window_size = Some(last);
                            this.queue_save_window_size(cx);
                        }
                    }
                    SizeFrame::ResizeTo(target) => {
                        // Deferred for the same reason as `enforce_min_size`:
                        // resizing from inside a bounds observer re-enters the
                        // platform resize path mid-dispatch.
                        window.defer(cx, move |window, _cx| window.resize(target));
                    }
                }
            })
            .detach();
        }

        // EXP-533: bringing a window forward is exactly when stale data is
        // most visible — a lid closed for hours leaves every shape thread
        // parked on a dead connection. One debounced restart, only when the
        // last successful poll is genuinely old (`Store::kick_if_stale`);
        // mirrors the trunk-sync engine's own activation trigger.
        cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                let store = Store::global(cx).clone();
                store.kick_if_stale(cx);
            } else {
                // #NEW-54 (#1244 review): a push-to-talk key held only while
                // this window is focused is released with the focus.
                etalk_gpui::push_to_talk::on_window_deactivated(cx);
            }
        })
        .detach();

        // The rail lives OUTSIDE the dock area. Built after the fixed chrome
        // so the dock already exists.
        // #EDE-237: eDE mode builds neither: a window there holds one page
        // and shows no rail and no tab strip.
        let component = crate::ede_component::is_component();
        let rail = (!component).then(|| cx.new(|cx| RailView::new(window, cx)));
        let tab_bar = (!component).then(|| crate::shell_regions::TabBarRegion::new(window, cx));
        let header = {
            let nav = navigation::nav_for_window(window, cx);
            crate::shell_regions::HeaderRegion::new(nav, window, cx)
        };
        let assistant_fab = {
            let nav = navigation::nav_for_window(window, cx);
            cx.new(|cx| crate::assistant_fab::AssistantFab::new(nav, cx))
        };
        // EXP-769: the session bar (and with it this window's terminal
        // manager). After the nav registry entry above — a tab opening
        // navigates through it — and before the first frame, so the coding
        // flow's `window_terminal_manager` resolves from the start.
        let session_bar = cx.new(|cx| crate::session_bar::SessionBar::new(window, cx));
        cx.observe(&session_bar, |_, _, cx| cx.notify()).detach();
        // EXP-456: the settings nav shares the rail's slot (see the struct
        // docs); building it here keeps its subscriptions alive across
        // settings round-trips.
        let settings_nav = cx.new(|cx| SettingsNavPanel::new(window, cx));

        // EXP-456: seed the swap state from the CURRENT screen so a window
        // that opens straight into settings (EXP_DEV_SCREEN=settings) shows
        // no spurious entry animation.
        let left_anim = SwapAnim::new(window_left_occupant(window, cx));
        let region = |views: Vec<gpui::AnyView>, cx: &mut gpui::Context<Self>| cx.new(|_| eui_gpui::controls::GlyphRegion::new(views));
        let rail_region = region(rail.iter().map(|rail| rail.clone().into()).collect(), cx);
        let band_region = region(tab_bar.iter().map(|tab_bar| tab_bar.clone().into()).chain([session_bar.clone().into()]).collect(), cx);
        let dock_region = region(vec![dock_area.clone().into()], cx);
        let glyph_layer = cx.new(|_| eui_gpui::controls::GlyphLayer);

        Self {
            rail_region,
            band_region,
            dock_region,
            glyph_layer,
            dock_area,
            session_bar,
            tab_bar,
            header,
            assistant_fab,
            rail,
            settings_nav,
            settings_dialog: None,
            left_anim,
            _left_anim_task: None,
            resize_drag: None,
            left_strip_should_move: false,
            login,
            onboarding,
            ordinal,
            last_saved: None,
            _save_task: None,
            pending_window_size: None,
            _size_save_task: None,
            min_size_clamp: Default::default(),
            size_tracker: crate::window_size::WindowSizeTracker::new(
                crate::window_size::launch_size(),
            ),
        }
    }

    /// EXP-456: reconcile the left column's swap state with the active
    /// screen. Called at the top of every render — retargets the transition
    /// when settings open/close and schedules the settle timer that unmounts
    /// the outgoing child (the upstream `gpui_component::sidebar` recipe).
    fn sync_left_column(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let occupant = window_left_occupant(window, cx);
        if let Some(epoch) = self.left_anim.retarget(occupant) {
            // EXP-1156: the edge being dragged belongs to the occupant that
            // is leaving — the swap's widths must not move under it.
            self.resize_drag = None;
            // Settle after the transition: unmount the outgoing child so its
            // controls leave the hit-test/tab order. Dropping a superseded
            // task cancels its timer; the epoch guards against a stale one
            // that already fired.
            self._left_anim_task = Some(cx.spawn_in(window, async move |this, window| {
                window
                    .background_executor()
                    .timer(LEFT_COL_ANIM_DURATION)
                    .await;
                _ = this.update_in(window, move |this, _window, cx| {
                    if this.left_anim.finish(epoch) {
                        cx.notify();
                    }
                });
            }));
        }
    }

    /// EXP-456: the window's leftmost column — the rail, the settings nav,
    /// or (mid-swap) both riding a sliding strip inside a width-morphing
    /// clip.
    ///
    /// EXP-863: the column's TOP is fixed. The macOS titlebar strip
    /// (`left_column_top_strip`, or the 8px inset where the traffic lights
    /// do not land), the header row (team switcher · Search · New issue,
    /// `sidebar::render_left_column_header`) and the rule under it render
    /// ONCE here, and only the pane beneath them swaps: the rail and the
    /// settings nav both start at their first own row. The occupants used to
    /// render their own copies of the strip, and the rail its header, so
    /// opening Settings slid the switcher off-screen with the rows.
    ///
    /// EXP-767: the column paints NOTHING — no ramp of its own, no wash, no
    /// edge. The Shell ROOT paints the one window ground (`Shell::render`)
    /// and the sidebar sits on it implicitly, exactly like the web's. This
    /// is what removed the seam: EXP-303 gave this column its own
    /// `sidebar_background_gradient` at a glassier alpha than the content
    /// column's, and once EXP-723 floated the content as a cutout card the
    /// two ramps met in a hard vertical edge with the rail a different,
    /// glassier grey. The window's frame corners are the root's too now.
    ///
    /// EXP-723: the children add nothing either. The rail dropped its
    /// `FILL_SECTION` wash so the brightness step belongs to the cutout panel
    /// on the content side; a wash here would make the sidebar read brighter
    /// than the panel and undo the cutout.
    fn render_left_column(
        &self,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        // EXP-285/EXP-862: the column spans the full window height, flush at
        // y=0 — its top 34px are the decoration band the macOS traffic lights
        // float over, a drag/zoom region. EXP-760: where that strip is not
        // rendered (no lights to hold room for) the header takes the same 8px
        // inset the column's bottom has instead.
        let top_strip = crate::app_title_bar::left_column_top_strip(
            "left-column-titlebar-strip",
            |this: &mut Self| &mut this.left_strip_should_move,
            window,
            cx,
        );
        let nav = navigation::nav_for_window(window, cx);
        self.header.update(cx, |header, cx| header.refresh(&nav, cx));
        let header = self.header.clone();

        // EXP-1192: under the fixed header the column is ONE slot — the rail
        // or the settings nav. Rail ⇄ Settings slides a [rail | settings]
        // strip FORWARD into Settings and back out of it while the column's
        // width morphs between the two on the same curve.
        let anim = self.left_anim;
        let easing = theme::motion::standard;
        let transition = || {
            gpui_component::animation::EffectTransition::new(theme::motion::movement(LEFT_COL_ANIM_DURATION))
                .ease(easing())
        };
        // EXP-1156: every width is the occupant's remembered drag width,
        // clamped against this window — read per frame, so a shrunk window
        // narrows the column without touching the prefs.
        let extent = window_extent(window);
        let width = |occupant: LeftOccupant| left_column_width_for(occupant, extent);
        let pane = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden();
        let pane = if anim.swapping && anim.from != anim.to {
            let forward = anim.to == LeftOccupant::Settings;
            let (rail_w, settings_w) = (
                width(LeftOccupant::Rail),
                width(LeftOccupant::Settings),
            );
            let (from_x, to_x) = if forward { (0., -rail_w) } else { (-rail_w, 0.) };
            let strip = h_flex()
                .absolute()
                .top_0()
                .bottom_0()
                .w(px(rail_w + settings_w))
                .child(self.left_child(LeftOccupant::Rail, rail_w))
                .child(self.left_child(LeftOccupant::Settings, settings_w));
            pane.child(
                transition()
                    .slide_x(px(from_x), px(to_x))
                    .apply(strip, slide_swap::anim_id("shell-leftcol-slide", anim.epoch)),
            )
        } else {
            pane.child(self.left_child(anim.to, width(anim.to)))
        };

        let column = v_flex()
            .h_full()
            .flex_shrink_0()
            .overflow_hidden()
            .text_color(cx.theme().sidebar_foreground)
            .when(top_strip.is_none(), |column| column.pt_2())
            .children(top_strip)
            // The header wears the rail's horizontal inset (the occupants
            // keep their own), and the rail's rule under it (the settings
            // nav's back row sits right beneath the line).
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px_2()
                    .gap_1()
                    .child(header)
                    .child(crate::sidebar::left_column_divider(cx)),
            )
            .child(pane);
        let (from_w, to_w) = (width(anim.from), width(anim.to));
        if anim.swapping && from_w != to_w {
            transition()
                .width(px(from_w), px(to_w))
                .apply(column, slide_swap::anim_id("shell-leftcol-width", anim.epoch))
                .into_any_element()
        } else {
            column.w(px(to_w)).into_any_element()
        }
    }

    /// The tab bar's band content, top or bottom. #LOGS-4: a cached region,
    /// like the rail and the dock.
    fn render_tab_band(&self) -> impl IntoElement {
        eui_gpui::controls::glyph_scope(
            "tabs",
            self.band_region
                .clone()
                .cached(StyleRefinement::default().size_full()),
        )
    }

    /// EXP-1156: the left column's edge handle, an overlay the Shell's body
    /// row positions (the card clips, so it cannot carry the strip itself).
    /// It drives the occupant's panel — the settings nav's (the rail is
    /// fixed and has none). Not mounted mid-swap — the widths
    /// are animating then, and a press would start from a width that is
    /// about to change.
    ///
    /// EXP-1163: the edge you grab IS the content card's left border — the
    /// strip centred on it ([`EdgeAnchor::Card`]: 4px over the
    /// `PANEL_MARGIN` gap, 4px over the card) and exactly as tall as the
    /// card, its hover hairline on the border clear of the rounded corners.
    /// The 10px gap keeps it off the sidebar's slim scrollbar (EXP-1095).
    fn render_left_edge_handle(
        &self,
        client_chrome: bool,
        tabs_top: bool,
        window: &Window,
        cx: &gpui::Context<Self>,
    ) -> Option<AnyElement> {
        if self.left_anim.swapping || self.rail_hidden() {
            return None;
        }
        let occupant = self.left_anim.to;
        if !occupant.panel().resizable() {
            return None;
        }
        let extent = window_extent(window);
        let card_left = left_column_width_for(occupant, extent) + PANEL_MARGIN;
        let (top, bottom) = card_vertical_gaps(
            client_chrome,
            tabs_top,
            f32::from(crate::window_frame::frame_bottom_resize_inset(window)),
        );
        let active = self
            .resize_drag
            .is_some_and(|drag| drag.panel == occupant.panel());
        let anchor = EdgeAnchor::Card;
        Some(
            crate::resize_edge::handle(occupant.panel(), anchor, extent, active, cx)
                .left(px(anchor.strip_left(card_left)))
                .top(px(top))
                .bottom(px(bottom))
                .into_any_element(),
        )
    }

    /// #EDE-227: eDE's component shows no rail.
    fn rail_hidden(&self) -> bool {
        crate::ede_component::is_component() && matches!(self.left_anim.to, LeftOccupant::Rail)
    }

    /// One occupant of the left column, in a sized wrapper (load-bearing for
    /// entity children — the dock wrapper's flex-child rule). EXP-1156: at
    /// ITS width.
    fn left_child(&self, occupant: LeftOccupant, width: f32) -> AnyElement {
        let child: AnyElement = match occupant {
            LeftOccupant::Rail => eui_gpui::controls::glyph_scope(
                "rail",
                self.rail_region.clone().cached(StyleRefinement::default().size_full()),
            )
            .into_any_element(),
            LeftOccupant::Settings => self.settings_nav.clone().into_any_element(),
        };
        div()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .child(child)
            .into_any_element()
    }

    /// Restore a persisted `DockAreaState` for this window slot.
    fn load_layout(
        dock_area: &Entity<DockArea>,
        ordinal: usize,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> Result<()> {
        let path = layout_file(ordinal).ok_or_else(|| anyhow!("no data dir"))?;
        let json = std::fs::read_to_string(&path)
            .with_context(|| format!("read {}", path.display()))?;
        let state: DockAreaState = serde_json::from_str(&json).context("parse layout state")?;
        if state.version != Some(LAYOUT_VERSION) {
            bail!("layout version changed");
        }
        dock_area.update(cx, |dock_area, cx| dock_area.load(state, window, cx))
    }

    /// The default layout marker. The center + docks are (re)built fresh in
    /// [`Self::install_fixed_chrome`] on BOTH the fresh and restore paths, so
    /// this only needs to stamp the version onto a first-run dock (§4.2 — the
    /// screens panel is the center, swapped on the per-window navigation).
    fn reset_default_layout(
        dock_area: &Entity<DockArea>,
        _window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        dock_area.update(cx, |dock_area, cx| {
            dock_area.set_version(Some(LAYOUT_VERSION), cx);
        });
    }

    /// (Re)install the fixed chrome on BOTH the restore and default paths:
    ///
    /// - The **center** is always rebuilt fresh as a chrome-less
    ///   lone [`ScreensPanel`] (EXP-851: the ONE main view) in a bare dock
    ///   area — a skinned tab group would grow the redundant
    ///   "Shell" `TabPanel` title bar (+ zoom control), and a persisted
    ///   panel rehydrates wrapped in a `TabPanel` all the same, so we never
    ///   restore the center from disk. `EXP_DEV_BOARD=1` keeps a tab strip so
    ///   the second (debug-board) tab stays reachable.
    /// - There is deliberately **no left dock** (v6): the sidebar is the
    ///   Shell's own left column so the session bar spans beneath it.
    /// - There is **no bottom dock** either (v10, EXP-769): terminals are
    ///   center screens, and the session bar is the Shell's own strip under
    ///   the dock area — nothing terminal-shaped is persisted (EXP-301).
    fn install_fixed_chrome(
        dock_area: &Entity<DockArea>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        // Fresh chrome-less center (see the doc note): a lone panel renders
        // raw (no title bar); the dev-board escape hatch keeps tabs.
        // EXP-851: the SCREENS panel is the center outright — there is no
        // split left to wrap it in.
        let center_panel = panel_handle(cx.new(|cx| ScreensPanel::new(window, cx)));
        let mut center = DockLayout::tabs().panel_view(center_panel, cx);
        if dev_board_enabled() {
            let debug = panel_handle(cx.new(|cx| DebugBoardPanel::new(window, cx)));
            center = center.panel_view(debug, cx);
        }

        dock_area.update(cx, |dock_area, cx| {
            dock_area.set_center(center, window, cx);
        });
    }

    /// Debounced persist on `DockEvent::LayoutChanged` (which fires per drag
    /// tick — mirror of the sanctioned dock-example pattern).
    fn queue_save_layout(
        &mut self,
        dock_area: Entity<DockArea>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let ordinal = self.ordinal;
        self._save_task = Some(cx.spawn_in(window, async move |this, window| {
            window
                .background_executor()
                .timer(SAVE_DEBOUNCE)
                .await;

            _ = this.update_in(window, move |this, _, cx| {
                let state = dock_area.read(cx).dump(cx);
                if this.last_saved.as_ref() == Some(&state) {
                    return;
                }
                match save_layout_state(ordinal, &state) {
                    Ok(()) => this.last_saved = Some(state),
                    Err(err) => {
                        log_layout(&format!("window {ordinal}: save failed ({err:#})"))
                    }
                }
            });
        }));
    }

    /// EXP-210: debounced persist of the main window's last used size
    /// (`observe_window_bounds` fires per resize tick — same rationale as
    /// [`Self::queue_save_layout`]). `take()` so the quit-flush only writes
    /// what the debounce hasn't.
    fn queue_save_window_size(&mut self, cx: &mut gpui::Context<Self>) {
        self._size_save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DEBOUNCE).await;
            _ = this.update(cx, |this, _| {
                if let Some(last) = this.pending_window_size.take() {
                    if let Err(err) = crate::window_size::save_last_size(last) {
                        log_layout(&format!("window size save failed ({err:#})"));
                    }
                }
            });
        }));
    }
}

impl ResizeHost for Shell {
    fn resize_drag(&mut self) -> &mut Option<ResizeDrag> {
        &mut self.resize_drag
    }
}

impl Render for Shell {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "Shell").entered();
        // §3.9 gotcha: never mount a zero-size surface — guard layout during
        // rapid resize; skip the tree entirely when the viewport is degenerate.
        let viewport = window.viewport_size();
        if viewport.width < px(1.) || viewport.height < px(1.) {
            return div().into_any_element();
        }
        // #EDE-237: eDE mode: the window's title and what it is, to the shell.
        crate::ede_windows::publish(window, cx);
        // EXP-1128: release the atlas tiles of strip-decoded pictures whose
        // per-issue cache dropped since the last frame (needs a window).
        crate::tall_image::release_dropped_strips(window);

        // EXP-104: the server 426'd this build — nothing is usable until it
        // updates. This wins over the session switch (login OR board): the
        // whole window becomes the blocking "Update required" surface.
        let client_chrome = crate::app_title_bar::client_chrome(window);
        let tabs_top = tab_placement().placement == uicore_model::ide::IdeEdge::Top;
        // #EDE-237: eDE mode has no tab strip: every page is a window.
        let tab_band = !crate::ede_component::is_component();
        let blocked = UpdateState::global_ref(cx).is_some_and(|m| m.read(cx).is_blocked());
        if blocked {
            // EXP-1557: the in-window dialogs, above the content.
        let native_dialog_layer = crate::native_dialog::render_layer(window, cx);
        let toast_layer = crate::toast::render_layer(window, cx);
            // The titlebar renders here too — without it this window would be
            // undraggable/unclosable on Windows/Linux (no native chrome) —
            // but as the CHROME-ONLY strip (EXP-364): the tab row belongs to
            // the dock, which this surface replaces, so tabs over it pointed
            // at screens nothing here can reach.
            return crate::window_frame::window_frame()
                .child(
                    // EXP-269 corners: see `window_frame::frame_radii` — the
                    // page gradient paints to the window edge, so it carries
                    // the frame's radii itself (a rectangular content mask
                    // cannot clip it).
                    crate::window_frame::round_to_frame(div(), window)
                        .size_full()
                        .bg(theme::background_gradient())
                        .text_color(cx.theme().foreground)
                        .child(
                            v_flex()
                                .size_full()
                                .when(client_chrome, |body| {
                                    body.child(crate::app_title_bar::chrome_only_title_bar())
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_h_0()
                                        .child(self.render_update_required(cx)),
                                ),
                        )
                        // EXP-837: the disarm belongs to THIS root too — the
                        // update-required surface is a window a reader can
                        // select text in and drag by its decoration.
                        .child(crate::text_selection_guard::selection_guard())
                        .children(native_dialog_layer)
                        .child(toast_layer),
                )
                .into_any_element();
        }

        // The §5 session switch: anything but `Synced` renders the login
        // surface — including `AuthExpired`, the dead-token
        // routing (login screen, never an empty board).
        let session = Store::global(cx).session(cx);
        // EXP-456: keep the left column's rail ⇄ settings-nav swap in step
        // with the active screen (no-op outside the Synced arm, where no
        // left column renders).
        self.sync_left_column(window, cx);
        // Synced shell = rail + dock area, no header (EXP-253 removed the top
        // bar) — the session bar spans the full width right of the rail
        // (beneath the sidebar, which lives inside the center split).
        // EXP-285: the rail spans the FULL window height — through the
        // titlebar strip (Cursor look); titlebar + update banner + dock stack
        // in the column to its right. The login/update surfaces keep the
        // titlebar-first layout (no rail there).
        // #EXP-1837: the Assistant FAB rides the Synced shell's card; the
        // bottom-right toasts rise above it while it shows.
        let fab_shows = matches!(session, SessionPhase::Synced { .. })
            && !self.onboarding.read(cx).is_active(cx)
            && self.assistant_fab.read(cx).shows(cx);
        // #EXP-1876: and above its speech bubble while that shows.
        let toast_lift = if fab_shows { self.assistant_fab.read(cx).toast_lift() } else { 0. };
        if !fab_shows {
            crate::assistant_fab::clear_corner(window, cx);
        }
        crate::toast::layer_for_window(window, cx).update(cx, |layer, cx| layer.set_lift(toast_lift, cx));
        let body: gpui::AnyElement = match session {
            // EXP-367: signed in but a first-run wizard step applies — the
            // wizard takes the whole window (login-surface layout, NO rail:
            // the rail drives trunk-sync, so no clone is attempted until the
            // toolchain step is past).
            SessionPhase::Synced { .. } if self.onboarding.read(cx).is_active(cx) => {
                crate::window_frame::round_to_frame(v_flex(), window)
                    .size_full()
                    // EXP-364: chrome only — the wizard replaces the dock, so
                    // the tab row has nothing to point at (same rule as the
                    // login and update-gate surfaces).
                    .when(client_chrome, |body| {
                        body.child(crate::app_title_bar::chrome_only_title_bar())
                    })
                    .children(self.render_update_banner(cx))
                    .children(self.render_offline_banner(cx))
                    .child(div().flex_1().min_h_0().child(self.onboarding.clone()))
                    .into_any_element()
            }
            // `.h_full()` on the dock wrapper is load-bearing: without a
            // definite height the dock area collapses (same flex-child rule
            // as the source-control diff pane).
            SessionPhase::Synced { .. } => h_flex()
                .size_full()
                .min_h_0()
                // EXP-1156: the anchor of the column's edge handle overlay.
                .relative()
                // EXP-456: the leftmost column — the rail, or the settings
                // nav while `Screen::Settings` is up (animated swap). The
                // EXP-303 material rules live on `render_left_column`.
                // #EDE-227: eDE's component has no rail of its own (the
                // shell links into it); Settings keeps its nav.
                .when(!self.rail_hidden(), |row| row.child(self.render_left_column(window, cx)))
                .child({
                    // EXP-723's cutout: the app's working surface floats on
                    // the window ground as a rounded card inset by
                    // `PANEL_MARGIN`. The margin and the decoration band are
                    // the only places the ground shows through on this side.
                    // EXP-767: the column paints NO ground of its own — the
                    // Shell root paints the one ramp under both columns, so
                    // there is no edge where the rail ends and this begins.
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .when(client_chrome, |col| {
                            // EXP-525: a COMPUTED definite width, or gpui's stray
                            // fit-content passes collapse the band and the window
                            // controls hug the rail.
                            let band_w = (window.viewport_size().width
                                - crate::window_frame::frame_horizontal_chrome(window)
                                - px(left_column_width_for(
                                    self.left_anim.to,
                                    window_extent(window),
                                )))
                            .max(px(160.));
                            // The standalone IDE's tabs ride the decoration band
                            // (EXP-277/EXP-877, back after #EXP-1726): the 44px
                            // band, the strip from the left column to the window
                            // controls; its empty rest stays the drag area.
                            let band: AnyElement = if tabs_top {
                                div()
                                    .w(band_w)
                                    .h(px(crate::app_title_bar::WORK_TABS_BAND_H))
                                    .child(
                                        // No hairline: the card's own stroke is the
                                        // edge (EXP-723).
                                        crate::title_bar::TitleBar::new()
                                            .border_b_0()
                                            .h(px(crate::app_title_bar::WORK_TABS_BAND_H))
                                            .pl(px(TAB_BAND_INSET))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .h_full()
                                                    .child(self.render_tab_band()),
                                            ),
                                    )
                                    .into_any_element()
                            } else {
                                div()
                                    .w(band_w)
                                    .h(px(crate::app_title_bar::WINDOW_BAND_H))
                                    .child(crate::app_title_bar::chrome_only_title_bar())
                                    .into_any_element()
                            };
                            col.child(
                                // EXP-723: NO fill of its own — the band is
                                // bare ground above the panel, which is what
                                // makes the panel read as a cutout.
                                h_flex().flex_shrink_0().child(band),
                            )
                        })
                        .when(tabs_top && !client_chrome && tab_band, |col| {
                            // The Linux server-decoration fallback: no titlebar
                            // of ours, the tab band alone above the card.
                            col.child(
                                div()
                                    .flex_shrink_0()
                                    .h(px(crate::app_title_bar::WORK_TABS_BAND_H))
                                    .mx(px(PANEL_MARGIN))
                                    .child(self.render_tab_band()),
                            )
                        })
                        .child(
                            // The panel: a solid-ish wash inside a hairline,
                            // holding the banners and the dock area.
                            v_flex()
                                .flex_1()
                                .min_h_0()
                                .min_w_0()
                                .mt(px(if client_chrome || (tabs_top && tab_band) {
                                    PANEL_MARGIN_TOP
                                } else {
                                    PANEL_MARGIN
                                }))
                                .mx(px(PANEL_MARGIN))
                                // A bottom tab bar (eDE) takes the rest of the
                                // margin.
                                .mb(px(if tabs_top || !tab_band {
                                    PANEL_MARGIN
                                } else {
                                    PANEL_MARGIN_BOTTOM_BAR
                                }))
                                .overflow_hidden()
                                .relative()
                                // The card FACE is a backdrop child (EXP-760)
                                // — FIRST, so it paints behind the banners
                                // and the dock area. EXP-771: the session bar
                                // is NOT one of them anymore — it renders
                                // under the card, on the ground.
                                .child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .rounded(px(theme::tokens::radius::LG))
                                        .border_1()
                                        .border_color(
                                            theme::tokens::glass::STROKE_CARD.to_hsla(),
                                        )
                                        .bg(theme::tokens::glass::FILL_PANEL.to_hsla()),
                                )
                                .children(self.render_update_banner(cx))
                                .children(self.render_offline_banner(cx))
                                // EXP-1326: the dock area is a CACHED view.
                                // gpui re-renders every view of the window
                                // on every draw; a sidebar tick (a working
                                // mark's frame, 11-30 times a second) was
                                // re-laying out the whole issue board. Cached,
                                // the dock's prepaint and paint are reused
                                // until it or a view inside it is notified
                                // (every screen state change does that), any
                                // collection changes (`new`), or the window
                                // refreshes (hover, scroll, focus, tooltips —
                                // gpui's own `refresh` calls). Caching needs
                                // a definite size: the wrapper's box.
                                .child(div().flex_1().min_h_0().child(
                                    eui_gpui::controls::glyph_scope(
                                        "dock",
                                        self.dock_region
                                            .clone()
                                            .cached(StyleRefinement::default().size_full()),
                                    ),
                                ))
                                // #EXP-1837: THE Assistant FAB, bottom-right
                                // of the card, over the dock area.
                                .child(self.assistant_fab.clone()),
                        )
                        .when(!tabs_top && tab_band, |col| {
                            // #EXP-1726: inside eDE the tab bar is the content
                            // column's last child, OUTSIDE the card on the bare
                            // ground, with the card's horizontal margins. It
                            // clears the Linux CSD resize band (EXP-781).
                            col.child(
                                div()
                                    .flex_shrink_0()
                                    .h(px(crate::app_title_bar::WORK_TABS_BAND_H))
                                    .mx(px(PANEL_MARGIN))
                                    .mb(crate::window_frame::frame_bottom_resize_inset(window))
                                    .child(self.render_tab_band()),
                            )
                        })
                })
                // EXP-1156: the edge handle LAST, so it hit-tests above the
                // content column it overhangs; then the live drag's capture.
                .children(self.render_left_edge_handle(client_chrome, tabs_top, window, cx))
                .children(crate::resize_edge::drag_capture(self.resize_drag, cx))
                .into_any_element(),
            // No rail here, so the whole window is content on the root's
            // ground (EXP-303 single-layer rule: no second ramp here).
            _ => crate::window_frame::round_to_frame(v_flex(), window)
                .size_full()
                // EXP-364: chrome only here too — a signed-out window kept
                // rendering the previous session's tabs above the login card.
                .when(client_chrome, |body| {
                    body.child(crate::app_title_bar::chrome_only_title_bar())
                })
                .children(self.render_update_banner(cx))
                .child(div().flex_1().min_h_0().child(if crate::ede_component::is_component() {
                    // #EDE-227: no login of its own: the way to the shell's Connect.
                    Self::render_component_signed_out(cx)
                } else {
                    self.login.clone().into_any_element()
                }))
                .into_any_element(),
        };

        // Overlay layers: gpui-component's sheet/dialog layers are mounted by
        // `Root` itself (its window-state plugin, after the content); the
        // root view still composes our own (toasts, in-window dialogs) or
        // `toast::show` silently never paints.
        // EXP-760: the issue-chip hover PREVIEW's overlay — one host per
        // window, mounted here so every surface that reports a pill hover
        // (read-only prose, the WYSIWYG description, relation rows) shares
        // one card. Rendered BEFORE the modal layers: a dialog must cover a
        // preview, never the other way round. The element itself is empty —
        // the card is `deferred(anchored(..))`.
        let preview_host = crate::issue_preview::host_for_window(window, cx);
        // #EXP-2549: the Settings dialog over the window's content, under
        // the in-window dialogs its pages open.
        let settings_layer = if crate::navigation::settings_dialog_open(window, cx) {
            let dialog = match self.settings_dialog.clone() {
                Some(dialog) => dialog,
                None => {
                    let dialog = cx.new(|cx| crate::settings::dialog::SettingsDialog::new(window, cx));
                    self.settings_dialog = Some(dialog.clone());
                    dialog
                }
            };
            Some(gpui::deferred(div().absolute().inset_0().child(dialog)).with_priority(crate::settings::dialog::LAYER_PRIORITY).into_any_element())
        } else {
            None
        };
        // EXP-1557: the in-window dialogs, above the content.
        let native_dialog_layer = crate::native_dialog::render_layer(window, cx);
        let toast_layer = crate::toast::render_layer(window, cx);
        // EXP-1275: the BLOCKING wait (team/account switch, sign-out)
        // paints over everything, the toasts included.
        let blocking_layer = crate::feedback::Blocking::overlay(cx);

        // window_frame: Linux CSD shadow + rounded frame + resize zones
        // (pass-through elsewhere). Our overlay layers stay INSIDE it so
        // they clip to the visible window.
        crate::window_frame::window_frame()
            .child(
                // EXP-269 corners: the gradient paints to the window edge and
                // must carry the frame's radii — gpui clips children with a
                // RECTANGULAR content mask, so without this its square
                // corners fill the notch outside the frame's arc
                // (`window_frame::frame_radii`).
                crate::window_frame::round_to_frame(div(), window)
                    .size_full()
                    // EXP-818: the mouse's back / forward buttons (X11
                    // buttons 8/9, Wayland BTN_SIDE/BTN_EXTRA, macOS 3/4,
                    // Windows XBUTTON1/2 — gpui folds them all into
                    // `MouseButton::Navigate`) drive the per-window history
                    // from the ROOT, so they work wherever the pointer is.
                    .on_mouse_down(
                        gpui::MouseButton::Navigate(gpui::NavigationDirection::Back),
                        |_, window, cx| crate::navigation::go_back(window, cx),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Navigate(gpui::NavigationDirection::Forward),
                        |_, window, cx| crate::navigation::go_forward(window, cx),
                    )
                    // #NEW-54: a push-to-talk shortcut that can't be held
                    // system-wide still works while this window is focused.
                    .capture_key_down(|event: &gpui::KeyDownEvent, _, cx| {
                        if etalk_gpui::push_to_talk::on_focused_key(true, &event.keystroke, cx) {
                            cx.stop_propagation();
                        }
                    })
                    // #EXP-2144: a person at the app (with the keys).
                    .capture_any_mouse_down(|_, _, cx| update::note_input(cx))
                    .capture_key_up(|event: &gpui::KeyUpEvent, _, cx| {
                        if etalk_gpui::push_to_talk::on_focused_key(false, &event.keystroke, cx) {
                            cx.stop_propagation();
                        }
                    })
                    // EXP-767: the ROOT paints the ONE page gradient, the
                    // window's ground, and no region ever stacks a second
                    // ramp on it. There are exactly two layers, each painted
                    // once:
                    //   1. the GROUND — this ramp at `glass_ground_alpha`,
                    //      under the rail column and the content column
                    //      alike. The rail sits on it implicitly (no fill,
                    //      no edge — `render_left_column`), and it shows in
                    //      the 34px decoration band and the panel's margins.
                    //   2. the PANEL — a SOLID wash (`glass::FILL_PANEL`)
                    //      inside a `strokeCard` hairline, holding the banners
                    //      and the dock: the cutout card, the only brightness
                    //      step in the window.
                    // EXP-303 had each column paint its own ramp at its own
                    // alpha (the rail glassier) because a second translucent
                    // gradient stacked on a base never composited to the
                    // intended alpha; painting the ground once on the root
                    // and nothing per column keeps that single-layer rule
                    // AND removes the seam the two alphas drew between the
                    // rail and the content.
                    .bg(theme::background_gradient())
                    .text_color(cx.theme().foreground)
                    .child(body)
                    // #LOGS-4: the regions' animated glyphs, above the
                    // content and below every overlay layer.
                    .child(self.glyph_layer.clone())
                    // EXP-837: the text-selection disarm — a window move eats
                    // the mouse-up that would have ended a selection drag.
                    .child(crate::text_selection_guard::selection_guard())
                    .child(preview_host)
                    .children(settings_layer)
                    .children(native_dialog_layer)
                    .child(toast_layer)
                    .children(blocking_layer),
            )
            .map(|root| crate::diagnostics::frame_spans(root.into_any_element()))
    }
}

impl Shell {
    /// The §11.2 update banner: a thin strip above everything else, shown once
    /// the launch-time check found a newer `desktop-v*` release. Self-update
    /// capable installs get an in-app "Update" pipeline (download progress →
    /// "Restart to update"); everything else gets the original "Download"
    /// browser link. The × dismisses it for the session (a fresh launch that
    /// still sees a newer release shows it again); it is hidden while the
    /// pipeline is actively downloading/installing.
    fn render_update_banner(&self, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        let model = UpdateState::global_ref(cx)?;
        let (info, phase, pausing) = {
            let state = model.read(cx);
            let (info, phase) = state.banner()?;
            (info.clone(), phase.clone(), state.pausing())
        };
        let version = info.version.clone();
        let url = info.url.clone();

        let label: SharedString = match &phase {
            UpdatePhase::Available => {
                format!("Update available. Exponential {version} is out.").into()
            }
            UpdatePhase::Downloading { received, total } => {
                format!("Downloading Exponential {version}… {}", format_progress(*received, *total))
                    .into()
            }
            UpdatePhase::Installing => format!("Installing Exponential {version}…").into(),
            UpdatePhase::ReadyToRestart { .. } => {
                update::ready_line(&version, pausing).into()
            }
            UpdatePhase::Failed { message } => {
                format!("Update to Exponential {version} failed: {message}").into()
            }
        };

        let download_button = |id: &'static str, label: &'static str, url: String| {
            Button::new(id).small().label(label).on_click(move |_: &ClickEvent, _, _| {
                if let Err(err) = api::opener::open_in_browser(&url) {
                    log::warn!("[ui] update: open release page failed: {err}");
                }
            })
        };

        let mut banner = h_flex()
            .h(px(34.))
            .w_full()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .px_3()
            .border_b_1()
            .border_color(cx.theme().border)
            // EXP-723: a banner is the FIRST child of the cutout panel, so it
            // sits in the panel's two top corners — and gpui's content mask is
            // rectangular, so its fill has to round itself or it squares them
            // off inside the panel's own arc.
            .rounded_t(px(theme::tokens::radius::LG))
            .bg(cx.theme().info.opacity(0.14))
            .child(Icon::new(registry::UI_INFO).size_4().text_color(cx.theme().info))
            .child(div().flex_1().text_sm().child(label));

        match &phase {
            UpdatePhase::Available if info.plan.is_some() => {
                banner = banner.child(
                    Button::new("update-install").primary().cursor_pointer().small().label("Update").on_click(
                        move |_: &ClickEvent, _, cx| {
                            update::start_update(cx);
                        },
                    ),
                );
            }
            UpdatePhase::Available => {
                banner =
                    banner.child(download_button("update-download", "Download", url).primary().cursor_pointer());
            }
            UpdatePhase::Downloading { .. } | UpdatePhase::Installing => {}
            UpdatePhase::ReadyToRestart { restart_path } => {
                let restart_path = restart_path.clone();
                banner = banner.child(
                    Button::new("update-restart")
                        .primary().cursor_pointer()
                        .small()
                        .label("Restart to update")
                        .on_click(move |_: &ClickEvent, window, cx| {
                            update::restart_or_ask(restart_path.clone(), window, cx);
                        }),
                );
            }
            UpdatePhase::Failed { .. } => {
                if info.plan.is_some() {
                    banner = banner.child(
                        Button::new("update-retry").primary().cursor_pointer().small().label("Retry").on_click(
                            move |_: &ClickEvent, _, cx| {
                                update::start_update(cx);
                            },
                        ),
                    );
                }
                banner = banner.child(download_button("update-download", "Download", url));
            }
        }

        // Dismissible except mid-pipeline: a hidden banner with a running
        // download would leave the user no signal of what's happening.
        if !matches!(phase, UpdatePhase::Downloading { .. } | UpdatePhase::Installing) {
            banner = banner.child(
                Button::new("update-dismiss")
                    .accessibility_label("Dismiss")
                    .ghost().cursor_pointer()
                    .small()
                    .icon(registry::UI_CLOSE)
                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                        if let Some(model) = UpdateState::global_ref(cx) {
                            model.update(cx, |state, cx| {
                                state.dismiss();
                                cx.notify();
                            });
                        }
                    })),
            );
        }

        Some(banner.into_any_element())
    }

    /// EXP-501: the offline strip — the sync engine's failure streak outlived
    /// its grace window, so the boards are showing cached data. Amber (the
    /// update banner is info-blue), not dismissible: it clears itself on the
    /// first successful poll. iOS copy parity (`AppNavigator.healthBanner`).
    /// Only rendered in the Synced layouts — `Store::sync_status` returns Ok
    /// for every other session phase, and the 426 gate replaces the whole
    /// window before this could paint.
    fn render_offline_banner(&self, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        let status = Store::global(cx).sync_status(cx);
        if status.health != sync::SyncHealth::Offline {
            return None;
        }
        let ago: Option<SharedString> = status.last_success_at.and_then(|t| {
            let elapsed = std::time::SystemTime::now().duration_since(t).ok()?;
            Some(crate::trunk_sync::synced_ago_labels(elapsed).1)
        });
        Some(
            h_flex()
                .h(px(34.))
                .w_full()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .px_3()
                .border_b_1()
                .border_color(cx.theme().border)
                // EXP-723: rounds the cutout panel's top corners itself — see
                // `render_update_banner` (the two stack, and whichever is
                // first is the one that shows).
                .rounded_t(px(theme::tokens::radius::LG))
                .bg(cx.theme().warning.opacity(0.14))
                .child(
                    Icon::new(registry::UI_OFFLINE)
                        .size_4()
                        .text_color(cx.theme().warning),
                )
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .child("Can't reach the server, showing cached data"),
                )
                .when_some(ago, |banner, ago| {
                    banner.child(div().text_sm().text_color(cx.theme().muted_foreground).child(ago))
                })
                .child(
                    // EXP-533: Retry is not fire-and-forget — while the
                    // restarted pipeline works its way back to head the
                    // button says so, so a second click isn't the only way to
                    // learn the first one did something.
                    Button::new("sync-retry")
                        .ghost()
                        .cursor_pointer()
                        .small()
                        .label(if status.catching_up {
                            "Retrying\u{2026}"
                        } else {
                            "Retry"
                        })
                        .loading(status.catching_up)
                        .on_click(move |_: &ClickEvent, _, cx| {
                            // Restart the account pipeline: parked backoffs and
                            // held long-polls re-poll immediately (EXP-470 rails)
                            // — on a FRESH connection (FEED-69), never the
                            // pooled one that may be what is failing.
                            api::http::reset("offline banner Retry");
                            let store = Store::global(cx).clone();
                            store.resync_active(cx);
                        }),
                )
                .into_any_element(),
        )
    }

    /// The EXP-104 blocking "Update required" surface: a full-window centered
    /// card (styled like the login surface) shown when the server 426'd this
    /// build. It reuses the self-update pipeline — the same `UpdatePhase`
    /// progression and `start_update` / restart flow as
    /// [`Self::render_update_banner`] — but as a mandatory, non-dismissible
    /// gate. When no install plan is available (staging, dev, an assetless
    /// release) it degrades to a browser "Download update" link.
    /// #EDE-227: a window of eDE's component while no account is synced:
    /// the shell's Connect is the one sign-in.
    fn render_component_signed_out(cx: &mut gpui::Context<Self>) -> AnyElement {
        let signing_in = matches!(Store::global(cx).session(cx), SessionPhase::SigningIn);
        let state = crate::controls::empty_state(Icon::new(registry::UI_SIGN_IN), "Not connected", None, cx);
        let state = if signing_in {
            state.child(crate::feedback::Spinner::new().icon(registry::UI_LOADING))
        } else {
            state.child(crate::controls::empty_state_actions().child(
                Button::new("component-connect").primary().label("Connect Exponential").on_click(|_: &ClickEvent, _, cx| {
                    if let Err(err) = crate::session_holder::open_connect() {
                        crate::action_error::failed_action("open", "Connect Exponential", Some(err.to_string()), cx);
                    }
                }),
            ))
        };
        div().size_full().flex().items_center().justify_center().child(state).into_any_element()
    }

    fn render_update_required(&self, cx: &mut gpui::Context<Self>) -> AnyElement {
        // #EDE-227: eDE's component updates with the desktop's package.
        if crate::ede_component::is_component() {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(crate::controls::empty_state(
                    Icon::new(registry::UI_UPDATE),
                    "Update Exponential Desktop",
                    Some("This version of Exponential Desktop is too old for the server. Update the exponential-desktop package.".into()),
                    cx,
                ))
                .into_any_element();
        }
        let (info, phase) = UpdateState::global_ref(cx)
            .map(|model| {
                let state = model.read(cx);
                (state.available().cloned(), state.phase().clone())
            })
            .unwrap_or((None, UpdatePhase::Available));

        let has_plan = info.as_ref().and_then(|i| i.plan.as_ref()).is_some();
        // The release page (info's own html_url, else the generic latest page)
        // is the universal browser fallback.
        let fallback_url = info
            .as_ref()
            .map(|i| i.url.clone())
            .unwrap_or_else(|| update::releases_page_url().to_string());

        // EXP-316: when only the browser link can be offered, SAY WHY — a
        // capability gate ($APPIMAGE unset, moved file, unwritable folder,
        // staging build), a release without this platform's asset, or a
        // check that hasn't answered yet. All three used to render as the
        // same bare "Download update" button, which made Linux failures
        // undiagnosable from a screenshot.
        let no_plan_explainer: Option<SharedString> = (!has_plan)
            .then(|| match update::self_update_unavailable_reason() {
                Some(reason) => format!("In-app update isn't available: {reason}.").into(),
                None => match info.as_ref() {
                    Some(_) => SharedString::from(
                        "The release doesn't include this platform's update file yet. Checking again automatically.",
                    ),
                    None => SharedString::from(
                        "Looking for the release… if this persists, the update check can't reach GitHub.",
                    ),
                },
            });

        // A per-phase status line under the body copy (progress / installing /
        // failure reason) — `None` in the idle `Available` state.
        let status: Option<SharedString> = match &phase {
            UpdatePhase::Available => None,
            UpdatePhase::Downloading { received, total } => {
                Some(format!("Downloading… {}", format_progress(*received, *total)).into())
            }
            UpdatePhase::Installing => Some("Installing…".into()),
            UpdatePhase::ReadyToRestart { .. } => {
                Some("The update is installed. Restart to finish.".into())
            }
            UpdatePhase::Failed { message } => Some(format!("Update failed: {message}").into()),
        };

        let download_button = |id: &'static str, label: &'static str, url: String| {
            Button::new(id)
                .w_full()
                .label(label)
                .on_click(move |_: &ClickEvent, _, _| {
                    if let Err(err) = api::opener::open_in_browser(&url) {
                        log::warn!("[ui] update-required: open release page failed: {err}");
                    }
                })
        };

        // The primary action tracks the pipeline phase — mirrors the banner's
        // phase→button mapping, laid out as a full-width column of buttons.
        let mut actions = v_flex().w_full().gap_2();
        match &phase {
            UpdatePhase::Available if has_plan => {
                actions = actions.child(
                    Button::new("update-required-install")
                        .primary().cursor_pointer()
                        .w_full()
                        .label("Update now")
                        .on_click(move |_: &ClickEvent, _, cx| update::start_update(cx)),
                );
            }
            UpdatePhase::Available => {
                actions =
                    actions.child(download_button("update-required-download", "Download update", fallback_url.clone()).primary().cursor_pointer());
            }
            UpdatePhase::Downloading { .. } | UpdatePhase::Installing => {
                // No action — the status line shows progress; the pipeline is
                // running.
            }
            UpdatePhase::ReadyToRestart { restart_path } => {
                let restart_path = restart_path.clone();
                actions = actions.child(
                    Button::new("update-required-restart")
                        .primary().cursor_pointer()
                        .w_full()
                        .label("Restart to update")
                        .on_click(move |_: &ClickEvent, window, cx| {
                            update::restart_or_ask(restart_path.clone(), window, cx);
                        }),
                );
            }
            UpdatePhase::Failed { .. } => {
                if has_plan {
                    actions = actions.child(
                        Button::new("update-required-retry")
                            .primary().cursor_pointer()
                            .w_full()
                            .label("Retry")
                            .on_click(move |_: &ClickEvent, _, cx| update::start_update(cx)),
                    );
                }
                actions = actions.child(download_button(
                    "update-required-download",
                    "Download update",
                    fallback_url.clone(),
                ));
            }
        }

        // Brand header above the card (login parity).
        let brand = h_flex()
            .gap_2()
            .items_center()
            .justify_center()
            .child(
                Icon::from(ExpIcon::Logo)
                    .with_size(px(32.))
                    .text_color(cx.theme().foreground),
            )
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Exponential"),
            );

        let card = v_flex()
            .w(px(380.))
            .gap_4()
            .p_6()
            .rounded(cx.theme().radius_lg)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Update required"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(
                                "A newer version of Exponential is required to keep using this instance.",
                            ),
                    ),
            )
            .children(status.map(|text| {
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(text)
            }))
            .children(no_plan_explainer.map(|text| {
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(text)
            }))
            .child(actions);

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(v_flex().gap_6().items_center().child(brand).child(card))
            .into_any_element()
    }
}

/// Human progress: percent when the size is known, transferred MB otherwise.
fn format_progress(received: u64, total: Option<u64>) -> String {
    match total {
        Some(total) if total > 0 => format!("{}%", received * 100 / total),
        _ => format!("{:.1} MB", received as f64 / (1024.0 * 1024.0)),
    }
}

/// Per-window layout state file (§3.3 "Each window persists its
/// DockAreaState"). macOS: `~/Library/Application Support/Exponential/…`;
/// Linux: `~/.local/share/exponential/…`.
fn layout_file(ordinal: usize) -> Option<PathBuf> {
    let dir = crate::window_size::app_data_dir()?.join("layouts");
    Some(dir.join(format!("window-{ordinal}.json")))
}

fn save_layout_state(ordinal: usize, state: &DockAreaState) -> Result<()> {
    let path = layout_file(ordinal).ok_or_else(|| anyhow!("no data dir"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(state)?;
    std::fs::write(&path, json)?;
    Ok(())
}

/// The `EXP_DEV_BOARD=1` dev tab (the debug board next to the screens).
fn dev_board_enabled() -> bool {
    std::env::var("EXP_DEV_BOARD").as_deref() == Ok("1")
}

/// Layout persistence is best-effort — failures must never take the shell
/// down, they just cost the user a restored layout.
fn log_layout(message: &str) {
    eprintln!("[exp-desktop] layout: {message}");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// EXP-771: the session bar band's geometry, the same numbers the web
    /// shell uses. The band is the panel's twin at the bottom — the panel's
    /// 10px side margins, a 6px gap between card and band, 36px tall and
    /// flush with the window bottom, so the chips end up 8px inside the
    /// card's left edge once the bar's own `px_2` is added. EXP-877: above,
    /// the 44px work-tabs band with the panel flush under it (web
    /// `WORK_TABS_BAND_CLASS` + `md:mt-0`).
    #[test]
    fn session_bar_band_sits_outside_the_panel() {
        assert_eq!(PANEL_MARGIN, 10.);
        assert_eq!(PANEL_MARGIN_TOP, 0.);
        assert_eq!(crate::app_title_bar::WINDOW_BAND_H, 34.);
        assert_eq!(PANEL_MARGIN_BOTTOM_BAR, 6.);
        assert_eq!(crate::app_title_bar::WORK_TABS_BAND_H, 44.);
    }

    /// EXP-1163: the left column's edge handle spans the CARD. Tabs on top
    /// (the standalone IDE): under the 44px tab band (with or without our
    /// own chrome), 10px above the window edge. Tabs at the bottom (eDE):
    /// under the 34px band (10px without client chrome), above the 6px gap
    /// + 44px tab bar (+ the CSD resize band it clears).
    #[test]
    fn the_edge_handle_spans_the_card() {
        assert_eq!(card_vertical_gaps(true, true, 0.), (44., 10.));
        assert_eq!(card_vertical_gaps(false, true, 5.), (44., 10.));
        assert_eq!(card_vertical_gaps(true, false, 0.), (34., 50.));
        assert_eq!(card_vertical_gaps(false, false, 0.), (10., 50.));
        assert_eq!(card_vertical_gaps(true, false, 5.), (34., 55.));
    }

    /// The tabs sit on top in the standalone IDE and at the bottom inside
    /// eDE (`ide-sidebar.json` `placement`, replayed by uicore-model); the
    /// +N menu opens away from the edge.
    #[test]
    fn tabs_sit_on_top_outside_ede() {
        use uicore_model::ide::{ide_tab_placement, IdeEdge};
        assert_eq!(ide_tab_placement(false).placement, IdeEdge::Top);
        assert_eq!(ide_tab_placement(false).more_side, IdeEdge::Bottom);
        assert_eq!(ide_tab_placement(true).placement, IdeEdge::Bottom);
        assert_eq!(TAB_BAND_INSET, 8.);
    }

    /// EXP-851/EXP-1192: the occupant rule — Settings replaces the rail,
    /// every other screen (a detail with a list included: that list is in
    /// the card now) shows the rail.
    #[test]
    fn the_occupant_is_settings_or_the_rail() {
        assert_eq!(left_occupant_for(Some(&Screen::Settings)), LeftOccupant::Settings);
        for screen in [
            Screen::IssueDetail {
                issue_id: "i1".into(),
            },
            Screen::Session {
                session_id: "s1".into(),
            },
            Screen::Chat {
                session_id: "t1".into(),
            },
            Screen::Agent {
                agent_id: "a1".into(),
            },
            Screen::Home,
            Screen::Chats,
            Screen::AppRun { app: "a".into() },
            Screen::BoardIssues {
                board_id: "b1".into(),
            },
        ] {
            assert_eq!(left_occupant_for(Some(&screen)), LeftOccupant::Rail, "{screen:?}");
        }
        assert_eq!(left_occupant_for(None), LeftOccupant::Rail);
    }

    /// EXP-1156: each occupant renders at its OWN panel's width; these are
    /// the token defaults a never-dragged machine opens at (read off the
    /// table, not through `panel_width`, which would consult this machine's
    /// real `ui-prefs.json`). The rail is the web sidebar's 17rem.
    #[test]
    fn left_column_width_follows_the_occupant() {
        assert_eq!(LeftOccupant::Rail.panel(), SidebarPanel::Main);
        assert_eq!(LeftOccupant::Settings.panel(), SidebarPanel::Settings);
        assert_eq!(LeftOccupant::Rail.panel().default_width(), 272.);
        assert_eq!(LeftOccupant::Settings.panel().default_width(), 272.);
        assert!(!LeftOccupant::Rail.panel().resizable());
        assert!(LeftOccupant::Settings.panel().resizable());
    }

    /// EXP-1326 — the dock's cache contract, drawn: a stand-in shell wired
    /// exactly like [`Shell`] (a sidebar view beside the dock view, the dock
    /// `cached`, every collection fanned into the dock through
    /// `observe_all_with`). A sidebar notify (a working mark's frame)
    /// re-renders the root but REUSES the dock; a synced collection's
    /// notify, or the dock's own, rebuilds it.
    #[gpui::test]
    async fn a_sidebar_tick_reuses_the_cached_dock(cx: &mut gpui::TestAppContext) {
        use std::cell::Cell;
        use std::rc::Rc;

        struct Dock(Rc<Cell<usize>>);
        impl Render for Dock {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let _span = tracing::trace_span!("render", view = "Dock").entered();
                self.0.set(self.0.get() + 1);
                div().size_full()
            }
        }
        struct Sidebar;
        impl Render for Sidebar {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let _span = tracing::trace_span!("render", view = "Sidebar").entered();
                div().w(px(40.)).h_full()
            }
        }
        struct StandIn {
            sidebar: Entity<Sidebar>,
            dock: Entity<Dock>,
            root_renders: Rc<Cell<usize>>,
        }
        impl StandIn {
            fn new(renders: Rc<Cell<usize>>, root_renders: Rc<Cell<usize>>, cx: &mut gpui::Context<Self>) -> Self {
                let dock = cx.new(|_| Dock(renders));
                let sidebar = cx.new(|_| Sidebar);
                let collections = Store::global(cx).collections().clone();
                for subscription in collections.observe_all_with(cx, |this: &mut Self, cx| {
                    this.dock.update(cx, |_, cx| cx.notify());
                }) {
                    subscription.detach();
                }
                Self { sidebar, dock, root_renders }
            }
        }
        impl Render for StandIn {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let _span = tracing::trace_span!("render", view = "StandIn").entered();
                self.root_renders.set(self.root_renders.get() + 1);
                div()
                    .size_full()
                    .flex()
                    .child(self.sidebar.clone())
                    .child(div().flex_1().min_h_0().child(
                        self.dock.clone().cached(StyleRefinement::default().size_full()),
                    ))
            }
        }

        cx.update(|cx| {
            let store = Store::open(cx, None, None);
            cx.set_global(store);
        });
        let renders = Rc::new(Cell::new(0));
        let root_renders = Rc::new(Cell::new(0));
        // `add_window_view`'s leaked context keeps the app alive past gpui's
        // exit-time leak check (`Store::open` holds its handles for the
        // process's life) — the issue-detail suite's escape hatch.
        let (root, cx) = cx.add_window_view({
            let (renders, root_renders) = (renders.clone(), root_renders.clone());
            move |_, cx| StandIn::new(renders, root_renders, cx)
        });
        cx.run_until_parked();
        assert_eq!((root_renders.get(), renders.get()), (1, 1), "both drew once");

        let sidebar = root.read_with(cx, |root, _| root.sidebar.clone());
        sidebar.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(root_renders.get(), 2, "a sidebar tick re-renders the root");
        assert_eq!(renders.get(), 1, "a sidebar tick reuses the cached dock");

        let boards = cx.update(|_, cx| Store::global(cx).collections().boards.clone());
        boards.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(renders.get(), 2, "a synced change rebuilds the dock");

        let dock = root.read_with(cx, |root, _| root.dock.clone());
        dock.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(renders.get(), 3, "the dock's own notify rebuilds it");
    }
}
